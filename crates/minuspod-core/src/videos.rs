//! Single YouTube videos as episodes, and YouTube channels and playlists as podcasts. The server
//! gets the sound and removes the ads. The app itself only ever asks YouTube for the picture.

use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::{Client, Episode, EpisodeKey, Error, Mode, Result, client::json as ask};

/// The podcast that single videos go to. The server gives it this name when it makes it.
pub const VIDEOS: &str = "Single videos";

const HOSTS: [&str; 4] = [
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "music.youtube.com",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoKind {
    Video,
    Channel,
    Playlist,
}

/// What a YouTube link leads to.
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub kind: VideoKind,
    pub id: String,
    pub link: String,
    pub title: String,
    /// The channel it is from.
    pub author: String,
    pub description: String,
    pub artwork_url: String,
    /// How many videos a channel or playlist has, if YouTube says so.
    pub count: Option<u64>,
    /// The podcast on the server that already follows this channel or playlist.
    pub added: Option<String>,
}

/// A video that the server has taken in.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedVideo {
    pub key: EpisodeKey,
    pub episode: Episode,
    /// False if the server had it already.
    pub new: bool,
    /// Whether the podcast for single videos was made for it.
    pub new_podcast: bool,
}

/// The first YouTube link in a text, such as what the YouTube app shares. A video's link comes back
/// short, without what YouTube adds to tell who shared it and without the playlist around it.
pub fn youtube_link(text: &str) -> Option<String> {
    text.split_whitespace().find_map(link)
}

fn link(word: &str) -> Option<String> {
    let start = word.find("http").unwrap_or(0);
    let word = word[start..].trim_matches(|c: char| "<>()[]\"',;.!".contains(c));
    let full = if word.contains("://") {
        word.to_owned()
    } else {
        format!("https://{word}")
    };
    let url = Url::parse(&full).ok()?;
    let host = url.host_str()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let parts: Vec<_> = url.path_segments()?.filter(|p| !p.is_empty()).collect();
    let query = |name| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v);
    let video = |id: &str| is_video(id).then(|| format!("https://www.youtube.com/watch?v={id}"));
    if host == "youtu.be" {
        return video(parts.first()?);
    }
    if !HOSTS.contains(&host) {
        return None;
    }
    match *parts.first()? {
        "watch" => video(&query("v")?),
        "shorts" | "live" | "embed" => video(parts.get(1)?),
        "playlist" => Some(format!(
            "https://www.youtube.com/playlist?list={}",
            query("list")?
        )),
        // The address of a feed, which is a podcast like any other.
        "feeds" => None,
        "channel" | "c" | "user" => Some(format!(
            "https://www.youtube.com/{}/{}",
            parts[0],
            parts.get(1)?
        )),
        "feed" | "results" | "about" => None,
        name => Some(format!("https://www.youtube.com/{name}")),
    }
}

fn is_video(id: &str) -> bool {
    let fits = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_');
    id.len() == 11 && id.bytes().all(fits)
}

/// The server's own words are for the listener, without the number of the error.
fn plainly(e: Error) -> Error {
    match e {
        Error::NotFound(why) | Error::Server { message: why, .. } if !why.is_empty() => {
            Error::Video(why)
        }
        Error::NotFound(_) => {
            Error::Video("Your MinusPod server is too old for YouTube videos.".into())
        }
        e => e,
    }
}

