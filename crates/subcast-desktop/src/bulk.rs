//! Settings for all ticked podcasts at once, in a panel beside them.

use std::collections::{HashSet, VecDeque};

use iced::{
    Alignment::Center,
    Length::Fill,
    Task,
    widget::{column, row, space, svg},
};
use minuspod_core::{EpisodeKey, Error, Feed, FeedType, Mark, Mode};

use crate::{
    app::{App, Event, Message, Notice, Session},
    format,
    panel::{ARCHIVE, KEEP, Named, choice, framed, label, rule, setting},
    shows::{Archive, Effects, Here, Own},
    theme::{self, *},
    view::{El, b, icon, icon_btn, t},
};

/// How long to wait if the server wants less at once and does not say for how long.
const REST: u64 = 20;

#[derive(Default)]
pub struct Bulk {
    /// What was not sent yet.
    todo: VecDeque<(String, Mode)>,
    /// What the server is doing now.
    busy: Option<(String, Mode)>,
    /// How it was before the last change, to take it back.
    before: Before,
    done: Vec<String>,
    failed: Vec<(String, String)>,
    /// The change takes back the one before.
    returns: bool,
}

#[derive(Debug, Default)]
struct Before {
    modes: Vec<(String, Mode)>,
    own: Vec<(String, Own)>,
    /// What went to the archive because of the change.
    archived: Vec<EpisodeKey>,
}

/// One setting of the panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Notify(bool),
    Queue(bool),
    Download(u32),
    /// Whether they have their own sound. What it is at first comes with it.
    Apart(Option<Effects>),
    Speed(f32),
    Trim(bool),
    Boost(bool),
    Archive(Archive),
}

#[derive(Debug, Clone)]
pub enum BulkEvent {
    /// Both are for the ticked podcasts.
    Mode(Mode),
    Own(Change),
    /// For podcasts that are added from now on.
    New(Mode),
    Done(Result<(), Error>),
    /// The server had asked for a pause.
    GoOn,
    /// Podcasts came from a file. These were there before.
    Imported(HashSet<String>, Result<Vec<Feed>, Error>),
}

fn on(event: BulkEvent) -> Message {
    Message::Ui(Event::Bulk(event))
}

impl Change {
    fn apply(self, own: Own, usual: Effects) -> Own {
        let here = own.here;
        let e = own.effects.unwrap_or(usual);
        let sound = |e| Own {
            effects: Some(e),
            ..own
        };
        let new = |here| Own { here, ..own };
        match self {
            Self::Notify(notify) => new(Here { notify, ..here }),
            Self::Queue(queue) => new(Here { queue, ..here }),
            Self::Download(download) => new(Here { download, ..here }),
            // Those that have their own already keep it.
            Self::Apart(Some(_)) => sound(e),
            Self::Apart(None) => Own {
                effects: None,
                ..own
            },
            Self::Speed(speed) => sound(Effects { speed, ..e }),
            Self::Trim(trim) => sound(Effects { trim, ..e }),
            Self::Boost(boost) => sound(Effects { boost, ..e }),
            Self::Archive(archive) => Own { archive, ..own },
        }
    }
}

impl Bulk {
    pub fn can_undo(&self) -> bool {
        let b = &self.before;
        !(b.modes.is_empty() && b.own.is_empty())
    }

    pub fn forget(&mut self) {
        self.before = Before::default();
    }

    fn left(&self) -> usize {
        self.todo.len() + usize::from(self.busy.is_some())
    }
}

impl Session {
    /// The ticked podcasts of which the server does something. New releases are only a list.
    fn choosable(&self) -> Vec<&Feed> {
        let picked = |f: &&Feed| self.picked.contains(&f.slug);
        let all = self.feeds.iter().filter(picked);
        all.filter(|f| f.mode.is_some() && f.feed_type != FeedType::Recents)
            .collect()
    }

