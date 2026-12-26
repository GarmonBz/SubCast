//! Changes the speed of speech and keeps its pitch.
//!
//! The sound is cut into short overlapping pieces that are laid down closer together or further
//! apart. Each piece is shifted a little to where it best continues the one before, so that the
//! waves line up and no echo is heard. (This method is known as WSOLA.)

pub struct Stretch {
    channels: usize,
    /// All sizes are in frames: one sample for each channel.
    hop: usize,
    reach: usize,
    /// Rises over one hop. Turned around, it falls, and the two always add up to one.
    rise: Vec<f32>,
    input: Vec<f32>,
    /// Where `input` starts.
    dropped: usize,
    /// Where the next piece should be taken from.
    at: f64,
    /// Where the piece before would have gone on.
    natural: Option<usize>,
    /// The real end, once it is known. Silence follows it.
    end: Option<usize>,
}

impl Stretch {
    pub fn new(channels: usize, rate: u32) -> Self {
        let hop = rate as usize / 45;
        let step = std::f32::consts::PI / hop as f32;
        Self {
            channels,
            hop,
            reach: rate as usize / 90,
            rise: (0..hop)
                .map(|i| 0.5 - 0.5 * ((i as f32 + 0.5) * step).cos())
                .collect(),
            input: Vec::new(),
            dropped: 0,
            at: 0.0,
            natural: None,
            end: None,
        }
    }

    /// Takes in more sound and returns how many samples there were.
    pub fn push(&mut self, samples: impl Iterator<Item = f32>) -> usize {
        let before = self.input.len();
        self.input.extend(samples);
        self.input.len() - before
    }

    /// There is no more to come.
    pub fn finish(&mut self) {
        self.end = Some(self.dropped + self.input.len() / self.channels);
        let silence = (2 * self.hop + self.reach) * self.channels * 4;
        self.input.resize(self.input.len() + silence, 0.0);
    }

    /// The next piece of sound, and how far into the input it goes. None when more input is
    /// needed, or at the end.
    pub fn pull(&mut self, speed: f64) -> Option<(Vec<f32>, f64)> {
        let target = self.at as usize;
        if self.end.is_some_and(|end| target >= end) {
            return None;
        }
        let have = self.dropped + self.input.len() / self.channels;
        let far = self.natural.unwrap_or(0).max(target + self.reach);
        if far + 2 * self.hop > have {
            return None;
        }
        // At normal speed the pieces follow each other exactly, and the sound is unchanged.
        let from = match self.natural {
            Some(natural) if natural != target => self.best(target, natural),
            _ => target,
        };
        let fading = self.frames(self.natural.unwrap_or(from));
        let coming = self.frames(from);
        let mut out = Vec::with_capacity(self.hop * self.channels);
        for (i, up) in self.rise.iter().enumerate() {
            for c in 0..self.channels {
                let i = i * self.channels + c;
                out.push(fading[i] * (1.0 - up) + coming[i] * up);
            }
        }
        self.natural = Some(from + self.hop);
        self.at += self.hop as f64 * speed;
        // The search looks back, and the piece before may lie behind the target.
        let needed = (self.at as usize)
            .saturating_sub(self.reach)
            .min(from + self.hop);
        let done = needed.saturating_sub(self.dropped);
        if done > 8 * self.hop {
            self.input.drain(..done * self.channels);
            self.dropped += done;
        }
        let place = self.end.map_or(self.at, |end| self.at.min(end as f64));
        Some((out, place))
    }

    fn frames(&self, from: usize) -> &[f32] {
        let start = (from - self.dropped) * self.channels;
        &self.input[start..start + self.hop * self.channels]
    }

    /// The place near `target` that is most like what follows at `natural`.
    fn best(&self, target: usize, natural: usize) -> usize {
        // One channel and every fourth frame are enough to compare by.
        let points = |from: usize| self.frames(from).iter().step_by(4 * self.channels);
        let score = |from: usize| {
            let pairs = points(natural).zip(points(from));
            let (product, energy) =
                pairs.fold((0.0, 1e-6), |(p, e), (a, b)| (p + a * b, e + b * b));
            product / f32::sqrt(energy)
        };
        let first = target.saturating_sub(self.reach).max(self.dropped);
        let rough = (first..=target + self.reach).step_by(4);
        let top = |range: &mut dyn Iterator<Item = usize>| {
            let scored = range.map(|from| (score(from), from));
            scored
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map_or(target, |(_, from)| from)
        };
        let near = top(&mut rough.into_iter());
        let last = target + self.reach;
        top(&mut (near.saturating_sub(3).max(first)..=(near + 3).min(last)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Two seconds of a 220 Hz tone in stereo.
    fn tone() -> Vec<f32> {
        let wave = |i: u32| (i as f32 / RATE as f32 * 220.0 * std::f32::consts::TAU).sin();
        (0..RATE * 2)
            .flat_map(|i| [wave(i), wave(i) * 0.5])
            .collect()
    }

    fn run(speed: f64) -> (Vec<f32>, f64) {
        let mut stretch = Stretch::new(2, RATE);
        stretch.push(tone().into_iter());
        stretch.finish();
        let (mut out, mut place) = (Vec::new(), 0.0);
        while let Some((samples, at)) = stretch.pull(speed) {
            assert!(at >= place);
            (place, _) = (at, out.extend(samples));
        }
        (out, place)
    }

    #[test]
    fn normal_speed_changes_nothing() {
        let (out, place) = run(1.0);
        assert_eq!(place, f64::from(RATE * 2));
        assert!(tone().iter().zip(&out).all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn other_speeds_change_the_length_but_neither_pitch_nor_loudness() {
        for speed in [0.5, 0.8, 1.4, 2.0, 3.0] {
            let (out, _) = run(speed);
            let left: Vec<f32> = out.iter().step_by(2).copied().collect();
            let expected = f64::from(RATE * 2) / speed;
            let length = left.len() as f64;
            assert!((length / expected - 1.0).abs() < 0.05, "{speed}: {length}");
            // Away from the ends.
            let middle = &left[left.len() / 5..left.len() * 4 / 5];
            let ups = middle
                .windows(2)
                .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                .count();
            let pitch = ups as f64 * f64::from(RATE) / middle.len() as f64;
            assert!((pitch - 220.0).abs() < 4.0, "{speed}: {pitch} Hz");
            let loud = middle.iter().map(|s| s * s).sum::<f32>() / middle.len() as f32;
            assert!((loud - 0.5).abs() < 0.05, "{speed}: {loud}");
        }
    }
}
