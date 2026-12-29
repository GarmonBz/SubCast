//! Everything the publisher says about a show or an episode.
//!
//! MinusPod's API has the text and what it did itself, but for subscribed podcasts it leaves out
//! author, categories, people and most other tags. The feed it serves to podcast apps passes
//! those on, so both are read and put together.

use std::collections::HashMap;

use roxmltree::{Document, Node};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::{
    Fact, Version,
    work_done::{Found, Run},
};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub author: String,
    /// Often HTML.
    pub description: String,
    pub link: String,
    pub categories: Vec<String>,
    pub language: String,
    pub copyright: String,
    pub explicit: Option<bool>,
    pub season: Option<u32>,
    pub number: Option<u32>,
    /// In seconds, before any cuts.
    pub duration: Option<f64>,
    /// For example `serial`, `bonus` or `trailer`.
    pub kind: String,
    pub people: Vec<Person>,
    /// Ways to support the show.
    pub funding: Vec<Link>,
    pub chapters: Vec<Chapter>,
    pub transcript: String,
    /// The transcript with times in the ad-free audio, if the server has them.
    pub segments: Vec<Segment>,
    /// What MinusPod did with an episode.
    pub processed_at: Option<String>,
    pub file_size: Option<u64>,
    pub ads_removed: u32,
    /// What else the server knows: how it checks a podcast, or how it went over an episode.
    pub server: Vec<Fact>,
    /// The times the server went over an episode, the last one first.
    pub runs: Vec<Run>,
    /// What it took for ads, in the order of the original.
    pub found: Vec<Found>,
    /// Whether the words before the cuts can be asked for.
    pub has_original_words: bool,
    /// What was cut from it, so that a position in it can be found again.
    pub version: Option<Version>,
    /// How many ads began in each part of an episode, over many episodes of a podcast.
    pub ad_places: Vec<u32>,
    /// All tags without a field of their own, by their name in the feed.
    pub other: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    pub role: String,
    pub link: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Chapter {
    pub start_time: f64,
    #[serde(deserialize_with = "or_empty")]
    pub title: String,
    #[serde(deserialize_with = "or_empty")]
    pub url: String,
    /// Its picture: the name of a file on the server, or an address of the publisher. Empty if it has
    /// none. Fetch it with `Client::chapter_image`.
    #[serde(rename = "img", deserialize_with = "or_empty")]
    pub image: String,
}

/// The server gives pictures from inside the audio an address that this device may not reach, with
/// the key of the feed in it. Only the name of the file is kept of that.
pub(crate) fn chapter_image(address: &str) -> String {
    if let Some((_, name)) = address.rsplit_once("/chapter-images/") {
        let name = name.split(['?', '#']).next().unwrap_or_default();
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '.';
        if !name.is_empty() && name.chars().all(plain) && !name.starts_with('.') {
            return name.to_owned();
        }
    }
    let known = ["http://", "https://"]
        .iter()
        .any(|p| address.starts_with(p));
    if known {
        address.to_owned()
    } else {
        String::new()
    }
}

/// A few words of the transcript and when they are said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    #[serde(deserialize_with = "or_empty")]
    pub text: String,
}

impl Segment {
    /// Reads lines like `[00:01:02.500 --> 00:01:05.000] words`. Other lines are left out.
    pub(crate) fn parse(transcript: &str) -> Vec<Self> {
        let seconds = |s: &str| {
            s.trim().split(':').try_fold(0.0, |sum, part| {
                Some(sum * 60.0 + part.replace(',', ".").parse::<f64>().ok()?)
            })
        };
        let line = |line: &str| {
            let (times, text) = line.trim().strip_prefix('[')?.split_once(']')?;
            let (start, end) = times.split_once("-->")?;
            Some(Self {
                start: seconds(start)?,
                end: seconds(end)?,
                text: text.trim().to_owned(),
            })
        };
        transcript.lines().filter_map(line).collect()
    }
}

fn or_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// A show and those of its episodes that are in its feed, by episode id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShowDetails {
    pub show: Details,
    pub episodes: HashMap<String, Details>,
}

