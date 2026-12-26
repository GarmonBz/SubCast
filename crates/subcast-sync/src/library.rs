//! The shared progress and how changes from several devices come together: for each episode, and for
//! Up next as a whole, the newest change wins. Statistics are counted by each device for itself.

use std::{
    path::Path,
    sync::{Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use listening_protocol::{
    Answer, Heard, HeardPart, LIMIT, Progress, Request, THING_BYTES, THINGS_BYTES, Thing,
    ThingsPart, UpNext,
};
use rusqlite::{Connection, OptionalExtension, Result, Transaction, params};

pub struct Library(Mutex<Connection>);

pub fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as i64)
}

/// Says what is wrong with a request, if anything is.
pub fn check(req: &Request) -> Result<(), &'static str> {
    let queued = req.up_next.iter().flat_map(|u| &u.episodes);
    if req.episodes.len() > LIMIT || queued.clone().count() > LIMIT {
        return Err("too many episodes at once");
    }
    let progress = req.episodes.iter();
    let ids = (progress.clone().map(|e| (&e.slug, &e.episode_id)))
        .chain(queued.map(|e| (&e.slug, &e.episode_id)));
    for (slug, id) in ids {
        if [slug, id].iter().any(|s| s.is_empty() || s.len() > 200) {
            return Err("invalid slug or episodeId");
        }
    }
    let numbers = progress.flat_map(|e| [e.position, e.duration]);
    if numbers.into_iter().any(|n| !n.is_finite() || n < 0.0) {
        return Err("invalid position or duration");
    }
    let days = req.heard.iter().flat_map(|h| &h.days);
    if days.clone().count() > LIMIT {
        return Err("too many days at once");
    }
    for h in days {
        let named = [&h.device, &h.slug]
            .iter()
            .all(|s| !s.is_empty() && s.len() <= 200);
        let dated = h.day.len() == 10 && h.day.bytes().all(|b| b.is_ascii_digit() || b == b'-');
        let times = [h.listened, h.faster, h.trimmed, h.skipped, h.ads];
        if !named || !dated || times.iter().any(|n| !n.is_finite() || *n < 0.0) {
            return Err("invalid statistics");
        }
    }
    let things = req.things.iter().flat_map(|t| &t.items);
    if things.clone().count() > LIMIT {
        return Err("too many things at once");
    }
    for t in things {
        if t.kind.is_empty() || t.kind.len() > 50 || t.id.is_empty() || t.id.len() > 500 {
            return Err("invalid kind or id");
        }
        let long = |v: &serde_json::Value| v.to_string().len() > THING_BYTES;
        if t.value.as_ref().is_some_and(long) {
            return Err("a value is too long");
        }
    }
    Ok(())
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS library (
                 id TEXT NOT NULL DEFAULT (lower(hex(randomblob(16)))),
                 -- Goes up by one with each change. Devices remember how far they have read.
                 revision INTEGER NOT NULL DEFAULT 0,
                 up_next TEXT,
                 up_next_changed_at INTEGER NOT NULL DEFAULT 0,
                 up_next_revision INTEGER NOT NULL DEFAULT 0
             ) STRICT;
             INSERT INTO library (revision) SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM library);
             CREATE TABLE IF NOT EXISTS progress (
                 slug TEXT NOT NULL,
                 episode_id TEXT NOT NULL,
                 position REAL NOT NULL,
                 duration REAL NOT NULL,
                 finished INTEGER NOT NULL,
                 title TEXT NOT NULL,
                 podcast TEXT NOT NULL,
                 changed_at INTEGER NOT NULL,
                 revision INTEGER NOT NULL,
                 PRIMARY KEY (slug, episode_id)
             ) STRICT;
             CREATE INDEX IF NOT EXISTS progress_by_revision ON progress (revision);
             CREATE TABLE IF NOT EXISTS heard (
                 device TEXT NOT NULL,
                 day TEXT NOT NULL,
                 slug TEXT NOT NULL,
                 listened REAL NOT NULL,
                 faster REAL NOT NULL,
                 skipped REAL NOT NULL,
                 ads REAL NOT NULL,
                 trimmed REAL NOT NULL DEFAULT 0,
                 revision INTEGER NOT NULL,
                 PRIMARY KEY (device, day, slug)
             ) STRICT;
             CREATE INDEX IF NOT EXISTS heard_by_revision ON heard (revision);
             CREATE TABLE IF NOT EXISTS things (
                 kind TEXT NOT NULL,
                 id TEXT NOT NULL,
                 -- JSON, or null for what was deleted.
                 value TEXT,
                 changed_at INTEGER NOT NULL,
                 revision INTEGER NOT NULL,
                 PRIMARY KEY (kind, id)
             ) STRICT;
             CREATE INDEX IF NOT EXISTS things_by_revision ON things (revision);",
        )?;
        // Services from before trimming counted.
        if conn.prepare("SELECT trimmed FROM heard").is_err() {
            let sql = "ALTER TABLE heard ADD COLUMN trimmed REAL NOT NULL DEFAULT 0";
            conn.execute(sql, [])?;
        }
        Ok(Self(Mutex::new(conn)))
    }

    /// Takes in a device's changes and answers with what it does not have yet.
    pub fn sync(&self, req: &Request, now: i64) -> Result<Answer> {
        let mut conn = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let tx = conn.transaction()?;
        // Times count from the server's clock, and nothing can have changed in the future.
        let on_time = |at: i64| at.saturating_add(now.saturating_sub(req.now)).min(now);
        // The device has a wrong idea of these, whatever its cursor says.
        let mut refused = Vec::new();
        for e in &req.episodes {
            let e = Progress {
                changed_at: on_time(e.changed_at),
                ..e.clone()
            };
            let old = find(&tx, &e.slug, &e.episode_id)?;
            match old {
                // Nothing new to tell anybody, but it can now win over changes made before it.
                Some(old) if same(&old, &e) => {
                    tx.execute(
                        "UPDATE progress SET changed_at = max(changed_at, ?3)
                         WHERE slug = ?1 AND episode_id = ?2",
                        params![e.slug, e.episode_id, e.changed_at],
                    )?;
                }
                Some(old) if old.changed_at > e.changed_at => refused.push(old),
                _ => save(&tx, &e)?,
            }
        }
        let mut up_next = read_up_next(&tx, req.since)?;
        if let Some(new) = &req.up_next {
            let at = on_time(new.changed_at);
            let current = read_up_next(&tx, -1)?;
            let same = matches!(&current, Some(old) if old.episodes == new.episodes);
            if same || current.as_ref().is_none_or(|old| old.changed_at <= at) {
                if same {
                    let sql = "UPDATE library SET up_next_changed_at = max(up_next_changed_at, ?1)";
                    tx.execute(sql, [at])?;
                } else {
                    let json = serde_json::to_string(&new.episodes).unwrap_or_default();
                    let revision = next_revision(&tx)?;
                    tx.execute(
                        "UPDATE library SET up_next = ?1, up_next_changed_at = ?2,
                                            up_next_revision = ?3",
                        params![json, at, revision],
                    )?;
                }
                // The sender has it already.
                up_next = None;
            } else {
                up_next = current;
            }
        }

        let heard = match &req.heard {
            Some(part) => {
                for h in &part.days {
                    count(&tx, h)?;
                }
                Some(read_heard(&tx, part.cursor)?)
            }
            None => None,
        };

        let things = match &req.things {
            Some(part) => Some(exchange(&tx, part, on_time)?),
            None => None,
        };

        let mut stmt = tx.prepare(
            "SELECT slug, episode_id, position, duration, finished, title, podcast, changed_at,
                    revision
             FROM progress WHERE revision > ?1 ORDER BY revision LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![req.since, LIMIT as i64 + 1], |r| {
            Ok((progress(r)?, r.get::<_, i64>(8)?))
        })?;
        let mut rows = rows.collect::<Result<Vec<_>>>()?;
        drop(stmt);
        let more = rows.len() > LIMIT;
        rows.truncate(LIMIT);
        let (library, last) = tx.query_row("SELECT id, revision FROM library", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        let cursor = rows.last().filter(|_| more).map_or(last, |(_, rev)| *rev);
        let mut episodes: Vec<_> = rows.into_iter().map(|(e, _)| e).collect();
        refused.retain(|old| !episodes.contains(old));
        episodes.extend(refused);
        tx.commit()?;
        let more = more
            || heard.as_ref().is_some_and(|(_, more)| *more)
            || things.as_ref().is_some_and(|(_, more)| *more);
        Ok(Answer {
            library,
            cursor,
            more,
            now,
            episodes,
            up_next,
            heard: heard.map(|(part, _)| part),
            things: things.map(|(part, _)| part),
        })
    }
}

