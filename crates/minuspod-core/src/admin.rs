//! Everything else that a MinusPod server can do: its settings, tables and tools.
//!
//! `server.json` lists them, with the call that each one makes. The app draws its pages from that
//! list, so a new setting of the server needs a line there and no code.

use std::{collections::HashMap, path::Path, sync::LazyLock, time::Duration};

use reqwest::{Method, RequestBuilder, header::CONTENT_TYPE};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::AsyncWriteExt;

use crate::{
    Client, Error, Result,
    client::{PartFile, send},
};

const TIMEOUT: Duration = Duration::from_secs(120);
/// Tidying a large database or saving a copy of it takes this long at most.
const SLOW: Duration = Duration::from_secs(1800);

static AREAS: LazyLock<Vec<Area>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("server.json")).expect("a test reads this list")
});

/// All areas, in the order in which the app shows them.
pub fn areas() -> &'static [Area] {
    &AREAS
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Needs {
    #[default]
    Nothing,
    Podcast,
    Episode,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub id: String,
    pub name: String,
    pub about: String,
    #[serde(default)]
    pub needs: Needs,
    pub tabs: Vec<Tab>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    pub name: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub needs: Needs,
    /// The rest of it can only be done in MinusPod's own web page.
    #[serde(default)]
    pub web: bool,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartKind {
    Form,
    Facts,
    Table,
    Actions,
}

/// One box on a page. Which of the fields are used depends on its kind.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub kind: PartKind,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub about: String,
    /// The path that is read, or empty.
    #[serde(default)]
    pub read: String,
    #[serde(default)]
    pub query: HashMap<String, String>,
    /// The call that saves a form.
    #[serde(default)]
    pub write: String,
    #[serde(default)]
    pub fields: Vec<Field>,
    /// Fields that go along even if they were not changed.
    #[serde(default)]
    pub always: Vec<String>,
    /// The server wants all fields at once.
    #[serde(default)]
    pub whole: bool,
    #[serde(default)]
    pub save: String,
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Where the rows of a table are in the answer.
    #[serde(default)]
    pub at: String,
    #[serde(default)]
    pub columns: Vec<Column>,
    #[serde(default)]
    pub empty: String,
    /// How the server counts pages: `page` or `offset`.
    #[serde(default)]
    pub page: String,
    #[serde(default)]
    pub limit: usize,
    /// The columns that the search box looks through.
    #[serde(default)]
    pub find: Vec<String>,
    #[serde(default)]
    pub filters: Vec<Field>,
    pub add: Option<Action>,
    pub edit: Option<Box<Part>>,
    #[serde(default)]
    pub skip: Vec<String>,
    #[serde(default)]
    pub only: Vec<String>,
    /// The numbers that people look for, large. The rest of the answer is folded away.
    #[serde(default)]
    pub tiles: Vec<Fact>,
    /// The same with one line each.
    #[serde(default)]
    pub lines: Vec<Fact>,
    /// Lines that need more than one value of the answer: `server` or `backups`.
    #[serde(default)]
    pub state: String,
    /// The tiles stand on their own, without a box and a title.
    #[serde(default)]
    pub bare: bool,
    /// The first two columns of a table as bars.
    #[serde(default)]
    pub chart: bool,
}

impl Part {
    /// Whether it says the important things first and has more to unfold.
    pub fn is_short(&self) -> bool {
        !(self.tiles.is_empty() && self.lines.is_empty() && self.state.is_empty())
    }
}

/// One value of an answer that is worth its own place.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub label: String,
    /// Several with a `+` between them are added up.
    pub key: String,
    #[serde(default, rename = "as")]
    pub form: Form,
    /// Said if there is no value. Without it the line is left out.
    #[serde(default)]
    pub blank: String,
    /// What the server's words mean, and how good that is.
    #[serde(default)]
    pub words: HashMap<String, (String, Tone)>,
    /// Small print below a tile. Those without a value or with 0 are left out.
    #[serde(default)]
    pub notes: Vec<Note>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    /// The value goes to `{}`.
    pub text: String,
    #[serde(default)]
    pub key: String,
    #[serde(default, rename = "as")]
    pub form: Form,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Good,
    Warn,
    Bad,
    Off,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub key: String,
    pub label: String,
    #[serde(default, rename = "as")]
    pub form: Form,
}

