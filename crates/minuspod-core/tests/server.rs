//! Runs the client against a fake MinusPod that answers like the real API.

use minuspod_core::*;
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, header, method, path, query_param},
};

fn key(slug: &str, id: &str) -> EpisodeKey {
    EpisodeKey {
        slug: slug.into(),
        episode_id: id.into(),
    }
}

fn query(slug: &str) -> EpisodeQuery {
    EpisodeQuery {
        slug: slug.into(),
        ..Default::default()
    }
}

fn client(server: &MockServer) -> Client {
    Client::new(&server.uri(), Token::new("mp_test")).unwrap()
}

async fn mount(server: &MockServer, verb: &str, at: &str, res: ResponseTemplate) {
    Mock::given(method(verb))
        .and(path(at))
        .respond_with(res)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn feeds_send_the_token_and_survive_nulls_and_new_values() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/feeds"))
        .and(header("Authorization", "Bearer mp_test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "feeds": [
            { "slug": "a", "title": "Night Freight", "episodeCount": 64, "feedType": "local" },
            { "slug": "b", "title": null, "episodeCount": null, "feedType": "hologram", "extra": 1 },
        ]})))
        .mount(&server)
        .await;
    let feeds = client(&server).feeds().await.unwrap();
    assert_eq!(
        (feeds[0].feed_type, feeds[0].episode_count),
        (FeedType::Local, 64)
    );
    assert_eq!(
        (feeds[1].feed_type, feeds[1].name()),
        (FeedType::Unknown, "b")
    );
}

#[tokio::test]
async fn episodes_are_paged_and_only_ready_when_not_queued() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/feeds/a/episodes"))
        .and(query_param("offset", "50"))
        .and(query_param("limit", "25"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "total": 64, "episodes": [
            { "episodeId": "1", "title": "One", "status": "completed", "jobState": "idle", "newDuration": 60.5 },
            { "episodeId": "2", "title": "Two", "status": "completed", "jobState": "queued" },
            { "episodeId": "3", "title": "Three", "status": "discovered" },
        ]})))
        .mount(&server)
        .await;
    let page = client(&server).episodes(&query("a"), 50, 25).await.unwrap();
    assert_eq!(page.total, 64);
    let ready: Vec<bool> = page.episodes.iter().map(Episode::is_ready).collect();
    assert_eq!(ready, [true, false, false]);
}

#[tokio::test]
async fn errors_keep_the_server_message_and_retry_time() {
    let server = MockServer::start().await;
    let api = client(&server);
    mount(
        &server,
        "GET",
        "/api/v1/feeds",
        ResponseTemplate::new(401).set_body_json(json!({ "error": "Invalid API token" })),
    )
    .await;
    assert_eq!(
        api.feeds().await.unwrap_err(),
        Error::Unauthorized("Invalid API token".into())
    );
    mount(
        &server,
        "GET",
        "/api/v1/status",
        ResponseTemplate::new(429).insert_header("Retry-After", "42"),
    )
    .await;
    assert_eq!(
        api.status().await.unwrap_err(),
        Error::RateLimited {
            retry_after_secs: Some(42)
        }
    );
}

#[tokio::test]
async fn download_saves_the_file_and_reports_progress() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/episodes/1/processed.mp3",
        ResponseTemplate::new(200).set_body_bytes(vec![7u8; 5000]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let dest = download_path(dir.path(), "s", &key("a", "1"));
    let mut last = (0, None);
    let size = client(&server)
        .download("a", "1", &dest, |got, all| last = (got, all))
        .await
        .unwrap();
    assert_eq!((size, last), (5000, (5000, Some(5000))));
    assert_eq!(std::fs::read(&dest).unwrap(), vec![7u8; 5000]);
    assert!(!dest.with_extension("part").exists());
}

#[tokio::test]
async fn failed_download_leaves_nothing_behind() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/episodes/1/processed.mp3",
        ResponseTemplate::new(404),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("x.mp3");
    let err = client(&server)
        .download("a", "1", &dest, |_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn cancelled_download_removes_the_part_file() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    // Sends half the promised bytes, then stalls, like a slow server.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = socket.read(&mut [0; 1024]).await;
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhello")
            .await
            .unwrap();
        std::future::pending::<()>().await;
    });
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("x.mp3");
    let part = dest.with_extension("part");
    let api = Client::new(&address, None).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        api.download("a", "1", &dest, move |got, _| {
            let _ = tx.send(got);
        })
        .await
    });
    while rx.recv().await.unwrap() < 5 {}
    assert!(part.exists());
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(!part.exists());
}

fn target(slug: &str, id: &str, download: Option<Download>) -> DeleteTarget {
    DeleteTarget {
        key: key(slug, id),
        download,
    }
}

fn saved(store: &Store, server: &str, dir: &std::path::Path, k: EpisodeKey) -> Download {
    let path = dir.join(format!("{}.mp3", k.episode_id));
    std::fs::write(&path, "audio").unwrap();
    let d = Download {
        key: k,
        title: "T".into(),
        podcast: "P".into(),
        path,
        bytes: 5,
    };
    store.add(server, &d).unwrap();
    d
}

#[tokio::test]
async fn deleting_from_the_device_never_calls_the_server() {
    let server = MockServer::start().await;
    let (api, store, dir) = (
        client(&server),
        Store::in_memory().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let d = saved(&store, api.address(), dir.path(), key("a", "1"));
    let report = delete(
        &api,
        &store,
        &[target("a", "1", Some(d.clone()))],
        true,
        false,
    )
    .await;
    assert_eq!(
        report,
        DeleteReport {
            device_deleted: 1,
            device_freed_bytes: 5,
            deleted: vec![key("a", "1")],
            ..Default::default()
        }
    );
    assert!(!d.path.exists() && store.downloads(api.address()).unwrap().is_empty());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn deleting_from_the_server_keeps_the_device_copy() {
    let server = MockServer::start().await;
    let (api, store, dir) = (
        client(&server),
        Store::in_memory().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let d = saved(&store, api.address(), dir.path(), key("a", "1"));
    mount(
        &server,
        "POST",
        "/api/v1/feeds/a/episodes/bulk",
        ResponseTemplate::new(200)
            .set_body_json(json!({ "queued": 1, "skipped": 0, "freedMb": 44.9 })),
    )
    .await;
    let report = delete(
        &api,
        &store,
        &[target("a", "1", Some(d.clone()))],
        false,
        true,
    )
    .await;
    assert_eq!(
        (
            report.device_deleted,
            report.server_deleted,
            report.server_freed_mb
        ),
        (0, 1, 44.9)
    );
    assert!(d.path.exists() && store.downloads(api.address()).unwrap().len() == 1);
}

#[tokio::test]
async fn server_delete_makes_one_call_per_feed_and_counts_skips() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/feeds/a/episodes/bulk"))
        .and(body_json(
            json!({ "action": "delete", "episodeIds": ["1", "2"] }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "queued": 1, "skipped": 1, "freedMb": 10.0 })),
        )
        .expect(1)
        .mount(&server)
        .await;
    mount(
        &server,
        "POST",
        "/api/v1/feeds/mine/episodes/bulk",
        ResponseTemplate::new(200).set_body_json(json!({ "queued": 1, "skipped": 0 })),
    )
    .await;
    let targets = [
        target("a", "1", None),
        target("mine", "9", None),
        target("a", "2", None),
    ];
    let report = delete(
        &client(&server),
        &Store::in_memory().unwrap(),
        &targets,
        true,
        true,
    )
    .await;
    assert_eq!((report.server_deleted, report.server_skipped), (2, 1));
    assert!(report.errors.is_empty());
}

#[tokio::test]
async fn server_failure_is_reported_and_device_copy_is_still_deleted() {
    let server = MockServer::start().await;
    let (api, store, dir) = (
        client(&server),
        Store::in_memory().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let d = saved(&store, api.address(), dir.path(), key("a", "1"));
    mount(
        &server,
        "POST",
        "/api/v1/feeds/a/episodes/bulk",
        ResponseTemplate::new(500),
    )
    .await;
    let report = delete(&api, &store, &[target("a", "1", Some(d))], true, true).await;
    assert_eq!(
        (
            report.device_deleted,
            report.server_deleted,
            report.errors.len()
        ),
        (1, 0, 1)
    );
}

#[test]
fn downloads_are_kept_apart_per_server() {
    let (store, dir) = (Store::in_memory().unwrap(), tempfile::tempdir().unwrap());
    saved(&store, "http://one", dir.path(), key("a", "1"));
    assert!(store.downloads("http://two").unwrap().is_empty());
}

#[test]
fn file_names_from_the_server_cannot_escape_the_folder_or_collide() {
    let root = std::path::Path::new("root");
    let at = |id: &str| download_path(root, "http://h:1", &key("..", id));
    for id in ["../../evil", "..\\evil", "C:evil", "con", "a.b"] {
        let p = at(id);
        assert_eq!(p.components().count(), 4, "{p:?}");
        assert!(
            p.components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
            "{p:?}"
        );
    }
    assert_ne!(at("A"), at("a"));
}

#[test]
fn positions_survive_a_restart_and_the_latest_unfinished_one_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.db");
    let at = |position| Listened {
        position,
        duration: 100.0,
        finished: false,
    };
    let done = Listened {
        position: 0.0,
        duration: 100.0,
        finished: true,
    };
    {
        let store = Store::open(&file).unwrap();
        assert_eq!(store.unfinished("s").unwrap(), []);
        store.save_listened("s", &key("a", "1"), at(10.0)).unwrap();
        store.save_listened("s", &key("a", "2"), at(20.0)).unwrap();
        store.save_listened("s", &key("a", "1"), at(12.5)).unwrap();
        store.save_listened("s", &key("a", "3"), done).unwrap();
        store
            .save_listened("other", &key("a", "4"), at(5.0))
            .unwrap();
    }
    let store = Store::open(&file).unwrap();
    let all = store.listened("s").unwrap();
    assert_eq!(
        (all.len(), all[&key("a", "1")], all[&key("a", "3")]),
        (3, at(12.5), done)
    );
    assert_eq!(
        store.unfinished("s").unwrap(),
        [key("a", "1"), key("a", "2")]
    );
}

#[tokio::test]
async fn processing_one_episode_uses_the_single_route_with_a_json_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/episodes/a/1/reprocess"))
        .and(body_json(json!({ "mode": "reprocess" })))
        .respond_with(ResponseTemplate::new(202).set_body_json(json!({ "jobState": "queued" })))
        .expect(1)
        .mount(&server)
        .await;
    client(&server).process("a", "1").await.unwrap();
}

