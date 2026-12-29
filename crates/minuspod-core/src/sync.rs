//! Shares listening progress with the other devices, as `docs/listening-sync.md` describes. This device
//! always works from its own store. What changed offline waits there until it can be sent.

use listening_protocol::{Answer, Heard, HeardPart, LIMIT, Progress, Queued, Request, UpNext};
use rusqlite::{OptionalExtension, params};

use crate::{Client, EpisodeKey, Error, FILES, Result, Store, store::now_ms, things};

/// Changes on their way, with what tells whether they changed again meanwhile.
struct Outbox {
    request: Request,
    /// Whether this is the first exchange with this collection.
    first: bool,
    /// The rows as the database has their time, in the order of `request.episodes`.
    times: Vec<f64>,
}

/// Sends what changed here and takes in what changed elsewhere. `server` is the MinusPod address that
/// the progress is filed under, and `client` leads to whoever keeps it for all devices: that server
/// itself or a SubCast sync service.
///
/// Returns the episodes whose progress changed, or None if nothing did, neither Up next nor
/// the statistics.
pub async fn sync(client: &Client, store: &Store, server: &str) -> Result<Option<Vec<EpisodeKey>>> {
    store.begin_sync(server, client.address())?;
    let own = client.address() == server;
    let device = store.device()?;
    let (mut changed, mut any) = (Vec::new(), false);
    // Far more rounds than any real library needs, in case a server never says that it is done.
    for _ in 0..1000 {
        let outbox = store.outbox(server)?;
        let sent = &outbox.request;
        let heard = sent.heard.as_ref().map_or(0, |h| h.days.len());
        let full = sent.episodes.len() == LIMIT;
        let answer = if own {
            client.minuspod_sync(&outbox.request, &device).await?
        } else {
            client.listening_sync(&outbox.request).await?
        };
        // A server without statistics must not be asked for the same again and again.
        let full = full || heard == LIMIT && answer.heard.is_some();
        let more = answer.more;
        let took = store.take_in(server, &outbox, answer)?;
        any |= took.up_next || took.heard || took.things || !took.episodes.is_empty();
        changed.extend(took.episodes);
        if !(more || full || took.again) {
            return Ok(any.then_some(changed));
        }
    }
    Err(Error::Decode("Syncing did not come to an end.".into()))
}

struct Took {
    episodes: Vec<EpisodeKey>,
    up_next: bool,
    heard: bool,
    things: bool,
    again: bool,
}

