//! What is playing: the player bar's state, saved positions and the Windows media controls.

use std::{
    ffi::c_void,
    time::{Duration, Instant},
};

use iced::{Task, futures::channel::mpsc};
use minuspod_core::{Chapter, EpisodeKey, FILES, Listened, Passage, passages, rewind_after};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};

use crate::{
    app::{App, Event, Message},
    audio::{Media, Order, State},
};

pub type Controls = MediaControls;

/// How much can be lost if the app is killed.
const SAVE_EVERY: f64 = 5.0;
/// How much of what was heard can be lost.
const NOTE_EVERY: f64 = 15.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    Toggle,
    Play,
    Pause,
    Skip(f64),
    /// A skip button or key, forward or back, by what the settings say.
    Jump(bool),
    /// To the start of the next chapter or of the one before.
    Chapter(bool),
    /// The next or previous key of a keyboard or headset.
    Key(bool),
    SeekTo(f64),
    /// The slider is being moved. Playback jumps when it is let go.
    Drag(f64),
    Drop,
}

/// The episode in the player bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Now {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    pub position: f64,
    /// Zero until the file has been read.
    pub duration: f64,
    pub playing: bool,
    /// The sound has not arrived from the server yet.
    pub waiting: bool,
    /// Whether it plays from this PC.
    pub local: bool,
    pub chapters: Vec<Chapter>,
    pub passages: Vec<Passage>,
    /// Up next still lists it until it is heard.
    queued: bool,
    drag: Option<f64>,
    /// The last order sent to the audio thread, and whether it has been carried out.
    order: u64,
    settled: bool,
    saved_at: f64,
    /// When and where the sound was last looked at, while it plays, and the silence left out by then.
    clock: Option<(Instant, f64, f64)>,
    /// Seconds of listening, seconds of the episode that went by in them, and how many of those were
    /// silence that was left out. Not noted yet.
    heard: (f64, f64, f64),
}

/// When the sound is to stop by itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sleep {
    /// Seconds left. They only go by while something plays.
    After(f64),
    /// At the end of this chapter.
    Chapter(usize),
    /// At the end of this episode, or that many of them.
    Episodes(u32),
}

impl Now {
    /// The position to show, which follows the slider while it is dragged.
    pub fn shown(&self) -> f64 {
        self.drag.unwrap_or(self.position)
    }

    /// The chapter being played.
    pub fn chapter(&self) -> Option<usize> {
        self.chapter_at(self.shown())
    }

    fn chapter_at(&self, place: f64) -> Option<usize> {
        let starts = |c: &Chapter| c.start_time <= place + 0.05;
        self.chapters.iter().rposition(starts)
    }

    /// The part of the transcript being heard.
    pub fn passage(&self) -> Option<usize> {
        let at = self.shown() + 0.05;
        self.passages.iter().rposition(|p| p.start() <= at)
    }

    /// Where a jump to the next chapter leads, or to the one before. Going back leads to the start of
    /// this chapter first.
    pub fn chapter_start(&self, forward: bool) -> Option<f64> {
        let starts = |i: usize| self.chapters.get(i).map(|c| c.start_time);
        let i = self.chapter()?;
        let begun = self.position - starts(i)?;
        match (forward, begun > 4.0 || i == 0) {
            (true, _) => starts(i + 1),
            (false, true) => starts(i),
            (false, false) => starts(i - 1),
        }
    }

    /// Follows a jump that is not this listener's doing, so it is not saved as progress.
    pub fn moved(&mut self, to: f64, order: u64) {
        (self.position, self.saved_at) = (to, to);
        (self.order, self.settled) = (order, false);
    }

    /// Counts what was heard since the last look, and returns how long that was.
    fn listen(&mut self, state: &State) -> f64 {
        let look = Instant::now();
        let last = self.clock.take();
        if !state.playing || state.waiting {
            return 0.0;
        }
        self.clock = Some((look, state.position, state.trimmed));
        let Some((then, from, trimmed)) = last else {
            return 0.0;
        };
        let real = look.duration_since(then).as_secs_f64();
        if real >= 5.0 {
            // The PC was asleep.
            return 0.0;
        }
        let trimmed = (state.trimmed - trimmed).max(0.0);
        let played = state.position - from - trimmed;
        // Anything else is a jump. Three times is the fastest there is.
        if played > 0.0 && played < real * 3.0 + 1.0 {
            self.heard.0 += real;
            self.heard.1 += played + trimmed;
            self.heard.2 += trimmed;
        }
        real
    }

