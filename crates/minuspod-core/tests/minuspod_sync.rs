//! Two devices share their progress through MinusPod's own sync.
//!
//! The big test needs a MinusPod from 2.107.1 on with made-up data on this PC, and wipes what that has
//! stored: SUBCAST_LIVE is its address, SUBCAST_LIVE_TOKEN a token. It must know the episodes 0 to 1199
//! of "night-freight" and answer POST /reset by forgetting everything about listening.

use std::time::Duration;

use minuspod_core::{
    Client, EpisodeInfo, EpisodeKey, Error, Listened, Mark, Playlist, Sound, Store, Token, sync,
};
use serde_json::json;
use subcast_sync::{Library, router};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};

struct Device {
    store: Store,
    /// The MinusPod server.
    server: String,
    with: Client,
}

fn key(id: impl ToString) -> EpisodeKey {
    EpisodeKey {
        slug: "night-freight".into(),
        episode_id: id.to_string(),
    }
}

fn pause() {
    std::thread::sleep(Duration::from_millis(60));
}

impl Device {
    fn new(server: &Client) -> Self {
        Self {
            store: Store::in_memory().unwrap(),
            server: server.address().into(),
            with: server.clone(),
        }
    }

    async fn sync(&self) -> Option<Vec<EpisodeKey>> {
        sync(&self.with, &self.store, &self.server).await.unwrap()
    }

    fn listen(&self, key: &EpisodeKey, position: f64) {
        let l = Listened {
            position,
            duration: 600.0,
            finished: position == 0.0,
        };
        self.store.save_listened(&self.server, key, l).unwrap();
        pause();
    }

    fn position(&self, id: &str) -> Option<f64> {
        let all = self.store.listened(&self.server).unwrap();
        all.get(&key(id)).map(|l| l.position)
    }

    fn queue(&self, ids: &[&str]) {
        let keys: Vec<_> = ids.iter().map(key).collect();
        self.store.save_up_next(&self.server, &keys).unwrap();
        pause();
    }

    fn up_next(&self) -> Vec<String> {
        let keys = self.store.up_next(&self.server).unwrap();
        keys.into_iter().map(|k| k.episode_id).collect()
    }

    fn star(&self, id: &str, on: bool) {
        let s = &self.store;
        s.set_mark(&self.server, &key(id), Mark::Starred, on)
            .unwrap();
        // The time of a change is taken when it is looked for.
        s.has_unsynced(&self.server).unwrap();
        pause();
    }

    fn stars(&self) -> Vec<String> {
        let mut all = self.store.marked(&self.server, Mark::Starred).unwrap();
        all.sort();
        all.into_iter().map(|k| k.episode_id).collect()
    }

    fn playlists(&self) -> Vec<Playlist> {
        self.store.playlists(&self.server).unwrap()
    }

    fn names(&self) -> Vec<String> {
        self.playlists().into_iter().map(|p| p.name).collect()
    }

    fn waits(&self) -> bool {
        self.store.has_unsynced(&self.server).unwrap()
    }
}

async fn round(devices: &[&Device]) {
    for _ in 0..2 {
        for d in devices {
            d.sync().await;
        }
    }
}

#[tokio::test]
async fn minuspod_is_asked_in_its_own_words() {
    let server = MockServer::start().await;
    let answer = json!({ "cursor": 4, "serverTime": 1_798_200_000_000_i64, "hasMore": false,
        "skipped": [{ "slug": "night-freight", "episodeId": "1", "reason": "unknown episode" }],
        "libraryId": "lib",
        "progress": [{ "slug": "night-freight", "episodeId": "2", "positionSeconds": 30.0,
            "durationSeconds": 600.0, "played": false, "deleted": false, "changedAt": 1_798_199_990_000_i64,
            "title": "Episode 2", "podcastTitle": "Night Freight" }],
        "statistics": { "cursor": 0, "days": [], "hasMore": false },
        "items": { "cursor": 0, "items": [], "hasMore": false } });
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&server)
        .await;
    let pc = Device::new(&Client::new(&server.uri(), None).unwrap());
    pc.listen(&key("1"), 100.0);
    pc.star("1", true);
    assert_eq!(pc.sync().await, Some(vec![key("2")]));
    // An episode that the server does not know stays here and is not sent for ever.
    assert_eq!(pc.position("1"), Some(100.0));
    assert!(!pc.waits());
    let all = server.received_requests().await.unwrap();
    let first: serde_json::Value = all[0].body_json().unwrap();
    assert_eq!(first["progress"][0]["positionSeconds"], 100.0);
    assert!(first["deviceId"].as_str().is_some_and(|d| !d.is_empty()));
    let last: serde_json::Value = all.last().unwrap().body_json().unwrap();
    let items = last["items"]["items"].as_array().unwrap();
    assert!(items.iter().any(|i| i["kind"] == "star"));
}