impl Store {
    /// Whether there is anything here that other devices do not have yet.
    pub fn has_unsynced(&self, server: &str) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        things::compare(&tx, server)?;
        tx.commit()?;
        Ok(conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM listened WHERE server = ?1 AND synced = 0 AND slug <> ?2)
                 OR EXISTS (SELECT 1 FROM up_next_changed WHERE server = ?1)
                 OR EXISTS (SELECT 1 FROM things WHERE server = ?1 AND synced = 0)
                     AND EXISTS (SELECT 1 FROM sync_state WHERE server = ?1 AND things_kept = 1)",
            [server, FILES],
            |r| r.get(0),
        )?)
    }

    /// This device's random name.
    fn device(&self) -> Result<String> {
        let conn = self.conn();
        Ok(conn.query_row("SELECT id FROM device", [], |r| r.get(0))?)
    }

    /// A new place to share with has none of this device's progress yet.
    fn begin_sync(&self, server: &str, target: &str) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        things::compare(&tx, server)?;
        let known = tx.query_row(
            "SELECT 1 FROM sync_state WHERE server = ?1 AND target = ?2",
            [server, target],
            |_| Ok(()),
        );
        if known.optional()?.is_none() {
            offer_all(&tx, server)?;
            tx.execute(
                "INSERT OR REPLACE INTO sync_state (server, target) VALUES (?1, ?2)",
                [server, target],
            )?;
            offer_up_next(&tx, server)?;
        }
        Ok(tx.commit()?)
    }

    fn outbox(&self, server: &str) -> Result<Outbox> {
        let conn = self.conn();
        let (since, first, cursor): (i64, bool, i64) = conn.query_row(
            "SELECT cursor, library = '', heard_cursor FROM sync_state WHERE server = ?1",
            [server],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let mut stmt = conn.prepare(
            "SELECT l.slug, l.episode_id, l.position, l.duration, l.finished, l.updated_at,
                    coalesce(k.title, ''), coalesce(k.podcast, '')
             FROM listened l LEFT JOIN known k USING (server, slug, episode_id)
             WHERE l.server = ?1 AND l.synced = 0 AND l.slug <> ?3 ORDER BY l.updated_at LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![server, LIMIT as i64, FILES], |r| {
            let time: f64 = r.get(5)?;
            let progress = Progress {
                slug: r.get(0)?,
                episode_id: r.get(1)?,
                position: r.get(2)?,
                duration: r.get(3)?,
                finished: r.get(4)?,
                changed_at: to_ms(time),
                title: r.get(6)?,
                podcast: r.get(7)?,
            };
            Ok((progress, time))
        })?;
        let (episodes, times) = rows
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .unzip();
        let sql = "SELECT at FROM up_next_changed WHERE server = ?1";
        let changed_at = conn.query_row(sql, [server], |r| r.get(0)).optional()?;
        // Until the first answer it is not known whether there is a list to join this one with.
        let up_next = match changed_at.filter(|_| !first) {
            Some(changed_at) => {
                let mut stmt = conn.prepare(
                    "SELECT u.slug, u.episode_id, coalesce(k.title, ''), coalesce(k.podcast, ''),
                            k.duration
                     FROM up_next u LEFT JOIN known k USING (server, slug, episode_id)
                     WHERE u.server = ?1 AND u.slug <> ?3 ORDER BY u.place LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![server, LIMIT as i64, FILES], |r| {
                    Ok(Queued {
                        slug: r.get(0)?,
                        episode_id: r.get(1)?,
                        title: r.get(2)?,
                        podcast: r.get(3)?,
                        duration: r.get(4)?,
                    })
                })?;
                Some(UpNext {
                    changed_at,
                    episodes: rows.collect::<rusqlite::Result<_>>()?,
                })
            }
            None => None,
        };
        let mut stmt = conn.prepare(
            "SELECT device, day, slug, listened, faster, skipped, ads, trimmed FROM heard
             WHERE server = ?1 AND synced = 0 AND slug <> ?3 ORDER BY day LIMIT ?2",
        )?;
        let days = stmt.query_map(params![server, LIMIT as i64, FILES], |r| {
            Ok(Heard {
                device: r.get(0)?,
                day: r.get(1)?,
                slug: r.get(2)?,
                listened: r.get(3)?,
                faster: r.get(4)?,
                skipped: r.get(5)?,
                ads: r.get(6)?,
                trimmed: r.get(7)?,
            })
        })?;
        let days = days.collect::<rusqlite::Result<_>>()?;
        Ok(Outbox {
            first,
            request: Request {
                now: now_ms(),
                since,
                episodes,
                up_next,
                heard: Some(HeardPart { cursor, days }),
                things: Some(things::outbox(&conn, server)?),
            },
            times,
        })
    }

    /// Whatever changed here while the request was on its way stays as it is and goes out next time,
    /// unless what came in is newer. The server would refuse it then, without a word.
    fn take_in(&self, server: &str, sent: &Outbox, answer: Answer) -> Result<Took> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let library: String = tx.query_row(
            "SELECT library FROM sync_state WHERE server = ?1",
            [server],
            |r| r.get(0),
        )?;
        if !library.is_empty() && library != answer.library {
            // The server lost what it had, so everything has to go there once more.
            offer_all(&tx, server)?;
            tx.execute(
                "UPDATE sync_state SET library = '', cursor = 0, heard_cursor = 0,
                     things_cursor = 0, things_kept = 0 WHERE server = ?1",
                [server],
            )?;
            offer_up_next(&tx, server)?;
            tx.commit()?;
            return Ok(Took {
                episodes: Vec::new(),
                up_next: false,
                heard: false,
                things: false,
                again: true,
            });
        }
        for (e, time) in sent.request.episodes.iter().zip(&sent.times) {
            tx.execute(
                "UPDATE listened SET synced = 1 WHERE server = ?1 AND slug = ?2 AND episode_id = ?3
                 AND updated_at = ?4 AND position = ?5 AND finished = ?6",
                params![server, e.slug, e.episode_id, time, e.position, e.finished],
            )?;
        }
        let clock = now_ms() - answer.now;
        let mut episodes = Vec::new();
        for e in &answer.episodes {
            remember(
                &tx,
                server,
                &e.slug,
                &e.episode_id,
                &e.title,
                &e.podcast,
                None,
            )?;
            let n = tx.execute(
                "INSERT INTO listened
                     (server, slug, episode_id, position, duration, finished, updated_at, synced)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)
                 ON CONFLICT (server, slug, episode_id) DO UPDATE SET
                     position = excluded.position, finished = excluded.finished,
                     duration = coalesce(nullif(excluded.duration, 0), duration),
                     updated_at = excluded.updated_at, synced = 1
                 WHERE (synced = 1 OR excluded.updated_at > updated_at)
                     AND (synced, position, finished, duration) IS NOT (1, excluded.position,
                         excluded.finished, coalesce(nullif(excluded.duration, 0), duration))",
                params![
                    server,
                    e.slug,
                    e.episode_id,
                    e.position,
                    e.duration,
                    e.finished,
                    to_julian(e.changed_at.saturating_add(clock))
                ],
            )?;
            if n > 0 {
                episodes.push(EpisodeKey {
                    slug: e.slug.clone(),
                    episode_id: e.episode_id.clone(),
                });
            }
        }

        let changed: Option<i64> = tx
            .query_row(
                "SELECT at FROM up_next_changed WHERE server = ?1",
                [server],
                |r| r.get(0),
            )
            .optional()?;
        let first = sent.first;
        let sent_list = sent.request.up_next.as_ref().map(|u| u.changed_at);
        let untouched = changed.is_none() || changed == sent_list;
        if untouched {
            tx.execute("DELETE FROM up_next_changed WHERE server = ?1", [server])?;
        }
        let mut up_next = false;
        if let Some(list) = answer.up_next.filter(|_| untouched || first) {
            // On the first meeting nobody's list is newer, so this device's episodes go at the end.
            // The joined list is the newest one.
            if !untouched {
                tx.execute(
                    "UPDATE up_next_changed SET at = ?2 WHERE server = ?1",
                    params![server, now_ms()],
                )?;
                tx.execute(
                    "UPDATE up_next SET place = place + 1000000 WHERE server = ?1",
                    [server],
                )?;
                for q in &list.episodes {
                    tx.execute(
                        "DELETE FROM up_next WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
                        [server, &q.slug, &q.episode_id],
                    )?;
                }
            } else {
                // Files of the listener's own are on no other device, so they stay, at the end.
                tx.execute(
                    "DELETE FROM up_next WHERE server = ?1 AND slug <> ?2",
                    [server, FILES],
                )?;
                tx.execute(
                    "UPDATE up_next SET place = place + 1000000 WHERE server = ?1",
                    [server],
                )?;
            }
            for (place, q) in list.episodes.iter().enumerate() {
                remember(
                    &tx,
                    server,
                    &q.slug,
                    &q.episode_id,
                    &q.title,
                    &q.podcast,
                    q.duration,
                )?;
                tx.execute(
                    "INSERT INTO up_next (server, place, slug, episode_id) VALUES (?1, ?2, ?3, ?4)",
                    params![server, place as i64, q.slug, q.episode_id],
                )?;
            }
            up_next = true;
        }
        // A server without statistics leaves them waiting here for one that has them.
        let mut heard = false;
        if let Some(part) = answer.heard {
            for h in sent.request.heard.iter().flat_map(|h| &h.days) {
                tx.execute(
                    "UPDATE heard SET synced = 1 WHERE server = ?1 AND device = ?2 AND day = ?3
                     AND slug = ?4 AND (listened, faster, skipped, ads, trimmed) = (?5, ?6, ?7, ?8, ?9)",
                    params![
                        server, h.device, h.day, h.slug, h.listened, h.faster, h.skipped, h.ads, h.trimmed
                    ],
                )?;
            }
            for h in &part.days {
                heard |= take_heard(&tx, server, h)?;
            }
            tx.execute(
                "UPDATE sync_state SET heard_cursor = ?2 WHERE server = ?1",
                params![server, part.cursor],
            )?;
        }
        let (things, unsent) = match &answer.things {
            Some(part) => {
                let sent = sent.request.things.iter().flat_map(|t| &t.items);
                let sent: Vec<_> = sent.cloned().collect();
                things::take_in(&tx, server, &sent, part, clock)?
            }
            None => (false, false),
        };
        tx.execute(
            "UPDATE sync_state SET library = ?2, cursor = ?3 WHERE server = ?1",
            params![server, answer.library, answer.cursor],
        )?;
        tx.commit()?;
        Ok(Took {
            episodes,
            up_next,
            heard,
            things,
            // A list from before the first answer still has to go out.
            again: first && !untouched || unsent,
        })
    }
}

