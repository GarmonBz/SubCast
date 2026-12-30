//! The parts of MinusPod's JSON that the app uses. Unknown fields are ignored and missing or null
//! ones fall back to a default, so a newer or older server does not break the app.

use serde::{Deserialize, Deserializer, Serialize};

use crate::EpisodeKey;

fn or_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedType {
    #[default]
    Subscribed,
    Local,
    Recents,
    Youtube,
    #[serde(other)]
    Unknown,
}

/// What the server does with the episodes of a podcast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Standard,
    KeepContent,
    /// Needs sounds that were marked in the podcast before.
    CueOnly,
    SkipDetection,
    Passthrough,
}

impl Mode {
    pub const ALL: [Self; 5] = [
        Self::Standard,
        Self::KeepContent,
        Self::CueOnly,
        Self::SkipDetection,
        Self::Passthrough,
    ];
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Standard => "Remove ads",
            Self::KeepContent => "Keep only the show",
            Self::CueOnly => "By sounds only",
            Self::SkipDetection => "Transcript and chapters only",
            Self::Passthrough => "Leave as published",
        })
    }
}

/// None for one that this app does not know.
fn mode<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Mode>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(d)?;
    Ok(value.and_then(|v| serde_json::from_value(v).ok()))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    pub slug: String,
    #[serde(default, deserialize_with = "or_default")]
    pub feed_type: FeedType,
    #[serde(default, deserialize_with = "or_default")]
    pub title: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub episode_count: u64,
    #[serde(default, deserialize_with = "or_default")]
    pub processed_count: u64,
    #[serde(default, deserialize_with = "or_default")]
    pub has_artwork: bool,
    #[serde(default)]
    pub last_episode_date: Option<String>,
    #[serde(default)]
    pub last_refresh_error: Option<String>,
    /// Whether episodes can be played before they are done. None means as set for the server.
    #[serde(default, rename = "streamJitOverride")]
    pub early: Option<bool>,
    /// None if the server is too old to tell.
    #[serde(default, rename = "processingMode", deserialize_with = "mode")]
    pub mode: Option<Mode>,
    /// The publisher's feed. It can hold a private key, so never show or log it.
    #[serde(default, deserialize_with = "or_default")]
    pub source_url: String,
    /// The feed the server makes for podcast apps. Can hold the server's feed key.
    #[serde(default, deserialize_with = "or_default")]
    pub feed_url: String,
}

impl Feed {
    pub fn name(&self) -> &str {
        if self.title.is_empty() {
            &self.slug
        } else {
            &self.title
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodeStatus {
    Discovered,
    Pending,
    Processing,
    Completed,
    Failed,
    PermanentlyFailed,
    Deferred,
    /// Its ads were cut while somebody listened. That preview is never published, so there is no
    /// ad-free audio yet.
    Streamed,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    #[default]
    Idle,
    Queued,
    Processing,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    /// Only set in the combined recents feed: the feed the episode really belongs to.
    #[serde(default)]
    pub feed_slug: Option<String>,
    pub episode_id: String,
    #[serde(default, deserialize_with = "or_default")]
    pub title: String,
    #[serde(default, deserialize_with = "or_default")]
    pub status: EpisodeStatus,
    /// The live queue state. `status` alone can say pending with nothing queued.
    #[serde(default, deserialize_with = "or_default")]
    pub job_state: JobState,
    /// When it came out. (`createdAt` is only when the server first saw it.)
    #[serde(default)]
    pub published: Option<String>,
    /// Set when the episode has a cover of its own. Fetch it with `Client::episode_artwork`.
    #[serde(default)]
    pub artwork_thumb_url: Option<String>,
    #[serde(default)]
    pub original_duration: Option<f64>,
    #[serde(default)]
    pub new_duration: Option<f64>,
    #[serde(default, deserialize_with = "or_default")]
    pub ads_removed: u32,
    #[serde(default, deserialize_with = "or_default")]
    pub time_saved: f64,
    #[serde(default, deserialize_with = "or_default")]
    pub pending_review_count: u32,
    #[serde(default, deserialize_with = "or_default")]
    pub audio_removed: bool,
    #[serde(default)]
    pub error: Option<String>,
}

impl Episode {
    /// `feed` is the feed whose list this episode came from.
    pub fn key(&self, feed: &str) -> EpisodeKey {
        EpisodeKey {
            slug: self.feed_slug.as_deref().unwrap_or(feed).into(),
            episode_id: self.episode_id.clone(),
        }
    }

    /// Whether there is ad-free audio to download now.
    pub fn is_ready(&self) -> bool {
        self.status == EpisodeStatus::Completed && !self.is_busy()
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.job_state, JobState::Queued | JobState::Processing)
            || self.status == EpisodeStatus::Processing
    }

    pub fn has_failed(&self) -> bool {
        matches!(
            self.status,
            EpisodeStatus::Failed | EpisodeStatus::PermanentlyFailed
        )
    }

    pub fn duration(&self) -> Option<f64> {
        self.new_duration.or(self.original_duration)
    }
}

/// An episode as `GET /feeds` lists it, which names some fields differently.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LatestEpisode {
    id: String,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

impl LatestEpisode {
    pub(crate) fn into_episode(self, feed: &str) -> serde_json::Result<Episode> {
        let mut fields = self.rest;
        fields.insert("episodeId".into(), self.id.into());
        fields.insert("feedSlug".into(), feed.into());
        fields.insert("originalDuration".into(), self.duration.into());
        Episode::deserialize(serde_json::Value::Object(fields))
    }
}

/// Only the orders the server can sort in. It has none for length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    TitleAz,
    TitleZa,
}

impl Sort {
    pub const ALL: [Self; 4] = [Self::Newest, Self::Oldest, Self::TitleAz, Self::TitleZa];
}

impl std::fmt::Display for Sort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Newest => "Newest first",
            Self::Oldest => "Oldest first",
            Self::TitleAz => "Title, A to Z",
            Self::TitleZa => "Title, Z to A",
        })
    }
}

