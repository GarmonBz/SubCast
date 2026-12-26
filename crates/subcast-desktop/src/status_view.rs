//! What a long answer of the server says in short: tiles, lines with a dot, and bars.

use iced::{
    Alignment::{Center, End},
    Color,
    Length::{Fill, FillPortion},
    widget::{button, column, container, row, space, svg},
};
use minuspod_core::admin::{self, Fact, Form, Part, Tone, at};
use serde_json::Value;

use crate::{
    format,
    server::{ServerEvent, server},
    server_view::{moment, short, written},
    theme::{self, *},
    view::{El, b, icon, t},
};

/// The highest bar.
const HIGH: f32 = 84.0;

/// One line about how something is.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub tone: Option<Tone>,
    pub label: String,
    pub text: String,
}

fn line(tone: Tone, label: &str, text: impl Into<String>) -> Line {
    Line {
        tone: Some(tone),
        label: label.into(),
        text: text.into(),
    }
}

fn ink(tone: Tone) -> Color {
    match tone {
        Tone::Good => OK,
        Tone::Warn => place::IN_PROGRESS,
        Tone::Bad => DANGER_TEXT,
        Tone::Off => TEXT3,
    }
}

/// 1204 becomes 1,204.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn say(form: Form, value: &Value) -> String {
    match (form, value.as_u64()) {
        (Form::Plain, Some(n)) => grouped(n),
        _ => written(form, value),
    }
}

/// The large text of a tile.
fn large(f: &Fact, answer: &Value) -> String {
    let text = admin::sum(answer, &f.key).map(|v| say(f.form, &v));
    text.filter(|t| !t.is_empty())
        .unwrap_or_else(|| if f.blank.is_empty() { "–" } else { &f.blank }.into())
}

/// The small print of a tile, without what is 0.
pub fn notes(f: &Fact, answer: &Value) -> String {
    let all = f.notes.iter().filter_map(|n| {
        if n.key.is_empty() {
            return Some(n.text.clone());
        }
        let value = admin::sum(answer, &n.key)?;
        let number = value.as_f64();
        let text = match (n.form, number) {
            (_, Some(0.0)) => return None,
            (Form::Money, Some(n)) if (0.01..1.0).contains(&n) => match (n * 100.0).round() {
                1.0 => "1 cent".into(),
                cents => format!("{cents} cents"),
            },
            // An average with one digit says enough.
            (Form::Plain, Some(n)) if value.is_f64() => ((n * 10.0).round() / 10.0).to_string(),
            (form, _) => say(form, &value),
        };
        let one = text == "1" && n.text.ends_with('s');
        let words = if one {
            n.text.trim_end_matches('s')
        } else {
            &n.text
        };
        (!text.is_empty()).then(|| words.replace("{}", &text))
    });
    all.collect::<Vec<_>>().join(", ")
}

pub fn tiles<'a>(facts: &'a [Fact], answer: &'a Value, bare: bool) -> El<'a> {
    let color = if bare { BG } else { SURFACE };
    let noted = facts.iter().any(|f| !notes(f, answer).is_empty());
    let high = if noted { 96 } else { 74 };
    let all = facts.iter().map(|f| {
        let small = notes(f, answer);
        let small = (!small.is_empty()).then(|| t(small, 13, TEXT3));
        let names = column![
            t(f.label.as_str(), 13, TEXT3),
            b(large(f, answer), 22),
            small
        ];
        container(names.spacing(4))
            .padding([14, 16])
            .width(FillPortion(1))
            // All as high as the highest.
            .height(high)
            .style(theme::panel(color, 10.0))
            .into()
    });
    // Two tiles would be as wide as the page.
    let rest = 4_usize.saturating_sub(facts.len());
    let rest = (0..rest).map(|_| space().width(FillPortion(1)).into());
    row(all.chain(rest)).spacing(12).into()
}