#[tokio::test]
async fn a_minuspod_is_no_sync_service() {
    let server = MockServer::start().await;
    let refusal = json!({ "error": "deviceId must be a string of 1 to 64 valid characters" });
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(refusal))
        .mount(&server)
        .await;
    let store = Store::in_memory().unwrap();
    let client = Client::new(&server.uri(), None).unwrap();
    let e = sync(&client, &store, "http://minuspod.test:8000").await;
    assert!(matches!(e, Err(Error::NotFound(_))));
}

#[tokio::test]
#[ignore = "needs a test server on this PC"]
async fn everything_is_shared_through_a_real_minuspod() {
    let url = std::env::var("SUBCAST_LIVE").unwrap();
    assert!(url.starts_with("http://127.0.0.1:"), "only a test server");
    let token = std::env::var("SUBCAST_LIVE_TOKEN").unwrap();
    let client = Client::new(&url, Token::new(&token)).unwrap();
    let http = reqwest::Client::new();
    let reset = async || {
        let sent = http.post(format!("{url}/reset")).send().await.unwrap();
        assert!(sent.status().is_success());
    };

    // Positions, played marks, and the later of two offline changes.
    reset().await;
    let (pc, phone) = (Device::new(&client), Device::new(&client));
    assert_eq!(phone.sync().await, None);
    pc.listen(&key("1"), 100.0);
    pc.sync().await;
    assert_eq!(phone.sync().await, Some(vec![key("1")]));
    assert_eq!(phone.position("1"), Some(100.0));
    let known = phone.store.known(&phone.server).unwrap();
    assert_eq!(known[&key("1")].title, "Episode 1");
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));
    pc.listen(&key("1"), 50.0);
    tokio::time::sleep(Duration::from_millis(500)).await;
    phone.listen(&key("1"), 300.0);
    phone.sync().await;
    pc.sync().await;
    phone.sync().await;
    assert_eq!(pc.position("1"), Some(300.0));
    assert_eq!(phone.position("1"), Some(300.0));
    phone.listen(&key("1"), 0.0);
    round(&[&phone, &pc]).await;
    assert!(pc.store.listened(&pc.server).unwrap()[&key("1")].finished);

    // What the server does not know stays here and holds nothing up.
    let gone = EpisodeKey {
        slug: "no-such-show".into(),
        ..key("1")
    };
    pc.listen(&gone, 40.0);
    pc.listen(&key("9999"), 41.0);
    pc.listen(&key("2"), 42.0);
    round(&[&pc, &phone]).await;
    assert!(!pc.waits());
    assert_eq!(pc.position("9999"), Some(41.0));
    assert_eq!(phone.position("9999"), None);
    assert_eq!(phone.position("2"), Some(42.0));

    // Up next is joined once, then the newest wins. The phone's list is the older one here.
    reset().await;
    let (pc, phone) = (Device::new(&client), Device::new(&client));
    phone.queue(&["2", "3"]);
    pc.queue(&["1", "2"]);
    round(&[&pc, &phone]).await;
    assert_eq!(phone.up_next(), ["1", "2", "3"]);
    assert_eq!(pc.up_next(), phone.up_next());
    pc.queue(&["3"]);
    round(&[&pc, &phone]).await;
    assert_eq!(phone.up_next(), ["3"]);
    pc.queue(&[]);
    round(&[&pc, &phone]).await;
    assert!(phone.up_next().is_empty());
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));

    // Statistics add up, in whole seconds, and nothing counts twice.
    let heard = |d: &Device, s| {
        d.store.add_heard(&d.server, &key("1"), s, s, 0.0).unwrap();
    };
    heard(&pc, 60.4);
    heard(&phone, 30.0);
    for _ in 0..3 {
        round(&[&pc, &phone]).await;
    }
    heard(&pc, 10.0);
    round(&[&pc, &phone]).await;
    let listened = |d: &Device| d.store.stats(&d.server).unwrap().listened;
    assert_eq!(listened(&phone), 100.0);
    assert!((listened(&pc) - 100.4).abs() < 0.001);
    assert_eq!(phone.store.stats(&phone.server).unwrap().devices, 2);

    // Stars, bookmarks, the archive, settings and playlists, some from before they met.
    reset().await;
    let (pc, phone) = (Device::new(&client), Device::new(&client));
    pc.star("1", true);
    phone.star("2", true);
    let mut fresh = pc.playlists()[0].clone();
    fresh.name = "Fresh".into();
    pc.store.save_playlist(&pc.server, &fresh).unwrap();
    phone.playlists();
    let info = EpisodeInfo {
        key: key("1"),
        title: "Episode 1".into(),
        podcast: "Night Freight".into(),
        duration: Some(600.0),
    };
    pc.store.save_known(&pc.server, &info).unwrap();
    let add = |d: &Device, at, name| {
        d.store
            .add_bookmark(&d.server, &key("1"), at, name, Sound::Unknown)
            .unwrap();
    };
    add(&pc, 5.5, "Here");
    add(&phone, 9.0, "There");
    phone
        .store
        .set_deleted(&phone.server, &key("3"), true)
        .unwrap();
    let value = r#"{"speed":1.2}"#;
    pc.store
        .save_setting(&pc.server, "podcast", "a", Some(value))
        .unwrap();
    // The untouched playlists get there first.
    round(&[&phone, &pc]).await;
    phone.sync().await;
    for d in [&pc, &phone] {
        assert_eq!(d.stars(), ["1", "2"]);
        assert_eq!(d.names(), ["Fresh", "In progress", "Starred"]);
        assert_eq!(d.store.bookmarks(&d.server).unwrap().len(), 2);
        assert_eq!(d.store.marked(&d.server, Mark::Gone).unwrap(), [key("3")]);
        let settings = d.store.settings(&d.server, "podcast").unwrap();
        assert_eq!(settings["a"], value);
        assert!(!d.waits());
    }
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));
    phone.star("1", false);
    round(&[&phone, &pc]).await;
    assert_eq!(pc.stars(), ["2"]);

    // More than fits into one request, and a device that joins later.
    let l = Listened {
        position: 10.0,
        duration: 600.0,
        finished: false,
    };
    for i in 0..1200 {
        pc.store.save_listened(&pc.server, &key(i), l).unwrap();
        let on = i % 2 == 0;
        pc.store
            .set_mark(&pc.server, &key(i), Mark::Starred, on)
            .unwrap();
    }
    pc.sync().await;
    let tablet = Device::new(&client);
    assert_eq!(tablet.sync().await.unwrap().len(), 1200);
    assert_eq!(tablet.stars().len(), 600);
    assert_eq!(tablet.names(), pc.names());

    // To the separate service and back, with changes in between.
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(&dir.path().join("listening.db")).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let secret = "a-long-enough-token";
    tokio::spawn(async move { axum::serve(listener, router(library, secret.into())).await });
    let service = Client::new(&address, Token::new(secret)).unwrap();
    let mut pc = pc;
    pc.with = service.clone();
    pc.listen(&key("5"), 77.0);
    pc.queue(&["5", "6"]);
    pc.star("1", true);
    pc.sync().await;
    assert_eq!(phone.position("5"), None);
    phone.listen(&key("6"), 88.0);
    phone.sync().await;
    pc.with = client.clone();
    round(&[&pc, &phone]).await;
    for d in [&pc, &phone] {
        assert_eq!(d.position("5"), Some(77.0));
        assert_eq!(d.position("6"), Some(88.0));
        assert_eq!(d.up_next(), ["5", "6"]);
        assert_eq!(d.stars().len(), 601);
        assert!(!d.waits());
    }

    // Somebody clears the listening data on the server. That empties progress and Up next here too.
    // The rest is not MinusPod's to forget: every device has it and hands it in again.
    heard(&pc, 60.0);
    pc.sync().await;
    pause();
    let all = format!("{url}/api/v1/listening");
    let cleared = http.delete(all).bearer_auth(&token).send().await.unwrap();
    assert!(cleared.status().is_success());
    pause();
    round(&[&pc, &phone]).await;
    phone.listen(&key("5"), 99.0);
    round(&[&phone, &pc]).await;
    for d in [&pc, &phone] {
        let all = d.store.listened(&d.server).unwrap();
        let begun: Vec<_> = all.values().filter(|l| l.position > 0.0).collect();
        assert_eq!((begun.len(), d.position("5")), (1, Some(99.0)));
        assert_eq!(d.stars().len(), 601);
        assert_eq!(listened(d), 60.0);
        assert!(!d.waits());
    }
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));
}
