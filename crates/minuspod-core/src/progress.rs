//! What the server tells about its work, in words that both apps show.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Job, ProcessingStatus, local_time, store::now_ms};

/// One line that the server tells, such as about its queue or an episode.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fact {
    pub name: String,
    pub text: String,
    /// Something is wrong or waits because of it.
    pub warns: bool,
}

impl Job {
    /// What is done right now, for a list: `pass2:detecting:17/17` is Detecting ads.
    pub fn stage_name(&self) -> String {
        parts(&self.stage).1
    }

    /// The same in full: Pass 2: Detecting ads (17/17).
    pub fn stage_text(&self) -> String {
        let (pass, name, step) = parts(&self.stage);
        let pass = pass.map_or(String::new(), |n| format!("Pass {n}: "));
        let step = step.map_or(String::new(), |s| format!(" ({s})"));
        format!("{pass}{name}{step}")
    }

    /// How far it is within the stage, for example 14.9 of 45.1 min.
    pub fn stage_progress(&self) -> Option<String> {
        let d = self.stage_detail.as_ref().filter(|d| d.total > 0.0)?;
        let done = d.processed.clamp(0.0, d.total);
        Some(if d.unit == "seconds" {
            format!("{:.1} of {:.1} min", done / 60.0, d.total / 60.0)
        } else {
            format!("{done:.0} of {:.0} {}", d.total, d.unit)
        })
    }

    /// When it was started or queued, and how long ago that is.
    pub fn times(&self) -> Option<String> {
        if let Some(at) = self.started_at {
            let took = self.elapsed.unwrap_or_else(|| ago(at));
            return Some(format!("Started {}, {} so far", clock(at), spent(took)));
        }
        let at = self.queued_at?;
        Some(format!("Queued {}, {} ago", clock(at), spent(ago(at))))
    }
}

/// The pass, what is done, and which step of it.
fn parts(stage: &str) -> (Option<&str>, String, Option<&str>) {
    let (pass, rest) = match stage.split_once(':') {
        Some((p, rest)) if p.starts_with("pass") => (Some(&p[4..]), rest),
        _ => (None, stage),
    };
    let (name, step) = match rest.split_once(':') {
        Some((name, step)) => (name, Some(step)),
        None => (rest, None),
    };
    let name = match name {
        "" => "Processing".into(),
        "detecting" => "Detecting ads".into(),
        "analyzing" => "Analyzing audio".into(),
        "processing" => "Processing audio".into(),
        "reviewing" => "Reviewing detections".into(),
        "transcript_diff" => "Comparing transcripts".into(),
        other => words(other),
    };
    (pass, name, step)
}

/// `outside_schedule` becomes Outside schedule.
pub(crate) fn words(raw: &str) -> String {
    let mut chars = raw.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect::<String>().replace('_', " ")
}

/// Why an episode does not start, from what the server says about it.
pub(crate) fn held(admission: &Value) -> Option<String> {
    if admission["blocked"] != true {
        return None;
    }
    let mut text = match admission["reason"].as_str() {
        Some("outside_schedule") => "Outside the processing schedule".into(),
        Some(reason) => words(reason),
        None => "On hold".into(),
    };
    if let Some(phase) = admission["phase"].as_str() {
        text += &format!(", for {}", phase.replace('_', " "));
    }
    if let Some(slot) = admission["slot"].as_str() {
        text += &format!(", {slot} account");
    }
    if let Some(at) = time(&admission["resumesAt"]) {
        text += &format!(". Goes on {at}");
    }
    Some(text)
}

