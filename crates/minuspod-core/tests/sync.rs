//! Two devices share their progress through the real sync service.

use minuspod_core::{
    Client, EpisodeInfo, EpisodeKey, Error, FILES, ListSort, Listened, Mark, Mode, PUBLISHERS,
    Playlist, Sound, Store, Token, Version, sync,
};
use subcast_sync::{Library, router};
use tempfile::TempDir;

const POD: &str = "http://minuspod.test:8000";
const TOKEN: &str = "a-long-enough-token";

struct Device {
    store: Store,
    service: Client,
}

impl Device {
    fn new(address: &str) -> Self {
        Self {
            store: Store::in_memory().unwrap(),
            service: Client::new(address, Token::new(TOKEN)).unwrap(),
        }
    }

    async fn sync(&self) -> Option<Vec<EpisodeKey>> {
        sync(&self.service, &self.store, POD).await.unwrap()
    }

    fn listen(&self, id: &str, position: f64) {
        let name = EpisodeInfo {
            key: key(id),
            title: format!("Episode {id}"),
            podcast: "Night Freight".into(),
            duration: Some(600.0),
        };
        self.store.save_known(POD, &name).unwrap();
        let l = Listened {
            position,
            duration: 600.0,
            finished: position == 0.0,
        };
        self.store.save_listened(POD, &key(id), l).unwrap();
        // So that two changes never have the same time.
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    fn queue(&self, ids: &[&str]) {
        let keys: Vec<_> = ids.iter().map(|id| key(id)).collect();
        self.store.save_up_next(POD, &keys).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    fn position(&self, id: &str) -> Option<f64> {
        let all = self.store.listened(POD).unwrap();
        all.get(&key(id)).map(|l| l.position)
    }

    fn up_next(&self) -> Vec<String> {
        let keys = self.store.up_next(POD).unwrap();
        keys.into_iter().map(|k| k.episode_id).collect()
    }
}

fn key(id: &str) -> EpisodeKey {
    EpisodeKey {
        slug: "night-freight".into(),
        episode_id: id.into(),
    }
}

async fn service() -> (String, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(&dir.path().join("listening.db")).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(library, TOKEN.into())).await });
    (address, dir)
}

#[tokio::test]
async fn an_episode_goes_on_where_the_other_device_stopped() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    // The very first change of all must arrive even if the phone looked before it.
    assert_eq!(phone.sync().await, None);
    pc.listen("1", 100.0);
    assert!(pc.store.has_unsynced(POD).unwrap());
    pc.sync().await;
    assert!(!pc.store.has_unsynced(POD).unwrap());
    assert_eq!(phone.sync().await, Some(vec![key("1")]));
    assert_eq!(phone.position("1"), Some(100.0));
    // The phone never saw this episode, but can list it.
    assert_eq!(phone.store.unfinished(POD).unwrap(), [key("1")]);
    assert_eq!(
        phone.store.known(POD).unwrap()[&key("1")].title,
        "Episode 1"
    );
    // Nothing goes back and forth once both agree.
    assert!(!phone.store.has_unsynced(POD).unwrap());
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));

    phone.listen("1", 0.0);
    phone.sync().await;
    assert_eq!(pc.sync().await, Some(vec![key("1")]));
    assert!(pc.store.listened(POD).unwrap()[&key("1")].finished);
}

#[tokio::test]
async fn the_later_of_two_offline_changes_wins_on_both() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    pc.listen("1", 50.0);
    // The clocks are compared over the network, which is only good to some milliseconds.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    phone.listen("1", 300.0);
    phone.listen("2", 20.0);
    // The later change arrives first.
    phone.sync().await;
    pc.sync().await;
    phone.sync().await;
    for device in [&pc, &phone] {
        assert_eq!(device.position("1"), Some(300.0));
        assert_eq!(device.position("2"), Some(20.0));
    }
}

