//! Search over everything, playlists, statistics, history, the listener's own files and the settings.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use iced::Task;
use minuspod_core::{
    Episode, EpisodeInfo, EpisodeKey, Error, FILES, Found, ListSort, Playlist, Result, Rules, Show,
    refresh_catalog, wanted_downloads, youtube_link,
};

use crate::{
    app::{ALL, App, Event, Message, Notice, Page, Popup, Session, focus, show_covers},
    artwork::Cover,
    config::{Look, Prefs},
    format,
    lists::Place,
    preview::Peek,
    shows::Archive,
    theme,
    videos::VideoEvent,
};

/// How long typing must pause before the server is asked. Its podcast search allows 30 a minute.
const TYPING: Duration = Duration::from_millis(600);
/// How old the index of all episodes may get while a playlist is open, and otherwise.
const FRESH: Duration = Duration::from_secs(5 * 60);
const FRESH_ENOUGH: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Top,
    Podcasts,
    Episodes,
    Spoken,
}

#[derive(Debug, Default)]
pub struct Search {
    pub text: String,
    pub tab: Tab,
    pub busy: bool,
    /// What the server was asked for last.
    pub asked: String,
    /// From this PC and the server. The episodes are the ones listed on the page.
    pub found: Found,
    /// From the podcast directory.
    pub shows: Vec<Show>,
    pub problem: Option<String>,
    /// What was searched for lately.
    pub before: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Index {
    pub busy: bool,
    pub read_at: Option<Instant>,
}

/// What can be changed about the playlist in the editor.
#[derive(Debug, Clone)]
pub enum Draft {
    Name(String),
    Rules(Rules),
    AutoDownload(u32),
    ShowArchived(bool),
}

#[derive(Debug, Clone)]
pub enum More {
    SearchFor(String),
    SearchPaused(String),
    ClearSearch,
    /// Enter was pressed.
    SearchNow,
    Found(String, Result<Found>),
    Shows(String, Result<Vec<Show>>),
    Tab(Tab),
    ForgetSearches,
    Indexed(Result<bool>),
    /// Opens the editor for a new playlist: a smart one or an empty one.
    New(bool),
    /// Opens the editor for this playlist.
    Edit(i64),
    Draft(Draft),
    KeepDraft,
    DropDraft,
    DeletePlaylist(i64),
    MovePlaylist(i64, isize),
    SortPlaylist(i64, ListSort),
    PlayAll,
    /// Adds episodes to a playlist, or takes them out.
    Put(i64, Vec<EpisodeKey>, bool),
    /// Makes a playlist of these episodes.
    PutInNew(Vec<EpisodeKey>),
    MoveEpisode(i64, EpisodeKey, isize),
    SaveUpNext,
    ClearHistory,
    HideArchived(bool),
    Set(Prefs),
    SystemLight(bool),
    PickFiles,
    AddFiles(Vec<PathBuf>),
    FilesAdded(Vec<EpisodeKey>, Option<String>),
}

pub fn more(event: More) -> Message {
    Message::Ui(Event::More(event))
}

impl Session {
    pub fn playlist(&self, id: i64) -> Option<&Playlist> {
        let mut all = self.playlists.iter();
        all.find(|(p, _)| p.id == id).map(|(p, _)| p)
    }

    /// What is kept on this PC: the listener's own files, or everything else.
    pub fn saved(&self, own: bool) -> impl Iterator<Item = &minuspod_core::Download> {
        self.downloads
            .iter()
            .filter(move |d| is_file(&d.key) == own)
    }

    /// Whether the archived episodes of the open podcast are left out.
    pub fn is_hidden(&self, e: &Episode) -> bool {
        self.hide_archived
            && matches!(self.page, Page::Podcast(_))
            && self.archived.contains(&e.key(self.list_slug()))
    }

