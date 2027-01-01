//! Playlists, history, statistics and search on this device.

use minuspod_core::*;
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{path, query_param},
};

const S: &str = "http://pod";

fn key(slug: &str, id: &str) -> EpisodeKey {
    EpisodeKey {
        slug: slug.into(),
        episode_id: id.into(),
    }
}

/// Episodes of 10, 20 and so on minutes, each a day older than the one before.
fn store() -> Store {
    let store = Store::in_memory().unwrap();
    let now = std::time::SystemTime::now();
    let now = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let all: Vec<Episode> = (1..=6)
        .map(|n| {
            let slug = if n % 2 == 0 { "even" } else { "odd" };
            let at = now - (n - 1) * 86_400 - 60;
            serde_json::from_value(json!({
                "feedSlug": slug, "episodeId": n.to_string(), "title": format!("Number {n}"),
                "status": if n < 5 { "completed" } else { "discovered" },
                "published": iso(at), "newDuration": n * 600, "timeSaved": 60,
            }))
            .unwrap()
        })
        .collect();
    store.save_catalog(S, None, &all).unwrap();
    store
}

fn iso(at: i64) -> String {
    // Civil date from days, by Howard Hinnant.
    let (days, secs) = (at.div_euclid(86_400) + 719_468, at.rem_euclid(86_400));
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 3 } else { mp - 9 },
    );
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

fn heard(position: f64, finished: bool) -> Listened {
    Listened {
        position,
        duration: 600.0,
        finished,
    }
}

fn ids(store: &Store, rules: Rules) -> String {
    list(
        store,
        &Playlist {
            rules: Some(rules),
            ..Default::default()
        },
    )
}

fn list(store: &Store, p: &Playlist) -> String {
    let all = store.playlist_episodes(S, p).unwrap();
    assert_eq!(store.playlist_count(S, p).unwrap(), all.len() as u64);
    all.iter().map(|e| e.episode_id.as_str()).collect()
}

#[test]
fn smart_playlists_follow_their_rules() {
    let store = store();
    store
        .save_listened(S, &key("even", "2"), heard(100.0, false))
        .unwrap();
    store
        .save_listened(S, &key("odd", "3"), heard(0.0, true))
        .unwrap();
    store
        .set_mark(S, &key("odd", "5"), Mark::Starred, true)
        .unwrap();
    let all = Rules::default;
    assert_eq!(ids(&store, all()), "123456");
    assert_eq!(
        ids(
            &store,
            Rules {
                podcasts: vec!["even".into()],
                ..all()
            }
        ),
        "246"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                unplayed: true,
                ..all()
            }
        ),
        "1456"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                in_progress: true,
                ..all()
            }
        ),
        "2"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                played: true,
                in_progress: true,
                ..all()
            }
        ),
        "23"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                played: true,
                in_progress: true,
                unplayed: true,
                ..all()
            }
        ),
        "123456"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                released_within_hours: Some(72),
                ..all()
            }
        ),
        "123"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                longer_than_minutes: Some(50),
                ..all()
            }
        ),
        "56"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                shorter_than_minutes: Some(20),
                ..all()
            }
        ),
        "12"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                starred: true,
                ..all()
            }
        ),
        "5"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                ready: true,
                ..all()
            }
        ),
        "1234"
    );
    let file = Download {
        key: key("even", "6"),
        title: "Number 6".into(),
        podcast: "Even".into(),
        path: "6.mp3".into(),
        bytes: 1,
    };
    store.add(S, &file).unwrap();
    assert_eq!(
        ids(
            &store,
            Rules {
                downloaded: Some(true),
                ..all()
            }
        ),
        "6"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                downloaded: Some(false),
                ..all()
            }
        ),
        "12345"
    );
    assert_eq!(
        ids(
            &store,
            Rules {
                ready: true,
                ..all()
            }
        ),
        "12346"
    );
    // What is archived is out, unless asked for.
    store
        .set_mark(S, &key("odd", "1"), Mark::Archived, true)
        .unwrap();
    assert_eq!(ids(&store, all()), "23456");
    let mut p = Playlist {
        rules: Some(all()),
        show_archived: true,
        sort: ListSort::Longest,
        auto_download: 3,
        ..Default::default()
    };
    assert_eq!(list(&store, &p), "654321");
    p.sort = ListSort::Oldest;
    assert_eq!(list(&store, &p), "654321");
    p.sort = ListSort::Shortest;
    assert_eq!(list(&store, &p), "123456");
    // The short list of the newest episodes does not undo what is known about the cuts.
    let short = json!({ "feedSlug": "odd", "episodeId": "1", "title": "Number 1",
        "status": "completed", "originalDuration": 9000 });
    let short: Episode = serde_json::from_value(short).unwrap();
    store.save_catalog(S, None, &[short]).unwrap();
    let first = &store.playlist_episodes(S, &p).unwrap()[0];
    assert_eq!((first.duration(), first.time_saved), (Some(600.0), 60.0));
    let episodes = store.playlist_episodes(S, &p).unwrap();
    assert_eq!(wanted_downloads(&p, &episodes, &[file]).len(), 3);
}

