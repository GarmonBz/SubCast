//! Podcasts straight from their publishers, without a MinusPod server.
//!
//! The app then follows the feeds itself and keeps what it read in the `Store`. `Client` answers
//! from here, so that the screens do not have to know where a podcast comes from.
//!
//! A feed's address can hold a personal key. It is never part of a message, a file name or debug
//! output.

use std::{
    collections::{HashMap, HashSet},
    fmt,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use reqwest::{
    StatusCode,
    header::{CONTENT_TYPE, RANGE},
};
use roxmltree::Document;
use rusqlite::{OptionalExtension, Row, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::task::JoinSet;
use url::Url;

use crate::{
    Chapter, Checked, Details, Episode, EpisodeKey, EpisodePage, EpisodeQuery, EpisodeStatus,
    Error, Feed, FeedType, JobState, Preview, Result, ShowDetails, Sort, Store,
    client::{image, json, read_piece, save, send},
    details::chapter_image,
    model::ImportReport,
    preview::{self, Seen, publisher},
    remote::Piece,
    store::now_ms,
};

/// What the lists on this device are filed under while there is no server.
pub const PUBLISHERS: &str = "publishers";

/// How many feeds are read at the same time.
const AT_ONCE: usize = 8;
/// Some publishers send the whole file, whatever part of it was asked for.
const PIECE_TIMEOUT: Duration = Duration::from_secs(120);

pub(crate) const TABLES: &str = "
    -- The podcasts that the app follows itself. The address can hold a personal key.
    CREATE TABLE IF NOT EXISTS follows (
        slug TEXT NOT NULL PRIMARY KEY,
        url TEXT NOT NULL,
        title TEXT NOT NULL,
        artwork TEXT NOT NULL,
        details TEXT NOT NULL,
        etag TEXT NOT NULL,
        modified TEXT NOT NULL,
        checked_at INTEGER NOT NULL,
        problem TEXT
    ) STRICT;
    CREATE TABLE IF NOT EXISTS published (
        slug TEXT NOT NULL,
        episode_id TEXT NOT NULL,
        title TEXT NOT NULL,
        published TEXT,
        duration REAL,
        audio TEXT NOT NULL,
        artwork TEXT NOT NULL,
        chapters TEXT NOT NULL,
        details TEXT NOT NULL,
        PRIMARY KEY (slug, episode_id)
    ) STRICT;";

/// Where an episode's audio was found. Publishers count listeners with addresses that lead on to
/// the audio, and may put other ads in each time. All parts have to come from the same file.
#[derive(Clone)]
struct Landed {
    key: EpisodeKey,
    url: Url,
    total: u64,
}

#[derive(Clone)]
pub(crate) struct Publishers {
    store: Arc<Store>,
    landed: Arc<Mutex<Option<Landed>>>,
}

impl fmt::Debug for Publishers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Publishers")
    }
}

/// The same for one feed, however its address is written. It does not tell the address.
fn slug_of(url: &Url) -> String {
    let mut plain = format!(
        "{}{}",
        url.host_str().unwrap_or_default(),
        url.path().trim_end_matches('/')
    );
    if let Some(query) = url.query() {
        plain = format!("{plain}?{query}");
    }
    short_hash(&plain)
}

