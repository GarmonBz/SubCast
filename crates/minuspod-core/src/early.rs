//! Plays an episode while the server is still removing its ads.
//!
//! The server sends such a preview as one MP3 that grows, and ends the answer when it is done. All
//! that arrives goes into a file, so that any place that was reached can be played again at once.
//! The file goes when this is dropped. The server only works on while somebody listens, and an open
//! connection counts as that.

use std::{
    fmt,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use reqwest::{
    Method, StatusCode,
    header::{CONTENT_RANGE, RANGE},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use symphonia::core::io::ReadOnlySource;
use tokio::{sync::Notify, time::timeout};

use crate::{
    Client, EpisodeKey, EpisodeStatus, Error, Feed, FeedType, Listened, Result, Store, Version,
    Wave,
    client::{json, send},
    wave, work_done,
};

/// The server sends nothing while it works on the next part. A connection that is quiet for longer
/// is opened again, as it may be dead.
const QUIET: Duration = Duration::from_secs(150);
/// How often to ask how far the server is.
const LOOK_EVERY: Duration = Duration::from_secs(10);
const RETRY_AFTER: Duration = Duration::from_secs(3);
/// How long the server may be out of reach.
const GIVE_UP: Duration = Duration::from_secs(90);
/// How much is fetched again when a connection is resumed, to see that it is still the same audio.
const OVERLAP: u64 = 4096;
/// The server leaves shorter ads in.
const SHORTEST_CUT: f64 = 2.0;
const NAME: &str = "early-";

/// From and to, in seconds.
type Span = (f64, f64);

/// Which episodes the server lets people hear early.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EarlyRules {
    pub on: bool,
    slots: bool,
}

impl EarlyRules {
    /// From the server's settings.
    pub fn read(all: &Value) -> Self {
        let value = |name: &str| match &all[name] {
            Value::Object(o) => o.get("value").cloned().unwrap_or_default(),
            plain => plain.clone(),
        };
        let slots = value("streamSlots");
        let slots = slots
            .as_f64()
            .or_else(|| slots.as_str().and_then(|s| s.parse().ok()));
        Self {
            on: value("streamJitEnabled") == true,
            slots: slots.is_some_and(|n| n > 0.0),
        }
    }

    /// A podcast can differ from the rest of the server.
    pub fn allow(&self, feed: &Feed) -> bool {
        self.slots && feed.feed_type != FeedType::Youtube && feed.early.unwrap_or(self.on)
    }
}

/// How far a preview is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EarlyState {
    /// Seconds that can be played.
    pub ready: f64,
    /// About how long it will be. None while nobody knows.
    pub length: Option<f64>,
    /// Ads that were cut so far.
    pub ads: u32,
    /// All of it is there.
    pub complete: bool,
    pub error: Option<Error>,
}

#[derive(Default)]
struct State {
    /// What arrived, and how much of that is audio that can be read.
    got: u64,
    audio: u64,
    seconds: f64,
    /// Where each half second begins.
    index: Vec<(f64, u64)>,
    frames: Frames,
    /// As the publisher made it.
    source: Option<f64>,
    ads: u32,
    ads_seconds: f64,
    cuts: Vec<Span>,
    loud: Vec<f32>,
    complete: bool,
    error: Option<Error>,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    /// Closed, or to be tried again.
    bell: Notify,
    path: PathBuf,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // What stays behind goes when the next one is opened.
        let _ = std::fs::remove_file(&self.path);
    }
}

impl EarlyState {
    /// How long to draw it, and whether that is more than a guess. `known` is what the feed says.
    pub fn span(&self, known: Option<f64>) -> (f64, bool) {
        match self.length.or(known.filter(|k| *k > 0.0)) {
            Some(length) => (length.max(self.ready), true),
            None if self.complete => (self.ready, true),
            // Leaves room for what comes.
            None => (self.ready * 4.0 / 3.0, false),
        }
    }
}

/// An episode that is played before its time.
pub struct Early(Arc<Shared>);

