pub type Result<T> = std::result::Result<T, Error>;

/// Messages are written for the person using the app. Clone, so UI messages can carry them.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// About a preview, in words of its own.
    #[error("{0}")]
    Early(String),
    /// About a YouTube video, in the server's words.
    #[error("{0}")]
    Video(String),
    #[error("That is not a valid server address. Try something like http://192.168.1.20:8000")]
    InvalidAddress,
    /// Asked for something that only a MinusPod server can do.
    #[error("This needs a MinusPod server.")]
    NoServer,
    #[error("The server needs a valid API token. {0}")]
    Unauthorized(String),
    #[error("The server did not accept that password.")]
    WrongPassword,
    #[error(
        "The server sends this address on to another one. Enter the address you see in the browser when MinusPod is open."
    )]
    Moved,
    #[error("Not found on the server. {0}")]
    NotFound(String),
    #[error("The server is limiting requests. Try again in {}.", wait(*.retry_after_secs))]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("The server answered with an error ({status}). {message}")]
    Server { status: u16, message: String },
    #[error(
        "The server has no transcript of the original, so ads cannot be marked here. Start this episode over first."
    )]
    NoWords,
    #[error(
        "The server no longer has the original of this episode, so it cannot even it out. Turn on “Even out loudness” for the podcast, then start the episode over."
    )]
    NoOriginal,
    #[error("Too little is said there for the server to learn from. Make the ad longer.")]
    TooShort,
    #[error(
        "The server has another version of this episode by now. Play it again from the list, then mark the ads."
    )]
    OtherVersion,
    #[error(
        "The server could not cut the episode again. The ads stay noted, so you can have it redo the cuts later."
    )]
    NotCut,
    #[error("Could not reach the server. {0}")]
    Network(String),
    #[error("The publisher of this podcast did not answer as expected. {0}")]
    Publisher(String),
    #[error("The podcast directory did not answer. {0}")]
    Directory(String),
    #[error("The server sent something this app does not understand. {0}")]
    Decode(String),
    #[error("Could not write to this device. {0}")]
    Io(String),
    #[error("The download list could not be read or saved. {0}")]
    Database(String),
    #[error(
        "The update did not arrive as it was released, so it was not installed. Try again later."
    )]
    BadUpdate,
    #[error("The download stopped early: got {got} of {expected} bytes.")]
    Truncated { got: u64, expected: u64 },
}

fn wait(secs: Option<u64>) -> String {
    secs.map_or_else(|| "a minute".into(), |s| format!("{s} seconds"))
}

impl Error {
    /// For an answer that began but did not come to its end. reqwest calls that a decoding error.
    pub(crate) fn broken_off(e: reqwest::Error) -> Self {
        let mut cause: Option<&dyn std::error::Error> = Some(&e);
        while let Some(e) = cause {
            if e.downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_timeout)
            {
                return Self::Network("It took too long to answer.".into());
            }
            cause = e.source();
        }
        Self::Network("The connection broke off. Try again.".into())
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // Where a client without a server sends what it cannot do itself. Nothing leaves the device.
        if e.url().is_some_and(|u| u.port() == Some(0)) {
            return Self::NoServer;
        }
        if e.is_decode() {
            return Self::Decode(e.without_url().to_string());
        }
        if e.is_timeout() {
            return Self::Network("It took too long to answer.".into());
        }
        // The outer message is only "error sending request"; the cause is what helps.
        let e = e.without_url();
        let mut cause: &dyn std::error::Error = &e;
        while let Some(next) = cause.source() {
            cause = next;
        }
        Self::Network(cause.to_string())
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e.to_string())
    }
}
