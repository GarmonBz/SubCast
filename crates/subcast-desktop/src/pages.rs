//! The pages for search, playlists, statistics, history, own files and settings.

use iced::{
    Alignment::Center,
    Length::Fill,
    widget::{
        button, checkbox, column, container, pick_list, progress_bar, row, space, svg, text_input,
        toggler, tooltip,
    },
};
use minuspod_core::{Episode, EpisodeKey, ListSort, Mode, Playlist, Rules, Stats, youtube_link};

use crate::{
    app::{ALL, App, Event, Message, Page, Popup, Session},
    bulk::BulkEvent,
    config::{Accent, Look, Prefs},
    extras::{Draft, More, Tab, is_address, more},
    format,
    theme::{self, *},
    view::{
        El, b, btn, cover, empty, episode_list, finder, header, icon, icon_btn, known_row, line,
        page, play_btn, played_btn, queue_btns, section, select_bar, shows, t,
    },
};

fn go(to: Page) -> Message {
    Message::Ui(Event::Open(to))
}

/// The search box at the top of the menu, which is there on every page.
pub fn search_box(s: &Session) -> El<'_> {
    finder(
        ALL,
        "Search or enter address",
        &s.search.text,
        10.0,
        |text| more(More::SearchFor(text)),
        Some(more(More::SearchNow)),
        Event::More(More::ClearSearch),
    )
}

/// A row of buttons of which one is chosen.
fn choice<'a, T: PartialEq + Copy>(
    all: impl IntoIterator<Item = (T, String)>,
    chosen: T,
    on: impl Fn(T) -> Message,
) -> El<'a> {
    row(all.into_iter().map(|(value, label)| {
        let kind = if value == chosen {
            Kind::Primary
        } else {
            Kind::Secondary
        };
        button(iced::widget::text(label).size(13))
            .padding([6, 12])
            .style(theme::btn(kind))
            .on_press(on(value))
            .into()
    }))
    .spacing(8)
    .wrap()
    .vertical_spacing(8)
    .into()
}

pub fn search(s: &Session) -> El<'_> {
    let f = &s.search;
    let words = f.text.trim();
    let state = f.busy.then(|| t("Searching", 14, TEXT3));
    let head = header("Search", row![state]);
    if words.is_empty() {
        if f.before.is_empty() {
            let hint = "Finds your podcasts and episodes, what is said in them, and new podcasts.";
            return page(head, empty("Type in the box at the top left", hint));
        }
        let clear = btn(
            "Clear all",
            Kind::Quiet(false),
            Some(more(More::ForgetSearches)),
        );
        let title = row![b("Recent searches", 17).width(Fill), clear].align_y(Center);
        let rows = f.before.iter().map(|words| {
            let label = row![icon!("history", 18, TEXT3), t(words, 15, TEXT)].spacing(12);
            button(label.align_y(Center))
                .width(Fill)
                .padding([9, 12])
                .style(theme::btn(Kind::Quiet(false)))
                .on_press(more(More::SearchFor(words.clone())))
                .into()
        });
        return page(head, column![title, column(rows)].spacing(8).max_width(720));
    }
    if s.served() && youtube_link(words).is_some() {
        let look = Some(more(More::SearchNow));
        let look = btn("Look at this YouTube link", Kind::Primary, look);
        let hint =
            "Your server can save a video as an episode, or follow a channel like a podcast.";
        return page(head, column![t(hint, 15, TEXT2), look].spacing(16));
    }
    if is_address(words) {
        let add = btn(
            "Look at this podcast",
            Kind::Primary,
            Some(more(More::SearchNow)),
        );
        let hint = t(
            "This is an address. If it is a podcast feed, you can add it from there.",
            15,
            TEXT2,
        );
        return page(head, column![hint, add].spacing(16));
    }
    let tabs = [
        (Tab::Top, "Top results".to_owned()),
        (Tab::Podcasts, "Podcasts".into()),
        (Tab::Episodes, counted("Episodes", s.episodes.len())),
        (Tab::Spoken, counted("In transcripts", f.found.spoken.len())),
    ];
    let tabs = choice(tabs, f.tab, |tab| more(More::Tab(tab)));
    let few = f.tab == Tab::Top;
    let podcasts = found_podcasts(s);
    let directory = (!f.shows.is_empty()).then(|| {
        let n = if few { 5 } else { f.shows.len() };
        section(
            "New podcasts",
            shows(s, &f.shows[..n.min(f.shows.len())], false),
        )
    });
    let bar = (!few && !s.episodes.is_empty()).then(|| select_bar(s, s.episodes.len()));
    let episodes = (!s.episodes.is_empty()).then(|| {
        let n = if few { 6 } else { s.episodes.len() };
        let rows = s.episodes.iter().take(n);
        let rows = column(rows.map(|e| crate::view::episode_row(s, "", e))).spacing(2);
        section("Episodes", rows)
    });
    let spoken = (!f.found.spoken.is_empty()).then(|| {
        let n = if few { 4 } else { f.found.spoken.len() };
        let rows = f.found.spoken.iter().take(n).map(|x| {
            let names = column![
                line(&x.title, 14, TEXT, BOLD),
                line(&x.podcast, 13, TEXT2, FONT),
                t(&x.words, 13, TEXT3)
            ];
            button(names.spacing(2))
                .width(Fill)
                .padding([8, 12])
                .style(theme::btn(Kind::Quiet(false)))
                .on_press(go(Page::Episode(x.key.clone())))
                .into()
        });
        section("Said in an episode", column(rows))
    });
    let shown = match f.tab {
        Tab::Top => [podcasts, episodes, directory, spoken],
        Tab::Podcasts => [podcasts, directory, None, None],
        Tab::Episodes => [episodes, None, None, None],
        Tab::Spoken => [spoken, None, None, None],
    };
    let nothing = shown.iter().all(Option::is_none).then(|| {
        if f.busy {
            empty("Searching", "")
        } else {
            empty("Nothing found", "Check the spelling, or try fewer words.")
        }
    });
    let problem = f.problem.as_ref().map(|e| t(e, 14, DANGER_TEXT));
    let body = column![problem, nothing].extend(shown.into_iter().flatten());
    page(column![head, tabs, bar].spacing(12), body.spacing(26))
}

