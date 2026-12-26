//! The licences of SubCast and of the libraries in it. `tools/licences.py` collects them.

use std::sync::LazyLock;

use iced::{
    Alignment::Center,
    Length::Fill,
    widget::{button, column, row, svg},
};
use serde::Deserialize;

use crate::{
    app::{Event, Message, Page},
    theme::{self, *},
    view::{El, b, icon, icon_btn, page, t},
};

#[derive(Deserialize)]
pub struct Book {
    pub libraries: Vec<Library>,
    /// Many libraries share the same text.
    pub texts: Vec<String>,
}

#[derive(Deserialize)]
pub struct Library {
    pub name: String,
    pub version: String,
    pub licence: String,
    pub url: String,
    pub texts: Vec<usize>,
}

pub static BOOK: LazyLock<Book> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/licences/windows.json"))
        .expect("a test reads the file")
});

fn head<'a>(title: &'a str, about: &'a str, to: Page) -> El<'a> {
    let back = icon_btn(icon!("back", 20, TEXT2), "Back", Event::Open(to));
    row![back, column![b(title, 28), t(about, 14, TEXT2)].spacing(2)]
        .spacing(10)
        .align_y(Center)
        .into()
}

pub fn list<'a>() -> El<'a> {
    let rows = BOOK.libraries.iter().enumerate().map(|(i, library)| {
        let line = row![
            t(library.name.as_str(), 14, TEXT).width(Fill),
            t(library.version.as_str(), 13, TEXT3).width(150),
            t(library.licence.as_str(), 13, TEXT2).width(330),
        ];
        button(line.spacing(12).align_y(Center))
            .width(Fill)
            .padding([7, 12])
            .style(theme::btn(Kind::Quiet(false)))
            .on_press(Message::Ui(Event::Open(Page::Licence(i))))
            .into()
    });
    let about = "SubCast is made with these libraries. Click one to read its licence.";
    page(
        head("Licences", about, Page::Settings),
        column(rows).max_width(1000),
    )
}

pub fn one<'a>(i: usize) -> El<'a> {
    let Some(library) = BOOK.libraries.get(i) else {
        return list();
    };
    let texts = library.texts.iter().filter_map(|i| BOOK.texts.get(*i));
    let texts = texts.map(|text| t(text.as_str(), 13, TEXT2).into());
    page(
        head(&library.name, &library.licence, Page::Licences),
        column![
            t(library.url.as_str(), 13, TEXT3),
            column(texts).spacing(36)
        ]
        .spacing(18)
        .max_width(1000),
    )
}
