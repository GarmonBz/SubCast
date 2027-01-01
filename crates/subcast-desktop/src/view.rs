use iced::{
    Alignment::Center,
    Color, ContentFit, Element, Font,
    Length::Fill,
    widget::{
        button, center, checkbox, column, container, image, mouse_area, opaque, pick_list,
        progress_bar, responsive, rich_text, row, scrollable, space, span, stack, svg, text,
        text::Wrapping, text_input,
    },
};
use minuspod_core::{
    Chore, Details, Download, Episode, EpisodeKey, EpisodeStatus, Feed, Job, Link, Mark, Show,
    Sort, StepState,
};

use crate::{
    actions::{Each, From},
    app::{Active, App, Event, IN_PODCAST, Message, Page, Popup, Session, feed_id},
    artwork::Cover,
    config::Layout,
    config::Order,
    extras::{self, More},
    folders::{FolderEvent, Shelf},
    folders_view, format, html,
    lists::Place,
    pages, player,
    pointer::pointer,
    theme::{self, *},
    work_view,
};

/// The size of the names of settings beside a podcast.
pub const BOLD_LABEL: u32 = 14;

pub type El<'a> = Element<'a, Message>;

/// An icon by the name of its file.
macro_rules! icon {
    ($name:literal, $size:expr, $color:expr) => {
        svg(svg::Handle::from_memory(
            include_bytes!(concat!("../icons/", $name, ".svg")).as_slice(),
        ))
        .width($size)
        .height($size)
        .style(theme::tint($color))
    };
}

pub(crate) use icon;

pub fn t<'a>(s: impl text::IntoFragment<'a>, size: u32, color: Color) -> text::Text<'a> {
    text(s).size(size).style(theme::ink(color))
}

pub fn b<'a>(s: impl text::IntoFragment<'a>, size: u32) -> text::Text<'a> {
    t(s, size, TEXT).font(BOLD)
}

/// One line that is cut off at the edge instead of wrapping.
pub fn line<'a>(s: impl text::IntoFragment<'a>, size: u32, color: Color, font: Font) -> El<'a> {
    container(t(s, size, color).font(font).wrapping(Wrapping::None))
        .width(Fill)
        .clip(true)
        .into()
}

/// An episode title that opens the episode.
pub fn title<'a>(name: &'a str, key: &EpisodeKey, color: Color) -> El<'a> {
    let on = Event::Open(Page::Episode(key.clone()));
    mouse_area(line(name, 14, color, BOLD))
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(Message::Ui(on))
        .into()
}

pub fn btn<'a>(label: &'a str, kind: Kind, on: Option<Message>) -> El<'a> {
    button(text(label).size(14).font(BOLD))
        .padding([8, 16])
        .style(theme::btn(kind))
        .on_press_maybe(on)
        .into()
}

pub fn icon_btn<'a>(icon: svg::Svg<'a>, tip: &'a str, on: Event) -> El<'a> {
    icon_switch(icon, tip, on, false)
}

/// One that is lit while something is on.
pub fn icon_switch<'a>(icon: svg::Svg<'a>, tip: &'a str, on: Event, lit: bool) -> El<'a> {
    use iced::widget::tooltip;
    let b = button(icon)
        .padding(8)
        .style(theme::btn(Kind::Quiet(lit)))
        .on_press(Message::Ui(on));
    let tip = container(t(tip, 12, TEXT))
        .padding([4, 8])
        .style(theme::panel(RAISED, 4.0));
    // Below the button the pointer would cover it.
    tooltip(b, tip, tooltip::Position::Top).into()
}

/// A search box with a cross at its far right, which empties it.
pub fn finder<'a>(
    name: &'static str,
    hint: &str,
    text: &str,
    pad: f32,
    on: impl Fn(String) -> Message + 'a,
    enter: Option<Message>,
    clear: Event,
) -> El<'a> {
    let input = text_input(hint, text)
        .id(name)
        .on_input(on)
        .on_submit_maybe(enter)
        .padding(iced::padding::all(pad).right(38))
        .size(14);
    let cross = (!text.is_empty()).then(|| {
        let cross = icon_btn(icon!("close", 14, TEXT2), "Clear", clear);
        container(cross)
            .align_right(Fill)
            .center_y(Fill)
            .padding(iced::padding::right(4))
    });
    stack![input, cross].into()
}

pub fn root(app: &App) -> El<'_> {
    pointer(window(app), Message::Pointer).into()
}

fn window(app: &App) -> El<'_> {
    let Some(s) = &app.session else {
        let page = if app.setup {
            connect(app)
        } else {
            crate::source::welcome()
        };
        let main = container(stack![page, notice(app)])
            .width(Fill)
            .height(Fill)
            .style(theme::panel(SURFACE, 0.0));
        return row![sidebar(app), main].into();
    };
    let now = s.now.as_ref();
    let page = match (&s.page, now) {
        (Page::Playing, Some(now)) => player::playing(s, now),
        (Page::Narration, Some(now)) => player::narration(s, now),
        // Nothing plays any more.
        (Page::Podcasts | Page::Playing | Page::Narration, _) => shelves(app, s),
        (Page::Podcast(slug), _) => {
            let usual = app.effects_of(slug);
            crate::panel::beside(
                move || s.panel.then(|| crate::panel::panel(s, slug, usual)),
                move || podcast(s, slug),
            )
        }
        (Page::Folder(_), _) => match &s.folding {
            Some(f) => folders_view::editor(s, f),
            None => shelves(app, s),
        },
        (Page::Episode(key), _) => episode(s, key),
        (Page::NewReleases, _) => new_releases(s),
        (Page::UpNext, _) => up_next(s),
        (Page::InProgress, _) => in_progress(s),
        (Page::Saved, _) => saved(s),
        (Page::Discover, _) => crate::discover::discover(s),
        (Page::Preview, _) => crate::preview::preview(s),
        (Page::Sync, _) => sync(s),
        (Page::Downloads, _) => downloads(s),
        (Page::Processing, _) => processing(s),
        (Page::Review, _) => crate::review::page(s),
        (Page::Missed, _) => crate::review::missed(s),
        (Page::Connection, _) => connect(app),
        (Page::Search, _) => pages::search(s),
        (Page::Playlists, _) => pages::playlists(s),
        (Page::Playlist(id), _) => pages::playlist(s, *id),
        (Page::History, _) => pages::history(s),
        (Page::Stats, _) => pages::stats(s),
        (Page::Files, _) => pages::files(s),
        (Page::Settings, _) => pages::settings(app),
        (Page::Licences, _) => crate::licences::list(),
        (Page::Licence(i), _) => crate::licences::one(*i),
        (Page::Server(area, tab), _) => crate::server_view::server_page(s, *area, *tab),
    };
    // Pages about one podcast begin in the colour of its cover.
    let of = match (&s.page, now) {
        (Page::Podcast(slug), _) => Some(s.paint(&feed_key(slug))),
        (Page::Episode(key), _) => Some(s.paint(key)),
        (Page::Playing | Page::Narration, Some(now)) => Some(s.paint(&now.key)),
        _ => None,
    };
    let back = of.map_or(look(SURFACE), |p| p.back);
    let main = container(stack![page, notice(app)])
        .width(Fill)
        .height(Fill)
        .style(theme::fade(back));
    // Reading along gets the whole width.
    let reading = s.page == Page::Narration && now.is_some();
    let side = (!reading).then(|| sidebar(app));
    let shell = column![
        row![side, main].height(Fill),
        now.map(|n| player::bar(app, s, n))
    ];
    // Always a stack, so that a page keeps its place when something opens over it.
    stack![shell, player::popup(app, s)].into()
}

fn notice(app: &App) -> Option<El<'_>> {
    let n = app.notice.as_ref()?;
    let icon = if n.problem {
        icon!("warning", 18, DANGER_TEXT)
    } else {
        icon!("server", 18, OK)
    };
    let close = button(icon!("close", 14, TEXT2))
        .padding(6)
        .style(theme::btn(Kind::Quiet(false)));
    let bar = row![
        icon,
        t(&n.text, 14, TEXT),
        n.undo
            .then(|| btn("Undo", Kind::Secondary, Some(Message::Ui(Event::TakeBack)))),
        close.on_press(Message::DismissNotice)
    ];
    // It floats, so that no row moves under the mouse when it comes and goes.
    let card = container(bar.spacing(12).align_y(Center))
        .padding([8, 14])
        .max_width(760)
        .style(theme::dialog);
    Some(
        container(opaque(card))
            .center_x(Fill)
            .align_bottom(Fill)
            .padding(16)
            .into(),
    )
}

fn connect(app: &App) -> El<'_> {
    let f = &app.form;
    // Without a server this page is for changing over to one.
    let s = app.session.as_ref().filter(|s| s.served());
    let settings = || Message::Ui(Event::Open(Page::Settings));
    let field = |label, hint, value, on: fn(String) -> Message, secure| {
        let input = text_input(hint, value)
            .secure(secure)
            .on_input(on)
            .on_submit(Message::Connect);
        column![t(label, 13, TEXT2), input.padding(12).size(15)].spacing(6)
    };
    let (title, back) = match s {
        Some(_) => ("Your MinusPod server", None),
        None if app.session.is_some() => ("Connect your MinusPod server", Some(settings())),
        None => ("Connect your MinusPod server", Some(Message::Setup(false))),
    };
    let state = s.map(|s| {
        let (text, color) = connection(s);
        t(text, 14, color)
    });
    let label = match (f.busy, s) {
        (true, _) => "Connecting",
        (_, Some(_)) => "Save and connect",
        _ => "Connect",
    };
    let secret = if f.by_token {
        let hint = "Leave empty if the server has no password";
        field("API token", hint, &f.token, Message::Token, true)
    } else {
        let hint = if s.is_some() && !f.token.is_empty() {
            "Only needed to sign in again"
        } else {
            "Leave empty if the server has none"
        };
        let name = "MinusPod password";
        field(name, hint, &f.password, Message::Password, true)
    };
    let hint = if f.by_token {
        "Create a token in MinusPod under Settings, Security."
    } else if f.address.trim().starts_with("https://") {
        "Used once to get a token for this PC, and not saved."
    } else {
        "Used once to get a token for this PC, and not saved. Without https it is sent \
         unencrypted, which is fine at home but not over the internet."
    };
    let other = if f.by_token {
        "Use the password instead"
    } else {
        "Use an API token instead"
    };
    let other = button(t(other, 14, ACCENT))
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(Message::ByToken(!f.by_token));
    let body = column![
        b(title, 28),
        state,
        t(
            "Podcasts, episodes and ad cuts come straight from your own server.",
            15,
            TEXT2
        ),
        field(
            "Server address",
            "http://192.168.1.20:8000",
            &f.address,
            Message::Address,
            false
        ),
        secret,
        t(hint, 13, TEXT3),
        other,
        f.error.as_ref().map(|e| t(e, 14, DANGER_TEXT)),
        row![
            btn(label, Kind::Primary, (!f.busy).then_some(Message::Connect)),
            back.map(|m| btn("Not now", Kind::Secondary, Some(m))),
            s.map(|_| btn("Disconnect", Kind::Secondary, Some(Message::Disconnect))),
        ]
        .spacing(10),
    ];
    center(body.spacing(16).max_width(440)).into()
}