fn counted(name: &str, n: usize) -> String {
    if n > 0 {
        format!("{name} ({n})")
    } else {
        name.into()
    }
}

fn found_podcasts(s: &Session) -> Option<El<'_>> {
    let found = &s.search.found.podcasts;
    let found = found.iter().filter_map(|slug| {
        let f = s.feeds.iter().find(|f| f.slug == *slug)?;
        let cell = column![
            cover(s, &f.slug, f.name(), 120.0),
            line(f.name(), 13, TEXT, BOLD)
        ];
        let cell = button(cell.spacing(6).width(120))
            .padding(0)
            .style(|_, _| button::Style::default())
            .on_press(go(Page::Podcast(f.slug.clone())));
        Some(cell.into())
    });
    let found: Vec<El> = found.take(12).collect();
    (!found.is_empty()).then(|| {
        let tiles = row(found).spacing(16).wrap().vertical_spacing(16);
        section("Your podcasts", tiles)
    })
}

/// What a playlist lets in, in a few words.
fn about(p: &Playlist) -> String {
    let Some(r) = &p.rules else {
        return "Filled by hand".into();
    };
    let mut all: Vec<String> = Vec::new();
    if !r.podcasts.is_empty() {
        all.push(format::count(r.podcasts.len(), "podcast"));
    }
    let states = [
        (r.unplayed, "unplayed"),
        (r.in_progress, "in progress"),
        (r.played, "played"),
    ];
    let states: Vec<_> = states.iter().filter(|x| x.0).map(|x| x.1).collect();
    if !states.is_empty() && states.len() < 3 {
        all.push(states.join(" or "));
    }
    if let Some((_, name)) = RELEASED.iter().find(|x| x.0 == r.released_within_hours)
        && r.released_within_hours.is_some()
    {
        all.push((*name).to_lowercase());
    }
    let long = r.longer_than_minutes.map(|m| format!("over {m} min"));
    let short = r.shorter_than_minutes.map(|m| format!("under {m} min"));
    all.extend(long.into_iter().chain(short));
    all.extend(r.starred.then(|| "starred".to_owned()));
    all.extend(r.ready.then(|| "ready to play".to_owned()));
    all.extend(
        r.downloaded
            .map(|d| if d { "on this PC" } else { "not on this PC" }.to_owned()),
    );
    if all.is_empty() {
        "All episodes".into()
    } else {
        let text = all.join(", ");
        text[..1].to_uppercase() + &text[1..]
    }
}

