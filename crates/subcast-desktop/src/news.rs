//! Looks for new episodes, and does what is set for their podcasts: tells about them, puts them in Up
//! next and keeps the newest on this PC.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    time::{Duration, Instant},
};

use iced::Task;
use minuspod_core::{Episode, EpisodeKey, Error, seconds};

use crate::{
    app::{App, Event, Message, Page, RELEASES_PER_FEED, Session},
    artwork::{self, Cover},
    format,
    lists::Place,
    playback::Control,
    shows::{Here, Seen},
    toast::{self, Toast},
};

/// How often the server is asked for its list of new releases, which takes a big server long to make.
const REGULAR: Duration = Duration::from_secs(60 * 60);
/// How soon it is asked again once an episode is done.
const SOON: Duration = Duration::from_secs(5 * 60);
const AFTER_TROUBLE: Duration = Duration::from_secs(10 * 60);

/// When the server is asked for new episodes.
#[derive(Debug, Default)]
pub struct News {
    busy: bool,
    last: Option<Instant>,
    /// None before the first time.
    next: Option<Instant>,
}

impl News {
    /// The server has finished an episode, which may be a new one.
    pub fn hurry(&mut self) {
        let soon = self.last.and_then(|t| t.checked_add(SOON));
        self.next = self.next.min(soon);
    }
}

#[derive(Debug, Clone)]
pub enum NewsEvent {
    Found(Result<Vec<Episode>, Error>),
    /// All about the only new episode is known.
    Tell(Box<Episode>),
    Clicked(Click),
}

/// What a notification can lead to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Click {
    Play(EpisodeKey),
    Queue(EpisodeKey),
    Open(EpisodeKey),
    Releases,
}

fn came_out(e: &Episode) -> f64 {
    e.published.as_deref().and_then(seconds).unwrap_or(0.0)
}

/// Finds the episodes that became ready since the last look, the oldest first. The first look at a
/// podcast finds nothing, and old episodes that are processed later are no news.
fn news(all: &[Episode], seen: &mut HashMap<String, Seen>) -> Vec<Episode> {
    let mut by_podcast: HashMap<String, Vec<&Episode>> = HashMap::new();
    for e in all {
        by_podcast.entry(e.key("").slug).or_default().push(e);
    }
    let mut fresh = Vec::new();
    for (slug, episodes) in by_podcast {
        let before = seen.get(&slug);
        let mut now = Seen {
            latest: before.map_or(0.0, |b| b.latest),
            waiting: BTreeSet::new(),
        };
        for e in episodes {
            let out = came_out(e);
            now.latest = now.latest.max(out);
            let new = match before {
                None => e.is_busy(),
                Some(b) => out > b.latest || b.waiting.contains(&e.episode_id),
            };
            if new && before.is_some() && e.is_ready() {
                fresh.push(e.clone());
            } else if new {
                now.waiting.insert(e.episode_id.clone());
            }
        }
        seen.insert(slug, now);
    }
    fresh.sort_by(|a, b| came_out(a).total_cmp(&came_out(b)));
    fresh
}

/// The newest episodes that are to be on this PC. Played and deleted ones do not make room for older
/// ones.
fn newest<'a>(all: &'a [Episode], slug: &str, count: u32) -> Vec<&'a Episode> {
    let of = |e: &&Episode| e.is_ready() && e.key("").slug == slug;
    let mut ready: Vec<_> = all.iter().filter(of).collect();
    ready.sort_by(|a, b| came_out(b).total_cmp(&came_out(a)));
    ready.truncate(count as usize);
    ready
}

impl App {
    /// Looks if it is time to.
    pub(crate) fn news_due(&mut self) -> Task<Message> {
        let due = self.session.as_ref().is_some_and(|s| {
            let next = s.news.next;
            s.online && next.is_none_or(|t| t <= Instant::now())
        });
        // A notification from before the window is there could not be clicked.
        let due = due && self.outside.is_some();
        if !due {
            return Task::none();
        }
        // It is about time for what is to be archived after a day, too.
        self.auto_archive();
        self.look_for_news()
    }

