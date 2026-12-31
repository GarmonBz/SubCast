//! The shape of an episode's sound, for drawing it as a progress bar.
//!
//! The server measures the audio it got from the publisher. What it cut out since is left out here
//! too, so that the shape fits what is heard. If the server no longer has that audio, a downloaded
//! file is measured instead.

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error as SoundError,
    io::{MediaSource, MediaSourceStream},
    probe::Hint,
};
use tokio::sync::Semaphore;

use crate::{Client, EpisodeKey, Error, FILES, Result, Store, only_sound::only_sound, work_done};

/// As many columns as a wide window has room for.
const COLUMNS: usize = 2400;
/// How many pieces the server is asked for, so that each column has several.
const PIECES: f64 = 24_000.0;
/// A file is measured in pieces of a twentieth of a second.
pub(crate) const PIECES_PER_SECOND: u32 = 20;
/// How loud a sound is drawn that the server put somewhere.
pub(crate) const QUIET: f32 = 0.1;
/// The longest sound that a server puts where an ad was, in seconds.
pub(crate) const LONGEST_GAP: f64 = 15.0;

/// Measuring is a lot of work, for the server too.
static TURNS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(1));

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Wave {
    /// The length of the episode it was made from, in seconds.
    pub length: f64,
    /// The loudest moment of each of many equally long parts, from 0 to 255.
    pub peaks: Vec<u8>,
    /// How loud each part is on the whole. Never more than its peak.
    pub bodies: Vec<u8>,
}

impl Wave {
    /// `loud` has the loudest moments of many short pieces in a row.
    pub(crate) fn new(loud: &[f32], length: f64) -> Option<Self> {
        Self::with(loud, loud.len(), length)
    }

    /// Of an episode that is this long, but of which only the beginning is there yet. `loud` has the
    /// pieces of a file.
    pub(crate) fn begun(loud: &[f32], length: f64) -> Option<Self> {
        let all = (length * f64::from(PIECES_PER_SECOND)).round() as usize;
        let mut whole = loud.to_vec();
        whole.resize(all.max(loud.len()), 0.0);
        Self::with(&whole, loud.len(), length)
    }

    /// Only the first `known` of them say how loud it gets.
    fn with(loud: &[f32], known: usize, length: f64) -> Option<Self> {
        if known < 2 || length <= 0.0 {
            return None;
        }
        let n = loud.len().min(COLUMNS);
        let parts = (0..n).map(|i| &loud[i * loud.len() / n..(i + 1) * loud.len() / n]);
        let parts: Vec<(f32, f32)> = parts
            .map(|p| {
                let peak = p.iter().fold(0.0, |a: f32, b| a.max(b.abs()));
                let all: f32 = p.iter().map(|v| v.abs()).sum();
                (peak, all / p.len() as f32)
            })
            .collect();
        // One bang must not make all the rest look flat.
        let heard = (n * known).div_ceil(loud.len());
        let mut sorted: Vec<f32> = parts[..heard].iter().map(|p| p.0).collect();
        sorted.sort_by(f32::total_cmp);
        let top = sorted[(heard - 1) * 98 / 100].max(0.01);
        // Speech is about equally loud all the time. This makes the differences easier to see.
        let shape = |v: f32| ((v / top).min(1.0).powf(1.6) * 255.0).round() as u8;
        Some(Self {
            length,
            peaks: parts.iter().map(|p| shape(p.0)).collect(),
            bodies: parts.iter().map(|p| shape(p.1)).collect(),
        })
    }

    /// Fits this wave onto `columns` columns: the peak and the body of each, from 0 to 1.
    pub fn columns(&self, columns: usize) -> Vec<(f32, f32)> {
        let len = self.peaks.len().min(self.bodies.len());
        if len == 0 {
            return Vec::new();
        }
        let part = |i: usize| {
            let from = i * len / columns;
            let to = ((i + 1) * len / columns).clamp(from + 1, len.max(from + 1));
            let peak = self.peaks[from..to].iter().max().copied().unwrap_or(0);
            let all: u32 = self.bodies[from..to].iter().map(|v| u32::from(*v)).sum();
            let body = all as f32 / (to - from) as f32;
            (f32::from(peak) / 255.0, body / 255.0)
        };
        let all: Vec<_> = (0..columns).map(part).collect();
        if len < columns * 6 {
            return all;
        }
        // So many moments in one column always have a loud one among them. What tells the columns
        // apart then is how loud they are on the whole.
        let bodies = all.iter().map(|c| c.1);
        let (low, high) = bodies.fold((1.0, 0.0), |(l, h): (f32, f32), b| (l.min(b), h.max(b)));
        let span = (high - low).max(0.01);
        let level = |c: (f32, f32)| 0.2 + 0.8 * (c.1 - low) / span;
        all.into_iter()
            .map(|c| (level(c), level(c) * 0.6))
            .collect()
    }

