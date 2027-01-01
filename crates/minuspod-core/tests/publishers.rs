//! Podcasts straight from their publishers, without a server.

use std::{
    io::Read,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use minuspod_core::*;
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{header, method, path},
};

const LONG_AGO: Duration = Duration::from_secs(3600);

fn item(id: &str, title: &str, day: u32, audio: &str) -> String {
    format!(
        "<item><guid>{id}</guid><title>{title}</title>\
         <pubDate>Wed, {day} Dec 2026 05:00:00 GMT</pubDate>\
         <itunes:duration>10:00</itunes:duration><description>About {title}</description>\
         <enclosure url=\"{audio}\"/></item>"
    )
}

fn feed(title: &str, items: &[String]) -> String {
    format!(
        "<rss xmlns:itunes=\"http://www.itunes.com/dtds/podcast-1.0.dtd\" \
         xmlns:podcast=\"https://podcastindex.org/namespace/1.0\"><channel><title>{title}</title>\
         <itunes:author>Ona Marsh</itunes:author>{}</channel></rss>",
        items.join("")
    )
}

async fn put(server: &MockServer, at: &str, answer: ResponseTemplate) {
    let mock = Mock::given(method("GET"))
        .and(path(at))
        .respond_with(answer);
    mock.mount(server).await;
}

fn page(text: String) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(text)
}

fn client() -> Client {
    Client::publishers(Arc::new(Store::in_memory().unwrap())).unwrap()
}

fn query(slug: &str) -> EpisodeQuery {
    EpisodeQuery {
        slug: slug.into(),
        ..Default::default()
    }
}

/// Follows a podcast with two episodes and gives its slug.
async fn follow(server: &MockServer, client: &Client) -> String {
    let audio = |n| format!("{}/{n}.mp3", server.uri());
    let items = [
        item("two", "Émile and the yard", 23, &audio(2)),
        item("one", "Another day", 16, &audio(1)),
    ];
    let answer = page(feed("Night Freight", &items)).insert_header("etag", "\"v1\"");
    put(server, "/rss", answer).await;
    let url = format!("{}/rss", server.uri());
    client.add_feed(&url, Mode::default()).await.unwrap();
    client.feeds().await.unwrap()[0].slug.clone()
}

