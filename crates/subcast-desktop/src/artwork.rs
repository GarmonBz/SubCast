//! Covers. Publishers send images of up to 3000 pixels, which would take 36 MB of memory each,
//! so they are shrunk to the size they are shown at.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use iced::widget::image::Handle;
use minuspod_core::{Client, CoverColor, Directory, EpisodeKey, Error, cover_color};
use tokio::sync::Semaphore;

/// Twice the size on screen, so covers stay sharp on a scaled display.
const FEED_SIZE: u32 = 336;
const EPISODE_SIZE: u32 = 120;
/// These often have writing on them.
const CHAPTER_SIZE: u32 = 512;
/// How many covers are fetched at a time, so that a big library does not swamp the server.
pub const AT_ONCE: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Cover {
    Feed(String),
    Episode(EpisodeKey),
    /// The picture of a chapter, by the name that the chapter has for it.
    Chapter(EpisodeKey, String),
    /// The address of a cover in the podcast directory, for a show that may not be on the server.
    Show(String),
    /// The same for a big place.
    Large(String),
}

/// Where covers are kept, already shrunk, below the folder of the app.
pub const FOLDER: &str = "covers";
/// After this time a cover is asked for again, as it may have changed.
const FRESH: Duration = Duration::from_secs(14 * 24 * 3600);
/// After this time nobody looks at it any more.
const OLD: Duration = Duration::from_secs(60 * 24 * 3600);

/// Where a cover is kept once it was fetched.
pub fn file(folder: &Path, server: &str, cover: &Cover) -> PathBuf {
    let mut name = DefaultHasher::new();
    (server, cover).hash(&mut name);
    folder.join(format!("{:016x}.png", name.finish()))
}

/// The cover from this PC if it was fetched lately, and else from where it comes from. None when
/// there is no usable image. An error means it is worth asking again later.
pub async fn find(
    client: Client,
    directory: Option<Directory>,
    turns: Arc<Semaphore>,
    folder: PathBuf,
    cover: &Cover,
) -> Result<Option<Handle>, Error> {
    let file = file(&folder, client.address(), cover);
    let from = file.clone();
    let kept = tokio::task::spawn_blocking(move || {
        let fresh = age(&from).is_some_and(|age| age < FRESH);
        Some((read(&from)?, fresh))
    });
    let kept = kept.await.ok().flatten();
    if let Some((picture, true)) = kept {
        return Ok(Some(picture));
    }
    match fetch(client, directory, turns, cover).await {
        Ok(Some(picture)) => {
            let new = picture.clone();
            // It is only fetched again if this fails.
            let _ = tokio::task::spawn_blocking(move || keep(&new, &file)).await;
            Ok(Some(picture))
        }
        // An old cover is better than none.
        Err(e) => kept.map(|(old, _)| Some(old)).ok_or(e),
        none => none,
    }
}

fn age(file: &Path) -> Option<Duration> {
    file.metadata().ok()?.modified().ok()?.elapsed().ok()
}

fn read(file: &Path) -> Option<Handle> {
    let bytes = std::fs::read(file).ok()?;
    let picture = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let (width, height) = picture.dimensions();
    Some(Handle::from_rgba(width, height, picture.into_raw()))
}

fn keep(picture: &Handle, file: &Path) -> Option<()> {
    let Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = picture
    else {
        return None;
    };
    let folder = file.parent()?;
    std::fs::create_dir_all(folder).ok()?;
    // Under another name first, so nobody reads half an image.
    let part = file.with_extension(format!("{:?}.part", std::thread::current().id()));
    let (kind, png) = (image::ColorType::Rgba8, image::ImageFormat::Png);
    let saved = image::save_buffer_with_format(&part, pixels, *width, *height, kind, png);
    let moved = saved.is_ok() && std::fs::rename(&part, file).is_ok();
    if !moved {
        let _ = std::fs::remove_file(&part);
    }
    moved.then_some(())
}