    /// A picture of the wave that only says how opaque each pixel is, row by row. The peaks are
    /// fainter than what lies under them, as in a sound editor.
    pub fn mask(&self, width: usize, height: usize) -> Vec<u8> {
        let half = height as f32 / 2.0;
        let mut pixels = vec![0; width * height];
        for (x, (peak, body)) in self.columns(width).into_iter().enumerate() {
            // Silence is a thin line.
            let (peak, body) = ((peak * half).max(1.0), (body * half).max(1.0));
            for y in 0..height {
                let off = (y as f32 + 0.5 - half).abs();
                let covers = |reach: f32| (reach - off + 0.5).clamp(0.0, 1.0);
                let a = covers(body).max(covers(peak) * 0.55);
                pixels[y * width + x] = (a * 255.0).round() as u8;
            }
        }
        pixels
    }
}

/// What the server cut out of the original, and how long the sound is that it put there instead.
pub(crate) struct Cuts {
    /// In order, and apart from each other.
    merged: Vec<(f64, f64)>,
    gap: f64,
}

impl Cuts {
    /// `before` and `after` are the lengths of the episode without and with the cuts. None if they do
    /// not fit together, as when the episode was cut again since.
    pub(crate) fn fit(before: f64, after: f64, cuts: &[(f64, f64)]) -> Option<Self> {
        let mut merged: Vec<(f64, f64)> = Vec::new();
        let mut sorted = cuts.to_vec();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (from, to) in sorted {
            let (from, to) = (from.max(0.0), to.min(before));
            match merged.last_mut() {
                Some(last) if from <= last.1 + 1.0 => last.1 = last.1.max(to),
                _ if to > from => merged.push((from, to)),
                _ => {}
            }
        }
        let gone: f64 = merged.iter().map(|(from, to)| to - from).sum();
        let extra = after - (before - gone);
        let slack = (after * 0.005).max(3.0);
        // The server may put a short sound where an ad was.
        let gap = extra / merged.len().max(1) as f64;
        let fits = if merged.is_empty() {
            extra.abs() <= slack
        } else {
            extra >= -slack && gap <= LONGEST_GAP
        };
        let gap = if merged.is_empty() { 0.0 } else { gap.max(0.0) };
        (fits && before > 0.0).then_some(Self { merged, gap })
    }

    /// Where something is in the original that is heard at `at`. Right at a cut, a start lies after
    /// it and an end before it.
    pub(crate) fn original(&self, at: f64, start: bool) -> f64 {
        let mut gone = 0.0;
        for (from, to) in &self.merged {
            let here = from - gone;
            if at < here || (!start && at <= here + self.gap) {
                return (at + gone).min(*from);
            }
            gone += to - from - self.gap;
            if at + gone < *to {
                return *to;
            }
        }
        at + gone
    }

    /// Where something of the original is heard.
    pub(crate) fn heard(&self, at: f64) -> f64 {
        let past = self.merged.iter().take_while(|c| c.0 < at);
        at - past
            .map(|(from, to)| to.min(at) - from - self.gap)
            .sum::<f64>()
    }
}

/// What the server took out of the original, or what it put a beep over.
pub(crate) fn spans(episode: &Value, beeped: bool) -> Vec<(f64, f64)> {
    let found = work_done::found(episode);
    let cut = found.iter().filter(|f| f.cut);
    cut.filter(|f| (f.fate == work_done::BEEPED) == beeped)
        .map(|f| (f.start, f.end))
        .collect()
}

/// Leaves out what the server cut. None if that does not fit the lengths.
fn without_cuts(
    loud: &[f32],
    before: f64,
    after: f64,
    cuts: &[(f64, f64)],
    beeps: &[(f64, f64)],
) -> Option<Vec<f32>> {
    let Cuts { merged, gap } = Cuts::fit(before, after, cuts)?;
    if loud.is_empty() {
        return None;
    }
    let per_second = loud.len() as f64 / before;
    let at = |t: f64| ((t * per_second).round() as usize).min(loud.len());
    let mut loud = loud.to_vec();
    for (from, to) in beeps {
        loud[at(from.max(0.0))..at(to.max(*from).max(0.0))].fill(QUIET);
    }
    let gap = (gap * per_second).round() as usize;
    let mut out = Vec::with_capacity(loud.len());
    let mut next = 0;
    for (from, to) in merged {
        out.extend_from_slice(&loud[next..at(from).max(next)]);
        out.extend(std::iter::repeat_n(QUIET, gap));
        next = at(to).max(next);
    }
    out.extend_from_slice(&loud[next..]);
    Some(out)
}

