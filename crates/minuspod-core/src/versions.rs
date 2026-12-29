//! Keeps the listener's place when the server cuts an episode again by itself.
//!
//! A position only means something together with the audio it was heard in. So this device remembers
//! what was cut from each version that it came across. The length that is saved with every position
//! tells which of them it belongs to, also when it comes from another device.

use std::time::Duration;

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    Client, EpisodeKey, Listened, Result, Store, early::is_finished, wave::Cuts, work_done,
};

/// The listener waits for this. Without an answer the place stays as it is.
const PATIENCE: Duration = Duration::from_secs(2);
/// Players do not measure quite the length that the server gives.
const SLACK: f64 = 3.0;
/// More versions of one episode are not remembered.
const MOST: u32 = 6;

pub(crate) const TABLE: &str = "
    -- What the server cut from each version of an episode, the newest version last.
    CREATE TABLE IF NOT EXISTS versions (
        server TEXT NOT NULL,
        slug TEXT NOT NULL,
        episode_id TEXT NOT NULL,
        length REAL NOT NULL,
        original REAL NOT NULL,
        cuts TEXT NOT NULL,
        bytes INTEGER,
        PRIMARY KEY (server, slug, episode_id, length, cuts)
    ) STRICT;";

/// An episode as the server cut it at some time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    /// How long it is, and how long it was before the cuts.
    pub length: f64,
    pub original: f64,
    /// From and to, in seconds of the original.
    pub cuts: Vec<(f64, f64)>,
    pub bytes: Option<u64>,
}

impl Version {
    /// None if the server is not done, or what it says does not fit together.
    pub(crate) fn from_api(episode: &Value) -> Option<Self> {
        let known = |name: &str| episode[name].as_f64().filter(|d| *d > 0.0);
        let found = work_done::found(episode);
        let cut = found
            .iter()
            .filter(|f| f.cut && f.fate != work_done::BEEPED);
        let version = Self {
            length: known("newDuration")?,
            original: known("originalDuration")?,
            cuts: cut.map(|f| (f.start, f.end)).collect(),
            bytes: episode["fileSize"].as_u64(),
        };
        (is_finished(episode) && version.fit().is_some()).then_some(version)
    }

    fn fit(&self) -> Option<Cuts> {
        Cuts::fit(self.original, self.length, &self.cuts)
    }

    fn off(&self, length: f64) -> f64 {
        (self.length - length).abs()
    }
}

/// Asks how the server cut an episode, and remembers it. `copy` is the size of the file if it has
/// just been downloaded, as the server does not always tell.
pub async fn look_at_version(client: &Client, store: &Store, key: &EpisodeKey, copy: Option<u64>) {
    // Playing goes on without it, and tells what is wrong.
    if let Ok(Ok(episode)) = timeout(PATIENCE, client.episode_json(key)).await
        && let Some(mut version) = Version::from_api(&episode)
    {
        version.bytes = copy.or(version.bytes);
        let _ = store.note_version(client.address(), key, &version);
    }
}

impl Store {
    pub fn note_version(&self, server: &str, key: &EpisodeKey, v: &Version) -> Result<()> {
        let conn = self.conn();
        // The row moves to the end.
        conn.execute(
            "INSERT OR REPLACE INTO versions
             (server, slug, episode_id, length, original, cuts, bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, coalesce(?7, (SELECT bytes FROM versions
                 WHERE server = ?1 AND slug = ?2 AND episode_id = ?3
                 AND length = ?4 AND cuts = ?6)))",
            params![
                server,
                key.slug,
                key.episode_id,
                v.length,
                v.original,
                json!(v.cuts).to_string(),
                v.bytes.map(|b| b as i64)
            ],
        )?;
        // One that was downloaded has to stay known for as long as the file is here.
        conn.execute(
            "DELETE FROM versions WHERE server = ?1 AND slug = ?2 AND episode_id = ?3
             AND rowid NOT IN (SELECT rowid FROM versions
                 WHERE server = ?1 AND slug = ?2 AND episode_id = ?3
                 ORDER BY rowid DESC LIMIT ?4)
             AND bytes IS NOT (SELECT bytes FROM downloads
                 WHERE server = ?1 AND slug = ?2 AND episode_id = ?3)",
            params![server, key.slug, key.episode_id, MOST],
        )?;
        Ok(())
    }

