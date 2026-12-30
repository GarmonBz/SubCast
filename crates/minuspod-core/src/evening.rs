//! Evens out how loud a finished episode is. The server has a setting for that, but only for a whole
//! podcast, and it reads it when it cuts. So the podcast gets the setting, the episode is cut again
//! along the ads that are known, and the podcast gets its old setting back. What is still to be put
//! back is written down first, as the app may be closed before the server is done.

use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::Method;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use crate::{
    Client, EpisodeKey, Error, Redo, Result, Store,
    client::{json as ask, send},
};

const SETTING: &str = "audioNormalizeOverride";
/// Seconds between two looks at one episode.
const LOOK_EVERY: i64 = 12;
/// The server may say that it is done just before it lists the run.
const PATIENCE: i64 = 4;

pub(crate) const TABLES: &str = "
    -- Episodes that the server is evening out, and the newest run of each from before that.
    CREATE TABLE IF NOT EXISTS evening (
        server TEXT NOT NULL,
        slug TEXT NOT NULL,
        episode_id TEXT NOT NULL,
        run TEXT NOT NULL,
        looked INTEGER NOT NULL,
        quiet INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (server, slug, episode_id)
    ) STRICT;
    -- What the setting of their podcasts was, as JSON.
    CREATE TABLE IF NOT EXISTS evening_feeds (
        server TEXT NOT NULL,
        slug TEXT NOT NULL,
        before TEXT NOT NULL,
        PRIMARY KEY (server, slug)
    ) STRICT;";

/// An episode that the server is done with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evened {
    pub key: EpisodeKey,
    /// False if it was stopped or failed.
    pub done: bool,
}

/// Has the server make an episode equally loud all through. Call [`settle_evening`] until it is done.
pub async fn even_out(client: &Client, store: &Store, key: &EpisodeKey) -> Result<()> {
    let run = newest_run(&client.episode_json(key).await?);
    let before = setting(client, &key.slug).await?;
    if before != json!(true) {
        // An earlier episode may still wait, and then the old setting is known already.
        store.conn().execute(
            "INSERT OR IGNORE INTO evening_feeds (server, slug, before) VALUES (?1, ?2, ?3)",
            params![client.address(), key.slug, before.to_string()],
        )?;
    }
    store.conn().execute(
        "INSERT OR REPLACE INTO evening (server, slug, episode_id, run, looked)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![client.address(), key.slug, key.episode_id, run, now()],
    )?;
    let asked = async {
        if before != json!(true) {
            set(client, &key.slug, &json!(true)).await?;
        }
        client.redo(key, Redo::Recut).await
    };
    let Err(e) = asked.await else {
        return Ok(());
    };
    forget(client, store, key)?;
    // If this fails too, it is tried again later.
    let _ = put_back(client, store).await;
    Err(match e {
        Error::Server {
            status: 409,
            message,
        } if message.contains("not retained") => Error::NoOriginal,
        e => e,
    })
}

/// Whether there is anything to settle, as asking the server costs time.
pub fn is_evening(client: &Client, store: &Store) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM evening WHERE server = ?1
               UNION ALL SELECT 1 FROM evening_feeds WHERE server = ?1)";
    let any = store
        .conn()
        .query_row(sql, [client.address()], |r| r.get(0));
    Ok(any?)
}

/// Looks at the episodes that are being evened out, and gives their podcasts the old setting back.
/// Returns those that are done by now. Costs nothing if there are none.
pub async fn settle_evening(client: &Client, store: &Store) -> Result<Vec<Evened>> {
    let mut ended = Vec::new();
    for (key, run, quiet) in due(client, store)? {
        store.conn().execute(
            "UPDATE evening SET looked = ?4 WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
            params![client.address(), key.slug, key.episode_id, now()],
        )?;
        let episode = match client.episode_json(&key).await {
            Ok(episode) => episode,
            Err(Error::NotFound(_)) => {
                forget(client, store, &key)?;
                continue;
            }
            Err(e) => return Err(e),
        };
        let word = |name: &str| episode[name].as_str().unwrap_or_default().to_owned();
        if matches!(word("jobState").as_str(), "queued" | "processing")
            || matches!(word("status").as_str(), "pending" | "processing")
        {
            continue;
        }
        let new = newest_run(&episode) != run;
        if !new && quiet < PATIENCE {
            store.conn().execute(
                "UPDATE evening SET quiet = quiet + 1
                 WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
                params![client.address(), key.slug, key.episode_id],
            )?;
            continue;
        }
        let last = episode["processingRuns"].as_array().and_then(|r| r.last());
        // Cutting again leaves out whether it did. It only tells how long that took.
        let even = last.is_some_and(|r| r["stats"]["timings"]["normalizationSeconds"].is_number());
        forget(client, store, &key)?;
        ended.push(Evened {
            key,
            done: new && even,
        });
    }
    // What is done should be told of, whatever becomes of this. It is tried again next time.
    match put_back(client, store).await {
        Err(e) if ended.is_empty() => Err(e),
        _ => Ok(ended),
    }
}

fn newest_run(episode: &Value) -> String {
    let runs = episode["processingRuns"].as_array();
    runs.and_then(|r| r.last())
        .map(|r| r["runId"].to_string())
        .unwrap_or_default()
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

async fn setting(client: &Client, slug: &str) -> Result<Value> {
    let feed: Value = ask(client.request(Method::GET, &["feeds", slug])).await?;
    Ok(feed[SETTING].clone())
}

async fn set(client: &Client, slug: &str, to: &Value) -> Result<()> {
    let req = client.request(Method::PATCH, &["feeds", slug]);
    send(req.json(&json!({ SETTING: to }))).await.map(drop)
}

type Waiting = (EpisodeKey, String, i64);

fn due(client: &Client, store: &Store) -> Result<Vec<Waiting>> {
    let conn = store.conn();
    let mut all = conn.prepare(
        "SELECT slug, episode_id, run, quiet FROM evening WHERE server = ?1 AND looked <= ?2",
    )?;
    let rows = all.query_map(params![client.address(), now() - LOOK_EVERY], |r| {
        let key = EpisodeKey {
            slug: r.get(0)?,
            episode_id: r.get(1)?,
        };
        Ok((key, r.get(2)?, r.get(3)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn forget(client: &Client, store: &Store, key: &EpisodeKey) -> Result<()> {
    store.conn().execute(
        "DELETE FROM evening WHERE server = ?1 AND slug = ?2 AND episode_id = ?3",
        params![client.address(), key.slug, key.episode_id],
    )?;
    Ok(())
}

/// Gives the podcasts of which nothing waits any more their old setting back.
async fn put_back(client: &Client, store: &Store) -> Result<()> {
    loop {
        let next: Option<(String, String)> = store
            .conn()
            .query_row(
                "SELECT slug, before FROM evening_feeds f WHERE server = ?1 AND NOT EXISTS
                     (SELECT 1 FROM evening e WHERE e.server = f.server AND e.slug = f.slug)",
                [client.address()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((slug, before)) = next else {
            return Ok(());
        };
        let before = serde_json::from_str(&before).unwrap_or(Value::Null);
        match setting(client, &slug).await {
            // Somebody may have changed it meanwhile. That counts more.
            Ok(now) if now != json!(true) => {}
            Ok(_) => set(client, &slug, &before).await?,
            Err(Error::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
        store.conn().execute(
            "DELETE FROM evening_feeds WHERE server = ?1 AND slug = ?2",
            params![client.address(), slug],
        )?;
    }
}