#[tokio::test]
async fn episode_artwork_asks_for_the_small_image_and_follows_to_the_feed_cover() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/feeds/a/episodes/1/artwork"))
        .and(query_param("size", "thumb"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("Location", "/api/v1/feeds/a/artwork"),
        )
        .mount(&server)
        .await;
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/artwork",
        ResponseTemplate::new(200).set_body_bytes("img"),
    )
    .await;
    let art = client(&server).episode_artwork("a", "1").await.unwrap();
    assert_eq!(art.as_deref(), Some(b"img".as_slice()));
}

#[tokio::test]
async fn episodes_can_be_searched_and_sorted() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/feeds/a/episodes"))
        .and(query_param("sort_by", "title"))
        .and(query_param("sort_dir", "asc"))
        .and(query_param("search", "50% off & more"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "episodes": [] })))
        .expect(1)
        .mount(&server)
        .await;
    let q = EpisodeQuery {
        sort: Sort::TitleAz,
        search: " 50% off & more ".into(),
        ..query("a")
    };
    client(&server).episodes(&q, 0, 25).await.unwrap();
}

#[tokio::test]
async fn new_releases_mix_all_podcasts_newest_first() {
    let server = MockServer::start().await;
    // Real rows call the fields `id` and `duration` here, unlike in an episode list.
    let row = |id: &str, day: &str| {
        json!({ "id": id, "title": id, "published": format!("2026-12-{day}T03:00:00Z"),
            "status": "completed", "jobState": "idle", "duration": 60.0, "error": null })
    };
    Mock::given(path("/api/v1/feeds"))
        .and(query_param("includeLatestEpisodes", "true"))
        .and(query_param("episodesPerFeed", "10"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "feeds": [
            { "slug": "a", "latestEpisodes": [row("a2", "24"), row("a1", "01")] },
            { "slug": "b", "latestEpisodes": [row("b1", "20")] },
            { "slug": "all", "feedType": "recents", "latestEpisodes": [row("a2", "24")] },
            { "slug": "c" },
        ]})))
        .mount(&server)
        .await;
    let all = client(&server).new_releases(10).await.unwrap();
    let keys: Vec<_> = all.iter().map(|e| e.key("")).collect();
    assert_eq!(keys, [key("a", "a2"), key("b", "b1"), key("a", "a1")]);
    assert!(all[0].is_ready() && all[0].duration() == Some(60.0));
}

#[tokio::test]
async fn charts_keep_their_order_and_leave_out_shows_without_a_feed() {
    let server = MockServer::start().await;
    let entry = |id: &str, name: &str| {
        json!({ "im:name": { "label": name }, "im:artist": { "label": "Ona Marsh" },
            "im:image": [{ "label": "small" }, { "label": "big" }],
            "id": { "label": "x", "attributes": { "im:id": id } } })
    };
    mount(
        &server,
        "GET",
        "/us/rss/toppodcasts/limit=50/genre=1303/json",
        ResponseTemplate::new(200).set_body_json(json!({ "feed": { "entry": [
            entry("3", "Third"), entry("1", "First"), entry("2", "Exclusive"),
        ]}})),
    )
    .await;
    Mock::given(path("/lookup"))
        .and(query_param("id", "3,1,2"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [
                { "collectionId": 1, "feedUrl": "https://one.test/rss" },
                { "collectionId": 2 },
                { "collectionId": 3, "feedUrl": "https://three.test/rss" },
            ]})),
        )
        .mount(&server)
        .await;
    let directory = Directory::at(&server.uri()).unwrap();
    let shows = directory.top("us", Some(1303)).await.unwrap();
    let found: Vec<_> = shows.iter().map(|s| (&*s.title, &*s.feed_url)).collect();
    assert_eq!(
        found,
        [
            ("Third", "https://three.test/rss"),
            ("First", "https://one.test/rss")
        ]
    );
    assert_eq!(shows[0].artwork_url, "big");
    // An empty chart has no entries at all.
    mount(
        &server,
        "GET",
        "/us/rss/toppodcasts/limit=50/json",
        ResponseTemplate::new(200).set_body_json(json!({ "feed": {} })),
    )
    .await;
    assert!(directory.top("us", None).await.unwrap().is_empty());
}

#[tokio::test]
async fn followed_podcasts_lead_to_others_of_their_category() {
    let server = MockServer::start().await;
    // The second has the same category as the first, and the third cannot be read.
    for (slug, category) in [("a", "History"), ("b", "History"), ("d", "Comedy")] {
        let about = json!({ "slug": slug, "categories": [category] });
        let res = ResponseTemplate::new(200).set_body_json(about);
        mount(&server, "GET", &format!("/api/v1/feeds/{slug}"), res).await;
    }
    for (genre, id) in [(1487, 1), (1303, 2)] {
        let entry = json!({ "im:name": { "label": format!("Show {id}") },
            "id": { "attributes": { "im:id": id.to_string() } } });
        let known =
            json!({ "im:name": { "label": "Known" }, "id": { "attributes": { "im:id": "9" } } });
        mount(
            &server,
            "GET",
            &format!("/us/rss/toppodcasts/limit=50/genre={genre}/json"),
            ResponseTemplate::new(200).set_body_json(json!({ "feed": { "entry": [known, entry] }})),
        )
        .await;
    }
    Mock::given(path("/lookup"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [
                { "collectionId": 1, "feedUrl": "https://one.test/rss" },
                { "collectionId": 2, "feedUrl": "https://two.test/rss" },
                { "collectionId": 9, "feedUrl": "https://known.test/rss/" },
            ]})),
        )
        .mount(&server)
        .await;
    let feed = |slug: &str| {
        let source = if slug == "b" {
            "http://known.test/rss"
        } else {
            ""
        };
        serde_json::from_value::<Feed>(json!({ "slug": slug, "sourceUrl": source })).unwrap()
    };
    let feeds = ["d", "c", "b", "a"].map(feed);
    let recent = ["a".to_owned(), "b".into(), "c".into()];
    let directory = Directory::at(&server.uri()).unwrap();
    let found = suggest(&client(&server), &directory, &feeds, &recent, "us", 2, 0).await;
    let found: Vec<_> = found
        .iter()
        .map(|s| (&*s.slug, s.genre, &*s.shows[0].title, s.shows.len()))
        .collect();
    assert_eq!(found, [("a", 1487, "Show 1", 1), ("d", 1303, "Show 2", 1)]);
    let none = suggest(&client(&server), &directory, &[], &recent, "us", 2, 0).await;
    assert!(none.is_empty());
}

#[tokio::test]
async fn a_podcast_can_be_looked_at_before_it_is_added() {
    let server = MockServer::start().await;
    let feed = "<rss><channel><title>Yard</title><item><title>One</title>\
        <enclosure url='https://a.test/1.mp3'/></item></channel></rss>";
    mount(
        &server,
        "GET",
        "/rss",
        ResponseTemplate::new(200).set_body_string(feed),
    )
    .await;
    mount(
        &server,
        "GET",
        "/page",
        ResponseTemplate::new(200).set_body_string("<html>"),
    )
    .await;
    let directory = Directory::new().unwrap();
    let found = directory
        .preview(&format!("{}/rss", server.uri()))
        .await
        .unwrap();
    assert_eq!((&*found.title, found.episodes.len()), ("Yard", 1));
    for wrong in ["/page", "/gone"] {
        let e = directory
            .preview(&format!("{}{wrong}", server.uri()))
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Publisher(_)), "{e}");
    }
    assert!(directory.preview("file:///c:/secret").await.is_err());
}

