//! Everything SubCast needs from a MinusPod server, with no UI code.

pub mod admin;
#[cfg(target_os = "android")]
pub mod android;
mod bring;
mod chapter_choice;
mod chapter_marks;
mod chores;
mod client;
mod close;
mod delete;
mod details;
mod directory;
mod early;
mod error;
mod evening;
mod library;
mod minuspod_sync;
mod missed;
mod model;
mod narration;
mod notes;
mod only_sound;
mod preview;
mod progress;
mod publishers;
mod remote;
mod review;
mod sign_in;
mod spectrum;
mod store;
mod suggest;
mod sync;
mod things;
mod tint;
mod trouble;
mod update;
mod versions;
mod videos;
mod wave;
mod when;
mod work;
mod work_done;

pub use bring::{Brought, bring_along, still_to_bring};
pub use chapter_choice::{chapter_at, chapter_jump, chapters_length, same_chapter};
pub use chapter_marks::{Marks, Tab, TabStyle, Time, chapter_marks};
pub use chores::Chore;
pub use client::{Client, Token};
pub use close::{close_times, close_up, close_view};
pub use delete::{DeleteReport, DeleteTarget, delete};
pub use details::{Chapter, Details, Link, Person, Segment, ShowDetails};
pub use directory::{Directory, GENRE_COLORS, GENRES};
pub use early::{Early, EarlyReader, EarlyRules, EarlyState, Settled, settle_early};
pub use error::{Error, Result};
pub use evening::{Evened, even_out, is_evening, settle_evening};
pub use library::{
    Day, FILES, Found, Heard, ListSort, MostHeard, Playlist, Rules, Spoken, Stats, refresh_catalog,
    rewind_after, wanted_downloads,
};
pub use missed::{LONGEST_AD, SHORTEST_AD, Spot, Spots, ad_spots, wait_until_cut};
pub use model::*;
pub use narration::{Passage, passages};
pub use only_sound::OnlySound;
pub use preview::{Preview, PreviewEpisode};
pub use progress::{Fact, Step, StepState};
pub use publishers::PUBLISHERS;
pub use remote::{Remote, RemoteReader};
pub use review::{Cut, CutKind, CutPage, Recuts};
pub use spectrum::{Spectrum, spectrum, spectrum_near};
pub use store::{
    Bookmark, Download, EpisodeInfo, EpisodeKey, Listened, Mark, Store, download_path, put_back,
};
pub use suggest::{Suggestion, feed_id, genre_of, suggest, today};
pub use sync::sync;
pub use tint::{CoverColor, CoverPaint, Rgb, cover_color, cover_paint};
pub use trouble::{FailedEpisode, StuckFeed, Trouble};
pub use update::{Kind as UpdateKind, Release, Updates};
pub use versions::{Sound, Version, look_at_version};
pub use videos::{SavedVideo, VIDEOS, Video, VideoKind, youtube_link};
pub use wave::{Wave, wave};
pub use when::{local_time, local_zone, seconds};
pub use work::{Checked, Redo};
pub use work_done::{Found as FoundAd, LogLine, Run, RunLog};
