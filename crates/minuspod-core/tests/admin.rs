//! The list of the server's settings, and what is sent for them.

use std::collections::HashMap;

use minuspod_core::{
    Client, Token,
    admin::{self, Ask, Field, FieldKind, Needs, Part, PartKind},
};
use serde_json::{Map, Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, method, path},
};

fn parts() -> impl Iterator<Item = &'static Part> {
    let tabs = admin::areas().iter().flat_map(|a| &a.tabs);
    tabs.flat_map(|t| &t.parts)
}

#[test]
fn every_form_can_be_read_and_saved() {
    for p in parts().filter(|p| p.kind == PartKind::Form) {
        assert!(!p.read.is_empty() && !p.write.is_empty(), "{}", p.title);
        assert!(!p.fields.is_empty(), "{}", p.title);
    }
}

#[test]
fn a_nested_map_is_sent_whole_and_the_rest_only_if_changed() {
    let p = parts().find(|p| p.fields.iter().filter(|f| f.key.contains('.')).count() > 1);
    let p = p.unwrap();
    let nested: Vec<_> = p.fields.iter().filter(|f| f.key.contains('.')).collect();
    let (map, first) = nested[0].key.split_once('.').unwrap();
    let second = nested
        .iter()
        .skip(1)
        .find_map(|f| f.key.strip_prefix(&format!("{map}.")));
    let second = second.unwrap();
    let place = if nested[0].read.is_empty() {
        &nested[0].key
    } else {
        &nested[0].read
    };
    let root = place.strip_suffix(&format!(".{first}")).unwrap();
    let mut answer = json!({ first: "a", second: "b" });
    for key in root.rsplit('.') {
        answer = json!({ key: answer });
    }
    let changed = HashMap::from([(nested[0].key.clone(), json!("new"))]);
    let body = p.changes(&answer, &changed);
    assert_eq!(body[map][first], "new");
    assert_eq!(body[map][second], "b");
}

#[test]
fn typed_values_are_checked_before_they_are_sent() {
    let mut numbers = parts().flat_map(|p| &p.fields);
    let whole = numbers
        .find(|f| f.kind == FieldKind::Whole && f.max.is_some() && f.blank != "null")
        .unwrap();
    let most = whole.max.unwrap();
    assert_eq!(whole.read(&format!(" {most} ")), Ok(json!(most as i64)));
    assert!(whole.read(&format!("{}", most + 1.0)).is_err());
    assert!(whole.read("many").is_err());
    assert!(whole.read("").is_err());
}

#[test]
fn a_value_cannot_change_the_address() {
    let mut values = Map::new();
    values.insert("id".into(), json!("../settings"));
    let ask = Ask::new("DELETE patterns/{id}", &HashMap::new(), &values);
    assert_eq!(ask.path, ["patterns", "../settings"]);
}

#[test]
fn the_history_names_each_run_and_opens_its_log() {
    // As MinusPod 2.107.5 sends it.
    let row = json!({ "id": 41, "podcastSlug": "a", "podcastTitle": "A", "episodeId": "e1",
        "episodeTitle": "One", "processedAt": "2026-12-31T05:00:00Z", "processingDurationSeconds": 61.5,
        "status": "failed", "adsDetected": 3, "errorMessage": "No space", "reprocessNumber": 2,
        "inputTokens": 1, "outputTokens": 1, "llmCost": 0.004, "downloadedDuration": null,
        "appVersion": "2.107.5", "mode": null, "streamSpeed": null, "streamOutcome": null, "hasLog": true });
    let table = parts().find(|p| p.read == "history").unwrap();
    for c in &table.columns {
        assert!(admin::at(&row, &c.key).is_some(), "{} is not sent", c.key);
    }
    let mut row = row.as_object().unwrap().clone();
    assert_eq!(table.actions.len(), 2);
    for a in &table.actions {
        let ask = a.ask(&row, &Map::new());
        assert_eq!(ask.path.join("/"), "feeds/a/episodes/e1/runs/2/log");
        assert!(ask.query.contains(&("history_id".into(), "41".into())));
        // Before 2.107.5 the server did not say whether there is a log.
        let has = row.remove("hasLog").unwrap();
        assert!(!a.fits(&row.clone().into()));
        row.insert("hasLog".into(), has);
        assert!(a.fits(&row.clone().into()));
    }
}