#[test]
fn playlists_are_kept_ordered_deleted_and_brought_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let store = Store::open(&path).unwrap();
    let names = |s: &Store| -> Vec<String> {
        s.playlists(S)
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect()
    };
    assert_eq!(names(&store), ["New releases", "In progress", "Starred"]);
    let mine = Playlist {
        name: "Mine".into(),
        sort: ListSort::ByHand,
        ..Default::default()
    };
    let id = store.save_playlist(S, &mine).unwrap();
    let known = EpisodeInfo {
        key: key("x", "9"),
        title: "Kept".into(),
        podcast: "X".into(),
        duration: Some(60.0),
    };
    store.save_known(S, &known).unwrap();
    let keys = [key("x", "8"), key("x", "9"), key("y", "7")];
    assert_eq!(store.change_playlist(id, &keys, true).unwrap(), 3);
    assert_eq!(store.change_playlist(id, &keys[..1], true).unwrap(), 0);
    let mine = Playlist { id, ..mine };
    assert_eq!(list(&store, &mine), "897");
    let [a, b, c] = keys.clone();
    store
        .order_playlist(id, &[c, b.clone(), a.clone()])
        .unwrap();
    store.change_playlist(id, &[a], false).unwrap();
    assert_eq!(list(&store, &mine), "79");
    let kept = &store.playlist_episodes(S, &mine).unwrap()[1];
    assert_eq!((kept.title.as_str(), kept.key("")), ("Kept", b));

    let mut order: Vec<_> = store.playlists(S).unwrap().iter().map(|p| p.id).collect();
    order.rotate_right(1);
    store.order_playlists(&order).unwrap();
    assert_eq!(names(&store)[0], "Mine");
    store.delete_playlist(id, true).unwrap();
    assert_eq!(names(&store).len(), 3);
    store.delete_playlist(id, false).unwrap();
    assert_eq!(names(&store)[0], "Mine");
    for id in order {
        store.delete_playlist(id, true).unwrap();
    }
    drop(store);
    // The ones to start with do not come back.
    let store = Store::open(&path).unwrap();
    assert!(names(&store).is_empty());
    store.delete_playlist(id, false).unwrap();
    assert!(names(&store).is_empty());
}

#[test]
fn statistics_add_up() {
    let store = store();
    let (odd, even) = (key("odd", "1"), key("even", "2"));
    // Twice as fast for a minute. One of the ten minutes had been cut.
    store.add_heard(S, &odd, 60.0, 120.0, 0.0).unwrap();
    store.add_heard(S, &even, 30.0, 30.0, 0.0).unwrap();
    store.add_skipped(S, &odd, 45.0).unwrap();
    store.save_listened(S, &odd, heard(0.0, true)).unwrap();
    let s = store.stats(S).unwrap();
    assert_eq!((s.listened, s.faster, s.skipped), (90.0, 60.0, 45.0));
    assert!((s.ads - (12.0 + 1.5)).abs() < 1e-6, "{}", s.ads);
    assert_eq!((s.days.len(), s.finished), (1, 1));
    assert_eq!(s.days[0].listened, 90.0);
    assert_eq!(s.podcasts[0].slug, "odd");
    assert_eq!(s.today.as_deref(), Some(s.days[0].day.as_str()));
    assert!(store.stats("http://other").unwrap().days.is_empty());
}

