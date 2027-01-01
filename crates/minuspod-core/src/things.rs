//! What devices share besides progress: stars, bookmarks, playlists, the history and settings such as
//! folders. The table `things` has what was shared last. Before each exchange it is compared with the
//! lists themselves, so nothing else has to know that they are shared.

use std::collections::{HashMap, HashSet};

use listening_protocol::{LIMIT, THING_BYTES, THINGS_BYTES, Thing, ThingsPart};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::{
    EpisodeKey, FILES, Playlist, Result, Store,
    library::{MOST, first_playlists, from_json, to_json},
    publishers::{self, PUBLISHERS},
    store::now_ms,
    sync::{remember, to_julian, to_ms},
};

const STAR: &str = "star";
/// A podcast that is followed without a server, with its address and title.
const FOLLOW: &str = "follow";
/// Done with. The value says whether the audio was also deleted from the server.
const ARCHIVED: &str = "archived";
/// Changes when a device adds or removes a podcast on the server.
const PODCASTS: &str = "podcasts";
const BOOKMARK: &str = "bookmark";
const PLAYLIST: &str = "playlist";
/// When an episode was heard to its end. Unfinished ones are known from their progress.
const HEARD: &str = "heard";
const CLEARED: &str = "history-cleared";
/// The episode that was started last, on any device. There is one, under the name "now".
const PLAYING: &str = "playing";

pub(crate) fn create(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS things (
             server TEXT NOT NULL,
             kind TEXT NOT NULL,
             id TEXT NOT NULL,
             -- JSON, or null for what was deleted.
             value TEXT,
             changed_at INTEGER NOT NULL,
             synced INTEGER NOT NULL DEFAULT 0,
             PRIMARY KEY (server, kind, id)
         ) STRICT;",
    )?;
    // The same name on all devices.
    for table in ["bookmarks", "playlists"] {
        let missing = conn.prepare(&format!("SELECT uid FROM {table}")).is_err();
        if missing {
            conn.execute(&format!("ALTER TABLE {table} ADD COLUMN uid TEXT"), [])?;
        }
    }
    // The audio a bookmark was made in, and where that is in the original.
    for column in ["length", "original"] {
        let missing = conn
            .prepare(&format!("SELECT {column} FROM bookmarks"))
            .is_err();
        if missing {
            conn.execute(
                &format!("ALTER TABLE bookmarks ADD COLUMN {column} REAL"),
                [],
            )?;
        }
    }
    // Zero until the server has said that it keeps things.
    for column in ["things_cursor", "things_kept"] {
        let missing = conn
            .prepare(&format!("SELECT {column} FROM sync_state"))
            .is_err();
        if missing {
            conn.execute(
                &format!("ALTER TABLE sync_state ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"),
                [],
            )?;
        }
    }
    Ok(())
}

/// The names of the playlists that every device starts with.
pub(crate) fn first_uid(p: &Playlist) -> String {
    format!("first {}", p.name)
}

