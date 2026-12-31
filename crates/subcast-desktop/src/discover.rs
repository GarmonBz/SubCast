//! Discover: podcasts like the followed ones, the chart and the categories.

use iced::{
    Alignment::Center,
    Color, ContentFit, Degrees,
    Length::Fill,
    Rotation, Task, gradient,
    widget::{button, column, container, image, mouse_area, row, space, stack, svg, text},
};
use minuspod_core::{GENRE_COLORS, GENRES, Show, Suggestion, suggest, today};

use crate::{
    app::{App, COUNTRY, DISCOVER, Event, Message, Session, feed_id, large_covers},
    artwork::Cover,
    preview::opener,
    theme::{self, *},
    videos::card,
    view::{El, b, btn, empty, finder, icon, icon_btn, line, page, picture, shows, t},
};

/// What Discover shows below the search box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Home,
    /// The whole chart of a category, or of all.
    Chart,
    Categories,
}

#[derive(Debug, Default)]
pub struct Suggestions {
    /// The day they are for.
    asked: Option<usize>,
    found: Vec<Suggestion>,
}

const HIGH: f32 = 236.0;
/// So many categories are on the first page.
const FEW: [&str; 8] = [
    "Comedy",
    "True Crime",
    "History",
    "Science",
    "Technology",
    "News",
    "Society & Culture",
    "Music",
];

fn on(event: Event) -> Message {
    Message::Ui(event)
}

impl App {
    /// Podcasts like the followed ones. They change once a day.
    pub(crate) fn load_suggestions(&mut self) -> Task<Message> {
        // The podcasts that were heard last count most.
        self.reload_history();
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let day = today();
        let Some(directory) = s.directory.clone() else {
            return Task::none();
        };
        if s.suggestions.asked == Some(day) || s.feeds.is_empty() {
            return Task::none();
        }
        s.suggestions.asked = Some(day);
        let feeds = s.feeds.clone();
        let mut recent: Vec<_> = s.history.iter().map(|h| h.key.slug.clone()).collect();
        recent.dedup();
        self.call(move |client| async move {
            let found = suggest(&client, &directory, &feeds, &recent, COUNTRY, 2, day).await;
            Event::Suggested(found)
        })
    }

    pub(crate) fn suggested(&mut self, found: Vec<Suggestion>) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        if found.is_empty() {
            // Perhaps there was no connection. The next visit asks again.
            s.suggestions.asked = None;
            return Task::none();
        }
        let shows: Vec<_> = found.iter().flat_map(|x| x.shows.clone()).collect();
        s.suggestions.found = found;
        self.fetch_covers(large_covers(&shows))
    }
}

/// What can be entered to follow a podcast that no search finds.
pub const ADDRESS_HINT: &str = "The feed address of a podcast, also a private one";

pub fn discover(s: &Session) -> El<'_> {
    let input = finder(
        DISCOVER,
        if s.served() {
            "Podcast name, feed address or YouTube link"
        } else {
            "Podcast name or feed address"
        },
        &s.query,
        12.0,
        |q| on(Event::Query(q)),
        Some(on(Event::Search)),
        Event::ClearQuery,
    );
    let go = btn(
        if s.searching { "Searching" } else { "Search" },
        Kind::Primary,
        (!s.searching).then_some(on(Event::Search)),
    );
    let head = row![b("Discover", 28), input, go]
        .spacing(20)
        .align_y(Center);
    let home = || {
        let home = Some(on(Event::Look(Look::Home)));
        btn("Back to Discover", Kind::Secondary, home)
    };
    if let Some(linked) = &s.linked {
        return page(head, column![home(), card(s, linked)].spacing(14));
    }
    if let Some(found) = &s.results {
        let body = if found.is_empty() {
            empty(
                "No shows found",
                "Check the spelling, or paste the feed address instead.",
            )
        } else {
            shows(s, found, false)
        };
        return page(head, column![home(), body].spacing(14));
    }
    let body: El = match s.look {
        Look::Home => first(s),
        Look::Chart => column![home(), chart(s)].spacing(14).into(),
        Look::Categories => {
            let all = GENRES.iter().zip(GENRE_COLORS);
            let all = all.map(|((id, name), color)| (*id, *name, color)).collect();
            column![home(), b("Categories", 20), tiles(s, all)]
                .spacing(14)
                .into()
        }
    };
    page(head, body)
}

