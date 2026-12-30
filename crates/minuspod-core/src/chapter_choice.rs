//! Which chapters of an episode play. The listener takes some out of one episode, or all with the
//! same name out of a podcast. Both are kept by name, because a new cut moves the times.

use std::collections::{BTreeMap, HashMap};

use crate::{
    EpisodeKey, Result, Store,
    library::{from_json, to_json},
};

/// What was chosen for one episode: chapters by name, and whether they play.
const CHOSEN: &str = "chapters";
/// The names that are always left out of a podcast.
const ALWAYS: &str = "chapters-skipped";

/// Playback has no exact places.
const NEAR: f64 = 0.05;

fn plain(title: &str) -> String {
    let words: Vec<_> = title.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// A name for each chapter. Those with the same title, or with none, are told apart by number.
fn names(titles: &[String]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let name = |(i, title): (usize, &String)| {
        let name = plain(title);
        if name.is_empty() {
            return format!("#{}", i + 1);
        }
        let n = seen.entry(name.clone()).or_default();
        *n += 1;
        if *n == 1 {
            name
        } else {
            format!("{name} #{n}")
        }
    };
    titles.iter().enumerate().map(name).collect()
}

type Chosen = BTreeMap<String, bool>;

fn always(names: &[String], title: &str) -> bool {
    let title = plain(title);
    !title.is_empty() && names.iter().any(|n| plain(n) == title)
}

fn playing(titles: &[String], skipped: &[String], chosen: &Chosen) -> Vec<bool> {
    let each = names(titles).into_iter().zip(titles);
    each.map(|(name, title)| {
        let said = chosen.get(&name).copied();
        said.unwrap_or_else(|| !always(skipped, title))
    })
    .collect()
}

impl Store {
    /// The names of the chapters that are always left out of a podcast.
    pub fn skipped_chapters(&self, server: &str, slug: &str) -> Result<Vec<String>> {
        let found = self.all_skipped_chapters(server)?.remove(slug);
        Ok(found.unwrap_or_default())
    }

    /// The same for all podcasts, by their slug.
    pub fn all_skipped_chapters(&self, server: &str) -> Result<HashMap<String, Vec<String>>> {
        // Another version of the app may have written something else.
        let read = |(slug, json): (String, String)| Some((slug, from_json(&json).ok()?));
        let all = self.settings(server, ALWAYS)?;
        Ok(all.into_iter().filter_map(read).collect())
    }

    /// Always leaves out the chapters with this name, or stops doing so.
    pub fn skip_chapters_named(
        &self,
        server: &str,
        slug: &str,
        name: &str,
        skip: bool,
    ) -> Result<()> {
        let mut all = self.skipped_chapters(server, slug)?;
        all.retain(|n| plain(n) != plain(name));
        if skip && !plain(name).is_empty() {
            all.push(name.trim().to_owned());
        }
        let json = (!all.is_empty()).then(|| to_json(&all)).transpose()?;
        self.save_setting(server, ALWAYS, slug, json.as_deref())
    }

    fn chosen_chapters(&self, server: &str, key: &EpisodeKey) -> Result<Chosen> {
        let id = format!("{}/{}", key.slug, key.episode_id);
        let found = self.settings(server, CHOSEN)?.remove(&id);
        Ok(found.and_then(|j| from_json(&j).ok()).unwrap_or_default())
    }

    fn save_chosen(&self, server: &str, key: &EpisodeKey, chosen: &Chosen) -> Result<()> {
        let id = format!("{}/{}", key.slug, key.episode_id);
        let json = (!chosen.is_empty()).then(|| to_json(chosen)).transpose()?;
        self.save_setting(server, CHOSEN, &id, json.as_deref())
    }

    /// Which of these chapters play. Never none: names that would leave out a whole episode do not
    /// count for it.
    pub fn chapters_playing(
        &self,
        server: &str,
        key: &EpisodeKey,
        titles: &[String],
    ) -> Result<Vec<bool>> {
        let skipped = self.skipped_chapters(server, &key.slug)?;
        let plays = playing(titles, &skipped, &self.chosen_chapters(server, key)?);
        if plays.contains(&true) {
            return Ok(plays);
        }
        Ok(vec![true; titles.len()])
    }

    /// Has a chapter of one episode play, or not. Returns false if it is the last one that does, which
    /// then stays.
    pub fn choose_chapter(
        &self,
        server: &str,
        key: &EpisodeKey,
        titles: &[String],
        chapter: usize,
        play: bool,
    ) -> Result<bool> {
        let mut plays = self.chapters_playing(server, key, titles)?;
        let Some(this) = plays.get_mut(chapter) else {
            return Ok(true);
        };
        *this = play;
        if !plays.contains(&true) {
            return Ok(false);
        }
        let skipped = self.skipped_chapters(server, &key.slug)?;
        // Only what differs from the podcast is kept.
        let each = names(titles).into_iter().zip(titles).zip(plays);
        let chosen = each.filter(|((_, title), plays)| *plays == always(&skipped, title));
        let chosen = chosen.map(|((name, _), plays)| (name, plays)).collect();
        self.save_chosen(server, key, &chosen)?;
        Ok(true)
    }

    /// Always leaves out the chapters that are called like this one, or stops doing so. What was chosen
    /// for them in this episode ends. Returns false if nothing would be left to play, and changes
    /// nothing then.
    pub fn skip_chapter_always(
        &self,
        server: &str,
        key: &EpisodeKey,
        titles: &[String],
        chapter: usize,
        skip: bool,
    ) -> Result<bool> {
        let Some(title) = titles.get(chapter).filter(|t| !plain(t).is_empty()) else {
            return Ok(true);
        };
        let mut chosen = self.chosen_chapters(server, key)?;
        for (name, other) in names(titles).iter().zip(titles) {
            if plain(other) == plain(title) {
                chosen.remove(name);
            }
        }
        if skip {
            let mut skipped = self.skipped_chapters(server, &key.slug)?;
            skipped.push(title.clone());
            if !playing(titles, &skipped, &chosen).contains(&true) {
                return Ok(false);
            }
        }
        self.save_chosen(server, key, &chosen)?;
        self.skip_chapters_named(server, &key.slug, title, skip)?;
        Ok(true)
    }
}

/// Whether two chapters count as called the same.
pub fn same_chapter(one: &str, other: &str) -> bool {
    plain(one) == plain(other)
}

/// The chapter at a place.
pub fn chapter_at(starts: &[f64], at: f64) -> Option<usize> {
    starts.iter().rposition(|start| *start <= at + NEAR)
}

/// Where to go on if the chapter at this place does not play. Infinite if nothing after it does.
pub fn chapter_jump(starts: &[f64], plays: &[bool], at: f64) -> Option<f64> {
    let here = chapter_at(starts, at)?;
    if plays.get(here).copied().unwrap_or(true) {
        return None;
    }
    let after = starts.iter().zip(plays).skip(here + 1);
    let next = after.filter(|(_, plays)| **plays).map(|(start, _)| *start);
    Some(next.fold(f64::INFINITY, f64::min))
}

/// How many seconds of the episode play.
pub fn chapters_length(starts: &[f64], plays: &[bool], length: f64) -> f64 {
    let ends = starts.iter().skip(1).copied().chain([length]);
    let each = starts.iter().zip(ends).zip(plays);
    let out = each.filter(|(_, plays)| !**plays);
    let out: f64 = out.map(|((from, to), _)| (to - from).max(0.0)).sum();
    (length - out).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "http://pod";

    fn titles(all: &[&str]) -> Vec<String> {
        all.iter().map(|t| (*t).to_owned()).collect()
    }

    fn key(id: &str) -> EpisodeKey {
        EpisodeKey {
            slug: "night".into(),
            episode_id: id.into(),
        }
    }

    #[test]
    fn chapters_are_left_out_of_one_episode_or_of_all() {
        let db = Store::in_memory().unwrap();
        let all = titles(&["Welcome", "Listener  mail", "", "News", "News"]);
        let plays = |id: &str, t: &[String]| db.chapters_playing(S, &key(id), t).unwrap();
        assert_eq!(plays("1", &all), [true; 5]);
        assert!(db.choose_chapter(S, &key("1"), &all, 2, false).unwrap());
        assert!(db.choose_chapter(S, &key("1"), &all, 4, false).unwrap());
        assert_eq!(plays("1", &all), [true, true, false, true, false]);
        // Another cut has other times and maybe another chapter in front, but the same names.
        let more = titles(&["Tease", "Welcome", "News", "News"]);
        assert_eq!(plays("1", &more), [true, true, true, false]);
        assert_eq!(plays("2", &all), [true; 5]);

        assert!(db.skip_chapter_always(S, &key("1"), &all, 1, true).unwrap());
        assert_eq!(db.skipped_chapters(S, "night").unwrap(), ["Listener  mail"]);
        let other = titles(&["Hello", "LISTENER MAIL"]);
        assert_eq!(plays("2", &other), [true, false]);
        // One episode can still have it.
        assert!(db.choose_chapter(S, &key("2"), &other, 1, true).unwrap());
        assert_eq!(plays("2", &other), [true, true]);
        assert_eq!(plays("3", &other), [true, false]);
        assert!(db.choose_chapter(S, &key("2"), &other, 1, false).unwrap());
        assert!(db.chosen_chapters(S, &key("2")).unwrap().is_empty());

        assert!(
            db.skip_chapter_always(S, &key("1"), &all, 1, false)
                .unwrap()
        );
        assert!(db.skipped_chapters(S, "night").unwrap().is_empty());
        assert_eq!(plays("3", &other), [true, true]);
    }

    #[test]
    fn something_always_plays() {
        let db = Store::in_memory().unwrap();
        let two = titles(&["One", "Two"]);
        assert!(db.choose_chapter(S, &key("1"), &two, 0, false).unwrap());
        assert!(!db.choose_chapter(S, &key("1"), &two, 1, false).unwrap());
        assert!(!db.skip_chapter_always(S, &key("1"), &two, 1, true).unwrap());
        assert_eq!(
            db.chapters_playing(S, &key("1"), &two).unwrap(),
            [false, true]
        );
        db.skip_chapters_named(S, "night", "one", true).unwrap();
        db.skip_chapters_named(S, "night", "two", true).unwrap();
        assert_eq!(db.chapters_playing(S, &key("9"), &two).unwrap(), [true; 2]);
    }

    #[test]
    fn playing_goes_on_with_the_next_chapter_that_plays() {
        let starts = [5.0, 100.0, 200.0, 300.0];
        let plays = [true, false, false, true];
        let jump = |at| chapter_jump(&starts, &plays, at);
        assert_eq!((jump(0.0), jump(50.0), jump(300.0)), (None, None, None));
        assert_eq!((jump(100.0), jump(299.0)), (Some(300.0), Some(300.0)));
        assert_eq!(
            chapter_jump(&starts, &[true, false], 150.0),
            Some(f64::INFINITY)
        );
        assert_eq!(chapters_length(&starts, &plays, 400.0), 200.0);
        assert_eq!(chapters_length(&[], &[], 400.0), 400.0);
    }
}
