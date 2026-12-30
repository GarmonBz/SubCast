//! What is set for single podcasts. How they sound, what is skipped and when they are archived is the
//! same on all devices. What new episodes start is up to each PC.

use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
};

use iced::Task;
use minuspod_core::EpisodeKey;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::app::{App, Message, Session};

/// What the shared settings of podcasts are called on all devices.
const PODCAST: &str = "podcast";
const FILE: &str = "podcasts.json";
/// The most that can be skipped at either end.
pub const MOST: u32 = 600;

/// How something sounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effects {
    pub speed: f32,
    pub trim: bool,
    pub boost: bool,
}

/// When the played episodes of one podcast are archived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Archive {
    #[default]
    AsEverywhere,
    Never,
    /// After this many hours.
    After(u32),
}

/// What is set for one podcast.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Own {
    pub here: Here,
    pub archive: Archive,
    /// Seconds that are left out at the start and the end of each episode.
    pub first: u32,
    pub last: u32,
    /// None for the same as everywhere.
    pub effects: Option<Effects>,
}

/// The part that only counts on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Here {
    /// Tells about new episodes.
    pub notify: bool,
    /// Puts new episodes at the end of Up next.
    pub queue: bool,
    /// How many of its newest episodes are kept on this PC.
    pub download: u32,
}

impl Here {
    /// New episodes are looked out for one by one.
    pub fn watched(self) -> bool {
        self.notify || self.queue
    }
}

impl Own {
    /// What the other devices get to know. None if nothing is set.
    fn shared(&self) -> Option<Value> {
        let mut all = Map::new();
        match self.archive {
            Archive::AsEverywhere => None,
            Archive::Never => all.insert("archive".into(), json!(-1)),
            Archive::After(hours) => all.insert("archive".into(), json!(hours)),
        };
        if let Some(e) = self.effects {
            // A float has digits that nobody chose.
            let speed = (f64::from(e.speed) * 100.0).round() / 100.0;
            all.insert("speed".into(), json!(speed));
            all.insert("trim".into(), json!(e.trim));
            all.insert("boost".into(), json!(e.boost));
        }
        if all.is_empty() && self.first == 0 && self.last == 0 {
            return None;
        }
        all.insert("first".into(), json!(self.first));
        all.insert("last".into(), json!(self.last));
        Some(Value::Object(all))
    }

    fn read(here: Here, v: &Value) -> Self {
        let seconds = |name: &str| v[name].as_i64().unwrap_or(0).clamp(0, MOST.into()) as u32;
        let effects = v["speed"].as_f64().map(|speed| Effects {
            speed: speed.clamp(0.5, 3.0) as f32,
            trim: v["trim"] == true,
            boost: v["boost"] == true,
        });
        Self {
            here,
            archive: match v["archive"].as_i64() {
                None => Archive::AsEverywhere,
                Some(hours) => u32::try_from(hours).map_or(Archive::Never, Archive::After),
            },
            first: seconds("first"),
            last: seconds("last"),
            effects,
        }
    }
}

/// What is known of a podcast's episodes: when the newest came out, and which new ones are not ready.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Seen {
    pub latest: f64,
    pub waiting: BTreeSet<String>,
}

/// What this PC keeps to itself about the podcasts of one server.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OnThisPc {
    podcasts: HashMap<String, Here>,
    pub seen: HashMap<String, Seen>,
    /// The podcast and the id of episodes that were downloaded by themselves.
    pub automatic: BTreeSet<(String, String)>,
}

