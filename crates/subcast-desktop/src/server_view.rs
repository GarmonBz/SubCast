//! The pages about the MinusPod server, drawn from the list in the core.

use iced::{
    Alignment::Center,
    Length::{Fill, FillPortion},
    widget::{
        button, column, container, pick_list, row, svg, text, text_editor, text_input, toggler,
    },
};
use minuspod_core::{
    Error,
    admin::{self, Action, Column, Field, FieldKind, Form, Needs, Part, PartKind, at as value_at},
};
use serde_json::Value;

use crate::{
    app::{Event, Message, Page, Session},
    format,
    server::{
        At, Dialog, Input, Place, ROWS, ServerEvent, Shown, Typed, What, area, changed, is_long,
        key, server,
    },
    status_view,
    theme::{self, *},
    view::{El, b, btn, finder, icon, icon_btn, page, t},
};

/// Values longer than this are cut off in a table until their row is opened.
const SHORT: usize = 160;
/// Lists in an answer are shown up to here.
const MANY: usize = 40;

/// A value with the name that people know it by.
#[derive(Debug, Clone, PartialEq)]
struct Named(Value, String);

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

/// The settings of this app and those of the server.
pub fn sides(s: &Session) -> El<'_> {
    let front = s.server.front;
    choice(
        [(false, "This app"), (true, "Your MinusPod server")]
            .into_iter()
            .map(move |(on, name)| (on == front, name, server(ServerEvent::Front(on)))),
    )
}

/// The part of the settings that leads to the server's own.
pub fn entrance(s: &Session) -> El<'_> {
    let search = finder(
        "server settings",
        "Search all server settings and tools",
        &s.server.find,
        10.0,
        |text| server(ServerEvent::Find(text)),
        None,
        Event::Server(ServerEvent::ClearFind),
    );
    let found = admin::find(&s.server.find);
    let body: El = if !s.server.find.trim().is_empty() {
        let more = found.len().saturating_sub(MANY);
        let rows = found.into_iter().take(MANY).map(|spot| {
            let place = area(spot.area).map(|a| format!("{}, {}", a.name, a.tabs[spot.tab].name));
            let names = column![
                t(spot.name, 14, TEXT),
                t(place.unwrap_or_default(), 12, TEXT3)
            ];
            button(names.spacing(2))
                .width(Fill)
                .padding([8, 12])
                .style(theme::btn(Kind::Quiet(false)))
                .on_press(Message::Ui(Event::Open(Page::Server(spot.area, spot.tab))))
                .into()
        });
        if rows.len() == 0 {
            t("Nothing found.", 14, TEXT2).into()
        } else {
            let more = (more > 0).then(|| t(format!("{more} more. Type more words."), 13, TEXT3));
            column![column(rows), more].spacing(6).into()
        }
    } else {
        let tiles = admin::areas().iter().enumerate().map(|(i, a)| {
            let names = column![
                b(a.name.as_str(), 14),
                t(a.about.as_str(), 12, TEXT3).height(32)
            ];
            button(names.spacing(4))
                .width(272)
                .padding([12, 14])
                .style(theme::btn(Kind::Secondary))
                .on_press(Message::Ui(Event::Open(Page::Server(i, 0))))
                .into()
        });
        row(tiles).spacing(10).wrap().vertical_spacing(10).into()
    };
    column![search, body].spacing(14).max_width(1000).into()
}

/// A row of buttons of which one is chosen.
fn choice<'a>(all: impl Iterator<Item = (bool, &'a str, Message)>) -> El<'a> {
    row(all.map(|(on, label, message)| {
        let kind = if on { Kind::Primary } else { Kind::Secondary };
        button(text(label).size(13))
            .padding([6, 12])
            .style(theme::btn(kind))
            .on_press(message)
            .into()
    }))
    .spacing(8)
    .wrap()
    .vertical_spacing(8)
    .into()
}

fn panel<'a>(body: impl Into<El<'a>>) -> El<'a> {
    container(body)
        .padding(20)
        .width(Fill)
        .style(theme::panel(BG, 10.0))
        .into()
}

