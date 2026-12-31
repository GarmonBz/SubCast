//! The player bar, the playing page, the narration and the small windows that open over a page.

use iced::{
    Alignment::{Center, End},
    Color,
    Length::{Fill, FillPortion},
    Point, Size,
    widget::{
        button, center, checkbox, column, container, image, image::Handle, mouse_area, opaque, pin,
        responsive, rich_text, row, scrollable, slider, space, span, stack, svg, text::Wrapping,
        toggler,
    },
};
use minuspod_core::{Bookmark, Chapter, EpisodeKey, ListSort, Mark, Passage, Redo};

use crate::{
    actions::From,
    app::{App, Event, Message, Page, Popup, Session, Side},
    artwork::Cover,
    choosing::ChapterEvent,
    extras::{More, is_file},
    format,
    lists::Place,
    marking::{self, MarkEvent, Marking},
    pages,
    playback::{Control, Now, Sleep},
    review::ReviewEvent,
    server::ServerEvent,
    shape::CloseUp,
    shows::Effects,
    theme::{self, *},
    timeline::{CLOSE_HEIGHT, Marks, timeline},
    view::{
        El, archive_btn, b, btn, cover, empty, episode_cover, facts_of, icon, icon_btn,
        icon_switch, line, picture, star_btn, t, title,
    },
};

/// The player bar's height. Small windows open right above it.
const BAR: f32 = 126.0;
const SPEEDS: [f32; 8] = [0.8, 1.0, 1.2, 1.4, 1.6, 1.8, 2.0, 2.5];

fn on(c: Control) -> Message {
    Message::Ui(Event::Control(c))
}

fn ui(e: Event) -> Message {
    Message::Ui(e)
}

fn skip<'a>(icon: svg::Svg<'static>, seconds: u32, forward: bool) -> El<'a> {
    let label = center(t(seconds.to_string(), 9, TEXT).font(BOLD));
    button(stack![icon, label.width(30).height(32)])
        .padding(4)
        .style(theme::btn(Kind::Quiet(false)))
        .on_press(on(Control::Jump(forward)))
        .into()
}

/// The jump to the chapter before or after. The first press goes to the start of this one.
fn chapter_jump<'a>(now: &Now, forward: bool) -> El<'a> {
    let to = now.chapter_start(forward);
    let ink = if to.is_some() { TEXT } else { LINE };
    let icon = if forward {
        icon!("chapter-next", 18, ink)
    } else {
        icon!("chapter-back", 18, ink)
    };
    button(icon)
        .padding(8)
        .style(theme::btn(Kind::Quiet(false)))
        .on_press_maybe(to.map(|_| on(Control::Chapter(forward))))
        .into()
}

/// The button that changes between the waveform and the spectrum.
fn spectrum_btn<'a>(on: bool, there: bool) -> El<'a> {
    let tip = match (on, there) {
        (false, _) => "Show the spectrum",
        (true, true) => "Show the waveform",
        (true, false) => "The spectrum needs a download",
    };
    let ink = if on { TEXT } else { TEXT3 };
    icon_switch(
        icon!("spectrum", 20, ink),
        tip,
        Event::ShowSpectrum(!on),
        on,
    )
}

fn seek<'a>(s: &'a Session, now: &'a Now, spectrum: bool) -> El<'a> {
    let at = now.shown();
    let chapters = now.chapters.iter();
    let chapters = chapters.map(|c| (c.start_time, c.title.as_str())).collect();
    let bookmarks = bookmarks_of(s, &now.key).map(|b| b.position).collect();
    let pictures = now.chapters.iter();
    let pictures = pictures.map(|c| {
        let usual = || s.artwork.get(&Cover::Feed(now.key.slug.clone()));
        let art = chapter_art(s, now, c).or_else(|| usual().filter(|_| pictured(s, now)));
        art.cloned()
    });
    let pictures = pictures.collect();
    let paint = s.paint(&now.key);
    let tones = s.shapes.tones(&now.key).filter(|_| spectrum).cloned();
    let toned = tones.is_some();
    let bar = timeline(
        (at, now.duration),
        chapters,
        bookmarks,
        tones.or_else(|| s.shapes.wide(&now.key, &paint)),
        (paint, bar_color(&paint)),
        |to| on(Control::Drag(to)),
        on(Control::Drop),
    )
    .toned(toned)
    .pictures(pictures)
    .skipped((0..now.chapters.len()).filter(|i| !now.plays(*i)).collect());
    let view = close_up(s).map(|c| c.view);
    let bar = match &s.marking {
        Some(m) => bar.marks(marks(m)).framed(view),
        None => bar,
    };
    let growing = now.early.as_ref().filter(|e| !e.complete);
    let bar = bar.ready(growing.map(|e| e.ready));
    // Nobody knows yet how much will be cut.
    let (left, wide) = match growing {
        Some(e) if !e.span(Some(now.told)).1 => ("length unknown".into(), 98),
        Some(_) if now.duration < 60.0 => (String::new(), 88),
        Some(_) => (format!("about {:.0} min", now.duration / 60.0), 88),
        None => (format!("-{}", format::duration(now.duration - at)), 64),
    };
    let whole = row![
        t(format::duration(at), 13, TEXT2).width(56).align_x(End),
        bar,
        t(left, 13, TEXT2).width(wide).wrapping(Wrapping::None)
    ]
    .spacing(12)
    .align_y(Center);
    let Some((m, close)) = s.marking.as_ref().zip(close_up(s)) else {
        return whole.into();
    };
    // The ends of an ad are easier to find in colour, heard or not.
    let tones = close.tones.as_ref().filter(|_| spectrum);
    let tones = tones.map(|t| [t.clone(), t.clone()]);
    let toned = tones.is_some();
    let near = timeline(
        (at, now.duration),
        Vec::new(),
        bookmarks_of(s, &now.key).map(|b| b.position).collect(),
        tones.or_else(|| close.pictures(&paint)),
        (paint, bar_color(&paint)),
        |to| on(Control::Drag(to)),
        on(Control::Drop),
    );
    let near = near.toned(toned).marks(marks(m)).close(close.view);
    // Right above the same times.
    // In the middle of the sound beside it.
    let change = container(spectrum_btn(spectrum, true))
        .width(56)
        .align_x(End)
        .padding(iced::padding::top(16));
    let near = row![change, near, space().width(wide)].spacing(12);
    column![near, whole].into()
}

fn marks(m: &Marking) -> Marks<'_, Message> {
    Marks {
        marks: m.marks.iter().map(|s| (s.start, s.end)).collect(),
        chosen: m.chosen,
        offers: m.offers().map(|(i, s)| (i, s.start, s.end)).collect(),
        on: Box::new(|e| ui(Event::Marking(e))),
    }
}

