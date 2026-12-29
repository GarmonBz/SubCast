//! What the pages about the MinusPod server do. Which pages there are is listed in the core.

use std::collections::{HashMap, HashSet};

use iced::{Task, widget::text_editor};
use minuspod_core::{
    EpisodeKey, Error,
    admin::{self, Action, Area, Ask, Field, FieldKind, FileWanted, Needs, Part, PartKind, Upload},
};
use serde_json::{Map, Value, json};

use crate::{
    actions::TAKE_BACK,
    app::{App, Event, Message, Notice, Page},
};

/// An area, a tab in it and a part of that.
pub type At = (usize, usize, usize);

/// What is on screen for a field that was touched.
#[derive(Debug, Clone)]
pub enum Input {
    Text(String),
    Long(text_editor::Content),
    Pick(Value),
}

pub type Typed = HashMap<&'static str, Input>;

/// Where a field is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    Form(At),
    Filter(At),
    Dialog,
}

/// Which of the things that can be done with a part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum What {
    Add,
    Edit,
    Act(usize),
    /// What can follow after the action before.
    Then,
}

/// Questions before something is done.
#[derive(Debug)]
pub struct Dialog {
    pub at: At,
    pub what: What,
    pub row: Option<(usize, Value)>,
    pub typed: Typed,
}

