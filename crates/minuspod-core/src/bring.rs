//! Takes the podcasts of a MinusPod server along when the app reads the publishers' feeds itself.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use tokio::{sync::Semaphore, task::JoinSet};

use crate::{
    Client, Episode, EpisodeInfo, EpisodeKey, EpisodeQuery, Feed, Listened, Mark, Mode, PUBLISHERS,
    Result, Store, feed_id, when,
};

/// How many podcasts are copied at the same time.
const AT_ONCE: usize = 6;
const PAGE: u32 = 100;
/// Two episodes with one title are the same if they came out this close together.
const DAYS_APART: i64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Brought {
    /// Podcasts that are followed now and were not before.
    pub podcasts: u32,
    pub failed: u32,
    /// Episodes that got a star, their place or a played mark.
    pub episodes: u32,
}

/// Those of the server that are not followed yet.
pub fn still_to_bring(on_server: &[Feed], here: &[Feed]) -> usize {
    let here: HashSet<_> = here.iter().map(|f| feed_id(&f.source_url)).collect();
    let mut missing: HashSet<_> = on_server.iter().map(|f| feed_id(&f.source_url)).collect();
    missing.retain(|id| !id.is_empty() && !here.contains(id));
    missing.len()
}

/// Follows what the server follows, and copies stars, archived episodes and progress where the
/// episodes match. Nothing changes on the server, and what is known here already stays.
///
/// Where the server cut ads the same moment comes later in the publisher's audio, so an episode
/// goes on a little earlier than where it was left.
pub async fn bring_along(server: &Client, store: &Arc<Store>) -> Result<Brought> {
    let own = Client::publishers(store.clone())?;
    let feeds = server.feeds().await?;
    let kept = Arc::new(Kept::of(store, server.address())?);
    let turns = Arc::new(Semaphore::new(AT_ONCE));
    let mut running = JoinSet::new();
    for feed in feeds {
        let (server, own, store) = (server.clone(), own.clone(), store.clone());
        let (kept, turns) = (kept.clone(), turns.clone());
        running.spawn(async move {
            let _turn = turns.acquire_owned().await;
            one(&server, &own, &store, &feed, &kept).await
        });
    }
    let mut sum = Brought::default();
    while let Some(done) = running.join_next().await {
        match done {
            Ok(Ok((new, episodes))) => {
                sum.podcasts += u32::from(new);
                sum.episodes += episodes;
            }
            _ => sum.failed += 1,
        }
    }
    kept.finish(store)?;
    Ok(sum)
}

/// What this device knows about the server's episodes.
struct Kept {
    listened: HashMap<EpisodeKey, Listened>,
    starred: HashSet<EpisodeKey>,
    archived: HashSet<EpisodeKey>,
    /// Started episodes, last played first.
    order: Vec<EpisodeKey>,
    /// Which episode here each of those is.
    found: std::sync::Mutex<HashMap<EpisodeKey, (EpisodeKey, Listened)>>,
}

impl Kept {
    fn of(store: &Store, server: &str) -> Result<Self> {
        let marked =
            |mark| Ok::<_, crate::Error>(store.marked(server, mark)?.into_iter().collect());
        Ok(Self {
            listened: store.listened(server)?,
            starred: marked(Mark::Starred)?,
            archived: marked(Mark::Archived)?,
            order: store.unfinished(server)?,
            found: Default::default(),
        })
    }

    fn of_feed(&self, slug: &str) -> HashSet<&EpisodeKey> {
        let marks = self.starred.iter().chain(&self.archived);
        let all = self.listened.keys().chain(marks);
        all.filter(|k| k.slug == slug).collect()
    }

    /// Saves the places of started episodes, the last played one at the end, so that they are
    /// listed as they were.
    fn finish(&self, store: &Store) -> Result<()> {
        let found = self.found.lock().unwrap_or_else(|e| e.into_inner());
        for old in self.order.iter().rev() {
            if let Some((key, place)) = found.get(old) {
                store.save_listened(PUBLISHERS, key, *place)?;
            }
        }
        Ok(())
    }
}

