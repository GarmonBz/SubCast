//! Which tones an episode is made of from moment to moment, for drawing it as audio editors do.
//!
//! The server only tells how loud an episode is, so this listens to the audio itself. The whole
//! episode has to be downloaded for that. Of one that is streamed only a short part is fetched.

use std::{
    f32::consts::PI,
    fs::File,
    io::Cursor,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use rusqlite::{OptionalExtension, params};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error as SoundError,
    formats::{SeekMode, SeekTo},
    io::{MediaSource, MediaSourceStream},
    probe::Hint,
    units::Time,
};
use tokio::sync::Semaphore;

use crate::{Client, EpisodeKey, FILES, Result, Store, only_sound::only_sound};

/// As wide as fits into one piece of the graphics memory of the Windows app.
const COLUMNS: usize = 2000;
const ROWS: usize = 128;
/// The lowest and the highest tone that is shown, in Hertz.
const LOW: f32 = 100.0;
const HIGH: f32 = 8000.0;
/// How many samples are looked at together.
const WINDOW: usize = 2048;
/// What is black and what is brightest, in decibels below the loudest tone there can be. This is the
/// same for every episode, so that a colour always means the same.
const FAINT: f32 = -80.0;
const LOUD: f32 = -20.0;
/// Whole episodes that are kept.
const KEPT: u32 = 20;
/// The most that is fetched for a part of an episode, in bytes.
const MOST: f64 = 24_000_000.0;

/// From silence to loud, as in audio editors.
const COLORS: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [13.0, 10.0, 51.0],
    [63.0, 12.0, 92.0],
    [143.0, 16.0, 70.0],
    [212.0, 42.0, 28.0],
    [244.0, 122.0, 18.0],
    [253.0, 194.0, 44.0],
    [255.0, 246.0, 176.0],
];

static TURNS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(1));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spectrum {
    /// How loud each tone is, from 0 to 255: row by row, with the highest tones first.
    levels: Vec<u8>,
}

impl Spectrum {
    pub const WIDTH: u32 = COLUMNS as u32;
    pub const HEIGHT: u32 = ROWS as u32;
    /// How high the tones at the top and at the bottom are.
    pub const ENDS: [&str; 2] = ["8 kHz", "100 Hz"];

    /// A picture of it: red, green, blue and opacity of each pixel, row by row.
    pub fn pixels(&self) -> Vec<u8> {
        let last = COLORS.len() - 1;
        let table: Vec<[u8; 4]> = (0..=255_u8)
            .map(|v| {
                let at = f32::from(v) / 255.0 * last as f32;
                let i = (at as usize).min(last - 1);
                let part = at - i as f32;
                let [r, g, b] = [0, 1, 2].map(|c| {
                    (COLORS[i][c] + (COLORS[i + 1][c] - COLORS[i][c]) * part).round() as u8
                });
                [r, g, b, 255]
            })
            .collect();
        let levels = self.levels.iter();
        levels.flat_map(|v| table[usize::from(*v)]).collect()
    }

    /// The same picture without its colours, for what was heard.
    pub fn grey_pixels(&self) -> Vec<u8> {
        let mut pixels = self.pixels();
        for p in pixels.as_chunks_mut::<4>().0 {
            let [r, g, b] = [p[0], p[1], p[2]].map(f32::from);
            let grey = (0.213 * r + 0.715 * g + 0.072 * b).round() as u8;
            *p = [grey, grey, grey, p[3]];
        }
        pixels
    }
}

