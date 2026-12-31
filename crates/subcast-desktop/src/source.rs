//! Where the podcasts come from: a MinusPod server, or straight from the publishers.

use std::time::Duration;

use iced::{
    Alignment::Center,
    Length::Fill,
    Task,
    widget::{button, column, container, mouse_area, radio, row, svg},
};
use minuspod_core::{Brought, Checked, Client, Error, bring_along, still_to_bring};
use serde::{Deserialize, Serialize};

use crate::{
    app::{App, Event, Message, Notice, Page, Session},
    config,
    discover::ADDRESS_HINT,
    format,
    panel::setting,
    theme::{self, *},
    view::{El, b, btn, icon, t},
};

/// The app looks for new episodes itself this often.
const CHECK_EVERY: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Server,
    Publishers,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Server => "My MinusPod server",
            Self::Publishers => "Straight from the publishers",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Server => "Your server fetches the episodes and cuts the ads.",
            Self::Publishers => {
                "The app fetches the episodes itself. No server needed, but the ads stay in."
            }
        }
    }

    fn icon<'a>(self, size: u32) -> svg::Svg<'a> {
        match self {
            Self::Server => icon!("server", size, place::PROCESSING),
            Self::Publishers => icon!("feed", size, place::PUBLISHERS),
        }
    }
}

#[derive(Debug, Clone)]
pub enum BringEvent {
    /// How many podcasts of the server are not followed here.
    Left(Option<usize>),
    Go,
    Done(Result<Brought, Error>),
}

impl Session {
    /// Whether a MinusPod server does the work. Without one, all that is about it is left out.
    pub fn served(&self) -> bool {
        self.client.has_server()
    }

    /// The name of the button that takes a podcast away.
    pub fn remove_label(&self) -> &'static str {
        if self.served() {
            "Remove from server"
        } else {
            "Unfollow"
        }
    }

    pub fn add_label(&self) -> &'static str {
        if self.served() {
            "Add to server"
        } else {
            "Follow"
        }
    }

    pub fn remove_icon<'a>(&self, size: u32, color: iced::Color) -> svg::Svg<'a> {
        if self.served() {
            icon!("trash-server", size, color)
        } else {
            icon!("trash", size.min(18), color)
        }
    }

    /// When the app last looked for new episodes, in a few words.
    pub fn checked_text(&self) -> String {
        if self.feeds.is_empty() {
            return "No podcasts yet".into();
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0, |d| d.as_millis() as i64);
        match self.checked_at.map(|at| (now - at) / 60_000) {
            None => "Not checked yet".into(),
            Some(..1) => "Checked just now".into(),
            Some(m @ 1..60) => format!("Checked {} ago", format::count(m as usize, "minute")),
            Some(m @ 60..1440) => {
                format!("Checked {} ago", format::count(m as usize / 60, "hour"))
            }
            Some(m) => format!("Checked {} ago", format::count(m as usize / 1440, "day")),
        }
    }
}

impl App {
    /// Changes over. What belongs to the other source stays as it is.
    pub(crate) fn choose_source(&mut self, to: Source) -> Task<Message> {
        let now = self.session.as_ref().map(|s| match s.served() {
            true => Source::Server,
            false => Source::Publishers,
        });
        if now == Some(to) {
            return Task::none();
        }
        let client = match to {
            Source::Publishers => {
                let Some(store) = self.store.clone() else {
                    self.notice = Some(Notice::problem(
                        "The app cannot open its library, which this needs.",
                    ));
                    return Task::none();
                };
                Client::publishers(store)
            }
            Source::Server => {
                let Some(address) = config::load_server(&self.dir) else {
                    // The change comes once the server has answered.
                    self.setup = true;
                    return self.event(Event::Open(Page::Connection));
                };
                let token = config::load_token(&address);
                self.form.address.clone_from(&address);
                Client::new(&address, token)
            }
        };
        let client = match client {
            Ok(client) => client,
            Err(e) => {
                self.notice = Some(Notice::problem(e));
                return Task::none();
            }
        };
        if to == Source::Server {
            self.form.keep(&client);
        }
        // Whatever can still be taken back has had its chance.
        let last = Task::batch([self.remove_now(), self.server_now()]);
        self.close_player();
        self.notice = config::save_source(&self.dir, Some(to))
            .err()
            .map(Notice::problem);
        self.setup = false;
        let settings = self
            .session
            .as_ref()
            .is_some_and(|s| s.page == Page::Settings);
        let open = self.open(client, None);
        let stay = if settings {
            self.event(Event::Open(Page::Settings))
        } else {
            Task::none()
        };
        Task::batch([last, open, stay])
    }