/// Has all progress and statistics go out once more, also what came from other devices: one of them
/// may be gone for good.
fn offer_all(tx: &rusqlite::Transaction, server: &str) -> Result<()> {
    for table in ["listened", "heard", "things"] {
        let sql = format!("UPDATE {table} SET synced = 0 WHERE server = ?1");
        tx.execute(&sql, [server])?;
    }
    Ok(())
}

/// Keeps what a device counted. Counts only go up, so a late message changes nothing. Returns whether
/// this is news here.
fn take_heard(tx: &rusqlite::Transaction, server: &str, h: &Heard) -> Result<bool> {
    let n = tx.execute(
        "INSERT INTO heard (server, device, day, slug, listened, faster, skipped, ads, trimmed, synced)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1)
         ON CONFLICT (server, device, day, slug) DO UPDATE SET
             listened = max(listened, excluded.listened), faster = max(faster, excluded.faster),
             skipped = max(skipped, excluded.skipped), ads = max(ads, excluded.ads),
             trimmed = max(trimmed, excluded.trimmed)
         WHERE excluded.listened > listened OR excluded.faster > faster
             OR excluded.skipped > skipped OR excluded.ads > ads
             OR excluded.trimmed > trimmed",
        params![
            server, h.device, h.day, h.slug, h.listened, h.faster, h.skipped, h.ads, h.trimmed
        ],
    )?;
    Ok(n > 0)
}

/// Has the list go out although it did not change, unless it is empty.
fn offer_up_next(tx: &rusqlite::Transaction, server: &str) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO up_next_changed (server, at)
         SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM up_next WHERE server = ?1)",
        params![server, now_ms()],
    )?;
    Ok(())
}

/// Keeps a name for the lists, unless this device already has one.
pub(crate) fn remember(
    tx: &rusqlite::Transaction,
    server: &str,
    slug: &str,
    id: &str,
    title: &str,
    podcast: &str,
    duration: Option<f64>,
) -> Result<()> {
    if !title.is_empty() {
        tx.execute(
            "INSERT OR IGNORE INTO known (server, slug, episode_id, title, podcast, duration)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![server, slug, id, title, podcast, duration],
        )?;
    }
    Ok(())
}

/// The store has times as SQLite's day numbers.
pub(crate) fn to_ms(julian: f64) -> i64 {
    ((julian - 2_440_587.5) * 86_400_000.0).round() as i64
}

pub(crate) fn to_julian(ms: i64) -> f64 {
    ms as f64 / 86_400_000.0 + 2_440_587.5
}