impl ProcessingStatus {
    /// Everything else the server says about its queue. Older servers say less.
    pub fn facts(&self) -> Vec<Fact> {
        let mut all = Vec::new();
        let mut add = |name: &str, text: String, warns| {
            all.push(Fact {
                name: name.into(),
                text,
                warns,
            });
        };
        let get = |name: &str| self.rest.get(name).unwrap_or(&Value::Null);
        if get("processingPaused") == true {
            add("New jobs", "Paused".into(), true);
        }
        add("Waiting", episodes(self.queue_length), false);

        let schedule = get("processingSchedule");
        if schedule["enabled"] == true {
            let open = schedule["open"] == true;
            let until = time(&schedule["nextChangeAt"]).map(|t| format!(" until {t}"));
            let word = if open { "Open" } else { "Closed" };
            add(
                "Schedule",
                word.to_owned() + &until.unwrap_or_default(),
                !open,
            );
        }

        let hold = get("hold");
        if hold["queuePaused"] == true {
            add("Rate limit", span(hold), true);
        }
        for s in list(&hold["offlineServices"]) {
            let reached = match s["reachable"].as_bool() {
                Some(true) => ", can be reached",
                Some(false) => ", cannot be reached",
                None => "",
            };
            let mut text = episodes(s["held"].as_u64().unwrap_or_default());
            text += " waiting";
            text += reached;
            if let Some(at) = time(&s["checkedAt"]) {
                text += &format!(", checked {at}");
            }
            for w in list(&s["waiting"]) {
                text += &format!("\n{}", w["title"].as_str().unwrap_or("Unknown"));
                if let Some(state) = w["state"].as_str() {
                    text += &format!(": {}", words(state).to_lowercase());
                }
                if let Some(n) = w["attempts"].as_u64().filter(|n| *n > 0) {
                    text += &format!(", tried {n}×");
                }
                if let Some(at) = time(&w["nextCheckAt"]) {
                    text += &format!(", next {at}");
                }
            }
            add(&service(&s["service"]), text, s["held"] != 0);
        }
        if get("patternServer").is_object() {
            add("Pattern server", span(get("patternServer")), false);
        }

        let whisper = get("whisper");
        if whisper["enabled"] == true {
            let n = |v: &Value| v.as_u64().unwrap_or_default();
            let mut text = format!(
                "{} of {} in use, {} of at most {}",
                n(&whisper["inFlight"]),
                n(&whisper["capacity"]),
                episodes(n(&whisper["transcribingEpisodes"])),
                n(&whisper["maxEpisodes"]["effective"]),
            );
            if let Some(backend) = whisper["backend"].as_str().filter(|b| !b.is_empty()) {
                text += &format!(", {backend}");
            }
            if whisper["active"] == false {
                text += ", not active";
                if let Some(why) = whisper["inactiveReason"].as_str() {
                    text += &format!(": {}", words(why).to_lowercase());
                }
            }
            add("Transcription", text, false);
        }

        for name in list(&get("failover")["active"]).filter_map(Value::as_str) {
            let target = &get("failover")["targets"][name];
            let mut text = format!("Standby in use for {}", name.replace('_', " "));
            if let Some(source) = target["source"].as_str() {
                text += &format!(", {}", words(source).to_lowercase());
            }
            if let Some(at) = time(&target["since"]) {
                text += &format!(", since {at}");
            }
            add("Standby", text, false);
        }

        for r in list(get("feedRefreshes")) {
            let mut text = r["podcastName"].as_str().unwrap_or("Unknown").to_owned();
            if let Some(n) = r["newEpisodes"].as_u64().filter(|n| *n > 0) {
                text += &format!(", {n} new");
            }
            if let Some(at) = r["startedAt"].as_f64() {
                text += &format!(", since {}", clock(at));
            }
            add("Checking feed", text, false);
        }
        if let Some(at) = get("lastUpdated").as_f64() {
            add("Last change", clock(at), false);
        }
        all
    }
}

pub(crate) fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn service(v: &Value) -> String {
    match v.as_str() {
        Some("llm") => "Language model".into(),
        Some("whisper") => "Speech to text".into(),
        Some("sponsorblock") => "SponsorBlock".into(),
        other => words(other.unwrap_or("service")),
    }
}

/// From when to when something is on hold.
fn span(v: &Value) -> String {
    let mut text = "On hold".to_owned();
    if let Some(at) = time(&v["holdSince"]) {
        text += &format!(" since {at}");
    }
    if let Some(at) = time(&v["holdUntil"]) {
        text += &format!(" until {at}");
    }
    text
}

pub(crate) fn time(v: &Value) -> Option<String> {
    v.as_str().and_then(local_time)
}

pub(crate) fn episodes(n: u64) -> String {
    format!("{n} episode{}", if n == 1 { "" } else { "s" })
}

fn ago(at: f64) -> f64 {
    now_ms() as f64 / 1000.0 - at
}

