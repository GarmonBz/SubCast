//! Pictures of how an episode sounds, one column for each moment, and which of them the window
//! needs. They are made once for each colour and then only stretched and cut to size.

use std::{cell::RefCell, collections::HashMap, sync::Arc};

use iced::{Color, Task, widget::image::Handle};
use minuspod_core::{EpisodeKey, Spectrum, Wave};

use crate::{
    app::{App, Event, Message, Notice, Session},
    theme::{self, Paint, mix},
};

/// As wide as fits into one piece of the graphics memory that iced uses.
const WIDE: (u32, u32) = (2000, 66);
/// Twice the size on screen, to stay sharp on a scaled display.
const SMALL: (u32, u32) = (192, 36);
/// How many of the episodes that were started get one. The others are far down the list.
const AT_MOST: usize = 30;
/// Why the waveform is still there.
pub const NEEDS_COPY: &str = "Download the episode to see the spectrum of all of it. Beside an ad \
                              that you mark it shows without that.";
/// Pictures that are kept.
const KEPT: usize = 400;

/// Which picture it is: of what, in which colour, and how many columns were heard.
type Which = (EpisodeKey, [u8; 4], u32);

/// What is known about the sound of each episode, and the pictures made of it.
#[derive(Default)]
pub struct Shapes {
    pub waves: HashMap<EpisodeKey, Option<Arc<Wave>>>,
    drawn: RefCell<HashMap<Which, Handle>>,
    /// The tones of what plays: in grey for what was heard, and in colour. There are no pictures
    /// until they are known.
    tones: Option<(EpisodeKey, Option<[Handle; 2]>)>,
}

/// Its colours mean the same for every podcast, so nothing else decides about them.
fn paint_tones(spectrum: &Spectrum) -> Handle {
    Handle::from_rgba(Spectrum::WIDTH, Spectrum::HEIGHT, spectrum.pixels())
}

impl Shapes {
    pub fn insert(&mut self, key: EpisodeKey, wave: Option<Wave>) {
        self.drawn.borrow_mut().retain(|which, _| which.0 != key);
        self.waves.insert(key, wave.map(Arc::new));
    }

    /// Goes on as if it had never been looked at.
    pub fn forget(&mut self, key: &EpisodeKey) {
        self.waves.remove(key);
        self.tones.take_if(|t| t.0 == *key);
        self.drawn.borrow_mut().retain(|which, _| which.0 != *key);
    }

    /// Keeps the tones of an episode if it still plays.
    pub fn hold(&mut self, key: &EpisodeKey, spectrum: Option<Spectrum>) {
        if let Some((_, picture)) = self.tones.as_mut().filter(|t| t.0 == *key) {
            let (w, h) = (Spectrum::WIDTH, Spectrum::HEIGHT);
            *picture = spectrum
                .as_ref()
                .map(|s| [Handle::from_rgba(w, h, s.grey_pixels()), paint_tones(s)]);
        }
    }

    pub fn tones(&self, key: &EpisodeKey) -> Option<&[Handle; 2]> {
        self.tones.as_ref().filter(|t| t.0 == *key)?.1.as_ref()
    }

    fn wave(&self, key: &EpisodeKey) -> Option<&Wave> {
        self.waves.get(key)?.as_deref()
    }

    fn picture(&self, which: Which, draw: impl FnOnce() -> Handle) -> Handle {
        let mut drawn = self.drawn.borrow_mut();
        if drawn.len() > KEPT {
            drawn.clear();
        }
        drawn.entry(which).or_insert_with(draw).clone()
    }

    /// For the player: all of it as heard, and all of it as not heard.
    pub fn wide(&self, key: &EpisodeKey, paint: &Paint) -> Option<[Handle; 2]> {
        let wave = self.wave(key)?;
        // More columns than there are cannot be a small one.
        let make = |heard: u32| {
            let which = (key.clone(), paint.fill.into_rgba8(), WIDE.0 * 2 + heard);
            self.picture(which, || draw(wave, WIDE, paint, heard))
        };
        Some([make(WIDE.0), make(0)])
    }