/// Measures an audio file. None if it cannot be read.
fn measure(path: &Path) -> Option<Wave> {
    let kind = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let mut loud = Vec::new();
    let length = listen(Box::new(File::open(path).ok()?), kind, |l| loud.push(l))?;
    Wave::new(&loud, length)
}

/// Goes through some audio and tells the loudest moment of each piece. Returns how long it is.
pub(crate) fn listen(
    source: Box<dyn MediaSource>,
    kind: &str,
    mut on: impl FnMut(f32),
) -> Option<f64> {
    let source = MediaSourceStream::new(only_sound(source)?, Default::default());
    let mut hint = Hint::new();
    hint.with_extension(kind);
    let found = symphonia::default::get_probe()
        .format(&hint, source, &Default::default(), &Default::default())
        .ok()?;
    let mut file = found.format;
    let track = file.default_track()?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .ok()?;
    let (mut peak, mut seen, mut length) = (0.0_f32, 0, 0.0);
    let mut buffer: Option<SampleBuffer<f32>> = None;
    while let Ok(packet) = file.next_packet() {
        if packet.track_id() != id {
            continue;
        }
        let sound = match decoder.decode(&packet) {
            Ok(sound) => sound,
            // A damaged spot. The rest may be fine.
            Err(SoundError::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *sound.spec();
        let samples = (sound.capacity() * spec.channels.count()) as usize;
        let buffer = match &mut buffer {
            Some(b) if b.capacity() >= samples => b,
            other => other.insert(SampleBuffer::new(sound.capacity() as u64, spec)),
        };
        buffer.copy_interleaved_ref(sound);
        let piece = (spec.rate / PIECES_PER_SECOND).max(1);
        for frame in buffer.samples().chunks(spec.channels.count().max(1)) {
            peak = frame.iter().fold(peak, |a, b| a.max(b.abs()));
            seen += 1;
            if seen >= piece {
                on(peak);
                (peak, seen) = (0.0, 0);
            }
        }
        let frames = buffer.len() / spec.channels.count().max(1);
        length += frames as f64 / f64::from(spec.rate.max(1));
    }
    Some(length)
}

impl Client {
    /// The shape of an episode without its ads. None if the server cannot tell any more.
    async fn wave(&self, key: &EpisodeKey) -> Result<Option<Wave>> {
        if !self.has_server() {
            return Ok(None);
        }
        let episode: Value = self.episode_json(key).await?;
        let length = |name: &str| episode[name].as_f64().filter(|d| *d > 0.0);
        let Some(before) = length("originalDuration") else {
            return Ok(None);
        };
        let Some(after) = length("newDuration") else {
            return Ok(None);
        };
        let piece = (before * 1000.0 / PIECES / 10.0).ceil() * 10.0;
        let loud = match self
            .peaks(key, 0.0, before, piece.clamp(10.0, 1000.0))
            .await
        {
            Ok(loud) => loud,
            // The original is gone.
            Err(Error::NotFound(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        let (cuts, beeps) = (spans(&episode, false), spans(&episode, true));
        let loud = without_cuts(&loud, before, after, &cuts, &beeps);
        Ok(loud.and_then(|l| Wave::new(&l, after)))
    }
}

/// The shape of an episode's sound, which is kept for the next time. `file` is the downloaded
/// episode, and `length` how long the episode is, if a player has found out. What is `urgent` does not
/// wait for the others. None means that
/// nobody can tell. An error means that it is worth asking again later.
pub async fn wave(
    client: &Client,
    store: &Store,
    key: &EpisodeKey,
    file: Option<PathBuf>,
    length: Option<f64>,
    urgent: bool,
) -> Result<Option<Wave>> {
    let server = client.address();
    // Another length means that the episode was cut again.
    let fits = |w: &Wave| length.is_none_or(|l| (l - w.length).abs() <= (l * 0.005).max(3.0));
    if let Some(known) = store.wave(server, key)?.filter(fits) {
        return Ok(Some(known));
    }
    // The semaphore is never closed, so this only waits.
    let _turn = if urgent {
        None
    } else {
        TURNS.acquire().await.ok()
    };
    let mut found = if key.slug == FILES {
        Ok(None)
    } else {
        client.wave(key).await
    };
    if !matches!(found, Ok(Some(_)))
        && let Some(file) = file
        && let Ok(Some(own)) = tokio::task::spawn_blocking(move || measure(&file)).await
    {
        found = Ok(Some(own));
    }
    if let Ok(Some(new)) = &found {
        store.save_wave(server, key, new)?;
    }
    found
}

impl Store {
    pub fn wave(&self, server: &str, key: &EpisodeKey) -> Result<Option<Wave>> {
        let found = self.conn().query_row(
            "SELECT length, peaks, bodies FROM waves
             WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
            params![server, key.slug, key.episode_id],
            |r| {
                Ok(Wave {
                    length: r.get(0)?,
                    peaks: r.get(1)?,
                    bodies: r.get(2)?,
                })
            },
        );
        Ok(found.optional()?)
    }

    fn save_wave(&self, server: &str, key: &EpisodeKey, w: &Wave) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO waves (server, slug, episode_id, length, peaks, bodies)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                server,
                key.slug,
                key.episode_id,
                w.length,
                w.peaks,
                w.bodies
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_are_left_out_and_the_sound_in_their_place_is_kept_room_for() {
        // One piece a second. The ads are loud.
        let mut loud = vec![0.5; 100];
        loud[10..30].fill(1.0);
        loud[60..70].fill(1.0);
        let cuts = [(60.0, 70.0), (10.0, 20.0), (19.0, 30.0)];
        let out = without_cuts(&loud, 100.0, 74.0, &cuts, &[]).unwrap();
        assert_eq!(out.len(), 74);
        assert!(out.iter().all(|v| *v < 1.0));
        assert_eq!((out[9], out[10], out[11], out[12]), (0.5, 0.1, 0.1, 0.5));
        // Another cut that is not known of.
        assert!(without_cuts(&loud, 100.0, 40.0, &cuts, &[]).is_none());
        assert!(without_cuts(&loud, 100.0, 80.0, &[], &[]).is_none());
        // A beep is as long as the ad under it.
        let out = without_cuts(&loud, 100.0, 100.0, &[], &[(10.0, 30.0)]).unwrap();
        assert_eq!((out.len(), out[15], out[65]), (100, 0.1, 1.0));
    }

    #[test]
    fn times_are_found_in_the_original_and_back() {
        // Two ads of 20 and 10 seconds, each with 2 seconds of another sound in its place.
        let cuts = Cuts::fit(100.0, 74.0, &[(10.0, 30.0), (60.0, 70.0)]).unwrap();
        for (heard, original) in [(5.0, 5.0), (15.0, 33.0), (41.0, 59.0), (45.0, 71.0)] {
            assert_eq!(cuts.original(heard, true), original);
            assert_eq!(cuts.original(heard, false), original);
            assert_eq!(cuts.heard(original), heard);
        }
        // Inside of the sound, and right beside it.
        assert_eq!(cuts.original(11.0, true), 30.0);
        assert_eq!(cuts.original(11.0, false), 10.0);
        assert_eq!(cuts.original(12.0, true), 30.0);
        assert_eq!(cuts.original(10.0, false), 10.0);
    }

    #[test]
    fn a_wave_keeps_short_details_at_every_width() {
        let mut loud = vec![0.2; 24_000];
        loud[12_000..13_000].fill(0.9);
        loud[3] = 1.0;
        let w = Wave::new(&loud, 3600.0).unwrap();
        assert_eq!((w.peaks.len(), w.bodies.len()), (COLUMNS, COLUMNS));
        assert!(w.peaks.iter().zip(&w.bodies).all(|(p, b)| p >= b));
        assert!(w.bodies[0] < w.peaks[0]);
        for width in [90, 1000, 5000] {
            let all = w.columns(width);
            assert_eq!(all.len(), width);
            assert!(all.iter().any(|c| c.0 > 0.99), "{width}");
        }
        let mask = w.mask(1000, 40);
        assert_eq!((mask.len(), mask[20 * 1000 + 510]), (40_000, 255));
        assert!(mask[510] > mask[700]);
        assert!(Wave::new(&[], 10.0).is_none());
        assert!(Wave::default().columns(10).is_empty());
    }

    #[test]
    fn waves_are_kept() {
        let store = Store::in_memory().unwrap();
        let key = EpisodeKey {
            slug: "a".into(),
            episode_id: "1".into(),
        };
        let w = Wave::new(&[0.1, 0.9, 0.4], 3.0).unwrap();
        assert_eq!(store.wave("s", &key).unwrap(), None);
        store.save_wave("s", &key, &w).unwrap();
        assert_eq!(store.wave("s", &key).unwrap(), Some(w));
        assert_eq!(store.wave("other", &key).unwrap(), None);
    }

    #[test]
    fn junk_is_no_sound() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp3");
        std::fs::write(&path, b"<html>no</html>").unwrap();
        assert_eq!(measure(&path), None);
        assert_eq!(measure(&dir.path().join("missing.mp3")), None);
    }
}