const RELEASED: [(Option<u32>, &str); 6] = [
    (None, "Any time"),
    (Some(24), "Last 24 hours"),
    (Some(72), "Last 3 days"),
    (Some(168), "Last week"),
    (Some(336), "Last 2 weeks"),
    (Some(744), "Last month"),
];

pub fn playlists(s: &Session) -> El<'_> {
    let head = header(
        "Playlists",
        row![
            btn(
                "New playlist",
                Kind::Secondary,
                Some(more(More::New(false)))
            ),
            btn(
                "New smart playlist",
                Kind::Primary,
                Some(more(More::New(true)))
            ),
        ]
        .spacing(10),
    );
    if let Some(p) = &s.draft {
        return page(head, editor(s, p));
    }
    if s.playlists.is_empty() {
        let hint = "A smart playlist fills itself by rules. The other kind you fill yourself.";
        return page(head, empty("No playlists", hint));
    }
    let end = s.playlists.len() - 1;
    let rows = s.playlists.iter().enumerate().map(|(i, (p, n))| {
        let icon = if p.rules.is_some() {
            icon!("new", 22, place::PLAYLISTS)
        } else {
            icon!("playlist", 22, place::PLAYLISTS)
        };
        let names = column![
            line(&p.name, 15, TEXT, BOLD),
            line(about(p), 13, TEXT2, FONT)
        ];
        let count = t(format::count(*n as usize, "episode"), 13, TEXT2).width(100);
        let open = button(
            row![icon, names.spacing(2).width(Fill), count]
                .spacing(16)
                .align_y(Center),
        )
        .width(Fill)
        .padding([10, 12])
        .style(theme::btn(Kind::Quiet(false)))
        .on_press(go(Page::Playlist(p.id)));
        let arrow = |icon: svg::Svg<'static>, tip, by, able: bool| -> El {
            if able {
                icon_btn(icon, tip, Event::More(More::MovePlaylist(p.id, by)))
            } else {
                space().width(34).into()
            }
        };
        row![
            open,
            arrow(icon!("up", 18, TEXT2), "Move up", -1, i > 0),
            arrow(icon!("down", 18, TEXT2), "Move down", 1, i < end),
            icon_btn(
                icon!("trash", 18, TEXT2),
                "Delete playlist",
                Event::More(More::DeletePlaylist(p.id))
            ),
        ]
        .spacing(2)
        .align_y(Center)
        .into()
    });
    let reading = s
        .index
        .busy
        .then(|| t("Reading the list of all episodes", 13, TEXT3));
    page(head, column![column(rows).spacing(2), reading].spacing(14))
}

pub fn playlist(s: &Session, id: i64) -> El<'_> {
    let Some(p) = s.playlist(id) else {
        return page(b("Playlist", 28), empty("This playlist is gone", ""));
    };
    let back = icon_btn(
        icon!("back", 20, TEXT2),
        "Back to playlists",
        Event::Open(Page::Playlists),
    );
    let mut summary = format::count(s.episodes.len(), "episode");
    let length: f64 = s.episodes.iter().filter_map(Episode::duration).sum();
    if length > 0.0 {
        summary += &format!("  ·  {}", format::long(length));
    }
    summary += &format!("  ·  {}", about(p));
    let names = column![b(&p.name, 28), line(summary, 14, TEXT3, FONT)].width(Fill);
    let sorts: &[ListSort] = if p.rules.is_some() {
        &ListSort::SMART
    } else {
        &ListSort::MANUAL
    };
    let sort = pick_list(sorts, Some(p.sort), move |by| {
        more(More::SortPlaylist(id, by))
    });
    let tools = row![
        btn(
            "Play all",
            Kind::Primary,
            (!s.episodes.is_empty()).then_some(more(More::PlayAll))
        ),
        sort.padding(9).text_size(14),
        btn("Edit", Kind::Secondary, Some(more(More::Edit(id)))),
        icon_btn(
            icon!("trash", 18, TEXT2),
            "Delete playlist",
            Event::More(More::DeletePlaylist(id))
        ),
    ];
    let head = row![back, names, tools.spacing(10).align_y(Center)]
        .spacing(14)
        .align_y(Center);
    if let Some(draft) = &s.draft {
        return page(head, editor(s, draft));
    }
    if s.episodes.is_empty() {
        let hint = if p.rules.is_none() {
            "Right-click an episode, or tick some, and choose Add to playlist."
        } else if s.index.busy {
            "The list of all episodes is still being read."
        } else {
            "No episode fits its rules right now."
        };
        return page(head, empty("Nothing here", hint));
    }
    let bar = select_bar(s, s.visible_episodes().len());
    page(column![head, bar].spacing(10), episode_list(s))
}

