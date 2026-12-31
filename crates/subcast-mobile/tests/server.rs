use std::sync::{Arc, Mutex};

use serde_json::json;
use subcast_mobile::*;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

fn key(id: &str) -> EpisodeKey {
    EpisodeKey {
        slug: "night-freight".into(),
        episode_id: id.into(),
    }
}

fn listed(id: &str) -> Listed {
    Listed {
        key: key(id),
        title: format!("Episode {id}"),
        podcast: "Night Freight".into(),
        duration: Some(600.0),
    }
}

fn ids(list: &[Listed]) -> Vec<&str> {
    list.iter().map(|l| l.key.episode_id.as_str()).collect()
}

fn open(address: &str) -> (Arc<Server>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let at = |sub: &str| dir.path().join(sub).to_string_lossy().into_owned();
    let library = PhoneStore::open(at("db"), at("episodes")).unwrap();
    (library.server(address.into(), "mp_x".into()).unwrap(), dir)
}

#[test]
fn up_next_and_played_marks() {
    let (s, _dir) = open("minuspod.test:8000");
    for id in ["1", "2", "3"] {
        s.queue(listed(id), false).unwrap();
    }
    s.queue(listed("3"), true).unwrap();
    assert_eq!(ids(&s.lists().unwrap().up_next), ["3", "1", "2"]);
    s.move_in_queue(key("3"), 9).unwrap();
    assert_eq!(ids(&s.lists().unwrap().up_next), ["1", "2", "3"]);
    s.clear_queue().unwrap();
    s.queue(listed("4"), false).unwrap();
    s.restore_queue(vec![key("1"), key("2"), key("3")]).unwrap();
    assert_eq!(ids(&s.lists().unwrap().up_next), ["1", "2", "3", "4"]);
    s.unqueue(key("4")).unwrap();

    // The chapters that play are chosen by name.
    let titles = || vec!["Hello".to_owned(), "Listener mail".into()];
    let plays = |id: &str| s.chapters_playing(key(id), titles()).unwrap();
    assert!(s.skip_chapter_always(key("1"), titles(), 1, true).unwrap());
    assert!(!s.choose_chapter(key("1"), titles(), 0, false).unwrap());
    let before = s.lists().unwrap().chosen_chapters;
    assert!(s.choose_chapter(key("2"), titles(), 1, true).unwrap());
    assert_ne!(s.lists().unwrap().chosen_chapters, before);
    assert_eq!((plays("1"), plays("2")), (vec![true, false], vec![true; 2]));
    let slug = key("1").slug;
    assert_eq!(
        s.lists().unwrap().skipped_chapters[&slug],
        ["Listener mail"]
    );
    s.skip_chapters_named(slug, "listener mail".into(), false)
        .unwrap();
    assert!(s.lists().unwrap().skipped_chapters.is_empty());
    assert_eq!(plays("1"), [true; 2]);

    assert!(s.save_position(listed("2"), 100.0, 590.0).unwrap());
    assert!(!s.save_position(listed("2"), 100.5, 590.0).unwrap());
    let lists = s.lists().unwrap();
    assert_eq!(ids(&lists.in_progress), ["2"]);
    assert_eq!(lists.in_progress[0].title, "Episode 2");
    s.set_played(listed("2"), true).unwrap();
    let lists = s.lists().unwrap();
    assert_eq!(ids(&lists.up_next), ["1", "3"]);
    assert!(lists.in_progress.is_empty() && lists.listened[&key("2")].finished);
    assert_eq!(lists.listened[&key("2")].duration, 590.0);
    // Playing it once more starts over.
    assert!(s.save_position(listed("2"), 0.4, 590.0).unwrap());
    assert!(!s.lists().unwrap().listened[&key("2")].finished);
}

struct Heard(Mutex<Vec<(u64, u64)>>);

impl DownloadProgress for Heard {
    fn at(&self, bytes: u64, total: u64) {
        self.0.lock().unwrap().push((bytes, total));
    }
}