fn close_up(s: &Session) -> Option<&CloseUp> {
    s.marking.as_ref()?.close.as_ref()
}

/// How high the player bar is.
fn high(s: &Session) -> f32 {
    BAR + close_up(s).map_or(0.0, |_| CLOSE_HEIGHT)
}

/// The player bar has a little of the cover's colour too.
fn bar_color(paint: &Paint) -> Color {
    mix(look(SURFACE), paint.back, 0.45)
}

pub fn bookmarks_of<'a>(s: &'a Session, key: &EpisodeKey) -> impl Iterator<Item = &'a Bookmark> {
    let key = key.clone();
    s.bookmarks.iter().filter(move |b| b.key == key)
}

pub fn bar<'a>(app: &'a App, s: &'a Session, now: &'a Now) -> El<'a> {
    let open = Message::Ui(Event::Open(Page::Playing));
    let paint = s.paint(&now.key);
    let art = match picture_now(s, now) {
        Some(art) => picture(art, 60.0),
        None => episode_cover(s, &now.key, &now.podcast, 60.0),
    };
    let art = mouse_area(art)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(open);
    let source = if now.waiting && now.playing {
        if s.served() {
            "Loading from the server"
        } else {
            "Loading"
        }
    } else if now.local {
        "On this PC"
    } else {
        "Streaming"
    };
    // The chapter doubles as the button for the list of chapters.
    let third: El = match now.chapter() {
        Some(i) => {
            let name = format!(
                "{} of {}  {}",
                i + 1,
                now.chapters.len(),
                now.chapters[i].title
            );
            let label = row![
                container(t(name, 13, paint.ink).wrapping(Wrapping::None)).clip(true),
                icon!("chevron", 14, paint.ink)
            ];
            button(label.spacing(4).align_y(Center))
                .padding(0)
                .style(|_, _| button::Style::default())
                .on_press(ui(Event::Popup(Popup::Chapters)))
                .into()
        }
        None if now.early.is_some() => preview(now, paint).into(),
        None => t(source, 13, TEXT3).into(),
    };
    let podcast = if now.chapters.is_empty() {
        now.podcast.clone()
    } else {
        format!("{}  ·  {source}", now.podcast)
    };
    let names = column![
        title(&now.title, &now.key, TEXT),
        line(podcast, 13, TEXT2, FONT),
        third
    ];
    let marks = row![star_btn(s, &now.key), archive_btn(s, &now.key)].spacing(2);
    let left = row![art, names.spacing(1).width(Fill), marks]
        .spacing(12)
        .align_y(Center)
        .width(FillPortion(1));
    let below: El = match &s.marking {
        Some(m) => marking::controls(m, toggle(now, 40.0, paint)),
        None => row![left, controls(app, now, 44.0, paint), tools(app, s, now)]
            .spacing(16)
            .align_y(Center)
            .into(),
    };
    container(column![seek(s, now, app.prefs.spectrum), below].spacing(4))
        .height(high(s))
        .align_y(Center)
        .padding([0, 20])
        .style(theme::plain(bar_color(&paint), 0.0))
        .into()
}

/// That it is a preview, and how far the server is with it.
fn preview<'a>(now: &Now, paint: Paint) -> iced::widget::Row<'a, Message> {
    let e = now.early.clone().unwrap_or_default();
    let text = match e.ads {
        _ if e.error.is_some() && !now.playing => "Stopped. Press play to try again.".into(),
        _ if e.ready <= 0.0 && now.playing => "The server prepares the start".into(),
        _ if now.waiting && now.playing => "Waiting for the next part".into(),
        0 if e.complete => "No ads cut".into(),
        0 => "No ads cut yet".into(),
        _ if e.complete => format!("{} cut", format::count(e.ads as usize, "ad")),
        n => format!("{} cut so far", format::count(n as usize, "ad")),
    };
    let tag = container(t("Preview", 11, paint.mark).font(BOLD))
        .padding([0, 5])
        .style(theme::tag(paint));
    row![tag, t(text, 13, TEXT3).wrapping(Wrapping::None)]
        .spacing(7)
        .align_y(Center)
}

fn toggle<'a>(now: &Now, size: f32, paint: Paint) -> El<'a> {
    let mark = if now.playing {
        icon!("pause", size / 2.0, paint.on)
    } else {
        icon!("play", size / 2.0, paint.on)
    };
    button(center(mark))
        .width(size)
        .height(size)
        .padding(0)
        .style(theme::round(size / 2.0, paint))
        .on_press(on(Control::Toggle))
        .into()
}

fn controls<'a>(app: &App, now: &'a Now, size: f32, paint: Paint) -> El<'a> {
    let toggle = toggle(now, size, paint);
    let chapters = !now.chapters.is_empty();
    row![
        chapters.then(|| chapter_jump(now, false)),
        skip(icon!("back10", 30, TEXT), app.prefs.skip_back, false),
        toggle,
        skip(icon!("forward30", 30, TEXT), app.prefs.skip_forward, true),
        chapters.then(|| chapter_jump(now, true)),
    ]
    .spacing(6)
    .align_y(Center)
    .into()
}

fn tools<'a>(app: &'a App, s: &'a Session, now: &'a Now) -> El<'a> {
    let paint = s.paint(&now.key);
    let ink = |on: bool| if on { paint.ink } else { TEXT2 };
    let volume = app.prefs.volume;
    let sound = if volume > 0.0 {
        icon!("volume", 20, TEXT2)
    } else {
        icon!("mute", 20, paint.ink)
    };
    let level = slider(0.0..=1.0, volume, |v| ui(Event::Volume(v)))
        .step(0.01_f32)
        .on_release(ui(Event::KeepPrefs))
        .width(76)
        .style(theme::small);
    let speed = button(t(format::speed(app.effects().speed), 13, TEXT).font(BOLD))
        .padding([4, 9])
        .style(theme::outlined)
        .on_press(ui(Event::Popup(Popup::Speed)));
    let waiting = s.up_next.len();
    let badge = (waiting > 0).then(|| {
        let n = t(waiting.to_string(), 11, paint.on).font(BOLD);
        container(container(n).padding([0, 5]).style(theme::badge(paint)))
            .padding(iced::padding::left(18))
    });
    let queue = stack![
        icon_btn(
            icon!("queue", 20, ink(s.page == Page::UpNext)),
            "Up next",
            Event::Popup(Popup::Queue)
        ),
        badge
    ];
    let reading = s.page == Page::Narration;
    let to = if reading {
        Page::Playing
    } else {
        Page::Narration
    };
    // A preview has no tones yet.
    let change = now.early.is_none().then(|| {
        let there = s.downloads.iter().any(|d| d.key == now.key);
        spectrum_btn(app.prefs.spectrum, there)
    });
    let tools = row![
        change,
        icon_btn(
            icon!("transcript", 20, ink(reading)),
            if now.passages.is_empty() {
                "Transcript"
            } else {
                "Follow the transcript"
            },
            Event::Open(to)
        ),
        icon_btn(
            icon!("bookmark", 20, TEXT2),
            "Bookmark this moment",
            Event::Bookmark
        ),
        marking::can_mark(now).then(|| icon_btn(
            icon!("scissors", 20, CUT),
            "Mark missed ads",
            Event::Marking(MarkEvent::Open)
        )),
        speed,
        icon_btn(
            icon!("sleep", 20, ink(app.sleep.is_some())),
            "Sleep timer",
            Event::Popup(Popup::Sleep)
        ),
        icon_btn(sound, "Mute", Event::Mute),
        level,
        queue,
        icon_btn(
            icon!("more", 20, TEXT2),
            "More actions",
            Event::Popup(Popup::Player)
        ),
    ];
    container(tools.spacing(4).align_y(Center))
        .width(FillPortion(1))
        .align_x(End)
        .into()
}

