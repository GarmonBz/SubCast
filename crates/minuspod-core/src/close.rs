//! A close look at the sound around an ad, for putting its ends in the right place.

use std::{fs::File, path::Path, path::PathBuf};

use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error as SoundError,
    formats::{SeekMode, SeekTo},
    io::MediaSourceStream,
    probe::Hint,
    units::Time,
};

use crate::{
    Client, EpisodeKey, Error, Result, Wave,
    wave::{Cuts, QUIET, spans},
};

/// A hundredth of a second each.
const PER_SECOND: f64 = 100.0;
/// The server makes the pieces longer itself if it is asked for many more.
const PIECES: f64 = 24_000.0;
/// What is seen beside an ad at least, in seconds.
const BESIDE: f64 = 10.0;

/// From when to when to look at an ad closely. It stays with `old` for as long as that will do, so
/// that the picture stands still.
pub fn close_view(ad: (f64, f64), length: f64, old: Option<(f64, f64)>) -> (f64, f64) {
    let beside = ((ad.1 - ad.0) * 0.3).max(BESIDE);
    let new = ((ad.0 - beside).max(0.0), (ad.1 + beside).min(length));
    let least = beside * 0.3;
    let fits = |(from, to): &(f64, f64)| {
        (*from <= 0.0 || ad.0 - from >= least)
            && (*to >= length || to - ad.1 >= least)
            && *to <= length
            && to - from <= (new.1 - new.0) * 1.6
    };
    old.filter(fits).unwrap_or(new)
}

/// Round times in between that are at least `apart` seconds from each other.
pub fn close_times((from, to): (f64, f64), apart: f64) -> Vec<f64> {
    const STEPS: [f64; 9] = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0];
    let step = STEPS.into_iter().find(|s| *s >= apart).unwrap_or(600.0);
    let first = (from / step).ceil() as u32;
    let all = (first..).map(|n| f64::from(n) * step);
    all.take_while(|t| *t <= to).collect()
}

/// How an episode sounds from `view.0` to `view.1`. `file` is what plays, or None if it comes from
/// the server and is `length` seconds long. None if nobody can tell.
pub async fn close_up(
    client: &Client,
    key: &EpisodeKey,
    file: Option<PathBuf>,
    length: f64,
    view: (f64, f64),
) -> Result<Option<Wave>> {
    let loud = match file {
        Some(file) => {
            let work = tokio::task::spawn_blocking(move || measure(&file, view));
            work.await.ok().flatten()
        }
        None => client.close_up(key, length, view).await?,
    };
    Ok(loud.and_then(|l| Wave::new(&l, view.1 - view.0)))
}

