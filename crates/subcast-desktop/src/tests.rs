//! Clicks through the real views. Nothing here talks to a server or to Credential Manager.

use iced_test::Simulator;
use minuspod_core::{EpisodeStatus, Job};
use serde_json::json;

use super::*;
use crate::bulk::Change;
use crate::discover::Look;
use crate::{audio::State, theme, view};
use crate::{update::UpdateEvent, work_view::WorkEvent};

fn key(id: &str) -> EpisodeKey {
    EpisodeKey {
        slug: "night-freight".into(),
        episode_id: id.into(),
    }
}

/// One episode on this PC (1), one only on the server (2), one not processed (3).
fn app() -> (App, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into());
    let client = Client::new("minuspod.test:8000", None).unwrap();
    let path = dir.path().join("1.mp3");
    std::fs::write(&path, "audio").unwrap();
    let (title, podcast) = ("The 3 a.m. switchyard".into(), "Night Freight".into());
    let saved = Download {
        key: key("1"),
        title,
        podcast,
        path,
        bytes: 44_900_000,
    };
    app.store
        .as_ref()
        .unwrap()
        .add(client.address(), &saved)
        .unwrap();
    let mut s = Session::new(client);
    s.feeds_known = true;
    s.page = Page::Podcast("night-freight".into());
    s.feeds =
        serde_json::from_value(json!([{ "slug": "night-freight", "title": "Night Freight" }]))
            .unwrap();
    app.session = Some(s);
    app.reload_downloads();
    let _ = app.event(episodes("night-freight"));
    (app, dir)
}

fn episodes(slug: &str) -> Event {
    let page = json!({ "total": 3, "episodes": [
        { "episodeId": "1", "title": "The 3 a.m. switchyard", "status": "completed", "timeSaved": 372 },
        { "episodeId": "2", "title": "A union hall in Galesburg", "status": "completed" },
        { "episodeId": "3", "title": "Bonus: scanner tape", "status": "discovered" },
    ]});
    Event::Episodes {
        query: EpisodeQuery {
            slug: slug.into(),
            ..Default::default()
        },
        offset: 0,
        result: Ok(serde_json::from_value(page).unwrap()),
    }
}

fn show(title: &str, feed_url: &str) -> Show {
    Show {
        title: title.into(),
        author: "Docket Nine".into(),
        feed_url: feed_url.into(),
        ..Default::default()
    }
}

fn up_next(app: &App) -> Vec<&str> {
    let s = app.session.as_ref().unwrap();
    s.up_next.iter().map(|k| k.episode_id.as_str()).collect()
}

fn ui(app: &App) -> Simulator<'_, Message> {
    Simulator::with_size(iced::Settings::default(), [1280.0, 820.0], view::root(app))
}

/// Clicks some text and runs whatever the app does about it.
fn click(app: &mut App, label: &str) {
    let mut ui = ui(app);
    ui.click(label)
        .unwrap_or_else(|e| panic!("cannot click {label:?}: {e}"));
    let messages: Vec<_> = ui.into_messages().collect();
    for m in messages {
        let _ = app.update(m);
    }
}

#[test]
fn each_delete_button_deletes_at_once_and_only_from_its_place() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Popup(Popup::Episode(key("1"))));
    assert!(ui(&app).find("Delete from server").is_ok());
    let sent = |app: &mut App, from| app.event(Event::Delete(vec![key("1")], from)).units();
    assert_eq!(sent(&mut app, From::ThisPc), 1);
    let s = app.session.as_ref().unwrap();
    assert!(s.deleting.contains(&key("1")));
    // A second press while it is on its way does nothing.
    assert_eq!(sent(&mut app, From::ThisPc), 0);
    let report = DeleteReport {
        device_deleted: 1,
        device_freed_bytes: 44_900_000,
        deleted: vec![key("1")],
        ..Default::default()
    };
    let _ = app.event(Event::Deleted(vec![key("1")], From::ThisPc, report));
    let text = "Deleted 1 episode from this PC, freeing 44.9 MB.";
    assert!(ui(&app).find(text).is_ok());
    assert!(app.session.as_ref().unwrap().deleting.is_empty());
    let row = |app: &App| {
        let mut ui = ui(app);
        let row = ui.find("Bonus: scanner tape").unwrap();
        row.visible_bounds().unwrap()
    };
    // No row moves under the mouse when the message comes or goes.
    let before = row(&app);
    let _ = app.update(Message::NoticeRead(text.into()));
    assert!(app.notice.is_none());
    assert_eq!(row(&app), before);
}

#[test]
fn deleting_from_this_pc_leaves_out_what_is_not_there() {
    let (mut app, _dir) = app();
    let task = app.event(Event::Delete(vec![key("2")], From::ThisPc));
    assert_eq!(task.units(), 0);
    assert!(ui(&app).find("None of these are on this PC.").is_ok());
}

#[test]
fn how_episodes_are_listed_is_the_same_in_every_podcast_and_after_a_restart() {
    let (mut app, _dir) = app();
    let open = |app: &mut App, slug: &str| {
        let _ = app.event(Event::Open(Page::Podcast(slug.into())));
        let s = app.session.as_ref().unwrap();
        (s.sort, s.hide_archived)
    };
    assert_eq!(open(&mut app, "one"), (Sort::Newest, false));
    let _ = app.event(Event::SortBy(Sort::Oldest));
    let _ = app.event(Event::More(More::HideArchived(true)));
    assert_eq!(open(&mut app, "two"), (Sort::Oldest, true));
    let kept = config::load_prefs(&app.dir);
    assert_eq!((kept.sort, kept.show_archived), (Sort::Oldest, false));
    let _ = app.event(Event::More(More::HideArchived(false)));
    assert_eq!(open(&mut app, "one"), (Sort::Oldest, false));
}

#[test]
fn deleted_and_archived_episodes_leave_new_releases() {
    let (mut app, _dir) = app();
    let list = |gone: bool| {
        let row = |id: &str, title: &str, gone: bool| {
            json!({ "feedSlug": "night-freight", "episodeId": id, "title": title,
                "status": if gone { "discovered" } else { "completed" }, "audioRemoved": gone })
        };
        let rows = json!([
            row("1", "On both", false),
            row("2", "Server only", gone),
            row("3", "Third", false)
        ]);
        Event::Released(Ok(serde_json::from_value(rows).unwrap()))
    };
    let _ = app.event(Event::Open(Page::NewReleases));
    let _ = app.event(list(false));
    assert!(ui(&app).find("Server only").is_ok());
    let report = DeleteReport {
        server_deleted: 1,
        deleted: vec![key("2")],
        ..Default::default()
    };
    let _ = app.event(Event::Deleted(vec![key("2")], From::Server, report));
    assert!(ui(&app).find("Server only").is_err() && ui(&app).find("Third").is_ok());
    // Deleted in MinusPod itself or on another device.
    app.session.as_mut().unwrap().archived.clear();
    let _ = app.event(list(true));
    assert!(ui(&app).find("Server only").is_err());
    let _ = app.event(Event::SetMark(key("3"), Mark::Archived, true));
    assert!(ui(&app).find("Third").is_err() && ui(&app).find("On both").is_ok());
}

#[test]
fn what_another_device_deletes_leaves_this_one_too() {
    let (mut app, _dir) = app();
    let row = |id: &str, title: &str| json!({ "feedSlug": "night-freight", "episodeId": id, "title": title, "status": "completed" });
    let rows = json!([
        row("1", "On both"),
        row("2", "Server only"),
        row("3", "Third")
    ]);
    let _ = app.event(Event::Open(Page::NewReleases));
    let _ = app.event(Event::Released(Ok(serde_json::from_value(rows).unwrap())));
    assert!(ui(&app).find("Server only").is_ok());
    let db = app.store.clone().unwrap();
    let server = app.session.as_ref().unwrap().client.address().to_owned();
    // The exchange with the sync service has put this into the lists.
    db.set_deleted(&server, &key("2"), true).unwrap();
    let _ = app.sync_event(crate::sync::SyncEvent::Finished(Ok(Some(vec![]))));
    assert!(ui(&app).find("Server only").is_err() && ui(&app).find("Third").is_ok());
    let gone = |app: &App, id: &str| {
        let s = app.session.as_ref().unwrap();
        let e = s.released.iter().find(|e| e.episode_id == id).unwrap();
        e.audio_removed && !e.is_ready()
    };
    assert!(gone(&app, "2") && !gone(&app, "3"));
    // One that is deleted here leaves at once, and comes back if the server refuses.
    let _ = app.event(Event::Delete(vec![key("3")], From::Server));
    assert!(ui(&app).find("Third").is_err());
    let refused = DeleteReport {
        server_skipped: 1,
        ..Default::default()
    };
    let _ = app.event(Event::Deleted(vec![key("3")], From::Server, refused));
    assert!(ui(&app).find("Third").is_ok());
}

#[test]
fn many_episodes_are_ticked_and_handled_together() {
    let (mut app, _dir) = app();
    click(&mut app, "Select all");
    assert!(ui(&app).find("3 selected").is_ok());
    // The third has no sound yet, so it is not queued.
    click(&mut app, "Play last");
    assert_eq!(up_next(&app), ["1", "2"]);
    assert!(app.session.as_ref().unwrap().selected.is_empty());
    let _ = app.event(Event::Select(key("1"), true));
    let _ = app.event(Event::Select(key("2"), true));
    click(&mut app, "Delete from server");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.deleting.len(), 2);
}

#[test]
fn the_main_screen_comes_first_and_leads_to_the_connection() {
    let (mut app, _dir) = app();
    app.session = None;
    assert!(ui(&app).find("Welcome to SubCast").is_ok());
    // Nothing is chosen, so nothing at the bottom left says where the podcasts come from.
    assert!(ui(&app).find("From the publishers").is_err());
    click(&mut app, "Connect my server");
    assert!(ui(&app).find("Server address").is_ok());
    click(&mut app, "Not now");
    assert!(ui(&app).find("Welcome to SubCast").is_ok());
}

/// An app without a server that follows two podcasts.
fn own_app() -> (App, tempfile::TempDir) {
    let (mut app, dir) = app();
    let item = |n: u32, title: &str| {
        format!(
            "<item><guid>{n}</guid><title>{title}</title>\
             <pubDate>Wed, {n} Dec 2026 05:00:00 GMT</pubDate><itunes:duration>46:51</itunes:duration>\
             <enclosure url=\"http://127.0.0.1:9/{n}.mp3\"/></item>"
        )
    };
    let feed = |title: &str, by: &str, items: &[String]| {
        format!(
            "<rss xmlns:itunes=\"http://www.itunes.com/dtds/podcast-1.0.dtd\"><channel>\
             <title>{title}</title><itunes:author>{by}</itunes:author>{}</channel></rss>",
            items.join("")
        )
    };
    let night = [
        item(23, "The 3 a.m. switchyard"),
        item(16, "What the dispatcher hears"),
        item(9, "Yard dogs"),
    ];
    let night = feed("Night Freight", "Ona Marsh", &night);
    let claims = feed("Small Claims", "Docket Nine", &[item(20, "The fence")]);
    app.session = None;
    let _ = app.update(Message::Source(Source::Publishers));
    let client = app.session.as_ref().unwrap().client.clone();
    let run = tokio::runtime::Runtime::new().unwrap();
    let feeds = run.block_on(async {
        let server = wiremock::MockServer::start().await;
        for (at, text) in [("/night", night), ("/claims", claims)] {
            let answer = wiremock::ResponseTemplate::new(200).set_body_string(text);
            let mock = wiremock::Mock::given(wiremock::matchers::path(at)).respond_with(answer);
            mock.mount(&server).await;
            let url = format!("{}{at}", server.uri());
            client.add_feed(&url, Mode::default()).await.unwrap();
        }
        client.feeds().await
    });
    let _ = app.event(Event::Feeds(feeds));
    (app, dir)
}

/// Opens the first podcast with what the client answers.
fn open_first(app: &mut App) -> EpisodeKey {
    let s = app.session.as_ref().unwrap();
    let (client, slug) = (s.client.clone(), s.feeds[0].slug.clone());
    let _ = app.event(Event::Open(Page::Podcast(slug.clone())));
    let query = app.session.as_ref().unwrap().episode_query().unwrap();
    let run = tokio::runtime::Runtime::new().unwrap();
    let result = run.block_on(client.episodes(&query, 0, 50));
    let key = result.as_ref().unwrap().episodes[0].key(&slug);
    let _ = app.event(Event::Episodes {
        query,
        offset: 0,
        result,
    });
    key
}

#[test]
fn the_first_start_can_do_without_a_server() {
    let (mut app, dir) = app();
    app.session = None;
    click(&mut app, "Start");
    let feeds = Ok(Vec::new());
    let _ = app.event(Event::Feeds(feeds));
    for text in [
        "No podcasts yet",
        "From the publishers",
        "Discover podcasts",
        "Enter an address",
    ] {
        assert!(ui(&app).find(text).is_ok(), "{text}");
    }
    for text in ["MinusPod server", "Processing", "Cut review"] {
        assert!(ui(&app).find(text).is_err(), "{text}");
    }
    assert_eq!(config::load_source(dir.path()), Some(Source::Publishers));
    // It is the same after the next start.
    drop(app);
    let mut again = App::new(dir.path().into());
    let _ = again.choose_source(config::load_source(dir.path()).unwrap());
    assert!(!again.session.unwrap().served());
}

#[test]
fn a_file_from_before_the_choice_means_the_server() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(config::load_source(dir.path()), None);
    let old = r#"{ "server": "http://minuspod.test:8000", "prefs": { "speed": 1.5 } }"#;
    std::fs::write(dir.path().join("settings.json"), old).unwrap();
    assert_eq!(config::load_source(dir.path()), Some(Source::Server));
    config::save_source(dir.path(), Some(Source::Publishers)).unwrap();
    // The server is kept for the way back.
    assert_eq!(config::load_source(dir.path()), Some(Source::Publishers));
    assert!(config::load_server(dir.path()).is_some());
    assert_eq!(config::load_prefs(dir.path()).speed, 1.5);
}

#[test]
fn nothing_without_a_server_talks_about_one() {
    let (mut app, _dir) = own_app();
    let key = open_first(&mut app);
    let podcast = Page::Podcast(key.slug.clone());
    let server = [
        "Process",
        "Ready on server",
        "Delete from server",
        "Server tools",
        "Remove from server",
        "Even out loudness",
        "Redo the cuts",
        "Server settings",
    ];
    let none = |app: &App| {
        let mut ui = ui(app);
        for text in server {
            assert!(ui.find(text).is_err(), "{text}");
        }
    };
    assert!(ui(&app).find("The 3 a.m. switchyard").is_ok());
    none(&app);
    let _ = app.event(Event::Popup(Popup::Episode(key.clone())));
    assert!(ui(&app).find("Download").is_ok());
    none(&app);
    let _ = app.event(Event::Popup(Popup::Podcast(key.slug.clone())));
    assert!(ui(&app).find("Unfollow").is_ok());
    none(&app);
    let _ = app.event(Event::ClosePopup);
    let _ = app.event(Event::Select(key.clone(), true));
    none(&app);
    for page in [podcast, Page::Podcasts, Page::Settings, Page::Episode(key)] {
        app.session.as_mut().unwrap().page = page;
        none(&app);
    }
}

#[test]
fn changing_over_loses_nothing() {
    let (mut app, _dir) = own_app();
    let key = open_first(&mut app);
    let _ = app.event(Event::SetMark(key.clone(), Mark::Starred, true));
    // No server is known yet, so the change waits for one.
    let _ = app.event(Event::Open(Page::Settings));
    assert!(ui(&app).find("Bring my podcasts along").is_err());
    let _ = app.update(Message::Source(Source::Server));
    assert!(ui(&app).find("Connect your MinusPod server").is_ok());
    assert!(!app.session.as_ref().unwrap().served());
    let client = Client::new("minuspod.test:8000", None).unwrap();
    let _ = app.open(client, None);
    assert!(app.session.as_ref().unwrap().starred.is_empty());
    let _ = app.update(Message::Source(Source::Publishers));
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.starred, [key]);
}

#[test]
fn a_known_server_offers_its_podcasts() {
    let (mut app, dir) = own_app();
    config::save_server(dir.path(), Some("http://minuspod.test:8000")).unwrap();
    let _ = app.event(Event::Open(Page::Settings));
    let _ = app.event(Event::Bring(BringEvent::Left(Some(14))));
    assert!(ui(&app).find("Bring 14 podcasts").is_ok());
    click(&mut app, "Bring 14 podcasts");
    assert!(ui(&app).find("Bringing them").is_ok());
    let done = minuspod_core::Brought {
        podcasts: 13,
        failed: 1,
        episodes: 2,
    };
    let _ = app.event(Event::Bring(BringEvent::Done(Ok(done))));
    let text = &app.notice.as_ref().unwrap().text;
    assert_eq!(
        text,
        "Brought 13 podcasts. Stars and progress came along for 2 episodes. 1 podcast could not be brought."
    );
}

#[test]
fn the_pages_without_a_server_can_be_drawn() {
    let shot = |app: &App, name: &str| {
        let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
        if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
            let path = PathBuf::from(dir).join(name);
            assert!(picture.matches_image(path).unwrap(), "{name} changed");
        }
    };
    let (mut app, dir) = own_app();
    let feeds = std::mem::take(&mut app.session.as_mut().unwrap().feeds);
    shot(&app, "own-empty");
    app.session.as_mut().unwrap().feeds = feeds;
    shot(&app, "own-podcasts");
    let key = open_first(&mut app);
    shot(&app, "own-podcast");
    let _ = app.event(Event::Popup(Popup::Episode(key)));
    shot(&app, "own-menu");
    config::save_server(dir.path(), Some("http://minuspod.test:8000")).unwrap();
    let _ = app.event(Event::Open(Page::Settings));
    let _ = app.event(Event::Bring(BringEvent::Left(Some(14))));
    shot(&app, "own-settings");
    let _ = app.event(Event::Open(Page::Sync));
    shot(&app, "own-sync");
    app.session = None;
    shot(&app, "own-welcome");
}

#[test]
fn a_silent_server_still_opens_the_main_screen_with_the_downloads() {
    let (mut app, _dir) = app();
    let client = Client::new("minuspod.test:8000", None).unwrap();
    let _ = app.open(client, None);
    assert!(ui(&app).find("Loading your podcasts").is_ok());
    let _ = app.event(Event::Feeds(Err(Error::Network("down".into()))));
    assert!(ui(&app).find("Your server is not answering").is_ok());
    let _ = app.event(Event::Open(Page::Downloads));
    assert!(ui(&app).find("The 3 a.m. switchyard").is_ok());
    // Once it is back, the podcasts are asked for again.
    let back = app.event(Event::Status(Ok(ProcessingStatus::default())));
    assert_eq!(back.units(), 1);
    let _ = app.event(Event::Feeds(Err(Error::Unauthorized(String::new()))));
    click(&mut app, "Sign in again");
    assert!(ui(&app).find("Your MinusPod server").is_ok());
}

#[test]
fn podcasts_can_be_shown_in_three_ways_and_removed_with_a_way_back() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Podcasts));
    for layout in [Layout::Tiles, Layout::List, Layout::Details] {
        let _ = app.event(Event::Layout(layout));
        assert!(ui(&app).find("Night Freight").is_ok(), "{layout:?}");
        assert_eq!(config::load_prefs(&app.dir).layout, layout);
    }
    let gone = |app: &App| ui(app).find("No podcasts yet").is_ok();
    app.session.as_mut().unwrap().feeds_known = true;
    click(&mut app, "Select all");
    click(&mut app, "Remove from server");
    assert!(gone(&app));
    click(&mut app, "Undo");
    assert!(!gone(&app));
    // The timer of the removal that was taken back must not end the next one early.
    let _ = app.event(Event::RemoveFeeds(vec!["night-freight".into()]));
    assert_eq!(app.event(Event::TimeIsUp(1)).units(), 0);
    assert!(app.session.as_ref().unwrap().leaving.is_some());
    assert_eq!(app.event(Event::TimeIsUp(2)).units(), 1);
    assert!(ui(&app).find("Undo").is_err() && gone(&app));
}

#[test]
fn a_right_click_opens_the_menu_inside_the_window() {
    use iced::{Event as Raw, mouse};
    let (mut app, _dir) = app();
    let mut ui_ = ui(&app);
    let row = ui_.find("A union hall in Galesburg").unwrap();
    ui_.point_at(row.visible_bounds().unwrap().center());
    let press = mouse::Event::ButtonPressed(mouse::Button::Right);
    ui_.simulate([Raw::Mouse(press)]);
    let messages: Vec<_> = ui_.into_messages().collect();
    for m in messages {
        let _ = app.update(m);
    }
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.popup.as_ref().unwrap().0, Popup::Episode(key("2")));
    assert!(app.pointer.x > 200.0 && app.pointer.y > 100.0);
    click(&mut app, "Star episode");
    let s = app.session.as_ref().unwrap();
    assert!(s.popup.is_none() && s.starred == [key("2")]);
    let _ = app.event(Event::Open(Page::Saved));
    assert!(ui(&app).find("A union hall in Galesburg").is_ok());
}

/// Episode 1 plays, with chapters and a transcript.
fn narrated_app() -> (App, tempfile::TempDir) {
    let (mut app, dir) = playing_app();
    let chapter = |start_time, title: &str| minuspod_core::Chapter {
        start_time,
        title: title.into(),
        ..Default::default()
    };
    let said = |start: f64, text: &str| minuspod_core::Segment {
        start,
        end: start + 5.0,
        text: text.into(),
    };
    let details = Details {
        chapters: vec![
            chapter(0.0, "Cold open"),
            chapter(90.0, "Into the yard"),
            chapter(600.0, "Couplers and air"),
        ],
        transcript: "x".into(),
        segments: vec![
            said(0.0, "Good evening."),
            said(95.0, "The yard is awake."),
            said(300.0, "A coupler closes."),
            said(700.0, "Air comes up."),
        ],
        ..Details::default()
    };
    let episode = app.session.as_ref().unwrap().episodes[0].clone();
    let _ = app.event(Event::EpisodeDetails(key("1"), Ok((episode, details))));
    (app, dir)
}

#[test]
fn chapters_are_named_in_the_bar_and_lead_there() {
    let (mut app, _dir) = narrated_app();
    click(&mut app, "2 of 3  Into the yard");
    assert_eq!(
        app.session.as_ref().unwrap().popup.as_ref().unwrap().0,
        Popup::Chapters
    );
    click(&mut app, "Couplers and air");
    assert_eq!(now(&app).position, 600.0);
    assert!(app.session.as_ref().unwrap().popup.is_none());
}

#[test]
fn the_narration_follows_the_voice_until_it_is_scrolled() {
    let (mut app, _dir) = narrated_app();
    let _ = app.event(Event::Open(Page::Narration));
    assert_eq!(now(&app).passage(), Some(1));
    assert!(ui(&app).find("A coupler closes.").is_ok());
    let _ = app.event(Event::Read(Some(1)));
    let state = report(&app, 110.0, true);
    let _ = app.heard(state);
    assert_eq!(app.session.as_ref().unwrap().reading, Some(2));
    click(&mut app, "Back to the voice");
    assert_eq!(app.session.as_ref().unwrap().reading, None);
    click(&mut app, "Air comes up.");
    assert_eq!(now(&app).position, 700.0);
}

#[test]
fn a_bookmark_keeps_the_words_and_the_place() {
    let (mut app, _dir) = narrated_app();
    let _ = app.event(Event::Bookmark);
    let s = app.session.as_ref().unwrap();
    let mark = s.bookmarks[0].clone();
    assert_eq!((mark.position, &*mark.title), (100.0, "The yard is awake."));
    let _ = app.control(Control::SeekTo(800.0));
    let _ = app.event(Event::Open(Page::Saved));
    click(&mut app, "The yard is awake.");
    assert_eq!(now(&app).position, 100.0);
    let _ = app.event(Event::RemoveBookmark(mark.id));
    app.load_lists();
    assert!(app.session.as_ref().unwrap().bookmarks.is_empty());
}

