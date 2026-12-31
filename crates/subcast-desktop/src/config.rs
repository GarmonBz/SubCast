//! The server address lives in a settings file. The token lives in Windows Credential Manager.

use std::path::{Path, PathBuf};

use minuspod_core::{Mode, PUBLISHERS, Sort, Token};
use serde::{Deserialize, Serialize};

use crate::source::Source;

const NAME: &str = "SubCast";
/// What the app was called at first. Its data and token are taken over.
const OLD_NAME: &str = "MinusPlay";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    server: Option<String>,
    /// None in files from before there was a choice.
    #[serde(default)]
    source: Option<Source>,
    #[serde(default)]
    sync: Option<SyncService>,
    /// The one for podcasts that come straight from the publishers.
    #[serde(default)]
    own_sync: Option<SyncService>,
    #[serde(default)]
    prefs: Prefs,
}

/// How the listener likes things.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub speed: f32,
    /// Shortens the pauses between words.
    pub trim: bool,
    /// Makes quiet voices louder.
    pub boost: bool,
    /// From 0 to 1.
    pub volume: f32,
    pub layout: Layout,
    /// The size of the window while it is not maximized.
    pub window: (f32, f32),
    pub maximized: bool,
    pub look: Look,
    pub accent: Accent,
    /// Seconds the skip buttons jump.
    pub skip_back: u32,
    pub skip_forward: u32,
    /// Goes on with the list an episode was started from once Up next is empty.
    pub autoplay: bool,
    /// Goes back a little when an episode goes on after a long pause.
    pub rewind: bool,
    /// The next and previous keys jump to chapters.
    pub chapter_keys: bool,
    /// Hours after which a played episode is archived.
    pub archive_after: Option<u32>,
    pub archive_starred: bool,
    pub show_archived: bool,
    /// How the episodes of every podcast are listed.
    pub sort: Sort,
    /// What the server does with podcasts that are added here.
    pub new_mode: Mode,
    /// Puts the listener's own files in Up next when they are added.
    pub queue_files: bool,
    pub delete_played_files: bool,
    pub order: Order,
    /// Closing the window leaves SubCast beside the clock.
    pub background: bool,
    /// The player shows the tones of an episode in place of how loud it is.
    pub spectrum: bool,
}

/// The colour of buttons, links and whatever plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    Blue,
    Green,
    Red,
    Purple,
}

/// Dark or light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Look {
    #[default]
    Dark,
    Light,
    /// Whatever Windows is set to.
    System,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            speed: 1.0,
            trim: false,
            boost: false,
            volume: 1.0,
            layout: Layout::default(),
            window: (1280.0, 820.0),
            maximized: false,
            look: Look::default(),
            accent: Accent::default(),
            skip_back: 10,
            skip_forward: 30,
            autoplay: false,
            rewind: true,
            chapter_keys: false,
            archive_after: None,
            archive_starred: false,
            show_archived: true,
            sort: Sort::default(),
            new_mode: Mode::default(),
            queue_files: false,
            delete_played_files: false,
            order: Order::default(),
            background: false,
            spectrum: false,
        }
    }
}

/// The order of the podcasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Order {
    #[default]
    Server,
    Name,
    Newest,
    Played,
}

impl Order {
    pub const ALL: [Self; 4] = [Self::Server, Self::Name, Self::Newest, Self::Played];
}

impl std::fmt::Display for Order {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Server => "As on the server",
            Self::Name => "By name",
            Self::Newest => "Newest episode",
            Self::Played => "Recently played",
        })
    }
}

/// How the podcasts are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Tiles,
    List,
    Details,
}

#[derive(Debug, Serialize, Deserialize)]
struct SyncService {
    /// The MinusPod server whose progress goes there.
    server: String,
    address: String,
    /// MinusPod's own sync is used instead. The service is kept for going back.
    #[serde(default)]
    resting: bool,
}

/// Where settings, the download list and episodes are kept. SUBCAST_DATA_DIR overrides it.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SUBCAST_DATA_DIR") {
        return dir.into();
    }
    adopt(&dirs::data_local_dir().unwrap_or_default())
}

/// Renames the folder from before the app got its name. If that fails, because the old app is
/// still open, the old folder is used once more so that nothing seems lost.
fn adopt(parent: &Path) -> PathBuf {
    let (dir, old) = (parent.join(NAME), parent.join(OLD_NAME));
    if !dir.exists() && old.exists() && std::fs::rename(&old, &dir).is_err() {
        return old;
    }
    dir
}

