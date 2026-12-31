//! The settings of one podcast, which open beside its episodes.

use iced::{
    Alignment::Center,
    Length::Fill,
    widget::{
        column, container, opaque, pick_list, responsive, row, scrollable, space, stack, svg,
        toggler,
    },
};

use crate::{
    app::{Event, Message, Session},
    choosing::ChapterEvent,
    folders::FolderEvent,
    folders_view::{Goal, folder_icon, goals},
    format,
    shows::{Archive, Effects, Here, MOST, Own},
    theme::{self, *},
    view::{BOLD_LABEL, El, b, icon, icon_btn, t},
};

const WIDTH: f32 = 350.0;
/// The least width at which there is room for both.
const ROOM: f32 = 900.0;

/// One of the things to choose from, with its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Named<T>(pub T, pub &'static str);

impl<T> std::fmt::Display for Named<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.1)
    }
}

pub const KEEP: [Named<u32>; 5] = [
    Named(0, "Off"),
    Named(1, "Newest"),
    Named(2, "Newest 2"),
    Named(3, "Newest 3"),
    Named(5, "Newest 5"),
];

pub const ARCHIVE: [Named<Archive>; 6] = [
    Named(Archive::AsEverywhere, "As in the settings"),
    Named(Archive::Never, "Never"),
    Named(Archive::After(0), "At once"),
    Named(Archive::After(24), "After 1 day"),
    Named(Archive::After(48), "After 2 days"),
    Named(Archive::After(168), "After 1 week"),
];

/// Puts settings beside the page, or over its edge if the window is narrow.
pub fn beside<'a>(
    open: impl Fn() -> Option<El<'a>> + 'a,
    page: impl Fn() -> El<'a> + 'a,
) -> El<'a> {
    responsive(move |size| {
        let beside = size.width >= ROOM;
        let side = open().filter(|_| beside);
        let over = open().filter(|_| !beside);
        let over = over.map(|p| container(opaque(p)).align_right(Fill).height(Fill));
        // Always the same frame around the page, so that its list stays where it was scrolled to.
        stack![row![container(page()).width(Fill), side], over].into()
    })
    .into()
}

pub fn label<'a>(name: &'a str, hint: &'a str) -> El<'a> {
    let hint = (!hint.is_empty()).then(|| t(hint, 12, TEXT3));
    column![t(name, BOLD_LABEL, TEXT).font(BOLD), hint]
        .spacing(1)
        .width(Fill)
        .into()
}

pub fn setting<'a>(name: &'a str, hint: &'a str, value: impl Into<El<'a>>) -> El<'a> {
    row![label(name, hint), value.into()]
        .spacing(12)
        .align_y(Center)
        .into()
}

pub fn choice<'a, T: Clone + PartialEq + std::fmt::Display + 'static>(
    all: impl Into<Vec<T>>,
    chosen: Option<T>,
    width: f32,
    on: impl Fn(T) -> Message + 'a,
) -> El<'a> {
    pick_list(all.into(), chosen, on)
        .placeholder("Differs")
        .padding([7, 10])
        .text_size(13)
        .width(width)
        .into()
}

/// A value with a button for less and one for more. None switches a button off.
fn stepper<'a>(value: String, less: Option<Event>, more: Option<Event>) -> El<'a> {
    let press = |icon: svg::Svg<'a>, tip, on: Option<Event>| match on {
        Some(on) => icon_btn(icon, tip, on),
        None => container(icon.opacity(0.35_f32)).padding(8).into(),
    };
    row![
        press(icon!("minus", 16, TEXT), "Less", less),
        container(b(value, 14)).center_x(52),
        press(icon!("add", 16, TEXT), "More", more),
    ]
    .align_y(Center)
    .into()
}

pub fn rule<'a>() -> El<'a> {
    container(space().height(1))
        .width(Fill)
        .style(theme::plain(LINE.scale_alpha(0.6), 0.0))
        .into()
}