    /// As it will be once everything is sent.
    pub fn mode_of(&self, slug: &str) -> Option<Mode> {
        let sent = self.bulk.todo.iter().chain(&self.bulk.busy);
        let sent = sent.into_iter().find(|(s, _)| s == slug).map(|(_, m)| *m);
        sent.or_else(|| self.feeds.iter().find(|f| f.slug == slug)?.mode)
    }
}

impl App {
    pub(crate) fn bulk(&mut self, event: BulkEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        match event {
            BulkEvent::Mode(mode) => {
                let all = s.choosable().into_iter();
                let all = all.map(|f| (f.slug.clone(), mode)).collect();
                return self.set_modes(all, false);
            }
            BulkEvent::Own(change) => return self.change_own(change),
            BulkEvent::New(mode) => {
                self.prefs.new_mode = mode;
                self.keep_prefs();
            }
            BulkEvent::Done(result) => return self.mode_set(result),
            BulkEvent::GoOn => return self.next_mode(),
            BulkEvent::Imported(known, Ok(feeds)) => {
                let new = feeds.iter().filter(|f| !known.contains(&f.slug));
                let new = new.map(|f| (f.slug.clone(), self.prefs.new_mode));
                let new: Vec<_> = new.collect();
                let load = self.event(Event::Feeds(Ok(feeds)));
                return Task::batch([load, self.set_modes(new, false)]);
            }
            BulkEvent::Imported(_, Err(e)) => return self.event(Event::Feeds(Err(e))),
        }
        Task::none()
    }

    fn change_own(&mut self, change: Change) -> Task<Message> {
        let usual = self.usual_effects();
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let all = s.picked.iter().map(|slug| {
            let old = s.own(slug);
            (slug.clone(), old, change.apply(old, usual))
        });
        let all: Vec<_> = all.filter(|(_, old, new)| old != new).collect();
        if all.is_empty() {
            return Task::none();
        }
        s.forget_removed();
        let before = s.archived.clone();
        let n = format::count(all.len(), "podcast");
        let new = all.iter().map(|(slug, _, new)| (slug.clone(), *new));
        let task = self.set_owns(new.collect());
        if let Some(s) = &mut self.session {
            s.bulk.before = Before {
                own: all.into_iter().map(|(slug, old, _)| (slug, old)).collect(),
                archived: s.archived.difference(&before).cloned().collect(),
                modes: Vec::new(),
            };
        }
        self.notice = Some(Notice {
            undo: true,
            ..Notice::done(format!("Changed for {n}."))
        });
        task
    }

    /// Takes back the last change.
    pub(crate) fn undo_bulk(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let before = std::mem::take(&mut s.bulk.before);
        if before.own.is_empty() {
            return self.set_modes(before.modes, true);
        }
        let n = format::count(before.own.len(), "podcast");
        let task = self.set_owns(before.own);
        for key in &before.archived {
            self.set_mark(key, Mark::Archived, false);
        }
        self.show_released();
        self.notice = Some(Notice::done(format!("{n} set back as before.")));
        task
    }