#[test]
fn speed_and_volume_are_remembered() {
    let (mut app, _dir) = playing_app();
    let _ = app.event(Event::Popup(Popup::Speed));
    click(&mut app, "1.4x");
    let _ = app.event(Event::Volume(0.5));
    let _ = app.event(Event::Mute);
    assert_eq!(app.prefs.volume, 0.0);
    let _ = app.event(Event::Mute);
    let kept = config::load_prefs(&app.dir);
    assert_eq!((kept.speed, kept.volume), (1.4, 0.5));
}

#[test]
fn a_finished_download_takes_over_from_the_stream_when_paused() {
    let (mut app, dir) = app();
    let half = Listened {
        position: 300.0,
        duration: 1000.0,
        finished: false,
    };
    app.save(&key("2"), half);
    let _ = app.play(key("2"));
    // The server was asked whether it is still the same audio.
    let _ = app.event(Event::Looked(key("2")));
    assert!(!now(&app).local);
    let _ = app.control(Control::Pause);
    let saved = Download {
        key: key("2"),
        title: "A union hall in Galesburg".into(),
        podcast: "Night Freight".into(),
        path: dir.path().join("1.mp3"),
        bytes: 0,
    };
    let _ = app.event(Event::Downloaded(saved, Ok(5)));
    // The same place, whichever way it is played.
    assert!(now(&app).local && now(&app).position == 300.0);
}

#[test]
fn rows_show_where_each_episode_is() {
    let (app, _dir) = app();
    for label in ["On this PC", "Ready on server", "Not processed", "6:12 cut"] {
        assert!(ui(&app).find(label).is_ok(), "{label}");
    }
}

#[test]
fn late_answers_are_ignored() {
    let (mut app, _dir) = app();
    // From a page that is no longer open.
    app.session.as_mut().unwrap().episodes.clear();
    let _ = app.event(episodes("another-show"));
    assert!(app.session.as_ref().unwrap().episodes.is_empty());
    // From a session that has ended.
    app.generation = 2;
    let _ = app.update(Message::In(1, episodes("night-freight")));
    assert!(app.session.as_ref().unwrap().episodes.is_empty());
}

#[test]
fn a_failed_poll_shows_the_server_as_not_answering() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Status(Err(Error::Network("down".into()))));
    assert!(ui(&app).find("Not answering").is_ok());
    let _ = app.event(Event::Status(Ok(ProcessingStatus::default())));
    assert!(ui(&app).find("Connected").is_ok());
}

#[test]
fn the_page_of_an_episode_shows_what_the_server_does_to_it() {
    let (mut app, _dir) = app();
    let job = |stage: &str, progress| Job {
        slug: "night-freight".into(),
        episode_id: "3".into(),
        title: "Bonus: scanner tape".into(),
        podcast_name: "Night Freight".into(),
        stage: stage.into(),
        progress,
        priority: Some(20),
        ..Default::default()
    };
    let shot = |app: &App, name: &str| {
        for light in [false, true] {
            theme::set_light(light);
            let end = if light { "-light" } else { "" };
            let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
            if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
                let same = picture.matches_image(PathBuf::from(dir).join(format!("{name}{end}")));
                assert!(same.unwrap(), "{name}{end} changed");
            }
        }
        theme::set_light(false);
    };
    let s = app.session.as_mut().unwrap();
    s.page = Page::Episode(key("3"));
    s.episodes = vec![s.episodes[2].clone()];
    s.episodes[0].feed_slug = Some("night-freight".into());
    assert!(s.followed_work().is_none());
    assert!(ui(&app).find("Removing ads").is_err());

    // It waits.
    let s = app.session.as_mut().unwrap();
    let other = Job {
        episode_id: "7".into(),
        ..job("", 0.0)
    };
    let waits = Job {
        queued_at: Some(1_798_000_000.0),
        ..job("", 0.0)
    };
    s.status.queued_episodes = vec![other, waits];
    s.status.queue_length = 2;
    s.episodes[0].job_state = minuspod_core::JobState::Queued;
    assert!(ui(&app).find("Second in the server's queue").is_ok());
    assert!(ui(&app).find("Do it next").is_ok() && ui(&app).find("Take out").is_ok());
    shot(&app, "work-waits");
    // Nothing is before it any more.
    let s = app.session.as_mut().unwrap();
    s.status.queued_episodes.reverse();
    assert!(ui(&app).find("Next in the server's queue").is_ok());
    assert!(ui(&app).find("Do it next").is_err());

    // Its turn has come.
    let s = app.session.as_mut().unwrap();
    s.status = ProcessingStatus {
        jobs: vec![Job {
            started_at: Some(1_798_000_000.0),
            elapsed: Some(508.0),
            ..job("pass1:detecting:6/17", 58.0)
        }],
        ..Default::default()
    };
    for text in [
        "Removing ads",
        "Find ads",
        "6 of 17",
        "Detecting ads 58%",
        "8 min 28 s so far",
        "Check again",
    ] {
        assert!(ui(&app).find(text).is_ok(), "{text}");
    }
    shot(&app, "work-steps");

    // Done.
    let s = app.session.as_mut().unwrap();
    s.status = Default::default();
    s.episodes[0].job_state = Default::default();
    assert!(ui(&app).find("Removing ads").is_err());
}

#[test]
fn the_processing_page_starts_with_what_went_wrong() {
    let (mut app, _dir) = app();
    let shot = |app: &App, name: &str| {
        for light in [false, true] {
            theme::set_light(light);
            let end = if light { "-light" } else { "" };
            let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
            if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
                let same = picture.matches_image(PathBuf::from(dir).join(format!("{name}{end}")));
                assert!(same.unwrap(), "{name}{end} changed");
            }
        }
        theme::set_light(false);
    };
    let known = app.session.as_ref().unwrap().episodes[2].clone();
    let _ = app.event(Event::Open(Page::Processing));
    for text in ["failed episode", "Try again", "update"] {
        assert!(ui(&app).find(text).is_err());
    }
    let mut failed = Vec::new();
    for (i, (name, why)) in [
        ("Yard dogs", "Transcriber ran out of memory"),
        ("Clay after rain", "Rate limited"),
        ("Harbour lights", ""),
        ("Switch list", "Audio not found (404)"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut episode = known.clone();
        episode.feed_slug = Some("night-freight".into());
        episode.episode_id = format!("f{i}");
        episode.title = name.into();
        episode.error = Some(why.into());
        episode.job_state = Default::default();
        episode.status = if i == 1 {
            EpisodeStatus::Failed
        } else {
            EpisodeStatus::PermanentlyFailed
        };
        failed.push(minuspod_core::FailedEpisode {
            episode,
            podcast: "Night Freight".into(),
            when: Some("2026-12-28 06:12".into()),
            again: i == 1,
            utc: None,
        });
    }
    let trouble = minuspod_core::Trouble {
        episodes: failed,
        feeds: vec![minuspod_core::StuckFeed {
            slug: "small-claims".into(),
            name: "Small Claims".into(),
            times: 12,
            why: "404 Not Found".into(),
            worked: Some("2026-12-19 03:00".into()),
            next: Some("2026-12-28 14:30".into()),
        }],
    };
    let _ = app.event(Event::Trouble(Ok(trouble)));
    for text in [
        "4 failed episodes",
        "Try all again",
        "The server has given up",
        "The server tries again by itself",
        "The server gives no reason",
        "Show 1 more",
        "1 podcast doesn't update",
        "Failed 12\u{d7} in a row: 404 Not Found",
        "Check now",
        "The server is idle",
    ] {
        assert!(ui(&app).find(text).is_ok(), "{text}");
    }
    assert!(ui(&app).find("Switch list").is_err());
    shot(&app, "trouble-idle");
    let _ = app.event(Event::AllTrouble(true));
    assert!(ui(&app).find("Switch list").is_ok() && ui(&app).find("Show fewer").is_ok());

    // One runs again, and another is asked for.
    app.session.as_mut().unwrap().status.jobs = vec![Job {
        slug: "night-freight".into(),
        episode_id: "f0".into(),
        title: "Yard dogs".into(),
        podcast_name: "Night Freight".into(),
        stage: "pass1:detecting:6/17".into(),
        progress: 58.0,
        ..Default::default()
    }];
    let _ = app.event(Event::Process(EpisodeKey {
        slug: "night-freight".into(),
        episode_id: "f1".into(),
    }));
    assert!(ui(&app).find("2 failed episodes").is_ok());
    assert!(ui(&app).find("Running").is_ok());
    shot(&app, "trouble-running");

    let rest = ["f2", "f3"].map(|id| EpisodeKey {
        slug: "night-freight".into(),
        episode_id: id.into(),
    });
    let _ = app.event(Event::TryAgain(rest.into()));
    app.session.as_mut().unwrap().trouble.feeds.clear();
    for text in ["failed episode", "Running", "Check now"] {
        assert!(ui(&app).find(text).is_err(), "{text}");
    }
}

#[test]
fn background_jobs_are_folded_and_failed_ones_stand_on_top() {
    let (mut app, _dir) = app();
    let shot = |app: &App, name: &str| {
        for light in [false, true] {
            theme::set_light(light);
            let end = if light { "-light" } else { "" };
            let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
            if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
                let same = picture.matches_image(PathBuf::from(dir).join(format!("{name}{end}")));
                assert!(same.unwrap(), "{name}{end} changed");
            }
        }
        theme::set_light(false);
    };
    let _ = app.event(Event::Open(Page::Processing));
    // An older server does not tell.
    let _ = app.event(Event::Chores(Err(Error::Network("404".into()))));
    assert!(ui(&app).find("Background jobs").is_err());

    let chore = |id: &str, name: &str, can_start, day: Option<u8>, failed| minuspod_core::Chore {
        id: id.into(),
        name: name.into(),
        about: "What it is for".into(),
        can_start,
        when: day.map(|d| format!("2026-12-{d} 14:20")),
        utc: day.map(|d| format!("2026-12-{d}T14:20:00Z")),
        failed,
        detail: failed.then(|| "Timed out while connecting".into()),
        ..Default::default()
    };
    let mut all = vec![
        chore("send", "Send shared ad patterns", true, Some(27), true),
        chore("free", "Free stuck episodes", true, Some(28), false),
        chore("tidy", "Tidy the queue", false, Some(28), false),
        chore("watch", "Watch SponsorBlock", false, None, false),
    ];
    let _ = app.event(Event::Chores(Ok(all.clone())));
    for text in [
        "1 background job failed",
        "Timed out while connecting",
        "Run now",
        "Background jobs",
        "1 of 4 failed  \u{b7}  last one 2026-12-28 14:20",
    ] {
        assert!(ui(&app).find(text).is_ok(), "{text}");
    }
    assert!(ui(&app).find("Tidy the queue").is_err());
    let _ = app.event(Event::AllChores(true));
    assert!(ui(&app).find("Tidy the queue").is_ok());
    assert!(ui(&app).find("Has not run yet").is_ok());
    shot(&app, "chores-open");

    // It counts as started until the server tells of a newer run.
    let _ = app.event(Event::StartChore("send".into()));
    let _ = app.event(Event::Chores(Ok(all.clone())));
    assert!(ui(&app).find("Started").is_ok());
    all[0] = chore("send", "Send shared ad patterns", true, Some(29), false);
    let _ = app.event(Event::Chores(Ok(all)));
    for text in ["Started", "1 background job failed"] {
        assert!(ui(&app).find(text).is_err(), "{text}");
    }
    let fine = "None of 4 failed  \u{b7}  last one 2026-12-29 14:20";
    assert!(ui(&app).find(fine).is_ok());
    let _ = app.event(Event::AllChores(false));
    shot(&app, "chores-folded");
}

/// Set SUBCAST_SHOTS to a folder to keep the pictures.
#[test]
fn every_page_renders() {
    let (mut app, _dir) = app();
    let job = |id: &str, title: &str| Job {
        slug: "night-freight".into(),
        episode_id: id.into(),
        title: title.into(),
        podcast_name: "Night Freight".into(),
        stage: "pass1:transcribing".into(),
        progress: 62.0,
        priority: Some(20),
        started_at: Some(1_798_000_000.0),
        elapsed: Some(508.0),
        held: Some("Outside the processing schedule".into()),
        ..Default::default()
    };
    let s = app.session.as_mut().unwrap();
    s.episodes[1].status = EpisodeStatus::Failed;
    s.status.jobs = vec![job("8", "What the dispatcher hears")];
    s.status.queued_episodes = vec![job("9", "Yard dogs")];
    s.results = Some(
        serde_json::from_value(
            json!([{ "title": "Small Claims", "author": "Docket Nine", "feedUrl": "x" }]),
        )
        .unwrap(),
    );
    s.shown = 50;
    for e in &mut s.episodes {
        e.feed_slug = Some("night-freight".into());
        e.published = Some("2026-12-24T03:00:00Z".into());
        e.original_duration = Some(2811.0);
    }
    s.charts
        .insert(None, vec![show("Small Claims", "https://claims.test/rss")]);
    let _ = app.event(Event::Queue(key("1"), Place::Last));
    let _ = app.event(Event::Queue(key("2"), Place::Last));
    app.session.as_mut().unwrap().unfinished = vec![key("1")];
    let shot = |app: &App, name: &str| {
        let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
        if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
            assert!(
                picture
                    .matches_image(PathBuf::from(dir).join(name))
                    .unwrap(),
                "{name} changed"
            );
        }
    };
    let _ = app.event(Event::SetMark(key("1"), Mark::Starred, true));
    let pages = [
        ("podcasts", Page::Podcasts),
        ("podcast", Page::Podcast("night-freight".into())),
        ("downloads", Page::Downloads),
        ("processing", Page::Processing),
        ("discover", Page::Discover),
        ("new", Page::NewReleases),
        ("up-next", Page::UpNext),
        ("in-progress", Page::InProgress),
        ("saved", Page::Saved),
        ("connection", Page::Connection),
    ];
    for (name, page) in pages {
        app.session.as_mut().unwrap().page = page;
        shot(&app, name);
    }
    let half = Listened {
        position: 1115.0,
        duration: 2811.0,
        finished: false,
    };
    app.store
        .as_ref()
        .unwrap()
        .save_listened("http://minuspod.test:8000", &key("1"), half)
        .unwrap();
    let _ = app.restore_last_played();
    shot(&app, "player");
    let small = Simulator::with_size(iced::Settings::default(), [960.0, 600.0], view::root(&app))
        .snapshot(&theme::theme(&app))
        .unwrap();
    if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
        assert!(
            small
                .matches_image(PathBuf::from(dir).join("small"))
                .unwrap()
        );
    }
    let menus = [
        Popup::Episode(key("1")),
        Popup::Podcast("night-freight".into()),
        Popup::Player,
        Popup::Speed,
        Popup::Chapters,
        Popup::Queue,
        Popup::Sleep,
        Popup::Redo(key("1")),
    ];
    for (i, menu) in menus.into_iter().enumerate() {
        app.pointer = Point::new(900.0, 700.0);
        let _ = app.event(Event::Popup(menu));
        shot(&app, &format!("popup-{i}"));
    }
    let _ = app.event(Event::ClosePopup);
    use crate::review::ReviewEvent as R;
    let _ = app.event(Event::Review(R::Miss(key("1"), 90.0)));
    let _ = app.event(Event::Review(R::Located(key("1"), Ok(cut(1, false)))));
    shot(&app, "missed");
    let _ = app.event(Event::Open(Page::Settings));
    let _ = app.server(SE::Front(true));
    shot(&app, "settings-server");
    let _ = app.server(SE::Find("temperature".into()));
    shot(&app, "settings-found");
    app.session = None;
    shot(&app, "welcome");
    app.setup = true;
    shot(&app, "connect");
}

/// What the audio thread reports back after the latest order.
fn report(app: &App, position: f64, playing: bool) -> State {
    let order = app.audio.last_order();
    let duration = Some(1000.0);
    State {
        order,
        position,
        duration,
        playing,
        ..State::default()
    }
}

fn now(app: &App) -> &Now {
    app.session.as_ref().unwrap().now.as_ref().unwrap()
}

fn saved(app: &App, id: &str) -> Option<Listened> {
    let store = app.store.as_ref().unwrap();
    store
        .listened("http://minuspod.test:8000")
        .unwrap()
        .get(&key(id))
        .copied()
}

/// Loads episode 1 paused, so that no test ever makes a sound.
fn playing_app() -> (App, tempfile::TempDir) {
    let (mut app, dir) = app();
    let unfinished = Listened {
        position: 100.0,
        duration: 1000.0,
        finished: false,
    };
    app.store
        .as_ref()
        .unwrap()
        .save_listened("http://minuspod.test:8000", &key("1"), unfinished)
        .unwrap();
    let _ = app.restore_last_played();
    let state = report(&app, 100.0, true);
    let _ = app.heard(state);
    (app, dir)
}

#[test]
fn the_last_episode_comes_back_paused_where_it_was() {
    let (app, _dir) = playing_app();
    assert_eq!(
        (now(&app).key.clone(), now(&app).position),
        (key("1"), 100.0)
    );
    assert!(ui(&app).find("1:40").is_ok() && ui(&app).find("-15:00").is_ok());
    assert!(ui(&app).find("15:00 left").is_ok());
}

#[test]
fn skipping_and_dragging_move_and_save_the_position() {
    let (mut app, _dir) = playing_app();
    click(&mut app, "30");
    assert_eq!(
        (now(&app).position, saved(&app, "1").unwrap().position),
        (130.0, 130.0)
    );
    click(&mut app, "10");
    assert_eq!(now(&app).position, 120.0);
    let _ = app.control(Control::Drag(400.0));
    assert_eq!((now(&app).shown(), now(&app).position), (400.0, 120.0));
    let _ = app.control(Control::Drop);
    assert_eq!(saved(&app, "1").unwrap().position, 400.0);
    let _ = app.control(Control::Skip(-9999.0));
    assert_eq!(now(&app).position, 0.0);
    let _ = app.control(Control::SeekTo(9999.0));
    assert_eq!(now(&app).position, 999.0);
}

#[test]
fn an_old_report_does_not_undo_a_seek() {
    let (mut app, _dir) = playing_app();
    let old = report(&app, 101.0, true);
    let _ = app.control(Control::SeekTo(500.0));
    let _ = app.heard(old);
    assert_eq!(now(&app).position, 500.0);
}

#[test]
fn the_position_is_saved_while_playing_and_reset_at_the_end() {
    let (mut app, _dir) = playing_app();
    for (heard, kept) in [(103.0, 100.0), (106.0, 106.0)] {
        let state = report(&app, heard, true);
        let _ = app.heard(state);
        assert_eq!(saved(&app, "1").unwrap().position, kept);
    }
    let state = State {
        ended: true,
        ..report(&app, 1000.0, false)
    };
    let _ = app.heard(state);
    let done = Listened {
        position: 0.0,
        duration: 1000.0,
        finished: true,
    };
    assert_eq!(saved(&app, "1"), Some(done));
    let _ = app.update(Message::Close);
    assert_eq!(saved(&app, "1"), Some(done));
    assert!(ui(&app).find("Played").is_ok());
}

#[test]
fn deleting_the_copy_that_plays_stops_it_first() {
    let (mut app, _dir) = playing_app();
    // It plays from this PC, so the server's copy does not matter.
    let _ = app.event(Event::Delete(vec![key("1")], From::Server));
    assert!(app.session.as_ref().unwrap().now.is_some());
    app.session.as_mut().unwrap().deleting.clear();
    let _ = app.event(Event::Delete(vec![key("1")], From::ThisPc));
    assert!(app.session.as_ref().unwrap().now.is_none());
    assert_eq!(saved(&app, "1").unwrap().position, 100.0);
}

#[test]
fn play_streams_from_the_server_and_prefers_the_copy_on_this_pc() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Queue(key("2"), Place::Last));
    let _ = app.event(Event::Play(key("2")));
    let s = app.session.as_ref().unwrap();
    assert!(s.active.is_empty() && !now(&app).local && now(&app).playing);
    // It leaves Up next when it is heard, not when it is asked for.
    assert_eq!(up_next(&app), ["2"]);
    let waiting = State {
        waiting: true,
        ..report(&app, 0.0, true)
    };
    let _ = app.heard(waiting);
    assert!(up_next(&app) == ["2"] && ui(&app).find("Loading from the server").is_ok());
    let state = report(&app, 0.2, true);
    let _ = app.heard(state);
    assert!(up_next(&app).is_empty() && ui(&app).find("Streaming").is_ok());
    let _ = app.event(Event::Play(key("1")));
    assert!(now(&app).local);
}

#[test]
fn one_click_processes_a_single_new_or_failed_episode() {
    let (mut app, _dir) = app();
    // A real server lists never-processed episodes as pending, with no job.
    app.session.as_mut().unwrap().episodes[2].status = EpisodeStatus::Pending;
    assert!(ui(&app).find("Retry").is_err());
    click(&mut app, "Process");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.episodes[2].job_state, JobState::Queued);
    assert!(ui(&app).find("Queued").is_ok() && ui(&app).find("Process").is_err());
    app.session.as_mut().unwrap().episodes[1].status = EpisodeStatus::Failed;
    click(&mut app, "Retry");
    assert_eq!(
        app.session.as_ref().unwrap().episodes[1].job_state,
        JobState::Queued
    );
}

#[test]
fn each_cover_is_asked_for_once_and_again_after_a_failure() {
    let (mut app, _dir) = app();
    let cover = || Cover::Episode(key("2"));
    assert_eq!(app.fetch_covers(vec![cover(), cover()]).units(), 1);
    assert_eq!(app.fetch_covers(vec![cover()]).units(), 0);
    let _ = app.event(Event::Artwork(cover(), Err(Error::Network("down".into()))));
    assert_eq!(app.fetch_covers(vec![cover()]).units(), 1);
}

#[test]
fn a_cleared_up_next_can_be_brought_back() {
    let (mut app, _dir) = app();
    let add = |app: &mut App, id: &str| {
        let _ = app.event(Event::Queue(key(id), Place::Last));
    };
    for id in ["3", "1", "2"] {
        add(&mut app, id);
    }
    app.unqueue(&key("2"));
    let _ = app.event(Event::Open(Page::UpNext));
    click(&mut app, "Clear");
    assert!(up_next(&app).is_empty());
    // What was added since comes after it.
    add(&mut app, "2");
    add(&mut app, "1");
    click(&mut app, "Undo");
    assert_eq!(up_next(&app), ["3", "1", "2"]);
    assert!(ui(&app).find("Undo").is_err());
    app.load_lists();
    assert_eq!(up_next(&app), ["3", "1", "2"]);

    // Another removal ends the offer, and there is none for an empty list.
    let _ = app.event(Event::ClearQueue);
    let _ = app.event(Event::RemoveFeeds(vec![NIGHT.into()]));
    click(&mut app, "Undo");
    assert!(up_next(&app).is_empty());
    app.notice = None;
    let _ = app.event(Event::ClearQueue);
    assert!(app.notice.is_none());
}

#[test]
fn up_next_can_be_reordered_and_survives_a_restart() {
    let (mut app, _dir) = app();
    for (id, place) in [("1", Place::Last), ("2", Place::Last), ("3", Place::Next)] {
        let _ = app.event(Event::Queue(key(id), place));
    }
    assert_eq!(up_next(&app), ["3", "1", "2"]);
    // Adding again moves an episode instead of listing it twice.
    let _ = app.event(Event::Queue(key("2"), Place::Next));
    assert_eq!(up_next(&app), ["2", "3", "1"]);
    let _ = app.event(Event::MoveInQueue(key("2"), 1));
    let _ = app.event(Event::MoveInQueue(key("1"), 1));
    let _ = app.event(Event::MoveInQueue(key("3"), -1));
    let _ = app.event(Event::Unqueue(key("2")));
    assert_eq!(up_next(&app), ["3", "1"]);

    let s = app.session.as_mut().unwrap();
    (s.up_next, s.known) = Default::default();
    app.load_lists();
    let _ = app.event(Event::Open(Page::UpNext));
    assert_eq!(up_next(&app), ["3", "1"]);
    // The titles are known without the podcast being open.
    assert!(ui(&app).find("Bonus: scanner tape").is_ok());
    click(&mut app, "Clear");
    assert!(up_next(&app).is_empty() && ui(&app).find("Nothing lined up").is_ok());
}

fn end(app: &mut App) {
    let state = State {
        ended: true,
        ..report(app, 1000.0, false)
    };
    let _ = app.heard(state);
}

