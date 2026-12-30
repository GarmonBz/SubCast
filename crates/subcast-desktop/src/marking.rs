//! Marking the ads that the server missed, right on the waveform of the player. The app outlines
//! stretches that may be ads. A click makes a mark of one, and the listener can add others.

use std::{path::PathBuf, time::Duration};

use iced::{
    Alignment::Center,
    Length::Fill,
    Task,
    widget::{button, column, container, row, space, svg, text, text_input},
};
use minuspod_core::{
    EpisodeKey, Error, LONGEST_AD, Result, SHORTEST_AD, Settled, Spectrum, Spot, Spots, Wave,
    ad_spots, close_up, close_view, spectrum_near, wait_until_cut,
};

use crate::{
    app::{App, Event, Message, Notice},
    format,
    playback::{Control, Now},
    shape::CloseUp,
    theme::{self, *},
    view::{El, b, icon, icon_btn, t},
};

/// How often to look whether a passage is over that is played to hear the edges.
pub const LOOK_EVERY: Duration = Duration::from_millis(40);
/// How much is heard before a mark and after it.
const BESIDE: f64 = 4.0;
/// How far one press moves an end.
const STEP: f64 = 0.5;
const SPONSOR: &str = "sponsor-of-the-mark";

/// Set while the listener marks ads.
pub struct Marking {
    pub key: EpisodeKey,
    /// None until the server has answered.
    pub spots: Option<Spots>,
    /// In order.
    pub marks: Vec<Spot>,
    pub chosen: Option<usize>,
    hearing: Option<Hearing>,
    /// The surroundings of the chosen mark.
    pub close: Option<CloseUp>,
    /// The server is being told.
    busy: bool,
}

/// The passages that are still to be played, the one that plays first, and how it was before.
struct Hearing {
    left: Vec<(f64, f64)>,
    back: f64,
    playing: bool,
}

#[derive(Debug, Clone)]
pub enum MarkEvent {
    Open,
    Found(EpisodeKey, Result<Spots>),
    /// The outline with this number is an ad.
    Take(usize),
    /// Another ad, where the player is.
    Here,
    Choose(usize),
    /// The start or the end of this mark is being dragged.
    Drag(usize, bool, f64),
    /// It is let go. A sentence within this many seconds holds it.
    Drop(usize, bool, f64),
    Nudge(bool, f64),
    Sponsor(String),
    Remove,
    Hear,
    Cancel,
    Cut,
    /// How this part of the episode sounds.
    Near(EpisodeKey, (f64, f64), Result<Option<Wave>>),
    /// The same, but its tones.
    Tones(EpisodeKey, (f64, f64), Result<Option<Spectrum>>),
    Told(EpisodeKey, Vec<Spot>, f64, Result<Option<Error>>),
    /// The server is done with cutting the episode again. It was this long before.
    Gone(EpisodeKey, Vec<Spot>, f64, Result<f64>),
}

fn ui(e: MarkEvent) -> Message {
    Message::Ui(Event::Marking(e))
}

impl Marking {
    fn new(key: EpisodeKey) -> Self {
        Self {
            key,
            spots: None,
            marks: Vec::new(),
            chosen: None,
            hearing: None,
            close: None,
            busy: false,
        }
    }

    pub fn hears(&self) -> bool {
        self.hearing.is_some()
    }

    /// The outlines that are not marked yet, with their numbers.
    pub fn offers(&self) -> impl Iterator<Item = (usize, &Spot)> {
        let all = self.spots.iter().flat_map(|s| &s.all).enumerate();
        all.filter(|(_, s)| self.marks.iter().all(|m| clear(m, s)))
    }

    /// Puts a mark in its place and chooses it. What another one covers is left to that one.
    fn add(&mut self, mut spot: Spot) {
        for m in &self.marks {
            if m.start <= spot.start && m.end > spot.start {
                spot.start = m.end;
            } else if m.start > spot.start && m.start < spot.end {
                spot.end = m.start;
            }
        }
        if spot.end - spot.start < SHORTEST_AD {
            // There is one already.
            let same = |m: &Spot| m.start <= spot.start && spot.start <= m.end;
            self.chosen = self.marks.iter().position(same).or(self.chosen);
            return;
        }
        let at = self.marks.partition_point(|m| m.start < spot.start);
        self.marks.insert(at, spot);
        self.chosen = Some(at);
    }