#[tokio::test]
#[ignore = "asks Apple and many publishers"]
async fn popular_podcasts_can_be_looked_at() {
    let directory = std::sync::Arc::new(Directory::new().unwrap());
    let shows = directory.top("us", None).await.unwrap();
    let all = shows.into_iter().map(|show| {
        let directory = directory.clone();
        tokio::spawn(async move {
            let found = directory.preview(&show.feed_url).await;
            (show.title, found)
        })
    });
    let (mut good, mut bad) = (0, 0);
    for one in all.collect::<Vec<_>>() {
        match one.await.unwrap() {
            (name, Ok(p)) => {
                let dated = p.episodes.iter().filter(|e| e.published.is_some()).count();
                println!(
                    "{name}: {} episodes, {dated} dated, {:?}",
                    p.episodes.len(),
                    p.genre()
                );
                good += 1;
            }
            (name, Err(e)) => {
                println!("{name}: {e}");
                bad += 1;
            }
        }
    }
    assert!(good > 5 * bad, "{good} good, {bad} bad");
}

#[test]
fn up_next_keeps_its_order_per_server() {
    let db = Store::in_memory().unwrap();
    let keys = [key("b", "2"), key("a", "1"), key("c", "3")];
    db.save_up_next("one", &keys).unwrap();
    db.save_up_next("two", &keys[..1]).unwrap();
    assert_eq!(db.up_next("one").unwrap(), keys);
    db.save_up_next("one", &keys[1..]).unwrap();
    assert_eq!(db.up_next("one").unwrap(), keys[1..]);
    assert_eq!(db.up_next("two").unwrap(), keys[..1]);
}

#[test]
fn downloads_are_found_again_after_their_folder_is_renamed() {
    let db = Store::in_memory().unwrap();
    let dir = std::path::Path::new("data");
    let file = |folder: &str, id: &str| Download {
        key: key("a", id),
        title: "x".into(),
        podcast: "x".into(),
        path: dir.join(folder).join("episodes").join(id),
        bytes: 1,
    };
    db.add("s", &file("Old", "1")).unwrap();
    db.add("s", &file("Older", "2")).unwrap();
    db.files_moved(&dir.join("Old"), &dir.join("New")).unwrap();
    let mut paths: Vec<_> = db
        .downloads("s")
        .unwrap()
        .into_iter()
        .map(|d| d.path)
        .collect();
    paths.sort();
    assert_eq!(paths, [file("New", "1").path, file("Older", "2").path]);
}

#[tokio::test]
async fn show_details_join_the_api_with_the_feed_and_leave_out_secrets() {
    let server = MockServer::start().await;
    let feed: Feed = serde_json::from_value(json!({
        "slug": "a", "feedUrl": "https://public.test/a?key=feed-key"
    }))
    .unwrap();
    // A subscribed podcast has no author or categories in the API.
    let api = json!({ "slug": "a", "author": null, "categories": null, "explicit": null,
        "description": "Short", "websiteUrl": "https://freight.test" });
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a",
        ResponseTemplate::new(200).set_body_json(api),
    )
    .await;
    let xml = r#"<?xml version="1.0"?><rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"
        xmlns:podcast="https://podcastindex.org/namespace/1.0" xmlns:atom="http://www.w3.org/2005/Atom"
        xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:odd="urn:odd"><channel>
        <title>T</title><description>A longer text</description><itunes:author>Ona &amp; Co</itunes:author>
        <itunes:category text="News"><itunes:category text="Daily News"/></itunes:category>
        <atom:link href="https://public.test/a?key=feed-key" rel="self"/>
        <podcast:funding url="https://give.test">Chip in</podcast:funding>
        <podcast:person role="host" href="https://ona.test">Ona Marsh</podcast:person>
        <itunes:owner><itunes:name>Ona</itunes:name></itunes:owner>
        <item><title>One</title><description>Hi</description><content:encoded><![CDATA[<p>Hi there</p>]]></content:encoded>
        <enclosure url="https://public.test/episodes/a/1.mp3?key=feed-key"/><itunes:season>2</itunes:season>
        <itunes:episode>5</itunes:episode><itunes:episodeType>bonus</itunes:episodeType>
        <itunes:explicit>false</itunes:explicit><odd:mood level="9">calm</odd:mood></item>
        </channel></rss>"#;
    Mock::given(path("/a"))
        .and(query_param("key", "feed-key"))
        .respond_with(ResponseTemplate::new(200).set_body_string(xml))
        .mount(&server)
        .await;
    let all = client(&server).show_details(&feed).await.unwrap();
    let show = &all.show;
    assert_eq!(
        (&*show.author, &*show.description, &*show.link),
        ("Ona & Co", "A longer text", "https://freight.test")
    );
    assert_eq!(show.categories, ["News", "Daily News"]);
    assert_eq!(
        (&*show.people[0].name, &*show.funding[0].title),
        ("Ona Marsh", "Chip in")
    );
    assert_eq!(
        show.other,
        [("itunes:owner".to_owned(), "itunes:name: Ona".to_owned())]
    );
    let one = &all.episodes["1"];
    assert_eq!(
        (one.season, one.number, &*one.kind),
        (Some(2), Some(5), "bonus")
    );
    assert_eq!(
        (&*one.description, one.explicit),
        ("<p>Hi there</p>", Some(false))
    );
    assert_eq!(
        one.other,
        [("odd:mood".to_owned(), "calm, level: 9".to_owned())]
    );
    assert!(!format!("{all:?}").contains("feed-key"));
    // Nothing is lost on the way through the database.
    let db = Store::in_memory().unwrap();
    db.save_details("s", &key("a", "1"), one).unwrap();
    assert_eq!(db.details("s", &key("a", "1")).unwrap().as_ref(), Some(one));
}

#[tokio::test]
async fn episode_details_bring_chapters_and_transcript() {
    let server = MockServer::start().await;
    let feed: Feed = serde_json::from_value(json!({ "slug": "a" })).unwrap();
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/episodes/1",
        ResponseTemplate::new(200).set_body_json(json!({
            "id": "1", "episodeId": "1", "title": "One", "status": "completed", "seasonNumber": 3,
            "transcript": "Hello", "chaptersAvailable": true, "fileSize": 9, "newDuration": 60.0
        })),
    )
    .await;
    mount(
        &server,
        "GET",
        "/episodes/a/1/chapters.json",
        ResponseTemplate::new(200).set_body_json(json!({ "version": "1.2.0", "chapters": [
            { "startTime": 0, "title": "Intro" }, { "startTime": 61.5, "title": null, "img": "x" },
            { "startTime": 90, "title": "Yard", "img": "http://far.test/episodes/a/1/chapter-images/0a.jpg?key=k" },
            { "startTime": 99, "title": "Hump", "img": "https://pub.test/hump.png" }
        ]})),
    )
    .await;
    let (episode, d) = client(&server).episode_details(&feed, "1").await.unwrap();
    assert!(episode.is_ready() && episode.key("") == key("a", "1"));
    assert_eq!(
        (d.season, &*d.transcript, d.file_size),
        (Some(3), "Hello", Some(9))
    );
    assert_eq!((d.chapters.len(), d.chapters[1].start_time), (4, 61.5));
    let images: Vec<_> = d.chapters.iter().map(|c| &*c.image).collect();
    assert_eq!(images, ["", "", "0a.jpg", "https://pub.test/hump.png"]);
    let path = "/api/v1/feeds/a/episodes/1/chapter-images/0a.jpg";
    mount(
        &server,
        "GET",
        path,
        ResponseTemplate::new(200).set_body_bytes([1, 2]),
    )
    .await;
    let picture = client(&server)
        .chapter_image(None, &key("a", "1"), "0a.jpg")
        .await;
    assert_eq!(picture.unwrap(), Some(vec![1, 2]));
    // A publisher is not asked with the server's token.
    let other = client(&server)
        .chapter_image(None, &key("a", "1"), images[3])
        .await;
    assert_eq!(other.unwrap(), None);
}

/// Answers like Flask's `send_file`, which supports partial requests.
fn ranged(audio: Vec<u8>) -> impl Fn(&wiremock::Request) -> ResponseTemplate {
    move |req| {
        let range = req.headers["range"].to_str().unwrap();
        let (from, to) = range
            .strip_prefix("bytes=")
            .unwrap()
            .split_once('-')
            .unwrap();
        let from: usize = from.parse().unwrap();
        let to = (to.parse::<usize>().unwrap() + 1).min(audio.len());
        ResponseTemplate::new(206)
            .insert_header(
                "content-range",
                format!("bytes {from}-{}/{}", to - 1, audio.len()),
            )
            .set_body_bytes(&audio[from..to])
    }
}