#[tokio::test]
async fn a_podcast_is_followed_listed_and_left() {
    let server = MockServer::start().await;
    let client = client();
    assert!(!client.has_server() && client.address() == PUBLISHERS);
    let slug = follow(&server, &client).await;
    // Once is enough, however the address is written.
    let again = format!("{}/rss/", server.uri());
    client.add_feed(&again, Mode::default()).await.unwrap();
    let feeds = client.feeds().await.unwrap();
    let [f] = &feeds[..] else { panic!("{feeds:?}") };
    assert_eq!(
        (f.name(), f.author.as_deref(), f.episode_count),
        ("Night Freight", Some("Ona Marsh"), 2)
    );
    assert!(
        f.last_episode_date
            .as_deref()
            .unwrap()
            .starts_with("2026-12-23")
    );

    let all = client.episodes(&query(&slug), 0, 10).await.unwrap();
    assert_eq!(all.total, 2);
    let e = &all.episodes[0];
    assert!(e.is_ready() && e.title == "Émile and the yard" && e.duration() == Some(600.0));
    let oldest = EpisodeQuery {
        sort: Sort::Oldest,
        ..query(&slug)
    };
    let first = client.episodes(&oldest, 0, 1).await.unwrap();
    assert_eq!((&*first.episodes[0].title, first.total), ("Another day", 2));
    let search = EpisodeQuery {
        search: "émile".into(),
        ..query(&slug)
    };
    assert_eq!(client.episodes(&search, 0, 9).await.unwrap().total, 1);
    assert_eq!(client.new_releases(1).await.unwrap(), all.episodes[..1]);

    let (same, details) = client.episode_details(f, &e.episode_id).await.unwrap();
    assert!(same == *e && details.description == "About Émile and the yard");
    let show = client.show_details(f).await.unwrap();
    assert_eq!((&*show.show.author, show.episodes.len()), ("Ona Marsh", 2));

    client.remove_feed(&slug).await.unwrap();
    assert!(client.feeds().await.unwrap().is_empty());
    let gone = client.episodes(&query(&slug), 0, 9).await;
    assert!(matches!(gone, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn only_what_changed_is_read_again() {
    let server = MockServer::start().await;
    let client = client();
    let slug = follow(&server, &client).await;
    // Looked at a moment ago.
    let none = client.check_when_due(LONG_AGO).await.unwrap();
    assert_eq!(none, Checked::default());
    assert_eq!(server.received_requests().await.unwrap().len(), 1);

    server.reset().await;
    Mock::given(path("/rss"))
        .and(header("if-none-match", "\"v1\""))
        .respond_with(ResponseTemplate::new(304))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(client.check_feeds().await.unwrap(), Checked::default());
    server.verify().await;

    // The publisher drops the old ones, renames one and adds one.
    server.reset().await;
    let items = [
        item("three", "Fog", 30, "https://a.test/3.mp3"),
        item("two", "Renamed", 23, "https://a.test/2.mp3"),
        item("two", "The same id", 22, "https://a.test/x.mp3"),
        item("bad", "No address", 21, "file:///c:/secret"),
    ];
    put(&server, "/rss", page(feed("Night Freight", &items))).await;
    let found = client.check_feed(&slug).await.unwrap();
    assert_eq!(found, Checked { new: 1, failed: 0 });
    let all = client.episodes(&query(&slug), 0, 9).await.unwrap().episodes;
    let names: Vec<_> = all.iter().map(|e| &*e.title).collect();
    assert_eq!(names, ["Fog", "Renamed", "Another day"]);
}

#[tokio::test]
async fn a_feed_that_fails_keeps_its_episodes() {
    let server = MockServer::start().await;
    let client = client();
    let slug = follow(&server, &client).await;
    server.reset().await;
    let found = client.check_feeds().await.unwrap();
    assert_eq!(found, Checked { new: 0, failed: 1 });
    let feed = client.feeds().await.unwrap().remove(0);
    let why = feed.last_refresh_error.unwrap();
    assert!(
        !why.contains("127.0.0.1") && !why.contains("server"),
        "{why}"
    );
    assert_eq!(client.episodes(&query(&slug), 0, 9).await.unwrap().total, 2);
    // One that never worked is not followed.
    let url = format!("{}/none", server.uri());
    assert!(client.add_feed(&url, Mode::default()).await.is_err());
    assert!(
        client
            .add_feed("file:///c:/x", Mode::default())
            .await
            .is_err()
    );
    assert_eq!(client.feeds().await.unwrap().len(), 1);
}

#[tokio::test]
async fn an_episode_can_be_downloaded_but_not_a_page() {
    let server = MockServer::start().await;
    let client = client();
    let slug = follow(&server, &client).await;
    let all = client.episodes(&query(&slug), 0, 9).await.unwrap().episodes;
    let audio = ResponseTemplate::new(200).set_body_raw(vec![7; 5000], "audio/mpeg");
    put(&server, "/2.mp3", audio).await;
    let sign_in = ResponseTemplate::new(200).set_body_raw("<html>", "text/html; charset=utf-8");
    put(&server, "/1.mp3", sign_in).await;
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.mp3");
    let id = &all[0].episode_id;
    assert_eq!(client.download(&slug, id, &to, |_, _| {}).await, Ok(5000));
    assert_eq!(
        client.stream_url(&slug, id),
        format!("{}/2.mp3", server.uri())
    );
    let page = dir.path().join("b.mp3");
    let id = &all[1].episode_id;
    assert!(client.download(&slug, id, &page, |_, _| {}).await.is_err());
    assert!(!page.exists());
}

/// Answers with the part that was asked for.
fn part(req: &Request, file: &[u8]) -> ResponseTemplate {
    let range = req.headers["range"].to_str().unwrap();
    let (from, to) = range[6..].split_once('-').unwrap();
    let from: usize = from.parse().unwrap();
    let to = to.parse::<usize>().unwrap().min(file.len() - 1);
    ResponseTemplate::new(206)
        .insert_header("content-range", format!("bytes {from}-{to}/{}", file.len()))
        .set_body_raw(file[from..=to].to_vec(), "audio/mpeg")
}

#[tokio::test(flavor = "multi_thread")]
async fn all_parts_of_a_stream_come_from_the_same_file() {
    let server = MockServer::start().await;
    let client = client();
    let slug = follow(&server, &client).await;
    // The counting address leads to another file each time, as with changing ads.
    let there = server.uri();
    let count = std::sync::atomic::AtomicUsize::new(0);
    Mock::given(path("/2.mp3"))
        .respond_with(move |_: &Request| {
            let n = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            ResponseTemplate::new(302).insert_header("location", format!("{there}/file/{n}"))
        })
        .mount(&server)
        .await;
    let file: Vec<u8> = (0..1_500_000_u32).map(|n| (n / 7) as u8).collect();
    let first = file.clone();
    Mock::given(path("/file/0"))
        .respond_with(move |req: &Request| part(req, &first))
        .mount(&server)
        .await;
    let key = client.new_releases(1).await.unwrap()[0].key("");
    assert_eq!(key.slug, slug);
    let got = tokio::task::spawn_blocking(move || {
        let remote = Remote::open(&client, &key).unwrap();
        let mut all = Vec::new();
        let mut reader = remote.reader(Arc::new(AtomicBool::new(false)));
        reader.read_to_end(&mut all).map(|_| all)
    });
    assert!(got.await.unwrap().unwrap() == file);
}

#[tokio::test]
async fn opml_goes_out_and_comes_back() {
    let server = MockServer::start().await;
    let one = client();
    follow(&server, &one).await;
    put(&server, "/b", page(feed("Fish &amp; \"Chips\"", &[]))).await;
    let url = format!("{}/b?key=1&amp;x=2", server.uri()).replace("&amp;", "&");
    one.add_feed(&url, Mode::default()).await.unwrap();
    let file = one.export_opml().await.unwrap();
    let two = client();
    let want = |imported, skipped| ImportReport {
        imported,
        skipped,
        failed: 0,
    };
    assert_eq!(two.import_opml(&file).await.unwrap(), want(2, 0));
    assert_eq!(two.import_opml(&file).await.unwrap(), want(0, 2));
    let of = |feeds: Vec<Feed>| feeds.into_iter().map(|f| (f.slug, f.source_url, f.title));
    let (a, b) = (one.feeds().await.unwrap(), two.feeds().await.unwrap());
    assert!(of(a).eq(of(b)));
    assert!(two.import_opml(b"hello").await.is_err());
}

#[tokio::test]
async fn what_needs_a_server_says_so_and_no_key_shows() {
    let server = MockServer::start().await;
    let client = client();
    let slug = follow(&server, &client).await;
    let e = client.process(&slug, "x").await.unwrap_err();
    assert_eq!(e, Error::NoServer);
    // These are asked for all the time.
    assert_eq!(client.status_in_order().await.unwrap().queue_length, 0);
    assert!(!client.admission().await.unwrap().paused);
    assert!(client.trouble().await.unwrap().is_empty());
    assert_eq!(client.cuts(CutKind::Held, 1).await.unwrap().waiting, 0);
    assert!(!format!("{client:?}").contains("rss"));
    // Nobody else hears of an address that is looked for.
    let asked = server.received_requests().await.unwrap().len();
    let with_server = Client::new(&server.uri(), None).unwrap();
    for c in [&client, &with_server] {
        let found = c.search("https://a.test/rss?auth=moon").await;
        assert!(found.unwrap().is_empty());
    }
    assert_eq!(server.received_requests().await.unwrap().len(), asked);
}

#[tokio::test]
async fn both_libraries_stay_apart_in_one_store() {
    let server = MockServer::start().await;
    let store = Arc::new(Store::in_memory().unwrap());
    let client = Client::publishers(store.clone()).unwrap();
    follow(&server, &client).await;
    let feeds = client.feeds().await.unwrap();
    assert!(refresh_catalog(&client, &store, &feeds).await.unwrap());
    let key = client.new_releases(1).await.unwrap()[0].key("");
    store
        .set_mark(PUBLISHERS, &key, Mark::Starred, true)
        .unwrap();
    assert_eq!(store.marked(PUBLISHERS, Mark::Starred).unwrap(), [key]);
    assert!(
        store
            .marked("http://pod", Mark::Starred)
            .unwrap()
            .is_empty()
    );
    let found = |server| {
        store
            .find(server, "Another", &feeds)
            .unwrap()
            .episodes
            .len()
    };
    assert_eq!((found(PUBLISHERS), found("http://pod")), (1, 0));
}

#[tokio::test]
async fn podcasts_come_along_with_stars_and_progress() {
    let server = MockServer::start().await;
    let audio = "https://a.test/1.mp3";
    let items = [
        item("d", "Recap", 23, audio),
        item("c", "The yard", 22, audio),
        item("b", "Recap", 9, audio),
        item("a", "Fog", 2, audio),
    ];
    put(&server, "/rss", page(feed("Night Freight", &items))).await;
    let rss = format!("{}/rss", server.uri());
    let gone = format!("{}/gone", server.uri());
    let feeds = serde_json::json!({ "feeds": [
        { "slug": "nf", "title": "Night Freight", "sourceUrl": rss },
        { "slug": "x", "title": "Gone", "sourceUrl": gone },
    ]});
    let of = |id: &str, title: &str, day: &str| serde_json::json!({ "episodeId": id, "title": title, "published": day });
    let episodes = serde_json::json!({ "total": 4, "episodes": [
        of("4", "Recap", "2026-12-23T05:00:00Z"),
        of("3", "the  yard", "2026-12-22T05:00:00Z"),
        of("2", "Recap", "2026-12-09T05:00:00Z"),
        of("1", "Fog", "2025-01-01T05:00:00Z"),
    ]});
    let answer = |body| ResponseTemplate::new(200).set_body_json(body);
    put(&server, "/api/v1/feeds", answer(feeds)).await;
    put(&server, "/api/v1/feeds/nf/episodes", answer(episodes)).await;

    let store = Arc::new(Store::in_memory().unwrap());
    let theirs = Client::new(&server.uri(), None).unwrap();
    let old = |id: &str| EpisodeKey {
        slug: "nf".into(),
        episode_id: id.into(),
    };
    let half = Listened {
        position: 300.0,
        duration: 600.0,
        finished: false,
    };
    let played = Listened {
        finished: true,
        ..half
    };
    let at = theirs.address();
    store.set_mark(at, &old("2"), Mark::Starred, true).unwrap();
    store.save_listened(at, &old("3"), half).unwrap();
    store.save_listened(at, &old("4"), played).unwrap();
    // One title, but not the same episode.
    store.set_mark(at, &old("1"), Mark::Starred, true).unwrap();

    let own = Client::publishers(store.clone()).unwrap();
    let count = async || {
        let (there, here) = (theirs.feeds().await.unwrap(), own.feeds().await.unwrap());
        still_to_bring(&there, &here)
    };
    assert_eq!(count().await, 2);
    let done = bring_along(&theirs, &store).await.unwrap();
    let want = Brought {
        podcasts: 1,
        failed: 1,
        episodes: 3,
    };
    assert_eq!(done, want);
    assert_eq!(count().await, 1);
    let slug = own.feeds().await.unwrap()[0].slug.clone();
    let all = own.episodes(&query(&slug), 0, 9).await.unwrap().episodes;
    let key = |n: usize| all[n].key(&slug);
    assert_eq!(store.marked(PUBLISHERS, Mark::Starred).unwrap(), [key(2)]);
    let heard = store.listened(PUBLISHERS).unwrap();
    assert_eq!(heard.len(), 2);
    assert!(heard[&key(0)].finished && heard[&key(1)].position == 300.0);
    // Longer than on the server, where the ads are gone.
    assert_eq!(Some(heard[&key(1)].duration), all[1].duration());
    assert_eq!(store.unfinished(PUBLISHERS).unwrap(), [key(1)]);
    // The numbers on the covers are right without another look.
    let open = all.len() as u32 - 1;
    assert_eq!(store.unplayed(PUBLISHERS).unwrap()[&slug].0, open);
    // What was heard here since stays, and the server's own list too.
    let on = Listened {
        position: 400.0,
        ..half
    };
    store.save_listened(PUBLISHERS, &key(1), on).unwrap();
    bring_along(&theirs, &store).await.unwrap();
    assert_eq!(store.listened(PUBLISHERS).unwrap()[&key(1)].position, 400.0);
    assert_eq!(store.marked(at, Mark::Starred).unwrap().len(), 2);
}
