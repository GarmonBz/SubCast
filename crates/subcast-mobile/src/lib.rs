//! The Android app's way into `minuspod-core`. Kotlin does the screens and the playback, everything
//! about the server and the lists is here.

mod types;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use minuspod_core::{self as core, Client, Store, Token};
pub use types::*;

uniffi::setup_scaffolding!();

type Result<T> = std::result::Result<T, SubCastError>;

/// Hears how far a download is. `total` is 0 if the server does not say.
#[uniffi::export(with_foreign)]
pub trait DownloadProgress: Send + Sync {
    fn at(&self, bytes: u64, total: u64);
}

/// Tells the app which certificate authorities the phone trusts, in DER form. Call it once, before
/// anything else.
#[uniffi::export]
pub fn trust_certificates(authorities: Vec<Vec<u8>>) {
    #[cfg(target_os = "android")]
    core::android::trust(&authorities);
    #[cfg(not(target_os = "android"))]
    drop(authorities);
}

/// The first YouTube link in what was pasted or shared, without what tells who shared it.
#[uniffi::export]
pub fn youtube_link(text: String) -> Option<String> {
    core::youtube_link(&text)
}

#[uniffi::export]
pub fn genres() -> Vec<Genre> {
    let all = core::GENRES.iter().zip(core::GENRE_COLORS);
    all.map(|((id, name), color)| Genre {
        id: *id,
        name: (*name).into(),
        color,
    })
    .collect()
}

/// What a cover lends to the controls beside it, as 0xRRGGBB.
#[derive(uniffi::Record)]
pub struct CoverPaint {
    pub fill: u32,
    pub on: u32,
    pub ink: u32,
    pub back: u32,
    /// The chapters, and what is written on them.
    pub mark: u32,
    pub on_mark: u32,
}

/// The colours of a cover. `second` is clearly different from `main`, if there is such a one.
#[derive(uniffi::Record)]
pub struct CoverColor {
    pub main: u32,
    pub second: Option<u32>,
}

fn whole([r, g, b]: core::Rgb) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

fn parts(color: u32) -> core::Rgb {
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b]
}

/// The colours that stand out most among these pixels. None if all is black, white or grey.
#[uniffi::export]
pub fn cover_color(pixels: Vec<i32>) -> Option<CoverColor> {
    let all = pixels.into_iter().map(|p| parts(p as u32));
    core::cover_color(all).map(|c| CoverColor {
        main: whole(c.main),
        second: c.second.map(whole),
    })
}

/// `accent` is for covers without a colour.
#[uniffi::export]
pub fn cover_paint(color: Option<CoverColor>, accent: u32, light: bool) -> CoverPaint {
    let color = color.map(|c| core::CoverColor {
        main: parts(c.main),
        second: c.second.map(parts),
    });
    let p = core::cover_paint(color, parts(accent), light);
    CoverPaint {
        fill: whole(p.fill),
        on: whole(p.on),
        ink: whole(p.ink),
        back: whole(p.back),
        mark: whole(p.mark),
        on_mark: whole(p.on_mark),
    }
}

/// A chapter's number, or the first and last of some that are too close together.
#[derive(uniffi::Record)]
pub struct ChapterTab {
    pub text: String,
    pub first: u32,
    pub last: u32,
    pub left: f32,
    pub width: f32,
}

#[derive(uniffi::Record)]
pub struct ClockMark {
    pub text: String,
    pub center: f32,
}

/// What goes below the sound of an episode. `lines` is where the chapters start.
#[derive(uniffi::Record)]
pub struct ChapterMarks {
    pub lines: Vec<f32>,
    pub tabs: Vec<ChapterTab>,
    pub times: Vec<ClockMark>,
}

/// `starts` and `length` are in seconds, `width` and the answer in dp.
#[uniffi::export]
pub fn chapter_marks(starts: Vec<f64>, length: f64, width: f32) -> ChapterMarks {
    let style = core::TabStyle {
        least: 18.0,
        digit: 7.2,
        clock: 6.4,
        shared: false,
    };
    let core::Marks { lines, tabs, times } = core::chapter_marks(&starts, length, width, &style);
    let tabs = tabs.into_iter().map(|t| ChapterTab {
        text: t.text,
        first: t.first as u32,
        last: t.last as u32,
        left: t.left,
        width: t.width,
    });
    let times = times.into_iter().map(|t| ClockMark {
        text: t.text,
        center: t.center,
    });
    ChapterMarks {
        lines,
        tabs: tabs.collect(),
        times: times.collect(),
    }
}

/// Where to go on if the chapter at this place does not play. Infinite if nothing after it does.
#[uniffi::export]
pub fn chapter_jump(starts: Vec<f64>, plays: Vec<bool>, at: f64) -> Option<f64> {
    core::chapter_jump(&starts, &plays, at)
}

/// Whether two chapters count as called the same.
#[uniffi::export]
pub fn same_chapter(one: String, other: String) -> bool {
    core::same_chapter(&one, &other)
}

/// How many seconds of the episode play.
#[uniffi::export]
pub fn chapters_length(starts: Vec<f64>, plays: Vec<bool>, length: f64) -> f64 {
    core::chapters_length(&starts, &plays, length)
}

/// From when to when to look at an ad closely. It stays with `old` for as long as that will do.
#[uniffi::export]
pub fn close_view(ad: Span, length: f64, old: Option<Span>) -> Span {
    let old = old.map(|o| (o.from, o.to));
    let (from, to) = core::close_view((ad.from, ad.to), length, old);
    Span { from, to }
}

/// Round times in between that are at least `apart` seconds from each other.
#[uniffi::export]
pub fn close_times(view: Span, apart: f64) -> Vec<f64> {
    core::close_times((view.from, view.to), apart)
}

/// How an episode sounds from beginning to end, or a part of it.
#[derive(uniffi::Object)]
pub struct Wave(core::Wave);

#[uniffi::export]
impl Wave {
    /// How opaque each pixel of a picture of it is, row by row.
    pub fn mask(&self, width: u32, height: u32) -> Vec<u8> {
        self.0.mask(width as usize, height as usize)
    }
}

/// Which tones an episode is made of from beginning to end, or in a part of it.
#[derive(uniffi::Object)]
pub struct Spectrum(core::Spectrum);

#[uniffi::export]
impl Spectrum {
    pub fn width(&self) -> u32 {
        core::Spectrum::WIDTH
    }

    pub fn height(&self) -> u32 {
        core::Spectrum::HEIGHT
    }

    /// Red, green, blue and opacity of each pixel, row by row.
    pub fn pixels(&self) -> Vec<u8> {
        self.0.pixels()
    }
}

/// How high the tones at the top and at the bottom of a spectrum are.
#[uniffi::export]
pub fn spectrum_ends() -> Vec<String> {
    core::Spectrum::ENDS.map(str::to_owned).to_vec()
}

/// An episode that is played while the server still removes its ads. Close it when it is done with.
#[derive(uniffi::Object)]
pub struct Early {
    key: core::EpisodeKey,
    inner: core::Early,
}

#[uniffi::export]
impl Early {
    pub fn state(&self) -> EarlyState {
        let s = self.inner.state();
        EarlyState {
            ready: s.ready,
            length: s.length,
            ads: s.ads,
            complete: s.complete,
            problem: s.error.map(|e| e.to_string()),
        }
    }

