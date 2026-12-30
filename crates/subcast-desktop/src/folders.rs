//! Podcasts kept together, on all devices.

use std::{collections::HashMap, hash::BuildHasher};

use iced::Task;
use minuspod_core::Feed;
use serde::{Deserialize, Serialize};

use crate::{
    app::{App, Event, Message, Notice, Page, Session},
    config::Order,
};

const FOLDER: &str = "folder";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Folder {
    #[serde(skip)]
    pub id: String,
    pub name: String,
    /// The number of its colour.
    #[serde(default, rename = "colour")]
    pub color: usize,
    #[serde(rename = "podcasts")]
    pub slugs: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum FolderEvent {
    /// Opens the editor for a new folder with these podcasts.
    New(Vec<String>),
    Edit(String),
    Name(String),
    Color(usize),
    Tick(String, bool),
    Save,
    Cancel,
    Delete(String),
    /// Puts podcasts into a folder, or into none.
    Put(Vec<String>, Option<String>),
    Order(Order),
}

/// What stands in the list of podcasts.
#[derive(Debug, PartialEq)]
pub enum Shelf<'a> {
    Folder(&'a Folder, Vec<&'a Feed>),
    Single(&'a Feed),
}

fn plain(name: &str) -> String {
    let name = name.trim().to_lowercase();
    name.strip_prefix("the ").unwrap_or(&name).to_owned()
}

/// In the order that decides where a podcast is that two devices put in different folders.
fn sort(folders: &mut [Folder]) {
    folders.sort_by_cached_key(|f| (plain(&f.name), f.id.clone()));
}

fn ordered<'a>(mut feeds: Vec<&'a Feed>, by: Order, played: &[&str]) -> Vec<&'a Feed> {
    match by {
        Order::Server => {}
        Order::Name => feeds.sort_by_cached_key(|f| plain(f.name())),
        Order::Newest => feeds.sort_by(|a, b| b.last_episode_date.cmp(&a.last_episode_date)),
        Order::Played => feeds.sort_by_cached_key(|f| {
            let place = played.iter().position(|slug| *slug == f.slug);
            place.unwrap_or(usize::MAX)
        }),
    }
    feeds
}

/// A folder stands where its first podcast would, or before all podcasts in the server's order.
/// `folders` have to be sorted, and `played` are the podcasts heard, the last one first.
pub fn shelves<'a>(
    feeds: Vec<&'a Feed>,
    folders: &'a [Folder],
    by: Order,
    played: &[&str],
) -> Vec<Shelf<'a>> {
    let mut home: HashMap<&str, usize> = HashMap::new();
    for (i, f) in folders.iter().enumerate() {
        for slug in &f.slugs {
            home.entry(slug).or_insert(i);
        }
    }
    let mut boxes: Vec<_> = folders.iter().map(|f| Some((f, Vec::new()))).collect();
    let feeds = ordered(feeds, by, played);
    for f in &feeds {
        if let Some(Some((_, inside))) = home.get(f.slug.as_str()).map(|i| &mut boxes[*i]) {
            inside.push(*f);
        }
    }
    let shelf = |(folder, inside)| Shelf::Folder(folder, inside);
    let single = |f: &&Feed| !home.contains_key(f.slug.as_str());
    match by {
        Order::Server | Order::Name => {
            let singles = feeds.iter().copied().filter(single).map(Shelf::Single);
            let mut all: Vec<_> = boxes.into_iter().flatten().map(shelf).collect();
            all.extend(singles);
            if by == Order::Name {
                all.sort_by_cached_key(|s| match s {
                    Shelf::Folder(f, _) => plain(&f.name),
                    Shelf::Single(f) => plain(f.name()),
                });
            }
            all
        }
        Order::Newest | Order::Played => {
            let mut all = Vec::new();
            for f in feeds {
                match home.get(f.slug.as_str()) {
                    Some(i) => all.extend(boxes[*i].take().map(shelf)),
                    None => all.push(Shelf::Single(f)),
                }
            }
            // The empty ones.
            all.extend(boxes.into_iter().flatten().map(shelf));
            all
        }
    }
}

/// What changes when these podcasts go into this folder, or into none. A podcast is in one folder at
/// most.
fn moved(folders: &[Folder], slugs: &[String], to: Option<&str>) -> Vec<Folder> {
    let after = folders.iter().map(|f| {
        let mut new = f.clone();
        if to == Some(f.id.as_str()) {
            let more = slugs.iter().filter(|s| !f.slugs.contains(s));
            new.slugs.extend(more.cloned());
        } else {
            new.slugs.retain(|s| !slugs.contains(s));
        }
        new
    });
    let changed = after.zip(folders).filter(|(new, old)| new != *old);
    changed.map(|(new, _)| new).collect()
}

