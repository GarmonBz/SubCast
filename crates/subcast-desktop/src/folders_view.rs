//! How folders look: as tiles and lines among the podcasts, as a page, and in the editor.

use iced::{
    Alignment::Center,
    Color,
    Length::Fill,
    widget::{button, checkbox, column, container, pick_list, row, space, svg, text_input},
};
use minuspod_core::Feed;

use crate::{
    app::{Event, Message, Page, Session},
    folders::{Folder, FolderEvent},
    format,
    theme::{self, *},
    view::{El, b, btn, cover, icon, icon_btn, line, page, t},
};

/// In the order of the phone, which only knows the number.
const COLORS: [(&str, Color); 8] = [
    ("Blue", ACCENT),
    ("Teal", place::DISCOVER),
    ("Green", OK),
    ("Orange", place::IN_PROGRESS),
    ("Red", DANGER),
    ("Pink", place::PLAYLISTS),
    ("Purple", place::NEW),
    ("Grey", TEXT3),
];

fn color(f: &Folder) -> Color {
    COLORS[f.color % COLORS.len()].1
}

pub fn folder_icon<'a>(f: &Folder, size: f32) -> svg::Svg<'a> {
    icon!("folder", size, color(f))
}

/// Where podcasts can be put.
#[derive(Debug, Clone, PartialEq)]
pub enum Goal {
    None,
    /// With its id and name.
    Folder(String, String),
    New,
}

impl std::fmt::Display for Goal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::None => "No folder",
            Self::Folder(_, name) => name,
            Self::New => "New folder...",
        })
    }
}

pub fn goals(s: &Session) -> Vec<Goal> {
    let folders = s.folders.iter();
    let folders = folders.map(|f| Goal::Folder(f.id.clone(), f.name.clone()));
    [Goal::None]
        .into_iter()
        .chain(folders)
        .chain([Goal::New])
        .collect()
}

fn ui(event: FolderEvent) -> Message {
    Message::Ui(Event::Folder(event))
}

/// Puts the ticked podcasts into a folder.
pub fn put_picked<'a>(s: &Session) -> El<'a> {
    let slugs: Vec<_> = s.picked.iter().cloned().collect();
    pick_list(goals(s), None::<Goal>, move |goal| {
        let slugs = slugs.clone();
        ui(match goal {
            Goal::New => FolderEvent::New(slugs),
            Goal::None => FolderEvent::Put(slugs, None),
            Goal::Folder(id, _) => FolderEvent::Put(slugs, Some(id)),
        })
    })
    .placeholder("Put in folder")
    .padding([7, 10])
    .text_size(14)
    .width(150)
    .into()
}

pub fn new_folder_btn<'a>() -> El<'a> {
    let label = row![
        icon!("folder-new", 18, place::IN_PROGRESS),
        iced::widget::text("New folder").size(14).font(BOLD)
    ];
    button(label.spacing(8).align_y(Center))
        .padding([7, 14])
        .style(theme::btn(Kind::Secondary))
        .on_press(ui(FolderEvent::New(Vec::new())))
        .into()
}

fn about(s: &Session, inside: &[&Feed]) -> String {
    let podcasts = format::count(inside.len(), "podcast");
    let new = inside.iter().filter_map(|f| s.unplayed.get(&f.slug));
    match new.sum::<u32>() {
        0 => podcasts,
        n => format!("{podcasts} · {n} new"),
    }
}

fn open(f: &Folder) -> Message {
    Message::Ui(Event::Open(Page::Folder(f.id.clone())))
}

pub fn tile<'a>(s: &'a Session, f: &'a Folder, inside: &[&'a Feed], size: f32) -> El<'a> {
    let (edge, pad, gap) = (4.0, 9.0, 6.0);
    let small = ((size - edge - pad * 2.0 - gap) / 2.0).floor();
    let place = |i: usize| -> El<'a> {
        match inside.get(i) {
            Some(feed) => cover(s, &feed.slug, feed.name(), small),
            None => container(space().width(small).height(small))
                .style(theme::panel(RAISED, 5.0))
                .into(),
        }
    };
    let pair = |i| row![place(i), place(i + 1)].spacing(gap);
    let covers = container(column![pair(0), pair(2)].spacing(gap))
        .center_x(Fill)
        .center_y(Fill)
        .style(theme::panel(SURFACE, 8.0));
    // Its colour shows along the upper edge.
    let picture = container(covers)
        .width(size)
        .height(size)
        .padding(iced::padding::top(edge))
        .style(theme::plain(color(f), 8.0));
    let name = row![folder_icon(f, 17.0), line(&f.name, 14, TEXT, BOLD)];
    let cell = column![
        picture,
        name.spacing(6).align_y(Center),
        line(about(s, inside), 13, TEXT3, FONT)
    ];
    button(cell.spacing(4).width(size))
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(open(f))
        .into()
}

