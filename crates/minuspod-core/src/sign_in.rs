//! Turns the MinusPod password into an API token of this device's own.

use std::collections::BTreeMap;

use reqwest::{
    Method, RequestBuilder, Response,
    header::{COOKIE, SET_COOKIE},
    redirect,
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    Client, Error, Result, Token,
    client::{REQUEST_TIMEOUT, http, send},
};

const CSRF_COOKIE: &str = "minuspod_csrf";
/// What the server allows for a token's name.
const NAME_LENGTH: usize = 64;

#[derive(Deserialize)]
struct Named {
    id: i64,
    name: String,
    prefix: String,
}

#[derive(Deserialize)]
struct Tokens {
    tokens: Vec<Named>,
}

#[derive(Deserialize)]
struct Created {
    token: String,
}

/// A browser-like login, which only lives until the token is there.
struct Login {
    client: Client,
    cookies: BTreeMap<String, String>,
}

impl Client {
    /// Logs in with the password, creates an API token called `name` and logs out again. The
    /// password is not kept. A server without a password gives a client without a token.
    ///
    /// `old` is the token this device used before. The server is told to revoke it.
    pub async fn sign_in(
        address: &str,
        password: &str,
        name: &str,
        old: Option<&Token>,
    ) -> Result<Self> {
        // A redirect could carry the password to some other server.
        let http = http()
            .read_timeout(REQUEST_TIMEOUT)
            .redirect(redirect::Policy::none())
            .build()?;
        let mut client = Self::new(address, None)?;
        client.http = http;
        let mut login = Login {
            client,
            cookies: BTreeMap::new(),
        };
        let req = login.request(Method::POST, &["auth", "login"]);
        login
            .send(req.json(&json!({ "password": password })))
            .await
            .map_err(|e| match e {
                Error::Unauthorized(_) => Error::WrongPassword,
                other => other,
            })?;
        if login.cookies.is_empty() {
            return Self::new(address, None);
        }
        let token = login.create_token(name, old).await;
        // The token works without the login, so nothing is lost if this fails.
        let out = login.request(Method::POST, &["auth", "logout"]);
        let _ = login.send(out).await;
        Self::new(address, Some(token?))
    }
}

impl Login {
    fn request(&self, method: Method, path: &[&str]) -> RequestBuilder {
        let mut req = self.client.request(method, path);
        if !self.cookies.is_empty() {
            let all: Vec<_> = self
                .cookies
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            req = req.header(COOKIE, all.join("; "));
        }
        match self.cookies.get(CSRF_COOKIE) {
            Some(csrf) => req.header("X-CSRF-Token", csrf),
            None => req,
        }
    }

    async fn send(&mut self, req: RequestBuilder) -> Result<Response> {
        let res = send(req.timeout(REQUEST_TIMEOUT))
            .await
            .map_err(|e| match e {
                Error::Server { status, .. } if (300..400).contains(&status) => Error::Moved,
                other => other,
            })?;
        for cookie in res.headers().get_all(SET_COOKIE) {
            let pair = cookie.to_str().ok().and_then(|c| c.split(';').next());
            if let Some((name, value)) = pair.and_then(|p| p.split_once('=')) {
                self.cookies.insert(name.trim().into(), value.trim().into());
            }
        }
        Ok(res)
    }

    async fn create_token(&mut self, name: &str, old: Option<&Token>) -> Result<Token> {
        let list = self.request(Method::GET, &["auth", "tokens"]);
        let known = self.send(list).await?.json::<Tokens>().await?.tokens;
        let name = free_name(name, &known);
        let create = self.request(Method::POST, &["auth", "tokens"]);
        let created = self.send(create.json(&json!({ "name": name }))).await?;
        let token = Token::new(&created.json::<Created>().await?.token)
            .ok_or_else(|| Error::Decode("The new token is empty.".into()))?;
        // The server shows the first 8 characters of a token, which is enough to know ours.
        let old = old.and_then(|t| t.expose().strip_prefix("mp_")?.get(..8));
        if let Some(old) = old.and_then(|p| known.iter().find(|t| t.prefix == p)) {
            let revoke = self.request(Method::DELETE, &["auth", "tokens", &old.id.to_string()]);
            // At worst an unused token stays in the server's list.
            let _ = self.send(revoke).await;
        }
        Ok(token)
    }
}

/// The server refuses a name that another token has.
fn free_name(name: &str, known: &[Named]) -> String {
    let cut = |end: &str| {
        let room = NAME_LENGTH - end.chars().count();
        let name: String = name.trim().chars().take(room).collect();
        format!("{}{end}", name.trim_end())
    };
    let taken = |name: &String| {
        let name = name.to_lowercase();
        known.iter().any(|t| t.name.to_lowercase() == name)
    };
    let numbered = (2..).map(|n| cut(&format!(" ({n})")));
    std::iter::once(cut(""))
        .chain(numbered)
        .find(|name| !taken(name))
        .expect("there is always a higher number")
}