/// All lines of a part.
pub fn lines(p: &Part, answer: &Value) -> Vec<Line> {
    let mut all = match p.state.as_str() {
        "server" => server_state(answer),
        "backups" => backups(answer),
        _ => Vec::new(),
    };
    for f in &p.lines {
        let value = admin::sum(answer, &f.key).unwrap_or_default();
        let raw = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        let (tone, text) = match f.words.get(&raw) {
            Some((text, tone)) => (Some(*tone), text.clone()),
            // A word that this app does not know yet.
            None if !f.words.is_empty() && !value.is_null() => {
                (Some(Tone::Warn), format::stage(&short(&value)))
            }
            None => (None, say(f.form, &value)),
        };
        let text = if text.is_empty() {
            f.blank.clone()
        } else {
            text
        };
        if !text.is_empty() {
            let label = f.label.clone();
            let tone = tone.or((label == "Problem").then_some(Tone::Bad));
            all.push(Line { tone, label, text });
        }
    }
    all
}

pub fn line_rows<'a>(all: Vec<Line>) -> El<'a> {
    let dots = all.iter().any(|l| l.tone.is_some());
    let rows = all.into_iter().map(|l| {
        let dot = dots.then(|| {
            let color = l.tone.map(ink);
            container(space().width(9).height(9)).style(move |theme| {
                color.map_or_else(Default::default, |c| theme::panel(c, 4.5)(theme))
            })
        });
        let name = t(l.label, 14, TEXT).width(200);
        row![dot, name, t(l.text, 14, TEXT2).width(Fill)]
            .spacing(12)
            .align_y(Center)
            .into()
    });
    column(rows).spacing(12).into()
}

fn yes(answer: &Value, path: &str) -> Option<bool> {
    at(answer, path)?.as_bool()
}

fn word<'a>(answer: &'a Value, path: &str) -> &'a str {
    at(answer, path).and_then(Value::as_str).unwrap_or_default()
}