pub fn server_page(s: &Session, a: usize, tab_at: usize) -> El<'_> {
    let Some((area, tab)) = area(a).and_then(|area| Some((area, area.tabs.get(tab_at)?))) else {
        return t("This page is gone.", 14, TEXT2).into();
    };
    let back = icon_btn(
        icon!("back", 20, TEXT2),
        "Settings",
        Event::Open(Page::Settings),
    );
    let reload = icon_btn(
        icon!("sync", 18, TEXT2),
        "Load again",
        Event::Server(ServerEvent::Reload),
    );
    let names = column![b(area.name.as_str(), 28), t(area.about.as_str(), 14, TEXT2)];
    let head = row![back, names.spacing(2).width(Fill), reload]
        .spacing(10)
        .align_y(Center);
    let tabs = area.tabs.iter().enumerate().map(|(i, tab)| {
        let open = Message::Ui(Event::Open(Page::Server(a, i)));
        (i == tab_at, tab.name.as_str(), open)
    });
    let needs = if area.needs == Needs::Nothing {
        tab.needs
    } else {
        area.needs
    };
    let about = (needs != Needs::Nothing).then(|| about(s, needs));
    let mut parts = column![].spacing(16);
    if s.server.is_ready(needs) {
        for (i, p) in tab.parts.iter().enumerate() {
            let at = (a, tab_at, i);
            // An older server has none of it.
            let unknown = |v| p.kind == PartKind::Form && !p.fields.iter().any(|f| f.is_known(v));
            if !matches!(s.server.answer(at), Some(Ok(v)) if unknown(v)) {
                parts = parts.push(part_box(s, at, p));
            }
        }
    }
    let details = details(s, (a, tab_at), &tab.parts);
    let web = tab.web.then(|| {
        let address = format!("{}/", s.client.address());
        let open = Message::Ui(Event::OpenLink(address));
        panel(
            row![
                t(tab.about.as_str(), 14, TEXT2).width(Fill),
                btn("Open MinusPod", Kind::Secondary, Some(open))
            ]
            .spacing(16)
            .align_y(Center),
        )
    });
    page(
        column![head, choice(tabs), about].spacing(16),
        column![parts, details, web].spacing(16).max_width(1000),
    )
}

/// Which podcast or episode a page is about.
fn about(s: &Session, needs: Needs) -> El<'_> {
    let shows = s
        .feeds
        .iter()
        .map(|f| Named(f.slug.clone().into(), f.title.clone()));
    let shows: Vec<Named> = shows.collect();
    let chosen = shows
        .iter()
        .find(|n| n.0 == s.server.slug.as_str())
        .cloned();
    let show = pick_list(shows, chosen, |n: Named| {
        server(ServerEvent::Feed(n.0.as_str().unwrap_or_default().into()))
    })
    .placeholder("Choose a podcast")
    .padding(10)
    .text_size(14)
    .width(FillPortion(2));
    let episode = (needs == Needs::Episode && !s.server.slug.is_empty()).then(|| {
        let answer = s.server.episodes().map(|ask| key(&ask));
        let answer = answer.and_then(|k| s.server.answers.get(&k)?.as_ref().ok());
        let mut all = named(answer, "episodes", "episodeId", "title");
        let id = &s.server.episode;
        // It can be older than those in the list.
        if !id.is_empty() && !all.iter().any(|n| n.0 == id.as_str()) {
            let known = s.known.iter().find(|(k, _)| k.episode_id == *id);
            let name = known.map_or("The episode you came from", |(_, e)| e.title.as_str());
            all.insert(0, Named(id.clone().into(), name.into()));
        }
        let chosen = all.iter().find(|n| n.0 == id.as_str()).cloned();
        pick_list(all, chosen, |n: Named| {
            server(ServerEvent::Episode(
                n.0.as_str().unwrap_or_default().into(),
            ))
        })
        .placeholder("Choose one of its newest 100 episodes")
        .padding(10)
        .text_size(14)
        .width(FillPortion(3))
    });
    row![show, episode].spacing(10).into()
}

/// A list in an answer as choices.
fn named(answer: Option<&Value>, at: &str, value: &str, label: &str) -> Vec<Named> {
    let list = answer.and_then(|a| value_at(a, at)?.as_array());
    let all = list.into_iter().flatten().filter_map(|row| {
        let id = if row.is_object() {
            value_at(row, value)?.clone()
        } else {
            row.clone()
        };
        let name = value_at(row, label).and_then(Value::as_str);
        let name = name.filter(|n| !n.is_empty() && !label.is_empty());
        let name = name.map_or_else(|| short(&id), str::to_owned);
        Some(Named(id, name))
    });
    all.collect()
}

/// Everything the server said, for the parts that show only what matters.
fn details<'a>(s: &'a Session, at: (usize, usize), parts: &'static [Part]) -> Option<El<'a>> {
    let short = parts.iter().enumerate().filter(|(_, p)| p.is_short());
    let all: Vec<_> = short
        .filter_map(|(i, p)| {
            let answer = s.server.answer((at.0, at.1, i))?.as_ref().ok()?;
            Some((p, facts(answer, &p.skip, &p.only)))
        })
        .filter(|(_, all)| !all.is_empty())
        .collect();
    if all.is_empty() {
        return None;
    }
    let fold = status_view::fold(s.server.details);
    if !s.server.details {
        return Some(fold);
    }
    let many = all.len() > 1;
    let all = all.into_iter().map(|(p, all)| {
        let head = many.then(|| b(p.title.as_str(), 16));
        column![head, fact_rows(all)].spacing(12).into()
    });
    Some(
        column![fold, panel(column(all).spacing(28))]
            .spacing(8)
            .into(),
    )
}

