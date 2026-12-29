//! What the server does by itself every now and then, and when it did so last.

use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;

use crate::{Client, Result, client::json as ask, progress::words, when::local_time};

/// The server's names, and the same in plain words. New ones show as the server has them.
const NAMES: [(&str, &str, &str); 15] = [
    (
        "stuck_processing_reset",
        "Free stuck episodes",
        "After a crash, some are left as if they were being processed",
    ),
    (
        "failed_queue_retry",
        "Try failed episodes again",
        "Only those the server has not given up on",
    ),
    (
        "queue_hygiene",
        "Tidy the queue",
        "Takes out what is done or too old",
    ),
    (
        "requested_delete_sweep",
        "Finish deleting",
        "Episodes that were busy when they were deleted",
    ),
    (
        "orphan_directory_sweep",
        "Remove leftover folders",
        "Those of podcasts that are gone",
    ),
    (
        "offline_queue",
        "Wait for services",
        "Goes on with episodes once a service answers again",
    ),
    (
        "rate_limit_hold",
        "Wait for the AI provider",
        "Goes on once its rate limit is over",
    ),
    (
        "sponsorblock_watch",
        "Watch SponsorBlock",
        "Looks for new ad marks of YouTube videos",
    ),
    (
        "youtube_metadata_backfill",
        "Fill in YouTube details",
        "Missing descriptions and dates",
    ),
    (
        "community_outbox_drain",
        "Send shared ad patterns",
        "Your suggestions and votes for the community",
    ),
    (
        "geo_lookup",
        "Look up places",
        "Where recent downloads came from",
    ),
    (
        "deferred_upgrade_steps",
        "Finish updates",
        "Steps that were left open at the start",
    ),
    (
        "stream_settle",
        "Finish early listening",
        "Processes episodes fully that nobody listens to any more",
    ),
    (
        "stream_file_sweep",
        "Remove old previews",
        "Files from playing before processing was done",
    ),
    (
        "reviewer_calibration",
        "Test the review model",
        "Asks your AI model about known cases, which can cost money",
    ),
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chore {
    /// What the server calls it.
    pub id: String,
    pub name: String,
    pub about: String,
    /// Whether it can be started by hand.
    pub can_start: bool,
    /// Asked for, but not run yet.
    pub waits: bool,
    /// On the clock of this computer. None if it has not run yet.
    pub when: Option<String>,
    pub failed: bool,
    pub detail: Option<String>,
    /// The time of the last run as the server gives it.
    pub utc: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    triggerable: Option<bool>,
    #[serde(default)]
    last_run_at: Option<String>,
    #[serde(default)]
    last_ok: Option<bool>,
    #[serde(default)]
    last_detail: Option<String>,
    #[serde(default)]
    requested_at: Option<String>,
}

impl From<Row> for Chore {
    fn from(r: Row) -> Self {
        let known = NAMES.iter().find(|n| n.0 == r.name);
        Self {
            name: known.map_or_else(|| words(&r.name), |n| n.1.into()),
            about: known.map_or_else(|| r.description.unwrap_or_default(), |n| n.2.into()),
            id: r.name,
            can_start: r.triggerable == Some(true),
            waits: r.requested_at.is_some(),
            when: r.last_run_at.as_deref().and_then(local_time),
            failed: r.last_ok == Some(false),
            detail: r.last_detail.filter(|d| !d.trim().is_empty()),
            utc: r.last_run_at,
        }
    }
}

impl Client {
    /// Those that can be started come first. Servers before 2.107 have no such list.
    pub async fn chores(&self) -> Result<Vec<Chore>> {
        #[derive(Deserialize)]
        struct Body {
            jobs: Vec<Row>,
        }
        let req = self.request(Method::GET, &["system", "jobs"]);
        let mut all: Vec<Chore> = ask::<Body>(req)
            .await?
            .jobs
            .into_iter()
            .map(Chore::from)
            .collect();
        all.sort_by_key(|c| !c.can_start);
        Ok(all)
    }

    /// The server starts it within moments, and says nothing when it is done.
    pub async fn start_chore(&self, id: &str) -> Result<()> {
        let req = self.request(Method::POST, &["system", "jobs", id, "run"]);
        ask::<Value>(req).await?;
        Ok(())
    }
}
