#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app;
mod artwork;
mod audio;
mod boost;
mod bulk;
mod check;
mod choosing;
mod config;
mod discover;
mod extras;
mod folders;
mod folders_view;
mod format;
mod html;
mod licences;
mod lists;
mod marking;
mod news;
mod once;
mod pages;
mod panel;
mod playback;
mod player;
mod pointer;
mod preview;
mod review;
mod server;
mod server_view;
mod shape;
mod shows;
mod source;
mod status_view;
mod stretch;
mod sync;
mod theme;
mod timeline;
mod toast;
mod tray;
mod trim;
mod update;
mod videos;
mod view;
mod wave;
mod work_view;

use app::App;

const ICON: &[u8] = include_bytes!("../../../assets/windows/icon-256.png");

fn main() -> iced::Result {
    if std::env::args().any(|a| a == "--check") {
        check::run();
        return Ok(());
    }
    if once::is_open_already() {
        return Ok(());
    }
    update::tidy(&config::data_dir());
    std::thread::spawn(|| artwork::tidy(&config::data_dir().join(artwork::FOLDER)));
    let prefs = config::load_prefs(&config::data_dir());
    let end = iced::application(App::start, App::update, view::root)
        .title("SubCast")
        .theme(theme::theme)
        .subscription(App::subscription)
        .default_font(theme::FONT)
        .window(iced::window::Settings {
            size: prefs.window.into(),
            maximized: prefs.maximized,
            position: iced::window::Position::Centered,
            min_size: Some(iced::Size::new(960.0, 600.0)),
            icon: iced::window::icon::from_file_data(ICON, None).ok(),
            // The app saves the position first, then exits.
            exit_on_close_request: false,
            ..Default::default()
        })
        .run();
    update::finish();
    end
}