/// The numbers and lines of an answer that matter.
fn short_box<'a>(p: &'static Part, answer: &'a Value) -> El<'a> {
    let tiles = (!p.tiles.is_empty()).then(|| status_view::tiles(&p.tiles, answer, p.bare));
    let lines = status_view::lines(p, answer);
    let lines = (!lines.is_empty()).then(|| status_view::line_rows(lines));
    if !p.bare {
        return column![tiles, lines].spacing(18).into();
    }
    let lines = lines.map(|l| panel(column![b(p.title.as_str(), 17), l].spacing(16)));
    column![tiles, lines].spacing(16).into()
}

fn part_box<'a>(s: &'a Session, at: At, p: &'static Part) -> El<'a> {
    if let (true, Some(Ok(answer))) = (p.bare, s.server.answer(at)) {
        return short_box(p, answer);
    }
    let head = (!p.title.is_empty()).then(|| b(p.title.as_str(), 17));
    let about = (!p.about.is_empty()).then(|| t(p.about.as_str(), 13, TEXT3));
    let body: El = match p.kind {
        PartKind::Actions => actions(s, at, p),
        _ => match s.server.answer(at) {
            None => t("Loading…", 14, TEXT3).into(),
            Some(Err(e)) => trouble(e),
            Some(Ok(answer)) => match p.kind {
                PartKind::Form => form(s, at, p, answer),
                PartKind::Table if p.chart => status_view::chart(p, answer),
                PartKind::Facts if p.is_short() => short_box(p, answer),
                PartKind::Table => table(s, at, p, answer),
                _ => {
                    let all = facts(answer, &p.skip, &p.only);
                    if all.is_empty() {
                        t("Nothing yet.", 14, TEXT2).into()
                    } else {
                        fact_rows(all)
                    }
                }
            },
        },
    };
    let below = below(s, at, None);
    let names = column![head, about].spacing(4);
    panel(column![names, body, below].spacing(16))
}

/// The server has no answer for this, which is common: not every feature is set up.
fn trouble<'a>(e: &Error) -> El<'a> {
    t(e.to_string(), 14, TEXT2).into()
}

/// The questions or the answer that belong right here.
fn below<'a>(s: &'a Session, at: At, row_at: Option<usize>) -> Option<El<'a>> {
    let d = s.server.dialog.as_ref();
    let d = d.filter(|d| d.at == at && d.row.as_ref().map(|r| r.0) == row_at);
    let r = s.server.result.as_ref();
    let r = r.filter(|r| r.at == at && r.row == row_at);
    let both = column![r.map(|r| result(s, r)), d.map(|d| dialog(s, d))].spacing(12);
    (d.is_some() || r.is_some()).then(|| both.into())
}

fn inner<'a>(body: impl Into<El<'a>>) -> El<'a> {
    container(body)
        .padding(16)
        .width(Fill)
        .style(theme::panel(SURFACE, 8.0))
        .into()
}

fn result<'a>(s: &'a Session, r: &'a Shown) -> El<'a> {
    let close = icon_btn(
        icon!("close", 14, TEXT2),
        "Close",
        Event::Server(ServerEvent::CloseResult),
    );
    let head = row![b(r.name.as_str(), 15).width(Fill), close].align_y(Center);
    let all = facts(&r.value, &[], &[]);
    let body: El = if all.is_empty() {
        t("The server has nothing to report.", 14, TEXT2).into()
    } else {
        fact_rows(all)
    };
    let open = s
        .server
        .dialog
        .as_ref()
        .is_some_and(|d| d.what == What::Then);
    let then = r.then.as_ref().filter(|_| !open).map(|(a, _)| {
        let go = server(ServerEvent::Do(r.at, What::Then, None));
        btn(&a.label, Kind::Primary, Some(go))
    });
    inner(column![head, body, then].spacing(12))
}

fn dialog<'a>(s: &'a Session, d: &'a Dialog) -> El<'a> {
    let (fields, action) = s.server.questions(d);
    let name = action.map_or("Change", |a| a.label.as_str());
    let about = action.map(|a| a.about.as_str()).filter(|a| !a.is_empty());
    let base = d.row.as_ref().map_or(&Value::Null, |r| &r.1);
    let rows = fields
        .iter()
        .map(|f| field(s, Place::Dialog, f, base, Some(&d.typed)));
    let kind = if action.is_some_and(|a| a.danger) {
        Kind::Danger
    } else {
        Kind::Primary
    };
    let go = if action.is_none() { "Save" } else { name };
    let buttons = row![
        btn(go, kind, Some(server(ServerEvent::Go))),
        btn(
            "Cancel",
            Kind::Secondary,
            Some(server(ServerEvent::CloseDialog))
        )
    ];
    inner(
        column![
            b(name, 15),
            about.map(|a| t(a, 13, TEXT3)),
            column(rows).spacing(14),
            buttons.spacing(8)
        ]
        .spacing(14),
    )
}