#[test]
fn the_next_episode_follows_when_one_ends() {
    let (mut app, _dir) = playing_app();
    let _ = app.event(Event::Queue(key("2"), Place::Last));
    end(&mut app);
    // It is only on the server, so it is streamed.
    assert_eq!((now(&app).key.clone(), now(&app).local), (key("2"), false));
    // It stays lined up when the server does not answer.
    let failed = State {
        error: Some("Could not reach the server.".into()),
        ..report(&app, 0.0, false)
    };
    let _ = app.heard(failed);
    assert_eq!(up_next(&app), ["2"]);
    assert!(ui(&app).find("Could not reach the server.").is_ok());
}

#[test]
fn marking_as_played_wins_over_the_position_being_saved() {
    let (mut app, _dir) = playing_app();
    let _ = app.event(Event::Queue(key("1"), Place::Last));
    let _ = app.control(Control::SeekTo(500.0));
    let _ = app.event(Event::SetPlayed(key("1"), true));
    let s = app.session.as_ref().unwrap();
    assert!(s.now.is_none() && s.unfinished.is_empty() && s.up_next.is_empty());
    assert!(saved(&app, "1").unwrap().finished);
    assert!(ui(&app).find("Played").is_ok());
    let _ = app.event(Event::SetPlayed(key("1"), false));
    assert!(ui(&app).find("Played").is_err());
    // Nothing is left to go back to after a restart.
    let _ = app.restore_last_played();
    assert!(app.session.as_ref().unwrap().now.is_none());
}

#[test]
fn started_episodes_are_in_progress_until_they_end() {
    let (mut app, _dir) = playing_app();
    let _ = app.event(Event::Open(Page::InProgress));
    assert!(ui(&app).find("15:00 left").is_ok());
    end(&mut app);
    assert!(ui(&app).find("Nothing started").is_ok());
}

#[test]
fn only_the_latest_search_and_order_are_shown() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Filter("yard".into()));
    // The answer to the unfiltered list comes in late.
    app.session.as_mut().unwrap().episodes.clear();
    let _ = app.event(episodes("night-freight"));
    assert!(app.session.as_ref().unwrap().episodes.is_empty());
    app.session.as_mut().unwrap().loading = false;
    assert!(ui(&app).find("No matches").is_ok());
    // Still typing, so nothing is asked yet.
    assert_eq!(app.event(Event::Filtered("yar".into())).units(), 0);
    assert_eq!(app.event(Event::Filtered("yard".into())).units(), 1);
}

#[test]
fn new_releases_act_on_the_right_podcast() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::NewReleases));
    // Two podcasts can use the same episode id.
    let same = |slug: &str| json!({ "feedSlug": slug, "episodeId": "7", "title": slug });
    let list = serde_json::from_value(json!([same("other"), same("night-freight")])).unwrap();
    let _ = app.event(Event::Released(Ok(list)));
    assert!(ui(&app).find("Night Freight").is_ok());
    let _ = app.event(Event::Process(key("7")));
    let s = app.session.as_ref().unwrap();
    let states: Vec<_> = s.episodes.iter().map(|e| e.job_state).collect();
    assert_eq!(states, [JobState::Idle, JobState::Queued]);
}

#[test]
fn discover_knows_what_is_already_on_the_server() {
    let (mut app, _dir) = app();
    let s = app.session.as_mut().unwrap();
    s.feeds[0].source_url = "http://Freight.test/rss/".into();
    let _ = app.event(Event::Open(Page::Discover));
    let chart = vec![show("Night Freight", "https://freight.test/rss")];
    let _ = app.event(Event::Chart(None, Ok(chart)));
    assert!(ui(&app).find("Trending").is_ok());
    let _ = app.event(Event::Genre(None));
    assert!(ui(&app).find("On your server").is_ok() && ui(&app).find("Add to server").is_err());
    // Another category that cannot be loaded says so and can be tried again.
    click(&mut app, "Comedy");
    let _ = app.event(Event::Chart(
        Some(1303),
        Err(Error::Directory("down".into())),
    ));
    assert!(ui(&app).find("Try again").is_ok());
    let chart = vec![show("Small Claims", "https://claims.test/rss")];
    let _ = app.event(Event::Chart(Some(1303), Ok(chart)));
    click(&mut app, "Add to server");
    assert!(ui(&app).find("Adding").is_ok());
    // Going back to a chart that was loaded before asks nobody.
    assert_eq!(app.event(Event::Genre(None)).units(), 0);
    click(&mut app, "Back to Discover");
    assert!(ui(&app).find("Trending").is_ok() && ui(&app).find("Religion").is_err());
    let _ = app.event(Event::Look(Look::Categories));
    click(&mut app, "Religion");
    let s = app.session.as_ref().unwrap();
    assert_eq!((s.look, s.genre), (Look::Chart, Some(1314)));
    // From another page the chart is still there. From Discover itself, its start is.
    let _ = app.event(Event::Open(Page::Podcasts));
    let _ = app.event(Event::Open(Page::Discover));
    assert_eq!(app.session.as_ref().unwrap().look, Look::Chart);
    let _ = app.event(Event::Open(Page::Discover));
    assert_eq!(app.session.as_ref().unwrap().look, Look::Home);
}

#[test]
fn discover_starts_with_podcasts_like_the_followed_ones() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Discover));
    let like = |slug: &str, titles: &[&str]| minuspod_core::Suggestion {
        slug: slug.into(),
        genre: 1487,
        shows: titles
            .iter()
            .map(|t| show(t, &format!("https://{t}.test")))
            .collect(),
    };
    let found = vec![
        like("night-freight", &["One", "Two", "Three"]),
        like("deleted", &["Four"]),
    ];
    let _ = app.event(Event::Suggested(found));
    assert!(ui(&app).find("Because you follow Night Freight").is_ok());
    assert!(ui(&app).find("Four").is_err());
    click(&mut app, "Two");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.page, Page::Preview);
    assert_eq!(s.peeking.as_ref().unwrap().show.title, "Two");
    let _ = app.event(Event::Open(Page::Discover));
    click(&mut app, "One");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.peeking.as_ref().unwrap().show.title, "One");
}

#[test]
fn a_youtube_link_becomes_an_episode() {
    use crate::videos::VideoEvent as V;
    use minuspod_core::{SavedVideo, Video, VideoKind};
    let (mut app, _dir) = app();
    let link = "https://www.youtube.com/watch?v=aB3_dE-gH1k";
    let shown = app
        .session
        .as_mut()
        .unwrap()
        .episode_mut(&key("1"))
        .unwrap()
        .clone();
    let paste = |app: &mut App, text: &str| {
        let _ = app.event(Event::Query(text.into()));
        click(app, "Search");
    };
    let _ = app.event(Event::Open(Page::Discover));
    paste(&mut app, "https://youtu.be/aB3_dE-gH1k?si=whoSharedIt");
    assert!(ui(&app).find("Looking up the link").is_ok());
    let _ = app.event(Event::Video(V::Seen(link.into(), Ok(None))));
    assert!(ui(&app).find("YouTube is off on your server").is_ok());
    shot_sync(&app, "video-off");
    click(&mut app, "Turn on YouTube");
    assert!(ui(&app).find("Turning on").is_ok());
    let _ = app.event(Event::Video(V::Allowed(link.into(), Ok(()))));
    assert!(ui(&app).find("Looking up the link").is_ok());
    let video = Video {
        kind: VideoKind::Video,
        id: "aB3_dE-gH1k".into(),
        link: link.into(),
        title: "Riding the last night train through the mountains".into(),
        author: "Slow Rails".into(),
        description: String::new(),
        artwork_url: "https://pictures.test/1.jpg".into(),
        count: Some(1),
        added: None,
    };
    // The answer to an older link does not count.
    let _ = app.event(Event::Video(V::Seen("other".into(), Ok(None))));
    assert!(ui(&app).find("Looking up the link").is_ok());
    let _ = app.event(Event::Video(V::Seen(link.into(), Ok(Some(video.clone())))));
    let dots = (0..320 * 180u32).flat_map(|i| [(i % 320 / 3) as u8, 60, (i / 320) as u8, 255]);
    let art = iced::widget::image::Handle::from_rgba(320, 180, dots.collect::<Vec<u8>>());
    let place = crate::artwork::Cover::Large(video.artwork_url.clone());
    let s = app.session.as_mut().unwrap();
    s.artwork.insert(place, art);
    assert!(ui(&app).find("Slow Rails").is_ok());
    shot_sync(&app, "video-found");
    click(&mut app, "Save as episode");
    assert!(ui(&app).find("Saving").is_ok());
    let live = "This video is live or upcoming. Add it after the stream has ended.";
    let refused = Err(Error::Video(live.into()));
    let _ = app.event(Event::Video(V::Saved(link.into(), refused)));
    assert_eq!(app.notice.as_ref().unwrap().text, live);
    click(&mut app, "Save as episode");
    let mut episode = shown.clone();
    episode.episode_id = "77".into();
    let at = EpisodeKey {
        slug: "one-offs".into(),
        episode_id: "77".into(),
    };
    let saved = SavedVideo {
        key: at.clone(),
        episode,
        new: true,
        new_podcast: true,
    };
    let _ = app.event(Event::Video(V::Saved(link.into(), Ok(Some(saved)))));
    assert!(ui(&app).find("Saved").is_ok());
    shot_sync(&app, "video-saved");
    click(&mut app, "Open episode");
    assert_eq!(app.session.as_ref().unwrap().page, Page::Episode(at));

    // A channel is followed instead. The way back leads to the charts.
    let _ = app.event(Event::Open(Page::Discover));
    paste(&mut app, "youtube.com/@slowrails");
    let link = "https://www.youtube.com/@slowrails";
    let channel = Video {
        kind: VideoKind::Channel,
        title: "Slow Rails".into(),
        count: Some(84),
        ..video
    };
    let _ = app.event(Event::Video(V::Seen(link.into(), Ok(Some(channel)))));
    assert!(ui(&app).find("YouTube channel  ·  84 videos").is_ok());
    shot_sync(&app, "video-channel");
    click(&mut app, "Add as podcast");
    let _ = app.event(Event::Video(V::Followed(
        link.into(),
        Ok("slow-rails".into()),
    )));
    assert!(ui(&app).find("Open podcast").is_ok());
    let _ = app.go_back();
    assert!(app.session.as_ref().unwrap().linked.is_none());
    // The search box in the menu takes such a link too.
    use crate::extras::More;
    let _ = app.event(Event::Open(Page::Podcasts));
    let _ = app.event(Event::More(More::SearchFor(link.into())));
    click(&mut app, "Look at this YouTube link");
    assert_eq!(app.session.as_ref().unwrap().page, Page::Discover);
    assert!(ui(&app).find("Looking up the link").is_ok());
    // Any other address is still that of a feed.
    paste(&mut app, "https://claims.test/rss");
    assert_eq!(app.session.as_ref().unwrap().page, Page::Preview);
}

#[test]
fn a_podcast_can_be_looked_at_before_it_is_added() {
    use crate::preview::Peek;
    use minuspod_core::{Preview, PreviewEpisode};
    let (mut app, _dir) = app();
    let url = "https://claims.test/rss";
    let _ = app.event(Event::Open(Page::Discover));
    let _ = app.event(Event::Chart(None, Ok(vec![show("Small Claims", url)])));
    click(&mut app, "Small Claims");
    assert_eq!(app.session.as_ref().unwrap().page, Page::Preview);
    assert!(ui(&app).find("Asking the publisher").is_ok());
    let failed = Err(Error::Publisher("The feed is private.".into()));
    let _ = app.event(Event::Peek(Peek::Found(url.into(), failed)));
    assert!(ui(&app).find("Try again").is_ok() && ui(&app).find("Add to server").is_ok());
    let episode = |n: u32| PreviewEpisode {
        title: format!("Case {n}"),
        published: Some("2026-12-23T12:00:00+00:00".into()),
        details: Details {
            number: Some(n),
            description: format!("About case {n}"),
            ..Details::default()
        },
        ..Default::default()
    };
    let found = Preview {
        details: Details {
            categories: vec!["Comedy".into()],
            link: "https://www.claims.test/".into(),
            ..Details::default()
        },
        episodes: (1..=60).rev().map(episode).collect(),
        ..Preview::default()
    };
    // The answer for another podcast that was opened before is of no use.
    let other = Peek::Found("https://other.test".into(), Ok(Box::default()));
    let _ = app.event(Event::Peek(other));
    let _ = app.event(Event::Peek(Peek::Found(url.into(), Ok(Box::new(found)))));
    for text in [
        "60 episodes",
        "claims.test",
        "Newest episode 23 Dec 2026",
        "Case 60",
    ] {
        assert!(ui(&app).find(text).is_ok(), "{text}");
    }
    assert!(ui(&app).find("Case 5").is_err());
    let _ = app.event(Event::Peek(Peek::More));
    assert!(ui(&app).find("Case 5").is_ok());
    let _ = app.event(Event::Peek(Peek::Search("case 7".into())));
    assert!(ui(&app).find("1 episode").is_ok());
    click(&mut app, "Case 7");
    assert!(ui(&app).find("Show notes").is_ok());
    click(&mut app, "You might like");
    let chart = vec![
        show("Small Claims", url),
        show("Yard Work", "https://yard.test/rss"),
    ];
    let _ = app.event(Event::Peek(Peek::Similar(1303, Ok(chart))));
    click(&mut app, "Yard Work");
    assert_eq!(
        app.session
            .as_ref()
            .unwrap()
            .peeking
            .as_ref()
            .unwrap()
            .show
            .title,
        "Yard Work"
    );
    click(&mut app, "Add to server");
    assert!(ui(&app).find("Adding").is_ok());
    // Once the server has it, its own page is one click away.
    let s = app.session.as_mut().unwrap();
    s.feeds[0].source_url = "http://yard.test/rss/".into();
    let slug = s.feeds[0].slug.clone();
    click(&mut app, "Open podcast");
    assert_eq!(app.session.as_ref().unwrap().page, Page::Podcast(slug));
}

/// Draws the page with a real podcast.
/// Decoded already, because a picture of a page does not wait for that.
fn drawn(art: &[u8]) -> iced::widget::image::Handle {
    let art = ::image::load_from_memory(art).unwrap().thumbnail(336, 336);
    let art = art.into_rgba8();
    iced::widget::image::Handle::from_rgba(art.width(), art.height(), art.into_raw())
}

#[test]
#[ignore = "asks Apple and a publisher"]
fn a_real_podcast_is_drawn() {
    use crate::preview::Peek;
    let (mut app, _dir) = app();
    let run = tokio::runtime::Runtime::new().unwrap();
    let directory = minuspod_core::Directory::new().unwrap();
    let chart = run.block_on(directory.top("us", Some(1487))).unwrap();
    let show = chart[0].clone();
    let _ = app.event(Event::Peek(Peek::Open(show.clone())));
    let found = run
        .block_on(directory.preview(&show.feed_url))
        .map(Box::new);
    let _ = app.event(Event::Peek(Peek::Found(show.feed_url.clone(), found)));
    for show in chart.iter().take(8) {
        let art = run
            .block_on(directory.artwork(&show.artwork_url))
            .unwrap()
            .unwrap();
        let art = drawn(&art);
        let s = app.session.as_mut().unwrap();
        s.artwork
            .insert(crate::artwork::Cover::Show(show.artwork_url.clone()), art);
    }
    let top = run.block_on(directory.top("us", None)).unwrap();
    let science = run.block_on(directory.top("us", Some(1533))).unwrap();
    let wanted = [&chart[..4], &science[..3], &top[..]].concat();
    for show in &wanted {
        let Ok(Some(art)) = run.block_on(directory.artwork(&show.artwork_url)) else {
            continue;
        };
        let art = drawn(&art);
        let s = app.session.as_mut().unwrap();
        let url = || show.artwork_url.clone();
        s.artwork
            .insert(crate::artwork::Cover::Large(url()), art.clone());
        s.artwork.insert(crate::artwork::Cover::Show(url()), art);
    }
    let dir = PathBuf::from(std::env::var_os("SUBCAST_SHOTS").unwrap());
    let shot = |app: &App, name: &str| {
        let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
        assert!(picture.matches_image(dir.join(name)).unwrap());
    };
    shot(&app, "preview");
    let _ = app.event(Event::Peek(Peek::Unfold(0)));
    shot(&app, "preview-open");
    let _ = app.event(Event::Peek(Peek::Similar(1487, Ok(chart))));
    let _ = app.event(Event::Peek(Peek::ShowSimilar(true)));
    shot(&app, "preview-similar");
    let _ = app.event(Event::Open(Page::Discover));
    let mut other = app.session.as_ref().unwrap().feeds[0].clone();
    (other.slug, other.title) = ("orbit-decay".into(), "Orbit Decay".into());
    app.session.as_mut().unwrap().feeds.push(other);
    let _ = app.event(Event::Chart(None, Ok(top)));
    let like = |slug: &str, genre, shows: &[Show]| minuspod_core::Suggestion {
        slug: slug.into(),
        genre,
        shows: shows.to_vec(),
    };
    let _ = app.event(Event::Suggested(vec![
        like("night-freight", 1487, &wanted[1..4]),
        like("orbit-decay", 1533, &science[..3]),
    ]));
    shot(&app, "discover");
    let small = Simulator::with_size(iced::Settings::default(), [960.0, 600.0], view::root(&app))
        .snapshot(&theme::theme(&app))
        .unwrap();
    assert!(small.matches_image(dir.join("discover-small")).unwrap());
    let _ = app.event(Event::Look(Look::Categories));
    shot(&app, "discover-categories");
}

#[test]
fn an_episode_opens_with_its_notes_chapters_and_offline_copy() {
    let (mut app, _dir) = app();
    click(&mut app, "The 3 a.m. switchyard");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.page, Page::Episode(key("1")));
    // What the list knew is there before the server answers.
    assert!(ui(&app).find("On this PC").is_ok());
    let episode = app.session.as_ref().unwrap().episodes[0].clone();
    let chapter = |start_time, title: &str| minuspod_core::Chapter {
        start_time,
        title: title.into(),
        ..Default::default()
    };
    let details = Details {
        description: "<p>Yard limits</p>".into(),
        chapters: vec![chapter(0.0, "Intro"), chapter(600.0, "Couplers")],
        transcript: "Good evening".into(),
        ..Details::default()
    };
    let _ = app.event(Event::EpisodeDetails(key("1"), Ok((episode, details))));
    assert!(ui(&app).find("Couplers").is_ok() && ui(&app).find("Good evening").is_err());
    click(&mut app, "Show transcript");
    assert!(ui(&app).find("Good evening").is_ok());
    // The podcast's feed adds what the episode's own answer left out.
    let fed = Details {
        copyright: "Ona Marsh 2026".into(),
        ..Details::default()
    };
    let show = ShowDetails {
        episodes: [("1".to_owned(), fed)].into(),
        ..Default::default()
    };
    let _ = app.event(Event::ShowDetails("night-freight".into(), Ok(show)));
    assert!(ui(&app).find("Ona Marsh 2026").is_ok());

    // After a restart without the server, all of it is still there.
    let s = app.session.as_mut().unwrap();
    (s.shows, s.details) = Default::default();
    app.read_details(key("1"));
    assert!(ui(&app).find("Couplers").is_ok() && ui(&app).find("Ona Marsh 2026").is_ok());
    click(&mut app, "Night Freight");
    assert_eq!(
        app.session.as_ref().unwrap().page,
        Page::Podcast("night-freight".into())
    );
}

#[test]
fn status_requests_stay_within_what_the_server_allows() {
    let (mut app, _dir) = app();
    let s = app.session.as_mut().unwrap();
    assert_eq!(s.poll_every().as_secs(), 30);
    s.status.queue_length = 1;
    s.page = Page::Processing;
    // 1000 an hour for everyone at one address.
    assert!(3600 / s.poll_every().as_secs() < 1000);
    let asks =
        |app: &mut App| iced_test::runtime::task::into_stream(app.event(Event::Poll)).is_some();
    assert!(asks(&mut app));
    let limited = Error::RateLimited {
        retry_after_secs: Some(900),
    };
    let _ = app.event(Event::Status(Err(limited)));
    assert!(app.session.as_ref().unwrap().online);
    assert!(!asks(&mut app));
    // It is not taken for idle meanwhile.
    assert!(ui(&app).find("The server is idle").is_err());
    let unknown = "What the server is doing is not known right now";
    assert!(ui(&app).find(unknown).is_ok());
    let _ = app.event(Event::Status(Ok(ProcessingStatus::default())));
    assert!(ui(&app).find("The server is idle").is_ok());
}

#[test]
fn new_releases_are_there_at_once_after_a_start() {
    let (mut app, _dir) = app();
    index(&app);
    let _ = app.event(Event::Open(Page::NewReleases));
    let s = app.session.as_ref().unwrap();
    assert!(s.loading && s.releases_asked);
    assert_eq!(listed(&app), ["1", "2", "3"]);
}

#[test]
fn new_releases_show_the_last_list_while_a_new_one_is_made() {
    let (mut app, _dir) = app();
    let list = app.session.as_ref().unwrap().episodes.clone();
    let _ = app.event(Event::Open(Page::NewReleases));
    let _ = app.event(Event::Open(Page::Podcasts));
    // It is kept although the page was left before the answer came.
    let _ = app.event(Event::Released(Ok(list)));
    assert!(app.session.as_ref().unwrap().episodes.is_empty());
    let _ = app.event(Event::Open(Page::NewReleases));
    assert_eq!(app.session.as_ref().unwrap().episodes.len(), 3);
}

#[test]
fn sync_follows_other_devices_without_talking_back() {
    use crate::sync::{State as Syncing, SyncEvent};
    let (mut app, _dir) = app();
    let done = |app: &mut App, keys: Option<Vec<EpisodeKey>>| {
        let _ = app.event(Event::Sync(SyncEvent::Finished(Ok(keys))));
    };
    let _ = app.play(key("1"));
    let now = |app: &App| app.session.as_ref().unwrap().now.clone().unwrap();
    let elsewhere = Listened {
        position: 300.0,
        duration: 600.0,
        finished: false,
    };
    let server = app.session.as_ref().unwrap().client.address().to_owned();
    let db = app.store.clone().unwrap();
    db.save_listened(&server, &key("1"), elsewhere).unwrap();
    // What is playing here right now is never moved.
    done(&mut app, Some(vec![key("1")]));
    assert_eq!(now(&app).position, 0.0);
    let _ = app.control(Control::Pause);
    done(&mut app, Some(vec![key("1")]));
    assert_eq!(now(&app).position, 300.0);
    // Landing a little beside the mark is no new progress.
    let state = report(&app, 300.3, false);
    let _ = app.heard(state);
    let saved = app.store.as_ref().unwrap().listened(&server).unwrap();
    assert_eq!(saved[&key("1")].position, 300.0);
    assert_eq!(app.session.as_ref().unwrap().sync.state, Syncing::Done);
}

#[test]
fn what_another_device_starts_is_ready_to_go_on_with_here() {
    use crate::sync::SyncEvent;
    let (mut app, _dir) = playing_app();
    let db = app.store.clone().unwrap();
    let server = app.session.as_ref().unwrap().client.address().to_owned();
    // What plays here is what the others hear of.
    assert_eq!(db.playing(&server).unwrap(), Some(key("1")));
    let elsewhere = |app: &mut App, id: &str, finished: bool| {
        let info = EpisodeInfo {
            key: key(id),
            title: format!("Episode {id}"),
            podcast: "Night Freight".into(),
            duration: Some(600.0),
        };
        db.save_known(&server, &info).unwrap();
        let l = Listened {
            position: if finished { 0.0 } else { 300.0 },
            duration: 600.0,
            finished,
        };
        db.save_listened(&server, &key(id), l).unwrap();
        db.set_playing(&server, &key(id)).unwrap();
        let changed = Ok(Some(vec![key(id)]));
        let _ = app.event(Event::Sync(SyncEvent::Finished(changed)));
    };
    let shown = |app: &App| (now(app).key.clone(), now(app).position, now(app).playing);

    // It never interrupts, and does not wait for the pause either.
    elsewhere(&mut app, "2", false);
    assert_eq!(shown(&app), (key("1"), 100.0, true));
    let _ = app.control(Control::Pause);
    let state = report(&app, 100.0, false);
    let _ = app.heard(state);
    let _ = app.event(Event::Sync(SyncEvent::Finished(Ok(Some(vec![])))));
    assert_eq!(now(&app).key, key("1"));

    // While paused, the other episode comes, paused and at its place.
    elsewhere(&mut app, "3", false);
    assert_eq!(shown(&app), (key("3"), 300.0, false));
    assert_eq!(saved(&app, "1").unwrap().position, 100.0);

    // Not one that is over, until it is heard once more.
    elsewhere(&mut app, "4", true);
    assert_eq!(now(&app).key, key("3"));
    elsewhere(&mut app, "4", false);
    assert_eq!(shown(&app), (key("4"), 300.0, false));

    // Going on here makes it this device's again.
    let _ = app.play(key("1"));
    let state = report(&app, 100.0, true);
    let _ = app.heard(state);
    assert_eq!(db.playing(&server).unwrap(), Some(key("1")));
}