fn first(s: &Session) -> El<'_> {
    let alike = s.suggestions.found.iter().filter_map(|x| because(s, x));
    let alike: Vec<_> = alike.collect();
    let alike = (!alike.is_empty()).then(|| row(alike).spacing(28));
    let show_all = |event| btn("Show all", Kind::Quiet(false), Some(on(event)));
    let trending = row![
        b("Trending", 20),
        t("In the US, from Apple Podcasts", 13, TEXT3),
        space().width(Fill),
        show_all(Event::Genre(None))
    ]
    .spacing(12)
    .align_y(Center);
    let top: El = match (s.charts.get(&None), &s.chart_error) {
        (Some(chart), _) => {
            let ranked: Vec<_> = chart.iter().take(6).enumerate().collect();
            let rows = ranked.chunks(2).map(|two| {
                let mut cells: Vec<El> = two.iter().map(|(i, x)| place(s, *i, x)).collect();
                if cells.len() < 2 {
                    cells.push(space().width(Fill).into());
                }
                row(cells).spacing(36).into()
            });
            column(rows).spacing(10).into()
        }
        (None, Some(error)) => failed(error, None),
        (None, None) => empty("Loading the chart", ""),
    };
    let few = FEW.iter().filter_map(|name| {
        let i = GENRES.iter().position(|(_, n)| n == name)?;
        Some((GENRES[i].0, GENRES[i].1, GENRE_COLORS[i]))
    });
    let categories = row![
        b("Categories", 20),
        space().width(Fill),
        show_all(Event::Look(Look::Categories))
    ]
    .align_y(Center);
    column![
        alike,
        column![trending, top].spacing(10),
        column![categories, tiles(s, few.collect())].spacing(10)
    ]
    .spacing(26)
    .into()
}

fn failed<'a>(error: &'a str, genre: Option<u32>) -> El<'a> {
    let again = Some(on(Event::Genre(genre)));
    column![
        t(error, 14, DANGER_TEXT),
        btn("Try again", Kind::Secondary, again)
    ]
    .spacing(12)
    .into()
}

/// A cover that fills its place. The large one is used once it is there.
fn art<'a>(s: &Session, show: &Show, size: f32) -> El<'a> {
    let url = || show.artwork_url.clone();
    let found = s.artwork.get(&Cover::Large(url()));
    match found.or_else(|| s.artwork.get(&Cover::Show(url()))) {
        Some(art) => picture(art, size),
        None => container(space().width(size).height(size))
            .style(theme::panel(LINE, 6.0))
            .into(),
    }
}

/// Adds a podcast, or says that it is there or on its way.
fn add<'a>(s: &Session, show: &Show) -> El<'a> {
    let id = feed_id(&show.feed_url);
    if s.feeds.iter().any(|f| feed_id(&f.source_url) == id) {
        return container(icon!("check", 18, OK)).padding(8).into();
    }
    if s.adding.contains(&show.feed_url) {
        return t("Adding", 13, TEXT2).into();
    }
    icon_btn(
        icon!("add", 18, TEXT2),
        s.add_label(),
        Event::AddFeed(show.feed_url.clone()),
    )
}

/// Opens a podcast from anywhere on `body`.
fn opens<'a>(s: &Session, show: &Show, body: impl Into<El<'a>>) -> El<'a> {
    mouse_area(body)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(opener(s, show))
        .into()
}

/// Podcasts of the same category as a followed one: the category itself and two of them.
fn because<'a>(s: &'a Session, x: &'a Suggestion) -> Option<El<'a>> {
    let feed = s.feeds.iter().find(|f| f.slug == x.slug)?;
    let (_, name) = GENRES.iter().find(|(id, _)| *id == x.genre)?;
    let lead = x.shows.first()?;
    let url = lead.artwork_url.clone();
    let back: El = match s.artwork.get(&Cover::Large(url)) {
        Some(art) => image(art.clone())
            .width(Fill)
            .height(HIGH)
            .content_fit(ContentFit::Cover)
            .border_radius(10)
            .into(),
        None => container(space().width(Fill).height(HIGH))
            .style(theme::panel(LINE, 10.0))
            .into(),
    };
    let shade = container(
        column![
            text(&lead.title).size(17).font(BOLD).color(Color::WHITE),
            text(&lead.author)
                .size(13)
                .color(Color::from_rgb8(0xD5, 0xDA, 0xE2))
        ]
        .spacing(2),
    )
    .width(Fill)
    .height(HIGH)
    .align_bottom(HIGH)
    .padding(14)
    .style(|_| {
        let dark = gradient::Linear::new(Degrees(180.0))
            .add_stop(0.35, Color::TRANSPARENT)
            .add_stop(0.8, Color::from_rgba8(0, 0, 0, 0.82));
        container::Style::default()
            .background(dark)
            .border(iced::Border::default().rounded(10))
    });
    let big = opens(s, lead, stack![back, shade]);
    let others = x.shows.iter().skip(1).map(|show| {
        let names = column![
            line(&show.title, 14, TEXT, BOLD),
            line(&show.author, 12, TEXT2, FONT)
        ]
        .spacing(2);
        let body = column![art(s, show, 44.0), names].spacing(6);
        container(stack![
            opens(s, show, body),
            container(add(s, show)).align_right(Fill)
        ])
        .padding(10)
        .width(Fill)
        .height(Fill)
        .style(theme::panel(RAISED, 10.0))
        .into()
    });
    let others: Vec<El> = others.collect();
    let side = (!others.is_empty()).then(|| column(others).spacing(12).width(Fill));
    let reason = row![
        container(line(
            format!("Because you follow {}", feed.title),
            16,
            TEXT,
            BOLD
        ))
        .width(Fill),
        btn(
            name,
            Kind::Quiet(false),
            Some(on(Event::Genre(Some(x.genre))))
        )
    ]
    .spacing(8)
    .align_y(Center);
    let cards = row![container(big).width(Fill), side]
        .spacing(12)
        .height(HIGH);
    Some(column![reason, cards].spacing(8).width(Fill).into())
}

