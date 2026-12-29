//! Plays previews of a server that is still at work on them.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread::sleep,
    time::{Duration, Instant},
};

use minuspod_core::*;
use serde_json::{Value, json};

/// 26 ms of silence.
const FRAME: usize = 417;
const SECOND: f64 = 1152.0 / 44_100.0;

#[derive(Default)]
struct Server {
    state: String,
    audio: Vec<u8>,
    /// Ends the next connections after so many bytes, without a proper end.
    breaks: Vec<usize>,
    asked: Vec<String>,
    refusal: Option<String>,
    /// What the server says about the episode once it is processed.
    finished: Option<Value>,
}

type Shared = Arc<Mutex<Server>>;

fn frames(n: usize) -> Vec<u8> {
    let mut one = vec![0xFF, 0xFB, 0x90, 0x00];
    one.resize(FRAME, 0);
    one.repeat(n)
}

fn serve() -> (Shared, Client) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = Shared::default();
    let inner = server.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let server = inner.clone();
            std::thread::spawn(move || answer(stream, &server));
        }
    });
    (server, Client::new(&address, None).unwrap())
}

fn answer(mut stream: TcpStream, server: &Shared) -> Option<()> {
    let mut lines = BufReader::new(stream.try_clone().ok()?);
    let (mut first, mut range, mut size) = (String::new(), 0, 0);
    lines.read_line(&mut first).ok()?;
    loop {
        let mut line = String::new();
        lines.read_line(&mut line).ok()?;
        let line = line.trim().to_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(from) = line.strip_prefix("range: bytes=") {
            range = from.trim_end_matches('-').parse().ok()?;
        }
        if let Some(n) = line.strip_prefix("content-length: ") {
            size = n.parse().ok()?;
        }
    }
    lines.read_exact(&mut vec![0; size]).ok()?;
    let what = first.split(' ').take(2).collect::<Vec<_>>().join(" ");
    let mut say = |status: &str, body: String| {
        let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\n");
        let end = format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all((head + &end).as_bytes()).ok()
    };
    if what.starts_with("GET /api/v1/streaming/streams") {
        let state = server.lock().unwrap().state.clone();
        let run = json!({ "state": state, "duration": 40.0, "adsRemoved": 1, "adsSeconds": 10.0,
                          "error": "No sound." });
        let all = if state.is_empty() {
            json!([])
        } else {
            json!([run])
        };
        return say("200 OK", json!({ "streams": all }).to_string());
    }
    server.lock().unwrap().asked.push(format!("{what} {range}"));
    if what == "GET /api/v1/feeds/a/episodes/1" {
        if let Some(episode) = &server.lock().unwrap().finished {
            return say("200 OK", episode.to_string());
        }
        let markers = json!([{ "start": 5.0, "end": 15.0 }, { "start": 20.0, "end": 21.0 }]);
        return say(
            "200 OK",
            json!({ "streamPreview": { "adMarkers": markers } }).to_string(),
        );
    }
    if what.starts_with("POST") {
        let mut s = server.lock().unwrap();
        if let Some(why) = &s.refusal {
            return say("409 Conflict", json!({ "error": why }).to_string());
        }
        s.state = "fetching".into();
        return say(
            "202 Accepted",
            json!({ "status": "processing" }).to_string(),
        );
    }
    let limit = server.lock().unwrap().breaks.pop();
    let status = if range > 0 {
        "206 Partial Content"
    } else {
        "200 OK"
    };
    let more = format!("Content-Range: bytes {range}-9999999/10000000\r\n");
    let more = if range > 0 { more } else { String::new() };
    let head = format!("HTTP/1.1 {status}\r\n{more}Transfer-Encoding: chunked\r\n\r\n");
    stream.write_all(head.as_bytes()).ok()?;
    let (mut at, mut sent) = (range, 0);
    loop {
        let (bytes, done) = {
            let s = server.lock().unwrap();
            let left = s.audio.get(at..).unwrap_or_default();
            (
                left[..left.len().min(1000)].to_vec(),
                matches!(s.state.as_str(), "done" | "error"),
            )
        };
        if bytes.is_empty() {
            if done {
                return stream.write_all(b"0\r\n\r\n").ok();
            }
            sleep(Duration::from_millis(10));
            continue;
        }
        write!(stream, "{:x}\r\n", bytes.len()).ok()?;
        stream.write_all(&bytes).ok()?;
        stream.write_all(b"\r\n").ok()?;
        at += bytes.len();
        sent += bytes.len();
        if limit.is_some_and(|l| sent >= l) {
            return None;
        }
    }
}