/// Takes in things and answers with the next ones after the cursor, and whether there are still more.
fn exchange(
    tx: &Transaction,
    part: &ThingsPart,
    on_time: impl Fn(i64) -> i64,
) -> Result<(ThingsPart, bool)> {
    let read = |r: &rusqlite::Row| {
        let value: Option<String> = r.get(2)?;
        Ok(Thing {
            kind: r.get(0)?,
            id: r.get(1)?,
            value: value.and_then(|json| serde_json::from_str(&json).ok()),
            changed_at: r.get(3)?,
        })
    };
    let mut refused = Vec::new();
    for t in &part.items {
        let at = if t.changed_at <= 2 {
            t.changed_at
        } else {
            on_time(t.changed_at)
        };
        let sql = "SELECT kind, id, value, changed_at FROM things WHERE kind = ?1 AND id = ?2";
        let old = tx.query_row(sql, [&t.kind, &t.id], read).optional()?;
        match old {
            Some(old) if old.value == t.value => {
                tx.execute(
                    "UPDATE things SET changed_at = max(changed_at, ?3) WHERE kind = ?1 AND id = ?2",
                    params![t.kind, t.id, at],
                )?;
            }
            Some(old) if old.changed_at > at || old.changed_at == at && at <= 2 => {
                refused.push(old);
            }
            _ => {
                let revision = next_revision(tx)?;
                let json = t.value.as_ref().map(ToString::to_string);
                tx.execute(
                    "INSERT OR REPLACE INTO things (kind, id, value, changed_at, revision)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![t.kind, t.id, json, at, revision],
                )?;
            }
        }
    }
    let mut stmt = tx.prepare(
        "SELECT kind, id, value, changed_at, revision, coalesce(length(value), 0) FROM things
         WHERE revision > ?1 ORDER BY revision LIMIT ?2",
    )?;
    let mut rows = stmt.query(params![part.cursor, LIMIT as i64 + 1])?;
    let (mut items, mut cursor, mut bytes, mut more) = (Vec::new(), part.cursor, 0, false);
    while let Some(r) = rows.next()? {
        bytes += r.get::<_, i64>(5)? as usize;
        if items.len() == LIMIT || !items.is_empty() && bytes > THINGS_BYTES {
            more = true;
            break;
        }
        cursor = r.get(4)?;
        items.push(read(r)?);
    }
    refused.retain(|old| !items.contains(old));
    items.extend(refused);
    Ok((ThingsPart { cursor, items }, more))
}