    /// The newest first.
    fn versions(&self, server: &str, key: &EpisodeKey) -> Result<Vec<Version>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT length, original, cuts, bytes FROM versions
             WHERE server = ?1 AND slug = ?2 AND episode_id = ?3 ORDER BY rowid DESC",
        )?;
        let rows = stmt.query_map([server, &key.slug, &key.episode_id], |r| {
            Ok(Version {
                length: r.get(0)?,
                original: r.get(1)?,
                cuts: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                bytes: r.get::<_, Option<i64>>(3)?.map(|b| b as u64),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The version that is played here: the one that was downloaded, or else the server's.
    fn version_here(&self, server: &str, key: &EpisodeKey) -> Result<Option<Version>> {
        let copy = self.downloads(server)?.into_iter().find(|d| d.key == *key);
        let mut all = self.versions(server, key)?.into_iter();
        Ok(match copy {
            Some(d) => all.find(|v| v.bytes == Some(d.bytes)),
            None => all.next(),
        })
    }

    /// How long the version is that is played here, if that is known.
    pub fn length_here(&self, server: &str, key: &EpisodeKey) -> Option<f64> {
        let here = self.version_here(server, key).ok().flatten();
        here.map(|v| v.length)
    }

    /// Moves the saved position to the same words in the version that is played here. None if it
    /// belongs to that already, or nobody knows what was cut from the other.
    pub fn keep_place(&self, server: &str, key: &EpisodeKey) -> Result<Option<Listened>> {
        let heard = self.listened(server)?.remove(key);
        let Some(mut heard) = heard.filter(|l| !l.finished && l.position > 0.0) else {
            return Ok(None);
        };
        let Some(here) = self.version_here(server, key)? else {
            return Ok(None);
        };
        let all = self.versions(server, key)?;
        let near = all.iter().filter(|v| v.off(heard.duration) <= SLACK);
        let Some(from) =
            near.min_by(|a, b| a.off(heard.duration).total_cmp(&b.off(heard.duration)))
        else {
            return Ok(None);
        };
        // Hardly a difference in length says nothing about which one it was.
        if here.off(heard.duration) <= from.off(heard.duration) + 0.1 {
            return Ok(None);
        }
        let (Some(old), Some(new)) = (from.fit(), here.fit()) else {
            return Ok(None);
        };
        let place = new.heard(old.original(heard.position, true));
        heard.position = place.clamp(0.0, here.length);
        heard.duration = here.length;
        self.save_listened(server, key, heard)?;
        Ok(Some(heard))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Download;

    fn key() -> EpisodeKey {
        EpisodeKey {
            slug: "a".into(),
            episode_id: "1".into(),
        }
    }

    fn version(length: f64, cuts: &[(f64, f64)], bytes: u64) -> Version {
        Version {
            length,
            original: 3600.0,
            cuts: cuts.to_vec(),
            bytes: Some(bytes),
        }
    }

    fn hear(store: &Store, position: f64, duration: f64) {
        let l = Listened {
            position,
            duration,
            finished: false,
        };
        store.save_listened("s", &key(), l).unwrap();
    }

    fn place(store: &Store) -> Option<(f64, f64)> {
        let moved = store.keep_place("s", &key()).unwrap();
        moved.map(|l| (l.position, l.duration))
    }

    #[test]
    fn a_new_cut_moves_the_place_to_the_same_words() {
        let store = Store::in_memory().unwrap();
        let first = version(3500.0, &[(100.0, 200.0)], 35);
        store.note_version("s", &key(), &first).unwrap();
        // Heard 1100 seconds into the original.
        hear(&store, 1000.0, 3500.04);
        assert_eq!(place(&store), None);

        // More ads were found before and after, and the first one was longer.
        let cuts = [(90.0, 210.0), (500.0, 560.0), (2000.0, 2060.0)];
        let second = version(3360.0, &cuts, 33);
        store.note_version("s", &key(), &second).unwrap();
        assert_eq!(place(&store), Some((920.0, 3360.0)));
        // Once is enough.
        assert_eq!(place(&store), None);
        assert_eq!(store.length_here("s", &key()), Some(3360.0));

        // A device that still has the first version was used since.
        hear(&store, 1010.0, 3500.0);
        assert_eq!(place(&store), Some((930.0, 3360.0)));

        // The place is in what is gone now, so it goes on after that.
        hear(&store, 420.0, 3500.0);
        assert_eq!(place(&store), Some((380.0, 3360.0)));

        // The server cut less again.
        store.note_version("s", &key(), &first).unwrap();
        hear(&store, 920.0, 3360.0);
        assert_eq!(place(&store), Some((1000.0, 3500.0)));
    }

    #[test]
    fn what_nobody_knows_stays_where_it_is() {
        let store = Store::in_memory().unwrap();
        hear(&store, 1000.0, 3500.0);
        assert_eq!(place(&store), None);
        let now = version(3360.0, &[(90.0, 330.0)], 33);
        store.note_version("s", &key(), &now).unwrap();
        assert_eq!(place(&store), None);
        let done = Listened {
            position: 0.0,
            duration: 3500.0,
            finished: true,
        };
        store.save_listened("s", &key(), done).unwrap();
        assert_eq!(place(&store), None);
    }

    #[test]
    fn a_downloaded_copy_keeps_its_own_cuts() {
        let store = Store::in_memory().unwrap();
        let first = version(3500.0, &[(100.0, 200.0)], 35);
        store.note_version("s", &key(), &first).unwrap();
        let copy = Download {
            key: key(),
            title: String::new(),
            podcast: String::new(),
            path: "x".into(),
            bytes: 35,
        };
        store.add("s", &copy).unwrap();
        // The server does not tell the size every time.
        let same = Version {
            bytes: None,
            ..first
        };
        store.note_version("s", &key(), &same).unwrap();
        for n in 0..10 {
            let gone = 200.0 + f64::from(n);
            let next = version(3600.0 - gone, &[(100.0, 100.0 + gone)], 40);
            store.note_version("s", &key(), &next).unwrap();
        }
        hear(&store, 1000.0, 3500.0);
        assert_eq!(place(&store), None);
        assert_eq!(store.length_here("s", &key()), Some(3500.0));
        // Went on elsewhere with the server's version, at 1300 of the original.
        hear(&store, 1091.0, 3391.0);
        assert_eq!(place(&store), Some((1200.0, 3500.0)));
        // One that is known by nothing here is left alone.
        let other = Download { bytes: 7, ..copy };
        store.add("s", &other).unwrap();
        hear(&store, 1091.0, 3391.0);
        assert_eq!(place(&store), None);
    }

    #[test]
    fn a_version_is_only_taken_when_it_is_done_and_fits() {
        let mut api = json!({
            "status": "completed", "originalDuration": 3600.0, "newDuration": 3500.0, "fileSize": 5,
            "adMarkers": [
                { "start": 100.0, "end": 200.0 },
                { "start": 300.0, "end": 330.0, "actionApplied": "beep" },
            ],
            "pendingReviewMarkers": [{ "start": 400.0, "end": 430.0 }],
        });
        let found = Version::from_api(&api);
        assert_eq!(found, Some(version(3500.0, &[(100.0, 200.0)], 5)));
        api["newDuration"] = json!(3000.0);
        assert_eq!(Version::from_api(&api), None);
        api["newDuration"] = json!(3500.0);
        api["status"] = json!("processing");
        assert_eq!(Version::from_api(&api), None);
    }
}