    /// Moves one end, but not over the other one or into the next mark.
    fn shift(&mut self, i: usize, start: bool, to: f64, length: f64) {
        let before = i.checked_sub(1).map_or(0.0, |b| self.marks[b].end);
        let after = self.marks.get(i + 1).map_or(length, |m| m.start);
        let Some(m) = self.marks.get_mut(i) else {
            return;
        };
        if start {
            m.start = to
                .max(m.end - LONGEST_AD)
                .min(m.end - SHORTEST_AD)
                .max(before);
        } else {
            m.end = to
                .min(m.start + LONGEST_AD)
                .max(m.start + SHORTEST_AD)
                .min(after);
        }
        self.chosen = Some(i);
    }
}

fn clear(a: &Spot, b: &Spot) -> bool {
    a.end <= b.start || a.start >= b.end
}

/// Whether the server can be told of ads in what is playing.
pub fn can_mark(now: &Now) -> bool {
    now.early.is_none() && now.duration > 0.0 && now.key.slug != minuspod_core::FILES
}

impl App {
    fn marked(&mut self) -> Option<(&mut Marking, &Now)> {
        let s = self.session.as_mut()?;
        s.marking.as_mut().zip(s.now.as_ref())
    }

    /// The listener used the player, so it does not go back by itself.
    pub(crate) fn stop_hearing(&mut self) {
        if let Some((m, _)) = self.marked() {
            m.hearing = None;
        }
    }

    pub(crate) fn marking(&mut self, event: MarkEvent) -> Task<Message> {
        if let MarkEvent::Near(key, view, sound) = event {
            // Without it, the ends can still be moved.
            if let Some((m, _)) = self.marked()
                && m.key == key
                && let Some(close) = m.close.as_mut().filter(|c| c.view == view)
            {
                close.sounds(sound.ok().flatten());
            }
            return Task::none();
        }
        if let MarkEvent::Tones(key, view, tones) = event {
            if let Some((m, _)) = self.marked()
                && m.key == key
                && let Some(close) = m.close.as_mut().filter(|c| c.view == view)
            {
                close.hold(tones.ok().flatten());
            }
            return Task::none();
        }
        // The picture must not move under the mouse.
        let still = matches!(event, MarkEvent::Drag(..));
        let task = self.mark(event);
        if still {
            return task;
        }
        Task::batch([task, self.look_closer()])
    }

    /// Finds out how the surroundings of the chosen mark sound.
    fn look_closer(&mut self) -> Task<Message> {
        let Some((m, now)) = self.marked() else {
            return Task::none();
        };
        let Some(spot) = m.chosen.and_then(|i| m.marks.get(i)) else {
            m.close = None;
            return Task::none();
        };
        let (key, length) = (m.key.clone(), now.duration);
        let old = m.close.as_ref().map(|c| c.view);
        let view = close_view((spot.start, spot.end), length, old);
        if old == Some(view) {
            return Task::none();
        }
        m.close = Some(CloseUp::new(view));
        let file = self.what_plays(&key);
        let sound = self.call(move |c| async move {
            let sound = close_up(&c, &key, file, length, view).await;
            Event::Marking(MarkEvent::Near(key, view, sound))
        });
        Task::batch([sound, self.look_at_tones()])
    }

    /// The copy on this PC if that is what plays.
    fn what_plays(&self, key: &EpisodeKey) -> Option<PathBuf> {
        let s = self.session.as_ref()?;
        s.now.as_ref().filter(|n| n.local)?;
        let copy = s.downloads.iter().find(|d| d.key == *key);
        copy.map(|d| d.path.clone())
    }

    /// Finds out which tones there are around the chosen mark, if they are to be shown.
    pub(crate) fn look_at_tones(&mut self) -> Task<Message> {
        if !self.prefs.spectrum {
            return Task::none();
        }
        let Some((m, now)) = self.marked() else {
            return Task::none();
        };
        let (key, length) = (m.key.clone(), now.duration);
        let Some(close) = &mut m.close else {
            return Task::none();
        };
        if !close.wants_tones() {
            return Task::none();
        }
        let view = close.view;
        let file = self.what_plays(&key);
        self.call(move |c| async move {
            let tones = spectrum_near(&c, &key, file, length, view).await;
            Event::Marking(MarkEvent::Tones(key, view, tones))
        })
    }