    pub(crate) fn look_for_news(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        if s.news.busy || !s.feeds_known {
            return Task::none();
        }
        let now = Instant::now();
        s.news.last = Some(now);
        s.news.next = now.checked_add(REGULAR);
        let wants = |here: Here| here.watched() || here.download > 0;
        if !s.own.values().any(|o| wants(o.here)) {
            return Task::none();
        }
        s.news.busy = true;
        self.call(|c| async move {
            let found = c.new_releases(RELEASES_PER_FEED).await;
            Event::News(NewsEvent::Found(found))
        })
    }

    pub(crate) fn news_event(&mut self, event: NewsEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        match event {
            NewsEvent::Found(Err(_)) => {
                // The sidebar says when the server is away.
                s.news.busy = false;
                s.news.next = Instant::now().checked_add(AFTER_TROUBLE);
                Task::none()
            }
            NewsEvent::Found(Ok(all)) => {
                s.news.busy = false;
                s.released = all.clone();
                self.try_store(|db, server| db.save_catalog(server, None, &all));
                self.count_unplayed();
                self.show_released();
                self.take_news(&all)
            }
            NewsEvent::Tell(e) => {
                if let Some(toast) = self.toast_about(&[*e]) {
                    self.tell(&toast);
                }
                Task::none()
            }
            NewsEvent::Clicked(Click::Play(key)) => {
                let here = s.now.as_ref().is_some_and(|n| n.key == key);
                if here {
                    self.control(Control::Play)
                } else {
                    self.play(key)
                }
            }
            NewsEvent::Clicked(Click::Queue(key)) => {
                self.queue(key, Place::Last);
                self.sync_soon();
                Task::none()
            }
            NewsEvent::Clicked(Click::Open(key)) => {
                let open = self.event(Event::Open(Page::Episode(key)));
                Task::batch([open, self.show_window()])
            }
            NewsEvent::Clicked(Click::Releases) => {
                let open = self.event(Event::Open(Page::NewReleases));
                Task::batch([open, self.show_window()])
            }
        }
    }