/// Counts only go up. A repeated or late message therefore changes nothing.
fn count(tx: &Transaction, h: &Heard) -> Result<()> {
    let news = tx.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM heard WHERE device = ?1 AND day = ?2 AND slug = ?3
             AND listened >= ?4 AND faster >= ?5 AND skipped >= ?6 AND ads >= ?7
             AND trimmed >= ?8)",
        params![
            h.device, h.day, h.slug, h.listened, h.faster, h.skipped, h.ads, h.trimmed
        ],
        |r| r.get::<_, bool>(0),
    )?;
    if news {
        let revision = next_revision(tx)?;
        tx.execute(
            "INSERT INTO heard (device, day, slug, listened, faster, skipped, ads, revision,
                                trimmed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (device, day, slug) DO UPDATE SET
                 listened = max(listened, excluded.listened), faster = max(faster, excluded.faster),
                 skipped = max(skipped, excluded.skipped), ads = max(ads, excluded.ads),
                 trimmed = max(trimmed, excluded.trimmed), revision = excluded.revision",
            params![
                h.device, h.day, h.slug, h.listened, h.faster, h.skipped, h.ads, revision,
                h.trimmed
            ],
        )?;
    }
    Ok(())
}

/// The next statistics after a cursor, and whether there are still more.
fn read_heard(tx: &Transaction, since: i64) -> Result<(HeardPart, bool)> {
    let mut stmt = tx.prepare(
        "SELECT device, day, slug, listened, faster, skipped, ads, revision, trimmed FROM heard
         WHERE revision > ?1 ORDER BY revision LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![since, LIMIT as i64 + 1], |r| {
        let heard = Heard {
            device: r.get(0)?,
            day: r.get(1)?,
            slug: r.get(2)?,
            listened: r.get(3)?,
            faster: r.get(4)?,
            skipped: r.get(5)?,
            ads: r.get(6)?,
            trimmed: r.get(8)?,
        };
        Ok((heard, r.get::<_, i64>(7)?))
    })?;
    let mut rows = rows.collect::<Result<Vec<_>>>()?;
    let more = rows.len() > LIMIT;
    rows.truncate(LIMIT);
    let cursor = rows.last().map_or(since, |(_, revision)| *revision);
    let days = rows.into_iter().map(|(h, _)| h).collect();
    Ok((HeardPart { cursor, days }, more))
}