fn short_hash(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn web_address(text: &str) -> Option<Url> {
    let url = Url::parse(text.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then_some(url)
}

/// Whether an address seems to be for one listener only, as with podcasts that are paid for. This is a
/// guess: it knows the usual forms.
pub(crate) fn is_personal(address: &str) -> bool {
    const WORDS: [&str; 7] = [
        "private",
        "premium",
        "subscriber",
        "subscribers",
        "member",
        "members",
        "patreon",
    ];
    const KEYS: [&str; 9] = [
        "auth", "token", "key", "secret", "sig", "pass", "user", "email", "access",
    ];
    // Not ids with hyphens, which many public feeds have.
    let random = |text: &str| {
        let mut runs = text.split(|c: char| !c.is_ascii_alphanumeric());
        runs.any(|r| {
            r.len() >= 20
                && r.bytes().any(|b| b.is_ascii_digit())
                && r.bytes().any(|b| b.is_ascii_alphabetic())
        })
    };
    let Ok(url) = Url::parse(address) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default().to_lowercase();
    let path = url.path().to_lowercase();
    let mut words = host.split('.').chain(path.split('/'));
    !url.username().is_empty()
        || url.password().is_some()
        || words.any(|w| WORDS.contains(&w))
        || random(url.path())
        || url.query_pairs().any(|(name, value)| {
            let name = name.to_lowercase();
            KEYS.iter().any(|k| name.contains(k)) || random(&value)
        })
}

/// Follows a podcast that another device follows. What is in it comes with the next check.
pub(crate) fn follow(tx: &rusqlite::Transaction, slug: &str, url: &str, title: &str) -> Result<()> {
    // Whatever does not fit together did not come from this app.
    let Some(url) = web_address(url).filter(|u| slug_of(u) == slug) else {
        return Ok(());
    };
    tx.execute(
        "INSERT OR IGNORE INTO follows
         (slug, url, title, artwork, details, etag, modified, checked_at)
         VALUES (?1, ?2, ?3, '', '{}', '', '', 0)",
        [slug, url.as_str(), title],
    )?;
    Ok(())
}

pub(crate) fn leave(tx: &rusqlite::Transaction, slug: &str) -> Result<()> {
    tx.execute("DELETE FROM published WHERE slug = ?1", [slug])?;
    tx.execute("DELETE FROM follows WHERE slug = ?1", [slug])?;
    Ok(())
}

fn read_json<T: Default + for<'de> Deserialize<'de>>(json: &str) -> T {
    // Text from another version that no longer fits is as good as none.
    serde_json::from_str(json).unwrap_or_default()
}

fn write_json(d: &Details) -> Result<String> {
    serde_json::to_string(d).map_err(|e| Error::Database(e.to_string()))
}

const EPISODE: &str = "slug, episode_id, title, published, duration, artwork";

fn episode(r: &Row) -> rusqlite::Result<Episode> {
    Ok(Episode {
        feed_slug: Some(r.get(0)?),
        episode_id: r.get(1)?,
        title: r.get(2)?,
        // The publisher's audio can be played as it is.
        status: EpisodeStatus::Completed,
        job_state: JobState::Idle,
        published: r.get(3)?,
        artwork_thumb_url: r.get::<_, Option<String>>(5)?.filter(|a| !a.is_empty()),
        original_duration: r.get(4)?,
        new_duration: None,
        ads_removed: 0,
        time_saved: 0.0,
        pending_review_count: 0,
        audio_removed: false,
        error: None,
    })
}

impl Store {
    /// Files what a feed said. Episodes that it no longer lists stay. Returns how many are new, or
    /// None if the podcast is not followed any more.
    fn save_feed(&self, slug: &str, found: &Preview, seen: &Seen) -> Result<Option<u64>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let there = tx.execute(
            "UPDATE follows SET title = ?2, artwork = ?3, details = ?4, etag = ?5, modified = ?6,
                 checked_at = ?7, problem = NULL WHERE slug = ?1",
            params![
                slug,
                found.title,
                found.artwork_url,
                write_json(&found.details)?,
                seen.etag,
                seen.modified,
                now_ms()
            ],
        )?;
        if there == 0 {
            return Ok(None);
        }
        let count = |tx: &rusqlite::Transaction| {
            let sql = "SELECT count(*) FROM published WHERE slug = ?1";
            tx.query_row(sql, [slug], |r| r.get::<_, i64>(0))
        };
        let before = count(&tx)?;
        let mut add = tx.prepare(
            "INSERT OR REPLACE INTO published
             (slug, episode_id, title, published, duration, audio, artwork, chapters, details)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        let mut ids = HashSet::new();
        for e in &found.episodes {
            // Without an address to play there is nothing to list.
            let Some(audio) = web_address(&e.audio_url) else {
                continue;
            };
            let id = if e.guid.is_empty() {
                // What follows the question mark often changes.
                let mut plain = audio.clone();
                plain.set_query(None);
                short_hash(plain.as_str())
            } else {
                short_hash(&e.guid)
            };
            // Some feeds use an id twice. The first one is the newest.
            if !ids.insert(id.clone()) {
                continue;
            }
            add.execute(params![
                slug,
                id,
                e.title,
                e.published,
                e.details.duration,
                audio.as_str(),
                e.artwork_url,
                e.chapters_url,
                write_json(&e.details)?
            ])?;
        }
        drop(add);
        let after = count(&tx)?;
        tx.commit()?;
        Ok(Some((after - before).max(0) as u64))
    }

    /// Notes that a feed was looked at, and what went wrong if it did.
    fn note_check(&self, slug: &str, problem: Option<&str>) -> Result<()> {
        self.conn().execute(
            "UPDATE follows SET checked_at = ?2, problem = ?3 WHERE slug = ?1",
            params![slug, now_ms(), problem],
        )?;
        Ok(())
    }

    fn follows(&self, slug: &str) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM follows WHERE slug = ?1)";
        Ok(self.conn().query_row(sql, [slug], |r| r.get(0))?)
    }
}

