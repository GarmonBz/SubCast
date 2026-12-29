//! Ads that the server missed: where they may be, and telling the server of them.
//!
//! The listener marks them on the episode as heard, so all times here are those of the finished
//! version. They are turned into times of the original only when the server is told.

use std::time::Duration;

use serde_json::Value;

use crate::{
    Client, EpisodeKey, Error, Listened, Redo, Result, Segment, Store, Wave,
    early::is_finished,
    wave::Cuts,
    work::{in_original, said_between},
    work_done,
};

/// The longest ad that the server takes, in seconds.
pub const LONGEST_AD: f64 = 900.0;
/// The shortest that can be marked.
pub const SHORTEST_AD: f64 = 3.0;
/// How long an ad is taken to be at first.
const GUESS: f64 = 30.0;
/// No more are outlined, or the outlines say nothing.
const MOST: usize = 6;
/// A stretch that only sounds different is this long.
const DIFFERENT: std::ops::RangeInclusive<f64> = 15.0..=240.0;
/// Words of one ad are no further apart than this.
const APART: f64 = 40.0;
/// How much has to be said that belongs to ads.
const ENOUGH: u32 = 3;

/// What is hardly said outside of an ad.
const STRONG: &[&str] = &[
    "brought to you by",
    "sponsored by",
    "today's sponsor",
    "our sponsor",
    "support for this podcast",
    "support for this show",
    "support for the show",
    "support comes from",
    "promo code",
    "use code",
    "use the code",
    "with code",
    "offer code",
    "discount code",
    "coupon code",
    "percent off",
    "% off",
    "free trial",
    "first month free",
    "terms apply",
    "conditions apply",
    "money-back guarantee",
    "money back guarantee",
    "risk-free",
    "member fdic",
    "limited time offer",
    "while supplies last",
];
/// What is said in ads often, and elsewhere too.
const WEAK: &[&str] = &[
    ".com",
    "dot com",
    ".co/",
    "sign up",
    "get started",
    "download the app",
    "app store",
    "limited time",
    "learn more at",
    "order now",
    "shop now",
    "free shipping",
    "for a limited",
    "your first order",
    "go to",
    "visit",
    "subscription",
    "wherever you get your podcasts",
];
/// The sponsor's name follows these.
const BEFORE_NAME: &[&str] = &[
    "brought to you by ",
    "sponsored by ",
    "today's sponsor is ",
    "today's sponsor, ",
    "our sponsor, ",
    "support comes from ",
    "comes from ",
];

/// A stretch that is an ad, or may be one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Spot {
    pub start: f64,
    pub end: f64,
    /// Empty if it is not known.
    pub sponsor: String,
}

/// What helps to mark the missed ads of an episode.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Spots {
    /// Where ads may be, in order.
    pub all: Vec<Spot>,
    /// When sentences start and end, for a mark to hold on to.
    pub starts: Vec<f64>,
    pub ends: Vec<f64>,
}

impl Spots {
    /// The start or the end of a sentence if there is one within `reach` seconds.
    pub fn snap(&self, at: f64, start: bool, reach: f64) -> f64 {
        let all = if start { &self.starts } else { &self.ends };
        let near = all.iter().filter(|t| (**t - at).abs() <= reach);
        near.min_by(|a, b| (*a - at).abs().total_cmp(&(*b - at).abs()))
            .copied()
            .unwrap_or(at)
    }

    /// The first guess for an ad that is heard at `at`.
    pub fn guess(&self, at: f64, length: f64) -> Spot {
        let before = self.starts.iter().rev().find(|t| **t <= at + 0.05);
        let start = before.copied().filter(|t| at - t < GUESS).unwrap_or(at);
        let end = self.snap(start + GUESS, false, 5.0).min(length);
        Spot {
            start: start.min(end - SHORTEST_AD).max(0.0),
            end,
            sponsor: String::new(),
        }
    }
}

/// Where the ads may be that the server missed.
pub async fn ad_spots(client: &Client, store: &Store, key: &EpisodeKey) -> Result<Spots> {
    let episode = client.episode_json(key).await?;
    let words = match client.final_words(key).await {
        // It can still be heard where they are.
        Err(Error::NotFound(_)) => Vec::new(),
        other => other?,
    };
    let wave = store.wave(client.address(), key)?;
    let held = held(&episode);
    let all = suspects(&words, wave.as_ref(), held);
    let times = |t: fn(&Segment) -> f64| words.iter().map(t).collect();
    Ok(Spots {
        all,
        starts: times(|s| s.start),
        ends: times(|s| s.end),
    })
}

