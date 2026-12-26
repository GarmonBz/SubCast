//! Makes quiet voices louder without making loud ones too loud.
//!
//! Everything gets louder by the same amount, except that the louder it is already, the less it
//! gains, so that even the loudest sound still fits. `Boost.kt` does the same on Android.

/// How many times louder quiet sound gets. It is 11 decibels.
const MOST: f32 = 3.548;
/// From this level on, sound gains less. It is 20 decibels below the loudest there is.
const LOUD: f32 = 0.1;
/// Above that, 2.5 decibels more going in are one more coming out.
const SLOPE: f32 = 1.0 / 2.5 - 1.0;
/// Seconds in which the level falls back after something loud.
const FALL: f32 = 0.2;
/// Seconds that switching it on or off takes, so that it does not click.
const SWITCH: f32 = 0.05;

pub struct Boost {
    channels: usize,
    level: f32,
    fall: f32,
    /// From 0 for off to 1 for on.
    share: f32,
    step: f32,
}

impl Boost {
    pub fn new(channels: usize, rate: u32, on: bool) -> Self {
        let rate = rate as f32;
        Self {
            channels,
            level: 0.0,
            fall: (-1.0 / (FALL * rate)).exp(),
            share: f32::from(u8::from(on)),
            step: 1.0 / (SWITCH * rate),
        }
    }

    pub fn apply(&mut self, samples: &mut [f32], on: bool) {
        let step = if on { self.step } else { -self.step };
        for frame in samples.chunks_mut(self.channels) {
            // All channels change together, or voices would wander from side to side.
            let peak = frame.iter().fold(0.0_f32, |top, s| top.max(s.abs()));
            self.level = peak.max(self.level * self.fall);
            self.share = (self.share + step).clamp(0.0, 1.0);
            if self.share > 0.0 {
                let gain = MOST * (self.level / LOUD).max(1.0).powf(SLOPE);
                let gain = 1.0 + (gain - 1.0) * self.share;
                for s in frame {
                    *s = (*s * gain).clamp(-1.0, 1.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loudest of a tone once the level has settled.
    fn loudest(height: f32, on: bool) -> f32 {
        let tone = |i: usize| height * (i as f32 * 0.05).sin();
        let mut sound: Vec<f32> = (0..88_200).map(|i| tone(i / 2)).collect();
        Boost::new(2, 44_100, on).apply(&mut sound, on);
        sound[44_100..].iter().fold(0.0, |top, s| top.max(s.abs()))
    }

    #[test]
    fn quiet_sound_gains_most_and_loud_sound_still_fits() {
        let gain = |height| loudest(height, true) / height;
        assert!((gain(0.05) - 3.55).abs() < 0.05, "{}", gain(0.05));
        assert!((1.8..2.5).contains(&gain(0.25)), "{}", gain(0.25));
        assert!((0.85..0.95).contains(&gain(1.0)), "{}", gain(1.0));
    }

    #[test]
    fn off_changes_nothing_and_switching_does_not_jump() {
        assert_eq!(loudest(0.05, false), loudest(0.05, false).min(0.05));
        let mut sound = vec![0.05; 10_000];
        let mut boost = Boost::new(1, 44_100, false);
        boost.apply(&mut sound[..5000], true);
        boost.apply(&mut sound[5000..], false);
        assert!(sound[4999] > 0.17 && (sound[9999] - 0.05).abs() < 1e-6);
        assert!(sound.windows(2).all(|w| (w[1] - w[0]).abs() < 0.001));
    }
}