/// A podcast of the chart with its rank.
fn place<'a>(s: &'a Session, i: usize, show: &'a Show) -> El<'a> {
    let names = column![
        line(&show.title, 15, TEXT, BOLD),
        line(&show.author, 13, TEXT2, FONT)
    ]
    .spacing(2);
    let body = row![
        t((i + 1).to_string(), 15, TEXT3).width(14),
        art(s, show, 56.0),
        names
    ]
    .spacing(14)
    .align_y(Center);
    row![opens(s, show, body), add(s, show)]
        .spacing(8)
        .align_y(Center)
        .width(Fill)
        .into()
}

/// The categories in their colours, each with a cover from its chart.
fn tiles<'a>(s: &'a Session, all: Vec<(u32, &'a str, u32)>) -> El<'a> {
    let rows = all.chunks(4).map(|four| {
        let mut cells: Vec<El> = four.iter().map(|x| tile(s, *x)).collect();
        cells.resize_with(4, || space().width(Fill).into());
        row(cells).spacing(12).into()
    });
    column(rows).spacing(12).into()
}

fn tile<'a>(s: &Session, (id, name, color): (u32, &'a str, u32)) -> El<'a> {
    let color = Color::from_rgb8((color >> 16) as u8, (color >> 8) as u8, color as u8);
    // Mostly the chart of all has one, so that nobody has to be asked.
    let own = s.charts.get(&Some(id)).and_then(|c| c.first());
    let top = s.charts.get(&None).into_iter().flatten();
    let show = own.or_else(|| top.clone().find(|x| x.category == name));
    let cover = show.and_then(|x| s.artwork.get(&Cover::Show(x.artwork_url.clone())));
    let cover = cover.map(|art| {
        let art = image(art.clone())
            .width(60)
            .height(60)
            .content_fit(ContentFit::Cover)
            .border_radius(6)
            .rotation(Rotation::Floating(Degrees(10.0).into()));
        container(art)
            .align_right(Fill)
            .padding(iced::Padding::default().top(22).right(14))
    });
    let name = container(text(name).size(16).font(BOLD).color(Color::WHITE)).padding([12, 14]);
    let inside = container(stack![cover, name])
        .width(Fill)
        .height(80)
        .clip(true);
    button(inside)
        .padding(0)
        .style(move |_, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let color = if lit {
                mix(color, Color::BLACK, 0.15)
            } else {
                color
            };
            button::Style {
                background: Some(color.into()),
                border: iced::Border::default().rounded(10),
                ..Default::default()
            }
        })
        .on_press(on(Event::Genre(Some(id))))
        .into()
}

fn chart(s: &Session) -> El<'_> {
    let all = std::iter::once((None, "All")).chain(GENRES.map(|(id, name)| (Some(id), name)));
    let genres = row(all.map(|(id, name)| {
        button(text(name).size(13))
            .padding([6, 12])
            .style(theme::btn(if s.genre == id {
                Kind::Primary
            } else {
                Kind::Secondary
            }))
            .on_press(on(Event::Genre(id)))
            .into()
    }))
    .spacing(8)
    .wrap()
    .vertical_spacing(8);
    let body = match (s.charts.get(&s.genre), &s.chart_error) {
        (Some(chart), _) if chart.is_empty() => empty("No chart", "Try another category."),
        (Some(chart), _) => shows(s, chart, true),
        (None, Some(error)) => failed(error, s.genre),
        (None, None) => empty("Loading the chart", ""),
    };
    let source = t("Most popular in the US, from Apple Podcasts", 13, TEXT3);
    column![genres, source, body].spacing(14).into()
}