impl Early {
    /// Has the server begin, unless it already did. The audio is kept in `dir` for as long as this
    /// lives.
    pub fn open(client: &Client, key: &EpisodeKey, dir: &Path) -> Result<Self> {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(dir)?;
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        if number == 0 {
            sweep(dir);
        }
        let path = dir.join(format!("{NAME}{}-{number}.mp3", process::id()));
        File::create(&path)?;
        // Its own connections, as those of `client` belong to another runtime.
        let client = client.patient()?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            bell: Notify::new(),
            path,
        });
        let (inner, key) = (shared.clone(), key.clone());
        std::thread::spawn(move || runtime.block_on(run(&client, &key, &inner)));
        let this = Self(shared);
        let reader = this.reader(0.0, Arc::default())?;
        std::thread::spawn(move || measure(reader));
        Ok(this)
    }

    pub fn state(&self) -> EarlyState {
        let s = self.0.lock();
        let left = s.source.map(|l| (l - s.ads_seconds).max(s.seconds));
        EarlyState {
            ready: s.seconds,
            length: if s.complete { Some(s.seconds) } else { left },
            ads: s.ads,
            complete: s.complete,
            error: s.error.clone(),
        }
    }

    /// The shape of what is there, with room for the rest of an episode of this length. None while
    /// nothing is there.
    pub fn wave(&self, length: f64) -> Option<Wave> {
        let loud = self.0.lock().loud.clone();
        Wave::begun(&loud, length)
    }

    /// Seconds whose shape is known.
    pub fn measured(&self) -> f64 {
        self.0.lock().loud.len() as f64 / f64::from(wave::PIECES_PER_SECOND)
    }

    /// The ads that were cut, in seconds of the original.
    pub fn cuts(&self) -> Vec<Span> {
        self.0.lock().cuts.clone()
    }

    /// Goes on after a problem.
    pub fn retry(&self) {
        if self.0.lock().error.take().is_some() {
            self.0.bell.notify_one();
        }
    }

    /// Reads from this moment on, and waits for what is not there yet until `stop` is set.
    pub fn reader(&self, from: f64, stop: Arc<AtomicBool>) -> Result<EarlyReader> {
        self.retry();
        Ok(EarlyReader {
            file: File::open(&self.0.path)?,
            from,
            start: None,
            position: 0,
            stop,
            patient: false,
            shared: self.0.clone(),
        })
    }

    /// Up to `size` bytes from this place. Waits a moment for them, and brings nothing if they are
    /// not there by then. None at the end.
    pub fn bytes(&self, at: u64, size: usize) -> Result<Option<Vec<u8>>> {
        let mut state = self.0.lock();
        if at >= state.audio && !state.complete && state.error.is_none() {
            state = wait(&self.0, state, Duration::from_millis(300));
        }
        let size = state.audio.saturating_sub(at).min(size as u64) as usize;
        if size == 0 {
            return match &state.error {
                Some(e) => Err(e.clone()),
                None if state.complete => Ok(None),
                None => Ok(Some(Vec::new())),
            };
        }
        drop(state);
        let mut bytes = vec![0; size];
        let mut file = File::open(&self.0.path)?;
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut bytes)?;
        Ok(Some(bytes))
    }
}

impl fmt::Debug for Early {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.state().fmt(f)
    }
}

impl Drop for Early {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.changed.notify_all();
        self.0.bell.notify_one();
    }
}

fn wait<'a>(
    shared: &Shared,
    state: MutexGuard<'a, State>,
    time: Duration,
) -> MutexGuard<'a, State> {
    let woken = shared.changed.wait_timeout(state, time);
    woken.unwrap_or_else(PoisonError::into_inner).0
}