const AUDIO: &str = "/api/v1/feeds/a/episodes/1/processed.mp3";

fn read_at(remote: &Remote, at: u64, size: usize) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut reader = remote.reader(Default::default());
    reader.seek(SeekFrom::Start(at))?;
    let mut out = vec![0; size];
    reader.read_exact(&mut out)?;
    Ok(out)
}

#[tokio::test(flavor = "multi_thread")]
async fn streaming_reads_any_part_without_fetching_all_of_it() {
    let server = MockServer::start().await;
    let audio: Vec<u8> = (0..20_000_000_u32).map(|i| (i / 7) as u8).collect();
    Mock::given(path(AUDIO))
        .and(header("Authorization", "Bearer mp_test"))
        .respond_with(ranged(audio.clone()))
        .mount(&server)
        .await;
    let client = client(&server);
    let read = tokio::task::spawn_blocking(move || {
        let remote = Remote::open(&client, &key("a", "1")).unwrap();
        // Across the edge between two pieces, then the very end.
        let edge = read_at(&remote, 15_728_000, 2000).unwrap();
        let end = read_at(&remote, 19_999_000, 1000).unwrap();
        assert!(read_at(&remote, 19_999_500, 1000).is_err());
        (edge, end, remote.error())
    });
    let (edge, end, error) = read.await.unwrap();
    assert!(edge == audio[15_728_000..15_730_000] && end == audio[19_999_000..]);
    assert_eq!(error, None);
    let asked = server.received_requests().await.unwrap().len();
    assert!(asked < 20, "{asked} of 39 pieces");
}

#[tokio::test(flavor = "multi_thread")]
async fn streaming_survives_a_hiccup_and_a_server_without_partial_requests() {
    let server = MockServer::start().await;
    Mock::given(path(AUDIO))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path(AUDIO))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7; 700_000]))
        .mount(&server)
        .await;
    let client = client(&server);
    let read = tokio::task::spawn_blocking(move || {
        let remote = Remote::open(&client, &key("a", "1")).unwrap();
        read_at(&remote, 600_000, 100_000)
    });
    assert_eq!(read.await.unwrap().unwrap(), vec![7; 100_000]);
}

#[tokio::test(flavor = "multi_thread")]
async fn streaming_a_missing_episode_fails_at_once_with_the_reason() {
    let server = MockServer::start().await;
    let client = client(&server);
    let read = tokio::task::spawn_blocking(move || {
        let remote = Remote::open(&client, &key("a", "1")).unwrap();
        (read_at(&remote, 0, 10).is_err(), remote.error())
    });
    let (failed, error) = read.await.unwrap();
    assert!(failed && matches!(error, Some(Error::NotFound(_))));
}

#[tokio::test]
async fn what_the_server_does_with_a_podcast_is_read_and_set() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/feeds"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "feeds": [
            { "slug": "a", "processingMode": "keep_content" },
            { "slug": "b", "processingMode": "standard" },
            { "slug": "c", "processingMode": "backwards" },
            { "slug": "d" },
        ]})))
        .mount(&server)
        .await;
    let answers = [
        (
            "PATCH",
            "/api/v1/feeds/a",
            json!({ "processingMode": "passthrough" }),
        ),
        (
            "POST",
            "/api/v1/feeds",
            json!({ "sourceUrl": "https://x.test/1" }),
        ),
        (
            "POST",
            "/api/v1/feeds",
            json!({ "sourceUrl": "https://x.test/2", "processingMode": "keep_content" }),
        ),
    ];
    for (how, at, body) in answers {
        Mock::given(method(how))
            .and(path(at))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = client(&server);
    let modes: Vec<_> = client
        .feeds()
        .await
        .unwrap()
        .iter()
        .map(|f| f.mode)
        .collect();
    assert_eq!(
        modes,
        [Some(Mode::KeepContent), Some(Mode::Standard), None, None]
    );
    client.set_mode("a", Mode::Passthrough).await.unwrap();
    client
        .add_feed("https://x.test/1", Mode::Standard)
        .await
        .unwrap();
    client
        .add_feed("https://x.test/2", Mode::KeepContent)
        .await
        .unwrap();
}

#[tokio::test]
async fn podcasts_are_imported_exported_and_removed() {
    let server = MockServer::start().await;
    let done = json!({ "imported": 2, "skipped": 1, "failed": 0, "feeds": {} });
    Mock::given(method("POST"))
        .and(path("/api/v1/feeds/import-opml"))
        .respond_with(ResponseTemplate::new(201).set_body_json(done))
        .mount(&server)
        .await;
    mount(
        &server,
        "DELETE",
        "/api/v1/feeds/a",
        ResponseTemplate::new(200),
    )
    .await;
    Mock::given(path("/api/v1/feeds/export-opml"))
        .and(query_param("mode", "original"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<opml/>"))
        .mount(&server)
        .await;
    let client = client(&server);
    let report = client.import_opml(b"<opml>x</opml>").await.unwrap();
    assert_eq!((report.imported, report.skipped, report.failed), (2, 1, 0));
    let sent = &server.received_requests().await.unwrap()[0];
    let kind = sent.headers["content-type"].to_str().unwrap();
    let mark = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
    let body = String::from_utf8(sent.body.clone()).unwrap();
    assert!(
        body.starts_with(&format!("--{mark}\r\n"))
            && body.ends_with(&format!("\r\n--{mark}--\r\n"))
    );
    assert!(body.contains("name=\"opml\"; filename=\"podcasts.opml\"\r\n"));
    assert!(body.contains("\r\n\r\n<opml>x</opml>\r\n"));
    client.remove_feed("a").await.unwrap();
    assert_eq!(client.export_opml().await.unwrap(), b"<opml/>");
}

#[tokio::test]
async fn deleting_waits_when_the_server_limits_calls_and_names_what_is_gone() {
    let server = MockServer::start().await;
    let at = "/api/v1/feeds/a/episodes/bulk";
    Mock::given(path(at))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let answer = json!({ "queued": 1, "skipped": 1, "skippedEpisodes": [{ "episodeId": "2" }] });
    Mock::given(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    let targets = [target("a", "1", None), target("a", "2", None)];
    let report = delete(&client(&server), &store, &targets, false, true).await;
    assert_eq!(
        (report.deleted, report.errors.len()),
        (vec![key("a", "1")], 0)
    );
}

#[test]
fn bookmarks_and_marks_are_kept_per_server() {
    let store = Store::in_memory().unwrap();
    for (at, title) in [(90.0, "Later"), (10.0, "Sooner")] {
        store
            .add_bookmark("s", &key("a", "1"), at, title, Sound::Unknown)
            .unwrap();
    }
    let all = store.bookmarks("s").unwrap();
    assert_eq!((all[0].title.as_str(), all[0].position), ("Sooner", 10.0));
    store.remove_bookmark(all[0].id).unwrap();
    assert_eq!(store.bookmarks("s").unwrap().len(), 1);
    assert!(store.bookmarks("other").unwrap().is_empty());
    store
        .set_mark("s", &key("a", "1"), Mark::Starred, true)
        .unwrap();
    store
        .set_mark("s", &key("a", "2"), Mark::Starred, true)
        .unwrap();
    store
        .set_mark("s", &key("a", "2"), Mark::Archived, true)
        .unwrap();
    store
        .set_mark("s", &key("a", "2"), Mark::Starred, false)
        .unwrap();
    assert_eq!(store.marked("s", Mark::Starred).unwrap(), [key("a", "1")]);
    assert_eq!(store.marked("s", Mark::Archived).unwrap(), [key("a", "2")]);
}

fn login_page(server_says: ResponseTemplate) -> Mock {
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/login"))
        .and(body_json(json!({ "password": " spaces count " })))
        .respond_with(server_says)
}

#[tokio::test]
async fn a_password_becomes_a_token_and_the_login_ends() {
    let server = MockServer::start().await;
    let welcome = ResponseTemplate::new(200)
        .set_body_json(json!({ "authenticated": true }))
        .append_header("Set-Cookie", "session=abc; HttpOnly; Path=/")
        .append_header("Set-Cookie", "minuspod_csrf=xyz; Path=/");
    login_page(welcome).expect(1).mount(&server).await;
    let known = json!({ "tokens": [
        { "id": 4, "name": "subcast on DESK", "prefix": "oldoldol" },
        { "id": 5, "name": "Backup script", "prefix": "12345678" },
    ]});
    let known = ResponseTemplate::new(200).set_body_json(known);
    mount(&server, "GET", "/api/v1/auth/tokens", known).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/tokens"))
        .and(header("X-CSRF-Token", "xyz"))
        .and(header("Cookie", "minuspod_csrf=xyz; session=abc"))
        .and(body_json(json!({ "name": "SubCast on DESK (2)" })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "token": "mp_new" })))
        .expect(1)
        .mount(&server)
        .await;
    // Only the token this device had is revoked.
    let ok = || ResponseTemplate::new(200).set_body_json(json!({}));
    mount(&server, "DELETE", "/api/v1/auth/tokens/4", ok()).await;
    mount(&server, "POST", "/api/v1/auth/logout", ok()).await;
    let old = Token::new("mp_oldoldolREST");
    let name = "SubCast on DESK";
    let client = Client::sign_in(&server.uri(), " spaces count ", name, old.as_ref()).await;
    assert_eq!(client.unwrap().token().unwrap().expose(), "mp_new");
}

#[tokio::test]
async fn a_password_is_refused_not_needed_or_not_sent_on() {
    let sign_in = async |says| {
        let server = MockServer::start().await;
        login_page(says).mount(&server).await;
        let client = Client::sign_in(&server.uri(), " spaces count ", "x", None).await;
        let requests = server.received_requests().await.unwrap().len();
        (client.map(|c| c.token().is_some()), requests)
    };
    let wrong = ResponseTemplate::new(401).set_body_json(json!({ "error": "Invalid password" }));
    assert_eq!(sign_in(wrong).await, (Err(Error::WrongPassword), 1));
    let open = ResponseTemplate::new(200).set_body_json(json!({ "authenticated": true }));
    assert_eq!(sign_in(open).await, (Ok(false), 1));
    let moved = ResponseTemplate::new(308).append_header("Location", "/elsewhere");
    assert_eq!(sign_in(moved).await, (Err(Error::Moved), 1));
    let wait = ResponseTemplate::new(429).append_header("Retry-After", "40");
    let limited = Error::RateLimited {
        retry_after_secs: Some(40),
    };
    assert_eq!(sign_in(wait).await, (Err(limited), 1));
}

#[tokio::test]
async fn cuts_are_listed_and_decided_in_the_servers_words() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/detections"))
        .and(query_param("status", "needs_review"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "detections": [
                { "feedSlug": "a", "feedTitle": "Paper Rivers", "episodeId": "1",
                  "episodeTitle": "Lock by lock", "hasOriginalAudio": true, "episodeDuration": 3000.5,
                  "start": 60.0, "end": 90.5, "confidence": 0.9, "sponsor": "Rope", "reason": "Code",
                  "patternId": 7, "holdReason": "max_duration", "status": "pending",
                  "resolution": "unresolved" },
                { "feedSlug": "a", "feedTitle": null, "episodeId": "2", "episodeTitle": null,
                  "start": 1, "end": 2, "status": "accepted", "resolution": "dismissed",
                  "actionApplied": "keep", "sponsor": null, "confidence": null },
            ],
            "total": 51, "page": 1, "totalPages": 2, "counts": { "needsReview": 51 },
        })))
        .mount(&server)
        .await;
    let client = client(&server);
    let page = client.cuts(CutKind::Held, 1).await.unwrap();
    assert_eq!((page.total, page.waiting, page.more), (51, 51, true));
    let [held, cut] = &page.cuts[..] else {
        panic!()
    };
    assert_eq!(held.held, "Longer than this podcast allows");
    assert_eq!(
        (held.decided, held.original, held.settled),
        (None, true, false)
    );
    assert_eq!(
        (cut.decided, cut.original, cut.settled),
        (Some(false), false, true)
    );
    assert_eq!(cut.held, "");

    let said = async |cut: &Cut, ad, body: serde_json::Value| {
        let _wanted = Mock::given(method("POST"))
            .and(path(format!(
                "/api/v1/episodes/a/{}/corrections",
                cut.key.episode_id
            )))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "message": "ok" })))
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        client.decide(cut, ad).await.unwrap();
    };
    let of =
        json!({ "start": 60.0, "end": 90.5, "pattern_id": 7, "sponsor": "Rope", "reason": "Code" });
    said(held, None, json!({ "type": "reject", "original_ad": of })).await;
    said(
        held,
        Some((60.0, 90.5)),
        json!({ "type": "confirm", "original_ad": of }),
    )
    .await;
    let trimmed = json!({ "type": "confirm", "original_ad": of, "adjusted_start": 61.0, "adjusted_end": 90.5 });
    said(held, Some((61.0, 90.5)), trimmed).await;
    let moved = json!({ "type": "adjust", "original_ad": { "start": 1.0, "end": 2.0 },
                        "adjusted_start": 0.5, "adjusted_end": 2.0 });
    said(cut, Some((0.5, 2.0)), moved).await;
}