/// An answer to look at.
#[derive(Debug)]
pub struct Shown {
    pub at: At,
    pub row: Option<usize>,
    pub name: String,
    pub value: Value,
    /// What can follow, and what was entered for the first step.
    pub then: Option<(&'static Action, Map<String, Value>)>,
}

/// Something the server is to do.
#[derive(Debug, Clone)]
pub struct Job {
    pub at: At,
    pub row: Option<usize>,
    pub name: String,
    ask: Ask,
    done: String,
    result: bool,
    /// The edits of the form are saved with it.
    form: bool,
    feeds: bool,
    save: String,
    file: Option<&'static FileWanted>,
    then: Option<&'static Action>,
    typed: Map<String, Value>,
}

#[derive(Default)]
pub struct Server {
    /// The settings page shows the server's side.
    pub front: bool,
    pub find: String,
    pub slug: String,
    pub episode: String,
    /// The last answer for each address.
    pub answers: HashMap<String, Result<Value, Error>>,
    /// The latest request for each address. Older answers are ignored.
    asked: HashMap<String, u64>,
    count: u64,
    pub forms: HashMap<At, Typed>,
    pub filters: HashMap<At, Typed>,
    pub pages: HashMap<At, usize>,
    /// What is typed above a table, and how many rows are on screen.
    pub finds: HashMap<At, String>,
    pub shown: HashMap<At, usize>,
    pub open: Option<(At, usize)>,
    pub details: bool,
    pub dialog: Option<Dialog>,
    pub result: Option<Shown>,
    pub busy: HashSet<(At, String)>,
    /// What happens as soon as the time to take it back is over.
    pub waiting: Option<(u64, Box<Job>)>,
}

/// Rows of a table that are drawn at first. A server can have thousands of patterns.
pub const ROWS: usize = 50;

#[derive(Debug, Clone)]
pub enum ServerEvent {
    Feed(String),
    Episode(String),
    /// Opens a page about one episode.
    Tools(EpisodeKey),
    /// Opens the settings of one podcast.
    OfFeed(String),
    Find(String),
    ClearFind,
    Got(String, u64, Result<Value, Error>),
    Pick(Place, &'static str, Value),
    Type(Place, &'static str, String),
    Write(Place, &'static str, text_editor::Action),
    /// A text filter is ready.
    Apply(At),
    ClearFilter(At, &'static str),
    Save(At),
    Revert(At),
    Unfold(At, usize),
    /// Shows or hides all that the server said.
    Details,
    FindIn(At, String),
    Page(At, usize),
    More(At),
    Do(At, What, Option<(usize, Box<Value>)>),
    Go,
    CloseDialog,
    CloseResult,
    /// The time to take it back is over.
    Now(u64),
    Done(Box<Job>, Result<Value, Error>),
    /// The user closed the window that asks for a file.
    NoFile(Box<Job>),
    Front(bool),
    Reload,
    Copy(String),
}

pub fn server(event: ServerEvent) -> Message {
    Message::Ui(Event::Server(event))
}

pub fn area(index: usize) -> Option<&'static Area> {
    admin::areas().get(index)
}

pub fn part(at: At) -> Option<&'static Part> {
    area(at.0)?.tabs.get(at.1)?.parts.get(at.2)
}

/// The place of an area by its id.
pub fn area_of(id: &str) -> usize {
    let mut all = admin::areas().iter();
    all.position(|a| a.id == id).unwrap_or_default()
}

/// The address as a key for its answer.
pub fn key(ask: &Ask) -> String {
    let query: Vec<_> = ask.query.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("{}?{}", ask.path.join("/"), query.join("&"))
}

/// Fields with a box of several lines.
pub fn is_long(f: &Field) -> bool {
    use FieldKind::*;
    matches!(f.kind, Long | Lines | Numbers | Json)
}

/// What was entered and differs from what the server has.
pub fn changed(
    fields: &'static [Field],
    typed: &Typed,
    answer: &Value,
) -> Result<HashMap<String, Value>, String> {
    let mut all = HashMap::new();
    for f in fields {
        let now = f.value(answer);
        let text = match typed.get(f.key.as_str()) {
            None => continue,
            Some(Input::Pick(value)) => {
                if now != Some(value) {
                    all.insert(f.key.clone(), value.clone());
                }
                continue;
            }
            Some(Input::Text(text)) => text.clone(),
            Some(Input::Long(text)) => text.text(),
        };
        if text.trim() != f.show(now).trim() {
            all.insert(f.key.clone(), f.read(&text)?);
        }
    }
    Ok(all)
}

/// Boxes of several lines keep their text and cursor outside of the page.
fn prepare(fields: &'static [Field], typed: &mut Typed, answer: &Value) {
    for f in fields.iter().filter(|f| is_long(f)) {
        typed.entry(&f.key).or_insert_with(|| {
            Input::Long(text_editor::Content::with_text(&f.show(f.value(answer))))
        });
    }
}

impl Server {
    pub fn values(&self) -> Map<String, Value> {
        let mut all = Map::new();
        all.insert("slug".into(), self.slug.clone().into());
        all.insert("episode_id".into(), self.episode.clone().into());
        all
    }

    /// Whether what a page is about has been chosen.
    pub fn is_ready(&self, needs: Needs) -> bool {
        match needs {
            Needs::Nothing => true,
            Needs::Podcast => !self.slug.is_empty(),
            Needs::Episode => !self.slug.is_empty() && !self.episode.is_empty(),
        }
    }

    /// The request that fills a part.
    pub fn ask(&self, at: At) -> Option<Ask> {
        let p = part(at).filter(|p| !p.read.is_empty())?;
        let mut query = p.query.clone();
        let typed = self.filters.get(&at);
        for f in &p.filters {
            let value = match typed.and_then(|t| t.get(f.key.as_str())) {
                Some(Input::Pick(Value::String(s)) | Input::Text(s)) => s.clone(),
                _ => f.default.as_str().unwrap_or_default().to_owned(),
            };
            query.insert(f.key.clone(), value);
        }
        if !p.page.is_empty() {
            let page = self.pages.get(&at).copied().unwrap_or_default();
            let from = if p.page == "offset" {
                page * p.limit
            } else {
                page + 1
            };
            query.insert(p.page.clone(), from.to_string());
            query.insert("limit".into(), p.limit.to_string());
        }
        // Otherwise the days would begin when they do in UTC.
        if p.chart
            && let Some(zone) = minuspod_core::local_zone()
        {
            query.insert("tz".into(), zone);
        }
        Some(Ask::new(&p.read, &query, &self.values()))
    }

    pub fn answer(&self, at: At) -> Option<&Result<Value, Error>> {
        self.answers.get(&key(&self.ask(at)?))
    }

    pub fn suggestions(&self, f: &Field) -> Option<Ask> {
        let s = f.suggest.as_ref()?;
        Some(Ask::new(&s.read, &s.query, &self.values()))
    }

    /// The newest episodes of the chosen podcast, to choose from.
    pub fn episodes(&self) -> Option<Ask> {
        let query = HashMap::from([("limit".into(), "100".into())]);
        self.is_ready(Needs::Podcast)
            .then(|| Ask::new("feeds/{slug}/episodes", &query, &self.values()))
    }

    /// The value that a row or a form has before it is changed.
    pub fn base(&self, dialog: &Dialog) -> Value {
        let row = dialog.row.as_ref().map(|(_, row)| row.clone());
        row.unwrap_or(Value::Null)
    }

    /// Fields of an open dialog, what they start from, and the action that it is for.
    pub fn questions(&self, d: &Dialog) -> (&'static [Field], Option<&'static Action>) {
        let Some(p) = part(d.at) else {
            return (&[], None);
        };
        if d.what == What::Edit {
            return (p.edit.as_ref().map_or(&[], |e| &e.fields), None);
        }
        let action = self.action(d.at, d.what);
        (action.map_or(&[], |a| &a.fields), action)
    }

    pub fn action(&self, at: At, what: What) -> Option<&'static Action> {
        let p = part(at)?;
        match what {
            What::Add => p.add.as_ref(),
            What::Act(i) => p.actions.get(i),
            What::Then => self.result.as_ref()?.then.as_ref().map(|t| t.0),
            What::Edit => None,
        }
    }

    fn typed(&mut self, place: Place) -> Option<&mut Typed> {
        match place {
            Place::Form(at) => Some(self.forms.entry(at).or_default()),
            Place::Filter(at) => Some(self.filters.entry(at).or_default()),
            Place::Dialog => self.dialog.as_mut().map(|d| &mut d.typed),
        }
    }

    /// Takes in an answer without losing what is being typed.
    fn got(&mut self, address: &str, result: Result<Value, Error>) {
        let forms: Vec<At> = self.forms.keys().copied().collect();
        let old = self.answers.get(address).and_then(|a| a.as_ref().ok());
        if let Some(old) = old.cloned() {
            for at in forms {
                let same = self.ask(at).is_some_and(|a| key(&a) == address);
                let (Some(p), true) = (part(at), same) else {
                    continue;
                };
                if let Some(typed) = self.forms.get_mut(&at) {
                    typed.retain(|k, input| match input {
                        Input::Long(text) => p
                            .fields
                            .iter()
                            .find(|f| f.key == *k)
                            .is_some_and(|f| text.text().trim() != f.show(f.value(&old)).trim()),
                        _ => true,
                    });
                }
            }
        }
        // A short break of the network does not empty the page.
        if result.is_err() && matches!(self.answers.get(address), Some(Ok(_))) {
            return;
        }
        self.answers.insert(address.to_owned(), result);
    }
}

impl App {
    /// Asks for everything on the open page.
    pub(crate) fn load_server(&mut self) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let Page::Server(a, t) = s.page else {
            return Task::none();
        };
        let Some((area, tab)) = area(a).and_then(|area| Some((area, area.tabs.get(t)?))) else {
            return Task::none();
        };
        let server = &s.server;
        let mut asks = Vec::new();
        if Needs::Episode == area.needs || Needs::Episode == tab.needs {
            asks.extend(server.episodes());
        }
        if server.is_ready(area.needs) && server.is_ready(tab.needs) {
            for (i, p) in tab.parts.iter().enumerate() {
                asks.extend(server.ask((a, t, i)));
                asks.extend(p.fields.iter().filter_map(|f| server.suggestions(f)));
            }
        }
        self.fetch(asks)
    }