/// Removes what is left from a time when the app was killed.
fn sweep(dir: &Path) {
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if file.file_name().to_string_lossy().starts_with(NAME) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

pub struct EarlyReader {
    file: File,
    from: f64,
    /// Where the audio begins that was asked for, once it is there.
    start: Option<(f64, u64)>,
    /// Counted from there.
    position: u64,
    stop: Arc<AtomicBool>,
    /// Waits on when there is a problem.
    patient: bool,
    shared: Arc<Shared>,
}

impl EarlyReader {
    /// The moment that this really begins at, a little before the one that was asked for.
    pub fn begin(&mut self) -> io::Result<f64> {
        if let Some((at, _)) = self.start {
            return Ok(at);
        }
        let from = self.from;
        let start = self.wait(|s| {
            let there = s.seconds > from || s.complete;
            let after = s.index.partition_point(|(at, _)| *at <= from);
            there.then(|| s.index[..after].last().copied().unwrap_or_default())
        })?;
        self.start = Some(start);
        Ok(start.0)
    }

    fn wait<T>(&self, get: impl Fn(&State) -> Option<T>) -> io::Result<T> {
        let mut state = self.shared.lock();
        loop {
            if let Some(found) = get(&state) {
                return Ok(found);
            }
            if let Some(e) = state.error.as_ref().filter(|_| !self.patient) {
                return Err(io::Error::other(e.to_string()));
            }
            if self.stop.load(Ordering::Relaxed) || state.closed {
                return Err(io::Error::other("stopped"));
            }
            state = wait(&self.shared, state, Duration::from_millis(100));
        }
    }
}

impl Read for EarlyReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.begin()?;
        let at = self.start.map_or(0, |s| s.1) + self.position;
        let left = self.wait(|s| match s.audio.saturating_sub(at) {
            0 if s.complete => Some(0),
            0 => None,
            left => Some(left),
        })?;
        let size = left.min(out.len() as u64) as usize;
        self.file.seek(SeekFrom::Start(at))?;
        let n = self.file.read(&mut out[..size])?;
        self.position += n as u64;
        Ok(n)
    }
}

impl Seek for EarlyReader {
    /// Nobody knows where the end is.
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.position.checked_add_signed(by),
            SeekFrom::End(_) => return Err(io::ErrorKind::Unsupported.into()),
        };
        self.position = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

/// Finds out how it sounds, as it comes in.
fn measure(mut reader: EarlyReader) {
    // Problems are for the player to tell. The rest may still come.
    reader.patient = true;
    let shared = reader.shared.clone();
    let source = Box::new(ReadOnlySource::new(reader));
    wave::listen(source, "mp3", |loud| shared.lock().loud.push(loud));
}

/// Splits MP3 into its frames, which tells how long it is and where the audio ends. The server fills
/// up the end of a finished preview with a tag full of zeros.
#[derive(Default)]
struct Frames {
    rest: Vec<u8>,
    ended: bool,
}

impl Frames {
    /// Calls `on` with the bytes and seconds of each whole frame.
    fn push(&mut self, bytes: &[u8], mut on: impl FnMut(u64, f64)) {
        if self.ended {
            return;
        }
        self.rest.extend_from_slice(bytes);
        let mut at = 0;
        let mut skipped = 0;
        while let Some(head) = self.rest.get(at..at + 10) {
            if head.starts_with(b"APETAGEX") {
                self.ended = true;
                break;
            }
            let Some((size, seconds)) = frame(head) else {
                at += 1;
                skipped += 1;
                continue;
            };
            if self.rest.len() < at + size {
                break;
            }
            at += size;
            on(size as u64 + skipped, seconds);
            skipped = 0;
        }
        // What was skipped is looked at again, so that it counts with the next frame.
        self.rest.drain(..at - skipped as usize);
    }
}