#[tokio::test]
async fn up_next_lists_are_joined_once_and_then_follow_the_newest() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    pc.queue(&["1", "2"]);
    phone.queue(&["2", "3"]);
    pc.sync().await;
    assert!(phone.sync().await.is_some());
    assert_eq!(phone.up_next(), ["1", "2", "3"]);
    assert_eq!(pc.sync().await, Some(vec![]));
    assert_eq!(pc.up_next(), ["1", "2", "3"]);
    pc.queue(&["3"]);
    pc.sync().await;
    phone.sync().await;
    assert_eq!(phone.up_next(), ["3"]);
    pc.queue(&[]);
    pc.sync().await;
    phone.sync().await;
    assert!(phone.up_next().is_empty());
}

#[tokio::test]
async fn a_new_or_emptied_service_gets_everything_again() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    for i in 0..1100 {
        let l = Listened {
            position: 10.0,
            duration: 600.0,
            finished: false,
        };
        pc.store
            .save_listened(POD, &key(&i.to_string()), l)
            .unwrap();
    }
    pc.queue(&["1"]);
    pc.sync().await;
    assert_eq!(phone.sync().await.unwrap().len(), 1100);
    // Another service, as after moving to a MinusPod that keeps progress itself.
    let (other, _dir) = service().await;
    let pc = Device {
        service: Device::new(&other).service,
        ..pc
    };
    pc.sync().await;
    let tablet = Device::new(&other);
    assert_eq!(tablet.sync().await.unwrap().len(), 1100);
    assert_eq!(tablet.up_next(), ["1"]);
}

#[tokio::test]
async fn failures_lose_nothing() {
    let (address, _dir) = service().await;
    let pc = Device::new(&address);
    pc.listen("1", 100.0);
    let wrong = Client::new(&address, Token::new("another-token")).unwrap();
    let e = sync(&wrong, &pc.store, POD).await.unwrap_err();
    assert!(matches!(e, Error::Unauthorized(_)));
    let nobody = Client::new("127.0.0.1:1", None).unwrap();
    assert!(sync(&nobody, &pc.store, POD).await.is_err());
    assert!(pc.store.has_unsynced(POD).unwrap());
    pc.sync().await;
    assert!(!pc.store.has_unsynced(POD).unwrap());
}

#[tokio::test]
async fn statistics_add_up_over_all_devices() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    pc.store.add_heard(POD, &key("1"), 60.0, 94.0, 4.0).unwrap();
    phone
        .store
        .add_heard(POD, &key("1"), 30.0, 30.0, 0.0)
        .unwrap();
    phone.store.add_skipped(POD, &key("1"), 15.0).unwrap();
    pc.sync().await;
    assert_eq!(phone.sync().await, Some(vec![]));
    pc.sync().await;
    // More of the same day, and nothing is counted twice however often they meet.
    pc.store.add_heard(POD, &key("1"), 10.0, 10.0, 0.0).unwrap();
    for _ in 0..3 {
        pc.sync().await;
        phone.sync().await;
    }
    for device in [&pc, &phone] {
        let s = device.store.stats(POD).unwrap();
        assert_eq!((s.listened, s.faster, s.skipped), (100.0, 30.0, 15.0));
        assert_eq!(s.trimmed, 4.0);
        assert_eq!((s.devices, s.days.len(), s.podcasts.len()), (2, 1, 1));
    }
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));
    // The service loses everything and the phone is gone. The PC still has its share.
    let (other, _dir) = service().await;
    let pc = Device {
        service: Device::new(&other).service,
        ..pc
    };
    pc.sync().await;
    let tablet = Device::new(&other);
    tablet.sync().await;
    assert_eq!(tablet.store.stats(POD).unwrap().listened, 100.0);
}