fn action_btn<'a>(
    s: &Session,
    at: At,
    what: What,
    a: &'static Action,
    on: Option<(usize, &Value)>,
) -> El<'a> {
    let busy = s.server.busy.contains(&(at, a.label.clone()));
    let go = server(ServerEvent::Do(
        at,
        what,
        on.map(|(i, row)| (i, Box::new(row.clone()))),
    ));
    let ink = if a.danger { DANGER_TEXT } else { TEXT };
    let label = if busy { "Working…" } else { a.label.as_str() };
    let label = text(label).size(13);
    let label = if busy {
        label
    } else {
        label.style(theme::ink(ink))
    };
    button(label)
        .padding([7, 12])
        .style(theme::btn(Kind::Secondary))
        .on_press_maybe((!busy).then_some(go))
        .into()
}

/// Buttons, with an explanation beside those that have one.
fn actions<'a>(s: &'a Session, at: At, p: &'static Part) -> El<'a> {
    let (told, bare): (Vec<_>, Vec<_>) = p
        .actions
        .iter()
        .enumerate()
        .partition(|(_, a)| !a.about.is_empty());
    let one = |(i, a): (usize, &'static Action)| action_btn(s, at, What::Act(i), a, None);
    let bare = (!bare.is_empty()).then(|| {
        let all = row(bare.into_iter().map(one));
        all.spacing(8).wrap().vertical_spacing(8)
    });
    let told = told.into_iter().map(|(i, a)| {
        let about = t(a.about.as_str(), 13, TEXT3).width(Fill);
        let line = row![one((i, a)), about];
        line.spacing(14).align_y(Center).into()
    });
    column![bare, column(told).spacing(10)].spacing(12).into()
}

fn form<'a>(s: &'a Session, at: At, p: &'static Part, answer: &'a Value) -> El<'a> {
    let typed = s.server.forms.get(&at);
    let rows = p
        .fields
        .iter()
        .filter(|f| f.is_known(answer))
        .map(|f| field(s, Place::Form(at), f, answer, typed));
    let changes = typed.map(|typed| changed(&p.fields, typed, answer));
    let busy = s.server.busy.contains(&(at, "Save".into()));
    let dirty = match &changes {
        Some(Ok(all)) => !all.is_empty(),
        Some(Err(_)) => true,
        None => false,
    };
    let save = match (busy, p.save.as_str()) {
        (true, _) => "Saving…",
        (_, "") => "Save",
        (_, name) => name,
    };
    let wrong = match changes {
        Some(Err(e)) => Some(t(e, 13, DANGER_TEXT)),
        _ => None,
    };
    let go = (dirty && !busy && wrong.is_none()).then(|| server(ServerEvent::Save(at)));
    let undo = dirty.then(|| {
        let undo = server(ServerEvent::Revert(at));
        btn("Discard changes", Kind::Secondary, Some(undo))
    });
    let mut buttons = row![btn(save, Kind::Primary, go), undo].spacing(8);
    for (i, a) in p.actions.iter().enumerate() {
        buttons = buttons.push(action_btn(s, at, What::Act(i), a, None));
    }
    let end = column![wrong, buttons.align_y(Center)].spacing(10);
    column![column(rows).spacing(16), end].spacing(18).into()
}

fn range(f: &Field) -> Option<String> {
    let typed = matches!(f.kind, FieldKind::Whole | FieldKind::Number);
    match (f.min, f.max) {
        (Some(min), Some(max)) if typed => Some(format!("{min} to {max}")),
        (Some(min), None) if typed && min > 0.0 => Some(format!("At least {min}")),
        _ => None,
    }
}

