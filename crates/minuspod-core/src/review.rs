//! Looking over what the server took for ads. A decision is only noted there at first. The audio
//! changes once the noted decisions are applied.

use std::time::Duration;

use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use crate::{Client, EpisodeKey, Error, Result, Segment, client::json as ask};

/// How often to ask for a waveform that the server is still making, and how long to wait between.
const TRIES: usize = 8;
const BETWEEN: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum CutKind {
    /// The server was not sure, so it left them in and waits for a decision.
    #[default]
    Held,
    Removed,
    /// Taken for an ad at first, but left in.
    LeftIn,
}

impl CutKind {
    pub const ALL: [Self; 3] = [Self::Held, Self::Removed, Self::LeftIn];

    fn name(self) -> &'static str {
        match self {
            Self::Held => "needs_review",
            Self::Removed => "accepted",
            Self::LeftIn => "rejected",
        }
    }
}

/// A stretch of an episode that may be an ad. All times are in seconds in the original audio.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    pub start: f64,
    pub end: f64,
    /// The length of the original, if the server knows it.
    pub duration: Option<f64>,
    pub sponsor: String,
    /// Why the server took it for an ad.
    pub reason: String,
    /// Why it was held, in words for the listener. Empty if it was not.
    pub held: String,
    /// From 0 to 1.
    pub confidence: Option<f64>,
    /// What the listener said before: whether it is an ad.
    pub decided: Option<bool>,
    /// Whether the server still has the original, to listen to and to cut again.
    pub original: bool,
    /// The podcast's settings leave this kind of segment in, so there is nothing to decide.
    pub settled: bool,
    /// The learned pattern that found it.
    pub pattern: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CutPage {
    pub cuts: Vec<Cut>,
    pub total: u64,
    /// How many wait for a decision, on whatever page.
    pub waiting: u64,
    pub more: bool,
}

/// Decisions that are not in the audio yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Recuts {
    /// In how many episodes.
    pub episodes: u64,
    /// How many of them can be cut again now. The others lack the original audio.
    pub ready: u64,
}

fn why(reason: &str) -> String {
    let known = match reason {
        "" => "The server was not sure",
        "max_duration" => "Longer than this podcast allows",
        "no_cue_evidence" => "No jingle or tone marks it",
        "no_splice_evidence" => "The audio shows no seam where it begins or ends",
        "uncorroborated_tail" => "At the end, with nothing else to back it",
        "reviewer_contradiction"
        | "reviewer_boundary_conflict"
        | "reviewer_reject_conflict"
        | "verification_kept_conflict" => "Two passes disagreed",
        "reviewer_inconclusive_bounds" | "estimated_pattern_bounds" => {
            "Not sure where it begins and ends"
        }
        "reviewer_failed" => "The second pass did not work",
        "verification_miss" => "Only the second pass found it",
        "differential_uncorroborated" => "Differs between two downloads",
        "large_vad_gap_extension" => "Reaches far into silence or music",
        "cue_template_unproven" | "cue_low_confidence" => "Only an uncertain jingle marks it",
        "no_transcript_evidence" => "Nothing said there sounds like an ad",
        "transcript_differential_unreviewed" => "The publisher's transcript leaves it out",
        "transcript_loop" => "The transcript is unclear there",
        "confirm_audio_changed" => "The audio changed since you confirmed it",
        "high_cut_share" => "The cuts together are a large part of the episode",
        other => {
            let words = other.replace('_', " ");
            let mut chars = words.chars();
            let first = chars.next().map(|c| c.to_uppercase().to_string());
            return first.unwrap_or_default() + chars.as_str();
        }
    };
    known.into()
}