#[tokio::test]
async fn a_service_without_statistics_leaves_them_waiting() {
    let old = wiremock::MockServer::start().await;
    let answer = serde_json::json!({ "library": "x", "cursor": 1, "more": false, "now": 0,
        "episodes": [], "upNext": null });
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(answer))
        .expect(2)
        .mount(&old)
        .await;
    let pc = Device::new(&old.uri());
    // More than fit into one request, which must not end in a loop.
    for i in 0..600 {
        let key = EpisodeKey {
            slug: format!("show-{i}"),
            ..key("1")
        };
        pc.store.add_heard(POD, &key, 1.0, 1.0, 0.0).unwrap();
    }
    pc.sync().await;
    pc.sync().await;
    // The updated service gets them all.
    let (address, _dir) = service().await;
    let pc = Device {
        service: Device::new(&address).service,
        ..pc
    };
    pc.sync().await;
    let phone = Device::new(&address);
    phone.sync().await;
    assert_eq!(phone.store.stats(POD).unwrap().listened, 600.0);
}

async fn round(devices: &[&Device]) {
    for _ in 0..2 {
        for d in devices {
            d.sync().await;
        }
    }
}

#[tokio::test]
async fn stars_and_bookmarks_are_the_same_everywhere() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    let star =
        |d: &Device, id: &str, on| d.store.set_mark(POD, &key(id), Mark::Starred, on).unwrap();
    let stars = |d: &Device| {
        let mut all: Vec<_> = d.store.marked(POD, Mark::Starred).unwrap();
        all.sort();
        all.into_iter().map(|k| k.episode_id).collect::<Vec<_>>()
    };
    let marks = |d: &Device| {
        let all = d.store.bookmarks(POD).unwrap().into_iter();
        all.map(|b| (b.position, b.title)).collect::<Vec<_>>()
    };
    pc.listen("1", 10.0);
    star(&pc, "1", true);
    pc.store
        .add_bookmark(POD, &key("1"), 5.5, "Here", Sound::Unknown)
        .unwrap();
    star(&phone, "2", true);
    phone
        .store
        .add_bookmark(POD, &key("1"), 9.0, "There", Sound::Unknown)
        .unwrap();
    // Files of the listener's own are nobody else's business.
    let own = EpisodeKey {
        slug: FILES.into(),
        ..key("7")
    };
    pc.store.set_mark(POD, &own, Mark::Starred, true).unwrap();
    round(&[&pc, &phone]).await;
    assert_eq!(stars(&phone), ["1", "2"]);
    assert_eq!(marks(&pc), [(5.5, "Here".into()), (9.0, "There".into())]);
    assert_eq!(marks(&pc), marks(&phone));
    assert_eq!(
        phone.store.known(POD).unwrap()[&key("1")].title,
        "Episode 1"
    );
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));
    assert!(!pc.store.has_unsynced(POD).unwrap());

    star(&phone, "1", false);
    assert!(phone.store.has_unsynced(POD).unwrap());
    let id = pc.store.bookmarks(POD).unwrap()[1].id;
    pc.store.remove_bookmark(id).unwrap();
    round(&[&pc, &phone]).await;
    assert_eq!(
        pc.store.marked(POD, Mark::Starred).unwrap(),
        [key("2"), own]
    );
    assert_eq!(marks(&phone), [(5.5, "Here".into())]);
}

#[tokio::test]
async fn a_bookmark_is_at_the_same_words_on_a_device_with_another_cut() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    let cut = |length: f64, cuts: &[(f64, f64)]| Version {
        length,
        original: 3600.0,
        cuts: cuts.to_vec(),
        bytes: None,
    };
    let old = cut(3500.0, &[(100.0, 200.0)]);
    let new = cut(3440.0, &[(100.0, 200.0), (500.0, 560.0)]);
    let at = |d: &Device| d.store.bookmarks(POD).unwrap()[0].position;
    pc.store.note_version(POD, &key("1"), &old).unwrap();
    pc.store
        .add_bookmark(POD, &key("1"), 1000.0, "Here", Sound::Long(3500.0))
        .unwrap();
    phone.store.note_version(POD, &key("1"), &new).unwrap();
    round(&[&pc, &phone]).await;
    assert_eq!((at(&pc), at(&phone)), (1000.0, 940.0));
    // Both say so in their own way, and there is nothing to tell each other.
    pc.store.note_version(POD, &key("1"), &new).unwrap();
    assert!(!pc.store.has_unsynced(POD).unwrap());
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));
    assert_eq!((at(&pc), at(&phone)), (940.0, 940.0));
}