    pub fn needs_updates(&self) -> bool {
        self.playing || !self.settled
    }
}

/// Seconds before the end of the sleep timer in which the sound gets quieter.
const FADE: f64 = 10.0;

impl App {
    /// Plays an episode from this PC if it is there, and else from the server.
    pub(crate) fn play(&mut self, key: EpisodeKey) -> Task<Message> {
        self.load(key, true)
    }

    /// Puts the episode from last time back in the player bar, paused.
    pub(crate) fn restore_last_played(&mut self) -> Task<Message> {
        self.load_lists();
        let last = self.session.as_ref().and_then(|s| s.unfinished.first());
        match last.cloned() {
            Some(key) => self.load(key, false),
            None => Task::none(),
        }
    }

    fn load(&mut self, key: EpisodeKey, play: bool) -> Task<Message> {
        self.note_heard();
        self.save_position();
        let info = self.remember(&key);
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let saved = s.downloads.iter().find(|d| d.key == key);
        let (title, podcast) = match (saved, &info) {
            (Some(d), _) => (d.title.clone(), d.podcast.clone()),
            (None, Some(i)) => (i.title.clone(), i.podcast.clone()),
            (None, None) => return Task::none(),
        };
        let local = saved.is_some();
        let media = match saved {
            Some(d) => Media::File(d.path.clone()),
            None => Media::Server(s.client.clone(), key.clone()),
        };
        let listened = s.listened.get(&key).copied().unwrap_or_default();
        let position = if play {
            (listened.position - self.rewind(&key)).max(0.0)
        } else {
            listened.position
        };
        self.apply_volume();
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let order = self.audio.send(Order::Load {
            media,
            position,
            play,
        });
        let duration = match listened.duration {
            known if known > 0.0 => known,
            _ => info.and_then(|i| i.duration).unwrap_or(0.0),
        };
        s.reading = None;
        s.now = Some(Now {
            title,
            podcast,
            position,
            duration,
            playing: play,
            waiting: play,
            local,
            chapters: Vec::new(),
            passages: Vec::new(),
            queued: play,
            drag: None,
            order,
            settled: false,
            saved_at: position,
            clock: None,
            heard: (0.0, 0.0, 0.0),
            key,
        });
        self.show_controls(true);
        self.load_now()
    }

    /// How far to go back before going on with an episode.
    fn rewind(&self, key: &EpisodeKey) -> f64 {
        let (Some(s), Some(store), true) = (&self.session, &self.store, self.prefs.rewind) else {
            return 0.0;
        };
        let idle = store.idle(s.client.address(), key);
        rewind_after(idle.ok().flatten().unwrap_or(0.0))
    }

    /// Gets the chapters and the transcript of what is playing.
    pub(crate) fn load_now(&mut self) -> Task<Message> {
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        let Some(key) = now.map(|n| n.key.clone()) else {
            return Task::none();
        };
        let show = self.load_show(&key.slug);
        let episode = self.load_episode(key);
        self.refresh_now();
        Task::batch([show, episode, self.fetch_listed_covers()])
    }

    /// Takes over what became known about the episode that is playing.
    pub(crate) fn refresh_now(&mut self) {
        let Some(s) = &mut self.session else { return };
        let Some(d) = s.now.as_ref().and_then(|n| s.details_of(&n.key)) else {
            return;
        };
        let Some(now) = &mut s.now else { return };
        now.passages = passages(&d.segments);
        now.chapters = d.chapters;
        now.chapters
            .sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
    }