/// Whether the podcast is new here, and how many of its episodes were marked.
async fn one(
    server: &Client,
    own: &Client,
    store: &Store,
    feed: &Feed,
    kept: &Kept,
) -> Result<(bool, u32)> {
    let id = feed_id(&feed.source_url);
    let there = |feeds: Vec<Feed>| feeds.into_iter().find(|f| feed_id(&f.source_url) == id);
    let before = there(own.feeds().await?);
    let new = before.is_none();
    if new {
        own.add_feed(&feed.source_url, Mode::default()).await?;
    }
    let mut wanted = kept.of_feed(&feed.slug);
    let Some(here) = before.or(there(own.feeds().await?)) else {
        return Ok((new, 0));
    };
    if wanted.is_empty() {
        return Ok((new, 0));
    }
    let mine = all_episodes(own, &here.slug, None).await?;
    let theirs = all_episodes(server, &feed.slug, Some(&mut wanted)).await?;
    let mut by_title: HashMap<String, Vec<&Episode>> = HashMap::new();
    for e in &mine {
        by_title.entry(plain(&e.title)).or_default().push(e);
    }
    let known = store.listened(PUBLISHERS)?;
    let mut count = 0;
    for e in &theirs {
        let old = e.key(&feed.slug);
        let Some(same) = by_title.get(&plain(&e.title)).and_then(|all| same(e, all)) else {
            continue;
        };
        let key = same.key(&here.slug);
        for (all, mark) in [
            (&kept.starred, Mark::Starred),
            (&kept.archived, Mark::Archived),
        ] {
            if all.contains(&old) {
                store.set_mark(PUBLISHERS, &key, mark, true)?;
            }
        }
        if let Some(place) = kept
            .listened
            .get(&old)
            .filter(|_| !known.contains_key(&key))
        {
            // With the ads it is longer.
            let place = Listened {
                duration: same.duration().unwrap_or(place.duration),
                ..*place
            };
            if place.finished {
                store.save_listened(PUBLISHERS, &key, place)?;
            } else {
                let mut found = kept.found.lock().unwrap_or_else(|e| e.into_inner());
                found.insert(old, (key.clone(), place));
            }
        }
        // The lists show episodes from here.
        store.save_known(
            PUBLISHERS,
            &EpisodeInfo {
                key,
                title: same.title.clone(),
                podcast: here.name().to_owned(),
                duration: same.duration(),
            },
        )?;
        count += 1;
    }
    Ok((new, count))
}

/// All episodes of a podcast, or only the wanted ones, which ends the search early.
async fn all_episodes(
    client: &Client,
    slug: &str,
    mut wanted: Option<&mut HashSet<&EpisodeKey>>,
) -> Result<Vec<Episode>> {
    let query = EpisodeQuery {
        slug: slug.to_owned(),
        ..Default::default()
    };
    let (mut all, mut at) = (Vec::new(), 0);
    loop {
        let page = client.episodes(&query, at, PAGE).await?;
        let got = page.episodes.len() as u64;
        at += got;
        match &mut wanted {
            Some(wanted) => {
                let found = page.episodes.into_iter();
                all.extend(found.filter(|e| wanted.remove(&e.key(slug))));
            }
            None => all.extend(page.episodes),
        }
        let done = wanted.as_ref().is_some_and(|w| w.is_empty());
        if done || got == 0 || at >= page.total {
            return Ok(all);
        }
    }
}

fn plain(title: &str) -> String {
    let words: Vec<_> = title.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// The one that came out at the same time. Shows often use a title twice.
fn same<'a>(e: &Episode, all: &[&'a Episode]) -> Option<&'a Episode> {
    let day = |e: &Episode| {
        e.published
            .as_deref()
            .and_then(when::seconds)
            .map(|s| (s / 86400.0) as i64)
    };
    let Some(then) = day(e) else {
        return match all {
            [one] => Some(one),
            _ => None,
        };
    };
    let near = all
        .iter()
        .filter_map(|x| Some(((day(x)? - then).abs(), *x)));
    let near = near.min_by_key(|x| x.0)?;
    (near.0 <= DAYS_APART).then_some(near.1)
}