#[test]
fn sync_explains_itself_and_asks_for_the_service_only_when_needed() {
    use crate::sync::SyncEvent;
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Sync));
    let missing = || SyncEvent::Finished(Err(Error::NotFound(String::new())));
    let _ = app.event(Event::Sync(missing()));
    assert!(ui(&app).find("Only on this PC").is_ok());
    // Without anybody to ask, it does not ask every minute.
    assert_eq!(app.session.as_ref().unwrap().sync.every(), None);
    let _ = app.event(Event::Sync(SyncEvent::Address("minuspod.test:8000".into())));
    click(&mut app, "Turn on sync");
    let s = app.session.as_ref().unwrap();
    assert!(
        s.sync
            .form_error
            .as_ref()
            .unwrap()
            .contains("your MinusPod server")
    );
    let _ = app.event(Event::Sync(SyncEvent::Finished(Ok(None))));
    assert!(ui(&app).find("In sync").is_ok() && ui(&app).find("Turn on sync").is_err());
}

#[test]
fn without_a_server_personal_podcasts_are_shared_only_when_asked_for() {
    use crate::sync::SyncEvent;
    let (mut app, _dir) = own_app();
    let service = Client::new("127.0.0.1:1", None).unwrap();
    let _ = app.event(Event::Sync(SyncEvent::Tried(service, Ok(None))));
    let _ = app.event(Event::Open(Page::Sync));
    assert!(ui(&app).find("In sync").is_ok() && ui(&app).find("Share too").is_err());
    app.session.as_mut().unwrap().sync.held_back = 2;
    assert!(ui(&app).find("2 podcasts only on this PC").is_ok());
    shot_sync(&app, "sync-held-back");
    click(&mut app, "Share too");
    let s = app.session.as_ref().unwrap();
    assert!(s.sync.busy && s.sync.held_back == 0);

    // A podcast that another device left goes here too.
    let db = app.store.clone().unwrap();
    let before = app.session.as_ref().unwrap().podcasts_version.clone();
    let own = Client::publishers(db).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let slug = app.session.as_ref().unwrap().feeds[0].slug.clone();
    rt.block_on(own.remove_feed(&slug)).unwrap();
    let _ = app.event(Event::Sync(SyncEvent::Finished(Ok(Some(vec![])))));
    let s = app.session.as_ref().unwrap();
    assert!(s.podcasts_version != before && s.rechecking);
}

#[test]
fn sync_moves_to_minuspod_and_back() {
    use crate::sync::{State as Syncing, SyncEvent};
    let (mut app, _dir) = app();
    let service = Client::new("127.0.0.1:1", None).unwrap();
    let send = |app: &mut App, e| drop(app.event(Event::Sync(e)));
    send(&mut app, SyncEvent::Tried(service, Ok(None)));
    let _ = app.event(Event::Open(Page::Sync));
    let server = |app: &App| app.session.as_ref().unwrap().client.address().to_owned();
    let saved = |app: &App| config::load_sync(&app.dir, &server(app));
    let address = "http://127.0.0.1:1".to_owned();
    assert_eq!(saved(&app), Some((address.clone(), false)));
    shot_sync(&app, "sync-service");

    // An older MinusPod cannot do it, and nothing changes.
    click(&mut app, "Switch to MinusPod");
    assert!(app.session.as_ref().unwrap().sync.busy);
    let missing = Err(Error::NotFound(String::new()));
    send(&mut app, SyncEvent::Switched(missing));
    let sync = &app.session.as_ref().unwrap().sync;
    assert!(sync.service.is_some() && sync.state == Syncing::Done && !sync.busy);
    assert!(sync.form_error.as_ref().unwrap().contains("2.107.1"));

    click(&mut app, "Switch to MinusPod");
    send(&mut app, SyncEvent::Switched(Ok(Some(vec![]))));
    let sync = &app.session.as_ref().unwrap().sync;
    assert!(sync.service.is_none() && sync.state == Syncing::Done);
    assert_eq!(saved(&app), Some((address.clone(), true)));
    assert!(ui(&app).find("Your MinusPod server keeps it.").is_ok());
    shot_sync(&app, "sync-minuspod");
    // The next start goes on with MinusPod and still knows the service.
    app.session.as_mut().unwrap().sync = Default::default();
    let _ = app.start_sync();
    let sync = &app.session.as_ref().unwrap().sync;
    assert!(sync.service.is_none() && sync.old_service.is_some());
    send(&mut app, SyncEvent::Finished(Ok(None)));

    click(&mut app, "Go back");
    let sync = &app.session.as_ref().unwrap().sync;
    assert!(sync.service.is_some() && sync.old_service.is_none());
    assert_eq!(saved(&app), Some((address, false)));
    send(&mut app, SyncEvent::Finished(Ok(None)));
    click(&mut app, "Switch to MinusPod");
    send(&mut app, SyncEvent::Switched(Ok(None)));
    click(&mut app, "Forget it");
    assert_eq!(saved(&app), None);
    let sync = &app.session.as_ref().unwrap().sync;
    assert!(sync.old_service.is_none() && sync.state == Syncing::Done);
}

fn shot_sync(app: &App, name: &str) {
    if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
        let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
        picture
            .matches_image(PathBuf::from(dir).join(name))
            .unwrap();
    }
}

/// Clicks like the running app: the press is handled and the page built anew before the release.
fn real_click(app: &mut App, label: &str) {
    use iced::{Event as Raw, Size, mouse};
    use iced_test::runtime::{UserInterface, user_interface::Cache};
    let at = ui(app).find(label).expect(label).visible_bounds().unwrap();
    let cursor = mouse::Cursor::Available(at.center());
    let mut renderer = iced_test::futures::futures::executor::block_on(
        <iced::Renderer as iced_test::renderer::core::renderer::Headless>::new(
            theme::FONT,
            iced::Pixels(16.0),
            None,
        ),
    )
    .unwrap();
    let mut cache = Cache::new();
    let button = mouse::Button::Left;
    for event in [
        mouse::Event::CursorMoved {
            position: at.center(),
        },
        mouse::Event::ButtonPressed(button),
        mouse::Event::ButtonReleased(button),
    ] {
        let mut messages = Vec::new();
        let size = Size::new(1280.0, 820.0);
        let mut page = UserInterface::build(view::root(app), size, cache, &mut renderer);
        let _ = page.update(
            &[Raw::Mouse(event)],
            cursor,
            &mut renderer,
            &mut iced_test::core::clipboard::Null,
            &mut messages,
        );
        cache = page.into_cache();
        for message in messages {
            let _ = app.update(message);
        }
    }
}

#[test]
fn a_press_survives_the_page_being_built_anew() {
    for layout in [Layout::List, Layout::Tiles] {
        for playing in [false, true] {
            let (mut app, _dir) = if playing { playing_app() } else { app() };
            app.prefs.layout = layout;
            let _ = app.event(Event::Open(Page::Podcasts));
            real_click(&mut app, "New releases");
            let page = &app.session.as_ref().unwrap().page;
            assert_eq!(*page, Page::NewReleases, "{layout:?} {playing}");
        }
    }
}

#[test]
fn a_star_is_one_click_away_and_leads_to_the_starred_page() {
    use iced::{Event as Raw, Point, mouse};
    // The star stands right before the state of the episode.
    let press_star = |app: &mut App| {
        let mut ui = ui(app);
        let row = ui.find("A union hall in Galesburg").unwrap();
        let y = row.visible_bounds().unwrap().center_y();
        let state = ui
            .find("Ready on server")
            .unwrap()
            .visible_bounds()
            .unwrap();
        ui.point_at(Point::new(state.x - 12.0 - 17.0, y));
        ui.simulate([
            Raw::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Raw::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
        let messages: Vec<_> = ui.into_messages().collect();
        for m in messages {
            let _ = app.update(m);
        }
    };
    let starred = |app: &App| app.session.as_ref().unwrap().starred.clone();
    let (mut app, _dir) = app();
    press_star(&mut app);
    assert_eq!(starred(&app), [key("2")]);
    press_star(&mut app);
    assert!(starred(&app).is_empty());

    // Many at once: first all get one, then all lose it.
    let _ = app.event(Event::SetMark(key("2"), Mark::Starred, true));
    let _ = app.event(Event::SelectAll(true));
    click(&mut app, "Star");
    assert_eq!(starred(&app).len(), 3);
    let _ = app.event(Event::Open(Page::Saved));
    assert!(ui(&app).find("Bonus: scanner tape").is_ok());
    // These lists say how much was cut, too.
    let s = app.session.as_mut().unwrap();
    s.cuts.insert(key("2"), 754.0);
    assert!(ui(&app).find("12:34 cut").is_ok());
    // They are still there after a restart.
    app.session.as_mut().unwrap().starred.clear();
    app.load_lists();
    assert_eq!(starred(&app).len(), 3);
}

#[test]
fn a_password_is_forgotten_once_there_is_a_token() {
    let (mut app, _dir) = app();
    app.session = None;
    app.setup = true;
    assert!(ui(&app).find("MinusPod password").is_ok());
    let _ = app.update(Message::Address("minuspod.test:8000".into()));
    let _ = app.update(Message::Password("test-only".into()));
    assert_eq!(app.update(Message::Connect).units(), 1);
    // A wrong one can be corrected.
    let _ = app.update(Message::NotSignedIn(Error::WrongPassword));
    let refused = "The server did not accept that password.";
    assert!(ui(&app).find(refused).is_ok() && app.form.password == "test-only");
    // Signed in, but the podcasts did not come. The token is kept for the next try.
    let _ = app.update(Message::Connect);
    let client = Client::new("minuspod.test:8000", Token::new("mp_new")).unwrap();
    let lost = Err(Error::Network("down".into()));
    let _ = app.update(Message::Connected(client, lost));
    assert!(app.form.password.is_empty() && app.form.token == "mp_new");
    assert_eq!(app.form.token_for, "http://minuspod.test:8000");
    click(&mut app, "Use an API token instead");
    assert!(ui(&app).find("API token").is_ok());
}

// Search, playlists, statistics and settings.

/// Puts the three episodes in the index that playlists and search use.
fn index(app: &App) {
    let s = app.session.as_ref().unwrap();
    let mut all = s.episodes.clone();
    for (i, e) in all.iter_mut().enumerate() {
        e.feed_slug = Some("night-freight".into());
        e.original_duration = Some(600.0 * (i + 1) as f64);
        e.published = Some(format!("2026-12-2{}T03:00:00Z", 4 - i));
    }
    let store = app.store.as_ref().unwrap();
    store.save_catalog(s.client.address(), None, &all).unwrap();
}

fn listed(app: &App) -> Vec<&str> {
    let s = app.session.as_ref().unwrap();
    s.episodes.iter().map(|e| e.episode_id.as_str()).collect()
}

fn send(app: &mut App, event: More) -> usize {
    app.event(Event::More(event)).units()
}

#[test]
fn search_shows_what_is_known_here_at_once_and_adds_the_servers_answer() {
    let (mut app, _dir) = app();
    index(&app);
    send(&mut app, More::SearchFor("galesburg".into()));
    assert_eq!(app.session.as_ref().unwrap().page, Page::Search);
    assert_eq!(listed(&app), ["2"]);
    // The pause asks the server and the directory once, not again on Enter.
    assert_eq!(send(&mut app, More::SearchPaused("galesburg".into())), 2);
    assert_eq!(send(&mut app, More::SearchNow), 0);
    let found: Episode = serde_json::from_value(json!({
        "feedSlug": "night-freight", "episodeId": "3", "title": "x", "status": "completed" }))
    .unwrap();
    let spoken = minuspod_core::Spoken {
        key: key("1"),
        title: "The 3 a.m. switchyard".into(),
        podcast: String::new(),
        words: "we are in Galesburg tonight".into(),
    };
    let found = minuspod_core::Found {
        podcasts: vec!["night-freight".into()],
        episodes: vec![found],
        spoken: vec![spoken],
    };
    // An answer to something typed before is dropped.
    send(&mut app, More::Found("gales".into(), Ok(found.clone())));
    assert_eq!(listed(&app), ["2"]);
    send(&mut app, More::Found("galesburg".into(), Ok(found)));
    send(
        &mut app,
        More::Shows(
            "galesburg".into(),
            Ok(vec![show("Rail Talk", "https://r.test")]),
        ),
    );
    assert_eq!(listed(&app), ["2", "3"]);
    for text in [
        "A union hall in Galesburg",
        "Bonus: scanner tape",
        "we are in Galesburg tonight",
        "Rail Talk",
    ] {
        assert!(ui(&app).find(text).is_ok(), "{text}");
    }
    click(&mut app, "Podcasts");
    assert!(ui(&app).find("Rail Talk").is_err());
    let _ = app.event(Event::Open(Page::Search));
    send(&mut app, More::SearchFor(String::new()));
    assert!(ui(&app).find("Recent searches").is_ok());
    click(&mut app, "galesburg");
    assert_eq!(listed(&app), ["2"]);
    send(&mut app, More::SearchFor(String::new()));
    click(&mut app, "Clear all");
    assert!(ui(&app).find("galesburg").is_err());
}

#[test]
fn an_address_in_the_search_box_opens_that_podcast() {
    let (mut app, _dir) = app();
    send(&mut app, More::SearchFor("https://feeds.test/a".into()));
    assert_eq!(
        send(&mut app, More::SearchPaused("https://feeds.test/a".into())),
        0
    );
    click(&mut app, "Look at this podcast");
    assert_eq!(app.session.as_ref().unwrap().page, Page::Preview);
    click(&mut app, "Add to server");
    let s = app.session.as_ref().unwrap();
    assert!(s.adding.contains("https://feeds.test/a") && s.search.before.is_empty());
}

#[test]
fn a_smart_playlist_is_made_changed_deleted_and_brought_back() {
    let (mut app, _dir) = app();
    index(&app);
    app.session.as_mut().unwrap().feeds_known = false;
    let _ = app.event(Event::Open(Page::Playlists));
    app.reload_playlists();
    assert!(ui(&app).find("New smart playlist").is_ok());
    click(&mut app, "New smart playlist");
    send(
        &mut app,
        More::Draft(crate::extras::Draft::Name("Short ones".into())),
    );
    let rules = minuspod_core::Rules {
        shorter_than_minutes: Some(20),
        ..Default::default()
    };
    send(&mut app, More::Draft(crate::extras::Draft::Rules(rules)));
    send(&mut app, More::KeepDraft);
    assert_eq!(listed(&app), ["1", "2"]);
    assert!(ui(&app).find("Short ones").is_ok());
    let Page::Playlist(id) = app.session.as_ref().unwrap().page else {
        panic!("not opened");
    };
    send(
        &mut app,
        More::SortPlaylist(id, minuspod_core::ListSort::Longest),
    );
    assert_eq!(listed(&app), ["2", "1"]);
    // Archiving takes an episode out at once.
    let _ = app.event(Event::SetMark(key("2"), Mark::Archived, true));
    assert_eq!(listed(&app), ["1"]);
    send(&mut app, More::DeletePlaylist(id));
    assert_eq!(app.session.as_ref().unwrap().page, Page::Playlists);
    assert!(ui(&app).find("Short ones").is_err());
    click(&mut app, "Undo");
    assert!(ui(&app).find("Short ones").is_ok());
}

#[test]
fn a_playlist_filled_by_hand_is_played_in_its_order() {
    let (mut app, _dir) = app();
    index(&app);
    for id in ["1", "2", "3"] {
        let _ = app.event(Event::Select(key(id), true));
    }
    click(&mut app, "Add to playlist");
    click(&mut app, "New playlist");
    assert_eq!(listed(&app), ["1", "2", "3"]);
    send(
        &mut app,
        More::Draft(crate::extras::Draft::Name("Trip".into())),
    );
    send(&mut app, More::KeepDraft);
    let Page::Playlist(id) = app.session.as_ref().unwrap().page else {
        panic!("not opened");
    };
    send(&mut app, More::MoveEpisode(id, key("2"), -1));
    assert_eq!(listed(&app), ["2", "1", "3"]);
    let _ = app.event(Event::Queue(key("3"), Place::Last));
    click(&mut app, "Play all");
    // The third has no sound yet, so it stays where it was in Up next.
    assert_eq!(
        (now(&app).key.clone(), up_next(&app)),
        (key("2"), vec!["1", "3"])
    );
    let _ = app.event(Event::Popup(Popup::Episode(key("3"))));
    click(&mut app, "Take out of playlist");
    assert_eq!(listed(&app), ["2", "1"]);
}

#[test]
fn listening_counts_for_the_statistics_and_the_history() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Play(key("1")));
    let state = report(&app, 1.0, true);
    let _ = app.heard(state);
    std::thread::sleep(Duration::from_millis(300));
    let state = report(&app, 1.6, true);
    let _ = app.heard(state);
    // A jump is not listening, but it is time saved.
    let _ = app.event(Event::Control(Control::Jump(true)));
    let _ = app.event(Event::Open(Page::Stats));
    let s = &app.session.as_ref().unwrap().stats;
    assert!((0.3..0.6).contains(&s.listened), "{}", s.listened);
    assert!((0.0..0.31).contains(&s.faster), "{}", s.faster);
    assert_eq!(s.skipped, 30.0);
    assert!(ui(&app).find("Time saved").is_ok());
    let _ = app.event(Event::Open(Page::History));
    assert!(ui(&app).find("The 3 a.m. switchyard").is_ok());
    click(&mut app, "Clear history");
    assert!(ui(&app).find("Nothing heard yet").is_ok());
}

#[test]
fn the_settings_change_how_the_player_works() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Play(key("1")));
    let state = report(&app, 100.0, true);
    let _ = app.heard(state);
    let _ = app.event(Event::Open(Page::Settings));
    let set = |app: &mut App, change: fn(&mut Prefs)| {
        let mut p = app.prefs;
        change(&mut p);
        send(app, More::Set(p));
    };
    set(&mut app, |p| (p.skip_back, p.skip_forward) = (15, 45));
    let _ = app.event(Event::Control(Control::Jump(true)));
    assert_eq!(now(&app).position, 145.0);
    let _ = app.event(Event::Control(Control::Jump(false)));
    assert_eq!(now(&app).position, 130.0);
    let s = app.session.as_mut().unwrap();
    let chapters = json!([{ "startTime": 0, "title": "a" }, { "startTime": 500, "title": "b" }]);
    s.now.as_mut().unwrap().chapters = serde_json::from_value(chapters).unwrap();
    let _ = app.event(Event::Control(Control::Key(true)));
    assert_eq!(now(&app).position, 175.0);
    set(&mut app, |p| p.chapter_keys = true);
    let _ = app.event(Event::Control(Control::Key(true)));
    assert_eq!(now(&app).position, 500.0);
    // After the last chapter the key skips.
    let _ = app.event(Event::Control(Control::Key(true)));
    assert_eq!(now(&app).position, 545.0);
    assert_eq!(config::load_prefs(&app.dir).skip_forward, 45);
}

#[test]
fn an_empty_queue_goes_on_with_the_list_only_if_wanted() {
    let end = |app: &mut App| {
        let state = State {
            ended: true,
            ..report(app, 1000.0, false)
        };
        let _ = app.heard(state);
    };
    for autoplay in [false, true] {
        let (mut app, _dir) = app();
        app.prefs.autoplay = autoplay;
        let _ = app.event(Event::Play(key("1")));
        end(&mut app);
        let next = if autoplay { "2" } else { "1" };
        assert_eq!(now(&app).key, key(next));
        // The third is not processed, so the list ends here.
        end(&mut app);
        assert_eq!(now(&app).key, key(next));
    }
}

#[test]
fn played_episodes_are_archived_and_can_be_hidden() {
    let (mut app, _dir) = app();
    app.prefs.archive_after = Some(0);
    let _ = app.event(Event::SetPlayed(key("2"), true));
    let s = app.session.as_ref().unwrap();
    assert!(s.archived.contains(&key("2")));
    assert!(ui(&app).find("A union hall in Galesburg").is_ok());
    click(&mut app, "Hide archived");
    assert!(ui(&app).find("A union hall in Galesburg").is_err());
    let _ = app.event(Event::SelectAll(true));
    assert!(!app.session.as_ref().unwrap().selected.contains(&key("2")));
    // Taken out by hand, it stays out.
    let _ = app.event(Event::SetMark(key("2"), Mark::Archived, false));
    app.auto_archive();
    assert!(app.session.as_ref().unwrap().archived.is_empty());
}

#[test]
fn own_files_are_listed_apart_and_never_offered_to_the_server() {
    let (mut app, dir) = app();
    let from = dir.path().join("Lecture.mp3");
    std::fs::write(&from, "sound").unwrap();
    let store = app.store.clone().unwrap();
    let server = "http://minuspod.test:8000";
    let d = store
        .add_file(server, &dir.path().join("episodes"), &from, "Lecture")
        .unwrap();
    app.prefs.queue_files = true;
    send(&mut app, More::FilesAdded(vec![d.key.clone()], None));
    assert_eq!(up_next(&app).len(), 1);
    let _ = app.event(Event::Open(Page::Downloads));
    assert!(ui(&app).find("Lecture").is_err());
    let _ = app.event(Event::Open(Page::Files));
    assert!(ui(&app).find("Lecture").is_ok());
    let _ = app.event(Event::Popup(Popup::Episode(d.key.clone())));
    assert!(ui(&app).find("Delete from server").is_err());
    assert!(ui(&app).find("Process on server").is_err());
    let _ = app.event(Event::ClosePopup);
    app.prefs.delete_played_files = true;
    let _ = app.event(Event::Play(d.key.clone()));
    let state = State {
        ended: true,
        ..report(&app, 1000.0, false)
    };
    let _ = app.heard(state);
    assert!(app.session.as_ref().unwrap().deleting.contains(&d.key));
}

/// Set SUBCAST_SHOTS to a folder to keep the pictures.
#[test]
fn the_new_pages_render_in_both_looks() {
    let (mut app, _dir) = app();
    index(&app);
    app.reload_playlists();
    for light in [false, true] {
        theme::set_light(light);
        let shot = |app: &App, name: &str| {
            let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
            if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
                let name = format!("{name}{}", if light { "-light" } else { "" });
                assert!(
                    picture
                        .matches_image(PathBuf::from(dir).join(name))
                        .unwrap()
                );
            }
        };
        send(&mut app, More::SearchFor("in".into()));
        app.session.as_mut().unwrap().search.shows =
            vec![show("Small Claims", "https://claims.test/rss")];
        shot(&app, "search");
        let _ = app.event(Event::Open(Page::Playlists));
        shot(&app, "playlists");
        send(&mut app, More::New(true));
        shot(&app, "editor");
        send(&mut app, More::DropDraft);
        let first = app.session.as_ref().unwrap().playlists[0].0.id;
        let _ = app.event(Event::Open(Page::Playlist(first)));
        shot(&app, "playlist");
        let _ = app.event(Event::Open(Page::Settings));
        shot(&app, "settings");
        for (accent, name) in [
            (config::Accent::Green, "green"),
            (config::Accent::Red, "red"),
            (config::Accent::Purple, "purple"),
        ] {
            let mut p = app.prefs;
            p.accent = accent;
            send(&mut app, More::Set(p));
            theme::set_light(light);
            assert_eq!(config::load_prefs(&app.dir).accent, accent);
            shot(&app, &format!("accent-{name}"));
        }
        send(&mut app, More::Set(config::Prefs::default()));
        theme::set_light(light);
        let _ = app.event(Event::Play(key("1")));
        let _ = app.event(Event::Open(Page::Stats));
        let days = (0..200).map(|n| minuspod_core::Day {
            day: crate::format::day_name(20_812 - n * 7 / 5),
            listened: (n * n % 17) as f64 * 600.0,
        });
        let mut days: Vec<_> = days.collect();
        days.reverse();
        app.session.as_mut().unwrap().stats = Stats {
            today: Some("2026-12-25".into()),
            days,
            listened: 987_000.0,
            faster: 71_000.0,
            trimmed: 12_000.0,
            skipped: 5_400.0,
            ads: 45_000.0,
            podcasts: vec![minuspod_core::MostHeard {
                slug: "night-freight".into(),
                listened: 500_000.0,
            }],
            finished: 212,
            devices: 2,
        };
        shot(&app, "stats");
        app.close_player();
    }
    theme::set_light(false);
}