    fn fetch(&mut self, asks: Vec<Ask>) -> Task<Message> {
        let mut seen = HashSet::new();
        let mut all = Vec::new();
        for ask in asks {
            let address = key(&ask);
            if !seen.insert(address.clone()) {
                continue;
            }
            let Some(s) = &mut self.session else { break };
            s.server.count += 1;
            let id = s.server.count;
            s.server.asked.insert(address.clone(), id);
            all.push(self.call(move |c| async move {
                let result = c.ask(&ask).await;
                Event::Server(ServerEvent::Got(address, id, result))
            }));
        }
        Task::batch(all)
    }

    /// Boxes of several lines need their text as soon as a page shows them.
    pub(crate) fn prepare_forms(&mut self) {
        let Some(s) = &mut self.session else { return };
        let Page::Server(a, t) = s.page else { return };
        let Some(tab) = area(a).and_then(|area| area.tabs.get(t)) else {
            return;
        };
        for (i, p) in tab.parts.iter().enumerate() {
            let at = (a, t, i);
            if p.kind != PartKind::Form || !p.fields.iter().any(is_long) {
                continue;
            }
            if let Some(Ok(answer)) = s.server.answer(at) {
                let answer = answer.clone();
                prepare(&p.fields, s.server.forms.entry(at).or_default(), &answer);
            }
        }
    }

