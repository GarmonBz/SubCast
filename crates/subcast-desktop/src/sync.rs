//! Keeps progress and Up next the same on all devices. MinusPod does it if it can, from version 2.107.1
//! on. Otherwise a SubCast sync service does, once the user has entered its address. Who has one keeps
//! it until they switch to MinusPod, and can go back.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use iced::Task;
use minuspod_core::{Client, EpisodeKey, Error, Mark, Token};

use crate::{
    app::{App, Event, Message, Page, Session},
    artwork::Cover,
    audio::Order,
    config,
};

/// How soon a change goes out, and how often to look for changes from elsewhere. MinusPod allows
/// 1000 requests an hour.
const SOON: Duration = Duration::from_secs(4);
const REGULAR: Duration = Duration::from_secs(30);
/// How long closing the app may wait for the last position to go out.
const LAST_CHANCE: Duration = Duration::from_secs(3);

type Outcome = Result<Option<Vec<EpisodeKey>>, Error>;

#[derive(Default)]
pub struct Sync {
    /// The sync service that was set up. Without it, MinusPod itself is asked.
    pub service: Option<Client>,
    /// The sync service from before MinusPod's own sync was chosen.
    pub old_service: Option<Client>,
    pub state: State,
    pub address: String,
    pub token: String,
    pub busy: bool,
    pub form_error: Option<String>,
    /// Something changed here that other devices should know soon.
    pub wanted: bool,
    /// Podcasts that stay on this PC, because their address seems to hold a personal key.
    pub held_back: u32,
    quiet_until: Option<Instant>,
}

#[derive(Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Unknown,
    /// This MinusPod server does not keep progress, and there is no sync service.
    Unavailable,
    Done,
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum SyncEvent {
    Due,
    Address(String),
    Token(String),
    Connect,
    Tried(Client, Outcome),
    Finished(Outcome),
    TurnOff,
    /// Tries MinusPod's own sync, and stays with it if that works.
    Switch,
    Switched(Outcome),
    GoBack,
    /// Shares the podcasts with a personal address too.
    ShareAll,
}

impl Sync {
    pub fn every(&self) -> Option<Duration> {
        if self.service.is_none() && self.state == State::Unavailable {
            return None;
        }
        Some(if self.wanted { SOON } else { REGULAR })
    }
}

impl Session {
    fn sync_with(&self) -> Client {
        let service = self.sync.service.as_ref();
        service.unwrap_or(&self.client).clone()
    }
}

impl App {
    /// Sets up syncing for the server that was just connected.
    pub(crate) fn start_sync(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        if let Some((address, resting)) = config::load_sync(&self.dir, s.client.address()) {
            match Client::new(&address, config::load_token(&address)) {
                Ok(client) if resting => s.sync.old_service = Some(client),
                Ok(client) => s.sync.service = Some(client),
                Err(e) => s.sync.form_error = Some(e.to_string()),
            }
            s.sync.address = address;
        }
        self.sync_event(SyncEvent::Due)
    }