/// How a value is written for people.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    #[default]
    Plain,
    Word,
    Date,
    Time,
    Percent,
    Money,
    /// Millionths of a dollar.
    Micros,
    /// Seconds as hours and minutes.
    Hours,
    Seconds,
    /// Bytes.
    Size,
    Megabytes,
    Yes,
    Long,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Switch,
    Choice,
    Whole,
    Number,
    Text,
    Long,
    Secret,
    /// A list with one entry per line.
    Lines,
    /// The same with numbers.
    Numbers,
    /// Names with values, of which the server only gives back the names.
    Headers,
    /// Any number of the options.
    Many,
    Json,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub about: String,
    pub kind: FieldKind,
    /// Values with their names.
    #[serde(default)]
    pub options: Vec<(Value, String)>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// `null` if an empty field means that the server decides.
    #[serde(default)]
    pub blank: String,
    #[serde(default)]
    pub default: Value,
    /// Where the value stands in the answer, if not under the key.
    #[serde(default)]
    pub read: String,
    pub suggest: Option<Suggest>,
    /// Older servers do not have it. It is left out if the answer lacks it.
    #[serde(default)]
    pub newer: bool,
}

/// A list on the server that a field can be filled from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suggest {
    pub read: String,
    #[serde(default)]
    pub query: HashMap<String, String>,
    pub at: String,
    pub value: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub label: String,
    #[serde(default)]
    pub about: String,
    pub call: String,
    #[serde(default)]
    pub query: HashMap<String, String>,
    #[serde(default)]
    pub body: Value,
    /// What is asked before it runs.
    #[serde(default)]
    pub fields: Vec<Field>,
    /// Where in the body the fields go, if not at its top.
    #[serde(default)]
    pub into: String,
    pub file: Option<FileWanted>,
    /// The name under which the answer is saved on this PC.
    #[serde(default)]
    pub save: String,
    /// What it says when it worked.
    #[serde(default)]
    pub done: String,
    /// Shows the answer.
    #[serde(default)]
    pub result: bool,
    #[serde(default)]
    pub danger: bool,
    #[serde(default)]
    pub slow: bool,
    #[serde(default)]
    pub reload: bool,
    /// The list of podcasts changes.
    #[serde(default)]
    pub feeds: bool,
    /// Only for rows in which this is set.
    #[serde(default)]
    pub when: String,
    #[serde(default)]
    pub unless: String,
    #[serde(rename = "if")]
    pub equal: Option<(String, Value)>,
    /// What can follow, with these values of the answer.
    pub then: Option<Box<Action>>,
    #[serde(default)]
    pub carry: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileForm {
    Multipart,
    /// The file is the body.
    Json,
    /// The file goes into a field of the body as text.
    Text,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileWanted {
    #[serde(rename = "as")]
    pub form: FileForm,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub many: bool,
    pub types: Vec<String>,
}

/// Where something the user looked for is found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub area: usize,
    pub tab: usize,
    pub name: String,
}

/// Every setting and action with these words in its name or explanation.
pub fn find(words: &str) -> Vec<Spot> {
    let words: Vec<_> = words.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut all = Vec::new();
    for (a, area) in areas().iter().enumerate() {
        for (t, tab) in area.tabs.iter().enumerate() {
            let mut look = |name: &str, about: &str, part: &str| {
                let text = format!("{name} {about} {part} {} {}", tab.name, area.name);
                let text = text.to_lowercase();
                // The name has to be part of the reason, or whole pages would match.
                let named = words
                    .iter()
                    .any(|w| format!("{name} {about}").to_lowercase().contains(w));
                let spot = Spot {
                    area: a,
                    tab: t,
                    name: name.to_owned(),
                };
                if named && words.iter().all(|w| text.contains(w)) && !all.contains(&spot) {
                    all.push(spot);
                }
            };
            look(&tab.name, &tab.about, "");
            for part in &tab.parts {
                look(&part.title, &part.about, "");
                for f in &part.fields {
                    look(&f.label, &f.about, &part.title);
                }
                for a in part.actions.iter().chain(&part.add) {
                    look(&a.label, &a.about, &part.title);
                }
            }
        }
    }
    all
}