#[tokio::test]
async fn waveforms_words_and_recuts_are_read() {
    let server = MockServer::start().await;
    let ok = |body| ResponseTemplate::new(200).set_body_json(body);
    Mock::given(path("/api/v1/feeds/a/episodes/1/peaks"))
        .and(query_param("start", "10.0"))
        .and(query_param("end", "170.0"))
        .and(query_param("resolution_ms", "1000"))
        .respond_with(ok(
            json!({ "resolutionMs": 1000, "peaks": [0.1, -0.5, 0.25] }),
        ))
        .mount(&server)
        .await;
    let segments = json!({ "segments": [{ "start": 1.0, "end": 2.0, "text": "Hi", "words": [] }] });
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/episodes/1/original-segments",
        ok(segments),
    )
    .await;
    let waiting =
        json!({ "count": 2, "episodes": [{ "recutReady": true }, { "recutReady": false }] });
    mount(
        &server,
        "GET",
        "/api/v1/episodes/pending-recuts",
        ok(waiting),
    )
    .await;
    let applied = json!({ "queued": 1, "skipped": 1, "chaptersRebuilding": 0 });
    mount(
        &server,
        "POST",
        "/api/v1/episodes/pending-recuts/apply",
        ok(applied),
    )
    .await;
    let client = client(&server);
    let key = key("a", "1");
    let loud = client.loudness(&key, 10.0, 170.0).await.unwrap();
    assert_eq!(loud, [0.2, 1.0, 0.5]);
    assert_eq!(client.original_words(&key).await.unwrap()[0].text, "Hi");
    let recuts = client.recuts().await.unwrap();
    assert_eq!((recuts.episodes, recuts.ready), (2, 1));
    assert_eq!(client.apply_recuts().await.unwrap(), 1);
}

#[tokio::test]
async fn what_runs_is_named_even_with_nothing_waiting() {
    let server = MockServer::start().await;
    let ok = |body| ResponseTemplate::new(200).set_body_json(body);
    let known = json!({ "slug": "a", "episodeId": "1", "title": "One", "podcastName": "A",
        "stage": "pass1:transcribing", "progress": 20, "startedAt": 1798675200.5, "elapsed": 60.2,
        "runId": "r", "lane": "main", "stageDetail": { "processed": 894.2, "total": 2706, "unit": "seconds" } });
    let status =
        json!({ "currentJob": known, "jobs": [known], "queueLength": 0, "queuedEpisodes": [] });
    mount(&server, "GET", "/api/v1/status", ok(status)).await;
    let rows = json!([
        { "episodeId": "1", "slug": "a", "title": "One", "podcast": "A", "stage": "pass1:transcribing",
          "startedAt": "2026-12-31T00:00:00Z", "lane": "main", "queueTotal": 0 },
        { "episodeId": "2", "slug": "a", "title": "Two", "podcast": "A", "stage": null,
          "startedAt": null, "lane": "main", "queueTotal": 0 },
    ]);
    mount(&server, "GET", "/api/v1/episodes/processing", ok(rows)).await;
    let status = client(&server).status_in_order().await.unwrap();
    let jobs: Vec<_> = status
        .jobs
        .iter()
        .map(|j| (&*j.title, j.progress))
        .collect();
    // The one that both name keeps how far it is.
    assert_eq!(jobs, [("One", 20.0), ("Two", 0.0)]);
    assert!(status.queued_episodes.is_empty());
}

#[tokio::test]
async fn the_log_of_a_run_is_asked_for_by_its_id_if_known() {
    let server = MockServer::start().await;
    let at = "/api/v1/feeds/a/episodes/1/runs/1/log";
    let log = |msg: &str| {
        let line = json!({ "ts": "2026-12-31T05:00:00Z", "level": "INFO", "msg": msg });
        ResponseTemplate::new(200).set_body_json(json!({ "lines": [line], "truncated": false }))
    };
    Mock::given(path(at))
        .and(query_param("history_id", "8"))
        .respond_with(log("full run"))
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path(at))
        .and(wiremock::matchers::query_param_is_missing("history_id"))
        .respond_with(log("some run"))
        .expect(1)
        .mount(&server)
        .await;
    let (client, key) = (client(&server), key("a", "1"));
    let by_id = client.run_log(&key, 1, Some(8)).await.unwrap();
    assert_eq!(by_id.lines[0].text, "full run");
    let by_number = client.run_log(&key, 1, None).await.unwrap();
    assert_eq!(by_number.lines[0].text, "some run");
}