/// Lets go of covers that nobody asked for in a long time.
pub fn tidy(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if age(&entry.path()).is_some_and(|age| age > OLD) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// None when there is no usable image. An error means it is worth asking again later.
async fn fetch(
    client: Client,
    directory: Option<Directory>,
    turns: Arc<Semaphore>,
    cover: &Cover,
) -> Result<Option<Handle>, Error> {
    // The semaphore is never closed, so this only waits.
    let _turn = turns.acquire().await;
    let (bytes, size) = match cover {
        Cover::Feed(slug) => (client.artwork(slug).await?, FEED_SIZE),
        Cover::Episode(k) => (
            client.episode_artwork(&k.slug, &k.episode_id).await?,
            EPISODE_SIZE,
        ),
        Cover::Chapter(key, name) => {
            let picture = client.chapter_image(directory.as_ref(), key, name);
            (picture.await?, CHAPTER_SIZE)
        }
        // Not through `client`, which would send the server's token along.
        Cover::Show(url) | Cover::Large(url) => match directory {
            Some(d) => {
                let large = matches!(cover, Cover::Large(_));
                let size = if large { FEED_SIZE } else { EPISODE_SIZE };
                (d.artwork(url).await?, size)
            }
            None => return Ok(None),
        },
    };
    let Some(bytes) = bytes else { return Ok(None) };
    let shrunk = tokio::task::spawn_blocking(move || shrink(&bytes, size)).await;
    Ok(shrunk.ok().flatten())
}

fn shrink(bytes: &[u8], size: u32) -> Option<Handle> {
    let picture = image::load_from_memory(bytes).ok()?;
    let picture = if picture.width() > size && picture.height() > size {
        // Fast, and good enough at this size.
        picture.thumbnail_exact(size, size * picture.height() / picture.width())
    } else {
        picture
    };
    let picture = picture.into_rgba8();
    Some(Handle::from_rgba(
        picture.width(),
        picture.height(),
        picture.into_raw(),
    ))
}

/// The colours that stand out most. A few thousand pixels are enough to tell.
pub fn color(picture: &Handle) -> Option<CoverColor> {
    let Handle::Rgba { pixels, .. } = picture else {
        return None;
    };
    let step = (pixels.len() / 4 / 6000).max(1);
    let some = pixels.as_chunks::<4>().0.iter().step_by(step);
    cover_color(some.filter(|p| p[3] > 127).map(|p| [p[0], p[1], p[2]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_cover_is_kept_on_this_pc() {
        let dir = tempfile::tempdir().unwrap();
        let picture = Handle::from_rgba(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]);
        // Nobody answers there.
        let client = Client::new("http://127.0.0.1:9", None).unwrap();
        let cover = Cover::Feed("a".into());
        let find = || {
            let turns = Arc::new(Semaphore::new(1));
            find(client.clone(), None, turns, dir.path().into(), &cover)
        };
        assert!(find().await.is_err());
        let file = file(dir.path(), client.address(), &cover);
        keep(&picture, &file).unwrap();
        let Some(Handle::Rgba { pixels, .. }) = find().await.unwrap() else {
            panic!()
        };
        assert_eq!(pixels[..], [1, 2, 3, 255, 4, 5, 6, 255]);
        let days = |n: u64| std::time::SystemTime::now() - Duration::from_secs(n * 24 * 3600);
        let age = |n| {
            let file = std::fs::File::options().write(true).open(&file).unwrap();
            file.set_modified(days(n)).unwrap();
        };
        // An old one is shown if there is no newer one to be had.
        age(20);
        tidy(dir.path());
        assert!(find().await.unwrap().is_some());
        age(70);
        tidy(dir.path());
        assert!(find().await.is_err());
    }

    #[test]
    fn covers_are_shrunk_and_junk_is_ignored() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(1000, 500)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let Some(Handle::Rgba { width, height, .. }) = shrink(png.get_ref(), 120) else {
            panic!()
        };
        assert_eq!((width, height), (120, 60));
        assert!(shrink(b"<html>", 120).is_none());
    }
}