/// The size and the length of an MP3 frame with this header.
fn frame(head: &[u8]) -> Option<(usize, f64)> {
    const ONE: [usize; 14] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const TWO: [usize; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    if head[0] != 0xFF || head[1] & 0xE6 != 0xE2 {
        return None;
    }
    let (rates, divided, samples) = match head[1] >> 3 & 3 {
        3 => (ONE, 1, 1152),
        2 => (TWO, 2, 576),
        0 => (TWO, 4, 576),
        _ => return None,
    };
    let bits = rates.get(usize::from(head[2] >> 4).checked_sub(1)?)? * 1000;
    let rate = [44_100, 48_000, 32_000].get(usize::from(head[2] >> 2 & 3))? / divided;
    let padding = usize::from(head[2] >> 1 & 1);
    let size = samples / 8 * bits / rate + padding;
    Some((size, samples as f64 / rate as f64))
}

/// What the server says about a preview.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Run {
    state: String,
    duration: Option<f64>,
    ads_removed: Option<u32>,
    ads_seconds: Option<f64>,
    error: Option<String>,
}

async fn run(client: &Client, key: &EpisodeKey, shared: &Shared) {
    while !shared.lock().closed {
        let work = async {
            tokio::select! {
                done = fill(client, key, shared) => done,
                () = follow(client, key, shared) => Ok(()),
            }
        };
        let result = tokio::select! {
            result = work => result,
            () = shared.bell.notified() => continue,
        };
        {
            let mut state = shared.lock();
            match result {
                Ok(()) => state.complete = true,
                Err(e) => state.error = Some(e),
            }
        }
        shared.changed.notify_all();
        shared.bell.notified().await;
    }
}

/// Keeps asking how far the server is.
async fn follow(client: &Client, key: &EpisodeKey, shared: &Shared) {
    loop {
        // The first word about the length is worth having early.
        let known = shared.lock().source.is_some();
        let pause = if known { LOOK_EVERY } else { RETRY_AFTER };
        tokio::time::sleep(pause).await;
        // The connection for the audio tells of problems.
        let _ = look(client, key, shared).await;
    }
}

async fn look(client: &Client, key: &EpisodeKey, shared: &Shared) -> Result<Option<Run>> {
    #[derive(Deserialize)]
    struct Body {
        streams: Vec<Run>,
    }
    let req = client.request(Method::GET, &["streaming", "streams"]);
    let req = req.query(&[("slug", &key.slug), ("episodeId", &key.episode_id)]);
    let Some(run) = json::<Body>(req).await?.streams.into_iter().next() else {
        return Ok(None);
    };
    let ads = run.ads_removed.unwrap_or(0);
    let more = {
        let mut state = shared.lock();
        state.source = run.duration.filter(|d| *d > 0.0).or(state.source);
        state.ads_seconds = run.ads_seconds.unwrap_or(0.0);
        std::mem::replace(&mut state.ads, ads) != ads || state.cuts.is_empty() && ads > 0
    };
    if more {
        let episode = client.episode_json(key).await?;
        let cuts = spans(&episode["streamPreview"]["adMarkers"]);
        shared.lock().cuts = cuts;
    }
    Ok(Some(run))
}

fn spans(markers: &Value) -> Vec<Span> {
    let all = markers.as_array().into_iter().flatten();
    all.filter_map(|m| Some((m["start"].as_f64()?, m["end"].as_f64()?)))
        .filter(|(from, to)| to - from >= SHORTEST_CUT)
        .collect()
}

pub(crate) fn is_finished(episode: &Value) -> bool {
    let status = serde_json::from_value(episode["status"].clone());
    matches!(status, Ok(EpisodeStatus::Completed))
}

/// Has the server begin with an episode.
async fn begin(client: &Client, key: &EpisodeKey) -> Result<()> {
    // The list may be old. It would throw away the finished version.
    let episode = client.episode_json(key).await?;
    if is_finished(&episode) {
        return Err(Error::Early(
            "This episode is processed by now. Load the list again and play it.".into(),
        ));
    }
    let path = ["episodes", &key.slug, &key.episode_id, "reprocess"];
    let req = client.request(Method::POST, &path);
    match json::<Value>(req.json(&json!({ "mode": "streaming" }))).await {
        Ok(_) => Ok(()),
        // Somebody else was faster.
        Err(Error::Server {
            status: 409,
            message,
        }) if message.contains("already running") => Ok(()),
        Err(Error::Server {
            status: 409,
            message,
        }) => Err(Error::Early(message)),
        Err(e) => Err(e),
    }
}

