//! What the server tells about one episode or podcast besides what the publisher says, in words
//! that both apps show. Older servers tell less, and then there are fewer lines.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::{
    Fact,
    progress::{episodes, list, spent, time, words},
};

/// One time that the server went over an episode.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    pub number: u32,
    /// Tells it apart from another run with the same number, as a stream and the full run after it
    /// have. Older servers do not give it.
    pub id: Option<u64>,
    /// When it was, and how it ended.
    pub title: String,
    pub failed: bool,
    pub facts: Vec<Fact>,
    pub has_log: bool,
}

/// Something in the original that the server took for an ad.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// In seconds of the original.
    pub start: f64,
    pub end: f64,
    /// What became of it, such as Cut out.
    pub fate: String,
    pub cut: bool,
    /// What it is and why the server thinks so.
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct RunLog {
    pub lines: Vec<LogLine>,
    /// The server left out a part because it got too long.
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct LogLine {
    #[serde(rename = "ts", deserialize_with = "clock")]
    pub time: String,
    #[serde(deserialize_with = "or_empty")]
    pub level: String,
    #[serde(rename = "msg", deserialize_with = "or_empty")]
    pub text: String,
}

impl LogLine {
    pub fn is_problem(&self) -> bool {
        matches!(
            self.level.to_lowercase().as_str(),
            "warning" | "error" | "critical"
        )
    }
}

fn or_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

fn clock<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let raw = or_empty(d)?;
    Ok(crate::local_time(&raw).unwrap_or(raw))
}

/// Collects lines, and leaves out those with nothing to say.
#[derive(Default)]
struct Facts(Vec<Fact>);

impl Facts {
    fn add(&mut self, name: &str, text: impl Into<String>) {
        self.push(name, text.into(), false);
    }

    fn warn(&mut self, name: &str, text: impl Into<String>) {
        self.push(name, text.into(), true);
    }

    fn push(&mut self, name: &str, text: String, warns: bool) {
        if !text.is_empty() {
            self.0.push(Fact {
                name: name.into(),
                text,
                warns,
            });
        }
    }
}

fn word(v: &Value) -> &str {
    v.as_str().unwrap_or_default().trim()
}

fn count(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default()
}

fn many(n: u64, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// Costs come as numbers or as text. Ledgers add them up in full precision.
fn money(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}

fn dollars(n: f64) -> String {
    match n {
        0.0 => "$0".into(),
        n if n < 0.01 => format!("${n:.4}"),
        n => format!("${n:.2}"),
    }
}

/// 1234567 becomes 1,234,567.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(c);
    }
    text
}

fn spend(v: &Value) -> Option<String> {
    let tokens = |name: &str| count(&v[name]);
    let (sent, got) = (tokens("inputTokens"), tokens("outputTokens"));
    let cost = money(&v["costUsd"]).or(money(&v["llmCost"]))?;
    if sent + got == 0 && cost == 0.0 {
        return None;
    }
    let mut text = dollars(cost);
    if v["hasUnknownCost"] == true {
        text += " or more";
    }
    Some(format!(
        "{text}, {} tokens sent and {} received",
        grouped(sent),
        grouped(got)
    ))
}

