//! Choosing which chapters play, for one episode or for all of a podcast.

use iced::Task;
use minuspod_core::{EpisodeKey, chapter_at, chapter_jump, chapters_length};

use crate::{
    app::{App, Message, Notice},
    playback::Now,
};

#[derive(Debug, Clone)]
pub enum ChapterEvent {
    /// Shows the ticks, or puts them away.
    Choosing(bool),
    /// Has a chapter of what is in the player play, or not.
    Play(usize, bool),
    /// The same for all chapters called like it in the podcast. The bool says whether to skip them.
    Always(usize, bool),
    /// A podcast no longer skips the chapters with this name.
    Forget(String, String),
}

impl Now {
    pub(crate) fn starts(&self) -> Vec<f64> {
        self.chapters.iter().map(|c| c.start_time).collect()
    }

    pub(crate) fn titles(&self) -> Vec<String> {
        self.chapters.iter().map(|c| c.title.clone()).collect()
    }

    pub fn plays(&self, chapter: usize) -> bool {
        self.plays.get(chapter).copied().unwrap_or(true)
    }

    /// How many chapters do not play.
    pub fn left_out(&self) -> usize {
        self.plays.iter().filter(|plays| !**plays).count()
    }

    /// Seconds that play.
    pub fn play_length(&self) -> f64 {
        chapters_length(&self.starts(), &self.plays, self.duration)
    }

    /// Where to go on if what is heard now is to be left out. Infinite if that is the end. A chapter that
    /// the listener went to plays anyway.
    pub(crate) fn hop(&mut self) -> Option<f64> {
        if self.left_out() == 0 {
            self.wanted = None;
            return None;
        }
        let starts = self.starts();
        let here = chapter_at(&starts, self.position);
        if here.is_some() && here == self.wanted {
            return None;
        }
        self.wanted = None;
        let to = chapter_jump(&starts, &self.plays, self.position)?;
        // A chapter may be said to begin after the end.
        let past = self.duration > 0.0 && to >= self.duration - 1.0;
        Some(if past { f64::INFINITY } else { to })
    }

    /// Remembers that the listener went to this place.
    pub(crate) fn want(&mut self, at: Option<f64>) {
        self.wanted = at.and_then(|at| chapter_at(&self.starts(), at));
    }
}

impl App {
    /// Reads which chapters of what is in the player play.
    pub(crate) fn refresh_plays(&mut self) {
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        let Some((key, titles)) = now.map(|n| (n.key.clone(), n.titles())) else {
            return;
        };
        let plays = if titles.is_empty() {
            Some(Vec::new())
        } else {
            self.try_store(|db, server| db.chapters_playing(server, &key, &titles))
        };
        let now = self.session.as_mut().and_then(|s| s.now.as_mut());
        if let (Some(now), Some(plays)) = (now, plays) {
            now.plays = plays;
        }
    }

    pub(crate) fn chapter_event(&mut self, event: ChapterEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let (slug, name) = match event {
            ChapterEvent::Choosing(on) => {
                s.choosing = s.now.as_ref().filter(|_| on).map(|n| n.key.clone());
                return Task::none();
            }
            ChapterEvent::Play(chapter, on) => {
                self.choose(on, |db, server, key, titles| {
                    db.choose_chapter(server, key, titles, chapter, on)
                });
                return Task::none();
            }
            ChapterEvent::Always(chapter, skip) => {
                self.choose(!skip, |db, server, key, titles| {
                    db.skip_chapter_always(server, key, titles, chapter, skip)
                });
                return Task::none();
            }
            ChapterEvent::Forget(slug, name) => (slug, name),
        };
        // Only one thing can be taken back at a time.
        s.forget_removed();
        s.unskipped = Some((slug.clone(), name.clone()));
        let gone = Task::batch([self.remove_now(), self.server_now()]);
        self.skip_named(&slug, &name, false);
        self.notice = Some(Notice {
            undo: true,
            ..Notice::done(format!("“{name}” plays again."))
        });
        gone
    }

    pub(crate) fn skip_named(&mut self, slug: &str, name: &str, skip: bool) {
        self.try_store(|db, server| db.skip_chapters_named(server, slug, name, skip));
        self.load_own();
        self.sync_soon();
    }

    /// What is being heard ends at once if it is not to play any more.
    fn choose(
        &mut self,
        on: bool,
        change: impl FnOnce(
            &minuspod_core::Store,
            &str,
            &EpisodeKey,
            &[String],
        ) -> minuspod_core::Result<bool>,
    ) {
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        let Some((key, titles)) = now.map(|n| (n.key.clone(), n.titles())) else {
            return;
        };
        let done = self.try_store(|db, server| change(db, server, &key, &titles));
        if done == Some(false) {
            self.notice = Some(Notice::done("One chapter has to play."));
        }
        if !on && let Some(now) = self.session.as_mut().and_then(|s| s.now.as_mut()) {
            now.want(None);
        }
        self.load_own();
        self.sync_soon();
    }
}
