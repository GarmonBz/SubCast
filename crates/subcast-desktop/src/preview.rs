//! A look at a podcast before it is added to the server.

use iced::{
    Alignment::Center,
    Length::Fill,
    Task,
    widget::{button, column, container, mouse_area, row, svg},
};
use minuspod_core::{Error, GENRES, Preview, PreviewEpisode, Show};

use crate::{
    app::{App, COUNTRY, Event, Message, Page, Session, feed_id, large_covers, show_covers},
    artwork::Cover,
    format, html,
    theme::{self, *},
    view::{
        El, b, btn, empty, finder, icon, icon_btn, line, notes, open_link, page, section, shows, t,
    },
};

/// So many more episodes are listed at a time.
const STEP: usize = 50;
/// About three lines of a description.
const SHORT: usize = 330;
const BOX: &str = "search-preview";

#[derive(Debug, Clone)]
pub enum Peek {
    Open(Show),
    Found(String, Result<Box<Preview>, Error>),
    /// The chart with similar podcasts.
    Similar(u32, Result<Vec<Show>, Error>),
    ShowSimilar(bool),
    Search(String),
    ClearSearch,
    /// Shows or hides the notes of an episode.
    Unfold(usize),
    WholeText,
    More,
    Again,
}

pub struct Peeking {
    pub show: Show,
    found: Option<Result<Box<Preview>, Error>>,
    back: Page,
    similar: bool,
    similar_error: Option<String>,
    search: String,
    open: Option<usize>,
    whole: bool,
    listed: usize,
}

fn on(peek: Peek) -> Message {
    Message::Ui(Event::Peek(peek))
}

/// Opens a podcast from a list of found ones: as its own page if the server has it already.
pub fn opener(s: &Session, show: &Show) -> Message {
    let id = feed_id(&show.feed_url);
    match s.feeds.iter().find(|f| feed_id(&f.source_url) == id) {
        Some(f) => Message::Ui(Event::Open(Page::Podcast(f.slug.clone()))),
        None => on(Peek::Open(show.clone())),
    }
}

impl App {
    pub(crate) fn peek(&mut self, peek: Peek) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        if let Peek::Open(show) = peek {
            // From one podcast to a similar one, the way back is still the list.
            let back = match (&s.page, &s.peeking) {
                (Page::Preview, Some(p)) => p.back.clone(),
                (page, _) => page.clone(),
            };
            let covers = large_covers(std::slice::from_ref(&show));
            s.peeking = Some(Peeking {
                show,
                found: None,
                back,
                similar: false,
                similar_error: None,
                search: String::new(),
                open: None,
                whole: false,
                listed: STEP,
            });
            let open = self.event(Event::Open(Page::Preview));
            return Task::batch([open, self.fetch_covers(covers), self.ask_publisher()]);
        }
        let Some(p) = &mut s.peeking else {
            return Task::none();
        };
        match peek {
            Peek::Open(_) => {}
            Peek::Found(url, result) if p.show.feed_url == url => {
                if let Ok(found) = &result {
                    let fill = |mine: &mut String, theirs: &String| {
                        if mine.is_empty() {
                            mine.clone_from(theirs);
                        }
                    };
                    fill(&mut p.show.title, &found.title);
                    fill(&mut p.show.author, &found.details.author);
                    fill(&mut p.show.artwork_url, &found.artwork_url);
                }
                p.found = Some(result);
                let covers = large_covers(std::slice::from_ref(&p.show));
                return self.fetch_covers(covers);
            }
            Peek::Found(..) => {}
            Peek::Similar(genre, Ok(chart)) => {
                let covers = show_covers(&chart);
                s.charts.insert(Some(genre), chart);
                return self.fetch_covers(covers);
            }
            Peek::Similar(_, Err(e)) => p.similar_error = Some(e.to_string()),
            Peek::ShowSimilar(similar) => {
                p.similar = similar;
                p.similar_error = None;
                let genre = p
                    .genre()
                    .filter(|g| similar && !s.charts.contains_key(&Some(*g)));
                if let (Some(genre), Some(directory)) = (genre, s.directory.clone()) {
                    return self.call(move |_| async move {
                        let chart = directory.top(COUNTRY, Some(genre)).await;
                        Event::Peek(Peek::Similar(genre, chart))
                    });
                }
            }
            Peek::Search(text) => {
                p.search = text;
                (p.open, p.listed) = (None, STEP);
            }
            Peek::ClearSearch => {
                p.search.clear();
                (p.open, p.listed) = (None, STEP);
                return crate::app::focus(BOX);
            }
            Peek::Unfold(i) => p.open = (p.open != Some(i)).then_some(i),
            Peek::WholeText => p.whole = !p.whole,
            Peek::More => p.listed += STEP,
            Peek::Again => {
                p.found = None;
                return self.ask_publisher();
            }
        }
        Task::none()
    }

    fn ask_publisher(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let (Some(p), Some(directory)) = (&s.peeking, s.directory.clone()) else {
            return Task::none();
        };
        let url = p.show.feed_url.clone();
        self.call(move |_| async move {
            let found = directory.preview(&url).await.map(Box::new);
            Event::Peek(Peek::Found(url, found))
        })
    }
}

