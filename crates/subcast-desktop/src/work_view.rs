//! What the server did with an episode, and how it follows a podcast.

use iced::{
    Alignment::{Center, End},
    Length::{Fill, FillPortion},
    Task,
    widget::{column, container, row, space, tooltip},
};
use minuspod_core::{Details, EpisodeKey, Error, Fact, FoundAd, Run, RunLog, Segment, passages};

use crate::{
    app::{App, Event, Message, Page, Session},
    format, player,
    theme::{self, *},
    view::{El, b, btn, section, t},
};

/// Drawing more lines at once would make the page slow.
const LOG_LINES: usize = 1000;
const HIGH: f32 = 90.0;

type Loaded<T> = Result<T, Error>;
/// The number of a run, which another one can have too, and its id if the server gives one.
type RunId = (u32, Option<u64>);

/// What is unfolded on the page of an episode.
#[derive(Debug, Default)]
pub struct Work {
    pub open: bool,
    /// The run whose log is shown. None in it while the log is on its way.
    log: Option<(RunId, Option<Loaded<RunLog>>)>,
    problems_only: bool,
    original: Option<Option<Loaded<String>>>,
}

#[derive(Debug, Clone)]
pub enum WorkEvent {
    Unfold,
    ShowLog(RunId),
    Log(EpisodeKey, RunId, Loaded<RunLog>),
    ProblemsOnly(bool),
    Original,
    OriginalWords(EpisodeKey, Loaded<Vec<Segment>>),
}

fn go(event: WorkEvent) -> Option<Message> {
    Some(Message::Ui(Event::Work(event)))
}

impl App {
    pub(crate) fn work(&mut self, event: WorkEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let Page::Episode(key) = s.page.clone() else {
            return Task::none();
        };
        let w = &mut s.work;
        match event {
            WorkEvent::Unfold => w.open = !w.open,
            WorkEvent::ProblemsOnly(on) => w.problems_only = on,
            WorkEvent::ShowLog(run) => {
                if w.log.take_if(|(shown, _)| *shown == run).is_some() {
                    return Task::none();
                }
                w.log = Some((run, None));
                return self.call(move |c| async move {
                    let log = c.run_log(&key, run.0, run.1).await;
                    Event::Work(WorkEvent::Log(key, run, log))
                });
            }
            WorkEvent::Log(of, run, log) => {
                if let Some((shown, there)) = &mut w.log
                    && (of, run) == (key, *shown)
                {
                    *there = Some(log);
                }
            }
            WorkEvent::Original => {
                if w.original.take().is_some() {
                    return Task::none();
                }
                w.original = Some(None);
                return self.call(|c| async move {
                    let words = c.original_words(&key).await;
                    Event::Work(WorkEvent::OriginalWords(key, words))
                });
            }
            WorkEvent::OriginalWords(of, words) => {
                if of == key && w.original.is_some() {
                    let text = |all: Vec<Segment>| {
                        let all = passages(&all);
                        let all = all.iter().map(|p| {
                            let at = p.0.first().map_or(0.0, |s| s.start);
                            format!("{}   {}", format::duration(at), player::words(p))
                        });
                        all.collect::<Vec<_>>().join("\n\n")
                    };
                    w.original = Some(Some(words.map(text)));
                }
            }
        }
        Task::none()
    }
}

/// Lines with their name on the left. What is wrong stands out.
pub fn facts<'a>(all: Vec<Fact>) -> El<'a> {
    let rows = all.into_iter().map(|f| {
        let color = if f.warns { CUT } else { TEXT };
        row![
            t(f.name, 14, TEXT3).width(190),
            t(f.text, 14, color).width(Fill)
        ]
        .spacing(14)
        .into()
    });
    column(rows).spacing(6).max_width(980).into()
}

/// For the page of an episode.
pub fn episode<'a>(s: &'a Session, d: &mut Details) -> El<'a> {
    let server = std::mem::take(&mut d.server);
    let (found, runs) = (std::mem::take(&mut d.found), std::mem::take(&mut d.runs));
    let about = (!server.is_empty()).then(|| section("On the server", facts(server)));
    let fold = (!found.is_empty() || !runs.is_empty()).then(|| {
        let label = if s.work.open {
            "Hide ads and processing history"
        } else {
            "Show ads and processing history"
        };
        btn(label, Kind::Secondary, go(WorkEvent::Unfold))
    });
    let open = s.work.open.then(|| {
        let found = (!found.is_empty()).then(|| section("What it took for ads", ads(found)));
        let runs = (!runs.is_empty()).then(|| {
            let all = runs.into_iter().map(|r| run(s, r));
            section("Processing history", column(all).spacing(12))
        });
        column![found, runs].spacing(26)
    });
    column![about, fold, open].spacing(16).into()
}

fn ads<'a>(all: Vec<FoundAd>) -> El<'a> {
    let hint = t("Times are those of the original, with its ads.", 13, TEXT3);
    let rows = all.into_iter().map(|a| {
        let time = format!(
            "{} to {}",
            format::duration(a.start),
            format::duration(a.end)
        );
        let color = if a.cut { CUT } else { TEXT2 };
        row![
            t(time, 14, TEXT).width(150),
            t(a.fate, 14, color).width(110),
            t(a.text, 14, TEXT2).width(Fill)
        ]
        .spacing(14)
        .into()
    });
    column![hint, column(rows).spacing(8)]
        .spacing(10)
        .max_width(980)
        .into()
}