    /// How many seconds `wave` can tell of.
    pub fn measured(&self) -> f64 {
        self.inner.measured()
    }

    /// How the part sounds that is there, with silence up to `length`.
    pub fn wave(&self, length: f64) -> Option<Arc<Wave>> {
        self.inner.wave(length).map(|w| Arc::new(Wave(w)))
    }

    /// Goes on after a problem.
    pub fn retry(&self) {
        self.inner.retry();
    }

    /// Up to `size` bytes from this place. Waits a moment for them, and brings nothing if they are
    /// not there by then. None at the end.
    pub fn bytes(&self, at: u64, size: u32) -> Result<Option<Vec<u8>>> {
        Ok(self.inner.bytes(at, size as usize)?)
    }
}

/// A SubCast on GitHub that is newer than this one.
#[derive(uniffi::Object)]
pub struct NewVersion {
    updates: core::Updates,
    release: core::Release,
}

/// None if this is the newest.
#[uniffi::export(async_runtime = "tokio")]
pub async fn look_for_update() -> Result<Option<Arc<NewVersion>>> {
    let updates = core::Updates::new()?;
    let found = updates.look(core::UpdateKind::Android).await?;
    Ok(found.map(|release| Arc::new(NewVersion { updates, release })))
}

#[uniffi::export(async_runtime = "tokio")]
impl NewVersion {
    pub fn name(&self) -> String {
        self.release.version.clone()
    }

    pub fn bytes(&self) -> u64 {
        self.release.size
    }

    /// Saves the app's file. It is only there afterwards if it is the one that was released.
    pub async fn fetch(&self, path: String, progress: Arc<dyn DownloadProgress>) -> Result<()> {
        let mut told = 0;
        let hear = |bytes: u64, total: Option<u64>| {
            if bytes == 0 || bytes - told >= 256 * 1024 {
                told = bytes;
                progress.at(bytes, total.unwrap_or(0));
            }
        };
        let path = Path::new(&path);
        Ok(self.updates.fetch(&self.release, path, hear).await?)
    }
}

/// What is kept on the phone. One per app.
#[derive(uniffi::Object)]
pub struct PhoneStore {
    store: Arc<Store>,
    episodes: PathBuf,
}