#[tokio::test]
async fn work_is_shown_while_the_status_is_refused() {
    let server = MockServer::start().await;
    let ok = |body| ResponseTemplate::new(200).set_body_json(body);
    let refused = ResponseTemplate::new(429).insert_header("retry-after", "1190");
    mount(&server, "GET", "/api/v1/status", refused).await;
    let client = client(&server);
    // With no list either, the reason is the first one.
    let e = client.status_in_order().await.unwrap_err();
    assert!(matches!(e, Error::RateLimited { .. }));

    let rows = json!([
        { "episodeId": "1", "slug": "a", "title": "One", "podcast": "A", "stage": "pass1:transcribing",
          "startedAt": "2026-12-31T00:00:00Z", "lane": "main" },
        { "episodeId": "2", "slug": "a", "title": "Two", "podcast": "A", "stage": "queued", "priority": 5 },
    ]);
    mount(&server, "GET", "/api/v1/episodes/processing", ok(rows)).await;
    let far = json!({ "state": "processing", "stage": "pass1:transcribing", "progress": 31.5,
        "startedAt": "2026-12-31T00:00:00Z",
        "stageDetail": { "processed": 894.2, "total": 2706, "unit": "seconds" } });
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/episodes/1/progress",
        ok(far),
    )
    .await;
    let status = client.status_in_order().await.unwrap();
    assert_eq!((status.jobs.len(), status.queue_length), (1, 1));
    assert_eq!(status.jobs[0].progress, 31.5);
    assert!(status.jobs[0].stage_detail.is_some());
    assert_eq!(status.queued_episodes[0].title, "Two");
    // It was told to wait, so it did not ask for the status again.
    let all = server.received_requests().await.unwrap();
    let asked = all.iter().filter(|r| r.url.path() == "/api/v1/status");
    assert_eq!(asked.count(), 1);
}

#[tokio::test]
async fn the_line_is_read_and_changed() {
    let server = MockServer::start().await;
    let ok = |body| ResponseTemplate::new(200).set_body_json(body);
    let status = json!({ "jobs": [], "queueLength": 3, "queuedEpisodes": [] });
    mount(&server, "GET", "/api/v1/status", ok(status)).await;
    let line = json!([
        { "episodeId": "0", "slug": "a", "title": "Runs", "podcast": "A", "stage": "pass1", "startedAt": null },
        { "episodeId": "1", "slug": "a", "title": "One", "podcast": "A", "stage": "queued", "priority": 20 },
        { "episodeId": "2", "slug": "a", "title": "Two", "podcast": "A", "stage": "queued", "priority": 5 },
        { "episodeId": "3", "slug": "a", "title": "Three", "podcast": "A", "stage": "queued", "priority": null },
    ]);
    Mock::given(path("/api/v1/episodes/processing"))
        .respond_with(ok(line))
        .expect(3)
        .mount(&server)
        .await;
    for (id, priority) in [("2", 21), ("1", 4)] {
        Mock::given(method("POST"))
            .and(path(format!(
                "/api/v1/feeds/a/episodes/{id}/queue-priority"
            )))
            .and(body_json(json!({ "priority": priority })))
            .respond_with(ok(json!({ "priority": priority })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = client(&server);
    let status = client.status_in_order().await.unwrap();
    let ids = status
        .queued_episodes
        .iter()
        .map(|j| (&*j.episode_id, j.priority));
    let ids: Vec<_> = ids.collect();
    assert_eq!(ids, [("1", Some(20)), ("2", Some(5)), ("3", None)]);
    // The plain status did not name the one that runs.
    let running: Vec<_> = status.jobs.iter().map(|j| &*j.title).collect();
    assert_eq!(running, ["Runs"]);
    client.move_in_line(&key("a", "2"), true).await.unwrap();
    client.move_in_line(&key("a", "1"), false).await.unwrap();
}

#[tokio::test]
async fn new_episodes_are_looked_for() {
    let server = MockServer::start().await;
    let one = json!({ "slug": "a", "outcome": { "success": true, "status": "updated", "new_episodes": 2, "error": null } });
    let all = json!({ "success": false, "outcomes": {
        "a": { "success": true, "status": "updated", "new_episodes": 3 },
        "b": { "success": false, "status": "fetch_failed", "new_episodes": 0 },
        "c": { "success": false, "status": "parse_backoff", "new_episodes": 0 } } });
    let answer = |status, body| ResponseTemplate::new(status).set_body_json(body);
    mount(&server, "POST", "/api/v1/feeds/a/refresh", answer(200, one)).await;
    mount(&server, "POST", "/api/v1/feeds/refresh", answer(207, all)).await;
    let client = client(&server);
    let found = client.check_feed("a").await.unwrap();
    assert_eq!((found.new, found.failed), (2, 0));
    let found = client.check_feeds().await.unwrap();
    assert_eq!((found.new, found.failed), (3, 1));
}

#[tokio::test]
async fn a_missed_ad_is_found_and_marked() {
    let server = MockServer::start().await;
    let ok = |body| ResponseTemplate::new(200).set_body_json(body);
    let about =
        json!({ "title": "Lock by lock", "hasOriginalAudio": true, "originalDuration": 100.0 });
    mount(&server, "GET", "/api/v1/feeds/a/episodes/1", ok(about)).await;
    let ad = "This hour is brought to you by Rope, the finest rope there is. Use code LOCK.";
    let words = json!({ "segments": [
        { "start": 0.0, "end": 10.0, "text": "Hello and welcome aboard." },
        { "start": 10.0, "end": 50.0, "text": "An ad that was cut before." },
        { "start": 50.0, "end": 80.0, "text": ad },
        { "start": 80.0, "end": 100.0, "text": "And we are back." } ] });
    let after = json!({ "segments": [
        { "start": 0.0, "end": 10.0, "text": "Hello and welcome aboard." },
        { "start": 10.0, "end": 40.0, "text": ad } ] });
    let at = |name| format!("/api/v1/feeds/a/episodes/1/{name}");
    Mock::given(path(at("original-segments")))
        .respond_with(ok(words))
        .expect(3)
        .mount(&server)
        .await;
    mount(&server, "GET", &at("final-segments"), ok(after)).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/episodes/a/1/corrections"))
        .and(body_json(json!({ "type": "create", "start": 50.0, "end": 80.0, "sponsor": "Rope", "text_template": ad })))
        .respond_with(ok(json!({ "message": "New ad marker created" })))
        .expect(1)
        .mount(&server)
        .await;
    let client = client(&server);
    let key = key("a", "1");
    let cut = client.missed(&key, 25.0).await.unwrap();
    assert_eq!((cut.start, cut.end, cut.original), (50.0, 80.0, true));
    client.mark_ad(&key, (50.0, 80.0), " Rope ").await.unwrap();
    let short = client.mark_ad(&key, (0.0, 9.0), "Rope").await;
    assert_eq!(short, Err(Error::TooShort));
}

#[tokio::test]
async fn several_missed_ads_are_marked_and_cut_at_once() {
    use minuspod_core::{Spot, ad_spots};
    let server = MockServer::start().await;
    let ok = |body| ResponseTemplate::new(200).set_body_json(body);
    // One ad of 40 seconds is gone, with 2 seconds of another sound in its place.
    let about = json!({ "title": "Lock by lock", "hasOriginalAudio": true,
        "originalDuration": 300.0, "newDuration": 262.0,
        "adMarkers": [{ "start": 10.0, "end": 50.0 }],
        "pendingReviewMarkers": [{ "start": 200.0, "end": 230.0, "sponsor": "Oilcan" }],
        "rejectedAdMarkers": [{ "start": 90.0, "end": 110.0, "sponsor": "Said to be none" },
            { "start": 120.0, "end": 150.0, "sponsor": "Bolt", "autoClosed": true }] });
    let often = |at: String, body| {
        let mock = Mock::given(path(at)).and(method("GET"));
        mock.respond_with(ok(body)).mount(&server)
    };
    often("/api/v1/feeds/a/episodes/1".into(), about).await;
    let rope =
        "This hour is brought to you by Rope, the finest rope. Use code LOCK for a free trial.";
    let oil = "Oilcan keeps every hinge quiet for years, and so on and so on.";
    let words = json!({ "segments": [
        { "start": 0.0, "end": 10.0, "text": "Hello and welcome aboard." },
        { "start": 50.0, "end": 80.0, "text": rope },
        { "start": 80.0, "end": 200.0, "text": "And we are back." },
        { "start": 200.0, "end": 230.0, "text": oil } ] });
    let after = json!({ "segments": [
        { "start": 0.0, "end": 10.0, "text": "Hello and welcome aboard." },
        { "start": 12.0, "end": 42.0, "text": rope } ] });
    let at = |name| format!("/api/v1/feeds/a/episodes/1/{name}");
    often(at("original-segments"), words).await;
    often(at("final-segments"), after).await;
    for (start, end, sponsor, text) in [(50.0, 80.0, "Rope", rope), (200.0, 230.0, "Oilcan", oil)] {
        Mock::given(method("POST"))
            .and(path("/api/v1/episodes/a/1/corrections"))
            .and(body_json(json!({ "type": "create", "start": start, "end": end, "sponsor": sponsor, "text_template": text })))
            .respond_with(ok(json!({ "message": "New ad marker created" })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = client(&server);
    let (key, store) = (key("a", "1"), Store::in_memory().unwrap());
    let found = ad_spots(&client, &store, &key).await.unwrap();
    let places: Vec<_> = found.all.iter().map(|s| (s.start, s.end)).collect();
    assert_eq!(places, [(12.0, 42.0), (82.0, 112.0), (162.0, 192.0)]);
    let names: Vec<_> = found.all.iter().map(|s| s.sponsor.as_str()).collect();
    assert_eq!(names, ["Rope", "Bolt", "Oilcan"]);
    // One that is too short keeps the others from being sent too.
    let mut all = found.all;
    all.remove(1);
    let mut wrong = all.clone();
    wrong.push(Spot {
        start: 0.0,
        end: 9.0,
        sponsor: "No".into(),
    });
    let told = client.mark_ads(&key, &wrong, 262.0).await;
    assert_eq!(told, Err(Error::TooShort));
    let told = client.mark_ads(&key, &all, 300.0).await;
    assert_eq!(told, Err(Error::OtherVersion));
    // Nothing answers the request to cut it again. The ads are noted all the same.
    let told = client.mark_ads(&key, &all, 262.0).await;
    assert!(matches!(told, Ok(Some(_))), "{told:?}");
}

#[tokio::test]
async fn an_answer_that_breaks_off_is_not_called_unreadable() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let _ = socket.read(&mut [0; 4096]).await;
            let half = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                Content-Length: 900\r\n\r\n{\"feeds\": [";
            let _ = socket.write_all(half.as_bytes()).await;
        }
    });
    let e = Client::new(&address, None)
        .unwrap()
        .feeds()
        .await
        .unwrap_err();
    assert!(matches!(e, Error::Network(_)), "{e}");
}

#[tokio::test]
async fn deleting_tells_what_was_gone_already_from_what_is_busy() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/api/v1/feeds/a/episodes/bulk",
        ResponseTemplate::new(200).set_body_json(json!({ "queued": 1, "skipped": 2 })),
    )
    .await;
    let episode = |id: &str, status: &str| json!({ "episodeId": id, "title": id, "status": status, "jobState": "idle" });
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/episodes",
        ResponseTemplate::new(200).set_body_json(json!({
            "episodes": [
                episode("1", "discovered"),
                episode("2", "discovered"),
                episode("3", "processing"),
                episode("4", "completed"),
            ],
            "total": 4,
        })),
    )
    .await;
    let store = Store::in_memory().unwrap();
    let targets = ["1", "2", "3"].map(|id| target("a", id, None));
    let report = delete(&client(&server), &store, &targets, false, true).await;
    assert_eq!(
        (
            report.server_deleted,
            report.already_gone,
            report.server_skipped
        ),
        (1, 1, 1)
    );
    assert_eq!(report.deleted, [key("a", "1"), key("a", "2")]);
}

