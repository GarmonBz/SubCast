//! Reads an episode on the server as if it were a local file, so that it can be played while it
//! comes in.
//!
//! The audio is fetched in pieces, a little ahead of where it is being read. That keeps a pause
//! of any length harmless, and a jump only fetches what is needed there.

use std::{
    collections::BTreeMap,
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::{Client, EpisodeKey, Error, Result};

/// About half a minute of audio. The server allows 1000 requests an hour, so not smaller.
const PIECE: u64 = 512 * 1024;
/// How many pieces to have ready beyond the one being read.
const AHEAD: u64 = 4;
/// About an hour, so that jumping back is instant.
const KEEP: usize = 120;
/// How long to wait before each new try when the connection fails.
const RETRY: [u64; 4] = [1, 2, 4, 8];

/// What one request brought.
pub(crate) struct Piece {
    /// All of it, when the server does not support partial requests.
    pub whole: bool,
    pub total: u64,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
struct State {
    wanted: u64,
    pieces: BTreeMap<u64, Arc<[u8]>>,
    whole: Option<Arc<[u8]>>,
    total: Option<u64>,
    error: Option<Error>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An episode on the server. What was fetched is kept while this exists.
pub struct Remote(Arc<Shared>);

impl Remote {
    /// Starts to fetch the beginning at once.
    pub fn open(client: &Client, key: &EpisodeKey) -> Result<Self> {
        Self::start(client, key, "processed.mp3")
    }

    /// The same for the original, which still has its ads.
    pub fn open_original(client: &Client, key: &EpisodeKey) -> Result<Self> {
        Self::start(client, key, "original.mp3")
    }

    fn start(client: &Client, key: &EpisodeKey, file: &'static str) -> Result<Self> {
        // Its own connections: those of `client` belong to another runtime.
        let client = client.fresh()?;
        let key = key.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let shared = Arc::new(Shared::default());
        let inner = shared.clone();
        std::thread::spawn(move || {
            while let Some(index) = next(&inner) {
                let result = runtime.block_on(fetch(&client, &key, file, index, &inner));
                let result = result.map_err(|e| client.in_words(e));
                store(&inner, index, result);
            }
        });
        Ok(Self(shared))
    }

    /// A reader at the start. It stops waiting for data as soon as `stop` is set.
    pub fn reader(&self, stop: Arc<AtomicBool>) -> RemoteReader {
        // A new reader is a new try.
        self.0.lock().error = None;
        self.0.changed.notify_all();
        RemoteReader {
            shared: self.0.clone(),
            position: 0,
            stop,
        }
    }

    /// Why reading failed, in words for the listener.
    pub fn error(&self) -> Option<Error> {
        self.0.lock().error.clone()
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.changed.notify_all();
    }
}

/// The next piece to fetch, or None once nobody needs any more.
fn next(shared: &Shared) -> Option<u64> {
    let mut state = shared.lock();
    loop {
        if state.closed {
            return None;
        }
        if state.error.is_none() && state.whole.is_none() {
            let end = state.total.map_or(u64::MAX, |t| t.div_ceil(PIECE));
            let near = state.wanted..=state.wanted + AHEAD;
            if let Some(index) = near
                .filter(|i| *i < end)
                .find(|i| !state.pieces.contains_key(i))
            {
                return Some(index);
            }
        }
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

async fn fetch(
    client: &Client,
    key: &EpisodeKey,
    file: &str,
    index: u64,
    shared: &Shared,
) -> Result<Piece> {
    let mut waits = RETRY.iter();
    loop {
        match client.piece(key, file, index * PIECE, PIECE).await {
            // These come and go. The others will not get better by asking again.
            Err(
                e @ (Error::Network(_)
                | Error::Truncated { .. }
                | Error::Server {
                    status: 502..=504, ..
                }),
            ) => {
                let Some(wait) = waits.next() else {
                    return Err(e);
                };
                tokio::time::sleep(Duration::from_secs(*wait)).await;
                if shared.lock().closed {
                    return Err(e);
                }
            }
            other => return other,
        }
    }
}

fn store(shared: &Shared, index: u64, result: Result<Piece>) {
    let mut state = shared.lock();
    match result {
        Ok(piece) => {
            state.total = Some(piece.total);
            if piece.whole {
                state.whole = Some(piece.bytes.into());
            } else {
                state.pieces.insert(index, piece.bytes.into());
            }
            while state.pieces.len() > KEEP {
                let wanted = state.wanted;
                let far = state.pieces.keys().copied();
                match far.max_by_key(|i| i.abs_diff(wanted)) {
                    Some(far) => state.pieces.remove(&far),
                    None => break,
                };
            }
        }
        Err(e) => state.error = Some(e),
    }
    drop(state);
    shared.changed.notify_all();
}

pub struct RemoteReader {
    shared: Arc<Shared>,
    position: u64,
    stop: Arc<AtomicBool>,
}

impl RemoteReader {
    /// The size of the file. Waits until the server has told it.
    pub fn len(&self) -> io::Result<u64> {
        self.wait(|s| s.total)
    }

    pub fn is_empty(&self) -> io::Result<bool> {
        Ok(self.len()? == 0)
    }

    fn wait<T>(&self, get: impl Fn(&State) -> Option<T>) -> io::Result<T> {
        let mut state = self.shared.lock();
        loop {
            if let Some(found) = get(&state) {
                return Ok(found);
            }
            if let Some(e) = &state.error {
                return Err(io::Error::other(e.to_string()));
            }
            if self.stop.load(Ordering::Relaxed) || state.closed {
                return Err(io::Error::other("stopped"));
            }
            let short = Duration::from_millis(100);
            state = self
                .shared
                .changed
                .wait_timeout(state, short)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl Read for RemoteReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let total = self.len()?;
        if self.position >= total || out.is_empty() {
            return Ok(0);
        }
        let index = self.position / PIECE;
        {
            let mut state = self.shared.lock();
            if state.wanted != index {
                state.wanted = index;
                self.shared.changed.notify_all();
            }
        }
        let (bytes, start) = self.wait(|s| {
            let whole = s.whole.clone().map(|b| (b, 0));
            whole.or_else(|| Some((s.pieces.get(&index)?.clone(), index * PIECE)))
        })?;
        let from = (self.position - start) as usize;
        let Some(left) = bytes.get(from..).filter(|b| !b.is_empty()) else {
            return Err(io::ErrorKind::UnexpectedEof.into());
        };
        let n = left.len().min(out.len());
        out[..n].copy_from_slice(&left[..n]);
        self.position += n as u64;
        Ok(n)
    }
}

impl Seek for RemoteReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.position.checked_add_signed(by),
            SeekFrom::End(by) => self.len()?.checked_add_signed(by),
        };
        self.position = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}