/// How the connection is doing, in a few words.
fn connection(s: &Session) -> (&'static str, Color) {
    match (s.refused, s.online, s.feeds_known) {
        (true, ..) => ("Sign in again", DANGER_TEXT),
        (_, false, _) => ("Not answering", DANGER_TEXT),
        (_, _, false) => ("Connecting", TEXT3),
        _ => ("Connected", TEXT3),
    }
}

/// A line of the menu: its icon, colour, name and number, and the page it opens.
type Entry = (
    fn(Color) -> svg::Svg<'static>,
    Color,
    &'static str,
    usize,
    Page,
);

fn sidebar(app: &App) -> El<'_> {
    // The player bar is high while an ad is marked. In a low window there is only room for the menu then.
    let all = responsive(move |room| menu(app, room.height >= 450.0));
    container(all).width(244).height(Fill).into()
}

fn menu(app: &App, roomy: bool) -> El<'_> {
    let s = app.session.as_ref();
    let item = move |(icon, color, label, count, page): Entry, pad: f32| {
        let on = s.is_some_and(|s| {
            let within = matches!(
                (&s.page, &page),
                (Page::Podcast(_) | Page::Folder(_), Page::Podcasts)
                    | (Page::Preview, Page::Discover)
                    | (Page::Playlist(_), Page::Playlists)
                    | (
                        Page::Server(..) | Page::Licences | Page::Licence(_),
                        Page::Settings
                    )
            );
            s.page == page || within
        });
        // Without a server there is only the welcome.
        let on = on || (s.is_none() && !app.setup && page == Page::Podcasts);
        let n = (count > 0).then(|| t(count.to_string(), 12, TEXT3));
        let name = text(label).size(14).width(Fill).wrapping(Wrapping::None);
        let line = row![icon(color), name, n].spacing(12).align_y(Center);
        let go = match s {
            Some(_) => Message::Ui(Event::Open(page)),
            None => Message::Setup(false),
        };
        button(line)
            .width(Fill)
            .padding([pad, 12.0])
            .style(theme::menu_place(on))
            .on_press(go)
    };
    let n = |count: fn(&Session) -> usize| s.map_or(0, count);
    let here = app.setup || s.is_some_and(|s| s.page == Page::Connection);
    let source = match s {
        // The first screen asks.
        None => None,
        Some(s) if !s.served() => Some((
            icon!("feed", 20, place::PUBLISHERS),
            "From the publishers",
            s.checked_text(),
            TEXT3,
            Message::Ui(Event::Open(Page::Settings)),
        )),
        Some(s) => {
            let host = s.client.address().split("://").last().unwrap_or_default();
            let (state, color) = connection(s);
            Some((
                icon!("server", 20, color),
                host,
                state.to_owned(),
                color,
                Message::Ui(Event::Open(Page::Connection)),
            ))
        }
    };
    let source = source.map(|(icon, name, state, color, go)| {
        let names = column![line(name, 13, TEXT, BOLD), t(state, 12, color)].width(Fill);
        button(row![icon, names].spacing(12).align_y(Center))
            .width(Fill)
            .padding(12)
            .style(theme::btn(if here {
                Kind::Quiet(true)
            } else {
                Kind::Secondary
            }))
            .on_press(go)
    });
    let served = s.is_some_and(Session::served);
    let first: [Entry; 2] = [
        (
            |c| icon!("podcasts", 18, c),
            place::PODCASTS,
            "Podcasts",
            n(|s| s.feeds.len()),
            Page::Podcasts,
        ),
        (
            |c| icon!("compass", 18, c),
            place::DISCOVER,
            "Discover",
            0,
            Page::Discover,
        ),
    ];
    let lists: [Entry; 9] = [
        (
            |c| icon!("new", 18, c),
            place::NEW,
            "New releases",
            0,
            Page::NewReleases,
        ),
        (
            |c| icon!("queue", 18, c),
            place::UP_NEXT,
            "Up next",
            n(|s| s.up_next.len()),
            Page::UpNext,
        ),
        (
            |c| icon!("progress", 18, c),
            place::IN_PROGRESS,
            "In progress",
            n(|s| s.unfinished.len()),
            Page::InProgress,
        ),
        (
            |c| icon!("star", 18, c),
            place::SAVED,
            "Starred and bookmarks",
            n(|s| s.starred.len() + s.bookmarks.len()),
            Page::Saved,
        ),
        (
            |c| icon!("download", 18, c),
            place::DOWNLOADS,
            "Downloads",
            n(|s| s.saved(false).count() + s.active.len()),
            Page::Downloads,
        ),
        (
            |c| icon!("playlist", 18, c),
            place::PLAYLISTS,
            "Playlists",
            n(|s| s.playlists.len()),
            Page::Playlists,
        ),
        (
            |c| icon!("history", 18, c),
            place::HISTORY,
            "History",
            0,
            Page::History,
        ),
        (
            |c| icon!("stats", 18, c),
            place::STATS,
            "Statistics",
            0,
            Page::Stats,
        ),
        (
            |c| icon!("file", 18, c),
            place::FILES,
            "My files",
            n(|s| s.saved(true).count()),
            Page::Files,
        ),
    ];
    let server_places: [Entry; 3] = [
        (
            |c| icon!("server", 18, c),
            place::PROCESSING,
            "Processing",
            n(|s| s.status.jobs.len() + s.status.queue_length as usize),
            Page::Processing,
        ),
        (
            |c| icon!("scissors", 18, c),
            CUT,
            "Cut review",
            n(|s| s.review.waiting as usize),
            Page::Review,
        ),
        (|c| icon!("sync", 18, c), place::SYNC, "Sync", 0, Page::Sync),
    ];
    let last: Entry = (
        |c| icon!("settings", 18, c),
        place::SETTINGS,
        "Settings",
        0,
        Page::Settings,
    );
    // The menu never scrolls. In a low window everything moves closer together.
    let items = responsive(move |room| {
        // The height with the least space between, and what all the space adds to that.
        let (least, more) = (331.0, 306.0);
        let loose = ((room.height - least) / more).clamp(0.0, 1.0);
        let item = |place: Entry| item(place, 1.0 + 8.0 * loose).into();
        let gap = || space().height(4.0 + 8.0 * loose).into();
        let title = container(t("MinusPod server", 12, TEXT3).font(BOLD)).padding(
            iced::padding::top(4.0 + 12.0 * loose)
                .bottom(4.0 * loose)
                .left(12),
        );
        let mut all: Vec<El> = first.clone().map(item).into();
        all.push(gap());
        all.extend(lists.clone().map(item));
        if served {
            all.push(title.into());
            all.extend(server_places.clone().map(item));
            all.push(gap());
        } else {
            all.push(gap());
            all.extend(server_places.last().cloned().map(item));
        }
        all.push(item(last.clone()));
        column(all).spacing(2.0 * loose).into()
    });
    let search = s.filter(|_| roomy).map(pages::search_box);
    container(column![search, items, source.filter(|_| roomy)].spacing(8))
        .width(Fill)
        .height(Fill)
        .padding(12)
        .into()
}

fn sync(s: &Session) -> El<'_> {
    use crate::sync::{State, SyncEvent};
    let f = &s.sync;
    let service = f.service.as_ref();
    let (title, text) = match (&f.state, service) {
        (State::Unknown, _) => ("Checking", "Asking who keeps your progress.".to_owned()),
        (State::Unavailable, _) if !s.served() => (
            "Only on this PC",
            "To sync without a MinusPod server, run the SubCast sync service somewhere and enter its \
             address and token below."
                .into(),
        ),
        (State::Unavailable, _) => (
            "Only on this PC",
            "Your MinusPod server does not keep listening progress yet. Update it to version 2.107.1 \
             or newer, or run the SubCast sync service next to it and enter its address and token below."
                .into(),
        ),
        (State::Failed(e), _) => (
            "Not syncing right now",
            format!("{e} Your changes are kept here and sent later."),
        ),
        (State::Done, Some(c)) => ("In sync", format!("Through {}.", c.address())),
        (State::Done, None) => ("In sync", "Your MinusPod server keeps it.".into()),
    };
    let color = match f.state {
        State::Done => OK,
        State::Failed(_) => DANGER_TEXT,
        _ => TEXT,
    };
    let on = |e| Some(Message::Ui(Event::Sync(e)));
    let now = btn(
        "Sync now",
        Kind::Secondary,
        on(SyncEvent::Due).filter(|_| !f.busy),
    );
    let head = header("Sync", now);
    let status = column![
        b(title, 17).color(look(color)),
        t(text, 14, TEXT2),
        (!s.served() && service.is_some()).then(|| {
            let text = if f.held_back > 0 {
                "The other podcasts you follow are the same on all devices."
            } else {
                "The podcasts you follow are the same on all devices."
            };
            t(text, 14, TEXT3)
        }),
        t(
            "Positions, played marks, Up next, statistics, stars, bookmarks, playlists and history follow \
             you to every device that runs SubCast. So do archived and deleted episodes. Downloads stay on this PC. \
             Everything keeps working offline.",
            14,
            TEXT3
        ),
    ]
    .spacing(8);
    let free = |e| on(e).filter(|_| !f.busy);
    if service.is_some() && !s.served() {
        let off = btn(
            "Stop using this service",
            Kind::Secondary,
            free(SyncEvent::TurnOff),
        );
        let held = (f.held_back > 0).then(|| {
            column![
                b(
                    format!(
                        "{} only on this PC",
                        format::count(f.held_back as usize, "podcast")
                    ),
                    15
                ),
                t(
                    "The address seems to be for you alone, as with podcasts you pay for. Shared, it is \
                     kept in your sync service, where its key can be read.",
                    14,
                    TEXT2
                ),
                btn("Share too", Kind::Secondary, free(SyncEvent::ShareAll)),
            ]
            .spacing(12)
        });
        return page(head, column![status, held, off].spacing(28).max_width(560));
    }
    if service.is_some() {
        let switch = column![
            b("Sync without this service", 15),
            t(
                "MinusPod 2.107.1 and newer can sync by itself, with the sign-in you already have. The \
                 first time, this PC sends it everything it knows. Switch all your devices: until then they \
                 do not see each other's changes. The service is kept, so that you can go back.",
                14,
                TEXT2
            ),
            f.form_error.as_ref().map(|e| t(e, 14, DANGER_TEXT)),
            row![
                btn("Switch to MinusPod", Kind::Primary, free(SyncEvent::Switch)),
                btn(
                    "Stop using this service",
                    Kind::Secondary,
                    free(SyncEvent::TurnOff)
                ),
            ]
            .spacing(12),
        ];
        let all = column![status, switch.spacing(12)];
        return page(head, all.spacing(28).max_width(560));
    }
    if let Some(old) = &f.old_service {
        let back = column![
            b("Your sync service", 15),
            t(
                format!(
                    "{} is no longer used on this PC. Let it run until all your devices have switched.",
                    old.address()
                ),
                14,
                TEXT2
            ),
            row![
                btn("Go back", Kind::Secondary, free(SyncEvent::GoBack)),
                btn("Forget it", Kind::Secondary, free(SyncEvent::TurnOff)),
            ]
            .spacing(12),
        ];
        let all = column![status, back.spacing(12)];
        return page(head, all.spacing(28).max_width(560));
    }
    if f.state == State::Done {
        return page(head, status.max_width(560));
    }
    let field = |label, hint, value, change: fn(String) -> SyncEvent, secure| {
        let input = text_input(hint, value)
            .secure(secure)
            .on_input(move |v| Message::Ui(Event::Sync(change(v))))
            .on_submit(Message::Ui(Event::Sync(SyncEvent::Connect)));
        column![t(label, 13, TEXT2), input.padding(12).size(15)].spacing(6)
    };
    let form = column![
        field(
            "Sync service address",
            "http://192.168.1.20:8090",
            &f.address,
            SyncEvent::Address,
            false
        ),
        field(
            "Token",
            "Printed by: subcast-sync token",
            &f.token,
            SyncEvent::Token,
            true
        ),
        f.form_error.as_ref().map(|e| t(e, 14, DANGER_TEXT)),
        btn(
            "Turn on sync",
            Kind::Primary,
            on(SyncEvent::Connect).filter(|_| !f.busy)
        ),
    ];
    page(
        head,
        column![status, form.spacing(16)].spacing(28).max_width(560),
    )
}