#[tokio::test]
async fn the_shape_of_an_episode_leaves_out_its_ads_and_is_asked_for_once() {
    let server = MockServer::start().await;
    let ok = |body| ResponseTemplate::new(200).set_body_json(body);
    // 1000 seconds, with 100 seconds of loud ads that were cut out.
    let peaks: Vec<f32> = (0..1000)
        .map(|i| if (200..300).contains(&i) { 1.0 } else { 0.3 })
        .collect();
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/episodes/1",
        ok(json!({
            "originalDuration": 1000.0, "newDuration": 900.0,
            "adMarkers": [{ "start": 200.0, "end": 300.0, "was_cut": true }],
        })),
    )
    .await;
    mount(
        &server,
        "GET",
        "/api/v1/feeds/a/episodes/1/peaks",
        ok(json!({ "resolutionMs": 1000, "peaks": peaks })),
    )
    .await;
    let (client, store) = (client(&server), Store::in_memory().unwrap());
    let known = key("a", "1");
    let ask = |length| wave(&client, &store, &known, None, length, false);
    let first = ask(None).await.unwrap().expect("a shape");
    assert_eq!((first.length, first.peaks.len()), (900.0, 900));
    // Without the ads all of it is equally loud.
    assert!(first.peaks.iter().all(|p| *p == 255));
    // Each request may come once only.
    assert_eq!(ask(Some(900.4)).await.unwrap(), Some(first));

    // The server has no such episode, and nothing was downloaded.
    let gone = wave(&client, &store, &key("a", "2"), None, None, true).await;
    assert!(!matches!(gone, Ok(Some(_))));
}