#[uniffi::export]
impl PhoneStore {
    /// `dir` holds the database, `episodes` the downloaded audio.
    #[uniffi::constructor]
    pub fn open(dir: String, episodes: String) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            store: Arc::new(Store::open(&Path::new(&dir).join("library.db"))?),
            episodes: episodes.into(),
        }))
    }

    /// Does not contact the server yet.
    pub fn server(&self, address: String, token: String) -> Result<Arc<Server>> {
        self.with(Client::new(&address, Token::new(&token))?)
    }

    /// Podcasts straight from their publishers, with lists of their own.
    pub fn publishers(&self) -> Result<Arc<Server>> {
        self.with(Client::publishers(self.store.clone())?)
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl PhoneStore {
    /// Uses the MinusPod password once to create a token called `name`. The server is told to
    /// revoke `old_token`, which may be blank.
    pub async fn sign_in(
        &self,
        address: String,
        password: String,
        name: String,
        old_token: String,
    ) -> Result<Arc<Server>> {
        let old = Token::new(&old_token);
        self.with(Client::sign_in(&address, &password, &name, old.as_ref()).await?)
    }
}

impl PhoneStore {
    fn with(&self, client: Client) -> Result<Arc<Server>> {
        Ok(Arc::new(Server {
            client,
            directory: core::Directory::new()?,
            store: self.store.clone(),
            episodes: self.episodes.clone(),
            feeds: Mutex::default(),
            early_rules: Mutex::default(),
            early: Mutex::default(),
            cut_seen: Mutex::default(),
            sync_service: Mutex::default(),
        }))
    }
}

const RELEASES_PER_FEED: u32 = 5;

/// Where the podcasts come from, and the lists that belong to it: one MinusPod server, or the
/// publishers themselves.
#[derive(uniffi::Object)]
pub struct Server {
    client: Client,
    directory: core::Directory,
    store: Arc<Store>,
    episodes: PathBuf,
    feeds: Mutex<Vec<core::Feed>>,
    early_rules: Mutex<core::EarlyRules>,
    /// The episodes that were listed as playable before they are processed.
    early: Mutex<HashSet<core::EpisodeKey>>,
    /// What [`Self::cut_again`] told of last, and when the server finished it.
    cut_seen: Mutex<Option<(core::EpisodeKey, String)>>,
    sync_service: Mutex<Option<Client>>,
}

#[uniffi::export(async_runtime = "tokio")]
impl Server {
    /// The address in its normal form, or a fixed word without a server.
    pub fn address(&self) -> String {
        self.client.address().into()
    }

    /// Whether a MinusPod server does the work. Without one, all that is about it is left out.
    pub fn has_server(&self) -> bool {
        self.client.has_server()
    }

    /// Without a server the app looks for new episodes itself, so call this now and then. Only
    /// podcasts that were last looked at longer ago than this are asked for.
    pub async fn check_when_due(&self, minutes: u32) -> Result<Checked> {
        let age = std::time::Duration::from_secs(u64::from(minutes) * 60);
        Ok(self.client.check_when_due(age).await?.into())
    }

    /// How many podcasts of a MinusPod server are not followed here.
    pub async fn still_to_bring(&self, from: Arc<Server>) -> Result<u32> {
        let (there, here) = tokio::join!(from.client.feeds(), self.client.feeds());
        Ok(core::still_to_bring(&there?, &here?) as u32)
    }

    /// Follows what a MinusPod server follows, with stars and progress where the episodes match.
    pub async fn bring_along(&self, from: Arc<Server>) -> Result<Brought> {
        let b = core::bring_along(&from.client, &self.store).await?;
        Ok(Brought {
            podcasts: b.podcasts,
            failed: b.failed,
            episodes: b.episodes,
        })
    }

    /// Blank if the server has no password. Keep it encrypted, and never show or log it.
    pub fn token(&self) -> String {
        let token = self.client.token();
        token.map(|t| t.expose().to_owned()).unwrap_or_default()
    }

    /// The server's podcasts. Load them before anything that names a podcast.
    pub async fn feeds(&self) -> Result<Vec<Feed>> {
        let (feeds, rules) = tokio::join!(self.client.feeds(), self.client.early_rules());
        let feeds = feeds?;
        // Without an answer nothing changes.
        if let Ok(rules) = rules {
            *lock(&self.early_rules) = rules;
        }
        let out = feeds.iter().map(Feed::from).collect();
        *lock(&self.feeds) = feeds;
        Ok(out)
    }

    pub async fn feed_artwork(&self, slug: String) -> Result<Option<Vec<u8>>> {
        Ok(self.client.artwork(&slug).await?)
    }

    pub async fn episode_artwork(&self, key: EpisodeKey) -> Result<Option<Vec<u8>>> {
        let image = self.client.episode_artwork(&key.slug, &key.episode_id);
        Ok(image.await?)
    }

    pub async fn chapter_image(&self, key: EpisodeKey, image: String) -> Result<Option<Vec<u8>>> {
        let key = key.into();
        let directory = Some(&self.directory);
        let found = self.client.chapter_image(directory, &key, &image);
        Ok(found.await?)
    }

    /// The cover of a show in Discover.
    pub async fn show_artwork(&self, url: String) -> Result<Option<Vec<u8>>> {
        Ok(self.directory.artwork(&url).await?)
    }

    pub async fn episodes(
        &self,
        slug: String,
        search: String,
        sort: Sort,
        offset: u64,
        limit: u32,
    ) -> Result<EpisodePage> {
        let query = core::EpisodeQuery {
            slug,
            search,
            sort: sort.into(),
        };
        let page = self.client.episodes(&query, offset, limit).await?;
        Ok(EpisodePage {
            episodes: self.named(&page.episodes, &query.slug),
            total: page.total,
        })
    }

    pub async fn new_releases(&self) -> Result<Vec<Episode>> {
        let all = self.client.new_releases(RELEASES_PER_FEED).await?;
        self.store.save_catalog(self.client.address(), None, &all)?;
        Ok(self.named(&all, ""))
    }

    /// The same as last known, at once.
    pub fn saved_releases(&self) -> Result<Vec<Episode>> {
        let all = self
            .store
            .newest(self.client.address(), RELEASES_PER_FEED)?;
        Ok(self.named(&all, ""))
    }

    /// Falls back to what was saved earlier when the server cannot be reached.
    pub async fn show_details(&self, slug: String) -> Result<Details> {
        let key = core::EpisodeKey {
            slug,
            episode_id: String::new(),
        };
        let found = match self.feed(&key.slug) {
            Ok(feed) => self.client.show_details(&feed).await.map_err(Into::into),
            Err(e) => Err(e),
        };
        match found {
            Ok(all) => {
                self.store
                    .save_details(self.client.address(), &key, &all.show)?;
                Ok(all.show.into())
            }
            Err(e) => self.saved_details(&key)?.ok_or(e),
        }
    }

    /// Falls back to what was saved earlier when the server cannot be reached.
    pub async fn episode_details(&self, key: EpisodeKey) -> Result<EpisodeDetails> {
        let key = core::EpisodeKey::from(key);
        let found = match self.feed(&key.slug) {
            Ok(feed) => self
                .client
                .episode_details(&feed, &key.episode_id)
                .await
                .map_err(Into::into),
            Err(e) => Err(e),
        };
        match found {
            Ok((episode, details)) => {
                self.store
                    .save_details(self.client.address(), &key, &details)?;
                if let Some(version) = &details.version {
                    self.store
                        .note_version(self.client.address(), &key, version)?;
                }
                Ok(EpisodeDetails {
                    episode: self.named(&[episode], &key.slug).pop(),
                    details: details.into(),
                })
            }
            Err(e) => Ok(EpisodeDetails {
                episode: None,
                details: self.saved_details(&key)?.ok_or(e)?,
            }),
        }
    }

    /// Changes something that all devices share, or deletes it. `kind` is `folder` or `podcast`, and
    /// the value is JSON that only the app understands.
    pub fn save_shared(&self, kind: String, id: String, value: Option<String>) -> Result<()> {
        let server = self.client.address();
        Ok(self
            .store
            .save_setting(server, &kind, &id, value.as_deref())?)
    }

    /// Which chapters of an episode play.
    pub fn chapters_playing(&self, key: EpisodeKey, titles: Vec<String>) -> Result<Vec<bool>> {
        let server = self.client.address();
        Ok(self.store.chapters_playing(server, &key.into(), &titles)?)
    }

    /// Has a chapter of one episode play, or not. False if it is the last one that does, which stays.
    pub fn choose_chapter(
        &self,
        key: EpisodeKey,
        titles: Vec<String>,
        chapter: u32,
        play: bool,
    ) -> Result<bool> {
        let server = self.client.address();
        let chapter = chapter as usize;
        Ok(self
            .store
            .choose_chapter(server, &key.into(), &titles, chapter, play)?)
    }

    /// Leaves out the chapters called like this one in all episodes of the podcast, or stops doing so.
    /// False if nothing of this episode would be left, and then nothing changes.
    pub fn skip_chapter_always(
        &self,
        key: EpisodeKey,
        titles: Vec<String>,
        chapter: u32,
        skip: bool,
    ) -> Result<bool> {
        let server = self.client.address();
        let chapter = chapter as usize;
        Ok(self
            .store
            .skip_chapter_always(server, &key.into(), &titles, chapter, skip)?)
    }

    pub fn skip_chapters_named(&self, slug: String, name: String, skip: bool) -> Result<()> {
        let server = self.client.address();
        Ok(self.store.skip_chapters_named(server, &slug, &name, skip)?)
    }

    /// What the server took for ads, the newest episodes first. `page` counts from 1.
    pub async fn cuts(&self, kind: CutKind, page: u32) -> Result<CutPage> {
        let page = self.client.cuts(kind.into(), page).await?;
        Ok(CutPage {
            cuts: page.cuts.into_iter().map(Into::into).collect(),
            total: page.total,
            waiting: page.waiting,
            more: page.more,
        })
    }

    /// Says that this is an ad, from `start` to `end`.
    pub async fn is_ad(&self, cut: Cut, start: f64, end: f64) -> Result<()> {
        Ok(self.client.decide(&cut.into(), Some((start, end))).await?)
    }

    pub async fn is_no_ad(&self, cut: Cut) -> Result<()> {
        Ok(self.client.decide(&cut.into(), None).await?)
    }

    /// How an episode sounds. `file` is where it was downloaded to, and `length` how long it is, if
    /// that is known. None if nobody can tell.
    pub async fn wave(
        &self,
        key: EpisodeKey,
        file: Option<String>,
        length: Option<f64>,
        urgent: bool,
    ) -> Result<Option<Arc<Wave>>> {
        let file = file.map(PathBuf::from);
        let key = key.into();
        let found = core::wave(&self.client, &self.store, &key, file, length, urgent).await?;
        Ok(found.map(|w| Arc::new(Wave(w))))
    }

    /// How an episode sounds in a part of it. `file` is what plays, or None if it comes from the
    /// server and is `length` seconds long. None if nobody can tell.
    pub async fn close_up(
        &self,
        key: EpisodeKey,
        file: Option<String>,
        length: f64,
        view: Span,
    ) -> Result<Option<Arc<Wave>>> {
        let (key, file) = (key.into(), file.map(PathBuf::from));
        let view = (view.from, view.to);
        let found = core::close_up(&self.client, &key, file, length, view).await?;
        Ok(found.map(|w| Arc::new(Wave(w))))
    }

    /// The tones of an episode that was downloaded to `file`. None if it cannot be read.
    pub async fn spectrum(&self, key: EpisodeKey, file: String) -> Result<Option<Arc<Spectrum>>> {
        let (server, key) = (self.client.address(), key.into());
        let found = core::spectrum(&self.store, server, &key, file.into()).await?;
        Ok(found.map(|s| Arc::new(Spectrum(s))))
    }

    /// The tones in a part of an episode, with the same choices as [`Self::close_up`].
    pub async fn spectrum_near(
        &self,
        key: EpisodeKey,
        file: Option<String>,
        length: f64,
        view: Span,
    ) -> Result<Option<Arc<Spectrum>>> {
        let (key, file) = (key.into(), file.map(PathBuf::from));
        let view = (view.from, view.to);
        let found = core::spectrum_near(&self.client, &key, file, length, view).await?;
        Ok(found.map(|s| Arc::new(Spectrum(s))))
    }

    /// Whether to play an episode with [`Self::open_early`]. If it was heard that way and is finished
    /// by now, this moves the saved position to the same words in the finished version.
    pub async fn plays_early(&self, key: EpisodeKey) -> Result<bool> {
        let key = core::EpisodeKey::from(key);
        let listed = lock(&self.early).contains(&key);
        // One that is listed may be finished since.
        if !listed && !self.store.was_heard_early(self.client.address(), &key) {
            return Ok(false);
        }
        let settled = core::settle_early(&self.client, &self.store, &key).await?;
        let early = settled == core::Settled::NotYet;
        if !early {
            lock(&self.early).remove(&key);
        }
        Ok(early)
    }

    /// Whether the server finished an episode since this was last asked, or lately if it never was.
    /// Then it is worth asking [`Self::keep_place`], which is a lot more work for the server.
    pub async fn cut_again(&self, key: EpisodeKey) -> bool {
        let key = core::EpisodeKey::from(key);
        // It is asked again soon.
        let Ok(Some(when)) = self.client.just_finished(&key).await else {
            return false;
        };
        let new = Some((key, when));
        std::mem::replace(&mut *lock(&self.cut_seen), new.clone()) != new
    }

    /// Moves the saved position to the same words if the server has cut the episode again since. A
    /// copy on the phone keeps its own cuts. Returns whether it was moved.
    pub async fn keep_place(&self, key: EpisodeKey) -> Result<bool> {
        let key = core::EpisodeKey::from(key);
        let server = self.client.address();
        let begun = |l: &core::Listened| !l.finished && l.position > 0.0;
        let copy = self.store.downloads(server)?.iter().any(|d| d.key == key);
        let marked = self.store.has_bookmarks(server, &key)?;
        if !copy && (marked || self.store.listened(server)?.get(&key).is_some_and(begun)) {
            core::look_at_version(&self.client, &self.store, &key, None).await;
        }
        Ok(self.store.keep_place(server, &key)?.is_some())
    }

    /// Has the server begin with an episode that is not processed yet. What it sends is kept in the
    /// folder `cache` until the object is closed.
    pub fn open_early(&self, key: EpisodeKey, cache: String) -> Result<Arc<Early>> {
        let key = core::EpisodeKey::from(key);
        let inner = core::Early::open(&self.client, &key, &PathBuf::from(cache))?;
        Ok(Arc::new(Early { key, inner }))
    }

    /// Remembers that the position just saved belongs to a preview.
    pub fn note_early(&self, early: Arc<Early>, position: f64) -> Result<()> {
        let server = self.client.address();
        let cuts = early.inner.cuts();
        Ok(self.store.note_early(server, &early.key, position, &cuts)?)
    }

    /// How loud the original is, as numbers from 0 to 1 for equally long pieces.
    pub async fn loudness(&self, key: EpisodeKey, start: f64, end: f64) -> Result<Vec<f32>> {
        Ok(self.client.loudness(&key.into(), start, end).await?)
    }

    /// What is said in the original.
    pub async fn original_words(&self, key: EpisodeKey) -> Result<Vec<Said>> {
        let all = self.client.original_words(&key.into()).await?.into_iter();
        Ok(all
            .map(|s| Said {
                start: s.start,
                end: s.end,
                text: s.text.trim().to_owned(),
            })
            .collect())
    }

    /// The same in paragraphs, for reading.
    pub async fn original_passages(&self, key: EpisodeKey) -> Result<Vec<Passage>> {
        let all = self.client.original_words(&key.into()).await?;
        Ok(core::passages(&all).into_iter().map(Into::into).collect())
    }

    /// What the server wrote down while it went over an episode.
    pub async fn run_log(&self, key: EpisodeKey, run: u32, id: Option<u64>) -> Result<RunLog> {
        Ok(self.client.run_log(&key.into(), run, id).await?.into())
    }

    /// Decisions that are not in the audio yet.
    pub async fn recuts(&self) -> Result<Recuts> {
        let r = self.client.recuts().await?;
        Ok(Recuts {
            episodes: r.episodes,
            ready: r.ready,
        })
    }

    /// Returns how many episodes are cut again.
    pub async fn apply_recuts(&self) -> Result<u64> {
        Ok(self.client.apply_recuts().await?)
    }

    /// The audio with the ads. A player has to send the token as a bearer token.
    pub fn original_url(&self, key: EpisodeKey) -> String {
        self.client.original_url(&key.slug, &key.episode_id)
    }

    /// Has the server fetch an episode and cut its ads.
    pub async fn process(&self, key: EpisodeKey) -> Result<()> {
        Ok(self.client.process(&key.slug, &key.episode_id).await?)
    }

    pub async fn cancel(&self, key: EpisodeKey) -> Result<()> {
        Ok(self.client.cancel(&key.slug, &key.episode_id).await?)
    }

    pub async fn redo(&self, key: EpisodeKey, how: Redo) -> Result<()> {
        Ok(self.client.redo(&key.into(), how.into()).await?)
    }

    /// Has the server make a finished episode equally loud all through. Call
    /// [`Self::settle_evening`] now and then until it is done.
    pub async fn even_out(&self, key: EpisodeKey) -> Result<()> {
        Ok(core::even_out(&self.client, &self.store, &key.into()).await?)
    }

    /// Those that are done by now. Costs nothing if none is being evened out.
    pub async fn settle_evening(&self) -> Result<Vec<Evened>> {
        let all = core::settle_evening(&self.client, &self.store).await?;
        let own = all.into_iter().map(|e| Evened {
            key: e.key.into(),
            done: e.done,
        });
        Ok(own.collect())
    }

    /// Has the server look for new episodes of one podcast, or of all.
    pub async fn check(&self, slug: Option<String>) -> Result<Checked> {
        let found = match slug {
            Some(slug) => self.client.check_feed(&slug).await?,
            None => self.client.check_feeds().await?,
        };
        Ok(found.into())
    }

    /// Puts a waiting episode before or behind all the others.
    pub async fn move_in_line(&self, key: EpisodeKey, first: bool) -> Result<()> {
        Ok(self.client.move_in_line(&key.into(), first).await?)
    }

    /// Where in the original an ad may be that was heard at `position` of the cut audio.
    pub async fn missed(&self, key: EpisodeKey, position: f64) -> Result<Cut> {
        Ok(self.client.missed(&key.into(), position).await?.into())
    }

    /// Where the ads may be that the server missed, in the episode as heard.
    pub async fn ad_spots(&self, key: EpisodeKey) -> Result<Spots> {
        let found = core::ad_spots(&self.client, &self.store, &key.into()).await?;
        Ok(found.into())
    }

    /// The first guess for an ad that is heard at `at`.
    pub fn guess_ad(&self, spots: Spots, at: f64, length: f64) -> Spot {
        core::Spots::from(spots).guess(at, length).into()
    }

    /// Tells the server of ads that it missed, and has it cut the episode again. Returns why it could
    /// not be cut, if so. The ads are noted then.
    pub async fn mark_ads(
        &self,
        key: EpisodeKey,
        ads: Vec<Spot>,
        length: f64,
    ) -> Result<Option<String>> {
        let ads: Vec<_> = ads.into_iter().map(Into::into).collect();
        let problem = self.client.mark_ads(&key.into(), &ads, length).await?;
        Ok(problem.map(|e| e.to_string()))
    }

    /// Waits until the server has cut an episode again that was `length` seconds long, and tells how
    /// long it is now.
    pub async fn wait_until_cut(&self, key: EpisodeKey, length: f64) -> Result<f64> {
        Ok(core::wait_until_cut(&self.client, &key.into(), length).await?)
    }

    /// Moves the saved position to the same words after these ads were cut.
    pub fn move_after_cut(
        &self,
        key: EpisodeKey,
        ads: Vec<Spot>,
        before: f64,
        after: f64,
    ) -> Result<()> {
        let ads: Vec<_> = ads.into_iter().map(Into::into).collect();
        let lengths = (before, after);
        self.store
            .move_after_cut(self.client.address(), &key.into(), &ads, lengths)?;
        Ok(())
    }

    /// Tells the server of an ad that it missed.
    pub async fn mark_ad(
        &self,
        key: EpisodeKey,
        start: f64,
        end: f64,
        sponsor: String,
    ) -> Result<()> {
        let ends = (start, end);
        Ok(self.client.mark_ad(&key.into(), ends, &sponsor).await?)
    }

    /// With `in_order`, all that waits is there in the order it is taken, which asks more of the
    /// server.
    pub async fn status(&self, in_order: bool) -> Result<ServerStatus> {
        let s = if in_order {
            self.client.status_in_order().await?
        } else {
            self.client.status().await?
        };
        let facts = s.facts().into_iter().map(Into::into).collect();
        let running = s.jobs.iter().map(|j| ServerJob {
            steps: j.steps().into_iter().map(Into::into).collect(),
            ..ServerJob::from(j.clone())
        });
        let waiting = s.queued_episodes.iter().map(|j| ServerJob {
            place: s.place(&j.key()),
            ..ServerJob::from(j.clone())
        });
        Ok(ServerStatus {
            facts,
            running: running.collect(),
            waiting: waiting.collect(),
        })
    }

    /// Whether the server holds back new jobs.
    pub async fn paused(&self) -> Result<bool> {
        Ok(self.client.admission().await?.paused)
    }

    pub async fn set_paused(&self, paused: bool) -> Result<bool> {
        Ok(self.client.set_paused(paused).await?.paused)
    }

    pub async fn search(&self, text: String) -> Result<Vec<Show>> {
        let found = self.client.search(&text).await?;
        Ok(found.into_iter().map(Into::into).collect())
    }

    /// The most popular podcasts of a country (`us`), from Apple's public directory.
    pub async fn charts(&self, country: String, genre: Option<u32>) -> Result<Vec<Show>> {
        let found = self.directory.top(&country, genre).await?;
        Ok(found.into_iter().map(Into::into).collect())
    }

    /// Podcasts like the ones that are followed. Empty if none could be found.
    pub async fn suggestions(&self, country: String, count: u32) -> Result<Vec<Suggestion>> {
        let feeds = lock(&self.feeds).clone();
        let heard = self.store.history(self.client.address())?;
        let mut recent: Vec<String> = heard.into_iter().map(|h| h.key.slug).collect();
        recent.dedup();
        let (client, directory) = (&self.client, &self.directory);
        let (count, day) = (count as usize, core::today());
        let found = core::suggest(client, directory, &feeds, &recent, &country, count, day).await;
        let out = found.into_iter().map(|s| Suggestion {
            slug: s.slug,
            genre: s.genre,
            shows: s.shows.into_iter().map(Into::into).collect(),
        });
        Ok(out.collect())
    }

    /// A look at a podcast before it is added, from its publisher.
    pub async fn preview(&self, feed_url: String) -> Result<Preview> {
        Ok(self.directory.preview(&feed_url).await?.into())
    }

    /// Has the MinusPod server follow a podcast.
    pub async fn add_feed(&self, feed_url: String) -> Result<()> {
        self.client.add_feed(&feed_url, Default::default()).await?;
        Ok(self.store.podcasts_changed(self.client.address())?)
    }

    /// What a YouTube link leads to, or None if YouTube is off on the server.
    pub async fn look_at_video(&self, link: String) -> Result<Option<Video>> {
        Ok(self.client.look_at_video(&link).await?.map(Into::into))
    }

    /// Has the server make an episode of a video. None if YouTube is off there.
    pub async fn save_video(&self, link: String) -> Result<Option<SavedVideo>> {
        let saved = self.client.save_video(&link).await?;
        if saved.as_ref().is_some_and(|s| s.new_podcast) {
            self.store.podcasts_changed(self.client.address())?;
        }
        Ok(saved.map(|s| SavedVideo {
            key: s.key.into(),
            title: s.episode.title,
            duration: s.episode.original_duration,
            is_new: s.new,
        }))
    }

    /// Has the server follow a YouTube channel or playlist, and says which podcast it became.
    pub async fn follow_videos(&self, of: Video) -> Result<String> {
        let slug = self
            .client
            .follow_videos(&of.into(), Default::default())
            .await?;
        self.store.podcasts_changed(self.client.address())?;
        Ok(slug)
    }

    pub async fn allow_videos(&self) -> Result<()> {
        Ok(self.client.allow_videos().await?)
    }

    /// Has the server drop a podcast with all its episodes. Copies on the phone stay.
    pub async fn remove_feed(&self, slug: String) -> Result<()> {
        match self.client.remove_feed(&slug).await {
            // Somebody else was faster.
            Ok(()) | Err(core::Error::NotFound(_)) => {}
            Err(e) => return Err(e.into()),
        }
        self.store.podcasts_changed(self.client.address())?;
        let kept = self.store.downloads(self.client.address())?;
        self.change_up_next(|list| {
            list.retain(|k| k.slug != slug || kept.iter().any(|d| d.key == *k));
        })
    }

    /// All podcasts as an OPML file, which other podcast apps can read.
    pub async fn export_opml(&self) -> Result<Vec<u8>> {
        Ok(self.client.export_opml().await?)
    }

    pub async fn import_opml(&self, file: Vec<u8>) -> Result<ImportReport> {
        let r = self.client.import_opml(&file).await?;
        Ok(ImportReport {
            imported: r.imported,
            skipped: r.skipped,
            failed: r.failed,
        })
    }

    /// Where the player streams an episode that is not on the phone. A server needs the API token.
    /// A publisher's address can hold a personal key, so never show or log it.
    pub fn stream_url(&self, key: EpisodeKey) -> String {
        self.client.stream_url(&key.slug, &key.episode_id)
    }

    /// Saves the ad-free audio on the phone. Cancelling the call removes the unfinished file.
    pub async fn download(
        &self,
        episode: Listed,
        progress: Arc<dyn DownloadProgress>,
    ) -> Result<Download> {
        let key = core::EpisodeKey::from(episode.key.clone());
        self.remember(&episode)?;
        let server = self.client.address();
        let path = core::download_path(&self.episodes, server, &key);
        // Kotlin does not need to hear of every packet.
        let mut told = 0;
        let hear = |bytes: u64, total: Option<u64>| {
            if bytes == 0 || bytes - told >= 256 * 1024 || Some(bytes) == total {
                told = bytes;
                progress.at(bytes, total.unwrap_or(0));
            }
        };
        let bytes = self
            .client
            .download(&key.slug, &key.episode_id, &path, hear)
            .await?;
        let download = core::Download {
            key,
            title: episode.title,
            podcast: episode.podcast,
            path,
            bytes,
        };
        self.store.add(server, &download)?;
        // To find the place in it again after the server has cut the episode once more.
        core::look_at_version(&self.client, &self.store, &download.key, Some(bytes)).await;
        Ok(download.into())
    }

    pub async fn delete(
        &self,
        keys: Vec<EpisodeKey>,
        from_phone: bool,
        from_server: bool,
    ) -> Result<DeleteReport> {
        let downloads = self.store.downloads(self.client.address())?;
        let targets: Vec<_> = keys
            .into_iter()
            .map(|k| {
                let key = core::EpisodeKey::from(k);
                let download = downloads.iter().find(|d| d.key == key).cloned();
                core::DeleteTarget { key, download }
            })
            .collect();
        let report =
            core::delete(&self.client, &self.store, &targets, from_phone, from_server).await;
        let server = self.client.address();
        for key in &report.deleted {
            // New releases leaves them out from now on.
            self.store.set_deleted(server, key, from_server)?;
        }
        if from_server {
            // What is on neither side cannot be played any more.
            let kept = self.store.downloads(server)?;
            let gone = |k: &core::EpisodeKey| {
                report.deleted.contains(k) && !kept.iter().any(|d| d.key == *k)
            };
            self.change_up_next(|list| list.retain(|k| !gone(k)))?;
        }
        Ok(report.into())
    }

    pub fn lists(&self) -> Result<Lists> {
        let server = self.client.address();
        let known = self.store.known(server)?;
        let named = |key: core::EpisodeKey| match known.get(&key) {
            Some(k) => Listed {
                key: key.into(),
                title: k.title.clone(),
                podcast: k.podcast.clone(),
                duration: k.duration,
            },
            None => Listed {
                podcast: self.podcast_name(&key.slug),
                key: key.into(),
                title: String::new(),
                duration: None,
            },
        };
        let listed = |keys: Vec<_>| keys.into_iter().map(named).collect();
        let archived = self.store.marked(server, core::Mark::Archived)?.into_iter();
        let bookmarks = self.store.bookmarks(server)?.into_iter();
        let downloads = self.store.downloads(server)?.into_iter();
        let listened = self.store.listened(server)?.into_iter();
        Ok(Lists {
            up_next: listed(self.store.up_next(server)?),
            in_progress: listed(self.store.unfinished(server)?),
            downloads: downloads.map(Into::into).collect(),
            starred: listed(self.store.marked(server, core::Mark::Starred)?),
            archived: archived.map(Into::into).collect(),
            bookmarks: bookmarks
                .map(|b| Bookmark {
                    id: b.id,
                    episode: named(b.key),
                    position: b.position,
                    title: b.title,
                })
                .collect(),
            listened: listened.map(|(k, l)| (k.into(), l.into())).collect(),
            unplayed: self
                .store
                .unplayed(server)?
                .into_iter()
                .map(|(slug, (count, newest))| (slug, Unplayed { count, newest }))
                .collect(),
            folders: self.store.settings(server, "folder")?,
            podcasts: self.store.settings(server, "podcast")?,
            chosen_chapters: self.store.settings(server, "chapters")?,
            skipped_chapters: self.store.all_skipped_chapters(server)?,
        })
    }

    /// The seconds that were cut out of each episode. Not all lists of the server say so.
    pub fn time_cut(&self) -> Result<std::collections::HashMap<EpisodeKey, f64>> {
        let all = self.store.cuts(self.client.address())?;
        Ok(all.into_iter().map(|(k, cut)| (k.into(), cut)).collect())
    }

    /// Puts an episode at the start or the end of Up next.
    pub fn queue(&self, episode: Listed, first: bool) -> Result<()> {
        self.remember(&episode)?;
        let key = core::EpisodeKey::from(episode.key);
        self.change_up_next(|list| {
            list.retain(|k| *k != key);
            let at = if first { 0 } else { list.len() };
            list.insert(at, key);
        })
    }

    pub fn unqueue(&self, key: EpisodeKey) -> Result<()> {
        let key = core::EpisodeKey::from(key);
        self.change_up_next(|list| list.retain(|k| *k != key))
    }

    /// Moves an episode to another place in Up next.
    pub fn move_in_queue(&self, key: EpisodeKey, to: u32) -> Result<()> {
        let key = core::EpisodeKey::from(key);
        self.change_up_next(|list| {
            if let Some(from) = list.iter().position(|k| *k == key) {
                let key = list.remove(from);
                list.insert((to as usize).min(list.len()), key);
            }
        })
    }

    pub fn clear_queue(&self) -> Result<()> {
        self.change_up_next(Vec::clear)
    }

    /// Brings back what was cleared. What was added since comes after it.
    pub fn restore_queue(&self, cleared: Vec<EpisodeKey>) -> Result<()> {
        let cleared: Vec<_> = cleared.into_iter().map(Into::into).collect();
        self.change_up_next(|list| core::put_back(list, &cleared))
    }

    /// Saves how far the listener is. Returns false for moves of less than a second, which are
    /// no progress and are not saved.
    pub fn save_position(&self, episode: Listed, position: f64, duration: f64) -> Result<bool> {
        self.remember(&episode)?;
        let key = core::EpisodeKey::from(episode.key);
        let server = self.client.address();
        let old = self.store.listened(server)?.get(&key).copied();
        let old = old.unwrap_or_default();
        if !old.finished && (old.position - position).abs() < 1.0 {
            return Ok(false);
        }
        let now = core::Listened {
            position,
            duration,
            finished: false,
        };
        self.store.save_listened(server, &key, now)?;
        Ok(true)
    }

    /// Marks an episode as played, which also takes it out of Up next, or as not started.
    pub fn set_played(&self, episode: Listed, played: bool) -> Result<()> {
        self.remember(&episode)?;
        let key = core::EpisodeKey::from(episode.key);
        let server = self.client.address();
        let known = self.store.listened(server)?.get(&key).map(|l| l.duration);
        let listened = core::Listened {
            position: 0.0,
            duration: known.or(episode.duration).unwrap_or(0.0),
            finished: played,
        };
        self.store.save_listened(server, &key, listened)?;
        if played {
            self.change_up_next(|list| list.retain(|k| *k != key))?;
        }
        Ok(())
    }

    pub fn set_starred(&self, episode: Listed, on: bool) -> Result<()> {
        self.set_mark(&episode, core::Mark::Starred, on)
    }

    /// Archived episodes are left out of New releases.
    pub fn set_archived(&self, episode: Listed, on: bool) -> Result<()> {
        self.set_mark(&episode, core::Mark::Archived, on)
    }

    /// `title` says what the bookmark is about, for example the words being said.
    /// `length` is that of the audio it is made in, and `early` the preview if it is one.
    pub fn add_bookmark(
        &self,
        episode: Listed,
        at: f64,
        title: String,
        length: f64,
        early: Option<Arc<Early>>,
    ) -> Result<()> {
        self.remember(&episode)?;
        let title: String = title.chars().take(120).collect();
        let key = episode.key.into();
        let server = self.client.address();
        let cuts = early.map(|e| e.inner.cuts());
        let sound = cuts
            .as_deref()
            .map_or(core::Sound::Long(length), core::Sound::Preview);
        let title = title.trim();
        Ok(self.store.add_bookmark(server, &key, at, title, sound)?)
    }

    pub fn remove_bookmark(&self, id: i64) -> Result<()> {
        Ok(self.store.remove_bookmark(id)?)
    }

    /// Sets the separate sync service. A blank address means that MinusPod is asked itself.
    pub fn use_sync_service(&self, address: String, token: String) -> Result<()> {
        *lock(&self.sync_service) = if address.trim().is_empty() {
            None
        } else {
            Some(Client::new(&address, Token::new(&token))?)
        };
        Ok(())
    }

    /// Exchanges listening progress with the other devices. Returns the episodes that changed
    /// here, or None if nothing did. An empty list means that only Up next
    /// or the statistics changed.
    pub async fn sync(&self) -> Result<Option<Vec<EpisodeKey>>> {
        let service = lock(&self.sync_service).clone();
        let with = service.as_ref().unwrap_or(&self.client);
        let changed = core::sync(with, &self.store, self.client.address()).await?;
        Ok(changed.map(|keys| keys.into_iter().map(Into::into).collect()))
    }

    /// The episode that was started last, here or on another device.
    pub fn playing(&self) -> Result<Option<Listed>> {
        let server = self.client.address();
        let Some(key) = self.store.playing(server)? else {
            return Ok(None);
        };
        let known = self.store.known(server)?.remove(&key);
        Ok(known.map(|k| Listed {
            key: key.into(),
            title: k.title,
            podcast: k.podcast,
            duration: k.duration,
        }))
    }

    /// Tells the other devices what plays here. Returns whether that is news.
    pub fn set_playing(&self, episode: Listed) -> Result<bool> {
        self.remember(&episode)?;
        let key = episode.key.into();
        Ok(self.store.set_playing(self.client.address(), &key)?)
    }

    /// Another value means that a device has added or removed a podcast.
    pub fn podcasts_version(&self) -> Result<Option<String>> {
        Ok(self.store.podcasts_version(self.client.address())?)
    }

    /// How many podcasts stay on this phone, because their address seems to hold a personal key.
    pub fn held_back(&self) -> Result<u32> {
        Ok(self.store.held_back(self.client.address())?)
    }

    /// Shares those with the other devices too.
    pub fn share_held_back(&self) -> Result<()> {
        Ok(self.store.share_held_back(self.client.address())?)
    }

    pub fn has_unsynced(&self) -> Result<bool> {
        Ok(self.store.has_unsynced(self.client.address())?)
    }

    // Search

    /// Searches what the phone knows, which takes no time and no connection.
    pub fn find_here(&self, words: String) -> Result<Found> {
        let feeds = lock(&self.feeds).clone();
        let found = self.store.find(self.client.address(), &words, &feeds)?;
        Ok(self.found(found))
    }

    /// Has the server search its podcasts, episodes and transcripts. Nothing is found on an older
    /// server that cannot do this.
    pub async fn find_on_server(&self, words: String) -> Result<Found> {
        let mut found = match self.client.find(&words).await {
            Err(core::Error::NotFound(_)) => core::Found::default(),
            other => other?,
        };
        self.store
            .complete(self.client.address(), &mut found.episodes)?;
        Ok(self.found(found))
    }

    /// What was searched for lately.
    pub fn searches(&self) -> Result<Vec<String>> {
        Ok(self.store.searches()?)
    }

    pub fn add_search(&self, words: String) -> Result<()> {
        Ok(self.store.add_search(&words)?)
    }

    pub fn clear_searches(&self) -> Result<()> {
        Ok(self.store.clear_searches()?)
    }

    // Playlists

    /// Reads which episodes there are, for the playlists and the search. False if the server wants
    /// a break before the rest.
    pub async fn refresh_index(&self) -> Result<bool> {
        let feeds = self.client.feeds().await?;
        Ok(core::refresh_catalog(&self.client, &self.store, &feeds).await?)
    }

    pub fn playlists(&self) -> Result<Vec<CountedPlaylist>> {
        let server = self.client.address();
        let all = self.store.playlists(server)?.into_iter().map(|p| {
            Ok(CountedPlaylist {
                episodes: self.store.playlist_count(server, &p)?,
                playlist: p.into(),
            })
        });
        all.collect()
    }

    pub fn playlist_episodes(&self, id: i64) -> Result<Vec<Episode>> {
        let server = self.client.address();
        let mut all = self.store.playlists(server)?.into_iter();
        let Some(p) = all.find(|p| p.id == id) else {
            return Ok(Vec::new());
        };
        Ok(self.named(&self.store.playlist_episodes(server, &p)?, ""))
    }

    /// Returns the playlist's id, which is new if it was 0.
    pub fn save_playlist(&self, playlist: Playlist) -> Result<i64> {
        let server = self.client.address();
        Ok(self.store.save_playlist(server, &playlist.into())?)
    }

    /// Deletes a playlist, or brings it back.
    pub fn delete_playlist(&self, id: i64, deleted: bool) -> Result<()> {
        Ok(self.store.delete_playlist(id, deleted)?)
    }

    pub fn order_playlists(&self, ids: Vec<i64>) -> Result<()> {
        Ok(self.store.order_playlists(&ids)?)
    }

    /// Adds episodes to a playlist that is filled by hand, or takes them out. Returns how many
    /// that changed.
    pub fn change_playlist(&self, id: i64, episodes: Vec<Listed>, add: bool) -> Result<u32> {
        for e in &episodes {
            self.remember(e)?;
        }
        let keys: Vec<_> = episodes.into_iter().map(|e| e.key.into()).collect();
        Ok(self.store.change_playlist(id, &keys, add)? as u32)
    }

    pub fn order_playlist(&self, id: i64, keys: Vec<EpisodeKey>) -> Result<()> {
        let keys: Vec<_> = keys.into_iter().map(Into::into).collect();
        Ok(self.store.order_playlist(id, &keys)?)
    }

    /// The episodes that the playlists want to have on the phone.
    pub fn wanted_downloads(&self) -> Result<Vec<Listed>> {
        let server = self.client.address();
        let here = self.store.downloads(server)?;
        // Deleting an episode archives it, and then it must not come back.
        let archived = self.store.marked(server, core::Mark::Archived)?;
        let mut wanted: Vec<Listed> = Vec::new();
        for p in self.store.playlists(server)? {
            if p.auto_download == 0 {
                continue;
            }
            let episodes = self.store.playlist_episodes(server, &p)?;
            for key in core::wanted_downloads(&p, &episodes, &here) {
                let e = episodes.iter().find(|e| e.key("") == key);
                let known = wanted.iter().any(|w| w.key == key.clone().into());
                if let (Some(e), false) = (e, known || archived.contains(&key)) {
                    wanted.push(self.listed(e));
                }
            }
        }
        Ok(wanted)
    }

    // Statistics and history

    /// Counts `real` seconds of listening, in which `content` seconds of the episode went by.
    /// Of those, `trimmed` were silence that was left out.
    pub fn add_heard(&self, episode: Listed, real: f64, content: f64, trimmed: f64) -> Result<()> {
        self.remember(&episode)?;
        let server = self.client.address();
        Ok(self
            .store
            .add_heard(server, &episode.key.into(), real, content, trimmed)?)
    }

    pub fn add_skipped(&self, key: EpisodeKey, seconds: f64) -> Result<()> {
        let server = self.client.address();
        Ok(self.store.add_skipped(server, &key.into(), seconds)?)
    }

    pub fn stats(&self) -> Result<Stats> {
        let s = self.store.stats(self.client.address())?;
        let days = s.days.into_iter().map(|d| HeardDay {
            day: d.day,
            listened: d.listened,
        });
        let podcasts = s.podcasts.into_iter().map(|p| MostHeard {
            podcast: self.podcast_name(&p.slug),
            slug: p.slug,
            listened: p.listened,
        });
        Ok(Stats {
            days: days.collect(),
            podcasts: podcasts.collect(),
            listened: s.listened,
            faster: s.faster,
            trimmed: s.trimmed,
            skipped: s.skipped,
            ads: s.ads,
            finished: s.finished,
            devices: s.devices,
        })
    }

    /// The latest first.
    pub fn history(&self) -> Result<Vec<Heard>> {
        let server = self.client.address();
        let known = self.store.known(server)?;
        let all = self.store.history(server)?.into_iter().map(|h| {
            let k = known.get(&h.key);
            Heard {
                episode: Listed {
                    title: k.map(|k| k.title.clone()).unwrap_or_default(),
                    podcast: match k {
                        Some(k) => k.podcast.clone(),
                        None => self.podcast_name(&h.key.slug),
                    },
                    duration: k.and_then(|k| k.duration),
                    key: h.key.into(),
                },
                day: h.day,
            }
        });
        Ok(all.collect())
    }

    pub fn clear_history(&self) -> Result<()> {
        Ok(self.store.clear_history(self.client.address())?)
    }

    // What the settings ask for

    /// How many seconds to go back when an episode goes on after a break.
    pub fn rewind_after_break(&self, key: EpisodeKey) -> Result<f64> {
        let idle = self.store.idle(self.client.address(), &key.into())?;
        Ok(core::rewind_after(idle.unwrap_or(0.0)))
    }

    /// Archives what was played at least so many hours ago, or nothing without a number. `own` has
    /// the podcasts for which something else is set.
    pub fn archive_played(
        &self,
        after_hours: Option<u32>,
        starred: bool,
        own: HashMap<String, Option<u32>>,
    ) -> Result<()> {
        let server = self.client.address();
        if let Some(hours) = after_hours {
            let others = |slug: &str| !own.contains_key(slug);
            self.store
                .archive_played_in(server, hours, starred, others)?;
        }
        for (slug, hours) in &own {
            if let Some(hours) = *hours {
                self.store
                    .archive_played_in(server, hours, starred, |s| s == slug)?;
            }
        }
        Ok(())
    }

    /// Deletes files from the phone to make room. Unlike `delete`, it does not archive the episodes.
    pub async fn forget_downloads(&self, keys: Vec<EpisodeKey>) -> Result<()> {
        let keys: Vec<_> = keys.into_iter().map(core::EpisodeKey::from).collect();
        let mut targets = Vec::new();
        for d in self.store.downloads(self.client.address())? {
            if keys.contains(&d.key) {
                targets.push(core::DeleteTarget {
                    key: d.key.clone(),
                    download: Some(d),
                });
            }
        }
        core::delete(&self.client, &self.store, &targets, true, false).await;
        Ok(())
    }

    /// Copies one of the listener's own audio files into the app.
    pub fn add_file(&self, path: String, title: String) -> Result<Download> {
        let server = self.client.address();
        let from = Path::new(&path);
        let file = self.store.add_file(server, &self.episodes, from, &title)?;
        Ok(file.into())
    }
}

impl Server {
    fn feed(&self, slug: &str) -> Result<core::Feed> {
        let feeds = lock(&self.feeds);
        let feed = feeds.iter().find(|f| f.slug == slug).cloned();
        feed.ok_or_else(|| SubCastError::Other {
            reason: "The podcasts are not loaded yet.".into(),
        })
    }

    fn podcast_name(&self, slug: &str) -> String {
        let feeds = lock(&self.feeds);
        let feed = feeds.iter().find(|f| f.slug == slug);
        feed.map_or(slug, core::Feed::name).to_owned()
    }

    fn allows_early(&self, slug: &str, e: &core::Episode) -> bool {
        let rules = *lock(&self.early_rules);
        let allowed = lock(&self.feeds)
            .iter()
            .any(|f| f.slug == slug && rules.allow(f));
        let early = allowed && !e.is_ready() && !e.is_busy();
        let key = e.key(slug);
        let mut known = lock(&self.early);
        // One that is being made can still be played again, until it is ready.
        if early {
            known.insert(key);
        } else if e.is_ready() {
            known.remove(&key);
        }
        early
    }

    fn named(&self, episodes: &[core::Episode], feed: &str) -> Vec<Episode> {
        let named = episodes.iter().map(|e| {
            let slug = e.feed_slug.as_deref().unwrap_or(feed);
            let early = self.allows_early(slug, e);
            Episode::new(e, feed, self.podcast_name(slug), early)
        });
        named.collect()
    }

    fn listed(&self, e: &core::Episode) -> Listed {
        let key = e.key("");
        Listed {
            title: e.title.clone(),
            podcast: self.podcast_name(&key.slug),
            duration: e.duration(),
            key: key.into(),
        }
    }

    fn found(&self, found: core::Found) -> Found {
        let spoken = found.spoken.into_iter().map(|s| Spoken {
            episode: Listed {
                title: s.title,
                podcast: self.podcast_name(&s.key.slug),
                duration: None,
                key: s.key.into(),
            },
            words: s.words,
        });
        Found {
            podcasts: found.podcasts,
            episodes: self.named(&found.episodes, ""),
            spoken: spoken.collect(),
        }
    }

    fn saved_details(&self, key: &core::EpisodeKey) -> Result<Option<Details>> {
        let saved = self.store.details(self.client.address(), key)?;
        Ok(saved.map(Into::into))
    }

    /// Keeps the title, so that the episode can be listed without the server.
    fn remember(&self, e: &Listed) -> Result<()> {
        if e.title.is_empty() {
            return Ok(());
        }
        let info = core::EpisodeInfo {
            key: e.key.clone().into(),
            title: e.title.clone(),
            podcast: e.podcast.clone(),
            duration: e.duration,
        };
        Ok(self.store.save_known(self.client.address(), &info)?)
    }

    fn set_mark(&self, episode: &Listed, mark: core::Mark, on: bool) -> Result<()> {
        self.remember(episode)?;
        let key = episode.key.clone().into();
        Ok(self.store.set_mark(self.client.address(), &key, mark, on)?)
    }

    fn change_up_next(&self, change: impl FnOnce(&mut Vec<core::EpisodeKey>)) -> Result<()> {
        let server = self.client.address();
        let before = self.store.up_next(server)?;
        let mut list = before.clone();
        change(&mut list);
        if list != before {
            self.store.save_up_next(server, &list)?;
        }
        Ok(())
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
