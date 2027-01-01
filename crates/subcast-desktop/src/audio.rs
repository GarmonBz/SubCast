//! Plays one episode, from this PC or straight from the server. Opening, seeking and waiting for
//! the network or a sound device can take a moment, so it all happens on threads of its own and
//! never holds up the window.

use std::{
    fs::File,
    io::{BufReader, Read, Seek},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError},
    },
    time::Duration,
};

use minuspod_core::{Client, Early, EpisodeKey, OnlySound, Remote};
use rodio::{ChannelCount, Decoder, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source, cpal};

use crate::{boost::Boost, stretch::Stretch, trim::Trim};

const REPORT_EVERY: Duration = Duration::from_millis(200);
/// While waiting for the first sound.
const START_EVERY: Duration = Duration::from_millis(20);
/// Pieces of sound made ahead, together about a quarter of a second at normal speed. More would
/// make a new speed slow to take effect.
const READY: usize = 12;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// The last order this state takes into account. Anything older is out of date.
    pub order: u64,
    pub position: f64,
    /// None when the file does not say.
    pub duration: Option<f64>,
    pub playing: bool,
    /// Meant to play, but the sound has not arrived from the server yet.
    pub waiting: bool,
    pub ended: bool,
    pub error: Option<String>,
    /// Seconds of silence left out since the episode was loaded.
    pub trimmed: f64,
}

/// Where the sound comes from.
#[derive(Debug, Clone)]
pub enum Media {
    File(PathBuf),
    Server(Client, EpisodeKey),
    /// While the server still removes its ads.
    Early(Arc<Early>),
    /// With its ads, for looking them over.
    Original(Client, EpisodeKey),
}

#[derive(Debug, Clone)]
// One is sent per episode, so its size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum Order {
    Load {
        media: Media,
        position: f64,
        play: bool,
    },
    Play,
    Pause,
    Seek(f64),
    Close,
}

/// What changes while something plays.
struct Dials {
    speed: AtomicU32,
    volume: AtomicU32,
    /// Whether pauses are shortened.
    trim: AtomicBool,
    /// Whether quiet voices are made louder.
    boost: AtomicBool,
}

fn get(dial: &AtomicU32) -> f32 {
    f32::from_bits(dial.load(Relaxed))
}

/// The window's side of the audio thread. The thread ends when this is dropped.
pub struct Audio {
    orders: Sender<(u64, Order)>,
    state: Arc<Mutex<State>>,
    dials: Arc<Dials>,
    last: u64,
}

impl Audio {
    pub fn start() -> Self {
        let (orders, inbox) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        let dials = Arc::new(Dials {
            speed: AtomicU32::new(1_f32.to_bits()),
            volume: AtomicU32::new(1_f32.to_bits()),
            trim: AtomicBool::new(false),
            boost: AtomicBool::new(false),
        });
        let (shared, deck) = (state.clone(), Deck::new(dials.clone()));
        std::thread::spawn(move || run(&inbox, deck, &shared));
        Self {
            orders,
            state,
            dials,
            last: 0,
        }
    }

    /// Returns the number that [`State::order`] has once the order is carried out.
    pub fn send(&mut self, order: Order) -> u64 {
        self.last += 1;
        // Fails only if the audio thread crashed; the state then simply stops changing.
        let _ = self.orders.send((self.last, order));
        self.last
    }

    pub fn set_speed(&self, speed: f32) {
        self.dials.speed.store(speed.to_bits(), Relaxed);
    }

    pub fn set_trim(&self, on: bool) {
        self.dials.trim.store(on, Relaxed);
    }

    pub fn set_boost(&self, on: bool) {
        self.dials.boost.store(on, Relaxed);
    }

    /// From 0 to 1, as the listener hears it.
    pub fn set_volume(&self, volume: f32) {
        // Ears are far more sensitive to quiet sounds, so half the way is a quarter of the signal.
        let signal = volume * volume;
        self.dials.volume.store(signal.to_bits(), Relaxed);
    }

    #[cfg(test)]
    pub fn last_order(&self) -> u64 {
        self.last
    }