/// Follows `a.b` through an answer. Settings come as `{value, isDefault}`, which is looked through.
pub fn at<'a>(answer: &'a Value, path: &str) -> Option<&'a Value> {
    let plain = |v: &'a Value| match v {
        Value::Object(o) if o.contains_key("value") && o.contains_key("isDefault") => &o["value"],
        v => v,
    };
    path.split('.')
        .filter(|p| !p.is_empty())
        .try_fold(answer, |v, key| {
            match v {
                Value::Array(list) => list.get(key.parse::<usize>().ok()?),
                v => v.get(key),
            }
            .map(plain)
        })
}

/// The value at a path, or the sum of those at several.
pub fn sum(answer: &Value, paths: &str) -> Option<Value> {
    if !paths.contains('+') {
        return at(answer, paths).filter(|v| !v.is_null()).cloned();
    }
    let all = paths.split('+').filter_map(|p| at(answer, p)?.as_u64());
    all.reduce(|a, b| a + b).map(Value::from)
}

/// Whether something is there and not empty.
pub fn is_set(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(_) => true,
    }
}

/// Puts values into the `{places}` of a text.
pub fn fill(text: &str, values: &Map<String, Value>) -> String {
    let mut out = text.to_owned();
    for (key, value) in values {
        let place = format!("{{{key}}}");
        if out.contains(&place) {
            out = out.replace(&place, &plain(value));
        }
    }
    out
}

/// The same for a whole body. A text that is only a place keeps the kind of the value.
fn fill_all(body: &Value, values: &Map<String, Value>) -> Value {
    match body {
        Value::String(s) => {
            let whole = s.strip_prefix('{').and_then(|s| s.strip_suffix('}'));
            match whole.and_then(|key| values.get(key)) {
                Some(value) => value.clone(),
                None => fill(s, values).into(),
            }
        }
        Value::Array(list) => list.iter().map(|v| fill_all(v, values)).collect(),
        Value::Object(o) => {
            let all = o.iter().map(|(k, v)| (k.clone(), fill_all(v, values)));
            Value::Object(all.collect())
        }
        other => other.clone(),
    }
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

impl Field {
    /// The value in an answer. A secret only says whether there is one.
    pub fn value<'a>(&self, answer: &'a Value) -> Option<&'a Value> {
        let place = if self.read.is_empty() {
            &self.key
        } else {
            &self.read
        };
        at(answer, place)
    }

    /// Whether this server has it.
    pub fn is_known(&self, answer: &Value) -> bool {
        !self.newer || self.value(answer).is_some()
    }

    /// Whether it is typed, in contrast to chosen.
    pub fn is_typed(&self) -> bool {
        !matches!(
            self.kind,
            FieldKind::Switch | FieldKind::Choice | FieldKind::Many
        )
    }

    /// A value as the user edits it.
    pub fn show(&self, value: Option<&Value>) -> String {
        match (self.kind, value) {
            (FieldKind::Secret, _) | (_, None | Some(Value::Null)) => String::new(),
            (FieldKind::Json, Some(Value::Object(o))) if o.is_empty() => String::new(),
            (FieldKind::Json, Some(v)) => serde_json::to_string_pretty(v).unwrap_or_default(),
            (
                FieldKind::Lines | FieldKind::Numbers | FieldKind::Headers,
                Some(Value::Array(list)),
            ) => {
                let lines: Vec<_> = list.iter().map(plain).collect();
                lines.join("\n")
            }
            (_, Some(v)) => plain(v),
        }
    }

    /// What the user typed as a change of what the server has.
    pub fn change(&self, typed: &str, now: Option<&Value>) -> std::result::Result<Value, String> {
        if self.kind == FieldKind::Headers {
            return headers(typed, now).map_err(|why| format!("{}: {why}", self.label));
        }
        self.read(typed)
    }

    /// What the user typed as the server wants it, or what is wrong with it.
    pub fn read(&self, typed: &str) -> std::result::Result<Value, String> {
        let text = typed.trim();
        let wrong = |why: &str| Err(format!("{}: {why}", self.label));
        let empty = text.is_empty();
        match self.kind {
            _ if empty && self.blank == "null" => Ok(Value::Null),
            FieldKind::Whole | FieldKind::Number => {
                // Many write a comma.
                let Ok(n) = text.replace(',', ".").parse::<f64>() else {
                    return wrong("enter a number.");
                };
                if !n.is_finite() || (self.kind == FieldKind::Whole && n.fract() != 0.0) {
                    return wrong("enter a whole number.");
                }
                if self.min.is_some_and(|min| n < min) || self.max.is_some_and(|max| n > max) {
                    return wrong(&match (self.min, self.max) {
                        (Some(min), Some(max)) => format!("it can be from {min} to {max}."),
                        (Some(min), None) => format!("it has to be at least {min}."),
                        (_, max) => format!("it can be at most {}.", max.unwrap_or_default()),
                    });
                }
                Ok(if self.kind == FieldKind::Whole {
                    json!(n as i64)
                } else {
                    json!(n)
                })
            }
            FieldKind::Lines => Ok(lines(text).map(Value::from).collect()),
            FieldKind::Numbers => {
                let all: std::result::Result<Vec<f64>, _> = lines(text).map(str::parse).collect();
                match all {
                    Ok(all) if !all.is_empty() => Ok(json!(all)),
                    _ => wrong("enter one number per line."),
                }
            }
            FieldKind::Headers => headers(typed, None).or_else(|why| wrong(&why)),
            FieldKind::Json if empty => Ok(json!({})),
            FieldKind::Json => match serde_json::from_str(text) {
                Ok(value) => Ok(value),
                Err(e) => wrong(&format!("this is not JSON. {e}")),
            },
            // Prompts may end with a line of their own.
            FieldKind::Long => Ok(typed.trim_end_matches('\n').into()),
            _ => Ok(text.into()),
        }
    }
}

