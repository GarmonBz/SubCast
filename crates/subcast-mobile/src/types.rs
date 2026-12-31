//! The core's data in types that Kotlin can hold.

use minuspod_core as core;

#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct EpisodeKey {
    pub slug: String,
    pub episode_id: String,
}

impl From<core::EpisodeKey> for EpisodeKey {
    fn from(k: core::EpisodeKey) -> Self {
        Self {
            slug: k.slug,
            episode_id: k.episode_id,
        }
    }
}

impl From<EpisodeKey> for core::EpisodeKey {
    fn from(k: EpisodeKey) -> Self {
        Self {
            slug: k.slug,
            episode_id: k.episode_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Feed {
    pub slug: String,
    pub name: String,
    pub author: String,
    pub episode_count: u64,
    pub processed_count: u64,
    pub has_artwork: bool,
    /// When the newest episode came out, in ISO 8601.
    pub latest: Option<String>,
    /// The publisher's feed. It can hold a private key, so never show or log it.
    pub source_url: String,
    pub problem: Option<String>,
}

impl From<&core::Feed> for Feed {
    fn from(f: &core::Feed) -> Self {
        Self {
            slug: f.slug.clone(),
            name: f.name().to_owned(),
            author: f.author.clone().unwrap_or_default(),
            episode_count: f.episode_count,
            processed_count: f.processed_count,
            has_artwork: f.has_artwork,
            latest: f.last_episode_date.clone(),
            source_url: f.source_url.clone(),
            problem: f.last_refresh_error.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum EpisodeState {
    /// The server has no ad-free audio, but can make it.
    NotProcessed,
    Queued,
    Processing,
    Ready,
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Episode {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    /// ISO 8601.
    pub published: Option<String>,
    pub duration: Option<f64>,
    pub ads_removed: u32,
    /// Seconds of ads that were cut.
    pub time_saved: f64,
    /// The server had ad-free audio once and it was deleted.
    pub audio_removed: bool,
    pub has_artwork: bool,
    pub state: EpisodeState,
    /// The server lets people hear it before it is processed.
    pub early: bool,
}

impl Episode {
    pub(crate) fn new(e: &core::Episode, feed: &str, podcast: String, early: bool) -> Self {
        let state = match e.job_state {
            core::JobState::Queued => EpisodeState::Queued,
            _ if e.is_busy() => EpisodeState::Processing,
            _ if e.is_ready() => EpisodeState::Ready,
            _ if e.has_failed() => EpisodeState::Failed {
                reason: e.error.clone().unwrap_or_default(),
            },
            _ => EpisodeState::NotProcessed,
        };
        Self {
            key: e.key(feed).into(),
            title: e.title.clone(),
            podcast,
            published: e.published.clone(),
            duration: e.duration(),
            ads_removed: e.ads_removed,
            time_saved: e.time_saved,
            audio_removed: e.audio_removed,
            has_artwork: e.artwork_thumb_url.is_some(),
            state,
            early,
        }
    }
}

/// How far the server is with an episode that is played before its time.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EarlyState {
    /// Seconds that can be played.
    pub ready: f64,
    /// About how long it will be. None while nobody knows.
    pub length: Option<f64>,
    pub ads: u32,
    /// All of it is there.
    pub complete: bool,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EpisodePage {
    pub episodes: Vec<Episode>,
    pub total: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Sort {
    Newest,
    Oldest,
    TitleAz,
    TitleZa,
}

impl From<Sort> for core::Sort {
    fn from(s: Sort) -> Self {
        match s {
            Sort::Newest => Self::Newest,
            Sort::Oldest => Self::Oldest,
            Sort::TitleAz => Self::TitleAz,
            Sort::TitleZa => Self::TitleZa,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Person {
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Link {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Chapter {
    pub start: f64,
    pub title: String,
    /// Empty if it has no picture.
    pub image: String,
}

/// Some words that are said together.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Words {
    pub start: f64,
    pub text: String,
}

/// A paragraph of the transcript.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Passage {
    pub words: Vec<Words>,
}

impl From<core::Passage> for Passage {
    fn from(p: core::Passage) -> Self {
        let words = p.0.into_iter().map(|s| Words {
            start: s.start,
            text: s.text.trim().to_owned(),
        });
        Self {
            words: words.collect(),
        }
    }
}

/// A place in an episode that the listener wants to find again.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Bookmark {
    pub id: i64,
    pub episode: Listed,
    pub position: f64,
    pub title: String,
}

/// What an import of podcasts did.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ImportReport {
    pub imported: u32,
    pub skipped: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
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
    pub kind: String,
    pub people: Vec<Person>,
    pub funding: Vec<Link>,
    pub chapters: Vec<Chapter>,
    pub transcript: String,
    /// The transcript with its times, to read along. Empty if the server has no times.
    pub passages: Vec<Passage>,
    pub processed_at: Option<String>,
    pub file_size: Option<u64>,
    /// How the server checks a podcast, or how it went over an episode.
    pub server: Vec<Fact>,
    /// The times the server went over an episode, the last one first.
    pub runs: Vec<Run>,
    /// What the server took for ads.
    pub found: Vec<FoundAd>,
    /// Whether the words before the cuts can be asked for.
    pub has_original_words: bool,
    /// How many ads began in each part of an episode.
    pub ad_places: Vec<u32>,
    pub other: Vec<Link>,
}

/// One time that the server went over an episode.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Run {
    pub number: u32,
    /// Several runs can have the same number. Older servers do not give this.
    pub id: Option<u64>,
    pub title: String,
    pub failed: bool,
    pub facts: Vec<Fact>,
    pub has_log: bool,
}

impl From<core::Run> for Run {
    fn from(r: core::Run) -> Self {
        Self {
            number: r.number,
            id: r.id,
            title: r.title,
            failed: r.failed,
            facts: r.facts.into_iter().map(Into::into).collect(),
            has_log: r.has_log,
        }
    }
}

/// Something in the original that the server took for an ad. Times are in seconds.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FoundAd {
    pub start: f64,
    pub end: f64,
    /// What became of it.
    pub fate: String,
    pub cut: bool,
    pub text: String,
}

impl From<core::FoundAd> for FoundAd {
    fn from(f: core::FoundAd) -> Self {
        Self {
            start: f.start,
            end: f.end,
            fate: f.fate,
            cut: f.cut,
            text: f.text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RunLog {
    pub lines: Vec<LogLine>,
    /// The server left out a part because it got too long.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LogLine {
    pub time: String,
    pub text: String,
    /// A warning or an error.
    pub problem: bool,
}

impl From<core::RunLog> for RunLog {
    fn from(log: core::RunLog) -> Self {
        let lines = log.lines.into_iter().map(|l| LogLine {
            problem: l.is_problem(),
            time: l.time,
            text: l.text,
        });
        Self {
            lines: lines.collect(),
            truncated: log.truncated,
        }
    }
}

impl From<core::Details> for Details {
    fn from(d: core::Details) -> Self {
        let link = |title, url| Link { title, url };
        Self {
            description: d.notes(),
            author: d.author,
            link: d.link,
            categories: d.categories,
            language: d.language,
            copyright: d.copyright,
            explicit: d.explicit,
            season: d.season,
            number: d.number,
            kind: d.kind,
            people: d
                .people
                .into_iter()
                .map(|p| Person {
                    name: p.name,
                    role: p.role,
                })
                .collect(),
            funding: d
                .funding
                .into_iter()
                .map(|l| link(l.title, l.url))
                .collect(),
            chapters: d
                .chapters
                .into_iter()
                .map(|c| Chapter {
                    start: c.start_time,
                    title: c.title,
                    image: c.image,
                })
                .collect(),
            passages: core::passages(&d.segments)
                .into_iter()
                .map(Into::into)
                .collect(),
            transcript: d.transcript,
            processed_at: d.processed_at,
            file_size: d.file_size,
            server: d.server.into_iter().map(Into::into).collect(),
            runs: d.runs.into_iter().map(Into::into).collect(),
            found: d.found.into_iter().map(Into::into).collect(),
            has_original_words: d.has_original_words,
            ad_places: d.ad_places,
            other: d.other.into_iter().map(|(k, v)| link(k, v)).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EpisodeDetails {
    /// None when the server did not answer and `details` are those saved earlier.
    pub episode: Option<Episode>,
    pub details: Details,
}

/// What a YouTube link leads to.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Video {
    pub kind: VideoKind,
    pub id: String,
    pub link: String,
    pub title: String,
    pub author: String,
    pub description: String,
    pub artwork_url: String,
    /// How many videos a channel or playlist has.
    pub count: Option<u64>,
    /// The podcast on the server that already follows it.
    pub added: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum VideoKind {
    Video,
    Channel,
    Playlist,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SavedVideo {
    pub key: EpisodeKey,
    pub title: String,
    pub duration: Option<f64>,
    /// False if the server had it already.
    pub is_new: bool,
}

impl From<core::VideoKind> for VideoKind {
    fn from(k: core::VideoKind) -> Self {
        match k {
            core::VideoKind::Video => Self::Video,
            core::VideoKind::Channel => Self::Channel,
            core::VideoKind::Playlist => Self::Playlist,
        }
    }
}

impl From<VideoKind> for core::VideoKind {
    fn from(k: VideoKind) -> Self {
        match k {
            VideoKind::Video => Self::Video,
            VideoKind::Channel => Self::Channel,
            VideoKind::Playlist => Self::Playlist,
        }
    }
}

impl From<core::Video> for Video {
    fn from(v: core::Video) -> Self {
        Self {
            kind: v.kind.into(),
            id: v.id,
            link: v.link,
            title: v.title,
            author: v.author,
            description: v.description,
            artwork_url: v.artwork_url,
            count: v.count,
            added: v.added,
        }
    }
}

impl From<Video> for core::Video {
    fn from(v: Video) -> Self {
        Self {
            kind: v.kind.into(),
            id: v.id,
            link: v.link,
            title: v.title,
            author: v.author,
            description: v.description,
            artwork_url: v.artwork_url,
            count: v.count,
            added: v.added,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Show {
    pub title: String,
    pub author: String,
    pub feed_url: String,
    pub description: String,
    pub category: String,
    pub artwork_url: String,
}

impl From<core::Show> for Show {
    fn from(s: core::Show) -> Self {
        Self {
            title: s.title,
            author: s.author,
            feed_url: s.feed_url,
            description: s.description,
            category: s.category,
            artwork_url: s.artwork_url,
        }
    }
}

/// A podcast that the server does not follow yet, as its publisher describes it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Preview {
    pub title: String,
    pub artwork_url: String,
    pub details: Details,
    pub episodes: Vec<PreviewEpisode>,
    /// The chart with similar podcasts.
    pub genre: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PreviewEpisode {
    pub title: String,
    pub published: Option<String>,
    /// In seconds.
    pub duration: Option<f64>,
    pub details: Details,
}

impl From<core::Preview> for Preview {
    fn from(p: core::Preview) -> Self {
        let episodes = p.episodes.iter().cloned().map(|e| PreviewEpisode {
            title: e.title,
            published: e.published,
            duration: e.details.duration,
            details: e.details.into(),
        });
        Self {
            genre: p.genre(),
            episodes: episodes.collect(),
            title: p.title,
            artwork_url: p.artwork_url,
            details: p.details.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Genre {
    pub id: u32,
    pub name: String,
    /// Red, green and blue. White text can be read on it.
    pub color: u32,
}

/// Popular podcasts of the same category as one that is followed.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Suggestion {
    /// The followed podcast.
    pub slug: String,
    pub genre: u32,
    /// Never empty.
    pub shows: Vec<Show>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ServerJob {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    /// What is done right now, briefly and in full.
    pub stage: String,
    pub stage_text: String,
    pub stage_progress: Option<String>,
    /// When it was started or queued.
    pub times: Option<String>,
    /// Why it does not start yet.
    pub held: Option<String>,
    /// 0 to 100.
    pub progress: f32,
    /// Higher ones are taken first. Null if it cannot be changed.
    pub priority: Option<i64>,
    /// All that is done to the episode, in order. Empty while it waits.
    pub steps: Vec<ServerStep>,
    /// How long the server has been at it.
    pub took: Option<String>,
    /// How long it has been waiting.
    pub waited: Option<String>,
    /// Where in the line it is. Empty while the server works on it.
    pub place: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ServerStep {
    pub name: String,
    pub done: bool,
    /// It is at work on this one.
    pub now: bool,
    /// How much of it is done, from 0 to 1, if the server tells.
    pub part: Option<f32>,
    pub text: String,
}

impl From<core::Step> for ServerStep {
    fn from(s: core::Step) -> Self {
        Self {
            name: s.name.into(),
            done: s.state == core::StepState::Done,
            now: s.state == core::StepState::Now,
            part: s.part,
            text: s.text,
        }
    }
}

impl From<core::Job> for ServerJob {
    fn from(j: core::Job) -> Self {
        Self {
            key: j.key().into(),
            stage: j.stage_name(),
            stage_text: j.stage_text(),
            stage_progress: j.stage_progress(),
            times: j.times(),
            steps: Vec::new(),
            took: j.took(),
            waited: j.waited(),
            place: String::new(),
            held: j.held,
            title: j.title,
            podcast: j.podcast_name,
            progress: j.progress,
            priority: j.priority,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct ServerStatus {
    pub running: Vec<ServerJob>,
    pub waiting: Vec<ServerJob>,
    pub facts: Vec<Fact>,
}

/// One line that the server tells, such as about its queue or an episode.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Fact {
    pub name: String,
    pub text: String,
    /// Something is wrong or waits because of it.
    pub warns: bool,
}

impl From<core::Fact> for Fact {
    fn from(f: core::Fact) -> Self {
        Self {
            name: f.name,
            text: f.text,
            warns: f.warns,
        }
    }
}

/// How to go over an episode again, from the quickest to the most thorough.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Redo {
    /// Only cuts the original again, along the ads that are known.
    Recut,
    /// Looks for ads again in the transcript that is there.
    Detect,
    /// Fetches it anew: transcript, ads and cuts.
    Again,
    /// The same, without what the server learned from earlier ads.
    Fresh,
}

impl From<Redo> for core::Redo {
    fn from(r: Redo) -> Self {
        match r {
            Redo::Recut => Self::Recut,
            Redo::Detect => Self::Detect,
            Redo::Again => Self::Again,
            Redo::Fresh => Self::Fresh,
        }
    }
}

/// An episode that the server was to even out, and is done with.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Evened {
    pub key: EpisodeKey,
    /// False if it was stopped or failed.
    pub done: bool,
}

/// What came of looking for new episodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Checked {
    pub new_episodes: u64,
    /// How many podcasts could not be read.
    pub failed: u64,
}

impl From<core::Checked> for Checked {
    fn from(c: core::Checked) -> Self {
        Self {
            new_episodes: c.new,
            failed: c.failed,
        }
    }
}

/// An episode in one of the lists that are kept on the phone.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Listed {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    pub duration: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct Listened {
    pub position: f64,
    pub duration: f64,
    pub finished: bool,
}

impl From<core::Listened> for Listened {
    fn from(l: core::Listened) -> Self {
        Self {
            position: l.position,
            duration: l.duration,
            finished: l.finished,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Download {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    pub path: String,
    pub bytes: u64,
}

impl From<core::Download> for Download {
    fn from(d: core::Download) -> Self {
        Self {
            key: d.key.into(),
            title: d.title,
            podcast: d.podcast,
            path: d.path.to_string_lossy().into_owned(),
            bytes: d.bytes,
        }
    }
}

/// Everything kept on the phone for one server.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct Lists {
    pub up_next: Vec<Listed>,
    pub in_progress: Vec<Listed>,
    pub downloads: Vec<Download>,
    pub starred: Vec<Listed>,
    pub archived: Vec<EpisodeKey>,
    pub bookmarks: Vec<Bookmark>,
    pub listened: std::collections::HashMap<EpisodeKey, Listened>,
    /// By the podcast's slug.
    pub unplayed: std::collections::HashMap<String, Unplayed>,
    /// Shared between devices, as JSON by their id.
    pub folders: std::collections::HashMap<String, String>,
    /// What is set for single podcasts on all devices, as JSON by their slug.
    pub podcasts: std::collections::HashMap<String, String>,
    /// The chapters chosen in single episodes, so that a change of them is noticed.
    pub chosen_chapters: std::collections::HashMap<String, String>,
    /// The names of the chapters that are always left out, by the podcast's slug.
    pub skipped_chapters: std::collections::HashMap<String, Vec<String>>,
}

/// Episodes that can be played and were neither finished nor archived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Unplayed {
    pub count: u32,
    /// Whether the podcast's newest episode is one of them.
    pub newest: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CutKind {
    /// Waits for a decision.
    Held,
    Removed,
    LeftIn,
}

impl From<CutKind> for core::CutKind {
    fn from(k: CutKind) -> Self {
        match k {
            CutKind::Held => Self::Held,
            CutKind::Removed => Self::Removed,
            CutKind::LeftIn => Self::LeftIn,
        }
    }
}

/// A stretch of an episode that may be an ad, in seconds of the original audio.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Cut {
    pub key: EpisodeKey,
    pub title: String,
    pub podcast: String,
    pub start: f64,
    pub end: f64,
    pub duration: Option<f64>,
    pub sponsor: String,
    /// Why the server took it for an ad.
    pub reason: String,
    /// Why it was held. Empty if it was not.
    pub held: String,
    pub confidence: Option<f64>,
    /// Whether the listener said that it is an ad.
    pub decided: Option<bool>,
    /// The server still has the original.
    pub original: bool,
    /// There is nothing to decide, because the podcast's settings leave it in.
    pub settled: bool,
    pub pattern: Option<i64>,
}

impl From<core::Cut> for Cut {
    fn from(c: core::Cut) -> Self {
        Self {
            key: c.key.into(),
            title: c.title,
            podcast: c.podcast,
            start: c.start,
            end: c.end,
            duration: c.duration,
            sponsor: c.sponsor,
            reason: c.reason,
            held: c.held,
            confidence: c.confidence,
            decided: c.decided,
            original: c.original,
            settled: c.settled,
            pattern: c.pattern,
        }
    }
}

impl From<Cut> for core::Cut {
    fn from(c: Cut) -> Self {
        Self {
            key: c.key.into(),
            title: c.title,
            podcast: c.podcast,
            start: c.start,
            end: c.end,
            duration: c.duration,
            sponsor: c.sponsor,
            reason: c.reason,
            held: c.held,
            confidence: c.confidence,
            decided: c.decided,
            original: c.original,
            settled: c.settled,
            pattern: c.pattern,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CutPage {
    pub cuts: Vec<Cut>,
    pub total: u64,
    pub waiting: u64,
    pub more: bool,
}

/// How many episodes have decisions that are not in the audio yet, and how many can be cut now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Recuts {
    pub episodes: u64,
    pub ready: u64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Said {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ListSort {
    Newest,
    Oldest,
    Shortest,
    Longest,
    /// As the listener arranged it. Only for playlists that are filled by hand.
    ByHand,
}

impl From<core::ListSort> for ListSort {
    fn from(s: core::ListSort) -> Self {
        match s {
            core::ListSort::Newest => Self::Newest,
            core::ListSort::Oldest => Self::Oldest,
            core::ListSort::Shortest => Self::Shortest,
            core::ListSort::Longest => Self::Longest,
            core::ListSort::ByHand => Self::ByHand,
        }
    }
}

impl From<ListSort> for core::ListSort {
    fn from(s: ListSort) -> Self {
        match s {
            ListSort::Newest => Self::Newest,
            ListSort::Oldest => Self::Oldest,
            ListSort::Shortest => Self::Shortest,
            ListSort::Longest => Self::Longest,
            ListSort::ByHand => Self::ByHand,
        }
    }
}

/// Which episodes a smart playlist lets in.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct Rules {
    /// Empty means all podcasts.
    pub podcasts: Vec<String>,
    /// None of the three means that the state does not matter.
    pub unplayed: bool,
    pub in_progress: bool,
    pub played: bool,
    pub released_within_hours: Option<u32>,
    pub longer_than_minutes: Option<u32>,
    pub shorter_than_minutes: Option<u32>,
    pub downloaded: Option<bool>,
    pub starred: bool,
    /// The server has removed the ads already.
    pub ready: bool,
}

impl From<core::Rules> for Rules {
    fn from(r: core::Rules) -> Self {
        Self {
            podcasts: r.podcasts,
            unplayed: r.unplayed,
            in_progress: r.in_progress,
            played: r.played,
            released_within_hours: r.released_within_hours,
            longer_than_minutes: r.longer_than_minutes,
            shorter_than_minutes: r.shorter_than_minutes,
            downloaded: r.downloaded,
            starred: r.starred,
            ready: r.ready,
        }
    }
}

impl From<Rules> for core::Rules {
    fn from(r: Rules) -> Self {
        Self {
            podcasts: r.podcasts,
            unplayed: r.unplayed,
            in_progress: r.in_progress,
            played: r.played,
            released_within_hours: r.released_within_hours,
            longer_than_minutes: r.longer_than_minutes,
            shorter_than_minutes: r.shorter_than_minutes,
            downloaded: r.downloaded,
            starred: r.starred,
            ready: r.ready,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Playlist {
    /// 0 for one that is not saved yet.
    pub id: i64,
    pub name: String,
    /// None for a playlist that is filled by hand.
    pub rules: Option<Rules>,
    pub sort: ListSort,
    /// How many of its first episodes are downloaded by themselves.
    pub auto_download: u32,
    pub show_archived: bool,
}

impl From<core::Playlist> for Playlist {
    fn from(p: core::Playlist) -> Self {
        Self {
            id: p.id,
            name: p.name,
            rules: p.rules.map(Into::into),
            sort: p.sort.into(),
            auto_download: p.auto_download,
            show_archived: p.show_archived,
        }
    }
}

impl From<Playlist> for core::Playlist {
    fn from(p: Playlist) -> Self {
        Self {
            id: p.id,
            name: p.name,
            rules: p.rules.map(Into::into),
            sort: p.sort.into(),
            auto_download: p.auto_download,
            show_archived: p.show_archived,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CountedPlaylist {
    pub playlist: Playlist,
    pub episodes: u64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HeardDay {
    /// Like 2026-12-25.
    pub day: String,
    pub listened: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MostHeard {
    pub slug: String,
    pub podcast: String,
    pub listened: f64,
}

/// All times are in seconds.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Stats {
    /// The days on which something was heard, the oldest first.
    pub days: Vec<HeardDay>,
    pub listened: f64,
    /// Saved by playing faster, by skipping and by the ads that the server cut.
    pub faster: f64,
    /// Saved by shortening pauses.
    pub trimmed: f64,
    pub skipped: f64,
    pub ads: f64,
    pub podcasts: Vec<MostHeard>,
    pub finished: u64,
    /// How many devices this comes from. More than one only with sync.
    pub devices: u64,
}

/// An episode that was listened to, and the last day of that.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Heard {
    pub episode: Listed,
    pub day: String,
}

/// An episode in which the words are said.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Spoken {
    pub episode: Listed,
    pub words: String,
}

#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct Found {
    /// The podcasts' slugs.
    pub podcasts: Vec<String>,
    pub episodes: Vec<Episode>,
    pub spoken: Vec<Spoken>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DeleteReport {
    pub device_deleted: u64,
    pub device_freed_bytes: u64,
    pub server_deleted: u64,
    pub server_freed_mb: f64,
    pub server_skipped: u64,
    pub already_gone: u64,
    pub errors: Vec<String>,
}

impl From<core::DeleteReport> for DeleteReport {
    fn from(r: core::DeleteReport) -> Self {
        Self {
            device_deleted: r.device_deleted as u64,
            device_freed_bytes: r.device_freed_bytes,
            server_deleted: r.server_deleted as u64,
            server_freed_mb: r.server_freed_mb,
            server_skipped: r.server_skipped as u64,
            already_gone: r.already_gone as u64,
            errors: r.errors,
        }
    }
}

/// The message is written for the person using the app.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum SubCastError {
    #[error("{reason}")]
    Unauthorized { reason: String },
    /// For sync: this server does not keep listening progress.
    #[error("{reason}")]
    NotFound { reason: String },
    #[error("{reason}")]
    RateLimited { reason: String, wait_secs: u64 },
    #[error("{reason}")]
    Other { reason: String },
}

/// What came along from a MinusPod server.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Brought {
    pub podcasts: u32,
    /// Podcasts that could not be brought.
    pub failed: u32,
    /// Episodes that got a star, their place or a played mark.
    pub episodes: u32,
}

impl From<core::Error> for SubCastError {
    fn from(e: core::Error) -> Self {
        let reason = e.to_string().trim_end().to_owned();
        match e {
            core::Error::Unauthorized(_) => Self::Unauthorized { reason },
            core::Error::NotFound(_) => Self::NotFound { reason },
            core::Error::RateLimited { retry_after_secs } => Self::RateLimited {
                reason,
                wait_secs: retry_after_secs.unwrap_or(60),
            },
            _ => Self::Other { reason },
        }
    }
}

/// A stretch that is an ad, or may be one, in seconds of the episode as heard.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Spot {
    pub start: f64,
    pub end: f64,
    /// Empty if it is not known.
    pub sponsor: String,
}

/// A part of an episode, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

/// What helps to mark missed ads.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Spots {
    /// Where ads may be, in order.
    pub all: Vec<Spot>,
    /// When sentences start and end.
    pub starts: Vec<f64>,
    pub ends: Vec<f64>,
}

impl From<core::Spot> for Spot {
    fn from(s: core::Spot) -> Self {
        Self {
            start: s.start,
            end: s.end,
            sponsor: s.sponsor,
        }
    }
}

impl From<Spot> for core::Spot {
    fn from(s: Spot) -> Self {
        Self {
            start: s.start,
            end: s.end,
            sponsor: s.sponsor,
        }
    }
}

impl From<core::Spots> for Spots {
    fn from(s: core::Spots) -> Self {
        Self {
            all: s.all.into_iter().map(Into::into).collect(),
            starts: s.starts,
            ends: s.ends,
        }
    }
}

impl From<Spots> for core::Spots {
    fn from(s: Spots) -> Self {
        Self {
            all: s.all.into_iter().map(Into::into).collect(),
            starts: s.starts,
            ends: s.ends,
        }
    }
}