/// Seconds since 1970 as a time on the clock here.
fn clock(at: f64) -> String {
    crate::when::local_time_of(at).unwrap_or_default()
}

/// 508.0 becomes 8 min 28 s.
pub(crate) fn spent(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60) {
        (0, 0, 0, s) => format!("{s} s"),
        (0, 0, m, s) => format!("{m} min {s} s"),
        (0, h, m, _) => format!("{h} h {m} min"),
        (d, h, ..) => format!("{d} d {h} h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stages_are_told_in_words() {
        let job = |stage: &str| -> Job {
            let detail = json!({ "processed": 894, "total": 2706, "unit": "seconds" });
            let job = json!({ "slug": "a", "episodeId": "1", "stage": stage,
                "stageDetail": detail, "startedAt": 1_798_000_000.5, "elapsed": 508.2 });
            serde_json::from_value(job).unwrap()
        };
        let texts = [
            ("pass2:detecting:17/17", "Pass 2: Detecting ads (17/17)"),
            ("detecting:2/5", "Detecting ads (2/5)"),
            ("pass1:transcribing", "Pass 1: Transcribing"),
            ("downloading", "Downloading"),
            ("", "Processing"),
        ];
        for (raw, text) in texts {
            assert_eq!(job(raw).stage_text(), text);
        }
        let job = job("pass2:detecting:17/17");
        assert_eq!(job.stage_name(), "Detecting ads");
        assert_eq!(job.stage_progress().as_deref(), Some("14.9 of 45.1 min"));
        assert!(job.times().unwrap().ends_with(", 8 min 28 s so far"));
    }

    #[test]
    fn the_queue_tells_what_holds_it() {
        let status = json!({
            "jobs": [], "queueLength": 2, "queuedEpisodes": [{ "slug": "a", "episodeId": "1", "queuedAt": 1_798_000_000.5 }],
            "processingPaused": true,
            "processingSchedule": { "enabled": true, "open": false, "nextChangeAt": "2026-12-26T22:00:00Z" },
            "hold": { "queuePaused": true, "holdUntil": "2026-12-26T22:00:00Z", "holdSince": null, "offlineHeld": 1,
                "offlineServices": [{ "service": "llm", "held": 1, "reachable": false, "checkedAt": null }] },
            "patternServer": null,
            "whisper": { "enabled": true, "backend": "local", "active": true, "inactiveReason": null, "capacity": 4,
                "inFlight": 1, "transcribingEpisodes": 1, "maxEpisodes": { "configured": 2, "effective": 2 } },
            "failover": { "active": ["llm"], "targets": { "llm": { "active": true, "source": "manual", "since": null } } },
            "feedRefreshes": [{ "slug": "a", "podcastName": "Night Freight", "newEpisodes": 2, "startedAt": 1_798_000_000.0 }],
        });
        let status: ProcessingStatus = serde_json::from_value(status).unwrap();
        assert!(
            status.queued_episodes[0]
                .times()
                .unwrap()
                .starts_with("Queued ")
        );
        let facts = status.facts();
        let of = |name: &str| facts.iter().find(|f| f.name == name).unwrap();
        assert!(of("New jobs").warns && of("Schedule").warns && of("Rate limit").warns);
        assert!(of("Schedule").text.starts_with("Closed until 2026-12-"));
        assert_eq!(
            of("Language model").text,
            "1 episode waiting, cannot be reached"
        );
        assert_eq!(
            of("Transcription").text,
            "1 of 4 in use, 1 episode of at most 2, local"
        );
        assert_eq!(of("Standby").text, "Standby in use for llm, manual");
        assert!(of("Checking feed").text.starts_with("Night Freight, 2 new"));
        // An older server says nothing of this.
        let old = json!({ "jobs": [], "queueLength": 0, "queuedEpisodes": [] });
        let old: ProcessingStatus = serde_json::from_value(old).unwrap();
        assert_eq!(old.facts().len(), 1);

        let admission = json!({ "blocked": true, "phase": "detection", "slot": "primary", "reason": "rate_limited", "resumesAt": null });
        let text = "Rate limited, for detection, primary account";
        assert_eq!(held(&admission).as_deref(), Some(text));
        assert_eq!(held(&json!({ "blocked": false })), None);
        assert_eq!(held(&Value::Null), None);
    }
}