    /// Without a server the app looks for new episodes itself.
    pub(crate) fn check_when_due(&mut self) -> Task<Message> {
        let Some(s) = self.session.as_mut().filter(|s| !s.served()) else {
            return Task::none();
        };
        if s.checking || std::mem::replace(&mut s.rechecking, true) {
            return Task::none();
        }
        self.call(|c| async move {
            let found = c.check_when_due(CHECK_EVERY).await;
            Event::Rechecked(found.unwrap_or_default(), c.last_checked())
        })
    }

    pub(crate) fn rechecked(&mut self, found: Checked, at: Option<i64>) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        s.rechecking = false;
        if std::mem::replace(&mut s.checked_at, at) == at {
            return Task::none();
        }
        let feeds = self.call(|c| async move { Event::Feeds(c.feeds().await) });
        if found.new == 0 {
            return feeds;
        }
        Task::batch([feeds, self.refresh_episodes()])
    }

    /// Finds out how many podcasts the server has that are not followed here.
    pub(crate) fn count_to_bring(&mut self) -> Task<Message> {
        if self.session.as_ref().is_none_or(Session::served) {
            return Task::none();
        }
        let address = config::load_server(&self.dir);
        if let Some(s) = &mut self.session {
            s.can_bring = address.is_some();
        }
        let Some(address) = address else {
            return Task::none();
        };
        self.call(move |c| async move {
            let Ok(server) = known_server(&address) else {
                return Event::Bring(BringEvent::Left(None));
            };
            let left = match (server.feeds().await, c.feeds().await) {
                (Ok(there), Ok(here)) => Some(still_to_bring(&there, &here)),
                _ => None,
            };
            Event::Bring(BringEvent::Left(left))
        })
    }

    pub(crate) fn bring(&mut self, event: BringEvent) -> Task<Message> {
        let address = config::load_server(&self.dir);
        let store = self.store.clone();
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        match event {
            BringEvent::Left(left) => s.to_bring = left,
            BringEvent::Go => {
                let (Some(address), Some(store)) = (address, store) else {
                    return Task::none();
                };
                if s.served() || std::mem::replace(&mut s.bringing, true) {
                    return Task::none();
                }
                return self.call(move |_| async move {
                    let done = match known_server(&address) {
                        Ok(server) => bring_along(&server, &store).await,
                        Err(e) => Err(e),
                    };
                    Event::Bring(BringEvent::Done(done))
                });
            }
            BringEvent::Done(result) => {
                s.bringing = false;
                match result {
                    Err(e) => self.problem(e),
                    Ok(b) => {
                        let mut text = match b.podcasts {
                            0 => "No new podcast to bring.".to_owned(),
                            n => format!("Brought {}.", format::count(n as usize, "podcast")),
                        };
                        if b.episodes > 0 {
                            let n = format::count(b.episodes as usize, "episode");
                            text += &format!(" Stars and progress came along for {n}.");
                        }
                        if b.failed > 0 {
                            let n = format::count(b.failed as usize, "podcast");
                            text += &format!(" {n} could not be brought.");
                        }
                        self.notice = Some(Notice {
                            problem: b.failed > 0,
                            ..Notice::done(text)
                        });
                    }
                }
                self.reload_downloads();
                self.reload_bookmarks();
                let feeds = self.call(|c| async move { Event::Feeds(c.feeds().await) });
                return Task::batch([feeds, self.count_to_bring()]);
            }
        }
        Task::none()
    }
}

/// The server that was used before.
fn known_server(address: &str) -> Result<Client, Error> {
    Client::new(address, config::load_token(address))
}