/// How often to look whether the server is done, and how long altogether. Others may come first.
const LOOK_EVERY: Duration = Duration::from_secs(3);
const LOOKS: usize = 1200;
/// So many times in a row it says that it failed. It tries again by itself at first.
const FAILURES: usize = 20;

/// Waits until the server has cut an episode again that was `length` seconds long, and tells how long
/// it is now.
pub async fn wait_until_cut(client: &Client, key: &EpisodeKey, length: f64) -> Result<f64> {
    let mut failures = 0;
    for _ in 0..LOOKS {
        // A server that does not answer may be back soon.
        if let Ok(episode) = client.episode_json(key).await {
            let now = episode["newDuration"].as_f64().filter(|d| *d > 0.0);
            if let Some(now) = now.filter(|n| (n - length).abs() > 0.5)
                && is_finished(&episode)
            {
                return Ok(now);
            }
            let failed = episode["status"]
                .as_str()
                .is_some_and(|s| s.contains("failed"));
            failures = if failed { failures + 1 } else { 0 };
            if failures >= FAILURES {
                break;
            }
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
    Err(Error::NotCut)
}

/// Where something is heard once these ads are gone.
fn after_cut(at: f64, ads: &[Spot], before: f64, after: f64) -> f64 {
    let gone: f64 = ads.iter().map(|s| s.end - s.start).sum();
    // The server may put a short sound where an ad was.
    let gap = (after - before + gone) / ads.len().max(1) as f64;
    let gap = gap.clamp(0.0, crate::wave::LONGEST_GAP);
    let past = ads.iter().filter(|s| s.start < at);
    let less: f64 = past.map(|s| at.min(s.end) - s.start - gap).sum();
    (at - less).clamp(0.0, after)
}

impl Store {
    /// Moves the position of an episode that was cut again to the same words. None if there is none
    /// that belongs to the audio from before.
    pub fn move_after_cut(
        &self,
        server: &str,
        key: &EpisodeKey,
        ads: &[Spot],
        (before, after): (f64, f64),
    ) -> Result<Option<Listened>> {
        let heard = self.listened(server)?.remove(key);
        let same = |l: &Listened| !l.finished && (l.duration - before).abs() <= 3.0;
        let Some(mut new) = heard.filter(same) else {
            return Ok(None);
        };
        new.position = after_cut(new.position, ads, before, after);
        new.duration = after;
        self.save_listened(server, key, new)?;
        Ok(Some(new))
    }
}

impl Client {
    /// Tells the server of ads that it missed, and has it cut the episode again. `length` is how long
    /// the episode is as heard. Returns why it could not be cut, if so. The ads are noted then.
    pub async fn mark_ads(
        &self,
        key: &EpisodeKey,
        ads: &[Spot],
        length: f64,
    ) -> Result<Option<Error>> {
        let episode = self.episode_json(key).await?;
        let known = |name: &str| episode[name].as_f64().filter(|d| *d > 0.0);
        let (before, after) = (known("originalDuration"), known("newDuration"));
        if after.is_some_and(|a| (a - length).abs() > (a * 0.005).max(3.0)) {
            return Err(Error::OtherVersion);
        }
        let words = self.original_words(key).await.map_err(|e| match e {
            Error::NotFound(_) => Error::NoWords,
            other => other,
        })?;
        let cuts = before.zip(after).and_then(|(b, a)| cuts(&episode, b, a));
        let heard = match &cuts {
            Some(_) => Vec::new(),
            None => self.final_words(key).await.unwrap_or_default(),
        };
        let place = |at: f64, start: bool| match &cuts {
            Some(c) => c.original(at, start),
            None => in_original(at, &heard, &words),
        };
        // All are looked over before the server is told of the first.
        let mut told = Vec::new();
        for ad in ads {
            let ends = (place(ad.start, true), place(ad.end, false));
            told.push((ends, said_between(&words, ends)?, &ad.sponsor));
        }
        for (ends, said, sponsor) in told {
            self.tell_ad(key, ends, sponsor, &said).await?;
        }
        Ok(self.redo(key, Redo::Recut).await.err())
    }
}

fn cuts(episode: &Value, before: f64, after: f64) -> Option<Cuts> {
    let cut: Vec<_> = work_done::found(episode)
        .iter()
        .filter(|f| f.cut && f.fate != work_done::BEEPED)
        .map(|f| (f.start, f.end))
        .collect();
    Cuts::fit(before, after, &cut)
}

/// What the server itself was not sure about. It waits until somebody decides, or gave up on it because
/// its own second look did not work.
fn held(episode: &Value) -> Vec<Spot> {
    let known = |name: &str| episode[name].as_f64().filter(|d| *d > 0.0);
    let Some((before, after)) = known("originalDuration").zip(known("newDuration")) else {
        return Vec::new();
    };
    let Some(cuts) = cuts(episode, before, after) else {
        return Vec::new();
    };
    let list = |name: &str| episode[name].as_array().into_iter().flatten();
    let given_up = list("rejectedAdMarkers").filter(|m| m["autoClosed"] == true);
    let all = list("pendingReviewMarkers").chain(given_up);
    let spot = |m: &Value| {
        Some(Spot {
            start: cuts.heard(m["start"].as_f64()?),
            end: cuts.heard(m["end"].as_f64()?),
            sponsor: m["sponsor"].as_str().unwrap_or_default().to_owned(),
        })
    };
    all.filter_map(spot).collect()
}

/// Puts together what the server held, what is said, and what sounds different.
fn suspects(words: &[Segment], wave: Option<&Wave>, held: Vec<Spot>) -> Vec<Spot> {
    // With how sure it is.
    let mut all: Vec<(Spot, f64)> = held.into_iter().map(|s| (s, 100.0)).collect();
    let mut different = wave.map(different).unwrap_or_default();
    // In an episode with much music or many voices this tells nothing.
    if different.len() > MOST {
        different.clear();
    }
    for (mut spot, sure) in said_like_ads(words) {
        // The sound tells the ends better than the words.
        let same = different.iter().position(|(from, to, _)| {
            let shared = spot.end.min(*to) - spot.start.max(*from);
            shared > (spot.end - spot.start) / 2.0
        });
        if let Some(i) = same {
            let (from, to, _) = different.remove(i);
            (spot.start, spot.end) = hold(words, from, to);
        }
        all.push((spot, 10.0 + f64::from(sure)));
    }
    for (start, end, sure) in different {
        let (start, end) = hold(words, start, end);
        let sponsor = sponsor(&said(words, start, end));
        let spot = Spot {
            start,
            end,
            sponsor,
        };
        all.push((spot, sure.min(9.0)));
    }
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut kept: Vec<Spot> = Vec::new();
    for (spot, _) in all {
        let clear = |k: &Spot| spot.end <= k.start || spot.start >= k.end;
        if kept.len() < MOST && spot.end - spot.start >= SHORTEST_AD && kept.iter().all(clear) {
            kept.push(spot);
        }
    }
    kept.sort_by(|a, b| a.start.total_cmp(&b.start));
    kept
}

/// Moves both ends to a sentence close by.
fn hold(words: &[Segment], start: f64, end: f64) -> (f64, f64) {
    let near = |at: f64, all: &mut dyn Iterator<Item = f64>| {
        let far = |t: &f64| (t - at).abs();
        let best = all.min_by(|a, b| far(a).total_cmp(&far(b)));
        best.filter(|t| far(t) <= 2.0).unwrap_or(at)
    };
    (
        near(start, &mut words.iter().map(|s| s.start)),
        near(end, &mut words.iter().map(|s| s.end)),
    )
}

fn said(words: &[Segment], start: f64, end: f64) -> String {
    let inside = words.iter().filter(|s| s.end > start && s.start < end);
    let all: Vec<_> = inside.map(|s| s.text.trim()).collect();
    all.join(" ")
}

/// Stretches in which the words of ads come close together, and how many of them.
fn said_like_ads(words: &[Segment]) -> Vec<(Spot, u32)> {
    let mut groups: Vec<(f64, f64, u32)> = Vec::new();
    for s in words {
        let text = s.text.to_lowercase().replace('\u{2019}', "'");
        let count = |list: &[&str]| list.iter().filter(|w| text.contains(**w)).count() as u32;
        let weight = count(STRONG) * 2 + count(WEAK);
        if weight == 0 {
            continue;
        }
        match groups.last_mut() {
            Some(g) if s.start - g.1 <= APART && s.end - g.0 <= *DIFFERENT.end() => {
                (g.1, g.2) = (s.end, g.2 + weight);
            }
            _ => groups.push((s.start, s.end, weight)),
        }
    }
    let enough = groups.into_iter().filter(|g| g.2 >= ENOUGH);
    enough
        .map(|(start, end, weight)| {
            // One sentence is no whole ad.
            let least = DIFFERENT.start();
            let next = words.iter().find(|s| s.end - start >= *least);
            let end = if end - start < *least {
                next.map_or(end, |s| s.end.min(start + GUESS))
            } else {
                end
            };
            let sponsor = sponsor(&said(words, start, end));
            let spot = Spot {
                start,
                end,
                sponsor,
            };
            (spot, weight)
        })
        .collect()
}

/// Stretches that are louder or quieter than the rest, and how much.
fn different(wave: &Wave) -> Vec<(f64, f64, f64)> {
    let n = wave.bodies.len();
    if n < 100 || wave.length < 300.0 {
        return Vec::new();
    }
    let second = wave.length / n as f64;
    let median = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    // How loud it is over some seconds. Speech goes up and down all the time.
    let half = (4.0 / second).round() as usize;
    let level: Vec<f64> = (0..n)
        .map(|i| {
            let near = &wave.bodies[i.saturating_sub(half)..(i + half + 1).min(n)];
            median(&mut near.iter().map(|v| f64::from(*v)).collect())
        })
        .collect();
    let usual = median(&mut level.clone());
    let spread = median(&mut level.iter().map(|v| (v - usual).abs()).collect());
    let limit = (usual * 0.3).max(spread * 4.0).max(8.0);
    let side = |v: f64| match v - usual {
        d if d > limit => 1,
        d if d < -limit => -1,
        _ => 0,
    };
    let mut runs: Vec<(usize, usize, i32)> = Vec::new();
    for (i, v) in level.iter().enumerate() {
        let s = side(*v);
        match runs.last_mut() {
            _ if s == 0 => {}
            Some(r) if r.2 == s && (i - r.1) as f64 * second <= 6.0 => r.1 = i + 1,
            _ => runs.push((i, i + 1, s)),
        }
    }
    // The level changes slowly. The true edge is where the sound beside it differs the most.
    let near = half.max(1) * 2;
    let mean = |from: usize, to: usize| {
        let all: f64 = wave.bodies[from..to].iter().map(|v| f64::from(*v)).sum();
        all / (to - from) as f64
    };
    let edge = |at: usize| {
        let step = |i: usize| (mean(i - half.max(1), i) - mean(i, i + half.max(1))).abs();
        let first = at.saturating_sub(near).max(half.max(1));
        let last = (at + near).min(n - half.max(1));
        let best = (first..=last).max_by(|a, b| step(*a).total_cmp(&step(*b)));
        // The very start and end have nothing beside them.
        best.filter(|_| at > near && at + near < n).unwrap_or(at)
    };
    let part = |(from, to, _): (usize, usize, i32)| {
        let off: f64 = level[from..to].iter().map(|v| (v - usual).abs()).sum();
        let off = off / (to - from) as f64 / limit;
        let (from, to) = (edge(from), edge(to));
        (from as f64 * second, to as f64 * second, off)
    };
    let runs = runs.into_iter().map(part);
    runs.filter(|(from, to, _)| DIFFERENT.contains(&(to - from)))
        .collect()
}

/// Who the ad is for, as far as its words tell.
fn sponsor(text: &str) -> String {
    let text = text.replace('\u{2019}', "'");
    let small = text.to_ascii_lowercase();
    let after = BEFORE_NAME
        .iter()
        .filter_map(|b| small.find(b).map(|i| i + b.len()))
        .min();
    if let Some(at) = after {
        let mut name = Vec::new();
        for word in text[at..].split_whitespace().take(3) {
            let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
            if !bare.starts_with(|c: char| c.is_uppercase() || c.is_numeric()) {
                break;
            }
            name.push(bare);
            if word.ends_with(['.', ',', '!', '?', ';', ':']) {
                break;
            }
        }
        if !name.is_empty() {
            return name.join(" ");
        }
    }
    // The address of a web page is the next best.
    let page = small.split_whitespace().find_map(|w| w.split_once(".com"));
    let name = page.map(|(name, _)| name.rsplit(['.', '/', '@']).next().unwrap_or_default());
    let mut name = name.unwrap_or_default().chars();
    name.next().map_or(String::new(), |c| {
        c.to_uppercase().chain(name).collect::<String>()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(ads: &[(usize, &str)]) -> Vec<Segment> {
        (0..180)
            .map(|i| Segment {
                start: i as f64 * 10.0,
                end: i as f64 * 10.0 + 9.5,
                text: ads
                    .iter()
                    .find(|a| a.0 == i)
                    .map_or("Then we went up the old line to the sea.", |a| a.1)
                    .into(),
            })
            .collect()
    }

    /// Half an hour that sounds the same but for some stretches.
    fn wave(others: &[(usize, usize, u8)]) -> Wave {
        let mut bodies: Vec<u8> = (0..1800).map(|i| 90 + (i * 7 % 20) as u8).collect();
        for (from, to, v) in others {
            bodies[*from..*to].fill(*v);
        }
        Wave {
            length: 1800.0,
            peaks: bodies.clone(),
            bodies,
        }
    }

    #[test]
    fn what_is_said_gives_an_ad_away() {
        let words = talk(&[
            (30, "This show is brought to you by Rail Lantern, the best."),
            (31, "Go to raillantern.com and look around."),
            (33, "Use code TRAIN for ten percent off."),
            // One of them alone is no ad.
            (90, "You can visit the museum on Sundays."),
        ]);
        let found = suspects(&words, None, vec![]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].start, found[0].end), (300.0, 339.5));
        assert_eq!(found[0].sponsor, "Rail Lantern");
    }

    #[test]
    fn a_stretch_that_sounds_different_stands_out() {
        let quiet = wave(&[(400, 460, 30), (1200, 1275, 25), (700, 705, 10)]);
        let found = suspects(&[], Some(&quiet), vec![]);
        assert_eq!(found.len(), 2, "{found:?}");
        for (spot, (from, to)) in found.iter().zip([(400.0, 460.0), (1200.0, 1275.0)]) {
            assert!((spot.start - from).abs() < 1.5 && (spot.end - to).abs() < 1.5);
        }
        assert_eq!(suspects(&[], Some(&wave(&[])), vec![]), []);
        // The words say that it is one, and the sound where it ends.
        let words = talk(&[(42, "Use promo code LAMP for a free trial.")]);
        let found = suspects(&words, Some(&quiet), vec![]);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].start, found[0].end), (400.0, 459.5));
    }

    #[test]
    fn too_many_outlines_are_none() {
        let many: Vec<_> = (0..9).map(|i| (i * 180 + 60, i * 180 + 90, 20)).collect();
        assert_eq!(suspects(&[], Some(&wave(&many)), vec![]), []);
        let held = Spot {
            start: 5.0,
            end: 50.0,
            sponsor: "Acme".into(),
        };
        let found = suspects(&[], Some(&wave(&many)), vec![held.clone()]);
        assert_eq!(found, [held]);
    }

    #[test]
    fn the_position_stays_at_the_same_words() {
        let ad = |start, end| Spot {
            start,
            end,
            sponsor: String::new(),
        };
        // 30 and 40 seconds are gone, with a second of another sound in each place.
        let ads = [ad(100.0, 130.0), ad(300.0, 340.0)];
        let store = Store::in_memory().unwrap();
        let key = EpisodeKey {
            slug: "a".into(),
            episode_id: "1".into(),
        };
        for (position, now) in [(50.0, 50.0), (110.0, 101.0), (200.0, 171.0), (400.0, 332.0)] {
            let heard = Listened {
                position,
                duration: 600.0,
                finished: false,
            };
            store.save_listened("s", &key, heard).unwrap();
            let moved = store.move_after_cut("s", &key, &ads, (600.0, 532.0));
            let moved = moved.unwrap().unwrap();
            assert_eq!((moved.position, moved.duration), (now, 532.0));
        }
        // It is of the new audio already.
        let again = store.move_after_cut("s", &key, &ads, (600.0, 532.0));
        assert_eq!(again.unwrap(), None);
    }

    #[test]
    fn marks_hold_on_to_sentences() {
        let spots = Spots {
            all: vec![],
            starts: vec![0.0, 10.0, 41.0],
            ends: vec![9.5, 40.0, 60.0],
        };
        assert_eq!(spots.snap(11.5, true, 2.0), 10.0);
        assert_eq!(spots.snap(15.0, true, 2.0), 15.0);
        assert_eq!(spots.snap(39.0, false, 2.0), 40.0);
        let first = spots.guess(14.0, 60.0);
        assert_eq!((first.start, first.end), (10.0, 40.0));
        let last = spots.guess(59.0, 60.0);
        assert_eq!((last.start, last.end), (41.0, 60.0));
        let plain = Spots::default().guess(100.0, 400.0);
        assert_eq!((plain.start, plain.end), (100.0, 130.0));
    }

    #[test]
    fn a_name_is_read_from_the_words() {
        assert_eq!(sponsor("Support comes from Acme. Go there."), "Acme");
        assert_eq!(sponsor("Head to shop.boltbox.com/rail now"), "Boltbox");
        assert_eq!(sponsor("Nothing here"), "");
        assert_eq!(sponsor("Brought to you by listeners like you"), "");
    }
}