fn key() -> EpisodeKey {
    EpisodeKey {
        slug: "a".into(),
        episode_id: "1".into(),
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < Duration::from_secs(20), "{what}");
        sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_preview_plays_while_it_grows_and_survives_a_broken_connection() {
    let (server, client) = serve();
    server.lock().unwrap().breaks = vec![50_000];
    let dir = tempfile::tempdir().unwrap();
    let early = Early::open(&client, &key(), dir.path()).unwrap();
    let post = "POST /api/v1/episodes/a/1/reprocess 0";
    until("asked", || {
        server.lock().unwrap().asked.iter().any(|a| a == post)
    });
    let mut reader = early.reader(0.0, Arc::default()).unwrap();
    let mut late = early.reader(6.0, Arc::default()).unwrap();

    server.lock().unwrap().audio = frames(200);
    let mut start = vec![0; FRAME * 200];
    reader.read_exact(&mut start).unwrap();
    assert_eq!(start, frames(200));
    let state = early.state();
    assert!((state.ready - 200.0 * SECOND).abs() < 0.001);
    assert_eq!((state.length, state.ads), (Some(30.0), 1));
    assert!(!state.complete);
    // Nothing yet, which is not the end.
    assert_eq!(early.bytes(FRAME as u64 * 200, 10), Ok(Some(vec![])));

    // The rest, with what the server fills it up with.
    let mut all = frames(400);
    all.extend(b"APETAGEX");
    all.resize(all.len() + 3000, 0);
    {
        let mut s = server.lock().unwrap();
        s.audio = all;
        s.state = "done".into();
    }
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, frames(200));
    until("complete", || early.state().complete);
    let length = 400.0 * SECOND;
    assert!(
        early
            .state()
            .length
            .is_some_and(|l| (l - length).abs() < 0.001)
    );
    assert_eq!(early.bytes(FRAME as u64 * 400, 10), Ok(None));
    let ranges: Vec<_> = server.lock().unwrap().asked.clone();
    let resumed = ranges
        .iter()
        .filter(|a| a.contains("/audio") && !a.ends_with(" 0"));
    assert_eq!(resumed.count(), 1, "{ranges:?}");

    // This one waited for its place.
    let at = late.begin().unwrap();
    assert!((5.4..=6.0).contains(&at), "{at}");
    let mut rest = Vec::new();
    late.read_to_end(&mut rest).unwrap();
    assert_eq!(rest.len() % FRAME, 0);
    assert!((rest.len() as f64 / FRAME as f64 * SECOND - (length - at)).abs() < 0.001);

    // One ad was too short to be cut.
    until("cuts", || early.cuts() == [(5.0, 15.0)]);
    until("measured", || early.measured() > 9.0);
    assert_eq!(early.wave(30.0).unwrap().peaks.len(), 600);
    drop((early, reader, late));
    until("the file goes", || {
        dir.path().read_dir().unwrap().count() == 0
    });
}

#[test]
fn a_preview_that_fails_says_why() {
    let (server, client) = serve();
    let dir = tempfile::tempdir().unwrap();
    server.lock().unwrap().refusal = Some("No stream slot is free.".into());
    let early = Early::open(&client, &key(), dir.path()).unwrap();
    until("refused", || early.state().error.is_some());
    let error = early.state().error.unwrap();
    assert_eq!(error.to_string(), "No stream slot is free.");
    assert!(early.bytes(0, 10).is_err());

    // Playing again is another try.
    {
        let mut s = server.lock().unwrap();
        s.refusal = None;
        s.audio = frames(100);
        s.breaks = vec![1];
    }
    let mut reader = early.reader(0.0, Arc::default()).unwrap();
    reader.read_exact(&mut vec![0; FRAME * 100]).unwrap();
    assert!(early.state().error.is_none());

    // What came is still heard when the server gives up.
    server.lock().unwrap().state = "error".into();
    server.lock().unwrap().breaks = vec![1; 9];
    server.lock().unwrap().audio.extend(frames(20));
    let mut rest = Vec::new();
    let error = reader.read_to_end(&mut rest).unwrap_err();
    assert!(error.to_string().contains("No sound."), "{error}");
    assert!(!rest.is_empty());
}

#[test]
fn a_finished_episode_is_not_begun_again() {
    let (server, client) = serve();
    server.lock().unwrap().finished = Some(json!({ "status": "completed" }));
    let dir = tempfile::tempdir().unwrap();
    let early = Early::open(&client, &key(), dir.path()).unwrap();
    until("refused", || early.state().error.is_some());
    let asked = server.lock().unwrap().asked.clone();
    assert!(!asked.iter().any(|a| a.starts_with("POST")), "{asked:?}");
}