/// The folder that downloads made under the old name were saved in.
pub fn old_data_dir(dir: &Path) -> Option<PathBuf> {
    (dir.file_name()? == NAME).then(|| dir.with_file_name(OLD_NAME))
}

pub fn load_server(dir: &Path) -> Option<String> {
    load(dir).server
}

/// None until the listener has chosen.
pub fn load_source(dir: &Path) -> Option<Source> {
    let saved = load(dir);
    let server = saved.server.map(|_| Source::Server);
    // A server that was forgotten cannot be the source.
    match saved.source {
        Some(Source::Publishers) => Some(Source::Publishers),
        _ => server,
    }
}

pub fn save_source(dir: &Path, source: Option<Source>) -> Result<(), String> {
    save(
        dir,
        &Settings {
            source,
            ..load(dir)
        },
    )
}

pub fn load_prefs(dir: &Path) -> Prefs {
    let mut prefs = load(dir).prefs;
    // The file can be edited by hand.
    prefs.speed = prefs.speed.clamp(0.5, 3.0);
    prefs.volume = prefs.volume.clamp(0.0, 1.0);
    prefs.skip_back = prefs.skip_back.clamp(1, 600);
    prefs.skip_forward = prefs.skip_forward.clamp(1, 600);
    prefs
}

pub fn save_prefs(dir: &Path, prefs: Prefs) -> Result<(), String> {
    let saved = load(dir);
    if saved.prefs == prefs {
        return Ok(());
    }
    save(dir, &Settings { prefs, ..saved })
}

/// The sync service that the user set up for this MinusPod server, and whether MinusPod's own sync
/// has taken its place.
pub fn load_sync(dir: &Path, server: &str) -> Option<(String, bool)> {
    let saved = load(dir);
    let sync = if server == PUBLISHERS {
        saved.own_sync
    } else {
        saved.sync
    };
    let sync = sync.filter(|s| s.server == server);
    sync.map(|s| (s.address, s.resting))
}

pub fn save_sync(dir: &Path, server: &str, service: Option<(&str, bool)>) -> Result<(), String> {
    let sync = service.map(|(address, resting)| SyncService {
        server: server.to_owned(),
        address: address.to_owned(),
        resting,
    });
    let saved = load(dir);
    let settings = if server == PUBLISHERS {
        Settings {
            own_sync: sync,
            ..saved
        }
    } else {
        Settings { sync, ..saved }
    };
    save(dir, &settings)
}

fn load(dir: &Path) -> Settings {
    let text = std::fs::read_to_string(dir.join("settings.json")).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_server(dir: &Path, server: Option<&str>) -> Result<(), String> {
    let server = server.map(str::to_owned);
    save(
        dir,
        &Settings {
            server,
            ..load(dir)
        },
    )
}

fn save(dir: &Path, settings: &Settings) -> Result<(), String> {
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(dir.join("settings.json"), text))
        .map_err(|e| format!("Could not save settings. {e}"))
}

pub fn load_token(server: &str) -> Option<Token> {
    let saved = |name| keyring::Entry::new(name, server).ok()?.get_password().ok();
    Token::new(&saved(NAME).or_else(|| saved(OLD_NAME))?)
}

/// Saves the token, or removes a saved one when there is none.
pub fn save_token(server: &str, token: Option<&Token>) -> Result<(), String> {
    let entry = keyring::Entry::new(NAME, server).map_err(|e| e.to_string())?;
    let result = match token {
        Some(token) => entry.set_password(token.expose()),
        None => match entry.delete_credential() {
            Err(keyring::Error::NoEntry) => Ok(()),
            other => other,
        },
    };
    result.map_err(|e| format!("Windows Credential Manager refused the token. {e}"))?;
    // Only now, so that the token is never lost. There usually is no old one.
    if let Ok(old) = keyring::Entry::new(OLD_NAME, server) {
        let _ = old.delete_credential();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_from_before_the_rename_is_taken_over_once() {
        let parent = tempfile::tempdir().unwrap();
        let (new, old) = (parent.path().join(NAME), parent.path().join(OLD_NAME));
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("settings.json"), "x").unwrap();
        assert_eq!(adopt(parent.path()), new);
        assert!(new.join("settings.json").exists() && !old.exists());
        // An old folder that shows up later never replaces the current one.
        std::fs::create_dir(&old).unwrap();
        assert_eq!(adopt(parent.path()), new);
        assert!(new.join("settings.json").exists() && old.exists());
        assert_eq!(old_data_dir(&new), Some(old));
    }
}