    /// Goes over to a copy that has just been downloaded. What is playing goes on from the server.
    pub(crate) fn use_local_copy(&mut self, key: &EpisodeKey) -> Task<Message> {
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        if now.is_some_and(|n| n.key == *key && !n.local && !n.playing) {
            return self.load(key.clone(), false);
        }
        Task::none()
    }

    pub(crate) fn control(&mut self, control: Control) -> Task<Message> {
        self.note_heard();
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        let back = match (control, now) {
            (Control::Play, Some(now)) if !now.playing => self.rewind(&now.key),
            _ => 0.0,
        };
        let jump = |forward| {
            let by = if forward {
                f64::from(self.prefs.skip_forward)
            } else {
                -f64::from(self.prefs.skip_back)
            };
            Control::Skip(by)
        };
        let control = match control {
            Control::Jump(forward) => jump(forward),
            Control::Key(forward) => {
                let chapter = now.filter(|_| self.prefs.chapter_keys);
                match chapter.and_then(|n| n.chapter_start(forward)) {
                    Some(_) => Control::Chapter(forward),
                    None => jump(forward),
                }
            }
            other => other,
        };
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let Some(now) = &mut s.now else {
            return Task::none();
        };
        let seek = match control {
            Control::Toggle if now.playing => return self.control(Control::Pause),
            Control::Toggle => return self.control(Control::Play),
            Control::Play | Control::Pause => {
                let play = control == Control::Play;
                if now.playing == play {
                    return Task::none();
                }
                // Paused while streaming, and downloaded since.
                if play && !now.local && s.downloads.iter().any(|d| d.key == now.key) {
                    let key = now.key.clone();
                    return self.load(key, true);
                }
                if back > 0.0 && now.position > 0.0 {
                    now.position = (now.position - back).max(0.0);
                    self.audio.send(Order::Seek(now.position));
                }
                (now.playing, now.waiting) = (play, play);
                if play {
                    // The sleep timer may have left it silent.
                    let fade = matches!(self.sleep, Some(Sleep::After(_)));
                    if !fade {
                        self.audio.set_volume(self.prefs.volume);
                    }
                }
                now.order = self
                    .audio
                    .send(if play { Order::Play } else { Order::Pause });
                now.settled = false;
                None
            }
            Control::Drag(to) => {
                now.drag = Some(to);
                return Task::none();
            }
            Control::Drop => now.drag.take(),
            Control::SeekTo(to) => Some(to),
            Control::Skip(by) => Some(now.position + by),
            Control::Chapter(forward) => match now.chapter_start(forward) {
                None => return Task::none(),
                to => to,
            },
            Control::Jump(_) | Control::Key(_) => return Task::none(),
        };
        if let Some(to) = seek {
            // Stop just short of the end, so there is always something left to play.
            let end = if now.duration > 0.0 {
                now.duration - 1.0
            } else {
                f64::MAX
            };
            let to = to.min(end).max(0.0);
            let skipped = to - now.position;
            if skipped > 0.0
                && matches!(control, Control::Skip(_) | Control::Chapter(_))
                && let Some(db) = &self.store
            {
                // Statistics are not worth a message.
                let _ = db.add_skipped(s.client.address(), &now.key, skipped);
            }
            now.position = to;
            now.order = self.audio.send(Order::Seek(now.position));
            now.settled = false;
            s.reading = None;
        }
        s.sync.wanted = true;
        self.save_position();
        self.show_controls(false);
        Task::none()
    }

    pub(crate) fn follow_audio(&mut self) -> Task<Message> {
        let state = self.audio.state();
        self.heard(state)
    }