/// One setting, with its value as the user left it or as the server has it.
fn field<'a>(
    s: &'a Session,
    place: Place,
    f: &'static Field,
    answer: &'a Value,
    typed: Option<&'a Typed>,
) -> El<'a> {
    let name = f.key.as_str();
    let input = typed.and_then(|t| t.get(name));
    let on_server = f.value(answer);
    let now = match input {
        Some(Input::Pick(value)) => value,
        _ => on_server.unwrap_or(&f.default),
    };
    let set = move |value: Value| server(ServerEvent::Pick(place, name, value));
    let hint = match (f.about.is_empty(), range(f)) {
        (false, Some(range)) => format!("{} {range}.", f.about),
        (false, None) => f.about.clone(),
        (true, range) => range.map(|r| format!("{r}.")).unwrap_or_default(),
    };
    let hint = (!hint.is_empty()).then(|| t(hint, 13, TEXT3));
    let names = column![t(f.label.as_str(), 15, TEXT), hint].spacing(2);
    let control: El = match f.kind {
        FieldKind::Switch => toggler(now.as_bool().unwrap_or_default())
            .on_toggle(move |on| set(on.into()))
            .into(),
        FieldKind::Choice => {
            // No choice and an empty one are the same to the server.
            let same = |v: &Value| v == now || (now.is_null() && *v == "");
            if f.options.len() <= 4 {
                let all = f
                    .options
                    .iter()
                    .map(|(value, label)| (same(value), label.as_str(), set(value.clone())));
                container(choice(all)).max_width(560).into()
            } else {
                let all = f.options.iter().map(|(v, n)| Named(v.clone(), n.clone()));
                let all: Vec<_> = all.collect();
                let chosen = all.iter().find(|n| same(&n.0)).cloned();
                pick_list(all, chosen, move |n: Named| set(n.0))
                    .placeholder("Choose")
                    .padding(9)
                    .text_size(14)
                    .width(280)
                    .into()
            }
        }
        FieldKind::Many => {
            let list = now.as_array().cloned().unwrap_or_default();
            let all = f.options.iter().map(|(value, label)| {
                let on = list.contains(value);
                let mut new = list.clone();
                if on {
                    new.retain(|v| v != value);
                } else {
                    new.push(value.clone());
                }
                (on, label.as_str(), set(new.into()))
            });
            let all: Vec<_> = all.collect();
            return column![names, choice(all.into_iter())].spacing(8).into();
        }
        _ if is_long(f) => {
            let Some(Input::Long(content)) = input else {
                return names.into();
            };
            let lines = content.line_count().clamp(3, 16) as f32;
            let editor = text_editor(content)
                .size(14)
                .padding(10)
                .height(lines * 19.0 + 22.0)
                .on_action(move |a| server(ServerEvent::Write(place, name, a)));
            return column![names, editor].spacing(8).into();
        }
        kind => {
            let text = match input {
                Some(Input::Text(text)) => text.clone(),
                _ => f.show(on_server.or(Some(&f.default))),
            };
            let secret = kind == FieldKind::Secret;
            // Only podcasts take what they leave open from the server.
            let follows =
                matches!(s.page, Page::Server(a, _) if area(a).is_some_and(|a| a.id == "podcast"));
            let hint = match kind {
                FieldKind::Secret if admin::is_set(on_server) => "Saved. Type to replace it",
                FieldKind::Secret => "Not set",
                _ if f.blank == "null" && follows => "Same as server",
                _ => "",
            };
            let narrow = matches!(kind, FieldKind::Whole | FieldKind::Number);
            let input = text_input(hint, &text)
                .on_input(move |text| server(ServerEvent::Type(place, name, text)))
                .secure(secret)
                .padding(9)
                .size(14)
                .width(if narrow { 150 } else { 340 });
            let ready = s.server.suggestions(f).zip(f.suggest.as_ref());
            let ready = ready.and_then(|(ask, from)| {
                let answer = s.server.answers.get(&key(&ask))?.as_ref().ok()?;
                let all = named(Some(answer), &from.at, &from.value, &from.label);
                (!all.is_empty()).then(|| {
                    let chosen = all.iter().find(|n| short(&n.0) == text).cloned();
                    pick_list(all, chosen, move |n: Named| {
                        server(ServerEvent::Type(place, name, short(&n.0)))
                    })
                    .placeholder("Choose")
                    .padding(9)
                    .text_size(14)
                    .width(150)
                })
            });
            row![input, ready].spacing(8).into()
        }
    };
    row![names.width(Fill), control]
        .spacing(24)
        .align_y(Center)
        .into()
}

