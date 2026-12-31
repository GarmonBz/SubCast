//! Podcasts in M4A files often hold more than the sound: chapters, a cover, sometimes a video. The
//! decoder mixes those up with the sound, so they are hidden from it here.

use std::io::{self, Read, Seek, SeekFrom};

use symphonia::core::io::MediaSource;

/// More parts than any real file has beside each other. A damaged one is not searched forever.
const MOST_PARTS: usize = 10_000;

/// Audio as it is, except that an M4A or MP4 seems to have nothing but its first sound track.
pub struct OnlySound<S> {
    inner: S,
    position: u64,
    /// Where the names of the tracks to hide are.
    hidden: Vec<u64>,
}

/// One part of the file: what it is, where its content starts and where it ends.
struct Part {
    name: [u8; 4],
    name_at: u64,
    start: u64,
    end: u64,
}

impl<S: Read + Seek> OnlySound<S> {
    /// Goes through the index of the file, wherever that is, and then back to the start.
    pub fn new(mut inner: S) -> io::Result<Self> {
        inner.rewind()?;
        // Whoever reads next finds out what is wrong with a damaged file.
        let hidden = others(&mut inner).unwrap_or_default();
        inner.rewind()?;
        Ok(Self {
            inner,
            position: 0,
            hidden,
        })
    }
}

/// The tracks that are not the first sound track. None if there is no sound or it is another kind
/// of file.
fn others(file: &mut (impl Read + Seek)) -> Option<Vec<u64>> {
    let mut at = 0;
    let mut index = None;
    for i in 0..MOST_PARTS {
        let part = part(file, at, u64::MAX)?;
        if i == 0 && part.name != *b"ftyp" {
            return None;
        }
        if part.name == *b"moov" {
            index = Some(part);
            break;
        }
        at = part.end;
    }
    let index = index?;
    let (mut hidden, mut found) = (Vec::new(), false);
    for track in inside(file, &index)
        .into_iter()
        .filter(|p| p.name == *b"trak")
    {
        if !found && is_sound(file, &track) == Some(true) {
            found = true;
        } else {
            hidden.push(track.name_at);
        }
    }
    found.then_some(hidden)
}

fn part(file: &mut (impl Read + Seek), at: u64, limit: u64) -> Option<Part> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut head = [0; 8];
    file.read_exact(&mut head).ok()?;
    let [a, b, c, d, name @ ..] = head;
    let (mut start, mut size) = (at + 8, u64::from(u32::from_be_bytes([a, b, c, d])));
    if size == 1 {
        let mut long = [0; 8];
        file.read_exact(&mut long).ok()?;
        (start, size) = (at + 16, u64::from_be_bytes(long));
    }
    // None means that it goes on to the end.
    let end = if size == 0 {
        limit
    } else {
        at.checked_add(size)?
    };
    (end >= start && end <= limit).then_some(Part {
        name,
        name_at: at + 4,
        start,
        end,
    })
}

fn inside(file: &mut (impl Read + Seek), parent: &Part) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut at = parent.start;
    while at < parent.end && parts.len() < MOST_PARTS {
        let Some(found) = part(file, at, parent.end) else {
            break;
        };
        at = found.end;
        parts.push(found);
    }
    parts
}

fn is_sound(file: &mut (impl Read + Seek), track: &Part) -> Option<bool> {
    let media = inside(file, track)
        .into_iter()
        .find(|p| &p.name == b"mdia")?;
    let kind = inside(file, &media)
        .into_iter()
        .find(|p| &p.name == b"hdlr")?;
    file.seek(SeekFrom::Start(kind.start + 8)).ok()?;
    let mut name = [0; 4];
    file.read_exact(&mut name).ok()?;
    Some(name == *b"soun")
}

impl<S: Read> Read for OnlySound<S> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(out)?;
        for at in &self.hidden {
            // "free" is what a part is called that has nothing of interest.
            for (place, letter) in (*at..).zip(*b"free") {
                let inside = place.checked_sub(self.position).map(|i| i as usize);
                if let Some(byte) = inside.and_then(|i| out[..n].get_mut(i)) {
                    *byte = letter;
                }
            }
        }
        self.position += n as u64;
        Ok(n)
    }
}

impl<S: Seek> Seek for OnlySound<S> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.position = self.inner.seek(to)?;
        Ok(self.position)
    }
}