    /// The episodes on the page, in its order.
    fn listed(&self) -> Vec<EpisodeKey> {
        let slug = self.list_slug();
        match &self.page {
            Page::Downloads => self.saved(false).map(|d| d.key.clone()).collect(),
            Page::Files => self.saved(true).map(|d| d.key.clone()).collect(),
            Page::InProgress => self.unfinished.clone(),
            Page::Saved => self.starred.clone(),
            Page::History => self.history.iter().map(|h| h.key.clone()).collect(),
            _ => {
                let shown = self.visible_episodes().iter();
                let shown = shown.filter(|e| !self.is_hidden(e) && e.is_ready());
                shown.map(|e| e.key(slug)).collect()
            }
        }
    }
}

impl App {
    pub(crate) fn more(&mut self, event: More) -> Task<Message> {
        let store = self.store.clone();
        let Some(s) = &mut self.session else {
            // The look also counts before there is a server.
            if let More::SystemLight(on) = event {
                self.system_light(on);
            }
            return Task::none();
        };
        let server = s.client.address().to_owned();
        match event {
            More::ClearSearch => {
                s.search.text.clear();
                s.search.problem = None;
                // Clearing it does not lead away from another page.
                self.find_here();
                let after = Event::More(More::SearchPaused(String::new()));
                return self.event(after).chain(focus(ALL));
            }
            More::SearchFor(text) => {
                s.search.text = text.clone();
                s.search.problem = None;
                let open = if s.page == Page::Search {
                    Task::none()
                } else {
                    self.event(Event::Open(Page::Search))
                };
                self.find_here();
                let wait = self.call(|_| async move {
                    tokio::time::sleep(TYPING).await;
                    Event::More(More::SearchPaused(text))
                });
                return Task::batch([open, wait]);
            }
            More::SearchPaused(text) => {
                if s.search.text == text {
                    return self.find_everywhere();
                }
            }
            More::SearchNow => {
                let text = s.search.text.trim().to_owned();
                if let Some(link) = youtube_link(&text) {
                    s.search.text.clear();
                    let open = self.event(Event::Open(Page::Discover));
                    let _ = self.event(Event::Query(text));
                    return Task::batch([open, self.video(VideoEvent::Look(link))]);
                }
                if is_address(&text) {
                    s.search.text.clear();
                    return self.peek(Peek::Open(Show {
                        feed_url: text,
                        ..Show::default()
                    }));
                }
                self.keep_search();
                return self.find_everywhere();
            }
            More::Found(text, result) => {
                if s.search.text != text {
                    return Task::none();
                }
                s.search.busy = false;
                match result {
                    Ok(found) => return self.take_found(found),
                    // An older server without this search. What is known here is shown already.
                    Err(Error::NotFound(_)) => {}
                    Err(e) => s.search.problem = Some(e.to_string()),
                }
            }
            More::Shows(text, result) => {
                if s.search.text != text {
                    return Task::none();
                }
                match result {
                    Ok(shows) => {
                        let covers = show_covers(&shows);
                        s.search.shows = shows;
                        return self.fetch_covers(covers);
                    }
                    Err(e) => s.search.problem = Some(e.to_string()),
                }
            }
            More::Tab(tab) => {
                s.search.tab = tab;
                s.selected.clear();
            }
            More::ForgetSearches => {
                s.search.before.clear();
                self.try_store(|db, _| db.clear_searches());
            }
            More::Indexed(result) => {
                s.index.busy = false;
                match result {
                    Ok(done) => {
                        // A server that wants a break gets a minute.
                        let age = if done {
                            Duration::ZERO
                        } else {
                            FRESH_ENOUGH - Duration::from_secs(60)
                        };
                        s.index.read_at = Instant::now().checked_sub(age);
                        self.reload_playlists();
                        self.count_unplayed();
                        self.load_time_cut();
                        let covers = match &self.session {
                            Some(s) if matches!(s.page, Page::Playlist(_)) => self.show_playlist(),
                            _ => Task::none(),
                        };
                        return Task::batch([covers, self.playlist_downloads()]);
                    }
                    // The sidebar says when the server is away.
                    Err(Error::Network(_) | Error::Unauthorized(_)) => {}
                    Err(e) => self.problem(e),
                }
            }
            More::New(smart) => {
                s.draft = Some(Playlist {
                    rules: smart.then(Rules::default),
                    sort: if smart {
                        ListSort::Newest
                    } else {
                        ListSort::ByHand
                    },
                    ..Default::default()
                });
                if s.page != Page::Playlists {
                    return self.event(Event::Open(Page::Playlists));
                }
            }
            More::Edit(id) => s.draft = s.playlist(id).cloned(),
            More::Draft(change) => {
                if let Some(p) = &mut s.draft {
                    match change {
                        Draft::Name(name) => p.name = name,
                        Draft::Rules(rules) => p.rules = Some(rules),
                        Draft::AutoDownload(n) => p.auto_download = n,
                        Draft::ShowArchived(on) => p.show_archived = on,
                    }
                }
            }
            More::DropDraft => s.draft = None,
            More::KeepDraft => {
                let Some(mut p) = s.draft.take() else {
                    return Task::none();
                };
                p.name = p.name.trim().to_owned();
                if p.name.is_empty() {
                    p.name = "My playlist".into();
                }
                if let Some(id) = self.try_store(|db, server| db.save_playlist(server, &p)) {
                    self.reload_playlists();
                    let open = self.event(Event::Open(Page::Playlist(id)));
                    return Task::batch([open, self.playlist_downloads()]);
                }
            }
            More::DeletePlaylist(id) => {
                let name = s.playlist(id).map(|p| p.name.clone()).unwrap_or_default();
                let open = s.page == Page::Playlist(id);
                s.draft = None;
                // Only one thing can be taken back at a time.
                let gone = self.remove_now();
                self.try_store(|db, _| db.delete_playlist(id, true));
                if let Some(s) = &mut self.session {
                    s.forget_removed();
                    s.dropped = Some(id);
                }
                self.notice = Some(Notice {
                    undo: true,
                    ..Notice::done(format!("Deleted the playlist {name}."))
                });
                self.reload_playlists();
                let back = if open {
                    self.event(Event::Open(Page::Playlists))
                } else {
                    Task::none()
                };
                return Task::batch([gone, back]);
            }
            More::MovePlaylist(id, by) => {
                let mut ids: Vec<_> = s.playlists.iter().map(|(p, _)| p.id).collect();
                if shift(&mut ids, &id, by) {
                    self.try_store(|db, _| db.order_playlists(&ids));
                    self.reload_playlists();
                }
            }
            More::SortPlaylist(id, sort) => {
                let Some(mut p) = s.playlist(id).cloned() else {
                    return Task::none();
                };
                p.sort = sort;
                self.try_store(|db, server| db.save_playlist(server, &p));
                self.reload_playlists();
                return self.show_playlist();
            }
            More::PlayAll => {
                let all = s.listed();
                let Some(first) = all.first().cloned() else {
                    self.notice = Some(Notice::done("None of these can be played yet."));
                    return Task::none();
                };
                for key in &all {
                    self.remember(key);
                }
                let had = self.session.as_ref().map_or(0, |s| s.up_next.len());
                self.change_up_next(|list| {
                    // What was lined up waits behind the playlist.
                    list.retain(|k| !all.contains(k));
                    list.splice(0..0, all.iter().skip(1).cloned());
                });
                if had > 0 {
                    let text = "What was in Up next comes after this playlist.";
                    self.notice = Some(Notice::done(text));
                }
                return self.play(first);
            }
            More::Put(id, keys, add) => {
                s.selected.clear();
                for key in &keys {
                    self.remember(key);
                }
                let changed = self.try_store(|db, _| db.change_playlist(id, &keys, add));
                self.reload_playlists();
                let name = self.session.as_ref().and_then(|s| s.playlist(id));
                let name = name.map(|p| p.name.clone()).unwrap_or_default();
                let n = changed.unwrap_or(0);
                self.notice = Some(Notice::done(match (n, add) {
                    (0, true) => format!("Already in {name}."),
                    (n, true) => format!("Added {} to {name}.", format::count(n, "episode")),
                    (n, false) => format!("Took {} out of {name}.", format::count(n, "episode")),
                }));
                return self.show_playlist();
            }
            More::PutInNew(keys) => {
                s.selected.clear();
                return self.playlist_of(&keys, "New playlist");
            }
            More::SaveUpNext => {
                let keys = s.up_next.clone();
                return self.playlist_of(&keys, "From Up next");
            }
            More::MoveEpisode(id, key, by) => {
                let mut keys: Vec<_> = s.episodes.iter().map(|e| e.key("")).collect();
                if shift(&mut keys, &key, by) {
                    self.try_store(|db, _| db.order_playlist(id, &keys));
                    return self.show_playlist();
                }
            }
            More::ClearHistory => {
                self.try_store(|db, server| db.clear_history(server));
                self.reload_history();
            }
            More::HideArchived(on) => {
                s.hide_archived = on;
                s.selected.clear();
                self.prefs.show_archived = !on;
                self.keep_prefs();
            }
            More::Set(prefs) => {
                let archive = |p: &Prefs| (p.archive_after, p.archive_starred);
                let changed = archive(&prefs) != archive(&self.prefs);
                self.prefs = prefs;
                self.apply_look();
                self.apply_effects();
                self.keep_prefs();
                self.follow_tray();
                if changed {
                    self.auto_archive();
                }
            }
            More::SystemLight(on) => self.system_light(on),
            More::PickFiles => {
                return self.call(|_| async {
                    let files = rfd::AsyncFileDialog::new()
                        .set_title("Add audio files")
                        .add_filter("Audio", &["mp3", "m4a", "m4b", "mp4", "aac"])
                        .pick_files()
                        .await;
                    let files = files.unwrap_or_default().into_iter();
                    let files = files.map(|f| f.path().to_owned()).collect();
                    Event::More(More::AddFiles(files))
                });
            }
            More::AddFiles(files) => {
                let Some(db) = store.filter(|_| !files.is_empty()) else {
                    return Task::none();
                };
                let root = self.dir.join("episodes");
                return self.call(|_| async move {
                    let copy = tokio::task::spawn_blocking(move || {
                        let (mut added, mut problem) = (Vec::new(), None);
                        for file in files {
                            let name = file.file_stem().unwrap_or_default().to_string_lossy();
                            match db.add_file(&server, &root, &file, &name) {
                                Ok(d) => added.push(d.key),
                                Err(e) => problem = Some(format!("{name}: {e}")),
                            }
                        }
                        (added, problem)
                    });
                    let (added, problem) = copy
                        .await
                        .unwrap_or_else(|e| (Vec::new(), Some(e.to_string())));
                    Event::More(More::FilesAdded(added, problem))
                });
            }
            More::FilesAdded(added, problem) => {
                self.reload_downloads();
                self.load_lists();
                if self.prefs.queue_files {
                    for key in &added {
                        self.queue(key.clone(), Place::Last);
                    }
                }
                match problem {
                    Some(e) => self.problem(e),
                    None => {
                        let n = format::count(added.len(), "file");
                        self.notice = Some(Notice::done(format!("Added {n}.")));
                    }
                }
            }
        }
        Task::none()
    }

