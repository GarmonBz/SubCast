//! Lists kept on this PC: Up Next, what is in progress and what has been played.

use iced::Task;
use minuspod_core::{Episode, EpisodeInfo, EpisodeKey, Feed, Listened, Mark, put_back};

use crate::{
    app::{App, Message, Notice, Page, Session},
    config::Order,
    playback::Control,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Next,
    Last,
}

impl Session {
    /// The feed whose list is on screen. New releases name their feed themselves.
    pub fn list_slug(&self) -> &str {
        match &self.page {
            Page::Podcast(slug) => slug,
            _ => "",
        }
    }

    pub fn episode_mut(&mut self, key: &EpisodeKey) -> Option<&mut Episode> {
        let slug = self.list_slug().to_owned();
        self.episodes.iter_mut().find(|e| e.key(&slug) == *key)
    }

    pub fn podcast_name<'a>(&'a self, slug: &'a str) -> &'a str {
        if slug == minuspod_core::FILES {
            return "My files";
        }
        let feed = self.feeds.iter().find(|f| f.slug == slug);
        feed.map_or(slug, Feed::name)
    }

    /// What is known about an episode, from the list on screen or from this PC.
    fn info(&self, key: &EpisodeKey) -> Option<EpisodeInfo> {
        let slug = self.list_slug();
        let listed = self.episodes.iter().chain(&self.released);
        let mut listed = listed.filter(|e| e.key(slug) == *key);
        let listed = listed.next();
        listed
            .map(|e| EpisodeInfo {
                key: key.clone(),
                title: e.title.clone(),
                podcast: self.podcast_name(&key.slug).to_owned(),
                duration: e.duration(),
            })
            .or_else(|| self.known.get(key).cloned())
    }

    /// Seconds left to hear, as far as known.
    pub fn time_left(&self, key: &EpisodeKey) -> f64 {
        match self.listened.get(key) {
            Some(l) if l.duration > 0.0 => l.duration - l.position,
            _ => self.known.get(key).and_then(|k| k.duration).unwrap_or(0.0),
        }
    }
}

impl App {
    /// Keeps an episode's title on this PC, so it can be listed when its podcast is not on screen.
    pub(crate) fn remember(&mut self, key: &EpisodeKey) -> Option<EpisodeInfo> {
        let s = self.session.as_mut()?;
        let info = s.info(key)?;
        if s.known.get(key) != Some(&info) {
            s.known.insert(key.clone(), info.clone());
            if let Some(Err(e)) = self
                .store
                .as_ref()
                .map(|db| db.save_known(s.client.address(), &info))
            {
                self.problem(e);
            }
        }
        Some(info)
    }

    /// Reads the lists for the server that was just connected.
    pub(crate) fn load_lists(&mut self) {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        let server = s.client.address().to_owned();
        let mut read = || {
            s.known = db.known(&server)?;
            s.cuts = db.cuts(&server)?;
            s.listened = db.listened(&server)?;
            s.unfinished = db.unfinished(&server)?;
            s.up_next = db.up_next(&server)?;
            s.starred = db.marked(&server, Mark::Starred)?;
            s.archived = db.marked(&server, Mark::Archived)?.into_iter().collect();
            s.bookmarks = db.bookmarks(&server)?;
            Ok::<_, minuspod_core::Error>(())
        };
        if let Err(e) = read() {
            self.problem(e);
        }
        self.load_own();
        self.load_folders();
        self.count_unplayed();
        if self.prefs.order == Order::Played {
            self.reload_history();
        }
    }

    pub(crate) fn load_time_cut(&mut self) {
        let all = self.try_store(|db, server| db.cuts(server));
        if let (Some(s), Some(all)) = (&mut self.session, all) {
            s.cuts = all;
        }
    }

    /// Counts the episodes of each podcast that are ready and were not heard.
    pub(crate) fn count_unplayed(&mut self) {
        let all = self.try_store(|db, server| db.unplayed(server));
        if let (Some(s), Some(all)) = (&mut self.session, all) {
            let all = all.into_iter().map(|(slug, (n, _))| (slug, n));
            s.unplayed = all.collect();
        }
    }

    pub(crate) fn queue(&mut self, key: EpisodeKey, place: Place) {
        if self.remember(&key).is_none() {
            return;
        }
        self.change_up_next(|list| {
            list.retain(|k| *k != key);
            let at = if place == Place::Next { 0 } else { list.len() };
            list.insert(at, key);
        });
    }