#[tokio::test]
async fn deleted_and_archived_episodes_are_the_same_everywhere() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    let marked = |d: &Device, mark| {
        let mut all = d.store.marked(POD, mark).unwrap();
        all.sort();
        all.into_iter().map(|k| k.episode_id).collect::<Vec<_>>()
    };
    phone.store.set_deleted(POD, &key("1"), true).unwrap();
    phone.store.set_deleted(POD, &key("2"), false).unwrap();
    pc.store.set_deleted(POD, &key("3"), true).unwrap();
    round(&[&pc, &phone]).await;
    for d in [&pc, &phone] {
        assert_eq!(marked(d, Mark::Archived), ["1", "2", "3"]);
        assert_eq!(marked(d, Mark::Gone), ["1", "3"]);
        assert!(!d.store.has_unsynced(POD).unwrap());
    }
    // One that was archived only is deleted from the server later, on the other device.
    pc.store.set_deleted(POD, &key("2"), true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    // And one is taken out of the archive.
    let back = |d: &Device, id| d.store.set_mark(POD, &key(id), Mark::Archived, false);
    back(&phone, "3").unwrap();
    round(&[&pc, &phone]).await;
    for d in [&pc, &phone] {
        assert_eq!(marked(d, Mark::Archived), ["1", "2"]);
        assert_eq!(marked(d, Mark::Gone), ["1", "2"]);
    }
    let version = |d: &Device| d.store.podcasts_version(POD).unwrap();
    assert_eq!(version(&pc), None);
    phone.store.podcasts_changed(POD).unwrap();
    round(&[&pc, &phone]).await;
    assert!(version(&pc).is_some() && version(&pc) == version(&phone));
}

#[tokio::test]
async fn playlists_come_together_without_doubles() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    let all = |d: &Device| d.store.playlists(POD).unwrap();
    let names = |d: &Device| all(d).into_iter().map(|p| p.name).collect::<Vec<_>>();
    let ids = |d: &Device, p: &Playlist| {
        let all = d.store.playlist_episodes(POD, p).unwrap().into_iter();
        all.map(|e| e.episode_id).collect::<Vec<_>>()
    };
    // Changed before anything was shared, so it wins over the untouched one.
    let mut first = all(&pc)[0].clone();
    first.name = "Fresh".into();
    pc.store.save_playlist(POD, &first).unwrap();
    all(&phone);
    phone.listen("1", 10.0);
    phone.listen("2", 10.0);
    let mine = Playlist {
        name: "Mine".into(),
        sort: ListSort::ByHand,
        auto_download: 5,
        ..Default::default()
    };
    let id = phone.store.save_playlist(POD, &mine).unwrap();
    phone
        .store
        .change_playlist(id, &[key("2"), key("1")], true)
        .unwrap();
    round(&[&phone, &pc]).await;
    assert_eq!(names(&pc), ["Fresh", "In progress", "Starred", "Mine"]);
    assert_eq!(names(&phone), names(&pc));
    let there = all(&pc)[3].clone();
    assert_eq!(ids(&pc, &there), ["2", "1"]);
    // Each device downloads what it was told to.
    assert_eq!((there.auto_download, all(&phone)[3].auto_download), (0, 5));
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));

    pc.store
        .order_playlist(there.id, &[key("1"), key("2")])
        .unwrap();
    pc.store.delete_playlist(all(&pc)[2].id, true).unwrap();
    round(&[&pc, &phone]).await;
    assert_eq!(ids(&phone, &all(&phone)[2]), ["1", "2"]);
    assert_eq!(names(&phone), ["Fresh", "In progress", "Mine"]);
    // "Undo", after the others have heard of it.
    let gone = there.id - 1;
    pc.store.delete_playlist(gone, false).unwrap();
    round(&[&pc, &phone]).await;
    assert_eq!(names(&phone).len(), 4);
    // A device that joins later gets no second set.
    let tablet = Device::new(&address);
    round(&[&tablet]).await;
    assert_eq!(names(&tablet), names(&pc));
}