    pub fn state(&self) -> State {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn run(inbox: &Receiver<(u64, Order)>, mut deck: Deck, shared: &Mutex<State>) {
    loop {
        // Nothing changes by itself while paused, so sleep until there is an order.
        let next = match &deck.output {
            Some(o) if o.player.is_none() => inbox.recv_timeout(START_EVERY),
            Some(_) => inbox.recv_timeout(REPORT_EVERY),
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok((number, order)) => deck.obey(number, order),
            Err(RecvTimeoutError::Timeout) => deck.check(),
            Err(RecvTimeoutError::Disconnected) => return,
        }
        *shared.lock().unwrap_or_else(PoisonError::into_inner) = deck.state.clone();
    }
}

/// The sound device is only open while playing. Pausing lets go of it, and playing or seeking
/// starts a fresh stream at the right place, so a device that was unplugged never gets stuck.
struct Deck {
    media: Option<Media>,
    /// Keeps what was already fetched, so that a pause or a jump does not fetch it again.
    remote: Option<Arc<Remote>>,
    dials: Arc<Dials>,
    state: State,
    output: Option<Output>,
}

struct Output {
    /// None until the first sound is there.
    player: Option<rodio::Player>,
    flow: Arc<Flow>,
    blocks: Option<Receiver<Block>>,
    device_lost: Arc<AtomicBool>,
    sink: MixerDeviceSink,
}

impl Drop for Output {
    fn drop(&mut self) {
        self.flow.stop.store(true, Relaxed);
    }
}

/// What the threads that make and play the sound tell the deck.
#[derive(Default)]
struct Flow {
    /// The bits of an f64, like `trimmed`.
    position: AtomicU64,
    trimmed: AtomicU64,
    waiting: AtomicBool,
    format: OnceLock<(ChannelCount, SampleRate)>,
    duration: OnceLock<f64>,
    error: OnceLock<String>,
    stop: Arc<AtomicBool>,
}

struct Block {
    samples: Vec<f32>,
    /// The place in the episode right after this block.
    end: f64,
    /// Seconds of silence left out up to there.
    trimmed: f64,
}

impl Deck {
    fn new(dials: Arc<Dials>) -> Self {
        Self {
            media: None,
            remote: None,
            dials,
            state: State::default(),
            output: None,
        }
    }

    fn obey(&mut self, number: u64, order: Order) {
        self.update_position();
        self.state.order = number;
        self.state.error = None;
        let result = match order {
            Order::Load {
                media,
                position,
                play,
            } => {
                self.output = None;
                self.remote = None;
                self.state = State {
                    order: number,
                    position,
                    ..State::default()
                };
                // A file is checked at once. The server is only asked when it should play.
                let checked = match &media {
                    Media::File(path) => open_file(path).map(|f| length(&f)),
                    Media::Server(..) | Media::Original(..) | Media::Early(_) => Ok(None),
                };
                match checked {
                    Ok(length) => {
                        self.state.duration = length;
                        self.media = Some(media);
                        if play { self.play() } else { Ok(()) }
                    }
                    Err(e) => {
                        self.media = None;
                        Err(e)
                    }
                }
            }
            Order::Play if self.output.is_some() => Ok(()),
            Order::Play => self.play(),
            Order::Pause => {
                self.pause();
                Ok(())
            }
            Order::Seek(to) => {
                self.state.position = to;
                self.state.ended = false;
                if self.output.is_some() {
                    self.play()
                } else {
                    Ok(())
                }
            }
            Order::Close => {
                *self = Self {
                    state: State {
                        order: number,
                        ..State::default()
                    },
                    ..Self::new(self.dials.clone())
                };
                Ok(())
            }
        };
        if let Err(e) = result {
            self.fail(e);
        }
    }

    fn play(&mut self) -> Result<(), String> {
        self.output = None;
        let Some(media) = self.media.clone() else {
            return Ok(());
        };
        let device_lost = Arc::new(AtomicBool::new(false));
        let sink = open_device(device_lost.clone()).map_err(|e| format!("No sound output. {e}"))?;
        let from = self.state.position;
        let flow = Arc::new(Flow::default());
        flow.position.store(from.to_bits(), Relaxed);
        let trimmed = self.state.trimmed;
        flow.trimmed.store(trimmed.to_bits(), Relaxed);
        let (tx, blocks) = mpsc::sync_channel(READY);
        let (dials, shared) = (self.dials.clone(), flow.clone());
        let remote = match (&media, &self.remote) {
            (Media::File(_) | Media::Early(_), _) => None,
            (_, Some(remote)) => Some(remote.clone()),
            (Media::Server(client, key), None) => {
                let remote = Remote::open(client, key);
                let remote = Arc::new(remote.map_err(|e| e.to_string())?);
                self.remote = Some(remote.clone());
                Some(remote)
            }
            (Media::Original(client, key), None) => {
                let remote = Remote::open_original(client, key);
                let remote = Arc::new(remote.map_err(|e| e.to_string())?);
                self.remote = Some(remote.clone());
                Some(remote)
            }
        };
        std::thread::spawn(move || {
            let result = match (media, remote) {
                (_, Some(remote)) => {
                    let result = open_remote(&remote, shared.stop.clone())
                        .and_then(|sound| feed(sound, from, &shared, &dials, &tx));
                    // A broken connection looks like the end of the file to the decoder.
                    remote.error().map_or(result, |e| Err(e.to_string()))
                }
                (Media::File(path), None) => {
                    open_file(&path).and_then(|sound| feed(sound, from, &shared, &dials, &tx))
                }
                (Media::Early(early), None) => {
                    let result = feed_early(&early, from, &shared, &dials, &tx);
                    early.state().error.map_or(result, |e| Err(e.to_string()))
                }
                (Media::Server(..) | Media::Original(..), None) => Ok(()),
            };
            if let Err(e) = result {
                let _ = shared.error.set(e);
            }
            // Only now does the player see that there is no more.
            drop(tx);
        });
        self.output = Some(Output {
            player: None,
            flow,
            blocks: Some(blocks),
            device_lost,
            sink,
        });
        self.state.playing = true;
        self.state.waiting = true;
        self.state.ended = false;
        Ok(())
    }

    fn pause(&mut self) {
        self.output = None;
        self.state.playing = false;
        self.state.waiting = false;
    }

    fn fail(&mut self, error: String) {
        self.pause();
        self.state.error = Some(error);
    }

    fn check(&mut self) {
        self.update_position();
        let Some(out) = &mut self.output else { return };
        if out.device_lost.load(Relaxed) {
            return self.fail("The sound output went away, so playback is paused.".into());
        }
        if let Some(player) = &out.player {
            if player.empty() {
                match out.flow.error.get().cloned() {
                    Some(e) => self.fail(e),
                    None => {
                        self.pause();
                        self.state.ended = true;
                    }
                }
            }
        } else if let Some((channels, rate)) = out.flow.format.get().copied() {
            if let Some(blocks) = out.blocks.take() {
                let player = rodio::Player::connect_new(out.sink.mixer());
                player.append(Outlet {
                    blocks,
                    now: Vec::new().into_iter(),
                    end: self.state.position,
                    trimmed: self.state.trimmed,
                    trimmed_before: self.state.trimmed,
                    volume: 0.0,
                    dials: self.dials.clone(),
                    flow: out.flow.clone(),
                    channels,
                    rate,
                });
                out.player = Some(player);
            }
        } else if let Some(e) = out.flow.error.get().cloned() {
            self.fail(e);
        }
    }

    fn update_position(&mut self) {
        if let Some(out) = &self.output {
            self.state.position = f64::from_bits(out.flow.position.load(Relaxed));
            self.state.trimmed = f64::from_bits(out.flow.trimmed.load(Relaxed));
            self.state.waiting = out.player.is_none() || out.flow.waiting.load(Relaxed);
            self.state.duration = out.flow.duration.get().copied().or(self.state.duration);
        }
    }
}

/// Hands the finished sound to the device. It never waits: when there is nothing yet, it plays
/// silence and the position stands still.
struct Outlet {
    blocks: Receiver<Block>,
    now: std::vec::IntoIter<f32>,
    end: f64,
    trimmed: f64,
    /// What was left out before this stream began.
    trimmed_before: f64,
    volume: f32,
    dials: Arc<Dials>,
    flow: Arc<Flow>,
    channels: ChannelCount,
    rate: SampleRate,
}

impl Iterator for Outlet {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(sample) = self.now.next() {
            return Some(sample * self.volume);
        }
        self.flow.position.store(self.end.to_bits(), Relaxed);
        self.flow.trimmed.store(self.trimmed.to_bits(), Relaxed);
        self.volume = get(&self.dials.volume);
        match self.blocks.try_recv() {
            Ok(block) => {
                self.flow.waiting.store(false, Relaxed);
                self.now = block.samples.into_iter();
                self.end = block.end;
                self.trimmed = self.trimmed_before + block.trimmed;
            }
            Err(TryRecvError::Empty) => {
                self.flow.waiting.store(true, Relaxed);
                self.now = vec![0.0; 256 * usize::from(self.channels.get())].into_iter();
            }
            Err(TryRecvError::Disconnected) => return None,
        }
        self.now.next().map(|sample| sample * self.volume)
    }
}

impl Source for Outlet {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> SampleRate {
        self.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

fn feed_early(
    early: &Early,
    from: f64,
    flow: &Flow,
    dials: &Dials,
    out: &SyncSender<Block>,
) -> Result<(), String> {
    let stopped = |e: std::io::Error| e.to_string();
    let reader = early.reader(from, flow.stop.clone());
    let mut reader = reader.map_err(|e| e.to_string())?;
    let from = reader.begin().map_err(stopped)?;
    let sound = Decoder::builder()
        .with_data(BufReader::new(reader))
        .with_seekable(false)
        .with_hint("mp3")
        .build()
        .map_err(|_| "The server sent something that is not audio.")?;
    pump(sound, from, flow, dials, out)
}

/// Decodes from a place in the episode to its end.
fn feed<R: Read + Seek + Send + Sync + 'static>(
    mut sound: Decoder<R>,
    from: f64,
    flow: &Flow,
    dials: &Dials,
    out: &SyncSender<Block>,
) -> Result<(), String> {
    if let Some(length) = length(&sound) {
        let _ = flow.duration.set(length);
    }
    if from > 0.0 {
        sound
            .try_seek(Duration::from_secs_f64(from))
            .map_err(|e| format!("Could not jump to that place in the episode. {e}"))?;
    }
    pump(sound, from, flow, dials, out)
}

/// Hands on all that is left of `sound`, which begins at `from`, at the speed that is set at each moment.
fn pump<R: Read + Seek + Send + Sync + 'static>(
    mut sound: Decoder<R>,
    from: f64,
    flow: &Flow,
    dials: &Dials,
    out: &SyncSender<Block>,
) -> Result<(), String> {
    let (channels, rate) = (sound.channels(), sound.sample_rate());
    let _ = flow.format.set((channels, rate));
    let mut trim = Trim::new(channels.get().into(), rate.get());
    let mut stretch = Stretch::new(channels.get().into(), rate.get());
    let on = || dials.boost.load(Relaxed);
    let mut boost = Boost::new(channels.get().into(), rate.get(), on());
    let mut ended = false;
    while !flow.stop.load(Relaxed) {
        while let Some((mut samples, frames)) = stretch.pull(get(&dials.speed).into()) {
            // Last, so that noise in a pause does not hide the pause.
            boost.apply(&mut samples, on());
            let (place, gone) = trim.place(frames);
            let end = from + place / f64::from(rate.get());
            let trimmed = gone as f64 / f64::from(rate.get());
            // Fails when playback was stopped.
            let block = Block {
                samples,
                end,
                trimmed,
            };
            if out.send(block).is_err() {
                return Ok(());
            }
        }
        if ended {
            break;
        }
        let more = 1024 * usize::from(channels.get());
        let mut count = 0;
        let samples = sound.by_ref().take(more).inspect(|_| count += 1);
        let heard = trim.push(samples, dials.trim.load(Relaxed));
        stretch.push(heard.into_iter());
        ended = count < more;
        if ended {
            stretch.push(trim.finish().into_iter());
            stretch.finish();
        }
    }
    Ok(())
}

fn length<R: Read + Seek + Send + Sync + 'static>(sound: &Decoder<R>) -> Option<f64> {
    sound.total_duration().map(|d| d.as_secs_f64())
}

