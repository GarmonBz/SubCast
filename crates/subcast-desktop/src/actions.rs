//! What the menus and buttons do beyond playing: deleting, removing podcasts, stars, bookmarks
//! and OPML files.

use std::{collections::HashSet, time::Duration};

use iced::{Size, Task, keyboard::Key, keyboard::key::Named, window};
use minuspod_core::{
    DeleteReport, DeleteTarget, EpisodeKey, EpisodeStatus, Error, Evened, JobState, Mark, Sound,
    delete,
};

use crate::{
    app::{App, Event, Message, Notice, Page, Popup, Session},
    config,
    discover::Look,
    format,
    lists::Place,
    marking::MarkEvent,
    playback::Control,
};

/// How long a removed podcast can be taken back.
pub(crate) const TAKE_BACK: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    ThisPc,
    Server,
}

/// What can be done with many episodes at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Each {
    Queue,
    Download,
    Played,
    /// Adds the star, or takes it away.
    Star(bool),
    Archive,
    AddTo,
    Delete(From),
}

#[derive(Debug)]
pub struct Leaving {
    pub id: u64,
    pub slugs: Vec<String>,
}

impl App {
    /// Deletes at once. The message afterwards says from where.
    pub(crate) fn delete(&mut self, keys: Vec<EpisodeKey>, from: From) -> Task<Message> {
        let (Some(s), Some(store)) = (&mut self.session, self.store.clone()) else {
            return Task::none();
        };
        let targets: Vec<_> = keys
            .into_iter()
            .filter(|key| !s.deleting.contains(key))
            .map(|key| DeleteTarget {
                download: s.downloads.iter().find(|d| d.key == key).cloned(),
                key,
            })
            .filter(|t| from == From::Server || t.download.is_some())
            .collect();
        if targets.is_empty() {
            self.notice = Some(Notice::done("None of these are on this PC."));
            return Task::none();
        }
        let keys: Vec<_> = targets.iter().map(|t| t.key.clone()).collect();
        s.deleting.extend(keys.iter().cloned());
        s.selected.clear();
        if from == From::Server && keys.len() > 1 {
            let n = format::count(keys.len(), "episode");
            self.notice = Some(Notice::done(format!("Deleting {n} from the server.")));
        }
        self.show_released();
        let Some(s) = &self.session else {
            return Task::none();
        };
        // What is playing loses its sound only if it comes from there.
        let source = |local| if local { From::ThisPc } else { From::Server };
        let now = s.now.as_ref();
        if now.is_some_and(|n| keys.contains(&n.key) && source(n.local) == from) {
            self.close_player();
        }
        self.call(move |c| async move {
            let (pc, server) = (from == From::ThisPc, from == From::Server);
            let report = delete(&c, &store, &targets, pc, server).await;
            Event::Deleted(keys, from, report)
        })
    }