/// What is playing, with a big cover and one of four lists beside it.
pub fn playing<'a>(s: &'a Session, now: &'a Now) -> El<'a> {
    let d = s.details_of(&now.key).unwrap_or_default();
    let back = icon_btn(
        icon!("chevron", 22, TEXT2),
        "Close",
        Event::Open(s.back.clone()),
    );
    let head = row![back, t("Now playing", 14, TEXT2).font(BOLD)]
        .spacing(10)
        .align_y(Center);
    let listed = s.episodes.iter().chain(&s.released);
    let saved = listed.clone().find(|e| {
        e.episode_id == now.key.episode_id
            && e.feed_slug.as_deref().unwrap_or(&now.key.slug) == now.key.slug
    });
    let cut = saved.filter(|e| e.time_saved >= 1.0).map(|e| {
        let ads = format::count(e.ads_removed as usize, "ad");
        format!("{ads} cut, {} saved", format::duration(e.time_saved))
    });
    let cut = cut
        .or((d.ads_removed > 0)
            .then(|| format!("{} cut", format::count(d.ads_removed as usize, "ad"))));
    let starred = s.starred.contains(&now.key);
    let star = if starred {
        icon!("star-full", 20, STAR)
    } else {
        icon!("star", 20, STAR)
    };
    let actions = row![
        btn(
            "Narration mode",
            Kind::Cover(s.paint(&now.key)),
            (!now.passages.is_empty() || !d.transcript.is_empty())
                .then(|| ui(Event::Open(Page::Narration)))
        ),
        icon_btn(
            star,
            if starred { "Remove star" } else { "Star" },
            Event::SetMark(now.key.clone(), Mark::Starred, !starred)
        ),
        archive_btn(s, &now.key),
        icon_btn(
            icon!("bookmark", 20, TEXT2),
            "Bookmark this moment",
            Event::Bookmark
        ),
    ]
    .spacing(8)
    .align_y(Center);
    let tab = |side: Side, label: String| {
        button(t(label, 14, if s.side == side { TEXT } else { TEXT2 }).font(BOLD))
            .padding([7, 12])
            .style(theme::btn(Kind::Quiet(s.side == side)))
            .on_press(ui(Event::Side(side)))
    };
    let marks = bookmarks_of(s, &now.key).count();
    let tabs = row![
        tab(Side::Chapters, format!("Chapters {}", now.chapters.len())),
        tab(Side::Queue, format!("Up next {}", s.up_next.len())),
        tab(Side::Bookmarks, format!("Bookmarks {marks}")),
        tab(Side::Notes, "Show notes".into()),
    ]
    .spacing(4);
    let list: El = match s.side {
        Side::Chapters if now.early.is_some() => {
            empty("No chapters yet", "They come with the finished version.")
        }
        Side::Chapters if now.chapters.is_empty() => empty("No chapters", "This episode has none."),
        Side::Chapters => column![chapters_head(s, now), chapters(s, now, false)]
            .spacing(6)
            .into(),
        Side::Queue => queue(s),
        Side::Bookmarks if marks == 0 => empty(
            "No bookmarks yet",
            "The bookmark button keeps the moment you are hearing.",
        ),
        Side::Bookmarks => column(bookmarks_of(s, &now.key).map(|b| bookmark_row(b, None))).into(),
        Side::Notes => facts_of(d, false),
    };
    let side = column![
        tabs,
        scrollable(
            container(list)
                .padding(iced::padding::right(14))
                .width(Fill)
        )
        .height(Fill)
    ]
    .spacing(12)
    .width(Fill);
    let body = responsive(move |size| {
        // As big as it can be without pushing out the title below it.
        let art = size.width.min(size.height - 170.0).clamp(120.0, 520.0);
        let left = column![
            large_cover(s, now, art),
            b(now.title.clone(), 22),
            t(now.podcast.clone(), 15, s.paint(&now.key).ink),
            match now.early {
                Some(_) => Some(El::from(column![
                    preview(now, s.paint(&now.key)),
                    t("An ad can slip through.", 13, TEXT3),
                ])),
                None => cut.clone().map(|c| t(c, 14, CUT).into()),
            },
        ]
        .spacing(6)
        .width(art);
        left.into()
    });
    let left = column![body, actions].spacing(14).width(FillPortion(2));
    column![
        head,
        row![left, container(side).width(FillPortion(3))].spacing(32)
    ]
    .spacing(14)
    .padding([18, 32])
    .into()
}

/// The picture of a chapter, once it is there.
fn chapter_art<'a>(s: &'a Session, now: &Now, c: &Chapter) -> Option<&'a Handle> {
    let named = !c.image.is_empty();
    let cover = named.then(|| Cover::Chapter(now.key.clone(), c.image.clone()))?;
    s.artwork.get(&cover)
}

/// If any chapter has a picture.
fn pictured(s: &Session, now: &Now) -> bool {
    now.chapters
        .iter()
        .any(|c| chapter_art(s, now, c).is_some())
}

fn picture_now<'a>(s: &'a Session, now: &Now) -> Option<&'a Handle> {
    chapter_art(s, now, &now.chapters[now.chapter()?])
}