fn table<'a>(s: &'a Session, at: At, p: &'static Part, answer: &'a Value) -> El<'a> {
    let rows = value_at(answer, &p.at).and_then(Value::as_array);
    let rows = rows.map(Vec::as_slice).unwrap_or_default();
    let typed = s.server.filters.get(&at);
    let filters = p.filters.iter().map(|f| -> El<'a> {
        let name = f.key.as_str();
        if f.kind == FieldKind::Choice {
            let now = match typed.and_then(|t| t.get(name)) {
                Some(Input::Pick(value)) => value,
                _ => &f.default,
            };
            let all = f.options.iter().map(|(value, label)| {
                let set = ServerEvent::Pick(Place::Filter(at), name, value.clone());
                (value == now, label.as_str(), server(set))
            });
            return choice(all);
        }
        let now = match typed.and_then(|t| t.get(name)) {
            Some(Input::Text(text)) => text.as_str(),
            _ => "",
        };
        let hint = format!("{}, then Enter", f.label);
        let clear = Event::Server(ServerEvent::ClearFilter(at, name));
        let set = move |text| server(ServerEvent::Type(Place::Filter(at), name, text));
        let go = Some(server(ServerEvent::Apply(at)));
        container(finder("filter", &hint, now, 9.0, set, go, clear))
            .max_width(420)
            .into()
    });
    let words = s.server.finds.get(&at).map_or("", String::as_str);
    let find = (!p.find.is_empty() && (rows.len() > 8 || !words.is_empty())).then(|| {
        let set = move |text| server(ServerEvent::FindIn(at, text));
        let clear = Event::Server(ServerEvent::FindIn(at, String::new()));
        container(finder("find", "Search", words, 9.0, set, None, clear)).max_width(420)
    });
    let add = p.add.as_ref();
    let add = add.map(|a| action_btn(s, at, What::Add, a, None));
    let low = words.to_lowercase();
    let mut fitting = rows.iter().enumerate().filter(|(_, r)| {
        low.is_empty()
            || p.find.iter().any(|k| {
                let text = value_at(r, k).map(short).unwrap_or_default();
                text.to_lowercase().contains(&low)
            })
    });
    let most = s.server.shown.get(&at).copied().unwrap_or(ROWS);
    let shown: Vec<_> = fitting.by_ref().take(most).collect();
    let left = fitting.count();
    let short_columns = || p.columns.iter().filter(|c| c.form != Form::Long);
    let head = row(short_columns().enumerate().map(|(i, c)| {
        t(c.label.as_str(), 12, TEXT3)
            .width(FillPortion(if i == 0 { 3 } else { 2 }))
            .into()
    }))
    .spacing(12);
    let unfolds = p.edit.is_some() || p.actions.len() > 2;
    // Keeps the names above their values.
    let room = if unfolds {
        34
    } else {
        p.actions.len() as u16 * 104
    };
    let head = head.push(iced::widget::space().width(room as f32));
    let body: El = if shown.is_empty() {
        let text = if low.is_empty() && !p.empty.is_empty() {
            p.empty.as_str()
        } else {
            "Nothing found."
        };
        t(text, 14, TEXT2).into()
    } else {
        let lines = shown
            .into_iter()
            .map(|(i, r)| table_row(s, at, p, i, r, unfolds));
        column![head, column(lines).spacing(6)].spacing(8).into()
    };
    let more = (left > 0).then(|| {
        let more = Some(server(ServerEvent::More(at)));
        row![
            btn("Show more", Kind::Secondary, more),
            t(format!("{left} more"), 13, TEXT3)
        ]
        .spacing(12)
        .align_y(Center)
    });
    let page = s.server.pages.get(&at).copied().unwrap_or_default();
    let next = !p.page.is_empty() && rows.len() >= p.limit;
    let pages = (page > 0 || next).then(|| {
        let go = |to| server(ServerEvent::Page(at, to));
        let back = (page > 0).then(|| go(page.saturating_sub(1)));
        row![
            btn("Previous", Kind::Secondary, back),
            t(format!("Page {}", page + 1), 13, TEXT2),
            btn("Next", Kind::Secondary, next.then(|| go(page + 1)))
        ]
        .spacing(12)
        .align_y(Center)
    });
    let mut top = column![].spacing(10);
    for f in filters {
        top = top.push(f);
    }
    column![top, find, add, body, more, pages]
        .spacing(12)
        .into()
}

