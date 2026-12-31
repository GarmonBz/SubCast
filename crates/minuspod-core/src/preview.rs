//! A look at a podcast that the server does not follow yet, from the publisher's own feed.

use reqwest::{
    Client,
    header::{ETAG, HeaderName, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED},
};
use roxmltree::{Document, Node};

use crate::{
    Details, Error, Result,
    client::{REQUEST_TIMEOUT, send},
    details::text,
    suggest::genre_of,
};

/// Bigger feeds than this are not read.
const LIMIT: usize = 60 << 20;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Preview {
    pub title: String,
    pub artwork_url: String,
    pub details: Details,
    /// Newest first, if the publisher keeps to the usual order.
    pub episodes: Vec<PreviewEpisode>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PreviewEpisode {
    pub title: String,
    /// In ISO 8601.
    pub published: Option<String>,
    pub details: Details,
    /// The publisher's own name for it, which stays when the rest changes.
    pub guid: String,
    /// Can hold a personal key, so never show or log it.
    pub audio_url: String,
    /// Empty if it has no cover of its own.
    pub artwork_url: String,
    pub chapters_url: String,
}

/// What a feed said about its version, so that it is only sent again after a change.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Seen {
    pub etag: String,
    pub modified: String,
}

impl Preview {
    /// The chart with similar podcasts.
    pub fn genre(&self) -> Option<u32> {
        genre_of(&self.details.categories)
    }
}

/// The usual messages talk about the MinusPod server.
pub(crate) fn publisher(e: Error) -> Error {
    match e {
        Error::Network(why) => Error::Publisher(why),
        Error::NotFound(_) => Error::Publisher("It is no longer there.".into()),
        Error::Unauthorized(_) => Error::Publisher("It is private.".into()),
        Error::Server { status, .. } => Error::Publisher(format!("It sent error {status}.")),
        Error::RateLimited { .. } => Error::Publisher("Too many requests. Try again later.".into()),
        other => other,
    }
}

pub(crate) async fn fetch(http: &Client, feed_url: &str) -> Result<Preview> {
    let found = fetch_newer(http, feed_url, &Seen::default()).await?;
    found
        .map(|(preview, _)| preview)
        .ok_or_else(|| Error::Publisher("It sent nothing.".into()))
}