    pub(crate) fn sync_event(&mut self, event: SyncEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        match event {
            SyncEvent::ShareAll => {
                let Some(db) = &self.store else {
                    return Task::none();
                };
                if let Err(e) = db.share_held_back(s.client.address()) {
                    self.problem(e);
                    return Task::none();
                }
                s.sync.held_back = 0;
                return self.sync_event(SyncEvent::Due);
            }
            SyncEvent::Address(v) => s.sync.address = v,
            SyncEvent::Token(v) => s.sync.token = v,
            SyncEvent::Due => {
                let quiet = s.sync.quiet_until.is_some_and(|t| t > Instant::now());
                if s.sync.busy || quiet {
                    return Task::none();
                }
                let client = s.sync_with();
                return self.exchange(client, SyncEvent::Finished);
            }
            SyncEvent::Connect => {
                s.sync.form_error = None;
                let client = match Client::new(&s.sync.address, Token::new(&s.sync.token)) {
                    Ok(client) if client.address() == s.client.address() => {
                        let text = "That is your MinusPod server. Enter the address of the sync \
                                    service, which usually ends in :8090.";
                        s.sync.form_error = Some(text.into());
                        return Task::none();
                    }
                    Ok(client) => client,
                    Err(e) => {
                        s.sync.form_error = Some(e.to_string());
                        return Task::none();
                    }
                };
                if s.sync.busy {
                    return Task::none();
                }
                let service = client.clone();
                return self.exchange(client, move |o| SyncEvent::Tried(service.clone(), o));
            }
            SyncEvent::Tried(_, Err(e)) => {
                s.sync.busy = false;
                s.sync.form_error = Some(match e {
                    Error::NotFound(_) => {
                        "There is no SubCast sync service at this address.".into()
                    }
                    e => e.to_string(),
                });
            }
            SyncEvent::Tried(client, Ok(changed)) => {
                let (server, address) = (s.client.address(), client.address());
                let saved = config::save_sync(&self.dir, server, Some((address, false)))
                    .and_then(|()| config::save_token(address, Token::new(&s.sync.token).as_ref()));
                s.sync.address = address.to_owned();
                s.sync.token.clear();
                s.sync.service = Some(client);
                s.sync.old_service = None;
                if let Err(e) = saved {
                    self.problem(e);
                }
                return self.synced(Ok(changed));
            }
            SyncEvent::Finished(outcome) => return self.synced(outcome),
            SyncEvent::TurnOff => {
                if let Some(e) = self.forget_sync() {
                    self.problem(e);
                }
                return self.sync_event(SyncEvent::Due);
            }
            SyncEvent::Switch => {
                s.sync.form_error = None;
                if s.sync.busy || s.sync.service.is_none() {
                    return Task::none();
                }
                let client = s.client.clone();
                return self.exchange(client, SyncEvent::Switched);
            }
            SyncEvent::Switched(Err(e)) => {
                s.sync.busy = false;
                // Whatever changed meanwhile still goes to the service.
                s.sync.wanted = true;
                s.sync.form_error = Some(match e {
                    Error::NotFound(_) => "Your MinusPod server has no sync of its own yet. It \
                                           needs version 2.107.1 or newer. Nothing was changed."
                        .into(),
                    e => format!("{e} Nothing was changed."),
                });
            }
            SyncEvent::Switched(Ok(changed)) => {
                s.sync.old_service = s.sync.service.take();
                self.rest_service(true);
                return self.synced(Ok(changed));
            }
            SyncEvent::GoBack => {
                if s.sync.busy || s.sync.old_service.is_none() {
                    return Task::none();
                }
                s.sync.service = s.sync.old_service.take();
                s.sync.state = State::Unknown;
                s.sync.quiet_until = None;
                self.rest_service(false);
                return self.sync_event(SyncEvent::Due);
            }
        }
        Task::none()
    }

    /// Remembers whether the sync service is only kept for going back.
    fn rest_service(&mut self, resting: bool) {
        let Some(s) = &self.session else { return };
        let service = s.sync.service.as_ref().or(s.sync.old_service.as_ref());
        let service = service.map(|c| (c.address(), resting));
        if let Err(e) = config::save_sync(&self.dir, s.client.address(), service) {
            self.problem(e);
        }
    }

    /// Forgets the sync service and its token. Says what went wrong, if anything did.
    pub(crate) fn forget_sync(&mut self) -> Option<String> {
        let s = self.session.as_mut()?;
        if s.sync.service.is_some() {
            s.sync.state = State::Unknown;
        }
        let service = s.sync.service.take().or(s.sync.old_service.take())?;
        config::save_token(service.address(), None)
            .and_then(|()| config::save_sync(&self.dir, s.client.address(), None))
            .err()
    }

    fn exchange(
        &mut self,
        client: Client,
        then: impl Fn(Outcome) -> SyncEvent + Send + 'static,
    ) -> Task<Message> {
        let (Some(s), Some(store)) = (&mut self.session, self.store.clone()) else {
            return Task::none();
        };
        s.sync.busy = true;
        s.sync.wanted = false;
        let server = s.client.address().to_owned();
        self.call(move |_| async move {
            let outcome = minuspod_core::sync(&client, &store, &server).await;
            Event::Sync(then(outcome))
        })
    }