#[test]
fn history_has_what_was_heard_and_can_be_cleared() {
    let store = store();
    store.add_heard(S, &key("odd", "1"), 5.0, 5.0, 0.0).unwrap();
    // Marked as played without hearing it.
    store
        .save_listened(S, &key("odd", "3"), heard(0.0, true))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    store
        .save_listened(S, &key("even", "2"), heard(9.0, false))
        .unwrap();
    let keys = |s: &Store| -> Vec<_> { s.history(S).unwrap().into_iter().map(|h| h.key).collect() };
    assert_eq!(keys(&store), [key("even", "2"), key("odd", "1")]);
    std::thread::sleep(std::time::Duration::from_millis(20));
    store.clear_history(S).unwrap();
    assert!(keys(&store).is_empty());
    assert_eq!(store.unfinished(S).unwrap().len(), 1);
    std::thread::sleep(std::time::Duration::from_millis(20));
    store.add_heard(S, &key("odd", "1"), 5.0, 5.0, 0.0).unwrap();
    assert_eq!(keys(&store), [key("odd", "1")]);
}

#[test]
fn played_episodes_are_archived_once() {
    let store = store();
    let (a, b) = (key("odd", "1"), key("even", "2"));
    store.save_listened(S, &a, heard(0.0, true)).unwrap();
    store.save_listened(S, &b, heard(0.0, true)).unwrap();
    store.set_mark(S, &b, Mark::Starred, true).unwrap();
    assert!(store.archive_played(S, 24, true).unwrap().is_empty());
    let other = store.archive_played_in(S, 0, true, |slug| slug == "other");
    assert!(other.unwrap().is_empty());
    assert_eq!(
        store.archive_played(S, 0, false).unwrap(),
        std::slice::from_ref(&a)
    );
    assert_eq!(store.archive_played(S, 0, true).unwrap(), [b]);
    // Taken out by hand, so it stays out until it is played again.
    store.set_mark(S, &a, Mark::Archived, false).unwrap();
    assert!(store.archive_played(S, 0, true).unwrap().is_empty());
    store.save_listened(S, &a, heard(0.0, true)).unwrap();
    assert_eq!(store.archive_played(S, 0, true).unwrap(), [a]);
}

#[test]
fn searches_are_remembered_and_titles_found_offline() {
    let store = store();
    for n in 0..25 {
        store.add_search(&format!("word {n}")).unwrap();
    }
    store.add_search("Word 7").unwrap();
    let all = store.searches().unwrap();
    assert_eq!((all.len(), all[0].as_str()), (20, "Word 7"));
    store.clear_searches().unwrap();
    assert!(store.searches().unwrap().is_empty());

    let feeds: Vec<Feed> = serde_json::from_value(json!([
        { "slug": "odd", "title": "Odd Numbers", "author": "Ona Marsh" }, { "slug": "even" },
    ]))
    .unwrap();
    let found = |words| {
        let f = store.find(S, words, &feeds).unwrap();
        let ids: String = f.episodes.iter().map(|e| e.episode_id.as_str()).collect();
        (f.podcasts.join(","), ids)
    };
    assert_eq!(found("NUMBER 4"), (String::new(), "4".into()));
    assert_eq!(found("number"), ("odd".into(), "123456".into()));
    assert_eq!(found("marsh ona"), ("odd".into(), String::new()));
    assert_eq!(found("%"), (String::new(), String::new()));
    assert_eq!(found("  "), (String::new(), String::new()));
}

#[test]
fn own_files_work_like_downloads_and_are_never_shared() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("Lecture.mp3");
    std::fs::write(&from, "sound").unwrap();
    let store = Store::in_memory().unwrap();
    let d = store.add_file(S, dir.path(), &from, "Lecture").unwrap();
    let second = store.add_file(S, dir.path(), &from, "Lecture").unwrap();
    assert_ne!(d.key, second.key);
    assert_eq!((d.key.slug.as_str(), d.bytes), (FILES, 5));
    assert_eq!(std::fs::read(&d.path).unwrap(), b"sound");
    assert_eq!(store.downloads(S).unwrap().len(), 2);
    store.save_listened(S, &d.key, heard(5.0, false)).unwrap();
    assert!(!store.has_unsynced(S).unwrap());
    assert!(
        store
            .add_file(S, dir.path(), &dir.path().join("none.mp3"), "x")
            .is_err()
    );
    assert_eq!(store.downloads(S).unwrap().len(), 2);
}