impl Client {
    async fn close_up(
        &self,
        key: &EpisodeKey,
        length: f64,
        view: (f64, f64),
    ) -> Result<Option<Vec<f32>>> {
        let episode = self.episode_json(key).await?;
        let known = |name: &str| episode[name].as_f64().filter(|d| *d > 0.0);
        let (Some(before), Some(after)) = (known("originalDuration"), known("newDuration")) else {
            return Ok(None);
        };
        // It was cut again since.
        if (after - length).abs() > 3.0 {
            return Ok(None);
        }
        let Some(cuts) = Cuts::fit(before, after, &spans(&episode, false)) else {
            return Ok(None);
        };
        // The server only has the original. It goes by whole hundredths.
        let from = (cuts.original(view.0, true) * PER_SECOND).floor() / PER_SECOND;
        let to = cuts.original(view.1, false).min(before);
        let piece = ((to - from) * 1000.0 / PIECES / 10.0).ceil() * 10.0;
        match self.peaks(key, from, to, piece.max(10.0)).await {
            Ok(loud) => Ok(Some(heard(
                &loud,
                (from, to),
                &cuts,
                &spans(&episode, true),
                view,
            ))),
            // The original is gone.
            Err(Error::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// Puts pieces of the original in the order in which they are heard.
fn heard(
    loud: &[f32],
    (from, to): (f64, f64),
    cuts: &Cuts,
    beeps: &[(f64, f64)],
    view: (f64, f64),
) -> Vec<f32> {
    let per_second = loud.len() as f64 / (to - from).max(0.01);
    let pieces = ((view.1 - view.0) * PER_SECOND).round() as usize;
    let piece = |i: usize| {
        let at = view.0 + (i as f64 + 0.5) / PER_SECOND;
        let (after, before) = (cuts.original(at, true), cuts.original(at, false));
        // Another sound took the place of an ad.
        if after - before > 0.001 || beeps.iter().any(|b| after >= b.0 && after < b.1) {
            return QUIET;
        }
        let at = ((after - from) * per_second).max(0.0) as usize;
        loud.get(at).copied().unwrap_or(0.0)
    };
    (0..pieces).map(piece).collect()
}

/// Measures a part of an audio file. None if it cannot be read.
fn measure(path: &Path, view: (f64, f64)) -> Option<Vec<f32>> {
    let mut hint = Hint::new();
    hint.with_extension(path.extension()?.to_str()?);
    let source = MediaSourceStream::new(Box::new(File::open(path).ok()?), Default::default());
    let found = symphonia::default::get_probe()
        .format(&hint, source, &Default::default(), &Default::default())
        .ok()?;
    let mut file = found.format;
    let track = file.default_track()?;
    let (id, base) = (track.id, track.codec_params.time_base?);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .ok()?;
    // The decoder needs a moment to find its feet.
    let to = SeekTo::Time {
        time: Time::from((view.0 - 0.5).max(0.0)),
        track_id: Some(id),
    };
    file.seek(SeekMode::Accurate, to).ok()?;
    let mut loud = vec![0.0_f32; ((view.1 - view.0) * PER_SECOND).round() as usize];
    while let Ok(packet) = file.next_packet() {
        if packet.track_id() != id {
            continue;
        }
        let time = base.calc_time(packet.ts());
        let start = time.seconds as f64 + time.frac;
        if start >= view.1 {
            break;
        }
        let sound = match decoder.decode(&packet) {
            Ok(sound) => sound,
            // A damaged spot. The rest may be fine.
            Err(SoundError::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *sound.spec();
        let mut buffer = SampleBuffer::<f32>::new(sound.capacity() as u64, spec);
        buffer.copy_interleaved_ref(sound);
        let frames = buffer.samples().chunks(spec.channels.count().max(1));
        for (i, frame) in frames.enumerate() {
            let at = start + i as f64 / f64::from(spec.rate.max(1)) - view.0;
            if at >= 0.0
                && let Some(piece) = loud.get_mut((at * PER_SECOND) as usize)
            {
                *piece = frame.iter().fold(*piece, |a, b| a.max(b.abs()));
            }
        }
    }
    Some(loud)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_stands_still_while_it_will_do() {
        let first = close_view((100.0, 160.0), 1000.0, None);
        assert_eq!(first, (82.0, 178.0));
        assert_eq!(close_view((90.0, 165.0), 1000.0, Some(first)), first);
        // An end came close to the border, or the ad is a lot shorter now.
        assert_eq!(close_view((84.0, 160.0), 1000.0, Some(first)).0, 61.2);
        let short = close_view((100.0, 110.0), 1000.0, Some(first));
        assert_eq!(short, (90.0, 120.0));
        // There is nothing before the beginning and after the end.
        let start = close_view((0.0, 30.0), 1000.0, None);
        assert_eq!(start, (0.0, 40.0));
        assert_eq!(close_view((0.0, 32.0), 1000.0, Some(start)), start);
        assert_eq!(close_view((980.0, 1000.0), 1000.0, None), (970.0, 1000.0));
    }

    #[test]
    fn times_are_round_and_far_enough_apart() {
        assert_eq!(close_times((82.0, 178.0), 25.0), [90.0, 120.0, 150.0]);
        assert_eq!(close_times((0.0, 3.5), 0.5), [0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn the_original_is_put_in_the_order_it_is_heard_in() {
        // Ten seconds of the original are gone, and one second of another sound is there instead.
        let cuts = Cuts::fit(100.0, 91.0, &[(20.0, 30.0)]).unwrap();
        let view = (18.0, 24.0);
        let original = (18.0, 33.0);
        // Each second is louder than the one before.
        let loud: Vec<f32> = (0..1500).map(|i| (i / 100) as f32 / 100.0).collect();
        let out = heard(&loud, original, &cuts, &[(32.0, 33.0)], view);
        let second = |n: usize| out[n * 100 + 50];
        assert_eq!(out.len(), 600);
        assert_eq!([second(0), second(1)], [0.0, 0.01]);
        assert_eq!(second(2), QUIET);
        assert_eq!([second(3), second(4)], [0.12, 0.13]);
        assert_eq!(second(5), QUIET);
    }

    #[test]
    fn a_part_of_a_file_is_measured() {
        // Four seconds of silence, but for a tone from 2 to 2.5.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp3");
        std::fs::write(&path, include_bytes!("../testdata/tone.mp3")).unwrap();
        let loud = measure(&path, (1.0, 3.0)).unwrap();
        assert_eq!(loud.len(), 200);
        let on: Vec<_> = (0..200).filter(|i| loud[*i] > 0.3).collect();
        // The format blurs it a bit.
        assert!((95..=110).contains(&on[0]), "{on:?}");
        assert!((45..=56).contains(&on.len()), "{on:?}");
        assert_eq!(measure(&dir.path().join("missing.mp3"), (0.0, 1.0)), None);
    }
}