/// Fetches all of it, however long the server takes.
async fn fill(client: &Client, key: &EpisodeKey, shared: &Shared) -> Result<()> {
    let run = look(client, key, shared).await?;
    let mut begun = false;
    if run.is_none_or(|r| matches!(r.state.as_str(), "error" | "cancelled")) {
        begin(client, key).await?;
        begun = true;
    }
    let mut trouble: Option<Instant> = None;
    loop {
        let before = shared.lock().got;
        let pulled = pull(client, key, shared).await;
        if let Err(e @ (Error::Early(_) | Error::Unauthorized(_) | Error::Io(_))) = pulled {
            return Err(e);
        }
        let news = shared.lock().got > before;
        let run = match look(client, key, shared).await {
            Ok(run) => run,
            Err(e) => {
                let since = *trouble.get_or_insert_with(Instant::now);
                if since.elapsed() > GIVE_UP {
                    return Err(e);
                }
                tokio::time::sleep(RETRY_AFTER).await;
                continue;
            }
        };
        trouble = None;
        let run = run.unwrap_or_default();
        let missing = matches!(pulled, Err(Error::NotFound(_)));
        match run.state.as_str() {
            "done" if matches!(pulled, Ok(true)) => return Ok(()),
            "fetching" | "streaming" | "waiting" => {}
            "error" | "cancelled" => {
                // Whole command lines help nobody here. They are in the server's log.
                let why = run.error.filter(|e| !e.starts_with("Command "));
                let why = why.map(|e| format!(" {e}")).unwrap_or_default();
                return Err(Error::Early(format!(
                    "The server could not go on with the preview.{why}"
                )));
            }
            // An old one whose audio is gone.
            _ if missing && before == 0 && !begun => {
                begin(client, key).await?;
                begun = true;
            }
            // It gave up on the preview, and makes the finished version instead.
            _ if missing || matches!(pulled, Ok(true)) && !news => {
                return Err(Error::Early(
                    "The preview ends here. Open the episode again when it is processed.".into(),
                ));
            }
            _ => {}
        }
        tokio::time::sleep(RETRY_AFTER).await;
    }
}

/// Takes what one connection brings. True if the server ended it, false if it went quiet.
async fn pull(client: &Client, key: &EpisodeKey, shared: &Shared) -> Result<bool> {
    let from = shared.lock().got.saturating_sub(OVERLAP);
    let req = client.request(
        Method::GET,
        &["streaming", &key.slug, &key.episode_id, "audio"],
    );
    let req = if from > 0 {
        req.header(RANGE, format!("bytes={from}-"))
    } else {
        req
    };
    let Ok(res) = timeout(QUIET, send(req)).await else {
        return Ok(false);
    };
    let mut res = res?;
    // bytes 1000-99999/100000
    let start = res.headers().get(CONTENT_RANGE);
    let start = start.and_then(|v| v.to_str().ok()?.split([' ', '-']).nth(1)?.parse().ok());
    let mut at = match res.status() {
        StatusCode::PARTIAL_CONTENT => start.unwrap_or(from),
        _ => 0,
    };
    loop {
        let Ok(chunk) = timeout(QUIET, res.chunk()).await else {
            return Ok(false);
        };
        let Some(chunk) = chunk.map_err(Error::broken_off)? else {
            return Ok(true);
        };
        keep(shared, at, &chunk)?;
        at += chunk.len() as u64;
    }
}