#[tokio::test]
async fn history_and_settings_are_shared() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    pc.listen("1", 10.0);
    pc.store.add_heard(POD, &key("1"), 5.0, 5.0, 0.0).unwrap();
    pc.listen("1", 0.0);
    pc.store
        .save_setting(POD, "podcast", "a", Some(r#"{"speed": 1.2}"#))
        .unwrap();
    round(&[&pc, &phone]).await;
    let history = |d: &Device| d.store.history(POD).unwrap().len();
    assert_eq!(history(&phone), 1);
    let settings = |d: &Device| d.store.settings(POD, "podcast").unwrap();
    assert_eq!(settings(&phone)["a"], r#"{"speed":1.2}"#);
    phone.store.save_setting(POD, "podcast", "a", None).unwrap();
    phone.store.clear_history(POD).unwrap();
    round(&[&phone, &pc]).await;
    assert!(settings(&pc).is_empty());
    assert_eq!(history(&pc), 0);
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));
}

#[tokio::test]
async fn devices_know_which_episode_was_started_last() {
    let (address, _dir) = service().await;
    let (pc, phone) = (Device::new(&address), Device::new(&address));
    let playing = |d: &Device| d.store.playing(POD).unwrap().map(|k| k.episode_id);
    let start = |d: &Device, id: &str| {
        let news = d.store.set_playing(POD, &key(id)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        news
    };
    pc.listen("1", 100.0);
    assert!(start(&pc, "1"));
    assert!(!start(&pc, "1"), "it is told once");
    round(&[&pc, &phone]).await;
    assert_eq!(playing(&phone).as_deref(), Some("1"));
    assert_eq!(
        phone.store.known(POD).unwrap()[&key("1")].title,
        "Episode 1"
    );
    assert_eq!((pc.sync().await, phone.sync().await), (None, None));

    // Both start something offline. The later one counts, whoever syncs first.
    start(&phone, "2");
    start(&pc, "3");
    round(&[&phone, &pc]).await;
    assert_eq!(
        (playing(&pc), playing(&phone)),
        (Some("3".into()), Some("3".into()))
    );

    // Own files stay a secret of this device.
    let file = EpisodeKey {
        slug: FILES.into(),
        episode_id: "a".into(),
    };
    assert!(!pc.store.set_playing(POD, &file).unwrap());
    assert_eq!(playing(&pc).as_deref(), Some("3"));
}

#[tokio::test]
async fn an_emptied_service_gets_the_things_again() {
    let (address, _dir) = service().await;
    let pc = Device::new(&address);
    pc.store
        .set_mark(POD, &key("1"), Mark::Starred, true)
        .unwrap();
    round(&[&pc]).await;
    let (other, _dir) = service().await;
    let moved = Device {
        service: Client::new(&other, Token::new(TOKEN)).unwrap(),
        ..pc
    };
    let phone = Device::new(&other);
    round(&[&moved, &phone]).await;
    assert_eq!(phone.store.marked(POD, Mark::Starred).unwrap(), [key("1")]);
}

/// A device that reads the publishers' feeds itself.
struct Reader {
    store: std::sync::Arc<Store>,
    own: Client,
    service: Client,
}

impl Reader {
    fn new(address: &str) -> Self {
        let store = std::sync::Arc::new(Store::in_memory().unwrap());
        Self {
            own: Client::publishers(store.clone()).unwrap(),
            service: Client::new(address, Token::new(TOKEN)).unwrap(),
            store,
        }
    }

    async fn sync(&self) {
        sync(&self.service, &self.store, PUBLISHERS).await.unwrap();
    }

    async fn add(&self, url: &str) {
        self.own.add_feed(url, Mode::default()).await.unwrap();
        // So that two changes never have the same time.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    async fn names(&self) -> Vec<String> {
        let all = self.own.feeds().await.unwrap();
        all.iter().map(|f| f.name().to_owned()).collect()
    }
}

/// Feeds with one episode each, at any address that starts with their name.
async fn publisher() -> wiremock::MockServer {
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path_regex};
    let server = MockServer::start().await;
    for name in ["Yard", "Fog", "Salt"] {
        let text = format!(
            "<rss><channel><title>{name}</title><item><guid>1</guid><title>First of {name}</title>\
             <enclosure url=\"https://a.test/1.mp3\"/></item></channel></rss>"
        );
        Mock::given(path_regex(format!("^/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(text))
            .mount(&server)
            .await;
    }
    server
}

#[tokio::test]
async fn podcasts_without_a_server_are_followed_on_all_devices() {
    let ((address, _dir), web) = (service().await, publisher().await);
    let (pc, phone) = (Reader::new(&address), Reader::new(&address));
    let url = |name: &str| format!("{}/{name}", web.uri());
    // Both had podcasts before, one of them the same.
    pc.add(&url("Yard")).await;
    pc.add(&url("Fog")).await;
    phone.add(&url("Fog/")).await;
    phone.add(&url("Salt")).await;
    let before = phone.store.podcasts_version(PUBLISHERS).unwrap();
    for d in [&pc, &phone, &pc] {
        d.sync().await;
    }
    for d in [&pc, &phone] {
        assert_eq!(d.names().await, ["Fog", "Salt", "Yard"]);
        assert!(!d.store.has_unsynced(PUBLISHERS).unwrap());
    }
    assert_ne!(phone.store.podcasts_version(PUBLISHERS).unwrap(), before);

    // The new one is read at the next look, although the others were read just now.
    let hour = std::time::Duration::from_secs(3600);
    let found = phone.own.check_when_due(hour).await.unwrap();
    assert_eq!((found.new, found.failed), (1, 0));
    let new = phone.own.new_releases(5).await.unwrap();
    assert!(new.iter().any(|e| e.title == "First of Yard"));

    // Leaving one is for all devices too, and it can come back.
    let feeds = phone.own.feeds().await.unwrap();
    let fog = &feeds.iter().find(|f| f.name() == "Fog").unwrap().slug;
    phone.own.remove_feed(fog).await.unwrap();
    assert!(phone.store.has_unsynced(PUBLISHERS).unwrap());
    phone.sync().await;
    pc.sync().await;
    assert_eq!(pc.names().await, ["Salt", "Yard"]);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    pc.add(&url("Fog")).await;
    pc.sync().await;
    phone.sync().await;
    assert_eq!(phone.names().await, ["Fog", "Salt", "Yard"]);
}

#[tokio::test]
async fn a_personal_address_is_shared_only_when_asked_for() {
    let ((address, _dir), web) = (service().await, publisher().await);
    let (pc, phone) = (Reader::new(&address), Reader::new(&address));
    pc.add(&format!("{}/Yard?auth=moon", web.uri())).await;
    pc.add(&format!("{}/Fog", web.uri())).await;
    let all = async || {
        pc.sync().await;
        phone.sync().await;
    };
    all().await;
    assert_eq!(phone.names().await, ["Fog"]);
    assert_eq!(pc.store.held_back(PUBLISHERS).unwrap(), 1);
    assert!(!pc.store.has_unsynced(PUBLISHERS).unwrap());

    pc.store.share_held_back(PUBLISHERS).unwrap();
    all().await;
    all().await;
    for d in [&pc, &phone] {
        assert_eq!(d.names().await, ["Fog", "Yard"]);
        assert_eq!(d.store.held_back(PUBLISHERS).unwrap(), 0);
    }
}

#[tokio::test]
async fn a_server_and_the_publishers_do_not_mix() {
    let ((address, _dir), web) = (service().await, publisher().await);
    let (own, with_server) = (Reader::new(&address), Reader::new(&address));
    own.add(&format!("{}/Yard", web.uri())).await;
    own.sync().await;
    own.sync().await;
    sync(&with_server.service, &with_server.store, POD)
        .await
        .unwrap();
    assert!(with_server.names().await.is_empty());
}
