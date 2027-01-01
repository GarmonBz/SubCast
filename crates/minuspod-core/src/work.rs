//! What the server can be told to do: cut an episode again, look for new episodes, change the order
//! of what waits, and take note of an ad that it missed.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use crate::{
    Client, Cut, EpisodeKey, Error, Job, ProcessingStatus, Result, Segment, client::json as ask,
    client::send,
};

/// Looking at every feed takes the server a while, and it answers only when it is done.
const ALL_FEEDS: Duration = Duration::from_secs(600);
/// The server takes priorities from minus to plus this.
const TOP: i64 = 1000;
/// The most it lists at once.
const LINE: &str = "1000";
/// The server learns from the words of an ad, and wants at least this many letters.
const LEAST_WORDS: usize = 50;
/// How much is taken for the ad at first, in seconds.
const GUESS: f64 = 30.0;

/// How to go over an episode again, from the quickest to the most thorough.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Redo {
    /// Only cuts the original again, along the ads that are known.
    Recut,
    /// Looks for ads again in the transcript that is there.
    Detect,
    /// Fetches it anew: transcript, ads and cuts.
    Again,
    /// The same, without what the server learned from earlier ads.
    Fresh,
}

impl Redo {
    pub const ALL: [Self; 4] = [Self::Recut, Self::Detect, Self::Again, Self::Fresh];

    fn name(self) -> &'static str {
        match self {
            Self::Recut => "recut",
            Self::Detect => "llm",
            Self::Again => "reprocess",
            Self::Fresh => "full",
        }
    }
}

/// What came of looking for new episodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Checked {
    pub new: u64,
    /// How many podcasts could not be read.
    pub failed: u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Outcome {
    success: bool,
    status: String,
    new_episodes: u64,
}

impl Client {
    pub async fn redo(&self, key: &EpisodeKey, how: Redo) -> Result<()> {
        let path = ["episodes", &key.slug, &key.episode_id, "reprocess"];
        // The server refuses the call without a JSON body.
        let req = self.request(Method::POST, &path);
        ask::<serde_json::Value>(req.json(&json!({ "mode": how.name() }))).await?;
        Ok(())
    }

    /// Has the server look for new episodes of one podcast.
    pub async fn check_feed(&self, slug: &str) -> Result<Checked> {
        if let Some(own) = self.own() {
            return own.check(&self.http, Some(slug), Duration::ZERO).await;
        }
        #[derive(Deserialize)]
        struct Body {
            #[serde(default)]
            outcome: Outcome,
        }
        let req = self.patient()?;
        let req = req.request(Method::POST, &["feeds", slug, "refresh"]);
        let req = req.json(&json!({}));
        let body: Body = send(req.timeout(ALL_FEEDS)).await?.json().await?;
        Ok(Checked {
            new: body.outcome.new_episodes,
            failed: 0,
        })
    }

    /// The same for all of them.
    pub async fn check_feeds(&self) -> Result<Checked> {
        if let Some(own) = self.own() {
            return own.check(&self.http, None, Duration::ZERO).await;
        }
        #[derive(Deserialize)]
        struct Body {
            #[serde(default)]
            outcomes: HashMap<String, Outcome>,
        }
        let req = self
            .patient()?
            .request(Method::POST, &["feeds", "refresh"])
            .json(&json!({}));
        let body: Body = send(req.timeout(ALL_FEEDS)).await?.json().await?;
        let all = body.outcomes.values();
        Ok(Checked {
            new: all.clone().map(|o| o.new_episodes).sum(),
            // A feed that is left alone for a while after an error is no new one.
            failed: all
                .filter(|o| !o.success && o.status != "parse_backoff")
                .count() as u64,
        })
    }