fn setting<'a>(name: &'a str, hint: &'a str, value: impl Into<El<'a>>) -> El<'a> {
    let hint = (!hint.is_empty()).then(|| t(hint, 13, TEXT3));
    let names = column![t(name, 15, TEXT), hint].spacing(2).width(Fill);
    row![names, value.into()].spacing(24).align_y(Center).into()
}

fn editor<'a>(s: &'a Session, p: &'a Playlist) -> El<'a> {
    let name = text_input("Name", &p.name)
        .on_input(|name| more(More::Draft(Draft::Name(name))))
        .on_submit(more(More::KeepDraft))
        .padding(12)
        .size(16);
    let title = match (&p.rules, p.id) {
        (Some(_), 0) => "New smart playlist",
        (None, 0) => "New playlist",
        _ => "Edit playlist",
    };
    let mut body = column![b(title, 20), name].spacing(20).max_width(820);
    if let Some(r) = &p.rules {
        body = body.push(rules(s, r));
    }
    let keep = [0, 3, 5, 10, 25].map(|n| {
        let name = match n {
            0 => "Off".to_owned(),
            n => format!("First {n}"),
        };
        (n, name)
    });
    let auto = choice(keep, p.auto_download, |n| {
        more(More::Draft(Draft::AutoDownload(n)))
    });
    let archived =
        toggler(p.show_archived).on_toggle(|on| more(More::Draft(Draft::ShowArchived(on))));
    let buttons = row![
        btn("Save", Kind::Primary, Some(more(More::KeepDraft))),
        btn("Cancel", Kind::Secondary, Some(more(More::DropDraft))),
    ];
    let hint = "Only episodes whose ads are removed already.";
    body.push(setting("Download by itself", hint, auto))
        .push(setting("Show archived episodes", "", archived))
        .push(buttons.spacing(10))
        .into()
}

fn rules<'a>(s: &'a Session, r: &'a Rules) -> El<'a> {
    // Every control sends the rules as they are to be from then on.
    let with = |change: &dyn Fn(&mut Rules)| {
        let mut r = r.clone();
        change(&mut r);
        more(More::Draft(Draft::Rules(r)))
    };
    let tick = |label: &'a str, on: bool, change: &dyn Fn(&mut Rules)| -> El<'a> {
        let to = with(change);
        checkbox(on)
            .label(label)
            .text_size(14)
            .on_toggle(move |_| to.clone())
            .into()
    };
    let states = row![
        tick("Unplayed", r.unplayed, &|r| r.unplayed ^= true),
        tick("In progress", r.in_progress, &|r| r.in_progress ^= true),
        tick("Played", r.played, &|r| r.played ^= true),
    ]
    .spacing(20);
    let released = choice(
        RELEASED.map(|(h, name)| (h, name.to_owned())),
        r.released_within_hours,
        |h| with(&|r| r.released_within_hours = h),
    );
    let minutes = |any: &str| {
        let all = [
            None,
            Some(10),
            Some(20),
            Some(30),
            Some(45),
            Some(60),
            Some(90),
        ];
        let any = any.to_owned();
        all.map(|m| (m, m.map_or(any.clone(), |m: u32| format!("{m} min"))))
    };
    let longer = choice(minutes("Any"), r.longer_than_minutes, |m| {
        with(&|r| r.longer_than_minutes = m)
    });
    let shorter = choice(minutes("Any"), r.shorter_than_minutes, |m| {
        with(&|r| r.shorter_than_minutes = m)
    });
    let downloaded = choice(
        [
            (None, "All".to_owned()),
            (Some(true), "On this PC".into()),
            (Some(false), "Not on this PC".into()),
        ],
        r.downloaded,
        |d| with(&|r| r.downloaded = d),
    );
    let starred = with(&|r| r.starred ^= true);
    let starred = toggler(r.starred).on_toggle(move |_| starred.clone());
    let ready = with(&|r| r.ready ^= true);
    let ready = toggler(r.ready).on_toggle(move |_| ready.clone());
    let everything = with(&|r| r.podcasts.clear());
    let all = checkbox(r.podcasts.is_empty())
        .label("All podcasts")
        .text_size(14)
        .on_toggle(move |_| everything.clone());
    let each = s.feeds.iter().map(|f| {
        let on = r.podcasts.contains(&f.slug);
        let to = with(&|r| {
            if on {
                r.podcasts.retain(|p| *p != f.slug);
            } else {
                r.podcasts.push(f.slug.clone());
            }
        });
        let tick = checkbox(on)
            .label(f.name())
            .text_size(14)
            .on_toggle(move |_| to.clone());
        container(tick).width(250).height(24).clip(true).into()
    });
    let each = row(each).spacing(12).wrap().vertical_spacing(8);
    column![
        setting("Status", "None ticked means any.", states),
        setting("Released", "", container(released).max_width(520)),
        setting("Longer than", "", container(longer).max_width(520)),
        setting("Shorter than", "", container(shorter).max_width(520)),
        setting("Downloaded", "", downloaded),
        setting("Only starred", "", starred),
        setting("Only ready to play", "The ads are removed already.", ready),
        section("Podcasts", column![all, each].spacing(12)),
    ]
    .spacing(18)
    .into()
}

