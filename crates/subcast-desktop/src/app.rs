use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use iced::{
    Point, Size, Subscription, Task,
    futures::{SinkExt, channel::mpsc},
    mouse, task,
    widget::image,
};
pub use minuspod_core::feed_id;
use minuspod_core::{
    Admission, Bookmark, Checked, Chore, Client, CoverColor, DeleteReport, Details, Directory,
    Download, Early, EarlyRules, Episode, EpisodeInfo, EpisodeKey, EpisodePage, EpisodeQuery,
    Error, Evened, FILES, Feed, Heard, ImportReport, JobState, Listened, Mark, Mode, Playlist,
    ProcessingStatus, Redo, Settled, Show, ShowDetails, Sort, Spectrum, Stats, Store, Token,
    Trouble, Wave, download_path, youtube_link,
};
use tokio::sync::Semaphore;

use crate::choosing::ChapterEvent;
use crate::{
    actions::{Each, From, Leaving},
    artwork::{self, Cover},
    audio::Audio,
    bulk::{Bulk, BulkEvent},
    config::{self, Layout, Prefs},
    discover::{Look, Suggestions},
    extras::{Index, More, Search, more},
    folders::{Folder, FolderEvent},
    lists::Place,
    marking::{self, MarkEvent, Marking},
    news::{News, NewsEvent},
    playback::{Control, Controls, Now, Sleep},
    preview::{Peek, Peeking},
    review::{Review, ReviewEvent},
    server::{Server, ServerEvent},
    shape::Shapes,
    shows::{Effects, OnThisPc, Own},
    source::{BringEvent, Source},
    sync::{Sync, SyncEvent},
    tray::{Tray, TrayClick},
    update::{LOOK_EVERY, Update, UpdateEvent},
    videos::{Linked, VideoEvent},
    work_view::{Work, WorkEvent},
};

pub const PAGE_SIZE: u32 = 50;
/// How far back New Releases looks in each podcast. The server allows up to 20.
pub const RELEASES_PER_FEED: u32 = 10;
/// The country whose charts Discover shows.
pub const COUNTRY: &str = "us";
/// How long typing must pause before the episode search runs.
const TYPING: Duration = Duration::from_millis(300);
/// The names of the search boxes.
pub const ALL: &str = "search-all";
pub const IN_PODCAST: &str = "search-podcast";
pub const DISCOVER: &str = "search-discover";

/// Lets typing go on in a box.
pub fn focus(name: &'static str) -> Task<Message> {
    iced::widget::operation::focus(name)
}

type Loaded<T> = Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    Podcasts,
    Podcast(String),
    /// Podcasts kept together, or the editor of a new folder.
    Folder(String),
    Episode(EpisodeKey),
    NewReleases,
    UpNext,
    InProgress,
    Discover,
    /// A podcast that is not on the server yet.
    Preview,
    Downloads,
    Processing,
    /// Looking over what the server took for ads.
    Review,
    /// Marking an ad that the server missed.
    Missed,
    Sync,
    /// What is playing, with its chapters, bookmarks and queue.
    Playing,
    /// The transcript of what is playing, following along.
    Narration,
    /// Starred episodes and bookmarks.
    Saved,
    /// Everything that matches the search box.
    Search,
    Playlists,
    Playlist(i64),
    History,
    Stats,
    /// The listener's own audio files.
    Files,
    Settings,
    /// An area of what the MinusPod server can do, and a tab in it.
    Server(usize, usize),
    /// Where the server's address and token are entered.
    Connection,
    /// The libraries in the app.
    Licences,
    /// The licence of one of them.
    Licence(usize),
}

/// The list beside the cover on the playing page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Chapters,
    Queue,
    Bookmarks,
    Notes,
}

/// Something small that opens over the page, near where the mouse was pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Popup {
    Episode(EpisodeKey),
    Podcast(String),
    /// The playlists these episodes can be put in.
    AddTo(Vec<EpisodeKey>),
    /// The ways to go over an episode again.
    Redo(EpisodeKey),
    /// The episode menu of the player bar.
    Player,
    Speed,
    Sleep,
    Chapters,
    /// What can be done with one chapter while choosing.
    Chapter(usize),
    Queue,
}

#[derive(Debug, Default)]
pub struct ConnectForm {
    pub address: String,
    /// Traded for a token as soon as the server accepts it, and never saved.
    pub password: String,
    pub token: String,
    /// The server that gave the token. No other gets to see it unasked.
    pub token_for: String,
    /// Whether the token is typed in, in place of the password.
    pub by_token: bool,
    pub busy: bool,
    pub error: Option<String>,
}

impl ConnectForm {
    /// Keeps the token of a client that works, or that has just signed in.
    pub(crate) fn keep(&mut self, client: &Client) {
        let token = client.token().map(|t| t.expose().to_owned());
        self.token = token.unwrap_or_default();
        self.token_for = client.address().to_owned();
        self.password.clear();
    }
}

pub struct Active {
    pub title: String,
    pub got: u64,
    pub total: Option<u64>,
    /// Dropping it stops the download, which also removes the unfinished file.
    _task: task::Handle,
}

pub struct Notice {
    pub text: String,
    pub problem: bool,
    /// Offers to take back what was removed, or is about to be.
    pub undo: bool,
}

impl Notice {
    pub fn done(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            problem: false,
            undo: false,
        }
    }

    pub fn problem(text: impl ToString) -> Self {
        Self {
            text: text.to_string(),
            problem: true,
            undo: false,
        }
    }
}

/// Everything that belongs to one connected server.
pub struct Session {
    pub client: Client,
    /// Whether the latest status poll was answered.
    pub online: bool,
    /// Why what is known of the server's work may be old.
    pub status_problem: Option<String>,
    /// The server turned the token down.
    pub refused: bool,
    pub page: Page,
    pub feeds: Vec<Feed>,
    /// Whether the list of podcasts has come in since the start.
    pub feeds_known: bool,
    pub artwork: HashMap<Cover, image::Handle>,
    /// The colour of each of them. None for a grey one.
    pub colors: HashMap<Cover, Option<CoverColor>>,
    pub shapes: Shapes,
    /// Episodes whose sound was asked for already.
    pub waves_asked: HashSet<EpisodeKey>,
    /// Covers already asked for, so each is fetched once.
    covers_asked: HashSet<Cover>,
    cover_turns: Arc<Semaphore>,
    pub episodes: Vec<Episode>,
    pub episode_total: u64,
    /// The server asked for no status requests before this.
    pub quiet_until: Option<Instant>,
    /// The last list of new releases, which takes a big server long to make.
    pub released: Vec<Episode>,
    pub releases_asked: bool,
    /// Where the back button of an episode leads.
    pub back: Page,
    /// The pages that were open before, the last one at the end.
    pub trail: Vec<Page>,
    /// Changes when a device adds or removes a podcast.
    pub podcasts_version: Option<String>,
    /// The server is looking for new episodes.
    pub checking: bool,
    pub shows: HashMap<String, ShowDetails>,
    pub details: HashMap<EpisodeKey, Details>,
    /// Whether the long parts of a page are unfolded.
    pub show_about: bool,
    pub show_transcript: bool,
    pub work: Work,
    /// How the episodes of the open podcast are listed.
    pub sort: Sort,
    pub filter: String,
    /// How many new releases are on screen. The others are already here.
    pub shown: usize,
    pub loading: bool,
    pub status: ProcessingStatus,
    pub paused: bool,
    /// What went wrong on the server. Only kept fresh while the page that lists it is open.
    pub trouble: Trouble,
    pub all_trouble: bool,
    /// What the server does by itself. Empty if it does not tell.
    pub chores: Vec<Chore>,
    pub all_chores: bool,
    /// Those started here, with the time of the run before.
    pub started: HashMap<String, Option<String>>,
    pub downloads: Vec<Download>,
    pub active: HashMap<EpisodeKey, Active>,
    pub listened: HashMap<EpisodeKey, Listened>,
    /// Started but not finished, last played first.
    pub unfinished: Vec<EpisodeKey>,
    pub up_next: Vec<EpisodeKey>,
    /// What was started last on any device, as far as the player here has dealt with it.
    pub handed: Option<EpisodeKey>,
    pub known: HashMap<EpisodeKey, EpisodeInfo>,
    /// The seconds that were cut out of each episode. Not all lists of the server say so.
    pub cuts: HashMap<EpisodeKey, f64>,
    pub now: Option<Now>,
    /// The preview that is in the player.
    pub early: Option<(EpisodeKey, Arc<Early>)>,
    /// Which episodes can be played before the server is done with them.
    pub early_rules: EarlyRules,
    pub side: Side,
    /// The passage the listener scrolled to in the narration. None follows the sound.
    pub reading: Option<usize>,
    pub popup: Option<(Popup, Point)>,
    pub selected: BTreeSet<EpisodeKey>,
    /// Podcasts with a tick.
    pub picked: BTreeSet<String>,
    pub bulk: Bulk,
    /// Episodes that are being deleted right now.
    pub deleting: HashSet<EpisodeKey>,
    /// Podcasts that go as soon as the time to take it back is over.
    pub leaving: Option<Leaving>,
    pub importing: bool,
    /// When the app last looked for new episodes, if it does that itself.
    pub checked_at: Option<i64>,
    pub rechecking: bool,
    /// Whether there is a server to bring podcasts from, and how many are left there.
    pub can_bring: bool,
    pub to_bring: Option<usize>,
    pub bringing: bool,
    pub starred: Vec<EpisodeKey>,
    pub archived: HashSet<EpisodeKey>,
    pub bookmarks: Vec<Bookmark>,
    pub directory: Option<Directory>,
    pub peeking: Option<Peeking>,
    pub genre: Option<u32>,
    pub look: Look,
    pub suggestions: Suggestions,
    /// Charts already fetched, so that switching back and forth asks Apple only once.
    pub charts: HashMap<Option<u32>, Vec<Show>>,
    pub chart_error: Option<String>,
    pub query: String,
    pub searching: bool,
    pub results: Option<Vec<Show>>,
    /// The YouTube link that Discover looks at.
    pub linked: Option<Linked>,
    /// Feed addresses the server is adding right now.
    pub adding: HashSet<String>,
    pub sync: Sync,
    pub review: Review,
    pub marking: Option<Marking>,
    pub server: Server,
    pub search: Search,
    pub index: Index,
    /// With how many episodes each lists.
    pub playlists: Vec<(Playlist, u64)>,
    /// The playlist being edited.
    pub draft: Option<Playlist>,
    /// A deleted playlist that can still be brought back.
    pub dropped: Option<i64>,
    /// What was in Up next before it was cleared, to bring it back.
    pub cleared: Vec<EpisodeKey>,
    /// What was archived last, to take it back.
    pub put_away: Option<EpisodeKey>,
    /// A chapter name that a podcast no longer skips, to bring it back.
    pub unskipped: Option<(String, String)>,
    /// The names of the chapters that are always skipped, by podcast.
    pub skipped: HashMap<String, Vec<String>>,
    /// The episode whose chapters are being chosen.
    pub choosing: Option<EpisodeKey>,
    pub folders: Vec<Folder>,
    /// The folder being edited.
    pub folding: Option<Folder>,
    /// A deleted folder that can still be brought back.
    pub folded: Option<Folder>,
    /// What is set for single podcasts.
    pub own: HashMap<String, Own>,
    pub on_this_pc: OnThisPc,
    /// Whether this PC's part of it was read.
    pub own_read: bool,
    /// The settings are open beside the podcast.
    pub panel: bool,
    /// Episodes that are ready and were not heard, by podcast.
    pub unplayed: HashMap<String, u32>,
    pub news: News,
    pub history: Vec<Heard>,
    pub stats: Stats,
    pub hide_archived: bool,
    /// The list that the player goes on with, if the settings say so.
    pub playing_from: Vec<EpisodeKey>,
}