    fn mark(&mut self, event: MarkEvent) -> Task<Message> {
        if let MarkEvent::Open = event {
            return self.open_marking();
        }
        if let MarkEvent::Told(key, ads, length, result) = event {
            return self.told(&key, ads, length, result);
        }
        if let MarkEvent::Gone(key, ads, before, result) = event {
            return self.gone(key, &ads, before, result);
        }
        let Some((m, now)) = self.marked() else {
            return Task::none();
        };
        let (at, length) = (now.position, now.duration);
        if m.busy {
            return Task::none();
        }
        match event {
            MarkEvent::Found(key, result) if key == m.key => match result {
                Ok(spots) => m.spots = Some(spots),
                Err(e) => {
                    // They can still be marked by hand.
                    m.spots = Some(Spots::default());
                    self.problem(e);
                }
            },
            MarkEvent::Take(i) => {
                let spot = m.spots.as_ref().and_then(|s| s.all.get(i)).cloned();
                if let Some(spot) = spot {
                    m.add(spot);
                }
            }
            MarkEvent::Here => {
                let spot = m.spots.as_ref().map(|s| s.guess(at, length));
                m.add(spot.unwrap_or_else(|| Spots::default().guess(at, length)));
            }
            MarkEvent::Choose(i) if i < m.marks.len() => m.chosen = Some(i),
            MarkEvent::Drag(i, start, to) => m.shift(i, start, to, length),
            MarkEvent::Drop(i, start, reach) => {
                let end = m.marks.get(i).map(|s| if start { s.start } else { s.end });
                if let (Some(end), Some(spots)) = (end, &m.spots) {
                    let to = spots.snap(end, start, reach);
                    m.shift(i, start, to, length);
                }
            }
            MarkEvent::Nudge(start, by) => {
                if let Some(i) = m.chosen
                    && let Some(s) = m.marks.get(i)
                {
                    let from = if start { s.start } else { s.end };
                    m.shift(i, start, from + by, length);
                }
            }
            MarkEvent::Sponsor(name) => {
                if let Some(s) = m.chosen.and_then(|i| m.marks.get_mut(i)) {
                    s.sponsor = name;
                }
            }
            MarkEvent::Remove => {
                if let Some(i) = m.chosen.take().filter(|i| *i < m.marks.len()) {
                    m.marks.remove(i);
                    m.chosen = i.checked_sub(1).or((!m.marks.is_empty()).then_some(0));
                }
            }
            MarkEvent::Hear => return self.hear(),
            MarkEvent::Cancel => {
                self.end_hearing();
                if let Some(s) = &mut self.session {
                    s.marking = None;
                }
            }
            MarkEvent::Cut => return self.cut_marks(),
            _ => {}
        }
        Task::none()
    }

    fn open_marking(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let Some(now) = s.now.as_ref().filter(|n| can_mark(n)) else {
            return Task::none();
        };
        if s.marking.is_some() {
            return self.marking(MarkEvent::Cancel);
        }
        let key = now.key.clone();
        s.popup = None;
        s.marking = Some(Marking::new(key.clone()));
        let Some(store) = self.store.clone() else {
            return Task::none();
        };
        self.call(move |c| async move {
            let found = ad_spots(&c, &store, &key).await;
            Event::Marking(MarkEvent::Found(key, found))
        })
    }

    /// Plays what comes before the chosen mark and then what comes after it, as it will be once the
    /// ad is gone.
    fn hear(&mut self) -> Task<Message> {
        if self.marked().is_some_and(|(m, _)| m.hears()) {
            self.end_hearing();
            return Task::none();
        }
        let Some((m, now)) = self.marked() else {
            return Task::none();
        };
        let Some(spot) = m.chosen.and_then(|i| m.marks.get(i)) else {
            return Task::none();
        };
        let mut left = vec![
            ((spot.start - BESIDE).max(0.0), spot.start),
            (spot.end, (spot.end + BESIDE).min(now.duration - 1.0)),
        ];
        left.retain(|(from, to)| to - from > 0.2);
        let Some((from, _)) = left.first().copied() else {
            return Task::none();
        };
        m.hearing = Some(Hearing {
            left,
            back: now.position,
            playing: now.playing,
        });
        self.go_to(from);
        // Without going back a little, as playing after a pause does.
        self.control(Control::Resume)
    }