/// The fast Fourier transform. `re` and `im` are as long as `turns` was made for.
fn transform(re: &mut [f32], im: &mut [f32], turns: &[(f32, f32)]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let (half, step) = (size / 2, n / size);
        for start in (0..n).step_by(size) {
            for k in 0..half {
                let (cos, sin) = turns[k * step];
                let (a, b) = (start + k, start + k + half);
                let (x, y) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        size *= 2;
    }
}

/// Listens to samples one after the other.
struct Ear {
    /// The seconds of a column, and when the first one starts.
    wide: f64,
    from: f64,
    /// If columns are joined once there are too many, as the length is not known.
    grows: bool,
    /// How loud each tone was in each column, and how often that was measured.
    columns: Vec<([f32; ROWS], u32)>,
    recent: Vec<f32>,
    /// When the first of the recent samples is heard.
    since: f64,
    rate: u32,
    /// The part of the transform that belongs to each row.
    bins: Vec<(f32, f32)>,
    turns: Vec<(f32, f32)>,
    shape: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Ear {
    fn new(from: f64, wide: f64, grows: bool) -> Self {
        let turn = |i: usize| 2.0 * PI * i as f32 / WINDOW as f32;
        Self {
            wide,
            from,
            grows,
            columns: Vec::new(),
            recent: Vec::with_capacity(WINDOW * 4),
            since: 0.0,
            rate: 0,
            bins: Vec::new(),
            turns: (0..WINDOW / 2)
                .map(|i| (turn(i).cos(), -turn(i).sin()))
                .collect(),
            shape: (0..WINDOW).map(|i| 0.5 - 0.5 * turn(i).cos()).collect(),
            re: vec![0.0; WINDOW],
            im: vec![0.0; WINDOW],
        }
    }

    /// `at` is when the first of these samples is heard.
    fn hear(&mut self, at: f64, rate: u32, samples: impl Iterator<Item = f32>) {
        let here = self.since + self.recent.len() as f64 / f64::from(self.rate.max(1));
        // Something is missing in between, or the file goes on in another way.
        if self.rate != rate || (here - at).abs() > 0.02 {
            self.recent.clear();
            self.since = at;
        }
        if self.rate != rate {
            self.rate = rate;
            let per_bin = rate as f32 / WINDOW as f32;
            let tone = |row: f32| LOW * (HIGH / LOW).powf(row / ROWS as f32) / per_bin;
            self.bins = (0..ROWS)
                .map(|r| (tone(r as f32), tone(r as f32 + 1.0)))
                .collect();
        }
        self.recent.extend(samples);
        // A long episode has many moments in each column. A close look needs one for each.
        let hop = (self.wide * f64::from(rate)).clamp(64.0, WINDOW as f64) as usize;
        let mut done = 0;
        while done + WINDOW <= self.recent.len() {
            let middle = self.since + (done + WINDOW / 2) as f64 / f64::from(rate);
            self.look(done, middle);
            done += hop;
        }
        let done = done.min(self.recent.len());
        self.recent.drain(..done);
        self.since += done as f64 / f64::from(rate);
    }

    fn look(&mut self, start: usize, at: f64) {
        if at < self.from {
            return;
        }
        let mut column = ((at - self.from) / self.wide) as usize;
        if !self.grows && column >= COLUMNS {
            return;
        }
        if self.grows && column >= COLUMNS * 4 {
            let pairs = self.columns.chunks(2).map(|two| {
                let mut both = two[0];
                if let Some((more, times)) = two.get(1) {
                    both.0.iter_mut().zip(more).for_each(|(a, b)| *a += b);
                    both.1 += times;
                }
                both
            });
            self.columns = pairs.collect();
            self.wide *= 2.0;
            column = ((at - self.from) / self.wide) as usize;
        }
        for (i, sample) in self.recent[start..start + WINDOW].iter().enumerate() {
            self.re[i] = sample * self.shape[i];
        }
        self.im.fill(0.0);
        transform(&mut self.re, &mut self.im, &self.turns);
        if self.columns.len() <= column {
            self.columns.resize(column + 1, ([0.0; ROWS], 0));
        }
        // A tone as loud as can be has a power of 1.
        let whole = (WINDOW as f32 / 4.0).powi(2);
        let power = |i: usize| {
            let i = i.min(WINDOW / 2);
            (self.re[i.min(WINDOW - 1)].powi(2) + self.im[i.min(WINDOW - 1)].powi(2)) / whole
        };
        let (rows, times) = &mut self.columns[column];
        *times += 1;
        for (row, (from, to)) in rows.iter_mut().zip(&self.bins) {
            // Nothing can be there.
            if *to >= (WINDOW / 2) as f32 {
                break;
            }
            let power = if to - from < 1.0 {
                // Deep tones have several rows for the same place.
                let (at, part) = (from.floor(), from.fract());
                power(at as usize) * (1.0 - part) + power(at as usize + 1) * part
            } else {
                let all = from.round() as usize..=to.round() as usize;
                all.map(power).fold(0.0, f32::max)
            };
            // Averaged the way it is heard. Music, which has no pauses, is brighter than speech then.
            let level = (10.0 * power.max(1e-12).log10() - FAINT) / (LOUD - FAINT);
            *row += level.clamp(0.0, 1.0);
        }
    }

    /// None if it is far too short to tell.
    fn told(self) -> Option<Spectrum> {
        let n = if self.grows {
            self.columns.len()
        } else {
            COLUMNS
        };
        if self.columns.iter().filter(|c| c.1 > 0).count() < 2 {
            return None;
        }
        let mut levels = vec![0; COLUMNS * ROWS];
        for x in 0..COLUMNS {
            let from = x * n / COLUMNS;
            let to = ((x + 1) * n / COLUMNS).max(from + 1);
            let parts = self.columns.get(from..to.min(self.columns.len()));
            let parts = parts.unwrap_or_default();
            let times: u32 = parts.iter().map(|p| p.1).sum();
            for row in 0..ROWS {
                let at = (ROWS - 1 - row) * COLUMNS + x;
                if times == 0 {
                    // Between two looks it goes on as before.
                    levels[at] = if x > 0 && from < self.columns.len() {
                        levels[at - 1]
                    } else {
                        0
                    };
                    continue;
                }
                let level = parts.iter().map(|p| p.0[row]).sum::<f32>() / times as f32;
                levels[at] = (level * 255.0).round() as u8;
            }
        }
        Some(Spectrum { levels })
    }
}

/// Plays some audio from a moment on. `on` gets when each piece starts, how many samples there are
/// in a second and beside each other, and the samples. It says if it wants more. None if the audio
/// cannot be read.
pub(crate) fn play(
    source: Box<dyn MediaSource>,
    kind: &str,
    from: f64,
    mut on: impl FnMut(f64, u32, usize, &[f32]) -> bool,
) -> Option<()> {
    let mut hint = Hint::new();
    hint.with_extension(kind);
    let source = MediaSourceStream::new(only_sound(source)?, Default::default());
    let found = symphonia::default::get_probe()
        .format(&hint, source, &Default::default(), &Default::default())
        .ok()?;
    let mut file = found.format;
    let track = file.default_track()?;
    let (id, base) = (track.id, track.codec_params.time_base?);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .ok()?;
    if from > 0.0 {
        // The decoder needs a moment to find its feet.
        let to = SeekTo::Time {
            time: Time::from((from - 0.5).max(0.0)),
            track_id: Some(id),
        };
        file.seek(SeekMode::Accurate, to).ok()?;
    }
    let mut buffer: Option<SampleBuffer<f32>> = None;
    while let Ok(packet) = file.next_packet() {
        if packet.track_id() != id {
            continue;
        }
        let time = base.calc_time(packet.ts());
        let sound = match decoder.decode(&packet) {
            Ok(sound) => sound,
            // A damaged spot. The rest may be fine.
            Err(SoundError::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *sound.spec();
        let wide = spec.channels.count().max(1);
        let buffer = match &mut buffer {
            Some(b) if b.capacity() >= sound.capacity() * wide => b,
            other => other.insert(SampleBuffer::new(sound.capacity() as u64, spec)),
        };
        buffer.copy_interleaved_ref(sound);
        let start = time.seconds as f64 + time.frac;
        if !on(start, spec.rate.max(1), wide, buffer.samples()) {
            break;
        }
    }
    Some(())
}

fn kind_of(path: &Path) -> Option<&str> {
    path.extension()?.to_str()
}

/// Both ears together.
fn mono(samples: &[f32], wide: usize) -> impl Iterator<Item = f32> + '_ {
    let frames = samples.chunks(wide);
    frames.map(move |f| f.iter().sum::<f32>() / wide as f32)
}

fn whole(path: &Path) -> Option<Spectrum> {
    let mut ear = Ear::new(0.0, 0.01, true);
    let source = Box::new(File::open(path).ok()?);
    play(source, kind_of(path)?, 0.0, |at, rate, wide, samples| {
        ear.hear(at, rate, mono(samples, wide));
        true
    })?;
    ear.told()
}

/// `begin` is when the source starts within the episode.
fn part(
    source: Box<dyn MediaSource>,
    kind: &str,
    begin: f64,
    view: (f64, f64),
) -> Option<(Spectrum, f64)> {
    let mut ear = Ear::new(view.0, (view.1 - view.0) / COLUMNS as f64, false);
    let mut end = 0.0_f64;
    // Only a file has its beginning. Then the player looks for the place.
    let from = if begin > 0.0 { 0.0 } else { view.0 };
    play(source, kind, from, |at, rate, wide, samples| {
        end = at + samples.len() as f64 / wide as f64 / f64::from(rate);
        ear.hear(begin + at, rate, mono(samples, wide));
        begin + at < view.1 + 0.2
    })?;
    Some((ear.told()?, end))
}

/// The tones of a whole episode that was downloaded to `file`. They are kept for the next time.
/// None if the file cannot be read.
pub async fn spectrum(
    store: &Store,
    server: &str,
    key: &EpisodeKey,
    file: PathBuf,
) -> Result<Option<Spectrum>> {
    // The same file has the same size. One that was cut again has another.
    let Ok(about) = std::fs::metadata(&file) else {
        return Ok(None);
    };
    let size = about.len() as i64;
    let server = if key.slug == FILES { "" } else { server };
    if let Some(known) = store.spectrum(server, key, size)? {
        return Ok(Some(known));
    }
    // The semaphore is never closed, so this only waits.
    let _turn = TURNS.acquire().await.ok();
    // Someone else may have asked for the same meanwhile.
    if let Some(known) = store.spectrum(server, key, size)? {
        return Ok(Some(known));
    }
    let work = tokio::task::spawn_blocking(move || whole(&file));
    let found = work.await.ok().flatten();
    if let Some(new) = &found {
        store.save_spectrum(server, key, size, new)?;
    }
    Ok(found)
}

/// The tones of an episode from `view.0` to `view.1`. `file` is what plays, or None if it comes from
/// the server and is `length` seconds long. None if nobody can tell.
pub async fn spectrum_near(
    client: &Client,
    key: &EpisodeKey,
    file: Option<PathBuf>,
    length: f64,
    view: (f64, f64),
) -> Result<Option<Spectrum>> {
    if view.1 - view.0 < 0.1 || length <= 0.0 {
        return Ok(None);
    }
    if let Some(file) = file {
        let work = tokio::task::spawn_blocking(move || {
            let kind = kind_of(&file)?.to_owned();
            part(Box::new(File::open(&file).ok()?), &kind, 0.0, view)
        });
        return Ok(work.await.ok().flatten().map(|f| f.0));
    }
    const NAME: &str = "processed.mp3";
    let head = client.piece(key, NAME, 0, 10).await?;
    // This server does not send parts.
    if head.whole {
        return Ok(None);
    }
    let total = head.total;
    // Pictures and names come before the sound.
    let front = tag(&head.bytes).min(total);
    let per_second = (total - front) as f64 / length;
    // The decoder needs a moment to find its feet.
    let begin = (view.0 - 0.5).max(0.0);
    let from = front + (begin * per_second) as u64;
    let size = (view.1 + 0.5 - begin) * per_second;
    if from >= total || !(1.0..=MOST).contains(&size) {
        return Ok(None);
    }
    let piece = client.piece(key, NAME, from, size as u64).await?;
    // It was cut again meanwhile.
    if piece.total != total {
        return Ok(None);
    }
    let got = piece.bytes.len() as f64 / per_second;
    let work = tokio::task::spawn_blocking(move || {
        // The start of the episode counts as a place in it too.
        let begin = begin.max(f64::MIN_POSITIVE);
        part(Box::new(Cursor::new(piece.bytes)), "mp3", begin, view)
    });
    let found = work.await.ok().flatten();
    // Otherwise a second is not always as many bytes, and it would show another place.
    let even = |end: &f64| *end >= got * 0.97 - 0.3 && *end <= got * 1.03 + 0.3;
    Ok(found
        .filter(|f| f.1 >= view.1 - begin || even(&f.1))
        .map(|f| f.0))
}

/// How long the names and pictures at the beginning of a file are.
fn tag(head: &[u8]) -> u64 {
    match head {
        [b'I', b'D', b'3', _, _, flags, a, b, c, d, ..] => {
            let size = [a, b, c, d]
                .iter()
                .fold(0, |n, v| n << 7 | u64::from(**v & 0x7f));
            size + if flags & 0x10 != 0 { 20 } else { 10 }
        }
        _ => 0,
    }
}

impl Store {
    fn spectrum(&self, server: &str, key: &EpisodeKey, size: i64) -> Result<Option<Spectrum>> {
        let found = self.conn().query_row(
            "SELECT levels FROM spectra
             WHERE server = ?1 AND slug = ?2 AND episode_id = ?3 AND size = ?4",
            params![server, key.slug, key.episode_id, size],
            |r| r.get::<_, Vec<u8>>(0),
        );
        let levels = found.optional()?.filter(|l| l.len() == COLUMNS * ROWS);
        Ok(levels.map(|levels| Spectrum { levels }))
    }

    fn save_spectrum(&self, server: &str, key: &EpisodeKey, size: i64, s: &Spectrum) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT OR REPLACE INTO spectra (server, slug, episode_id, size, levels)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![server, key.slug, key.episode_id, size, s.levels],
        )?;
        conn.execute(
            "DELETE FROM spectra WHERE rowid NOT IN
             (SELECT rowid FROM spectra ORDER BY rowid DESC LIMIT ?1)",
            params![KEPT],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// The row that is brightest in a column.
    fn brightest(s: &Spectrum, x: usize) -> usize {
        let row = |r: &usize| s.levels[r * COLUMNS + x];
        (0..ROWS).max_by_key(row).unwrap()
    }

    fn row_of(tone: f32) -> usize {
        let up = (tone / LOW).ln() / (HIGH / LOW).ln() * ROWS as f32;
        ROWS - 1 - up as usize
    }

    fn sine(tone: f32, loud: f32, from: usize, count: usize) -> Vec<f32> {
        let at = |i: usize| (i as f64 * f64::from(tone) / f64::from(RATE)).fract() as f32;
        (from..from + count)
            .map(|i| loud * (2.0 * PI * at(i)).sin())
            .collect()
    }

    #[test]
    fn a_tone_lies_where_it_belongs_and_a_higher_one_above_it() {
        let mut ear = Ear::new(0.0, 0.01, true);
        let half = RATE as usize * 12;
        for (n, tone) in [440.0, 4000.0].into_iter().enumerate() {
            for i in 0..12 {
                let count = RATE as usize;
                let samples = sine(tone, 0.1, n * half + i * count, count);
                let at = (n * 12 + i) as f64;
                ear.hear(at, RATE, samples.into_iter());
            }
        }
        let s = ear.told().unwrap();
        assert!(brightest(&s, 400).abs_diff(row_of(440.0)) <= 1);
        assert!(brightest(&s, 1600).abs_diff(row_of(4000.0)) <= 1);
        // The change is in the middle, although nobody said how long it is.
        assert!(brightest(&s, 980).abs_diff(row_of(440.0)) <= 1);
        assert!(brightest(&s, 1020).abs_diff(row_of(4000.0)) <= 1);
        // Where there is no tone it stays dark.
        assert_eq!(s.levels[row_of(1500.0) * COLUMNS + 400], 0);
    }

    #[test]
    fn the_same_loudness_has_the_same_colour_everywhere() {
        let level = |loud: f32, other: f32| {
            let mut ear = Ear::new(0.0, 0.01, true);
            let count = RATE as usize * 10;
            ear.hear(0.0, RATE, sine(1000.0, loud, 0, count).into_iter());
            ear.hear(10.0, RATE, sine(1000.0, other, count, count).into_iter());
            let s = ear.told().unwrap();
            s.levels[row_of(1000.0) * COLUMNS + 500]
        };
        // How loud the rest of an episode is does not matter.
        assert_eq!(level(0.01, 0.01), level(0.01, 0.9));
        assert!(level(0.04, 0.0) > level(0.01, 0.0));
    }

    #[test]
    fn the_colours_go_from_black_to_bright() {
        let mut levels = vec![0; COLUMNS * ROWS];
        levels[1] = 255;
        let made = Spectrum { levels };
        let pixels = made.pixels();
        assert_eq!(pixels.len(), COLUMNS * ROWS * 4);
        assert_eq!(pixels[..8], [0, 0, 0, 255, 255, 246, 176, 255]);
        let grey = made.grey_pixels();
        assert_eq!(grey.len(), pixels.len());
        assert_eq!(grey[..8], [0, 0, 0, 255, 243, 243, 243, 255]);
    }

    #[test]
    fn a_part_of_a_file_has_its_tone_at_the_right_time() {
        // Four seconds of silence, but for a tone from 2 to 2.5.
        let tone = include_bytes!("../testdata/tone.mp3");
        let source = Box::new(Cursor::new(tone.to_vec()));
        let (s, _) = part(source, "mp3", 0.0, (1.0, 3.0)).unwrap();
        let loud = |x: usize| (0..ROWS).any(|r| s.levels[r * COLUMNS + x] > 180);
        assert!(!loud(800) && loud(1250) && !loud(1750));
    }

    #[test]
    fn a_piece_out_of_the_middle_is_enough() {
        let tone = include_bytes!("../testdata/tone.mp3");
        // From about one second on. It hardly ever starts where a frame does.
        let begin = 1.0;
        let from = tone.len() / 4 + 7;
        let piece = Box::new(Cursor::new(tone[from..].to_vec()));
        let (s, _) = part(piece, "mp3", begin, (1.5, 3.5)).unwrap();
        let loud = |x: usize| (0..ROWS).any(|r| s.levels[r * COLUMNS + x] > 180);
        assert!(!loud(300) && loud(750) && !loud(1300));
    }

    #[test]
    fn what_comes_before_the_sound_is_measured() {
        assert_eq!(tag(b"ID3\x04\x00\x00\x00\x00\x02\x01"), 257 + 10);
        assert_eq!(tag(b"\xff\xfb\x90\x00"), 0);
    }

    #[tokio::test]
    async fn a_whole_episode_is_kept_until_its_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("library.db")).unwrap();
        let key = |n: u32| EpisodeKey {
            slug: "a".into(),
            episode_id: n.to_string(),
        };
        let file = dir.path().join("a.mp3");
        std::fs::write(&file, include_bytes!("../testdata/tone.mp3")).unwrap();
        let first = spectrum(&store, "s", &key(1), file.clone()).await.unwrap();
        assert!(first.is_some());
        let size = std::fs::metadata(&file).unwrap().len() as i64;
        assert_eq!(store.spectrum("s", &key(1), size).unwrap(), first);
        assert_eq!(store.spectrum("s", &key(1), size + 1).unwrap(), None);
        for n in 2..=KEPT + 1 {
            let new = first.as_ref().unwrap();
            store.save_spectrum("s", &key(n), size, new).unwrap();
        }
        assert_eq!(store.spectrum("s", &key(1), size).unwrap(), None);
        assert!(store.spectrum("s", &key(2), size).unwrap().is_some());
        let missing = dir.path().join("b.mp3");
        assert_eq!(spectrum(&store, "s", &key(1), missing).await.unwrap(), None);
    }
}
