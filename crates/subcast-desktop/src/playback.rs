//! What is playing: the player bar's state, saved positions and the Windows media controls.

use std::{
    ffi::c_void,
    sync::Arc,
    time::{Duration, Instant},
};

use iced::{Task, futures::channel::mpsc};
use minuspod_core::{
    Chapter, Early, EarlyState, EpisodeKey, Error, FILES, Listened, Passage, Settled,
    look_at_version, passages, rewind_after, settle_early,
};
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
/// After such a pause the server may have cut the episode again.
const LOOK_AGAIN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    Toggle,
    Play,
    /// Without going back a little first.
    Resume,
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
    /// Whether each of them plays.
    pub(crate) plays: Vec<bool>,
    /// A chapter that does not play, but the listener went to it.
    pub(crate) wanted: Option<usize>,
    pub passages: Vec<Passage>,
    /// The server is still at work on it. This is how far it is.
    pub early: Option<EarlyState>,
    /// What the feed says about the length. 0 if nothing.
    pub told: f64,
    /// Seconds of the preview whose shape is drawn.
    pub drawn: f64,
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
    /// When it was last known to be what the server has. None if that was never asked.
    looked: Option<Instant>,
    /// Whether the other devices were told that it plays here.
    told_others: bool,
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

    /// Whether the last order was carried out.
    pub fn settled(&self) -> bool {
        self.settled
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
            (true, _) => starts((i + 1..self.chapters.len()).find(|n| self.plays(*n))?),
            (false, true) => starts(i),
            (false, false) => starts((0..i).rev().find(|n| self.plays(*n)).unwrap_or(i)),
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

    /// Whether the last seconds, which are to be left out, have just begun. Who jumps into them wants to
    /// hear them.
    fn reaches_outro(&self, before: f64, last: u32) -> bool {
        let last = f64::from(last);
        let start = self.duration - last;
        last > 0.0
            && self.early.is_none()
            && self.duration > last * 2.0
            && before < start
            && self.position >= start
            && self.position - before < 5.0
    }

    pub fn needs_updates(&self) -> bool {
        let grows = |e: &EarlyState| !e.complete && e.error.is_none();
        self.playing || !self.settled || self.early.as_ref().is_some_and(grows)
    }
}

/// Seconds before the end of the sleep timer in which the sound gets quieter.
const FADE: f64 = 10.0;

impl App {
    /// Plays an episode from this PC if it is there, and else from the server.
    pub(crate) fn play(&mut self, key: EpisodeKey) -> Task<Message> {
        self.open_episode(key, true)
    }

    /// One that was heard early may be finished by now, which takes a question to the server.
    fn open_episode(&mut self, key: EpisodeKey, play: bool) -> Task<Message> {
        if let (Some(s), Some(store)) = (&self.session, &self.store)
            && (store.was_heard_early(s.client.address(), &key)
                || s.early.as_ref().is_some_and(|e| e.0 == key))
        {
            let store = store.clone();
            return self.call(move |client| async move {
                let settled = settle_early(&client, &store, &key).await;
                Event::Settled(key, play, settled)
            });
        }
        let begun = self.session.as_ref().is_some_and(|s| {
            let l = s.listened.get(&key);
            l.is_some_and(|l| !l.finished && l.position > 0.0)
                && key.slug != FILES
                && !s.downloads.iter().any(|d| d.key == key)
        });
        if play && begun {
            return self.look(key);
        }
        self.load(key, play)
    }

    /// Asks whether the server has cut an episode again, before it is played on.
    fn look(&self, key: EpisodeKey) -> Task<Message> {
        let store = self.store.clone();
        self.call(move |client| async move {
            if let Some(store) = store {
                look_at_version(&client, &store, &key, None).await;
            }
            Event::Looked(key)
        })
    }

    /// Plays an episode now that it is known how the server cut it.
    pub(crate) fn looked(&mut self, key: EpisodeKey) -> Task<Message> {
        self.reload_bookmarks();
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        if !now.is_some_and(|n| n.key == key && !n.local && n.early.is_none()) {
            return self.load(key, true);
        }
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let length = s
            .listened
            .get(&key)
            .filter(|l| !l.finished)
            .map(|l| l.duration);
        if let Some(now) = &mut s.now {
            now.looked = Some(Instant::now());
            // Another device may have brought the new place already. The sound is still the old one.
            if length.is_some_and(|l| (l - now.duration).abs() > 1.0) {
                return self.load_new_cut(key, true);
            }
        }
        if self.keep_place(&key) {
            return self.load_new_cut(key, true);
        }
        self.control(Control::Play)
    }