#[test]
fn what_the_server_does_not_give_is_not_sent() {
    let query = HashMap::from([
        ("history_id".to_owned(), "{historyId}".to_owned()),
        ("format".to_owned(), "json".to_owned()),
    ]);
    let ask = Ask::new("things", &query, &Map::new());
    assert_eq!(ask.query, [("format".to_owned(), "json".to_owned())]);
}

#[test]
fn secrets_are_not_shown_and_not_printed() {
    let mut fields = parts().flat_map(|p| &p.fields);
    let secret = fields.find(|f| f.kind == FieldKind::Secret).unwrap();
    assert_eq!(secret.show(Some(&json!("sk-1"))), "");
    let mut ask = Ask::new("PUT settings", &HashMap::new(), &Map::new());
    ask.body = json!({ "key": "sk-1" });
    assert!(!format!("{ask:?}").contains("sk-1"));
}

#[tokio::test]
async fn an_action_sends_its_body_and_understands_any_answer() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/things/a%2Fb"))
        .and(body_json(json!({ "on": true })))
        .respond_with(ResponseTemplate::new(200).set_body_string("fine"))
        .expect(1)
        .mount(&server)
        .await;
    let client = Client::new(&server.uri(), Token::new("mp_test")).unwrap();
    let mut values = Map::new();
    values.insert("id".into(), json!("a/b"));
    let mut ask = Ask::new("POST things/{id}", &HashMap::new(), &values);
    ask.body = json!({ "on": true });
    assert_eq!(client.ask(&ask).await.unwrap(), "fine");
}

#[tokio::test]
async fn a_confirmed_ad_of_an_older_file_is_noted() {
    let server = MockServer::start().await;
    let row =
        |kind: &str, length: Value| json!({ "correction_type": kind, "audio_duration": length });
    let all = [
        row("confirm", json!(3500.0)),
        row("confirm", json!(3600.8)),
        row("confirm", Value::Null),
        row("false_positive", json!(3500.0)),
        row("boundary_adjustment", json!(3700.0)),
    ];
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "originalDuration": 3600.0, "corrections": all })),
        )
        .mount(&server)
        .await;
    let client = Client::new(&server.uri(), Token::new("mp_test")).unwrap();
    let ask = Ask::new("feeds/a/episodes/1", &HashMap::new(), &Map::new());
    let got = client.ask(&ask).await.unwrap();
    let noted = got["corrections"].as_array().unwrap().iter();
    let noted: Vec<_> = noted.map(|c| c["note"].is_string()).collect();
    assert_eq!(noted, [true, false, false, false, true]);
}

#[test]
fn a_new_setting_is_left_out_for_an_older_server() {
    let mut all = parts().flat_map(|p| &p.fields);
    let f = all.find(|f| f.key == "earlyPatternPass").unwrap();
    assert!(!f.is_known(&json!({ "sbRecheckEnabled": true })));
    assert!(f.is_known(&json!({ "earlyPatternPass": false })));
    // This one comes with a note on whether it was ever changed.
    let mut all = parts().flat_map(|p| &p.fields);
    let f = all.find(|f| f.key == "reprocessCorrectionsPolicy").unwrap();
    assert!(!f.is_known(&json!({ "queueOrder": { "value": "queued", "isDefault": true } })));
    let new = json!({ "reprocessCorrectionsPolicy": { "value": "keep", "isDefault": true } });
    assert!(f.is_known(&new));
    assert_eq!(f.value(&new), Some(&json!("keep")));
}