#[test]
fn going_on_after_a_long_pause_goes_back_a_little() {
    let all = [0.0, 299.0, 300.0, 3600.0, 86_400.0].map(rewind_after);
    assert_eq!(all, [0.0, 0.0, 10.0, 15.0, 30.0]);
    let store = store();
    assert_eq!(store.idle(S, &key("odd", "1")).unwrap(), None);
    store
        .save_listened(S, &key("odd", "1"), heard(5.0, false))
        .unwrap();
    assert!(store.idle(S, &key("odd", "1")).unwrap().unwrap() < 5.0);
}

#[tokio::test]
async fn the_index_reads_only_podcasts_that_changed() {
    let server = MockServer::start().await;
    let latest = json!({ "feeds": [{ "slug": "a", "latestEpisodes": [
        { "id": "3", "title": "New", "status": "completed", "duration": 60 }] }] });
    Mock::given(path("/api/v1/feeds"))
        .respond_with(ResponseTemplate::new(200).set_body_json(latest))
        .expect(3)
        .mount(&server)
        .await;
    for (offset, id) in [("0", "2"), ("1", "1")] {
        let page = json!({ "total": 2, "episodes": [
            { "episodeId": id, "title": "Old", "status": "completed" }] });
        Mock::given(path("/api/v1/feeds/a/episodes"))
            .and(query_param("offset", offset))
            .and(query_param("limit", "500"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page))
            .expect(2)
            .mount(&server)
            .await;
    }
    let client = Client::new(&server.uri(), None).unwrap();
    let store = Store::in_memory().unwrap();
    let feeds = |n: u32| -> Vec<Feed> {
        serde_json::from_value(json!([
            { "slug": "a", "episodeCount": n }, { "slug": "r", "feedType": "recents" }]))
        .unwrap()
    };
    let everything = Playlist {
        rules: Some(Rules::default()),
        ..Default::default()
    };
    let count = || store.playlist_count(client.address(), &everything).unwrap();
    assert!(refresh_catalog(&client, &store, &feeds(2)).await.unwrap());
    assert_eq!(count(), 2);
    // Nothing changed, so only the newest are read.
    assert!(refresh_catalog(&client, &store, &feeds(2)).await.unwrap());
    assert_eq!(count(), 3);
    assert!(refresh_catalog(&client, &store, &feeds(3)).await.unwrap());
    // Podcasts that are gone take their episodes along.
    store.save_catalog(client.address(), None, &[]).unwrap();
}

#[test]
fn the_time_cut_is_known_for_the_newest_episodes_too() {
    let store = store();
    let one = |status: &str, saved: Option<f64>| -> Vec<Episode> {
        let e = json!([{ "episodeId": "9", "feedSlug": "cut", "title": "T", "status": status,
            "originalDuration": 600.0, "newDuration": saved.map(|s| 600.0 - s),
            "timeSaved": saved.unwrap_or(0.0) }]);
        serde_json::from_value(e).unwrap()
    };
    let feed: Feed =
        serde_json::from_value(json!({ "slug": "cut", "episodeCount": 1, "processedCount": 1 }))
            .unwrap();
    let cut = || store.cuts(S).unwrap().get(&key("cut", "9")).copied();
    store
        .save_catalog(S, Some(&feed), &one("completed", Some(90.0)))
        .unwrap();
    assert_eq!(cut(), Some(90.0));
    // The list of the newest does not say it, and takes nothing away.
    store
        .save_catalog(S, None, &one("completed", None))
        .unwrap();
    assert_eq!(cut(), Some(90.0));
    // While it is cut again nothing is known.
    store
        .save_catalog(S, None, &one("processing", None))
        .unwrap();
    assert_eq!(cut(), None);
}