impl Details {
    /// Fills what is missing here from `more`.
    pub fn or(mut self, more: &Self) -> Self {
        fn text(mine: &mut String, other: &str) {
            if mine.trim().is_empty() {
                *mine = other.to_owned();
            }
        }
        fn list<T: Clone>(mine: &mut Vec<T>, other: &[T]) {
            if mine.is_empty() {
                *mine = other.to_vec();
            }
        }
        // The longer text is the one with the full show notes.
        if more.description.len() > self.description.len() {
            self.description = more.description.clone();
        }
        text(&mut self.author, &more.author);
        text(&mut self.link, &more.link);
        text(&mut self.language, &more.language);
        text(&mut self.copyright, &more.copyright);
        text(&mut self.kind, &more.kind);
        text(&mut self.transcript, &more.transcript);
        list(&mut self.categories, &more.categories);
        list(&mut self.people, &more.people);
        list(&mut self.funding, &more.funding);
        list(&mut self.chapters, &more.chapters);
        list(&mut self.other, &more.other);
        list(&mut self.segments, &more.segments);
        list(&mut self.server, &more.server);
        list(&mut self.runs, &more.runs);
        list(&mut self.found, &more.found);
        list(&mut self.ad_places, &more.ad_places);
        self.has_original_words |= more.has_original_words;
        self.explicit = self.explicit.or(more.explicit);
        self.season = self.season.or(more.season);
        self.number = self.number.or(more.number);
        self.duration = self.duration.or(more.duration);
        self.processed_at = self.processed_at.or_else(|| more.processed_at.clone());
        self.file_size = self.file_size.or(more.file_size);
        self.ads_removed = self.ads_removed.max(more.ads_removed);
        self.version = self.version.or_else(|| more.version.clone());
        self
    }

    /// Reads the answer for one feed or one episode.
    pub(crate) fn from_api(v: &Value) -> Self {
        let text = |name: &str| v[name].as_str().unwrap_or_default().to_owned();
        let number = |name: &str| v[name].as_u64().and_then(|n| n.try_into().ok());
        let categories = v["categories"].as_array().into_iter().flatten();
        Self {
            author: text("author"),
            description: text("description"),
            link: text("websiteUrl"),
            categories: categories
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            explicit: v["explicit"].as_bool(),
            season: number("seasonNumber"),
            number: number("episodeNumber"),
            duration: v["rssDuration"].as_f64(),
            transcript: text("transcript"),
            processed_at: v["processedAt"].as_str().map(str::to_owned),
            file_size: v["fileSize"].as_u64(),
            ads_removed: number("adsRemoved").unwrap_or_default(),
            ..Self::default()
        }
    }

    pub(crate) fn from_tags(parent: Node) -> Self {
        let mut d = Self::default();
        for tag in parent.children().filter(Node::is_element) {
            let name = name(tag);
            let text = text(tag);
            let attr = |a| tag.attribute(a).unwrap_or_default().trim().to_owned();
            let first = |field: &mut String| {
                if field.is_empty() {
                    *field = text.clone();
                }
            };
            match name.as_str() {
                // Shown elsewhere, or addresses on the server that can hold its feed key.
                "title"
                | "pubDate"
                | "image"
                | "itunes:image"
                | "item"
                | "enclosure"
                | "atom:link"
                | "podcast:transcript"
                | "podcast:chapters"
                | "itunes:new-feed-url"
                | "itunes:title"
                | "generator"
                | "lastBuildDate" => {}
                "description" | "content:encoded" | "itunes:summary" => {
                    if text.len() > d.description.len() {
                        d.description = text;
                    }
                }
                "itunes:author" | "dc:creator" | "author" => first(&mut d.author),
                "link" => first(&mut d.link),
                "language" => first(&mut d.language),
                "copyright" => first(&mut d.copyright),
                "itunes:type" | "itunes:episodeType" => first(&mut d.kind),
                "itunes:explicit" => {
                    let yes = ["true", "yes", "explicit"];
                    d.explicit = Some(yes.contains(&text.to_lowercase().as_str()));
                }
                "itunes:duration" => d.duration = seconds(&text),
                "itunes:season" | "podcast:season" => d.season = d.season.or(text.parse().ok()),
                "itunes:episode" | "podcast:episode" => d.number = d.number.or(text.parse().ok()),
                "category" | "itunes:category" | "itunes:keywords" => {
                    let nested = tag.descendants().filter_map(|n| n.attribute("text"));
                    let listed = text.split(',');
                    for c in nested.chain(listed).map(str::trim) {
                        if !c.is_empty() && !d.categories.iter().any(|old| old == c) {
                            d.categories.push(c.to_owned());
                        }
                    }
                }
                "podcast:person" => d.people.push(Person {
                    name: text,
                    role: attr("role"),
                    link: attr("href"),
                }),
                "podcast:funding" => d.funding.push(Link {
                    title: text,
                    url: attr("url"),
                }),
                _ => {
                    let value = everything(tag);
                    if !value.is_empty() {
                        d.other.push((name, value));
                    }
                }
            }
        }
        d
    }
}