#[tokio::test]
async fn the_position_moves_to_the_finished_version() {
    let (server, client) = serve();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("library.db")).unwrap();
    let address = client.address().to_owned();
    let heard = Listened {
        position: 100.0,
        duration: 300.0,
        finished: false,
    };
    store.save_listened(&address, &key(), heard).unwrap();

    // The preview cut 10 seconds before this place, the finished version 30.
    let cuts = [(20.0, 30.0)];
    store.note_early(&address, &key(), 100.0, &cuts).unwrap();
    let settled = settle_early(&client, &store, &key()).await;
    assert_eq!(settled, Ok(Settled::NotYet));
    assert!(store.was_heard_early(&address, &key()));
    server.lock().unwrap().finished = Some(json!({
        "status": "completed", "originalDuration": 330.0, "newDuration": 300.0,
        "adMarkers": [{ "start": 20.0, "end": 30.0 }, { "start": 50.0, "end": 70.0 }],
    }));
    let settled = settle_early(&client, &store, &key()).await;
    let Ok(Settled::Finished(Some(new))) = settled else {
        panic!("{settled:?}");
    };
    assert_eq!((new.position, new.duration), (80.0, 300.0));
    assert_eq!(store.listened(&address).unwrap()[&key()], new);
    assert!(!store.was_heard_early(&address, &key()));

    // Nothing to move any more, or nobody heard anything of it yet.
    let settled = settle_early(&client, &store, &key()).await;
    assert_eq!(settled, Ok(Settled::Finished(None)));
}

/// Needs a MinusPod with previews on, and one of its episodes that is not processed:
/// SUBCAST_LIVE (address), SUBCAST_TOKEN, SUBCAST_EPISODE (podcast/id).
#[test]
#[ignore = "needs a server"]
fn a_real_server_sends_a_preview() {
    let var = |name: &str| std::env::var(name).unwrap();
    let token = Token::new(&var("SUBCAST_TOKEN"));
    let client = Client::new(&var("SUBCAST_LIVE"), token).unwrap();
    let episode = var("SUBCAST_EPISODE");
    let (slug, id) = episode.split_once('/').unwrap();
    let key = EpisodeKey {
        slug: slug.into(),
        episode_id: id.into(),
    };
    let dir = tempfile::tempdir().unwrap();
    let since = Instant::now();
    let early = Early::open(&client, &key, dir.path()).unwrap();
    let mut reader = early.reader(0.0, Arc::default()).unwrap();
    let mut all = Vec::new();
    let mut part = vec![0; 64 * 1024];
    let mut told = 0.0;
    loop {
        let n = reader.read(&mut part).unwrap();
        if n == 0 {
            break;
        }
        all.extend_from_slice(&part[..n]);
        let s = early.state();
        if s.ready > told + 60.0 {
            told = s.ready;
            println!("{:5.1} s: {s:?}", since.elapsed().as_secs_f64());
        }
    }
    sleep(Duration::from_secs(1));
    println!("{:?} cuts {:?}", early.state(), early.cuts());
    println!("{} bytes, measured {}", all.len(), early.measured());
    assert!(early.state().complete);
    assert!((early.measured() - early.state().ready).abs() < 1.0);
}

/// Against a real server that finds another ad the second time, once the file SUBCAST_MORE exists:
/// SUBCAST_LIVE (address), SUBCAST_LIVE_TOKEN, SUBCAST_EPISODE (podcast/id).
#[tokio::test]
#[ignore = "needs a MinusPod server"]
async fn a_real_second_cut_moves_the_place() {
    let var = |name: &str| std::env::var(name).unwrap();
    let client = Client::new(&var("SUBCAST_LIVE"), Token::new(&var("SUBCAST_LIVE_TOKEN"))).unwrap();
    let episode = var("SUBCAST_EPISODE");
    let (slug, id) = episode.split_once('/').unwrap();
    let key = EpisodeKey {
        slug: slug.into(),
        episode_id: id.into(),
    };
    let store = Store::in_memory().unwrap();
    let server = client.address();
    let _ = std::fs::remove_file(var("SUBCAST_MORE"));
    client.process(slug, id).await.unwrap();
    let first = minuspod_core::wait_until_cut(&client, &key, 0.0)
        .await
        .unwrap();
    minuspod_core::look_at_version(&client, &store, &key, None).await;
    assert_eq!(store.length_here(server, &key), Some(first));
    let heard = Listened {
        position: 500.0,
        duration: first,
        finished: false,
    };
    store.save_listened(server, &key, heard).unwrap();
    std::fs::write(var("SUBCAST_MORE"), "").unwrap();
    client.redo(&key, minuspod_core::Redo::Again).await.unwrap();
    let second = minuspod_core::wait_until_cut(&client, &key, first)
        .await
        .unwrap();
    minuspod_core::look_at_version(&client, &store, &key, None).await;
    let moved = store.keep_place(server, &key).unwrap().unwrap();
    println!("{first} -> {second}: 500 -> {}", moved.position);
    // The new ad was before this place, and all that is gone now was gone there.
    assert!((500.0 - moved.position - (first - second)).abs() < 0.5);
}