fn large_cover<'a>(s: &'a Session, now: &'a Now, size: f32) -> El<'a> {
    if let Some(art) = picture_now(s, now) {
        // All of it, as it may have writing up to its edges.
        let whole = image(art.clone())
            .width(size)
            .height(size)
            .content_fit(iced::ContentFit::Contain)
            .border_radius(12);
        let own = cover(s, &now.key.slug, &now.podcast, (size * 0.22).round());
        let own = container(own).padding(3).style(theme::panel(SURFACE, 8.0));
        let corner = container(own)
            .width(size)
            .height(size)
            .padding(10)
            .align_x(End)
            .align_y(End);
        return stack![container(whole).style(theme::panel(SURFACE, 12.0)), corner].into();
    }
    let art = s
        .artwork
        .get(&Cover::Feed(now.key.slug.clone()))
        .filter(|_| {
            // Covers of episodes are small. Only take one that is really the episode's own.
            let own = s.artwork.get(&Cover::Episode(now.key.clone()));
            own.is_none() || size > 200.0
        });
    match art {
        Some(art) => image(art.clone())
            .width(size)
            .height(size)
            .border_radius(12)
            .into(),
        None => episode_cover(s, &now.key, &now.podcast, size),
    }
}

/// How much plays, and the button for choosing.
fn chapters_head<'a>(s: &Session, now: &Now) -> El<'a> {
    let choosing = s.choosing.as_ref() == Some(&now.key);
    let (all, out) = (now.chapters.len(), now.left_out());
    let minutes = format::duration(now.play_length());
    let text = match (choosing, out) {
        (false, 0) => String::new(),
        _ => format!("{} of {all} play, {minutes}", all - out),
    };
    let set = |on| ui(Event::Chapter(ChapterEvent::Choosing(on)));
    let press = if choosing {
        btn("Done", Kind::Primary, Some(set(false)))
    } else {
        btn("Choose", Kind::Secondary, Some(set(true)))
    };
    row![space().width(10), t(text, 13, TEXT2).width(Fill), press]
        .align_y(Center)
        .into()
}

/// What can be done with a chapter while choosing.
fn chapter_menu<'a>(s: &'a Session, now: &'a Now, chapter: usize) -> (El<'a>, Size) {
    let title = now.chapters.get(chapter).map(|c| c.title.as_str());
    let always = title.is_some_and(|title| skipped_always(s, now, title));
    let label = if always {
        "Stop skipping it in this podcast"
    } else {
        "Always skip in this podcast"
    };
    let event = Event::Chapter(ChapterEvent::Always(chapter, !always));
    let icon = if always {
        icon!("play", 18, OK)
    } else {
        icon!("chapter-next", 18, place::UP_NEXT)
    };
    menu(title, vec![vec![item(icon, label, event)]])
}

fn skipped_always(s: &Session, now: &Now, title: &str) -> bool {
    let names = s.skipped.get(&now.key.slug);
    names.is_some_and(|all| all.iter().any(|n| minuspod_core::same_chapter(n, title)))
}

/// The number that a chapter has below the waveform too. It is grey there if the chapter is skipped.
pub fn chapter_number<'a>(chapter: usize, plays: bool, paint: &Paint) -> El<'a> {
    let (back, ink) = if plays {
        (paint.mark, paint.on_mark)
    } else {
        (look(LINE), look(TEXT2))
    };
    let number = iced::widget::text((chapter + 1).to_string())
        .size(12)
        .font(BOLD);
    container(number.color(ink).wrapping(Wrapping::None))
        .center_x(28)
        .padding([1, 0])
        .style(theme::plain(back, 3.0))
        .into()
}

fn chapters<'a>(s: &'a Session, now: &'a Now, in_popup: bool) -> El<'a> {
    let choosing = !in_popup && s.choosing.as_ref() == Some(&now.key);
    let current = now.chapter();
    let paint = s.paint(&now.key);
    let own = paint.ink;
    // Without any, the list needs no room for them.
    let pictured = pictured(s, now);
    column(now.chapters.iter().enumerate().map(|(i, c)| {
        let here = current == Some(i);
        let end = now
            .chapters
            .get(i + 1)
            .map_or(now.duration, |n| n.start_time);
        let plays = now.plays(i);
        let ink = match (here, plays) {
            (true, _) => own,
            (false, true) => TEXT,
            (false, false) => TEXT3,
        };
        let tick = choosing.then(|| {
            let set = move |on| ui(Event::Chapter(ChapterEvent::Play(i, on)));
            checkbox(plays).on_toggle(set)
        });
        let note = match (plays, skipped_always(s, now, &c.title)) {
            (true, _) => None,
            (false, false) => Some(t("Skipped", 13, TEXT3)),
            (false, true) => Some(t("Always skipped", 13, TEXT3)),
        };
        let name = t(&c.title, 14, ink).width(Fill);
        let art: Option<El> = pictured.then(|| match chapter_art(s, now, c) {
            Some(art) => picture(art, 40.0),
            None => episode_cover(s, &now.key, &now.podcast, 40.0),
        });
        let cells = row![
            tick,
            chapter_number(i, plays, &paint),
            art,
            t(
                format::duration(c.start_time),
                13,
                if here { own } else { TEXT3 }
            )
            .width(58),
            name.font(if here { BOLD } else { FONT }),
            note,
            t(format::duration(end - c.start_time), 13, TEXT3)
        ];
        let go = Event::PlayFrom(now.key.clone(), c.start_time);
        let go = match (in_popup, choosing) {
            (true, _) => Event::Choose(Box::new(go)),
            (_, true) => Event::Chapter(ChapterEvent::Play(i, !plays)),
            _ => go,
        };
        let more = choosing.then(|| {
            icon_btn(
                icon!("more", 18, TEXT2),
                "More for this chapter",
                Event::Popup(Popup::Chapter(i)),
            )
        });
        let more = more.filter(|_| !c.title.trim().is_empty());
        let press = button(cells.spacing(8).align_y(Center))
            .padding([if pictured { 5 } else { 8 }, 10])
            .width(Fill)
            .style(theme::btn(Kind::Quiet(here)))
            .on_press(ui(go));
        row![press, more].align_y(Center).into()
    }))
    .into()
}