#[tokio::test]
async fn download_then_delete_from_both_places() {
    let mock = MockServer::start().await;
    let audio = "/api/v1/feeds/night-freight/episodes/1/processed.mp3";
    Mock::given(method("GET"))
        .and(path(audio))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7; 5000]))
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/feeds/night-freight/episodes/bulk"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"queued": 1, "freedMb": 0.1})),
        )
        .mount(&mock)
        .await;
    let (s, _dir) = open(&mock.uri());
    assert_eq!(s.stream_url(key("1")), mock.uri() + audio);
    let heard = Arc::new(Heard(Mutex::default()));
    let d = s.download(listed("1"), heard.clone()).await.unwrap();
    assert_eq!(heard.0.lock().unwrap().last(), Some(&(5000, 5000)));
    assert_eq!(std::fs::read(&d.path).unwrap().len(), 5000);
    assert_eq!(s.lists().unwrap().downloads, std::slice::from_ref(&d));
    let r = s.delete(vec![key("1")], true, true).await.unwrap();
    assert_eq!((r.device_deleted, r.server_deleted), (1, 1));
    assert!(!std::path::Path::new(&d.path).exists());
    assert!(s.lists().unwrap().downloads.is_empty());
}

#[tokio::test]
async fn episodes_are_named_and_details_stay_for_offline_use() {
    let mock = MockServer::start().await;
    let get = |at: &'static str, body| {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1{at}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .up_to_n_times(1)
    };
    let feeds = json!({"feeds": [{"slug": "night-freight", "title": "Night Freight"}]});
    get("/feeds", feeds).mount(&mock).await;
    let row = |id, status, job| json!({"episodeId": id, "title": "T", "status": status, "jobState": job, "error": "no"});
    let page = json!({"total": 3, "episodes": [row("1", "completed", "idle"),
        row("2", "completed", "queued"), row("3", "failed", "idle")]});
    get("/feeds/night-freight/episodes", page)
        .mount(&mock)
        .await;
    let one = json!({"episodeId": "1", "status": "completed", "description": "Notes"});
    get("/feeds/night-freight/episodes/1", one)
        .mount(&mock)
        .await;

    let (s, _dir) = open(&mock.uri());
    s.feeds().await.unwrap();
    let page = s
        .episodes("night-freight".into(), String::new(), Sort::Newest, 0, 50)
        .await
        .unwrap();
    assert_eq!(page.episodes[0].podcast, "Night Freight");
    let states: Vec<_> = page.episodes.into_iter().map(|e| e.state).collect();
    let failed = EpisodeState::Failed {
        reason: "no".into(),
    };
    assert_eq!(states, [EpisodeState::Ready, EpisodeState::Queued, failed]);

    assert!(s.episode_details(key("1")).await.unwrap().episode.is_some());
    // The server has no second answer.
    let saved = s.episode_details(key("1")).await.unwrap();
    assert_eq!(
        (saved.episode, saved.details.description),
        (None, "Notes".into())
    );
    let none = s.sync().await.unwrap_err();
    assert!(matches!(none, SubCastError::NotFound { .. }));
}

#[test]
fn stars_archive_and_bookmarks_are_kept() {
    let (s, _dir) = open("minuspod.test:8000");
    s.set_starred(listed("1"), true).unwrap();
    s.set_starred(listed("2"), true).unwrap();
    s.set_starred(listed("1"), false).unwrap();
    s.set_archived(listed("3"), true).unwrap();
    s.add_bookmark(listed("2"), 61.5, " Good evening. ".into(), 600.0, None)
        .unwrap();
    let lists = s.lists().unwrap();
    assert_eq!(ids(&lists.starred), ["2"]);
    assert_eq!(lists.archived, [key("3")]);
    let b = &lists.bookmarks[0];
    assert_eq!((b.position, b.title.as_str()), (61.5, "Good evening."));
    assert_eq!(b.episode.title, "Episode 2");
    s.remove_bookmark(b.id).unwrap();
    assert!(s.lists().unwrap().bookmarks.is_empty());
}