    /// Without a server the app has to look for new episodes itself, so call this now and then. It
    /// asks only for feeds that were last looked at longer ago than `age`. A server does all that
    /// on its own, so with one this does nothing.
    pub async fn check_when_due(&self, age: Duration) -> Result<Checked> {
        match self.own() {
            Some(own) => own.check(&self.http, None, age).await,
            None => Ok(Checked::default()),
        }
    }

    /// What the server does, with all that waits in the order it is taken. Plain `status` names
    /// only some of those, and it can miss an episode that is being processed, which the server's own
    /// list still has. So whatever shows the work uses this.
    pub async fn status_in_order(&self) -> Result<ProcessingStatus> {
        if !self.has_server() {
            return self.status().await;
        }
        let mut status = match self.rested_status().await {
            Err(e @ Error::RateLimited { .. }) => {
                return self.status_from_line().await.map_err(|_| e);
            }
            status => status?,
        };
        if let Ok((running, waiting)) = self.at_work().await {
            for job in running {
                if status.job(&job.key()).is_none() {
                    status.jobs.push(job);
                }
            }
            if status.queue_length > 0 {
                status.queued_episodes = waiting;
            }
        }
        Ok(status)
    }

    /// Does not ask again while the server refuses. It allows 1000 questions an hour for all at one
    /// address, and its own web page alone asks every two seconds.
    async fn rested_status(&self) -> Result<ProcessingStatus> {
        let now = Instant::now();
        let until = *self.status_rests.lock().unwrap();
        if let Some(left) = until.and_then(|t| t.checked_duration_since(now)) {
            let retry_after_secs = Some(left.as_secs().max(1));
            return Err(Error::RateLimited { retry_after_secs });
        }
        let status = self.status().await;
        if let Err(Error::RateLimited { retry_after_secs }) = &status {
            let wait = Duration::from_secs(retry_after_secs.unwrap_or(60).min(3600));
            *self.status_rests.lock().unwrap() = Some(now + wait);
        }
        status
    }

