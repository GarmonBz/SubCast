//! Covers. Publishers send images of up to 3000 pixels, which would take 36 MB of memory each,
//! so they are shrunk to the size they are shown at.

use std::sync::Arc;

use iced::widget::image::Handle;
use minuspod_core::{Client, CoverColor, Directory, EpisodeKey, Error, cover_color};
use tokio::sync::Semaphore;

/// Twice the size on screen, so covers stay sharp on a scaled display.
const FEED_SIZE: u32 = 336;
const EPISODE_SIZE: u32 = 120;
/// How many covers are fetched at a time, so that a big library does not swamp the server.
pub const AT_ONCE: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Cover {
    Feed(String),
    Episode(EpisodeKey),
    /// The address of a cover in the podcast directory, for a show that may not be on the server.
    Show(String),
    /// The same for a big place.
    Large(String),
}

/// None when there is no usable image. An error means it is worth asking again later.
pub async fn fetch(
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