    pub(crate) fn server(&mut self, event: ServerEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let page = s.page.clone();
        let server = &mut s.server;
        match event {
            ServerEvent::Feed(slug) => {
                if slug != server.slug {
                    server.slug = slug;
                    server.episode.clear();
                    server.forget();
                }
                return self.load_server();
            }
            ServerEvent::Episode(id) => {
                if id != server.episode {
                    server.episode = id;
                    server.forget();
                }
                return self.load_server();
            }
            ServerEvent::Tools(key) => {
                server.slug = key.slug;
                server.episode = key.episode_id;
                server.forget();
                return self.event(Event::Open(Page::Server(area_of("episode"), 0)));
            }
            ServerEvent::OfFeed(slug) => {
                if slug != server.slug {
                    server.slug = slug;
                    server.episode.clear();
                    server.forget();
                }
                return self.event(Event::Open(Page::Server(area_of("podcast"), 0)));
            }
            ServerEvent::Find(text) => server.find = text,
            ServerEvent::Front(on) => server.front = on,
            ServerEvent::ClearFind => server.find.clear(),
            ServerEvent::Got(address, id, result) => {
                if server.asked.get(&address) == Some(&id) {
                    server.asked.remove(&address);
                    server.got(&address, result);
                    self.prepare_forms();
                }
            }
            ServerEvent::Pick(place, name, value) => {
                if let Some(typed) = server.typed(place) {
                    typed.insert(name, Input::Pick(value));
                }
                if let Place::Filter(at) = place {
                    server.pages.remove(&at);
                    server.open = None;
                    return self.load_server();
                }
            }
            ServerEvent::Type(place, name, text) => {
                if let Some(typed) = server.typed(place) {
                    typed.insert(name, Input::Text(text));
                }
            }
            ServerEvent::Write(place, name, action) => {
                let typed = server.typed(place).and_then(|t| t.get_mut(name));
                if let Some(Input::Long(text)) = typed {
                    text.perform(action);
                }
            }
            ServerEvent::Apply(at) => {
                server.pages.remove(&at);
                server.open = None;
                return self.load_server();
            }
            ServerEvent::ClearFilter(at, name) => {
                server.filters.entry(at).or_default().remove(name);
                server.pages.remove(&at);
                return self.load_server();
            }
            ServerEvent::Save(at) => return self.save_form(at),
            ServerEvent::Revert(at) => {
                server.forms.remove(&at);
                self.prepare_forms();
            }
            ServerEvent::Details => server.details = !server.details,
            ServerEvent::Unfold(at, row) => {
                let this = Some((at, row));
                server.open = if server.open == this { None } else { this };
                server.dialog = None;
                server.result = None;
            }
            ServerEvent::FindIn(at, text) => {
                server.finds.insert(at, text);
                server.shown.remove(&at);
                server.open = None;
            }
            ServerEvent::Page(at, page) => {
                server.pages.insert(at, page);
                server.open = None;
                server.dialog = None;
                server.result = None;
                return self.load_server();
            }
            ServerEvent::More(at) => *server.shown.entry(at).or_insert(ROWS) += 200,
            ServerEvent::Do(at, what, row) => {
                return self.begin(at, what, row.map(|(i, row)| (i, *row)));
            }
            ServerEvent::Go => return self.answer_dialog(),
            ServerEvent::CloseDialog => server.dialog = None,
            ServerEvent::CloseResult => server.result = None,
            ServerEvent::Now(id) => {
                if server.waiting.as_ref().is_some_and(|w| w.0 == id) {
                    return self.server_now();
                }
            }
            ServerEvent::NoFile(job) => {
                server.busy.remove(&(job.at, job.name));
            }
            ServerEvent::Done(job, result) => return self.job_done(*job, result),
            ServerEvent::Reload => {
                if matches!(page, Page::Server(..)) {
                    return self.load_server();
                }
            }
            ServerEvent::Copy(text) => {
                self.notice = Some(Notice::done("Copied."));
                return iced::clipboard::write(text);
            }
        }
        Task::none()
    }