pub fn panel<'a>(s: &'a Session, slug: &'a str, usual: Effects) -> El<'a> {
    let own = s.own(slug);
    let set = move |new: Own| Event::Own(slug.to_owned(), new);
    let ui = move |new: Own| Message::Ui(set(new));
    let here = move |new: Here| ui(Own { here: new, ..own });
    let now = own.here;

    let head = row![
        b("Podcast settings", 17),
        space().width(Fill),
        icon_btn(icon!("close", 16, TEXT), "Close", Event::Panel(false)),
    ]
    .align_y(Center);
    let folder = s.folder_of(slug);
    let goals = goals(s);
    let chosen = goals.iter().find(|g| match g {
        Goal::Folder(id, _) => folder.is_some_and(|f| f.id == *id),
        Goal::None => folder.is_none(),
        Goal::New => false,
    });
    let chosen = chosen.cloned();
    let to = choice(goals, chosen, 168.0, move |goal| {
        let slugs = vec![slug.to_owned()];
        Message::Ui(Event::Folder(match goal {
            Goal::New => FolderEvent::New(slugs),
            Goal::None => FolderEvent::Put(slugs, None),
            Goal::Folder(id, _) => FolderEvent::Put(slugs, Some(id)),
        }))
    });
    let to = row![folder.map(|f| folder_icon(f, 18.0)), to]
        .spacing(8)
        .align_y(Center);

    let notify = toggler(now.notify).on_toggle(move |notify| here(Here { notify, ..now }));
    let queue = toggler(now.queue).on_toggle(move |queue| here(Here { queue, ..now }));
    let keep = KEEP.into_iter().find(|k| k.0 == now.download);
    let keep = choice(KEEP, keep, 112.0, move |k| {
        here(Here {
            download: k.0,
            ..now
        })
    });
    let apart = toggler(own.effects.is_some()).on_toggle(move |on| {
        ui(Own {
            effects: on.then_some(usual),
            ..own
        })
    });
    let sound = own.effects.map(|e| {
        let to = move |e: Effects| Own {
            effects: Some(e),
            ..own
        };
        let speed = move |by: f32| {
            // In steps of a twentieth, as in the player.
            let speed = ((e.speed + by) * 20.0).round() / 20.0;
            let speed = speed.clamp(0.5, 3.0);
            ((speed - e.speed).abs() > 0.01).then(|| set(to(Effects { speed, ..e })))
        };
        let trim = toggler(e.trim).on_toggle(move |trim| ui(to(Effects { trim, ..e })));
        let boost = toggler(e.boost).on_toggle(move |boost| ui(to(Effects { boost, ..e })));
        column![
            setting(
                "Speed",
                "",
                stepper(format::speed(e.speed), speed(-0.1), speed(0.1))
            ),
            setting("Trim silence", "", trim),
            setting("Volume boost", "", boost),
        ]
        .spacing(14)
    });
    let skip = |now: u32, to: fn(Own, u32) -> Own| {
        let less = (now > 0).then(|| set(to(own, now.saturating_sub(5))));
        let more = (now < MOST).then(|| set(to(own, (now + 5).min(MOST))));
        stepper(format!("{now} s"), less, more)
    };
    let first = skip(own.first, |own, first| Own { first, ..own });
    let last = skip(own.last, |own, last| Own { last, ..own });
    let skipped = s
        .skipped
        .get(slug)
        .filter(|all| !all.is_empty())
        .map(|all| {
            let rows = all.iter().map(|name| {
                let forget = ChapterEvent::Forget(slug.to_owned(), name.clone());
                row![
                    t(name, 14, TEXT2).width(Fill),
                    icon_btn(
                        icon!("close", 16, TEXT2),
                        "Play these chapters again",
                        Event::Chapter(forget)
                    )
                ]
                .align_y(Center)
                .into()
            });
            column![
                label("Chapters always skipped", "By their name"),
                column(rows)
            ]
            .spacing(4)
        });
    let archive = ARCHIVE.into_iter().find(|a| a.0 == own.archive);
    let archive = choice(ARCHIVE, archive, 150.0, move |a| {
        ui(Own {
            archive: a.0,
            ..own
        })
    });
    let rows = column![
        setting("Folder", "", to),
        rule(),
        setting(
            "Notifications",
            if s.served() {
                "When an episode is ready without ads"
            } else {
                "When there is a new episode"
            },
            notify
        ),
        setting("Add to Up next", "At the end", queue),
        setting(
            "Download automatically",
            "Keeps the newest on this PC",
            keep
        ),
        rule(),
        setting("Own speed and effects", "", apart),
        sound,
        setting("Skip at the start", "For an intro", first),
        setting("Skip at the end", "For an outro", last),
        skipped,
        rule(),
        setting("Archive played episodes", "", archive),
    ]
    .spacing(14);
    framed(head, rows)
}

/// The head stays while the rows scroll.
pub fn framed<'a>(head: impl Into<El<'a>>, rows: impl Into<El<'a>>) -> El<'a> {
    let body = container(rows).padding(iced::padding::horizontal(20).bottom(20));
    let all = column![
        container(head).padding(iced::padding::all(20).right(12).bottom(12)),
        scrollable(body).height(Fill)
    ];
    let edge = container(space().width(1))
        .height(Fill)
        .style(theme::plain(LINE, 0.0));
    let all = container(all)
        .width(WIDTH)
        .height(Fill)
        .style(theme::panel(SURFACE, 0.0));
    row![edge, all].into()
}