    fn set_modes(&mut self, mut all: Vec<(String, Mode)>, returns: bool) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        all.retain(|(slug, mode)| s.mode_of(slug).is_some_and(|now| now != *mode));
        if all.is_empty() {
            if returns {
                self.notice = Some(Notice::done("Nothing was changed."));
            }
            return Task::none();
        }
        let old = all.iter();
        let old = old.filter_map(|(slug, _)| Some((slug.clone(), s.mode_of(slug)?)));
        let old: Vec<_> = old.collect();
        // Only one thing can be taken back at a time.
        s.forget_removed();
        let m = &mut s.bulk;
        if !returns {
            m.before.modes = old;
        }
        if m.left() == 0 {
            (m.done, m.failed) = Default::default();
        }
        m.returns = returns;
        m.todo
            .retain(|(slug, _)| !all.iter().any(|(s, _)| s == slug));
        m.done.retain(|slug| !all.iter().any(|(s, _)| s == slug));
        m.todo.extend(all);
        let (undo, n) = (m.can_undo(), format::count(m.left(), "podcast"));
        self.notice = Some(Notice {
            undo,
            ..Notice::done(format!("Changing {n} on your server."))
        });
        self.next_mode()
    }

    /// Sends one after the other, as the server counts requests.
    fn next_mode(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        if s.bulk.busy.is_some() {
            return Task::none();
        }
        let Some((slug, mode)) = s.bulk.todo.pop_front() else {
            return Task::none();
        };
        s.bulk.busy = Some((slug.clone(), mode));
        self.call(
            move |c| async move { Event::Bulk(BulkEvent::Done(c.set_mode(&slug, mode).await)) },
        )
    }

    fn mode_set(&mut self, result: Result<(), Error>) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let Some((slug, mode)) = s.bulk.busy.take() else {
            return Task::none();
        };
        match result {
            Ok(()) => {
                if let Some(f) = s.feeds.iter_mut().find(|f| f.slug == slug) {
                    f.mode = Some(mode);
                }
                // The podcast's own settings are read again when they are opened.
                s.server.answers.remove(&format!("feeds/{slug}"));
                if !s.bulk.todo.iter().any(|(s, _)| *s == slug) {
                    s.bulk.done.push(slug);
                }
            }
            Err(Error::RateLimited { retry_after_secs }) => {
                if !s.bulk.todo.iter().any(|(s, _)| *s == slug) {
                    s.bulk.todo.push_front((slug, mode));
                }
                let rest = retry_after_secs.unwrap_or(REST).clamp(1, 300);
                return self.call(move |_| async move {
                    tokio::time::sleep(std::time::Duration::from_secs(rest)).await;
                    Event::Bulk(BulkEvent::GoOn)
                });
            }
            Err(e @ (Error::Network(_) | Error::Unauthorized(_))) => {
                // The others would fail as well.
                s.bulk.todo.clear();
                let n = format::count(s.bulk.done.len(), "podcast");
                let undo = s.bulk.can_undo() && !s.bulk.done.is_empty();
                self.notice = Some(Notice {
                    undo,
                    ..Notice::problem(format!("Only {n} could be changed. {e}"))
                });
                return self.feeds_again();
            }
            Err(e) => {
                let why = match (&e, mode) {
                    (Error::Server { status: 400, .. }, Mode::CueOnly) => {
                        "It first needs a sound for the start of ads and one for the end.".into()
                    }
                    _ => e.to_string(),
                };
                s.bulk.failed.push((s.podcast_name(&slug).to_owned(), why));
            }
        }
        if s.bulk.left() > 0 {
            return self.next_mode();
        }
        let m = &s.bulk;
        let done = format::count(m.done.len(), "podcast");
        let undo = m.can_undo() && !m.done.is_empty();
        let notice = match m.failed.as_slice() {
            [] if m.returns => Notice::done(format!("{done} set back as before.")),
            [] => Notice::done(format!("{done} set to “{mode}”.")),
            [(name, why), ..] => {
                let n = format::count(m.failed.len(), "podcast");
                Notice::problem(format!("{n} could not be changed. {name}: {why}"))
            }
        };
        self.notice = Some(Notice { undo, ..notice });
        self.feeds_again()
    }

    fn feeds_again(&self) -> Task<Message> {
        self.call(|c| async move { Event::Feeds(c.feeds().await) })
    }
}

/// The value they all have, if they do.
pub(crate) fn same<T: PartialEq>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let first = all.next()?;
    all.all(|v| v == first).then_some(first)
}

const SWITCH: [Named<bool>; 2] = [Named(true, "On"), Named(false, "Off")];

#[derive(Debug, Clone, PartialEq)]
struct Speed(f32);

impl std::fmt::Display for Speed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&format::speed(self.0))
    }
}

const SPEEDS: [f32; 13] = [
    0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 1.8, 2.0, 2.5, 3.0,
];