pub fn bookmark_row<'a>(b: &'a Bookmark, episode: Option<&'a str>) -> El<'a> {
    let name = if b.title.is_empty() {
        "Bookmark"
    } else {
        &b.title
    };
    let names = column![
        line(name, 14, TEXT, FONT),
        episode.map(|e| line(e, 13, TEXT2, FONT))
    ];
    let go = button(
        row![
            icon!("bookmark", 16, CUT),
            t(format::duration(b.position), 13, TEXT2).width(58),
            names.width(Fill)
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([8, 10])
    .width(Fill)
    .style(theme::btn(Kind::Quiet(false)))
    .on_press(ui(Event::PlayFrom(b.key.clone(), b.position)));
    row![
        go,
        icon_btn(
            icon!("close", 16, TEXT2),
            "Remove bookmark",
            Event::RemoveBookmark(b.id)
        )
    ]
    .align_y(Center)
    .into()
}

/// What plays next, with the total time and everything needed to change the order.
fn queue(s: &Session) -> El<'_> {
    let left: f64 = s.up_next.iter().map(|k| s.time_left(k)).sum();
    let mut summary = format::count(s.up_next.len(), "episode");
    if left > 0.0 {
        summary = format!("{summary}  ·  {} left", format::duration(left));
    }
    let some = !s.up_next.is_empty();
    let head = row![
        space().width(4),
        t(summary, 13, TEXT2).width(Fill),
        some.then(|| icon_btn(icon!("shuffle", 18, TEXT2), "Shuffle", Event::Shuffle)),
        btn(
            "Clear all",
            Kind::Quiet(false),
            some.then_some(ui(Event::ClearQueue))
        ),
    ]
    .align_y(Center);
    if !some {
        let hint = "Choose Play next or Play last on an episode.";
        return column![head, empty("Nothing lined up", hint)].into();
    }
    let end = s.up_next.len() - 1;
    let rows = s.up_next.iter().enumerate().filter_map(|(i, key)| {
        let info = s.known.get(key)?;
        let time = format::remaining(s.listened.get(key).copied(), info.duration);
        let podcast = [info.podcast.as_str(), &time];
        let podcast: Vec<_> = podcast.into_iter().filter(|x| !x.is_empty()).collect();
        let names = column![
            title(&info.title, key, TEXT),
            line(podcast.join("  ·  "), 13, TEXT2, FONT)
        ];
        let arrow = |icon: fn(Color) -> svg::Svg<'static>, tip, by, able: bool| -> El {
            if able {
                icon_btn(icon(TEXT2), tip, Event::MoveInQueue(key.clone(), by))
            } else {
                space().width(34).into()
            }
        };
        let cells = row![
            episode_cover(s, key, &info.podcast, 44.0),
            names.width(Fill),
            icon_btn(
                icon!("play", 18, s.paint(key).ink),
                "Play",
                Event::Play(key.clone())
            ),
            arrow(|c| icon!("up", 18, c), "Move up", -1, i > 0),
            arrow(|c| icon!("down", 18, c), "Move down", 1, i < end),
            icon_btn(
                icon!("close", 18, TEXT2),
                "Remove",
                Event::Unqueue(key.clone())
            ),
            archive_btn(s, key),
        ];
        Some(
            container(cells.spacing(8).align_y(Center))
                .padding([5, 4])
                .into(),
        )
    });
    column![head, column(rows)].spacing(6).into()
}

/// The transcript in large type. The passage being heard stays in the same place, so the eyes
/// can rest there, and the words being said stand out.
pub fn narration<'a>(s: &'a Session, now: &'a Now) -> El<'a> {
    let back = icon_btn(
        icon!("chevron", 22, TEXT2),
        "Leave narration mode",
        Event::Open(Page::Playing),
    );
    let chapter = now.chapter().map(|i| now.chapters[i].title.as_str());
    let paint = s.paint(&now.key);
    let head = row![
        back,
        episode_cover(s, &now.key, &now.podcast, 44.0),
        column![
            line(&now.title, 15, TEXT, BOLD),
            line(chapter.unwrap_or(&now.podcast), 13, TEXT2, FONT)
        ]
        .width(Fill),
        s.reading.map(|_| btn(
            "Back to the voice",
            Kind::Cover(paint),
            Some(ui(Event::Read(None)))
        )),
        archive_btn(s, &now.key),
    ]
    .spacing(12)
    .align_y(Center);
    let head = container(head).padding([14, 32]);
    if now.passages.is_empty() {
        let words = s.details_of(&now.key).unwrap_or_default().transcript;
        let body: El = if words.is_empty() {
            empty(
                "No transcript",
                if s.served() {
                    "The server makes one when it processes the episode."
                } else {
                    "Transcripts need a MinusPod server."
                },
            )
        } else {
            let hint = "The server has no times for this transcript, so it cannot follow along.";
            let words = t(words, 18, TEXT2).width(Fill);
            let all = column![t(hint, 14, TEXT3), words]
                .spacing(16)
                .max_width(860);
            scrollable(container(all).center_x(Fill).padding([0, 32]))
                .height(Fill)
                .into()
        };
        return column![head, container(body).padding([0, 32])].into();
    }
    let voice = now.passage();
    let shown = s.reading.or(voice).unwrap_or(0);
    let far = |i: usize, near: Color| {
        let steps = i.abs_diff(shown).saturating_sub(1) as f32;
        mix(near, SURFACE, (steps * 0.28).min(0.75))
    };
    let small = |i: usize| -> El {
        let p = &now.passages[i];
        let words = t(words(p), 19, far(i, TEXT3)).width(Fill);
        mouse_area(words)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(on(Control::SeekTo(p.start())))
            .into()
    };
    let before = column((shown.saturating_sub(3)..shown).map(small)).spacing(20);
    let last = now.passages.len().min(shown + 7);
    let after = column((shown + 1..last).map(small)).spacing(20);
    let passage = &now.passages[shown];
    let spoken = (voice == Some(shown)).then(|| passage.spoken(now.shown()));
    let spoken = spoken.flatten();
    let pieces = passage.0.iter().enumerate().map(|(i, piece)| {
        let ink = if spoken == Some(i) { paint.ink } else { TEXT };
        span(format!("{} ", piece.text.trim()))
            .color(look(ink))
            .link(piece.start)
    });
    let current = rich_text(pieces.collect::<Vec<_>>())
        .size(29)
        .font(BOLD)
        .width(Fill)
        .on_link_click(|at: f64| on(Control::SeekTo(at)));
    let clock = t(format::duration(passage.start()), 13, TEXT3);
    let words = column![
        container(before)
            .height(FillPortion(2))
            .align_y(End)
            .clip(true),
        column![clock, current].spacing(6),
        container(after).height(FillPortion(3)).clip(true),
    ]
    .spacing(26)
    .max_width(920);
    let area = mouse_area(
        container(words)
            .center_x(Fill)
            .padding([0, 32])
            .height(Fill),
    )
    .on_scroll(|by| {
        use iced::mouse::ScrollDelta::{Lines, Pixels};
        let (Lines { y, .. } | Pixels { y, .. }) = by;
        ui(Event::Read(Some(if y > 0.0 { -1 } else { 1 })))
    });
    column![head, area].into()
}