pub fn header<'a>(title: &'a str, actions: impl Into<El<'a>>) -> El<'a> {
    row![b(title, 28), space().width(Fill), actions.into()]
        .align_y(Center)
        .into()
}

pub fn page<'a>(head: impl Into<El<'a>>, body: impl Into<El<'a>>) -> El<'a> {
    let body = container(body)
        .width(Fill)
        .padding(iced::padding::horizontal(36).bottom(24));
    column![
        container(head).padding([24, 36]),
        scrollable(body).width(Fill).height(Fill)
    ]
    .into()
}

pub fn empty<'a>(title: &'a str, hint: &'a str) -> El<'a> {
    container(column![b(title, 17), t(hint, 14, TEXT2)].spacing(6))
        .padding([24, 0])
        .into()
}

/// The episode's own cover, or else its podcast's.
pub fn episode_cover<'a>(s: &'a Session, key: &EpisodeKey, podcast: &'a str, size: f32) -> El<'a> {
    match s.artwork.get(&Cover::Episode(key.clone())) {
        Some(art) => picture(art, size),
        None => cover(s, &key.slug, podcast, size),
    }
}

pub fn picture<'a>(art: &image::Handle, size: f32) -> El<'a> {
    image(art.clone())
        .width(size)
        .height(size)
        .content_fit(ContentFit::Cover)
        .border_radius(6)
        .into()
}

pub fn cover<'a>(s: &'a Session, slug: &str, name: &'a str, size: f32) -> El<'a> {
    match s.artwork.get(&Cover::Feed(slug.into())) {
        Some(art) => picture(art, size),
        None => {
            let small = size < 80.0;
            let label = if small {
                name.get(..1).unwrap_or("?")
            } else {
                name
            };
            center(b(label, if small { 18 } else { 15 }).align_x(Center))
                .width(size)
                .height(size)
                .padding(8)
                .clip(true)
                .style(theme::panel(LINE, 6.0))
                .into()
        }
    }
}

/// The podcasts, with the settings of the ticked ones beside them.
fn shelves<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let usual = app.usual_effects();
    crate::panel::beside(
        move || crate::bulk::panel(s, usual),
        move || podcasts(app, s),
    )
}