fn table_row<'a>(
    s: &'a Session,
    at: At,
    p: &'static Part,
    i: usize,
    r: &'a Value,
    unfolds: bool,
) -> El<'a> {
    let open = s.server.open == Some((at, i));
    let cells = p.columns.iter().filter(|c| c.form != Form::Long);
    let cells = cells.enumerate().map(|(n, c)| {
        let ink = if n == 0 { TEXT } else { TEXT2 };
        t(cell(c, r, open), 14, ink)
            .width(FillPortion(if n == 0 { 3 } else { 2 }))
            .into()
    });
    let mut line = row(cells).spacing(12).align_y(Center);
    let buttons = || {
        let all = p.actions.iter().enumerate().filter(|(_, a)| a.fits(r));
        all.map(|(n, a)| action_btn(s, at, What::Act(n), a, Some((i, r))))
    };
    if !unfolds {
        let room = p.actions.len() as u32 * 104;
        if room > 0 {
            let all = row(buttons()).spacing(6);
            line = line.push(container(all).width(room).align_right(room));
        }
    }
    let long = p.columns.iter().filter(|c| c.form == Form::Long);
    let long = long.map(|c| {
        let text = cell(c, r, open);
        (!text.is_empty()).then(|| t(text, 13, TEXT3))
    });
    let mut body = column![line].spacing(8);
    for l in long {
        body = body.push(l);
    }
    if !unfolds {
        body = body.push(below(s, at, Some(i)));
        return container(body)
            .padding([10, 12])
            .width(Fill)
            .style(theme::panel(SURFACE, 6.0))
            .into();
    }
    let chevron = if open {
        icon!("up", 16, TEXT3)
    } else {
        icon!("down", 16, TEXT3)
    };
    let top = button(row![body.width(Fill), chevron].spacing(12).align_y(Center))
        .width(Fill)
        .padding([10, 12])
        .style(theme::btn(Kind::Quiet(open)))
        .on_press(server(ServerEvent::Unfold(at, i)));
    let tools = open.then(|| {
        let edit = p.edit.as_ref().map(|_| {
            let row = Some((i, Box::new(r.clone())));
            let go = server(ServerEvent::Do(at, What::Edit, row));
            button(text("Change").size(13))
                .padding([7, 12])
                .style(theme::btn(Kind::Primary))
                .on_press(go)
                .into()
        });
        let all = row(edit.into_iter().chain(buttons()));
        let all = all.spacing(8).wrap().vertical_spacing(8);
        container(column![all, below(s, at, Some(i))].spacing(12)).padding([8, 12])
    });
    container(column![top, tools])
        .width(Fill)
        .style(theme::panel(SURFACE, 6.0))
        .into()
}

fn cell(c: &Column, row: &Value, whole: bool) -> String {
    let Some(value) = value_at(row, &c.key) else {
        return String::new();
    };
    let text = written(c.form, value);
    if whole || text.chars().count() <= SHORT {
        return text;
    }
    let cut: String = text.chars().take(SHORT).collect();
    format!("{}…", cut.trim_end())
}

/// A value in the way that people write it.
pub fn written(form: Form, value: &Value) -> String {
    let number = value.as_f64().or_else(|| value.as_str()?.parse().ok());
    match (form, number) {
        (_, _) if value.is_null() => String::new(),
        (Form::Date, _) => value.as_str().map_or_else(|| short(value), moment),
        (Form::Time, Some(n)) => format::duration(n),
        (Form::Percent, Some(n)) => {
            let n = if n > 1.0 { n } else { n * 100.0 };
            format!("{} %", n.round())
        }
        (Form::Money, Some(n)) => money(n),
        (Form::Micros, Some(n)) => money(n / 1e6),
        (Form::Hours, Some(n)) => match (n.max(0.0) / 60.0).floor() as u64 {
            0 => format::long(n),
            m if m < 60 => format!("{m} min"),
            m => format!("{} h {} min", m / 60, m % 60),
        },
        (Form::Seconds, Some(n)) => format!("{} s", (n * 10.0).round() / 10.0),
        (Form::Size, Some(n)) => format::size(n.max(0.0) as u64),
        (Form::Megabytes, Some(n)) => format::size((n.max(0.0) * 1e6) as u64),
        (Form::Yes, _) => if admin::is_set(Some(value)) && value != 0 {
            "Yes"
        } else {
            "No"
        }
        .into(),
        (Form::Word, _) => format::stage_or_empty(&short(value)),
        _ => short(value),
    }
}

pub fn money(n: f64) -> String {
    if n != 0.0 && n.abs() < 0.1 {
        format!("${n:.4}")
    } else {
        format!("${n:.2}")
    }
}

/// The day and the time on the user's own clock.
pub fn moment(iso: &str) -> String {
    let Some(day) = format::date(iso) else {
        return iso.to_owned();
    };
    if iso.len() <= 10 {
        return day;
    }
    let local = minuspod_core::local_time(iso);
    let local = local.and_then(|l| Some(format!("{}, {}", format::date(&l)?, l.get(11..)?)));
    local.unwrap_or_else(|| iso.to_owned())
}

/// Any value on one line.
pub fn short(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(on) => if *on { "Yes" } else { "No" }.into(),
        Value::Number(n) => match n.as_f64() {
            // 0.30000000000000004 helps nobody.
            Some(f) if n.is_f64() => ((f * 1000.0).round() / 1000.0).to_string(),
            _ => n.to_string(),
        },
        Value::Array(list) => {
            let all: Vec<_> = list.iter().map(short).filter(|s| !s.is_empty()).collect();
            all.join(", ")
        }
        Value::Object(o) => {
            let all = o.iter().filter(|(_, v)| !v.is_null());
            let all: Vec<_> = all
                .map(|(k, v)| format!("{}: {}", words(k), fact(k, v)))
                .collect();
            all.join("; ")
        }
    }
}