    /// The same from the list of jobs, which the server counts apart. It lacks the facts about the
    /// server, and how far each job is has to be asked one by one.
    async fn status_from_line(&self) -> Result<ProcessingStatus> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Far {
            progress: Option<f32>,
            stage_detail: Option<crate::model::StageDetail>,
        }
        let (mut jobs, queued_episodes) = self.at_work().await?;
        for job in jobs.iter_mut().take(4) {
            let path = ["feeds", &job.slug, "episodes", &job.episode_id, "progress"];
            // Servers before 2.107 do not know this.
            if let Ok(far) = ask::<Far>(self.request(Method::GET, &path)).await {
                job.progress = far.progress.unwrap_or_default();
                job.stage_detail = far.stage_detail;
            }
        }
        Ok(ProcessingStatus {
            queue_length: queued_episodes.len() as u64,
            jobs,
            queued_episodes,
            ..Default::default()
        })
    }

    async fn line(&self) -> Result<Vec<Job>> {
        Ok(self.at_work().await?.1)
    }

    /// What is processed now, and what waits.
    async fn at_work(&self) -> Result<(Vec<Job>, Vec<Job>)> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Row {
            slug: String,
            episode_id: String,
            #[serde(default)]
            title: Option<String>,
            #[serde(default)]
            podcast: Option<String>,
            #[serde(default)]
            stage: Option<String>,
            #[serde(default)]
            priority: Option<i64>,
            #[serde(default)]
            queued_at: Option<String>,
            #[serde(default)]
            started_at: Option<String>,
            #[serde(default)]
            admission: serde_json::Value,
        }
        let req = self.request(Method::GET, &["episodes", "processing"]);
        let rows: Vec<Row> = ask(req.query(&[("limit", LINE)])).await?;
        let (waiting, running): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .partition(|r| r.stage.as_deref() == Some("queued"));
        let job = |r: Row| Job {
            slug: r.slug,
            episode_id: r.episode_id,
            title: r.title.unwrap_or_default(),
            podcast_name: r.podcast.unwrap_or_default(),
            // Of one that waits it says only that.
            stage: r.stage.filter(|s| s != "queued").unwrap_or_default(),
            priority: r.priority,
            started_at: r.started_at.as_deref().and_then(crate::when::seconds),
            queued_at: r.queued_at.as_deref().and_then(crate::when::seconds),
            held: crate::progress::held(&r.admission),
            ..Default::default()
        };
        let jobs = |rows: Vec<Row>| rows.into_iter().map(job).collect();
        Ok((jobs(running), jobs(waiting)))
    }

    /// Puts a waiting episode before or behind all the others.
    pub async fn move_in_line(&self, key: &EpisodeKey, first: bool) -> Result<()> {
        // Asked again, as the line may have changed since it was shown.
        let line = self.line().await?;
        let others = line.iter().filter(|j| j.key() != *key);
        let others = others.filter_map(|j| j.priority);
        let to = if first {
            others.max().map(|p| p + 1)
        } else {
            others.min().map(|p| p - 1)
        };
        // Alone it is first and last already.
        let Some(to) = to else { return Ok(()) };
        let path = [
            "feeds",
            &key.slug,
            "episodes",
            &key.episode_id,
            "queue-priority",
        ];
        let body = json!({ "priority": to.clamp(-TOP, TOP) });
        ask::<serde_json::Value>(self.request(Method::POST, &path).json(&body)).await?;
        Ok(())
    }

    /// Where in the original an ad may be that was heard at `position` of the cut audio. It is a
    /// first guess for the listener to put right.
    pub async fn missed(&self, key: &EpisodeKey, position: f64) -> Result<Cut> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            #[serde(default)]
            title: Option<String>,
            #[serde(default)]
            has_original_audio: bool,
            #[serde(default)]
            original_duration: Option<f64>,
        }
        let path = ["feeds", &key.slug, "episodes", &key.episode_id];
        let about: Body = ask(self.request(Method::GET, &path)).await?;
        let after = self.final_words(key).await;
        let before = self.original_words(key).await.map_err(|e| match e {
            Error::NotFound(_) => Error::NoWords,
            other => other,
        })?;
        let after = after.unwrap_or_default();
        let at = in_original(position, &after, &before);
        let begins = before.iter().find(|s| s.start <= at && at < s.end);
        let start = begins.map_or(at, |s| s.start);
        let duration = about.original_duration.filter(|d| *d > 0.0);
        let end = (start + GUESS).min(duration.unwrap_or(f64::MAX));
        Ok(Cut {
            key: key.clone(),
            title: about.title.unwrap_or_default(),
            podcast: String::new(),
            start: start.min(end - 1.0).max(0.0),
            end,
            duration,
            sponsor: String::new(),
            reason: String::new(),
            held: String::new(),
            confidence: None,
            decided: None,
            original: about.has_original_audio,
            settled: false,
            pattern: None,
        })
    }

    /// What is said in the finished version.
    pub(crate) async fn final_words(&self, key: &EpisodeKey) -> Result<Vec<Segment>> {
        #[derive(Deserialize)]
        struct Words {
            segments: Vec<Segment>,
        }
        let path = [
            "feeds",
            &key.slug,
            "episodes",
            &key.episode_id,
            "final-segments",
        ];
        Ok(ask::<Words>(self.request(Method::GET, &path))
            .await?
            .segments)
    }

    /// Tells the server of an ad that it missed. The audio changes once the episode is cut again.
    pub async fn mark_ad(&self, key: &EpisodeKey, ends: (f64, f64), sponsor: &str) -> Result<()> {
        let said = said_between(&self.original_words(key).await?, ends)?;
        self.tell_ad(key, ends, sponsor, &said).await
    }

    pub(crate) async fn tell_ad(
        &self,
        key: &EpisodeKey,
        ends: (f64, f64),
        sponsor: &str,
        said: &str,
    ) -> Result<()> {
        let path = ["episodes", &key.slug, &key.episode_id, "corrections"];
        let body = json!({
            "type": "create",
            "start": ends.0,
            "end": ends.1,
            "sponsor": sponsor.trim(),
            "text_template": said,
        });
        ask::<serde_json::Value>(self.request(Method::POST, &path).json(&body)).await?;
        Ok(())
    }
}