    /// For a row of a list, with the part that was heard, from 0 to 1.
    pub fn small(&self, key: &EpisodeKey, paint: &Paint, heard: f64) -> Option<Handle> {
        let wave = self.wave(key)?;
        let heard = (heard.clamp(0.0, 1.0) * f64::from(SMALL.0)).round() as u32;
        let which = (key.clone(), paint.fill.into_rgba8(), heard);
        Some(self.picture(which, || draw(wave, SMALL, paint, heard)))
    }
}

/// The pictures of a part of an episode that is looked at closely.
#[derive(Default)]
pub struct CloseUp {
    pub view: (f64, f64),
    /// None while nobody knows how it sounds.
    wave: Option<Wave>,
    drawn: RefCell<Option<([u8; 4], [Handle; 2])>>,
    /// The tones, once they are known.
    pub tones: Option<Handle>,
    tones_asked: bool,
}

impl CloseUp {
    pub fn new(view: (f64, f64)) -> Self {
        Self {
            view,
            ..Self::default()
        }
    }

    pub fn sounds(&mut self, wave: Option<Wave>) {
        self.wave = wave;
        self.drawn.take();
    }

    pub fn hold(&mut self, spectrum: Option<Spectrum>) {
        self.tones = spectrum.as_ref().map(paint_tones);
    }

    /// If the tones still have to be asked for. True only once.
    pub fn wants_tones(&mut self) -> bool {
        !std::mem::replace(&mut self.tones_asked, true)
    }

    /// As heard, and as not heard.
    pub fn pictures(&self, paint: &Paint) -> Option<[Handle; 2]> {
        const SIZE: (u32, u32) = (2000, 128);
        let wave = self.wave.as_ref()?;
        let color = paint.fill.into_rgba8();
        let mut drawn = self.drawn.borrow_mut();
        if drawn.as_ref().is_none_or(|d| d.0 != color) {
            let make = |heard| draw(wave, SIZE, paint, heard);
            *drawn = Some((color, [make(SIZE.0), make(0)]));
        }
        drawn.as_ref().map(|d| d.1.clone())
    }
}

fn draw(wave: &Wave, (width, height): (u32, u32), paint: &Paint, heard: u32) -> Handle {
    // What is loud is a little brighter.
    let columns = wave.columns(width as usize).into_iter().enumerate();
    let colors = columns.map(|(x, (_, body))| match (x as u32) < heard {
        true => mix(paint.fill, Color::WHITE, 0.22 * body).into_rgba8(),
        false => paint.rest.into_rgba8(),
    });
    let colors: Vec<_> = colors.collect();
    let mask = wave.mask(width as usize, height as usize);
    let pixels = mask.iter().enumerate().flat_map(|(i, a)| {
        // A wave of nothing has no columns.
        let [r, g, b, _] = colors.get(i % width as usize).copied().unwrap_or_default();
        [r, g, b, *a]
    });
    Handle::from_rgba(width, height, pixels.collect::<Vec<u8>>())
}

impl Session {
    /// The colours of an episode's cover.
    pub fn paint(&self, key: &EpisodeKey) -> Paint {
        use crate::artwork::Cover;
        let own = self.colors.get(&Cover::Episode(key.clone()));
        let color = own.or_else(|| self.colors.get(&Cover::Feed(key.slug.clone())));
        theme::paint(color.copied().flatten())
    }
}

impl App {
    /// A copy on this PC can be measured even if the server could not tell.
    pub(crate) fn measure_again(&mut self, key: &EpisodeKey) {
        if let Some(s) = &mut self.session {
            if matches!(s.shapes.waves.get(key), Some(None)) {
                s.waves_asked.remove(key);
            }
            // It may be another cut than the copy before.
            s.shapes.tones.take_if(|t| t.0 == *key);
        }
    }

    /// Changes between how loud an episode is and which tones it has.
    pub(crate) fn show_spectrum(&mut self, on: bool) -> Task<Message> {
        self.prefs.spectrum = on;
        self.keep_prefs();
        let tasks = [self.fetch_spectrum(), self.look_at_tones()];
        let s = self.session.as_ref();
        let near = s.is_some_and(|s| s.marking.as_ref().is_some_and(|m| m.close.is_some()));
        let now = s.and_then(|s| Some((s, s.now.as_ref()?)));
        let streamed = now.is_some_and(|(s, n)| s.downloads.iter().all(|d| d.key != n.key));
        if on && streamed && !near {
            self.notice = Some(Notice::done(NEEDS_COPY));
        }
        Task::batch(tasks)
    }