    /// Does what the podcasts' settings say.
    fn take_news(&mut self, all: &[Episode]) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let staying: HashSet<_> = s.staying().iter().map(|f| f.slug.clone()).collect();
        let own = |e: &Episode, s: &Session| s.own(&e.key("").slug).here;
        let stays = |e: &&Episode| staying.contains(&e.key("").slug);
        let all: Vec<_> = all.iter().filter(stays).cloned().collect();
        let watched = all.iter().filter(|e| own(e, s).watched());
        let watched: Vec<_> = watched.cloned().collect();
        let mut fresh = news(&watched, &mut s.on_this_pc.seen);
        fresh.retain(|e| {
            let key = e.key("");
            let heard = s.listened.get(&key).is_some_and(|l| l.finished);
            !heard && !s.archived.contains(&key)
        });
        let lined = fresh.iter().filter(|e| own(e, s).queue);
        let lined: Vec<_> = lined.map(|e| e.key("")).collect();
        let told = fresh.iter().filter(|e| own(e, s).notify).cloned();
        let told: Vec<_> = told.collect();
        for key in lined {
            let s = self.session.as_ref();
            let there = s.is_some_and(|s| {
                s.now.as_ref().is_some_and(|n| n.key == key) || s.up_next.contains(&key)
            });
            if !there {
                self.queue(key, Place::Last);
            }
        }
        let telling = match told.as_slice() {
            [one] => self.tell_about(one.clone()),
            all => {
                if let Some(toast) = self.toast_about(all) {
                    self.tell(&toast);
                }
                Task::none()
            }
        };
        let downloads = self.automatic_downloads(&all);
        self.keep_on_this_pc();
        Task::batch([telling, downloads])
    }

    /// The list of new episodes does not say how many ads were removed.
    fn tell_about(&self, mut e: Episode) -> Task<Message> {
        let key = e.key("");
        let s = self.session.as_ref();
        let feed = s.and_then(|s| s.feeds.iter().find(|f| f.slug == key.slug));
        let feed = feed.cloned();
        self.call(|c| async move {
            // It is told about without the number if that cannot be had.
            if let Some(feed) = feed
                && let Ok((_, more)) = c.episode_details(&feed, &key.episode_id).await
            {
                e.ads_removed = e.ads_removed.max(more.ads_removed);
            }
            Event::News(NewsEvent::Tell(Box::new(e)))
        })
    }

    /// Gets the newest episodes, and clears older ones that came by themselves.
    fn automatic_downloads(&mut self, all: &[Episode]) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let wanted = s.own.iter().filter(|(_, o)| o.here.download > 0);
        let wanted: HashMap<_, _> = wanted
            .map(|(slug, o)| (slug.clone(), o.here.download))
            .collect();
        let mut keep = HashSet::new();
        let mut get = Vec::new();
        for (slug, count) in &wanted {
            for e in newest(all, slug, *count) {
                let key = e.key("");
                let heard = s.listened.get(&key).is_some_and(|l| l.finished);
                let here = s.active.contains_key(&key) || s.downloads.iter().any(|d| d.key == key);
                if !heard && !s.archived.contains(&key) && !here {
                    get.push(key.clone());
                }
                keep.insert(key);
            }
        }
        // Only what came by itself goes by itself, and not while the listener still wants it.
        let listed: HashSet<_> = all.iter().map(|e| e.key("").slug).collect();
        let mut busy: HashSet<_> = s.up_next.iter().chain(&s.unfinished).collect();
        busy.extend(s.starred.iter().chain(s.now.as_ref().map(|n| &n.key)));
        let old = s.downloads.iter().filter(|d| {
            let k = &d.key;
            s.came_by_itself(k)
                && wanted.contains_key(&k.slug)
                && listed.contains(&k.slug)
                && !keep.contains(k)
                && !busy.contains(k)
        });
        let old: Vec<_> = old.cloned().collect();
        let id = |k: &EpisodeKey| (k.slug.clone(), k.episode_id.clone());
        for d in &old {
            s.on_this_pc.automatic.remove(&id(&d.key));
        }
        s.on_this_pc.automatic.extend(get.iter().map(id));
        if !old.is_empty() {
            self.try_store(|db, server| old.iter().try_for_each(|d| db.delete(server, d)));
            self.reload_downloads();
        }
        Task::batch(get.into_iter().map(|key| self.download(key)))
    }

    /// The notification about these episodes. None if there are none.
    pub(crate) fn toast_about(&self, new: &[Episode]) -> Option<Toast> {
        let s = self.session.as_ref()?;
        let name = |e: &Episode| s.podcast_name(&e.key("").slug).to_owned();
        let last = new.last()?;
        let key = last.key("");
        let folder = self.dir.join(artwork::FOLDER);
        let cover = artwork::file(&folder, s.client.address(), &Cover::Feed(key.slug.clone()));
        let picture = cover.exists().then_some(cover);
        if new.len() == 1 {
            let mut about = name(last);
            if last.ads_removed > 0 {
                let ads = format::count(last.ads_removed as usize, "ad");
                about += &format!(" · {ads} removed");
            }
            return Some(Toast {
                title: last.title.clone(),
                about,
                picture,
                open: Click::Open(key.clone()),
                buttons: vec![
                    ("Play", Click::Play(key.clone())),
                    ("Up next", Click::Queue(key)),
                ],
            });
        }
        let mut names: Vec<String> = Vec::new();
        // The newest first, as on the page that it leads to.
        for name in new.iter().rev().map(name) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let about = match names.as_slice() {
            [one] => one.clone(),
            [one, two] => format!("{one} and {two}"),
            [one, two, rest @ ..] => format!("{one}, {two} and {} more", rest.len()),
            [] => String::new(),
        };
        Some(Toast {
            title: format::count(new.len(), "new episode"),
            about,
            picture,
            open: Click::Releases,
            buttons: vec![("Show them", Click::Releases)],
        })
    }

    fn tell(&mut self, toast: &Toast) {
        // There is none in tests.
        let Some(outside) = self.outside.clone() else {
            return;
        };
        let generation = self.generation;
        let done = toast::show(toast, &self.dir, move |click| {
            let event = Event::News(NewsEvent::Clicked(click));
            // Fails only while the app is closing.
            let _ = outside.unbounded_send(Message::In(generation, event));
        });
        if let Err(e) = done {
            self.problem(format!("Windows did not show a notification. {e}"));
        }
    }

    /// Brings the window back from beside the clock, or to the front.
    pub(crate) fn show_window(&self) -> Task<Message> {
        iced::window::oldest().and_then(|id| {
            Task::batch([
                iced::window::set_mode(id, iced::window::Mode::Windowed),
                iced::window::minimize(id, false),
                iced::window::gain_focus(id),
            ])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(slug: &str, id: &str, day: u32, state: &str) -> Episode {
        let ready = state == "ready";
        serde_json::from_value(serde_json::json!({
            "feedSlug": slug, "episodeId": id, "title": id,
            "published": format!("2026-12-{day:02}T03:00:00Z"),
            "status": if ready { "completed" } else { "discovered" },
            "jobState": if state == "busy" { "queued" } else { "idle" },
        }))
        .unwrap()
    }

    #[test]
    fn only_what_becomes_ready_after_the_first_look_is_news() {
        let mut seen = HashMap::new();
        let ids =
            |all: Vec<Episode>| -> Vec<String> { all.into_iter().map(|e| e.episode_id).collect() };
        let first = [
            episode("a", "1", 1, "ready"),
            episode("a", "2", 2, "busy"),
            episode("a", "0", 1, "not"),
        ];
        assert!(news(&first, &mut seen).is_empty());
        assert_eq!(seen["a"].waiting.len(), 1);
        let second = [
            episode("a", "1", 1, "ready"),
            // It was waiting before, and is done now.
            episode("a", "2", 2, "ready"),
            // An old one that somebody had processed is no news.
            episode("a", "0", 1, "ready"),
            // New, but not done.
            episode("a", "3", 3, "not"),
            episode("a", "4", 4, "ready"),
            // The first look at this podcast.
            episode("b", "9", 5, "ready"),
        ];
        assert_eq!(ids(news(&second, &mut seen)), ["2", "4"]);
        assert!(news(&second, &mut seen).is_empty());
        let third = [episode("a", "3", 3, "ready"), episode("b", "9", 5, "ready")];
        assert_eq!(ids(news(&third, &mut seen)), ["3"]);
        assert!(news(&third, &mut seen).is_empty());
    }

    #[test]
    fn the_newest_are_counted_among_those_that_can_be_played() {
        let all = [
            episode("a", "1", 1, "ready"),
            episode("a", "2", 2, "ready"),
            episode("a", "3", 3, "busy"),
            episode("a", "4", 4, "ready"),
            episode("b", "5", 5, "ready"),
        ];
        let ids: Vec<_> = newest(&all, "a", 2)
            .iter()
            .map(|e| e.episode_id.clone())
            .collect();
        assert_eq!(ids, ["4", "2"]);
        assert!(newest(&all, "a", 0).is_empty());
    }

    #[test]
    fn a_finished_job_brings_the_next_look_forward_but_not_too_often() {
        let now = Instant::now();
        let mut news = News {
            busy: false,
            last: Some(now),
            next: now.checked_add(REGULAR),
        };
        news.hurry();
        assert_eq!(news.next, now.checked_add(SOON));
        news.next = Some(now);
        news.hurry();
        assert_eq!(news.next, Some(now));
    }
}