/// Adds what is new of these bytes, which belong at `at`.
fn keep(shared: &Shared, at: u64, bytes: &[u8]) -> Result<()> {
    let got = shared.lock().got;
    let known = got.saturating_sub(at).min(bytes.len() as u64) as usize;
    let (old, new) = bytes.split_at(known);
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&shared.path)?;
    let mut same = vec![0; known];
    file.seek(SeekFrom::Start(at.min(got)))?;
    file.read_exact(&mut same)?;
    if same != old || at > got {
        return Err(Error::Early(
            "The server started over with this episode. Play it again.".into(),
        ));
    }
    file.write_all(new)?;
    file.flush()?;
    let mut state = shared.lock();
    let s = &mut *state;
    s.got += new.len() as u64;
    let (audio, seconds, index) = (&mut s.audio, &mut s.seconds, &mut s.index);
    s.frames.push(new, |size, length| {
        if index.last().is_none_or(|(at, _)| *seconds >= at + 0.5) {
            index.push((*seconds, *audio));
        }
        *audio += size;
        *seconds += length;
    });
    drop(state);
    shared.changed.notify_all();
    Ok(())
}

/// Where a moment of the preview is in the original.
pub(crate) fn before_cuts(at: f64, early: &[Span]) -> f64 {
    let mut original = at;
    for (from, to) in joined(early) {
        if original >= from {
            original += to - from;
        }
    }
    original
}

/// Where a moment of the preview is in the finished episode, which may have other cuts. `gap` is the
/// length of the sound that the server puts in the place of each.
fn moved(at: f64, early: &[Span], finished: &[Span], gap: f64) -> f64 {
    let original = before_cuts(at, early);
    let before = joined(finished).into_iter().filter(|c| c.0 < original);
    let gone: f64 = before.map(|(from, to)| to.min(original) - from - gap).sum();
    (original - gone).max(0.0)
}

fn joined(cuts: &[Span]) -> Vec<Span> {
    let mut sorted = cuts.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut all: Vec<Span> = Vec::new();
    for (from, to) in sorted {
        match all.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => all.push((from, to)),
        }
    }
    all
}

/// Whether an episode that was heard early is finished by now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Settled {
    /// It goes on as a preview.
    NotYet,
    /// It is, and it was heard up to here in the finished version. None if that did not change.
    Finished(Option<Listened>),
}

/// Moves the position of an episode that was heard early to the same words in the finished one, if
/// that is there.
pub async fn settle_early(client: &Client, store: &Store, key: &EpisodeKey) -> Result<Settled> {
    let server = client.address();
    let episode = client.episode_json(key).await?;
    if !is_finished(&episode) {
        return Ok(Settled::NotYet);
    }
    if let Some(version) = Version::from_api(&episode) {
        store.note_version(server, key, &version)?;
    }
    let Some((at, early)) = store.early(server, key)? else {
        return Ok(Settled::Finished(None));
    };
    store.forget_early(server, key)?;
    let heard = store.listened(server)?.remove(key);
    // Went on elsewhere since, with other audio.
    let Some(mut new) = heard.filter(|l| !l.finished && (l.position - at).abs() < 0.5) else {
        return Ok(Settled::Finished(None));
    };
    let found = work_done::found(&episode);
    let cut = found
        .iter()
        .filter(|f| f.cut && f.fate != work_done::BEEPED);
    let cuts = joined(&cut.map(|f| (f.start, f.end)).collect::<Vec<_>>());
    let lengths = (
        episode["originalDuration"].as_f64(),
        episode["newDuration"].as_f64(),
    );
    if let (Some(before), Some(after)) = lengths {
        let gone: f64 = cuts.iter().map(|(from, to)| to - from).sum();
        let gap = (after - before + gone) / cuts.len().max(1) as f64;
        let gap = if (0.0..=wave::LONGEST_GAP).contains(&gap) {
            gap
        } else {
            0.0
        };
        new.position = moved(at, &early, &cuts, gap).min(after);
        new.duration = after;
        store.save_listened(server, key, new)?;
    }
    Ok(Settled::Finished(Some(new)))
}