    /// Runs something on the store and shows what goes wrong.
    pub(crate) fn try_store<T>(
        &mut self,
        work: impl FnOnce(&minuspod_core::Store, &str) -> Result<T>,
    ) -> Option<T> {
        let (Some(s), Some(db)) = (&self.session, &self.store) else {
            return None;
        };
        match work(db, s.client.address()) {
            Ok(done) => Some(done),
            Err(e) => {
                self.problem(e);
                None
            }
        }
    }

    /// Searches what this PC knows, which takes no time.
    pub(crate) fn find_here(&mut self) {
        let found = self.session.as_ref().and_then(|s| {
            let db = self.store.as_ref()?;
            db.find(s.client.address(), &s.search.text, &s.feeds).ok()
        });
        let Some(s) = &mut self.session else { return };
        let mut found = found.unwrap_or_default();
        s.search.shows.clear();
        s.search.asked.clear();
        s.selected.clear();
        s.episodes = std::mem::take(&mut found.episodes);
        s.episode_total = s.episodes.len() as u64;
        s.search.found = found;
    }

    pub(crate) fn find_everywhere(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let text = s.search.text.clone();
        let words = text.trim().to_owned();
        if words.chars().count() < 2 || is_address(&words) {
            s.search.busy = false;
            return Task::none();
        }
        if s.search.asked == text {
            return Task::none();
        }
        s.search.asked.clone_from(&text);
        s.search.busy = true;
        let (t, w) = (text.clone(), words.clone());
        let mine = self.call(move |c| async move { Event::More(More::Found(t, c.find(&w).await)) });
        let others = self
            .call(move |c| async move { Event::More(More::Shows(text, c.search(&words).await)) });
        Task::batch([mine, others])
    }