    pub(crate) fn unqueue(&mut self, key: &EpisodeKey) {
        self.change_up_next(|list| list.retain(|k| k != key));
    }

    /// Moves an episode one place, up for -1 and down for 1.
    pub(crate) fn move_in_queue(&mut self, key: &EpisodeKey, by: isize) {
        self.change_up_next(|list| {
            let Some(from) = list.iter().position(|k| k == key) else {
                return;
            };
            if let Some(to) = from.checked_add_signed(by).filter(|to| *to < list.len()) {
                list.swap(from, to);
            }
        });
    }

    /// Empties Up next, and offers to bring it back.
    pub(crate) fn clear_up_next(&mut self) -> Task<Message> {
        let Some(s) = self.session.as_mut().filter(|s| !s.up_next.is_empty()) else {
            return Task::none();
        };
        // Only one thing can be taken back at a time.
        s.forget_removed();
        s.cleared = s.up_next.clone();
        let gone = Task::batch([self.remove_now(), self.server_now()]);
        self.notice = Some(Notice {
            undo: true,
            ..Notice::done("Cleared Up next.")
        });
        self.change_up_next(Vec::clear);
        gone
    }

    pub(crate) fn restore_up_next(&mut self) {
        let Some(s) = &mut self.session else { return };
        let mut cleared = std::mem::take(&mut s.cleared);
        // It may have been started since.
        cleared.retain(|k| s.now.as_ref().is_none_or(|n| n.key != *k));
        self.notice = Some(Notice::done("Up next is back."));
        self.change_up_next(|list| put_back(list, &cleared));
    }

    pub(crate) fn change_up_next(&mut self, change: impl FnOnce(&mut Vec<EpisodeKey>)) {
        let Some(s) = &mut self.session else { return };
        let before = s.up_next.clone();
        change(&mut s.up_next);
        if s.up_next == before {
            return;
        }
        s.sync.wanted = true;
        if let Some(Err(e)) = self
            .store
            .as_ref()
            .map(|db| db.save_up_next(s.client.address(), &s.up_next))
        {
            self.problem(e);
        }
    }

    /// Jumps to a chapter, also when the episode is not playing yet.
    pub(crate) fn play_from(&mut self, key: EpisodeKey, at: f64) -> Task<Message> {
        let Some(s) = &self.session else {
            return Task::none();
        };
        if s.now.as_ref().is_some_and(|n| n.key == key) {
            let _ = self.control(Control::SeekTo(at));
            return self.control(Control::Play);
        }
        // Chapters and the transcript are those of the newest cut that is known.
        let server = s.client.address();
        let here = self
            .store
            .as_ref()
            .and_then(|d| d.length_here(server, &key));
        let duration = match (here, s.listened.get(&key)) {
            (Some(length), _) => length,
            (None, Some(l)) => l.duration,
            (None, None) => self.remember(&key).and_then(|i| i.duration).unwrap_or(0.0),
        };
        let from = Listened {
            position: at,
            duration,
            finished: false,
        };
        self.save(&key, from);
        self.play(key)
    }

    /// Goes on with Up Next. An episode leaves the list only once it really plays.
    pub(crate) fn play_up_next(&mut self) -> Task<Message> {
        let next = self.session.as_ref().and_then(|s| s.up_next.first());
        match next.cloned() {
            Some(key) => self.play(key),
            None => Task::none(),
        }
    }

    pub(crate) fn set_played(&mut self, key: EpisodeKey, played: bool) -> Task<Message> {
        let info = self.remember(&key);
        let Some(s) = &self.session else {
            return Task::none();
        };
        let current = s.now.as_ref().filter(|n| n.key == key);
        let was_playing = current.is_some_and(|n| n.playing);
        let duration = match s.listened.get(&key) {
            Some(l) => l.duration,
            None => info.and_then(|i| i.duration).unwrap_or(0.0),
        };
        if played && current.is_some() {
            // First, because closing saves the position it had reached.
            self.close_player();
        }
        let listened = Listened {
            position: 0.0,
            duration,
            finished: played,
        };
        self.save(&key, listened);
        if played {
            self.unqueue(&key);
        }
        if was_playing && played {
            return self.play_up_next();
        }
        Task::none()
    }
}