/// The small window for choosing a playlist, and how high it is.
pub fn add_to<'a>(s: &'a Session, keys: &[EpisodeKey]) -> (El<'a>, iced::Size) {
    let choose = |event| Message::Ui(Event::Choose(Box::new(Event::More(event))));
    let mine = s.playlists.iter().filter(|(p, _)| p.rules.is_none());
    let line = |icon: svg::Svg<'static>, name: &'a str, event| -> El<'a> {
        let label = row![icon, line(name, 14, TEXT, FONT)].spacing(12);
        button(label.align_y(Center))
            .width(Fill)
            .height(34)
            .padding([7, 12])
            .style(theme::menu_item)
            .on_press(choose(event))
            .into()
    };
    let mut all = vec![line(
        icon!("add", 18, ACCENT),
        "New playlist",
        More::PutInNew(keys.to_vec()),
    )];
    all.extend(mine.map(|(p, _)| {
        let put = More::Put(p.id, keys.to_vec(), true);
        line(icon!("playlist", 18, TEXT2), &p.name, put)
    }));
    let height = (all.len() as f32 * 34.0 + 46.0).min(420.0);
    let title = container(t("Add to playlist", 13, TEXT3).font(BOLD)).padding([5, 12]);
    let body = column![title, iced::widget::scrollable(column(all))];
    (body.into(), iced::Size::new(280.0, height))
}

pub fn history(s: &Session) -> El<'_> {
    let clear = (!s.history.is_empty()).then_some(more(More::ClearHistory));
    let head = header("History", btn("Clear history", Kind::Secondary, clear));
    if s.history.is_empty() {
        let hint = "Every episode you listen to is listed here.";
        return page(head, empty("Nothing heard yet", hint));
    }
    let mut rows = column![].spacing(2);
    let mut day = "";
    for heard in &s.history {
        let key = &heard.key;
        let buttons = std::iter::once(play_btn(s, key));
        let buttons = buttons.chain(queue_btns(s, key));
        let buttons = buttons.chain([played_btn(s, key)]).collect();
        let Some(row) = known_row(s, key, buttons) else {
            continue;
        };
        if day != heard.day {
            day = &heard.day;
            let name = format::date(day).unwrap_or_default();
            let name = container(b(name, 15));
            rows = rows.push(name.padding(iced::padding::top(14).bottom(4).left(12)));
        }
        rows = rows.push(row);
    }
    page(head, rows)
}

pub fn files(s: &Session) -> El<'_> {
    let bytes = s.saved(true).map(|d| d.bytes).sum();
    let add = btn("Add files", Kind::Primary, Some(more(More::PickFiles)));
    let size = t(format::size(bytes), 14, TEXT2);
    let head = header("My files", row![size, add].spacing(14).align_y(Center));
    if s.saved(true).next().is_none() {
        let hint = "Add MP3 files of your own, such as lectures or audiobooks. They are copied and \
                    stay on this PC.";
        return page(head, empty("No files", hint));
    }
    let rows = s.saved(true).filter_map(|d| {
        let mut buttons = vec![play_btn(s, &d.key)];
        buttons.extend(queue_btns(s, &d.key));
        buttons.push(played_btn(s, &d.key));
        let gone = Event::Delete(vec![d.key.clone()], crate::actions::From::ThisPc);
        buttons.push(icon_btn(
            icon!("trash", 18, TEXT2),
            "Delete from this PC",
            gone,
        ));
        known_row(s, &d.key, buttons)
    });
    page(head, column(rows).spacing(2))
}