    pub(crate) fn heard(&mut self, state: State) -> Task<Message> {
        let Some(now) = self.session.as_mut().and_then(|s| s.now.as_mut()) else {
            return Task::none();
        };
        // The audio thread has not caught up with the last click yet.
        if state.order != now.order {
            return Task::none();
        }
        let changed = now.playing != state.playing || !now.settled;
        let jumped = !now.settled;
        now.settled = true;
        (now.playing, now.waiting) = (state.playing, state.waiting);
        let heard = state.playing && !state.waiting && std::mem::take(&mut now.queued);
        let heard = heard.then(|| now.key.clone());
        let real = now.listen(&state);
        now.position = state.position;
        now.duration = state.duration.unwrap_or(now.duration);
        let due = match &mut self.sleep {
            Some(Sleep::After(left)) => {
                *left -= real;
                *left <= 0.0
            }
            // A jump leads to another chapter to stop after.
            Some(Sleep::Chapter(at)) => {
                let here = now.chapter_at(now.position).unwrap_or(0);
                let over = !jumped && here > *at;
                *at = if over { *at } else { here };
                over
            }
            _ => false,
        };
        if matches!(self.sleep, Some(Sleep::After(_))) {
            self.apply_volume();
        }
        if let Some(key) = heard {
            self.unqueue(&key);
        }
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        if now.is_some_and(|n| n.heard.0 >= NOTE_EVERY || !n.playing || state.ended) {
            self.note_heard();
        }
        let Some(now) = self.session.as_mut().and_then(|s| s.now.as_mut()) else {
            return Task::none();
        };
        if state.ended {
            // Next time it starts from the beginning.
            now.position = 0.0;
            now.order = self.audio.send(Order::Seek(0.0));
            let duration = now.duration;
            let key = now.key.clone();
            self.save(
                &key,
                Listened {
                    position: 0.0,
                    duration,
                    finished: true,
                },
            );
            self.show_controls(false);
            let gone = self.file_finished(&key);
            if let Some(Sleep::Episodes(n @ 2..)) = &mut self.sleep {
                *n -= 1;
            } else if due || matches!(self.sleep, Some(Sleep::Chapter(_) | Sleep::Episodes(_))) {
                self.sleep = None;
                return gone;
            }
            return Task::batch([gone, self.play_on(&key)]);
        } else if changed || (now.position - now.saved_at).abs() >= SAVE_EVERY {
            self.save_position();
            // The length is only known once the file has been read.
            self.show_controls(changed);
        }
        if let Some(e) = state.error {
            self.problem(e);
        }
        if due {
            self.sleep = None;
            return self.control(Control::Pause);
        }
        Task::none()
    }

    /// The volume the listener chose, fading out just before the sleep timer ends.
    pub(crate) fn apply_volume(&self) {
        let fade = match self.sleep {
            Some(Sleep::After(left)) => (left / FADE).clamp(0.0, 1.0) as f32,
            _ => 1.0,
        };
        self.audio.set_volume(self.prefs.volume * fade);
    }

    /// Files what was heard since the last time, for the statistics and the history.
    pub(crate) fn note_heard(&mut self) {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        let Some(now) = &mut s.now else { return };
        let (real, content, trimmed) = std::mem::take(&mut now.heard);
        if real > 0.0 {
            // Statistics are not worth a message.
            let _ = db.add_heard(s.client.address(), &now.key, real, content, trimmed);
        }
    }

    /// Goes on after an episode: with Up next, or with the list that it was started from.
    fn play_on(&mut self, after: &EpisodeKey) -> Task<Message> {
        let Some(s) = &self.session else {
            return Task::none();
        };
        if self.prefs.autoplay && s.up_next.is_empty() {
            let done = |k: &EpisodeKey| s.listened.get(k).is_some_and(|l| l.finished);
            let mut rest = s.playing_from.iter().skip_while(|k| *k != after).skip(1);
            if let Some(key) = rest.find(|k| !done(k)).cloned() {
                return self.play(key);
            }
        }
        self.play_up_next()
    }

    fn file_finished(&mut self, key: &EpisodeKey) -> Task<Message> {
        if key.slug == FILES && self.prefs.delete_played_files {
            return self.delete(vec![key.clone()], crate::actions::From::ThisPc);
        }
        self.auto_archive();
        Task::none()
    }

    pub(crate) fn save_position(&mut self) {
        let Some(now) = self.session.as_mut().and_then(|s| s.now.as_mut()) else {
            return;
        };
        // Opening an episode, or one that just ended, is not progress worth recording. Files do not
        // open at quite the right place, and two devices would tell each other about that forever.
        if (now.position - now.saved_at).abs() < 1.0 || now.duration <= 0.0 {
            return;
        }
        now.saved_at = now.position;
        let listened = Listened {
            position: now.position,
            duration: now.duration,
            finished: false,
        };
        let key = now.key.clone();
        self.save(&key, listened);
    }