/// How the parts of the server are, from `system/status`.
fn server_state(v: &Value) -> Vec<Line> {
    let mut all = Vec::new();
    let backup = |name: &str| yes(v, &format!("failover.targets.{name}.active")) == Some(true);
    let unreachable =
        |name: &str| yes(v, &format!("failover.probes.{name}.reachable")) == Some(false);

    if at(v, "llm").is_some() {
        let (tone, text) = if yes(v, "llm.configured") == Some(false) {
            (Tone::Off, "Not set up".to_owned())
        } else if backup("llm-a") {
            (Tone::Warn, "Using the backup provider".into())
        } else {
            let last = word(v, "llm.lastCall.outcome");
            match word(v, "llm.breaker.state") {
                "open" => {
                    let wait = at(v, "llm.breaker.retryAfterSeconds").and_then(Value::as_f64);
                    let wait = wait.map(|n| format!(", next try in {}", format::long(n)));
                    let text = format!("Paused after errors{}", wait.unwrap_or_default());
                    (Tone::Bad, text)
                }
                "half_open" => (Tone::Warn, "Trying again after errors".into()),
                _ if last == "failure" => (Tone::Bad, "The last request failed".into()),
                _ if unreachable("llm-a") => (Tone::Bad, "Cannot be reached".into()),
                _ if last == "success" => (Tone::Good, "Working".into()),
                _ => (Tone::Off, "Not used yet".into()),
            }
        };
        all.push(line(tone, "AI", text));
    }
    if at(v, "transcriber").is_some() {
        let (tone, text) = if backup("transcriber") {
            (Tone::Warn, "Using the backup".to_owned())
        } else if yes(v, "transcriber.available") == Some(false) {
            let why = word(v, "transcriber.reason");
            let why = if why.is_empty() { "Not available" } else { why };
            (Tone::Bad, why.to_owned())
        } else if yes(v, "transcriber.probed") == Some(false)
            || at(v, "transcriber.lastOutcome").is_some_and(Value::is_null)
        {
            (Tone::Off, "Not used yet".into())
        } else {
            (Tone::Good, "Working".into())
        };
        all.push(line(tone, "Transcription", text));
    }
    if at(v, "feedRefresh").is_some() {
        let when = |path| Some(word(v, path)).filter(|w| !w.is_empty()).map(moment);
        let last = when("feedRefresh.lastSuccessfulRefreshAt");
        let (tone, text) = if yes(v, "feedRefresh.outageDegraded") == Some(true) {
            let n = at(v, "feedRefresh.outageAffectedCount").and_then(Value::as_u64);
            let n = format::count(n.unwrap_or_default() as usize, "podcast");
            let next = when("feedRefresh.nextRetryAt").map(|w| format!(", next try {w}"));
            let next = next.unwrap_or_default();
            (Tone::Warn, format!("{n} could not be reached{next}"))
        } else if let Some(last) = last {
            (Tone::Good, format!("Last on {last}"))
        } else {
            (Tone::Off, "Not yet".into())
        };
        all.push(line(tone, "Looking for episodes", text));
    }
    if at(v, "podping").is_some() {
        let (tone, text) = if yes(v, "podping.listenerEnabled") != Some(true) {
            (Tone::Off, "Off")
        } else if yes(v, "podping.allNodesDown") == Some(true) {
            (Tone::Bad, "None of its servers can be reached")
        } else {
            (Tone::Good, "Listening")
        };
        all.push(line(tone, "Podping", text));
    }
    if let Some(sieve) = at(v, "patternServer") {
        let hold = word(sieve, "holdUntil");
        let (tone, text) = if sieve.is_null() {
            (Tone::Off, "Off".to_owned())
        } else if !hold.is_empty() {
            (Tone::Warn, format!("Paused until {}", moment(hold)))
        } else {
            match yes(sieve, "reachable") {
                Some(true) => (Tone::Good, "Working".into()),
                Some(false) => (Tone::Bad, "Cannot be reached".into()),
                None => (Tone::Off, "Not checked yet".into()),
            }
        };
        all.push(line(tone, "AdSieve", text));
    }
    if at(v, "culvert").is_some() {
        let state = word(v, "culvert.status.state");
        let (tone, text) = match state {
            _ if yes(v, "culvert.enabled") != Some(true) => (Tone::Off, "Off".to_owned()),
            "connected" => (Tone::Good, "Connected".into()),
            "" => (Tone::Off, "Not known".into()),
            other => (Tone::Warn, format::stage(other)),
        };
        all.push(line(tone, "Access from outside", text));
    }
    let bare = at(v, "security.plaintextSecretsCount").and_then(Value::as_u64);
    if let Some(n) = bare.filter(|n| *n > 0) {
        let text = format!("{} not encrypted", format::count(n as usize, "key"));
        all.push(line(Tone::Warn, "Saved keys", text));
    }
    all
}

/// What stands in when a service fails.
fn backups(v: &Value) -> Vec<Line> {
    let all = [
        ("llm-a", "AI"),
        ("llm-b", "Second AI provider"),
        ("transcriber", "Transcription"),
    ];
    let all = all.into_iter().filter_map(|(key, name)| {
        let target = at(v, "targets")?.get(key)?;
        let is = |key| yes(target, key) == Some(true);
        let (tone, text) = if is("active") {
            let since = Some(word(target, "since")).filter(|w| !w.is_empty());
            let since = since.map(|w| format!(" since {}", moment(w)));
            (
                Tone::Warn,
                format!("The backup is in use{}", since.unwrap_or_default()),
            )
        } else if !is("configured") {
            (Tone::Off, "No backup set up".into())
        } else if !is("enabled") {
            (Tone::Off, "The backup is turned off".into())
        } else {
            (Tone::Good, "The backup is ready".into())
        };
        Some(line(tone, name, text))
    });
    all.collect()
}

