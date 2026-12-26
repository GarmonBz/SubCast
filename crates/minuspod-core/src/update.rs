//! Looks for a newer SubCast on GitHub and fetches it. Nothing about the MinusPod server, the
//! library or the listener is sent there.

use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use url::Url;

use crate::{
    Error, Result,
    client::{REQUEST_TIMEOUT, http, save, send},
};

const REPO: &str = "GarmonBz/SubCast";
/// Far more than any release has. Stops a wrong answer from filling the disk.
const LARGEST: u64 = 300 * 1024 * 1024;

/// Which of a release's files this installation needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    WindowsSetup,
    /// The program alone, without an installer.
    WindowsProgram,
    Android,
}

impl Kind {
    pub fn file(self) -> &'static str {
        match self {
            Self::WindowsSetup => "SubCast-Setup.exe",
            Self::WindowsProgram => "SubCast.exe",
            Self::Android => "SubCast.apk",
        }
    }
}

/// A version of SubCast that is newer than this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Without the v, as in 0.1.3.
    pub version: String,
    pub size: u64,
    url: Url,
    /// What GitHub computed when the file was uploaded.
    sha256: String,
}

#[derive(Debug, Clone)]
pub struct Updates {
    http: reqwest::Client,
    api: Url,
    /// Every file has to come from below this address.
    files: String,
}

impl Updates {
    pub fn new() -> Result<Self> {
        // Set only when a test build is made. A release always asks GitHub.
        match option_env!("SUBCAST_TEST_UPDATES") {
            Some(site) => Self::at(site, site),
            None => Self::at("https://api.github.com", "https://github.com"),
        }
    }

    /// Other addresses, for tests.
    pub fn at(api: &str, site: &str) -> Result<Self> {
        let api = format!("{api}/repos/{REPO}/releases/latest");
        Ok(Self {
            http: http().build()?,
            api: Url::parse(&api).map_err(|_| Error::InvalidAddress)?,
            files: format!("{site}/{REPO}/releases/download/"),
        })
    }

    /// The latest release if it is newer than this app and has the file that is needed.
    pub async fn look(&self, kind: Kind) -> Result<Option<Release>> {
        self.newer_than(env!("CARGO_PKG_VERSION"), kind).await
    }

    pub async fn newer_than(&self, mine: &str, kind: Kind) -> Result<Option<Release>> {
        #[derive(Deserialize)]
        struct Latest {
            tag_name: String,
            #[serde(default)]
            assets: Vec<Asset>,
        }
        #[derive(Deserialize)]
        struct Asset {
            name: String,
            size: u64,
            digest: Option<String>,
            browser_download_url: String,
        }
        let ask = self.http.get(self.api.clone()).timeout(REQUEST_TIMEOUT);
        let body = match send(ask).await {
            Ok(res) => res.bytes().await.map_err(Error::broken_off)?,
            // There is no release yet.
            Err(Error::NotFound(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        let latest: Latest =
            serde_json::from_slice(&body).map_err(|e| Error::Decode(e.to_string()))?;
        if number(&latest.tag_name) <= number(mine) {
            return Ok(None);
        }
        let Some(a) = latest.assets.into_iter().find(|a| a.name == kind.file()) else {
            return Ok(None);
        };
        let url = Url::parse(&a.browser_download_url).ok();
        let url = url.filter(|u| u.as_str().starts_with(&self.files) && a.size <= LARGEST);
        // Without the fingerprint nobody could tell whether the file arrived as it was meant.
        let sha256 = a.digest.as_deref().and_then(|d| d.strip_prefix("sha256:"));
        Ok(url.zip(sha256).map(|(url, sha256)| Release {
            version: latest.tag_name.trim_start_matches('v').to_owned(),
            size: a.size,
            url,
            sha256: sha256.to_lowercase(),
        }))
    }

    /// Saves the file, and throws it away again if it is not the one that was released.
    pub async fn fetch(
        &self,
        release: &Release,
        dest: &Path,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<()> {
        let mut res = send(self.http.get(release.url.clone())).await?;
        if res.content_length().is_some_and(|n| n != release.size) {
            return Err(Error::BadUpdate);
        }
        save(&mut res, dest, progress).await?;
        if fingerprint(dest).await? != release.sha256 {
            tokio::fs::remove_file(dest).await?;
            return Err(Error::BadUpdate);
        }
        Ok(())
    }
}

async fn fingerprint(file: &Path) -> Result<String> {
    let mut file = tokio::fs::File::open(file).await?;
    let mut sum = Sha256::new();
    let mut part = vec![0; 256 * 1024];
    loop {
        let n = file.read(&mut part).await?;
        if n == 0 {
            break;
        }
        sum.update(&part[..n]);
    }
    Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// `v0.1.10` as numbers that can be compared. None is older than everything.
fn number(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.trim_start_matches('v').split('.');
    let mut next = || parts.next()?.parse().ok();
    let found = [next()?, next()?, next()?];
    parts.next().is_none().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(number("v0.1.10") > number("0.1.9"));
        assert!(number("0.2.0") > number("0.1.10"));
        assert_eq!(number("v0.1.2"), number("0.1.2"));
        for odd in ["latest", "v1", "0.1.2-beta", "1.2.3.4", ""] {
            assert_eq!(number(odd), None, "{odd}");
        }
    }
}
