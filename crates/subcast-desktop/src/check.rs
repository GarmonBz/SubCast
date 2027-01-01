//! `subcast --check`: reads from the saved server and reports what the app makes of the answers.
//! It changes nothing on the server, and prints no token, address or titles.

use std::collections::BTreeMap;

use minuspod_core::{Client, EpisodeQuery, Error};

use crate::config;

const FEEDS: usize = 5;

#[tokio::main(flavor = "current_thread")]
pub async fn run() {
    let Some(address) = config::load_server(&config::data_dir()) else {
        println!("No saved server. Connect in the app first, then run this again.");
        return;
    };
    let token = config::load_token(&address);
    println!(
        "Token saved: {}",
        if token.is_some() { "yes" } else { "no" }
    );
    let client = match Client::new(&address, token) {
        Ok(client) => client,
        Err(e) => return println!("Client: {e}"),
    };
    let feeds = show("Podcasts", client.feeds().await, |f| {
        let mut types = BTreeMap::new();
        for feed in f {
            *types.entry(format!("{:?}", feed.feed_type)).or_insert(0) += 1;
        }
        format!("{}, types {types:?}", f.len())
    });
    let started = std::time::Instant::now();
    let released = client.new_releases(crate::app::RELEASES_PER_FEED).await;
    show("New releases", released, |all| {
        let ready = all.iter().filter(|e| e.is_ready()).count();
        let dated = all.iter().filter(|e| e.published.is_some()).count();
        format!(
            "{}, {ready} ready, {dated} with a date, took {:.1?}",
            all.len(),
            started.elapsed()
        )
    });
    show("Processing", client.status_in_order().await, |s| {
        let stages: Vec<_> = s.jobs.iter().map(|j| &j.stage).collect();
        format!(
            "{} running {stages:?}, {} queued",
            s.jobs.len(),
            s.queued_episodes.len()
        )
    });
    show(
        "Cut review",
        client.cuts(minuspod_core::CutKind::Held, 1).await,
        |p| {
            let originals = p.cuts.iter().filter(|c| c.original).count();
            format!(
                "{} waiting, {} listed, {originals} with the original",
                p.waiting,
                p.cuts.len()
            )
        },
    );
    show("Pause state", client.admission().await, |a| {
        format!("{a:?}")
    });
    for (i, feed) in feeds.unwrap_or_default().iter().take(FEEDS).enumerate() {
        show(
            &format!("Podcast {i} cover"),
            client.artwork(&feed.slug).await,
            |art| match art {
                Some(bytes) => format!("{} bytes, starts {:02x?}", bytes.len(), bytes.get(..4)),
                None => format!("none (server says it has one: {})", feed.has_artwork),
            },
        );
        // Reads the feed made for podcast apps, as any of them would.
        show(
            &format!("Podcast {i} details"),
            client.show_details(feed).await,
            |d| {
                let filled = |f: fn(&minuspod_core::Details) -> bool| {
                    d.episodes.values().filter(|e| f(e)).count()
                };
                format!(
                    "author {}, about {}, website {}, {} categories, {} people, {} other tags; \
                     {} episodes in the feed, {} with notes, {} with a number",
                    !d.show.author.is_empty(),
                    !d.show.description.is_empty(),
                    !d.show.link.is_empty(),
                    d.show.categories.len(),
                    d.show.people.len(),
                    d.show.other.len(),
                    d.episodes.len(),
                    filled(|e| !e.description.is_empty()),
                    filled(|e| e.number.is_some()),
                )
            },
        );
        let query = EpisodeQuery {
            slug: feed.slug.clone(),
            ..Default::default()
        };
        let page = show(
            &format!("Podcast {i} episodes"),
            client.episodes(&query, 0, 100).await,
            |p| {
                let mut states = BTreeMap::new();
                for e in &p.episodes {
                    *states
                        .entry(format!("{:?}/{:?}", e.status, e.job_state))
                        .or_insert(0) += 1;
                }
                let has = |f: fn(&minuspod_core::Episode) -> bool| {
                    p.episodes.iter().filter(|e| f(e)).count()
                };
                format!(
                    "{} of {}, {states:?}, {} with a length, {} with a date, {} with their own cover",
                    p.episodes.len(),
                    p.total,
                    has(|e| e.duration().is_some()),
                    has(|e| e
                        .published
                        .as_deref()
                        .and_then(crate::format::date)
                        .is_some()),
                    has(|e| e.artwork_thumb_url.is_some()),
                )
            },
        );
        let ready = page.iter().flat_map(|p| &p.episodes).find(|e| e.is_ready());
        if let Some(e) = ready {
            let details = client.episode_details(feed, &e.episode_id).await;
            show(&format!("Podcast {i} one episode"), details, |(_, d)| {
                format!(
                    "notes {}, {} chapters, transcript {}",
                    !d.description.is_empty(),
                    d.chapters.len(),
                    !d.transcript.is_empty()
                )
            });
        }
        let own = page.and_then(|p| {
            p.episodes
                .into_iter()
                .find(|e| e.artwork_thumb_url.is_some())
        });
        if let Some(e) = own {
            let art = client.episode_artwork(&feed.slug, &e.episode_id).await;
            show(&format!("Podcast {i} episode cover"), art, |a| {
                format!("{} bytes", a.as_ref().map_or(0, Vec::len))
            });
        }
    }
}

fn show<T>(what: &str, result: Result<T, Error>, describe: impl Fn(&T) -> String) -> Option<T> {
    match result {
        Ok(value) => {
            println!("ok    {what}: {}", describe(&value));
            Some(value)
        }
        Err(e) => {
            println!("FAIL  {what}: {e}");
            None
        }
    }
}
