//! Turns the timed pieces of a transcript into passages that are pleasant to read along.

use crate::Segment;

/// Long enough for a thought, short enough to find the place at a glance.
const LONG: usize = 220;
/// A pause this long, in seconds, starts a new passage.
const PAUSE: f64 = 2.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Passage(pub Vec<Segment>);

impl Passage {
    pub fn start(&self) -> f64 {
        self.0.first().map_or(0.0, |s| s.start)
    }

    /// The piece that is being said, as an index.
    pub fn spoken(&self, at: f64) -> Option<usize> {
        self.0.iter().rposition(|s| s.start <= at + 0.05)
    }

    /// The words being said.
    pub fn at(&self, at: f64) -> Option<String> {
        let piece = self.0.get(self.spoken(at)?)?;
        Some(piece.text.trim().to_owned())
    }
}

pub fn passages(segments: &[Segment]) -> Vec<Passage> {
    let mut all: Vec<Passage> = Vec::new();
    let mut length = 0;
    for piece in segments {
        let text = piece.text.trim();
        if text.is_empty() {
            continue;
        }
        let last = all.last().and_then(|p| p.0.last());
        let go_on = last.is_some_and(|before| {
            let sentence_over = before.text.trim_end().ends_with(['.', '?', '!', '…', '"']);
            let full = length > LONG && sentence_over || length > 2 * LONG;
            !full && piece.start - before.end < PAUSE
        });
        if go_on {
            length += text.len();
            if let Some(passage) = all.last_mut() {
                passage.0.push(piece.clone());
            }
        } else {
            length = text.len();
            all.push(Passage(vec![piece.clone()]));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(start: f64, text: &str) -> Segment {
        Segment {
            start,
            end: start + 1.0,
            text: text.into(),
        }
    }

    #[test]
    fn passages_end_with_a_sentence_or_a_pause() {
        let long = "word ".repeat(50);
        let all = passages(&[
            piece(0.0, "Good evening."),
            piece(1.0, " "),
            piece(1.0, &long),
            piece(2.0, "and done."),
            piece(3.0, "Next thought"),
            piece(9.0, "after a pause."),
        ]);
        let starts: Vec<_> = all.iter().map(Passage::start).collect();
        assert_eq!(starts, [0.0, 3.0, 9.0]);
        assert_eq!(all[0].at(2.5).as_deref(), Some("and done."));
        assert_eq!(all[0].spoken(-1.0), None);
    }
}