pub fn list_line<'a>(s: &'a Session, f: &'a Folder, inside: &[&'a Feed], details: bool) -> El<'a> {
    let size = if details { 34.0 } else { 48.0 };
    let picture = container(folder_icon(f, size * 0.55))
        .center_x(size)
        .center_y(size)
        .style(theme::panel(RAISED, 6.0));
    let cells = row![
        // Folders have no tick.
        space().width(16),
        picture,
        line(&f.name, 14, TEXT, BOLD),
        t(about(s, inside), 13, TEXT2),
        space().width(38),
    ];
    button(cells.spacing(14).align_y(Center))
        .padding([if details { 4 } else { 7 }, 12])
        .style(theme::btn(Kind::Quiet(false)))
        .on_press(open(f))
        .into()
}

/// The top of a folder's page.
pub fn head<'a>(f: &'a Folder) -> El<'a> {
    let back = Event::Open(Page::Podcasts);
    row![
        icon_btn(icon!("back", 20, TEXT2), "Back to podcasts", back),
        folder_icon(f, 26.0),
        line(&f.name, 28, TEXT, BOLD),
        btn(
            "Edit folder",
            Kind::Secondary,
            Some(ui(FolderEvent::Edit(f.id.clone())))
        ),
        icon_btn(
            icon!("trash", 20, TEXT2),
            "Delete folder",
            Event::Folder(FolderEvent::Delete(f.id.clone()))
        ),
    ]
    .spacing(12)
    .align_y(Center)
    .into()
}

pub fn editor<'a>(s: &'a Session, f: &'a Folder) -> El<'a> {
    let old = s.folder(&f.id).is_some();
    let title = if old { "Edit folder" } else { "New folder" };
    let name = text_input("Name", &f.name)
        .on_input(|name| ui(FolderEvent::Name(name)))
        .on_submit(ui(FolderEvent::Save))
        .padding(12)
        .size(16);
    let colors = COLORS.iter().enumerate().map(|(i, (name, color))| {
        let dot = container(space().width(14).height(14)).style(theme::plain(*color, 7.0));
        button(row![dot, t(*name, 13, TEXT)].spacing(8).align_y(Center))
            .padding([6, 12])
            .style(theme::swatch(*color, i == f.color % COLORS.len()))
            .on_press(ui(FolderEvent::Color(i)))
            .into()
    });
    let colors = row(colors).spacing(8).wrap().vertical_spacing(8);
    let mut feeds = s.staying();
    feeds.sort_by_cached_key(|f| f.name().to_lowercase());
    let feeds = feeds.into_iter().map(|feed| {
        let on = f.slugs.contains(&feed.slug);
        let other = s.folder_of(&feed.slug).filter(|o| o.id != f.id);
        let hint = other.map(|o| {
            let verb = if on { "Moves here from" } else { "In" };
            t(format!("{verb} {}", o.name), 13, TEXT3)
        });
        let slug = feed.slug.clone();
        let flip = ui(FolderEvent::Tick(slug.clone(), !on));
        let tick = checkbox(on).on_toggle(move |on| ui(FolderEvent::Tick(slug.clone(), on)));
        let cells = row![
            tick,
            cover(s, &feed.slug, feed.name(), 40.0),
            line(feed.name(), 14, TEXT, BOLD),
            hint
        ];
        button(cells.spacing(14).align_y(Center))
            .padding([5, 8])
            .style(theme::btn(Kind::Quiet(false)))
            .on_press(flip)
            .into()
    });
    let buttons = row![
        btn("Save", Kind::Primary, Some(ui(FolderEvent::Save))),
        btn("Cancel", Kind::Secondary, Some(ui(FolderEvent::Cancel))),
    ];
    // The buttons are in the head, so that a long list does not hide them.
    let head = row![b(title, 28), space().width(Fill), buttons.spacing(10)].align_y(Center);
    let body = column![
        name,
        column![b("Color", 15), colors].spacing(10),
        column![b("Podcasts", 15), column(feeds).spacing(2)].spacing(10)
    ];
    page(head, body.spacing(22).max_width(820))
}