impl Store {
    /// The settings of one kind, by their id. The values are JSON.
    pub fn settings(&self, server: &str, kind: &str) -> Result<HashMap<String, String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, value FROM things WHERE server = ?1 AND kind = ?2 AND value IS NOT NULL",
        )?;
        let rows = stmt.query_map([server, kind], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Tells the other devices to look at the server's podcasts again.
    pub fn podcasts_changed(&self, server: &str) -> Result<()> {
        // Without a server the podcasts themselves are shared.
        if server == PUBLISHERS {
            return Ok(());
        }
        let now = now_ms().to_string();
        self.save_setting(server, PODCASTS, "changed", Some(&now))
    }

    /// Another value means that a device has added or removed a podcast.
    pub fn podcasts_version(&self, server: &str) -> Result<Option<String>> {
        if server == PUBLISHERS {
            let sql = "SELECT group_concat(slug) FROM (SELECT slug FROM follows ORDER BY slug)";
            return Ok(self.conn().query_row(sql, [], |r| r.get(0))?);
        }
        Ok(self.settings(server, PODCASTS)?.remove("changed"))
    }

    /// How many podcasts other devices do not get, because their address seems to hold a personal key.
    pub fn held_back(&self, server: &str) -> Result<u32> {
        if server != PUBLISHERS {
            return Ok(0);
        }
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        Ok(held_back(&tx)?.len() as u32)
    }

    /// Shares those podcasts too. The listener has to have asked for it.
    pub fn share_held_back(&self, server: &str) -> Result<()> {
        if server != PUBLISHERS {
            return Ok(());
        }
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for (slug, value) in held_back(&tx)? {
            put(&tx, server, FOLLOW, &slug, Some(&value), now_ms())?;
        }
        Ok(tx.commit()?)
    }

    /// The episode that was started last, here or on another device.
    pub fn playing(&self, server: &str) -> Result<Option<EpisodeKey>> {
        let json = self.settings(server, PLAYING)?.remove("now");
        let value = json.map(|j| from_json::<Value>(&j)).transpose()?;
        Ok(value.as_ref().and_then(episode))
    }

    /// Tells the other devices what plays here, so that they can go on with it. Returns whether that
    /// is news. Files of the listener's own are on no other device, so nobody hears of them.
    pub fn set_playing(&self, server: &str, key: &EpisodeKey) -> Result<bool> {
        if key.slug == FILES || self.playing(server)?.as_ref() == Some(key) {
            return Ok(false);
        }
        let known = self.known(server)?.remove(key);
        let (title, podcast, duration) =
            known.map_or_else(Default::default, |k| (k.title, k.podcast, k.duration));
        let value = json!({ "slug": key.slug, "episodeId": key.episode_id, "title": title,
            "podcast": podcast, "duration": duration });
        self.save_setting(server, PLAYING, "now", Some(&value.to_string()))?;
        Ok(true)
    }

    /// Changes a setting, or deletes it.
    pub fn save_setting(
        &self,
        server: &str,
        kind: &str,
        id: &str,
        value: Option<&str>,
    ) -> Result<()> {
        let value = value.map(from_json::<Value>).transpose()?;
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let old = current(&tx, server, kind, id)?;
        if old.unwrap_or(None) != value {
            put(&tx, server, kind, id, value.as_ref(), now_ms())?;
        }
        Ok(tx.commit()?)
    }
}

/// What is there now: nothing, something deleted, or a value.
fn current(tx: &Transaction, server: &str, kind: &str, id: &str) -> Result<Option<Option<Value>>> {
    let sql = "SELECT value FROM things WHERE server = ?1 AND kind = ?2 AND id = ?3";
    let found: Option<Option<String>> = tx
        .query_row(sql, [server, kind, id], |r| r.get(0))
        .optional()?;
    found
        .map(|v| v.map(|j| from_json(&j)).transpose())
        .transpose()
}

fn put(
    tx: &Transaction,
    server: &str,
    kind: &str,
    id: &str,
    value: Option<&Value>,
    at: i64,
) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO things (server, kind, id, value, changed_at, synced)
         VALUES (?1, ?2, ?3, ?4, ?5, 0)",
        params![server, kind, id, value.map(ToString::to_string), at],
    )?;
    Ok(())
}

/// Without the names, which each device may know a little differently.
fn bare(mut value: Value) -> Value {
    if let Some(all) = value.get_mut("episodes").and_then(Value::as_array_mut) {
        for e in all.iter_mut().filter_map(Value::as_object_mut) {
            e.retain(|k, _| k == "slug" || k == "episodeId");
        }
    }
    value
}

/// An episode with what is needed to list it.
const NAMED: &str = "json_object('slug', e.slug, 'episodeId', e.episode_id,
    'title', coalesce(k.title, ''), 'podcast', coalesce(k.podcast, ''), 'duration', k.duration)";
const NAMES: &str = "LEFT JOIN known k ON k.server = ?1 AND k.slug = e.slug
    AND k.episode_id = e.episode_id";