const WEEKS: i64 = 53;

pub fn stats(s: &Session) -> El<'_> {
    let head = b("Statistics", 28);
    let all = &s.stats;
    let Some(first) = all.days.first() else {
        let hint = "Counting starts with the next episode you play on this PC.";
        return page(head, empty("Nothing counted yet", hint));
    };
    let since = format::date(&first.day).unwrap_or_default();
    let total = column![
        t(format!("Listened since {since}"), 14, TEXT2),
        b(format::long(all.listened), 38),
        t(
            format!(
                "{} finished",
                format::count(all.finished as usize, "episode")
            ),
            14,
            TEXT2
        ),
    ]
    .spacing(4);
    let saved = [
        ("Ads removed by your server", all.ads),
        ("Playing faster", all.faster),
        ("Trimming silence", all.trimmed),
        ("Skipping", all.skipped),
    ];
    let sum: f64 = saved.iter().map(|x| x.1).sum();
    let saved = saved
        .into_iter()
        .filter(|x| x.1 > 0.0 || s.served() || x.0 != saved[0].0);
    let rows = saved.map(|(name, time)| {
        row![
            t(name, 15, TEXT).width(Fill),
            t(format::long(time), 15, TEXT2)
        ]
        .into()
    });
    let saved = section(
        "Time saved",
        column(rows)
            .push(row![b("Total", 15).width(Fill), b(format::long(sum), 15)])
            .spacing(8)
            .max_width(560),
    );
    let most = all.podcasts.first().map_or(1.0, |p| p.listened);
    let most = all.podcasts.iter().map(|p| {
        let name = s.podcast_name(&p.slug);
        let bar = progress_bar(0.0..=most as f32, p.listened as f32)
            .girth(4)
            .style(theme::bar(ACCENT));
        let names = row![
            line(name, 14, TEXT, FONT),
            t(format::long(p.listened), 13, TEXT2)
        ];
        row![
            cover(s, &p.slug, name, 40.0),
            column![names.spacing(12), bar].spacing(6).width(Fill)
        ]
        .spacing(14)
        .align_y(Center)
        .into()
    });
    let most = section("Most heard", column(most).spacing(12).max_width(560));
    let note = t(counted_on(all.devices), 13, TEXT3);
    page(
        head,
        column![total, activity(all), saved, most, note].spacing(30),
    )
}

fn counted_on(devices: u64) -> String {
    if devices > 1 {
        format!("Counted on {devices} devices.")
    } else {
        "Counted on one device so far. With sync on, all your devices count together.".into()
    }
}

/// A year of days, week by week, darker or lighter by how much was heard.
fn activity(all: &Stats) -> El<'_> {
    let Some(today) = all.today.as_deref().and_then(format::day_number) else {
        return space().into();
    };
    let heard: std::collections::HashMap<i64, f64> = all
        .days
        .iter()
        .filter_map(|d| Some((format::day_number(&d.day)?, d.listened)))
        .collect();
    let shade = |time: f64| match time / 60.0 {
        m if m <= 0.0 => 0,
        m if m < 20.0 => 1,
        m if m < 60.0 => 2,
        m if m < 120.0 => 3,
        _ => 4,
    };
    let ink = |step: usize| {
        let share = [0.0, 0.3, 0.5, 0.75, 1.0][step];
        mix(look(RAISED), look(ACCENT), share)
    };
    let square = move |step: usize| {
        container(space().width(12).height(12)).style(theme::plain(ink(step), 3.0))
    };
    // Weeks begin on Sunday, as in Pocket Casts. Day 0 was a Thursday.
    let start = today - (today + 4).rem_euclid(7) - (WEEKS - 1) * 7;
    let weeks = (0..WEEKS).map(|w| {
        let days = (0..7).map(|d| {
            let day = start + w * 7 + d;
            if day > today {
                return space().width(12).height(12).into();
            }
            let time = heard.get(&day).copied().unwrap_or(0.0);
            let when = format::date(&format::day_name(day)).unwrap_or_default();
            let text = if time > 0.0 {
                format!("{when}: {}", format::long(time))
            } else {
                format!("{when}: nothing")
            };
            let tip = container(t(text, 12, TEXT))
                .padding([4, 8])
                .style(theme::panel(RAISED, 4.0));
            tooltip(square(shade(time)), tip, tooltip::Position::Top).into()
        });
        column(days).spacing(3).into()
    });
    let legend = row![t("Less", 12, TEXT3)]
        .extend((0..5).map(|step| square(step).into()))
        .push(t("More", 12, TEXT3))
        .spacing(4)
        .align_y(Center);
    section(
        "Listening activity",
        column![row(weeks).spacing(3), legend].spacing(10),
    )
}