impl Session {
    fn new(client: Client) -> Self {
        Self {
            client,
            online: true,
            status_problem: None,
            refused: false,
            page: Page::Podcasts,
            feeds: Vec::new(),
            feeds_known: false,
            artwork: HashMap::new(),
            colors: HashMap::new(),
            shapes: Shapes::default(),
            waves_asked: HashSet::new(),
            early: None,
            early_rules: EarlyRules::default(),
            covers_asked: HashSet::new(),
            cover_turns: Arc::new(Semaphore::new(artwork::AT_ONCE)),
            episodes: Vec::new(),
            episode_total: 0,
            quiet_until: None,
            released: Vec::new(),
            releases_asked: false,
            back: Page::Podcasts,
            trail: Vec::new(),
            podcasts_version: None,
            checking: false,
            shows: HashMap::new(),
            details: HashMap::new(),
            show_about: false,
            show_transcript: false,
            work: Work::default(),
            sort: Sort::default(),
            filter: String::new(),
            shown: 0,
            loading: false,
            status: ProcessingStatus::default(),
            paused: false,
            trouble: Trouble::default(),
            all_trouble: false,
            chores: Vec::new(),
            all_chores: false,
            started: HashMap::new(),
            downloads: Vec::new(),
            active: HashMap::new(),
            listened: HashMap::new(),
            unfinished: Vec::new(),
            up_next: Vec::new(),
            handed: None,
            known: HashMap::new(),
            cuts: HashMap::new(),
            now: None,
            side: Side::default(),
            reading: None,
            popup: None,
            selected: BTreeSet::new(),
            picked: BTreeSet::new(),
            bulk: Bulk::default(),
            deleting: HashSet::new(),
            leaving: None,
            importing: false,
            checked_at: None,
            rechecking: false,
            can_bring: false,
            to_bring: None,
            bringing: false,
            starred: Vec::new(),
            archived: HashSet::new(),
            bookmarks: Vec::new(),
            // Without it, Discover says that the directory is not available.
            directory: Directory::new().ok(),
            peeking: None,
            genre: None,
            look: Look::default(),
            suggestions: Suggestions::default(),
            charts: HashMap::new(),
            chart_error: None,
            query: String::new(),
            searching: false,
            results: None,
            linked: None,
            adding: HashSet::new(),
            sync: Sync::default(),
            review: Review::default(),
            marking: None,
            server: Server::default(),
            search: Search::default(),
            index: Index::default(),
            playlists: Vec::new(),
            draft: None,
            dropped: None,
            cleared: Vec::new(),
            put_away: None,
            unskipped: None,
            skipped: HashMap::new(),
            choosing: None,
            folders: Vec::new(),
            folding: None,
            folded: None,
            own: HashMap::new(),
            on_this_pc: OnThisPc::default(),
            own_read: false,
            panel: false,
            unplayed: HashMap::new(),
            news: News::default(),
            history: Vec::new(),
            stats: Stats::default(),
            hide_archived: false,
            playing_from: Vec::new(),
        }
    }
}

impl Session {
    /// Only one thing can be taken back at a time.
    pub(crate) fn forget_removed(&mut self) {
        (self.dropped, self.folded) = (None, None);
        self.unskipped = None;
        self.cleared.clear();
        self.put_away = None;
        self.bulk.forget();
    }

    /// What the open podcast page should list.
    fn episode_query(&self) -> Option<EpisodeQuery> {
        let Page::Podcast(slug) = &self.page else {
            return None;
        };
        Some(EpisodeQuery {
            slug: slug.clone(),
            sort: self.sort,
            search: self.filter.clone(),
        })
    }

    /// The episode whose page is open, if the server works on it or has it in its queue.
    pub fn followed_work(&self) -> Option<&EpisodeKey> {
        let Page::Episode(key) = &self.page else {
            return None;
        };
        let known = self.status.job(key).is_some() || self.status.waits(key).is_some();
        let busy = known || self.episodes.first().is_some_and(Episode::is_busy);
        busy.then_some(key)
    }

    /// Something started by hand has not run yet, and the page that shows it is open.
    fn awaits_chores(&self) -> bool {
        let waits = !self.started.is_empty() || self.chores.iter().any(|c| c.waits);
        waits && self.page == Page::Processing
    }

    /// The server allows 1000 status requests an hour from one address, which other PCs at
    /// home may share.
    fn poll_every(&self) -> Duration {
        let busy = !self.status.jobs.is_empty() || self.status.queue_length > 0;
        let busy = busy || self.awaits_chores();
        let watching = busy && self.page == Page::Processing || self.followed_work().is_some();
        Duration::from_secs(match (watching, busy) {
            (true, _) => 8,
            (_, true) => 10,
            _ => 30,
        })
    }

    /// The length after cutting, or else the one the publisher gives.
    pub fn length_of(&self, key: &EpisodeKey, e: &Episode) -> Option<f64> {
        let fed = || {
            self.shows
                .get(&key.slug)?
                .episodes
                .get(&key.episode_id)?
                .duration
        };
        e.duration().or_else(fed)
    }

    /// Everything known about an episode, or about the show if the episode id is empty.
    pub fn details_of(&self, key: &EpisodeKey) -> Option<Details> {
        let show = self.shows.get(&key.slug);
        let fed = show.and_then(|s| match key.episode_id.as_str() {
            "" => Some(&s.show),
            id => s.episodes.get(id),
        });
        match (fed, self.details.get(key)) {
            // What was just fetched for a show is newer than what was saved.
            (Some(fed), Some(d)) if key.episode_id.is_empty() => Some(fed.clone().or(d)),
            (Some(fed), Some(d)) => Some(d.clone().or(fed)),
            (fed, d) => fed.or(d).cloned(),
        }
    }

    /// An episode as the server listed it last.
    pub fn episode_of(&self, key: &EpisodeKey) -> Option<&Episode> {
        let slug = self.list_slug();
        let own = self.episodes.iter().find(|e| e.key(slug) == *key);
        own.or_else(|| self.released.iter().find(|e| e.key("") == *key))
    }

    /// Whether the server has no finished audio of it, but lets people hear it early.
    pub fn is_early(&self, key: &EpisodeKey) -> bool {
        self.episode_of(key)
            .is_some_and(|e| self.allows_early(key, e))
    }

    pub fn allows_early(&self, key: &EpisodeKey, e: &Episode) -> bool {
        let feed = self.feeds.iter().find(|f| f.slug == key.slug);
        let here = self.early.as_ref().is_some_and(|p| p.0 == *key);
        !e.is_ready() && (here || !e.is_busy() && feed.is_some_and(|f| self.early_rules.allow(f)))
    }

    pub fn visible_episodes(&self) -> &[Episode] {
        let shown = match self.page {
            Page::NewReleases | Page::Playlist(_) => self.shown.min(self.episodes.len()),
            _ => self.episodes.len(),
        };
        &self.episodes[..shown]
    }

    /// The feeds the server already follows, in a form that `feed_id` can be compared with.
    pub fn followed(&self) -> HashSet<String> {
        self.feeds.iter().map(|f| feed_id(&f.source_url)).collect()
    }
}

/// How this PC's token is called in MinusPod's settings.
fn device_name() -> String {
    match std::env::var("COMPUTERNAME") {
        Ok(pc) => format!("SubCast on {pc}"),
        Err(_) => "SubCast".into(),
    }
}

pub fn show_covers(shows: &[Show]) -> Vec<Cover> {
    let urls = shows.iter().map(|s| &s.artwork_url);
    urls.filter(|u| !u.is_empty())
        .map(|u| Cover::Show(u.clone()))
        .collect()
}

/// The same in a size for big places.
pub fn large_covers(shows: &[Show]) -> Vec<Cover> {
    let urls = shows.iter().map(|s| &s.artwork_url);
    urls.filter(|u| !u.is_empty())
        .map(|u| Cover::Large(u.clone()))
        .collect()
}