/// Plays on for a moment and reports where the sound is then.
fn play_to(app: &mut App, position: f64) {
    std::thread::sleep(Duration::from_millis(30));
    let state = report(app, position, true);
    let _ = app.heard(state);
}

#[test]
fn the_sleep_timer_pauses_and_the_next_play_goes_on() {
    use crate::playback::Sleep;
    let (mut app, _dir) = app();
    let _ = app.event(Event::Play(key("1")));
    play_to(&mut app, 1.0);
    let _ = app.event(Event::Popup(Popup::Sleep));
    click(&mut app, "15 min");
    assert_eq!(app.sleep, Some(Sleep::After(900.0)));
    // Time only goes by while it plays.
    let state = report(&app, 1.0, false);
    let _ = app.heard(state);
    std::thread::sleep(Duration::from_millis(30));
    play_to(&mut app, 1.1);
    assert_eq!(app.sleep, Some(Sleep::After(900.0)));
    let _ = app.event(Event::Sleep(Some(Sleep::After(0.01))));
    play_to(&mut app, 1.2);
    assert!(!now(&app).playing && app.sleep.is_none());
    let _ = app.event(Event::Control(Control::Play));
    play_to(&mut app, 1.3);
    assert!(now(&app).playing);
}

#[test]
fn chapters_that_were_taken_out_do_not_play() {
    use crate::choosing::ChapterEvent;
    let choose = |app: &mut App, event| {
        let _ = app.event(Event::Chapter(event));
    };
    let (mut app, _dir) = narrated_app();
    assert!(ui(&app).find("Done").is_err());
    let _ = app.event(Event::Open(Page::Playing));
    click(&mut app, "Choose");
    // Its name works as the tick does, and nothing is played from there.
    let _ = app.control(Control::SeekTo(50.0));
    play_to(&mut app, 50.0);
    choose(&mut app, ChapterEvent::Play(1, false));
    assert_eq!(now(&app).plays, [true, false, true]);
    assert!(ui(&app).find("2 of 3 play, 8:10").is_ok());
    assert!(ui(&app).find("Skipped").is_ok());
    click(&mut app, "Done");

    // Playing goes over it, and so do the buttons.
    assert_eq!(now(&app).chapter_start(true), Some(600.0));
    let _ = app.control(Control::Play);
    play_to(&mut app, 50.0);
    play_to(&mut app, 90.2);
    assert_eq!(now(&app).position, 600.0);
    let order = app.audio.last_order();
    play_to(&mut app, 600.1);
    assert_eq!((app.audio.last_order(), now(&app).position), (order, 600.1));
    assert_eq!(now(&app).chapter_start(false), Some(0.0));
    let _ = app.control(Control::SeekTo(80.0));
    play_to(&mut app, 80.0);
    let _ = app.control(Control::Skip(30.0));
    play_to(&mut app, 110.0);
    assert_eq!(now(&app).position, 600.0);

    // Who goes there hears it, up to its end.
    let _ = app.control(Control::SeekTo(100.0));
    play_to(&mut app, 100.0);
    play_to(&mut app, 100.5);
    assert_eq!(now(&app).position, 100.5);

    // The sleep timer still ends the chapter before.
    let _ = app.control(Control::SeekTo(80.0));
    play_to(&mut app, 80.0);
    let _ = app.event(Event::Sleep(Some(crate::playback::Sleep::Chapter(0))));
    play_to(&mut app, 90.2);
    assert!(!now(&app).playing && now(&app).position < 91.0);
    let _ = app.control(Control::Play);

    // The last one that plays stays, and taking out what is heard goes on at once.
    choose(&mut app, ChapterEvent::Play(0, false));
    choose(&mut app, ChapterEvent::Play(2, false));
    assert_eq!(now(&app).plays, [false, false, true]);
    assert!(ui(&app).find("One chapter has to play.").is_ok());

    // By name, for the whole podcast, with a way back in its settings.
    choose(&mut app, ChapterEvent::Play(0, true));
    choose(&mut app, ChapterEvent::Play(1, true));
    choose(&mut app, ChapterEvent::Choosing(true));
    let _ = app.event(Event::Popup(Popup::Chapter(2)));
    click(&mut app, "Always skip in this podcast");
    assert_eq!(now(&app).plays, [true, true, false]);
    assert!(ui(&app).find("Always skipped").is_ok());
    let _ = app.event(Event::Popup(Popup::Chapter(2)));
    assert!(ui(&app).find("Stop skipping it in this podcast").is_ok());
    let _ = app.event(Event::ClosePopup);
    let forget = || ChapterEvent::Forget(NIGHT.into(), "Couplers and air".into());
    choose(&mut app, forget());
    assert_eq!(now(&app).plays, [true; 3]);
    click(&mut app, "Undo");
    assert_eq!(now(&app).plays, [true, true, false]);

    // Without anything after it, the episode ends there.
    let _ = app.control(Control::SeekTo(595.0));
    let _ = app.control(Control::Play);
    play_to(&mut app, 595.0);
    play_to(&mut app, 600.0);
    assert!(saved(&app, "1").unwrap().finished);
}

#[test]
fn it_can_stop_after_the_chapter_or_the_episode() {
    use crate::playback::Sleep;
    let (mut app, _dir) = narrated_app();
    let _ = app.control(Control::Play);
    let starts: Vec<f64> = now(&app).chapters.iter().map(|c| c.start_time).collect();
    let _ = app.event(Event::Popup(Popup::Sleep));
    play_to(&mut app, starts[0] + 1.0);
    click(&mut app, "End of chapter");
    // A jump into the next chapter is not the end of this one.
    let _ = app.control(Control::SeekTo(starts[1] + 1.0));
    play_to(&mut app, starts[1] + 1.0);
    assert!(now(&app).playing);
    assert_eq!(app.sleep, Some(Sleep::Chapter(1)));
    let _ = app.control(Control::SeekTo(starts[1] - 1.0));
    play_to(&mut app, starts[1] - 1.0);
    play_to(&mut app, starts[1] + 0.1);
    assert!(!now(&app).playing && app.sleep.is_none());

    let _ = app.event(Event::Queue(key("2"), Place::Last));
    let _ = app.event(Event::Sleep(Some(Sleep::Episodes(1))));
    let playing = now(&app).key.clone();
    let state = State {
        ended: true,
        ..report(&app, 1000.0, false)
    };
    let _ = app.heard(state);
    assert_eq!(now(&app).key, playing);
    assert!(app.sleep.is_none());
}

#[test]
fn trimmed_silence_is_time_saved_of_its_own() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Play(key("1")));
    play_to(&mut app, 1.0);
    std::thread::sleep(Duration::from_millis(300));
    let state = State {
        trimmed: 9.0,
        ..report(&app, 10.3, true)
    };
    let _ = app.heard(state);
    app.note_heard();
    let store = app.store.as_ref().unwrap();
    let s = store.stats("http://minuspod.test:8000").unwrap();
    assert!((s.trimmed - 9.0).abs() < 1e-6 && s.faster < 0.1, "{s:?}");
    let _ = app.event(Event::Popup(Popup::Speed));
    assert!(ui(&app).find("Trim silence").is_ok());
}

#[test]
fn the_whole_menu_shows_in_the_smallest_window() {
    let (mut app, _dir) = playing_app();
    let mut small =
        Simulator::with_size(iced::Settings::default(), [960.0, 600.0], view::root(&app));
    let mut bottom = |label: &str| {
        let found = small.find(label).unwrap();
        let place = found.visible_bounds().expect(label);
        assert!(place.height > 14.0, "{label} is cut off: {place:?}");
        place.y + place.height
    };
    let sync = bottom("Sync");
    let settings = bottom("Settings");
    let server = bottom("Connected");
    assert!(
        sync < settings && settings < server - 30.0,
        "{settings} {server}"
    );
    drop(small);
    // While an ad is marked, the player bar is higher.
    use crate::marking::MarkEvent as M;
    let _ = app.event(Event::Marking(M::Open));
    let _ = app.event(Event::Marking(M::Found(key("1"), Ok(found_spots()))));
    let _ = app.event(Event::Marking(M::Take(0)));
    let mut small =
        Simulator::with_size(iced::Settings::default(), [960.0, 600.0], view::root(&app));
    let settings = small.find("Settings").unwrap();
    let place = settings.visible_bounds().unwrap();
    assert!(place.height > 14.0 && place.y + place.height < 380.0);
}

#[test]
fn the_cross_empties_each_search_box() {
    let (mut app, _dir) = playing_app();
    // Its name is only in its tip, so it is clicked where it should be.
    let cross = |app: &mut App, x: f32, y: f32| {
        let mut ui = ui(app);
        ui.point_at(iced::Point::new(x, y));
        let _ = ui.simulate(iced_test::simulator::click());
        let all: Vec<_> = ui.into_messages().collect();
        for message in all {
            let _ = app.update(message);
        }
    };
    app.session.as_mut().unwrap().search.text = "freight".into();
    let page = app.session.as_ref().unwrap().page.clone();
    cross(&mut app, 216.0, 32.0);
    let s = app.session.as_ref().unwrap();
    assert_eq!((s.search.text.as_str(), &s.page), ("", &page));

    let _ = app.event(Event::Open(Page::Discover));
    app.session.as_mut().unwrap().results = Some(Vec::new());
    let _ = app.event(Event::Query("freight".into()));
    let _ = app.event(Event::ClearQuery);
    let s = app.session.as_ref().unwrap();
    assert!(s.query.is_empty() && s.results.is_none());
    let _ = app.event(Event::Filter("freight".into()));
    let _ = app.event(Event::ClearFilter);
    assert!(app.session.as_ref().unwrap().filter.is_empty());
}

fn cut(n: usize, held: bool) -> minuspod_core::Cut {
    minuspod_core::Cut {
        key: key("1"),
        title: format!("Episode {n}"),
        podcast: "Night Freight".into(),
        start: 100.0 * n as f64,
        end: 100.0 * n as f64 + 30.0,
        duration: Some(1000.0),
        sponsor: "Acme".into(),
        reason: "Reads a code".into(),
        held: if held {
            "Not sure".into()
        } else {
            String::new()
        },
        confidence: Some(0.62),
        decided: None,
        original: true,
        settled: false,
        pattern: None,
    }
}

#[test]
fn cuts_are_looked_over_one_after_the_other() {
    use crate::review::ReviewEvent as R;
    use minuspod_core::{CutPage, Segment};
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Review));
    let page = CutPage {
        cuts: vec![cut(1, true), cut(2, true), cut(3, true)],
        total: 3,
        waiting: 3,
        more: false,
    };
    // Late answers to an earlier question do not count.
    let _ = app.event(Event::Review(R::Got(0, Ok(page.clone()))));
    assert!(ui(&app).find("Loading").is_ok());
    let _ = app.event(Event::Review(R::Got(1, Ok(page))));
    let words = vec![Segment {
        start: 105.0,
        end: 109.0,
        text: "Use code FREIGHT".into(),
    }];
    let _ = app.event(Event::Review(R::Words(key("1"), Ok(words))));
    assert!(ui(&app).find("Sponsor: Acme").is_ok());

    let ends = |app: &App| app.session.as_ref().unwrap().review.ends;
    let _ = app.event(Event::Review(R::Move(true, 110.0)));
    assert_eq!(ends(&app), (110.0, 130.0));
    // The ends never cross, and stay in the part that is shown.
    let _ = app.event(Event::Review(R::Move(true, 500.0)));
    assert_eq!(ends(&app), (129.0, 130.0));
    let _ = app.event(Event::Review(R::Move(false, 5000.0)));
    assert_eq!(ends(&app), (129.0, 145.0));

    click(&mut app, "Yes, cut it");
    let _ = app.event(Event::Review(R::Decided(cut(1, true), true, Ok(()))));
    let r = &app.session.as_ref().unwrap().review;
    assert_eq!((r.waiting, r.open), (2, Some(0)));
    assert_eq!(r.cut(), Some(&cut(2, true)));
    assert_eq!(r.ends, (200.0, 230.0));

    // The third is opened while the server still works on the second.
    click(&mut app, "Not an ad");
    click(&mut app, "Episode 3");
    let _ = app.event(Event::Review(R::Decided(cut(2, true), false, Ok(()))));
    let r = &app.session.as_ref().unwrap().review;
    assert_eq!(r.cut(), Some(&cut(3, true)));
    let _ = app.event(Event::Review(R::Decided(cut(3, true), false, Ok(()))));
    assert!(ui(&app).find("Nothing waits for you").is_ok());

    click(&mut app, "Cut");
    let gone = Err(Error::NotFound("detections".into()));
    let _ = app.event(Event::Review(R::Got(2, gone)));
    assert!(ui(&app).find("Cut review does not work here").is_ok());
}

#[test]
fn the_sleep_timer_counts_episodes() {
    use crate::playback::Sleep;
    let (mut app, _dir) = narrated_app();
    let _ = app.control(Control::Play);
    let _ = app.event(Event::Queue(key("2"), Place::Last));
    let _ = app.event(Event::Popup(Popup::Sleep));
    click(&mut app, "2 episodes");
    assert_eq!(app.sleep, Some(Sleep::Episodes(2)));
    let ended = State {
        ended: true,
        ..report(&app, 1000.0, false)
    };
    let _ = app.heard(ended);
    assert_eq!(app.sleep, Some(Sleep::Episodes(1)));
    assert_eq!(now(&app).key, key("2"));
}

#[test]
fn stars_and_playlists_are_shared_soon() {
    use crate::sync::{State as Syncing, SyncEvent};
    let (mut app, _dir) = app();
    let server = "http://minuspod.test:8000";
    // A service that keeps such things has answered before.
    let _ = app.event(Event::Sync(SyncEvent::Finished(Ok(Some(vec![])))));
    let s = app.session.as_mut().unwrap();
    assert_eq!(s.sync.state, Syncing::Done);
    assert!(!s.sync.wanted);
    let star = Event::SetMark(key("1"), Mark::Starred, true);
    let _ = app.update(Message::Ui(star));
    let kept = app.store.as_ref().unwrap().has_unsynced(server).unwrap();
    // Without a service that keeps stars there is nobody to tell.
    assert_eq!(app.session.as_ref().unwrap().sync.wanted, kept);

    // What another device added shows without opening the page again.
    let _ = app.event(Event::Open(Page::Playlists));
    let list = minuspod_core::Playlist {
        name: "From the phone".into(),
        ..Default::default()
    };
    let db = app.store.as_ref().unwrap();
    db.save_playlist(server, &list).unwrap();
    db.set_mark(server, &key("2"), Mark::Starred, true).unwrap();
    assert!(ui(&app).find("From the phone").is_err());
    let _ = app.event(Event::Sync(SyncEvent::Finished(Ok(Some(vec![])))));
    assert!(ui(&app).find("From the phone").is_ok());
    assert_eq!(app.session.as_ref().unwrap().starred.len(), 2);
}

#[test]
fn a_missed_ad_is_marked_and_cut() {
    use crate::review::ReviewEvent as R;
    let (mut app, _dir) = app();
    let send = |app: &mut App, e| {
        let _ = app.event(Event::Review(e));
    };
    let review = |app: &App| {
        let r = &app.session.as_ref().unwrap().review;
        (r.ends, r.missed.is_some())
    };
    send(&mut app, R::Miss(key("1"), 90.0));
    let mut found = cut(1, false);
    found.sponsor.clear();
    // An answer about another episode comes too late.
    send(&mut app, R::Located(key("2"), Ok(cut(2, false))));
    assert!(
        ui(&app)
            .find("Looking for the place in the original")
            .is_ok()
    );
    send(&mut app, R::Located(key("1"), Ok(found)));
    send(&mut app, R::Move(true, 20.0));
    assert_eq!(review(&app).0, (85.0, 130.0));
    click(&mut app, "Show earlier");
    send(&mut app, R::Move(true, 20.0));
    assert_eq!(review(&app).0, (25.0, 130.0));

    // Without a sponsor nothing is sent.
    click(&mut app, "Only mark it");
    send(&mut app, R::Sponsor("Acme".into()));
    assert!(ui(&app).find("Mark and cut it now").is_ok());
    let failed = Err(Error::TooShort);
    send(&mut app, R::Marked(key("1"), true, failed, Ok(())));
    assert!(review(&app).1);
    send(&mut app, R::Marked(key("1"), true, Ok(()), Ok(())));
    assert!(!review(&app).1);
    let back = Page::Podcast("night-freight".into());
    assert_eq!(app.session.as_ref().unwrap().page, back);
}

fn spot(start: f64, end: f64, sponsor: &str) -> minuspod_core::Spot {
    let sponsor = sponsor.into();
    minuspod_core::Spot {
        start,
        end,
        sponsor,
    }
}

fn marks_of(app: &App) -> Vec<minuspod_core::Spot> {
    let m = app.session.as_ref().unwrap().marking.as_ref();
    m.unwrap().marks.clone()
}

/// Two stretches that may be ads, and two sentences.
fn found_spots() -> minuspod_core::Spots {
    minuspod_core::Spots {
        all: vec![spot(200.0, 260.0, "Acme"), spot(700.0, 740.0, "")],
        starts: vec![95.0, 400.0],
        ends: vec![126.0, 460.0],
    }
}

#[test]
fn missed_ads_are_marked_on_the_waveform_and_cut_at_once() {
    use crate::marking::MarkEvent as M;
    let (mut app, _dir) = playing_app();
    let send = |app: &mut App, e| {
        let _ = app.event(Event::Marking(e));
    };
    let marks = |app: &App| {
        let m = app.session.as_ref().unwrap().marking.as_ref().unwrap();
        let ends: Vec<_> = m.marks.iter().map(|s| (s.start, s.end)).collect();
        (ends, m.chosen, m.offers().count())
    };
    send(&mut app, M::Open);
    assert!(
        ui(&app)
            .find("Looking for stretches that sound like ads")
            .is_ok()
    );
    // An answer about another episode comes too late.
    send(&mut app, M::Found(key("2"), Ok(found_spots())));
    assert_eq!(marks(&app).2, 0);
    send(&mut app, M::Found(key("1"), Ok(found_spots())));
    assert_eq!(marks(&app), (vec![], None, 2));

    // Where the player is, from the start of the sentence.
    click(&mut app, "Mark here");
    assert_eq!(marks(&app), (vec![(95.0, 126.0)], Some(0), 2));
    send(&mut app, M::Take(0));
    assert_eq!(marks(&app).0, [(95.0, 126.0), (200.0, 260.0)]);
    assert_eq!((marks(&app).1, marks(&app).2), (Some(1), 1));
    // A sentence that is near holds the end. Marks do not run into each other.
    send(&mut app, M::Drag(0, false, 150.0));
    send(&mut app, M::Drop(0, false, 30.0));
    assert_eq!(marks(&app).0[0], (95.0, 126.0));
    send(&mut app, M::Drag(0, false, 500.0));
    assert_eq!(marks(&app).0[0], (95.0, 200.0));
    click(&mut app, "+");
    assert_eq!(marks(&app).0[0].0, 95.5);

    // Nothing is sent before every sponsor has a name.
    click(&mut app, "Cut 2 ads");
    assert!(
        app.notice
            .as_ref()
            .unwrap()
            .text
            .starts_with("Name the sponsor")
    );
    send(&mut app, M::Sponsor("Rope".into()));
    click(&mut app, "Cut 2 ads");
    assert!(ui(&app).find("Telling the server").is_ok());
    let ads = marks_of(&app);
    let told = |r| M::Told(key("1"), ads.clone(), 1000.0, r);
    send(&mut app, told(Err(Error::TooShort)));
    assert_eq!(marks(&app).0.len(), 2);
    send(&mut app, told(Ok(None)));
    assert!(app.session.as_ref().unwrap().marking.is_none());
    let said = "2 ads noted. The server is cutting the episode again.";
    assert_eq!(app.notice.as_ref().unwrap().text, said);

    // The one on this PC stays as it is. What plays from the server goes over to the new audio.
    let gone = || M::Gone(key("1"), vec![spot(20.0, 50.0, "Rope")], 1000.0, Ok(970.0));
    send(&mut app, gone());
    assert_eq!(now(&app).position, 100.0);
    let s = app.session.as_mut().unwrap();
    s.downloads.clear();
    s.now.as_mut().unwrap().local = false;
    let playing = now(&app).playing;
    let _ = app.control(Control::Pause);
    assert!(playing);
    send(&mut app, gone());
    assert_eq!((now(&app).position, now(&app).duration), (70.0, 970.0));
    assert!(!now(&app).playing);
}

#[test]
fn the_edges_are_heard_and_the_player_goes_back() {
    use crate::marking::MarkEvent as M;
    let (mut app, _dir) = playing_app();
    let _ = app.control(Control::Pause);
    let paused = report(&app, 100.0, false);
    let _ = app.heard(paused);
    let _ = app.event(Event::Marking(M::Open));
    let _ = app.event(Event::Marking(M::Found(key("1"), Ok(found_spots()))));
    let _ = app.event(Event::Marking(M::Take(0)));
    let hear = |app: &mut App, at| {
        let state = report(app, at, true);
        let _ = app.heard(state);
        app.follow_hearing();
        now(app).position
    };
    click(&mut app, "Hear the edges");
    assert_eq!(now(&app).position, 196.0);
    assert_eq!(hear(&mut app, 198.0), 198.0);
    // Then what comes after the ad.
    assert_eq!(hear(&mut app, 200.0), 260.0);
    assert_eq!(hear(&mut app, 262.0), 262.0);
    assert_eq!(hear(&mut app, 264.0), 100.0);
    assert!(!now(&app).playing);
    assert!(ui(&app).find("Hear the edges").is_ok());
    // Whoever takes over the player stays where they are.
    click(&mut app, "Hear the edges");
    let _ = app.event(Event::Control(Control::SeekTo(500.0)));
    assert_eq!(hear(&mut app, 501.0), 501.0);
    // Escape leaves it.
    let _ = app.key(&iced::keyboard::Key::Named(
        iced::keyboard::key::Named::Escape,
    ));
    assert!(app.session.as_ref().unwrap().marking.is_none());
}