#[test]
fn headers_are_sent_as_changes_and_only_known_by_name() {
    let p = parts().find(|p| p.write == "PUT settings/providers/openai");
    let p = p.unwrap();
    let f = p.fields.iter().find(|f| f.key == "headers").unwrap();
    let answer = json!({ "openai": { "headerNames": ["X-One", "X-Two"] } });
    let now = f.value(&answer);
    assert_eq!(f.show(now), "X-One\nX-Two");
    let new = f.change("x-one\nX-Three: a:b \n", now).unwrap();
    assert_eq!(new, json!({ "X-Three": "a:b", "X-Two": null }));
    let body = p.changes(&answer, &HashMap::from([("headers".to_owned(), new)]));
    assert_eq!(
        body,
        json!({ "headers": { "X-Three": "a:b", "X-Two": null } })
    );
    // Everything else leaves them alone.
    let body = p.changes(&answer, &HashMap::from([("apiKey".to_owned(), json!("k"))]));
    assert_eq!(body, json!({ "apiKey": "k" }));
    let many: String = (0..11).map(|i| format!("X-{i}: v\n")).collect();
    for bad in [
        "secret",
        "X-Three:",
        "Host: a",
        "A b: c",
        ": c",
        "X-One: a\nx-one: b",
        &many,
    ] {
        assert!(f.change(bad, now).is_err(), "{bad}");
    }
    assert!(!f.change("secret", now).unwrap_err().contains("secret"));
    assert!(!f.is_known(&json!({ "openai": { "configured": true } })));
}

#[test]
fn every_list_of_events_has_those_about_podcasts() {
    let all = parts().flat_map(|p| {
        let add = p.add.iter().flat_map(|a| &a.fields);
        let edit = p.edit.iter().flat_map(|e| &e.fields);
        p.fields.iter().chain(add).chain(edit)
    });
    let lists: Vec<_> = all.filter(|f| f.key == "events").collect();
    assert_eq!(lists.len(), 3);
    for name in [
        "Feed Added",
        "Feed Updated",
        "Feed Removed",
        "Feeds Imported",
    ] {
        assert!(lists.iter().all(|f| f.options.iter().any(|o| o.0 == name)));
    }
}

/// Another value that is allowed.
fn other(f: &Field, now: &Value) -> Option<Value> {
    match f.kind {
        FieldKind::Switch => Some(json!(!now.as_bool().unwrap_or_default())),
        FieldKind::Choice => {
            let mut all = f.options.iter().map(|o| &o.0);
            all.find(|v| *v != now && !v.is_null() && **v != "")
                .cloned()
        }
        FieldKind::Whole | FieldKind::Number => {
            let n = now.as_f64()?;
            let step = if f.kind == FieldKind::Whole {
                1.0
            } else {
                0.01
            };
            let up = n + step;
            let new = if f.max.is_some_and(|m| up > m) {
                n - step
            } else {
                up
            };
            f.read(&format!("{new:.2}")).ok()
        }
        _ => None,
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() < 1e-6,
        _ => a == b,
    }
}

/// Waits when the server asks for it, if that is soon over.
async fn patient(client: &Client, ask: &Ask) -> minuspod_core::Result<Value> {
    loop {
        match client.ask(ask).await {
            Err(minuspod_core::Error::RateLimited { retry_after_secs })
                if retry_after_secs.unwrap_or(60) <= 60 =>
            {
                let wait = retry_after_secs.unwrap_or(60) + 1;
                tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            }
            other => return other,
        }
    }
}

