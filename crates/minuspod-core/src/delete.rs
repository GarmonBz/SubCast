use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};

use crate::{Client, Download, EpisodeKey, Error, Store, client::BULK_LIMIT};

/// How often to wait when the server says that there were too many calls.
const PATIENCE: u32 = 4;

#[derive(Debug, Clone)]
pub struct DeleteTarget {
    pub key: EpisodeKey,
    /// The copy on this device, when there is one.
    pub download: Option<Download>,
}

/// What really happened. The two places are independent: one can fail and the other succeed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeleteReport {
    pub device_deleted: usize,
    pub device_freed_bytes: u64,
    pub server_deleted: usize,
    pub server_freed_mb: f64,
    /// Episodes the server left alone, for example because they are being processed.
    pub server_skipped: usize,
    pub errors: Vec<String>,
    /// The episodes that are gone from the device or the server.
    pub deleted: Vec<EpisodeKey>,
}

/// Deletes episodes from this device, the server, or both.
pub async fn delete(
    client: &Client,
    store: &Store,
    targets: &[DeleteTarget],
    from_device: bool,
    from_server: bool,
) -> DeleteReport {
    let mut report = DeleteReport::default();
    if from_device {
        for d in targets.iter().filter_map(|t| t.download.as_ref()) {
            match store.delete(client.address(), d) {
                Ok(()) => {
                    report.device_deleted += 1;
                    report.device_freed_bytes += d.bytes;
                    report.deleted.push(d.key.clone());
                }
                Err(e) => report.errors.push(format!("{}: {e}", d.title)),
            }
        }
    }
    if from_server {
        delete_from_server(client, targets, &mut report).await;
    }
    report
}

async fn delete_from_server(client: &Client, targets: &[DeleteTarget], report: &mut DeleteReport) {
    // One call per feed, because the server allows only 5 bulk calls a minute.
    let mut by_feed: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for t in targets {
        by_feed
            .entry(&t.key.slug)
            .or_default()
            .push(&t.key.episode_id);
    }
    for (slug, ids) in by_feed {
        for ids in ids.chunks(BULK_LIMIT) {
            match patiently(client, slug, ids).await {
                Ok(r) => {
                    let left: HashSet<_> =
                        r.skipped_episodes.iter().map(|s| &*s.episode_id).collect();
                    // Older servers count what they skip without naming it.
                    if left.len() == r.skipped as usize {
                        let gone = ids.iter().filter(|id| !left.contains(**id));
                        report.deleted.extend(gone.map(|id| EpisodeKey {
                            slug: slug.to_owned(),
                            episode_id: (*id).to_owned(),
                        }));
                    }
                    report.server_skipped += r.skipped as usize;
                    report.server_deleted += r.queued as usize;
                    report.server_freed_mb += r.freed_mb;
                    report.errors.extend(r.errors);
                }
                Err(e) => report.errors.push(e.to_string()),
            }
        }
    }
}

/// Episodes of many podcasts take many calls, so wait for the next minute when told to.
async fn patiently(client: &Client, slug: &str, ids: &[&str]) -> crate::Result<crate::BulkResult> {
    let mut waits = 0;
    loop {
        match client.delete_processed(slug, ids).await {
            Err(Error::RateLimited { retry_after_secs }) if waits < PATIENCE => {
                waits += 1;
                let wait = retry_after_secs.unwrap_or(20).clamp(1, 65);
                tokio::time::sleep(Duration::from_secs(wait)).await;
            }
            other => return other,
        }
    }
}