/// Headers that are new, and `null` for those that were taken out. Values never go into a message.
fn headers(typed: &str, now: Option<&Value>) -> std::result::Result<Value, String> {
    const MOST: usize = 10;
    let wrong = |why: &str| Err(why.to_owned());
    let saved = now.and_then(Value::as_array);
    let saved = saved.into_iter().flatten().filter_map(Value::as_str);
    let saved: Vec<_> = saved.collect();
    let mut kept: Vec<String> = Vec::new();
    let mut new = Map::new();
    for line in lines(typed) {
        let (name, value) = match line.split_once(':') {
            Some((name, value)) => (name.trim(), Some(value.trim())),
            None => (line, None),
        };
        let fits = |c: u8| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c);
        if name.is_empty() || name.len() > 64 || !name.bytes().all(fits) {
            return wrong("write each line as “Name: value”, with no spaces in the name.");
        }
        let low = name.to_lowercase();
        let own = ["host", "content-length", "transfer-encoding", "connection"];
        if own.contains(&low.as_str()) {
            return Err(format!("MinusPod sets {name} itself."));
        }
        if kept.contains(&low) {
            return Err(format!("{name} is there twice."));
        }
        match value {
            Some(v) if v.is_empty() || v.chars().count() > 4096 || v.contains(char::is_control) => {
                return Err(format!("{name} needs a value of up to 4096 characters."));
            }
            Some(v) => {
                new.insert(name.to_owned(), v.into());
            }
            None if saved.iter().any(|s| s.eq_ignore_ascii_case(name)) => {}
            None => return wrong("write each new line as “Name: value”."),
        }
        kept.push(low);
    }
    if kept.len() > MOST {
        return Err(format!("there can be at most {MOST}."));
    }
    for name in saved {
        if !kept.contains(&name.to_lowercase()) {
            new.insert(name.to_owned(), Value::Null);
        }
    }
    Ok(new.into())
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty())
}