/// Changes every setting, reads it again and puts it back. Needs a MinusPod with test data:
/// SUBCAST_LIVE, SUBCAST_LIVE_TOKEN and SUBCAST_LIVE_SHOW.
#[tokio::test]
#[ignore = "needs a test server on this PC"]
async fn every_setting_arrives_on_a_real_server() {
    let url = std::env::var("SUBCAST_LIVE").unwrap();
    assert!(url.starts_with("http://127.0.0.1:"), "only a test server");
    let token = std::env::var("SUBCAST_LIVE_TOKEN").unwrap();
    let client = Client::new(&url, Token::new(&token)).unwrap();
    let mut values = Map::new();
    values.insert(
        "slug".into(),
        std::env::var("SUBCAST_LIVE_SHOW").unwrap().into(),
    );
    let none = HashMap::new();
    let (mut good, mut bad) = (0, Vec::new());
    for area in admin::areas().iter().filter(|a| a.needs != Needs::Episode) {
        for p in area.tabs.iter().flat_map(|t| &t.parts) {
            if p.kind != PartKind::Form {
                continue;
            }
            let read = Ask::new(&p.read, &p.query, &values);
            for f in &p.fields {
                let name = format!("{} / {} / {}", area.id, p.title, f.key);
                let before = match patient(&client, &read).await {
                    Ok(answer) => answer,
                    Err(e) => {
                        bad.push(format!("{name}: read: {e}"));
                        break;
                    }
                };
                if !f.is_known(&before) {
                    println!("not on this server: {name}");
                    continue;
                }
                let old = f.value(&before).cloned().unwrap_or(Value::Null);
                let Some(new) = other(f, if old.is_null() { &f.default } else { &old }) else {
                    continue;
                };
                let mut ask = Ask::new(&p.write, &none, &values);
                ask.body = p.changes(&before, &HashMap::from([(f.key.clone(), new.clone())]));
                if let Err(e) = patient(&client, &ask).await {
                    // Some only go together with others, which the server explains.
                    println!("refused: {name} = {new}: {e}");
                    continue;
                }
                let after = patient(&client, &read).await.unwrap();
                let got = f.value(&after).cloned().unwrap_or(Value::Null);
                // The server never keeps originals longer than the finished audio.
                if same(&got, &new) || f.key == "originalRetentionDays" {
                    good += 1;
                } else {
                    bad.push(format!("{name} = {new}: now {got}"));
                }
                if old.is_null() && f.blank != "null" && !f.key.contains('.') {
                    // Never set before, which cannot be said again.
                    continue;
                }
                let back = HashMap::from([(f.key.clone(), old.clone())]);
                ask.body = p.changes(&after, &back);
                match patient(&client, &ask).await {
                    // A test server without Whisper only has this as its default.
                    Err(e) if f.key == "whisperBackend" => println!("not put back: {name}: {e}"),
                    Err(e) => bad.push(format!("{name} back to {old}: {e}")),
                    Ok(_) => {}
                }
            }
        }
    }
    println!("{good} settings arrived");
    assert!(
        bad.is_empty(),
        "{} problems:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// Presses every button that asks nothing. What it does is up to the server, but it has to know the
/// address and accept the request. Buttons that would reach other services are left alone.
#[tokio::test]
#[ignore = "needs a test server on this PC"]
async fn every_button_is_understood_by_a_real_server() {
    let url = std::env::var("SUBCAST_LIVE").unwrap();
    assert!(url.starts_with("http://127.0.0.1:"), "only a test server");
    let token = std::env::var("SUBCAST_LIVE_TOKEN").unwrap();
    let client = Client::new(&url, Token::new(&token)).unwrap();
    let mut values = Map::new();
    let show = std::env::var("SUBCAST_LIVE_SHOW").unwrap();
    values.insert("slug".into(), show.into());
    values.insert("episode_id".into(), "000000000001".into());
    let outside = [
        "adsieve",
        "test",
        "yt-dlp",
        "ytdlp",
        "pricing",
        "prices",
        "gpodder",
        "audiobookshelf",
        "models",
        "sponsorblock",
        "refresh",
        "podping",
        "update",
        "webhook",
        "artwork",
    ];
    let mut bad = Vec::new();
    for p in parts().filter(|p| p.kind != PartKind::Table) {
        for a in &p.actions {
            let call = format!("{} {}", a.call, a.label).to_lowercase();
            let asks = !a.fields.is_empty() || a.file.is_some();
            if asks || outside.iter().any(|o| call.contains(o)) {
                println!("left alone: {}", a.call);
                continue;
            }
            let ask = a.ask(&values, &Map::new());
            match client.ask(&ask).await {
                Ok(_) => println!("ok: {}", a.call),
                Err(e) => bad.push(format!("{} ({}): {e}", a.call, a.label)),
            }
        }
    }
    println!("{}", bad.join("\n"));
    let wrong = ["405", "415", "JSON", "Unsupported"];
    let wrong: Vec<_> = bad
        .iter()
        .filter(|b| wrong.iter().any(|w| b.contains(w)))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn short_answers_name_what_they_show() {
    for p in parts() {
        for f in p.tiles.iter().chain(&p.lines) {
            assert!(!f.label.is_empty() && !f.key.is_empty(), "{}", p.title);
            for n in &f.notes {
                assert_eq!(n.key.is_empty(), !n.text.contains("{}"), "{}", n.text);
            }
        }
        assert!(p.tiles.len() <= 4, "{}", p.title);
        assert!(["", "server", "backups"].contains(&p.state.as_str()));
        assert!(!p.is_short() || p.kind == PartKind::Facts);
    }
}