    fn go_to(&mut self, at: f64) {
        let _ = self.control(Control::SeekTo(at));
    }

    /// Goes back to where the listener was.
    fn end_hearing(&mut self) {
        let Some(h) = self.marked().and_then(|(m, _)| m.hearing.take()) else {
            return;
        };
        if !h.playing {
            let _ = self.control(Control::Pause);
        }
        self.go_to(h.back);
    }

    /// Goes on with the next passage when one is over.
    pub(crate) fn follow_hearing(&mut self) {
        let Some((m, now)) = self.marked() else {
            return;
        };
        let Some(h) = &mut m.hearing else { return };
        let Some((from, to)) = h.left.first().copied() else {
            return;
        };
        if !now.settled() || (now.playing && now.position < to && now.position >= from - 1.0) {
            return;
        }
        h.left.remove(0);
        match h.left.first().copied().filter(|_| now.playing) {
            Some((next, _)) => self.go_to(next),
            None => self.end_hearing(),
        }
    }

    fn cut_marks(&mut self) -> Task<Message> {
        self.end_hearing();
        let Some((m, now)) = self.marked() else {
            return Task::none();
        };
        if m.marks.is_empty() {
            return Task::none();
        }
        if let Some(i) = m.marks.iter().position(|s| s.sponsor.trim().is_empty()) {
            m.chosen = Some(i);
            self.notice = Some(Notice::done(
                "Name the sponsor. The server uses it to find its ads next time.",
            ));
            return iced::widget::operation::focus(SPONSOR);
        }
        m.busy = true;
        let (key, marks, length) = (m.key.clone(), m.marks.clone(), now.duration);
        self.call(move |c| async move {
            let told = c.mark_ads(&key, &marks, length).await;
            Event::Marking(MarkEvent::Told(key, marks, length, told))
        })
    }

    /// Goes over to the new audio, at the same words.
    fn gone(
        &mut self,
        key: EpisodeKey,
        ads: &[Spot],
        before: f64,
        result: Result<f64>,
    ) -> Task<Message> {
        let after = match result {
            Ok(after) => after,
            Err(e) => {
                self.problem(e);
                return Task::none();
            }
        };
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        // A copy on this PC stays as it is.
        let now = now.filter(|n| n.key == key && !n.local);
        if now.is_some_and(|n| (n.duration - after).abs() <= 1.0) {
            // It was noticed before.
            return Task::none();
        }
        let now = now.map(|n| n.playing);
        if now.is_some() {
            self.save_position();
        }
        let (Some(s), Some(store)) = (&mut self.session, &self.store) else {
            return Task::none();
        };
        if s.downloads.iter().any(|d| d.key == key) {
            return Task::none();
        }
        let moved = store.move_after_cut(s.client.address(), &key, ads, (before, after));
        let moved = moved.ok().flatten();
        if let Some(play) = now {
            return self.settled(key, play, Ok(Settled::Finished(moved)));
        }
        if let Some(moved) = moved {
            s.listened.insert(key.clone(), moved);
            s.sync.wanted = true;
        }
        s.shapes.forget(&key);
        s.waves_asked.remove(&key);
        self.fetch_waves()
    }