impl Part {
    /// What saving a form sends: what was changed, and what has to go along with it.
    pub fn changes(&self, answer: &Value, changed: &HashMap<String, Value>) -> Value {
        let root = |key: &str| key.split_once('.').map(|(root, _)| root.to_owned());
        let maps: Vec<_> = changed.keys().filter_map(|k| root(k)).collect();
        let mut body = Map::new();
        for f in &self.fields {
            let map = root(&f.key);
            // The server replaces a map as a whole.
            let along = self.whole
                || self.always.contains(&f.key)
                || map.as_ref().is_some_and(|m| maps.contains(m));
            let value = match changed.get(&f.key) {
                Some(value) => value.clone(),
                None if along && f.kind != FieldKind::Secret => match f.value(answer) {
                    Some(value) => value.clone(),
                    None if f.default.is_null() => continue,
                    None => f.default.clone(),
                },
                None => continue,
            };
            match (map, f.key.split_once('.')) {
                (Some(map), Some((_, key))) => {
                    let entry = body.entry(map).or_insert(Value::Null);
                    if value.is_null() {
                        continue;
                    }
                    if entry.is_null() {
                        *entry = json!({});
                    }
                    entry[key] = value;
                }
                _ => {
                    body.insert(f.key.clone(), value);
                }
            }
        }
        Value::Object(body)
    }
}

impl Action {
    /// Whether it makes sense for a row.
    pub fn fits(&self, row: &Value) -> bool {
        (self.when.is_empty() || is_set(at(row, &self.when)))
            && (self.unless.is_empty() || !is_set(at(row, &self.unless)))
            && self
                .equal
                .as_ref()
                .is_none_or(|(key, value)| at(row, key) == Some(value))
    }

    /// The request for it. `values` are those of the page and the row, `typed` what was asked.
    pub fn ask(&self, values: &Map<String, Value>, typed: &Map<String, Value>) -> Ask {
        let mut all = values.clone();
        all.extend(typed.clone());
        let mut ask = Ask::new(&self.call, &self.query, &all);
        ask.slow = self.slow || self.file.is_some() || !self.save.is_empty();
        if ask.method == "GET" {
            return ask;
        }
        let mut body = fill_all(&self.body, &all);
        if body.is_null() && !(typed.is_empty() && self.carry.is_empty()) {
            body = json!({});
        }
        let target = if self.into.is_empty() {
            Some(&mut body)
        } else {
            body.pointer_mut(&format!("/{}", self.into.replace('.', "/")))
        };
        if let Some(Value::Object(target)) = target {
            // Places in the address are not repeated.
            let typed = typed
                .iter()
                .filter(|(k, _)| !self.call.contains(&format!("{{{k}}}")));
            target.extend(typed.map(|(k, v)| (k.clone(), v.clone())));
            for key in &self.carry {
                if let Some(value) = all.get(key) {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
        // Some routes refuse a request without a body. DELETE is not among them.
        if body.is_null() && ask.method != "DELETE" {
            body = json!({});
        }
        ask.body = body;
        ask
    }
}

/// A file from this PC.
#[derive(Clone)]
pub struct Upload {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Upload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({} bytes)", self.name, self.bytes.len())
    }
}

/// One request to the server.
#[derive(Clone, Default)]
pub struct Ask {
    pub method: String,
    pub path: Vec<String>,
    pub query: Vec<(String, String)>,
    pub body: Value,
    pub slow: bool,
    /// The field of a form that the files go in, and the files.
    pub files: Option<(String, Vec<Upload>)>,
}

/// Bodies can hold keys and passwords.
impl std::fmt::Debug for Ask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.method, self.path.join("/"))
    }
}

impl Ask {
    /// `call` is a path, with its method before it unless it only reads.
    pub fn new(call: &str, query: &HashMap<String, String>, values: &Map<String, Value>) -> Self {
        let (method, path) = call.split_once(' ').unwrap_or(("GET", call));
        let mut query: Vec<_> = query
            .iter()
            .map(|(k, v)| (k.clone(), fill(v, values)))
            // An older server may not give what belongs in a place.
            .filter(|(_, v)| !v.is_empty() && !(v.starts_with('{') && v.ends_with('}')))
            .collect();
        query.sort();
        Self {
            method: method.into(),
            // Filled part by part, so that no value can add to the path.
            path: path.split('/').map(|p| fill(p, values)).collect(),
            query,
            ..Self::default()
        }
    }

