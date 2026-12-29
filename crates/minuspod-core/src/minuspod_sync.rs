//! MinusPod's own listening sync, since version 2.107.1. It does the same as `docs/listening-sync.md`
//! describes, with other names, so requests and answers are only translated here.

use listening_protocol::{
    Answer, Heard, HeardPart, Progress, Queued, Request, Thing, ThingsPart, UpNext,
};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

/// What the server takes. One bad entry has it refuse the whole request.
const TEXT: usize = 255;
const DEVICE: usize = 64;
const THING_ID: usize = 512;
const KIND: usize = 64;

/// A `changedAt` of 1 or 2 marks what is older than all sharing. The server moves every time by the
/// difference between the clocks, so the marks travel as times in 1970 and 1973, far enough apart
/// to be told from each other and from real ones afterwards.
const MARKS: [i64; 2] = [1_000_000_000, 100_000_000_000];
const EARLIEST: i64 = 1_000_000_000_000;

fn to_theirs(changed_at: i64) -> i64 {
    match changed_at {
        ..=1 => MARKS[0],
        2 => MARKS[1],
        at => at,
    }
}

fn from_theirs(changed_at: i64) -> i64 {
    match changed_at {
        ..50_000_000_000 => 1,
        50_000_000_000..EARLIEST => 2,
        at => at,
    }
}

fn fits(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.chars().count())
}

