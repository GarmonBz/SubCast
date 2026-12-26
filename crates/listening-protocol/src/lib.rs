//! `POST /api/v1/listening/sync`, described in `docs/listening-sync.md`. The SubCast sync service
//! and the proposed MinusPod endpoint both speak it.

use serde::{Deserialize, Serialize};

pub const PATH: &[&str] = &["listening", "sync"];
/// The most episodes in one request or answer, and in an Up next list. Also the most `Heard`.
pub const LIMIT: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    /// The device's clock, in milliseconds since 1970. It lets the server allow for a wrong one.
    pub now: i64,
    /// The cursor from the last answer, or 0 for everything.
    pub since: i64,
    pub episodes: Vec<Progress>,
    pub up_next: Option<UpNext>,
    /// None from a device that does not count.
    pub heard: Option<HeardPart>,
    /// None from a device that only shares progress.
    pub things: Option<ThingsPart>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// Names the server's collection. If it changes, cursors from before mean nothing.
    pub library: String,
    pub cursor: i64,
    /// Whether to ask again at once with the new cursor.
    pub more: bool,
    pub now: i64,
    pub episodes: Vec<Progress>,
    /// None if it has not changed since.
    #[serde(default)]
    pub up_next: Option<UpNext>,
    /// None from a server that does not keep statistics.
    #[serde(default)]
    pub heard: Option<HeardPart>,
    /// None from a server that does not keep them.
    #[serde(default)]
    pub things: Option<ThingsPart>,
}

/// Whatever else devices share, such as stars and playlists. The server does not look into them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThingsPart {
    /// In a request the cursor from the last answer, or 0 for everything.
    pub cursor: i64,
    pub items: Vec<Thing>,
}

/// The most bytes of one value, and about the most in one request or answer.
pub const THING_BYTES: usize = 512 * 1024;
pub const THINGS_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thing {
    /// For example `star` or `playlist`.
    pub kind: String,
    pub id: String,
    /// None if it was deleted.
    #[serde(default)]
    pub value: Option<serde_json::Value>,
    /// Up to 2 for something from before the device shared anything: it only counts where there is
    /// nothing yet.
    pub changed_at: i64,
}

/// Statistics on their way. They have a cursor of their own, because older apps and servers know
/// nothing of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeardPart {
    /// In a request the cursor from the last answer, or 0 for everything.
    pub cursor: i64,
    pub days: Vec<Heard>,
}

/// What one device played of one podcast on one day, in seconds. Only that device adds to it, so the
/// numbers never go down, and the total is the sum over all devices.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    /// A random name.
    pub device: String,
    /// Like 2026-12-25, by the device's clock.
    pub day: String,
    pub slug: String,
    pub listened: f64,
    /// Saved by playing faster.
    #[serde(default)]
    pub faster: f64,
    /// Saved by shortening pauses.
    #[serde(default)]
    pub trimmed: f64,
    #[serde(default)]
    pub skipped: f64,
    /// Saved by the ads that the server cut.
    #[serde(default)]
    pub ads: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub slug: String,
    pub episode_id: String,
    /// In seconds.
    pub position: f64,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub finished: bool,
    pub changed_at: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub podcast: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpNext {
    pub changed_at: i64,
    pub episodes: Vec<Queued>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    pub slug: String,
    pub episode_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub podcast: String,
    #[serde(default)]
    pub duration: Option<f64>,
}