    fn save_form(&mut self, at: At) -> Task<Message> {
        let (Some(s), Some(p)) = (&self.session, part(at)) else {
            return Task::none();
        };
        let server = &s.server;
        let none = Typed::new();
        let typed = server.forms.get(&at).unwrap_or(&none);
        let answer = match server.answer(at) {
            Some(Ok(answer)) => answer.clone(),
            _ => Value::Null,
        };
        let changed = match changed(&p.fields, typed, &answer) {
            Ok(changed) => changed,
            Err(e) => {
                self.problem(e);
                return Task::none();
            }
        };
        if changed.is_empty() {
            return Task::none();
        }
        let mut ask = Ask::new(&p.write, &HashMap::new(), &server.values());
        ask.body = p.changes(&answer, &changed);
        self.run(Job {
            at,
            row: None,
            name: "Save".into(),
            ask,
            done: "Saved on your server.".into(),
            result: false,
            form: true,
            feeds: p.write.starts_with("PATCH feeds/{slug}"),
            save: String::new(),
            file: None,
            then: None,
            typed: Map::new(),
        })
    }

    /// Does something at once, or asks first what it needs to know.
    fn begin(&mut self, at: At, what: What, row: Option<(usize, Value)>) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let mut dialog = Dialog {
            at,
            what,
            row,
            typed: Typed::new(),
        };
        let (fields, action) = s.server.questions(&dialog);
        if fields.is_empty() && action.is_some() {
            return self.act(dialog);
        }
        let base = s.server.base(&dialog);
        // An action only starts from what the row says about the same thing.
        prepare(fields, &mut dialog.typed, &base);
        let asks = fields.iter().filter_map(|f| s.server.suggestions(f));
        let asks: Vec<_> = asks.collect();
        s.server.dialog = Some(dialog);
        if what != What::Then {
            s.server.result = None;
        }
        self.fetch(asks)
    }

    fn answer_dialog(&mut self) -> Task<Message> {
        let dialog = self.session.as_mut().and_then(|s| s.server.dialog.take());
        dialog.map_or(Task::none(), |d| self.act(d))
    }