    /// Remembers how the server cut an episode that has just been downloaded.
    pub(crate) fn look_at_copy(&self, key: EpisodeKey, bytes: u64) -> Task<Message> {
        let store = self.store.clone();
        self.call(move |client| async move {
            if let Some(store) = store {
                look_at_version(&client, &store, &key, Some(bytes)).await;
            }
            Event::HasCopy(key)
        })
    }

    /// Goes over to the same words if what plays here is another cut than the position is for.
    pub(crate) fn follow_cut(&mut self, key: &EpisodeKey) -> Task<Message> {
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        let now = now.filter(|n| n.key == *key && n.early.is_none());
        let Some(playing) = now.map(|n| n.playing) else {
            return Task::none();
        };
        self.save_position();
        // What plays from the server goes on that way. The copy is for the next time.
        let s = self.session.as_ref();
        let copy = s.is_some_and(|s| s.downloads.iter().any(|d| d.key == *key));
        let streams = s.is_some_and(|s| s.now.as_ref().is_some_and(|n| !n.local));
        if !(copy && streams && playing) && self.keep_place(key) {
            return self.load_new_cut(key.clone(), playing);
        }
        Task::none()
    }

    /// Notes how the server cut an episode, and goes over to that if it plays from there.
    pub(crate) fn note_version(&mut self, key: &EpisodeKey) -> Task<Message> {
        let (Some(s), Some(store)) = (&self.session, &self.store) else {
            return Task::none();
        };
        let version = s.details.get(key).and_then(|d| d.version.as_ref());
        let Some(version) = version else {
            return Task::none();
        };
        if let Err(e) = store.note_version(s.client.address(), key, version) {
            self.problem(e);
            return Task::none();
        }
        self.reload_bookmarks();
        self.follow_cut(key)
    }

    fn load_new_cut(&mut self, key: EpisodeKey, play: bool) -> Task<Message> {
        if let Some(s) = &mut self.session {
            s.shapes.forget(&key);
            s.waves_asked.remove(&key);
        }
        self.load_as(key, play, false)
    }

    /// Moves the saved position to the same words if it belongs to another cut of the episode than
    /// what is played here.
    fn keep_place(&mut self, key: &EpisodeKey) -> bool {
        let (Some(s), Some(store)) = (&mut self.session, &self.store) else {
            return false;
        };
        match store.keep_place(s.client.address(), key) {
            Ok(Some(moved)) => {
                s.listened.insert(key.clone(), moved);
                s.sync.wanted = true;
                if let Some(now) = s.now.as_mut().filter(|n| n.key == *key) {
                    // Where the old sound is does not count any more.
                    now.saved_at = now.position;
                }
                true
            }
            Ok(None) => false,
            Err(e) => {
                self.problem(e);
                false
            }
        }
    }

    pub(crate) fn settled(
        &mut self,
        key: EpisodeKey,
        play: bool,
        settled: Result<Settled, Error>,
    ) -> Task<Message> {
        self.reload_bookmarks();
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        match settled {
            Ok(Settled::Finished(moved)) => {
                if let Some(moved) = moved {
                    s.listened.insert(key.clone(), moved);
                    s.sync.wanted = true;
                    if let Some(now) = s.now.as_mut().filter(|n| n.key == key) {
                        now.saved_at = now.position;
                    }
                }
                s.early.take_if(|e| e.0 == key);
                // It is another audio now.
                s.shapes.forget(&key);
                s.waves_asked.remove(&key);
                self.load_as(key, play, false)
            }
            Ok(Settled::NotYet) => self.load_as(key, play, true),
            // The place is hardly off, and playing tells what is wrong.
            Err(_) => self.load(key, play),
        }
    }

    pub(crate) fn load_early_rules(&self) -> Task<Message> {
        self.call(|c| async move { Event::EarlyRules(c.early_rules().await) })
    }

    /// Puts the episode from last time back in the player bar, paused.
    pub(crate) fn restore_last_played(&mut self) -> Task<Message> {
        self.load_lists();
        // Only what another device starts from now on takes its place.
        if let (Some(s), Some(db)) = (&mut self.session, &self.store) {
            s.handed = db.playing(s.client.address()).unwrap_or_default();
        }
        let last = self.session.as_ref().and_then(|s| s.unfinished.first());
        match last.cloned() {
            Some(key) => self.open_episode(key, false),
            None => Task::none(),
        }
    }

    /// Tells the other devices what has just started here, so that they can go on with it.
    fn tell_others(&mut self) {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        let Some(now) = &s.now else { return };
        let server = s.client.address();
        let told = db.set_playing(server, &now.key).and_then(|news| {
            s.handed = db.playing(server)?;
            Ok(news)
        });
        match told {
            Ok(news) => s.sync.wanted |= news,
            Err(e) => self.problem(e),
        }
    }