fn same(a: &Progress, b: &Progress) -> bool {
    (a.position, a.duration, a.finished) == (b.position, b.duration, b.finished)
}

fn progress(r: &rusqlite::Row) -> Result<Progress> {
    Ok(Progress {
        slug: r.get(0)?,
        episode_id: r.get(1)?,
        position: r.get(2)?,
        duration: r.get(3)?,
        finished: r.get(4)?,
        title: r.get(5)?,
        podcast: r.get(6)?,
        changed_at: r.get(7)?,
    })
}

fn find(tx: &Transaction, slug: &str, id: &str) -> Result<Option<Progress>> {
    tx.query_row(
        "SELECT slug, episode_id, position, duration, finished, title, podcast, changed_at
         FROM progress WHERE slug = ?1 AND episode_id = ?2",
        [slug, id],
        progress,
    )
    .optional()
}

fn save(tx: &Transaction, e: &Progress) -> Result<()> {
    let revision = next_revision(tx)?;
    // A device that does not know the names must not erase them.
    tx.execute(
        "INSERT INTO progress (slug, episode_id, position, duration, finished, title, podcast,
                               changed_at, revision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (slug, episode_id) DO UPDATE SET
             position = excluded.position, duration = excluded.duration,
             finished = excluded.finished, changed_at = excluded.changed_at,
             revision = excluded.revision,
             title = CASE excluded.title WHEN '' THEN title ELSE excluded.title END,
             podcast = CASE excluded.podcast WHEN '' THEN podcast ELSE excluded.podcast END",
        params![
            e.slug,
            e.episode_id,
            e.position,
            e.duration,
            e.finished,
            short(&e.title),
            short(&e.podcast),
            e.changed_at,
            revision
        ],
    )?;
    Ok(())
}

fn short(text: &str) -> String {
    text.chars().take(500).collect()
}

fn next_revision(tx: &Transaction) -> Result<i64> {
    let sql = "UPDATE library SET revision = revision + 1 RETURNING revision";
    tx.query_row(sql, [], |r| r.get(0))
}

fn read_up_next(tx: &Transaction, since: i64) -> Result<Option<UpNext>> {
    let sql = "SELECT up_next, up_next_changed_at FROM library
               WHERE up_next IS NOT NULL AND up_next_revision > ?1";
    let row = tx.query_row(sql, [since], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)));
    Ok(row.optional()?.map(|(json, changed_at)| UpNext {
        changed_at,
        episodes: serde_json::from_str(&json).unwrap_or_default(),
    }))
}

#[cfg(test)]
mod tests {
    use listening_protocol::Queued;

    use super::*;