impl Peeking {
    fn genre(&self) -> Option<u32> {
        let named = GENRES.iter().find(|(_, name)| *name == self.show.category);
        let found = self.found.as_ref().and_then(|f| f.as_ref().ok());
        found.and_then(|f| f.genre()).or(named.map(|(id, _)| *id))
    }
}

pub fn preview(s: &Session) -> El<'_> {
    let Some(p) = &s.peeking else {
        return page(b("Podcast", 28), empty("Nothing is open", ""));
    };
    let show = &p.show;
    let found = p.found.as_ref().and_then(|f| f.as_ref().ok());
    let name = if show.title.is_empty() {
        "Podcast"
    } else {
        &show.title
    };
    let art = Cover::Large(show.artwork_url.clone());
    let art: El = match s.artwork.get(&art) {
        Some(art) => crate::view::picture(art, 180.0),
        None => container("")
            .width(180)
            .height(180)
            .style(theme::panel(LINE, 6.0))
            .into(),
    };
    let id = feed_id(&show.feed_url);
    let there = s.feeds.iter().find(|f| feed_id(&f.source_url) == id);
    let add = match there {
        Some(_) => btn("Open podcast", Kind::Primary, Some(opener(s, show))),
        None if s.adding.contains(&show.feed_url) => btn("Adding", Kind::Primary, None),
        None => {
            let add = Event::AddFeed(show.feed_url.clone());
            btn(s.add_label(), Kind::Primary, Some(Message::Ui(add)))
        }
    };
    let category = found
        .and_then(|f| f.details.categories.first())
        .unwrap_or(&show.category);
    let by: Vec<_> = [category.as_str(), show.author.as_str()]
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect();
    let names = column![
        line(by.join("  ·  "), 14, TEXT2, FONT),
        b(name, 28),
        container(add).padding([8, 0]),
        there.map(|_| t(
            if s.served() {
                "On your server"
            } else {
                "You follow this"
            },
            13,
            TEXT3
        )),
    ]
    .width(Fill)
    .spacing(6);
    let back = icon_btn(
        icon!("back", 20, TEXT2),
        "Back",
        Event::Open(p.back.clone()),
    );
    let head = row![back, art, names].spacing(20).align_y(Center);

    let text = found.map(|f| f.details.description.as_str());
    let text = text.filter(|d| !d.is_empty()).unwrap_or(&show.description);
    let plain = html::plain(text);
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let long = plain.chars().count() > SHORT;
    let about = (!plain.is_empty()).then(|| {
        let text: El = if p.whole || !long {
            notes(text)
        } else {
            let short: String = plain.chars().take(SHORT).collect();
            t(format!("{}…", short.trim_end()), 15, TEXT2)
                .width(Fill)
                .into()
        };
        let more = if p.whole { "See less" } else { "See more" };
        let more = long.then(|| btn(more, Kind::Quiet(true), Some(on(Peek::WholeText))));
        column![text, more].spacing(4).max_width(860)
    });
    let found = match &p.found {
        None => {
            return page(
                head,
                column![about, empty("Asking the publisher", "")].spacing(18),
            );
        }
        Some(Err(e)) => {
            let again = btn("Try again", Kind::Secondary, Some(on(Peek::Again)));
            let problem = column![t(e.to_string(), 14, DANGER_TEXT), again].spacing(12);
            return page(head, column![about, problem].spacing(18));
        }
        Some(Ok(found)) => found,
    };
    let newest = found
        .episodes
        .iter()
        .filter_map(|e| e.published.as_deref())
        .max();
    let fact =
        |icon: svg::Svg<'static>, value: El<'static>| row![icon, value].spacing(12).align_y(Center);
    let link = &found.details.link;
    let site = link.split_once("://").map(|(_, rest)| {
        let site = rest
            .trim_end_matches('/')
            .trim_start_matches("www.")
            .to_owned();
        let site = button(t(site, 14, ACCENT))
            .padding(0)
            .style(|_, _| button::Style::default())
            .on_press(open_link(link));
        fact(icon!("link", 18, TEXT3), site.into())
    });
    let author = (!show.author.is_empty()).then(|| {
        fact(
            icon!("mic", 18, TEXT3),
            t(show.author.clone(), 14, TEXT).into(),
        )
    });
    let newest = newest.and_then(day).map(|day| {
        let text = format!("Newest episode {day}");
        fact(icon!("new", 18, TEXT3), t(text, 14, TEXT).into())
    });
    let card = container(column![author, site, newest].spacing(12))
        .padding(16)
        .width(Fill)
        .max_width(860)
        .style(theme::panel(RAISED, 8.0));

    let tab = |name, similar| {
        let kind = if p.similar == similar {
            Kind::Primary
        } else {
            Kind::Quiet(false)
        };
        btn(name, kind, Some(on(Peek::ShowSimilar(similar))))
    };
    let tabs = p
        .genre()
        .map(|_| row![tab("Episodes", false), tab("You might like", true)].spacing(8));
    let body = if p.similar {
        similar(s, p)
    } else {
        episodes(p, &found.episodes)
    };
    page(head, column![about, card, tabs, body].spacing(18))
}