    /// Puts the episode that another device has started into the player bar, paused, to go on with it
    /// here. What plays here right now is never replaced.
    pub(crate) fn take_over(&mut self) -> Task<Message> {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return Task::none();
        };
        let Ok(Some(key)) = db.playing(s.client.address()) else {
            return Task::none();
        };
        // One that was heard before may only be reported as unfinished again a little later.
        let done = s.listened.get(&key).is_some_and(|l| l.finished);
        if s.handed.as_ref() == Some(&key) || s.marking.is_some() || done {
            return Task::none();
        }
        s.handed = Some(key.clone());
        if s.now.as_ref().is_some_and(|n| n.playing || n.key == key) {
            return Task::none();
        }
        self.open_episode(key, false)
    }

    fn load(&mut self, key: EpisodeKey, play: bool) -> Task<Message> {
        let early = self.session.as_ref().is_some_and(|s| s.is_early(&key));
        self.load_as(key, play, early)
    }

    /// `early` is for one that the server is not done with.
    fn load_as(&mut self, key: EpisodeKey, play: bool, early: bool) -> Task<Message> {
        self.note_heard();
        self.save_position();
        if !early {
            self.keep_place(&key);
        }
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
        let early = early && !local;
        if early {
            // The server only starts when it is to be played.
            let known = s.early.as_ref().is_some_and(|e| e.0 == key);
            if play && !known {
                let dir = std::env::temp_dir().join("SubCast");
                s.early = match Early::open(&s.client, &key, &dir) {
                    Ok(early) => Some((key.clone(), Arc::new(early))),
                    Err(e) => {
                        self.problem(e.to_string());
                        return Task::none();
                    }
                };
            }
            // Its shape comes with it.
            s.waves_asked.insert(key.clone());
        } else {
            s.early = None;
        }
        let media = match (saved, &s.early) {
            (Some(d), _) => Media::File(d.path.clone()),
            (None, Some((_, preview))) if early => Media::Early(preview.clone()),
            (None, _) => Media::Server(s.client.clone(), key.clone()),
        };
        let listened = s.listened.get(&key).copied().unwrap_or_default();
        let first = f64::from(s.own(&key.slug).first);
        let known = listened
            .duration
            .max(info.as_ref().and_then(|i| i.duration).unwrap_or(0.0));
        let position =
            if listened.position <= 0.0 && !early && (known <= 0.0 || first * 2.0 < known) {
                // The intro, which is not progress.
                first
            } else if play {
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
        let told = info.and_then(|i| i.duration).unwrap_or(0.0);
        let duration = match listened.duration {
            known if known > 0.0 => known,
            _ => told,
        };
        s.reading = None;
        s.marking = None;
        s.now = Some(Now {
            title,
            podcast,
            position,
            duration,
            playing: play,
            waiting: play,
            local,
            early: early.then(EarlyState::default),
            told,
            drawn: 0.0,
            chapters: Vec::new(),
            plays: Vec::new(),
            wanted: None,
            passages: Vec::new(),
            queued: play,
            drag: None,
            order,
            settled: false,
            saved_at: position,
            clock: None,
            heard: (0.0, 0.0, 0.0),
            looked: play.then(Instant::now),
            told_others: false,
            key,
        });
        self.apply_effects();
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
        let pictures = self.fetch_chapter_pictures();
        Task::batch([show, episode, pictures, self.fetch_listed_covers()])
    }

    /// Takes over what became known about the episode that is playing.
    pub(crate) fn refresh_now(&mut self) {
        let Some(s) = &mut self.session else { return };
        let Some(d) = s.now.as_ref().and_then(|n| s.details_of(&n.key)) else {
            return;
        };
        let Some(now) = &mut s.now else { return };
        // Those times are for the finished version.
        if now.early.is_some() {
            return;
        }
        now.passages = passages(&d.segments);
        now.chapters = d.chapters;
        now.chapters
            .sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
        self.refresh_plays();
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
        let finished = now.is_some_and(|n| {
            let s = self.session.as_ref();
            s.is_some_and(|s| s.episode_of(&n.key).is_some_and(|e| e.is_ready()))
        });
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
            Control::Resume => Control::Play,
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
                let old = now.looked.is_none_or(|t| t.elapsed() > LOOK_AGAIN);
                let asks = !now.local && now.early.is_none() && now.key.slug != FILES;
                if play && old && asks {
                    let key = now.key.clone();
                    return self.look(key);
                }
                // Finished since, or it was a preview the last time that the app was open.
                if play && now.early.is_some() {
                    let key = now.key.clone();
                    let broken = now.early.as_ref().is_some_and(|e| e.error.is_some());
                    if finished || broken || s.early.is_none() {
                        self.save_position();
                        return self.open_episode(key, true);
                    }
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
            Control::Jump(_) | Control::Key(_) | Control::Resume => return Task::none(),
        };
        if let Some(to) = seek {
            // Stop just short of the end, so there is always something left to play.
            let end = match &now.early {
                Some(e) => e.ready - 1.0,
                None if now.duration > 0.0 => now.duration - 1.0,
                None => f64::MAX,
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
            // Going forward by some seconds is not going to a certain chapter.
            let on = matches!(control, Control::Skip(by) if by > 0.0);
            now.want((!on).then_some(to));
            now.order = self.audio.send(Order::Seek(now.position));
            now.settled = false;
            s.reading = None;
        }
        s.sync.wanted = true;
        self.save_position();
        self.show_controls(false);
        Task::none()
    }

    /// Takes over how far the preview is that is in the player.
    fn follow_early(&mut self) {
        let Some(s) = &mut self.session else { return };
        let (Some(now), Some((key, early))) = (&mut s.now, &s.early) else {
            return;
        };
        if now.early.is_none() || now.key != *key {
            return;
        }
        let state = early.state();
        now.duration = state.span(Some(now.told)).0;
        let measured = early.measured();
        // Drawing it is some work. A little more of a long episode is not worth that.
        let step = (now.duration / 400.0).max(2.0);
        let last = state.complete && measured > now.drawn;
        if (last || measured - now.drawn >= step)
            && let Some(wave) = early.wave(now.duration)
        {
            now.drawn = measured;
            s.shapes.insert(key.clone(), Some(wave));
        }
        now.early = Some(state);
    }

    pub(crate) fn follow_audio(&mut self) -> Task<Message> {
        self.follow_early();
        let state = self.audio.state();
        self.heard(state)
    }

    pub(crate) fn heard(&mut self, state: State) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let last = s.now.as_ref().map_or(0, |n| s.own(&n.key.slug).last);
        let marking = s.marking.is_some();
        let Some(now) = &mut s.now else {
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
        let starts = state.playing && !state.waiting && !now.told_others;
        now.told_others = state.playing && (starts || now.told_others);
        let real = now.listen(&state);
        let before = std::mem::replace(&mut now.position, state.position);
        now.duration = state.duration.unwrap_or(now.duration);
        let outro = state.playing && !jumped && now.reaches_outro(before, last);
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
        // Who looks for missed ads wants to hear everything.
        let goes_on = state.playing && !state.waiting && !state.ended && !due && !marking;
        let hop = goes_on.then(|| now.hop()).flatten();
        let ended = state.ended || outro || hop == Some(f64::INFINITY);
        if ended && !state.ended {
            self.audio.send(Order::Pause);
            now.playing = false;
        }
        let hop = hop.filter(|_| !ended);
        if let Some(to) = hop {
            if let Some(db) = &self.store {
                // Statistics are not worth a message.
                let _ = db.add_skipped(s.client.address(), &now.key, to - now.position);
            }
            now.position = to;
            now.order = self.audio.send(Order::Seek(to));
            now.settled = false;
            s.reading = None;
        }
        let changed = changed || hop.is_some();
        if matches!(self.sleep, Some(Sleep::After(_))) {
            self.apply_volume();
        }
        if let Some(key) = heard {
            self.unqueue(&key);
        }
        if starts {
            self.tell_others();
        }
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        if now.is_some_and(|n| n.heard.0 >= NOTE_EVERY || !n.playing || ended) {
            self.note_heard();
        }
        let Some(now) = self.session.as_mut().and_then(|s| s.now.as_mut()) else {
            return Task::none();
        };
        if ended {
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
        let server = s.client.address();
        let mut saved = store.save_listened(server, key, listened);
        if let Some((_, early)) = s.early.as_ref().filter(|e| e.0 == *key) {
            let noted = store.note_early(server, key, listened.position, &early.cuts());
            saved = saved.and(noted);
        }
        if let Err(e) = saved {
            self.problem(e);
        }
    }

    /// Stops playback and empties the player bar. The position is kept.
    pub(crate) fn close_player(&mut self) {
        self.note_heard();
        self.save_position();
        if let Some(s) = &mut self.session {
            (s.now, s.early, s.marking) = (None, None, None);
        }
        self.sleep = None;
        self.apply_effects();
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