impl Client {
    /// Which episodes can be played before the server is done with them. An older server has no
    /// such thing.
    pub async fn early_rules(&self) -> Result<EarlyRules> {
        if !self.has_server() {
            return Ok(EarlyRules::default());
        }
        let all: Value = json(self.request(Method::GET, &["settings"])).await?;
        Ok(EarlyRules::read(&all))
    }
}

impl Store {
    /// Notes that an episode was heard early up to here, and what was cut from it.
    pub fn note_early(
        &self,
        server: &str,
        key: &EpisodeKey,
        position: f64,
        cuts: &[Span],
    ) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO early (server, slug, episode_id, position, cuts)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                server,
                key.slug,
                key.episode_id,
                position,
                json!(cuts).to_string()
            ],
        )?;
        Ok(())
    }

    fn early(&self, server: &str, key: &EpisodeKey) -> Result<Option<(f64, Vec<Span>)>> {
        let found = self.conn().query_row(
            "SELECT position, cuts FROM early
             WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
            params![server, key.slug, key.episode_id],
            |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
        );
        let found = found.optional()?;
        Ok(found.map(|(at, cuts)| (at, serde_json::from_str(&cuts).unwrap_or_default())))
    }

    pub fn was_heard_early(&self, server: &str, key: &EpisodeKey) -> bool {
        self.early(server, key).is_ok_and(|e| e.is_some())
    }

    fn forget_early(&self, server: &str, key: &EpisodeKey) -> Result<()> {
        self.conn().execute(
            "DELETE FROM early WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
            params![server, key.slug, key.episode_id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_that_nobody_knows_is_a_guess() {
        let mut state = EarlyState {
            ready: 300.0,
            ..Default::default()
        };
        assert_eq!(state.span(None), (400.0, false));
        assert_eq!(state.span(Some(0.0)), (400.0, false));
        assert_eq!(state.span(Some(720.0)), (720.0, true));
        state.length = Some(690.0);
        assert_eq!(state.span(Some(720.0)), (690.0, true));
        state = EarlyState {
            complete: true,
            length: None,
            ..state
        };
        assert_eq!(state.span(None), (300.0, true));
    }

    #[test]
    fn frames_are_counted_across_packets_and_the_filling_is_left_out() {
        // 128 kbit/s at 44.1 kHz: 417 bytes and 26 ms.
        let mut one = vec![0xFF, 0xFB, 0x90, 0x00];
        one.resize(417, 0);
        let mut all = b"??".to_vec();
        (0..100).for_each(|_| all.extend(&one));
        all.extend(b"APETAGEX");
        all.resize(all.len() + 5000, 0);
        for size in [1, 7, 1000, 100_000] {
            let mut frames = Frames::default();
            let (mut bytes, mut seconds) = (0, 0.0);
            for part in all.chunks(size) {
                frames.push(part, |b, s| {
                    bytes += b;
                    seconds += s;
                });
            }
            assert_eq!(bytes, 41_702, "{size}");
            assert!((seconds - 2.612_f64).abs() < 0.001);
            assert!(frames.ended);
        }
        // MPEG 2 at 22.05 kHz with 64 kbit/s.
        assert_eq!(frame(&[0xFF, 0xF3, 0x80, 0]).unwrap().0, 208);
        assert!(frame(&[0xFF, 0xFF, 0xFF, 0]).is_none());
    }

    #[test]
    fn a_position_moves_to_the_same_words() {
        let early = [(100.0, 160.0)];
        // The finished one also has a cut at the start, and another end.
        let finished = [(0.0, 30.0), (100.0, 170.0), (500.0, 560.0)];
        assert_eq!(moved(50.0, &early, &finished, 0.0), 20.0);
        // 200 of the preview is 260 of the original.
        assert_eq!(moved(200.0, &early, &finished, 0.0), 160.0);
        assert_eq!(moved(200.0, &early, &finished, 1.0), 162.0);
        // In the middle of an ad that the preview still had.
        assert_eq!(moved(470.0, &early, &finished, 0.0), 400.0);
        assert_eq!(moved(70.0, &[], &[], 0.0), 70.0);
    }
}