fn rows(tx: &Transaction, server: &str, sql: &str) -> Result<Vec<(String, Value)>> {
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([server], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
    rows.map(|row| {
        row.map_err(Into::into)
            .and_then(|(id, json)| Ok((id, from_json(&json)?)))
    })
    .collect()
}

/// Notes what changed in the lists since the last time.
pub(crate) fn compare(tx: &Transaction, server: &str) -> Result<()> {
    name_all(tx, server)?;
    let known: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM things WHERE server = ?1
             AND kind IN ('star', 'bookmark', 'playlist', 'heard'))",
        [server],
        |r| r.get(0),
    )?;
    // Lists from before the first exchange join the others, but win over nothing.
    let at = if known { now_ms() } else { 2 };

    let stars = rows(
        tx,
        server,
        &format!(
            "SELECT e.slug || '/' || e.episode_id, {NAMED} FROM marks e {NAMES}
             WHERE e.server = ?1 AND e.mark = 'starred' AND e.slug <> '{FILES}' ORDER BY e.rowid"
        ),
    )?;
    present(tx, server, STAR, stars, at)?;
    let bookmarks = rows(
        tx,
        server,
        &format!(
            "SELECT e.uid, json_set({NAMED}, '$.position', e.position, '$.name', e.title,
                 '$.length', e.length, '$.original', e.original)
             FROM bookmarks e {NAMES} WHERE e.server = ?1 AND e.slug <> '{FILES}' ORDER BY e.id"
        ),
    )?;
    present(tx, server, BOOKMARK, bookmarks, at)?;

    let known: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM things WHERE server = ?1 AND kind = 'archived')",
        [server],
        |r| r.get(0),
    )?;
    let since = if known { now_ms() } else { 2 };
    let archived = rows(
        tx,
        server,
        &format!(
            "SELECT e.slug || '/' || e.episode_id, json_object('gone', json(iif(EXISTS (
                 SELECT 1 FROM marks g WHERE g.server = ?1 AND g.slug = e.slug
                 AND g.episode_id = e.episode_id AND g.mark = 'gone'), 'true', 'false')))
             FROM marks e
             WHERE e.server = ?1 AND e.mark = 'archived' AND e.slug <> '{FILES}' ORDER BY e.rowid"
        ),
    )?;
    let there: HashSet<_> = archived.iter().map(|(id, _)| id.clone()).collect();
    for (id, value) in archived {
        if current(tx, server, ARCHIVED, &id)?.flatten().as_ref() != Some(&value) {
            put(tx, server, ARCHIVED, &id, Some(&value), since)?;
        }
    }
    deleted(tx, server, ARCHIVED, &there, since)?;

    if server == PUBLISHERS {
        let known: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM things WHERE server = ?1 AND kind = 'follow')",
            [server],
            |r| r.get(0),
        )?;
        let since = if known { now_ms() } else { 2 };
        let held: HashSet<_> = held_back(tx)?.into_iter().map(|(slug, _)| slug).collect();
        let mut all = follows(tx)?;
        all.retain(|(slug, _)| !held.contains(slug));
        present(tx, server, FOLLOW, all, since)?;
    }

    let playlists = playlists(tx, server)?;
    let there: HashSet<_> = playlists.iter().map(|(uid, _)| uid.clone()).collect();
    for (uid, value) in playlists {
        let old = current(tx, server, PLAYLIST, &uid)?.flatten();
        if old.map(bare).as_ref() != Some(&bare(value.clone())) {
            let first = first_playlists()
                .iter()
                .any(|p| uid == first_uid(p) && shared(p).is_ok_and(|s| s == value["playlist"]));
            let at = if at == 2 && first { 1 } else { at };
            put(tx, server, PLAYLIST, &uid, Some(&value), at)?;
        }
    }
    deleted(tx, server, PLAYLIST, &there, at)?;

    let heard = rows(
        tx,
        server,
        &format!(
            "SELECT e.slug || '/' || e.episode_id, json_set({NAMED}, '$.at', e.at)
             FROM history e {NAMES}
             LEFT JOIN listened l ON l.server = ?1 AND l.slug = e.slug
                 AND l.episode_id = e.episode_id
             WHERE e.server = ?1 AND e.slug <> '{FILES}' AND coalesce(l.finished, 1) = 1
             ORDER BY e.at DESC LIMIT {MOST}"
        ),
    )?;
    for (id, mut value) in heard {
        let when = to_ms(value["at"].as_f64().unwrap_or_default());
        let old = current(tx, server, HEARD, &id)?.flatten();
        if old.is_none_or(|v| v["at"].as_i64().unwrap_or_default() < when) {
            value["at"] = when.into();
            put(tx, server, HEARD, &id, Some(&value), at)?;
        }
    }
    let cleared: Option<f64> = tx
        .query_row(
            "SELECT at FROM history_cleared WHERE server = ?1",
            [server],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(when) = cleared.map(to_ms) {
        let old = current(tx, server, CLEARED, "all")?.flatten();
        if old.is_none_or(|v| v.as_i64().unwrap_or_default() < when) {
            put(tx, server, CLEARED, "all", Some(&when.into()), when)?;
        }
    }
    Ok(())
}

