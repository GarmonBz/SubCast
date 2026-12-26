//! Runs next to MinusPod and holds what it has no place for: where you are in each episode, what you
//! have played and what comes next. `README.md` here says how to run it.

use std::{
    env, fs,
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    time::Duration,
};

use subcast_sync::{Library, router};

type Problem = Box<dyn std::error::Error + Send + Sync>;

fn main() -> Result<(), Problem> {
    let port = match env::var("SUBCAST_SYNC_PORT") {
        Ok(port) => port.parse()?,
        Err(_) => 8090,
    };
    let dir = PathBuf::from(env::var_os("SUBCAST_SYNC_DATA").unwrap_or_else(|| "data".into()));
    match env::args().nth(1).as_deref() {
        None => serve(&dir, port),
        Some("token") => {
            println!("{}", token(&dir)?);
            Ok(())
        }
        Some("health") => healthy(port),
        Some(other) => Err(format!("unknown command {other}; use token, health or none").into()),
    }
}

#[tokio::main]
async fn serve(dir: &Path, port: u16) -> Result<(), Problem> {
    let token = token(dir)?;
    let library = Library::open(&dir.join("listening.db"))?;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    println!(
        "SubCast sync is listening on port {}.",
        listener.local_addr()?.port()
    );
    println!("To see the token for the app, run: subcast-sync token");
    axum::serve(listener, router(library, token))
        .with_graceful_shutdown(stopped())
        .await?;
    Ok(())
}

/// The token from the environment, or one made up at the first start.
fn token(dir: &Path) -> Result<String, Problem> {
    if let Ok(token) = env::var("SUBCAST_SYNC_TOKEN") {
        let token = token.trim().to_owned();
        if token.len() < 16 {
            return Err("SUBCAST_SYNC_TOKEN must have at least 16 characters".into());
        }
        return Ok(token);
    }
    fs::create_dir_all(dir)?;
    let file = dir.join("token");
    if let Ok(token) = fs::read_to_string(&file)
        && !token.trim().is_empty()
    {
        return Ok(token.trim().to_owned());
    }
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&file)?.write_all(token.as_bytes())?;
    Ok(token)
}

/// For Docker, whose image has no curl.
fn healthy(port: u16) -> Result<(), Problem> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(b"GET /health HTTP/1.0\r\n\r\n")?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    if answer.contains(" 200 ") {
        return Ok(());
    }
    Err("not healthy".into())
}

/// Docker sends SIGTERM, which the first process of a container ignores unless it asks for it.
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_made_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let first = token(dir.path()).unwrap();
        assert_eq!(first.len(), 64);
        assert_eq!(token(dir.path()).unwrap(), first);
    }
}