pub fn words(p: &Passage) -> String {
    let all: Vec<_> = p.0.iter().map(|s| s.text.trim()).collect();
    all.join(" ")
}

/// One line of a menu.
struct Item {
    icon: svg::Svg<'static>,
    label: &'static str,
    danger: bool,
    event: Event,
}

fn item(icon: svg::Svg<'static>, label: &'static str, event: Event) -> Option<Item> {
    Some(Item {
        icon,
        label,
        danger: false,
        event,
    })
}

const ITEM: f32 = 34.0;
const RULE: f32 = 9.0;

/// Groups of actions with a line between them, and how high that gets.
fn menu<'a>(name: Option<&'a str>, groups: Vec<Vec<Option<Item>>>) -> (El<'a>, Size) {
    let mut all = column![].width(Fill);
    let mut height = 14.0;
    if let Some(name) = name {
        let name = container(line(name, 13, TEXT3, BOLD))
            .height(26)
            .padding([4, 12]);
        all = all.push(name);
        height += 26.0;
    }
    let groups = groups
        .into_iter()
        .map(|g| g.into_iter().flatten().collect());
    let groups: Vec<Vec<Item>> = groups.filter(|g: &Vec<Item>| !g.is_empty()).collect();
    for (i, group) in groups.into_iter().enumerate() {
        if i > 0 {
            let rule = container(space().width(Fill).height(1)).style(theme::panel(LINE, 0.0));
            all = all.push(container(rule).height(RULE).padding([4, 0]));
            height += RULE;
        }
        for item in group {
            let ink = if item.danger { DANGER_TEXT } else { TEXT };
            let label = row![item.icon, t(item.label, 14, ink)]
                .spacing(12)
                .align_y(Center);
            let label = button(label)
                .width(Fill)
                .height(ITEM)
                .padding([7, 12])
                .style(theme::menu_item)
                .on_press(ui(Event::Choose(Box::new(item.event))));
            all = all.push(label);
            height += ITEM;
        }
    }
    let size = Size::new(250.0, height);
    (all.into(), size)
}

fn episode_menu<'a>(
    app: &App,
    s: &'a Session,
    key: &EpisodeKey,
    in_player: bool,
) -> (El<'a>, Size) {
    let slug = s.list_slug();
    let mut listed = s.episodes.iter().chain(&s.released);
    let listed = listed.find(|e| e.key(slug) == *key);
    let saved = s.downloads.iter().any(|d| d.key == *key);
    let active = s.active.contains_key(key);
    // Lists on this PC do not know the state on the server, so offer what is likely.
    let ready = !is_file(key) && listed.is_none_or(|e| e.is_ready());
    let on_server = ready && s.served();
    let busy = listed.is_some_and(|e| e.is_busy());
    let playing = s.now.as_ref().is_some_and(|n| n.key == *key && n.playing);
    let queued = s.up_next.contains(key);
    let played = s.listened.get(key).is_some_and(|l| l.finished);
    let (starred, archived) = (s.starred.contains(key), s.archived.contains(key));
    let k = || key.clone();
    let early = !saved && listed.is_some_and(|e| s.allows_early(key, e));
    let can_play = saved || ready || early;
    let play = match (can_play, playing) {
        (false, _) => None,
        (_, true) => item(icon!("pause", 18, TEXT2), "Pause", Event::Play(k())),
        (_, false) => {
            let name = if early { "Play now" } else { "Play" };
            item(icon!("play", 18, TEXT2), name, Event::Play(k()))
        }
    };
    let next = Event::Queue(k(), Place::Next);
    let last = if queued {
        item(
            icon!("close", 18, TEXT2),
            "Remove from Up next",
            Event::Unqueue(k()),
        )
    } else {
        item(
            icon!("last", 18, TEXT2),
            "Play last",
            Event::Queue(k(), Place::Last),
        )
    };
    let open = Event::Open(Page::Episode(k()));
    // Only while it plays is there a place that was just heard.
    let missed = s
        .now
        .as_ref()
        .filter(|n| n.key == *key && on_server)
        .and_then(|n| {
            item(
                icon!("scissors", 18, CUT),
                "Mark a missed ad",
                Event::Review(ReviewEvent::Miss(k(), n.position)),
            )
        });
    let redo = (on_server && !busy)
        .then(|| {
            item(
                icon!("sync", 18, TEXT2),
                "Redo the cuts",
                Event::Popup(Popup::Redo(k())),
            )
        })
        .flatten();
    let even = (on_server && !busy)
        .then(|| {
            item(
                icon!("volume", 18, TEXT2),
                "Even out loudness",
                Event::EvenOut(k()),
            )
        })
        .flatten();
    let server = if active {
        item(
            icon!("close", 18, TEXT2),
            "Stop download",
            Event::StopDownload(k()),
        )
    } else if busy {
        item(
            icon!("close", 18, TEXT2),
            "Cancel processing",
            Event::Cancel(k()),
        )
    } else if is_file(key) {
        None
    } else if !ready && !saved {
        item(
            icon!("server", 18, TEXT2),
            "Process on server",
            Event::Process(k()),
        )
    } else if !saved {
        item(
            icon!("download", 18, TEXT2),
            "Download",
            Event::Download(k()),
        )
    } else {
        None
    };
    let played = if played {
        item(
            icon!("check", 18, OK),
            "Mark as unplayed",
            Event::SetPlayed(k(), false),
        )
    } else {
        item(
            icon!("check", 18, TEXT2),
            "Mark as played",
            Event::SetPlayed(k(), true),
        )
    };
    let mark = |mark, on: bool| Event::SetMark(k(), mark, on);
    let star = if starred {
        item(
            icon!("star-full", 18, STAR),
            "Remove star",
            mark(Mark::Starred, false),
        )
    } else {
        item(
            icon!("star", 18, STAR),
            "Star episode",
            mark(Mark::Starred, true),
        )
    };
    let archive = if archived {
        item(
            icon!("unarchive", 18, ACCENT),
            "Unarchive",
            Event::PutAway(k(), false),
        )
    } else {
        item(
            icon!("archive", 18, TEXT2),
            "Archive",
            Event::PutAway(k(), true),
        )
    };
    let share = app.link_of(key).and_then(|_| {
        item(
            icon!("link", 18, TEXT2),
            "Copy episode link",
            Event::CopyLink(k()),
        )
    });
    let place = (in_player && share.is_some())
        .then(|| {
            item(
                icon!("link", 18, TEXT2),
                "Copy link with this time",
                Event::CopyPlace,
            )
        })
        .flatten();
    let gone = |icon, label, from| {
        let event = Event::Delete(vec![k()], from);
        item(icon, label, event).map(|i| Item { danger: true, ..i })
    };
    let delete = vec![
        saved
            .then(|| {
                gone(
                    icon!("trash", 18, DANGER_TEXT),
                    "Delete from this PC",
                    From::ThisPc,
                )
            })
            .flatten(),
        on_server
            .then(|| {
                gone(
                    icon!("trash-server", 18, DANGER_TEXT),
                    "Delete from server",
                    From::Server,
                )
            })
            .flatten(),
    ];
    let put = item(
        icon!("playlist", 18, TEXT2),
        "Add to playlist",
        pages::popup_for(key),
    );
    let tools = if is_file(key) || !s.served() {
        None
    } else {
        item(
            icon!("settings", 18, TEXT2),
            "Server tools",
            Event::Server(ServerEvent::Tools(k())),
        )
    };
    let mark_as = vec![star, put, archive, played, share, place];
    if in_player {
        let close = item(
            icon!("close", 18, TEXT2),
            "Remove from player",
            Event::ClosePlayer,
        );
        let open = item(icon!("podcasts", 18, TEXT2), "Open episode", open);
        return menu(
            Some("More actions"),
            vec![
                vec![open, server],
                vec![missed, redo, even, tools],
                mark_as,
                vec![close],
                delete,
            ],
        );
    }
    let queue = vec![
        play,
        can_play
            .then(|| item(icon!("next", 18, TEXT2), "Play next", next))
            .flatten(),
        can_play.then_some(last).flatten(),
        item(icon!("podcasts", 18, TEXT2), "Open episode", open),
    ];
    let mut on_server = vec![server];
    on_server.extend(mark_as);
    // What can be done in a playlist that is filled by hand.
    let mut here = Vec::new();
    if let Page::Playlist(id) = s.page
        && let Some(p) = s.playlist(id).filter(|p| p.rules.is_none())
    {
        if p.sort == ListSort::ByHand {
            let step = |by| Event::More(More::MoveEpisode(id, k(), by));
            here.push(item(icon!("up", 18, TEXT2), "Move up", step(-1)));
            here.push(item(icon!("down", 18, TEXT2), "Move down", step(1)));
        }
        let out = Event::More(More::Put(id, vec![k()], false));
        here.push(item(icon!("close", 18, TEXT2), "Take out of playlist", out));
    }
    menu(
        None,
        vec![
            queue,
            here,
            on_server,
            vec![missed, redo, even, tools],
            delete,
        ],
    )
}