/// None if the feed has not changed since.
pub(crate) async fn fetch_newer(
    http: &Client,
    feed_url: &str,
    since: &Seen,
) -> Result<Option<(Preview, Seen)>> {
    let url = url::Url::parse(feed_url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .ok_or_else(|| Error::Publisher("That is not the address of a feed.".into()))?;
    let mut req = http.get(url).timeout(REQUEST_TIMEOUT);
    for (name, value) in [
        (IF_NONE_MATCH, &since.etag),
        (IF_MODIFIED_SINCE, &since.modified),
    ] {
        if !value.is_empty() {
            req = req.header(name, value);
        }
    }
    let mut res = match send(req).await {
        Err(Error::Server { status: 304, .. }) => return Ok(None),
        other => other.map_err(publisher)?,
    };
    let said = |name: HeaderName| {
        let value = res.headers().get(name).and_then(|v| v.to_str().ok());
        value.unwrap_or_default().to_owned()
    };
    let seen = Seen {
        etag: said(ETAG),
        modified: said(LAST_MODIFIED),
    };
    let mut xml = Vec::new();
    while let Some(piece) = res
        .chunk()
        .await
        .map_err(|e| publisher(Error::broken_off(e)))?
    {
        if xml.len() + piece.len() > LIMIT {
            return Err(Error::Publisher("The feed is too big to show.".into()));
        }
        xml.extend_from_slice(&piece);
    }
    // A big feed takes long enough to read that it would hold up other work.
    let read = tokio::task::spawn_blocking(move || read(&String::from_utf8_lossy(&xml)));
    let found = read.await.ok().flatten();
    let found = found.map(|preview| Some((preview, seen)));
    found.ok_or_else(|| Error::Publisher("What it sent is not a podcast feed.".into()))
}

fn read(xml: &str) -> Option<Preview> {
    let doc = Document::parse(xml.trim_start_matches('\u{feff}').trim_start()).ok()?;
    let channel = doc.descendants().find(|n| n.has_tag_name("channel"))?;
    let items = channel.children().filter(|n| n.has_tag_name("item"));
    // The address in a tag that has another name in front of it, such as `itunes:image`.
    let address = |of: Node, name: &str, attribute: &str| {
        let tag = of.children().find(|n| {
            n.tag_name().name() == name
                && n.tag_name().namespace().is_some()
                && n.has_attribute(attribute)
        });
        tag.and_then(|n| n.attribute(attribute))
            .map(|a| a.trim().to_owned())
    };
    let episodes = items.filter_map(|item| {
        let audio = item.children().find(|c| c.has_tag_name("enclosure"))?;
        Some(PreviewEpisode {
            title: child(item, "title").unwrap_or_default(),
            published: child(item, "pubDate").and_then(|d| iso(&d)),
            details: Details::from_tags(item),
            guid: child(item, "guid").unwrap_or_default(),
            audio_url: audio.attribute("url").unwrap_or_default().trim().to_owned(),
            artwork_url: address(item, "image", "href").unwrap_or_default(),
            chapters_url: address(item, "chapters", "url").unwrap_or_default(),
        })
    });
    let plain = || child(channel.children().find(|n| n.has_tag_name("image"))?, "url");
    Some(Preview {
        title: child(channel, "title").unwrap_or_default(),
        artwork_url: address(channel, "image", "href")
            .or_else(plain)
            .unwrap_or_default(),
        details: Details::from_tags(channel),
        episodes: episodes.collect(),
    })
}

fn child(of: Node, name: &str) -> Option<String> {
    // Without a namespace, so not `itunes:title`.
    let tag = of
        .children()
        .find(|n| n.has_tag_name(name) && n.tag_name().namespace().is_none())?;
    Some(text(tag)).filter(|t| !t.is_empty())
}

/// `Wed, 23 Dec 2026 05:00:00 GMT` as `2026-12-23T05:00:00+00:00`.
fn iso(date: &str) -> Option<String> {
    const MONTHS: &str = "janfebmaraprmayjunjulaugsepoctnovdec";
    let date = date.rsplit(',').next()?;
    let mut parts = date.split_whitespace();
    let day: u32 = parts
        .next()?
        .parse()
        .ok()
        .filter(|d| (1..=31).contains(d))?;
    let name = parts.next()?.get(..3)?.to_lowercase();
    let month = MONTHS.find(&name).filter(|at| at % 3 == 0)? / 3 + 1;
    let year: u32 = parts.next()?.parse().ok().filter(|y| *y >= 1000)?;
    let mut time = parts
        .next()
        .unwrap_or("00:00")
        .split(':')
        .map(str::parse::<u32>);
    let mut next = |below| match time.next() {
        Some(n) => n.ok().filter(|n| *n < below),
        None => Some(0),
    };
    let (h, m, s) = (next(24)?, next(60)?, next(61)?.min(59));
    let zone = match parts.next().unwrap_or("GMT") {
        z if z.len() == 5 && z.is_ascii() && z.starts_with(['+', '-']) => {
            format!("{}:{}", &z[..3], &z[3..])
        }
        "EDT" => "-04:00".into(),
        "EST" | "CDT" => "-05:00".into(),
        "CST" | "MDT" => "-06:00".into(),
        "MST" | "PDT" => "-07:00".into(),
        "PST" => "-08:00".into(),
        _ => "+00:00".into(),
    };
    Some(format!(
        "{year}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}{zone}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_as_publishers_write_them() {
        for (date, want) in [
            (
                "Wed, 23 Dec 2026 05:00:00 GMT",
                Some("2026-12-23T05:00:00+00:00"),
            ),
            (
                "Wed, 3 June 2026 05:07:09 -0730",
                Some("2026-06-03T05:07:09-07:30"),
            ),
            ("23 Dec 2026 05:00 PST", Some("2026-12-23T05:00:00-08:00")),
            ("Wed, 23 Xyz 2026 05:00:00 GMT", None),
            ("soon", None),
            ("", None),
        ] {
            assert_eq!(iso(date).as_deref(), want, "{date}");
        }
    }

    #[test]
    fn a_feed_shows_the_podcast_and_its_episodes() {
        let found = read(
            r#"
            <rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel>
              <itunes:title>Not this</itunes:title><title>Night Freight</title>
              <image><url>small.png</url></image><itunes:image href="big.png"/>
              <itunes:author>Ona Marsh</itunes:author>
              <itunes:category text="Society &amp; Culture"><itunes:category text="Places"/></itunes:category>
              <item><title>Text only</title></item>
              <item><title>Sorting</title><itunes:title>No</itunes:title><itunes:duration>1:00:05</itunes:duration>
                <itunes:episode>7</itunes:episode><pubDate>Wed, 23 Dec 2026 05:00:00 GMT</pubDate>
                <enclosure url="https://a.test/1.mp3"/></item>
            </channel></rss>"#,
        )
        .unwrap();
        assert_eq!(
            (&*found.title, &*found.artwork_url),
            ("Night Freight", "big.png")
        );
        assert_eq!(
            (&*found.details.author, found.genre()),
            ("Ona Marsh", Some(1324))
        );
        let [e] = &found.episodes[..] else {
            panic!("{:?}", found.episodes)
        };
        assert_eq!(
            (&*e.title, e.details.number, e.details.duration),
            ("Sorting", Some(7), Some(3605.0))
        );
        assert!(e.published.as_deref().unwrap().starts_with("2026-12-23"));
        assert!(read("<html>").is_none() && read("<html/>").is_none());
    }
}