impl Client {
    /// Asks the server what is behind a link of `youtube_link`. None if YouTube is turned off
    /// there. The server asks YouTube first, which can take a minute.
    pub async fn look_at_video(&self, link: &str) -> Result<Option<Video>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Source {
            kind: String,
            id: String,
            title: Option<String>,
            author: Option<String>,
            description: Option<String>,
            artwork_url: Option<String>,
            video_count: Option<u64>,
            already_added: Option<String>,
        }
        #[derive(Deserialize)]
        struct Body {
            enabled: bool,
            source: Option<Source>,
        }
        let req = self
            .patient()?
            .request(Method::POST, &["youtube", "preview"]);
        let body: Body = ask(req.json(&json!({ "url": link })))
            .await
            .map_err(plainly)?;
        if !body.enabled {
            return Ok(None);
        }
        let Some(s) = body.source else {
            return Err(Error::Video("YouTube has nothing at that link.".into()));
        };
        let kind = match &*s.kind {
            "video" => VideoKind::Video,
            "channel" => VideoKind::Channel,
            _ => VideoKind::Playlist,
        };
        let mut artwork_url = s.artwork_url.unwrap_or_default();
        if artwork_url.is_empty() && kind == VideoKind::Video {
            artwork_url = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", s.id);
        }
        Ok(Some(Video {
            kind,
            id: s.id,
            link: link.into(),
            title: s.title.unwrap_or_default(),
            author: s.author.unwrap_or_default(),
            description: s.description.unwrap_or_default(),
            artwork_url,
            count: s.video_count,
            added: s.already_added,
        }))
    }

    /// Has the server get the sound of a video and remove its ads. None if YouTube is off there.
    pub async fn save_video(&self, link: &str) -> Result<Option<SavedVideo>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            #[serde(default)]
            created: bool,
            feed_slug: Option<String>,
            #[serde(default)]
            feed_created: bool,
            episode: Option<Episode>,
        }
        let req = self
            .patient()?
            .request(Method::POST, &["youtube", "one-offs"]);
        let req = req.json(&json!({ "url": link, "title": VIDEOS }));
        let body: Body = ask(req).await.map_err(plainly)?;
        let Some(episode) = body.episode else {
            return Ok(None);
        };
        let key = episode.key(body.feed_slug.as_deref().unwrap_or("one-offs"));
        if body.created {
            // By itself the server first waits, for hours if need be, until viewers have marked the
            // ads at SponsorBlock. Marks that come later are still used. If this fails, it waits.
            let _ = self.process(&key.slug, &key.episode_id).await;
        }
        Ok(Some(SavedVideo {
            key,
            episode,
            new: body.created,
            new_podcast: body.feed_created,
        }))
    }

    /// Has the server follow a YouTube channel or playlist like a podcast, and says which it became.
    pub async fn follow_videos(&self, of: &Video, mode: Mode) -> Result<String> {
        #[derive(Deserialize)]
        struct Body {
            slug: String,
        }
        let kind = match of.kind {
            VideoKind::Video => "video",
            VideoKind::Channel => "channel",
            VideoKind::Playlist => "playlist",
        };
        let mut body = json!({
            "feedType": "youtube", "sourceKind": kind, "sourceId": of.id, "title": of.title,
            "description": of.description, "author": of.author,
        });
        if !of.artwork_url.is_empty() {
            body["artworkUrl"] = of.artwork_url.clone().into();
        }
        if mode != Mode::default() {
            body["processingMode"] = json!(mode);
        }
        let req = self.request(Method::POST, &["feeds"]).json(&body);
        Ok(ask::<Body>(req).await.map_err(plainly)?.slug)
    }

    /// Turns YouTube on at the server.
    pub async fn allow_videos(&self) -> Result<()> {
        let req = self.request(Method::PUT, &["settings", "youtube"]);
        ask::<Value>(req.json(&json!({ "enabled": true })))
            .await
            .map_err(plainly)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_in_what_is_pasted_or_shared() {
        let video = Some("https://www.youtube.com/watch?v=aB3_dE-gH1k".to_owned());
        for text in [
            "https://youtu.be/aB3_dE-gH1k?si=whoSharedIt",
            "Watch \"The Night Train\" on YouTube https://youtu.be/aB3_dE-gH1k",
            "youtube.com/watch?v=aB3_dE-gH1k",
            "https://m.youtube.com/watch?app=desktop&v=aB3_dE-gH1k&list=PL0123456789ab",
            "(https://www.youtube.com/shorts/aB3_dE-gH1k).",
            "https://www.youtube.com/live/aB3_dE-gH1k?feature=shared",
            "https://music.youtube.com/watch?v=aB3_dE-gH1k",
        ] {
            assert_eq!(youtube_link(text), video, "{text}");
        }
        for (text, link) in [
            (
                "youtube.com/@trains?si=x",
                "https://www.youtube.com/@trains",
            ),
            (
                "https://www.youtube.com/@trains/videos",
                "https://www.youtube.com/@trains",
            ),
            (
                "https://www.youtube.com/c/trains",
                "https://www.youtube.com/c/trains",
            ),
            (
                "https://youtube.com/playlist?list=PL0123456789ab&si=x",
                "https://www.youtube.com/playlist?list=PL0123456789ab",
            ),
        ] {
            assert_eq!(youtube_link(text).as_deref(), Some(link), "{text}");
        }
        for text in [
            "",
            "youtube",
            "night trains",
            "https://example.com/watch?v=aB3_dE-gH1k",
            "https://youtube.com.example.com/watch?v=aB3_dE-gH1k",
            "https://www.youtube.com/feeds/videos.xml?channel_id=UC1",
            "https://www.youtube.com/",
            "https://youtu.be/short",
        ] {
            assert_eq!(youtube_link(text), None, "{text}");
        }
    }
}