/// The settings of the ticked podcasts, if they are open.
pub fn panel(s: &Session, usual: Effects) -> Option<El<'_>> {
    if !s.panel || s.picked.is_empty() {
        return None;
    }
    let set = |change| on(BulkEvent::Own(change));
    let own: Vec<Own> = s.picked.iter().map(|slug| s.own(slug)).collect();
    let sound = || own.iter().map(|o| o.effects.unwrap_or(usual));
    let switch = |now: Option<bool>, to: fn(bool) -> Change| {
        let now = SWITCH.into_iter().find(|c| Some(c.0) == now);
        choice(SWITCH, now, 112.0, move |c| set(to(c.0)))
    };

    let title = format!("Settings for {}", format::count(own.len(), "podcast"));
    let head = row![
        b(title, 17),
        space().width(Fill),
        icon_btn(icon!("close", 16, TEXT), "Close", Event::Panel(false)),
    ]
    .align_y(Center);

    let feeds = s.choosable();
    let mode = if feeds.is_empty() {
        let hint = "Choosing it needs a newer MinusPod.";
        label("What to do", hint)
    } else {
        let now = same(feeds.iter().map(|f| s.mode_of(&f.slug))).flatten();
        let all = choice(Mode::ALL, now, 310.0, |mode| on(BulkEvent::Mode(mode)));
        let hint = "For episodes the server works on from now on";
        let left = s.bulk.left();
        let left = (left > 0).then(|| t(format!("{left} still to change"), 12, TEXT3));
        column![label("What to do", hint), all, left]
            .spacing(8)
            .into()
    };

    let notify = switch(same(own.iter().map(|o| o.here.notify)), Change::Notify);
    let queue = switch(same(own.iter().map(|o| o.here.queue)), Change::Queue);
    let keep = same(own.iter().map(|o| o.here.download));
    let keep = KEEP.into_iter().find(|k| Some(k.0) == keep);
    let keep = choice(KEEP, keep, 112.0, move |k| set(Change::Download(k.0)));

    let apart = same(own.iter().map(|o| o.effects.is_some()));
    let apart = SWITCH.into_iter().find(|c| Some(c.0) == apart);
    let apart = choice(SWITCH, apart, 112.0, move |c| {
        set(Change::Apart(c.0.then_some(usual)))
    });
    let speed = same(sound().map(|e| e.speed));
    let mut speeds = SPEEDS.to_vec();
    if let Some(now) = speed
        && !speeds.contains(&now)
    {
        speeds.push(now);
        speeds.sort_by(f32::total_cmp);
    }
    let speeds: Vec<_> = speeds.into_iter().map(Speed).collect();
    let speed = choice(speeds, speed.map(Speed), 112.0, move |s| {
        set(Change::Speed(s.0))
    });
    let trim = switch(same(sound().map(|e| e.trim)), Change::Trim);
    let boost = switch(same(sound().map(|e| e.boost)), Change::Boost);

    let archive = same(own.iter().map(|o| o.archive));
    let archive = ARCHIVE.into_iter().find(|a| Some(a.0) == archive);
    let archive = choice(ARCHIVE, archive, 150.0, move |a| set(Change::Archive(a.0)));

    let rows = column![
        mode,
        rule(),
        setting(
            "Notifications",
            "When an episode is ready without ads",
            notify
        ),
        setting("Add to Up next", "At the end", queue),
        setting(
            "Download automatically",
            "Keeps the newest on this PC",
            keep
        ),
        rule(),
        setting(
            "Own speed and effects",
            "Changing one below turns it on",
            apart
        ),
        setting("Speed", "", speed),
        setting("Trim silence", "", trim),
        setting("Volume boost", "", boost),
        rule(),
        setting("Archive played episodes", "", archive),
        t("Only what you change here is set.", 12, TEXT3),
    ]
    .spacing(14);
    Some(framed(head, rows))
}
