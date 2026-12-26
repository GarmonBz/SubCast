//! The sync service itself. `main.rs` runs it.

mod library;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
    routing::{get, post},
};
pub use library::Library;
use listening_protocol::Request;

struct App {
    library: Library,
    token: String,
}

pub fn router(library: Library, token: String) -> Router {
    let app = App { library, token };
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/api/v1/listening/sync", post(sync))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .with_state(Arc::new(app))
}

async fn sync(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    body: Result<Json<Request>, JsonRejection>,
) -> Response {
    let sent = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok());
    let sent = sent
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !equal(sent, &app.token) {
        return refuse(StatusCode::UNAUTHORIZED, "The token is not right.");
    }
    let req = match body {
        Ok(Json(req)) => req,
        Err(e) => return refuse(e.status(), &e.body_text()),
    };
    if let Err(e) = library::check(&req) {
        return refuse(StatusCode::BAD_REQUEST, e);
    }
    let done = tokio::task::spawn_blocking(move || app.library.sync(&req, library::now_ms())).await;
    match done {
        Ok(Ok(answer)) => Json(answer).into_response(),
        Ok(Err(e)) => {
            eprintln!("Database: {e}");
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The database did not work.",
            )
        }
        Err(e) => {
            eprintln!("Sync: {e}");
            refuse(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong.")
        }
    }
}

fn refuse(status: StatusCode, error: &str) -> Response {
    (status, Json(serde_json::json!({ "error": error }))).into_response()
}

/// Takes the same time wherever the first difference is.
fn equal(a: &str, b: &str) -> bool {
    let differ = a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y));
    a.len() == b.len() && std::hint::black_box(differ) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_token_is_right() {
        assert!(equal("abc", "abc"));
        assert!(!equal("ab", "abc") && !equal("abd", "abc") && !equal("", "abc"));
    }
}