fn new_id() -> String {
    // Every RandomState has its own random keys.
    let random = || std::hash::RandomState::new().hash_one(0);
    format!("{:016x}{:016x}", random(), random())
}

impl Session {
    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    /// The folder that a podcast is in.
    pub fn folder_of(&self, slug: &str) -> Option<&Folder> {
        let mut all = self.folders.iter();
        all.find(|f| f.slugs.iter().any(|s| s == slug))
    }

    /// The podcasts without those that are about to go.
    pub fn staying(&self) -> Vec<&Feed> {
        let leaving = |f: &&Feed| {
            let slugs = self.leaving.iter().flat_map(|l| &l.slugs);
            !slugs.into_iter().any(|slug| *slug == f.slug)
        };
        self.feeds.iter().filter(leaving).collect()
    }

    /// What the open page of podcasts or of a folder lists.
    pub fn shelves(&self, by: Order) -> Vec<Shelf<'_>> {
        let played: Vec<_> = self.history.iter().map(|h| h.key.slug.as_str()).collect();
        let all = shelves(self.staying(), &self.folders, by, &played);
        let Page::Folder(id) = &self.page else {
            return all;
        };
        let inside = all.into_iter().find_map(|shelf| match shelf {
            Shelf::Folder(f, inside) if f.id == *id => Some(inside),
            _ => None,
        });
        let inside = inside.unwrap_or_default().into_iter();
        inside.map(Shelf::Single).collect()
    }

    /// The podcasts that can be ticked on the open page. Those in folders are not seen there.
    pub fn tickable(&self) -> Vec<String> {
        let all = self.shelves(Order::Server).into_iter();
        all.filter_map(|shelf| match shelf {
            Shelf::Single(f) => Some(f.slug.clone()),
            Shelf::Folder(..) => None,
        })
        .collect()
    }
}

impl App {
    pub(crate) fn load_folders(&mut self) {
        let found = self.try_store(|db, server| db.settings(server, FOLDER));
        let (Some(s), Some(found)) = (&mut self.session, found) else {
            return;
        };
        // Another version of the app may have written something else.
        let read = |(id, json): (String, String)| {
            let folder: Folder = serde_json::from_str(&json).ok()?;
            Some(Folder { id, ..folder })
        };
        s.folders = found.into_iter().filter_map(read).collect();
        sort(&mut s.folders);
    }

    fn save_folders(&mut self, all: &[Folder]) {
        self.try_store(|db, server| {
            for f in all {
                let json = serde_json::to_string(f).unwrap_or_default();
                db.save_setting(server, FOLDER, &f.id, Some(&json))?;
            }
            Ok(())
        });
        self.load_folders();
        self.sync_soon();
    }

    /// Brings a deleted folder back.
    pub(crate) fn unfold(&mut self, folder: Folder) {
        self.notice = Some(Notice::done(format!("The folder {} is back.", folder.name)));
        self.save_folders(&[folder]);
    }