    /// Adds chosen files in the way that the route wants them.
    pub fn attach(&mut self, wanted: &FileWanted, files: Vec<Upload>) -> Result<()> {
        let text = |files: &[Upload]| {
            let bytes = files.first().map(|f| f.bytes.as_slice());
            String::from_utf8_lossy(bytes.unwrap_or_default()).into_owned()
        };
        match wanted.form {
            FileForm::Multipart => self.files = Some((wanted.name.clone(), files)),
            FileForm::Json => {
                self.body = serde_json::from_str(&text(&files))
                    .map_err(|e| Error::Io(format!("This file cannot be read. {e}")))?;
            }
            FileForm::Text => {
                if !self.body.is_object() {
                    self.body = json!({});
                }
                self.body[&wanted.name] = text(&files).into();
            }
        }
        Ok(())
    }
}

impl Client {
    fn admin(&self, ask: &Ask) -> Result<RequestBuilder> {
        let path: Vec<_> = ask.path.iter().map(String::as_str).collect();
        let method = Method::from_bytes(ask.method.as_bytes())
            .map_err(|_| Error::Decode(ask.method.clone()))?;
        let req = self
            .patient()?
            .request(method, &path)
            .query(&ask.query)
            .timeout(if ask.slow { SLOW } else { TIMEOUT });
        Ok(match &ask.files {
            Some((field, files)) => {
                let (kind, body) = multipart(field, files, &ask.body);
                req.header(CONTENT_TYPE, kind).body(body)
            }
            None if ask.body.is_null() => req,
            None => req.json(&ask.body),
        })
    }

    /// Asks the server for something and gives back whatever it says.
    pub async fn ask(&self, ask: &Ask) -> Result<Value> {
        let bytes = send(self.admin(ask)?).await?.bytes().await?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut answer = serde_json::from_str(&text).unwrap_or_else(|_| text.into_owned().into());
        note_outdated(&mut answer);
        Ok(answer)
    }

    /// Saves an answer as a file. Nothing is left behind if it breaks off.
    pub async fn ask_file(&self, ask: &Ask, dest: &Path) -> Result<()> {
        let mut res = send(self.admin(ask)?).await?;
        let expected = res.content_length();
        let mut name = dest.as_os_str().to_owned();
        name.push(".part");
        let part = PartFile(name.into());
        let mut file = tokio::fs::File::create(&part.0).await?;
        let mut got = 0;
        while let Some(chunk) = res.chunk().await? {
            file.write_all(&chunk).await?;
            got += chunk.len() as u64;
        }
        file.sync_all().await?;
        drop(file);
        if let Some(expected) = expected.filter(|e| *e != got) {
            return Err(Error::Truncated { got, expected });
        }
        Ok(tokio::fs::rename(&part.0, dest).await?)
    }
}

/// Notes which corrections of an episode no longer count: the server ignores a confirmed ad once the
/// publisher's file has another length.
fn note_outdated(episode: &mut Value) {
    let Some(now) = episode["originalDuration"].as_f64().filter(|d| *d > 0.0) else {
        return;
    };
    let all = episode.get_mut("corrections").and_then(Value::as_array_mut);
    for c in all.into_iter().flatten() {
        let bound = matches!(
            c["correction_type"].as_str(),
            Some("confirm" | "boundary_adjustment")
        );
        let then = c["audio_duration"].as_f64().filter(|d| *d > 0.0);
        if bound && then.is_some_and(|then| (then - now).abs() > 1.0) {
            c["note"] = "No longer counts, the audio changed".into();
        }
    }
}

/// The body of a form with files, and its type.
fn multipart(field: &str, files: &[Upload], fields: &Value) -> (String, Vec<u8>) {
    // Unlikely enough to appear in a file.
    const BOUNDARY: &str = "subcast-form-4b1fd09ac27e85d3";
    let clean = |s: &str| s.replace(['"', '\r', '\n'], "_");
    let mut body = Vec::new();
    let texts = fields.as_object().into_iter().flatten();
    for (key, value) in texts.filter(|(_, v)| !v.is_null()) {
        let part = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n",
            clean(key),
            plain(value)
        );
        body.extend_from_slice(part.as_bytes());
    }
    for f in files {
        let head = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n",
            clean(field),
            clean(&f.name)
        );
        body.extend_from_slice(head.as_bytes());
        body.extend_from_slice(&f.bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}