#[test]
fn marks_are_dragged_with_the_mouse() {
    use crate::marking::MarkEvent as M;
    use iced::{Point, mouse};
    let (mut app, _dir) = playing_app();
    let _ = app.event(Event::Marking(M::Open));
    let _ = app.event(Event::Marking(M::Found(key("1"), Ok(found_spots()))));
    // The bar starts after the time and ends before the time that is left.
    let (left, right) = (20.0 + 56.0 + 12.0, 1280.0 - 20.0 - 64.0 - 12.0);
    let x = |time: f32| left + (right - left) * time / 1000.0;
    let y = 820.0 - 126.0 + 25.0;
    let drag_at = |app: &mut App, (from, to): (f32, f32), y: f32| {
        let mut ui = ui(app);
        ui.point_at(Point::new(from, y));
        let _ = ui.simulate([iced::Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        ui.point_at(Point::new(to, y));
        let _ = ui.simulate([
            iced::Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(to, y),
            }),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
        let messages: Vec<_> = ui.into_messages().collect();
        for m in messages {
            let _ = app.update(m);
        }
    };
    let marks = |app: &App| {
        app.session
            .as_ref()
            .unwrap()
            .marking
            .as_ref()
            .unwrap()
            .marks
            .clone()
    };
    let drag = |app: &mut App, from: f32, to: f32| drag_at(app, (from, to), y);
    // A click on an outline takes it.
    drag(&mut app, x(720.0), x(720.0));
    assert_eq!(marks(&app), [spot(700.0, 740.0, "")]);
    // Then its surroundings show above the bar, and its ends are moved there.
    let view = |app: &App| {
        let m = app.session.as_ref().unwrap().marking.as_ref();
        m.unwrap().close.as_ref().unwrap().view
    };
    let (from, to) = view(&app);
    assert_eq!((from, to), (688.0, 752.0));
    let near = |t: f64| left + (right - left) * ((t - from) / (to - from)) as f32;
    let above = 820.0 - 126.0 - 95.0 + 40.0;
    drag_at(&mut app, (near(740.0) + 3.0, near(745.0)), above);
    let end = marks(&app)[0].end;
    assert!((end - 745.0).abs() < 0.3, "{end}");
    assert_eq!(view(&app), (from, to));
    // At the border it goes on from there.
    drag_at(&mut app, (near(end) + 3.0, right + 50.0), above);
    assert_eq!(marks(&app)[0].end, 752.0);
    assert!(view(&app).1 > 760.0);
    // The sound of another part comes too late.
    let late = M::Near(key("1"), (from, to), Ok(None));
    let _ = app.event(Event::Marking(late));
    assert!(view(&app).1 > 760.0);
    // Elsewhere the bar works as always.
    drag(&mut app, x(500.0), x(500.0));
    assert!((now(&app).position - 500.0).abs() < 2.0);
    assert_eq!(marks(&app).len(), 1);
}

#[test]
fn the_server_is_told_what_to_do_next() {
    use minuspod_core::Checked;
    let (mut app, _dir) = app();
    click(&mut app, "Check for episodes");
    assert!(ui(&app).find("Checking").is_ok());
    let found = Checked { new: 2, failed: 1 };
    let _ = app.event(Event::Checked(Ok(found)));
    let said = "Found 2 new episodes. The server could not read 1 podcast.";
    assert_eq!(app.notice.as_ref().unwrap().text, said);
    assert!(ui(&app).find("Check for episodes").is_ok());

    let _ = app.event(Event::Popup(Popup::Episode(key("1"))));
    click(&mut app, "Redo the cuts");
    click(&mut app, "Look for ads again");
    let s = app.session.as_ref().unwrap();
    assert!(s.popup.is_none() && s.episodes[0].is_busy());
}

use crate::server::{Input, Place as In, ServerEvent as SE, What, area_of, key as address};
use minuspod_core::admin::{self, FieldKind, PartKind};
use serde_json::Value;

/// A row with something in every column.
fn sample(p: &admin::Part) -> Value {
    let mut row = json!({ "id": 7, "isActive": true });
    let keys = p.columns.iter().map(|c| c.key.as_str());
    for k in keys.filter(|k| !k.contains('.')) {
        row[k] = json!("2026-12-01T10:20:30Z");
    }
    row
}

/// Opens a page and gives it answers, from the server at SUBCAST_LIVE if there is one.
fn open_server(app: &mut App, a: usize, t: usize) {
    let live = std::env::var("SUBCAST_LIVE").ok().map(|url| {
        assert!(url.starts_with("http://127.0.0.1:"), "only a test server");
        let token = std::env::var("SUBCAST_LIVE_TOKEN").unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        (rt, Client::new(&url, Token::new(&token)).unwrap())
    });
    let _ = app.event(Event::Open(Page::Server(a, t)));
    let tab = &admin::areas()[a].tabs[t];
    for (i, p) in tab.parts.iter().enumerate() {
        let s = app.session.as_mut().unwrap();
        let mut asks: Vec<_> = s.server.ask((a, t, i)).into_iter().collect();
        asks.extend(s.server.episodes());
        asks.extend(p.fields.iter().filter_map(|f| s.server.suggestions(f)));
        for ask in asks {
            let answer = match &live {
                Some((rt, client)) => rt.block_on(client.ask(&ask)),
                None if p.kind == PartKind::Table => {
                    let rows = json!([sample(p)]);
                    let mut keys: Vec<_> = p.at.split('.').filter(|k| !k.is_empty()).collect();
                    keys.reverse();
                    Ok(keys.into_iter().fold(rows, |v, k| json!({ k: v })))
                }
                None => Ok(json!({})),
            };
            let s = app.session.as_mut().unwrap();
            s.server.answers.insert(address(&ask), answer);
        }
    }
    app.prepare_forms();
}

/// All pages about the server, split so that the parts run at the same time.
fn server_pages(third: usize) {
    let (mut app, _dir) = app();
    let s = app.session.as_mut().unwrap();
    s.server.slug = "night-freight".into();
    s.server.episode = "000000000001".into();
    for (a, area) in admin::areas().iter().enumerate() {
        if a % 3 != third {
            continue;
        }
        for (t, tab) in area.tabs.iter().enumerate() {
            open_server(&mut app, a, t);
            let mut page = Simulator::with_size(
                iced::Settings::default(),
                [1280.0, 1500.0],
                view::root(&app),
            );
            assert!(
                page.find(tab.name.as_str()).is_ok(),
                "{} {}",
                area.id,
                tab.name
            );
            if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
                let name = format!("server-{a:02}-{}-{t}", area.id);
                let picture = page.snapshot(&theme::theme(&app)).unwrap();
                assert!(
                    picture
                        .matches_image(PathBuf::from(dir).join(name))
                        .unwrap()
                );
            }
        }
    }
}

#[test]
fn server_pages_render_1() {
    server_pages(0);
}

#[test]
fn server_pages_render_2() {
    server_pages(1);
}

#[test]
fn server_pages_render_3() {
    server_pages(2);
}

/// The first part of the server's pages that fits.
fn find_part(want: impl Fn(&admin::Part) -> bool) -> (usize, usize, usize) {
    let areas = admin::areas().iter().enumerate();
    areas
        .flat_map(|(a, area)| {
            let tabs = area.tabs.iter().enumerate();
            tabs.flat_map(move |(t, tab)| (0..tab.parts.len()).map(move |i| (a, t, i)))
        })
        .find(|at| want(&admin::areas()[at.0].tabs[at.1].parts[at.2]))
        .unwrap()
}

#[test]
fn a_server_setting_is_only_saved_after_a_change() {
    let (mut app, _dir) = app();
    let at = find_part(|p| {
        p.kind == PartKind::Form && p.fields.iter().any(|f| f.kind == FieldKind::Switch)
    });
    app.session.as_mut().unwrap().server.slug = "night-freight".into();
    open_server(&mut app, at.0, at.1);
    let p = &admin::areas()[at.0].tabs[at.1].parts[at.2];
    let f = p
        .fields
        .iter()
        .find(|f| f.kind == FieldKind::Switch)
        .unwrap();
    let _ = app.server(SE::Save(at));
    assert!(app.session.as_ref().unwrap().server.busy.is_empty());
    let now = app.session.as_ref().unwrap().server.answer(at);
    let now = f.value(now.unwrap().as_ref().unwrap());
    let new = json!(!now.and_then(Value::as_bool).unwrap_or_default());
    let _ = app.server(SE::Pick(In::Form(at), &f.key, new));
    assert!(ui(&app).find("Discard changes").is_ok());
    let _ = app.server(SE::Save(at));
    assert_eq!(app.session.as_ref().unwrap().server.busy.len(), 1);
}

#[test]
fn a_dangerous_action_on_the_server_can_be_taken_back() {
    let (mut app, _dir) = app();
    let at = find_part(|p| p.actions.iter().any(|a| a.danger && a.fields.is_empty()));
    let p = &admin::areas()[at.0].tabs[at.1].parts[at.2];
    let i = p
        .actions
        .iter()
        .position(|a| a.danger && a.fields.is_empty());
    let go = SE::Do(
        at,
        What::Act(i.unwrap()),
        Some((0, Box::new(json!({ "id": 7 })))),
    );
    let state = |app: &App| {
        let server = &app.session.as_ref().unwrap().server;
        (server.waiting.is_some(), server.busy.len())
    };
    let _ = app.server(go.clone());
    assert_eq!(state(&app), (true, 0));
    click(&mut app, "Undo");
    assert_eq!(state(&app), (false, 0));
    // Without that, it happens when the time is over, and an old timer does nothing.
    let _ = app.server(go);
    let id = app
        .session
        .as_ref()
        .unwrap()
        .server
        .waiting
        .as_ref()
        .unwrap()
        .0;
    let _ = app.server(SE::Now(id - 1));
    assert_eq!(state(&app), (true, 0));
    let _ = app.server(SE::Now(id));
    assert_eq!(state(&app), (false, 1));
}

#[test]
fn server_settings_are_found_from_the_settings_page() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Settings));
    click(&mut app, "Your MinusPod server");
    let _ = app.server(SE::Find("webhook".into()));
    let spot = admin::find("webhook").remove(0);
    click(&mut app, &spot.name);
    let page = &app.session.as_ref().unwrap().page;
    assert_eq!(*page, Page::Server(spot.area, spot.tab));
}

#[test]
fn request_headers_are_shown_by_name_and_only_if_the_server_has_them() {
    let (mut app, _dir) = app();
    let at = find_part(|p| p.write == "PUT settings/providers/ollama");
    open_server(&mut app, at.0, at.1);
    let ask = app.session.as_ref().unwrap().server.ask(at).unwrap();
    let told = |app: &mut App, answer: Value| {
        let s = app.session.as_mut().unwrap();
        s.server.forms.clear();
        s.server.answers.insert(address(&ask), Ok(answer));
        app.prepare_forms();
    };
    let old = json!({ "openai": { "configured": true }, "ollama": { "configured": false } });
    told(&mut app, old);
    assert!(ui(&app).find("Request headers").is_err() && ui(&app).find("Ollama").is_err());
    let names = json!({ "headerNames": ["X-Gateway-Id", "X-Gateway-Key"] });
    told(
        &mut app,
        json!({ "anthropic": { "configured": true, "headerNames": [] }, "ollama": names }),
    );
    assert!(ui(&app).find("Ollama").is_ok());
    shot_sync(&app, "headers");
    let s = app.session.as_ref().unwrap();
    let Some(Input::Long(text)) = s.server.forms[&at].get("headers") else {
        panic!("no box for them");
    };
    assert_eq!(text.text().trim(), "X-Gateway-Id\nX-Gateway-Key");
}

#[test]
fn the_menus_lead_to_the_server_pages() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Popup(Popup::Podcast("night-freight".into())));
    click(&mut app, "Server settings");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.page, Page::Server(area_of("podcast"), 0));
    assert_eq!(s.server.slug, "night-freight");
    let _ = app.event(Event::Popup(Popup::Episode(key("1"))));
    click(&mut app, "Server tools");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.page, Page::Server(area_of("episode"), 0));
    assert_eq!(s.server.episode, "1");
}

#[test]
fn technical_details_stay_folded_until_asked_for() {
    let (mut app, _dir) = app();
    let at = find_part(|p| p.read == "system/status" && p.only.is_empty());
    open_server(&mut app, at.0, at.1);
    let s = app.session.as_mut().unwrap();
    let ask = s.server.ask(at).unwrap();
    let answer = json!({
        "stats": { "totalTimeSaved": 148320.0, "totalLlmCost": 6.84 },
        "episodes": { "total": 318, "byStatus": { "failed": 1, "pending": 2 } },
        "podping": { "listenerEnabled": false },
        "database": { "journalMode": "wal" },
    });
    s.server.answers.insert(address(&ask), Ok(answer));
    for text in ["41 h 12 min", "1 failed, 2 waiting", "$6.84", "Podping"] {
        assert!(ui(&app).find(text).is_ok(), "{text}");
    }
    assert!(ui(&app).find("Journal mode").is_err());
    click(&mut app, "Technical details");
    assert!(ui(&app).find("Journal mode").is_ok());
    // Another page starts folded.
    let _ = app.event(Event::Open(Page::Server(at.0, at.1 + 1)));
    let _ = app.event(Event::Open(Page::Server(at.0, at.1)));
    assert!(ui(&app).find("Journal mode").is_err());
}

#[test]
fn the_mouse_goes_back_through_the_pages() {
    let (mut app, _dir) = app();
    let at = |app: &App| app.session.as_ref().unwrap().page.clone();
    let start = Page::Podcasts;
    let _ = app.event(Event::Open(start.clone()));
    app.session.as_mut().unwrap().trail.clear();
    let slug = app.session.as_ref().unwrap().feeds[0].slug.clone();
    let podcast = Page::Podcast(slug);
    let episode = Page::Episode(key("1"));
    for page in [Page::NewReleases, podcast.clone(), episode.clone()] {
        let _ = app.event(Event::Open(page));
    }
    // An open menu goes first.
    let _ = app.event(Event::Popup(Popup::Sleep));
    let _ = app.event(Event::Back);
    assert!(app.session.as_ref().unwrap().popup.is_none());
    assert_eq!(at(&app), episode);
    let _ = app.event(Event::Back);
    assert_eq!(at(&app), podcast);
    // An arrow on the page counts as going back too.
    let _ = app.event(Event::Open(Page::NewReleases));
    let _ = app.event(Event::Back);
    assert_eq!(at(&app), start);
    let _ = app.event(Event::Back);
    assert_eq!(at(&app), start);
    // A podcast that was removed meanwhile is left out.
    let _ = app.event(Event::Open(podcast));
    let _ = app.event(Event::Open(Page::Stats));
    let s = app.session.as_mut().unwrap();
    s.feeds.clear();
    s.feeds_known = true;
    let _ = app.event(Event::Back);
    assert_eq!(at(&app), start);
}

#[test]
fn every_library_has_its_licence() {
    let book = &crate::licences::BOOK;
    let own = include_str!("../../../LICENSE.md").replace("\r\n", "\n");
    assert_eq!(book.libraries[0].name, "SubCast");
    assert_eq!(book.texts[book.libraries[0].texts[0]], own.trim_end());
    for library in &book.libraries {
        assert!(!library.texts.is_empty(), "{}", library.name);
        assert!(library.texts.iter().all(|i| *i < book.texts.len()));
    }
    // Run tools/licences.py when this fails.
    let lock = include_str!("../../../Cargo.lock").replace("\r\n", "\n");
    for library in book.libraries.iter().filter(|l| !l.version.is_empty()) {
        let entry = format!(
            "name = \"{}\"\nversion = \"{}\"\n",
            library.name, library.version
        );
        assert!(lock.contains(&entry), "{} is out of date", library.name);
    }
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Licences));
    let mut ui = ui(&app);
    let name = &book.libraries[3].name;
    ui.click(name.as_str()).unwrap();
    let opened = ui
        .into_messages()
        .any(|m| matches!(m, Message::Ui(Event::Open(Page::Licence(3)))));
    assert!(opened);
}

#[test]
#[ignore = "draws pictures"]
fn licences_are_drawn() {
    let (mut app, _dir) = app();
    let dir = PathBuf::from(std::env::var_os("SUBCAST_SHOTS").unwrap());
    for (page, name) in [
        (Page::Licences, "licences"),
        (Page::Licence(0), "licence"),
        (Page::Settings, "settings"),
    ] {
        let _ = app.event(Event::Open(page));
        let picture = ui(&app).snapshot(&theme::theme(&app)).unwrap();
        assert!(picture.matches_image(dir.join(name)).unwrap());
    }
}

/// Keeps a picture if SUBCAST_SHOTS names a folder.
fn keep(app: &App, name: &str) {
    let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
    if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
        assert!(
            picture
                .matches_image(PathBuf::from(dir).join(name))
                .unwrap()
        );
    }
}

fn fact(name: &str, text: &str, warns: bool) -> minuspod_core::Fact {
    minuspod_core::Fact {
        name: name.into(),
        text: text.into(),
        warns,
    }
}

#[test]
fn an_episode_shows_what_the_server_did() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Episode(key("1"))));
    let episode = app.session.as_ref().unwrap().episodes[0].clone();
    let found = |start: f64, fate: &str, cut| minuspod_core::FoundAd {
        start,
        end: start + 60.0,
        fate: fate.into(),
        cut,
        text: "Sponsor, Acme, 95% sure. The host reads an ad for anvils".into(),
    };
    let run = |number, title: &str, failed| minuspod_core::Run {
        number,
        id: None,
        title: title.into(),
        failed,
        facts: vec![
            fact("Took", "8 min 28 s", false),
            fact(
                "AI cost",
                "$0.12, 1,234,567 tokens sent and 890 received",
                false,
            ),
        ],
        has_log: !failed,
    };
    let details = Details {
        transcript: "Good evening".into(),
        server: vec![
            fact(
                "Not fully checked",
                "2 of 9 parts could not be checked",
                true,
            ),
            fact("Transcript", "Made from the audio", false),
        ],
        found: vec![
            found(60.0, "Cut out", true),
            found(900.0, "Not an ad", false),
        ],
        runs: vec![
            run(2, "2026-12-25 05:00, Completed", false),
            run(1, "2026-12-24 05:00, Failed", true),
        ],
        has_original_words: true,
        ..Details::default()
    };
    let _ = app.event(Event::EpisodeDetails(key("1"), Ok((episode, details))));
    assert!(ui(&app).find("Made from the audio").is_ok());
    assert!(ui(&app).find("8 min 28 s").is_err());
    click(&mut app, "Show ads and processing history");
    assert!(ui(&app).find("Not an ad").is_ok() && ui(&app).find("8 min 28 s").is_ok());
    click(&mut app, "Show log");
    assert!(ui(&app).find("Loading the log").is_ok());
    let line = |level: &str, text: &str| json!({ "ts": "2026-12-25T05:00:00Z", "level": level, "msg": text });
    let log = json!({ "lines": [line("INFO", "Downloaded"), line("WARNING", "Slow answer")], "truncated": false });
    let log: minuspod_core::RunLog = serde_json::from_value(log).unwrap();
    // The answer for another run or episode is not this one's.
    let late = WorkEvent::Log(key("1"), (1, None), Ok(log.clone()));
    let _ = app.event(Event::Work(late));
    assert!(ui(&app).find("Loading the log").is_ok());
    let _ = app.event(Event::Work(WorkEvent::Log(key("1"), (2, None), Ok(log))));
    assert!(ui(&app).find("Downloaded").is_ok());
    keep(&app, "work");
    click(&mut app, "Only warnings and errors");
    assert!(ui(&app).find("Downloaded").is_err() && ui(&app).find("Slow answer").is_ok());
    click(&mut app, "Hide log");
    assert!(ui(&app).find("Slow answer").is_err());
    let _ = app.event(Event::Work(WorkEvent::Original));
    let words = vec![minuspod_core::Segment {
        start: 65.0,
        end: 66.0,
        text: "Buy anvils".into(),
    }];
    let _ = app.event(Event::Work(WorkEvent::OriginalWords(key("1"), Ok(words))));
    assert!(ui(&app).find("1:05   Buy anvils").is_ok());
}

#[test]
fn only_the_log_of_the_chosen_run_unfolds() {
    use crate::work_view::WorkEvent;
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Episode(key("1"))));
    // A stream and the full run after it have the same number.
    let run = |id| minuspod_core::Run {
        number: 1,
        id: Some(id),
        has_log: true,
        ..Default::default()
    };
    let details = Details {
        runs: vec![run(8), run(7)],
        ..Details::default()
    };
    let episode = app.session.as_ref().unwrap().episodes[0].clone();
    let _ = app.event(Event::EpisodeDetails(key("1"), Ok((episode, details))));
    let _ = app.event(Event::Work(WorkEvent::Unfold));
    let _ = app.event(Event::Work(WorkEvent::ShowLog((1, Some(8)))));
    // With both unfolded there would be no "Show log" left.
    assert!(ui(&app).find("Hide log").is_ok() && ui(&app).find("Show log").is_ok());
}

#[test]
fn a_podcast_shows_how_the_server_follows_it() {
    let (mut app, _dir) = app();
    let _ = app.event(Event::Open(Page::Podcast("night-freight".into())));
    let show = Details {
        description: "Freight at night".into(),
        server: vec![
            fact("Checks", "Failed 3× in a row", true),
            fact("Next check", "2026-12-26 12:00", false),
        ],
        ad_places: vec![9, 0, 1, 0, 0, 4, 6, 0, 0, 2],
        ..Details::default()
    };
    let show = ShowDetails {
        show,
        ..Default::default()
    };
    let _ = app.event(Event::ShowDetails("night-freight".into(), Ok(show)));
    click(&mut app, "About this show");
    for text in [
        "Failed 3× in a row",
        "Where its ads start",
        "At most 9 ads in one part",
    ] {
        assert!(ui(&app).find(text).is_ok(), "{text}");
    }
    keep(&app, "follows");
}

#[tokio::test]
async fn a_new_version_is_offered_on_the_main_screen() {
    let site = wiremock::MockServer::start().await;
    let file = format!(
        "{}/GarmonBz/SubCast/releases/download/v9.0.0/SubCast.exe",
        site.uri()
    );
    let asset = json!({ "name": "SubCast.exe", "size": 12_000_000, "digest": "sha256:00", "browser_download_url": file });
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(json!({ "tag_name": "v9.0.0", "assets": [asset] })),
        )
        .mount(&site)
        .await;
    let updates = minuspod_core::Updates::at(&site.uri(), &site.uri()).unwrap();
    let found = updates
        .look(minuspod_core::UpdateKind::WindowsProgram)
        .await;

    let (mut app, _dir) = app();
    app.session.as_mut().unwrap().page = Page::Podcasts;
    assert!(ui(&app).find("Update").is_err());
    // Being offline is nothing to tell.
    let lost = Error::Network(String::new());
    let _ = app.update(Message::Update(UpdateEvent::Found(Err(lost))));
    assert!(app.notice.is_none());
    let _ = app.update(Message::Update(UpdateEvent::Found(found)));
    assert!(ui(&app).find("SubCast 9.0.0 is here").is_ok());
    keep(&app, "update");
    click(&mut app, "Update");
    let _ = app.update(Message::Update(UpdateEvent::Progress(6_000_000)));
    assert!(ui(&app).find("Downloading").is_ok());
    keep(&app, "updating");
    // A failure says so and offers it again.
    let _ = app.update(Message::Update(UpdateEvent::Here(Err(Error::BadUpdate))));
    assert!(app.notice.as_ref().is_some_and(|n| n.problem));
    assert!(ui(&app).find("Update").is_ok());
}

/// A cover of one colour with a dark circle on it.
/// A record in the second colour.
fn painted(color: [u8; 3], second: [u8; 3]) -> image::Handle {
    let pixels = (0..336 * 336).flat_map(|i| {
        let (x, y) = ((i % 336) as f32 - 220.0, (i / 336) as f32 - 140.0);
        let far = (x * x + y * y).sqrt();
        let [r, g, b] = match far {
            ..38.0 => [233, 220, 200],
            38.0..95.0 => second,
            _ => color,
        };
        [r, g, b, 255]
    });
    image::Handle::from_rgba(336, 336, pixels.collect::<Vec<u8>>())
}

/// Set SUBCAST_SHOTS to a folder to keep the pictures, and SUBCAST_SOUND to an MP3 file to see
/// how that sounds.
#[test]
fn covers_and_sound_shape_the_dark_pages() {
    covers_and_sound(false);
}

#[test]
fn covers_and_sound_shape_the_light_pages() {
    covers_and_sound(true);
}

/// On the waveform of the player bar.
const HOVER: [f32; 2] = [560.0, 718.0];