impl Client {
    /// What the server took for ads in all podcasts, the newest episodes first. `page` counts
    /// from 1. `NotFound` means that this version of the server has no such list.
    pub async fn cuts(&self, kind: CutKind, page: u32) -> Result<CutPage> {
        if !self.has_server() {
            return Ok(CutPage::default());
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Row {
            feed_slug: String,
            #[serde(default)]
            feed_title: Option<String>,
            episode_id: String,
            #[serde(default)]
            episode_title: Option<String>,
            #[serde(default)]
            has_original_audio: bool,
            #[serde(default)]
            episode_duration: Option<f64>,
            start: f64,
            end: f64,
            #[serde(default)]
            confidence: Option<f64>,
            #[serde(default)]
            sponsor: Option<String>,
            #[serde(default)]
            reason: Option<String>,
            #[serde(default)]
            pattern_id: Option<i64>,
            #[serde(default)]
            action_applied: Option<String>,
            #[serde(default)]
            hold_reason: Option<String>,
            #[serde(default)]
            status: String,
            #[serde(default)]
            resolution: String,
        }
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct Counts {
            needs_review: u64,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            detections: Vec<Row>,
            total: u64,
            #[serde(default)]
            total_pages: u32,
            #[serde(default)]
            counts: Counts,
        }
        let req = self.request(Method::GET, &["detections"]);
        let body: Body = ask(req
            .query(&[("status", kind.name()), ("limit", "50")])
            .query(&[("page", page)]))
        .await?;
        let cuts = body.detections.into_iter().map(|r| Cut {
            key: EpisodeKey {
                slug: r.feed_slug,
                episode_id: r.episode_id,
            },
            title: r.episode_title.unwrap_or_default(),
            podcast: r.feed_title.unwrap_or_default(),
            start: r.start,
            end: r.end,
            duration: r.episode_duration.filter(|d| *d > 0.0),
            sponsor: r.sponsor.unwrap_or_default(),
            reason: r.reason.unwrap_or_default(),
            held: if r.status == "pending" {
                why(&r.hold_reason.unwrap_or_default())
            } else {
                String::new()
            },
            confidence: r.confidence,
            decided: match r.resolution.as_str() {
                "confirmed" => Some(true),
                "dismissed" => Some(false),
                _ => None,
            },
            original: r.has_original_audio,
            settled: matches!(r.action_applied.as_deref(), Some("keep" | "mark")),
            pattern: r.pattern_id,
        });
        Ok(CutPage {
            cuts: cuts.collect(),
            total: body.total,
            waiting: body.counts.needs_review,
            more: page < body.total_pages,
        })
    }

    /// Says whether this is an ad, and where it begins and ends if so.
    pub async fn decide(&self, cut: &Cut, ad: Option<(f64, f64)>) -> Result<()> {
        let mut original = json!({ "start": cut.start, "end": cut.end });
        if let Some(id) = cut.pattern {
            original["pattern_id"] = id.into();
        }
        for (name, text) in [("sponsor", &cut.sponsor), ("reason", &cut.reason)] {
            if !text.is_empty() {
                original[name] = text.as_str().into();
            }
        }
        let mut body = json!({ "type": "reject", "original_ad": original });
        if let Some((start, end)) = ad {
            let moved = (start - cut.start).abs() > 0.05 || (end - cut.end).abs() > 0.05;
            // Something held can be trimmed as it is confirmed.
            let kind = if moved && cut.held.is_empty() {
                "adjust"
            } else {
                "confirm"
            };
            body["type"] = kind.into();
            if moved {
                body["adjusted_start"] = start.into();
                body["adjusted_end"] = end.into();
            }
        }
        let path = [
            "episodes",
            &cut.key.slug,
            &cut.key.episode_id,
            "corrections",
        ];
        ask::<serde_json::Value>(self.request(Method::POST, &path).json(&body)).await?;
        Ok(())
    }

    /// How loud the original is over time, as numbers from 0 to 1 for equally long pieces.
    pub async fn loudness(&self, key: &EpisodeKey, start: f64, end: f64) -> Result<Vec<f32>> {
        // No more than fit on a screen.
        let piece = (((end - start) * 1000.0 / 160.0 / 10.0).ceil() * 10.0).clamp(10.0, 1000.0);
        let peaks = self.peaks(key, start, end, piece).await?;
        let top = peaks.iter().fold(0.01_f32, |a, b| a.max(b.abs()));
        Ok(peaks.iter().map(|p| p.abs() / top).collect())
    }

    /// The loudest moments of pieces of the original that last `piece` milliseconds.
    pub(crate) async fn peaks(
        &self,
        key: &EpisodeKey,
        start: f64,
        end: f64,
        piece: f64,
    ) -> Result<Vec<f32>> {
        #[derive(Deserialize)]
        struct Body {
            peaks: Vec<f32>,
        }
        let path = ["feeds", &key.slug, "episodes", &key.episode_id, "peaks"];
        let mut tries = 0;
        loop {
            let req = self.request(Method::GET, &path);
            let req = req.query(&[("start", start), ("end", end)]);
            match ask::<Body>(req.query(&[("resolution_ms", piece as u32)])).await {
                Err(Error::Server { status: 503, .. }) if tries < TRIES => tries += 1,
                other => return Ok(other?.peaks),
            }
            tokio::time::sleep(BETWEEN).await;
        }
    }

    /// What is said in the original, with its times.
    pub async fn original_words(&self, key: &EpisodeKey) -> Result<Vec<Segment>> {
        #[derive(Deserialize)]
        struct Body {
            segments: Vec<Segment>,
        }
        let path = [
            "feeds",
            &key.slug,
            "episodes",
            &key.episode_id,
            "original-segments",
        ];
        let body: Body = ask(self.request(Method::GET, &path)).await?;
        Ok(body.segments)
    }

    pub async fn recuts(&self) -> Result<Recuts> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Row {
            #[serde(default)]
            recut_ready: bool,
        }
        #[derive(Deserialize)]
        struct Body {
            episodes: Vec<Row>,
        }
        let req = self.request(Method::GET, &["episodes", "pending-recuts"]);
        let body: Body = ask(req).await?;
        Ok(Recuts {
            episodes: body.episodes.len() as u64,
            ready: body.episodes.iter().filter(|e| e.recut_ready).count() as u64,
        })
    }

    /// Cuts every episode with noted decisions again. Returns how many the server took on.
    pub async fn apply_recuts(&self) -> Result<u64> {
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct Body {
            queued: u64,
            chapters_rebuilding: u64,
        }
        let req = self.request(Method::POST, &["episodes", "pending-recuts", "apply"]);
        let body: Body = ask(req.json(&json!({}))).await?;
        Ok(body.queued + body.chapters_rebuilding)
    }
}