/// `avgTimeSavedSeconds` becomes Avg time saved.
fn words(key: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = key.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        let next_low = chars.get(i + 1).is_some_and(|c| c.is_lowercase());
        let before = i.checked_sub(1).map(|i| chars[i]);
        let starts = c.is_uppercase() && before.is_some_and(|b| b.is_lowercase() || next_low);
        if (starts || matches!(c, '_' | '-')) && !out.ends_with(' ') {
            out.push(' ');
        }
        if !matches!(c, '_' | '-') {
            out.extend(c.to_lowercase());
        }
    }
    let units = [" seconds", " secs", " usd", " at", " bytes", " mb", " ms"];
    let bare = units.iter().find_map(|u| out.strip_suffix(u));
    let out = bare.map_or(out.clone(), str::to_owned);
    let mut chars = out.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => out,
    }
}

/// A value by what its name says about its unit.
fn fact(key: &str, value: &Value) -> String {
    let low = key.to_lowercase();
    let ends = |all: &[&str]| all.iter().any(|e| low.ends_with(e));
    match value.as_f64() {
        Some(n) if ends(&["seconds", "secs"]) => format::long(n),
        Some(n) if ends(&["usd", "cost"]) => money(n),
        Some(n) if ends(&["bytes"]) => format::size(n.max(0.0) as u64),
        Some(n) if ends(&["mb"]) => format::size((n.max(0.0) * 1e6) as u64),
        // A moment as a bare number says nothing.
        Some(_) if key.ends_with("At") => String::new(),
        Some(n) if ends(&["ms"]) => format!("{} ms", n.round()),
        None if value.is_string() => moment(value.as_str().unwrap_or_default()),
        _ => short(value),
    }
}

/// One line of an answer.
#[derive(Debug, PartialEq)]
pub struct Fact {
    pub depth: u16,
    pub name: String,
    pub value: String,
}

/// Everything in an answer that says something, one line each.
pub fn facts(answer: &Value, skip: &[String], only: &[String]) -> Vec<Fact> {
    let mut all = Vec::new();
    match answer {
        Value::Object(o) => {
            for (key, value) in o {
                let wanted = only.is_empty() || only.contains(key);
                if wanted && !skip.contains(key) {
                    add_fact(&mut all, 0, key, value);
                }
            }
        }
        Value::Null => {}
        other => add_fact(&mut all, 0, "", other),
    }
    all
}

fn add_fact(all: &mut Vec<Fact>, depth: u16, key: &str, value: &Value) {
    let push = |all: &mut Vec<Fact>, name: String, value: String| {
        all.push(Fact { depth, name, value });
    };
    match value {
        Value::Null => {}
        Value::Object(o) if o.contains_key("value") && o.contains_key("isDefault") => {
            add_fact(all, depth, key, &o["value"]);
        }
        Value::Object(o) => {
            let before = all.len();
            push(all, words(key), String::new());
            for (k, v) in o {
                add_fact(all, depth + 1, k, v);
            }
            if all.len() == before + 1 {
                all.pop();
            }
        }
        Value::Array(list) if list.is_empty() => {}
        Value::Array(list) if list.iter().any(Value::is_object) => {
            push(all, words(key), list.len().to_string());
            for v in list.iter().take(MANY) {
                all.push(Fact {
                    depth: depth + 1,
                    name: String::new(),
                    value: short(v),
                });
            }
        }
        value => {
            let text = fact(key, value);
            if !text.is_empty() {
                push(all, words(key), text);
            }
        }
    }
}

fn fact_rows<'a>(all: Vec<Fact>) -> El<'a> {
    let rows = all.into_iter().map(|f| -> El<'a> {
        let indent = f32::from(f.depth.min(4) * 18);
        let pad = iced::padding::left(indent);
        if f.value.is_empty() {
            return container(b(f.name, 14)).padding(pad.top(6)).into();
        }
        // Keys and addresses are there to be copied.
        let code = f.value.len() > 20 && !f.value.contains(' ');
        let copy = code.then(|| {
            icon_btn(
                icon!("list", 14, TEXT3),
                "Copy",
                Event::Server(ServerEvent::Copy(f.value.clone())),
            )
        });
        let value = t(f.value, 14, TEXT).width(FillPortion(3));
        if f.name.is_empty() {
            return container(row![value, copy].align_y(Center))
                .padding(pad)
                .into();
        }
        let name = container(t(f.name, 14, TEXT2)).padding(pad);
        row![name.width(FillPortion(2)), value, copy]
            .spacing(12)
            .align_y(Center)
            .into()
    });
    column(rows).spacing(7).into()
}
