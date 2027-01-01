use std::{
    fmt,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use reqwest::{
    Method, RequestBuilder, Response, StatusCode,
    header::{CONTENT_RANGE, CONTENT_TYPE, RANGE, RETRY_AFTER},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::{
    Admission, BulkResult, Directory, Episode, EpisodeKey, EpisodePage, EpisodeQuery, Error, Feed,
    FeedType, Found, Mode, ProcessingStatus, Redo, Result, Show, Sort, Spoken, Store, Version,
    details::{Chapter, Details, Segment, ShowDetails, chapter_image, read_feed},
    minuspod_sync,
    model::{ImportReport, LatestEpisode},
    preview::publisher,
    publishers::{PUBLISHERS, Publishers},
    remote::Piece,
    work_done::{self, RunLog},
};

/// What every connection of the app has in common.
pub(crate) fn http() -> reqwest::ClientBuilder {
    let http = reqwest::Client::builder()
        .user_agent(concat!("SubCast/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10));
    #[cfg(target_os = "android")]
    let http = http.tls_certs_only(crate::android::trusted());
    http
}

/// The server accepts at most this many episodes in one bulk call.
pub(crate) const BULK_LIMIT: usize = 500;
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// A big library takes a while, above all while the server looks for ads.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);
const IMPORT_TIMEOUT: Duration = Duration::from_secs(600);

/// An API token. Its value never shows in debug output.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// None for blank input: a server without a password needs no token.
    pub fn new(value: &str) -> Option<Self> {
        let value = value.trim();
        (!value.is_empty()).then(|| Self(value.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(hidden)")
    }
}

/// Where the podcasts come from: a MinusPod server, or their publishers. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Client {
    pub(crate) http: reqwest::Client,
    base: Url,
    token: Option<Token>,
    /// Set if there is no server.
    own: Option<Publishers>,
    /// Until when the server wants no more questions about its status.
    pub(crate) status_rests: Arc<Mutex<Option<Instant>>>,
}

impl Client {
    pub fn new(address: &str, token: Option<Token>) -> Result<Self> {
        let http = http().read_timeout(ANSWER_TIMEOUT).build()?;
        Ok(Self {
            http,
            base: parse_address(address)?,
            token,
            own: None,
            status_rests: Arc::default(),
        })
    }

    /// Without a server: the app reads the publishers' feeds itself and keeps them in `store`.
    pub fn publishers(store: Arc<Store>) -> Result<Self> {
        Ok(Self {
            http: http().read_timeout(ANSWER_TIMEOUT).build()?,
            // Nothing can listen there. What only a server can do ends in `Error::NoServer`.
            base: parse_address("http://127.0.0.1:0")?,
            token: None,
            own: Some(Publishers::new(store)),
            status_rests: Arc::default(),
        })
    }

    /// Whether there is a MinusPod server, which cuts ads and has settings of its own. Without one
    /// everything about that is left out.
    pub fn has_server(&self) -> bool {
        self.own.is_none()
    }

    /// When the app last looked for new episodes, in milliseconds since 1970. None if it never did,
    /// or if a server does that.
    pub fn last_checked(&self) -> Option<i64> {
        self.own.as_ref()?.last_checked()
    }

    pub(crate) fn own(&self) -> Option<&Publishers> {
        self.own.as_ref()
    }

    /// A problem with an episode's audio, in words that fit where it comes from.
    pub(crate) fn in_words(&self, e: Error) -> Error {
        if self.own.is_some() { publisher(e) } else { e }
    }

    /// The address in one normal form. Also the key that local downloads are filed under.
    pub fn address(&self) -> &str {
        if self.own.is_some() {
            return PUBLISHERS;
        }
        self.base.as_str().trim_end_matches('/')
    }

    pub fn token(&self) -> Option<&Token> {
        self.token.as_ref()
    }

    /// The same server through new connections, for use on another runtime.
    pub(crate) fn fresh(&self) -> Result<Self> {
        Ok(Self {
            http: http().read_timeout(ANSWER_TIMEOUT).build()?,
            own: self.own.as_ref().map(Publishers::fresh),
            ..self.clone()
        })
    }

    /// The same server, for calls that it answers only after a long silence.
    pub(crate) fn patient(&self) -> Result<Self> {
        Ok(Self {
            http: http().build()?,
            ..self.clone()
        })
    }

    pub async fn feeds(&self) -> Result<Vec<Feed>> {
        if let Some(own) = &self.own {
            return own.feeds();
        }
        #[derive(Deserialize)]
        struct Body {
            feeds: Vec<Feed>,
        }
        let req = self.get(&["feeds"]).query(&[("sortBy", "title")]);
        Ok(json::<Body>(req).await?.feeds)
    }

    /// The newest episodes of every podcast in one list, at most `per_feed` (1 to 20) of each.
    /// Each has its `feed_slug` set.
    pub async fn new_releases(&self, per_feed: u32) -> Result<Vec<Episode>> {
        if let Some(own) = &self.own {
            return own.new_releases(per_feed);
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Row {
            #[serde(flatten)]
            feed: Feed,
            #[serde(default)]
            latest_episodes: Vec<LatestEpisode>,
        }
        #[derive(Deserialize)]
        struct Body {
            feeds: Vec<Row>,
        }
        let req = self.get(&["feeds"]).query(&[
            ("includeLatestEpisodes", "true"),
            ("episodesPerFeed", &per_feed.to_string()),
        ]);
        let mut all = Vec::new();
        for row in json::<Body>(req).await?.feeds {
            // The recents feed only repeats episodes of the others.
            if row.feed.feed_type == FeedType::Recents {
                continue;
            }
            for e in row.latest_episodes {
                let e = e.into_episode(&row.feed.slug);
                all.push(e.map_err(|e| Error::Decode(e.to_string()))?);
            }
        }
        all.sort_by(|a, b| b.published.cmp(&a.published));
        Ok(all)
    }

    /// The raw image, or None when the server has no artwork for the feed.
    pub async fn artwork(&self, slug: &str) -> Result<Option<Vec<u8>>> {
        if let Some(own) = &self.own {
            return own.artwork(&self.http, slug, None).await;
        }
        image(self.get(&["feeds", slug, "artwork"])).await
    }

    /// The episode's own cover as a small image. The server answers with the feed's cover when
    /// the episode has none.
    pub async fn episode_artwork(&self, slug: &str, episode_id: &str) -> Result<Option<Vec<u8>>> {
        if let Some(own) = &self.own {
            return own.artwork(&self.http, slug, Some(episode_id)).await;
        }
        let req = self.get(&["feeds", slug, "episodes", episode_id, "artwork"]);
        image(req.query(&[("size", "thumb")])).await
    }

    /// The picture of a chapter. Those from inside the audio are on the server. Others come from the
    /// publisher, who must not see the server's token.
    pub async fn chapter_image(
        &self,
        directory: Option<&Directory>,
        key: &EpisodeKey,
        name: &str,
    ) -> Result<Option<Vec<u8>>> {
        if name.contains("://") {
            return match directory {
                Some(d) => d.artwork(name).await,
                None => Ok(None),
            };
        }
        let path = [
            "feeds",
            &key.slug,
            "episodes",
            &key.episode_id,
            "chapter-images",
            name,
        ];
        image(self.get(&path)).await
    }

    pub async fn episodes(
        &self,
        query: &EpisodeQuery,
        offset: u64,
        limit: u32,
    ) -> Result<EpisodePage> {
        if let Some(own) = &self.own {
            return own.episodes(query, offset, limit);
        }
        let (by, dir) = match query.sort {
            Sort::Newest => ("published_at", "desc"),
            Sort::Oldest => ("published_at", "asc"),
            Sort::TitleAz => ("title", "asc"),
            Sort::TitleZa => ("title", "desc"),
        };
        let mut req = self
            .get(&["feeds", &query.slug, "episodes"])
            .query(&[("offset", offset), ("limit", limit.into())])
            .query(&[("sort_by", by), ("sort_dir", dir)]);
        let search = query.search.trim();
        if !search.is_empty() {
            req = req.query(&[("search", search)]);
        }
        json(req).await
    }

    /// All that is known about a show and the episodes in its feed.
    pub async fn show_details(&self, feed: &Feed) -> Result<ShowDetails> {
        if let Some(own) = &self.own {
            return own.show_details(&feed.slug);
        }
        let api = json::<Value>(self.get(&["feeds", &feed.slug])).await?;
        // Older servers do not know where ads fall.
        let places = json::<Value>(self.get(&["feeds", &feed.slug, "ad-distribution"])).await;
        let places = places.unwrap_or_default();
        let mut all = self.served_feed(feed).await.unwrap_or_default();
        let mut show = Details::from_api(&api);
        show.server = work_done::podcast(&api, &places);
        show.ad_places = work_done::ad_places(&places);
        all.show = show.or(&all.show);
        Ok(all)
    }

    /// One episode with its show notes, chapters and transcript.
    pub async fn episode_details(&self, feed: &Feed, id: &str) -> Result<(Episode, Details)> {
        if let Some(own) = &self.own {
            let key = EpisodeKey {
                slug: feed.slug.clone(),
                episode_id: id.to_owned(),
            };
            return own.episode_details(&self.http, &key).await;
        }
        let api = json::<Value>(self.get(&["feeds", &feed.slug, "episodes", id])).await?;
        let mut details = Details::from_api(&api);
        details.server = work_done::episode(&api);
        details.runs = work_done::runs(&api);
        details.found = work_done::found(&api);
        details.version = Version::from_api(&api);
        details.has_original_words = api["originalTranscriptAvailable"] == true;
        if api["chaptersAvailable"].as_bool() == Some(true) {
            #[derive(Deserialize)]
            struct Body {
                chapters: Vec<Chapter>,
            }
            let req = self.public(feed, &["episodes", &feed.slug, id, "chapters.json"]);
            // The rest is still worth having without them.
            if let Ok(body) = json::<Body>(req).await {
                details.chapters = body.chapters;
                for c in &mut details.chapters {
                    c.image = chapter_image(&c.image);
                }
            }
        }
        if !details.transcript.is_empty() {
            #[derive(Deserialize)]
            struct Body {
                segments: Vec<Segment>,
            }
            let req = self.get(&["feeds", &feed.slug, "episodes", id, "final-segments"]);
            details.segments = match json::<Body>(req).await {
                Ok(body) => body.segments,
                // The times in the plain transcript are from before the cuts.
                Err(_) if details.ads_removed == 0 => Segment::parse(&details.transcript),
                Err(_) => Vec::new(),
            };
        }
        let mut episode = Episode::deserialize(&api).map_err(|e| Error::Decode(e.to_string()))?;
        episode.feed_slug = Some(feed.slug.clone());
        Ok((episode, details))
    }

    /// When the server finished an episode, if that is one of the last things it did for the podcast.
    /// This asks far less of the server than all about the episode.
    pub async fn just_finished(&self, key: &EpisodeKey) -> Result<Option<String>> {
        if self.own.is_some() {
            return Ok(None);
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Run {
            episode_id: String,
            processed_at: String,
        }
        #[derive(Deserialize)]
        struct Body {
            history: Vec<Run>,
        }
        // The newest first.
        let req = self.get(&["history"]).query(&[
            ("status", "completed"),
            ("podcast_slug", &key.slug),
            ("limit", "5"),
        ]);
        let mut runs = json::<Body>(req).await?.history.into_iter();
        let run = runs.find(|r| r.episode_id == key.episode_id);
        Ok(run.map(|r| r.processed_at))
    }

    pub(crate) async fn episode_json(&self, key: &EpisodeKey) -> Result<Value> {
        json(self.get(&["feeds", &key.slug, "episodes", &key.episode_id])).await
    }

    /// What the server wrote down while it went over an episode. `id` is that of the run, if known.
    pub async fn run_log(&self, key: &EpisodeKey, run: u32, id: Option<u64>) -> Result<RunLog> {
        let run = run.to_string();
        let path = [
            "feeds",
            &key.slug,
            "episodes",
            &key.episode_id,
            "runs",
            &run,
            "log",
        ];
        let id = id.map(|id| ("history_id", id));
        json(self.get(&path).query(&id.as_slice())).await
    }

    /// Nothing if the server cannot make the feed right now, for example while the publisher is
    /// down.
    async fn served_feed(&self, feed: &Feed) -> Option<ShowDetails> {
        let req = self.public(feed, &[&feed.slug]).timeout(REQUEST_TIMEOUT);
        let xml = send(req).await.ok()?.text().await.ok()?;
        let slug = feed.slug.clone();
        // A big feed takes long enough to read that it would hold up other work.
        tokio::task::spawn_blocking(move || read_feed(&xml, &slug))
            .await
            .ok()?
    }

    /// An address meant for podcast apps. They use the feed key instead of the API token.
    fn public(&self, feed: &Feed, path: &[&str]) -> RequestBuilder {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("parse_address only accepts http and https")
            .pop_if_empty()
            .extend(path);
        let key = Url::parse(&feed.feed_url).ok().and_then(|u| {
            let mut pairs = u.query_pairs();
            pairs.find(|(k, _)| k == "key").map(|(_, v)| v.into_owned())
        });
        if let Some(key) = key {
            url.query_pairs_mut().append_pair("key", &key);
        }
        self.http.get(url)
    }

    /// Exchanges listening progress. `NotFound` means that this server does not keep it.
    pub(crate) async fn listening_sync(
        &self,
        req: &listening_protocol::Request,
    ) -> Result<listening_protocol::Answer> {
        let sent = self.request(Method::POST, listening_protocol::PATH);
        match json(sent.json(req)).await {
            // A MinusPod was set up in place of a sync service.
            Err(Error::Server {
                status: 400,
                message,
            }) if message.contains("deviceId") => Err(Error::NotFound(message)),
            other => other,
        }
    }

    /// The same with MinusPod's own sync.
    pub(crate) async fn minuspod_sync(
        &self,
        req: &listening_protocol::Request,
        device: &str,
    ) -> Result<listening_protocol::Answer> {
        if self.own.is_some() {
            return Err(Error::NotFound(String::new()));
        }
        let sent = self.request(Method::POST, listening_protocol::PATH);
        let sent = sent.json(&minuspod_sync::request(req, device));
        Ok(json::<minuspod_sync::Theirs>(sent).await?.into())
    }

    pub async fn status(&self) -> Result<ProcessingStatus> {
        if self.own.is_some() {
            return Ok(ProcessingStatus::default());
        }
        json(self.get(&["status"])).await
    }

    pub async fn admission(&self) -> Result<Admission> {
        if self.own.is_some() {
            return Ok(Admission { paused: false });
        }
        json(self.get(&["status", "processing-admission"])).await
    }

    /// Pauses or resumes new jobs. Jobs already running finish either way.
    pub async fn set_paused(&self, paused: bool) -> Result<Admission> {
        let req = self.request(Method::PUT, &["status", "processing-admission"]);
        json(req.json(&json!({ "paused": paused }))).await
    }

    /// Podcasts in a public directory. An address finds nothing there, and it can hold a personal key,
    /// so it is not sent.
    pub async fn search(&self, query: &str) -> Result<Vec<Show>> {
        if query.contains("://") {
            return Ok(Vec::new());
        }
        if self.own.is_some() {
            return Directory::new()?.search(query).await;
        }
        #[derive(Deserialize)]
        struct Body {
            results: Vec<Show>,
        }
        Ok(
            json::<Body>(self.get(&["podcast-search"]).query(&[("q", query)]))
                .await?
                .results,
        )
    }

    /// Searches the podcasts and episodes on the server, including what is said in them.
    pub async fn find(&self, words: &str) -> Result<Found> {
        // `Store::find` knows all there is.
        if self.own.is_some() {
            return Ok(Found::default());
        }
        #[derive(Deserialize)]
        struct ShowRow {
            slug: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct SpokenRow {
            feed_slug: String,
            episode_id: String,
            #[serde(default)]
            title: Option<String>,
            #[serde(default)]
            snippet: Option<String>,
        }
        #[derive(Deserialize)]
        struct Body {
            #[serde(default)]
            shows: Vec<ShowRow>,
            #[serde(default)]
            episodes: Vec<Value>,
            #[serde(default)]
            transcripts: Vec<SpokenRow>,
        }
        let req = self.get(&["search"]).query(&[
            ("q", words),
            ("groups", "shows,episodes,transcripts"),
            ("limit", "50"),
        ]);
        let body = json::<Body>(req).await?;
        let episodes = body.episodes.into_iter().filter_map(|mut e| {
            e["published"] = e["publishDate"].take();
            Episode::deserialize(e).ok()
        });
        let spoken = body.transcripts.into_iter().map(|t| Spoken {
            key: EpisodeKey {
                slug: t.feed_slug,
                episode_id: t.episode_id,
            },
            title: t.title.unwrap_or_default(),
            podcast: String::new(),
            // The server marks the words it found with control characters.
            words: t
                .snippet
                .unwrap_or_default()
                .replace(['\u{2}', '\u{3}'], ""),
        });
        Ok(Found {
            podcasts: body.shows.into_iter().map(|s| s.slug).collect(),
            episodes: episodes.collect(),
            spoken: spoken.collect(),
        })
    }

    pub async fn add_feed(&self, source_url: &str, mode: Mode) -> Result<()> {
        if let Some(own) = &self.own {
            return own.add(&self.http, source_url).await.map(drop);
        }
        let mut body = json!({ "sourceUrl": source_url });
        if mode != Mode::default() {
            body["processingMode"] = json!(mode);
        }
        done(self.request(Method::POST, &["feeds"]).json(&body)).await
    }

    /// Chooses what the server does with the episodes of a podcast from now on.
    pub async fn set_mode(&self, slug: &str, mode: Mode) -> Result<()> {
        let req = self.request(Method::PATCH, &["feeds", slug]);
        done(req.json(&json!({ "processingMode": mode }))).await
    }

    /// Takes a podcast off the server, with everything the server made from it.
    pub async fn remove_feed(&self, slug: &str) -> Result<()> {
        if let Some(own) = &self.own {
            return own.remove(slug);
        }
        done(self.request(Method::DELETE, &["feeds", slug])).await
    }

    /// The podcasts on the server as an OPML file, which other podcast apps can read. It has the
    /// publishers' own feed addresses.
    pub async fn export_opml(&self) -> Result<Vec<u8>> {
        if let Some(own) = &self.own {
            return own.export_opml();
        }
        let req = self.get(&["feeds", "export-opml"]);
        let res = send(req.query(&[("mode", "original")]).timeout(REQUEST_TIMEOUT)).await?;
        Ok(res.bytes().await?.to_vec())
    }

    /// Adds every podcast in an OPML file. Those already on the server are skipped.
    pub async fn import_opml(&self, file: &[u8]) -> Result<ImportReport> {
        if let Some(own) = &self.own {
            return own.import_opml(&self.http, file).await;
        }
        // Unlikely enough to appear in a list of podcasts.
        const BOUNDARY: &str = "subcast-opml-7d1f0c52e9b84a36";
        let mut body = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"opml\"; \
             filename=\"podcasts.opml\"\r\nContent-Type: text/x-opml\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(file);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        let kind = format!("multipart/form-data; boundary={BOUNDARY}");
        let patient = self.patient()?;
        let req = patient.request(Method::POST, &["feeds", "import-opml"]);
        // The server looks up every address before it answers.
        let req = req
            .header(CONTENT_TYPE, kind)
            .body(body)
            .timeout(IMPORT_TIMEOUT);
        Ok(send(req).await?.json().await?)
    }

    /// Has the server fetch an episode and remove its ads, whether it is new or failed before.
    /// It starts at once if the server is free and otherwise goes to the front of the queue.
    ///
    /// This is the route for one episode. The bulk one allows only 5 calls a minute.
    pub async fn process(&self, slug: &str, episode_id: &str) -> Result<()> {
        let key = EpisodeKey {
            slug: slug.to_owned(),
            episode_id: episode_id.to_owned(),
        };
        self.redo(&key, Redo::Again).await
    }

    pub async fn cancel(&self, slug: &str, episode_id: &str) -> Result<()> {
        done(self.request(
            Method::POST,
            &["feeds", slug, "episodes", episode_id, "cancel"],
        ))
        .await
    }

    /// Where a player can stream the audio: ad-free from a server, else from the publisher, whose
    /// address can hold a personal key. A server has to get the API token as a bearer token.
    pub fn stream_url(&self, slug: &str, episode_id: &str) -> String {
        if let Some(own) = &self.own {
            let key = EpisodeKey {
                slug: slug.to_owned(),
                episode_id: episode_id.to_owned(),
            };
            return own.audio(&key).ok().flatten().unwrap_or_default();
        }
        self.url(&["feeds", slug, "episodes", episode_id, "processed.mp3"])
            .into()
    }

    /// The same for the audio as the publisher made it, with the ads. Not every episode has it.
    pub fn original_url(&self, slug: &str, episode_id: &str) -> String {
        self.url(&["feeds", slug, "episodes", episode_id, "original.mp3"])
            .into()
    }

    /// Removes the processed audio of up to 500 episodes of one feed. The episodes stay listed and
    /// can be processed again, local feeds included: the server keeps their only original.
    /// (`DELETE /feeds/{slug}/episodes/{id}` would erase that too, so the app does not use it.)
    pub async fn delete_processed(&self, slug: &str, episode_ids: &[&str]) -> Result<BulkResult> {
        self.bulk(slug, "delete", episode_ids).await
    }

    /// Saves the ad-free audio to `dest` and returns its size. It is written to a `.part` file
    /// first, so `dest` only ever holds a complete episode. Dropping the future cancels it.
    pub async fn download(
        &self,
        slug: &str,
        episode_id: &str,
        dest: &Path,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<u64> {
        if let Some(own) = &self.own {
            let key = EpisodeKey {
                slug: slug.to_owned(),
                episode_id: episode_id.to_owned(),
            };
            return own.download(&self.http, &key, dest, progress).await;
        }
        let mut res =
            send(self.get(&["feeds", slug, "episodes", episode_id, "processed.mp3"])).await?;
        save(&mut res, dest, progress).await
    }

    /// Part of an episode's audio, for playing it while it comes in. `file` is the name of the
    /// version to play.
    pub(crate) async fn piece(
        &self,
        key: &EpisodeKey,
        file: &str,
        from: u64,
        size: u64,
    ) -> Result<Piece> {
        if let Some(own) = &self.own {
            return own.piece(&self.http, key, from, size).await;
        }
        let req = self.get(&["feeds", &key.slug, "episodes", &key.episode_id, file]);
        let range = format!("bytes={from}-{}", from + size - 1);
        let res = send(req.header(RANGE, range).timeout(REQUEST_TIMEOUT)).await?;
        read_piece(res, from, size).await
    }

    async fn bulk(&self, slug: &str, action: &str, episode_ids: &[&str]) -> Result<BulkResult> {
        let req = self.request(Method::POST, &["feeds", slug, "episodes", "bulk"]);
        json(req.json(&json!({ "action": action, "episodeIds": episode_ids }))).await
    }

    fn get(&self, path: &[&str]) -> RequestBuilder {
        self.request(Method::GET, path)
    }

    fn url(&self, path: &[&str]) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("parse_address only accepts http and https")
            .pop_if_empty()
            .extend(["api", "v1"])
            .extend(path);
        url
    }

    pub(crate) fn request(&self, method: Method, path: &[&str]) -> RequestBuilder {
        let req = self.http.request(method, self.url(path));
        match &self.token {
            Some(token) => req.bearer_auth(token.expose()),
            None => req,
        }
    }
}

/// The answer to a request for `size` bytes, beginning at `from`.
pub(crate) async fn read_piece(res: Response, from: u64, size: u64) -> Result<Piece> {
    let whole = res.status() != StatusCode::PARTIAL_CONTENT;
    // bytes 0-524287/44900000
    let range = res.headers().get(CONTENT_RANGE);
    let total = range
        .and_then(|v| v.to_str().ok()?.rsplit('/').next()?.parse().ok())
        .or(res.content_length());
    let bytes = res.bytes().await?.to_vec();
    let got = bytes.len() as u64;
    let total = total.unwrap_or(got);
    let expected = if whole {
        total
    } else {
        size.min(total - from.min(total))
    };
    if got != expected {
        return Err(Error::Truncated { got, expected });
    }
    Ok(Piece {
        whole,
        total,
        bytes,
    })
}

/// Removes an unfinished download, including when the user cancels it.
pub(crate) struct PartFile(pub(crate) std::path::PathBuf);

impl Drop for PartFile {
    fn drop(&mut self) {
        // Already renamed after a complete download, so a missing file is expected.
        let _ = std::fs::remove_file(&self.0);
    }
}

fn parse_address(input: &str) -> Result<Url> {
    let input = input.trim();
    let full = if input.contains("://") {
        input.to_owned()
    } else {
        format!("http://{input}")
    };
    let mut url = Url::parse(&full).map_err(|_| Error::InvalidAddress)?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() || !url.username().is_empty() {
        return Err(Error::InvalidAddress);
    }
    url.set_query(None);
    url.set_fragment(None);
    // People paste the address from the browser, which ends in /ui/ or /api/v1.
    let path = url.path().trim_end_matches('/');
    let path = path
        .strip_suffix("/api/v1")
        .or_else(|| path.strip_suffix("/ui"))
        .unwrap_or(path);
    let path = path.to_owned();
    url.set_path(&path);
    Ok(url)
}

pub(crate) async fn json<T: DeserializeOwned>(req: RequestBuilder) -> Result<T> {
    // Read first, so that an answer that breaks off is not taken for one that makes no sense.
    let res = send(req.timeout(ANSWER_TIMEOUT)).await?;
    let body = res.bytes().await.map_err(Error::broken_off)?;
    serde_json::from_slice(&body).map_err(|e| Error::Decode(e.to_string()))
}

pub(crate) async fn image(req: RequestBuilder) -> Result<Option<Vec<u8>>> {
    match send(req.timeout(REQUEST_TIMEOUT)).await {
        Ok(res) => Ok(Some(res.bytes().await?.to_vec())),
        Err(Error::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Writes an answer to a file, which has its name only once it is complete.
pub(crate) async fn save(
    res: &mut Response,
    dest: &Path,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<u64> {
    let expected = res.content_length();
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let part = PartFile(dest.with_extension("part"));
    let mut file = tokio::fs::File::create(&part.0).await?;
    let mut got = 0;
    progress(0, expected);
    while let Some(chunk) = res.chunk().await.map_err(Error::broken_off)? {
        file.write_all(&chunk).await?;
        got += chunk.len() as u64;
        progress(got, expected);
    }
    file.flush().await?;
    file.sync_all().await?;
    drop(file);
    if let Some(expected) = expected.filter(|e| *e != got) {
        return Err(Error::Truncated { got, expected });
    }
    tokio::fs::rename(&part.0, dest).await?;
    Ok(got)
}

async fn done(req: RequestBuilder) -> Result<()> {
    send(req.timeout(REQUEST_TIMEOUT)).await.map(drop)
}

pub(crate) async fn send(req: RequestBuilder) -> Result<Response> {
    let res = req.send().await?;
    let status = res.status();
    if status.is_success() {
        return Ok(res);
    }
    let retry_after_secs = res
        .headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    #[derive(Deserialize)]
    struct Body {
        error: String,
    }
    let message = res
        .json::<Body>()
        .await
        .map(|b| b.error)
        .unwrap_or_default();
    Err(match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Error::Unauthorized(message),
        StatusCode::NOT_FOUND => Error::NotFound(message),
        StatusCode::TOO_MANY_REQUESTS => Error::RateLimited { retry_after_secs },
        _ => Error::Server {
            status: status.as_u16(),
            message,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_normalised() {
        for (input, want) in [
            ("minuspod.local:8000", "http://minuspod.local:8000"),
            (" http://10.0.0.5:8000/ ", "http://10.0.0.5:8000"),
            ("https://pod.example.com/ui/", "https://pod.example.com"),
            (
                "https://example.com/minuspod/api/v1",
                "https://example.com/minuspod",
            ),
        ] {
            assert_eq!(Client::new(input, None).unwrap().address(), want, "{input}");
        }
        for bad in ["", "ftp://x", "http://", "http://user:pw@host"] {
            assert_eq!(
                Client::new(bad, None).unwrap_err(),
                Error::InvalidAddress,
                "{bad}"
            );
        }
    }

    #[test]
    fn token_is_hidden_from_debug_output() {
        let client = Client::new("host", Token::new("mp_secret")).unwrap();
        assert!(!format!("{client:?}").contains("mp_secret"));
        assert_eq!(Token::new("  "), None);
    }
}