#[tokio::test]
async fn trouble_names_failed_episodes_and_stuck_podcasts() {
    let server = MockServer::start().await;
    let ok = |body| ResponseTemplate::new(200).set_body_json(body);
    let feeds = json!({ "feeds": [
        { "slug": "a", "title": "Night Freight", "statusCounts": { "failed": 1, "permanently_failed": 2 },
          "consecutiveRefreshFailures": 1, "lastRefreshError": null },
        { "slug": "b", "title": "Small Claims", "statusCounts": { "failed": 0 },
          "consecutiveRefreshFailures": 12, "lastRefreshError": "404 Not Found",
          "lastRefreshOkAt": "2026-12-19T03:00:00Z", "nextRefreshAt": null },
        { "slug": "r", "title": "Recent", "feedType": "recents", "statusCounts": { "failed": 3 } },
    ]});
    mount(&server, "GET", "/api/v1/feeds", ok(feeds)).await;
    for (status, list) in [
        (
            "failed",
            json!([{ "episodeId": "1", "title": "One", "status": "failed", "error": "Rate limited" }]),
        ),
        (
            "permanently_failed",
            json!([
                { "episodeId": "2", "title": "Two", "status": "permanently_failed", "error": null },
                { "episodeId": "3", "title": "Three", "status": "permanently_failed", "jobState": "queued" },
            ]),
        ),
    ] {
        Mock::given(path("/api/v1/feeds/a/episodes"))
            .and(query_param("status", status))
            .respond_with(ok(json!({ "episodes": list, "total": 9 })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let queue = json!({ "items": [
        { "podcastSlug": "a", "episodeId": "1", "status": "failed", "updatedAt": "2026-12-28T05:00:00Z" } ]});
    mount(&server, "GET", "/api/v1/system/queue", ok(queue)).await;
    let history = json!({ "history": [
        { "podcastSlug": "a", "episodeId": "2", "processedAt": "2026-12-28T06:00:00Z" },
        { "podcastSlug": "a", "episodeId": "2", "processedAt": "2026-12-20T06:00:00Z" } ]});
    mount(&server, "GET", "/api/v1/history", ok(history)).await;

    let t = client(&server).trouble().await.unwrap();
    let ids: Vec<_> = t.episodes.iter().map(FailedEpisode::key).collect();
    assert_eq!(ids, [key("a", "2"), key("a", "1")]);
    assert_eq!(t.episodes[0].outlook(), Some("The server has given up"));
    assert_eq!(t.episodes[0].reason(), "The server gives no reason");
    assert_eq!(t.episodes[0].when, local_time("2026-12-28T06:00:00Z"));
    assert!(t.episodes[1].again);
    assert_eq!(t.episodes[1].reason(), "Rate limited");
    assert_eq!((t.feeds.len(), t.feeds[0].times), (1, 12));
    assert_eq!(t.feeds[0].why, "404 Not Found");
    assert!(t.feeds[0].worked.is_some() && t.feeds[0].next.is_none());
}

#[tokio::test]
async fn chores_are_listed_and_started() {
    let server = MockServer::start().await;
    let jobs = json!({ "jobs": [
        { "name": "geo_lookup", "description": "x", "triggerable": false, "lastRunAt": null, "lastOk": null,
          "lastDetail": null, "requestedAt": null },
        { "name": "community_outbox_drain", "description": "x", "triggerable": true,
          "lastRunAt": "2026-12-28T05:00:00Z", "lastOk": false, "lastDetail": "Timed out",
          "requestedAt": "2026-12-28T06:00:00Z" },
        { "name": "polish_brass", "description": "Polishes the brass.", "triggerable": false,
          "lastRunAt": "2026-12-28T05:00:00Z", "lastOk": true },
    ]});
    let ok = ResponseTemplate::new(200).set_body_json(jobs);
    mount(&server, "GET", "/api/v1/system/jobs", ok).await;
    let started = json!({ "name": "community_outbox_drain", "requested": true });
    let started = ResponseTemplate::new(202).set_body_json(started);
    let at = "/api/v1/system/jobs/community_outbox_drain/run";
    mount(&server, "POST", at, started).await;
    let client = client(&server);
    let all = client.chores().await.unwrap();
    let names: Vec<_> = all.iter().map(|c| &*c.name).collect();
    let expected = ["Send shared ad patterns", "Look up places", "Polish brass"];
    assert_eq!(names, expected);
    assert!(all[0].failed && all[0].waits && all[0].can_start);
    assert_eq!(all[0].detail.as_deref(), Some("Timed out"));
    assert!(!all[1].failed && all[1].when.is_none());
    assert_eq!(all[2].about, "Polishes the brass.");
    assert_eq!(all[2].when, local_time("2026-12-28T05:00:00Z"));
    client.start_chore(&all[0].id).await.unwrap();
}

#[tokio::test]
async fn a_video_is_looked_at_and_saved() {
    let server = MockServer::start().await;
    let link = "https://www.youtube.com/watch?v=aB3_dE-gH1k";
    let found = json!({ "enabled": true, "videoId": null, "rssMatches": [], "source": {
        "kind": "video", "id": "aB3_dE-gH1k", "title": "The Night Train", "description": null,
        "author": "Slow Rails", "artworkUrl": null, "videoCount": 1, "alreadyAdded": null } });
    Mock::given(path("/api/v1/youtube/preview"))
        .and(body_json(json!({ "url": link })))
        .respond_with(ResponseTemplate::new(200).set_body_json(found))
        .mount(&server)
        .await;
    let saved = json!({ "created": true, "feedSlug": "one-offs", "feedCreated": true,
        "episode": { "episodeId": "0123456789ab", "title": "The Night Train", "status": "pending" } });
    Mock::given(path("/api/v1/youtube/one-offs"))
        .and(body_json(json!({ "url": link, "title": "Single videos" })))
        .respond_with(ResponseTemplate::new(201).set_body_json(saved))
        .mount(&server)
        .await;
    // The server would wait for others to mark the ads first.
    let started = ResponseTemplate::new(202).set_body_json(json!({ "status": "queued" }));
    let at = "/api/v1/episodes/one-offs/0123456789ab/reprocess";
    mount(&server, "POST", at, started).await;
    let client = client(&server);
    let video = client.look_at_video(link).await.unwrap().unwrap();
    assert_eq!(
        (video.kind, &*video.author),
        (VideoKind::Video, "Slow Rails")
    );
    let picture = "https://i.ytimg.com/vi/aB3_dE-gH1k/hqdefault.jpg";
    assert_eq!(video.artwork_url, picture);
    let saved = client.save_video(link).await.unwrap().unwrap();
    assert_eq!(saved.key, key("one-offs", "0123456789ab"));
    assert!(saved.new && saved.new_podcast);
}

#[tokio::test]
async fn youtube_can_be_off_and_says_why_it_failed() {
    let server = MockServer::start().await;
    let off = json!({ "enabled": false, "source": null, "rssMatches": [] });
    let off = ResponseTemplate::new(200).set_body_json(off);
    mount(&server, "POST", "/api/v1/youtube/preview", off).await;
    let live = "This video is live or upcoming. Add it after the stream has ended.";
    let refused = ResponseTemplate::new(409).set_body_json(json!({ "error": live }));
    mount(&server, "POST", "/api/v1/youtube/one-offs", refused).await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/settings/youtube"))
        .and(body_json(json!({ "enabled": true })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "enabled": true })))
        .expect(1)
        .mount(&server)
        .await;
    let client = client(&server);
    assert_eq!(client.look_at_video("x").await.unwrap(), None);
    client.allow_videos().await.unwrap();
    assert_eq!(client.save_video("x").await.unwrap_err().to_string(), live);
}

#[tokio::test]
async fn a_channel_is_followed_like_a_podcast() {
    let server = MockServer::start().await;
    let sent = json!({ "feedType": "youtube", "sourceKind": "channel", "sourceId": "UC1",
        "title": "Slow Rails", "description": "", "author": "Slow Rails", "processingMode": "keep_content" });
    Mock::given(path("/api/v1/feeds"))
        .and(body_json(sent))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "slug": "slow-rails" })))
        .expect(1)
        .mount(&server)
        .await;
    let of = Video {
        kind: VideoKind::Channel,
        id: "UC1".into(),
        link: String::new(),
        title: "Slow Rails".into(),
        author: "Slow Rails".into(),
        description: String::new(),
        artwork_url: String::new(),
        count: Some(80),
        added: None,
    };
    let slug = client(&server)
        .follow_videos(&of, Mode::KeepContent)
        .await
        .unwrap();
    assert_eq!(slug, "slow-rails");
}

/// A podcast and an episode as the server has them, with the setting and the run it has now.
async fn evening_server(before: Value, during: Value, run: Value) -> MockServer {
    let server = MockServer::start().await;
    let feed = |v: &Value| {
        let body = json!({ "slug": "a", "audioNormalizeOverride": v });
        ResponseTemplate::new(200).set_body_json(body)
    };
    let episode = |state: &str, runs: Value| {
        let body = json!({ "id": "1", "status": "completed", "jobState": state,
            "processingRuns": runs });
        ResponseTemplate::new(200).set_body_json(body)
    };
    let get = |at: &str| Mock::given(method("GET")).and(path(at.to_owned()));
    get("/api/v1/feeds/a")
        .respond_with(feed(&before))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    get("/api/v1/feeds/a")
        .respond_with(feed(&during))
        .mount(&server)
        .await;
    let at = "/api/v1/feeds/a/episodes/1";
    get(at)
        .respond_with(episode("idle", json!([{ "runId": 1 }])))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    get(at)
        .respond_with(episode("idle", json!([{ "runId": 1 }, run])))
        .mount(&server)
        .await;
    server
}

/// The changes that were asked of the server, in order.
async fn asked(server: &MockServer) -> Vec<Value> {
    let all = server.received_requests().await.unwrap();
    let all = all.iter().filter(|r| r.method.as_str() != "GET");
    all.map(|r| r.body_json().unwrap()).collect()
}

/// As if the last look was long ago.
fn later(file: &std::path::Path) {
    let db = rusqlite::Connection::open(file).unwrap();
    db.execute("UPDATE evening SET looked = 0", []).unwrap();
}

#[tokio::test]
async fn an_episode_is_evened_out_and_its_podcast_gets_the_old_setting_back() {
    let run = json!({ "runId": 2, "stats": { "timings": { "normalizationSeconds": 6.0 } } });
    let server = evening_server(Value::Null, json!(true), run).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let again = "/api/v1/episodes/a/1/reprocess";
    let ok = ResponseTemplate::new(202).set_body_json(json!({}));
    mount(&server, "POST", again, ok).await;

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.db");
    let (client, key) = (client(&server), key("a", "1"));
    even_out(&client, &Store::open(&file).unwrap(), &key)
        .await
        .unwrap();
    let on = json!({ "audioNormalizeOverride": true });
    let start = vec![on, json!({ "mode": "recut" })];
    assert_eq!(asked(&server).await, start);

    // The app was closed meanwhile. It does not ask all the time.
    let store = Store::open(&file).unwrap();
    assert_eq!(settle_evening(&client, &store).await.unwrap(), []);
    later(&file);
    let done = settle_evening(&client, &store).await.unwrap();
    assert_eq!(done, [Evened { key, done: true }]);
    let mut all = start;
    all.push(json!({ "audioNormalizeOverride": null }));
    assert_eq!(asked(&server).await, all);
    later(&file);
    assert_eq!(settle_evening(&client, &store).await.unwrap(), []);
    assert_eq!(asked(&server).await, all);
}

#[tokio::test]
async fn a_podcast_keeps_its_setting_if_an_episode_cannot_be_evened_out() {
    let server = evening_server(json!(false), json!(true), json!({ "runId": 2 })).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let why = json!({ "error": "Original audio was not retained for this episode" });
    let no = ResponseTemplate::new(409).set_body_json(why);
    mount(&server, "POST", "/api/v1/episodes/a/1/reprocess", no).await;
    let store = Store::in_memory().unwrap();
    let result = even_out(&client(&server), &store, &key("a", "1")).await;
    assert!(matches!(result, Err(Error::NoOriginal)), "{result:?}");
    let all = asked(&server).await;
    assert_eq!(
        all.last(),
        Some(&json!({ "audioNormalizeOverride": false }))
    );
}

#[tokio::test]
async fn a_podcast_that_is_always_evened_out_is_left_as_it_is() {
    let run = json!({ "runId": 2, "stats": { "timings": { "normalizationSeconds": 6.0 } } });
    let server = evening_server(json!(true), json!(true), run).await;
    let ok = ResponseTemplate::new(202).set_body_json(json!({}));
    mount(&server, "POST", "/api/v1/episodes/a/1/reprocess", ok).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("library.db");
    let (client, store) = (client(&server), Store::open(&file).unwrap());
    even_out(&client, &store, &key("a", "1")).await.unwrap();
    later(&file);
    assert_eq!(settle_evening(&client, &store).await.unwrap().len(), 1);
    assert_eq!(asked(&server).await, [json!({ "mode": "recut" })]);
}
