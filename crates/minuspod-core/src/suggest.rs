//! Podcasts like the ones that are followed, for the top of Discover.
//!
//! Apple is only asked for the chart of a category. It never hears which podcasts are followed.

use std::{collections::HashSet, time::SystemTime};

use tokio::task::JoinSet;

use crate::{Client, Directory, Feed, GENRES, Show};

/// So many podcasts are looked at for their category, at most.
const LOOKED_AT: usize = 12;
/// How many of them at a time, because the server reads a whole feed for each.
const AT_ONCE: usize = 4;
/// Only the top of a chart is offered.
const TOP: usize = 15;
const EACH: usize = 3;

/// Popular podcasts of the same category as one that is followed.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    /// The followed podcast.
    pub slug: String,
    pub genre: u32,
    /// Three, or fewer if the chart has no more. Never empty.
    pub shows: Vec<Show>,
}

/// The chart that fits a podcast's categories.
pub fn genre_of(categories: &[String]) -> Option<u32> {
    let named = |c: &String| GENRES.iter().find(|(_, name)| c == name);
    categories.iter().find_map(named).map(|(id, _)| *id)
}

/// The same feed is often written with http or https, or with a slash at the end.
pub fn feed_id(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    let bare = url.split_once("://").map_or(url, |(_, rest)| rest);
    bare.to_lowercase()
}

/// Changes at midnight UTC, and the suggestions with it.
pub fn today() -> usize {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() / 86400) as usize
}

/// Up to `count` suggestions of different categories. `recent` has the podcasts that were heard
/// last, first. What cannot be loaded is left out, so the list can be empty.
pub async fn suggest(
    client: &Client,
    directory: &Directory,
    feeds: &[Feed],
    recent: &[String],
    country: &str,
    count: usize,
    day: usize,
) -> Vec<Suggestion> {
    let place = |f: &&Feed| recent.iter().position(|slug| *slug == f.slug);
    let mut order: Vec<_> = feeds.iter().collect();
    order.sort_by_key(|f| place(f).unwrap_or(usize::MAX));
    order.truncate(LOOKED_AT);
    if order.is_empty() {
        return Vec::new();
    }
    let start = day % order.len();
    order.rotate_left(start);

    let mut chosen: Vec<(String, u32)> = Vec::new();
    for some in order.chunks(AT_ONCE) {
        let mut asked = JoinSet::new();
        for (i, feed) in some.iter().enumerate() {
            let (client, feed) = (client.clone(), Feed::clone(feed));
            asked.spawn(async move {
                let found = client.show_details(&feed).await.ok()?;
                Some((i, feed.slug, genre_of(&found.show.categories)?))
            });
        }
        let mut found: Vec<_> = asked.join_all().await.into_iter().flatten().collect();
        found.sort_by_key(|(i, ..)| *i);
        for (_, slug, genre) in found {
            if chosen.iter().all(|(_, g)| *g != genre) {
                chosen.push((slug, genre));
            }
        }
        if chosen.len() >= count {
            break;
        }
    }
    chosen.truncate(count);

    let mut followed: HashSet<_> = feeds.iter().map(|f| feed_id(&f.source_url)).collect();
    let mut out = Vec::new();
    for (slug, genre) in chosen {
        let Ok(chart) = directory.top(country, Some(genre)).await else {
            continue;
        };
        let shows = pick(chart, &followed, day);
        followed.extend(shows.iter().map(|s| feed_id(&s.feed_url)));
        if !shows.is_empty() {
            out.push(Suggestion { slug, genre, shows });
        }
    }
    out
}

/// Other shows every day, so that Discover does not always look the same.
fn pick(chart: Vec<Show>, followed: &HashSet<String>, day: usize) -> Vec<Show> {
    let new = |s: &Show| !followed.contains(&feed_id(&s.feed_url));
    let top: Vec<_> = chart.into_iter().filter(new).take(TOP).collect();
    let sets = (top.len() / EACH).max(1);
    let from = day % sets * EACH;
    top.into_iter().skip(from).take(EACH).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_day_brings_other_shows_that_are_not_followed_yet() {
        let show = |n: usize| Show {
            title: n.to_string(),
            feed_url: format!("https://{n}.test/rss"),
            ..Show::default()
        };
        let chart: Vec<_> = (0..20).map(show).collect();
        let followed = HashSet::from([feed_id("http://1.TEST/rss/")]);
        let on = |chart: &[Show], day| -> Vec<String> {
            let shows = pick(chart.to_vec(), &followed, day);
            shows.into_iter().map(|s| s.title).collect()
        };
        assert_eq!(on(&chart, 0), ["0", "2", "3"]);
        assert_eq!(on(&chart, 1), ["4", "5", "6"]);
        assert_eq!(on(&chart, 5), on(&chart, 0));
        assert_eq!(on(&chart[..3], 7), ["0", "2"]);
        assert!(on(&[], 3).is_empty());
    }

    #[test]
    fn white_text_can_be_read_on_every_category() {
        for ((_, name), color) in GENRES.iter().zip(crate::GENRE_COLORS) {
            let part = |shift: u32| {
                let c = f64::from(color >> shift & 0xFF) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            let light = 0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0);
            let contrast = 1.05 / (light + 0.05);
            assert!(contrast >= 4.5, "{name} {contrast:.1}");
        }
    }
}