fn similar<'a>(s: &'a Session, p: &'a Peeking) -> El<'a> {
    let genre = p.genre();
    let name = GENRES.iter().find(|(id, _)| Some(*id) == genre);
    let name = name.map_or("", |(_, name)| *name);
    if let Some(e) = &p.similar_error {
        let again = btn(
            "Try again",
            Kind::Secondary,
            Some(on(Peek::ShowSimilar(true))),
        );
        return column![t(e, 14, DANGER_TEXT), again].spacing(12).into();
    }
    let Some(chart) = s.charts.get(&genre) else {
        return empty("Loading", "");
    };
    let id = feed_id(&p.show.feed_url);
    let others = chart.iter().filter(|x| feed_id(&x.feed_url) != id);
    let source = t(format!("Popular in {name}, from Apple Podcasts"), 13, TEXT3);
    column![source, shows(s, others.take(20), false)]
        .spacing(12)
        .into()
}

fn episodes<'a>(p: &'a Peeking, all: &'a [PreviewEpisode]) -> El<'a> {
    let words = p.search.trim().to_lowercase();
    let fits = |e: &&PreviewEpisode| words.is_empty() || e.title.to_lowercase().contains(&words);
    let count = all.iter().filter(fits).count();
    let search = finder(
        BOX,
        "Search episodes",
        &p.search,
        10.0,
        |text| on(Peek::Search(text)),
        None,
        Event::Peek(Peek::ClearSearch),
    );
    let rows = all
        .iter()
        .enumerate()
        .filter(|(_, e)| fits(e))
        .take(p.listed)
        .map(|(i, e)| episode(i, e, p.open == Some(i)));
    let list: El = if count == 0 {
        empty(
            "No episodes",
            if words.is_empty() {
                "The feed has none."
            } else {
                "No title contains that."
            },
        )
    } else {
        column(rows).spacing(2).into()
    };
    let more = (count > p.listed).then(|| btn("Show more", Kind::Secondary, Some(on(Peek::More))));
    column![
        search,
        t(format::count(count, "episode"), 13, TEXT3),
        list,
        more
    ]
    .spacing(12)
    .into()
}

fn episode<'a>(i: usize, e: &'a PreviewEpisode, open: bool) -> El<'a> {
    let d = &e.details;
    let number = d.number.map(|n| format!("E{n}"));
    let date = e.published.as_deref().and_then(day);
    let above: Vec<_> = number.into_iter().chain(date).collect();
    let title = if e.title.is_empty() {
        "Without a title"
    } else {
        &e.title
    };
    let names = column![
        (!above.is_empty()).then(|| t(above.join("  ·  "), 12, TEXT3)),
        line(title, 15, TEXT, BOLD),
        d.duration.map(|s| t(format::long(s), 13, TEXT2)),
    ]
    .spacing(2)
    .width(Fill);
    let sign = if open {
        icon!("up", 18, TEXT3)
    } else {
        icon!("down", 18, TEXT3)
    };
    let top = mouse_area(container(row![names, sign].spacing(14).align_y(Center)).padding([8, 12]))
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(on(Peek::Unfold(i)));
    let text = open.then(|| {
        let text: El = if d.description.is_empty() {
            t("The publisher wrote nothing about this episode.", 14, TEXT3).into()
        } else {
            section("Show notes", notes(&d.description))
        };
        container(text).padding(iced::padding::horizontal(12).bottom(16))
    });
    let back = if open {
        RAISED
    } else {
        iced::Color::TRANSPARENT
    };
    container(column![top, text])
        .width(Fill)
        .style(theme::panel(back, 6.0))
        .into()
}

/// The day on the user's own clock.
fn day(iso: &str) -> Option<String> {
    format::date(&minuspod_core::local_time(iso)?)
}