/// Which episodes of a feed to list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EpisodeQuery {
    pub slug: String,
    pub sort: Sort,
    /// Part of a title. Blank lists everything.
    pub search: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EpisodePage {
    pub episodes: Vec<Episode>,
    #[serde(default, deserialize_with = "or_default")]
    pub total: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub slug: String,
    pub episode_id: String,
    #[serde(default, deserialize_with = "or_default")]
    pub title: String,
    #[serde(default, deserialize_with = "or_default")]
    pub podcast_name: String,
    /// For example `pass1:transcribing`. Empty for queued episodes.
    #[serde(default, deserialize_with = "or_default")]
    pub stage: String,
    #[serde(default, deserialize_with = "or_default")]
    pub progress: f32,
    /// Higher ones are taken first. Only known for what waits, and not always.
    #[serde(default, deserialize_with = "or_default")]
    pub priority: Option<i64>,
    /// In seconds since 1970, by the server's clock.
    #[serde(default, deserialize_with = "or_default")]
    pub started_at: Option<f64>,
    #[serde(default, deserialize_with = "or_default")]
    pub elapsed: Option<f64>,
    #[serde(default, deserialize_with = "or_default")]
    pub queued_at: Option<f64>,
    #[serde(default, deserialize_with = "or_default")]
    pub stage_detail: Option<StageDetail>,
    /// Why it does not start yet.
    #[serde(skip)]
    pub held: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StageDetail {
    pub processed: f64,
    pub total: f64,
    pub unit: String,
}

impl Job {
    pub fn key(&self) -> EpisodeKey {
        EpisodeKey {
            slug: self.slug.clone(),
            episode_id: self.episode_id.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingStatus {
    #[serde(default, deserialize_with = "or_default")]
    pub jobs: Vec<Job>,
    #[serde(default, deserialize_with = "or_default")]
    pub queue_length: u64,
    #[serde(default, deserialize_with = "or_default")]
    pub queued_episodes: Vec<Job>,
    /// What `facts` tells about.
    #[serde(flatten)]
    pub rest: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Admission {
    pub paused: bool,
}

/// A podcast found by search or in the charts. It may or may not be on the server yet.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Show {
    #[serde(default, deserialize_with = "or_default")]
    pub title: String,
    #[serde(default, deserialize_with = "or_default")]
    pub author: String,
    #[serde(default, deserialize_with = "or_default")]
    pub feed_url: String,
    #[serde(default, deserialize_with = "or_default")]
    pub description: String,
    #[serde(default, deserialize_with = "or_default")]
    pub category: String,
    #[serde(default, deserialize_with = "or_default")]
    pub artwork_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedEpisode {
    pub episode_id: String,
    #[serde(default, deserialize_with = "or_default")]
    pub reason: String,
}

/// The answer to a bulk action. A 200 does not mean everything happened: check `skipped`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkResult {
    /// How many episodes the action applied to. For a delete, that is how many were deleted.
    #[serde(default, deserialize_with = "or_default")]
    pub queued: u32,
    #[serde(default, deserialize_with = "or_default")]
    pub skipped: u32,
    #[serde(default, deserialize_with = "or_default")]
    pub freed_mb: f64,
    #[serde(default, deserialize_with = "or_default")]
    pub errors: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    pub skipped_episodes: Vec<SkippedEpisode>,
}

/// What became of the podcasts in an OPML file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct ImportReport {
    #[serde(default, deserialize_with = "or_default")]
    pub imported: u32,
    #[serde(default, deserialize_with = "or_default")]
    pub skipped: u32,
    #[serde(default, deserialize_with = "or_default")]
    pub failed: u32,
}

#[cfg(test)]
mod streamed {
    use super::*;

    #[test]
    fn a_preview_is_not_ready() {
        let of = |status: &str| {
            let e = serde_json::json!({ "episodeId": "1", "status": status });
            serde_json::from_value::<Episode>(e).unwrap()
        };
        assert_eq!(of("streamed").status, EpisodeStatus::Streamed);
        assert!(!of("streamed").is_ready() && !of("streamed").is_busy());
        assert!(of("completed").is_ready());
    }
}