fn read_all(dir: &Path) -> HashMap<String, OnThisPc> {
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

impl Session {
    pub fn own(&self, slug: &str) -> Own {
        self.own.get(slug).copied().unwrap_or_default()
    }

    /// Whether this episode came by itself, by the settings of its podcast.
    pub fn came_by_itself(&self, key: &EpisodeKey) -> bool {
        let id = (key.slug.clone(), key.episode_id.clone());
        self.on_this_pc.automatic.contains(&id)
    }
}

impl App {
    /// Reads what is set for the podcasts of this server, here or on another device.
    pub(crate) fn load_own(&mut self) {
        let shared = self.try_store(|db, server| db.settings(server, PODCAST));
        let Some(s) = &mut self.session else { return };
        if !std::mem::replace(&mut s.own_read, true) {
            let mut all = read_all(&self.dir);
            s.on_this_pc = all.remove(s.client.address()).unwrap_or_default();
        }
        let shared = shared.unwrap_or_default();
        let slugs = s.on_this_pc.podcasts.keys().chain(shared.keys());
        let all = slugs.map(|slug| {
            let here = s.on_this_pc.podcasts.get(slug).copied();
            let json = shared.get(slug).and_then(|j| serde_json::from_str(j).ok());
            let own = Own::read(here.unwrap_or_default(), &json.unwrap_or_default());
            (slug.clone(), own)
        });
        s.own = all.collect();
        let skipped = self.try_store(|db, server| db.all_skipped_chapters(server));
        if let (Some(s), Some(skipped)) = (&mut self.session, skipped) {
            s.skipped = skipped;
        }
        self.apply_effects();
        self.refresh_plays();
    }

    pub(crate) fn keep_on_this_pc(&mut self) {
        let Some(s) = &self.session else { return };
        let mut all = read_all(&self.dir);
        all.insert(s.client.address().to_owned(), s.on_this_pc.clone());
        let saved = serde_json::to_string_pretty(&all).map_err(std::io::Error::other);
        let saved = saved.and_then(|text| {
            std::fs::create_dir_all(&self.dir)?;
            // Under another name first, so that it is never half written.
            let part = self.dir.join("podcasts.part");
            std::fs::write(&part, text)?;
            std::fs::rename(part, self.dir.join(FILE))
        });
        if let Err(e) = saved {
            self.problem(format!("Could not save the podcast's settings. {e}"));
        }
    }

    pub(crate) fn set_own(&mut self, slug: &str, new: Own) -> Task<Message> {
        self.set_owns(vec![(slug.to_owned(), new)])
    }

    pub(crate) fn set_owns(&mut self, all: Vec<(String, Own)>) -> Task<Message> {
        let (mut here, mut share, mut sound, mut archive, mut news) = Default::default();
        for (slug, new) in all {
            let Some(s) = &mut self.session else { break };
            let old = s.own(&slug);
            if old == new {
                continue;
            }
            s.own.insert(slug.clone(), new);
            if old.here != new.here {
                here = true;
                s.on_this_pc.podcasts.insert(slug.clone(), new.here);
                // Who was not watched for a while starts anew, or everything since then would be
                // news.
                if new.here.watched() && !old.here.watched() {
                    s.on_this_pc.seen.remove(&slug);
                    news = true;
                }
                news |= old.here.download != new.here.download;
            }
            let shared = new.shared();
            if old.shared() != shared {
                share = true;
                let json = shared.map(|v| v.to_string());
                self.try_store(|db, server| {
                    db.save_setting(server, PODCAST, &slug, json.as_deref())
                });
            }
            sound |= old.effects != new.effects;
            archive |= old.archive != new.archive;
        }
        if here {
            self.keep_on_this_pc();
        }
        if share {
            self.sync_soon();
        }
        if sound {
            self.apply_effects();
        }
        if archive {
            self.auto_archive();
        }
        if news {
            return self.look_for_news();
        }
        Task::none()
    }

    fn sounding(&self) -> Option<(&str, Option<Effects>)> {
        let s = self.session.as_ref()?;
        let slug = s.now.as_ref()?.key.slug.as_str();
        Some((slug, s.own(slug).effects))
    }

    pub(crate) fn usual_effects(&self) -> Effects {
        Effects {
            speed: self.prefs.speed,
            trim: self.prefs.trim,
            boost: self.prefs.boost,
        }
    }

    /// How a podcast sounds.
    pub fn effects_of(&self, slug: &str) -> Effects {
        let own = self.session.as_ref().and_then(|s| s.own(slug).effects);
        own.unwrap_or_else(|| self.usual_effects())
    }

    /// How the player sounds now.
    pub fn effects(&self) -> Effects {
        let own = self.sounding().and_then(|(_, own)| own);
        own.unwrap_or_else(|| self.usual_effects())
    }

    /// The podcast in the player, if it has its own sound.
    pub fn sounds_apart(&self) -> Option<&str> {
        self.sounding()
            .and_then(|(slug, own)| own.is_some().then_some(slug))
    }

    /// Changes it for the podcast that plays if it has its own sound, or else for all others.
    pub(crate) fn set_effects(&mut self, new: Effects) -> Task<Message> {
        if let Some(slug) = self.sounds_apart().map(str::to_owned) {
            let own = self.session.as_ref().map(|s| s.own(&slug));
            let effects = Some(new);
            return self.set_own(
                &slug,
                Own {
                    effects,
                    ..own.unwrap_or_default()
                },
            );
        }
        let p = &mut self.prefs;
        (p.speed, p.trim, p.boost) = (new.speed, new.trim, new.boost);
        self.apply_effects();
        self.keep_prefs();
        Task::none()
    }

    pub(crate) fn apply_effects(&self) {
        let e = self.effects();
        self.audio.set_speed(e.speed);
        self.audio.set_trim(e.trim);
        self.audio.set_boost(e.boost);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_written_as_the_phone_writes_them() {
        assert_eq!(Own::default().shared(), None);
        let here = Here {
            notify: true,
            queue: true,
            download: 3,
        };
        // Nobody else needs to know what this PC does with new episodes.
        assert_eq!(
            Own {
                here,
                ..Own::default()
            }
            .shared(),
            None
        );
        let own = Own {
            here,
            archive: Archive::Never,
            first: 30,
            last: 5,
            effects: Some(Effects {
                speed: 1.4,
                trim: true,
                boost: false,
            }),
        };
        let json = json!({ "first": 30, "last": 5, "archive": -1, "speed": 1.4, "trim": true, "boost": false });
        assert_eq!(own.shared(), Some(json.clone()));
        assert_eq!(Own::read(here, &json), own);
        let after = json!({ "first": 9000, "last": -4, "archive": 48, "speed": 9 });
        let read = Own::read(Here::default(), &after);
        assert_eq!((read.first, read.last), (MOST, 0));
        assert_eq!(read.archive, Archive::After(48));
        assert_eq!(read.effects.unwrap().speed, 3.0);
        assert_eq!(Own::read(here, &Value::Null).shared(), None);
    }
}