    pub(crate) fn save(&mut self, key: &EpisodeKey, listened: Listened) {
        let (Some(s), Some(store)) = (&mut self.session, &self.store) else {
            return;
        };
        s.listened.insert(key.clone(), listened);
        s.unfinished.retain(|k| k != key);
        if !listened.finished && listened.position > 0.0 {
            s.unfinished.insert(0, key.clone());
        }
        // While an episode plays, the regular exchange is soon enough.
        s.sync.wanted |= listened.finished || listened.position == 0.0;
        if let Some(now) = s.now.as_mut().filter(|n| n.key == *key) {
            now.saved_at = listened.position;
        }
        if let Err(e) = store.save_listened(s.client.address(), key, listened) {
            self.problem(e);
        }
    }

    /// Stops playback and empties the player bar. The position is kept.
    pub(crate) fn close_player(&mut self) {
        self.note_heard();
        self.save_position();
        if let Some(s) = &mut self.session {
            s.now = None;
        }
        self.sleep = None;
        self.audio.send(Order::Close);
        self.show_controls(false);
    }

    /// Hooks up the media keys, headset buttons and the Windows media overlay.
    pub(crate) fn attach_controls(&mut self, window: u64) -> Task<Message> {
        let (tx, rx) = mpsc::unbounded();
        let config = PlatformConfig {
            display_name: "SubCast",
            dbus_name: "subcast",
            hwnd: Some(window as usize as *mut c_void),
        };
        let controls = MediaControls::new(config).and_then(|mut c| {
            c.attach(move |event| {
                // Fails only while the app is closing.
                let _ = tx.unbounded_send(event);
            })?;
            Ok(c)
        });
        match controls {
            Ok(c) => self.controls = Some(c),
            Err(e) => self.problem(format!("Media keys will not work. {e:?}")),
        }
        self.show_controls(true);
        Task::stream(rx).then(|event| match media_key(&event) {
            Some(control) => Task::done(Message::Ui(Event::Control(control))),
            None => Task::none(),
        })
    }

    /// Tells Windows what is playing. A failure only affects the overlay, so it is ignored.
    fn show_controls(&mut self, with_names: bool) {
        let Some(controls) = &mut self.controls else {
            return;
        };
        let Some(now) = self.session.as_ref().and_then(|s| s.now.as_ref()) else {
            let _ = controls.set_playback(MediaPlayback::Stopped);
            return;
        };
        if with_names {
            let _ = controls.set_metadata(MediaMetadata {
                title: Some(&now.title),
                artist: Some(&now.podcast),
                duration: (now.duration > 0.0).then(|| Duration::from_secs_f64(now.duration)),
                ..Default::default()
            });
        }
        let progress = Some(MediaPosition(Duration::from_secs_f64(now.position)));
        let _ = controls.set_playback(if now.playing {
            MediaPlayback::Playing { progress }
        } else {
            MediaPlayback::Paused { progress }
        });
    }
}

/// Next and previous stay inside the episode, as in other podcast apps.
fn media_key(event: &MediaControlEvent) -> Option<Control> {
    use MediaControlEvent as E;
    Some(match event {
        E::Play => Control::Play,
        E::Pause | E::Stop => Control::Pause,
        E::Toggle => Control::Toggle,
        E::Next => Control::Key(true),
        E::Previous => Control::Key(false),
        E::Seek(SeekDirection::Forward) => Control::Jump(true),
        E::Seek(SeekDirection::Backward) => Control::Jump(false),
        E::SeekBy(SeekDirection::Forward, by) => Control::Skip(by.as_secs_f64()),
        E::SeekBy(SeekDirection::Backward, by) => Control::Skip(-by.as_secs_f64()),
        E::SetPosition(MediaPosition(to)) => Control::SeekTo(to.as_secs_f64()),
        _ => return None,
    })
}