fn settings_btn<'a>(s: &Session) -> El<'a> {
    button(
        row![
            icon!("settings", 16, ACCENT),
            text("Podcast settings")
                .size(14)
                .font(BOLD)
                .wrapping(Wrapping::None)
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([8, 14])
    .style(theme::framed)
    .on_press(Message::Ui(Event::Panel(!s.panel)))
    .into()
}

fn podcasts<'a>(app: &'a App, s: &'a Session) -> El<'a> {
    let layout = app.prefs.layout;
    let as_ = |icon: fn(Color) -> svg::Svg<'static>, tip, to| {
        let ink = if layout == to { ACCENT } else { TEXT2 };
        icon_btn(icon(ink), tip, Event::Layout(to))
    };
    let import = (!s.importing).then_some(Message::Ui(Event::Import));
    let folder = match &s.page {
        Page::Folder(id) => s.folder(id),
        _ => None,
    };
    if matches!(s.page, Page::Folder(_)) && folder.is_none() {
        let hint = "It was deleted here or on another device. Its podcasts are still there.";
        return page(
            header("Folder", space()),
            empty("This folder is gone", hint),
        );
    }
    let head = header(
        "Podcasts",
        row![
            as_(|c| icon!("tiles", 20, c), "Tiles", Layout::Tiles),
            as_(|c| icon!("list", 20, c), "List", Layout::List),
            as_(|c| icon!("details", 20, c), "Details", Layout::Details),
            space().width(8),
            btn(
                if s.importing {
                    "Importing"
                } else {
                    "Import OPML"
                },
                Kind::Secondary,
                import
            ),
            btn(
                "Export OPML",
                Kind::Secondary,
                (!s.feeds.is_empty()).then_some(Message::Ui(Event::Export))
            ),
            btn(
                "Add podcast",
                Kind::Primary,
                Some(Message::Ui(Event::Open(Page::Discover)))
            ),
        ]
        .spacing(6)
        .align_y(Center),
    );
    let head = folder.map_or(head, folders_view::head);
    let head = column![crate::update::offer(app), head].spacing(16);
    let shelves = s.shelves(app.prefs.order);
    if folder.is_some() && shelves.is_empty() && s.feeds_known {
        return page(
            head,
            empty("This folder is empty", "Edit it to choose its podcasts."),
        );
    }
    if shelves.is_empty() || s.staying().is_empty() && folder.is_none() {
        if !s.served() && s.feeds_known {
            return column![
                container(crate::update::offer(app)).padding(24),
                crate::source::first_podcast()
            ]
            .into();
        }
        let (title, hint) = if s.refused {
            (
                "The server needs you to sign in again",
                "Open the connection at the bottom left and enter your MinusPod password.",
            )
        } else if !s.feeds_known && s.online {
            ("Loading your podcasts", "")
        } else if !s.feeds_known {
            (
                "Your server is not answering",
                "Downloads can still be played. The podcasts appear as soon as it is back.",
            )
        } else {
            (
                "No podcasts yet",
                "Add one, or import a list from another app. Your server then removes the ads.",
            )
        };
        return page(head, empty(title, hint));
    }
    let all = shelves.iter().all(|shelf| match shelf {
        Shelf::Single(f) => s.picked.contains(&f.slug),
        Shelf::Folder(..) => true,
    });
    let n = s.picked.len();
    let tick = checkbox(all && n > 0)
        .label(if n > 0 {
            format!("{n} selected")
        } else {
            "Select all".into()
        })
        .text_size(14)
        .on_toggle(|on| Message::Ui(Event::PickAll(on)));
    let remove = Event::RemoveFeeds(s.picked.iter().cloned().collect());
    // Without a server they come by name.
    let orders = Order::ALL
        .into_iter()
        .filter(|o| s.served() || *o != Order::Server);
    let by = match app.prefs.order {
        Order::Server if !s.served() => Order::Name,
        by => by,
    };
    let order = pick_list(orders.collect::<Vec<_>>(), Some(by), |by| {
        Message::Ui(Event::Folder(FolderEvent::Order(by)))
    });
    let bar = row![
        tick,
        (n > 0).then(|| btn(s.remove_label(), Kind::Danger, Some(Message::Ui(remove)))),
        (n > 0).then(|| folders_view::put_picked(s)),
        (n > 0).then(|| settings_btn(s)),
        space().width(Fill),
        (n == 0 && folder.is_none()).then(folders_view::new_folder_btn),
        // What is ticked needs the room.
        (n == 0).then(|| order.padding([8, 10]).text_size(14).width(160)),
    ]
    .spacing(12)
    .height(36)
    .align_y(Center);
    let head = column![head, bar].spacing(10);
    match layout {
        Layout::Tiles => {
            let tiles = responsive(move |size| {
                const GAP: f32 = 20.0;
                let width = size.width - 72.0;
                // As many as fit, and all of them together as wide as the page.
                let fit = ((width + GAP) / (160.0 + GAP)).floor().max(1.0);
                let tile = ((width - GAP * (fit - 1.0)) / fit).floor();
                let rows = shelves.chunks(fit as usize).map(|shelves| {
                    let tiles = shelves.iter().map(|shelf| match shelf {
                        Shelf::Single(f) => podcast_tile(s, f, tile),
                        Shelf::Folder(f, inside) => folders_view::tile(s, f, inside, tile),
                    });
                    row(tiles).spacing(GAP).into()
                });
                let all = container(column(rows).spacing(22))
                    .width(Fill)
                    .padding(iced::padding::horizontal(36).bottom(24));
                scrollable(all).width(Fill).height(Fill).into()
            });
            column![container(head).padding([24, 36]), tiles].into()
        }
        Layout::List => {
            let rows = shelves.iter().map(|shelf| shelf_line(s, shelf, false));
            page(head, column(rows).spacing(2))
        }
        Layout::Details => {
            let name = |text, width: f32| t(text, 12, TEXT3).font(BOLD).width(width);
            let names = row![
                space().width(16.0 + 14.0 + 34.0),
                t("Podcast", 12, TEXT3).font(BOLD).width(Fill),
                name("Author", 170.0),
                name("Episodes", 70.0),
                name(if s.served() { "Ready" } else { "" }, 60.0),
                name("Latest", 100.0),
                space().width(38),
            ];
            let names = container(names.spacing(14)).padding([0, 12]);
            let rows = shelves.iter().map(|shelf| shelf_line(s, shelf, true));
            page(head, column![names, column(rows)].spacing(8))
        }
    }
}

fn shelf_line<'a>(s: &'a Session, shelf: &Shelf<'a>, details: bool) -> El<'a> {
    match shelf {
        Shelf::Single(f) => podcast_line(s, f, details),
        Shelf::Folder(f, inside) => folders_view::list_line(s, f, inside, details),
    }
}

fn open_podcast(f: &Feed) -> Message {
    Message::Ui(Event::Open(Page::Podcast(f.slug.clone())))
}

fn podcast_tick<'a>(s: &Session, f: &Feed) -> El<'a> {
    let slug = f.slug.clone();
    checkbox(s.picked.contains(&f.slug))
        .on_toggle(move |on| Message::Ui(Event::Pick(slug.clone(), on)))
        .into()
}

fn podcast_tile<'a>(s: &'a Session, f: &'a Feed, size: f32) -> El<'a> {
    let state = match f.last_refresh_error {
        Some(_) => line("Could not refresh", 13, DANGER_TEXT, FONT),
        None => line(
            match s.unplayed.get(&f.slug) {
                Some(n @ 1..) => format!("{n} new"),
                _ => ready_text(s, f),
            },
            13,
            TEXT3,
            FONT,
        ),
    };
    let cell = column![
        cover(s, &f.slug, f.name(), size),
        line(f.name(), 14, TEXT, BOLD),
        state
    ]
    .spacing(4)
    .width(size);
    let cell = button(cell)
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(open_podcast(f));
    let tick = container(podcast_tick(s, f))
        .padding(5)
        .style(theme::panel(BG.scale_alpha(0.75), 6.0));
    let menu = Message::Ui(Event::Popup(Popup::Podcast(f.slug.clone())));
    mouse_area(stack![cell, container(tick).padding(8)])
        .on_right_press(menu)
        .into()
}

/// Without a server every episode can be played.
fn ready_text(s: &Session, f: &Feed) -> String {
    if s.served() {
        format!("{} of {} ready", f.processed_count, f.episode_count)
    } else {
        format::count(f.episode_count as usize, "episode")
    }
}

fn podcast_line<'a>(s: &'a Session, f: &'a Feed, details: bool) -> El<'a> {
    let ready = ready_text(s, f);
    let failed = f.last_refresh_error.is_some();
    let author = f.author.as_deref().unwrap_or_default();
    let name = mouse_area(line(f.name(), 14, TEXT, BOLD))
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(open_podcast(f));
    let date = f.last_episode_date.as_deref().and_then(format::date);
    let cells = if details {
        let number = |n: u64, width: f32| t(n.to_string(), 13, TEXT2).width(width);
        let latest = if failed {
            t("Refresh failed", 13, DANGER_TEXT)
        } else {
            t(date.unwrap_or_default(), 13, TEXT2)
        };
        row![
            podcast_tick(s, f),
            cover(s, &f.slug, f.name(), 34.0),
            name,
            container(t(author, 13, TEXT2).wrapping(Wrapping::None))
                .width(170)
                .clip(true),
            number(f.episode_count, 70.0),
            if s.served() {
                number(f.processed_count, 60.0)
            } else {
                t("", 13, TEXT2).width(60)
            },
            latest.width(100),
        ]
    } else {
        row![
            podcast_tick(s, f),
            cover(s, &f.slug, f.name(), 48.0),
            column![
                name,
                (!author.is_empty()).then(|| line(author, 13, TEXT2, FONT))
            ]
            .width(Fill),
            if failed {
                t("Could not refresh", 13, DANGER_TEXT)
            } else {
                t(ready, 13, TEXT2)
            },
        ]
    };
    let remove = icon_btn(
        s.remove_icon(22, TEXT2),
        s.remove_label(),
        Event::RemoveFeeds(vec![f.slug.clone()]),
    );
    let menu = Message::Ui(Event::Popup(Popup::Podcast(f.slug.clone())));
    let cells = cells.push(remove).spacing(14).align_y(Center);
    mouse_area(
        container(cells)
            .padding([if details { 4 } else { 7 }, 12])
            .style(theme::panel(
                if s.picked.contains(&f.slug) {
                    RAISED
                } else {
                    Color::TRANSPARENT
                },
                6.0,
            )),
    )
    .on_right_press(menu)
    .into()
}

/// Stands for a podcast as a whole.
fn feed_key(slug: &str) -> EpisodeKey {
    EpisodeKey {
        slug: slug.to_owned(),
        episode_id: String::new(),
    }
}

fn podcast<'a>(s: &'a Session, slug: &'a str) -> El<'a> {
    let feed = s.feeds.iter().find(|f| f.slug == slug);
    let name = feed.map_or(slug, Feed::name);
    let show = feed_key(slug);
    let mut about = s.details_of(&show).unwrap_or_default();
    let author = if about.author.is_empty() {
        feed.and_then(|f| f.author.clone()).unwrap_or_default()
    } else {
        about.author.clone()
    };
    let mut facts = vec![format::count(s.episode_total as usize, "episode")];
    facts.extend(about.categories.iter().take(4).cloned());
    let toggle = if s.show_about {
        "Hide details"
    } else {
        "About this show"
    };
    let info = column![
        b(name, 28),
        (!author.is_empty()).then(|| t(author, 14, TEXT2)),
        line(facts.join("  ·  "), 14, TEXT3, FONT),
        row![
            (!s.episodes.is_empty()).then(|| btn(
                "Play all",
                Kind::Cover(s.paint(&show)),
                Some(extras::more(More::PlayAll))
            )),
            settings_btn(s),
            (about != Details::default()).then(|| btn(
                toggle,
                Kind::Quiet(true),
                Some(Message::Ui(Event::ToggleAbout))
            )),
        ]
        .spacing(8),
    ]
    .width(Fill);
    let back = icon_btn(
        icon!("back", 20, TEXT2),
        "Back",
        // A folder, if that is where it was opened.
        Event::Open(match s.trail.last() {
            Some(folder @ Page::Folder(_)) => folder.clone(),
            _ => Page::Podcasts,
        }),
    );
    let title = row![back, cover(s, slug, name, 96.0), info.spacing(4)]
        .spacing(18)
        .align_y(Center);
    let search = finder(
        IN_PODCAST,
        "Search episode titles",
        &s.filter,
        10.0,
        |text| Message::Ui(Event::Filter(text)),
        None,
        Event::ClearFilter,
    );
    let sort = pick_list(Sort::ALL, Some(s.sort), |by| Message::Ui(Event::SortBy(by)))
        .padding(10)
        .text_size(14)
        .width(160);
    let head = column![
        title,
        row![
            search,
            check_btn(s, Some(slug)),
            pages::archived_btn(s),
            sort
        ]
        .spacing(10)
        .align_y(Center)
    ]
    .spacing(18);
    let listed = s.episodes.iter().filter(|e| !s.is_hidden(e)).count();
    let list_head = |head| column![head, select_bar(s, listed)].spacing(12);
    if s.show_about {
        let server = work_view::podcast(&mut about);
        return page(head, column![facts_of(about, true), server].spacing(26));
    }
    if s.episodes.is_empty() {
        let (title, hint) = if s.loading {
            ("Loading episodes", "")
        } else if !s.filter.trim().is_empty() {
            ("No matches", "No episode title contains that.")
        } else {
            ("No episodes", "There are none for this podcast yet.")
        };
        return page(head, empty(title, hint));
    }
    page(list_head(head), episode_list(s))
}

/// Has the server look for new episodes now.
fn check_btn<'a>(s: &Session, slug: Option<&str>) -> El<'a> {
    let label = if s.checking {
        "Checking"
    } else {
        "Check for episodes"
    };
    let go = Event::CheckFeeds(slug.map(str::to_owned));
    btn(
        label,
        Kind::Secondary,
        (!s.checking).then_some(Message::Ui(go)),
    )
}

pub fn open_link(url: &str) -> Message {
    Message::Ui(Event::OpenLink(url.to_owned()))
}

/// Show notes, with links that open in the browser.
pub fn notes<'a>(source: &str) -> El<'a> {
    let all = html::paragraphs(source).into_iter().map(|p| {
        let pieces = p.into_iter().map(|piece| {
            let color = if piece.link.is_some() { ACCENT } else { TEXT2 };
            let font = if piece.bold { BOLD } else { FONT };
            span(piece.text)
                .color(look(color))
                .font(font)
                .link_maybe(piece.link)
        });
        rich_text(pieces.collect::<Vec<_>>())
            .size(15)
            .width(Fill)
            .on_link_click(|url: String| open_link(&url))
            .into()
    });
    column(all).spacing(10).max_width(860).into()
}

pub fn section<'a>(name: &'a str, body: impl Into<El<'a>>) -> El<'a> {
    column![b(name, 17), body.into()].spacing(10).into()
}

/// Everything the publisher says. Tags the app has no place for are listed as they are.
pub fn facts_of<'a>(d: Details, is_show: bool) -> El<'a> {
    let said = d.notes();
    let link = |l: &Link| -> El<'a> {
        let name = if l.title.is_empty() { &l.url } else { &l.title };
        button(t(name.clone(), 14, ACCENT))
            .padding(0)
            .style(|_, _| button::Style::default())
            .on_press(open_link(&l.url))
            .into()
    };
    let mut rows: Vec<(String, El)> = Vec::new();
    let mut fact = |name: &str, value: String| {
        if !value.is_empty() {
            rows.push((name.to_owned(), t(value, 14, TEXT).width(Fill).into()));
        }
    };
    fact("Author", d.author);
    let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
    fact("Season", number(d.season));
    fact("Episode", number(d.number));
    fact("Type", format::stage_or_empty(&d.kind));
    fact("Categories", d.categories.join(", "));
    fact("Language", d.language);
    let explicit = d.explicit.map(|e| if e { "Yes" } else { "No" });
    fact("Explicit", explicit.unwrap_or_default().into());
    let done = d.processed_at.as_deref().and_then(format::date);
    fact("Processed", done.unwrap_or_default());
    if d.ads_removed > 0 {
        fact("Ads removed", d.ads_removed.to_string());
    }
    fact(
        "File size",
        d.file_size.map(format::size).unwrap_or_default(),
    );
    fact("Copyright", d.copyright);
    for (name, value) in d.other {
        fact(&name, value);
    }
    if !d.link.is_empty() {
        let site = Link {
            title: String::new(),
            url: d.link,
        };
        rows.insert(0, ("Website".into(), link(&site)));
    }
    let people = d.people.iter().map(|p| {
        let role = if p.role.is_empty() { "Host" } else { &p.role };
        let name = t(p.name.clone(), 14, TEXT).width(Fill);
        let web = Link {
            title: "Profile".into(),
            url: p.link.clone(),
        };
        let web = (!p.link.is_empty()).then(|| link(&web));
        row![
            t(format::stage_or_empty(role), 14, TEXT3).width(190),
            name,
            web
        ]
        .spacing(14)
        .into()
    });
    let people = (!d.people.is_empty()).then(|| section("People", column(people).spacing(6)));
    let funding = (!d.funding.is_empty())
        .then(|| section("Support", column(d.funding.iter().map(link)).spacing(6)));
    let facts = (!rows.is_empty()).then(|| {
        let rows = rows.into_iter().map(|(name, value)| {
            row![t(name, 14, TEXT3).width(190), value]
                .spacing(14)
                .into()
        });
        section("Details", column(rows).spacing(6))
    });
    let text = (!said.is_empty())
        .then(|| section(if is_show { "About" } else { "Show notes" }, notes(&said)));
    column![text, people, funding, facts]
        .spacing(26)
        .max_width(980)
        .into()
}