    pub(crate) fn deleted(
        &mut self,
        keys: &[EpisodeKey],
        from: From,
        report: &DeleteReport,
    ) -> Task<Message> {
        let (text, problem) = format::delete_report(report);
        self.notice = Some(Notice {
            problem,
            ..Notice::done(text)
        });
        // New releases leaves them out from now on.
        for key in &report.deleted {
            self.set_mark(key, Mark::Archived, true);
            if from == From::Server
                && let (Some(s), Some(db)) = (&self.session, &self.store)
                && let Err(e) = db.set_mark(s.client.address(), key, Mark::Gone, true)
            {
                self.problem(e);
            }
        }
        self.reload_downloads();
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        s.deleting.retain(|k| !keys.contains(k));
        if from == From::Server {
            s.lost_audio(&report.deleted);
            // What is on neither side cannot be played any more.
            let kept: HashSet<_> = s.downloads.iter().map(|d| d.key.clone()).collect();
            let gone = |k: &EpisodeKey| report.deleted.contains(k) && !kept.contains(k);
            self.change_up_next(|list| list.retain(|k| !gone(k)));
        }
        self.show_released();
        // The list of all new releases is a lot of work for the server, and known already.
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.page == Page::NewReleases)
        {
            return Task::none();
        }
        self.refresh_episodes()
    }

    pub(crate) fn each_selected(&mut self, each: Each) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let slug = s.list_slug().to_owned();
        // In the order of the page, not of the ids.
        let listed = s.episodes.iter().map(|e| (e.key(&slug), e.is_ready()));
        let listed = listed.chain(s.downloads.iter().map(|d| (d.key.clone(), false)));
        let mut seen = HashSet::new();
        let chosen: Vec<_> = listed
            .filter(|(k, _)| s.selected.contains(k) && seen.insert(k.clone()))
            .collect();
        let saved: HashSet<_> = s.downloads.iter().map(|d| d.key.clone()).collect();
        let mut keys: Vec<_> = chosen.iter().map(|(k, _)| k.clone()).collect();
        if let Each::Delete(from) = each {
            return self.delete(keys, from);
        }
        if each == Each::AddTo {
            s.popup = Some((Popup::AddTo(keys), self.pointer));
            return Task::none();
        }
        s.selected.clear();
        if matches!(each, Each::Queue | Each::Download) {
            // The others have no sound yet.
            let ready = |k: &EpisodeKey| {
                let saved = saved.contains(k);
                let ready = chosen.iter().any(|(c, ready)| c == k && *ready);
                match each {
                    Each::Download => ready && !saved,
                    _ => ready || saved,
                }
            };
            keys.retain(ready);
            if keys.is_empty() {
                let text = "None of these can be played yet, or all are on this PC already.";
                self.notice = Some(Notice::done(text));
            }
        }
        let tasks: Vec<_> = keys
            .into_iter()
            .map(|key| match each {
                Each::Queue => self.event(Event::Queue(key, Place::Last)),
                Each::Download => self.event(Event::Download(key)),
                Each::Played => self.set_played(key, true),
                Each::Star(on) => self.event(Event::SetMark(key, Mark::Starred, on)),
                Each::Archive => self.event(Event::SetMark(key, Mark::Archived, true)),
                Each::Delete(_) | Each::AddTo => Task::none(),
            })
            .collect();
        Task::batch(tasks)
    }

    pub(crate) fn set_mark(&mut self, key: &EpisodeKey, mark: Mark, on: bool) {
        self.remember(key);
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        let done = db.set_mark(s.client.address(), key, mark, on);
        match mark {
            Mark::Starred => {
                s.starred.retain(|k| k != key);
                if on {
                    s.starred.insert(0, key.clone());
                }
            }
            Mark::Archived if on => {
                s.archived.insert(key.clone());
            }
            Mark::Archived => {
                s.archived.remove(key);
            }
            Mark::Gone => {}
        }
        if let Err(e) = done {
            self.problem(e);
        }
    }

    pub(crate) fn even_out(&mut self, key: EpisodeKey) -> Task<Message> {
        let Some(db) = self.store.clone() else {
            return Task::none();
        };
        if let Some(e) = self.session.as_mut().and_then(|s| s.episode_mut(&key)) {
            e.job_state = JobState::Queued;
        }
        self.call(move |c| async move {
            let asked = minuspod_core::even_out(&c, &db, &key).await;
            Event::Done(asked.map(|()| "The server is evening out how loud it is.".into()))
        })
    }

    /// Whether the server is done with any of them.
    pub(crate) fn look_at_evening(&self) -> Task<Message> {
        let Some(db) = self.store.clone() else {
            return Task::none();
        };
        let waits = |s: &Session| minuspod_core::is_evening(&s.client, &db).unwrap_or(false);
        if !self.session.as_ref().is_some_and(waits) {
            return Task::none();
        }
        // Without an answer it is asked again next time.
        self.call(move |c| async move {
            let done = minuspod_core::settle_evening(&c, &db).await;
            Event::Evened(done.unwrap_or_default())
        })
    }

    pub(crate) fn evened(&mut self, all: Vec<Evened>) -> Task<Message> {
        let mut tasks = Vec::new();
        for Evened { key, done } in all {
            let title = self.remember(&key).map(|k| k.title).unwrap_or_default();
            let Some(s) = &self.session else { break };
            if !done {
                self.notice = Some(Notice::problem(format!("{title} was not evened out.")));
                continue;
            }
            // The copy on this PC still has the old sound.
            let here = s.downloads.iter().any(|d| d.key == key);
            let text = if here {
                format!("{title} is evened out. The new version replaces the one on this PC.")
            } else {
                format!("{title} is evened out.")
            };
            self.notice = Some(Notice::done(text));
            if here {
                tasks.push(self.download(key));
            }
        }
        Task::batch(tasks)
    }

    pub(crate) fn put_away(&mut self, key: EpisodeKey, on: bool) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        // An older offer may be about this very episode.
        if !on && s.put_away.as_ref() == Some(&key) {
            s.put_away = None;
            self.notice = None;
        }
        if !on {
            return self.event(Event::SetMark(key, Mark::Archived, false));
        }
        // Only one thing can be taken back at a time.
        s.forget_removed();
        s.put_away = Some(key.clone());
        let before = Task::batch([self.remove_now(), self.server_now()]);
        let title = self.remember(&key).map(|k| k.title).unwrap_or_default();
        self.notice = Some(Notice {
            undo: true,
            ..Notice::done(format!("Archived {title}."))
        });
        Task::batch([
            before,
            self.event(Event::SetMark(key, Mark::Archived, true)),
        ])
    }

    /// Lists the new releases that are neither archived nor deleted.
    pub(crate) fn show_released(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if s.page != Page::NewReleases {
            return;
        }
        let saved: HashSet<_> = s.downloads.iter().map(|d| &d.key).collect();
        let shown = s.released.iter().filter(|e| {
            let key = e.key("");
            // They leave at once, and come back if the server refuses.
            let leaving = s.deleting.contains(&key) && !saved.contains(&key);
            !leaving && !s.archived.contains(&key) && (!e.audio_removed || saved.contains(&key))
        });
        s.episodes = shown.cloned().collect();
        s.episode_total = s.episodes.len() as u64;
        let listed: HashSet<_> = s.episodes.iter().map(|e| e.key("")).collect();
        s.selected.retain(|k| listed.contains(k));
    }

    /// Takes podcasts off the server after a moment in which it can be taken back.
    pub(crate) fn remove_feeds(&mut self, slugs: Vec<String>) -> Task<Message> {
        // The ones before had their chance.
        let before = Task::batch([self.remove_now(), self.server_now()]);
        let Some(s) = &mut self.session else {
            return before;
        };
        let names: Vec<_> = slugs.iter().map(|slug| s.podcast_name(slug)).collect();
        let text = match names.as_slice() {
            [] => return before,
            [one] if s.served() => format!("Removing {one} from the server."),
            [one] => format!("Removing {one}."),
            many if s.served() => format!("Removing {} podcasts from the server.", many.len()),
            many => format!("Removing {} podcasts.", many.len()),
        };
        self.notice = Some(Notice {
            undo: true,
            ..Notice::done(text)
        });
        s.picked.clear();
        // Only one thing can be taken back at a time.
        s.forget_removed();
        self.removals += 1;
        let id = self.removals;
        s.leaving = Some(Leaving { id, slugs });
        let wait = self.call(move |_| async move {
            tokio::time::sleep(TAKE_BACK).await;
            Event::TimeIsUp(id)
        });
        let leave = match &self.session {
            Some(s) if matches!(s.page, Page::Podcast(_)) => {
                self.event(Event::Open(Page::Podcasts))
            }
            _ => Task::none(),
        };
        Task::batch([before, wait, leave])
    }

    /// Removes what is waiting to go, if anything is.
    pub(crate) fn remove_now(&mut self) -> Task<Message> {
        let leaving = self.session.as_mut().and_then(|s| s.leaving.take());
        let Some(Leaving { slugs, .. }) = leaving else {
            return Task::none();
        };
        if let Some(n) = self.notice.as_mut().filter(|n| n.undo) {
            n.undo = false;
        }
        if let Some(s) = &mut self.session {
            s.feeds.retain(|f| !slugs.contains(&f.slug));
        }
        self.call(|c| async move {
            let (mut gone, mut result) = (Vec::new(), Ok(()));
            for slug in slugs {
                match c.remove_feed(&slug).await {
                    // Somebody else was faster.
                    Ok(()) | Err(Error::NotFound(_)) => gone.push(slug),
                    Err(e) => result = Err(e),
                }
            }
            Event::FeedsRemoved(gone, result)
        })
    }

    pub(crate) fn feeds_removed(
        &mut self,
        slugs: &[String],
        result: Result<(), Error>,
    ) -> Task<Message> {
        if !slugs.is_empty() {
            self.podcasts_changed();
        }
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        s.released
            .retain(|e| !slugs.contains(&e.feed_slug.clone().unwrap_or_default()));
        // Copies on this PC stay and can still be played.
        let kept: HashSet<_> = s.downloads.iter().map(|d| d.key.clone()).collect();
        let now = s.now.as_ref();
        if now.is_some_and(|n| !n.local && slugs.contains(&n.key.slug)) {
            self.close_player();
        }
        self.change_up_next(|list| {
            list.retain(|k| kept.contains(k) || !slugs.contains(&k.slug));
        });
        self.show_released();
        let served = self.session.as_ref().is_some_and(Session::served);
        match result {
            Err(e) => self.problem(e),
            Ok(()) => {
                let n = format::count(slugs.len(), "podcast");
                let mut text = if served {
                    format!("Removed {n} from the server.")
                } else {
                    format!("Removed {n}.")
                };
                if kept.iter().any(|k| slugs.contains(&k.slug)) {
                    text += " Episodes you downloaded stay on this PC.";
                }
                self.notice = Some(Notice::done(text));
            }
        }
        self.call(|c| async move { Event::Feeds(c.feeds().await) })
    }

    pub(crate) fn pick_opml(&self) -> Task<Message> {
        self.call(|_| async {
            let file = rfd::AsyncFileDialog::new()
                .set_title("Import podcasts")
                .add_filter("Podcast lists", &["opml", "xml"])
                .pick_file()
                .await;
            Event::ImportFile(match file {
                Some(file) => Some(file.read().await),
                None => None,
            })
        })
    }

    pub(crate) fn export_opml(&self) -> Task<Message> {
        self.call(|c| async move {
            let list = match c.export_opml().await {
                Ok(list) => list,
                Err(e) => return Event::Exported(Err(e.to_string())),
            };
            let file = rfd::AsyncFileDialog::new()
                .set_title("Export podcasts")
                .set_file_name("SubCast podcasts.opml")
                .add_filter("Podcast lists", &["opml"])
                .save_file()
                .await;
            let Some(file) = file else {
                return Event::Exported(Ok(None));
            };
            Event::Exported(match file.write(&list).await {
                Ok(()) => Ok(Some(file.file_name())),
                Err(e) => Err(format!("Could not save the file. {e}")),
            })
        })
    }

    /// The publisher's own page about an episode. The server's addresses are private.
    pub fn link_of(&self, key: &EpisodeKey) -> Option<String> {
        let link = self.session.as_ref()?.details_of(key)?.link;
        (link.starts_with("http://") || link.starts_with("https://")).then_some(link)
    }

    pub(crate) fn copy_link(&mut self, key: &EpisodeKey) -> Task<Message> {
        match self.link_of(key) {
            Some(link) => {
                self.notice = Some(Notice::done("Link copied."));
                iced::clipboard::write(link)
            }
            None => {
                self.notice = Some(Notice::done(
                    "The publisher gives no link for this episode.",
                ));
                Task::none()
            }
        }
    }

    /// The same with where the player is. The publisher's page does not know the times without ads,
    /// so they are only written there.
    pub(crate) fn copy_place(&mut self) -> Task<Message> {
        let now = self.session.as_ref().and_then(|s| s.now.as_ref());
        let Some((key, title, at)) = now.map(|n| (n.key.clone(), n.title.clone(), n.position))
        else {
            return Task::none();
        };
        let Some(link) = self.link_of(&key) else {
            return self.copy_link(&key);
        };
        let at = format::duration(at);
        self.notice = Some(Notice::done(format!("Link copied, with {at}.")));
        iced::clipboard::write(format!(
            "{title}, at {at} in the version without ads\n{link}"
        ))
    }

    /// Marks this moment of the episode that is playing.
    pub(crate) fn bookmark(&mut self) {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        let Some(now) = &s.now else { return };
        let (key, at) = (now.key.clone(), now.position);
        // What is being said is the best reminder, and the chapter the next best.
        let words = now.passage().and_then(|i| now.passages[i].at(at));
        let chapter = now.chapter().map(|i| now.chapters[i].title.clone());
        let title = words.or(chapter).unwrap_or_default();
        let title: String = title.chars().take(120).collect();
        let server = s.client.address();
        let preview = s.early.as_ref().filter(|_| now.early.is_some());
        let cuts = preview.map(|(_, e)| e.cuts());
        let sound = cuts
            .as_deref()
            .map_or(Sound::Long(now.duration), Sound::Preview);
        let saved = db
            .add_bookmark(server, &key, at, title.trim(), sound)
            .and_then(|()| db.bookmarks(server));
        match saved {
            Ok(all) => {
                s.bookmarks = all;
                let at = format::duration(at);
                self.notice = Some(Notice::done(format!("Bookmark added at {at}.")));
            }
            Err(e) => self.problem(e),
        }
    }

    /// They move when what is played here has other cuts than before.
    pub(crate) fn reload_bookmarks(&mut self) {
        if let (Some(s), Some(db)) = (&mut self.session, &self.store) {
            match db.bookmarks(s.client.address()) {
                Ok(all) => s.bookmarks = all,
                Err(e) => self.problem(e),
            }
        }
    }

    pub(crate) fn remove_bookmark(&mut self, id: i64) {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        match db.remove_bookmark(id) {
            Ok(()) => s.bookmarks.retain(|b| b.id != id),
            Err(e) => self.problem(e),
        }
    }

    /// Closes what is open on top, or else goes to the page from before.
    pub(crate) fn go_back(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        if s.popup.take().is_some() {
            return Task::none();
        }
        if s.page == Page::Discover
            && (s.look != Look::Home || s.results.is_some() || s.linked.is_some())
        {
            return self.event(Event::Open(Page::Discover));
        }
        while let Some(page) = s.trail.pop() {
            let there = match &page {
                Page::Podcast(slug) => !s.feeds_known || s.feeds.iter().any(|f| f.slug == *slug),
                Page::Playing | Page::Narration => s.now.is_some(),
                Page::Folder(id) => s.folder(id).is_some(),
                Page::Preview => s.peeking.is_some(),
                Page::Search => !s.search.text.is_empty(),
                _ => true,
            };
            if !there || page == s.page {
                continue;
            }
            let trail = std::mem::take(&mut s.trail);
            // The arrow of an episode leads the same way.
            let before = trail.last().cloned().unwrap_or(Page::Podcasts);
            let open = self.event(Event::Open(page));
            if let Some(s) = &mut self.session {
                (s.trail, s.back) = (trail, before);
            }
            return open;
        }
        Task::none()
    }

    pub(crate) fn key(&mut self, key: &Key) -> Task<Message> {
        match key {
            Key::Named(Named::Escape) => {
                let open = self.session.as_ref();
                if open.is_some_and(|s| s.popup.is_none() && s.marking.is_some()) {
                    return self.event(Event::Marking(MarkEvent::Cancel));
                }
                if let Some(s) = &mut self.session
                    && s.popup.take().is_none()
                    && s.page == Page::Narration
                {
                    s.page = Page::Playing;
                }
                Task::none()
            }
            Key::Named(Named::Space) => self.control(Control::Toggle),
            _ => Task::none(),
        }
    }

    pub(crate) fn keep_prefs(&mut self) {
        if let Err(e) = config::save_prefs(&self.dir, self.prefs) {
            self.problem(e);
        }
    }

    pub(crate) fn window_changed(&mut self, size: Option<Size>) {
        self.prefs.maximized = size.is_none();
        // A minimized window has no size worth remembering.
        if let Some(size) = size.filter(|s| s.width > 200.0 && s.height > 200.0) {
            self.prefs.window = (size.width, size.height);
        }
    }

    /// A window that is taller than the screen would hide the player bar.
    pub(crate) fn fit_window(&mut self, id: window::Id, screen: Option<Size>) -> Task<Message> {
        let Some((size, at)) = screen.and_then(|screen| fit(self.prefs.window.into(), screen))
        else {
            return Task::none();
        };
        self.prefs.window = (size.width, size.height);
        if self.prefs.maximized {
            // Takes effect when it is restored.
            return Task::none();
        }
        Task::batch([window::resize(id, size), window::move_to(id, at)])
    }
}