#[tokio::test]
async fn what_is_deleted_or_removed_leaves_the_lists() {
    let server = MockServer::start().await;
    let done = json!({ "queued": 1, "skipped": 0, "freedMb": 40.0, "errors": [] });
    for (verb, at) in [
        ("POST", "/api/v1/feeds/night-freight/episodes/bulk"),
        ("DELETE", "/api/v1/feeds/night-freight"),
    ] {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(&done))
            .expect(1)
            .mount(&server)
            .await;
    }
    let (s, _dir) = open(&server.uri());
    s.queue(listed("1"), false).unwrap();
    s.queue(listed("2"), false).unwrap();
    s.delete(vec![key("1")], false, true).await.unwrap();
    let lists = s.lists().unwrap();
    assert_eq!(ids(&lists.up_next), ["2"]);
    assert_eq!(lists.archived, [key("1")]);
    s.remove_feed("night-freight".into()).await.unwrap();
    assert!(s.lists().unwrap().up_next.is_empty());
}

#[tokio::test]
async fn playlists_and_search_use_the_index() {
    let mock = MockServer::start().await;
    let get = |at: &'static str, body| {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1{at}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
    };
    let row = |id: &str, title: &str, minutes: u32| {
        json!({"episodeId": id, "title": title, "status": "completed", "jobState": "idle",
            "newDuration": minutes * 60, "published": format!("2026-12-0{id}T03:00:00Z")})
    };
    let feeds = json!({"feeds": [{"slug": "night-freight", "title": "Night Freight",
        "episodeCount": 2}]});
    get("/feeds", feeds).mount(&mock).await;
    let page = json!({"total": 2, "episodes": [row("1", "Yard dogs", 50), row("2", "Coal", 10)]});
    get("/feeds/night-freight/episodes", page)
        .mount(&mock)
        .await;
    let found = json!({"shows": [], "episodes": [], "transcripts": [
        {"feedSlug": "night-freight", "episodeId": "2", "title": "Coal", "snippet": "the \u{2}yard\u{3}"}]});
    get("/search", found).mount(&mock).await;
    let (s, _dir) = open(&mock.uri());
    s.feeds().await.unwrap();
    assert!(s.refresh_index().await.unwrap());

    let here = s.find_here("yard".into()).unwrap();
    assert_eq!(here.episodes[0].podcast, "Night Freight");
    assert_eq!(here.episodes[0].duration, Some(3000.0));
    assert_eq!(
        s.find_here("freight".into()).unwrap().podcasts,
        ["night-freight"]
    );
    let there = s.find_on_server("yard".into()).await.unwrap();
    assert_eq!(there.spoken[0].words, "the yard");
    assert_eq!(there.spoken[0].episode.podcast, "Night Freight");

    let mut p = Playlist {
        id: 0,
        name: "Short".into(),
        rules: Some(Rules {
            shorter_than_minutes: Some(20),
            ..Default::default()
        }),
        sort: ListSort::Newest,
        auto_download: 5,
        show_archived: false,
    };
    p.id = s.save_playlist(p.clone()).unwrap();
    let all = s.playlists().unwrap();
    let short = all.iter().find(|c| c.playlist.id == p.id).unwrap();
    assert_eq!((&short.playlist, short.episodes), (&p, 1));
    assert_eq!(ids(&s.wanted_downloads().unwrap()), ["2"]);
    // What was deleted does not come back by itself.
    p.show_archived = true;
    s.save_playlist(p.clone()).unwrap();
    s.set_archived(listed("2"), true).unwrap();
    assert_eq!(s.playlist_episodes(p.id).unwrap().len(), 1);
    assert!(s.wanted_downloads().unwrap().is_empty());
    s.delete_playlist(p.id, true).unwrap();
    assert!(s.playlist_episodes(p.id).unwrap().is_empty());
}

#[test]
fn listening_is_counted_and_remembered() {
    let (s, _dir) = open("minuspod.test:8000");
    s.add_heard(listed("1"), 60.0, 90.0, 0.0).unwrap();
    s.add_skipped(key("1"), 30.0).unwrap();
    let stats = s.stats().unwrap();
    assert_eq!(
        (stats.listened, stats.faster, stats.skipped),
        (60.0, 30.0, 30.0)
    );
    assert_eq!(stats.days.len(), 1);
    assert_eq!(s.history().unwrap()[0].episode.title, "Episode 1");
    s.clear_history().unwrap();
    assert!(s.history().unwrap().is_empty());
    assert_eq!(s.rewind_after_break(key("1")).unwrap(), 0.0);
    s.set_played(listed("1"), true).unwrap();
    // The podcast's own setting comes first.
    let own = |hours| [(key("1").slug, hours)].into();
    s.archive_played(Some(0), false, own(None)).unwrap();
    assert!(s.lists().unwrap().archived.is_empty());
    s.archive_played(None, false, own(Some(0))).unwrap();
    assert_eq!(s.lists().unwrap().archived, [key("1")]);
}