fn episode<'a>(s: &'a Session, key: &'a EpisodeKey) -> El<'a> {
    let mut d = s.details_of(key).unwrap_or_default();
    let known = s.known.get(key);
    let listed = s.episodes.first();
    let name = listed.map(|e| e.title.as_str());
    let name = name
        .or(known.map(|k| k.title.as_str()))
        .unwrap_or("Episode");
    let podcast = s.podcast_name(&key.slug);
    let back = icon_btn(
        icon!("back", 20, TEXT2),
        "Back",
        Event::Open(s.back.clone()),
    );
    let show = Message::Ui(Event::Open(Page::Podcast(key.slug.clone())));
    let cover = mouse_area(episode_cover(s, key, podcast, 96.0))
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(show.clone());
    let from = button(t(podcast, 15, s.paint(key).ink))
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(show);
    let head = row![
        back,
        cover,
        column![b(name, 24), from].spacing(6).width(Fill)
    ]
    .spacing(18)
    .align_y(Center);
    // The same row as in the lists, so every action is here too.
    let actions: Option<El> = match listed {
        Some(e) => Some(episode_row(s, "", e)),
        None => known_row(s, key, vec![play_btn(s, key), played_btn(s, key)]),
    };
    let chapters = (!d.chapters.is_empty()).then(|| {
        let all = d.chapters.clone();
        let paint = s.paint(key);
        let rows = all.into_iter().enumerate().map(|(i, c)| {
            let number = player::chapter_number(i, true, &paint);
            let at = t(format::duration(c.start_time), 14, paint.ink).width(70);
            let cells = row![number, at, t(c.title, 14, TEXT).width(Fill)];
            button(cells.spacing(10).align_y(Center))
                .padding([6, 8])
                .width(Fill)
                .style(theme::btn(Kind::Quiet(false)))
                .on_press(Message::Ui(Event::PlayFrom(key.clone(), c.start_time)))
                .into()
        });
        section("Chapters", column(rows))
    });
    let transcript = (!d.transcript.is_empty()).then(|| {
        let label = if s.show_transcript {
            "Hide transcript"
        } else {
            "Show transcript"
        };
        let words = std::mem::take(&mut d.transcript);
        let words = if d.segments.is_empty() {
            words
        } else {
            let passages = minuspod_core::passages(&d.segments);
            let words = passages.iter().map(player::words);
            words.collect::<Vec<_>>().join("\n\n")
        };
        column![
            btn(
                label,
                Kind::Secondary,
                Some(Message::Ui(Event::ToggleTranscript))
            ),
            s.show_transcript.then(|| t(words, 15, TEXT2).width(Fill))
        ]
        .spacing(14)
        .max_width(860)
    });
    let marks: Vec<_> = player::bookmarks_of(s, key)
        .map(|b| player::bookmark_row(b, None))
        .collect();
    let marks = (!marks.is_empty()).then(|| section("Bookmarks", column(marks)));
    let work = work_view::episode(s, &mut d);
    let original = work_view::original(s, &d);
    let body = column![
        actions,
        progress_of(s, key),
        marks,
        chapters,
        facts_of(d, false),
        work,
        transcript,
        original
    ];
    page(head, body.spacing(26))
}

/// What the server does to remove the ads, or how long the episode still has to wait for that.
fn progress_of<'a>(s: &'a Session, key: &EpisodeKey) -> Option<El<'a>> {
    // While a preview plays, the player tells how far it is.
    if s.followed_work() != Some(key) || s.early.as_ref().is_some_and(|p| p.0 == *key) {
        return None;
    }
    let stop = |name| {
        let go = Message::Ui(Event::Cancel(key.clone()));
        btn(name, Kind::Secondary, Some(go))
    };
    let inside: El = if let Some(j) = s.status.job(key) {
        let head = row![
            b("Removing ads", 16).width(Fill),
            j.took().map(|x| t(x, 14, TEXT2)),
            stop("Stop")
        ];
        let steps = j.steps().into_iter().map(|step| {
            let (mark, ink) = match step.state {
                StepState::Done => (icon!("check", 18, OK), TEXT),
                StepState::Now => (icon!("scissors", 18, CUT), CUT),
                StepState::Later => (icon!("circle", 18, TEXT3), TEXT3),
            };
            let now = step.state == StepState::Now;
            let name = t(step.name, 15, ink).font(if now { BOLD } else { FONT });
            let bar = step.part.map(|part| {
                progress_bar(0.0..=1.0, part)
                    .girth(4)
                    .style(theme::bar(CUT))
            });
            row![
                mark,
                column![name, bar].spacing(7).width(Fill),
                t(step.text, 14, CUT)
            ]
            .spacing(12)
            .align_y(Center)
            .into()
        });
        let head = head.spacing(16).align_y(Center);
        column![head, column(steps).spacing(11)].spacing(14).into()
    } else {
        let waits = s.status.waits(key);
        let is_next = s.status.queued_episodes.first().map(Job::key).as_ref() == Some(key);
        let movable = waits.filter(|j| j.priority.is_some() && !is_next);
        let first = movable.map(|_| {
            let go = Message::Ui(Event::MoveInLine(key.clone(), true));
            btn("Do it next", Kind::Secondary, Some(go))
        });
        let words = column![
            b(s.status.place(key), 16),
            waits.and_then(Job::waited).map(|x| t(x, 14, TEXT2)),
            waits.and_then(|j| j.held.clone()).map(|x| t(x, 14, CUT))
        ];
        let words = words.spacing(3).width(Fill);
        row![icon!("history", 22, CUT), words, first, stop("Take out")]
            .spacing(12)
            .align_y(Center)
            .into()
    };
    let card = container(inside)
        .padding(20)
        .width(Fill)
        .max_width(980)
        .style(theme::panel(RAISED, 10.0));
    Some(card.into())
}

fn new_releases(s: &Session) -> El<'_> {
    let head = header("New releases", check_btn(s, None));
    if s.episodes.is_empty() {
        let (title, hint) = if s.loading {
            ("Loading new releases", "")
        } else {
            ("Nothing new", "New episodes of your podcasts show up here.")
        };
        return page(head, empty(title, hint));
    }
    let bar = select_bar(s, s.visible_episodes().len());
    page(column![head, bar].spacing(10), episode_list(s))
}

/// Ticks everything on the page, and does things with all that is ticked.
pub fn select_bar(s: &Session, listed: usize) -> El<'_> {
    let n = s.selected.len();
    let label = if n > 0 {
        format!("{n} selected")
    } else {
        "Select all".into()
    };
    let tick = checkbox(n > 0 && n >= listed)
        .label(label)
        .text_size(14)
        .on_toggle(|on| Message::Ui(Event::SelectAll(on)));
    let act = |label, kind, each| btn(label, kind, Some(Message::Ui(Event::Selected(each))));
    let here = s.downloads.iter().any(|d| s.selected.contains(&d.key));
    let mut all: Vec<El> = vec![container(tick).height(36).align_y(Center).into()];
    if n > 0 {
        all.push(act("Play last", Kind::Secondary, Each::Queue));
        if s.page != Page::Downloads {
            all.push(act("Download", Kind::Secondary, Each::Download));
        }
        // Takes the stars away once everything chosen has one.
        let starred = s.selected.iter().all(|k| s.starred.contains(k));
        let label = if starred { "Remove stars" } else { "Star" };
        all.push(act(label, Kind::Secondary, Each::Star(!starred)));
        all.push(act("Mark played", Kind::Secondary, Each::Played));
        if s.page != Page::Downloads {
            all.push(act("Archive", Kind::Secondary, Each::Archive));
        }
        all.push(act("Add to playlist", Kind::Secondary, Each::AddTo));
        if let Page::Playlist(id) = s.page
            && s.playlist(id).is_some_and(|p| p.rules.is_none())
        {
            let out = More::Put(id, s.selected.iter().cloned().collect(), false);
            all.push(btn("Take out", Kind::Secondary, Some(extras::more(out))));
        }
        if here {
            let from = Each::Delete(From::ThisPc);
            all.push(act("Delete from this PC", Kind::Danger, from));
        }
        if s.served() {
            let from = Each::Delete(From::Server);
            all.push(act("Delete from server", Kind::Danger, from));
        }
    }
    row(all)
        .spacing(8)
        .align_y(Center)
        .wrap()
        .vertical_spacing(8)
        .into()
}

pub fn episode_list(s: &Session) -> El<'_> {
    let shown = s.visible_episodes();
    let more = (s.episode_total > shown.len() as u64).then(|| {
        btn(
            "Show more",
            Kind::Secondary,
            (!s.loading).then_some(Message::Ui(Event::MoreEpisodes)),
        )
    });
    let slug = s.list_slug();
    let rows = shown.iter().filter(|e| !s.is_hidden(e));
    let rows = column(rows.map(|e| episode_row(s, slug, e))).spacing(2);
    column![rows, more].spacing(12).into()
}

/// Keeps the buttons of all rows in line where one has fewer.
fn gap<'a>() -> El<'a> {
    space().width(34).into()
}

/// Adds to Up next, or takes out what is already there.
pub fn queue_btns<'a>(s: &Session, key: &EpisodeKey) -> [El<'a>; 2] {
    let next = icon_btn(
        icon!("next", 18, TEXT2),
        "Play next",
        Event::Queue(key.clone(), Place::Next),
    );
    let last = if s.up_next.contains(key) {
        icon_btn(
            icon!("queue", 18, ACCENT),
            "Remove from Up next",
            Event::Unqueue(key.clone()),
        )
    } else {
        icon_btn(
            icon!("last", 18, TEXT2),
            "Play last",
            Event::Queue(key.clone(), Place::Last),
        )
    };
    [next, last]
}

/// Stars an episode to find it again under Starred, or takes the star away.
pub fn star_btn<'a>(s: &Session, key: &EpisodeKey) -> El<'a> {
    let on = s.starred.contains(key);
    let set = Event::SetMark(key.clone(), Mark::Starred, !on);
    if on {
        icon_btn(icon!("star-full", 18, STAR), "Remove star", set)
    } else {
        icon_btn(icon!("star", 18, STAR), "Star", set)
    }
}

pub fn played_btn<'a>(s: &Session, key: &EpisodeKey) -> El<'a> {
    let played = s.listened.get(key).is_some_and(|l| l.finished);
    let on = Event::SetPlayed(key.clone(), !played);
    if played {
        icon_btn(icon!("check", 18, OK), "Mark as unplayed", on)
    } else {
        icon_btn(icon!("check", 18, TEXT2), "Mark as played", on)
    }
}

/// Puts an episode away, or takes it back out. It is beside every episode, so its picture tells
/// which of the two it does.
pub fn archive_btn<'a>(s: &Session, key: &EpisodeKey) -> Option<El<'a>> {
    if crate::extras::is_file(key) {
        return None;
    }
    let away = s.archived.contains(key);
    let on = Event::PutAway(key.clone(), !away);
    Some(if away {
        icon_btn(icon!("unarchive", 18, ACCENT), "Unarchive", on)
    } else {
        icon_btn(icon!("archive", 18, TEXT2), "Archive", on)
    })
}

/// One button for each place an episode can be deleted from.
fn delete_btns<'a>(s: &Session, key: &EpisodeKey, on_server: bool) -> [El<'a>; 2] {
    let saved = s.downloads.iter().any(|d| d.key == *key);
    let delete = |from| Event::Delete(vec![key.clone()], from);
    let busy = s.deleting.contains(key);
    let pc = if saved && !busy {
        let icon = icon!("trash", 18, TEXT2);
        icon_btn(icon, "Delete from this PC", delete(From::ThisPc))
    } else {
        gap()
    };
    let server = if on_server && !busy {
        let icon = icon!("trash-server", 22, DANGER_TEXT);
        icon_btn(icon, "Delete from server", delete(From::Server))
    } else {
        gap()
    };
    [pc, server]
}