    fn act(&mut self, dialog: Dialog) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let (fields, action) = s.server.questions(&dialog);
        let base = s.server.base(&dialog);
        let changed = match changed(fields, &dialog.typed, &base) {
            Ok(changed) => changed,
            Err(e) => {
                s.server.dialog = Some(dialog);
                self.problem(e);
                return Task::none();
            }
        };
        let mut values = s.server.values();
        if let Value::Object(row) = &base {
            values.extend(row.clone());
        }
        let row = dialog.row.as_ref().map(|r| r.0);
        let Some(action) = action else {
            // Changes to a row.
            let Some(edit) = part(dialog.at).and_then(|p| p.edit.as_ref()) else {
                return Task::none();
            };
            if changed.is_empty() {
                return Task::none();
            }
            let mut ask = Ask::new(&edit.write, &HashMap::new(), &values);
            ask.body = edit.changes(&base, &changed);
            return self.run(Job {
                at: dialog.at,
                row,
                name: "Save".into(),
                ask,
                done: "Saved on your server.".into(),
                result: false,
                form: false,
                feeds: false,
                save: String::new(),
                file: None,
                then: None,
                typed: Map::new(),
            });
        };
        // What the server suggests goes along even if nobody touched it.
        let mut typed = Map::new();
        for f in fields {
            let value = changed.get(&f.key).or(f.value(&base));
            let value = value.cloned().unwrap_or(f.default.clone());
            if !value.is_null() && value != json!("") && value != json!([]) {
                typed.insert(f.key.clone(), value);
            }
        }
        if dialog.what == What::Then
            && let Some(shown) = s.server.result.take()
        {
            if let Value::Object(before) = shown.value {
                values.extend(before);
            }
            values.extend(shown.then.map(|t| t.1).unwrap_or_default());
        }
        let ask = action.ask(&values, &typed);
        let job = Job {
            at: dialog.at,
            row,
            name: action.label.clone(),
            ask,
            done: action.done.clone(),
            result: action.result,
            form: false,
            feeds: action.feeds,
            save: action.save.clone(),
            file: action.file.as_ref(),
            then: action.then.as_deref(),
            typed,
        };
        if action.danger {
            self.wait(job)
        } else {
            self.run(job)
        }
    }

    /// Gives a moment to take it back.
    fn wait(&mut self, job: Job) -> Task<Message> {
        // The ones before had their chance.
        let before = Task::batch([self.remove_now(), self.server_now()]);
        self.removals += 1;
        let id = self.removals;
        let Some(s) = &mut self.session else {
            return before;
        };
        (s.dropped, s.folded) = (None, None);
        self.notice = Some(Notice {
            undo: true,
            ..Notice::done(format!("{} is about to happen.", job.name))
        });
        s.server.waiting = Some((id, Box::new(job)));
        let wait = self.call(move |_| async move {
            tokio::time::sleep(TAKE_BACK).await;
            Event::Server(ServerEvent::Now(id))
        });
        Task::batch([before, wait])
    }

    /// Does what is waiting, if anything is.
    pub(crate) fn server_now(&mut self) -> Task<Message> {
        let waiting = self.session.as_mut().and_then(|s| s.server.waiting.take());
        let Some((_, job)) = waiting else {
            return Task::none();
        };
        if self.notice.as_ref().is_some_and(|n| n.undo) {
            self.notice = None;
        }
        self.run(*job)
    }

    fn run(&mut self, job: Job) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        if !s.server.busy.insert((job.at, job.name.clone())) {
            return Task::none();
        }
        let mut job = Box::new(job);
        self.call(move |client| async move {
            if let Some(wanted) = job.file {
                let files = match pick(wanted).await {
                    Ok(Some(files)) => files,
                    Ok(None) => return Event::Server(ServerEvent::NoFile(job)),
                    Err(e) => return Event::Server(ServerEvent::Done(job, Err(e))),
                };
                if let Err(e) = job.ask.attach(wanted, files) {
                    return Event::Server(ServerEvent::Done(job, Err(e)));
                }
            }
            if job.save.is_empty() {
                let result = client.ask(&job.ask).await;
                job.ask = Ask::default();
                return Event::Server(ServerEvent::Done(job, result));
            }
            let file = rfd::AsyncFileDialog::new()
                .set_title(&job.name)
                .set_file_name(&job.save)
                .save_file()
                .await;
            let Some(file) = file else {
                return Event::Server(ServerEvent::NoFile(job));
            };
            let result = client.ask_file(&job.ask, file.path()).await;
            job.done = format!("Saved as {}.", file.file_name());
            Event::Server(ServerEvent::Done(job, result.map(|()| Value::Null)))
        })
    }

    fn job_done(&mut self, job: Job, result: Result<Value, Error>) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        s.server.busy.remove(&(job.at, job.name.clone()));
        let value = match result {
            Ok(value) => value,
            Err(e) => {
                self.problem(e);
                return Task::none();
            }
        };
        if job.form {
            s.server.forms.remove(&job.at);
        }
        let rules = if job.form {
            self.load_early_rules()
        } else {
            Task::none()
        };
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let shows = job.result && !value.is_null();
        if !job.done.is_empty() || !shows {
            let said = value.get("message").and_then(Value::as_str);
            let text = match (job.done.as_str(), said) {
                ("", Some(said)) => said,
                ("", None) => "Done.",
                (done, _) => done,
            };
            self.notice = Some(Notice::done(text));
        }
        if shows {
            s.server.result = Some(Shown {
                at: job.at,
                row: job.row,
                name: job.name,
                value,
                then: job.then.map(|t| (t, job.typed)),
            });
        }
        if !job.save.is_empty() {
            return Task::none();
        }
        let feeds = if job.feeds {
            self.call(|c| async move { Event::Feeds(c.feeds().await) })
        } else {
            Task::none()
        };
        Task::batch([feeds, rules, self.load_server()])
    }
}

impl Server {
    /// Lets go of what belongs to another podcast or episode.
    fn forget(&mut self) {
        self.dialog = None;
        self.result = None;
        self.open = None;
        for id in ["podcast", "episode", "sounds"] {
            let a = area_of(id);
            self.forms.retain(|at, _| at.0 != a);
            self.pages.retain(|at, _| at.0 != a);
        }
    }

    /// Closes what was open on another page.
    pub fn turn(&mut self) {
        // The way back leads to where these pages are listed.
        self.front = true;
        self.dialog = None;
        self.result = None;
        self.open = None;
        self.details = false;
    }
}

async fn pick(wanted: &FileWanted) -> Result<Option<Vec<Upload>>, Error> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title("Choose a file");
    if !wanted.types.is_empty() {
        dialog = dialog.add_filter("Files", &wanted.types);
    }
    let files = if wanted.many {
        dialog.pick_files().await
    } else {
        dialog.pick_file().await.map(|f| vec![f])
    };
    let Some(files) = files else {
        return Ok(None);
    };
    let mut all = Vec::new();
    for f in files {
        all.push(Upload {
            name: f.file_name(),
            bytes: tokio::fs::read(f.path()).await?,
        });
    }
    Ok(Some(all))
}