    fn library() -> Library {
        Library::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn at(id: &str, position: f64, changed_at: i64) -> Progress {
        Progress {
            slug: "a".into(),
            episode_id: id.into(),
            position,
            changed_at,
            ..Default::default()
        }
    }

    fn send(now: i64, since: i64, episodes: Vec<Progress>) -> Request {
        Request {
            now,
            since,
            episodes,
            ..Default::default()
        }
    }

    fn heard(device: &str, listened: f64) -> Heard {
        Heard {
            device: device.into(),
            day: "2026-12-25".into(),
            slug: "a".into(),
            listened,
            ..Default::default()
        }
    }

    fn count(cursor: i64, days: Vec<Heard>) -> Request {
        Request {
            heard: Some(HeardPart { cursor, days }),
            ..Default::default()
        }
    }

    #[test]
    fn each_device_counts_for_itself_and_never_down() {
        let l = library();
        let ask = |cursor, days| l.sync(&count(cursor, days), 0).unwrap().heard.unwrap();
        ask(0, vec![heard("pc", 60.0)]);
        ask(0, vec![heard("phone", 30.0)]);
        // A late message with an older count, and a repeated one.
        let first = ask(0, vec![heard("pc", 40.0), heard("phone", 30.0)]);
        assert_eq!(first.days, [heard("pc", 60.0), heard("phone", 30.0)]);
        assert!(ask(first.cursor, vec![]).days.is_empty());
        assert_eq!(
            ask(first.cursor, vec![heard("pc", 90.0)]).days,
            [heard("pc", 90.0)]
        );
        // An app from before the statistics hears nothing of them.
        assert_eq!(l.sync(&send(0, 0, vec![]), 0).unwrap().heard, None);
        for bad in [heard("", 1.0), heard("pc", -1.0), heard("pc", f64::NAN)] {
            assert!(check(&count(0, vec![bad])).is_err());
        }
    }

    #[test]
    fn many_days_come_in_parts() {
        let l = library();
        for part in 0..3 {
            let days = (0..LIMIT).map(|i| heard(&format!("{part}-{i}"), 1.0));
            l.sync(&count(0, days.collect()), 0).unwrap();
        }
        let (mut cursor, mut n, mut more) = (0, 0, true);
        while more {
            let answer = l.sync(&count(cursor, vec![]), 0).unwrap();
            let part = answer.heard.unwrap();
            (cursor, more) = (part.cursor, answer.more);
            n += part.days.len();
        }
        assert_eq!(n, 3 * LIMIT);
    }

    #[test]
    fn the_newest_change_wins_in_whatever_order_they_arrive() {
        let l = library();
        l.sync(&send(900, 0, vec![at("1", 50.0, 800)]), 900)
            .unwrap();
        // Another device was offline and listened earlier. It learns the newer position, even
        // though its cursor says that it has read everything.
        let answer = l
            .sync(&send(1000, 99, vec![at("1", 20.0, 500)]), 1000)
            .unwrap();
        assert_eq!(answer.episodes[0].position, 50.0);
        // Going back on purpose is a change like any other.
        l.sync(&send(1100, 0, vec![at("1", 5.0, 1050)]), 1100)
            .unwrap();
        let answer = l.sync(&send(1200, 0, vec![]), 1200).unwrap();
        assert_eq!(answer.episodes[0].position, 5.0);
    }

    #[test]
    fn a_device_with_a_wrong_clock_does_not_always_win() {
        let l = library();
        // This clock is an hour ahead, and the change is a second old.
        let hour = 3_600_000;
        let ahead = send(5000 + hour, 0, vec![at("1", 10.0, 4000 + hour)]);
        l.sync(&ahead, 5000).unwrap();
        l.sync(&send(6000, 0, vec![at("1", 30.0, 5500)]), 6000)
            .unwrap();
        let answer = l.sync(&send(7000, 0, vec![]), 7000).unwrap();
        assert_eq!(
            (answer.episodes[0].position, answer.episodes[0].changed_at),
            (30.0, 5500)
        );
    }

    #[test]
    fn hearing_the_same_again_is_no_news_but_counts_as_later() {
        let l = library();
        let cursor = l
            .sync(&send(100, 0, vec![at("1", 30.0, 100)]), 100)
            .unwrap()
            .cursor;
        // The same change once more, a little earlier by the server's clock.
        let answer = l
            .sync(&send(201, cursor, vec![at("1", 30.0, 100)]), 200)
            .unwrap();
        assert_eq!((answer.cursor, answer.episodes.len()), (cursor, 0));
        l.sync(&send(900, cursor, vec![at("1", 30.0, 900)]), 900)
            .unwrap();
        let answer = l
            .sync(&send(950, cursor, vec![at("1", 10.0, 500)]), 950)
            .unwrap();
        assert_eq!(answer.episodes[0].position, 30.0);
    }

    #[test]
    fn long_histories_come_in_parts_without_gaps() {
        let l = library();
        for part in 0..3 {
            let some = (0..LIMIT).map(|i| at(&format!("{part}-{i}"), 1.0, 10));
            l.sync(&send(100, i64::MAX, some.collect()), 100).unwrap();
        }
        let (mut since, mut got) = (0, std::collections::HashSet::new());
        loop {
            let answer = l.sync(&send(100, since, vec![]), 100).unwrap();
            got.extend(answer.episodes.into_iter().map(|e| e.episode_id));
            since = answer.cursor;
            if !answer.more {
                break;
            }
        }
        assert_eq!(got.len(), 3 * LIMIT);
        assert!(
            l.sync(&send(100, since, vec![]), 100)
                .unwrap()
                .episodes
                .is_empty()
        );
    }

    #[test]
    fn names_survive_and_repeats_change_nothing() {
        let l = library();
        let named = Progress {
            title: "One".into(),
            ..at("1", 1.0, 10)
        };
        l.sync(&send(100, 0, vec![named]), 100).unwrap();
        let answer = l.sync(&send(100, 0, vec![at("1", 2.0, 20)]), 100).unwrap();
        assert_eq!(answer.episodes[0].title, "One");
        let again = l
            .sync(&send(100, answer.cursor, vec![at("1", 2.0, 20)]), 100)
            .unwrap();
        assert_eq!((again.cursor, again.episodes.len()), (answer.cursor, 0));
    }

    #[test]
    fn up_next_is_one_list_where_the_newest_wins() {
        let l = library();
        let list = |now, since, ids: &[&str]| Request {
            up_next: Some(UpNext {
                changed_at: now,
                episodes: ids
                    .iter()
                    .map(|id| Queued {
                        slug: "a".into(),
                        episode_id: (*id).into(),
                        ..Default::default()
                    })
                    .collect(),
            }),
            ..send(now, since, vec![])
        };
        let first = l.sync(&list(100, 0, &["1", "2"]), 100).unwrap();
        assert!(first.up_next.is_none());
        let mut late = list(300, first.cursor, &["3"]);
        late.up_next.as_mut().unwrap().changed_at = 50;
        let kept = l.sync(&late, 300).unwrap().up_next.unwrap();
        assert_eq!(kept.episodes.len(), 2);
        // An emptied list is a change too.
        l.sync(&list(400, 0, &[]), 400).unwrap();
        let answer = l.sync(&send(500, first.cursor, vec![]), 500).unwrap();
        assert_eq!(answer.up_next.unwrap().episodes, []);
    }

    fn thing(id: &str, value: Option<i64>, changed_at: i64) -> Thing {
        Thing {
            kind: "star".into(),
            id: id.into(),
            value: value.map(Into::into),
            changed_at,
        }
    }

    fn share(now: i64, cursor: i64, items: Vec<Thing>) -> Request {
        Request {
            things: Some(ThingsPart { cursor, items }),
            ..send(now, 0, vec![])
        }
    }

    #[test]
    fn of_other_things_the_newest_wins_and_deleted_ones_stay_away() {
        let l = library();
        let ask = |now, cursor, items| l.sync(&share(now, cursor, items), now).unwrap().things;
        let first = ask(100, 0, vec![thing("a", Some(1), 100)]).unwrap();
        assert_eq!(first.items, [thing("a", Some(1), 100)]);
        // Repeating it is no news.
        let again = ask(100, first.cursor, vec![thing("a", Some(1), 100)]).unwrap();
        assert_eq!(again.items, []);
        // An older change gets the newer one back, whatever the cursor says.
        let late = ask(200, first.cursor, vec![thing("a", Some(2), 50)]).unwrap();
        assert_eq!(late.items, [thing("a", Some(1), 100)]);
        ask(300, first.cursor, vec![thing("a", None, 300)]);
        // Something from before the device shared anything does not bring it back.
        let old = ask(400, 0, vec![thing("a", Some(1), 1), thing("b", Some(1), 1)]).unwrap();
        assert_eq!(old.items, [thing("a", None, 300), thing("b", Some(1), 1)]);
        assert_eq!(l.sync(&send(0, 0, vec![]), 500).unwrap().things, None);
        assert!(check(&share(0, 0, vec![thing("", None, 0)])).is_err());
    }

    #[test]
    fn large_things_come_in_parts() {
        let l = library();
        let long = serde_json::Value::from("x".repeat(400_000));
        for n in 0..5 {
            let t = Thing {
                value: Some(long.clone()),
                ..thing(&n.to_string(), None, 5)
            };
            l.sync(&share(100, 0, vec![t]), 100).unwrap();
        }
        let (mut cursor, mut n, mut more, mut rounds) = (0, 0, true, 0);
        while more {
            let answer = l.sync(&share(100, cursor, vec![]), 100).unwrap();
            let part = answer.things.unwrap();
            (cursor, more) = (part.cursor, answer.more);
            n += part.items.len();
            rounds += 1;
        }
        assert_eq!((n, rounds), (5, 3));
    }

    #[test]
    fn bad_values_are_refused() {
        assert!(check(&send(0, 0, vec![at("1", 1.0, 0)])).is_ok());
        for bad in [
            at("", 1.0, 0),
            at(&"x".repeat(201), 1.0, 0),
            at("1", -1.0, 0),
            at("1", f64::NAN, 0),
        ] {
            assert!(check(&send(0, 0, vec![bad])).is_err());
        }
        assert!(check(&send(0, 0, vec![at("1", 1.0, 0); LIMIT + 1])).is_err());
    }
}