fn more_btn<'a>(key: &EpisodeKey) -> El<'a> {
    let menu = Event::Popup(Popup::Episode(key.clone()));
    icon_btn(icon!("more", 18, TEXT2), "More", menu)
}

/// Opens the episode's menu on a right click.
fn with_menu<'a>(row: impl Into<El<'a>>, key: &EpisodeKey) -> El<'a> {
    let menu = Event::Popup(Popup::Episode(key.clone()));
    mouse_area(row).on_right_press(Message::Ui(menu)).into()
}

fn tick<'a>(s: &Session, key: &EpisodeKey) -> El<'a> {
    let on = s.selected.contains(key);
    let key = key.clone();
    checkbox(on)
        .on_toggle(move |on| Message::Ui(Event::Select(key.clone(), on)))
        .into()
}

fn cut_text(seconds: f64) -> String {
    format!("{} cut", format::duration(seconds))
}

/// A row of a list kept on this PC.
pub fn known_row<'a>(s: &'a Session, key: &EpisodeKey, buttons: Vec<El<'a>>) -> Option<El<'a>> {
    let info = s.known.get(key)?;
    let current = s.now.as_ref().is_some_and(|n| n.key == *key);
    let cut = s.cuts.get(key).copied().map_or(String::new(), cut_text);
    let details = responsive(move |size| {
        // The time must be seen whole, so the podcast's name makes room.
        let room = match wide(&cut) {
            0.0 => size.width,
            taken => size.width - taken - 14.0,
        };
        let word = |text, color| t(text, 13, color).wrapping(Wrapping::None);
        let cut = (!cut.is_empty()).then(|| word(cut.clone(), CUT));
        let name = shorten(&info.podcast, room);
        let name = (!name.is_empty()).then(|| word(name, TEXT2));
        row![name, cut].spacing(14).into()
    })
    .height(18);
    let names = column![
        title(
            &info.title,
            key,
            if current { s.paint(key).ink } else { TEXT }
        ),
        container(details).width(Fill).clip(true)
    ]
    .spacing(2);
    let state = if let Some(a) = s.active.get(key) {
        row![t(format!("Downloading {}", percent(a)), 13, ACCENT)]
    } else {
        let left = format::remaining(s.listened.get(key).copied(), info.duration);
        row![heard_bar(s, key), t(left, 13, TEXT2)].spacing(8)
    };
    let cells = row![
        episode_cover(s, key, &info.podcast, 44.0),
        names,
        star_btn(s, key),
        state.width(180).align_y(Center),
        row(buttons)
            .push(archive_btn(s, key))
            .push(more_btn(key))
            .spacing(4)
    ];
    let row = container(cells.spacing(12).align_y(Center)).padding([6, 12]);
    Some(with_menu(row, key))
}

fn up_next(s: &Session) -> El<'_> {
    let left: f64 = s.up_next.iter().map(|k| s.time_left(k)).sum();
    let mut summary = format::count(s.up_next.len(), "episode");
    if left > 0.0 {
        summary = format!("{summary}, {} left", format::duration(left));
    }
    let clear = (!s.up_next.is_empty()).then_some(Message::Ui(Event::ClearQueue));
    let head = header(
        "Up next",
        row![
            t(summary, 14, TEXT2),
            btn(
                "Shuffle",
                Kind::Secondary,
                (s.up_next.len() > 1).then_some(Message::Ui(Event::Shuffle))
            ),
            btn(
                "Save as playlist",
                Kind::Secondary,
                (!s.up_next.is_empty()).then_some(extras::more(More::SaveUpNext))
            ),
            btn("Clear", Kind::Secondary, clear)
        ]
        .spacing(14)
        .align_y(Center),
    );
    if s.up_next.is_empty() {
        return page(
            head,
            empty(
                "Nothing lined up",
                "Choose Play next or Play last on an episode. They play one after another.",
            ),
        );
    }
    let end = s.up_next.len() - 1;
    let rows = s.up_next.iter().enumerate().filter_map(|(i, key)| {
        let arrow = |icon, tip, by| icon_btn(icon, tip, Event::MoveInQueue(key.clone(), by));
        let buttons = vec![
            play_btn(s, key),
            if i > 0 {
                arrow(icon!("up", 18, TEXT2), "Move up", -1)
            } else {
                gap()
            },
            if i < end {
                arrow(icon!("down", 18, TEXT2), "Move down", 1)
            } else {
                gap()
            },
            played_btn(s, key),
            icon_btn(
                icon!("close", 18, TEXT2),
                "Remove",
                Event::Unqueue(key.clone()),
            ),
        ];
        known_row(s, key, buttons)
    });
    page(head, column(rows).spacing(2))
}

fn in_progress(s: &Session) -> El<'_> {
    let head = b("In progress", 28);
    if s.unfinished.is_empty() {
        return page(
            head,
            empty(
                "Nothing started",
                "Episodes you stop part way through wait here.",
            ),
        );
    }
    let rows = s.unfinished.iter().filter_map(|key| {
        let mut buttons = vec![play_btn(s, key)];
        buttons.extend(queue_btns(s, key));
        buttons.push(played_btn(s, key));
        known_row(s, key, buttons)
    });
    page(head, column(rows).spacing(2))
}

fn saved(s: &Session) -> El<'_> {
    let head = b("Starred and bookmarks", 28);
    if s.starred.is_empty() && s.bookmarks.is_empty() {
        let hint = "Press the star beside an episode to keep it for later, or the bookmark button while one plays.";
        return page(head, empty("Nothing kept yet", hint));
    }
    let starred = s.starred.iter().filter_map(|key| {
        let mut buttons = vec![play_btn(s, key)];
        buttons.extend(queue_btns(s, key));
        known_row(s, key, buttons)
    });
    let starred =
        (!s.starred.is_empty()).then(|| section("Starred episodes", column(starred).spacing(2)));
    let marks = s.bookmarks.iter().map(|b| {
        let name = s.known.get(&b.key).map_or("Episode", |k| k.title.as_str());
        player::bookmark_row(b, Some(name))
    });
    let marks = (!s.bookmarks.is_empty()).then(|| section("Bookmarks", column(marks)));
    page(head, column![starred, marks].spacing(26))
}

/// Room for eight icon buttons.
const BUTTONS_WIDTH: f32 = 8.0 * 34.0 + 7.0 * 2.0;
const SHORT_WIDTH: f32 = 5.0 * 34.0 + 4.0 * 2.0;
/// The bar of a started episode, with the space beside it.
const BAR_ROOM: f32 = 96.0 + 8.0;
/// A podcast's name gets this much before anything else is left out.
const NAME_ROOM: f32 = 150.0;

/// About how wide small text is. Rather too much than too little.
fn wide(text: &str) -> f32 {
    text.chars().count() as f32 * 6.3
}

/// The text, or as much of it as there is room for.
pub fn shorten(text: &str, room: f32) -> String {
    if wide(text) <= room {
        return text.to_owned();
    }
    let fits = (room / 6.3) as usize;
    if fits < 5 {
        return String::new();
    }
    let start: String = text.chars().take(fits - 1).collect();
    format!("{}…", start.trim_end())
}