pub fn settings(app: &App) -> El<'_> {
    let head = column![
        b("Settings", 28),
        app.session
            .as_ref()
            .filter(|s| s.served())
            .map(crate::server_view::sides)
    ]
    .spacing(14);
    if let Some(s) = app
        .session
        .as_ref()
        .filter(|s| s.server.front && s.served())
    {
        return page(head, crate::server_view::entrance(s));
    }
    let served = app.session.as_ref().is_some_and(Session::served);
    let p = app.prefs;
    let set = move |change: &dyn Fn(&mut Prefs)| {
        let mut p = p;
        change(&mut p);
        more(More::Set(p))
    };
    let switch = |on: bool, change: &dyn Fn(&mut Prefs)| -> El {
        let to = set(change);
        toggler(on).on_toggle(move |_| to.clone()).into()
    };
    let looks = [
        (Look::Dark, "Dark".to_owned()),
        (Look::Light, "Light".into()),
        (Look::System, "Same as Windows".into()),
    ];
    let looks = choice(looks, p.look, |look| set(&|p| p.look = look));
    let accents = [
        (Accent::Blue, "Blue"),
        (Accent::Green, "Green"),
        (Accent::Red, "Red"),
        (Accent::Purple, "Purple"),
    ];
    let accents = row(accents.map(|(a, name)| {
        let color = theme::accent(a).0;
        let dot = container(space().width(14).height(14)).style(theme::plain(color, 7.0));
        button(row![dot, t(name, 13, TEXT)].spacing(8).align_y(Center))
            .padding([6, 12])
            .style(theme::swatch(color, a == p.accent))
            .on_press(set(&|p| p.accent = a))
            .into()
    }))
    .spacing(8);
    let seconds = |now: u32| {
        let mut all = vec![5, 10, 15, 30, 45, 60];
        if !all.contains(&now) {
            all.push(now);
        }
        all.into_iter().map(|n| (n, format!("{n} s")))
    };
    let back = choice(seconds(p.skip_back), p.skip_back, |n| {
        set(&|p| p.skip_back = n)
    });
    let forward = choice(seconds(p.skip_forward), p.skip_forward, |n| {
        set(&|p| p.skip_forward = n)
    });
    let after = [
        (None, "Never"),
        (Some(0), "At once"),
        (Some(24), "After 1 day"),
        (Some(48), "After 2 days"),
        (Some(168), "After 1 week"),
    ];
    let after = choice(
        after.map(|(h, name)| (h, name.to_owned())),
        p.archive_after,
        |h| set(&|p| p.archive_after = h),
    );
    let group = |name, rows: Vec<El<'static>>| -> El<'static> {
        container(column![b(name, 17), column(rows).spacing(18)].spacing(18))
            .padding(22)
            .width(Fill)
            .style(theme::panel(BG, 10.0))
            .into()
    };
    let archive_hint = if served {
        "An archived episode stays on the server and in its podcast. Only the lists leave it out."
    } else {
        "An archived episode stays in its podcast. Only the lists leave it out."
    };
    // Going by sounds needs some that were marked in the podcast before.
    let all = Mode::ALL.into_iter().filter(|m| *m != Mode::CueOnly);
    let new_mode = pick_list(all.collect::<Vec<_>>(), Some(p.new_mode), |mode| {
        Message::Ui(Event::Bulk(BulkEvent::New(mode)))
    })
    .padding([8, 10])
    .text_size(14)
    .width(236);
    let groups = column![
        app.session.as_ref().map(crate::source::group),
        group(
            "Appearance",
            vec![
                setting("Theme", "", looks),
                setting("Accent color", "", accents),
                setting(
                    "Show the spectrum in the player",
                    "The tones of an episode in place of its waveform. The button in the player \
                     changes it too.",
                    toggler(p.spectrum).on_toggle(|on| Message::Ui(Event::ShowSpectrum(on)))
                ),
            ]
        ),
        group(
            "Playback",
            vec![
                setting("Skip back", "", back),
                setting("Skip forward", "", forward),
                setting(
                    "Trim silence",
                    "Shortens long pauses. Quiet music can lose something too.",
                    switch(p.trim, &|p| p.trim ^= true)
                ),
                setting(
                    "Volume boost",
                    "Makes quiet voices louder.",
                    switch(p.boost, &|p| p.boost ^= true)
                ),
                setting(
                    "Keep playing",
                    "When Up next is empty, goes on with the list you started from.",
                    switch(p.autoplay, &|p| p.autoplay ^= true)
                ),
                setting(
                    "Pick up the thread",
                    "Goes back 10 seconds after 5 minutes, 15 after an hour and 30 after a day.",
                    switch(p.rewind, &|p| p.rewind ^= true)
                ),
                setting(
                    "Media keys jump to chapters",
                    "The next and previous keys, where an episode has chapters.",
                    switch(p.chapter_keys, &|p| p.chapter_keys ^= true)
                ),
            ]
        ),
        group(
            "New episodes on this PC",
            vec![setting(
                "Keep running in the background",
                "Closing the window leaves SubCast beside the clock, so notifications and downloads \
                 go on.",
                switch(p.background, &|p| p.background ^= true)
            )]
        ),
        group(
            "Archive",
            vec![
                setting("Archive played episodes", archive_hint, after),
                setting(
                    "Starred episodes too",
                    "",
                    switch(p.archive_starred, &|p| p.archive_starred ^= true)
                ),
                setting(
                    "Show archived episodes in podcasts",
                    "The button on a podcast's page changes it too.",
                    switch(p.show_archived, &|p| p.show_archived ^= true)
                ),
            ]
        ),
        group(
            "My files",
            vec![
                setting(
                    "Put new files in Up next",
                    "",
                    switch(p.queue_files, &|p| p.queue_files ^= true)
                ),
                setting(
                    "Delete files once they are played",
                    "Only the copy in SubCast.",
                    switch(p.delete_played_files, &|p| p.delete_played_files ^= true)
                ),
            ]
        ),
        served.then(|| group(
            "Podcasts you add",
            vec![setting(
                "What to do",
                "What your server does with podcasts that you add in this app.",
                new_mode
            )]
        )),
        group(
            "Import and export",
            vec![setting(
                "Podcasts",
                "An OPML file, which other podcast apps can read too.",
                row![
                    btn(
                        "Import OPML",
                        Kind::Secondary,
                        Some(Message::Ui(Event::Import))
                    ),
                    btn(
                        "Export OPML",
                        Kind::Secondary,
                        Some(Message::Ui(Event::Export))
                    ),
                ]
                .spacing(8)
            )]
        ),
        served.then(|| group(
            "Connection",
            vec![setting(
                "Address, sign-in and sync",
                "",
                row![
                    btn("Connection", Kind::Secondary, Some(go(Page::Connection))),
                    btn("Sync", Kind::Secondary, Some(go(Page::Sync))),
                ]
                .spacing(8)
            )]
        )),
        row![
            t(concat!("SubCast ", env!("CARGO_PKG_VERSION")), 13, TEXT3),
            btn("Licences", Kind::Secondary, Some(go(Page::Licences))),
        ]
        .spacing(16)
        .align_y(Center),
    ];
    page(head, groups.spacing(16).max_width(940))
}

/// Shows or hides the archived episodes of a podcast.
pub fn archived_btn(s: &Session) -> Option<El<'_>> {
    let slug = s.list_slug();
    let n = s
        .episodes
        .iter()
        .filter(|e| s.archived.contains(&e.key(slug)));
    (n.count() > 0).then(|| {
        let label = if s.hide_archived {
            "Show archived"
        } else {
            "Hide archived"
        };
        let to = more(More::HideArchived(!s.hide_archived));
        btn(label, Kind::Secondary, Some(to))
    })
}

/// Opens the choice of playlists for one episode.
pub fn popup_for(key: &EpisodeKey) -> Event {
    Event::Popup(Popup::AddTo(vec![key.clone()]))
}