/// The ways to go over an episode again, from the quickest to the most thorough.
fn redo<'a>(key: &EpisodeKey) -> (El<'a>, Size) {
    let all = Redo::ALL.map(|how| {
        let (name, about) = match how {
            Redo::Recut => (
                "Cut again",
                "Uses the ads that are known, and your decisions",
            ),
            Redo::Detect => ("Look for ads again", "Keeps the transcript that is there"),
            Redo::Again => ("Start over", "New transcript, new search for ads"),
            Redo::Fresh => (
                "Start over without its memory",
                "Ignores what it learned from earlier ads",
            ),
        };
        let event = Event::Choose(Box::new(Event::Redo(key.clone(), how)));
        button(column![t(name, 14, TEXT), t(about, 12, TEXT3)].spacing(2))
            .width(Fill)
            .height(52)
            .padding([7, 12])
            .style(theme::menu_item)
            .on_press(ui(event))
            .into()
    });
    let head = container(t("Redo the cuts", 13, TEXT3).font(BOLD)).padding([4, 12]);
    let body = column![head, column(all)];
    (body.into(), Size::new(330.0, 252.0))
}

fn podcast_menu<'a>(s: &'a Session, slug: &str) -> (El<'a>, Size) {
    let show = EpisodeKey {
        slug: slug.to_owned(),
        episode_id: String::new(),
    };
    let link = s.details_of(&show).map(|d| d.link);
    let link = link.filter(|l| !l.is_empty());
    let picked = s.picked.contains(slug);
    let open = Event::Open(Page::Podcast(slug.to_owned()));
    let first = vec![
        item(icon!("podcasts", 18, TEXT2), "Open podcast", open),
        item(
            icon!("check", 18, if picked { ACCENT } else { TEXT2 }),
            if picked { "Unselect" } else { "Select" },
            Event::Pick(slug.to_owned(), !picked),
        ),
        link.and_then(|l| item(icon!("link", 18, TEXT2), "Open website", Event::OpenLink(l))),
        item(
            icon!("sync", 18, TEXT2),
            "Check for new episodes",
            Event::CheckFeeds(Some(slug.to_owned())),
        ),
    ];
    let own = item(
        icon!("settings", 18, ACCENT),
        "Podcast settings",
        Event::PodcastSettings(slug.to_owned()),
    );
    let settings = s
        .served()
        .then(|| {
            item(
                icon!("server", 18, TEXT2),
                "Server settings",
                Event::Server(ServerEvent::OfFeed(slug.to_owned())),
            )
        })
        .flatten();
    let remove = Event::RemoveFeeds(vec![slug.to_owned()]);
    let remove = item(s.remove_icon(18, DANGER_TEXT), s.remove_label(), remove);
    let remove = remove.map(|i| Item { danger: true, ..i });
    menu(None, vec![first, vec![own, settings], vec![remove]])
}

fn speed(app: &App) -> (El<'_>, Size) {
    let now = app.effects();
    let speed = now.speed;
    let chips = SPEEDS.map(|v| {
        let on = (v - speed).abs() < 0.01;
        let kind = if on { Kind::Primary } else { Kind::Secondary };
        let label = t(format::speed(v), 13, if on { ON_ACCENT } else { TEXT }).font(BOLD);
        button(label.width(Fill).align_x(Center))
            .width(66)
            .padding([7, 0])
            .style(theme::btn(kind))
            .on_press(ui(Event::Speed(v)))
            .into()
    });
    let mut chips = chips.into_iter();
    let first = row(chips.by_ref().take(4).collect::<Vec<_>>()).spacing(8);
    let second = row(chips.collect::<Vec<_>>()).spacing(8);
    let switch = |name, on, then: Effects| {
        let set = toggler(on).on_toggle(move |_| ui(Event::Effects(then)));
        row![t(name, 14, TEXT).width(Fill), set].align_y(Center)
    };
    let fine = slider(0.5..=3.0, speed, |v| ui(Event::Speed(v)))
        .step(0.05_f32)
        .style(theme::small);
    let apart = app.sounds_apart().and_then(|slug| {
        let s = app.session.as_ref()?;
        let text = format!("Only for {}", s.podcast_name(slug));
        Some(line(text, 13, TEXT3, FONT))
    });
    let height = if apart.is_some() { 276.0 } else { 246.0 };
    let body = column![
        row![
            b("Playback speed", 15).width(Fill),
            t(format::speed(speed), 15, ACCENT).font(BOLD)
        ],
        apart,
        fine,
        first,
        second,
        switch(
            "Trim silence",
            now.trim,
            Effects {
                trim: !now.trim,
                ..now
            }
        ),
        switch(
            "Volume boost",
            now.boost,
            Effects {
                boost: !now.boost,
                ..now
            }
        )
    ]
    .spacing(12)
    .padding(10);
    (body.into(), Size::new(322.0, height))
}

