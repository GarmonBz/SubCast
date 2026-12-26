//! Shortens the pauses between words and sentences.
//!
//! The start and the end of a pause stay, and what is between them goes. The places in the episode
//! are kept track of, so that chapters and the transcript still fit.

use std::collections::VecDeque;

/// The sound is looked at in blocks of a hundredth of a second.
const BLOCKS_PER_SECOND: u32 = 100;
/// How much of a pause stays at its start and at its end, in blocks.
const HEAD: usize = 20;
const TAIL: usize = 10;
/// The loudest that counts as silence. Android's player uses the same.
const QUIET: f32 = 1024.0 / 32768.0;

pub struct Trim {
    channels: usize,
    /// Samples in a block.
    block: usize,
    waiting: Vec<f32>,
    /// Silent blocks in a row.
    quiet: usize,
    /// The end of the pause so far, which may turn out to be the real end.
    tail: VecDeque<Vec<f32>>,
    /// The first block that was left out, to blend the end of the pause in with.
    lost: Option<Vec<f32>>,
    /// Frames left out of the pause so far.
    dropped: usize,
    /// Frames handed on so far.
    passed: usize,
    /// Where frames were left out, counted in what was handed on, and how many.
    cuts: VecDeque<(usize, usize)>,
    /// Frames left out before the last place asked for.
    before: usize,
}

impl Trim {
    pub fn new(channels: usize, rate: u32) -> Self {
        Self {
            channels,
            block: (rate / BLOCKS_PER_SECOND).max(1) as usize * channels,
            waiting: Vec::new(),
            quiet: 0,
            tail: VecDeque::new(),
            lost: None,
            dropped: 0,
            passed: 0,
            cuts: VecDeque::new(),
            before: 0,
        }
    }

    /// Takes in sound and returns what is to be heard of it. Some may come with a later call.
    pub fn push(&mut self, samples: impl Iterator<Item = f32>, on: bool) -> Vec<f32> {
        self.waiting.extend(samples);
        let mut out = Vec::with_capacity(self.waiting.len());
        let waiting = std::mem::take(&mut self.waiting);
        let mut blocks = waiting.chunks_exact(self.block);
        for block in &mut blocks {
            if on && block.iter().all(|s| s.abs() < QUIET) {
                self.quiet += 1;
                if self.quiet <= HEAD {
                    self.pass(block, &mut out);
                } else {
                    self.hold(block.to_vec());
                }
            } else {
                self.release(&mut out);
                self.pass(block, &mut out);
            }
        }
        self.waiting = blocks.remainder().to_vec();
        out
    }

    /// There is no more to come. Returns what was held back.
    pub fn finish(&mut self) -> Vec<f32> {
        let mut out = Vec::new();
        self.release(&mut out);
        let rest = std::mem::take(&mut self.waiting);
        self.pass(&rest, &mut out);
        out
    }

    /// The place in the original for a place in what was handed on, and how much was left out before
    /// it, all in frames. The places asked for must not go back.
    pub fn place(&mut self, at: f64) -> (f64, usize) {
        while let Some((_, n)) = self.cuts.front().filter(|(cut, _)| *cut as f64 <= at) {
            self.before += n;
            self.cuts.pop_front();
        }
        (at + self.before as f64, self.before)
    }

    fn pass(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        out.extend_from_slice(samples);
        self.passed += samples.len() / self.channels;
    }

    fn hold(&mut self, block: Vec<f32>) {
        self.tail.push_back(block);
        if self.tail.len() > TAIL
            && let Some(gone) = self.tail.pop_front()
        {
            self.dropped += gone.len() / self.channels;
            self.lost.get_or_insert(gone);
        }
    }

    /// The pause is over.
    fn release(&mut self, out: &mut Vec<f32>) {
        self.quiet = 0;
        if self.dropped > 0 {
            self.cuts.push_back((self.passed, self.dropped));
            self.dropped = 0;
        }
        // Even silence has some noise, and a sudden step in it would click.
        if let (Some(lost), Some(first)) = (self.lost.take(), self.tail.front_mut()) {
            let n = first.len() as f32;
            for (i, (new, old)) in first.iter_mut().zip(lost).enumerate() {
                let t = i as f32 / n;
                *new = old * (1.0 - t) + *new * t;
            }
        }
        for block in std::mem::take(&mut self.tail) {
            self.pass(&block, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 44_100;

    /// Stereo that is loud and then silent, for these numbers of milliseconds.
    fn talk(parts: &[(usize, usize)]) -> Vec<f32> {
        let mut all = Vec::new();
        for (loud, silent) in parts {
            all.extend(std::iter::repeat_n(0.5, loud * RATE / 1000 * 2));
            all.extend(std::iter::repeat_n(0.001, silent * RATE / 1000 * 2));
        }
        all
    }

    fn run(sound: &[f32], on: bool) -> (Vec<f32>, Trim) {
        let mut trim = Trim::new(2, RATE as u32);
        let mut out = Vec::new();
        for part in sound.chunks(2048) {
            out.extend(trim.push(part.iter().copied(), on));
        }
        out.extend(trim.finish());
        (out, trim)
    }

    fn seconds(samples: usize) -> f64 {
        samples as f64 / 2.0 / RATE as f64
    }

    #[test]
    fn long_pauses_get_short_and_nothing_else_changes() {
        let sound = talk(&[(1000, 250), (1000, 2000), (1000, 0)]);
        let (out, mut trim) = run(&sound, true);
        assert!((seconds(out.len()) - 3.55).abs() < 0.03, "{}", out.len());
        let loud = |all: &[f32]| all.iter().filter(|s| **s > 0.4).count();
        assert_eq!(loud(&out), loud(&sound));
        // The second word begins where it did, and the end is still the end.
        let place = |trim: &mut Trim, at: f64| trim.place(at * RATE as f64).0 / RATE as f64;
        assert!((place(&mut trim, 1.25) - 1.25).abs() < 1e-6);
        assert!((place(&mut trim, 2.6) - 4.3).abs() < 0.03);
        let end = place(&mut trim, seconds(out.len()));
        assert!((end - seconds(sound.len())).abs() < 1e-6, "{end}");
    }

    #[test]
    fn switched_off_it_changes_nothing() {
        let sound = talk(&[(100, 3000), (333, 777)]);
        let (out, mut trim) = run(&sound, false);
        assert_eq!(out, sound);
        assert_eq!(trim.place(1e9).1, 0);
    }
}