fn covers_and_sound(light: bool) {
    let (mut app, _dir) = playing_app();
    let wave = match std::env::var_os("SUBCAST_SOUND") {
        Some(path) => {
            let own = EpisodeKey {
                slug: FILES.into(),
                episode_id: "1".into(),
            };
            let (client, store) = (
                Client::new("minuspod.test", None).unwrap(),
                app.store.clone(),
            );
            let run = tokio::runtime::Runtime::new().unwrap();
            let file = Some(PathBuf::from(path));
            let all = minuspod_core::wave(&client, store.as_ref().unwrap(), &own, file, None, true);
            run.block_on(all).unwrap().expect("a sound")
        }
        None => Wave {
            length: 2811.0,
            peaks: (0..2400_u32).map(|i| (i * i % 251) as u8).collect(),
            bodies: (0..2400_u32).map(|i| (i * i % 251 / 2) as u8).collect(),
        },
    };
    let s = app.session.as_mut().unwrap();
    for (e, length) in s.episodes.iter_mut().zip([2811.0, 3120.0, 2400.0]) {
        e.published = Some("2026-12-24T03:00:00Z".into());
        e.original_duration = Some(length);
        e.new_duration = Some(length);
    }
    let half = |position| Listened {
        position,
        duration: 2811.0,
        finished: false,
    };
    s.listened.insert(key("1"), half(984.0));
    s.listened.insert(key("2"), half(2250.0));
    s.unfinished = vec![key("1"), key("2")];
    let now = s.now.as_mut().unwrap();
    (now.position, now.duration) = (984.0, 2811.0);
    let starts = [
        0.0, 253.0, 300.0, 620.0, 871.0, 1321.0, 1690.0, 2080.0, 2470.0,
    ];
    let chapter = |(i, start_time)| minuspod_core::Chapter {
        title: format!("Part {}", i + 1),
        start_time,
        ..Default::default()
    };
    now.chapters = starts.into_iter().enumerate().map(chapter).collect();
    let shot = |app: &App, name: &str| {
        let picture = ui(app).snapshot(&theme::theme(app)).unwrap();
        if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
            let same = picture.matches_image(PathBuf::from(dir).join(name));
            assert!(same.unwrap(), "{name} changed");
        }
    };
    let feed = || Cover::Feed("night-freight".into());
    let podcast = Page::Podcast("night-freight".into());
    app.session.as_mut().unwrap().page = podcast.clone();
    if !light {
        shot(&app, "sound-unknown");
    }
    for k in ["1", "2"] {
        let _ = app.event(Event::Wave(key(k), Ok(Some(wave.clone()))));
    }
    let colors = [
        ("orange", [214, 102, 0], [20, 150, 142]),
        ("teal", [15, 124, 112], [3, 24, 22]),
        ("yellow", [250, 220, 40], [190, 30, 50]),
        ("grey", [120, 120, 120], [24, 24, 24]),
    ];
    theme::set_light(light);
    let end = if light { "-light" } else { "" };
    for (name, color, second) in colors {
        let _ = app.event(Event::Artwork(feed(), Ok(Some(painted(color, second)))));
        let paint = app.session.as_ref().unwrap().paint(&key("1"));
        assert_eq!(paint == theme::paint(None), name == "grey");
        app.session.as_mut().unwrap().page = podcast.clone();
        shot(&app, &format!("cover-{name}{end}"));
        app.session.as_mut().unwrap().page = Page::Playing;
        shot(&app, &format!("cover-{name}-player{end}"));
    }
    // Some chapters do not play.
    let s = app.session.as_mut().unwrap();
    s.choosing = Some(key("1"));
    let skipped = s.skipped.entry("night-freight".into()).or_default();
    skipped.push("Part 7".into());
    s.now.as_mut().unwrap().plays = (0..9).map(|i| ![1, 3, 6].contains(&i)).collect();
    shot(&app, &format!("choosing{end}"));
    app.session.as_mut().unwrap().choosing = None;
    shot(&app, &format!("chosen{end}"));
    app.session
        .as_mut()
        .unwrap()
        .now
        .as_mut()
        .unwrap()
        .plays
        .clear();

    // Chapters with pictures. The third has none.
    for (i, color) in [
        [30, 90, 200],
        [200, 40, 60],
        [0, 0, 0],
        [240, 190, 40],
        [90, 40, 160],
    ]
    .into_iter()
    .enumerate()
    .filter(|(i, _)| *i != 2)
    {
        let name = format!("{i}.png");
        let picture = painted(color, [235, 235, 235]);
        let s = app.session.as_mut().unwrap();
        s.now.as_mut().unwrap().chapters[i].image = name.clone();
        let _ = app.event(Event::Artwork(
            Cover::Chapter(key("1"), name),
            Ok(Some(picture)),
        ));
    }
    shot(&app, &format!("chapter-pictures{end}"));
    let hover = |app: &App, name: &str, at: [f32; 2]| {
        let mut ui = ui(app);
        ui.point_at(iced::Point::from(at));
        let picture = ui.snapshot(&theme::theme(app)).unwrap();
        if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
            let same = picture.matches_image(PathBuf::from(dir).join(name));
            assert!(same.unwrap(), "{name} changed");
        }
    };
    hover(&app, &format!("chapter-hover{end}"), HOVER);
    app.session.as_mut().unwrap().now.as_mut().unwrap().position = 400.0;
    shot(&app, &format!("chapter-without-picture{end}"));
    let now = app.session.as_mut().unwrap().now.as_mut().unwrap();
    now.position = 984.0;
    now.chapters.iter_mut().for_each(|c| c.image.clear());
    app.session.as_mut().unwrap().page = Page::InProgress;
    shot(&app, &format!("cover-in-progress{end}"));
    // With missed ads being marked.
    use crate::marking::MarkEvent as M;
    app.session.as_mut().unwrap().page = podcast.clone();
    let spots = minuspod_core::Spots {
        all: vec![spot(1080.0, 1210.0, "Acme"), spot(2120.0, 2250.0, "")],
        ..Default::default()
    };
    let _ = app.event(Event::Marking(M::Open));
    let _ = app.event(Event::Marking(M::Found(key("1"), Ok(spots))));
    shot(&app, &format!("mark-offers{end}"));
    let _ = app.event(Event::Marking(M::Take(0)));
    shot(&app, &format!("mark-waits{end}"));
    let m = app.session.as_ref().unwrap().marking.as_ref().unwrap();
    let view = m.close.as_ref().unwrap().view;
    // Words with short breaks in between, and a pause at each end of the ad.
    let part = |i: u32| (f64::from(i) + 0.5) / 2400.0;
    let at = |i: u32| view.0 + part(i) * (view.1 - view.0);
    let loud = |i: u32| {
        let pause = [1080.0, 1210.0]
            .iter()
            .any(|e: &f64| (at(i) - e).abs() < 0.4);
        let word = (at(i) * 1.3).sin() * (at(i) * 0.37).cos();
        let shake = f64::from(i * 7919 % 101) / 101.0;
        if pause {
            0.0
        } else {
            40.0 + 200.0 * word.abs() * shake
        }
    };
    let peaks: Vec<u8> = (0..2400).map(|i| loud(i) as u8).collect();
    let near = minuspod_core::Wave {
        length: view.1 - view.0,
        bodies: peaks.iter().map(|p| p / 2).collect(),
        peaks,
    };
    let _ = app.event(Event::Marking(M::Near(key("1"), view, Ok(Some(near)))));
    shot(&app, &format!("mark-one{end}"));
    let _ = app.event(Event::Marking(M::Take(1)));
    if !light {
        let ui = Simulator::with_size(iced::Settings::default(), [960.0, 600.0], view::root(&app));
        let picture = { ui }.snapshot(&theme::theme(&app)).unwrap();
        if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
            let same = picture.matches_image(PathBuf::from(dir).join("mark-narrow"));
            assert!(same.unwrap(), "mark-narrow changed");
        }
    }
    let _ = app.event(Event::Marking(M::Cancel));
    // The same while the server is still at work on it.
    let s = app.session.as_mut().unwrap();
    s.page = podcast;
    let rules = json!({ "streamJitEnabled": { "value": true }, "streamSlots": { "value": 1 } });
    s.early_rules = minuspod_core::EarlyRules::read(&rules);
    let now = s.now.as_mut().unwrap();
    now.chapters.clear();
    now.position = 252.0;
    now.early = Some(minuspod_core::EarlyState {
        ready: 850.0,
        length: Some(2811.0),
        ads: 2,
        ..Default::default()
    });
    if !light {
        shot(&app, "early-list");
        app.session.as_mut().unwrap().page = Page::Playing;
    }
    shot(&app, if light { "early-light" } else { "early" });
    let s = app.session.as_mut().unwrap();
    s.shapes.forget(&key("1"));
    let now = s.now.as_mut().unwrap();
    (now.position, now.early) = (0.0, Some(Default::default()));
    if !light {
        shot(&app, "early-start");
    }
    theme::set_light(false);
}

#[test]
fn only_the_playing_episode_keeps_pictures_of_chapters() {
    let (mut app, _dir) = playing_app();
    let chapters = |k: &str| Cover::Chapter(key(k), "a.jpg".into());
    let picture = || painted([200, 40, 60], [0, 0, 0]);
    for k in ["1", "2"] {
        let _ = app.event(Event::Artwork(chapters(k), Ok(Some(picture()))));
    }
    let now = app.session.as_mut().unwrap().now.as_mut().unwrap();
    now.chapters = vec![minuspod_core::Chapter {
        image: "a.jpg".into(),
        ..Default::default()
    }];
    let _ = app.fetch_chapter_pictures();
    let s = app.session.as_ref().unwrap();
    assert!(s.artwork.contains_key(&chapters("1")) && !s.artwork.contains_key(&chapters("2")));
    assert!(s.covers_asked.contains(&chapters("1")));
}

/// A server on which episodes can be heard early, and one that is not processed.
fn early_app() -> (App, tempfile::TempDir) {
    let (mut app, dir) = app();
    let rules = json!({ "streamJitEnabled": { "value": true }, "streamSlots": { "value": 1 } });
    app.session.as_mut().unwrap().early_rules = minuspod_core::EarlyRules::read(&rules);
    (app, dir)
}

#[test]
fn an_episode_plays_before_it_is_processed_if_the_server_lets_it() {
    let (mut app, _dir) = app();
    assert!(ui(&app).find("Play now").is_err());
    let _ = app.event(Event::Play(key("3")));
    assert!(now(&app).early.is_none());

    let (mut app, _dir) = early_app();
    click(&mut app, "Play now");
    assert_eq!(now(&app).key, key("3"));
    assert!(now(&app).playing && ui(&app).find("The server prepares the start").is_ok());
    // It cannot be downloaded, and a jump only leads to what is there.
    let _ = app.event(Event::Control(Control::SeekTo(500.0)));
    assert_eq!(now(&app).position, 0.0);
    let s = app.session.as_mut().unwrap();
    s.now.as_mut().unwrap().early = Some(minuspod_core::EarlyState {
        ready: 850.0,
        length: Some(2760.0),
        ads: 2,
        ..Default::default()
    });
    let player = s.now.as_mut().unwrap();
    (player.duration, player.waiting) = (2760.0, false);
    assert!(ui(&app).find("2 ads cut so far").is_ok() && ui(&app).find("about 46 min").is_ok());
    let _ = app.event(Event::Control(Control::SeekTo(2000.0)));
    assert_eq!(now(&app).position, 849.0);
    let store = app.store.clone().unwrap();
    assert!(store.was_heard_early("http://minuspod.test:8000", &key("3")));

    // The server broke off. The player says so for as long as it stands still.
    let player = app.session.as_mut().unwrap().now.as_mut().unwrap();
    player.playing = false;
    player.early.as_mut().unwrap().error = Some(minuspod_core::Error::Early("gone".into()));
    let stopped = "Stopped. Press play to try again.";
    assert!(ui(&app).find(stopped).is_ok());
    let player = app.session.as_mut().unwrap().now.as_mut().unwrap();
    player.early.as_mut().unwrap().error = None;
    assert!(ui(&app).find(stopped).is_err());

    // Finished meanwhile, with another cut before this place.
    let moved = Listened {
        position: 830.0,
        duration: 2700.0,
        finished: false,
    };
    app.session.as_mut().unwrap().episodes[2].status = EpisodeStatus::Completed;
    let settled = Settled::Finished(Some(moved));
    let _ = app.event(Event::Settled(key("3"), true, Ok(settled)));
    assert!(now(&app).early.is_none() && app.session.as_ref().unwrap().early.is_none());
    assert_eq!((now(&app).position, now(&app).duration), (830.0, 2700.0));

    // One podcast can be left out.
    let (mut app, _dir) = early_app();
    app.session.as_mut().unwrap().feeds[0].early = Some(false);
    assert!(ui(&app).find("Play now").is_err());
}

#[test]
fn the_place_stays_at_the_same_words_when_the_server_cuts_again() {
    let (mut app, _dir) = playing_app();
    let version = |length: f64, cuts: &[(f64, f64)]| minuspod_core::Version {
        length,
        original: 2811.0,
        cuts: cuts.to_vec(),
        bytes: None,
    };
    let details = |v: &minuspod_core::Version| {
        let episodes = super::tests::app().0.session.unwrap().episodes;
        let episode = episodes.into_iter().find(|e| e.episode_id == "1");
        let details = Details {
            version: Some(v.clone()),
            ..Default::default()
        };
        Ok((episode.unwrap(), details))
    };
    let id = now(&app).key.clone();
    let store = app.store.clone().unwrap();
    let server = "http://minuspod.test:8000";
    for d in store.downloads(server).unwrap() {
        store.delete(server, &d).unwrap();
    }
    app.reload_downloads();
    let first = version(2711.0, &[(100.0, 200.0)]);
    let mark = |app: &App| app.session.as_ref().unwrap().bookmarks[0].position;
    let player = app.session.as_mut().unwrap().now.as_mut().unwrap();
    (player.position, player.duration, player.local) = (1000.0, 2711.0, false);
    let playing = player.playing;
    app.save_position();
    let _ = app.event(Event::EpisodeDetails(id.clone(), details(&first)));
    assert_eq!(now(&app).position, 1000.0);
    let _ = app.event(Event::Bookmark);
    assert_eq!(mark(&app), 1000.0);

    // It says so while the first cut is in the player.
    let second = version(2651.0, &[(100.0, 200.0), (300.0, 360.0)]);
    let _ = app.event(Event::EpisodeDetails(id.clone(), details(&second)));
    assert_eq!((now(&app).position, now(&app).duration), (940.0, 2651.0));
    assert_eq!(mark(&app), 940.0);
    assert_eq!(now(&app).playing, playing);
    let saved = app.session.as_ref().unwrap().listened[&id];
    assert_eq!((saved.position, saved.duration), (940.0, 2651.0));

    // Found out when it is played on after a pause.
    store.note_version(server, &id, &first).unwrap();
    app.session.as_mut().unwrap().now.as_mut().unwrap().playing = false;
    let _ = app.event(Event::Looked(id.clone()));
    assert_eq!((now(&app).position, now(&app).duration), (1000.0, 2711.0));
    assert_eq!(mark(&app), 1000.0);
    assert!(now(&app).playing);

    // Another device was faster. The sound here is still the old one.
    let there = Listened {
        position: 950.0,
        duration: 2651.0,
        finished: false,
    };
    store.note_version(server, &id, &second).unwrap();
    store.save_listened(server, &id, there).unwrap();
    let s = app.session.as_mut().unwrap();
    s.listened.insert(id.clone(), there);
    let player = s.now.as_mut().unwrap();
    player.playing = false;
    player.moved(950.0, 0);
    let _ = app.event(Event::Looked(id.clone()));
    let at = now(&app).position;
    assert!((940.0..=950.0).contains(&at) && now(&app).duration == 2651.0);

    // A chapter on the page of the episode is one of the newest cut.
    app.close_player();
    let _ = app.play_from(id.clone(), 500.0);
    let _ = app.event(Event::Looked(id));
    assert_eq!(now(&app).position, 500.0);
}

const NIGHT: &str = "night-freight";

fn own_of(app: &App) -> crate::shows::Own {
    app.session.as_ref().unwrap().own(NIGHT)
}

#[test]
fn the_settings_of_a_podcast_open_beside_it_and_are_kept() {
    use crate::shows::{Archive, Effects, Here, Own};
    let (mut app, _dir) = playing_app();
    app.session.as_mut().unwrap().page = Page::Podcast(NIGHT.into());
    assert!(ui(&app).find("Download automatically").is_err());
    click(&mut app, "Podcast settings");
    // The episodes stay in view.
    assert!(ui(&app).find("A union hall in Galesburg").is_ok());
    assert!(ui(&app).find("Download automatically").is_ok());
    assert!(ui(&app).find("Speed").is_err());
    let usual = app.effects();
    let own = Own {
        here: Here {
            queue: true,
            ..Here::default()
        },
        effects: Some(Effects {
            speed: 1.4,
            ..usual
        }),
        archive: Archive::Never,
        first: 30,
        last: 10,
    };
    let _ = app.event(Event::Own(NIGHT.into(), own));
    assert!(ui(&app).find("Speed").is_ok() && ui(&app).find("30 s").is_ok());
    // The player follows, and changes there count for this podcast only.
    assert_eq!(app.effects().speed, 1.4);
    let _ = app.event(Event::Speed(1.8));
    assert_eq!((app.prefs.speed, app.effects().speed), (1.0, 1.8));
    let _ = app.event(Event::Popup(Popup::Speed));
    assert!(ui(&app).find("Only for Night Freight").is_ok());
    let _ = app.event(Event::ClosePopup);
    let db = app.store.clone().unwrap();
    let server = "http://minuspod.test:8000";
    let shared = db.settings(server, "podcast").unwrap();
    let shared: Value = serde_json::from_str(&shared[NIGHT]).unwrap();
    assert_eq!(shared["speed"], 1.8);
    assert!(shared.get("queue").is_none() && shared.get("notify").is_none());
    app.close_player();
    assert_eq!(app.effects(), usual);
    // The same after a restart.
    let kept = own_of(&app);
    let s = app.session.as_mut().unwrap();
    (s.own_read, s.on_this_pc) = (false, Default::default());
    s.own.clear();
    app.load_own();
    assert_eq!(own_of(&app), kept);
    assert!(kept.here.queue);
    // The phone takes back what is shared. This PC's part stays.
    db.save_setting(server, "podcast", NIGHT, None).unwrap();
    let _ = app.sync_event(SyncEvent::Finished(Ok(Some(vec![]))));
    let here = kept.here;
    assert_eq!(
        own_of(&app),
        Own {
            here,
            ..Own::default()
        }
    );
    // It closes without leaving the page.
    let _ = app.event(Event::Panel(false));
    assert!(ui(&app).find("Download automatically").is_err());
    let _ = app.event(Event::PodcastSettings(NIGHT.into()));
    assert!(ui(&app).find("Download automatically").is_ok());
}

#[test]
fn intro_and_outro_are_left_out() {
    use crate::shows::Own;
    let (mut app, _dir) = playing_app();
    let own = Own {
        first: 30,
        last: 60,
        ..Own::default()
    };
    let _ = app.event(Event::Own(NIGHT.into(), own));
    // What was started goes on where it was.
    assert_eq!(now(&app).position, 100.0);
    let _ = app.event(Event::Queue(key("2"), Place::Last));
    let to = |app: &mut App, position| {
        let state = State {
            duration: Some(1000.0),
            ..report(app, position, true)
        };
        let _ = app.heard(state);
    };
    to(&mut app, 100.2);
    // A jump into the end is meant to be heard.
    let _ = app.event(Event::Control(Control::SeekTo(960.0)));
    to(&mut app, 960.0);
    to(&mut app, 960.3);
    assert_eq!(now(&app).key, key("1"));
    let _ = app.event(Event::Control(Control::SeekTo(939.8)));
    to(&mut app, 939.8);
    to(&mut app, 940.1);
    assert!(saved(&app, "1").unwrap().finished);
    // The next one begins after the intro, which is no progress.
    assert_eq!(
        (now(&app).key.clone(), now(&app).position),
        (key("2"), 30.0)
    );
    assert_eq!(saved(&app, "2"), None);
}

#[test]
fn a_podcast_can_archive_in_its_own_way() {
    use crate::shows::{Archive, Own};
    let (mut app, _dir) = app();
    app.prefs.archive_after = Some(0);
    let never = Own {
        archive: Archive::Never,
        ..Own::default()
    };
    let _ = app.event(Event::Own(NIGHT.into(), never));
    let _ = app.event(Event::SetPlayed(key("1"), true));
    assert!(app.session.as_ref().unwrap().archived.is_empty());
    app.prefs.archive_after = None;
    let at_once = Own {
        archive: Archive::After(0),
        ..Own::default()
    };
    let _ = app.event(Event::Own(NIGHT.into(), at_once));
    assert!(app.session.as_ref().unwrap().archived.contains(&key("1")));
}

/// Six podcasts, some of them in two folders.
fn library() -> (App, tempfile::TempDir) {
    let (mut app, dir) = app();
    let s = app.session.as_mut().unwrap();
    let names = [
        "Night Freight",
        "Orbit Decay",
        "Kernel Panic Club",
        "Salt & Signal",
        "Small Claims",
        "Field Notes",
    ];
    let feeds = names.map(|name| {
        let slug = name.to_lowercase().replace(' ', "-");
        json!({ "slug": slug, "title": name, "author": "Docket Nine", "episodeCount": 40,
            "processedCount": 12, "lastEpisodeDate": "2026-12-24T03:00:00Z" })
    });
    s.feeds = serde_json::from_value(json!(feeds)).unwrap();
    let colors = [
        ([18, 42, 78], [244, 164, 58]),
        ([48, 52, 196], [226, 110, 84]),
        ([48, 20, 84], [84, 190, 150]),
        ([14, 94, 94], [226, 218, 190]),
        ([224, 180, 32], [30, 26, 14]),
        ([200, 62, 34], [236, 214, 160]),
    ];
    for (feed, (a, b)) in s.feeds.clone().iter().zip(colors) {
        let cover = Cover::Feed(feed.slug.clone());
        s.artwork.insert(cover, painted(a, b));
        s.unplayed.insert(feed.slug.clone(), 2);
    }
    s.unplayed.insert("orbit-decay".into(), 0);
    let server = s.client.address().to_owned();
    let db = app.store.clone().unwrap();
    let folder = |id: &str, name: &str, color: u32, podcasts: &[&str]| {
        let json = json!({ "name": name, "colour": color, "podcasts": podcasts });
        let json = json.to_string();
        db.save_setting(&server, "folder", id, Some(&json)).unwrap();
    };
    folder(
        "w",
        "Work and rails",
        3,
        &[NIGHT, "field-notes", "small-claims"],
    );
    folder("d", "Daily", 1, &["kernel-panic-club"]);
    app.load_folders();
    app.prefs.order = config::Order::Name;
    let _ = app.event(Event::Open(Page::Podcasts));
    // Reading the lists counts what is new, and there is no catalog here.
    let s = app.session.as_mut().unwrap();
    s.unplayed = [(NIGHT, 1), ("kernel-panic-club", 4), ("salt-&-signal", 2)]
        .map(|(slug, n)| (slug.to_owned(), n))
        .into();
    (app, dir)
}

#[test]
fn podcasts_are_kept_in_folders() {
    let (mut app, _dir) = library();
    assert!(ui(&app).find("3 podcasts · 1 new").is_ok());
    assert!(ui(&app).find("Night Freight").is_err());
    // Nothing that is inside a folder is ticked unseen.
    click(&mut app, "Select all");
    assert!(ui(&app).find("2 selected").is_ok());
    let _ = app.event(Event::PickAll(false));
    click(&mut app, "Work and rails");
    assert!(ui(&app).find("Night Freight").is_ok() && ui(&app).find("Orbit Decay").is_err());
    click(&mut app, "Edit folder");
    assert!(ui(&app).find("In Daily").is_ok());
    let send = |app: &mut App, e| {
        let _ = app.event(Event::Folder(e));
    };
    send(&mut app, FolderEvent::Name("  Rails ".into()));
    click(&mut app, "Kernel Panic Club");
    assert!(ui(&app).find("Moves here from Daily").is_ok());
    click(&mut app, "Save");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.folder("w").unwrap().name, "Rails");
    assert_eq!(s.folder("w").unwrap().slugs.len(), 4);
    assert!(s.folder("d").unwrap().slugs.is_empty());
    assert!(ui(&app).find("Kernel Panic Club").is_ok());
    // A podcast that is opened here leads back here.
    click(&mut app, "Night Freight");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.trail.last(), Some(&Page::Folder("w".into())));
    let _ = app.event(Event::Back);
    send(&mut app, FolderEvent::Delete("w".into()));
    assert!(ui(&app).find("Night Freight").is_ok());
    assert_eq!(app.session.as_ref().unwrap().page, Page::Podcasts);
    click(&mut app, "Undo");
    assert!(ui(&app).find("Rails").is_ok() && ui(&app).find("Night Freight").is_err());
    // A new one that is not wanted after all leaves nothing behind.
    click(&mut app, "New folder");
    click(&mut app, "Cancel");
    let s = app.session.as_ref().unwrap();
    assert_eq!((s.folders.len(), &s.page), (2, &Page::Podcasts));
    send(&mut app, FolderEvent::New(vec!["orbit-decay".into()]));
    click(&mut app, "Save");
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.folder_of("orbit-decay").unwrap().name, "My folder");
    // The phone deleted it. The page says so.
    let id = s.folder_of("orbit-decay").unwrap().id.clone();
    let db = app.store.clone().unwrap();
    db.save_setting("http://minuspod.test:8000", "folder", &id, None)
        .unwrap();
    let _ = app.sync_event(SyncEvent::Finished(Ok(Some(vec![]))));
    assert!(ui(&app).find("This folder is gone").is_ok());
}