impl MediaSource for OnlySound<Box<dyn MediaSource>> {
    fn is_seekable(&self) -> bool {
        self.inner.is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.inner.byte_len()
    }
}

/// The same for the decoder of this crate. What cannot be searched stays as it is.
pub(crate) fn only_sound(source: Box<dyn MediaSource>) -> Option<Box<dyn MediaSource>> {
    if !source.is_seekable() {
        return Some(source);
    }
    Some(Box::new(OnlySound::new(source).ok()?))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn part(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let size = (content.len() + 8) as u32;
        [&size.to_be_bytes()[..], name, content].concat()
    }

    fn track(kind: &[u8; 4]) -> Vec<u8> {
        let kind = part(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat());
        part(b"trak", &part(b"mdia", &kind))
    }

    fn file(tracks: &[&[u8; 4]]) -> Vec<u8> {
        let index: Vec<u8> = tracks.iter().flat_map(|k| track(k)).collect();
        // The index comes last, as in many podcasts.
        let parts = [
            part(b"ftyp", b"M4A "),
            part(b"mdat", b"trak"),
            part(b"moov", &index),
        ];
        parts.concat()
    }

    fn names(bytes: &[u8], name: &[u8; 4]) -> usize {
        bytes.windows(4).filter(|w| w == name).count()
    }

    #[test]
    fn only_the_first_sound_track_is_left_however_it_is_read() {
        let raw = file(&[b"vide", b"soun", b"text", b"soun"]);
        for step in [1, 3, 7, 4096] {
            let mut source = OnlySound::new(Cursor::new(raw.clone())).unwrap();
            let (mut all, mut buffer) = (Vec::new(), vec![0; step]);
            loop {
                let n = source.read(&mut buffer).unwrap();
                if n == 0 {
                    break;
                }
                all.extend_from_slice(&buffer[..n]);
            }
            assert_eq!(all.len(), raw.len());
            // The sound itself, which happens to say the same, and the one track.
            assert_eq!((names(&all, b"trak"), names(&all, b"free")), (2, 3));
            let at = all.windows(4).rposition(|w| w == b"trak").unwrap();
            assert_eq!(names(&all[at..at + 40], b"soun"), 1);
            // The same after a jump into the middle of a hidden name.
            let hidden = all.windows(4).position(|w| w == b"free").unwrap();
            source.seek(SeekFrom::Start(hidden as u64 + 2)).unwrap();
            let mut two = [0; 2];
            source.read_exact(&mut two).unwrap();
            assert_eq!(&two, b"ee");
        }
    }

    #[test]
    fn other_files_and_damaged_ones_stay_as_they_are() {
        let whole = file(&[b"vide", b"soun"]);
        let cut = whole[..whole.len() - 50].to_vec();
        let mut endless = part(b"ftyp", b"M4A ");
        endless.extend([0, 0, 0, 1, b'm', b'd', b'a', b't']);
        endless.extend([255; 8]);
        let tone = include_bytes!("../testdata/tone.mp3").to_vec();
        for raw in [tone, cut, endless, file(&[b"vide"]), Vec::new()] {
            let mut source = OnlySound::new(Cursor::new(raw.clone())).unwrap();
            let mut all = Vec::new();
            source.read_to_end(&mut all).unwrap();
            assert_eq!(all, raw);
        }
    }

    #[test]
    fn the_shape_and_the_tones_of_a_file_with_chapters_can_be_seen() {
        let sounds = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../subcast-desktop/tests/sounds"
        );
        for name in ["chapters.m4a", "video.mp4", "raw.aac"] {
            let path = std::path::Path::new(sounds).join(name);
            let open = || Box::new(std::fs::File::open(&path).unwrap());
            let mut loud = Vec::new();
            let length = crate::wave::listen(open(), "mp3", |l| loud.push(l)).unwrap();
            assert!((length - 8.0).abs() < 0.2, "{name} {length}");
            let half = loud.len() / 2;
            assert!(loud[half - 10] > 0.01 && loud[half + 10] < 0.01, "{name}");
            let (mut first, mut last) = (None, 0.0);
            crate::spectrum::play(open(), "mp3", 5.0, |at, _, _, _| {
                first.get_or_insert(at);
                last = at;
                true
            })
            .unwrap();
            let first = first.unwrap();
            assert!(
                (4.3..=5.0).contains(&first) && last > 7.8,
                "{name} {first} {last}"
            );
        }
    }
}