pub struct App {
    pub form: ConnectForm,
    pub session: Option<Session>,
    /// Whether the connection form is open while there is no server.
    pub setup: bool,
    /// Where the mouse was last pressed.
    pub pointer: Point,
    pub prefs: Prefs,
    pub sleep: Option<Sleep>,
    /// The volume from before it was muted.
    loud: f32,
    pub notice: Option<Notice>,
    pub(crate) dir: PathBuf,
    pub(crate) store: Option<Arc<Store>>,
    pub(crate) audio: Audio,
    /// Plays passages on the review page. None until the first one.
    pub(crate) passages: Option<Audio>,
    /// The Windows media keys and overlay. None until the window exists.
    pub(crate) controls: Option<Controls>,
    /// Goes up with every connect or disconnect, so late answers from an old session are dropped.
    pub(crate) generation: u64,
    /// Whether Windows is set to light colours.
    pub(crate) system_light: bool,
    /// Numbers the removals of podcasts, so a late timer cannot end a newer one.
    pub(crate) removals: u64,
    /// A newer SubCast.
    pub update: Update,
    /// Takes in what is clicked outside the window. None until the window exists.
    pub(crate) outside: Option<mpsc::UnboundedSender<Message>>,
    /// The icon beside the clock.
    pub(crate) tray: Option<Tray>,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Opens or closes the connection form while there is no server.
    Setup(bool),
    /// Where the podcasts come from.
    Source(Source),
    Pointer(Point),
    Monitor(iced::window::Id, Option<Size>),
    Resized(iced::window::Id, Size),
    /// The size of the window, unless it is maximized.
    Sized(Option<Size>),
    Key(iced::keyboard::Key),
    Address(String),
    Password(String),
    Token(String),
    /// Chooses between the password and a token.
    ByToken(bool),
    Connect,
    Connected(Client, Loaded<Vec<Feed>>),
    /// The server did not let us in.
    NotSignedIn(Error),
    Disconnect,
    DismissNotice,
    /// The message with this text was shown long enough.
    NoticeRead(String),
    /// The window exists. Carries its native handle.
    Window(u64),
    Close,
    Tray(TrayClick),
    Update(UpdateEvent),
    In(u64, Event),
    Ui(Event),
}

/// Things that only make sense while connected.
#[derive(Debug, Clone)]
pub enum Event {
    Open(Page),
    /// The back button of the mouse.
    Back,
    Feeds(Loaded<Vec<Feed>>),
    Artwork(Cover, Loaded<Option<image::Handle>>),
    /// How an episode sounds.
    Wave(EpisodeKey, Loaded<Option<Wave>>),
    ShowSpectrum(bool),
    Spectrum(EpisodeKey, Loaded<Option<Spectrum>>),
    EarlyRules(Loaded<EarlyRules>),
    /// Whether an episode that was heard early is finished by now, and whether to play it.
    Settled(EpisodeKey, bool, Loaded<Settled>),
    /// The server was asked how it cut this episode.
    Looked(EpisodeKey),
    /// The same for one that was just downloaded.
    HasCopy(EpisodeKey),
    MoreEpisodes,
    Episodes {
        query: EpisodeQuery,
        offset: u64,
        result: Loaded<EpisodePage>,
    },
    ShowDetails(String, Loaded<ShowDetails>),
    EpisodeDetails(EpisodeKey, Loaded<(Episode, Details)>),
    ToggleAbout,
    ToggleTranscript,
    Work(WorkEvent),
    OpenLink(String),
    PlayFrom(EpisodeKey, f64),
    Released(Loaded<Vec<Episode>>),
    Filter(String),
    ClearFilter,
    /// Typing paused with this in the search box.
    Filtered(String),
    SortBy(Sort),
    Poll,
    Status(Loaded<ProcessingStatus>),
    Paused(Loaded<Admission>),
    SetPaused(bool),
    Process(EpisodeKey),
    Trouble(Loaded<Trouble>),
    /// Lists all failed episodes, not only the latest.
    AllTrouble(bool),
    Chores(Loaded<Vec<Chore>>),
    /// Unfolds the list of what the server does by itself.
    AllChores(bool),
    StartChore(String),
    ChoreStarted(String, Loaded<()>),
    /// Has the server try all of these again.
    TryAgain(Vec<EpisodeKey>),
    Cancel(EpisodeKey),
    Done(Loaded<String>),
    Download(EpisodeKey),
    Progress(EpisodeKey, u64, Option<u64>),
    Downloaded(Download, Loaded<u64>),
    StopDownload(EpisodeKey),
    Select(EpisodeKey, bool),
    SelectAll(bool),
    /// Does something with every selected episode.
    Selected(Each),
    Delete(Vec<EpisodeKey>, From),
    Deleted(Vec<EpisodeKey>, From, DeleteReport),
    Pick(String, bool),
    PickAll(bool),
    Redo(EpisodeKey, Redo),
    /// Has the server make a finished episode equally loud all through.
    EvenOut(EpisodeKey),
    /// Those that it is done with.
    Evened(Vec<Evened>),
    /// Puts a waiting episode first, or last.
    MoveInLine(EpisodeKey, bool),
    /// Has the server look for new episodes of one podcast, or of all.
    CheckFeeds(Option<String>),
    Checked(Loaded<Checked>),
    /// The same, but the app did it by itself, and when.
    Rechecked(Checked, Option<i64>),
    Bring(BringEvent),
    /// Goes to where a feed address can be typed.
    EnterAddress,
    /// Takes podcasts off the server, unless it is taken back in time.
    RemoveFeeds(Vec<String>),
    Bulk(BulkEvent),
    Server(ServerEvent),
    TakeBack,
    TimeIsUp(u64),
    FeedsRemoved(Vec<String>, Loaded<()>),
    Layout(Layout),
    Import,
    ImportFile(Option<Vec<u8>>),
    Imported(Loaded<ImportReport>),
    Export,
    Exported(Result<Option<String>, String>),
    SetMark(EpisodeKey, Mark, bool),
    /// Archives one episode, with a chance to take it back, or takes it out again.
    PutAway(EpisodeKey, bool),
    CopyLink(EpisodeKey),
    /// The link with the place in the episode that is playing.
    CopyPlace,
    Bookmark,
    RemoveBookmark(i64),
    Popup(Popup),
    ClosePopup,
    /// Something chosen in a popup, which then closes.
    Choose(Box<Event>),
    Side(Side),
    /// The transcript was scrolled by this many passages. None follows the sound again.
    Read(Option<isize>),
    Speed(f32),
    /// When to stop, or None to play on.
    Sleep(Option<Sleep>),
    Volume(f32),
    Mute,
    KeepPrefs,
    Shuffle,
    ClosePlayer,
    Query(String),
    ClearQuery,
    Search,
    Results(Loaded<Vec<Show>>),
    Genre(Option<u32>),
    Chart(Option<u32>, Loaded<Vec<Show>>),
    Look(Look),
    Suggested(Vec<minuspod_core::Suggestion>),
    AddFeed(String),
    Peek(Peek),
    Added(String, Loaded<()>),
    Video(VideoEvent),
    Queue(EpisodeKey, Place),
    Unqueue(EpisodeKey),
    MoveInQueue(EpisodeKey, isize),
    ClearQueue,
    SetPlayed(EpisodeKey, bool),
    /// Plays an episode, from this PC if it is there and else from the server. Pauses it if it
    /// is playing.
    Play(EpisodeKey),
    Control(Control),
    Sync(SyncEvent),
    Review(ReviewEvent),
    Marking(MarkEvent),
    Folder(FolderEvent),
    /// Sets something for one podcast.
    Own(String, Own),
    Chapter(ChapterEvent),
    /// Opens or closes the settings beside the open podcast.
    Panel(bool),
    /// Opens a podcast with its settings.
    PodcastSettings(String),
    Effects(Effects),
    News(NewsEvent),
    More(More),
    Tick,
}

impl App {
    pub fn start() -> (Self, Task<Message>) {
        let mut app = Self::new(config::data_dir());
        app.apply_look();
        let look = app.update_event(UpdateEvent::Look);
        let window = iced::window::oldest().and_then(|id| {
            Task::batch([
                iced::window::raw_id::<Message>(id).map(Message::Window),
                iced::system::theme().map(system_look),
                iced::window::monitor_size(id).map(move |size| Message::Monitor(id, size)),
            ])
        });
        let window = Task::batch([look, window]);
        let source = config::load_source(&app.dir);
        if source == Some(Source::Publishers) {
            let open = app.choose_source(Source::Publishers);
            return (app, Task::batch([window, open]));
        }
        let Some(address) = config::load_server(&app.dir) else {
            return (app, window);
        };
        let token = config::load_token(&address);
        app.form.address = address;
        // The main screen comes at once. The server's answers fill it in.
        let open = match Client::new(&app.form.address, token) {
            Ok(client) => {
                app.form.keep(&client);
                app.open(client, None)
            }
            Err(e) => {
                app.form.error = Some(e.to_string());
                Task::none()
            }
        };
        (app, Task::batch([window, open]))
    }