    /// Listens to what plays if its tones are to be shown. That takes a downloaded copy.
    pub(crate) fn fetch_spectrum(&mut self) -> Task<Message> {
        let (Some(s), Some(store)) = (&mut self.session, &self.store) else {
            return Task::none();
        };
        let now = s.now.as_ref().filter(|n| n.early.is_none());
        let Some(key) = now.map(|n| n.key.clone()).filter(|_| self.prefs.spectrum) else {
            return Task::none();
        };
        let known = s.shapes.tones.as_ref().is_some_and(|t| t.0 == key);
        let copy = s.downloads.iter().find(|d| d.key == key);
        let Some(file) = copy.filter(|_| !known).map(|d| d.path.clone()) else {
            return Task::none();
        };
        s.shapes.tones = Some((key.clone(), None));
        let store = store.clone();
        self.call(move |client| async move {
            let found = minuspod_core::spectrum(&store, client.address(), &key, file).await;
            Event::Spectrum(key, found)
        })
    }

    /// Finds out how the episodes sound that are shown with their progress.
    pub(crate) fn fetch_waves(&mut self) -> Task<Message> {
        let (Some(s), Some(store)) = (&mut self.session, &self.store) else {
            return Task::none();
        };
        let slug = s.list_slug();
        let shown = s.visible_episodes().iter().map(|e| e.key(slug));
        let started = shown.chain(s.unfinished.iter().cloned()).filter(|k| {
            let l = s.listened.get(k);
            l.is_some_and(|l| !l.finished && l.position >= 1.0)
        });
        let now = s.now.as_ref().map(|n| n.key.clone());
        let mut keys: Vec<_> = now.iter().cloned().collect();
        for key in started.take(AT_MOST) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys.retain(|k| s.waves_asked.insert(k.clone()));
        let asks = keys.into_iter().map(|key| {
            let file = s.downloads.iter().find(|d| d.key == key);
            let file = file.map(|d| d.path.clone());
            let length = s.listened.get(&key).map(|l| l.duration);
            let length = length.filter(|l| *l > 0.0);
            let urgent = now.as_ref() == Some(&key);
            (key, file, length, urgent, store.clone())
        });
        let asks: Vec<_> = asks.collect();
        let waves = Task::batch(asks.into_iter().map(|(key, file, length, urgent, store)| {
            self.call(move |client| async move {
                let wave = minuspod_core::wave(&client, &store, &key, file, length, urgent).await;
                Event::Wave(key, wave)
            })
        }));
        Task::batch([waves, self.fetch_spectrum()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_the_heard_part_in_the_colour_of_the_cover() {
        let paint = theme::paint(Some(minuspod_core::CoverColor {
            main: [214, 102, 0],
            second: None,
        }));
        let key = EpisodeKey {
            slug: "a".into(),
            episode_id: "1".into(),
        };
        let mut shapes = Shapes::default();
        assert!(shapes.small(&key, &paint, 0.5).is_none());
        let wave = Wave {
            length: 60.0,
            peaks: vec![255; 2400],
            bodies: vec![255; 2400],
        };
        shapes.insert(key.clone(), Some(wave));
        let Some(Handle::Rgba { pixels, width, .. }) = shapes.small(&key, &paint, 0.5) else {
            panic!()
        };
        let middle = |x: u32| {
            let at = ((SMALL.1 / 2 * width + x) * 4) as usize;
            [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
        };
        assert!(middle(10)[0] > middle(10)[2] + 60, "orange");
        assert_eq!(middle(150), paint.rest.into_rgba8());
        // The same picture is not made twice.
        let id = |h: Option<Handle>| h.unwrap().id();
        assert_eq!(
            id(shapes.small(&key, &paint, 0.5)),
            id(shapes.small(&key, &paint, 0.5))
        );
        shapes.insert(key.clone(), None);
        assert!(shapes.wide(&key, &paint).is_none());
    }
}