fn run<'a>(s: &'a Session, r: Run) -> El<'a> {
    let id = (r.number, r.id);
    let shown = s.work.log.as_ref().filter(|(of, _)| *of == id);
    let label = if shown.is_some() {
        "Hide log"
    } else {
        "Show log"
    };
    let log = r
        .has_log
        .then(|| btn(label, Kind::Quiet(true), go(WorkEvent::ShowLog(id))));
    let title = t(r.title, 15, if r.failed { DANGER_TEXT } else { TEXT }).font(BOLD);
    let head = row![title, space().width(Fill), log]
        .height(36)
        .align_y(Center);
    let log = shown.map(|(_, log)| log_view(s, log.as_ref()));
    container(column![head, facts(r.facts), log].spacing(10))
        .padding([12, 18])
        .width(Fill)
        .max_width(980)
        .style(theme::panel(RAISED, 10.0))
        .into()
}

fn log_view<'a>(s: &'a Session, log: Option<&'a Loaded<RunLog>>) -> El<'a> {
    let log = match log {
        None => return t("Loading the log", 14, TEXT2).into(),
        Some(Err(Error::NotFound(_))) => {
            return t("The server no longer has this log.", 14, TEXT2).into();
        }
        Some(Err(e)) => return t(e.to_string(), 14, DANGER_TEXT).into(),
        Some(Ok(log)) => log,
    };
    let only = s.work.problems_only;
    let tick = iced::widget::checkbox(only)
        .label("Only warnings and errors")
        .text_size(14)
        .on_toggle(|on| Message::Ui(Event::Work(WorkEvent::ProblemsOnly(on))));
    let wanted: Vec<_> = log
        .lines
        .iter()
        .filter(|l| !only || l.is_problem())
        .collect();
    let left_out = wanted.len().saturating_sub(LOG_LINES);
    let cut = (left_out > 0 || log.truncated).then(|| {
        let text = if left_out > 0 {
            format!("The first {left_out} lines are left out here.")
        } else {
            "The server left out a part of this log.".into()
        };
        t(text, 13, TEXT3)
    });
    let none = wanted.is_empty().then(|| t("No lines to show.", 14, TEXT2));
    let lines = wanted.into_iter().skip(left_out).map(|l| {
        let color = if l.is_problem() { CUT } else { TEXT2 };
        row![
            t(l.time.as_str(), 13, TEXT3).width(130),
            t(l.text.as_str(), 13, color).width(Fill)
        ]
        .spacing(12)
        .into()
    });
    column![tick, cut, none, column(lines).spacing(3)]
        .spacing(10)
        .into()
}

/// The words from before the cuts, for the end of an episode's page.
pub fn original<'a>(s: &'a Session, d: &Details) -> Option<El<'a>> {
    if !d.has_original_words {
        return None;
    }
    let shown = &s.work.original;
    let label = if shown.is_some() {
        "Hide original transcript"
    } else {
        "Show original transcript"
    };
    let words = shown.as_ref().map(|words| match words {
        None => t("Loading the transcript", 14, TEXT2),
        Some(Ok(words)) => t(words.as_str(), 15, TEXT2).width(Fill),
        Some(Err(e)) => t(e.to_string(), 14, DANGER_TEXT),
    });
    let all = column![btn(label, Kind::Secondary, go(WorkEvent::Original)), words];
    Some(all.spacing(14).max_width(860).into())
}

/// For the page of a podcast.
pub fn podcast<'a>(d: &mut Details) -> El<'a> {
    let server = std::mem::take(&mut d.server);
    let about = (!server.is_empty()).then(|| section("On the server", facts(server)));
    let places = std::mem::take(&mut d.ad_places);
    column![about, chart(places)].spacing(26).into()
}

/// How many ads began in each part of an episode.
fn chart<'a>(all: Vec<u32>) -> Option<El<'a>> {
    let most = all.iter().copied().max().filter(|n| *n > 0)?;
    let parts = all.len();
    let bars = all.into_iter().enumerate().map(|(i, n)| {
        let high = (HIGH * n as f32 / most as f32).max(if n > 0 { 2.0 } else { 0.0 });
        let bar = container(space().width(Fill).height(high)).style(theme::panel(ACCENT, 3.0));
        // The whole column shows the number, as a low bar is hard to hit.
        let place = container(bar).height(HIGH).align_y(End).width(Fill);
        let percent = |i: usize| i * 100 / parts;
        let tip = format!(
            "{}% to {}% of the episode: {}",
            percent(i),
            percent(i + 1),
            format::count(n as usize, "ad")
        );
        let tip = container(t(tip, 12, TEXT))
            .padding([4, 8])
            .style(theme::panel(RAISED, 4.0));
        container(tooltip(place, tip, tooltip::Position::Top))
            .width(FillPortion(1))
            .into()
    });
    let ends = row![
        t("Start", 13, TEXT3),
        space().width(Fill),
        t("Middle", 13, TEXT3),
        space().width(Fill),
        t("End", 13, TEXT3)
    ];
    let head = column![
        b("Where its ads start", 17),
        t(
            format!("At most {} in one part", format::count(most as usize, "ad")),
            13,
            TEXT3
        )
    ];
    let all = column![head.spacing(4), row(bars).spacing(2), ends].spacing(10);
    Some(all.max_width(620).into())
}
