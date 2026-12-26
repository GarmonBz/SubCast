use minuspod_core::{Error, UpdateKind, Updates};
use serde_json::json;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

const API: &str = "/repos/GarmonBz/SubCast/releases/latest";
const FILE: &str = "/GarmonBz/SubCast/releases/download/v0.1.10/SubCast.apk";
const SUM: &str = "sha256:";

async fn github(from: Option<&str>, digest: serde_json::Value) -> (MockServer, Updates) {
    let site = MockServer::start().await;
    let url = format!("{}{FILE}", from.unwrap_or(&site.uri()));
    let asset =
        json!({ "name": "SubCast.apk", "size": 7, "digest": digest, "browser_download_url": url });
    let latest = json!({ "tag_name": "v0.1.10", "assets": [asset] });
    Mock::given(path(API))
        .respond_with(ResponseTemplate::new(200).set_body_json(latest))
        .mount(&site)
        .await;
    Mock::given(path(FILE))
        .respond_with(ResponseTemplate::new(200).set_body_bytes("new app"))
        .mount(&site)
        .await;
    let updates = Updates::at(&site.uri(), &site.uri()).unwrap();
    (site, updates)
}

fn sum(hex: &str) -> serde_json::Value {
    json!(format!("{SUM}{hex}"))
}

#[tokio::test]
async fn a_newer_release_is_found_and_fetched() {
    let good = "3e251d279782d6b3aff8badc87bbb7c56ab11550d8441c03ae951d1c9d759274";
    let (_site, u) = github(None, sum(good)).await;
    for same in ["0.1.10", "0.2.0"] {
        assert_eq!(u.newer_than(same, UpdateKind::Android).await, Ok(None));
    }
    // This release has no file for Windows.
    let windows = u.newer_than("0.1.9", UpdateKind::WindowsSetup).await;
    assert_eq!(windows, Ok(None));
    let new = u.newer_than("0.1.9", UpdateKind::Android).await;
    let new = new.unwrap().unwrap();
    assert_eq!(new.version, "0.1.10");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("SubCast.apk");
    u.fetch(&new, &file, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read(file).unwrap(), b"new app");
}

#[tokio::test]
async fn a_file_that_was_changed_is_thrown_away() {
    let (_site, u) = github(None, sum(&"0".repeat(64))).await;
    let new = u.newer_than("0.1.9", UpdateKind::Android).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("SubCast.apk");
    let got = u.fetch(&new.unwrap().unwrap(), &file, |_, _| {}).await;
    assert_eq!(got, Err(Error::BadUpdate));
    assert!(!file.exists());
}

#[tokio::test]
async fn files_from_elsewhere_or_without_a_fingerprint_are_not_offered() {
    let (_a, elsewhere) = github(Some("https://files.example"), sum(&"0".repeat(64))).await;
    let (_b, unknown) = github(None, serde_json::Value::Null).await;
    for u in [elsewhere, unknown] {
        assert_eq!(u.newer_than("0.1.9", UpdateKind::Android).await, Ok(None));
    }
}