/// What to ask a feed for, and what it said about itself the last time.
struct Due {
    slug: String,
    url: String,
    seen: Seen,
}

impl Publishers {
    pub(crate) fn new(store: Arc<Store>) -> Self {
        Self {
            store,
            landed: Arc::default(),
        }
    }

    /// For another reader, which finds its audio itself.
    pub(crate) fn fresh(&self) -> Self {
        Self::new(self.store.clone())
    }

    pub(crate) fn feeds(&self) -> Result<Vec<Feed>> {
        let conn = self.store.conn();
        let mut stmt = conn.prepare(
            "SELECT f.slug, f.url, f.title, f.artwork, f.details, f.problem,
                 (SELECT count(*) FROM published p WHERE p.slug = f.slug),
                 (SELECT p.published FROM published p WHERE p.slug = f.slug
                      ORDER BY unixepoch(p.published) DESC LIMIT 1)
             FROM follows f ORDER BY f.title COLLATE NOCASE, f.slug",
        )?;
        let rows = stmt.query_map([], |r| {
            let details: Details = read_json(&r.get::<_, String>(4)?);
            let episodes = r.get::<_, i64>(6)? as u64;
            Ok(Feed {
                slug: r.get(0)?,
                feed_type: FeedType::Subscribed,
                title: r.get(2)?,
                author: Some(details.author).filter(|a| !a.is_empty()),
                episode_count: episodes,
                processed_count: episodes,
                has_artwork: !r.get::<_, String>(3)?.is_empty(),
                last_episode_date: r.get(7)?,
                last_refresh_error: r.get(5)?,
                early: Some(false),
                mode: None,
                source_url: r.get(1)?,
                feed_url: String::new(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn new_releases(&self, per_feed: u32) -> Result<Vec<Episode>> {
        let conn = self.store.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {EPISODE} FROM (
                 SELECT *, row_number() OVER (
                     PARTITION BY slug ORDER BY unixepoch(published) DESC, rowid) AS place
                 FROM published)
             WHERE place <= ?1 ORDER BY unixepoch(published) DESC"
        ))?;
        let rows = stmt.query_map([per_feed], episode)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn episodes(
        &self,
        query: &EpisodeQuery,
        offset: u64,
        limit: u32,
    ) -> Result<EpisodePage> {
        if !self.store.follows(&query.slug)? {
            return Err(gone());
        }
        let order = match query.sort {
            Sort::Newest => "unixepoch(published) DESC, rowid",
            Sort::Oldest => "unixepoch(published), rowid DESC",
            Sort::TitleAz => "title COLLATE NOCASE, rowid",
            Sort::TitleZa => "title COLLATE NOCASE DESC, rowid",
        };
        let conn = self.store.conn();
        let sql = format!("SELECT {EPISODE} FROM published WHERE slug = ?1 ORDER BY {order}");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([&query.slug], episode)?;
        let mut all = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        // Not in SQL, which knows only the capitals of English.
        let search = query.search.trim().to_lowercase();
        all.retain(|e| e.title.to_lowercase().contains(&search));
        let total = all.len() as u64;
        let page = all.into_iter().skip(offset as usize).take(limit as usize);
        Ok(EpisodePage {
            episodes: page.collect(),
            total,
        })
    }

    pub(crate) fn show_details(&self, slug: &str) -> Result<ShowDetails> {
        let conn = self.store.conn();
        let show = conn.query_row("SELECT details FROM follows WHERE slug = ?1", [slug], |r| {
            r.get::<_, String>(0)
        });
        let show = show.optional()?.ok_or_else(gone)?;
        let mut stmt = conn.prepare("SELECT episode_id, details FROM published WHERE slug = ?1")?;
        let rows = stmt.query_map([slug], |r| {
            Ok((r.get(0)?, read_json(&r.get::<_, String>(1)?)))
        })?;
        Ok(ShowDetails {
            show: read_json(&show),
            episodes: rows.collect::<rusqlite::Result<HashMap<_, _>>>()?,
        })
    }

    pub(crate) async fn episode_details(
        &self,
        http: &reqwest::Client,
        key: &EpisodeKey,
    ) -> Result<(Episode, Details)> {
        let sql = format!(
            "SELECT {EPISODE}, details, chapters FROM published
             WHERE slug = ?1 AND episode_id = ?2"
        );
        let found = self
            .store
            .conn()
            .query_row(&sql, [&key.slug, &key.episode_id], |r| {
                let (details, chapters) = (r.get::<_, String>(6)?, r.get::<_, String>(7)?);
                Ok((episode(r)?, details, chapters))
            });
        let (episode, details, chapters) = found.optional()?.ok_or_else(gone)?;
        let mut details: Details = read_json(&details);
        if let Some(url) = web_address(&chapters) {
            #[derive(Deserialize)]
            struct Body {
                chapters: Vec<Chapter>,
            }
            // The rest is still worth having without them.
            if let Ok(body) = json::<Body>(http.get(url)).await {
                details.chapters = body.chapters;
                for c in &mut details.chapters {
                    c.image = chapter_image(&c.image);
                }
            }
        }
        Ok((episode, details))
    }

    /// The cover of a podcast, or that of an episode if it has its own.
    pub(crate) async fn artwork(
        &self,
        http: &reqwest::Client,
        slug: &str,
        episode_id: Option<&str>,
    ) -> Result<Option<Vec<u8>>> {
        let address = |sql: &str, of: &[&str]| {
            let found = self
                .store
                .conn()
                .query_row(sql, rusqlite::params_from_iter(of), |r| {
                    r.get::<_, String>(0)
                });
            Ok::<_, Error>(found.optional()?.as_deref().and_then(web_address))
        };
        let own = match episode_id {
            Some(id) => address(
                "SELECT artwork FROM published WHERE slug = ?1 AND episode_id = ?2",
                &[slug, id],
            )?,
            None => None,
        };
        let url = match own {
            Some(url) => Some(url),
            None => address("SELECT artwork FROM follows WHERE slug = ?1", &[slug])?,
        };
        match url {
            Some(url) => image(http.get(url)).await.map_err(publisher),
            None => Ok(None),
        }
    }

    /// Follows a podcast. One that is followed already stays as it is. Returns whether it is new.
    pub(crate) async fn add(&self, http: &reqwest::Client, address: &str) -> Result<bool> {
        let url = web_address(address)
            .ok_or_else(|| Error::Publisher("That is not the address of a feed.".into()))?;
        let slug = slug_of(&url);
        if self.store.follows(&slug)? {
            return Ok(false);
        }
        let (found, seen) = preview::fetch_newer(http, url.as_str(), &Seen::default())
            .await?
            .ok_or_else(|| Error::Publisher("It sent nothing.".into()))?;
        self.store.conn().execute(
            "INSERT OR IGNORE INTO follows
             (slug, url, title, artwork, details, etag, modified, checked_at)
             VALUES (?1, ?2, '', '', '{}', '', '', 0)",
            [&slug, url.as_str()],
        )?;
        self.store.save_feed(&slug, &found, &seen)?;
        self.index(&slug)?;
        Ok(true)
    }

    /// Files the episodes for the playlists, the search and the numbers on the covers.
    fn index(&self, slug: &str) -> Result<()> {
        let Some(feed) = self.feeds()?.into_iter().find(|f| f.slug == slug) else {
            return Ok(());
        };
        let query = EpisodeQuery {
            slug: slug.to_owned(),
            ..Default::default()
        };
        let all = self.episodes(&query, 0, u32::MAX)?.episodes;
        self.store.save_catalog(PUBLISHERS, Some(&feed), &all)
    }

    pub(crate) fn remove(&self, slug: &str) -> Result<()> {
        let mut conn = self.store.conn();
        let tx = conn.transaction()?;
        leave(&tx, slug)?;
        Ok(tx.commit()?)
    }

    /// None if nothing is followed.
    pub(crate) fn last_checked(&self) -> Option<i64> {
        let sql = "SELECT max(checked_at) FROM follows";
        let conn = self.store.conn();
        conn.query_row(sql, [], |r| r.get(0)).ok().flatten()
    }

    /// Looks for new episodes: of one podcast, or of all that were last looked at longer ago than
    /// `age`.
    pub(crate) async fn check(
        &self,
        http: &reqwest::Client,
        only: Option<&str>,
        age: Duration,
    ) -> Result<Checked> {
        let due = {
            let conn = self.store.conn();
            let mut stmt = conn.prepare(
                "SELECT slug, url, etag, modified FROM follows
                 WHERE (?1 IS NULL OR slug = ?1) AND checked_at <= ?2 ORDER BY checked_at",
            )?;
            let before = now_ms().saturating_sub(age.as_millis() as i64);
            let rows = stmt.query_map(params![only, before], |r| {
                Ok(Due {
                    slug: r.get(0)?,
                    url: r.get(1)?,
                    seen: Seen {
                        etag: r.get(2)?,
                        modified: r.get(3)?,
                    },
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if due.is_empty() && only.is_some() {
            return Err(gone());
        }
        let mut sum = Checked::default();
        let mut waiting = due.into_iter();
        let mut running = JoinSet::new();
        loop {
            while running.len() < AT_ONCE {
                let Some(due) = waiting.next() else { break };
                let (own, http) = (self.clone(), http.clone());
                running.spawn(async move { own.check_one(&http, due).await });
            }
            let Some(done) = running.join_next().await else {
                return Ok(sum);
            };
            match done {
                Ok(Ok(new)) => sum.new += new,
                // Asked for this one alone, the listener wants to know why.
                Ok(Err(e)) if only.is_some() => return Err(e),
                _ => sum.failed += 1,
            }
        }
    }

    async fn check_one(&self, http: &reqwest::Client, due: Due) -> Result<u64> {
        match preview::fetch_newer(http, &due.url, &due.seen).await {
            Ok(Some((found, seen))) => {
                let new = self.store.save_feed(&due.slug, &found, &seen)?;
                self.index(&due.slug)?;
                Ok(new.unwrap_or(0))
            }
            Ok(None) => self.store.note_check(&due.slug, None).map(|()| 0),
            Err(e) => {
                self.store.note_check(&due.slug, Some(&e.to_string()))?;
                Err(e)
            }
        }
    }

    /// Where the publisher keeps the audio. None if the episode is not known.
    pub(crate) fn audio(&self, key: &EpisodeKey) -> Result<Option<String>> {
        let sql = "SELECT audio FROM published WHERE slug = ?1 AND episode_id = ?2";
        let conn = self.store.conn();
        let found = conn.query_row(sql, [&key.slug, &key.episode_id], |r| r.get(0));
        Ok(found.optional()?)
    }

    pub(crate) async fn download(
        &self,
        http: &reqwest::Client,
        key: &EpisodeKey,
        dest: &Path,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<u64> {
        let url = self.audio(key)?.ok_or_else(gone)?;
        let mut res = send(http.get(url)).await.map_err(publisher)?;
        no_page(&res)?;
        save(&mut res, dest, progress).await.map_err(publisher)
    }

    /// Part of the audio. The message about a problem is left to the caller, who may try again.
    pub(crate) async fn piece(
        &self,
        http: &reqwest::Client,
        key: &EpisodeKey,
        from: u64,
        size: u64,
    ) -> Result<Piece> {
        let landed = self.landed().clone().filter(|l| l.key == *key);
        let range = format!("bytes={from}-{}", from + size - 1);
        let ask = |url: Url| {
            let req = http.get(url).header(RANGE, &range);
            send(req.timeout(PIECE_TIMEOUT))
        };
        let first = async || {
            let url = self.audio(key)?.ok_or_else(gone)?;
            ask(web_address(&url).ok_or_else(gone)?).await
        };
        let res = match &landed {
            None => first().await?,
            Some(l) => match ask(l.url.clone()).await {
                // Such addresses often hold only for a while.
                Err(
                    Error::Unauthorized(_)
                    | Error::NotFound(_)
                    | Error::Server {
                        status: 400 | 410, ..
                    },
                ) => first().await?,
                other => other?,
            },
        };
        no_page(&res)?;
        let url = res.url().clone();
        let piece = read_piece(res, from, size).await?;
        if landed.is_some_and(|l| l.total != piece.total) {
            return Err(Error::Publisher(
                "It sent another version of this episode. Start it again, or download it.".into(),
            ));
        }
        *self.landed() = Some(Landed {
            key: key.clone(),
            url,
            total: piece.total,
        });
        Ok(piece)
    }

    fn landed(&self) -> std::sync::MutexGuard<'_, Option<Landed>> {
        self.landed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn export_opml(&self) -> Result<Vec<u8>> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  \
             <head><title>SubCast podcasts</title></head>\n  <body>\n",
        );
        for f in self.feeds()? {
            let (name, url) = (escape(f.name()), escape(&f.source_url));
            out.push_str(&format!(
                "    <outline type=\"rss\" text=\"{name}\" title=\"{name}\" xmlUrl=\"{url}\"/>\n"
            ));
        }
        out.push_str("  </body>\n</opml>\n");
        Ok(out.into_bytes())
    }

    pub(crate) async fn import_opml(
        &self,
        http: &reqwest::Client,
        file: &[u8],
    ) -> Result<ImportReport> {
        let text = String::from_utf8_lossy(file);
        let wrong = || Error::Publisher("That is not a list of podcasts.".into());
        let doc = Document::parse(text.trim_start_matches('\u{feff}').trim_start())
            .map_err(|_| wrong())?;
        let urls = doc.descendants().filter_map(|n| {
            let mut all = n.attributes();
            all.find(|a| a.name().eq_ignore_ascii_case("xmlUrl"))
                .map(|a| a.value().to_owned())
        });
        let mut urls = urls.collect::<Vec<_>>().into_iter();
        let mut sum = ImportReport::default();
        let mut running = JoinSet::new();
        loop {
            while running.len() < AT_ONCE {
                let Some(url) = urls.next() else { break };
                let (own, http) = (self.clone(), http.clone());
                running.spawn(async move { own.add(&http, &url).await });
            }
            let Some(done) = running.join_next().await else {
                return Ok(sum);
            };
            match done {
                Ok(Ok(true)) => sum.imported += 1,
                Ok(Ok(false)) => sum.skipped += 1,
                _ => sum.failed += 1,
            }
        }
    }
}

/// A sign-in page or an error in words must not be taken for audio.
fn no_page(res: &reqwest::Response) -> Result<()> {
    let kind = res.headers().get(CONTENT_TYPE);
    let page = kind
        .and_then(|k| k.to_str().ok())
        .is_some_and(|k| k.trim_start().to_lowercase().starts_with("text/html"));
    if page || res.status() == StatusCode::NO_CONTENT {
        return Err(Error::Publisher("It sent a page, not the episode.".into()));
    }
    Ok(())
}

fn gone() -> Error {
    Error::NotFound("This podcast or episode is not followed any more.".into())
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Not allowed in XML.
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::is_personal;

    #[test]
    fn addresses_for_one_listener_are_told_from_public_ones() {
        for personal in [
            "https://www.patreon.com/rss/show?auth=abc",
            "https://ona:moon@a.test/rss",
            "https://a.test/feed/podcast/12/private/0b7c.rss",
            "https://subscribers.a.test/0b7c",
            "https://a.test/feeds/h3k9vTq27XbLmPz84RwYc1",
            "https://a.test/rss?id=h3k9vTq27XbLmPz84RwYc1",
        ] {
            assert!(is_personal(personal), "{personal}");
        }
        for public in [
            "https://feeds.a.test/ABC1234567890",
            "https://a.test/shows/the-history-of-the-1920s-in-america/rss",
            "https://a.test/d/playlist/e73c998e-6e60-432f-8610-ae210140c5b1/podcast.rss",
            "https://a.test/rss?format=mp3&page=1",
            "not an address",
        ] {
            assert!(!is_personal(public), "{public}");
        }
    }
}