    pub(crate) fn folder_event(&mut self, event: FolderEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        match event {
            FolderEvent::New(slugs) => {
                let id = new_id();
                let open = self.event(Event::Open(Page::Folder(id.clone())));
                if let Some(s) = &mut self.session {
                    s.folding = Some(Folder {
                        id,
                        slugs,
                        ..Folder::default()
                    });
                }
                return open;
            }
            FolderEvent::Edit(id) => s.folding = s.folder(&id).cloned(),
            FolderEvent::Name(name) => {
                if let Some(f) = &mut s.folding {
                    f.name = name;
                }
            }
            FolderEvent::Color(color) => {
                if let Some(f) = &mut s.folding {
                    f.color = color;
                }
            }
            FolderEvent::Tick(slug, on) => {
                if let Some(f) = &mut s.folding {
                    f.slugs.retain(|s| *s != slug);
                    if on {
                        f.slugs.push(slug);
                    }
                }
            }
            FolderEvent::Save => {
                let Some(mut f) = s.folding.take() else {
                    return Task::none();
                };
                f.name = f.name.trim().to_owned();
                if f.name.is_empty() {
                    f.name = "My folder".into();
                }
                let others = s.folders.iter().filter(|o| o.id != f.id).cloned();
                let others: Vec<_> = others.collect();
                let mut all = moved(&others, &f.slugs, None);
                all.push(f);
                self.save_folders(&all);
            }
            FolderEvent::Cancel => {
                let new = s.folding.take().is_some_and(|f| s.folder(&f.id).is_none());
                if new {
                    return self.go_back();
                }
            }
            FolderEvent::Delete(id) => {
                let Some(f) = s.folder(&id).cloned() else {
                    return Task::none();
                };
                s.folding = None;
                // Only one thing can be taken back at a time.
                s.forget_removed();
                let open = s.page == Page::Folder(id.clone());
                let gone = Task::batch([self.remove_now(), self.server_now()]);
                self.try_store(|db, server| db.save_setting(server, FOLDER, &id, None));
                self.load_folders();
                self.sync_soon();
                self.notice = Some(Notice {
                    undo: true,
                    ..Notice::done(format!(
                        "Deleted the folder {}. Its podcasts are still here.",
                        f.name
                    ))
                });
                if let Some(s) = &mut self.session {
                    s.folded = Some(f);
                }
                let back = if open {
                    self.event(Event::Open(Page::Podcasts))
                } else {
                    Task::none()
                };
                return Task::batch([gone, back]);
            }
            FolderEvent::Put(slugs, to) => {
                let all = moved(&s.folders, &slugs, to.as_deref());
                s.picked.clear();
                self.save_folders(&all);
            }
            FolderEvent::Order(by) => {
                self.prefs.order = by;
                self.keep_prefs();
                self.reload_history();
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(slug: &str, title: &str, latest: &str) -> Feed {
        serde_json::from_value(serde_json::json!({
            "slug": slug, "title": title, "lastEpisodeDate": latest
        }))
        .unwrap()
    }

    fn folder(id: &str, name: &str, slugs: &[&str]) -> Folder {
        Folder {
            id: id.into(),
            name: name.into(),
            color: 1,
            slugs: slugs.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn names(all: &[Shelf]) -> String {
        let name = |s: &Shelf| match s {
            Shelf::Folder(f, inside) => {
                let inside: Vec<_> = inside.iter().map(|f| f.slug.as_str()).collect();
                format!("{}({})", f.name, inside.join(" "))
            }
            Shelf::Single(f) => f.slug.clone(),
        };
        all.iter().map(name).collect::<Vec<_>>().join(", ")
    }

    #[test]
    fn a_folder_stands_where_its_first_podcast_would() {
        let feeds = [
            feed("z", "Zebra", "2026-12-01"),
            feed("a", "The Apple", "2026-12-04"),
            feed("m", "Mango", "2026-12-03"),
            feed("b", "Berry", "2026-12-02"),
        ];
        let mut folders = vec![
            folder("2", "The News", &["z", "m"]),
            folder("3", "Empty", &[]),
            // Two devices put one podcast in different folders. The first in the order has it.
            folder("1", "Old", &["m", "gone"]),
        ];
        sort(&mut folders);
        let by = |order| {
            names(&shelves(
                feeds.iter().collect(),
                &folders,
                order,
                &["b", "z"],
            ))
        };
        assert_eq!(by(Order::Server), "Empty(), The News(z m), Old(), a, b");
        assert_eq!(by(Order::Name), "a, b, Empty(), The News(m z), Old()");
        assert_eq!(by(Order::Newest), "a, The News(m z), b, Empty(), Old()");
        assert_eq!(by(Order::Played), "b, The News(z m), a, Empty(), Old()");
    }

    #[test]
    fn a_podcast_is_in_one_folder_at_most() {
        let all = [
            folder("1", "One", &["a", "b"]),
            folder("2", "Two", &["c"]),
            folder("3", "Three", &["d"]),
        ];
        let slugs = ["a".to_owned(), "c".to_owned()];
        let to_two = moved(&all, &slugs, Some("2"));
        assert_eq!(
            to_two,
            [folder("1", "One", &["b"]), folder("2", "Two", &["c", "a"])]
        );
        let out = moved(&all, &slugs, None);
        assert_eq!(out, [folder("1", "One", &["b"]), folder("2", "Two", &[])]);
        assert!(moved(&all, &[], Some("1")).is_empty());
    }

    #[test]
    fn folders_are_written_as_the_phone_writes_them() {
        let json = serde_json::to_value(folder("1", "One", &["a"])).unwrap();
        let phone = serde_json::json!({ "name": "One", "colour": 1, "podcasts": ["a"] });
        assert_eq!(json, phone);
    }
}