    pub fn new(dir: PathBuf) -> Self {
        let store = Store::open(&dir.join("library.db")).and_then(|store| {
            if let Some(old) = config::old_data_dir(&dir) {
                store.files_moved(&old, &dir)?;
            }
            Ok(store)
        });
        let (store, notice) = match store {
            Ok(store) => (Some(Arc::new(store)), None),
            Err(e) => (None, Some(Notice::problem(e))),
        };
        let prefs = config::load_prefs(&dir);
        let audio = Audio::start();
        audio.set_volume(prefs.volume);
        let app = Self {
            form: ConnectForm::default(),
            session: None,
            setup: false,
            pointer: Point::ORIGIN,
            prefs,
            sleep: None,
            loud: 1.0,
            notice,
            dir,
            store,
            audio,
            passages: None,
            controls: None,
            generation: 0,
            removals: 0,
            update: Update::None,
            outside: None,
            tray: None,
            system_light: false,
        };
        app.apply_effects();
        app
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let close = iced::window::close_requests().map(|_| Message::Close);
        let size = iced::window::resize_events().map(|(id, size)| Message::Resized(id, size));
        // Only keys that nothing else, such as a text field, has used.
        let keys = iced::event::listen_with(|event, status, _| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. })
                if status == iced::event::Status::Ignored =>
            {
                Some(Message::Key(key))
            }
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Back)) => {
                Some(Message::Ui(Event::Back))
            }
            _ => None,
        });
        let look = iced::system::theme_changes().map(system_look);
        let newer = iced::time::every(LOOK_EVERY).map(|_| Message::Update(UpdateEvent::Look));
        let mut all = vec![close, size, keys, look, newer];
        // Problems stay until they are closed. An offer to bring back a podcast has its own end.
        if let Some(n) = self.notice.as_ref().filter(|n| {
            let s = self.session.as_ref();
            let kept = s.is_some_and(|s| {
                s.dropped.is_some()
                    || s.folded.is_some()
                    || s.unskipped.is_some()
                    || !s.cleared.is_empty()
            });
            !n.problem && (!n.undo || kept)
        }) {
            let read = iced::time::every(Duration::from_secs(7)).with(n.text.clone());
            all.push(read.map(|(text, _)| Message::NoticeRead(text)));
        }
        let Some(s) = &self.session else {
            return Subscription::batch(all);
        };
        all.push(iced::time::every(s.poll_every()).map(|_| Message::Ui(Event::Poll)));
        if let Some(every) = s.sync.every() {
            let sync = iced::time::every(every);
            all.push(sync.map(|_| Message::Ui(Event::Sync(SyncEvent::Due))));
        }
        if s.now.as_ref().is_some_and(Now::needs_updates) {
            let hears = s.marking.as_ref().is_some_and(Marking::hears);
            let every = if hears {
                marking::LOOK_EVERY
            } else {
                Duration::from_millis(250)
            };
            let tick = iced::time::every(every);
            all.push(tick.map(|_| Message::Ui(Event::Tick)));
        }
        if s.review.passage.is_some() {
            let tick = iced::time::every(crate::review::LOOK_EVERY);
            all.push(tick.map(|_| Message::Ui(Event::Review(ReviewEvent::Tick))));
        }
        Subscription::batch(all)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Setup(open) => self.setup = open,
            Message::Source(to) => return self.choose_source(to),
            Message::Pointer(at) => self.pointer = at,
            Message::Monitor(id, size) => return self.fit_window(id, size),
            Message::Resized(id, size) => {
                return iced::window::is_maximized(id)
                    .map(move |max| Message::Sized((!max).then_some(size)));
            }
            Message::Sized(size) => self.window_changed(size),
            Message::Key(key) => return self.key(&key),
            Message::Address(v) => self.form.address = v,
            Message::Password(v) => self.form.password = v,
            Message::Token(v) => self.form.token = v,
            Message::ByToken(on) => {
                self.form.by_token = on;
                self.form.error = None;
            }
            Message::Connect => return self.connect(),
            Message::Connected(client, Ok(feeds)) => {
                self.form.busy = false;
                self.form.keep(&client);
                self.setup = false;
                self.close_player();
                let saved = config::save_server(&self.dir, Some(client.address()))
                    .and_then(|()| config::save_source(&self.dir, Some(Source::Server)))
                    .and_then(|()| config::save_token(client.address(), client.token()));
                self.notice = saved.err().map(Notice::problem);
                return self.open(client, Some(feeds));
            }
            Message::Connected(client, Err(e)) => {
                self.form.busy = false;
                self.form.error = Some(match e {
                    Error::Unauthorized(_) if !self.form.by_token => {
                        "This server needs your MinusPod password.".into()
                    }
                    e => e.to_string(),
                });
                // Signed in, but something else went wrong. The next try needs no new token.
                if !self.form.password.is_empty() && !self.form.by_token {
                    self.form.keep(&client);
                }
            }
            Message::NotSignedIn(e) => {
                self.form.busy = false;
                self.form.error = Some(e.to_string());
            }
            Message::Window(handle) => {
                crate::tray::show_on_taskbar(handle);
                let (tx, rx) = mpsc::unbounded();
                self.outside = Some(tx);
                self.follow_tray();
                return Task::batch([
                    self.attach_controls(handle),
                    Task::stream(rx),
                    self.news_due(),
                ]);
            }
            Message::Update(event) => return self.update_event(event),
            Message::Close if self.tray.is_some() => {
                self.keep_prefs();
                self.save_position();
                return iced::window::oldest()
                    .and_then(|id| iced::window::set_mode(id, iced::window::Mode::Hidden));
            }
            Message::Close | Message::Tray(TrayClick::Quit) => {
                self.keep_prefs();
                return self.sync_and_exit();
            }
            Message::Tray(TrayClick::Open) => return self.show_window(),
            Message::Tray(TrayClick::Toggle) => {
                return self.event(Event::Control(Control::Toggle));
            }
            Message::Disconnect => {
                self.close_player();
                let kept = self.forget_sync();
                if let Some(session) = self.session.take() {
                    self.generation += 1;
                    let forgot = config::save_token(session.client.address(), None)
                        .and_then(|()| config::save_server(&self.dir, None))
                        .and_then(|()| config::save_source(&self.dir, None));
                    self.form.token.clear();
                    self.form.password.clear();
                    self.setup = false;
                    self.notice = forgot.err().or(kept).map(Notice::problem);
                }
            }
            Message::DismissNotice => self.notice = None,
            Message::NoticeRead(text) => {
                self.notice.take_if(|n| n.text == text);
            }
            Message::In(generation, event) if generation == self.generation => {
                return self.event(event);
            }
            Message::In(..) => {}
            Message::Ui(event) => {
                let changes = matches!(
                    event,
                    Event::SetMark(..)
                        | Event::PutAway(..)
                        | Event::Bookmark
                        | Event::RemoveBookmark(_)
                        | Event::Choose(_)
                        | Event::Selected(_)
                        | Event::TakeBack
                        | Event::More(_)
                );
                let task = self.event(event);
                if changes {
                    self.sync_soon();
                }
                return task;
            }
        }
        Task::none()
    }

    fn connect(&mut self) -> Task<Message> {
        if self.form.busy {
            return Task::none();
        }
        let form = &mut self.form;
        let token = Token::new(&form.token);
        let client = Client::new(&form.address, None).and_then(|c| {
            let known = form.by_token || form.token_for == c.address();
            Client::new(c.address(), token.filter(|_| known))
        });
        let client = match client {
            Ok(client) => client,
            Err(e) => {
                form.error = Some(e.to_string());
                return Task::none();
            }
        };
        form.busy = true;
        form.error = None;
        let password = Some(form.password.clone()).filter(|p| !p.is_empty() && !form.by_token);
        Task::future(async move {
            let client = match password {
                Some(password) => {
                    let (address, old) = (client.address(), client.token());
                    match Client::sign_in(address, &password, &device_name(), old).await {
                        Ok(client) => client,
                        Err(e) => return Message::NotSignedIn(e),
                    }
                }
                None => client,
            };
            let feeds = client.feeds().await;
            Message::Connected(client, feeds)
        })
    }

    /// Shows the main screen for a server, which may still have to answer.
    pub(crate) fn open(&mut self, client: Client, feeds: Option<Vec<Feed>>) -> Task<Message> {
        self.generation += 1;
        self.session = Some(Session::new(client));
        self.reload_downloads();
        self.load_own();
        self.auto_archive();
        self.reload_playlists();
        self.reload_searches();
        let restore = self.restore_last_played();
        let pause = self.call(|c| async move { Event::Paused(c.admission().await) });
        let feeds = match feeds {
            Some(feeds) => self.event(Event::Feeds(Ok(feeds))),
            None => self.call(|c| async move { Event::Feeds(c.feeds().await) }),
        };
        Task::batch([
            restore,
            feeds,
            self.event(Event::Poll),
            pause,
            self.fetch_download_covers(),
            self.start_sync(),
        ])
    }

    /// Gets the notes and chapters of downloads that have none on this PC, such as those made
    /// before the app kept them.
    fn complete_downloads(&mut self) -> Task<Message> {
        let (Some(s), Some(db)) = (&self.session, &self.store) else {
            return Task::none();
        };
        let server = s.client.address();
        let keys = s.downloads.iter().map(|d| d.key.clone());
        let missing = keys.filter(|k| matches!(db.details(server, k), Ok(None)));
        let missing: Vec<_> = missing.collect();
        let tasks = missing.into_iter().map(|key| {
            let show = self.load_show(&key.slug);
            Task::batch([show, self.load_episode(key)])
        });
        Task::batch(tasks.collect::<Vec<_>>())
    }

    pub(crate) fn event(&mut self, event: Event) -> Task<Message> {
        let Some(s) = &mut self.session else {
            if let Event::More(event) = event {
                return self.more(event);
            }
            return Task::none();
        };
        match event {
            Event::Open(page) => {
                self.stop_passage();
                let Some(s) = &mut self.session else {
                    return Task::none();
                };
                s.review.missed = None;
                // An episode shows at once what the list already knew about it.
                let opened = match &page {
                    Page::Episode(key) => s.episode_mut(key).cloned().map(|mut e| {
                        e.feed_slug = Some(key.slug.clone());
                        e
                    }),
                    _ => None,
                };
                if !matches!(s.page, Page::Episode(_)) {
                    s.back = s.page.clone();
                }
                if s.page == Page::Search && page != Page::Search {
                    // Something was found.
                    self.keep_search();
                }
                let Some(s) = &mut self.session else {
                    return Task::none();
                };
                // Kept while something that was found is open, for the way back.
                if !matches!(
                    page,
                    Page::Search | Page::Preview | Page::Episode(_) | Page::Podcast(_)
                ) {
                    s.search.text.clear();
                }
                (s.draft, s.folding, s.panel) = (None, None, false);
                s.hide_archived = !self.prefs.show_archived;
                (s.show_about, s.show_transcript) = (false, false);
                s.work = Work::default();
                let again = s.page == page;
                s.leave_trail(&page);
                s.page = page.clone();
                s.selected.clear();
                s.picked.clear();
                s.popup = None;
                s.reading = None;
                s.loading = false;
                s.episodes.clear();
                s.episode_total = 0;
                match page {
                    Page::Podcast(slug) => {
                        s.filter.clear();
                        s.sort = self.prefs.sort;
                        return Task::batch([self.load_episodes(0), self.load_show(&slug)]);
                    }
                    Page::Episode(key) => {
                        s.episodes.extend(opened);
                        let cover = self.fetch_covers(vec![Cover::Episode(key.clone())]);
                        let show = self.load_show(&key.slug);
                        return Task::batch([cover, show, self.load_episode(key)]);
                    }
                    Page::NewReleases => {
                        s.shown = PAGE_SIZE as usize;
                        return self.refresh_episodes();
                    }
                    Page::Discover => {
                        if again {
                            (s.look, s.genre) = (Look::Home, None);
                            (s.results, s.linked) = (None, None);
                        }
                        return Task::batch([self.load_chart(), self.load_suggestions()]);
                    }
                    Page::Search => {
                        self.find_here();
                        return self.find_everywhere();
                    }
                    Page::Playlists => {
                        self.reload_playlists();
                        return self.refresh_index();
                    }
                    Page::Playlist(_) => {
                        s.shown = PAGE_SIZE as usize;
                        self.reload_playlists();
                        return Task::batch([self.show_playlist(), self.refresh_index()]);
                    }
                    Page::History => {
                        self.reload_history();
                        return self.fetch_history_covers();
                    }
                    Page::Server(..) => {
                        s.server.turn();
                        return self.load_server();
                    }
                    Page::Stats => {
                        self.reload_stats();
                        return Task::none();
                    }
                    Page::UpNext | Page::InProgress | Page::Saved => {
                        return self.fetch_listed_covers();
                    }
                    Page::Connection => self.form.error = None,
                    Page::Settings => return self.count_to_bring(),
                    Page::Review => return self.review(ReviewEvent::Reload),
                    Page::Processing => {
                        s.all_trouble = false;
                        s.started.clear();
                        return Task::batch([self.event(Event::Poll), self.refresh_episodes()]);
                    }
                    Page::Podcasts => {
                        self.count_unplayed();
                        return self.call(|c| async move { Event::Feeds(c.feeds().await) });
                    }
                    _ => {}
                }
            }
            Event::Back => return self.go_back(),
            Event::Feeds(Ok(feeds)) => {
                s.checked_at = s.client.last_checked();
                let covers = feeds.iter().filter(|f| f.has_artwork);
                let covers = covers.map(|f| Cover::Feed(f.slug.clone())).collect();
                s.feeds = feeds;
                (s.online, s.refused) = (true, false);
                let first = !std::mem::replace(&mut s.feeds_known, true);
                self.count_unplayed();
                let covers = Task::batch([self.fetch_covers(covers), self.load_early_rules()]);
                if !first {
                    return covers;
                }
                let discover = self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.page == Page::Discover);
                let suggestions = if discover {
                    self.load_suggestions()
                } else {
                    Task::none()
                };
                // Details can only be asked for once the podcasts are known.
                return Task::batch([
                    covers,
                    self.complete_downloads(),
                    self.load_now(),
                    self.refresh_index(),
                    self.count_cuts(),
                    self.news_due(),
                    suggestions,
                ]);
            }
            // A missing cover is not worth a message: the title is shown in its place.
            Event::Artwork(cover, Ok(Some(picture))) => {
                s.colors.insert(cover.clone(), artwork::color(&picture));
                s.artwork.insert(cover, picture);
            }
            Event::EarlyRules(Ok(rules)) => s.early_rules = rules,
            // Nothing is offered then.
            Event::EarlyRules(Err(_)) => {}
            Event::Settled(key, play, settled) => return self.settled(key, play, settled),
            Event::Looked(key) => return self.looked(key),
            Event::HasCopy(key) => {
                self.reload_bookmarks();
                return self.follow_cut(&key);
            }
            Event::ShowSpectrum(on) => return self.show_spectrum(on),
            // Without it, the waveform stays.
            Event::Spectrum(key, found) => s.shapes.hold(&key, found.ok().flatten()),
            Event::Wave(key, Ok(wave)) => s.shapes.insert(key, wave),
            // The usual bar is shown meanwhile.
            Event::Wave(key, Err(_)) => {
                s.waves_asked.remove(&key);
            }
            Event::Artwork(_, Ok(None)) => {}
            Event::Artwork(cover, Err(_)) => {
                s.covers_asked.remove(&cover);
            }
            Event::MoreEpisodes if matches!(s.page, Page::NewReleases | Page::Playlist(_)) => {
                s.shown += PAGE_SIZE as usize;
                return self.fetch_episode_covers();
            }
            Event::MoreEpisodes => return self.load_episodes(self.episode_count()),
            Event::ShowDetails(slug, Ok(details)) => {
                s.shows.insert(slug.clone(), details);
                self.save_show(&slug);
                self.refresh_now();
            }
            Event::EpisodeDetails(key, Ok((episode, details))) => {
                if s.page == Page::Episode(key.clone()) {
                    s.loading = false;
                    s.episodes = vec![episode];
                }
                s.details.insert(key.clone(), details);
                self.save_details(&key);
                self.refresh_now();
                let new = self.note_version(&key);
                return Task::batch([new, self.fetch_chapter_pictures()]);
            }
            // What was saved before stays on screen.
            Event::ShowDetails(_, Err(_)) => {}
            Event::EpisodeDetails(key, Err(e)) => {
                if s.page == Page::Episode(key) {
                    s.loading = false;
                    self.problem(e);
                }
            }
            Event::ToggleAbout => s.show_about = !s.show_about,
            Event::Work(event) => return self.work(event),
            Event::ToggleTranscript => s.show_transcript = !s.show_transcript,
            Event::OpenLink(url) => {
                // Links come from publishers. Only web and mail addresses may start a program.
                let safe = ["https://", "http://", "mailto:"];
                if safe.iter().any(|s| url.to_lowercase().starts_with(s))
                    && let Err(e) = open::that_detached(&url)
                {
                    self.problem(format!("Could not open the link. {e}"));
                }
            }
            Event::PlayFrom(key, at) => return self.play_from(key, at),
            Event::Released(result) => {
                s.releases_asked = false;
                let open = s.page == Page::NewReleases;
                s.loading &= !open;
                match result {
                    Ok(episodes) => {
                        s.released = episodes;
                        if !open {
                            return Task::none();
                        }
                        self.show_released();
                        return self.fetch_episode_covers();
                    }
                    Err(e) => self.problem(e),
                }
            }
            Event::Filter(text) => {
                s.filter = text.clone();
                return self.call(|_| async move {
                    tokio::time::sleep(TYPING).await;
                    Event::Filtered(text)
                });
            }
            Event::ClearFilter => {
                s.filter.clear();
                return self.load_episodes(0).chain(focus(IN_PODCAST));
            }
            Event::Filtered(text) => {
                if s.filter == text {
                    return self.load_episodes(0);
                }
            }
            Event::SortBy(sort) => {
                (s.sort, self.prefs.sort) = (sort, sort);
                self.keep_prefs();
                return self.load_episodes(0);
            }
            Event::Episodes {
                query,
                offset,
                result,
            } => {
                // Left the page, or typed or sorted since.
                if s.episode_query().as_ref() != Some(&query) {
                    return Task::none();
                }
                s.loading = false;
                match result {
                    Ok(page) => {
                        s.episodes.truncate(offset as usize);
                        s.episodes.extend(page.episodes);
                        s.episode_total = page.total;
                        return self.fetch_episode_covers();
                    }
                    Err(e) => self.problem(e),
                }
            }
            Event::Sync(event) => return self.sync_event(event),
            Event::Review(event) => return self.review(event),
            Event::Marking(event) => return self.marking(event),
            Event::More(event) => return self.more(event),
            Event::Folder(event) => return self.folder_event(event),
            Event::Own(slug, own) => return self.set_own(&slug, own),
            Event::Chapter(event) => return self.chapter_event(event),
            Event::Panel(open) => s.panel = open,
            Event::PodcastSettings(slug) => {
                let page = Page::Podcast(slug);
                let open = if s.page == page {
                    Task::none()
                } else {
                    self.event(Event::Open(page))
                };
                if let Some(s) = &mut self.session {
                    s.panel = true;
                }
                return open;
            }
            Event::News(event) => return self.news_event(event),
            Event::Peek(event) => return self.peek(event),
            Event::Video(event) => return self.video(event),
            Event::Poll => {
                if s.quiet_until.is_some_and(|t| t > Instant::now()) {
                    return Task::none();
                }
                // Only where the whole line matters, as it asks more of the server.
                let waits = |k| s.status.job(k).is_none();
                let whole = s.page == Page::Processing || s.followed_work().is_some_and(waits);
                let due = self.check_when_due();
                let status = self.call(move |c| async move {
                    Event::Status(if whole {
                        c.status_in_order().await
                    } else {
                        c.status().await
                    })
                });
                return Task::batch([due, status]);
            }
            Event::Status(Ok(status)) => {
                let evening = self.look_at_evening();
                return Task::batch([evening, self.fresh_status(status)]);
            }
            Event::Status(Err(e @ Error::RateLimited { retry_after_secs })) => {
                s.status_problem = Some(e.to_string());
                // It does answer, so it is not offline.
                let wait = Duration::from_secs(retry_after_secs.unwrap_or(60));
                s.quiet_until = Instant::now().checked_add(wait);
            }
            Event::Status(Err(e @ Error::Unauthorized(_))) => {
                s.status_problem = Some(e.to_string());
                (s.online, s.refused) = (true, true);
            }
            // The sidebar and the page of the jobs show this. A message each time would be noise.
            Event::Status(Err(e)) => {
                s.status_problem = Some(e.to_string());
                s.online = false;
            }
            Event::Paused(Ok(a)) => s.paused = a.paused,
            Event::SetPaused(paused) => {
                return self
                    .call(move |c| async move { Event::Paused(c.set_paused(paused).await) });
            }
            Event::Process(key) => {
                self.set_mark(&key, Mark::Archived, false);
                let Some(s) = &mut self.session else {
                    return Task::none();
                };
                // Show it at once. The answer brings the real state.
                s.trouble.episodes.retain(|e| e.key() != key);
                if let Some(e) = s.episode_mut(&key) {
                    e.job_state = JobState::Queued;
                }
                return self.call(|c| async move {
                    let done = c.process(&key.slug, &key.episode_id).await;
                    Event::Done(
                        done.map(|()| "The server is fetching it and removing the ads.".into()),
                    )
                });
            }
            Event::Trouble(Ok(trouble)) => {
                let covers = trouble.episodes.iter().map(|e| Cover::Episode(e.key()));
                let covers = covers.collect();
                s.trouble = trouble;
                return self.fetch_covers(covers);
            }
            Event::Trouble(Err(e)) => self.problem(e),
            Event::AllTrouble(all) => s.all_trouble = all,
            Event::Chores(Ok(chores)) => {
                let ran = |id: &String, before: &Option<String>| {
                    chores.iter().any(|c| c.id == *id && c.utc != *before)
                };
                s.started.retain(|id, before| !ran(id, before));
                s.chores = chores;
            }
            // Older servers do not have the list, and the page is as useful without it.
            Event::Chores(Err(_)) => {}
            Event::AllChores(all) => s.all_chores = all,
            Event::StartChore(id) => {
                let before = s.chores.iter().find(|c| c.id == id);
                let before = before.and_then(|c| c.utc.clone());
                s.started.insert(id.clone(), before);
                return self.call(|c| async move {
                    let done = c.start_chore(&id).await;
                    Event::ChoreStarted(id, done)
                });
            }
            Event::ChoreStarted(id, Err(e)) => {
                s.started.remove(&id);
                self.problem(e);
            }
            Event::ChoreStarted(_, Ok(())) => return self.load_chores(),
            Event::TryAgain(keys) => {
                for key in &keys {
                    self.set_mark(key, Mark::Archived, false);
                }
                let Some(s) = &mut self.session else {
                    return Task::none();
                };
                s.trouble.episodes.retain(|e| !keys.contains(&e.key()));
                return self.call(|c| async move {
                    // Each goes to the front, so the newest is asked for last.
                    for key in keys.iter().rev() {
                        if let Err(e) = c.process(&key.slug, &key.episode_id).await {
                            return Event::Done(Err(e));
                        }
                    }
                    let n = keys.len();
                    Event::Done(Ok(format!("The server is trying {n} episodes again.")))
                });
            }
            Event::Redo(key, how) => {
                if let Some(e) = s.episode_mut(&key) {
                    e.job_state = JobState::Queued;
                }
                return self.call(move |c| async move {
                    let done = c.redo(&key, how).await;
                    Event::Done(done.map(|()| {
                        let said = match how {
                            Redo::Recut => "The server is cutting it again.",
                            Redo::Detect => "The server is looking for ads again.",
                            Redo::Again | Redo::Fresh => "The server is starting it over.",
                        };
                        said.into()
                    }))
                });
            }
            Event::EvenOut(key) => return self.even_out(key),
            Event::Evened(all) => return self.evened(all),
            Event::MoveInLine(key, first) => {
                return self.call(move |c| async move {
                    let done = c.move_in_line(&key, first).await;
                    Event::Done(done.map(|()| {
                        let said = if first {
                            "It is next on the server."
                        } else {
                            "It is last on the server."
                        };
                        said.into()
                    }))
                });
            }
            Event::CheckFeeds(slug) => {
                if std::mem::replace(&mut s.checking, true) {
                    return Task::none();
                }
                return self.call(|c| async move {
                    Event::Checked(match slug {
                        Some(slug) => c.check_feed(&slug).await,
                        None => c.check_feeds().await,
                    })
                });
            }
            Event::Rechecked(found, at) => return self.rechecked(found, at),
            Event::Bring(event) => return self.bring(event),
            Event::EnterAddress => {
                return self
                    .event(Event::Open(Page::Discover))
                    .chain(focus(DISCOVER));
            }
            Event::Checked(result) => {
                s.checking = false;
                s.checked_at = s.client.last_checked();
                let found = match result {
                    Ok(found) => found,
                    Err(e) => {
                        self.problem(e);
                        return self.refresh_episodes();
                    }
                };
                self.notice = Some(checked_notice(found, s.served()));
                let feeds = self.call(|c| async move { Event::Feeds(c.feeds().await) });
                return Task::batch([feeds, self.refresh_episodes(), self.event(Event::Poll)]);
            }
            Event::Cancel(key) => {
                return self.call(|c| async move {
                    let done = c.cancel(&key.slug, &key.episode_id).await;
                    Event::Done(done.map(|()| "Processing cancelled.".into()))
                });
            }
            Event::Done(Err(e)) => {
                self.problem(e);
                return self.refresh_episodes();
            }
            Event::Done(Ok(text)) => {
                self.notice = Some(Notice::done(text));
                return Task::batch([self.event(Event::Poll), self.refresh_episodes()]);
            }
            Event::Download(key) => {
                self.set_mark(&key, Mark::Archived, false);
                return self.download(key);
            }
            Event::Progress(key, got, total) => {
                if let Some(active) = s.active.get_mut(&key) {
                    (active.got, active.total) = (got, total);
                }
            }
            Event::Downloaded(mut download, result) => {
                s.active.remove(&download.key);
                let saved = result.and_then(|bytes| {
                    download.bytes = bytes;
                    self.store
                        .as_ref()
                        .map_or(Ok(()), |db| db.add(s.client.address(), &download))
                });
                match saved {
                    Ok(()) => {
                        self.reload_downloads();
                        self.measure_again(&download.key);
                        let tones = self.fetch_spectrum();
                        let local = self.use_local_copy(&download.key);
                        // The notes and chapters are part of having an episode offline.
                        let details = self.load_episode(download.key.clone());
                        let show = self.load_show(&download.key.slug);
                        let cut = self.look_at_copy(download.key.clone(), download.bytes);
                        let covers = self.fetch_download_covers();
                        return Task::batch([covers, details, show, local, cut, tones]);
                    }
                    Err(e) => self.problem(format!("{}: {e}", download.title)),
                }
            }
            Event::StopDownload(key) => {
                s.active.remove(&key);
            }
            Event::Play(key) => {
                let playing = s.now.as_ref().is_some_and(|n| n.key == key);
                if playing {
                    return self.control(Control::Toggle);
                }
                self.note_list(&key);
                return self.play(key);
            }
            Event::Control(control) => {
                self.stop_hearing();
                return self.control(control);
            }
            Event::Tick => {
                let follow = self.follow_audio();
                self.follow_hearing();
                return follow;
            }
            Event::Queue(key, place) => self.queue(key, place),
            Event::Unqueue(key) => self.unqueue(&key),
            Event::MoveInQueue(key, by) => self.move_in_queue(&key, by),
            Event::ClearQueue => return self.clear_up_next(),
            Event::SetPlayed(key, played) => {
                let next = self.set_played(key, played);
                if played {
                    self.auto_archive();
                }
                return Task::batch([next, self.show_playlist()]);
            }
            Event::Select(key, on) => {
                if on {
                    s.selected.insert(key)
                } else {
                    s.selected.remove(&key)
                };
            }
            Event::SelectAll(on) => {
                s.selected.clear();
                if on {
                    let slug = s.list_slug();
                    let listed = s.visible_episodes().iter().filter(|e| !s.is_hidden(e));
                    let listed = listed.map(|e| e.key(slug));
                    let all: BTreeSet<_> = match s.page {
                        Page::Downloads => s.saved(false).map(|d| d.key.clone()).collect(),
                        _ => listed.collect(),
                    };
                    s.selected = all;
                }
            }
            Event::Selected(each) => return self.each_selected(each),
            Event::Delete(keys, from) => return self.delete(keys, from),
            Event::Deleted(keys, from, report) => return self.deleted(&keys, from, &report),
            Event::Pick(slug, on) => {
                if on {
                    s.picked.insert(slug)
                } else {
                    s.picked.remove(&slug)
                };
            }
            Event::PickAll(on) => {
                let all = if on { s.tickable() } else { Vec::new() };
                s.picked = all.into_iter().collect();
            }
            Event::RemoveFeeds(slugs) => return self.remove_feeds(slugs),
            Event::Bulk(event) => return self.bulk(event),
            Event::TakeBack => {
                if s.bulk.can_undo() {
                    return self.undo_bulk();
                }
                if let Some(id) = s.dropped.take() {
                    return self.bring_back(id);
                }
                if let Some(folder) = s.folded.take() {
                    self.unfold(folder);
                    return Task::none();
                }
                if let Some((slug, name)) = s.unskipped.take() {
                    self.skip_named(&slug, &name, true);
                    self.notice = Some(Notice::done(format!("“{name}” is skipped again.")));
                    return Task::none();
                }
                if let Some(key) = s.put_away.take() {
                    self.notice = Some(Notice::done("It is back."));
                    return self.event(Event::SetMark(key, Mark::Archived, false));
                }
                if !s.cleared.is_empty() {
                    self.restore_up_next();
                    return Task::none();
                }
                let text = match s.server.waiting.take() {
                    Some(_) => "Nothing was done.",
                    None => "Nothing was removed.",
                };
                s.leaving = None;
                self.notice = Some(Notice::done(text));
            }
            Event::Server(event) => return self.server(event),
            Event::TimeIsUp(id) => {
                if s.leaving.as_ref().is_some_and(|l| l.id == id) {
                    return self.remove_now();
                }
            }
            Event::FeedsRemoved(slugs, result) => return self.feeds_removed(&slugs, result),
            Event::Layout(layout) => {
                self.prefs.layout = layout;
                self.keep_prefs();
            }
            Event::Import => return self.pick_opml(),
            Event::ImportFile(None) => {}
            Event::ImportFile(Some(file)) => {
                s.importing = true;
                self.notice = Some(Notice::done(if s.served() {
                    "Adding the podcasts to your server."
                } else {
                    "Adding the podcasts."
                }));
                return self.call(|c| async move { Event::Imported(c.import_opml(&file).await) });
            }
            Event::Imported(result) => {
                s.importing = false;
                match result {
                    Ok(report) => {
                        self.notice = Some(import_notice(report, s.served()));
                        if s.feeds_known && self.prefs.new_mode != Mode::default() {
                            let known = s.feeds.iter().map(|f| f.slug.clone()).collect();
                            return self.call(|c| async move {
                                let feeds = c.feeds().await;
                                Event::Bulk(BulkEvent::Imported(known, feeds))
                            });
                        }
                        return self.call(|c| async move { Event::Feeds(c.feeds().await) });
                    }
                    Err(e) => self.problem(e),
                }
            }
            Event::Export => return self.export_opml(),
            Event::Exported(Ok(None)) => {}
            Event::Exported(Ok(Some(name))) => {
                self.notice = Some(Notice::done(format!("Saved your podcasts to {name}.")));
            }
            Event::Exported(Err(e)) => self.problem(e),
            Event::SetMark(key, mark, on) => {
                self.set_mark(&key, mark, on);
                self.show_released();
                return self.show_playlist();
            }
            Event::PutAway(key, on) => return self.put_away(key, on),
            Event::CopyLink(key) => return self.copy_link(&key),
            Event::CopyPlace => return self.copy_place(),
            Event::Bookmark => self.bookmark(),
            Event::RemoveBookmark(id) => self.remove_bookmark(id),
            Event::Popup(popup) => {
                // A second press on the same button closes it.
                let open = s.popup.as_ref().is_some_and(|(p, _)| *p == popup);
                s.popup = (!open).then_some((popup, self.pointer));
            }
            Event::ClosePopup => s.popup = None,
            Event::Choose(event) => {
                s.popup = None;
                return self.event(*event);
            }
            Event::Side(side) => s.side = side,
            Event::Read(by) => {
                let Some(now) = &s.now else {
                    return Task::none();
                };
                let last = now.passages.len().saturating_sub(1);
                s.reading = by.map(|by| {
                    let at = s.reading.or(now.passage()).unwrap_or(0);
                    at.saturating_add_signed(by).min(last)
                });
            }
            Event::Speed(speed) => {
                let now = self.effects();
                return self.set_effects(Effects { speed, ..now });
            }
            Event::Effects(new) => return self.set_effects(new),
            Event::Sleep(sleep) => {
                self.sleep = sleep;
                self.apply_volume();
            }
            Event::Volume(volume) => {
                self.prefs.volume = volume;
                self.apply_volume();
            }
            Event::Mute => {
                let volume = if self.prefs.volume > 0.0 {
                    self.loud = self.prefs.volume;
                    0.0
                } else {
                    self.loud
                };
                let _ = self.event(Event::Volume(volume));
                self.keep_prefs();
            }
            Event::ClosePlayer => {
                self.close_player();
                let s = self.session.as_mut();
                if let Some(s) = s.filter(|s| matches!(s.page, Page::Playing | Page::Narration)) {
                    s.page = Page::Podcasts;
                }
            }
            Event::KeepPrefs => self.keep_prefs(),
            Event::Shuffle => self.change_up_next(|list| {
                use std::hash::{BuildHasher, RandomState};
                // Every RandomState has its own random keys.
                let random = RandomState::new();
                list.sort_by_cached_key(|k| random.hash_one(k));
            }),
            Event::Query(q) => s.query = q,
            Event::ClearQuery => {
                // Back to the charts.
                s.query.clear();
                (s.results, s.linked) = (None, None);
                return focus(DISCOVER);
            }
            Event::Search => {
                let q = s.query.trim().to_owned();
                if s.searching {
                    return Task::none();
                }
                if q.is_empty() {
                    // Back to the charts.
                    (s.results, s.linked) = (None, None);
                    return Task::none();
                }
                if let Some(link) = youtube_link(&q) {
                    return self.video(VideoEvent::Look(link));
                }
                s.linked = None;
                if q.starts_with("http://") || q.starts_with("https://") {
                    let feed_url = q;
                    return self.peek(Peek::Open(Show {
                        feed_url,
                        ..Show::default()
                    }));
                }
                s.searching = true;
                return self.call(move |c| async move { Event::Results(c.search(&q).await) });
            }
            Event::Results(result) => {
                s.searching = false;
                match result {
                    Ok(results) => {
                        let covers = show_covers(&results);
                        s.results = Some(results);
                        return self.fetch_covers(covers);
                    }
                    Err(e) => self.problem(e),
                }
            }
            Event::Genre(genre) => {
                (s.genre, s.results, s.linked) = (genre, None, None);
                if s.look != Look::Home || genre.is_some() || s.charts.contains_key(&None) {
                    s.look = Look::Chart;
                }
                s.query.clear();
                return self.load_chart();
            }
            Event::Look(look) => {
                (s.look, s.genre) = (look, None);
                (s.results, s.linked) = (None, None);
                s.query.clear();
                return self.load_chart();
            }
            Event::Suggested(found) => return self.suggested(found),
            Event::Chart(genre, Ok(shows)) => {
                let covers = show_covers(&shows);
                s.charts.insert(genre, shows);
                return self.fetch_covers(covers);
            }
            Event::Chart(genre, Err(e)) => {
                if s.genre == genre {
                    s.chart_error = Some(e.to_string());
                }
            }
            Event::AddFeed(url) => {
                if !s.adding.insert(url.clone()) {
                    return Task::none();
                }
                let mode = self.prefs.new_mode;
                return self.call(move |c| async move {
                    let done = c.add_feed(&url, mode).await;
                    Event::Added(url, done)
                });
            }
            Event::Added(url, result) => {
                s.adding.remove(&url);
                match result {
                    Ok(()) => {
                        let served = s.served();
                        self.podcasts_changed();
                        self.notice = Some(Notice::done(if served {
                            "Podcast added to your server."
                        } else {
                            "You follow this podcast now."
                        }));
                        return self.call(|c| async move { Event::Feeds(c.feeds().await) });
                    }
                    Err(e) => self.problem(e),
                }
            }
            Event::Feeds(Err(e)) => match e {
                // The sidebar and the empty page say so, and the next poll tries again.
                Error::Network(_) if !s.feeds_known => s.online = false,
                Error::Unauthorized(_) => s.refused = true,
                e => self.problem(e),
            },
            // The message about the podcasts already says it.
            Event::Paused(Err(_)) => {}
        }
        Task::none()
    }

    fn fresh_status(&mut self, status: ProcessingStatus) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let ids = |st: &ProcessingStatus| -> BTreeSet<(String, String)> {
            let all = st.jobs.iter().chain(&st.queued_episodes);
            all.map(|j| (j.slug.clone(), j.episode_id.clone()))
                .collect()
        };
        // Rows change state when a job starts, ends or is queued.
        let (before, after) = (ids(&s.status), ids(&status));
        let changed = before != after;
        if before.difference(&after).next().is_some() {
            s.news.hurry();
        }
        s.online = true;
        s.status_problem = None;
        s.status = status;
        let waiting = s.playlists.iter().any(|(p, _)| p.auto_download > 0);
        if changed && (waiting || matches!(s.page, Page::Playlist(_))) {
            // An episode may just have become ready.
            s.index.read_at = None;
        }
        if !s.feeds_known {
            // It was away when the app started.
            return self.call(|c| async move { Event::Feeds(c.feeds().await) });
        }
        if changed {
            let jobs = s.status.jobs.iter().chain(&s.status.queued_episodes);
            let covers = jobs.map(|j| Cover::Episode(j.key())).collect();
            // It may have been cut again while it plays.
            let done = |k: &EpisodeKey| {
                let id = (k.slug.clone(), k.episode_id.clone());
                before.contains(&id) && !after.contains(&id)
            };
            let now = s.now.as_ref().filter(|n| !n.local && done(&n.key));
            let again = now.map(|n| n.key.clone());
            let again = again.map_or(Task::none(), |k| self.load_episode(k));
            return Task::batch([
                again,
                self.fetch_covers(covers),
                self.refresh_episodes(),
                self.refresh_index(),
                self.news_due(),
            ]);
        }
        let chores = if s.awaits_chores() {
            self.load_chores()
        } else {
            Task::none()
        };
        Task::batch([chores, self.refresh_index(), self.news_due()])
    }

    pub(crate) fn download(&mut self, key: EpisodeKey) -> Task<Message> {
        let generation = self.generation;
        let Some(info) = self.remember(&key) else {
            return Task::none();
        };
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        if s.active.contains_key(&key) {
            return Task::none();
        }
        let download = Download {
            path: download_path(&self.dir.join("episodes"), s.client.address(), &key),
            title: info.title.clone(),
            podcast: info.podcast,
            key: key.clone(),
            bytes: 0,
        };
        let (client, title) = (s.client.clone(), info.title);
        let stream = iced::stream::channel(8, async move |mut out| {
            let mut progress = out.clone();
            let k = &download.key;
            let mut shown = 0;
            let result = client
                .download(&k.slug, &k.episode_id, &download.path, |got, total| {
                    // A full channel only means the screen is behind; a later update catches up.
                    if got == 0 || got - shown > 500_000 {
                        shown = got;
                        let _ = progress.try_send(Event::Progress(k.clone(), got, total));
                    }
                })
                .await;
            let _ = out.send(Event::Downloaded(download, result)).await;
        });
        let (task, handle) =
            Task::run(stream, move |event| Message::In(generation, event)).abortable();
        s.active.insert(
            key,
            Active {
                title,
                got: 0,
                total: None,
                _task: handle.abort_on_drop(),
            },
        );
        task
    }

    /// Runs a request and tags the answer with the session it belongs to.
    pub(crate) fn call<F>(&self, f: impl FnOnce(Client) -> F) -> Task<Message>
    where
        F: Future<Output = Event> + Send + 'static,
    {
        let Some(s) = &self.session else {
            return Task::none();
        };
        let generation = self.generation;
        Task::perform(f(s.client.clone()), move |event| {
            Message::In(generation, event)
        })
    }

    pub(crate) fn fetch_covers(&mut self, covers: Vec<Cover>) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let new: Vec<_> = covers
            .into_iter()
            // The listener's own files have none.
            .filter(|c| !matches!(c, Cover::Episode(k) if k.slug == FILES))
            .filter(|c| s.covers_asked.insert(c.clone()))
            .collect();
        let (turns, directory) = (s.cover_turns.clone(), s.directory.clone());
        Task::batch(new.into_iter().map(|cover| {
            let (turns, directory) = (turns.clone(), directory.clone());
            let folder = self.dir.join(artwork::FOLDER);
            self.call(|client| async move {
                let picture = artwork::find(client, directory, turns, folder, &cover).await;
                Event::Artwork(cover, picture)
            })
        }))
    }

    /// The pictures of the chapters of what is playing. Those of another episode are let go of.
    pub(crate) fn fetch_chapter_pictures(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let now = s.now.as_ref();
        let other =
            |c: &Cover| matches!(c, Cover::Chapter(k, _) if now.is_none_or(|n| n.key != *k));
        s.artwork.retain(|c, _| !other(c));
        s.colors.retain(|c, _| !other(c));
        s.covers_asked.retain(|c| !other(c));
        let covers = now.iter().flat_map(|n| {
            let named = n.chapters.iter().filter(|c| !c.image.is_empty());
            named.map(|c| Cover::Chapter(n.key.clone(), c.image.clone()))
        });
        let covers = covers.collect();
        self.fetch_covers(covers)
    }

    /// The download list does not say which episodes have their own cover, so ask for all. The
    /// server answers with the podcast's cover for the others.
    fn fetch_download_covers(&mut self) -> Task<Message> {
        let covers = self.session.iter().flat_map(|s| &s.downloads);
        let covers = covers.map(|d| Cover::Episode(d.key.clone())).collect();
        self.fetch_covers(covers)
    }

    /// Covers for the rows on screen, for episodes that have their own.
    pub(crate) fn fetch_episode_covers(&mut self) -> Task<Message> {
        let Some(s) = &self.session else {
            return Task::none();
        };
        let slug = s.list_slug();
        let covers = s.visible_episodes().iter();
        let covers = covers.filter(|e| e.artwork_thumb_url.is_some());
        let covers = covers.map(|e| Cover::Episode(e.key(slug))).collect();
        Task::batch([self.fetch_covers(covers), self.fetch_waves()])
    }

    pub(crate) fn fetch_listed_covers(&mut self) -> Task<Message> {
        let lists = self.session.iter();
        let keys = lists.flat_map(|s| {
            let marked = s.bookmarks.iter().map(|b| &b.key);
            let mine = s.up_next.iter().chain(&s.unfinished).chain(&s.starred);
            mine.chain(marked).chain(s.now.as_ref().map(|n| &n.key))
        });
        let covers = keys.map(|k| Cover::Episode(k.clone())).collect();
        Task::batch([self.fetch_covers(covers), self.fetch_waves()])
    }

    /// Asks once per session. What was saved earlier is shown meanwhile, or instead.
    pub(crate) fn load_show(&mut self, slug: &str) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let Some(feed) = s.feeds.iter().find(|f| f.slug == slug).cloned() else {
            return Task::none();
        };
        if s.shows.contains_key(slug) {
            return Task::none();
        }
        let show = EpisodeKey {
            slug: slug.to_owned(),
            episode_id: String::new(),
        };
        self.read_details(show);
        self.call(|c| async move {
            let details = c.show_details(&feed).await;
            Event::ShowDetails(feed.slug, details)
        })
    }

    pub(crate) fn load_episode(&mut self, key: EpisodeKey) -> Task<Message> {
        self.read_details(key.clone());
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let Some(feed) = s.feeds.iter().find(|f| f.slug == key.slug).cloned() else {
            return Task::none();
        };
        s.loading |= s.page == Page::Episode(key.clone());
        self.call(|c| async move {
            let details = c.episode_details(&feed, &key.episode_id).await;
            Event::EpisodeDetails(key, details)
        })
    }

    /// Fetches what was saved on this PC, unless there is something newer already.
    fn read_details(&mut self, key: EpisodeKey) {
        let (Some(s), Some(db)) = (&mut self.session, &self.store) else {
            return;
        };
        if s.details.contains_key(&key) {
            return;
        }
        match db.details(s.client.address(), &key) {
            Ok(Some(d)) => {
                s.details.insert(key, d);
            }
            Ok(None) => {}
            Err(e) => self.problem(e),
        }
    }

    fn save_show(&mut self, slug: &str) {
        let Some(s) = &self.session else { return };
        let saved = s.downloads.iter().map(|d| d.key.clone());
        let mut keys: Vec<_> = saved.filter(|k| k.slug == slug).collect();
        keys.push(EpisodeKey {
            slug: slug.to_owned(),
            episode_id: String::new(),
        });
        for key in keys {
            self.save_details(&key);
        }
    }

    fn save_details(&mut self, key: &EpisodeKey) {
        let (Some(s), Some(db)) = (&self.session, &self.store) else {
            return;
        };
        let Some(d) = s.details_of(key) else { return };
        if let Err(e) = db.save_details(s.client.address(), key, &d) {
            self.problem(e);
        }
    }

    fn load_chart(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        s.chart_error = None;
        let genre = s.genre;
        if s.charts.contains_key(&genre) {
            return Task::none();
        }
        let Some(directory) = s.directory.clone() else {
            s.chart_error = Some("The podcast directory is not available.".into());
            return Task::none();
        };
        self.call(move |_| async move { Event::Chart(genre, directory.top(COUNTRY, genre).await) })
    }

    fn episode_count(&self) -> u64 {
        self.session.as_ref().map_or(0, |s| s.episodes.len() as u64)
    }

    fn load_episodes(&mut self, offset: u64) -> Task<Message> {
        self.fetch_episodes(offset, PAGE_SIZE)
    }

    fn load_chores(&mut self) -> Task<Message> {
        self.call(|c| async move { Event::Chores(c.chores().await) })
    }

    /// Reloads the rows already on screen, so their state is current.
    pub(crate) fn refresh_episodes(&mut self) -> Task<Message> {
        if let Some(s) = &mut self.session
            && s.page == Page::NewReleases
        {
            s.loading = true;
            let asked = std::mem::replace(&mut s.releases_asked, true);
            if s.released.is_empty()
                && let Some(store) = &self.store
                && let Ok(known) = store.newest(s.client.address(), RELEASES_PER_FEED)
            {
                s.released = known;
            }
            self.show_released();
            let covers = self.fetch_episode_covers();
            if asked {
                return covers;
            }
            let store = self.store.clone();
            let new = self.call(|c| async move {
                let new = c.new_releases(RELEASES_PER_FEED).await;
                if let (Ok(new), Some(store)) = (&new, store) {
                    // Only makes the next start faster.
                    let _ = store.save_catalog(c.address(), None, new);
                }
                Event::Released(new)
            });
            return Task::batch([covers, new]);
        }
        if let Some(Page::Episode(key)) = self.session.as_ref().map(|s| s.page.clone()) {
            return self.load_episode(key);
        }
        if let Some(Page::Playlist(_)) = self.session.as_ref().map(|s| s.page.clone()) {
            return self.show_playlist();
        }
        if self.session.as_ref().map(|s| &s.page) == Some(&Page::Processing) {
            return Task::batch([
                self.call(|c| async move { Event::Trouble(c.trouble().await) }),
                self.load_chores(),
            ]);
        }
        let shown = self.episode_count().clamp(PAGE_SIZE.into(), 500) as u32;
        self.fetch_episodes(0, shown)
    }

    fn fetch_episodes(&mut self, offset: u64, limit: u32) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let Some(query) = s.episode_query() else {
            return Task::none();
        };
        s.loading = true;
        self.call(move |c| async move {
            let result = c.episodes(&query, offset, limit).await;
            Event::Episodes {
                query,
                offset,
                result,
            }
        })
    }

    pub(crate) fn reload_downloads(&mut self) {
        let (Some(s), Some(store)) = (&mut self.session, &self.store) else {
            return;
        };
        match store.downloads(s.client.address()) {
            Ok(list) => s.downloads = list,
            Err(e) => self.problem(e),
        }
        // A copy may have other cuts than what the server has.
        self.reload_bookmarks();
    }

    /// Puts the icon beside the clock, or takes it away.
    pub(crate) fn follow_tray(&mut self) {
        let Some(outside) = self.outside.clone() else {
            return;
        };
        if !self.prefs.background {
            self.tray = None;
        } else if self.tray.is_none() {
            self.tray = Tray::start(&crate::once::name(), move |click| {
                // Fails only while the app is closing.
                let _ = outside.unbounded_send(Message::Tray(click));
            });
            if self.tray.is_none() {
                self.problem("Windows has no place beside the clock for SubCast right now.");
            }
        }
    }

    pub(crate) fn problem(&mut self, e: impl ToString) {
        self.notice = Some(Notice::problem(e));
    }
}

/// Windows says dark or nothing at all, which counts as dark.
fn system_look(mode: iced::theme::Mode) -> Message {
    more(More::SystemLight(mode == iced::theme::Mode::Light))
}

fn checked_notice(found: Checked, served: bool) -> Notice {
    let new = match found.new {
        0 => "No new episodes.".to_owned(),
        n => format!("Found {}.", crate::format::count(n as usize, "new episode")),
    };
    if found.failed == 0 {
        return Notice::done(new);
    }
    let failed = crate::format::count(found.failed as usize, "podcast");
    let who = if served { "The server" } else { "The app" };
    Notice::problem(format!("{new} {who} could not read {failed}."))
}

fn import_notice(r: ImportReport, served: bool) -> Notice {
    let mut text = match r.imported {
        0 => "No podcast was added.".to_owned(),
        n => format!("Added {}.", crate::format::count(n as usize, "podcast")),
    };
    if r.skipped > 0 {
        let there = if served { "on your server" } else { "there" };
        text += &format!(" {} already {there}.", r.skipped);
    }
    if r.failed > 0 {
        text += &format!(" {} could not be added.", r.failed);
    }
    Notice {
        problem: r.failed > 0,
        ..Notice::done(text)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