fn follows(tx: &Transaction) -> Result<Vec<(String, Value)>> {
    let mut stmt = tx.prepare("SELECT slug, url, title FROM follows ORDER BY rowid")?;
    let all = stmt.query_map([], |r| {
        let (url, title): (String, String) = (r.get(1)?, r.get(2)?);
        Ok((r.get(0)?, json!({ "url": url, "title": title })))
    })?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}

/// The podcasts with a personal address that the listener has not agreed to share.
fn held_back(tx: &Transaction) -> Result<Vec<(String, Value)>> {
    let mut held = Vec::new();
    for (slug, value) in follows(tx)? {
        let personal = value["url"].as_str().is_some_and(publishers::is_personal);
        if personal && current(tx, PUBLISHERS, FOLLOW, &slug)?.flatten().is_none() {
            held.push((slug, value));
        }
    }
    Ok(held)
}

/// Gives a name to whatever has none yet.
fn name_all(tx: &Transaction, server: &str) -> Result<()> {
    for p in first_playlists() {
        tx.execute(
            "UPDATE playlists SET uid = ?2 WHERE id = (
                 SELECT id FROM playlists WHERE server = ?1 AND uid IS NULL AND deleted = 0
                 AND json ->> '$.name' = ?3 AND json ->> '$.rules' IS NOT NULL ORDER BY id LIMIT 1)
             AND NOT EXISTS (SELECT 1 FROM playlists WHERE server = ?1 AND uid = ?2)",
            [server, &first_uid(&p), &p.name],
        )?;
    }
    for table in ["playlists", "bookmarks"] {
        tx.execute(
            &format!(
                "UPDATE {table} SET uid = lower(hex(randomblob(16)))
                 WHERE server = ?1 AND uid IS NULL"
            ),
            [server],
        )?;
    }
    Ok(())
}

/// Things that are either there or not.
fn present(
    tx: &Transaction,
    server: &str,
    kind: &str,
    all: Vec<(String, Value)>,
    at: i64,
) -> Result<()> {
    let there: HashSet<_> = all.iter().map(|(id, _)| id.clone()).collect();
    for (id, value) in all {
        if current(tx, server, kind, &id)?.flatten().is_none() {
            put(tx, server, kind, &id, Some(&value), at)?;
        }
    }
    deleted(tx, server, kind, &there, at)
}

fn deleted(
    tx: &Transaction,
    server: &str,
    kind: &str,
    there: &HashSet<String>,
    at: i64,
) -> Result<()> {
    let mut stmt =
        tx.prepare("SELECT id FROM things WHERE server = ?1 AND kind = ?2 AND value IS NOT NULL")?;
    let ids = stmt.query_map([server, kind], |r| r.get::<_, String>(0))?;
    for id in ids.collect::<rusqlite::Result<Vec<_>>>()? {
        if !there.contains(&id) {
            put(tx, server, kind, &id, None, at)?;
        }
    }
    Ok(())
}