#[test]
fn new_episodes_line_up_download_and_are_told_about() {
    use crate::news::{Click, NewsEvent};
    use crate::shows::{Here, Own};
    let (mut app, _dir) = library();
    let e = |slug: &str, id: &str, day: u32| {
        json!({ "feedSlug": slug, "episodeId": id, "title": format!("Episode {id}"),
            "status": "completed", "adsRemoved": 3,
            "published": format!("2026-12-{day:02}T03:00:00Z") })
    };
    let found = |all: Vec<Value>| -> Event {
        let all = serde_json::from_value(Value::Array(all)).unwrap();
        Event::News(NewsEvent::Found(Ok(all)))
    };
    let here = Here {
        notify: true,
        queue: true,
        download: 2,
    };
    // Nothing is asked for while no podcast wants it.
    assert_eq!(app.look_for_news().units(), 0);
    let own = Own {
        here,
        ..Own::default()
    };
    assert_eq!(app.event(Event::Own(NIGHT.into(), own)).units(), 1);
    // Episode 1 is on this PC already, so only the second is fetched. None of them are news yet.
    let old = [e(NIGHT, "1", 1), e(NIGHT, "2", 2), e("orbit-decay", "8", 3)];
    let _ = app.event(found(old.to_vec()));
    let active = |app: &App| -> Vec<String> {
        let all = app.session.as_ref().unwrap().active.keys();
        all.map(|k| k.episode_id.clone()).collect()
    };
    assert_eq!(active(&app), ["2"]);
    assert!(up_next(&app).is_empty());
    let s = app.session.as_mut().unwrap();
    assert!(s.came_by_itself(&key("2")) && !s.came_by_itself(&key("1")));
    // It arrives, and is the oldest that is kept once there are two newer ones.
    s.active.clear();
    let path = app.dir.join("2.mp3");
    std::fs::write(&path, "audio").unwrap();
    let saved = Download {
        key: key("2"),
        title: "Episode 2".into(),
        podcast: "Night Freight".into(),
        path: path.clone(),
        bytes: 5,
    };
    let server = "http://minuspod.test:8000";
    app.store.as_ref().unwrap().add(server, &saved).unwrap();
    app.reload_downloads();
    let mut new = old.to_vec();
    new.extend([e(NIGHT, "3", 3), e(NIGHT, "4", 4), e("orbit-decay", "9", 5)]);
    let _ = app.event(found(new.clone()));
    assert_eq!(up_next(&app), ["3", "4"]);
    let mut got = active(&app);
    got.sort();
    assert_eq!(got, ["3", "4"]);
    let s = app.session.as_ref().unwrap();
    let kept: Vec<_> = s.downloads.iter().map(|d| d.key.clone()).collect();
    // What the listener downloaded stays.
    assert_eq!(kept, [key("1")]);
    assert!(!path.exists() && !s.archived.contains(&key("2")));
    // They are news only once. Nobody could click before the window is there.
    assert_eq!(app.news_due().units(), 0);
    let _ = app.event(Event::ClearQueue);
    let _ = app.event(found(new.clone()));
    assert!(up_next(&app).is_empty());

    let all = |ids: &[usize]| -> Vec<Episode> {
        let all = ids.iter().map(|i| new[*i].clone()).collect();
        serde_json::from_value(Value::Array(all)).unwrap()
    };
    assert!(app.toast_about(&[]).is_none());
    let one = app.toast_about(&all(&[4])).unwrap();
    assert_eq!(
        (one.title.as_str(), one.about.as_str()),
        ("Episode 4", "Night Freight · 3 ads removed")
    );
    let names: Vec<_> = one.buttons.iter().map(|b| b.0).collect();
    assert_eq!(names, ["Play", "Up next"]);
    let more = app.toast_about(&all(&[3, 4, 5])).unwrap();
    assert_eq!(
        (more.title.as_str(), more.about.as_str()),
        ("3 new episodes", "Orbit Decay and Night Freight")
    );
    assert_eq!(more.buttons, [("Show them", Click::Releases)]);
    let clicked = |app: &mut App, click| {
        let _ = app.event(Event::News(NewsEvent::Clicked(click)));
    };
    clicked(&mut app, Click::Queue(key("4")));
    assert_eq!(up_next(&app), ["4"]);
    clicked(&mut app, Click::Releases);
    assert_eq!(app.session.as_ref().unwrap().page, Page::NewReleases);
    clicked(&mut app, Click::Open(key("4")));
    assert_eq!(app.session.as_ref().unwrap().page, Page::Episode(key("4")));
}

fn folders_and_panel(light: bool) {
    let (mut app, _dir) = library();
    theme::set_light(light);
    let end = if light { "-light" } else { "" };
    let shot = |app: &App, name: &str, size: [f32; 2]| {
        let picture = Simulator::with_size(iced::Settings::default(), size, view::root(app))
            .snapshot(&theme::theme(app))
            .unwrap();
        if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
            let file = PathBuf::from(dir).join(format!("{name}{end}"));
            assert!(picture.matches_image(file).unwrap(), "{name} changed");
        }
    };
    let (usual, small) = ([1280.0, 820.0], [960.0, 600.0]);
    shot(&app, "folders", usual);
    shot(&app, "folders-small", small);
    let _ = app.event(Event::Pick("orbit-decay".into(), true));
    shot(&app, "folders-picked", small);
    let s = app.session.as_mut().unwrap();
    s.feeds
        .iter_mut()
        .for_each(|f| f.mode = Some(Mode::KeepContent));
    let fast = Own {
        effects: Some(Effects {
            speed: 1.4,
            trim: false,
            boost: false,
        }),
        ..Own::default()
    };
    s.own.insert("orbit-decay".into(), fast);
    s.picked.insert("salt-&-signal".into());
    let _ = app.event(Event::Panel(true));
    shot(&app, "bulk", usual);
    shot(&app, "bulk-small", small);
    let _ = app.event(Event::Panel(false));
    for (layout, name) in [(Layout::List, "list"), (Layout::Details, "details")] {
        app.prefs.layout = layout;
        shot(&app, &format!("folders-{name}"), usual);
    }
    app.prefs.layout = Layout::Tiles;
    let _ = app.event(Event::Open(Page::Folder("w".into())));
    shot(&app, "folder", usual);
    let _ = app.event(Event::Folder(FolderEvent::Edit("w".into())));
    shot(&app, "folder-editor", usual);
    let _ = app.event(Event::PodcastSettings(NIGHT.into()));
    let _ = app.event(episodes(NIGHT));
    shot(&app, "panel", usual);
    let effects = Effects {
        speed: 1.4,
        trim: true,
        boost: false,
    };
    let own = Own {
        here: crate::shows::Here {
            notify: true,
            queue: false,
            download: 3,
        },
        effects: Some(effects),
        first: 30,
        ..Own::default()
    };
    let _ = app.event(Event::Own(NIGHT.into(), own));
    let _ = app.event(Event::Play(key("1")));
    app.close_player();
    shot(&app, "panel-set", usual);
    // The longest line under a title still fits.
    let s = app.session.as_mut().unwrap();
    for e in &mut s.episodes {
        e.published = Some("2026-12-24T12:00:00Z".into());
        e.time_saved = 732.0;
    }
    for id in ["1", "2"] {
        let half = Listened {
            position: 900.0,
            duration: 4623.0,
            finished: false,
        };
        s.listened.insert(key(id), half);
    }
    shot(&app, "panel-long", usual);
    // What a button does stands above it, also at the top of the window.
    for (name, at) in [("tip", [827.0, 298.0]), ("tip-top", [1252.0, 36.0])] {
        let mut ui = ui(&app);
        ui.point_at(iced::Point::from(at));
        let picture = ui.snapshot(&theme::theme(&app)).unwrap();
        if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
            let file = PathBuf::from(dir).join(format!("{name}{end}"));
            assert!(picture.matches_image(file).unwrap(), "{name} changed");
        }
    }
    shot(&app, "panel-wide", [1600.0, 820.0]);
    // On the page of one episode the podcast's name gives way.
    let s = app.session.as_mut().unwrap();
    let feed = s.feeds.iter_mut().find(|f| f.slug == NIGHT).unwrap();
    feed.title = "Night Freight with the people of the yard and everybody who works there".into();
    let _ = app.event(Event::Open(Page::Episode(key("1"))));
    shot(&app, "long-name", [1100.0, 700.0]);
    shot(&app, "long-name-wide", [1700.0, 700.0]);
    shot(&app, "panel-small", small);
    let _ = app.event(Event::Open(Page::Settings));
    shot(&app, "settings-tall", [1280.0, 1700.0]);
    theme::set_light(false);
}

#[test]
fn folders_and_panel_render_dark() {
    folders_and_panel(false);
}

#[test]
fn folders_and_panel_render_light() {
    folders_and_panel(true);
}

/// The six podcasts, with a server that says what it does with them. These are ticked.
fn ticked(slugs: &[&str]) -> (App, tempfile::TempDir) {
    let (mut app, dir) = library();
    let s = app.session.as_mut().unwrap();
    for f in &mut s.feeds {
        f.mode = Some(Mode::Standard);
    }
    s.picked = slugs.iter().map(|s| (*s).to_owned()).collect();
    (app, dir)
}

const THREE: [&str; 3] = ["night-freight", "orbit-decay", "field-notes"];

fn bulk(app: &mut App, event: BulkEvent) {
    let _ = app.event(Event::Bulk(event));
}

fn said(app: &App) -> (&str, bool) {
    let n = app.notice.as_ref().unwrap();
    (&n.text, n.undo)
}

#[test]
fn the_settings_of_ticked_podcasts_open_beside_them() {
    let (mut app, _dir) = ticked(&[]);
    assert!(ui(&app).find("Podcast settings").is_err());
    click(&mut app, "Select all");
    click(&mut app, "Podcast settings");
    assert!(ui(&app).find("Settings for 2 podcasts").is_ok());
    let s = app.session.as_mut().unwrap();
    s.feeds.iter_mut().for_each(|f| f.mode = None);
    // An old server does not tell. The rest still works.
    assert!(ui(&app).find("Choosing it needs a newer MinusPod.").is_ok());
}

#[test]
fn what_the_server_does_is_set_for_all_ticked_podcasts() {
    let (mut app, _dir) = ticked(&THREE);
    bulk(&mut app, BulkEvent::Mode(Mode::KeepContent));
    let mode = |app: &App, slug: &str| app.session.as_ref().unwrap().mode_of(slug);
    assert_eq!(mode(&app, "orbit-decay"), Some(Mode::KeepContent));
    assert_eq!(mode(&app, "small-claims"), Some(Mode::Standard));
    assert_eq!(said(&app), ("Changing 3 podcasts on your server.", true));
    // A list that was asked for before must not turn it back on screen.
    let feeds = app.session.as_ref().unwrap().feeds.clone();
    let _ = app.event(Event::Feeds(Ok(feeds)));
    assert_eq!(mode(&app, "orbit-decay"), Some(Mode::KeepContent));
    // The server wants a pause, and one podcast fails.
    let wait = Error::RateLimited {
        retry_after_secs: Some(1),
    };
    bulk(&mut app, BulkEvent::Done(Err(wait)));
    bulk(&mut app, BulkEvent::GoOn);
    let no = Error::Server {
        status: 500,
        message: "disk".into(),
    };
    bulk(&mut app, BulkEvent::Done(Err(no)));
    for _ in 0..2 {
        bulk(&mut app, BulkEvent::Done(Ok(())));
    }
    let (text, undo) = said(&app);
    assert!(
        undo && text.starts_with("1 podcast could not be changed."),
        "{text}"
    );
    let set = |app: &App| {
        let feeds = app.session.as_ref().unwrap().feeds.iter();
        feeds.filter(|f| f.mode == Some(Mode::KeepContent)).count()
    };
    assert_eq!(set(&app), 2);
    click(&mut app, "Undo");
    for _ in 0..2 {
        bulk(&mut app, BulkEvent::Done(Ok(())));
    }
    assert_eq!(set(&app), 0);
    assert_eq!(said(&app), ("2 podcasts set back as before.", false));
}

#[test]
fn undo_also_reaches_what_was_not_sent_yet() {
    let (mut app, _dir) = ticked(&THREE);
    bulk(&mut app, BulkEvent::Mode(Mode::Passthrough));
    bulk(&mut app, BulkEvent::Done(Ok(())));
    click(&mut app, "Undo");
    for _ in 0..4 {
        bulk(&mut app, BulkEvent::Done(Ok(())));
    }
    let s = app.session.as_ref().unwrap();
    assert!(s.feeds.iter().all(|f| f.mode == Some(Mode::Standard)));
    assert_eq!(said(&app), ("3 podcasts set back as before.", false));
}

#[test]
fn a_lost_connection_stops_the_change_and_says_how_far_it_came() {
    let (mut app, _dir) = ticked(&THREE);
    bulk(&mut app, BulkEvent::Mode(Mode::KeepContent));
    bulk(&mut app, BulkEvent::Done(Ok(())));
    bulk(
        &mut app,
        BulkEvent::Done(Err(Error::Network("gone".into()))),
    );
    let (text, undo) = said(&app);
    assert!(
        undo && text.starts_with("Only 1 podcast could be changed."),
        "{text}"
    );
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.mode_of("orbit-decay"), Some(Mode::Standard));
}

#[test]
fn only_the_changed_setting_is_set_for_all_ticked_podcasts() {
    let (mut app, _dir) = ticked(&THREE);
    let apart = Own {
        first: 30,
        effects: Some(Effects {
            speed: 1.4,
            trim: true,
            boost: false,
        }),
        ..Own::default()
    };
    let _ = app.event(Event::Own(NIGHT.into(), apart));
    let _ = app.event(Event::Panel(true));
    // The panel says "Differs" where there is no common value.
    let common = |app: &App| {
        let s = app.session.as_ref().unwrap();
        crate::bulk::same(THREE.iter().map(|slug| s.own(slug).effects))
    };
    assert_eq!(common(&app), None);
    bulk(&mut app, BulkEvent::Own(Change::Speed(1.2)));
    let own = |app: &App, slug: &str| app.session.as_ref().unwrap().own(slug);
    let night = own(&app, NIGHT);
    let e = night.effects.unwrap();
    assert_eq!((night.first, e.speed, e.trim), (30, 1.2, true));
    let e = own(&app, "orbit-decay").effects.unwrap();
    assert_eq!((e.speed, e.trim), (1.2, false));
    assert_eq!(own(&app, "small-claims"), Own::default());
    assert_eq!(said(&app), ("Changed for 3 podcasts.", true));
    click(&mut app, "Undo");
    assert_eq!(own(&app, NIGHT), apart);
    assert_eq!(own(&app, "orbit-decay"), Own::default());
    // What was the same before does not count.
    bulk(&mut app, BulkEvent::Own(Change::Notify(true)));
    assert!(own(&app, NIGHT).here.notify);
    app.notice = None;
    bulk(&mut app, BulkEvent::Own(Change::Notify(true)));
    assert!(app.notice.is_none());
    // It is still there after a restart.
    app.session.as_mut().unwrap().own_read = false;
    app.load_own();
    assert!(own(&app, "field-notes").here.notify);
}

#[test]
fn undo_brings_back_what_a_change_archived() {
    let (mut app, _dir) = ticked(&[NIGHT]);
    let _ = app.event(Event::SetPlayed(key("2"), true));
    bulk(
        &mut app,
        BulkEvent::Own(Change::Archive(crate::shows::Archive::After(0))),
    );
    let archived = |app: &App| app.session.as_ref().unwrap().archived.contains(&key("2"));
    assert!(archived(&app));
    click(&mut app, "Undo");
    assert!(!archived(&app));
}

#[test]
fn new_podcasts_are_set_the_way_that_was_chosen() {
    let (mut app, _dir) = ticked(&[]);
    bulk(&mut app, BulkEvent::New(Mode::KeepContent));
    assert_eq!(config::load_prefs(&app.dir).new_mode, Mode::KeepContent);
    // From a file. The others stay as they are.
    let mut feeds = app.session.as_ref().unwrap().feeds.clone();
    let known = feeds.iter().map(|f| f.slug.clone()).collect();
    let mut new = feeds[0].clone();
    new.slug = "tide-tables".into();
    feeds.push(new);
    bulk(&mut app, BulkEvent::Imported(known, Ok(feeds)));
    let s = app.session.as_ref().unwrap();
    assert_eq!(s.mode_of("tide-tables"), Some(Mode::KeepContent));
    assert_eq!(s.mode_of(NIGHT), Some(Mode::Standard));
}

#[test]
fn modes_have_the_names_of_the_podcast_settings() {
    let all = include_str!("../../minuspod-core/src/server.json");
    let all: serde_json::Value = serde_json::from_str(all).unwrap();
    let text = all.to_string();
    for mode in Mode::ALL {
        let pair = format!("[{},\"{mode}\"]", serde_json::to_string(&mode).unwrap());
        assert!(text.contains(&pair), "{pair}");
    }
}

#[test]
fn an_episode_is_archived_with_one_press_and_can_come_back() {
    let (mut app, _dir) = app();
    let away = |app: &App| app.session.as_ref().unwrap().archived.contains(&key("2"));
    let _ = app.event(Event::PutAway(key("2"), true));
    assert!(away(&app));
    assert!(app.notice.as_ref().unwrap().undo);
    let _ = app.event(Event::TakeBack);
    assert!(!away(&app));
    let _ = app.event(Event::PutAway(key("2"), true));
    let _ = app.event(Event::PutAway(key("2"), false));
    assert!(!away(&app));
    assert!(app.notice.is_none());
}

#[test]
fn a_copy_on_this_pc_is_replaced_once_the_server_evened_it_out() {
    let (mut app, _dir) = app();
    let here = app.session.as_ref().unwrap().downloads[0].key.clone();
    let evened = |key: &EpisodeKey, done| minuspod_core::Evened {
        key: key.clone(),
        done,
    };
    let _ = app.event(Event::Evened(vec![evened(&here, false)]));
    assert!(app.notice.as_ref().unwrap().problem);
    assert!(!app.session.as_ref().unwrap().active.contains_key(&here));
    let _ = app.event(Event::Evened(vec![evened(&here, true)]));
    assert!(app.session.as_ref().unwrap().active.contains_key(&here));
}

#[test]
fn a_long_name_is_shortened() {
    use crate::view::shorten;
    assert_eq!(shorten("Night Freight", 200.0), "Night Freight");
    assert_eq!(
        shorten("Night Freight with friends", 95.0),
        "Night Freight…"
    );
    assert_eq!(shorten("Night Freight", 20.0), "");
    assert_eq!(shorten("Night Freight", -5.0), "");
}

/// The tones of a sound file, all of it and from 17:21 to 20:49.
fn tones(near: (f64, f64)) -> [minuspod_core::Spectrum; 2] {
    let own = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../minuspod-core/testdata/tone.mp3"
    );
    let given = std::env::var_os("SUBCAST_TONES");
    let file = given.map_or_else(|| PathBuf::from(own), PathBuf::from);
    let near = if file.ends_with("tone.mp3") {
        (1.0, 3.0)
    } else {
        near
    };
    let run = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("library.db")).unwrap();
    let client = Client::new("minuspod.test", None).unwrap();
    let one = key("1");
    let all = minuspod_core::spectrum(&store, "s", &one, file.clone());
    let all = run.block_on(all).unwrap().unwrap();
    let part = minuspod_core::spectrum_near(&client, &one, Some(file), 2811.0, near);
    [all, run.block_on(part).unwrap().unwrap()]
}

#[test]
fn the_spectrum_takes_the_place_of_the_waveform_and_stays_chosen() {
    use crate::marking::MarkEvent as M;
    let (mut app, dir) = playing_app();
    let now = app.session.as_mut().unwrap().now.as_mut().unwrap();
    (now.position, now.duration) = (984.0, 2811.0);
    let wave = minuspod_core::Wave {
        length: 2811.0,
        peaks: vec![120; 2400],
        bodies: vec![60; 2400],
    };
    let _ = app.event(Event::Wave(key("1"), Ok(Some(wave))));
    let shot = |app: &App, name: &str, size: [f32; 2]| {
        let mut page = Simulator::with_size(iced::Settings::default(), size, view::root(app));
        let picture = page.snapshot(&theme::theme(app)).unwrap();
        if let Some(dir) = std::env::var_os("SUBCAST_SHOTS") {
            let same = picture.matches_image(PathBuf::from(dir).join(name));
            assert!(same.unwrap(), "{name} changed");
        }
    };
    let (big, small) = ([1280.0, 820.0], [960.0, 600.0]);
    shot(&app, "tones-off", big);
    // It is asked for once it is wanted, and what comes too late or from elsewhere is not kept.
    let [all, near] = tones((1041.0, 1249.0));
    let _ = app.event(Event::Spectrum(key("1"), Ok(Some(all.clone()))));
    assert!(
        app.session
            .as_ref()
            .unwrap()
            .shapes
            .tones(&key("1"))
            .is_none()
    );
    let _ = app.event(Event::ShowSpectrum(true));
    assert!(app.notice.is_none(), "it is on this PC");
    let _ = app.event(Event::Spectrum(key("2"), Ok(Some(all.clone()))));
    let shapes = |app: &App| {
        app.session
            .as_ref()
            .unwrap()
            .shapes
            .tones(&key("1"))
            .is_some()
    };
    assert!(!shapes(&app));
    let _ = app.event(Event::Spectrum(key("1"), Ok(Some(all))));
    assert!(shapes(&app));
    assert!(crate::config::load_prefs(dir.path()).spectrum);
    shot(&app, "tones", big);
    shot(&app, "tones-small", small);
    let spots = minuspod_core::Spots {
        all: vec![spot(1080.0, 1210.0, "Acme"), spot(2115.0, 2245.0, "")],
        ..Default::default()
    };
    let _ = app.event(Event::Marking(M::Open));
    let _ = app.event(Event::Marking(M::Found(key("1"), Ok(spots))));
    let _ = app.event(Event::Marking(M::Take(0)));
    let close = |app: &App| {
        let m = app.session.as_ref().unwrap().marking.as_ref().unwrap();
        let c = m.close.as_ref().unwrap();
        (c.view, c.tones.is_some())
    };
    let (view, there) = close(&app);
    assert!(!there);
    let _ = app.event(Event::Marking(M::Tones(
        key("1"),
        (0.0, 1.0),
        Ok(Some(near.clone())),
    )));
    assert!(!close(&app).1, "of another place");
    let _ = app.event(Event::Marking(M::Tones(key("1"), view, Ok(Some(near)))));
    // How loud it is may come later, and does not push it out.
    let _ = app.event(Event::Marking(M::Near(key("1"), view, Ok(None))));
    assert!(close(&app).1);
    shot(&app, "tones-mark", big);
    shot(&app, "tones-mark-small", small);
    let _ = app.event(Event::ShowSpectrum(false));
    assert!(!crate::config::load_prefs(dir.path()).spectrum);
    shot(&app, "tones-mark-off", big);
}

#[test]
fn a_streamed_episode_says_what_the_spectrum_needs() {
    let (mut app, _dir) = playing_app();
    app.session.as_mut().unwrap().downloads.clear();
    let _ = app.event(Event::ShowSpectrum(true));
    let text = &app.notice.as_ref().unwrap().text;
    assert!(text.starts_with("Download the episode"), "{text}");
}
