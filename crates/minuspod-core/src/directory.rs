//! Apple's public podcast directory: the charts behind Discover. It needs no key or account.
//!
//! MinusPod can search for podcasts but has no charts, so the app asks Apple itself. Nothing about
//! the MinusPod server or its token is ever sent there.

use std::collections::HashMap;

use serde::Deserialize;
use url::Url;

use crate::{
    Error, Preview, Result, Show,
    client::{http, image, json},
    preview,
};

const CHART_SIZE: u32 = 50;

/// Apple's top-level podcast categories.
pub const GENRES: [(u32, &str); 19] = [
    (1301, "Arts"),
    (1321, "Business"),
    (1303, "Comedy"),
    (1304, "Education"),
    (1483, "Fiction"),
    (1511, "Government"),
    (1512, "Health & Fitness"),
    (1487, "History"),
    (1305, "Kids & Family"),
    (1502, "Leisure"),
    (1310, "Music"),
    (1489, "News"),
    (1314, "Religion"),
    (1533, "Science"),
    (1324, "Society & Culture"),
    (1545, "Sports"),
    (1318, "Technology"),
    (1488, "True Crime"),
    (1309, "TV & Film"),
];

/// A colour for each of the `GENRES`, dark enough for white text.
pub const GENRE_COLORS: [u32; 19] = [
    0x8A5A1F, 0x2F6B8F, 0xB04A36, 0x4A6B2A, 0x6B4FB0, 0x5A6170, 0x9A3F5C, 0x86652A, 0xA84D1C,
    0x2E7552, 0xA33B7D, 0x4C5A6B, 0x7A5C3A, 0x1F746E, 0x6D4AA8, 0x2F7038, 0x3D5BB5, 0x7A2F4B,
    0x943A3A,
];

#[derive(Debug, Clone)]
pub struct Directory {
    http: reqwest::Client,
    base: Url,
}

impl Directory {
    pub fn new() -> Result<Self> {
        Self::at("https://itunes.apple.com")
    }

    /// Another address, for tests.
    pub fn at(base: &str) -> Result<Self> {
        let http = http().build()?;
        let base = Url::parse(base).map_err(|_| Error::InvalidAddress)?;
        Ok(Self { http, base })
    }

    /// The most popular podcasts of a country (`us`), overall or in one of the `GENRES`.
    /// Shows without a public feed are left out, because MinusPod could not follow them.
    pub async fn top(&self, country: &str, genre: Option<u32>) -> Result<Vec<Show>> {
        let genre = genre.map(|g| format!("/genre={g}")).unwrap_or_default();
        let chart: Chart = self
            .get(&format!(
                "/{country}/rss/toppodcasts/limit={CHART_SIZE}{genre}/json"
            ))
            .await?;
        let entries = chart.feed.entry;
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        // The chart has no feed addresses. One more request brings them all.
        let ids: Vec<_> = entries
            .iter()
            .map(|e| e.id.attributes.id.as_str())
            .collect();
        let found: Lookup = self
            .get(&format!("/lookup?country={country}&id={}", ids.join(",")))
            .await?;
        let mut feeds: HashMap<String, String> = found
            .results
            .into_iter()
            .filter_map(|r| Some((r.collection_id?.to_string(), r.feed_url?)))
            .collect();
        Ok(entries
            .into_iter()
            .filter_map(|e| {
                Some(Show {
                    feed_url: feeds.remove(&e.id.attributes.id)?,
                    title: e.name.label,
                    author: e.artist.label,
                    category: e.category.attributes.label,
                    description: e.summary.label,
                    // They come smallest first.
                    artwork_url: e.image.into_iter().last().unwrap_or_default().label,
                })
            })
            .collect())
    }

    /// Podcasts by name or author. Those without a public feed are left out.
    pub async fn search(&self, words: &str) -> Result<Vec<Show>> {
        let query: String = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("media", "podcast")
            .append_pair("limit", &CHART_SIZE.to_string())
            .append_pair("term", words)
            .finish();
        let found: Lookup = self.get(&format!("/search?{query}")).await?;
        let shows = found.results.into_iter().filter_map(|r| {
            Some(Show {
                feed_url: r.feed_url?,
                title: r.collection_name,
                author: r.artist_name,
                category: r.primary_genre_name,
                description: String::new(),
                artwork_url: r.artwork_url600,
            })
        });
        Ok(shows.collect())
    }

    /// What a podcast is about and its episodes, straight from the publisher. The MinusPod server
    /// does not hear of it.
    pub async fn preview(&self, feed_url: &str) -> Result<Preview> {
        preview::fetch(&self.http, feed_url).await
    }

    /// The cover of a show from the charts or a search.
    pub async fn artwork(&self, url: &str) -> Result<Option<Vec<u8>>> {
        image(self.http.get(url)).await
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = self.base.join(path).map_err(|_| Error::InvalidAddress)?;
        json(self.http.get(url)).await.map_err(|e| match e {
            // The usual messages talk about the MinusPod server.
            Error::Network(why) => Error::Directory(why),
            Error::RateLimited { .. } => {
                Error::Directory("Too many requests. Wait a minute.".into())
            }
            other => Error::Directory(other.to_string()),
        })
    }
}

#[derive(Deserialize)]
struct Chart {
    feed: ChartFeed,
}

#[derive(Deserialize)]
struct ChartFeed {
    /// Missing when the chart is empty.
    #[serde(default)]
    entry: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "im:name")]
    name: Label,
    #[serde(rename = "im:artist", default)]
    artist: Label,
    #[serde(default)]
    summary: Label,
    #[serde(rename = "im:image", default)]
    image: Vec<Label>,
    #[serde(default)]
    category: Category,
    id: Id,
}

#[derive(Default, Deserialize)]
struct Category {
    #[serde(default)]
    attributes: Label,
}

#[derive(Default, Deserialize)]
struct Label {
    #[serde(default)]
    label: String,
}

#[derive(Deserialize)]
struct Id {
    attributes: IdAttributes,
}

#[derive(Deserialize)]
struct IdAttributes {
    #[serde(rename = "im:id")]
    id: String,
}

#[derive(Deserialize)]
struct Lookup {
    results: Vec<Found>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    collection_id: Option<u64>,
    feed_url: Option<String>,
    #[serde(default)]
    collection_name: String,
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    primary_genre_name: String,
    #[serde(default)]
    artwork_url600: String,
}
