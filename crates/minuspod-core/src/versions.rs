//! Keeps the listener's place and bookmarks when the server cuts an episode again by itself.
//!
//! A position only means something together with the audio it was heard in. So this device remembers
//! what was cut from each version that it came across. The length that is saved with every position
//! tells which of them it belongs to, also when it comes from another device.
//!
//! A bookmark keeps the position it was made at, and where that is in the original as soon as that is
//! known. Each device works out from there where it is in the version that it plays.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    Bookmark, Client, EpisodeKey, Listened, Result, Store,
    early::{before_cuts, is_finished},
    wave::Cuts,
    work_done,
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

/// What was heard when a bookmark was made.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sound<'a> {
    /// Audio of this length.
    Long(f64),
    /// A preview with these cuts.
    Preview(&'a [(f64, f64)]),
    Unknown,
}

/// The one that is that long.
fn nearest(all: &[Version], length: f64) -> Option<&Version> {
    let near = all.iter().filter(|v| v.off(length) <= SLACK);
    near.min_by(|a, b| a.off(length).total_cmp(&b.off(length)))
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
    // Only a server knows what was cut.
    if !client.has_server() {
        return;
    }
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
        // Older bookmarks belong to what was known until now.
        self.place_bookmarks(server, key)?;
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
        let Some(from) = nearest(&all, heard.duration) else {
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

    /// All bookmarks, episode by episode and in the order they are heard. The positions are those in
    /// the version that is played here.
    pub fn bookmarks(&self, server: &str) -> Result<Vec<Bookmark>> {
        let mut all = self.read_bookmarks(server)?;
        let open = all.iter().filter(|(_, original)| original.is_none());
        let open: HashSet<_> = open.map(|(b, _)| b.key.clone()).collect();
        if !open.is_empty() {
            for key in &open {
                self.place_bookmarks(server, key)?;
            }
            all = self.read_bookmarks(server)?;
        }
        let mut cuts: HashMap<EpisodeKey, Option<(Cuts, f64)>> = HashMap::new();
        for (b, original) in &mut all {
            let Some(original) = *original else { continue };
            if !cuts.contains_key(&b.key) {
                let here = self.version_here(server, &b.key)?;
                let fit = here.and_then(|v| Some((v.fit()?, v.length)));
                cuts.insert(b.key.clone(), fit);
            }
            if let Some(Some((cuts, length))) = cuts.get(&b.key) {
                b.position = cuts.heard(original).clamp(0.0, *length);
            }
        }
        let mut all: Vec<_> = all.into_iter().map(|(b, _)| b).collect();
        all.sort_by(|a, b| {
            let keys = a.key.cmp(&b.key);
            keys.then(a.position.total_cmp(&b.position))
        });
        Ok(all)
    }

    /// As they were made, and where they are in the original.
    fn read_bookmarks(&self, server: &str) -> Result<Vec<(Bookmark, Option<f64>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, slug, episode_id, position, title, original FROM bookmarks
             WHERE server = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([server], |r| {
            let bookmark = Bookmark {
                id: r.get(0)?,
                key: EpisodeKey {
                    slug: r.get(1)?,
                    episode_id: r.get(2)?,
                },
                position: r.get(3)?,
                title: r.get(4)?,
            };
            Ok((bookmark, r.get(5)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_bookmark(
        &self,
        server: &str,
        key: &EpisodeKey,
        at: f64,
        title: &str,
        sound: Sound,
    ) -> Result<()> {
        let (length, original) = match sound {
            Sound::Long(length) => (Some(length).filter(|l| *l > 0.0), None),
            Sound::Preview(cuts) => (None, Some(before_cuts(at, cuts))),
            Sound::Unknown => (None, None),
        };
        self.conn().execute(
            "INSERT INTO bookmarks (server, slug, episode_id, position, title, length, original)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                server,
                key.slug,
                key.episode_id,
                at,
                title,
                length,
                original
            ],
        )?;
        // Before it is shared, as another device may not know this version.
        self.place_bookmarks(server, key)
    }

    pub fn has_bookmarks(&self, server: &str, key: &EpisodeKey) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM bookmarks
             WHERE server = ?1 AND slug = ?2 AND episode_id = ?3)",
            [server, &key.slug, &key.episode_id],
            |r| r.get(0),
        )?)
    }

    /// Finds out where the bookmarks of an episode are in the original, if that is not known yet. One
    /// that does not say what it was made in is taken to belong to what is played here.
    fn place_bookmarks(&self, server: &str, key: &EpisodeKey) -> Result<()> {
        let open: Vec<(i64, f64, Option<f64>)> = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT id, position, length FROM bookmarks WHERE server = ?1 AND slug = ?2
                 AND episode_id = ?3 AND original IS NULL",
            )?;
            let rows = stmt.query_map([server, &key.slug, &key.episode_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if open.is_empty() {
            return Ok(());
        }
        let all = self.versions(server, key)?;
        let here = self.version_here(server, key)?;
        for (id, at, length) in open {
            let version = match length {
                Some(length) => nearest(&all, length),
                None => here.as_ref(),
            };
            if let Some(cuts) = version.and_then(Version::fit) {
                let sql = "UPDATE bookmarks SET original = ?2 WHERE id = ?1";
                self.conn()
                    .execute(sql, params![id, cuts.original(at, true)])?;
            }
        }
        Ok(())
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

    fn marks(store: &Store) -> Vec<(String, f64)> {
        let all = store.bookmarks("s").unwrap().into_iter();
        all.map(|b| (b.title, b.position)).collect()
    }

    #[test]
    fn bookmarks_stay_at_the_same_words() {
        let store = Store::in_memory().unwrap();
        let mark = |title: &str, at, sound| {
            let added = store.add_bookmark("s", &key(), at, title, sound);
            added.unwrap();
        };
        let is = |want: &[(&str, f64)]| {
            let want: Vec<_> = want.iter().map(|(n, at)| (n.to_string(), *at)).collect();
            assert_eq!(marks(&store), want);
        };
        // From before versions were remembered, and made in a preview without the ad at 100.
        mark("old", 1000.0, Sound::Unknown);
        mark("preview", 1050.0, Sound::Preview(&[]));
        is(&[("old", 1000.0), ("preview", 1050.0)]);
        let first = version(3500.0, &[(100.0, 200.0)], 35);
        store.note_version("s", &key(), &first).unwrap();
        is(&[("preview", 950.0), ("old", 1000.0)]);
        mark("start", 50.0, Sound::Long(3500.04));
        mark("ad", 420.0, Sound::Long(3500.04));

        // The old audio still plays when one is made after the server has cut again.
        let cuts = [(90.0, 210.0), (500.0, 560.0), (2000.0, 2060.0)];
        store
            .note_version("s", &key(), &version(3360.0, &cuts, 33))
            .unwrap();
        mark("late", 1010.0, Sound::Long(3500.0));
        let new = [
            ("start", 50.0),
            ("ad", 380.0),
            ("preview", 870.0),
            ("old", 920.0),
            ("late", 930.0),
        ];
        is(&new);
        // However often it changes, they come back to where they were.
        store.note_version("s", &key(), &first).unwrap();
        is(&[
            ("start", 50.0),
            ("ad", 420.0),
            ("preview", 950.0),
            ("old", 1000.0),
            ("late", 1010.0),
        ]);
        store
            .note_version("s", &key(), &version(3360.0, &cuts, 33))
            .unwrap();
        is(&new);

        // Made in audio that nobody here knows the cuts of.
        mark("other", 1000.0, Sound::Long(3000.0));
        assert!(marks(&store).contains(&("other".into(), 1000.0)));
        // A copy from before the new cut has its own places.
        let copy = Download {
            key: key(),
            title: String::new(),
            podcast: String::new(),
            path: "x".into(),
            bytes: 35,
        };
        store.add("s", &copy).unwrap();
        assert!(marks(&store).contains(&("ad".into(), 420.0)));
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