#[tokio::test]
async fn an_episode_that_was_cut_again_is_read_again() {
    let server = MockServer::start().await;
    let newest = |status: &str| {
        json!({ "feeds": [{ "slug": "a", "latestEpisodes": [
            { "id": "1", "title": "T", "status": status, "duration": 600 }] }] })
    };
    for status in ["completed", "processing", "completed"] {
        Mock::given(path("/api/v1/feeds"))
            .respond_with(ResponseTemplate::new(200).set_body_json(newest(status)))
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    for saved in [60.0, 90.0] {
        let page = json!({ "total": 1, "episodes": [{ "episodeId": "1", "title": "T",
            "status": "completed", "newDuration": 600.0 - saved, "timeSaved": saved }] });
        Mock::given(path("/api/v1/feeds/a/episodes"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page))
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    let client = Client::new(&server.uri(), None).unwrap();
    let store = Store::in_memory().unwrap();
    let feeds: Vec<Feed> =
        serde_json::from_value(json!([{ "slug": "a", "episodeCount": 1, "processedCount": 1 }]))
            .unwrap();
    for expected in [Some(60.0), None, Some(90.0)] {
        assert!(refresh_catalog(&client, &store, &feeds).await.unwrap());
        let cuts = store.cuts(client.address()).unwrap();
        assert_eq!(cuts.get(&key("a", "1")).copied(), expected);
    }
}

#[tokio::test]
async fn the_server_search_covers_what_was_said() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/search"))
        .and(query_param("q", "freight yard"))
        .and(query_param("groups", "shows,episodes,transcripts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "query": "freight yard", "shows": [{ "slug": "a", "title": "A" }], "patterns": [],
            "episodes": [{ "feedSlug": "a", "feedTitle": "A", "episodeId": "1", "title": "One",
                "status": "completed", "publishDate": "2026-12-20T10:00:00Z", "snippet": null }],
            "transcripts": [{ "feedSlug": "a", "episodeId": "2", "title": "Two",
                "snippet": "in the \u{2}freight\u{3} yard", "timestamp": null }],
        })))
        .mount(&server)
        .await;
    let client = Client::new(&server.uri(), None).unwrap();
    let found = client.find("freight yard").await.unwrap();
    assert_eq!(found.podcasts, ["a"]);
    let e = &found.episodes[0];
    assert!(e.is_ready() && e.key("") == key("a", "1") && e.published.is_some());
    assert_eq!(found.spoken[0].words, "in the freight yard");
    assert_eq!(found.spoken[0].key, key("a", "2"));
}

#[test]
fn unplayed_episodes_are_counted() {
    let store = store();
    let count = |slug: &str| store.unplayed(S).unwrap().get(slug).copied();
    // Number 5 and 6 are not ready.
    assert_eq!(
        (count("odd"), count("even")),
        (Some((2, true)), Some((2, true)))
    );
    store
        .save_listened(S, &key("odd", "1"), heard(0.0, true))
        .unwrap();
    store
        .save_listened(S, &key("even", "4"), heard(30.0, false))
        .unwrap();
    assert_eq!(
        (count("odd"), count("even")),
        (Some((1, false)), Some((2, true)))
    );
    store
        .set_mark(S, &key("odd", "3"), Mark::Archived, true)
        .unwrap();
    assert_eq!((count("odd"), count("other")), (Some((0, false)), None));
}

#[test]
fn the_newest_of_every_podcast_are_known_without_the_server() {
    let store = store();
    let ids = |per_feed| {
        let all = store.newest(S, per_feed).unwrap();
        all.into_iter().map(|e| e.episode_id).collect::<Vec<_>>()
    };
    assert_eq!(ids(2), ["1", "2", "3", "4"]);
    assert_eq!(ids(20).len(), 6);
    assert!(store.newest("elsewhere", 2).unwrap().is_empty());
}

#[test]
#[ignore = "only tells how long it takes"]
fn the_newest_of_a_big_library() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("big.db")).unwrap();
    let all: Vec<Episode> = (0..60 * 300)
        .map(|n| {
            serde_json::from_value(json!({
                "feedSlug": format!("podcast-{}", n % 60), "episodeId": n.to_string(),
                "title": format!("Number {n}"), "status": "completed",
                "published": iso(1_790_000_000 - n * 3000), "newDuration": 1800,
            }))
            .unwrap()
        })
        .collect();
    store.save_catalog(S, None, &all).unwrap();
    let start = std::time::Instant::now();
    let found = store.newest(S, 10).unwrap().len();
    println!("{found} of {}: {:?}", all.len(), start.elapsed());
    let start = std::time::Instant::now();
    store.save_catalog(S, None, &all[..600]).unwrap();
    println!("saving 600: {:?}", start.elapsed());
}
