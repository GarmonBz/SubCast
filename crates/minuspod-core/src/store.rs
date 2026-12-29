use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Details, Result};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EpisodeKey {
    pub slug: String,
    pub episode_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    pub path: PathBuf,
    pub bytes: u64,
}

/// What the lists kept on this device need to show an episode without asking the server.
#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeInfo {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    pub duration: Option<f64>,
}

/// How far the listener got.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Listened {
    /// Seconds from the start. Zero once the episode has been played to the end.
    pub position: f64,
    pub duration: f64,
    pub finished: bool,
}

/// A place in an episode that the listener wants to find again.
#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub id: i64,
    pub key: EpisodeKey,
    pub position: f64,
    pub title: String,
}

/// Something the listener said about an episode, kept on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Starred,
    /// Done with, so New releases leaves it out.
    Archived,
    /// Its audio was deleted from the server, here or on another device.
    Gone,
}

impl Mark {
    fn name(self) -> &'static str {
        match self {
            Self::Starred => "starred",
            Self::Archived => "archived",
            Self::Gone => "gone",
        }
    }
}

/// The episodes and listening positions saved on this device, filed per server address.
pub struct Store(Mutex<Connection>);

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS downloads (
                server TEXT NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                title TEXT NOT NULL,
                podcast TEXT NOT NULL,
                path TEXT NOT NULL,
                bytes INTEGER NOT NULL,
                added_at INTEGER NOT NULL DEFAULT (unixepoch()),
                PRIMARY KEY (server, slug, episode_id)
            ) STRICT;
            CREATE TABLE IF NOT EXISTS listened (
                server TEXT NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                position REAL NOT NULL,
                duration REAL NOT NULL,
                finished INTEGER NOT NULL,
                updated_at REAL NOT NULL,
                PRIMARY KEY (server, slug, episode_id)
            ) STRICT;
            CREATE TABLE IF NOT EXISTS known (
                server TEXT NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                title TEXT NOT NULL,
                podcast TEXT NOT NULL,
                duration REAL,
                PRIMARY KEY (server, slug, episode_id)
            ) STRICT;
            CREATE TABLE IF NOT EXISTS up_next (
                server TEXT NOT NULL,
                place INTEGER NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                PRIMARY KEY (server, place)
            ) STRICT;
            -- What the publisher says, as JSON. A show has an empty episode_id.
            CREATE TABLE IF NOT EXISTS details (
                server TEXT NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                json TEXT NOT NULL,
                PRIMARY KEY (server, slug, episode_id)
            ) STRICT;
            -- How far this device has read each place it shares its progress with.
            CREATE TABLE IF NOT EXISTS sync_state (
                server TEXT NOT NULL PRIMARY KEY,
                target TEXT NOT NULL,
                library TEXT NOT NULL DEFAULT '',
                cursor INTEGER NOT NULL DEFAULT 0,
                heard_cursor INTEGER NOT NULL DEFAULT 0
            ) STRICT;
            -- Set while a changed Up next has not been shared yet.
            CREATE TABLE IF NOT EXISTS up_next_changed (
                server TEXT NOT NULL PRIMARY KEY,
                at INTEGER NOT NULL
            ) STRICT;
            CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY,
                server TEXT NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                position REAL NOT NULL,
                title TEXT NOT NULL
            ) STRICT;
            CREATE TABLE IF NOT EXISTS marks (
                server TEXT NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                mark TEXT NOT NULL,
                PRIMARY KEY (server, slug, episode_id, mark)
            ) STRICT;
            -- The shape of an episode's sound.
            CREATE TABLE IF NOT EXISTS waves (
                server TEXT NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                length REAL NOT NULL,
                peaks BLOB NOT NULL,
                bodies BLOB NOT NULL,
                PRIMARY KEY (server, slug, episode_id)
            ) STRICT;
            -- Episodes that were played while the server was still at work on them: how far, and
            -- which ads were cut by then.
            CREATE TABLE IF NOT EXISTS early (
                server TEXT NOT NULL,
                slug TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                position REAL NOT NULL,
                cuts TEXT NOT NULL,
                PRIMARY KEY (server, slug, episode_id)
            ) STRICT;
            -- Downloads made before `known` existed.
            INSERT OR IGNORE INTO known (server, slug, episode_id, title, podcast)
                SELECT server, slug, episode_id, title, podcast FROM downloads;",
        )?;
        // Statistics from before each device had a name in them.
        let nameless = conn.prepare("SELECT day FROM heard").is_ok()
            && conn.prepare("SELECT device FROM heard").is_err();
        if nameless {
            conn.execute("ALTER TABLE heard RENAME TO heard_before", [])?;
        }
        conn.execute_batch(crate::library::TABLES)?;
        conn.execute_batch(crate::versions::TABLE)?;
        if nameless {
            conn.execute_batch(
                "INSERT INTO heard (server, device, day, slug, listened, faster, skipped, ads)
                     SELECT server, (SELECT id FROM device), day, slug, listened, faster, skipped,
                            ads FROM heard_before;
                 DROP TABLE heard_before;",
            )?;
        }
        Self::sweep(&conn)?;
        crate::things::create(&conn)?;
        // Whether the row has been shared since it last changed.
        let has_synced = conn.prepare("SELECT synced FROM listened").is_ok();
        if !has_synced {
            let sql = "ALTER TABLE listened ADD COLUMN synced INTEGER NOT NULL DEFAULT 0";
            conn.execute(sql, [])?;
        }
        if conn.prepare("SELECT trimmed FROM heard").is_err() {
            let sql = "ALTER TABLE heard ADD COLUMN trimmed REAL NOT NULL DEFAULT 0";
            conn.execute(sql, [])?;
        }
        if conn.prepare("SELECT heard_cursor FROM sync_state").is_err() {
            let sql = "ALTER TABLE sync_state ADD COLUMN heard_cursor INTEGER NOT NULL DEFAULT 0";
            conn.execute(sql, [])?;
        }
        Ok(Self(Mutex::new(conn)))
    }

    pub fn downloads(&self, server: &str) -> Result<Vec<Download>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT slug, episode_id, title, podcast, path, bytes FROM downloads
             WHERE server = ?1 ORDER BY added_at DESC, rowid DESC",
        )?;
        let rows = stmt.query_map([server], |r| {
            Ok(Download {
                key: EpisodeKey {
                    slug: r.get(0)?,
                    episode_id: r.get(1)?,
                },
                title: r.get(2)?,
                podcast: r.get(3)?,
                path: PathBuf::from(r.get::<_, String>(4)?),
                bytes: r.get::<_, i64>(5)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add(&self, server: &str, d: &Download) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT OR REPLACE INTO downloads (server, slug, episode_id, title, podcast, path, bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                server,
                d.key.slug,
                d.key.episode_id,
                d.title,
                d.podcast,
                d.path.to_string_lossy(),
                d.bytes as i64
            ],
        )?;
        // Keeps the title for the other lists after the file is deleted.
        conn.execute(
            "INSERT OR IGNORE INTO known (server, slug, episode_id, title, podcast)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![server, d.key.slug, d.key.episode_id, d.title, d.podcast],
        )?;
        Ok(())
    }

    /// Corrects the saved paths after the folder that holds the episodes was renamed.
    pub fn files_moved(&self, from: &Path, to: &Path) -> Result<()> {
        // With the separator, so that a folder with a longer name does not match.
        let end = std::path::MAIN_SEPARATOR;
        let [from, to] = [from, to].map(|p| format!("{}{end}", p.display()));
        self.conn().execute(
            "UPDATE downloads SET path = ?2 || substr(path, length(?1) + 1)
             WHERE substr(path, 1, length(?1)) = ?1",
            [from, to],
        )?;
        Ok(())
    }

    pub fn listened(&self, server: &str) -> Result<HashMap<EpisodeKey, Listened>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT slug, episode_id, position, duration, finished FROM listened WHERE server = ?1",
        )?;
        let rows = stmt.query_map([server], |r| {
            let key = EpisodeKey {
                slug: r.get(0)?,
                episode_id: r.get(1)?,
            };
            let listened = Listened {
                position: r.get(2)?,
                duration: r.get(3)?,
                finished: r.get(4)?,
            };
            Ok((key, listened))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_listened(&self, server: &str, key: &EpisodeKey, l: Listened) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO listened
             (server, slug, episode_id, position, duration, finished, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, julianday('now'))",
            params![
                server,
                key.slug,
                key.episode_id,
                l.position,
                l.duration,
                l.finished
            ],
        )?;
        if l.finished {
            // Heard once more, so it may be archived again.
            self.conn().execute(
                "DELETE FROM marks WHERE server = ?1 AND slug = ?2 AND episode_id = ?3
                 AND mark = 'kept'",
                [server, &key.slug, &key.episode_id],
            )?;
        }
        Ok(())
    }

    /// The episodes the listener is in the middle of, last played first.
    pub fn unfinished(&self, server: &str) -> Result<Vec<EpisodeKey>> {
        self.keys(
            "SELECT slug, episode_id FROM listened
             WHERE server = ?1 AND finished = 0 AND position > 0
             ORDER BY updated_at DESC, rowid DESC",
            server,
        )
    }

    pub fn known(&self, server: &str) -> Result<HashMap<EpisodeKey, EpisodeInfo>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT slug, episode_id, title, podcast, duration FROM known WHERE server = ?1",
        )?;
        let rows = stmt.query_map([server], |r| {
            let key = EpisodeKey {
                slug: r.get(0)?,
                episode_id: r.get(1)?,
            };
            let info = EpisodeInfo {
                key: key.clone(),
                title: r.get(2)?,
                podcast: r.get(3)?,
                duration: r.get(4)?,
            };
            Ok((key, info))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_known(&self, server: &str, e: &EpisodeInfo) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO known (server, slug, episode_id, title, podcast, duration)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                server,
                e.key.slug,
                e.key.episode_id,
                e.title,
                e.podcast,
                e.duration
            ],
        )?;
        Ok(())
    }

    /// Details saved earlier, for when the server cannot be reached. An empty episode id means
    /// the show itself.
    pub fn details(&self, server: &str, key: &EpisodeKey) -> Result<Option<Details>> {
        let found = self.conn().query_row(
            "SELECT json FROM details WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
            params![server, key.slug, key.episode_id],
            |r| r.get::<_, String>(0),
        );
        // Text from an older version that no longer fits is as good as none.
        Ok(found
            .optional()?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub fn save_details(&self, server: &str, key: &EpisodeKey, d: &Details) -> Result<()> {
        let json = serde_json::to_string(d).map_err(|e| crate::Error::Database(e.to_string()))?;
        self.conn().execute(
            "INSERT OR REPLACE INTO details (server, slug, episode_id, json)
             VALUES (?1, ?2, ?3, ?4)",
            params![server, key.slug, key.episode_id, json],
        )?;
        Ok(())
    }

    /// The episodes to play next, in order.
    pub fn up_next(&self, server: &str) -> Result<Vec<EpisodeKey>> {
        self.keys(
            "SELECT slug, episode_id FROM up_next WHERE server = ?1 ORDER BY place",
            server,
        )
    }

    pub fn save_up_next(&self, server: &str, keys: &[EpisodeKey]) -> Result<()> {
        let mut conn = self.conn();
        let change = conn.transaction()?;
        change.execute("DELETE FROM up_next WHERE server = ?1", [server])?;
        for (place, key) in keys.iter().enumerate() {
            change.execute(
                "INSERT INTO up_next (server, place, slug, episode_id) VALUES (?1, ?2, ?3, ?4)",
                params![server, place as i64, key.slug, key.episode_id],
            )?;
        }
        change.execute(
            "INSERT OR REPLACE INTO up_next_changed (server, at) VALUES (?1, ?2)",
            params![server, now_ms()],
        )?;
        Ok(change.commit()?)
    }

    /// All bookmarks, episode by episode and in the order they are heard.
    pub fn bookmarks(&self, server: &str) -> Result<Vec<Bookmark>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, slug, episode_id, position, title FROM bookmarks WHERE server = ?1
             ORDER BY slug, episode_id, position",
        )?;
        let rows = stmt.query_map([server], |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                key: EpisodeKey {
                    slug: r.get(1)?,
                    episode_id: r.get(2)?,
                },
                position: r.get(3)?,
                title: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_bookmark(&self, server: &str, key: &EpisodeKey, at: f64, title: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO bookmarks (server, slug, episode_id, position, title)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![server, key.slug, key.episode_id, at, title],
        )?;
        Ok(())
    }

    pub fn remove_bookmark(&self, id: i64) -> Result<()> {
        let sql = "DELETE FROM bookmarks WHERE id = ?1";
        self.conn().execute(sql, [id])?;
        Ok(())
    }

    /// The episodes with a mark, newest first.
    pub fn marked(&self, server: &str, mark: Mark) -> Result<Vec<EpisodeKey>> {
        let name = mark.name();
        self.keys(
            &format!(
                "SELECT slug, episode_id FROM marks WHERE server = ?1 AND mark = '{name}'
                 ORDER BY rowid DESC"
            ),
            server,
        )
    }

    /// Files away what was deleted, for New releases and for the other devices.
    pub fn set_deleted(&self, server: &str, key: &EpisodeKey, from_server: bool) -> Result<()> {
        if from_server {
            self.set_mark(server, key, Mark::Gone, true)?;
        }
        self.set_mark(server, key, Mark::Archived, true)
    }

    pub fn set_mark(&self, server: &str, key: &EpisodeKey, mark: Mark, on: bool) -> Result<()> {
        let sql = if on {
            "INSERT OR IGNORE INTO marks (server, slug, episode_id, mark) VALUES (?1, ?2, ?3, ?4)"
        } else {
            "DELETE FROM marks WHERE server = ?1 AND slug = ?2 AND episode_id = ?3 AND mark = ?4"
        };
        let conn = self.conn();
        let n = conn.execute(sql, params![server, key.slug, key.episode_id, mark.name()])?;
        if mark == Mark::Archived && !on && n > 0 {
            conn.execute(
                "DELETE FROM marks WHERE server = ?1 AND slug = ?2 AND episode_id = ?3
                 AND mark = 'gone'",
                [server, &key.slug, &key.episode_id],
            )?;
            // Keeps `archive_played` from putting it back.
            conn.execute(
                "INSERT OR IGNORE INTO marks (server, slug, episode_id, mark)
                 VALUES (?1, ?2, ?3, 'kept')",
                [server, &key.slug, &key.episode_id],
            )?;
        }
        Ok(())
    }

    pub(crate) fn keys(&self, sql: &str, server: &str) -> Result<Vec<EpisodeKey>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([server], |r| {
            Ok(EpisodeKey {
                slug: r.get(0)?,
                episode_id: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Deletes the file, then forgets it. If the file cannot be deleted (say, it is open), the
    /// entry stays so the user can try again. A file that is already gone is fine.
    pub fn delete(&self, server: &str, d: &Download) -> Result<()> {
        match std::fs::remove_file(&d.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        self.conn().execute(
            "DELETE FROM downloads WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
            params![server, d.key.slug, d.key.episode_id],
        )?;
        Ok(())
    }

    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        // Each change is one statement or transaction, so a panic elsewhere cannot leave it half done.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as i64)
}

/// Where an episode is saved. Names come from the server, so everything but plain characters is
/// escaped: the result always stays inside `root` and two episodes never share a file.
pub fn download_path(root: &Path, server: &str, key: &EpisodeKey) -> PathBuf {
    root.join(safe(server))
        .join(safe(&key.slug))
        .join(safe(&key.episode_id) + ".mp3")
}

fn safe(name: &str) -> String {
    // The prefix keeps reserved Windows names such as CON from being used as they are.
    let mut out = String::from("_");
    for b in name.bytes() {
        // Upper case is escaped too, because Windows file names ignore case.
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02x}"));
        }
    }
    out
}