/// The first part of the settings.
pub fn group<'a>(s: &Session) -> El<'a> {
    let now = if s.served() {
        Source::Server
    } else {
        Source::Publishers
    };
    let tile = move |source: Source| {
        let names = column![b(source.name(), 15), t(source.about(), 13, TEXT2)]
            .spacing(3)
            .width(Fill);
        let dot = radio("", source, Some(now), Message::Source)
            .size(18)
            .style(move |_, _| radio::Style {
                background: iced::Color::TRANSPARENT.into(),
                dot_color: look(ACCENT),
                border_width: 2.0,
                border_color: look(if source == now { ACCENT } else { TEXT3 }),
                text_color: None,
            });
        let body = row![source.icon(24), names, dot].spacing(14);
        button(body)
            .width(Fill)
            .height(86)
            .padding(16)
            .style(theme::swatch(look(ACCENT), source == now))
            .on_press(Message::Source(source))
    };
    let bring = (!s.served() && s.can_bring).then(|| {
        let label = match s.to_bring {
            _ if s.bringing => "Bringing them".to_owned(),
            Some(0) => "Bring stars and progress".into(),
            Some(n) => format!("Bring {}", format::count(n, "podcast")),
            None => "Bring podcasts".into(),
        };
        let go = Message::Ui(Event::Bring(BringEvent::Go));
        let go = button(b(label, 14))
            .padding([8, 16])
            .style(theme::btn(Kind::Secondary))
            .on_press_maybe((!s.bringing).then_some(go));
        setting(
            "Bring my podcasts along",
            "Copies the podcasts from your server, with stars and progress where the episodes match.",
            go,
        )
    });
    let body = column![
        b("Where podcasts come from", 17),
        row![tile(Source::Server), tile(Source::Publishers)].spacing(14),
        t(
            "Each has its own podcasts, and nothing is lost when you change over.",
            13,
            TEXT3
        ),
        bring,
    ];
    container(body.spacing(14))
        .padding(22)
        .width(Fill)
        .style(theme::panel(BG, 10.0))
        .into()
}

/// The main screen until a source is chosen.
pub fn welcome<'a>() -> El<'a> {
    let card = |source: Source, more: &'static str, label, on| {
        let about = format!("{}{more}", source.about());
        let body = column![
            source.icon(34),
            b(source.name(), 18),
            container(t(about, 14, TEXT2)).height(62),
            btn(label, Kind::Primary, Some(on)),
        ];
        container(body.spacing(12))
            .width(Fill)
            .padding(26)
            .style(theme::card)
    };
    let cards = row![
        card(
            Source::Publishers,
            "",
            "Start",
            Message::Source(Source::Publishers)
        ),
        card(
            Source::Server,
            " You need its address, and its password if it has one.",
            "Connect my server",
            Message::Setup(true)
        ),
    ];
    let body = column![
        b("Welcome to SubCast", 28),
        t(
            "Where should your podcasts come from? You can change this later in Settings.",
            15,
            TEXT2
        ),
        cards.spacing(18),
    ];
    iced::widget::center(body.spacing(14).max_width(765))
        .padding(24)
        .into()
}

/// The ways to the first podcast.
pub fn first_podcast<'a>() -> El<'a> {
    let way = |icon: svg::Svg<'a>, name, hint, on| {
        let names = column![b(name, 15), t(hint, 13, TEXT2)].spacing(2);
        let body = row![icon, names].spacing(18).align_y(Center);
        let body = container(body).width(Fill).padding(18).style(theme::card);
        mouse_area(body)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::Ui(on))
    };
    let body = column![
        b("No podcasts yet", 28),
        way(
            icon!("compass", 24, place::DISCOVER),
            "Discover podcasts",
            "Browse and search, then follow what you like",
            Event::Open(Page::Discover)
        ),
        way(
            icon!("import", 24, place::PODCASTS),
            "Import from another app",
            "An OPML file, which most podcast apps can make",
            Event::Import
        ),
        way(
            icon!("link", 24, place::PLAYLISTS),
            "Enter an address",
            ADDRESS_HINT,
            Event::EnterAddress
        ),
    ];
    iced::widget::center(body.spacing(18).max_width(580))
        .padding(24)
        .into()
}