#[test]
fn own_files_are_kept_with_the_downloads() {
    let (s, dir) = open("minuspod.test:8000");
    let from = dir.path().join("lecture.m4a");
    std::fs::write(&from, "sound").unwrap();
    let from = from.to_string_lossy().into_owned();
    let file = s.add_file(from, "Lecture".into()).unwrap();
    assert_eq!(std::fs::read(&file.path).unwrap(), b"sound");
    assert_eq!(file.key.slug, "~files");
    assert_eq!(s.lists().unwrap().downloads, [file]);
}

#[tokio::test]
async fn each_new_cut_is_told_of_once() {
    let mock = MockServer::start().await;
    let (s, _dir) = open(&mock.uri());
    let done = |id: &str, when: &str| json!({ "episodeId": id, "processedAt": when });
    let first = [
        done("2", "2026-12-29T09:00:00Z"),
        done("1", "2026-12-29T08:00:00Z"),
    ];
    let again = [done("1", "2026-12-29T10:00:00Z"), first[0].clone()];
    for (runs, told) in [(&first, [true, false]), (&again, [true, false])] {
        mock.reset().await;
        Mock::given(path("/api/v1/history"))
            .and(query_param("podcast_slug", "night-freight"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "history": runs })))
            .mount(&mock)
            .await;
        for told in told {
            assert_eq!(s.cut_again(key("1")).await, told);
        }
        assert!(!s.cut_again(key("3")).await);
    }
}

#[tokio::test]
async fn publishers_have_lists_of_their_own_and_podcasts_come_along() {
    let web = MockServer::start().await;
    let audio = format!("{}/a.mp3", web.uri());
    let feed = format!(
        "<rss><channel><title>Night Freight</title><item><title>The switchyard</title>\
         <guid>g1</guid><pubDate>Thu, 24 Dec 2026 06:00:00 GMT</pubDate>\
         <enclosure url=\"{audio}\" type=\"audio/mpeg\" length=\"3\"/></item></channel></rss>"
    );
    Mock::given(path("/feed"))
        .respond_with(ResponseTemplate::new(200).set_body_string(feed))
        .mount(&web)
        .await;
    Mock::given(path("/a.mp3"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("abc", "audio/mpeg"))
        .mount(&web)
        .await;
    Mock::given(path("/api/v1/feeds"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "feeds": [{
            "slug": "night-freight", "title": "Night Freight",
            "sourceUrl": format!("{}/feed", web.uri()),
        }] })))
        .mount(&web)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let at = |sub: &str| dir.path().join(sub).to_string_lossy().into_owned();
    let library = PhoneStore::open(at("db"), at("episodes")).unwrap();
    let server = library.server(web.uri(), "mp_x".into()).unwrap();
    let own = library.publishers().unwrap();
    assert!(server.has_server() && !own.has_server());
    server.queue(listed("1"), false).unwrap();
    assert!(own.lists().unwrap().up_next.is_empty());

    assert_eq!(own.still_to_bring(server.clone()).await.unwrap(), 1);
    let brought = own.bring_along(server.clone()).await.unwrap();
    assert_eq!((brought.podcasts, brought.failed), (1, 0));
    assert_eq!(own.still_to_bring(server.clone()).await.unwrap(), 0);

    own.feeds().await.unwrap();
    let new = own.new_releases().await.unwrap();
    assert_eq!(new[0].state, EpisodeState::Ready);
    assert_eq!(own.stream_url(new[0].key.clone()), audio);
    // It was looked at just now.
    assert_eq!(own.check_when_due(60).await.unwrap().new_episodes, 0);
    assert_eq!(ids(&server.lists().unwrap().up_next), ["1"]);
}