    /// Puts what the server found behind what was known here.
    fn take_found(&mut self, mut found: Found) -> Task<Message> {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return Task::none();
        };
        // Without lengths they are still of use.
        let _ = db.complete(s.client.address(), &mut found.episodes);
        for slug in found.podcasts {
            let known = s.feeds.iter().any(|f| f.slug == slug);
            if known && !s.search.found.podcasts.contains(&slug) {
                s.search.found.podcasts.push(slug);
            }
        }
        for mut words in found.spoken {
            words.podcast = s.podcast_name(&words.key.slug).to_owned();
            s.search.found.spoken.push(words);
        }
        if s.page != Page::Search {
            return Task::none();
        }
        for e in found.episodes {
            if !s.episodes.iter().any(|known| known.key("") == e.key("")) {
                s.episodes.push(e);
            }
        }
        s.episode_total = s.episodes.len() as u64;
        self.fetch_episode_covers()
    }

    /// Remembers what was searched for, for the next time.
    pub(crate) fn keep_search(&mut self) {
        let words = self
            .session
            .as_ref()
            .map(|s| s.search.text.trim().to_owned());
        let Some(words) = words.filter(|w| w.chars().count() > 1 && !is_address(w)) else {
            return;
        };
        self.try_store(|db, _| db.add_search(&words));
        self.reload_searches();
    }