pub fn episode_row<'a>(s: &'a Session, slug: &'a str, e: &'a Episode) -> El<'a> {
    // Rows of the combined recents feed belong to another feed.
    let key = e.key(slug);
    let feed = s.feeds.iter().find(|f| f.slug == key.slug);
    let art = episode_cover(s, &key, feed.map_or(slug, Feed::name), 40.0);
    let saved = s.downloads.iter().any(|d| d.key == key);
    let active = s.active.get(&key);
    let current = s.now.as_ref().is_some_and(|n| n.key == key);
    let length = format::remaining(s.listened.get(&key).copied(), s.length_of(&key, e));
    let job = s
        .status
        .jobs
        .iter()
        .find(|j| j.slug == key.slug && j.episode_id == key.episode_id);

    let deleting = s.deleting.contains(&key);
    let (label, color) = match (active, job) {
        _ if deleting => ("Deleting".into(), DANGER_TEXT),
        (Some(a), _) => (format!("Downloading {}", percent(a)), ACCENT),
        (_, Some(j)) => (format!("{} {:.0}%", j.stage_name(), j.progress), CUT),
        _ if e.is_busy() => ("Queued".into(), CUT),
        _ if saved => ("On this PC".into(), OK),
        _ if e.is_ready() && !s.served() => (String::new(), TEXT2),
        _ if e.is_ready() => ("Ready on server".into(), TEXT2),
        _ if e.status == EpisodeStatus::Streamed => ("Preview".into(), CUT),
        _ if e.has_failed() => ("Failed".into(), DANGER_TEXT),
        _ if e.audio_removed => ("Deleted from server".into(), TEXT3),
        _ => ("Not processed".into(), TEXT3),
    };
    let cut = match e.time_saved {
        known if known >= 1.0 => cut_text(known),
        // The list of new releases leaves it out.
        _ if e.is_ready() => s.cuts.get(&key).copied().map_or(String::new(), cut_text),
        _ => String::new(),
    };
    let playable = saved || (e.is_ready() && active.is_none());
    let early = !playable && active.is_none() && s.allows_early(&key, e);
    let here = s.early.as_ref().is_some_and(|p| p.0 == key);
    let action = if active.is_some() {
        icon_btn(
            icon!("close", 18, TEXT2),
            "Stop download",
            Event::StopDownload(key.clone()),
        )
    } else if e.is_busy() {
        icon_btn(
            icon!("close", 18, TEXT2),
            "Cancel processing",
            Event::Cancel(key.clone()),
        )
    } else if !saved && e.is_ready() {
        icon_btn(
            icon!("download", 18, TEXT),
            "Download",
            Event::Download(key.clone()),
        )
    } else {
        gap()
    };
    let played = played_btn(s, &key);
    let more = more_btn(&key);
    let away = archive_btn(s, &key);
    let [pc, server] = delete_btns(s, &key, e.is_ready() && s.served());
    // The settings beside the list take room. Everything that is left out is in the menu.
    let short = s.panel && matches!(s.page, Page::Podcast(_));
    let buttons = if short && playable {
        let [_, last] = queue_btns(s, &key);
        row![play_btn(s, &key), last, action, away, more]
    } else if short && !here && active.is_none() && !e.is_busy() {
        let (label, go) = if early {
            ("Play now", Event::Play(key.clone()))
        } else {
            let label = if e.has_failed() { "Retry" } else { "Process" };
            (label, Event::Process(key.clone()))
        };
        let go = btn(label, Kind::Secondary, Some(Message::Ui(go)));
        row![space().width(Fill), go, away, more]
    } else if short {
        row![space().width(Fill), action, away, more]
    } else if playable {
        let [_, last] = queue_btns(s, &key);
        row![
            (!s.served()).then(gap),
            play_btn(s, &key),
            last,
            action,
            played,
            away,
            pc,
            s.served().then_some(server),
            more
        ]
    } else if early && here {
        // Its other buttons are for what is finished.
        let stop = e.is_busy().then_some(action);
        row![
            play_btn(s, &key),
            space().width(Fill),
            stop,
            played,
            away,
            more
        ]
    } else if active.is_none() && !e.is_busy() {
        let label = if e.has_failed() { "Retry" } else { "Process" };
        let go = Some(Message::Ui(Event::Process(key.clone())));
        let go = btn(label, Kind::Secondary, go);
        if early {
            let now = Some(Message::Ui(Event::Play(key.clone())));
            let now = btn("Play now", Kind::Primary, now);
            let buttons = row![now, go].spacing(6);
            row![space().width(Fill), buttons, played, away, more]
        } else {
            row![space().width(Fill), go, played, away, gap(), gap(), more]
        }
    } else {
        row![
            space().width(Fill),
            action,
            played,
            away,
            gap(),
            gap(),
            more
        ]
    };
    let buttons = buttons.spacing(2).align_y(Center);
    let date = e
        .published
        .as_deref()
        .and_then(format::date)
        .unwrap_or_default();
    // The page itself says which podcast it is, unless the rows come from many.
    let from = (key.slug != slug).then(|| s.podcast_name(&key.slug).to_owned());
    let archived = if s.archived.contains(&key) {
        "Archived"
    } else {
        ""
    };
    let word = |text: String, color| {
        let some = !text.is_empty();
        some.then(|| t(text, 13, color).wrapping(Wrapping::None))
    };
    let state = if short { label.clone() } else { String::new() };
    let (from, error) = (
        from.unwrap_or_default(),
        e.error.clone().unwrap_or_default(),
    );
    let line = {
        let key = key.clone();
        let started = s.listened.get(&key).is_some_and(|l| !l.finished);
        move |room: f32| {
            // What must be seen whole comes first, then the podcast's name and the bar.
            let parts = [&state, &date, &length, &cut, archived];
            let used = parts.iter().filter(|p| !p.is_empty()).count() as f32;
            let rest: f32 = parts.iter().map(|p| wide(p)).sum::<f32>() + used * 14.0;
            let name = wide(&from).min(NAME_ROOM);
            let tight = room < rest + name;
            // In a narrow window the date goes first and then the length, not the time cut.
            let over = rest - room;
            let length = if over > wide(&date) + 14.0 {
                ""
            } else {
                &length
            };
            let date = if over > 0.0 { "" } else { &date };
            let bar = started && room >= rest + name + BAR_ROOM;
            let left = room - rest - if bar { BAR_ROOM } else { 0.0 };
            let from = shorten(&from, left);
            let state = match state.as_str() {
                "Ready on server" if tight => "On server".into(),
                _ => state.clone(),
            };
            let bar = bar.then(|| heard_bar(s, &key)).flatten();
            row![
                word(state, color),
                word(from, TEXT2),
                word(date.to_owned(), TEXT2),
                // The time that is left has its bar beside it.
                (!length.is_empty()).then(|| row![bar, word(length.to_owned(), TEXT2)].spacing(8)),
                word(cut.clone(), CUT),
                // The button to take it out again says so too.
                (!tight).then(|| word(archived.into(), TEXT3)).flatten(),
                word(error.clone(), DANGER_TEXT),
            ]
            .spacing(if tight { 10 } else { 14 })
        }
    };
    let details = responsive(move |size| line(size.width).into()).height(18);
    let names = column![
        title(
            &e.title,
            &key,
            if current { s.paint(&key).ink } else { TEXT }
        ),
        container(details).width(Fill).clip(true)
    ]
    .spacing(2);
    let cells = row![
        // Only lists can be ticked. The page of one episode uses this row too.
        (!matches!(s.page, Page::Episode(_))).then(|| tick(s, &key)),
        art,
        names.width(Fill),
        star_btn(s, &key),
        (!short).then(|| t(label, 13, color).width(112)),
        container(buttons).width(if short { SHORT_WIDTH } else { BUTTONS_WIDTH }),
    ];
    let fill = if s.selected.contains(&key) {
        RAISED
    } else {
        Color::TRANSPARENT
    };
    let row = container(cells.spacing(12).align_y(Center))
        .height(56)
        .align_y(Center)
        .padding([0, 12])
        .style(theme::panel(fill, 6.0));
    with_menu(row, &key)
}

/// Shows pause while this very episode is playing.
pub fn play_btn<'a>(s: &Session, key: &EpisodeKey) -> El<'a> {
    let playing = s.now.as_ref().is_some_and(|n| n.key == *key && n.playing);
    let (on, ink) = (Event::Play(key.clone()), s.paint(key).ink);
    if playing {
        icon_btn(icon!("pause", 18, ink), "Pause", on)
    } else {
        icon_btn(icon!("play", 18, ink), "Play", on)
    }
}

/// How far an episode that was started has been heard. The small picture is how it sounds.
pub fn heard_bar<'a>(s: &Session, key: &EpisodeKey) -> Option<El<'a>> {
    let l = s.listened.get(key).filter(|l| !l.finished)?;
    if l.position < 1.0 || l.duration <= 0.0 {
        return None;
    }
    let (paint, part) = (s.paint(key), l.position / l.duration);
    let bar = match s.shapes.small(key, &paint, part) {
        Some(picture) => image(picture)
            .width(96)
            .height(18)
            .content_fit(ContentFit::Fill)
            .into(),
        None => container(
            progress_bar(0.0..=1.0, part as f32)
                .length(96)
                .girth(4)
                .style(theme::bar(paint.fill)),
        )
        .height(18)
        .align_y(Center)
        .into(),
    };
    Some(bar)
}

fn percent(a: &Active) -> String {
    match a.total {
        Some(total) if total > 0 => format!("{}%", a.got * 100 / total),
        _ => format::size(a.got),
    }
}

fn downloads(s: &Session) -> El<'_> {
    let bytes = |keep: &dyn Fn(&Download) -> bool| {
        s.saved(false).filter(|d| keep(d)).map(|d| d.bytes).sum()
    };
    let summary = if s.selected.is_empty() {
        format!("{} on this PC", format::size(bytes(&|_| true)))
    } else {
        format!(
            "{} selected, {}",
            s.selected.len(),
            format::size(bytes(&|d| s.selected.contains(&d.key)))
        )
    };
    let head = header("Downloads", t(summary, 14, TEXT2));
    let count = s.saved(false).count();
    if count == 0 && s.active.is_empty() {
        return page(
            head,
            empty(
                "Nothing downloaded",
                "Open a podcast and download an episode to keep it on this PC.",
            ),
        );
    }
    let bar = select_bar(s, count);
    let head = column![head, bar].spacing(10);
    let mut active: Vec<_> = s.active.iter().collect();
    active.sort_by_key(|(key, _)| *key);
    let active = active.into_iter().map(|(key, a)| {
        let done = a
            .total
            .filter(|t| *t > 0)
            .map_or(0.0, |t| a.got as f32 / t as f32);
        let bar = progress_bar(0.0..=1.0, done)
            .girth(4)
            .style(theme::bar(ACCENT));
        let stop = icon_btn(
            icon!("close", 18, TEXT2),
            "Stop download",
            Event::StopDownload(key.clone()),
        );
        let body = column![line(&a.title, 14, TEXT, BOLD), bar]
            .spacing(8)
            .width(Fill);
        container(
            row![body, t(percent(a), 13, ACCENT).width(70), stop]
                .spacing(16)
                .align_y(Center),
        )
        .padding(12)
        .into()
    });
    let saved = s.saved(false).map(|d| {
        let on = s.selected.contains(&d.key);
        let body = column![
            title(&d.title, &d.key, TEXT),
            line(&d.podcast, 13, TEXT2, FONT)
        ]
        .spacing(2);
        let cells = row![
            tick(s, &d.key),
            episode_cover(s, &d.key, &d.podcast, 44.0),
            body,
            star_btn(s, &d.key),
            heard_bar(s, &d.key),
            t(
                format::remaining(s.listened.get(&d.key).copied(), None),
                13,
                TEXT2
            ),
            t(format::size(d.bytes), 13, TEXT2),
            row![play_btn(s, &d.key)]
                .push(archive_btn(s, &d.key))
                .extend(delete_btns(s, &d.key, true))
                .push(more_btn(&d.key))
                .spacing(2),
        ];
        let fill = if on { RAISED } else { Color::TRANSPARENT };
        let row = container(cells.spacing(16).align_y(Center))
            .padding(10)
            .style(theme::panel(fill, 6.0));
        with_menu(row, &d.key)
    });
    page(head, column(active.chain(saved)).spacing(4))
}

/// What the server says about its queue as a whole.
fn queue_facts(s: &Session) -> El<'_> {
    let rows = s.status.facts().into_iter().map(|f| {
        let color = if f.warns { CUT } else { TEXT };
        row![
            t(f.name, 14, TEXT2).width(150),
            t(f.text, 14, color).width(Fill)
        ]
        .spacing(16)
        .into()
    });
    container(column![b("The queue", 16), column(rows).spacing(8)].spacing(12))
        .padding(20)
        .width(Fill)
        .style(theme::panel(RAISED, 10.0))
        .into()
}

fn trouble_panel<'a>(rows: Vec<El<'a>>) -> El<'a> {
    container(column(rows).spacing(20))
        .padding(20)
        .width(Fill)
        .style(theme::panel(RAISED, 10.0))
        .into()
}

/// How many failed episodes are listed at first.
const LATEST: usize = 3;

