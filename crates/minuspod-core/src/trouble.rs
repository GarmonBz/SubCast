//! What went wrong on the server: episodes that could not be processed and podcasts it cannot read.

use std::collections::HashMap;

use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;

use crate::{
    Client, Episode, EpisodeKey, EpisodeStatus, Feed, FeedType, Result, client::json as ask,
    when::local_time,
};

/// So many failed checks in a row are more than a hiccup. The server names the reason from then on.
const STUCK: u64 = 3;
/// The most episodes of one podcast.
const EACH: &str = "100";

#[derive(Debug, Clone, PartialEq)]
pub struct FailedEpisode {
    /// Its `feed_slug` is set.
    pub episode: Episode,
    pub podcast: String,
    /// On the clock of this computer, if the server still knows it.
    pub when: Option<String>,
    /// The server tries it again without being asked.
    pub again: bool,
    /// The same moment as the server gives it.
    pub utc: Option<String>,
}

impl FailedEpisode {
    pub fn key(&self) -> EpisodeKey {
        self.episode.key("")
    }

    pub fn reason(&self) -> &str {
        let why = self.episode.error.as_deref().unwrap_or_default().trim();
        if why.is_empty() {
            "The server gives no reason"
        } else {
            why
        }
    }

    /// What the server does about it, where that is known.
    pub fn outlook(&self) -> Option<&'static str> {
        match self.episode.status {
            EpisodeStatus::PermanentlyFailed => Some("The server has given up"),
            _ if self.again => Some("The server tries again by itself"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StuckFeed {
    pub slug: String,
    pub name: String,
    /// How many checks failed in a row.
    pub times: u64,
    pub why: String,
    pub worked: Option<String>,
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trouble {
    /// Newest first.
    pub episodes: Vec<FailedEpisode>,
    pub feeds: Vec<StuckFeed>,
}

impl Trouble {
    pub fn is_empty(&self) -> bool {
        self.episodes.is_empty() && self.feeds.is_empty()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    #[serde(flatten)]
    feed: Feed,
    #[serde(default)]
    status_counts: Value,
    #[serde(default)]
    consecutive_refresh_failures: Option<u64>,
    #[serde(default)]
    last_refresh_ok_at: Option<String>,
    #[serde(default)]
    next_refresh_at: Option<String>,
}

impl Row {
    fn stuck(&self) -> Option<StuckFeed> {
        let times = self.consecutive_refresh_failures.unwrap_or(0);
        let why = self.feed.last_refresh_error.clone();
        (times >= STUCK || why.is_some()).then(|| StuckFeed {
            slug: self.feed.slug.clone(),
            name: self.feed.name().into(),
            times,
            why: why.unwrap_or_default(),
            worked: self.last_refresh_ok_at.as_deref().and_then(local_time),
            next: self.next_refresh_at.as_deref().and_then(local_time),
        })
    }
}

impl Client {
    pub async fn trouble(&self) -> Result<Trouble> {
        if !self.has_server() {
            return Ok(Trouble::default());
        }
        #[derive(Deserialize)]
        struct Body {
            feeds: Vec<Row>,
        }
        let req = self.request(Method::GET, &["feeds"]);
        let mut rows = ask::<Body>(req.query(&[("sortBy", "title")])).await?.feeds;
        // The recents feed only repeats episodes of the others.
        rows.retain(|r| r.feed.feed_type != FeedType::Recents);
        let feeds = rows.iter().filter_map(Row::stuck).collect();
        let mut episodes = Vec::new();
        for row in &rows {
            for status in ["failed", "permanently_failed"] {
                if row.status_counts[status].as_u64().unwrap_or(0) == 0 {
                    continue;
                }
                for mut episode in self.with_status(&row.feed.slug, status).await? {
                    if episode.is_busy() || !episode.has_failed() {
                        continue;
                    }
                    episode.feed_slug = Some(row.feed.slug.clone());
                    episodes.push(FailedEpisode {
                        episode,
                        podcast: row.feed.name().into(),
                        when: None,
                        again: false,
                        utc: None,
                    });
                }
            }
        }
        if !episodes.is_empty() {
            // Both only add to it, and older servers may not have them.
            let retried = self.retried().await.unwrap_or_default();
            let ended = self.ended().await.unwrap_or_default();
            for e in &mut episodes {
                let key = e.key();
                let retry = retried.get(&key);
                e.again = retry.is_some() && e.episode.status == EpisodeStatus::Failed;
                e.utc = retry.or(ended.get(&key)).cloned();
                e.when = e.utc.as_deref().and_then(local_time);
            }
            episodes.sort_by(|a, b| b.utc.cmp(&a.utc));
        }
        Ok(Trouble { episodes, feeds })
    }

    async fn with_status(&self, slug: &str, status: &str) -> Result<Vec<Episode>> {
        #[derive(Deserialize)]
        struct Body {
            episodes: Vec<Episode>,
        }
        let req = self.request(Method::GET, &["feeds", slug, "episodes"]);
        let req = req.query(&[("status", status), ("limit", EACH)]);
        Ok(ask::<Body>(req).await?.episodes)
    }

    /// The failed episodes that are still in the server's queue, and when they failed. It takes
    /// them out when it stops trying.
    async fn retried(&self) -> Result<HashMap<EpisodeKey, String>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Item {
            podcast_slug: String,
            episode_id: String,
            status: String,
            // Servers that do not list by state leave it out.
            #[serde(default)]
            updated_at: Option<String>,
        }
        #[derive(Deserialize)]
        struct Body {
            items: Vec<Item>,
        }
        let req = self.request(Method::GET, &["system", "queue"]);
        let req = req.query(&[("state", "failed"), ("limit", "1000")]);
        let items = ask::<Body>(req).await?.items.into_iter();
        Ok(items
            .filter(|i| i.status == "failed")
            .filter_map(|i| Some((key(i.podcast_slug, i.episode_id), i.updated_at?)))
            .collect())
    }

    /// When the latest failed runs ended.
    async fn ended(&self) -> Result<HashMap<EpisodeKey, String>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Run {
            podcast_slug: String,
            episode_id: String,
            processed_at: String,
        }
        #[derive(Deserialize)]
        struct Body {
            history: Vec<Run>,
        }
        let req = self.request(Method::GET, &["history"]);
        let req = req.query(&[("status", "failed"), ("limit", "100")]);
        let mut all = HashMap::new();
        // Newest first, and the last run counts.
        for r in ask::<Body>(req).await?.history {
            all.entry(key(r.podcast_slug, r.episode_id))
                .or_insert(r.processed_at);
        }
        Ok(all)
    }
}

fn key(slug: String, episode_id: String) -> EpisodeKey {
    EpisodeKey { slug, episode_id }
}