    pub(crate) fn reload_searches(&mut self) {
        let before = self.try_store(|db, _| db.searches());
        if let Some(s) = &mut self.session {
            s.search.before = before.unwrap_or_default();
        }
    }

    /// Reads the index of all episodes again if it is too old.
    pub(crate) fn refresh_index(&mut self) -> Task<Message> {
        let (Some(s), Some(store)) = (&mut self.session, self.store.clone()) else {
            return Task::none();
        };
        let looking = matches!(s.page, Page::Playlists | Page::Playlist(_));
        let age = if looking { FRESH } else { FRESH_ENOUGH };
        let fresh = s.index.read_at.is_some_and(|t| t.elapsed() < age);
        if s.index.busy || fresh || !s.feeds_known || !s.online {
            return Task::none();
        }
        s.index.busy = true;
        // Whatever comes of it, the next try has to wait.
        s.index.read_at = Some(Instant::now());
        self.call(|c| async move {
            let read = async {
                let feeds = c.feeds().await?;
                refresh_catalog(&c, &store, &feeds).await
            };
            Event::More(More::Indexed(read.await))
        })
    }

    pub(crate) fn reload_playlists(&mut self) {
        let all = self.try_store(|db, server| {
            let all = db.playlists(server)?.into_iter();
            let counted = all.map(|p| db.playlist_count(server, &p).map(|n| (p, n)));
            counted.collect::<Result<Vec<_>>>()
        });
        if let (Some(s), Some(all)) = (&mut self.session, all) {
            s.playlists = all;
        }
    }

    pub(crate) fn bring_back(&mut self, id: i64) -> Task<Message> {
        self.try_store(|db, _| db.delete_playlist(id, false));
        self.reload_playlists();
        self.notice = Some(Notice::done("The playlist is back."));
        Task::none()
    }

    /// Fills the page of the open playlist.
    pub(crate) fn show_playlist(&mut self) -> Task<Message> {
        let open = self.session.as_ref().and_then(|s| match s.page {
            Page::Playlist(id) => s.playlist(id).cloned(),
            _ => None,
        });
        let Some(p) = open else { return Task::none() };
        let Some(all) = self.try_store(|db, server| db.playlist_episodes(server, &p)) else {
            return Task::none();
        };
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        s.episodes = all;
        s.episode_total = s.episodes.len() as u64;
        s.shown = s.shown.max(crate::app::PAGE_SIZE as usize);
        self.fetch_episode_covers()
    }

    /// Makes a playlist of these episodes and opens it with its name ready to be changed.
    fn playlist_of(&mut self, keys: &[EpisodeKey], name: &str) -> Task<Message> {
        for key in keys {
            self.remember(key);
        }
        let p = Playlist {
            name: name.into(),
            sort: ListSort::ByHand,
            show_archived: true,
            ..Default::default()
        };
        let made = self.try_store(|db, server| {
            let id = db.save_playlist(server, &p)?;
            db.change_playlist(id, keys, true)?;
            Ok(id)
        });
        let Some(id) = made else { return Task::none() };
        self.reload_playlists();
        let open = self.event(Event::Open(Page::Playlist(id)));
        if let Some(s) = &mut self.session {
            // Ready for a name.
            s.draft = Some(Playlist {
                id,
                name: String::new(),
                ..p
            });
        }
        open
    }