/// Failed episodes and podcasts that do not update. Nothing if all is well.
fn trouble(s: &Session) -> Option<El<'_>> {
    // What is running or waiting by now has its own place on the page.
    let failed = s.trouble.episodes.iter();
    let failed: Vec<_> = failed
        .filter(|e| s.status.job(&e.key()).is_none() && s.status.waits(&e.key()).is_none())
        .collect();
    let stuck = &s.trouble.feeds;
    let undone: Vec<_> = s.chores.iter().filter(|c| c.failed).collect();
    if failed.is_empty() && stuck.is_empty() && undone.is_empty() {
        return None;
    }
    let small = |text: String, color| t(text, 13, color).width(Fill);
    let head = |icon: svg::Svg<'static>, text: String| {
        row![icon, b(text, 16), space().width(Fill)]
            .spacing(10)
            .align_y(Center)
    };
    let episodes = (!failed.is_empty()).then(|| {
        let n = failed.len();
        let name = match n {
            1 => "1 failed episode".into(),
            _ => format!("{n} failed episodes"),
        };
        let all = failed.iter().map(|e| e.key()).collect();
        let all = Message::Ui(Event::TryAgain(all));
        let top = head(icon!("warning", 18, DANGER_TEXT), name)
            .push((n > 1).then(|| btn("Try all again", Kind::Secondary, Some(all))));
        let shown = if s.all_trouble { n } else { LATEST };
        let mut rows: Vec<El<'_>> = Vec::new();
        for e in failed.iter().take(shown) {
            let key = e.key();
            let about = match &e.when {
                Some(when) => format!("{}  ·  {when}", e.podcast),
                None => e.podcast.clone(),
            };
            let outlook = e.outlook().map(|x| {
                let color = if e.again { place::IN_PROGRESS } else { TEXT2 };
                small(x.into(), color)
            });
            let again = Message::Ui(Event::Process(key.clone()));
            rows.push(
                row![
                    episode_cover(s, &key, &e.podcast, 44.0),
                    column![
                        title(&e.episode.title, &key, TEXT),
                        small(about, TEXT2),
                        small(e.reason().into(), DANGER_TEXT),
                        outlook
                    ]
                    .spacing(2)
                    .width(Fill),
                    btn("Try again", Kind::Secondary, Some(again)),
                    archive_btn(s, &key)
                ]
                .spacing(16)
                .align_y(Center)
                .into(),
            );
        }
        if n > LATEST {
            let label = if s.all_trouble {
                "Show fewer".to_owned()
            } else {
                format!("Show {} more", n - LATEST)
            };
            let more = Message::Ui(Event::AllTrouble(!s.all_trouble));
            rows.push(
                button(t(label, 14, ACCENT))
                    .padding([6, 12])
                    .style(theme::btn(Kind::Quiet(false)))
                    .on_press(more)
                    .into(),
            );
        }
        column![top, trouble_panel(rows)].spacing(10)
    });

    let feeds = (!stuck.is_empty()).then(|| {
        let name = match stuck.len() {
            1 => "1 podcast doesn't update".into(),
            n => format!("{n} podcasts don't update"),
        };
        let rows = stuck.iter().map(|f| {
            let worked = f.worked.as_ref().map(|x| format!("Last worked {x}"));
            let next = f.next.as_ref().map(|x| format!("Next check {x}"));
            let about: Vec<_> = worked.into_iter().chain(next).collect();
            let mut why = format!("Failed {}× in a row", f.times);
            if !f.why.is_empty() {
                why += &format!(": {}", f.why);
            }
            let open = Message::Ui(Event::Open(Page::Podcast(f.slug.clone())));
            let name = mouse_area(line(&f.name, 15, TEXT, BOLD))
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(open);
            let check = Message::Ui(Event::CheckFeeds(Some(f.slug.clone())));
            let label = if s.checking { "Checking" } else { "Check now" };
            row![
                cover(s, &f.slug, &f.name, 44.0),
                column![
                    name,
                    (!about.is_empty()).then(|| small(about.join("  ·  "), TEXT2)),
                    small(why, DANGER_TEXT)
                ]
                .spacing(2)
                .width(Fill),
                btn(label, Kind::Secondary, (!s.checking).then_some(check))
            ]
            .spacing(16)
            .align_y(Center)
            .into()
        });
        let top = head(icon!("warning", 18, place::IN_PROGRESS), name);
        column![top, trouble_panel(rows.collect())].spacing(10)
    });
    let chores = (!undone.is_empty()).then(|| {
        let name = match undone.len() {
            1 => "1 background job failed".into(),
            n => format!("{n} background jobs failed"),
        };
        let top = head(icon!("warning", 18, place::IN_PROGRESS), name);
        let rows = undone.iter().map(|c| chore(s, c)).collect();
        column![top, trouble_panel(rows)].spacing(10)
    });
    Some(column![episodes, feeds, chores].spacing(18).into())
}

/// One of the things the server does by itself.
fn chore<'a>(s: &Session, c: &'a Chore) -> El<'a> {
    let small = |text: &'a str, color| t(text, 13, color).width(Fill);
    let waits = c.waits || s.started.contains_key(&c.id);
    let mark = if c.failed {
        icon!("warning", 18, DANGER_TEXT)
    } else if c.when.is_some() {
        icon!("check", 18, OK)
    } else {
        icon!("circle", 18, TEXT3)
    };
    let detail = c.detail.as_deref();
    let detail = detail.or(c.failed.then_some("The server gives no reason"));
    let detail = detail.map(|d| small(d, if c.failed { DANGER_TEXT } else { TEXT2 }));
    let start = c.can_start.then(|| {
        let label = if waits { "Started" } else { "Run now" };
        let go = Message::Ui(Event::StartChore(c.id.clone()));
        btn(label, Kind::Secondary, (!waits).then_some(go))
    });
    let when = c.when.as_deref().unwrap_or("Has not run yet");
    row![
        mark,
        column![b(&c.name, 14), small(&c.about, TEXT2), detail]
            .spacing(2)
            .width(Fill),
        t(when, 13, TEXT2),
        container(start).width(100).align_right(100)
    ]
    .spacing(16)
    .align_y(Center)
    .into()
}

/// All that the server does by itself, folded unless wanted.
fn chores(s: &Session) -> Option<El<'_>> {
    let last = s.chores.iter().max_by_key(|c| &c.when)?;
    let all = s.chores.len();
    let mut about = match s.chores.iter().filter(|c| c.failed).count() {
        0 => format!("None of {all} failed"),
        n => format!("{n} of {all} failed"),
    };
    if let Some(when) = &last.when {
        about += &format!("  ·  last one {when}");
    }
    let open = s.all_chores;
    let sign = if open {
        icon!("up", 18, TEXT2)
    } else {
        icon!("down", 18, TEXT2)
    };
    let names = column![b("Background jobs", 16), t(about, 13, TEXT2)].spacing(2);
    let top = button(row![names.width(Fill), sign].spacing(12).align_y(Center))
        .width(Fill)
        .padding([14, 20])
        .style(theme::btn(Kind::Quiet(false)))
        .on_press(Message::Ui(Event::AllChores(!open)));
    let list = open.then(|| {
        let rows = s.chores.iter().map(|c| chore(s, c));
        container(column(rows).spacing(16)).padding(iced::Padding {
            top: 6.0,
            right: 20.0,
            bottom: 20.0,
            left: 20.0,
        })
    });
    let card = container(column![top, list]).width(Fill);
    Some(card.style(theme::panel(RAISED, 10.0)).into())
}

fn processing(s: &Session) -> El<'_> {
    let (label, next) = if s.paused {
        ("Resume jobs", false)
    } else {
        ("Pause new jobs", true)
    };
    let head = header(
        "Processing",
        btn(
            label,
            Kind::Secondary,
            Some(Message::Ui(Event::SetPaused(next))),
        ),
    );
    let old = s.status_problem.as_ref();
    if s.status.jobs.is_empty() && s.status.queued_episodes.is_empty() {
        if let Some(why) = old {
            let none = empty("What the server is doing is not known right now", why);
            return page(head, column![trouble(s), none, chores(s)].spacing(18));
        }
        let hint = if s.paused {
            "New jobs are paused."
        } else {
            "New episodes show up here while their ads are removed."
        };
        return page(
            head,
            column![
                trouble(s),
                empty("The server is idle", hint),
                queue_facts(s),
                chores(s)
            ]
            .spacing(18),
        );
    }
    let cancel = |j: &Job| {
        let key = EpisodeKey {
            slug: j.slug.clone(),
            episode_id: j.episode_id.clone(),
        };
        icon_btn(icon!("close", 18, TEXT2), "Cancel", Event::Cancel(key))
    };
    let running = s.status.jobs.iter().map(|j| {
        let names = column![b(&j.title, 17), t(&j.podcast_name, 14, TEXT2)]
            .spacing(2)
            .width(Fill);
        let top = row![
            episode_cover(s, &j.key(), &j.podcast_name, 60.0),
            names,
            t(format!("{:.0}%", j.progress), 26, CUT).font(BOLD),
            cancel(j)
        ];
        let bar = progress_bar(0.0..=100.0, j.progress)
            .girth(4)
            .style(theme::bar(CUT));
        container(
            column![
                top.spacing(16).align_y(Center),
                bar,
                row![
                    b(j.stage_text(), 14),
                    j.stage_progress().map(|p| t(p, 14, TEXT2)),
                    space().width(Fill),
                    j.times().map(|x| t(x, 13, TEXT2))
                ]
                .spacing(12)
                .align_y(Center)
            ]
            .spacing(12),
        )
        .padding(20)
        .style(theme::panel(RAISED, 10.0))
        .into()
    });
    let waiting = s.status.queued_episodes.iter().map(|j| {
        let names = column![
            title(&j.title, &j.key(), TEXT),
            line(
                match j.times() {
                    Some(x) => format!("{}  ·  {x}", j.podcast_name),
                    None => j.podcast_name.clone(),
                },
                13,
                TEXT2,
                FONT
            ),
            j.held.as_ref().map(|why| t(why, 13, CUT))
        ]
        .spacing(2);
        let to = |first| Event::MoveInLine(j.key(), first);
        let known = j.priority.is_some();
        let first = known.then(|| icon_btn(icon!("up", 18, TEXT2), "Do this next", to(true)));
        let last = known.then(|| icon_btn(icon!("down", 18, TEXT2), "Do this last", to(false)));
        container(
            row![
                episode_cover(s, &j.key(), &j.podcast_name, 44.0),
                names.width(Fill),
                first,
                last,
                cancel(j)
            ]
            .spacing(16)
            .align_y(Center),
        )
        .padding(8)
        .into()
    });
    let title = (!s.status.queued_episodes.is_empty()).then(|| b("Up next on the server", 16));
    let trouble = trouble(s);
    let now = (trouble.is_some() && !s.status.jobs.is_empty()).then(|| b("Running", 16));
    page(
        head,
        column![
            old.map(|why| t(format!("This may be out of date. {why}"), 14, DANGER_TEXT)),
            trouble,
            now,
            column(running).spacing(10),
            title,
            column(waiting).spacing(2),
            queue_facts(s),
            chores(s)
        ]
        .spacing(18),
    )
}

pub fn shows<'a>(s: &'a Session, list: impl IntoIterator<Item = &'a Show>, ranked: bool) -> El<'a> {
    let followed = s.followed();
    let rows = list.into_iter().enumerate().map(|(i, show)| {
        let rank = ranked.then(|| t((i + 1).to_string(), 15, TEXT3).width(28));
        let art = match s.artwork.get(&Cover::Show(show.artwork_url.clone())) {
            Some(art) => picture(art, 56.0),
            None => container(space().width(56).height(56))
                .style(theme::panel(LINE, 6.0))
                .into(),
        };
        // One line is shown, so there is no point in laying out a whole page of text.
        let about: String = html::plain(&show.description).chars().take(220).collect();
        let by = [show.author.as_str(), show.category.as_str()];
        let by: Vec<_> = by.into_iter().filter(|x| !x.is_empty()).collect();
        let about = about.split_whitespace().collect::<Vec<_>>().join(" ");
        let names = column![
            line(&show.title, 15, TEXT, BOLD),
            line(by.join("  ·  "), 13, TEXT2, FONT),
            line(about, 13, TEXT3, FONT)
        ]
        .spacing(2);
        let (label, on) = if followed.contains(&feed_id(&show.feed_url)) {
            ("On your server", None)
        } else if s.adding.contains(&show.feed_url) {
            ("Adding", None)
        } else {
            let add = Event::AddFeed(show.feed_url.clone());
            ("Add to server", Some(Message::Ui(add)))
        };
        let add = btn(label, Kind::Secondary, on);
        let look = mouse_area(row![rank, art, names].spacing(14).align_y(Center))
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(crate::preview::opener(s, show));
        container(row![look, add].spacing(14).align_y(Center))
            .padding([8, 0])
            .into()
    });
    column(rows).into()
}
