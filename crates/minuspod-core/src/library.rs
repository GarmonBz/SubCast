//! What the listener keeps beyond single episodes: playlists, history, statistics, recent searches
//! and their own audio files. Playlists are worked out here, from an index of all episodes that is
//! kept on this device, because the server only lists one podcast at a time.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};

use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use crate::{
    Client, Download, Episode, EpisodeInfo, EpisodeKey, EpisodeQuery, Error, Feed, FeedType, Mark,
    Result, Store, download_path, store::now_ms,
};

/// Stands in for a podcast for the listener's own audio files. No server knows it.
pub const FILES: &str = "~files";
/// The most episodes a playlist or the history lists.
pub(crate) const MOST: usize = 1000;
const SEARCHES: usize = 20;
/// The most episodes the server gives at once.
const PAGE: u32 = 500;
/// The server answers 200 requests a minute. This leaves room for everything else.
const BETWEEN_PAGES: Duration = Duration::from_millis(500);

pub(crate) const TABLES: &str = "
    -- Every episode of the podcasts on the server, for playlists and search.
    CREATE TABLE IF NOT EXISTS catalog (
        server TEXT NOT NULL,
        slug TEXT NOT NULL,
        episode_id TEXT NOT NULL,
        title TEXT NOT NULL,
        released INTEGER,
        duration REAL,
        cut REAL NOT NULL,
        ready INTEGER NOT NULL,
        json TEXT NOT NULL,
        PRIMARY KEY (server, slug, episode_id)
    ) STRICT;
    -- What each podcast's counts were when all its episodes were last read.
    CREATE TABLE IF NOT EXISTS catalog_read (
        server TEXT NOT NULL,
        slug TEXT NOT NULL,
        episodes INTEGER NOT NULL,
        processed INTEGER NOT NULL,
        PRIMARY KEY (server, slug)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS playlists (
        id INTEGER PRIMARY KEY,
        server TEXT NOT NULL,
        place INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0,
        json TEXT NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS playlist_episodes (
        playlist INTEGER NOT NULL,
        place INTEGER NOT NULL,
        slug TEXT NOT NULL,
        episode_id TEXT NOT NULL,
        PRIMARY KEY (playlist, slug, episode_id)
    ) STRICT;
    -- The servers that were given the first playlists, so that deleted ones stay away.
    CREATE TABLE IF NOT EXISTS playlists_made (server TEXT NOT NULL PRIMARY KEY) STRICT;
    -- What this device is called in the statistics.
    CREATE TABLE IF NOT EXISTS device (id TEXT NOT NULL) STRICT;
    INSERT INTO device SELECT lower(hex(randomblob(16)))
        WHERE NOT EXISTS (SELECT 1 FROM device);
    -- Seconds per device, day and podcast. Each device adds only to its own.
    CREATE TABLE IF NOT EXISTS heard (
        server TEXT NOT NULL,
        device TEXT NOT NULL,
        day TEXT NOT NULL,
        slug TEXT NOT NULL,
        listened REAL NOT NULL DEFAULT 0,
        faster REAL NOT NULL DEFAULT 0,
        skipped REAL NOT NULL DEFAULT 0,
        ads REAL NOT NULL DEFAULT 0,
        trimmed REAL NOT NULL DEFAULT 0,
        synced INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (server, device, day, slug)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS history (
        server TEXT NOT NULL,
        slug TEXT NOT NULL,
        episode_id TEXT NOT NULL,
        at REAL NOT NULL,
        PRIMARY KEY (server, slug, episode_id)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS history_cleared (
        server TEXT NOT NULL PRIMARY KEY,
        at REAL NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS searches (
        words TEXT NOT NULL PRIMARY KEY COLLATE NOCASE,
        at INTEGER NOT NULL
    ) STRICT;";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ListSort {
    #[default]
    Newest,
    Oldest,
    Shortest,
    Longest,
    /// The listener's own order. Only for playlists filled by hand.
    ByHand,
}

impl ListSort {
    pub const SMART: [Self; 4] = [Self::Newest, Self::Oldest, Self::Shortest, Self::Longest];
    pub const MANUAL: [Self; 5] = [
        Self::ByHand,
        Self::Newest,
        Self::Oldest,
        Self::Shortest,
        Self::Longest,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Newest => "Newest first",
            Self::Oldest => "Oldest first",
            Self::Shortest => "Shortest first",
            Self::Longest => "Longest first",
            Self::ByHand => "My order",
        }
    }
}

impl std::fmt::Display for ListSort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// What an episode must be like to appear in a smart playlist. The default lets everything in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// Only these podcasts. Empty means all.
    pub podcasts: Vec<String>,
    /// All three off means the same as all three on.
    pub unplayed: bool,
    pub in_progress: bool,
    pub played: bool,
    pub released_within_hours: Option<u32>,
    pub longer_than_minutes: Option<u32>,
    pub shorter_than_minutes: Option<u32>,
    /// On this device, or not.
    pub downloaded: Option<bool>,
    pub starred: bool,
    /// Only what can be played now, because the server has removed its ads.
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    /// Zero until it is saved.
    #[serde(skip)]
    pub id: i64,
    pub name: String,
    /// None for a playlist filled by hand.
    pub rules: Option<Rules>,
    pub sort: ListSort,
    /// How many of its first episodes are kept downloaded. Zero turns it off.
    pub auto_download: u32,
    pub show_archived: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    /// Like 2026-12-25.
    pub day: String,
    pub listened: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MostHeard {
    pub slug: String,
    pub listened: f64,
}

/// All times in seconds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stats {
    /// Like 2026-12-25, as this device's clock has it.
    pub today: Option<String>,
    /// Only days with something heard, in order. The first is when counting began.
    pub days: Vec<Day>,
    pub listened: f64,
    /// Saved by playing faster.
    pub faster: f64,
    /// Saved by shortening pauses.
    pub trimmed: f64,
    /// Saved by skipping ahead.
    pub skipped: f64,
    /// Saved because the server had cut the ads out.
    pub ads: f64,
    pub podcasts: Vec<MostHeard>,
    pub finished: u64,
    /// How many devices this comes from. More than one only with sync.
    pub devices: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub key: EpisodeKey,
    /// The local day, like 2026-12-25.
    pub day: String,
}

/// Words found in what was said in an episode.
#[derive(Debug, Clone, PartialEq)]
pub struct Spoken {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    /// The slugs of podcasts on the server.
    pub podcasts: Vec<String>,
    pub episodes: Vec<Episode>,
    pub spoken: Vec<Spoken>,
}

/// How far to go back when an episode goes on after a pause, so that the thread is found again.
pub fn rewind_after(idle: f64) -> f64 {
    match idle {
        i if i >= 86_400.0 => 30.0,
        i if i >= 3_600.0 => 15.0,
        i if i >= 300.0 => 10.0,
        _ => 0.0,
    }
}

/// Brings the index of all episodes up to date. Only podcasts that changed are read in full. Returns
/// whether it got to the end; if not, the next call goes on from there.
pub async fn refresh_catalog(client: &Client, store: &Store, feeds: &[Feed]) -> Result<bool> {
    let server = client.address();
    let feeds: Vec<&Feed> = feeds
        .iter()
        .filter(|f| f.feed_type != FeedType::Recents)
        .collect();
    store.keep_catalog_of(server, &feeds)?;
    store.save_catalog(server, None, &client.new_releases(20).await?)?;
    for feed in feeds {
        if store.catalog_is_current(server, feed)? {
            continue;
        }
        let query = EpisodeQuery {
            slug: feed.slug.clone(),
            ..Default::default()
        };
        let mut all: Vec<Episode> = Vec::new();
        loop {
            let page = match client.episodes(&query, all.len() as u64, PAGE).await {
                Ok(page) => page,
                Err(Error::RateLimited { .. }) => return Ok(false),
                // Taken off the server meanwhile.
                Err(Error::NotFound(_)) => break,
                Err(e) => return Err(e),
            };
            let end = page.episodes.is_empty();
            all.extend(page.episodes);
            tokio::time::sleep(BETWEEN_PAGES).await;
            if end || all.len() as u64 >= page.total {
                break;
            }
        }
        store.save_catalog(server, Some(feed), &all)?;
    }
    Ok(true)
}

impl Store {
    /// Forgets the episodes of podcasts that are no longer there.
    fn keep_catalog_of(&self, server: &str, feeds: &[&Feed]) -> Result<()> {
        let slugs: Vec<_> = feeds.iter().map(|f| &f.slug).collect();
        let slugs = to_json(&slugs)?;
        for table in ["catalog", "catalog_read"] {
            self.conn().execute(
                &format!(
                    "DELETE FROM {table} WHERE server = ?1
                     AND slug NOT IN (SELECT value FROM json_each(?2))"
                ),
                [server, &slugs],
            )?;
        }
        Ok(())
    }

    fn catalog_is_current(&self, server: &str, feed: &Feed) -> Result<bool> {
        let conn = self.conn();
        let read = conn
            .query_row(
                "SELECT episodes, processed FROM catalog_read WHERE server = ?1 AND slug = ?2",
                [server, &feed.slug],
                |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
            )
            .optional()?;
        Ok(read == Some((feed.episode_count, feed.processed_count)))
    }

    /// Files episodes in the index. With a feed, `episodes` are all it has.
    pub fn save_catalog(
        &self,
        server: &str,
        whole: Option<&Feed>,
        episodes: &[Episode],
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        if let Some(feed) = whole {
            let of = [server, &feed.slug];
            tx.execute("DELETE FROM catalog WHERE server = ?1 AND slug = ?2", of)?;
            tx.execute(
                "INSERT OR REPLACE INTO catalog_read (server, slug, episodes, processed)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    server,
                    feed.slug,
                    feed.episode_count as i64,
                    feed.processed_count as i64
                ],
            )?;
        }
        let mut add = tx.prepare(
            "INSERT OR REPLACE INTO catalog
             (server, slug, episode_id, title, released, duration, cut, ready, json)
             VALUES (?1, ?2, ?3, ?4, unixepoch(?5), ?6, ?7, ?8, ?9)",
        )?;
        let mut before = tx.prepare(
            "SELECT json FROM catalog WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
        )?;
        let mut again = tx.prepare("DELETE FROM catalog_read WHERE server = ?1 AND slug = ?2")?;
        for e in episodes {
            let mut e = e.clone();
            let key = e.key(whole.map_or("", |f| &f.slug));
            if key.slug.is_empty() {
                continue;
            }
            e.feed_slug = Some(key.slug.clone());
            if whole.is_none() && e.is_ready() && e.new_duration.is_none() {
                // The list of the newest episodes does not say what was cut.
                let of = params![server, key.slug, key.episode_id];
                let old = before.query_row(of, |r| r.get::<_, String>(0)).optional()?;
                if let Some(old) = old.and_then(|json| from_json::<Episode>(&json).ok()) {
                    if !old.is_ready() {
                        // It was cut since. Only the podcast's own list says how much, and its
                        // counts are the same as before if this was not the first time.
                        again.execute([server, &key.slug])?;
                    }
                    e.new_duration = old.new_duration;
                    (e.time_saved, e.ads_removed) = (old.time_saved, old.ads_removed);
                }
            }
            add.execute(params![
                server,
                key.slug,
                key.episode_id,
                e.title,
                e.published,
                e.duration(),
                e.time_saved,
                e.is_ready(),
                to_json(&e)?
            ])?;
        }
        drop((add, before, again));
        Ok(tx.commit()?)
    }

    /// How many seconds were cut out of each episode that can be played, as far as that is known.
    pub fn cuts(&self, server: &str) -> Result<HashMap<EpisodeKey, f64>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT slug, episode_id, cut FROM catalog WHERE server = ?1 AND ready AND cut >= 1",
        )?;
        let rows = stmt.query_map([server], |r| {
            let key = EpisodeKey {
                slug: r.get(0)?,
                episode_id: r.get(1)?,
            };
            Ok((key, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The playlists in the listener's order. The first time there are three to start with.
    pub fn playlists(&self, server: &str) -> Result<Vec<Playlist>> {
        let new = "INSERT OR IGNORE INTO playlists_made (server) VALUES (?1)";
        if self.conn().execute(new, [server])? > 0 {
            for p in first_playlists() {
                let uid = crate::things::first_uid(&p);
                // Another device may have shared it already, or deleted it.
                let known = self.conn().query_row(
                    "SELECT EXISTS (SELECT 1 FROM things WHERE server = ?1 AND kind = 'playlist'
                         AND id = ?2)",
                    [server, &uid],
                    |r| r.get::<_, bool>(0),
                )?;
                if !known {
                    let id = self.save_playlist(server, &p)?;
                    let sql = "UPDATE playlists SET uid = ?2 WHERE id = ?1";
                    self.conn().execute(sql, params![id, uid])?;
                }
            }
        }
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, json FROM playlists WHERE server = ?1 AND deleted = 0 ORDER BY place, id",
        )?;
        let rows = stmt.query_map([server], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let mut all = Vec::new();
        for row in rows {
            let (id, json) = row?;
            let p: Playlist = from_json(&json)?;
            all.push(Playlist { id, ..p });
        }
        Ok(all)
    }

    /// Adds a playlist if its id is zero, and else changes it. Returns the id.
    pub fn save_playlist(&self, server: &str, p: &Playlist) -> Result<i64> {
        let conn = self.conn();
        let json = to_json(p)?;
        if p.id != 0 {
            conn.execute(
                "UPDATE playlists SET json = ?2 WHERE id = ?1",
                params![p.id, json],
            )?;
            return Ok(p.id);
        }
        conn.execute(
            "INSERT INTO playlists (server, json, place) VALUES (?1, ?2,
                (SELECT coalesce(max(place), 0) + 1 FROM playlists WHERE server = ?1))",
            [server, &json],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Takes a playlist away, or brings it back. It is gone for good at the next start.
    pub fn delete_playlist(&self, id: i64, deleted: bool) -> Result<()> {
        let sql = "UPDATE playlists SET deleted = ?2 WHERE id = ?1";
        self.conn().execute(sql, params![id, deleted])?;
        Ok(())
    }

    pub fn order_playlists(&self, ids: &[i64]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for (place, id) in ids.iter().enumerate() {
            let sql = "UPDATE playlists SET place = ?2 WHERE id = ?1";
            tx.execute(sql, params![id, place as i64])?;
        }
        Ok(tx.commit()?)
    }

    /// What a playlist lists right now.
    pub fn playlist_episodes(&self, server: &str, p: &Playlist) -> Result<Vec<Episode>> {
        let conn = self.conn();
        let (sql, values) = select(server, p, false)?;
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values), listed)?;
        rows.map(|row| row?.episode()).collect()
    }

    pub fn playlist_count(&self, server: &str, p: &Playlist) -> Result<u64> {
        let (sql, values) = select(server, p, true)?;
        let n: i64 = self
            .conn()
            .query_row(&sql, params_from_iter(values), |r| r.get(0))?;
        Ok(n as u64)
    }

    /// Puts episodes at the end of a playlist, or takes them out. Returns how many that changed.
    pub fn change_playlist(&self, id: i64, keys: &[EpisodeKey], add: bool) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut changed = 0;
        for key in keys {
            changed += if add {
                tx.execute(
                    "INSERT OR IGNORE INTO playlist_episodes (playlist, slug, episode_id, place)
                     SELECT ?1, ?2, ?3, coalesce(max(place), 0) + 1 FROM playlist_episodes
                     WHERE playlist = ?1 HAVING count(*) < ?4",
                    params![id, key.slug, key.episode_id, MOST as i64],
                )?
            } else {
                tx.execute(
                    "DELETE FROM playlist_episodes
                     WHERE playlist = ?1 AND slug = ?2 AND episode_id = ?3",
                    params![id, key.slug, key.episode_id],
                )?
            };
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Puts the episodes of a playlist in this order.
    pub fn order_playlist(&self, id: i64, keys: &[EpisodeKey]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for (place, key) in keys.iter().enumerate() {
            tx.execute(
                "UPDATE playlist_episodes SET place = ?4
                 WHERE playlist = ?1 AND slug = ?2 AND episode_id = ?3",
                params![id, key.slug, key.episode_id, place as i64],
            )?;
        }
        Ok(tx.commit()?)
    }

    /// Notes that an episode was heard for `real` seconds, in which it went on by `content` seconds.
    /// Of those, `trimmed` were silence that was left out.
    pub fn add_heard(
        &self,
        server: &str,
        key: &EpisodeKey,
        real: f64,
        content: f64,
        trimmed: f64,
    ) -> Result<()> {
        let conn = self.conn();
        // The ads would have been spread over the whole episode.
        let share = conn
            .query_row(
                "SELECT cut / duration FROM catalog WHERE server = ?1 AND slug = ?2
                 AND episode_id = ?3 AND duration > 0",
                [server, &key.slug, &key.episode_id],
                |r| r.get::<_, f64>(0),
            )
            .optional()?;
        let ads = content * share.unwrap_or(0.0).clamp(0.0, 1.0);
        add_time(
            &conn,
            server,
            &key.slug,
            [real, (content - trimmed - real).max(0.0), 0.0, ads, trimmed],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO history (server, slug, episode_id, at)
             VALUES (?1, ?2, ?3, julianday('now'))",
            [server, &key.slug, &key.episode_id],
        )?;
        Ok(())
    }

    /// Notes that the listener skipped ahead.
    pub fn add_skipped(&self, server: &str, key: &EpisodeKey, seconds: f64) -> Result<()> {
        let times = [0.0, 0.0, seconds.max(0.0), 0.0, 0.0];
        add_time(&self.conn(), server, &key.slug, times)
    }

    pub fn stats(&self, server: &str) -> Result<Stats> {
        let conn = self.conn();
        let mut stats = conn.query_row(
            "SELECT coalesce(sum(listened), 0.0), coalesce(sum(faster), 0.0),
                    coalesce(sum(skipped), 0.0), coalesce(sum(ads), 0.0),
                    coalesce(sum(trimmed), 0.0)
             FROM heard WHERE server = ?1",
            [server],
            |r| {
                Ok(Stats {
                    listened: r.get(0)?,
                    faster: r.get(1)?,
                    skipped: r.get(2)?,
                    ads: r.get(3)?,
                    trimmed: r.get(4)?,
                    ..Default::default()
                })
            },
        )?;
        let today = "SELECT date('now', 'localtime')";
        stats.today = conn.query_row(today, [], |r| r.get(0))?;
        let mut days = conn.prepare(
            "SELECT day, sum(listened) FROM heard WHERE server = ?1 GROUP BY day ORDER BY day",
        )?;
        let days = days.query_map([server], |r| {
            Ok(Day {
                day: r.get(0)?,
                listened: r.get(1)?,
            })
        })?;
        stats.days = days.collect::<rusqlite::Result<_>>()?;
        let mut most = conn.prepare(
            "SELECT slug, sum(listened) AS n FROM heard WHERE server = ?1
             GROUP BY slug HAVING n > 0 ORDER BY n DESC LIMIT 10",
        )?;
        let most = most.query_map([server], |r| {
            Ok(MostHeard {
                slug: r.get(0)?,
                listened: r.get(1)?,
            })
        })?;
        stats.podcasts = most.collect::<rusqlite::Result<_>>()?;
        let finished: i64 = conn.query_row(
            "SELECT count(*) FROM listened WHERE server = ?1 AND finished = 1",
            [server],
            |r| r.get(0),
        )?;
        stats.finished = finished as u64;
        let devices = "SELECT count(DISTINCT device) FROM heard WHERE server = ?1";
        let devices: i64 = conn.query_row(devices, [server], |r| r.get(0))?;
        stats.devices = devices as u64;
        Ok(stats)
    }

    /// The episodes that were heard, last first. Marking one as played does not put it here.
    pub fn history(&self, server: &str) -> Result<Vec<Heard>> {
        let conn = self.conn();
        // A position without an entry of its own came from another device, or from before there
        // was a history.
        let mut stmt = conn.prepare(
            "SELECT slug, episode_id, date(max(at), 'localtime') FROM (
                 SELECT slug, episode_id, at FROM history WHERE server = ?1
                 UNION ALL
                 SELECT slug, episode_id, updated_at FROM listened
                 WHERE server = ?1 AND position > 0)
             WHERE at > coalesce((SELECT at FROM history_cleared WHERE server = ?1), 0)
             GROUP BY slug, episode_id ORDER BY max(at) DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![server, MOST as i64], |r| {
            Ok(Heard {
                key: EpisodeKey {
                    slug: r.get(0)?,
                    episode_id: r.get(1)?,
                },
                day: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Positions and played marks stay.
    pub fn clear_history(&self, server: &str) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO history_cleared (server, at) VALUES (?1, julianday('now'))",
            [server],
        )?;
        Ok(())
    }

    /// Seconds since this episode was last heard on any device. None if it never was.
    pub fn idle(&self, server: &str, key: &EpisodeKey) -> Result<Option<f64>> {
        let idle = self.conn().query_row(
            "SELECT (julianday('now') - updated_at) * 86400.0 FROM listened
             WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
            [server, &key.slug, &key.episode_id],
            |r| r.get(0),
        );
        Ok(idle.optional()?)
    }

    /// Archives what was finished at least this long ago, except what the listener took out of the
    /// archive again. Returns the episodes that were not archived before.
    pub fn archive_played(
        &self,
        server: &str,
        after_hours: u32,
        starred: bool,
    ) -> Result<Vec<EpisodeKey>> {
        self.archive_played_in(server, after_hours, starred, |_| true)
    }

    /// The same for the podcasts that `which` picks by their slug.
    pub fn archive_played_in(
        &self,
        server: &str,
        after_hours: u32,
        starred: bool,
        which: impl Fn(&str) -> bool,
    ) -> Result<Vec<EpisodeKey>> {
        let sql = format!(
            "SELECT slug, episode_id FROM listened l WHERE server = ?1 AND finished = 1
             AND slug <> '{FILES}'
             AND updated_at <= julianday('now') - {after_hours} / 24.0 AND NOT EXISTS (
                 SELECT 1 FROM marks m WHERE m.server = l.server AND m.slug = l.slug
                 AND m.episode_id = l.episode_id AND (m.mark IN ('archived', 'kept')
                     OR (m.mark = 'starred' AND NOT {starred})))"
        );
        let mut keys = self.keys(&sql, server)?;
        keys.retain(|k| which(&k.slug));
        for key in &keys {
            self.set_mark(server, key, Mark::Archived, true)?;
        }
        Ok(keys)
    }

    /// Finds podcasts and episodes by title among what is known on this device.
    pub fn find(&self, server: &str, words: &str, feeds: &[Feed]) -> Result<Found> {
        let words: Vec<_> = words.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Ok(Found::default());
        }
        let matches = |text: &str| {
            let text = text.to_lowercase();
            words.iter().all(|w| text.contains(w))
        };
        let podcasts = feeds
            .iter()
            .filter(|f| matches(f.name()) || f.author.as_deref().is_some_and(matches));
        let podcasts = podcasts.map(|f| f.slug.clone()).collect();
        let mut sql = "SELECT json FROM catalog WHERE server = ?1".to_owned();
        let mut values = vec![Value::from(server.to_owned())];
        for word in &words {
            values.push(word.clone().into());
            sql += &format!(" AND instr(lower(title), ?{}) > 0", values.len());
        }
        sql += " ORDER BY released DESC LIMIT 50";
        let conn = self.conn();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values), |r| r.get::<_, String>(0))?;
        let episodes = rows.map(|json| from_json(&json?)).collect::<Result<_>>()?;
        Ok(Found {
            podcasts,
            episodes,
            spoken: Vec::new(),
        })
    }

    /// The newest episodes of every podcast as they were last known, at most `per_feed` of each,
    /// newest first. The server takes its time to list them.
    pub fn newest(&self, server: &str, per_feed: u32) -> Result<Vec<Episode>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT json FROM (
                 SELECT json, released, row_number() OVER
                     (PARTITION BY slug ORDER BY released DESC) AS place
                 FROM catalog WHERE server = ?1 AND released IS NOT NULL
             ) WHERE place <= ?2 ORDER BY released DESC",
        )?;
        let rows = stmt.query_map(params![server, per_feed], |r| r.get::<_, String>(0))?;
        rows.map(|json| from_json(&json?)).collect()
    }

    /// Fills in what the server's search leaves out, such as the length.
    pub fn complete(&self, server: &str, episodes: &mut [Episode]) -> Result<()> {
        let conn = self.conn();
        for e in episodes {
            let key = e.key("");
            let json = conn.query_row(
                "SELECT json FROM catalog WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
                [server, &key.slug, &key.episode_id],
                |r| r.get::<_, String>(0),
            );
            if let Some(json) = json.optional()? {
                *e = from_json(&json)?;
            }
        }
        Ok(())
    }

    /// What was searched for lately, last first.
    pub fn searches(&self) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT words FROM searches ORDER BY at DESC, rowid DESC")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_search(&self, words: &str) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT OR REPLACE INTO searches (words, at) VALUES (?1, ?2)",
            params![words.trim(), now_ms()],
        )?;
        conn.execute(
            "DELETE FROM searches WHERE words NOT IN
             (SELECT words FROM searches ORDER BY at DESC, rowid DESC LIMIT ?1)",
            [SEARCHES as i64],
        )?;
        Ok(())
    }

    pub fn clear_searches(&self) -> Result<()> {
        self.conn().execute("DELETE FROM searches", [])?;
        Ok(())
    }

    /// Copies one of the listener's own audio files in. It then works like a download that is on no
    /// server.
    pub fn add_file(
        &self,
        server: &str,
        root: &Path,
        from: &Path,
        title: &str,
    ) -> Result<Download> {
        let mut id = now_ms();
        let (key, path) = loop {
            let key = EpisodeKey {
                slug: FILES.into(),
                episode_id: id.to_string(),
            };
            let path = download_path(root, server, &key);
            if !path.exists() {
                break (key, path);
            }
            id += 1;
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let part = path.with_extension("part");
        let copied = std::fs::copy(from, &part).and_then(|n| {
            std::fs::rename(&part, &path)?;
            Ok(n)
        });
        let bytes = copied.inspect_err(|_| {
            // Whatever was copied is of no use.
            let _ = std::fs::remove_file(&part);
        })?;
        let download = Download {
            key,
            title: title.to_owned(),
            podcast: "My files".into(),
            path,
            bytes,
        };
        self.add(server, &download)?;
        Ok(download)
    }

    /// For each podcast, how many of its episodes that can be played were neither finished nor
    /// archived, and whether the newest is one of them.
    pub fn unplayed(&self, server: &str) -> Result<HashMap<String, (u32, bool)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "WITH e AS (
                 SELECT c.slug, ifnull(l.finished, 0) = 0 AND NOT EXISTS (
                     SELECT 1 FROM marks m WHERE m.server = c.server AND m.slug = c.slug
                     AND m.episode_id = c.episode_id AND m.mark = 'archived') AS open,
                     row_number() OVER (PARTITION BY c.slug
                         ORDER BY c.released DESC, c.episode_id DESC) AS place
                 FROM catalog c LEFT JOIN listened l USING (server, slug, episode_id)
                 WHERE c.server = ?1 AND (c.ready = 1 OR EXISTS (
                     SELECT 1 FROM downloads d WHERE d.server = c.server AND d.slug = c.slug
                     AND d.episode_id = c.episode_id)))
             SELECT slug, sum(open), max(open AND place = 1) FROM e GROUP BY slug",
        )?;
        let rows = stmt.query_map([server], |r| {
            Ok((r.get(0)?, (r.get::<_, i64>(1)? as u32, r.get(2)?)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Clears what was deleted in an earlier run.
    pub(crate) fn sweep(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            "DELETE FROM playlists WHERE deleted = 1;
             DELETE FROM playlist_episodes WHERE playlist NOT IN (SELECT id FROM playlists);",
        )
    }
}

pub(crate) fn first_playlists() -> [Playlist; 3] {
    let smart = |name: &str, rules| Playlist {
        name: name.into(),
        rules: Some(rules),
        ..Default::default()
    };
    [
        smart(
            "New releases",
            Rules {
                unplayed: true,
                in_progress: true,
                released_within_hours: Some(14 * 24),
                ..Default::default()
            },
        ),
        smart(
            "In progress",
            Rules {
                in_progress: true,
                ..Default::default()
            },
        ),
        smart(
            "Starred",
            Rules {
                starred: true,
                ..Default::default()
            },
        ),
    ]
}

fn add_time(conn: &Connection, server: &str, slug: &str, times: [f64; 5]) -> Result<()> {
    let [listened, faster, skipped, ads, trimmed] = times;
    conn.execute(
        "INSERT INTO heard (server, device, day, slug, listened, faster, skipped, ads, trimmed)
         VALUES (?1, (SELECT id FROM device), date('now', 'localtime'), ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (server, device, day, slug) DO UPDATE SET synced = 0,
             listened = listened + excluded.listened, faster = faster + excluded.faster,
             skipped = skipped + excluded.skipped, ads = ads + excluded.ads,
             trimmed = trimmed + excluded.trimmed",
        params![server, slug, listened, faster, skipped, ads, trimmed],
    )?;
    Ok(())
}

/// A row of a playlist.
struct Listed {
    json: Option<String>,
    info: EpisodeInfo,
}

fn listed(r: &Row) -> rusqlite::Result<Listed> {
    Ok(Listed {
        json: r.get(0)?,
        info: EpisodeInfo {
            key: EpisodeKey {
                slug: r.get(1)?,
                episode_id: r.get(2)?,
            },
            title: r.get(3)?,
            podcast: String::new(),
            duration: r.get(4)?,
        },
    })
}

impl Listed {
    fn episode(self) -> Result<Episode> {
        if let Some(json) = self.json {
            return from_json(&json);
        }
        // Not in the index, such as a file of the listener's own.
        let EpisodeInfo {
            key,
            title,
            duration,
            ..
        } = self.info;
        let fields = serde_json::json!({
            "feedSlug": key.slug, "episodeId": key.episode_id, "title": title,
            "originalDuration": duration,
        });
        Episode::deserialize(fields).map_err(broken)
    }
}

/// The query for the episodes of a playlist, or for their number.
fn select(server: &str, p: &Playlist, count: bool) -> Result<(String, Vec<Value>)> {
    let mut values = vec![Value::from(server.to_owned())];
    let mut only = String::new();
    let mark = |mark: &str| {
        format!(
            "EXISTS (SELECT 1 FROM marks m WHERE m.server = ?1 AND m.slug = c.slug
             AND m.episode_id = c.episode_id AND m.mark = '{mark}')"
        )
    };
    let from = match &p.rules {
        Some(r) => {
            if !r.podcasts.is_empty() {
                values.push(to_json(&r.podcasts)?.into());
                only += " AND c.slug IN (SELECT value FROM json_each(?2))";
            }
            let states = [
                (
                    r.unplayed,
                    "(ifnull(l.finished, 0) = 0 AND ifnull(l.position, 0) <= 0)",
                ),
                (r.in_progress, "(l.finished = 0 AND l.position > 0)"),
                (r.played, "l.finished = 1"),
            ];
            let chosen: Vec<_> = states.iter().filter(|s| s.0).map(|s| s.1).collect();
            if !chosen.is_empty() && chosen.len() < states.len() {
                only += &format!(" AND ({})", chosen.join(" OR "));
            }
            if let Some(hours) = r.released_within_hours {
                only += &format!(
                    " AND c.released >= unixepoch() - {}",
                    u64::from(hours) * 3600
                );
            }
            if let Some(m) = r.longer_than_minutes {
                only += &format!(" AND c.duration >= {}", u64::from(m) * 60);
            }
            if let Some(m) = r.shorter_than_minutes {
                only += &format!(" AND c.duration <= {}", u64::from(m) * 60);
            }
            let here = "EXISTS (SELECT 1 FROM downloads d WHERE d.server = ?1 AND d.slug = c.slug
                        AND d.episode_id = c.episode_id)";
            match r.downloaded {
                Some(true) => only += &format!(" AND {here}"),
                Some(false) => only += &format!(" AND NOT {here}"),
                None => {}
            }
            if r.ready {
                only += &format!(" AND (c.ready = 1 OR {here})");
            }
            if r.starred {
                only += &format!(" AND {}", mark("starred"));
            }
            "catalog c LEFT JOIN listened l USING (server, slug, episode_id)".to_owned()
        }
        // The same columns, for episodes put in by hand.
        None => {
            values.push(p.id.into());
            "(SELECT ?1 AS server, e.slug, e.episode_id, e.place, k.title, i.released,
                     coalesce(i.duration, k.duration) AS duration, i.json
              FROM playlist_episodes e
              LEFT JOIN catalog i ON i.server = ?1 AND i.slug = e.slug
                  AND i.episode_id = e.episode_id
              LEFT JOIN known k ON k.server = ?1 AND k.slug = e.slug
                  AND k.episode_id = e.episode_id
              WHERE e.playlist = ?2) c"
                .to_owned()
        }
    };
    if !p.show_archived {
        only += &format!(" AND NOT {}", mark("archived"));
    }
    let order = match p.sort {
        ListSort::ByHand if p.rules.is_none() => "c.place",
        ListSort::Newest | ListSort::ByHand => "c.released DESC",
        ListSort::Oldest => "c.released IS NULL, c.released",
        ListSort::Shortest => "c.duration IS NULL, c.duration",
        ListSort::Longest => "c.duration DESC",
    };
    let rows = format!(
        "SELECT c.json, c.slug, c.episode_id, ifnull(c.title, 'Episode'), c.duration FROM {from}
         WHERE c.server = ?1{only} ORDER BY {order}, c.slug, c.episode_id LIMIT {MOST}"
    );
    let sql = if count {
        format!("SELECT count(*) FROM ({rows})")
    } else {
        rows
    };
    Ok((sql, values))
}

/// The episodes that a playlist wants on this device and that are not there yet. Only the first
/// ones count, so that a long playlist does not fill it.
pub fn wanted_downloads(p: &Playlist, episodes: &[Episode], here: &[Download]) -> Vec<EpisodeKey> {
    let here: HashSet<_> = here.iter().map(|d| &d.key).collect();
    let first = episodes.iter().take(p.auto_download as usize);
    let first = first.filter(|e| e.is_ready()).map(|e| e.key(""));
    first.filter(|k| !here.contains(k)).collect()
}

pub(crate) fn to_json(what: &impl Serialize) -> Result<String> {
    serde_json::to_string(what).map_err(broken)
}

pub(crate) fn from_json<T: serde::de::DeserializeOwned>(json: &str) -> Result<T> {
    serde_json::from_str(json).map_err(broken)
}

fn broken(e: serde_json::Error) -> Error {
    Error::Database(e.to_string())
}