/// Reads the feed that the server makes for podcast apps.
pub(crate) fn read_feed(xml: &str, slug: &str) -> Option<ShowDetails> {
    let doc = Document::parse(xml).ok()?;
    let channel = doc.descendants().find(|n| n.has_tag_name("channel"))?;
    let items = channel.children().filter(|n| n.has_tag_name("item"));
    let episodes = items.filter_map(|item| {
        let audio = item.children().find(|n| n.has_tag_name("enclosure"))?;
        let id = episode_id(audio.attribute("url")?, slug)?;
        Some((id, Details::from_tags(item)))
    });
    Some(ShowDetails {
        episodes: episodes.collect(),
        show: Details::from_tags(channel),
    })
}

/// The server's audio addresses look like `/episodes/{slug}/{id}.mp3`.
fn episode_id(url: &str, slug: &str) -> Option<String> {
    let file = url.split_once(&format!("/episodes/{slug}/"))?.1;
    let file = file.split(['?', '/']).next()?;
    Some(file.strip_suffix(".mp3")?.to_owned())
}

/// The name as feeds usually write it, such as `itunes:author`.
fn name(tag: Node) -> String {
    let local = tag.tag_name().name();
    let Some(space) = tag.tag_name().namespace() else {
        return local.to_owned();
    };
    let prefix = match space.trim_end_matches('/') {
        "http://www.itunes.com/dtds/podcast-1.0.dtd" => "itunes",
        "https://podcastindex.org/namespace/1.0" => "podcast",
        "http://purl.org/dc/elements/1.1" => "dc",
        "http://purl.org/rss/1.0/modules/content" => "content",
        "http://www.w3.org/2005/Atom" => "atom",
        _ => tag.lookup_prefix(space).unwrap_or_default(),
    };
    if prefix.is_empty() {
        local.to_owned()
    } else {
        format!("{prefix}:{local}")
    }
}

/// Reads `3725`, `62:05` and `1:02:05`.
fn seconds(text: &str) -> Option<f64> {
    let mut total = 0.0;
    for part in text.split(':') {
        total = total * 60.0 + part.trim().parse::<u32>().ok()? as f64;
    }
    (total > 0.0).then_some(total)
}

pub(crate) fn text(tag: Node) -> String {
    let parts = tag.children().filter(Node::is_text);
    let all: String = parts.filter_map(|n| n.text()).collect();
    all.trim().to_owned()
}

/// A tag's text, attributes and inner tags on one line.
fn everything(tag: Node) -> String {
    let mut parts = vec![text(tag)];
    parts.extend(
        tag.attributes()
            .map(|a| format!("{}: {}", a.name(), a.value())),
    );
    for inner in tag.children().filter(Node::is_element) {
        parts.push(format!("{}: {}", name(inner), everything(inner)));
    }
    parts.retain(|p| !p.trim().is_empty());
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_read_in_every_usual_form() {
        for (text, want) in [
            ("3725", Some(3725.0)),
            ("62:05", Some(3725.0)),
            ("1:02:05", Some(3725.0)),
            ("0", None),
            ("", None),
            ("soon", None),
        ] {
            assert_eq!(seconds(text), want, "{text}");
        }
    }

    #[test]
    fn episode_ids_come_from_the_audio_address() {
        for (url, id) in [
            ("https://h/episodes/a/abc123.mp3?key=k", Some("abc123")),
            ("https://h/x/episodes/a/s01e02-v2.mp3", Some("s01e02-v2")),
            ("https://h/episodes/b/abc123.mp3", None),
        ] {
            assert_eq!(episode_id(url, "a").as_deref(), id, "{url}");
        }
    }

    #[test]
    fn a_timed_transcript_is_read_line_by_line() {
        let found = Segment::parse(
            "[00:00:01.500 --> 00:00:04.000] Good evening.\nnoise\n[01:00:00.000 --> 01:00:02.000] Bye.",
        );
        let found: Vec<_> = found.iter().map(|s| (s.start, s.end, &*s.text)).collect();
        assert_eq!(
            found,
            [(1.5, 4.0, "Good evening."), (3600.0, 3602.0, "Bye.")]
        );
    }
}