    fn told(
        &mut self,
        key: &EpisodeKey,
        marks: Vec<Spot>,
        length: f64,
        r: Result<Option<Error>>,
    ) -> Task<Message> {
        let marking = self.session.as_mut().map(|s| &mut s.marking);
        let marking = marking.filter(|m| m.as_ref().is_some_and(|m| m.key == *key));
        let ads = format::count(marks.len(), "ad");
        let mut wait = Task::none();
        match r {
            Err(e) => {
                if let Some(Some(m)) = marking {
                    m.busy = false;
                }
                self.problem(e);
                return Task::none();
            }
            Ok(problem) => {
                if let Some(m) = marking {
                    *m = None;
                }
                if problem.is_none() {
                    let key = key.clone();
                    wait = self.call(move |c| async move {
                        let done = wait_until_cut(&c, &key, length).await;
                        Event::Marking(MarkEvent::Gone(key, marks, length, done))
                    });
                }
                self.notice = Some(match problem {
                    None => Notice::done(format!(
                        "{ads} noted. The server is cutting the episode again."
                    )),
                    Some(e) => Notice::problem(format!(
                        "{ads} noted, but the episode could not be cut again. {e}"
                    )),
                });
            }
        }
        Task::batch([wait, self.count_recuts(), self.event(Event::Poll)])
    }
}

fn small<'a>(label: String, kind: Kind, on: Option<Message>) -> El<'a> {
    button(text(label).size(13).font(BOLD))
        .padding([7, 11])
        .style(theme::btn(kind))
        .on_press_maybe(on)
        .into()
}

/// What takes the place of the buttons below the waveform.
pub fn controls<'a>(m: &'a Marking, toggle: El<'a>) -> El<'a> {
    let free = |e: MarkEvent| (!m.busy).then(|| ui(e));
    let offers = m.offers().count();
    let chosen = m.chosen.and_then(|i| Some((i, m.marks.get(i)?)));
    let middle: El = match (chosen, &m.spots) {
        (Some((i, spot)), _) => {
            let end = |name, start: bool, at: f64| {
                let by = |sign: &str, by| {
                    button(b(sign.to_owned(), 14))
                        .padding([1, 8])
                        .style(theme::btn(Kind::Secondary))
                        .on_press_maybe(free(MarkEvent::Nudge(start, by)))
                };
                column![
                    t(name, 11, TEXT2),
                    row![
                        by("\u{2212}", -STEP),
                        b(crate::review::exact(at), 13),
                        by("+", STEP)
                    ]
                    .spacing(6)
                    .align_y(Center)
                ]
                .spacing(3)
            };
            let sponsor = text_input("Sponsor", &spot.sponsor)
                .id(SPONSOR)
                .on_input(|name| ui(MarkEvent::Sponsor(name)))
                .padding([7, 10])
                .size(13);
            let which = format!("Ad {} of {}", i + 1, m.marks.len());
            let long = format::duration(spot.end - spot.start);
            row![
                column![b(which, 13), t(format!("{long} long"), 11, TEXT2)].spacing(3),
                end("Begins", true, spot.start),
                end("Ends", false, spot.end),
                sponsor,
                icon_btn(
                    icon!("trash", 18, TEXT2),
                    "No ad after all",
                    Event::Marking(MarkEvent::Remove)
                )
            ]
            .spacing(12)
            .align_y(Center)
            .into()
        }
        (None, None) => t("Looking for stretches that sound like ads", 13, TEXT2).into(),
        (None, Some(_)) => {
            let found = match offers {
                0 => "Nothing stands out. Play the ad, then press Mark here.",
                1 => "1 stretch sounds like an ad. Click it if it is one, or press Mark here.",
                _ => "These stretches sound like ads. Click those that are, or press Mark here.",
            };
            t(found, 13, TEXT2).into()
        }
    };
    let hear = if m.hears() { "Stop" } else { "Hear the edges" };
    let cut = match m.marks.len() {
        _ if m.busy => "Telling the server".into(),
        0 => "Cut".into(),
        n => format!("Cut {}", format::count(n, "ad")),
    };
    let marked = !m.marks.is_empty();
    let hears = (chosen.is_some() && !m.busy).then(|| ui(MarkEvent::Hear));
    let buttons = row![
        small("Mark here".into(), Kind::Secondary, free(MarkEvent::Here)),
        chosen.map(|_| small(hear.into(), Kind::Secondary, hears)),
        small("Cancel".into(), Kind::Secondary, free(MarkEvent::Cancel)),
        small(cut, Kind::Primary, free(MarkEvent::Cut).filter(|_| marked)),
    ];
    row![
        toggle,
        container(middle).width(Fill),
        space().width(0),
        buttons.spacing(7).align_y(Center)
    ]
    .spacing(12)
    .align_y(Center)
    .into()
}