    fn synced(&mut self, outcome: Outcome) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        s.sync.busy = false;
        if let Some(db) = &self.store {
            s.sync.held_back = db.held_back(s.client.address()).unwrap_or(0);
        }
        let changed = match outcome {
            Ok(changed) => {
                s.sync.state = State::Done;
                changed
            }
            Err(Error::NotFound(_)) if s.sync.service.is_none() => {
                s.sync.state = State::Unavailable;
                None
            }
            Err(e) => {
                if let Error::RateLimited { retry_after_secs } = e {
                    let wait = Duration::from_secs(retry_after_secs.unwrap_or(60));
                    s.sync.quiet_until = Instant::now().checked_add(wait);
                }
                // The next regular exchange tries again. Nothing is lost meanwhile.
                s.sync.state = State::Failed(e.to_string());
                None
            }
        };
        let Some(changed) = changed else {
            return Task::none();
        };
        let before = s.archived.clone();
        self.load_lists();
        let elsewhere = self.deleted_elsewhere(&before);
        self.reload_playlists();
        self.auto_archive();
        self.follow_other_device(&changed);
        let taken = self.take_over();
        if self.session.as_ref().is_some_and(|s| s.page == Page::Stats) {
            self.reload_stats();
        }
        let page = self.session.as_ref().map(|s| s.page.clone());
        let shown = match page {
            Some(Page::Playlist(_)) => self.show_playlist(),
            Some(Page::History) => {
                self.reload_history();
                self.fetch_history_covers()
            }
            _ => Task::none(),
        };
        let Some(s) = &self.session else {
            return Task::none();
        };
        let listed = s.unfinished.iter().chain(&s.up_next);
        let covers = listed.map(|k| Cover::Episode(k.clone())).collect();
        Task::batch([shown, elsewhere, taken, self.fetch_covers(covers)])
    }

    /// Shows what other devices deleted from the server, and the podcasts they added or removed.
    fn deleted_elsewhere(&mut self, before: &HashSet<EpisodeKey>) -> Task<Message> {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return Task::none();
        };
        let server = s.client.address().to_owned();
        let mut gone = db.marked(&server, Mark::Gone).unwrap_or_default();
        gone.retain(|k| s.archived.contains(k) && !before.contains(k));
        let version = db.podcasts_version(&server).unwrap_or_default();
        let podcasts = version != s.podcasts_version;
        s.podcasts_version = version;
        s.lost_audio(&gone);
        self.show_released();
        if podcasts {
            let feeds = self.call(|c| async move { Event::Feeds(c.feeds().await) });
            // Without a server, this app has to read the new ones itself.
            return Task::batch([feeds, self.refresh_episodes(), self.check_when_due()]);
        }
        Task::none()
    }

    /// Has the other devices look at the podcasts again.
    pub(crate) fn podcasts_changed(&mut self) {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        let server = s.client.address();
        let done = db.podcasts_changed(server);
        s.podcasts_version = db.podcasts_version(server).unwrap_or_default();
        if let Err(e) = done {
            self.problem(e);
        }
        self.sync_soon();
    }

    /// Moves the paused episode in the player bar to where another device got to.
    fn follow_other_device(&mut self, changed: &[EpisodeKey]) {
        let Some(s) = &mut self.session else { return };
        let Some(now) = s.now.as_mut().filter(|n| !n.playing) else {
            return;
        };
        let to = match s.listened.get(&now.key) {
            Some(l) if changed.contains(&now.key) => l.position,
            _ => return,
        };
        if (to - now.position).abs() >= 1.0 {
            let order = self.audio.send(Order::Seek(to));
            now.moved(to, order);
        }
    }

    /// Sends stars, bookmarks, playlists and the like soon, if something about them changed.
    pub(crate) fn sync_soon(&mut self) {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        if s.sync.every().is_some() && !s.sync.wanted {
            s.sync.wanted = db.has_unsynced(s.client.address()).unwrap_or(false);
        }
    }

    /// Closes the app, after a short attempt to send the last position.
    pub(crate) fn sync_and_exit(&mut self) -> Task<Message> {
        self.save_position();
        self.tray = None;
        crate::toast::clear();
        let removal = self.remove_now().discard::<Message>();
        removal.chain(self.send_and_exit())
    }

    fn send_and_exit(&self) -> Task<Message> {
        let (Some(s), Some(store)) = (&self.session, self.store.clone()) else {
            return iced::exit();
        };
        let server = s.client.address().to_owned();
        let waiting = store.has_unsynced(&server).unwrap_or(false);
        if !waiting || s.sync.state != State::Done {
            return iced::exit();
        }
        let client = s.sync_with();
        Task::future(async move {
            let last = minuspod_core::sync(&client, &store, &server);
            // What could not be sent goes out at the next start.
            let _ = tokio::time::timeout(LAST_CHANCE, last).await;
        })
        .then(|()| iced::exit())
    }
}