fn sleep<'a>(app: &App, s: &Session) -> (El<'a>, Size) {
    let chip = |label: String, width: f32, on: bool, to: Option<Sleep>| -> El<'a> {
        let kind = if on { Kind::Primary } else { Kind::Secondary };
        button(
            iced::widget::text(label)
                .size(13)
                .width(Fill)
                .align_x(Center),
        )
        .width(width)
        .padding([7, 0])
        .style(theme::btn(kind))
        .on_press(ui(Event::Choose(Box::new(Event::Sleep(to)))))
        .into()
    };
    let minutes = |n: u32| {
        let to = Sleep::After(f64::from(n) * 60.0);
        chip(format!("{n} min"), 66.0, false, Some(to))
    };
    let chapter = s.now.as_ref().and_then(Now::chapter);
    let left = match app.sleep {
        None => "Off".to_owned(),
        Some(Sleep::After(left)) => format!("{} left", format::duration(left.max(0.0))),
        Some(Sleep::Chapter(_)) => "After this chapter".into(),
        Some(Sleep::Episodes(1)) => "After this episode".into(),
        Some(Sleep::Episodes(n)) => format!("After {n} episodes"),
    };
    let ends = row![
        chip(
            "End of episode".into(),
            140.0,
            app.sleep == Some(Sleep::Episodes(1)),
            Some(Sleep::Episodes(1))
        ),
        chapter.map(|i| chip(
            "End of chapter".into(),
            140.0,
            matches!(app.sleep, Some(Sleep::Chapter(_))),
            Some(Sleep::Chapter(i))
        )),
    ];
    let change = app.sleep.map(|now| {
        let longer = match now {
            Sleep::After(left) => Some(chip(
                "5 min more".into(),
                140.0,
                false,
                Some(Sleep::After(left + 300.0)),
            )),
            _ => None,
        };
        row![longer, chip("Turn off".into(), 140.0, false, None)].spacing(8)
    });
    let several = |n: u32| {
        let to = Some(Sleep::Episodes(n));
        chip(format!("{n} episodes"), 90.7, app.sleep == to, to)
    };
    let height = if app.sleep.is_some() { 266.0 } else { 224.0 };
    let body = column![
        row![
            b("Sleep timer", 15).width(Fill),
            iced::widget::text(left)
                .size(15)
                .font(BOLD)
                .style(theme::ink(ACCENT))
        ],
        row([5, 10, 15, 20].map(minutes)).spacing(8),
        row([30, 45, 60, 90].map(minutes)).spacing(8),
        ends.spacing(8),
        row([2, 3, 4].map(several)).spacing(8),
        change
    ]
    .spacing(12)
    .padding(10);
    (body.into(), Size::new(322.0, height))
}

/// The open popup over a layer that closes it.
pub fn popup<'a>(app: &'a App, s: &'a Session) -> Option<El<'a>> {
    let (popup, at) = s.popup.as_ref()?;
    let layer = responsive(move |window| {
        let above = !matches!(
            popup,
            Popup::Episode(_)
                | Popup::Podcast(_)
                | Popup::AddTo(_)
                | Popup::Redo(_)
                | Popup::Chapter(_)
        );
        let room = (window.height - high(s) - 40.0).max(120.0);
        let list = |body: El<'a>, width: f32, height: f32| {
            let body = container(body)
                .padding(iced::padding::right(12))
                .width(Fill);
            let body = scrollable(body).height(Fill);
            (body.into(), Size::new(width, height.min(room)))
        };
        let (body, size): (El, Size) = match popup {
            Popup::Episode(key) => episode_menu(app, s, key, false),
            Popup::Podcast(slug) => podcast_menu(s, slug),
            Popup::Redo(key) => redo(key),
            Popup::Speed => speed(app),
            Popup::Sleep => sleep(app, s),
            Popup::AddTo(keys) => pages::add_to(s, keys),
            Popup::Player | Popup::Chapters if s.now.is_none() => return space().into(),
            Popup::Player => match &s.now {
                Some(now) => episode_menu(app, s, &now.key, true),
                None => return space().into(),
            },
            Popup::Chapter(i) => match &s.now {
                Some(now) => chapter_menu(s, now, *i),
                None => return space().into(),
            },
            Popup::Chapters => match &s.now {
                Some(now) => list(
                    chapters(s, now, true),
                    460.0,
                    now.chapters.len() as f32 * 36.0 + 18.0,
                ),
                None => return space().into(),
            },
            Popup::Queue => {
                let rows = s.up_next.len().max(2) as f32;
                list(queue(s), 560.0, rows * 56.0 + 74.0)
            }
        };
        let place = place(*at, size, window, above.then(|| high(s)));
        let card = container(body)
            .width(size.width)
            .height(size.height)
            .padding(6)
            .style(theme::dialog);
        pin(opaque(card)).position(place).into()
    });
    let close = ui(Event::ClosePopup);
    let behind = mouse_area(container(space()).width(Fill).height(Fill))
        .on_press(close.clone())
        .on_right_press(close);
    Some(opaque(stack![behind, layer]))
}

/// Beside the mouse, or above the player bar, but always inside the window.
fn place(at: Point, size: Size, window: Size, bar: Option<f32>) -> Point {
    let edge = 8.0;
    let x = if bar.is_some() {
        at.x - size.width / 2.0
    } else {
        at.x
    };
    let y = if let Some(bar) = bar {
        window.height - bar - size.height - edge
    } else {
        at.y
    };
    Point::new(
        x.min(window.width - size.width - edge).max(edge),
        y.min(window.height - size.height - edge).max(edge),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popups_stay_inside_the_window() {
        let (window, size) = (Size::new(1000.0, 700.0), Size::new(250.0, 400.0));
        let menu = place(Point::new(990.0, 690.0), size, window, None);
        assert_eq!((menu.x, menu.y), (742.0, 292.0));
        let above = place(Point::new(5.0, 680.0), size, window, Some(BAR));
        assert_eq!((above.x, above.y), (8.0, 700.0 - BAR - 408.0));
    }
}