fn seconds(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// The server counts in whole seconds. Rounded down, so that nothing that comes back is more than
/// what was counted here.
fn whole(v: f64) -> u64 {
    seconds(v) as u64
}

fn is_day(day: &str) -> bool {
    day.len() == 10
        && day.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

pub(crate) fn request(r: &Request, device: &str) -> Value {
    let known = |slug: &str, id: &str| fits(slug, TEXT) && fits(id, TEXT);
    let progress = r.episodes.iter().filter(|e| known(&e.slug, &e.episode_id));
    let progress = progress.map(|e| {
        json!({
            "slug": e.slug,
            "episodeId": e.episode_id,
            "positionSeconds": seconds(e.position),
            "durationSeconds": (e.duration > 0.0).then(|| seconds(e.duration)),
            "played": e.finished,
            "changedAt": e.changed_at.max(0),
        })
    });
    let mut out = json!({
        "deviceId": device,
        "clientTime": r.now.max(0),
        "since": r.since.max(0),
        "progress": progress.collect::<Vec<_>>(),
    });
    if let Some(list) = &r.up_next {
        let items = list
            .episodes
            .iter()
            .filter(|q| known(&q.slug, &q.episode_id));
        let items = items.map(|q| json!({ "slug": q.slug, "episodeId": q.episode_id }));
        let items: Vec<_> = items.collect();
        out["upNext"] = json!({ "changedAt": list.changed_at.max(0), "items": items });
    }
    if let Some(part) = &r.heard {
        let days = part.days.iter();
        let days =
            days.filter(|h| is_day(&h.day) && fits(&h.slug, TEXT) && fits(&h.device, DEVICE));
        let days = days.map(|h| {
            json!({
                "deviceId": h.device,
                "day": h.day,
                "slug": h.slug,
                "listened": whole(h.listened),
                "savedBySpeed": whole(h.faster),
                "savedByTrimming": whole(h.trimmed),
                "skipped": whole(h.skipped),
                "savedByAdCuts": whole(h.ads),
            })
        });
        let days: Vec<_> = days.collect();
        out["statistics"] = json!({ "cursor": part.cursor.max(0), "days": days });
    }
    if let Some(part) = &r.things {
        let letters = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-');
        let items = part.items.iter().filter(|t| {
            fits(&t.kind, KIND) && t.kind.bytes().all(letters) && fits(&t.id, THING_ID)
        });
        let items = items.map(|t| {
            json!({ "kind": t.kind, "id": t.id, "value": t.value, "changedAt": to_theirs(t.changed_at) })
        });
        let items: Vec<_> = items.collect();
        out["items"] = json!({ "cursor": part.cursor.max(0), "items": items });
    }
    out
}

/// The server has null where it knows nothing.
fn or_none<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Theirs {
    library_id: String,
    cursor: i64,
    server_time: i64,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    progress: Vec<Entry>,
    up_next: Option<List>,
    statistics: Option<Days>,
    items: Option<Items>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    slug: String,
    episode_id: String,
    #[serde(default)]
    position_seconds: f64,
    #[serde(default, deserialize_with = "or_none")]
    duration_seconds: f64,
    #[serde(default)]
    played: bool,
    #[serde(default)]
    deleted: bool,
    changed_at: i64,
    #[serde(default, deserialize_with = "or_none")]
    title: String,
    #[serde(default, deserialize_with = "or_none")]
    podcast_title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct List {
    changed_at: i64,
    items: Vec<Listed>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    slug: String,
    episode_id: String,
    #[serde(default, deserialize_with = "or_none")]
    title: String,
    #[serde(default, deserialize_with = "or_none")]
    podcast_title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Days {
    cursor: i64,
    days: Vec<Day>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct Day {
    device_id: String,
    day: String,
    slug: String,
    listened: f64,
    saved_by_speed: f64,
    saved_by_trimming: f64,
    skipped: f64,
    saved_by_ad_cuts: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Items {
    cursor: i64,
    items: Vec<Item>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    kind: String,
    id: String,
    value: Option<Value>,
    changed_at: i64,
}

impl From<Theirs> for Answer {
    fn from(a: Theirs) -> Self {
        let more = a.has_more
            || a.statistics.as_ref().is_some_and(|s| s.has_more)
            || a.items.as_ref().is_some_and(|i| i.has_more);
        let episodes = a.progress.into_iter().map(|e| Progress {
            slug: e.slug,
            episode_id: e.episode_id,
            // Here an episode that is over starts from the beginning the next time.
            position: if e.played || e.deleted {
                0.0
            } else {
                e.position_seconds
            },
            duration: e.duration_seconds,
            finished: e.played && !e.deleted,
            changed_at: e.changed_at,
            title: e.title,
            podcast: e.podcast_title,
        });
        let queued = |q: Listed| Queued {
            slug: q.slug,
            episode_id: q.episode_id,
            title: q.title,
            podcast: q.podcast_title,
            duration: None,
        };
        let day = |d: Day| Heard {
            device: d.device_id,
            day: d.day,
            slug: d.slug,
            listened: d.listened,
            faster: d.saved_by_speed,
            trimmed: d.saved_by_trimming,
            skipped: d.skipped,
            ads: d.saved_by_ad_cuts,
        };
        let thing = |t: Item| Thing {
            kind: t.kind,
            id: t.id,
            value: t.value,
            changed_at: from_theirs(t.changed_at),
        };
        Self {
            library: a.library_id,
            cursor: a.cursor,
            more,
            now: a.server_time,
            episodes: episodes.collect(),
            up_next: a.up_next.map(|l| UpNext {
                changed_at: l.changed_at,
                episodes: l.items.into_iter().map(queued).collect(),
            }),
            heard: a.statistics.map(|s| HeardPart {
                cursor: s.cursor,
                days: s.days.into_iter().map(day).collect(),
            }),
            things: a.items.map(|i| ThingsPart {
                cursor: i.cursor,
                items: i.items.into_iter().map(thing).collect(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_has_minuspods_names_and_nothing_it_would_refuse() {
        let episode = |id: &str, duration| Progress {
            slug: "night-freight".into(),
            episode_id: id.into(),
            position: 12.5,
            duration,
            changed_at: 1_798_199_990_000,
            title: "Not sent".into(),
            ..Default::default()
        };
        let heard = |day: &str| Heard {
            device: "pc".into(),
            day: day.into(),
            slug: "night-freight".into(),
            listened: 10.9,
            ads: -1.0,
            ..Default::default()
        };
        let thing = |kind: &str, changed_at| Thing {
            kind: kind.into(),
            id: "a/1".into(),
            changed_at,
            ..Default::default()
        };
        let r = Request {
            now: 1_798_200_000_000,
            since: 41,
            episodes: vec![
                episode("1", 0.0),
                episode("", 5.0),
                episode(&"x".repeat(256), 5.0),
            ],
            up_next: None,
            heard: Some(HeardPart {
                cursor: 3,
                days: vec![heard("2026-12-25"), heard("yesterday")],
            }),
            things: Some(ThingsPart {
                cursor: 7,
                items: vec![thing("star", -5), thing("Star!", 1)],
            }),
        };
        let expected = json!({
            "deviceId": "pc",
            "clientTime": 1_798_200_000_000_i64,
            "since": 41,
            "progress": [{ "slug": "night-freight", "episodeId": "1", "positionSeconds": 12.5,
                "durationSeconds": null, "played": false, "changedAt": 1_798_199_990_000_i64 }],
            "statistics": { "cursor": 3, "days": [{ "deviceId": "pc", "day": "2026-12-25",
                "slug": "night-freight", "listened": 10, "savedBySpeed": 0, "savedByTrimming": 0,
                "skipped": 0, "savedByAdCuts": 0 }] },
            "items": { "cursor": 7, "items": [
                { "kind": "star", "id": "a/1", "value": null, "changedAt": 1_000_000_000 }] },
        });
        assert_eq!(request(&r, "pc"), expected);
    }

    #[test]
    fn an_answer_is_understood_also_with_gaps() {
        let answer = json!({
            "cursor": 9, "serverTime": 5, "hasMore": false, "skipped": [], "libraryId": "lib",
            "progress": [
                { "slug": "a", "episodeId": "1", "positionSeconds": 599.0, "durationSeconds": null,
                  "played": true, "processedVersion": 2, "changedAt": 8, "deleted": false, "title": null,
                  "podcastTitle": "Pod" }],
            "upNext": { "changedAt": 6, "deviceId": "x",
                "items": [{ "slug": "a", "episodeId": "2", "title": null, "podcastTitle": null }] },
            "statistics": { "cursor": 2, "hasMore": true, "days": [
                { "deviceId": "x", "day": "2026-12-25", "slug": "a", "listened": 4, "savedBySpeed": 1,
                  "savedByTrimming": 2, "skipped": 3, "savedByAdCuts": 5 }] },
            "items": { "cursor": 3, "hasMore": false, "items": [
                { "kind": "star", "id": "a/1", "value": {}, "changedAt": 100_000_005_001_i64, "deviceId": "x" }] },
        });
        let a: Answer = serde_json::from_value::<Theirs>(answer).unwrap().into();
        assert!(a.more && a.library == "lib" && a.cursor == 9 && a.now == 5);
        let e = &a.episodes[0];
        assert!(e.finished && e.position == 0.0 && e.title.is_empty() && e.podcast == "Pod");
        assert_eq!(a.up_next.unwrap().episodes[0].episode_id, "2");
        let day = &a.heard.unwrap().days[0];
        assert_eq!(
            (day.listened, day.faster, day.trimmed, day.skipped, day.ads),
            (4.0, 1.0, 2.0, 3.0, 5.0)
        );
        assert_eq!(a.things.unwrap().items[0].changed_at, 2);
    }
}