fn open_file(path: &PathBuf) -> Result<Decoder<OnlySound<BufReader<File>>>, String> {
    let unopened = |e| format!("The downloaded file could not be opened. {e}");
    let file = File::open(path).map_err(unopened)?;
    let size = file.metadata().map_err(unopened)?.len();
    let file = OnlySound::new(BufReader::new(file)).map_err(unopened)?;
    Decoder::builder()
        .with_data(file)
        .with_byte_len(size)
        .with_seekable(true)
        .build()
        .map_err(|_| "This file is not audio the app can play.".into())
}

fn open_remote(
    remote: &Remote,
    stop: Arc<AtomicBool>,
) -> Result<Decoder<impl Read + Seek + Send + Sync + use<>>, String> {
    let reader = remote.reader(stop);
    let size = reader.len().map_err(|e| e.to_string())?;
    let reader = OnlySound::new(BufReader::new(reader)).map_err(|e| e.to_string())?;
    Decoder::builder()
        .with_data(reader)
        .with_byte_len(size)
        .with_seekable(true)
        .with_hint("mp3")
        // The accurate way reads everything up to the place, which means fetching it.
        .with_coarse_seek(true)
        .build()
        .map_err(|_| "This episode is not audio the app can play.".into())
}

fn open_device(lost: Arc<AtomicBool>) -> Result<MixerDeviceSink, rodio::DeviceSinkError> {
    let on_error = move |e: cpal::Error| {
        use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
        // These leave the stream running.
        if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
            lost.store(true, Relaxed);
        }
    };
    let mut sink = DeviceSinkBuilder::from_default_device()?
        .with_error_callback(on_error)
        .open_sink_or_fallback()?;
    sink.log_on_drop(false);
    Ok(sink)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8 seconds: a 440 Hz tone, then silence from the 4th second on.
    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tone-then-silence.mp3");

    /// The same sound as `FIXTURE` in the other kinds that podcasts come in.
    const OTHERS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sounds");

    fn deck() -> Deck {
        let one = || AtomicU32::new(1_f32.to_bits());
        Deck::new(Arc::new(Dials {
            speed: one(),
            volume: one(),
            trim: AtomicBool::new(false),
            boost: AtomicBool::new(false),
        }))
    }

    /// Everything that is heard from a place on, without a sound device.
    fn heard<R: Read + Seek + Send + Sync + 'static>(
        sound: Decoder<R>,
        from: f64,
        speed: f32,
    ) -> (Vec<f32>, f64) {
        let deck = deck();
        deck.dials.speed.store(speed.to_bits(), Relaxed);
        let (tx, rx) = mpsc::sync_channel(10_000);
        if let Err(e) = feed(sound, from, &Flow::default(), &deck.dials, &tx) {
            println!("{e}");
        }
        drop(tx);
        let blocks: Vec<Block> = rx.iter().collect();
        let end = blocks.last().map_or(from, |b| b.end);
        (blocks.into_iter().flat_map(|b| b.samples).collect(), end)
    }

    #[test]
    fn a_higher_speed_shortens_the_sound_and_still_ends_at_the_same_place() {
        let play = |from, speed| heard(open_file(&FIXTURE.into()).unwrap(), from, speed);
        let (normal, end) = play(2.0, 1.0);
        let (fast, fast_end) = play(2.0, 1.5);
        let ratio = normal.len() as f64 / fast.len() as f64;
        assert!((ratio - 1.5).abs() < 0.03, "{ratio}");
        assert!(
            (end - 8.0).abs() < 0.2 && (fast_end - end).abs() < 0.05,
            "{end} {fast_end}"
        );
    }

    #[test]
    fn trimming_leaves_out_the_silence_and_still_ends_at_the_same_place() {
        let deck = deck();
        deck.dials.trim.store(true, Relaxed);
        let (tx, rx) = mpsc::sync_channel(10_000);
        let sound = open_file(&FIXTURE.into()).unwrap();
        let rate = f64::from(sound.sample_rate().get()) * f64::from(sound.channels().get());
        feed(sound, 0.0, &Flow::default(), &deck.dials, &tx).unwrap();
        drop(tx);
        let blocks: Vec<Block> = rx.iter().collect();
        let last = blocks.last().unwrap();
        let length = blocks.iter().map(|b| b.samples.len()).sum::<usize>() as f64 / rate;
        // Four seconds of tone, and a short rest of the four of silence.
        assert!((length - 4.3).abs() < 0.2, "{length}");
        assert!((last.end - 8.0).abs() < 0.2, "{}", last.end);
        assert!((last.trimmed - 3.7).abs() < 0.2, "{}", last.trimmed);
    }

    /// Needs a MinusPod with previews on, and one of its episodes that is not processed:
    /// SUBCAST_LIVE (address), SUBCAST_TOKEN, SUBCAST_EPISODE (podcast/id).
    #[test]
    #[ignore = "needs a server"]
    fn a_preview_plays_from_the_middle_to_its_end() {
        let var = |name: &str| std::env::var(name).unwrap();
        let token = minuspod_core::Token::new(&var("SUBCAST_TOKEN"));
        let client = Client::new(&var("SUBCAST_LIVE"), token).unwrap();
        let episode = var("SUBCAST_EPISODE");
        let (slug, id) = episode.split_once('/').unwrap();
        let key = EpisodeKey {
            slug: slug.into(),
            episode_id: id.into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let early = Early::open(&client, &key, dir.path()).unwrap();
        let (tx, rx) = mpsc::sync_channel(100);
        let (mut samples, mut first, mut last) = (0, None, 0.0);
        std::thread::scope(|scope| {
            let early = &early;
            scope.spawn(move || {
                feed_early(early, 100.0, &Flow::default(), &deck().dials, &tx).unwrap();
            });
            for block in rx {
                samples += block.samples.len();
                first.get_or_insert(block.end);
                last = block.end;
            }
        });
        let state = early.state();
        println!("{state:?}: {samples} samples, {first:?} to {last}");
        assert!(state.complete && (last - state.ready).abs() < 0.5);
        assert!((99.0..101.0).contains(&first.unwrap()));
    }

    #[test]
    fn a_boost_makes_the_tone_louder() {
        let loudest = |on: bool| {
            let deck = deck();
            deck.dials.boost.store(on, Relaxed);
            let (tx, rx) = mpsc::sync_channel(10_000);
            let sound = open_file(&FIXTURE.into()).unwrap();
            feed(sound, 0.0, &Flow::default(), &deck.dials, &tx).unwrap();
            drop(tx);
            let all = rx.iter().flat_map(|b| b.samples);
            all.fold(0.0_f32, |top, s| top.max(s.abs()))
        };
        let (plain, boosted) = (loudest(false), loudest(true));
        assert!(boosted > plain * 1.3 && boosted < 1.0, "{plain} {boosted}");
    }

    /// Sends `audio` whole, whatever is asked for.
    fn serve(audio: Vec<u8>) -> Remote {
        use std::io::{BufRead, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                for _ in lines.map_while(Result::ok).take_while(|l| !l.is_empty()) {}
                let size = audio.len();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&audio).unwrap();
            }
        });
        let client = Client::new(&address, None).unwrap();
        let key = EpisodeKey {
            slug: "a".into(),
            episode_id: "1".into(),
        };
        Remote::open(&client, &key).unwrap()
    }

    fn loud(samples: &[f32]) -> f32 {
        samples.iter().map(|s| s.abs()).sum::<f32>() / samples.len() as f32
    }

    #[test]
    fn the_server_and_the_file_sound_the_same_from_any_place() {
        let remote = serve(std::fs::read(FIXTURE).unwrap());
        // The tone stops at the 4th second.
        for (from, sounds) in [(3.5, true), (4.5, false)] {
            let sound = open_remote(&remote, Default::default()).unwrap();
            assert!((length(&sound).unwrap() - 8.0).abs() < 0.2);
            let (samples, _) = heard(sound, from, 1.0);
            assert_eq!(loud(&samples[..4000]) > 0.01, sounds, "from {from}");
        }
    }

    #[test]
    fn aac_plays_like_mp3_from_a_file_and_from_a_publisher() {
        let mut wrong = Vec::new();
        for entry in std::fs::read_dir(OTHERS).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let remote = serve(std::fs::read(&path).unwrap());
            // Where it starts, and how many seconds of tone are left from there.
            for (from, tone) in [(0.0, 4.0), (1.0, 3.0), (3.5, 0.5), (4.5, 0.0), (7.5, 0.0)] {
                let check = |how: &str, told: Option<f64>, rate: f64, played: (Vec<f32>, f64)| {
                    let (samples, end) = played;
                    let pieces = samples.chunks((rate / 100.0) as usize);
                    let sounds = pieces.filter(|p| loud(p) > 0.01).count() as f64 / 100.0;
                    let length_fits = match told {
                        // Raw AAC does not say, so this is worked out from its size.
                        Some(l) if name == "raw.aac" => (l - 8.0).abs() < 2.0,
                        Some(l) => (l - 8.0).abs() < 0.2,
                        // A file that was written in pieces has no length for the whole.
                        None => name == "pieces.m4a",
                    };
                    let fits = (sounds - tone).abs() < 0.15 && (end - 8.0).abs() < 0.2;
                    (!fits || !length_fits).then(|| {
                        format!("{name} {how} from {from}: tone {sounds}, end {end}, told {told:?}")
                    })
                };
                let Ok(sound) = open_file(&path) else {
                    wrong.push(format!("{name} does not open"));
                    break;
                };
                let (told, rate) = (length(&sound), f64::from(sound.sample_rate().get()));
                wrong.extend(check("file", told, rate, heard(sound, from, 1.0)));
                let sound = open_remote(&remote, Default::default()).unwrap();
                let (told, rate) = (length(&sound), f64::from(sound.sample_rate().get()));
                wrong.extend(check("remote", told, rate, heard(sound, from, 1.0)));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn seeking_lands_in_the_right_place() {
        let loudness = |from: f64| {
            let mut audio = open_file(&FIXTURE.into()).unwrap();
            audio.try_seek(Duration::from_secs_f64(from)).unwrap();
            audio.take(2000).map(f32::abs).sum::<f32>() / 2000.0
        };
        assert!(loudness(3.5) > 0.01, "{}", loudness(3.5));
        assert!(loudness(4.5) < 0.001, "{}", loudness(4.5));
    }

    #[test]
    fn a_paused_file_reports_its_length_and_keeps_the_position() {
        let mut deck = deck();
        deck.obey(
            1,
            Order::Load {
                media: Media::File(FIXTURE.into()),
                position: 3.0,
                play: false,
            },
        );
        deck.obey(2, Order::Seek(5.0));
        let s = &deck.state;
        assert!((s.duration.unwrap() - 8.0).abs() < 0.2, "{s:?}");
        assert_eq!(
            (s.order, s.position, s.playing, s.error.as_deref()),
            (2, 5.0, false, None)
        );
    }

    #[test]
    fn a_broken_or_missing_file_is_an_error_and_not_a_crash() {
        let mut deck = deck();
        for path in [
            "no-such-file.mp3",
            concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
        ] {
            deck.obey(
                1,
                Order::Load {
                    media: Media::File(path.into()),
                    position: 0.0,
                    play: true,
                },
            );
            assert!(deck.state.error.is_some() && !deck.state.playing, "{path}");
        }
    }
}