/// A playlist without what each device decides for itself.
fn shared(p: &Playlist) -> Result<Value> {
    from_json(&to_json(&Playlist {
        auto_download: 0,
        ..p.clone()
    })?)
}

fn playlists(tx: &Transaction, server: &str) -> Result<Vec<(String, Value)>> {
    let mut stmt = tx.prepare(
        "SELECT id, uid, place, json FROM playlists WHERE server = ?1 AND deleted = 0
         ORDER BY place, id",
    )?;
    let found = stmt.query_map([server], |r| {
        let row: (i64, String, i64, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        Ok(row)
    })?;
    let mut episodes = tx.prepare(&format!(
        "SELECT {NAMED} FROM playlist_episodes e {NAMES}
         WHERE e.playlist = ?2 AND e.slug <> '{FILES}' ORDER BY e.place"
    ))?;
    let mut all = Vec::new();
    for row in found {
        let (id, uid, place, json) = row?;
        let inside = episodes.query_map(params![server, id], |r| r.get::<_, String>(0))?;
        let inside = inside
            .map(|json| from_json::<Value>(&json?))
            .collect::<Result<Vec<_>>>()?;
        let playlist = shared(&from_json(&json)?)?;
        let value = json!({ "playlist": playlist, "place": place, "episodes": inside });
        all.push((uid, value));
    }
    Ok(all)
}

/// What is to go out. Nothing, if the server is not known to keep it.
pub(crate) fn outbox(conn: &Connection, server: &str) -> Result<ThingsPart> {
    let (cursor, kept): (i64, bool) = conn.query_row(
        "SELECT things_cursor, things_kept FROM sync_state WHERE server = ?1",
        [server],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut items = Vec::new();
    if kept {
        let mut stmt = conn.prepare(
            "SELECT kind, id, value, changed_at FROM things WHERE server = ?1 AND synced = 0
             AND coalesce(length(CAST(value AS BLOB)), 0) <= ?2 ORDER BY changed_at, rowid LIMIT ?3",
        )?;
        let mut rows = stmt.query(params![server, THING_BYTES as i64, LIMIT as i64])?;
        let mut bytes = 0;
        while let Some(r) = rows.next()? {
            let json: Option<String> = r.get(2)?;
            bytes += json.as_ref().map_or(0, String::len);
            if !items.is_empty() && bytes > THINGS_BYTES {
                break;
            }
            items.push(Thing {
                kind: r.get(0)?,
                id: r.get(1)?,
                value: json.map(|j| from_json(&j)).transpose()?,
                changed_at: r.get(3)?,
            });
        }
    }
    Ok(ThingsPart { cursor, items })
}

/// Takes in the answer. Returns whether something changed here, and whether there is more to send.
pub(crate) fn take_in(
    tx: &Transaction,
    server: &str,
    sent: &[Thing],
    answer: &ThingsPart,
    clock: i64,
) -> Result<(bool, bool)> {
    // Whatever was changed meanwhile must not be lost.
    compare(tx, server)?;
    for t in sent {
        tx.execute(
            "UPDATE things SET synced = 1 WHERE server = ?1 AND kind = ?2 AND id = ?3
             AND changed_at = ?4 AND value IS ?5",
            params![
                server,
                t.kind,
                t.id,
                t.changed_at,
                t.value.as_ref().map(ToString::to_string)
            ],
        )?;
    }
    let mut changed = false;
    for t in &answer.items {
        let at = if t.changed_at <= 2 {
            t.changed_at
        } else {
            t.changed_at.saturating_add(clock)
        };
        let mine: Option<(Option<String>, bool, i64)> = tx
            .query_row(
                "SELECT value, synced, changed_at FROM things
                 WHERE server = ?1 AND kind = ?2 AND id = ?3",
                [server, &t.kind, &t.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        // Mine goes out next time, unless the server would refuse it. What is from before all sharing
        // counts only where there is nothing yet.
        let newer = |mine: i64| mine > at || mine == at && at > 2;
        if (mine.as_ref()).is_some_and(|(_, synced, changed_at)| !synced && newer(*changed_at)) {
            continue;
        }
        let json = t.value.as_ref().map(ToString::to_string);
        if mine.map(|(value, ..)| value) != Some(json.clone()) {
            apply(tx, server, t)?;
            changed = true;
        }
        tx.execute(
            "INSERT OR REPLACE INTO things (server, kind, id, value, changed_at, synced)
             VALUES (?1, ?2, ?3, ?4, ?5, 1)",
            params![server, t.kind, t.id, json, at],
        )?;
    }
    tx.execute(
        "UPDATE sync_state SET things_cursor = ?2, things_kept = 1 WHERE server = ?1",
        params![server, answer.cursor],
    )?;
    let more = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM things WHERE server = ?1 AND synced = 0
             AND coalesce(length(CAST(value AS BLOB)), 0) <= ?2)",
        params![server, THING_BYTES as i64],
        |r| r.get(0),
    )?;
    Ok((changed, more))
}

/// Changes the list that a thing belongs to. Kinds from a newer version are only kept.
fn apply(tx: &Transaction, server: &str, t: &Thing) -> Result<()> {
    let split = || {
        let (slug, id) = t.id.split_once('/')?;
        Some(EpisodeKey {
            slug: slug.into(),
            episode_id: id.into(),
        })
    };
    match (t.kind.as_str(), &t.value) {
        (STAR, value) => {
            let Some(key) = split() else { return Ok(()) };
            let sql = if let Some(v) = value {
                name(tx, server, &key, v)?;
                "INSERT OR IGNORE INTO marks (server, slug, episode_id, mark)
                 VALUES (?1, ?2, ?3, 'starred')"
            } else {
                "DELETE FROM marks WHERE server = ?1 AND slug = ?2 AND episode_id = ?3
                 AND mark = 'starred'"
            };
            tx.execute(sql, [server, &key.slug, &key.episode_id])?;
        }
        (ARCHIVED, value) => {
            let Some(key) = split() else { return Ok(()) };
            let key = [server, &key.slug, &key.episode_id];
            tx.execute(
                "DELETE FROM marks WHERE server = ?1 AND slug = ?2 AND episode_id = ?3
                 AND mark IN ('archived', 'gone', 'kept')",
                key,
            )?;
            let gone = value.as_ref().is_some_and(|v| v["gone"] == true);
            let marks: &[&str] = match value {
                Some(_) if gone => &["archived", "gone"],
                Some(_) => &["archived"],
                // Keeps `archive_played` from putting it back.
                None => &["kept"],
            };
            for mark in marks {
                tx.execute(
                    &format!(
                        "INSERT INTO marks (server, slug, episode_id, mark)
                         VALUES (?1, ?2, ?3, '{mark}')"
                    ),
                    key,
                )?;
            }
        }
        (FOLLOW, value) if server == PUBLISHERS => match value {
            Some(v) => publishers::follow(
                tx,
                &t.id,
                v["url"].as_str().unwrap_or_default(),
                v["title"].as_str().unwrap_or_default(),
            )?,
            None => publishers::leave(tx, &t.id)?,
        },
        (BOOKMARK, None) => {
            let sql = "DELETE FROM bookmarks WHERE server = ?1 AND uid = ?2";
            tx.execute(sql, [server, &t.id])?;
        }
        (BOOKMARK, Some(v)) => {
            let Some(key) = episode(v) else { return Ok(()) };
            name(tx, server, &key, v)?;
            let sql = "DELETE FROM bookmarks WHERE server = ?1 AND uid = ?2";
            tx.execute(sql, [server, &t.id])?;
            tx.execute(
                "INSERT INTO bookmarks (server, slug, episode_id, position, title, uid, length, original)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    server,
                    key.slug,
                    key.episode_id,
                    v["position"].as_f64().unwrap_or_default().max(0.0),
                    v["name"].as_str().unwrap_or_default(),
                    t.id,
                    v["length"].as_f64(),
                    v["original"].as_f64()
                ],
            )?;
        }
        (PLAYLIST, None) => {
            let sql = "UPDATE playlists SET deleted = 1 WHERE server = ?1 AND uid = ?2";
            tx.execute(sql, [server, &t.id])?;
        }
        (PLAYLIST, Some(v)) => apply_playlist(tx, server, &t.id, v)?,
        (HEARD, Some(v)) => {
            let Some((key, at)) = split().zip(v["at"].as_i64()) else {
                return Ok(());
            };
            name(tx, server, &key, v)?;
            tx.execute(
                "INSERT INTO history (server, slug, episode_id, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (server, slug, episode_id) DO UPDATE SET at = max(at, excluded.at)",
                params![server, key.slug, key.episode_id, to_julian(at)],
            )?;
        }
        (PLAYING, Some(v)) => {
            if let Some(key) = episode(v) {
                name(tx, server, &key, v)?;
            }
        }
        (CLEARED, Some(v)) => {
            tx.execute(
                "INSERT INTO history_cleared (server, at) VALUES (?1, ?2)
                 ON CONFLICT (server) DO UPDATE SET at = max(at, excluded.at)",
                params![server, to_julian(v.as_i64().unwrap_or_default())],
            )?;
        }
        _ => {}
    }
    Ok(())
}

fn apply_playlist(tx: &Transaction, server: &str, uid: &str, v: &Value) -> Result<()> {
    // One that this version cannot read stays as it is.
    let Ok(mut p) = serde_json::from_value::<Playlist>(v["playlist"].clone()) else {
        return Ok(());
    };
    let place = v["place"].as_i64().unwrap_or_default();
    let mine: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, json FROM playlists WHERE server = ?1 AND uid = ?2",
            [server, uid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let id = if let Some((id, json)) = mine {
        p.auto_download = from_json::<Playlist>(&json)?.auto_download;
        tx.execute(
            "UPDATE playlists SET json = ?2, place = ?3, deleted = 0 WHERE id = ?1",
            params![id, to_json(&p)?, place],
        )?;
        id
    } else {
        tx.execute(
            "INSERT INTO playlists (server, json, place, uid) VALUES (?1, ?2, ?3, ?4)",
            params![server, to_json(&p)?, place, uid],
        )?;
        tx.last_insert_rowid()
    };
    // Files of the listener's own are on no other device, so they stay, at the end.
    tx.execute(
        "DELETE FROM playlist_episodes WHERE playlist = ?1 AND slug <> ?2",
        params![id, FILES],
    )?;
    tx.execute(
        "UPDATE playlist_episodes SET place = place + 1000000 WHERE playlist = ?1 AND place < 1000000",
        [id],
    )?;
    let episodes = v["episodes"].as_array().into_iter().flatten();
    for (place, e) in episodes.take(MOST).enumerate() {
        let Some(key) = episode(e) else { continue };
        name(tx, server, &key, e)?;
        tx.execute(
            "INSERT OR REPLACE INTO playlist_episodes (playlist, slug, episode_id, place)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, key.slug, key.episode_id, place as i64],
        )?;
    }
    Ok(())
}

fn episode(v: &Value) -> Option<EpisodeKey> {
    Some(EpisodeKey {
        slug: v["slug"].as_str()?.into(),
        episode_id: v["episodeId"].as_str()?.into(),
    })
}

fn name(tx: &Transaction, server: &str, key: &EpisodeKey, v: &Value) -> Result<()> {
    let text = |name: &str| v[name].as_str().unwrap_or_default();
    remember(
        tx,
        server,
        &key.slug,
        &key.episode_id,
        text("title"),
        text("podcast"),
        v["duration"].as_f64(),
    )
}