/// The first two columns of a table as bars.
pub fn chart<'a>(p: &'a Part, answer: &'a Value) -> El<'a> {
    let rows = at(answer, &p.at).and_then(Value::as_array);
    let rows = rows.map(Vec::as_slice).unwrap_or_default();
    let [name, number, ..] = p.columns.as_slice() else {
        return space().into();
    };
    let count = |r: &Value| at(r, &number.key).and_then(Value::as_u64).unwrap_or(0);
    let most = rows.iter().map(count).max().unwrap_or(0);
    if most == 0 {
        return t("Nothing yet.", 14, TEXT2).into();
    }
    let bars = rows.iter().map(|r| {
        let n = count(r);
        let day: String = word(r, &name.key).chars().take(3).collect();
        let high = (HIGH * n as f32 / most as f32).max(if n > 0 { 2.0 } else { 0.0 });
        let bar = container(space().width(36).height(high)).style(theme::panel(ACCENT, 3.0));
        column![t(grouped(n), 13, TEXT2), bar, t(day, 13, TEXT3)]
            .spacing(5)
            .align_x(Center)
            .width(FillPortion(1))
            .into()
    });
    row(bars).align_y(End).into()
}

/// The button that shows all that the server said.
pub fn fold<'a>(open: bool) -> El<'a> {
    let arrow = if open {
        icon!("up", 16, TEXT3)
    } else {
        icon!("down", 16, TEXT3)
    };
    let all = button(row![t("Technical details", 14, TEXT2).width(Fill), arrow].align_y(Center))
        .width(Fill)
        .padding([14, 20])
        .style(theme::btn(Kind::Quiet(open)))
        .on_press(server(ServerEvent::Details));
    container(all).style(theme::panel(BG, 10.0)).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn told(all: &[Line], label: &str) -> (Option<Tone>, String) {
        let l = all.iter().find(|l| l.label == label).unwrap();
        (l.tone, l.text.clone())
    }

    #[test]
    fn the_state_names_what_is_wrong() {
        let good = json!({
            "llm": { "configured": true, "breaker": { "state": "closed" }, "lastCall": { "outcome": "success" } },
            "transcriber": { "available": true, "lastOutcome": { "status": "ok" } },
            "feedRefresh": { "lastSuccessfulRefreshAt": "2026-12-26T13:30:00Z", "outageDegraded": false },
            "podping": { "listenerEnabled": true, "allNodesDown": false },
            "patternServer": { "reachable": true },
            "culvert": { "enabled": true, "status": { "state": "connected" } },
        });
        let all = server_state(&good);
        assert_eq!(all.len(), 6);
        assert!(all.iter().all(|l| l.tone == Some(Tone::Good)), "{all:?}");

        let bad = json!({
            "llm": { "configured": true, "breaker": { "state": "open", "retryAfterSeconds": 120 } },
            "transcriber": { "available": false, "reason": "No program" },
            "feedRefresh": { "outageDegraded": true, "outageAffectedCount": 2, "nextRetryAt": null },
            "podping": { "listenerEnabled": true, "allNodesDown": true },
            "patternServer": null,
            "security": { "plaintextSecretsCount": 1 },
        });
        let all = server_state(&bad);
        let bad = |text: &str| (Some(Tone::Bad), text.to_owned());
        assert_eq!(
            told(&all, "AI"),
            bad("Paused after errors, next try in 2 min")
        );
        assert_eq!(told(&all, "Transcription"), bad("No program"));
        let (tone, text) = told(&all, "Looking for episodes");
        assert_eq!(
            (tone, text.as_str()),
            (Some(Tone::Warn), "2 podcasts could not be reached")
        );
        assert_eq!(told(&all, "Podping").0, Some(Tone::Bad));
        assert_eq!(told(&all, "AdSieve").0, Some(Tone::Off));
        assert_eq!(told(&all, "Saved keys").1, "1 key not encrypted");
        // An older server leaves some of it out.
        assert!(server_state(&json!({})).is_empty());
    }

    #[test]
    fn tiles_add_up_and_leave_out_what_is_nothing() {
        let area = &admin::areas()[0].tabs[0].parts[0];
        let answer = json!({ "episodes": { "total": 1318, "byStatus": { "failed": 1, "permanently_failed": 1 } } });
        let f = area.tiles.iter().find(|f| f.label == "Episodes").unwrap();
        assert_eq!(large(f, &answer), "1,318");
        assert_eq!(notes(f, &answer), "2 failed");
        assert_eq!(large(f, &json!({})), "–");
        assert_eq!(notes(f, &json!({})), "");
    }
}