/// The size and place for a window that is too big for the screen. None if it fits.
fn fit(window: Size, screen: Size) -> Option<(Size, iced::Point)> {
    // Room for the title bar and the task bar.
    let room = Size::new(screen.width - 40.0, screen.height - 124.0);
    let size = Size::new(window.width.min(room.width), window.height.min(room.height));
    let at = iced::Point::new((screen.width - size.width) / 2.0, 16.0);
    (size != window).then_some((size, at))
}

impl Session {
    /// Changes the lists as the server would after it has deleted the audio.
    pub(crate) fn lost_audio(&mut self, keys: &[EpisodeKey]) {
        let slug = self.list_slug().to_owned();
        for e in self.released.iter_mut().chain(&mut self.episodes) {
            if keys.contains(&e.key(&slug)) {
                e.status = EpisodeStatus::Discovered;
                e.audio_removed = true;
            }
        }
    }

    /// Remembers the page that is about to close, for the back button of the mouse.
    pub(crate) fn leave_trail(&mut self, to: &Page) {
        let tabs = matches!((&self.page, to), (Page::Server(a, _), Page::Server(b, _)) if a == b);
        // An ad is marked at one place of one episode, which is forgotten afterwards.
        if self.page == *to || tabs || self.page == Page::Missed {
            return;
        }
        // An arrow on the page that leads back does the same as the mouse.
        if self.trail.last() == Some(to) {
            self.trail.pop();
            return;
        }
        self.trail.push(self.page.clone());
        if self.trail.len() > 50 {
            self.trail.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_always_fits_the_screen_with_its_player_bar() {
        assert_eq!(
            fit(Size::new(1280.0, 820.0), Size::new(1920.0, 1080.0)),
            None
        );
        // A 4K laptop at 225%.
        let (size, at) = fit(Size::new(1280.0, 900.0), Size::new(1536.0, 960.0)).unwrap();
        assert_eq!(size, Size::new(1280.0, 836.0));
        assert!(at.y + 32.0 + size.height <= 960.0 - 48.0);
    }
}