/// Finds a time of the cut audio in the original by following what is said in both.
pub(crate) fn in_original(position: f64, after: &[Segment], before: &[Segment]) -> f64 {
    let same = |a: &Segment, b: &Segment| a.text.trim() == b.text.trim();
    // How much was cut up to here, and the next words of the original to compare.
    let (mut gone, mut next) = (0.0, 0);
    for a in after.iter().take_while(|a| a.start <= position) {
        let rest = before.iter().enumerate().skip(next);
        let mut same = rest.filter(|(_, b)| same(a, b));
        // Short words come often. They count only where they are expected.
        let long = a.text.trim().chars().count() >= 12;
        let found = same.find(|(_, b)| long || (b.start - a.start - gone).abs() < 1.0);
        if let Some((i, b)) = found {
            (gone, next) = (b.start - a.start, i + 1);
        }
    }
    (position + gone).max(0.0)
}

/// The words that lie in this stretch for the most part, if the server can learn from them.
pub(crate) fn said_between(all: &[Segment], (start, end): (f64, f64)) -> Result<String> {
    let inside = all.iter().filter(|s| {
        let shared = s.end.min(end) - s.start.max(start);
        shared > (s.end - s.start).min(end - start) / 2.0
    });
    let words: Vec<_> = inside.map(|s| s.text.trim()).collect();
    let said = words.join(" ");
    if said.chars().count() < LEAST_WORDS {
        return Err(Error::TooShort);
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(all: &[(f64, f64, &str)]) -> Vec<Segment> {
        let one = |&(start, end, text): &(f64, f64, &str)| Segment {
            start,
            end,
            text: text.into(),
        };
        all.iter().map(one).collect()
    }

    #[test]
    fn times_are_found_again_in_the_original() {
        let before = said(&[
            (0.0, 5.0, "Welcome to the show, everyone."),
            (5.0, 6.0, "Yeah."),
            (6.0, 36.0, "This is brought to you by Acme."),
            (36.0, 37.0, "Yeah."),
            (37.0, 45.0, "So, where were we just now?"),
            (45.0, 60.0, "And now a word from Boltbox."),
            (60.0, 70.0, "That brings us to the end."),
        ]);
        let after = said(&[
            (0.0, 5.0, "Welcome to the show, everyone."),
            (5.0, 6.0, "Yeah."),
            (6.0, 7.0, "Yeah."),
            (7.0, 15.0, "So, where were we just now?"),
            (15.0, 30.0, "And now a word from Boltbox."),
        ]);
        assert_eq!(in_original(2.0, &after, &before), 2.0);
        assert_eq!(in_original(8.0, &after, &before), 38.0);
        assert_eq!(in_original(17.5, &after, &before), 47.5);
        // Without words there is only the time itself.
        assert_eq!(in_original(17.5, &[], &before), 17.5);
    }

    #[test]
    fn only_the_words_of_the_ad_are_sent() {
        let ad = "An ad for the finest rope there is, so do not wait.";
        let all = said(&[
            (0.0, 10.0, "before"),
            (10.0, 20.0, ad),
            (20.0, 30.0, "after"),
        ]);
        assert_eq!(said_between(&all, (9.0, 21.0)).unwrap(), ad);
        assert_eq!(said_between(&all, (12.0, 14.0)).unwrap(), ad);
        let both = format!("before {ad}");
        assert_eq!(said_between(&all, (4.0, 21.0)).unwrap(), both);
        assert_eq!(said_between(&all, (0.0, 9.0)), Err(Error::TooShort));
    }
}