    /// Downloads what the playlists want to have on this PC.
    fn playlist_downloads(&mut self) -> Task<Message> {
        let wanted = self.try_store(|db, server| {
            let mut wanted: Vec<(Episode, EpisodeKey)> = Vec::new();
            let here = db.downloads(server)?;
            for p in db.playlists(server)? {
                if p.auto_download == 0 {
                    continue;
                }
                let episodes = db.playlist_episodes(server, &p)?;
                for key in wanted_downloads(&p, &episodes, &here) {
                    let e = episodes.iter().find(|e| e.key("") == key);
                    wanted.extend(e.map(|e| (e.clone(), key)));
                }
            }
            Ok(wanted)
        });
        let mut tasks = Vec::new();
        for (e, key) in wanted.unwrap_or_default() {
            let Some(s) = &mut self.session else { break };
            // Deleting an episode archives it, and then it must not come back.
            if s.archived.contains(&key) {
                continue;
            }
            let podcast = s.podcast_name(&key.slug).to_owned();
            s.known.entry(key.clone()).or_insert(EpisodeInfo {
                key: key.clone(),
                title: e.title.clone(),
                podcast,
                duration: e.duration(),
            });
            tasks.push(self.download(key));
        }
        Task::batch(tasks)
    }

    pub(crate) fn reload_history(&mut self) {
        let all = self.try_store(|db, server| db.history(server));
        if let (Some(s), Some(all)) = (&mut self.session, all) {
            s.history = all;
        }
    }

    pub(crate) fn reload_stats(&mut self) {
        self.note_heard();
        let stats = self.try_store(|db, server| db.stats(server));
        if let Some(s) = &mut self.session {
            s.stats = stats.unwrap_or_default();
        }
    }

    /// Archives what was played long enough ago, if the settings say so.
    pub(crate) fn auto_archive(&mut self) {
        let Some(s) = &self.session else { return };
        let own = s.own.iter().map(|(slug, o)| (slug.clone(), o.archive));
        let own: Vec<_> = own.filter(|(_, a)| *a != Archive::AsEverywhere).collect();
        let (hours, starred) = (self.prefs.archive_after, self.prefs.archive_starred);
        let gone = self.try_store(|db, server| {
            let mut gone = Vec::new();
            if let Some(hours) = hours {
                let others = |slug: &str| own.iter().all(|(o, _)| o != slug);
                gone = db.archive_played_in(server, hours, starred, others)?;
            }
            for (slug, archive) in &own {
                if let Archive::After(hours) = *archive {
                    gone.extend(db.archive_played_in(server, hours, starred, |s| s == slug)?);
                }
            }
            Ok(gone)
        });
        let gone = gone.unwrap_or_default();
        if gone.is_empty() {
            return;
        }
        if let Some(s) = &mut self.session {
            s.archived.extend(gone);
        }
        self.show_released();
    }

    fn system_light(&mut self, on: bool) {
        self.system_light = on;
        self.apply_look();
    }

    pub(crate) fn apply_look(&self) {
        theme::set_accent(self.prefs.accent);
        theme::set_light(match self.prefs.look {
            Look::Dark => false,
            Look::Light => true,
            Look::System => self.system_light,
        });
    }

    /// Notes where an episode was started, to go on from there.
    pub(crate) fn note_list(&mut self, key: &EpisodeKey) {
        let Some(s) = &mut self.session else { return };
        // The queue and the player bar are no lists to go on with.
        if matches!(s.popup, Some((Popup::Queue, _))) {
            return;
        }
        let listed = s.listed();
        if listed.contains(key) {
            s.playing_from = listed;
        }
    }

    /// Fetches the covers of the history.
    pub(crate) fn fetch_history_covers(&mut self) -> Task<Message> {
        let keys = self.session.iter().flat_map(|s| s.history.iter().take(100));
        let covers = keys.map(|h| Cover::Episode(h.key.clone())).collect();
        self.fetch_covers(covers)
    }
}

pub fn is_address(text: &str) -> bool {
    text.starts_with("http://") || text.starts_with("https://")
}

/// Moves one entry up or down. False if it cannot go there.
fn shift<T: PartialEq>(list: &mut [T], what: &T, by: isize) -> bool {
    let from = list.iter().position(|x| x == what);
    let to = from.and_then(|i| i.checked_add_signed(by));
    match (from, to.filter(|to| *to < list.len())) {
        (Some(from), Some(to)) => {
            list.swap(from, to);
            true
        }
        _ => false,
    }
}

/// Whether the episode is one of the listener's own files.
pub fn is_file(key: &EpisodeKey) -> bool {
    key.slug == FILES
}