/// `2706` as 45:06.
fn at(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

fn percent(v: &Value) -> Option<String> {
    v.as_f64().map(|n| format!("{:.0}%", n * 100.0))
}

fn source(v: &Value) -> String {
    match word(v) {
        "" => String::new(),
        "whisper" => "Made from the audio".into(),
        "upstream" => "The publisher's".into(),
        "youtube_captions" => "YouTube captions".into(),
        other => words(other),
    }
}

fn mode(v: &Value) -> String {
    match word(v) {
        "" | "standard" => String::new(),
        "keep_content" => "Kept only the program".into(),
        "skip_detection" => "Without looking for ads".into(),
        "passthrough" => "Passed on unchanged".into(),
        "sponsorblock" => "Cut by SponsorBlock".into(),
        "chapters" => "Chapters only".into(),
        "patterns" => "Only known ads cut".into(),
        other => words(other),
    }
}

/// How much of an episode was never looked at.
fn missed(v: &Value) -> String {
    let failed = count(&v["failed"]);
    match v["total"].as_u64() {
        Some(total) => format!("{failed} of {total} parts could not be checked"),
        None => format!("{} could not be checked", many(failed, "part")),
    }
}

/// How the server went over an episode, and what it could not do.
pub(crate) fn episode(v: &Value) -> Vec<Fact> {
    let mut f = Facts::default();
    let partial = &v["partialDetection"];
    if partial.is_object() {
        let mut text = "Some ads may be left".to_owned();
        if let (Some(failed), Some(total)) = (
            partial["windowsFailed"].as_u64(),
            partial["windowsTotal"].as_u64(),
        ) {
            text += &format!(": {failed} of {total} parts could not be checked");
        }
        let why = word(&partial["reason"]);
        if !why.is_empty() {
            text += &format!(". {}", words(why));
        }
        f.warn("Not fully checked", text);
    }
    let gaps = &v["incompleteCoverage"];
    if gaps["detection"].is_object() && !partial.is_object() {
        f.warn("Not fully checked", missed(&gaps["detection"]));
    }
    if gaps["verification"].is_object() {
        f.warn("Second check", missed(&gaps["verification"]));
    }
    let low = &v["lowAdYield"];
    if let (Some(gone), Some(usual)) = (
        low["removedSeconds"].as_f64(),
        low["feedAverageSeconds"].as_f64(),
    ) {
        f.warn(
            "Fewer ads than usual",
            format!("{} cut, usually about {}", at(gone), at(usual)),
        );
    }
    if v["awaitingApproval"] == true {
        let since = time(&v["approvalPendingAt"]).map(|t| format!(" since {t}"));
        f.warn(
            "Approval",
            format!("Waits for your OK{}", since.unwrap_or_default()),
        );
    } else if let Some(t) = time(&v["approvedAt"]) {
        f.add("Approval", format!("Approved {t}"));
    }
    for (name, why) in [
        ("titleSkipped", "title"),
        ("descriptionSkipped", "description"),
        ("durationSkipped", "length"),
    ] {
        if v[name] == true {
            f.warn("Skipped", format!("Because of its {why}"));
        }
    }
    if v["passthroughEnabled"] == true {
        f.add("Pass-through", "On: ads stay in");
    }
    f.add("Mode", mode(&v["processedMode"]));
    let pass = |name: &str| v[name].as_u64();
    if let (Some(first), Some(second)) =
        (pass("adsRemovedFirstPass"), pass("adsRemovedVerification"))
        && first + second > 0
    {
        f.add(
            "Ads by pass",
            format!("{first} in the first, {second} in the second"),
        );
    }
    if word(&v["adDetectionStatus"]) == "failed" {
        f.warn("Ad detection", "Failed");
    }
    f.add("Transcript", source(&v["transcriptSource"]));
    let theirs = &v["upstreamTranscript"];
    if theirs.is_object() {
        let mut text = words(word(&theirs["status"]));
        if let Some(share) = percent(&theirs["coverage"]) {
            text += &format!(", covers {share}");
        }
        f.add("Publisher's transcript", text);
    }
    let dai = &v["daiDifferential"];
    f.add(
        "Second download",
        match word(&dai["status"]) {
            "" => String::new(),
            "ok" => {
                let differs = list(&dai["regions"]).filter(|r| r["kind"] == "differential");
                match differs.count() {
                    0 => "No difference found".into(),
                    n => format!(
                        "{} differ, so they are inserted ads",
                        many(n as u64, "part")
                    ),
                }
            }
            "no_differential" => "No difference found".into(),
            "unreliable_reencode" => "Could not be compared".into(),
            other => words(other),
        },
    );
    sponsor_block(&mut f, &v["sponsorBlock"]);
    if let Some(text) = spend(&v["activeRunSpend"]) {
        f.add("AI cost of this run", text);
    }
    if let Some(text) = spend(&v["cumulativeSpend"]) {
        f.add("AI cost so far", text);
    }
    if v["chaptersRegenerating"] == true {
        f.add("Chapters", "Being made again");
    }
    let bad = word(&v["chaptersRegenError"]);
    if !bad.is_empty() {
        f.warn("Chapters", bad);
    }
    if let Some(n) = v["originalDuration"].as_f64().filter(|n| *n > 0.0) {
        f.add("Original length", at(n));
    }
    f.0
}

fn sponsor_block(f: &mut Facts, v: &Value) {
    if !v.is_object() {
        return;
    }
    let mut text = words(word(&v["state"]));
    let mut more = |part: String| {
        if !text.is_empty() {
            text += ", ";
        }
        text += &part;
    };
    if let Some(n) = v["segmentCount"].as_u64() {
        more(many(n, "segment"));
    }
    let tried = count(&v["attempts"]);
    if tried > 0 {
        more(format!("looked up {tried}×"));
    }
    if let Some(at) = time(&v["nextCheckAt"]) {
        more(format!("next {at}"));
    }
    for note in word(&v["note"]).split(',').map(str::trim) {
        let note = match note {
            "" => continue,
            "full" => "the whole video is marked",
            "passthrough" => "not asked, as it is passed on unchanged",
            "no_captions" => "no captions",
            "duration_mismatch" => "the length does not fit",
            "no_marks" => "nobody marked anything",
            "early_patterns" => "known ads already cut",
            "lookup_failed" => "could not be asked",
            other => &words(other).to_lowercase(),
        };
        more(note.to_owned());
    }
    f.add("SponsorBlock", text);
    f.warn("SponsorBlock", word(&v["lastError"]));
}

/// The last run comes first.
pub(crate) fn runs(v: &Value) -> Vec<Run> {
    let mut all: Vec<_> = list(&v["processingRuns"]).map(run).collect();
    all.reverse();
    all
}

fn run(v: &Value) -> Run {
    let mut f = Facts::default();
    let status = word(&v["status"]);
    let failed = matches!(status, "failed" | "error" | "permanently_failed");
    f.warn("Error", word(&v["errorMessage"]));
    if let Some(took) = v["processingDurationSeconds"].as_f64() {
        f.add("Took", spent(took));
    }
    let s = &v["stats"];
    f.add("Mode", mode(&s["mode"]));
    let marks = &s["markers"];
    if marks.is_object() {
        let n = |name: &str| count(&marks[name]);
        f.add(
            "Ads",
            format!(
                "{} cut, {} waiting for you, {} left in",
                n("cut"),
                n("held"),
                n("notCut")
            ),
        );
    } else if let Some(n) = v["adsDetected"].as_u64() {
        f.add("Ads", format!("{n} found"));
    }
    if let Some(gone) = s["secondsRemoved"].as_f64().filter(|n| *n > 0.0) {
        f.add("Time cut", at(gone));
    }
    let ways = [
        ("llm", "language model"),
        ("fingerprint", "known sound"),
        ("textPattern", "known words"),
        ("differential", "second download"),
        ("transcriptDifferential", "publisher's transcript"),
        ("episodeRepeat", "repeats"),
    ];
    let ways = ways.iter().filter_map(|(key, name)| {
        let n = count(&s["stageHits"][*key]);
        (n > 0).then(|| format!("{name} {n}"))
    });
    f.add("Found by", ways.collect::<Vec<_>>().join(", "));
    for (key, name) in [
        ("windows", "First check"),
        ("verificationWindows", "Second check"),
    ] {
        if count(&s[key]["failed"]) > 0 {
            f.warn(name, missed(&s[key]));
        }
    }
    f.add("Transcript", source(&s["transcriptSource"]));
    let heard = &s["transcription"];
    let by = [&heard["model"], &heard["device"]].map(word);
    let by: Vec<_> = by.into_iter().filter(|w| !w.is_empty()).collect();
    f.add("Transcribed with", by.join(", "));
    f.warn("Transcribing", word(&heard["error"]));
    f.warn("Chapters", word(&s["chaptersDegradedReason"]));
    let times = [
        ("downloadSeconds", "download"),
        ("sponsorblockSeconds", "SponsorBlock"),
        ("transcriptionSeconds", "transcribe"),
        ("transcriptDiffSeconds", "compare transcripts"),
        ("differentialSeconds", "second download"),
        ("audioAnalysisSeconds", "analyze audio"),
        ("detectionSeconds", "find ads"),
        ("refineValidateSeconds", "check ads"),
        ("cutSeconds", "cut"),
        ("verificationSeconds", "check again"),
        ("normalizationSeconds", "even out loudness"),
        ("assetsSeconds", "transcript files"),
        ("chaptersSeconds", "chapters"),
        ("finalizeSeconds", "finish"),
    ];
    let times = times.iter().filter_map(|(key, name)| {
        let n = s["timings"][*key].as_f64().filter(|n| *n >= 1.0)?;
        Some(format!("{name} {}", spent(n)))
    });
    f.add("Steps", times.collect::<Vec<_>>().join(", "));
    f.add("AI cost", spend(v).unwrap_or_default());
    let phases = list(&v["phases"]).map(|p| {
        let name = words(word(&p["phaseKey"]));
        let model = word(&p["configuredModel"]);
        let cost = money(&p["costUsd"]).map(dollars).unwrap_or_default();
        let parts = [name.as_str(), model, cost.as_str()];
        let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(", ")
    });
    f.add("AI by step", phases.collect::<Vec<_>>().join("\n"));
    f.add("MinusPod", word(&v["appVersion"]));
    let number = count(&v["runNumber"]).try_into().unwrap_or_default();
    let when = time(&v["processedAt"]).unwrap_or_default();
    let how = words(status);
    let title = [when, how].into_iter().filter(|t| !t.is_empty());
    Run {
        number,
        id: v["historyId"].as_u64(),
        title: title.collect::<Vec<_>>().join(", "),
        failed,
        facts: f.0,
        has_log: v["hasLog"] == true,
    }
}

/// Everything the server took for an ad, whatever became of it.
/// What became of an ad that is still there, but with a beep over it.
pub(crate) const BEEPED: &str = "Beeped over";

pub(crate) fn found(v: &Value) -> Vec<Found> {
    let lists = [
        ("adMarkers", "Cut out"),
        ("pendingReviewMarkers", "Waits for you"),
        ("keptMarkers", "Left in"),
        ("rejectedAdMarkers", "Not an ad"),
    ];
    let mut all: Vec<Found> = Vec::new();
    for (key, fate) in lists {
        for m in list(&v[key]) {
            let (Some(start), Some(end)) = (m["start"].as_f64(), m["end"].as_f64()) else {
                continue;
            };
            if all.iter().any(|f| f.start == start && f.end == end) {
                continue;
            }
            let action = word(&m["actionApplied"]);
            let fate = match (key, action) {
                ("adMarkers", "beep") => BEEPED,
                ("adMarkers", "keep" | "mark") => "Left in",
                _ => fate,
            };
            let mut what = vec![match word(&m["category"]) {
                "" => String::new(),
                "cross_promo" => "Promotes another show".into(),
                "self_promo" => "Promotes this show".into(),
                other => words(other),
            }];
            what.push(word(&m["sponsor"]).to_owned());
            if let Some(sure) = percent(&m["confidence"]) {
                what.push(format!("{sure} sure"));
            }
            what.retain(|w| !w.is_empty());
            let mut text = what.join(", ");
            let why = word(&m["reason"]);
            if !why.is_empty() {
                text += if text.is_empty() { "" } else { ". " };
                text += why;
            }
            all.push(Found {
                start,
                end,
                fate: fate.into(),
                cut: matches!(fate, "Cut out" | BEEPED),
                text,
            });
        }
    }
    all.sort_by(|a, b| a.start.total_cmp(&b.start));
    all
}

/// How the server follows a podcast.
pub(crate) fn podcast(v: &Value, places: &Value) -> Vec<Fact> {
    let mut f = Facts::default();
    let failures = count(&v["consecutiveRefreshFailures"]);
    if failures > 0 {
        let mut text = format!("Failed {failures}× in a row");
        if let Some(ok) = time(&v["lastRefreshOkAt"]) {
            text += &format!(", last worked {ok}");
        }
        let why = word(&v["lastRefreshError"]);
        if !why.is_empty() {
            text += &format!(". {why}");
        }
        f.warn("Checks", text);
    }
    f.add(
        "Last checked",
        time(&v["lastRefreshed"]).unwrap_or_default(),
    );
    if let Some(mut next) = time(&v["nextRefreshAt"]) {
        if let Some(every) = v["refreshIntervalSeconds"].as_f64() {
            next += &format!(", after {}", spent(every));
        }
        let why = match word(&v["refreshIntervalReason"]) {
            "fixed" | "" => "",
            "floor" => "as often as allowed",
            "cadence" => "fits how often it publishes",
            "due" => "a new episode is expected",
            "hint" => "as its feed asks",
            "max" => "as seldom as allowed",
            "dormant" => "nobody listens to it",
            "backoff" => "after failures",
            "retry_after" => "its host asked to wait",
            other => &words(other).to_lowercase(),
        };
        if !why.is_empty() {
            next += &format!(" ({why})");
        }
        f.add("Next check", next);
    }
    if v["dormant"] == true {
        f.warn(
            "Asleep",
            "No app has fetched it for long, so new episodes are not processed by themselves",
        );
    }
    let ping = match word(&v["podpingCoverage"]) {
        "" => "",
        "received" => "Tells the server at once",
        "declared" => "Says it does, but none came yet",
        "host_active" => "Its host does, but none came yet",
        "unseen" => "None came yet",
        "declined" => "The podcast does not use it",
        other => &words(other),
    };
    let mut ping = ping.to_owned();
    if let Some(at) = time(&v["lastPodpingAt"]) {
        ping += &format!(", last {at}");
    }
    f.add("Podping", ping);
    let waiting = count(&v["awaitingApprovalCount"]);
    if waiting > 0 {
        f.warn("Approval", format!("{} for your OK", wait(waiting)));
    }
    let states = [
        ("completed", "without ads"),
        ("streamed", "as a preview"),
        ("processing", "in progress"),
        ("pending", "in the queue"),
        ("deferred", "put off"),
        ("discovered", "not processed"),
        ("failed", "failed"),
        ("permanently_failed", "given up"),
    ];
    let states = states.iter().filter_map(|(key, name)| {
        let n = count(&v["statusCounts"][*key]);
        (n > 0).then(|| format!("{} {name}", grouped(n)))
    });
    f.add("Episodes", states.collect::<Vec<_>>().join(", "));
    let platform = [&v["daiPlatform"], &v["daiPlatformHint"]].map(word);
    let platform = platform.into_iter().find(|p| !p.is_empty());
    if v["daiLikely"] == true || platform.is_some() {
        let name = platform.map(|p| format!(", by {}", words(p)));
        f.add(
            "Inserted ads",
            format!("Likely{}", name.unwrap_or_default()),
        );
    }
    let usual = places["medianDurationSeconds"].as_f64().unwrap_or_default();
    if usual > 0.0 {
        let zones = list(&places["zones"]).filter_map(|z| z["center"].as_f64());
        let zones: Vec<_> = zones.map(|c| at(c * usual)).collect();
        if !zones.is_empty() {
            f.add(
                "Ads usually start",
                format!("Near {} of {}", zones.join(", "), at(usual)),
            );
        }
    }
    f.add("Followed since", time(&v["createdAt"]).unwrap_or_default());
    f.0
}

fn wait(n: u64) -> String {
    let word = if n == 1 { "waits" } else { "wait" };
    format!("{} {word}", episodes(n))
}

/// Empty until the server has cut ads from this podcast.
pub(crate) fn ad_places(v: &Value) -> Vec<u32> {
    if count(&v["totalEvents"]) == 0 {
        return Vec::new();
    }
    let all = list(&v["buckets"]).map(|n| count(n).try_into().unwrap_or(u32::MAX));
    all.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text<'a>(all: &'a [Fact], name: &str) -> &'a str {
        let found = all.iter().find(|f| f.name == name);
        &found.unwrap_or_else(|| panic!("no {name} in {all:?}")).text
    }

    #[test]
    fn an_older_server_leaves_nothing_to_say() {
        let old = json!({ "episodeId": "1", "adsRemoved": 2 });
        assert_eq!(episode(&old), []);
        assert_eq!(runs(&old), []);
        assert_eq!(found(&old), []);
        assert_eq!(podcast(&old, &Value::Null), []);
        assert!(ad_places(&Value::Null).is_empty());
    }

    #[test]
    fn an_episode_tells_what_went_wrong_first() {
        let all = episode(&json!({
            "partialDetection": { "reason": "rate_limited", "windowsFailed": 2, "windowsTotal": 9 },
            "incompleteCoverage": { "detection": { "failed": 2, "total": 9 }, "verification": { "failed": 1, "total": 4 } },
            "lowAdYield": { "removedSeconds": 30.0, "feedAverageSeconds": 301.2, "sampleSize": 5 },
            "titleSkipped": true, "durationSkipped": false, "processedMode": "standard",
            "adsRemovedFirstPass": 3, "adsRemovedVerification": 1, "transcriptSource": "whisper",
            "sponsorBlock": { "state": "done", "attempts": 2, "segmentCount": 1, "note": "no_captions" },
            "cumulativeSpend": { "inputTokens": 1_234_567, "outputTokens": 890, "costUsd": "0.1234", "hasUnknownCost": true },
        }));
        assert!(all[0].warns);
        assert_eq!(
            text(&all, "Not fully checked"),
            "Some ads may be left: 2 of 9 parts could not be checked. Rate limited"
        );
        assert_eq!(
            text(&all, "Second check"),
            "1 of 4 parts could not be checked"
        );
        assert_eq!(
            text(&all, "Fewer ads than usual"),
            "0:30 cut, usually about 5:01"
        );
        assert_eq!(text(&all, "Skipped"), "Because of its title");
        assert_eq!(text(&all, "Ads by pass"), "3 in the first, 1 in the second");
        assert_eq!(
            text(&all, "SponsorBlock"),
            "Done, 1 segment, looked up 2×, no captions"
        );
        assert_eq!(
            text(&all, "AI cost so far"),
            "$0.12 or more, 1,234,567 tokens sent and 890 received"
        );
        assert!(all.iter().all(|f| f.name != "Mode"));
        let early = episode(&json!({ "processedMode": "patterns",
            "sponsorBlock": { "state": "watching", "note": "early_patterns" } }));
        assert_eq!(text(&early, "Mode"), "Only known ads cut");
        assert_eq!(
            text(&early, "SponsorBlock"),
            "Watching, known ads already cut"
        );
    }

    #[test]
    fn runs_with_the_same_number_are_told_apart() {
        let all = runs(&json!({ "processingRuns": [
            { "historyId": 7, "runNumber": 1, "status": "completed", "hasLog": true },
            { "historyId": 8, "runNumber": 1, "status": "completed", "hasLog": true },
            { "runNumber": 2, "status": "completed" },
        ]}));
        let mut ids: Vec<_> = all.iter().map(|r| (r.number, r.id)).collect();
        ids.sort();
        assert_eq!(ids, [(1, Some(7)), (1, Some(8)), (2, None)]);
    }

    #[test]
    fn the_last_run_comes_first() {
        let all = runs(&json!({ "processingRuns": [
            { "runNumber": 1, "processedAt": "2026-12-24T05:00:00Z", "status": "failed", "errorMessage": "No space", "hasLog": false },
            { "runNumber": 2, "processedAt": "2026-12-25T05:00:00Z", "status": "completed", "processingDurationSeconds": 508.0,
              "hasLog": true, "llmCost": 0.004, "inputTokens": 100, "outputTokens": 5,
              "phases": [{ "phaseKey": "first_pass", "configuredModel": "some-model", "costUsd": "0.004" }],
              "stats": { "markers": { "cut": 3, "held": 1, "notCut": 0 }, "secondsRemoved": 190.0,
                "stageHits": { "llm": 2, "fingerprint": 1 }, "timings": { "detectionSeconds": 61.0, "cutSeconds": 0.2 } } },
        ]}));
        assert_eq!(
            (all[0].number, all[0].has_log, all[0].failed),
            (2, true, false)
        );
        assert!(all[1].failed && all[1].facts[0].warns);
        let facts = &all[0].facts;
        assert_eq!(text(facts, "Took"), "8 min 28 s");
        assert_eq!(text(facts, "Ads"), "3 cut, 1 waiting for you, 0 left in");
        assert_eq!(text(facts, "Found by"), "language model 2, known sound 1");
        assert_eq!(text(facts, "Steps"), "find ads 1 min 1 s");
        assert_eq!(text(facts, "AI by step"), "First pass, some-model, $0.0040");
    }

    #[test]
    fn every_find_is_listed_once_in_order() {
        let m = |start: f64, action: &str| {
            json!({ "start": start, "end": start + 60.0, "category": "sponsor",
            "sponsor": "Acme", "confidence": 0.95, "reason": "Host reads an ad", "actionApplied": action })
        };
        let all = found(&json!({
            "adMarkers": [m(900.0, "remove"), m(60.0, "beep")],
            "rejectedAdMarkers": [m(300.0, "remove")],
            "pendingReviewMarkers": [m(900.0, "remove"), m(400.0, "remove")],
            "keptMarkers": null,
        }));
        let fates: Vec<_> = all
            .iter()
            .map(|f| (f.start, f.fate.as_str(), f.cut))
            .collect();
        assert_eq!(
            fates,
            [
                (60.0, "Beeped over", true),
                (300.0, "Not an ad", false),
                (400.0, "Waits for you", false),
                (900.0, "Cut out", true),
            ]
        );
        assert_eq!(all[0].text, "Sponsor, Acme, 95% sure. Host reads an ad");
    }

    #[test]
    fn a_podcast_tells_how_it_is_followed() {
        let places = json!({ "medianDurationSeconds": 3600.0, "totalEvents": 9, "buckets": [4, 0, 5],
            "zones": [{ "center": 0.0 }, { "center": 0.5 }] });
        let all = podcast(
            &json!({ "consecutiveRefreshFailures": 3, "lastRefreshError": "Timed out", "dormant": true,
                "nextRefreshAt": "2026-12-26T12:00:00Z", "refreshIntervalSeconds": 3600, "refreshIntervalReason": "cadence",
                "podpingCoverage": "unseen", "awaitingApprovalCount": 2, "daiLikely": true, "daiPlatform": null,
                "statusCounts": { "completed": 1200, "failed": 1, "pending": 0 } }),
            &places,
        );
        assert_eq!(text(&all, "Checks"), "Failed 3× in a row. Timed out");
        assert!(
            text(&all, "Next check").ends_with(", after 1 h 0 min (fits how often it publishes)")
        );
        assert_eq!(text(&all, "Approval"), "2 episodes wait for your OK");
        assert_eq!(text(&all, "Episodes"), "1,200 without ads, 1 failed");
        assert_eq!(
            text(&all, "Ads usually start"),
            "Near 0:00, 30:00 of 1:00:00"
        );
        assert_eq!(ad_places(&places), [4, 0, 5]);
    }
}
