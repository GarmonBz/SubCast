//! The page where the listener looks over what the server took for ads.

use std::time::Duration;

use iced::{
    Alignment::Center,
    Length::Fill,
    Task,
    widget::{
        button, column, container, rich_text, row, scrollable, space, span, svg, text::Wrapping,
        text_input,
    },
};
use minuspod_core::{Cut, CutKind, CutPage, EpisodeKey, Error, Recuts, Redo, Result, Segment};

use crate::{
    app::{App, Event, Message, Notice, Page, Session},
    artwork::Cover,
    audio::{Audio, Media, Order},
    format,
    playback::Control,
    theme::{self, *},
    view::{El, b, btn, empty, episode_cover, header, icon, icon_btn, line, t},
    wave::wave,
};

/// How often to look whether a passage is over.
pub const LOOK_EVERY: Duration = Duration::from_millis(60);
/// The least that can be cut, and how far one press moves an end, in seconds.
const LEAST: f64 = 1.0;
const STEP: f64 = 0.5;
/// How much more of the episode one press shows, and the longest ad the server takes.
const FURTHER: f64 = 60.0;
const LONGEST: f64 = 900.0;

#[derive(Default)]
pub struct Review {
    pub kind: CutKind,
    /// None until the server has answered.
    pub cuts: Option<Vec<Cut>>,
    page: u32,
    more: bool,
    /// Tells late answers apart.
    asked: u64,
    loading: bool,
    problem: Option<String>,
    /// How many wait for a decision, as far as known.
    pub waiting: u64,
    recuts: Recuts,
    pub open: Option<usize>,
    pub ends: (f64, f64),
    /// The part of the episode that is shown.
    window: (f64, f64),
    /// Set while the listener marks an ad that the server missed.
    pub missed: Option<Missed>,
    loud: Vec<f32>,
    /// Of the episode whose key it is.
    words: Option<(EpisodeKey, Vec<Segment>)>,
    deciding: bool,
    pub passage: Option<Passage>,
    loaded: Option<EpisodeKey>,
}

/// An ad that the server missed.
pub struct Missed {
    pub key: EpisodeKey,
    /// The page to go back to.
    from: Page,
    /// None until the server has told where that is in the original.
    cut: Option<Cut>,
    problem: Option<String>,
    sponsor: String,
}

/// What is being listened to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Passage {
    at: f64,
    until: f64,
    order: u64,
    waiting: bool,
}

#[derive(Debug, Clone)]
pub enum ReviewEvent {
    Show(CutKind),
    Reload,
    More,
    Got(u64, Result<CutPage>),
    Recuts(Result<Recuts>),
    Open(usize),
    Loud(Cut, (f64, f64), Result<Vec<f32>>),
    /// An ad was heard at this place of the audio without ads.
    Miss(EpisodeKey, f64),
    Located(EpisodeKey, Result<Cut>),
    /// Shows more of what comes before, or after.
    Further(bool),
    Sponsor(String),
    /// Tells the server, and has it cut the episode again if wanted.
    Mark(bool),
    Marked(EpisodeKey, bool, Result<()>, Result<()>),
    Leave,
    Words(EpisodeKey, Result<Vec<Segment>>),
    /// Moves the start or the end of the cut.
    Move(bool, f64),
    Listen(f64, f64),
    Stop,
    Tick,
    Decide(bool),
    Decided(Cut, bool, Result<()>),
    Apply,
    Applied(Result<u64>),
}

fn ui(e: ReviewEvent) -> Message {
    Message::Ui(Event::Review(e))
}

/// The part of the episode around a cut that is shown.
fn around(cut: &Cut) -> (f64, f64) {
    let more = ((cut.end - cut.start) * 0.4).clamp(15.0, 60.0);
    let last = cut.duration.filter(|d| *d > cut.end).unwrap_or(f64::MAX);
    ((cut.start - more).max(0.0), (cut.end + more).min(last))
}

impl Review {
    pub fn cut(&self) -> Option<&Cut> {
        match &self.missed {
            Some(m) => m.cut.as_ref(),
            None => self.cuts.as_ref()?.get(self.open?),
        }
    }
}

impl App {
    pub(crate) fn stop_passage(&mut self) {
        if let Some(s) = &mut self.session
            && s.review.passage.take().is_some()
            && let Some(audio) = &mut self.passages
        {
            audio.send(Order::Pause);
        }
    }

    /// Asks only how many wait, for the menu.
    pub(crate) fn count_cuts(&mut self) -> Task<Message> {
        self.load_cuts(false)
    }

    fn load_cuts(&mut self, next: bool) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let r = &mut s.review;
        if next && r.loading {
            return Task::none();
        }
        if !next {
            (r.cuts, r.open, r.page, r.more) = (None, None, 0, false);
        }
        r.asked += 1;
        (r.loading, r.problem) = (true, None);
        let (kind, page, asked) = (r.kind, r.page + 1, r.asked);
        let cuts = self.call(move |c| async move {
            Event::Review(ReviewEvent::Got(asked, c.cuts(kind, page).await))
        });
        Task::batch([cuts, self.count_recuts()])
    }

    pub(crate) fn count_recuts(&self) -> Task<Message> {
        self.call(|c| async move { Event::Review(ReviewEvent::Recuts(c.recuts().await)) })
    }

    fn open_cut(&mut self, i: usize) -> Task<Message> {
        self.stop_passage();
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let r = &mut s.review;
        r.open = Some(i);
        let Some(cut) = r.cut().cloned() else {
            r.open = None;
            return Task::none();
        };
        r.window = around(&cut);
        self.show_cut(cut)
    }

    /// Gets the sound and the words of what is open.
    fn show_cut(&mut self, cut: Cut) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let r = &mut s.review;
        r.ends = (cut.start, cut.end);
        r.loud.clear();
        let known = r.words.as_ref().is_some_and(|w| w.0 == cut.key);
        let key = cut.key.clone();
        let words = if known {
            Task::none()
        } else {
            self.call(move |c| async move {
                let words = c.original_words(&key).await;
                Event::Review(ReviewEvent::Words(key, words))
            })
        };
        Task::batch([words, self.load_wave()])
    }

    fn load_wave(&self) -> Task<Message> {
        let Some(r) = self.session.as_ref().map(|s| &s.review) else {
            return Task::none();
        };
        let window = r.window;
        let Some(cut) = r.cut().filter(|c| c.original).cloned() else {
            return Task::none();
        };
        self.call(move |c| async move {
            let loud = c.loudness(&cut.key, window.0, window.1).await;
            Event::Review(ReviewEvent::Loud(cut, window, loud))
        })
    }

    fn mark_missed(&mut self, cut_now: bool) -> Task<Message> {
        let Some(r) = self.session.as_mut().map(|s| &mut s.review) else {
            return Task::none();
        };
        let ends = r.ends;
        let Some(m) = r
            .missed
            .as_ref()
            .filter(|m| m.cut.is_some() && !r.deciding && !m.sponsor.trim().is_empty())
        else {
            return Task::none();
        };
        let (key, sponsor) = (m.key.clone(), m.sponsor.clone());
        r.deciding = true;
        self.stop_passage();
        self.call(move |c| async move {
            let marked = c.mark_ad(&key, ends, &sponsor).await;
            let cut = if cut_now && marked.is_ok() {
                c.redo(&key, Redo::Recut).await
            } else {
                Ok(())
            };
            Event::Review(ReviewEvent::Marked(key, cut_now, marked, cut))
        })
    }

    fn listen(&mut self, from: f64, until: f64) {
        // Two voices at once help nobody.
        let playing = self.session.as_ref().and_then(|s| s.now.as_ref());
        if playing.is_some_and(|n| n.playing) {
            let _ = self.control(Control::Pause);
        }
        let volume = self.prefs.volume;
        let Some(s) = &mut self.session else { return };
        let Some(cut) = s.review.cut() else { return };
        let key = cut.key.clone();
        let from = from.max(0.0);
        let audio = self.passages.get_or_insert_with(Audio::start);
        audio.set_volume(volume);
        let order = if s.review.loaded.as_ref() == Some(&key) {
            audio.send(Order::Seek(from));
            audio.send(Order::Play)
        } else {
            s.review.loaded = Some(key.clone());
            audio.send(Order::Load {
                media: Media::Original(s.client.clone(), key),
                position: from,
                play: true,
            })
        };
        s.review.passage = Some(Passage {
            at: from,
            until,
            order,
            waiting: true,
        });
    }

    fn follow_passage(&mut self) {
        let Some(s) = &mut self.session else { return };
        let (Some(p), Some(audio)) = (&mut s.review.passage, &self.passages) else {
            return;
        };
        let state = audio.state();
        if state.order != p.order {
            return;
        }
        (p.at, p.waiting) = (state.position, state.waiting);
        // The player bar was used meanwhile, or the passage is over.
        let taken = s.now.as_ref().is_some_and(|n| n.playing);
        if !state.playing || state.position >= p.until || taken {
            self.stop_passage();
        }
        if let Some(e) = state.error {
            if let Some(s) = &mut self.session {
                s.review.loaded = None;
            }
            self.problem(format!("The original could not be played. {e}"));
        }
    }

    pub(crate) fn review(&mut self, event: ReviewEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let r = &mut s.review;
        match event {
            ReviewEvent::Show(kind) => {
                r.kind = kind;
                self.stop_passage();
                return self.load_cuts(false);
            }
            ReviewEvent::Reload => {
                self.stop_passage();
                return self.load_cuts(false);
            }
            ReviewEvent::More => return self.load_cuts(true),
            ReviewEvent::Got(asked, result) if asked == r.asked => {
                r.loading = false;
                match result {
                    Ok(page) => {
                        r.page += 1;
                        r.more = page.more;
                        r.waiting = page.waiting;
                        let first = r.cuts.is_none();
                        let all = r.cuts.get_or_insert_default();
                        // Decisions in between move the pages, so some can come twice.
                        for cut in page.cuts {
                            if !all.contains(&cut) {
                                all.push(cut);
                            }
                        }
                        if s.page != Page::Review {
                            return Task::none();
                        }
                        let covers = all.iter().map(|c| Cover::Episode(c.key.clone()));
                        let covers = covers.collect();
                        let covers = self.fetch_covers(covers);
                        let open = if first {
                            self.open_cut(0)
                        } else {
                            Task::none()
                        };
                        return Task::batch([covers, open]);
                    }
                    Err(Error::NotFound(_)) => {
                        r.problem = Some(
                            "This version of MinusPod does not let other apps look over its cuts."
                                .into(),
                        );
                    }
                    Err(e) => r.problem = Some(e.to_string()),
                }
            }
            ReviewEvent::Got(..) => {}
            ReviewEvent::Recuts(result) => r.recuts = result.unwrap_or_default(),
            ReviewEvent::Open(i) => return self.open_cut(i),
            ReviewEvent::Miss(key, position) => {
                let from = s.page.clone();
                let open = self.event(Event::Open(Page::Missed));
                let Some(s) = &mut self.session else {
                    return Task::none();
                };
                s.review.missed = Some(Missed {
                    key: key.clone(),
                    from,
                    cut: None,
                    problem: None,
                    sponsor: String::new(),
                });
                let find = self.call(move |c| async move {
                    let found = c.missed(&key, position).await;
                    Event::Review(ReviewEvent::Located(key, found))
                });
                return Task::batch([open, find]);
            }
            ReviewEvent::Located(key, result) => {
                let Some(m) = r.missed.as_mut().filter(|m| m.key == key) else {
                    return Task::none();
                };
                match result {
                    Ok(cut) => {
                        m.cut = Some(cut.clone());
                        r.window = around(&cut);
                        return self.show_cut(cut);
                    }
                    Err(e) => m.problem = Some(e.to_string()),
                }
            }
            ReviewEvent::Further(before) => {
                let last = r.cut().and_then(|c| c.duration).unwrap_or(f64::MAX);
                if before {
                    r.window.0 = (r.window.0 - FURTHER).max(0.0);
                } else {
                    r.window.1 = (r.window.1 + FURTHER).min(last);
                }
                r.loud.clear();
                return self.load_wave();
            }
            ReviewEvent::Sponsor(name) => {
                if let Some(m) = &mut r.missed {
                    m.sponsor = name;
                }
            }
            ReviewEvent::Mark(cut_now) => return self.mark_missed(cut_now),
            ReviewEvent::Marked(key, cut_now, marked, cut) => {
                r.deciding = false;
                if let Err(e) = marked {
                    self.problem(e);
                    return Task::none();
                }
                let here = r.missed.as_ref().is_some_and(|m| m.key == key);
                self.notice = Some(match cut {
                    Err(e) => Notice::problem(format!(
                        "The ad is noted, but the episode could not be cut again. {e}"
                    )),
                    Ok(()) if cut_now => {
                        Notice::done("Noted. The server is cutting the episode again.")
                    }
                    Ok(()) => Notice::done("Noted. Cut review can cut the episode again."),
                });
                let leave = if here {
                    self.review(ReviewEvent::Leave)
                } else {
                    Task::none()
                };
                return Task::batch([leave, self.count_recuts(), self.event(Event::Poll)]);
            }
            ReviewEvent::Leave => {
                if let Some(m) = r.missed.take() {
                    return self.event(Event::Open(m.from));
                }
            }
            ReviewEvent::Loud(cut, window, result) => {
                if r.cut() == Some(&cut) && r.window == window {
                    // Without a waveform the passage can still be heard and read.
                    r.loud = result.unwrap_or_default();
                }
            }
            ReviewEvent::Words(key, result) => r.words = Some((key, result.unwrap_or_default())),
            ReviewEvent::Move(start, to) => {
                if r.cut().is_some() {
                    let (from, last) = r.window;
                    if start {
                        r.ends.0 = to.min(r.ends.1 - LEAST).max(from);
                    } else {
                        r.ends.1 = to.max(r.ends.0 + LEAST).min(last);
                    }
                }
            }
            ReviewEvent::Listen(from, until) => self.listen(from, until),
            ReviewEvent::Stop => self.stop_passage(),
            ReviewEvent::Tick => self.follow_passage(),
            ReviewEvent::Decide(ad) => {
                let Some(cut) = r.cut().filter(|_| !r.deciding).cloned() else {
                    return Task::none();
                };
                let ends = ad.then_some(r.ends);
                r.deciding = true;
                self.stop_passage();
                return self.call(move |c| async move {
                    let done = c.decide(&cut, ends).await;
                    Event::Review(ReviewEvent::Decided(cut, ad, done))
                });
            }
            ReviewEvent::Decided(cut, ad, result) => {
                r.deciding = false;
                if let Err(e) = result {
                    self.problem(e);
                    return Task::none();
                }
                let all = r.cuts.get_or_insert_default();
                let mut next = Task::none();
                if let Some(i) = all.iter().position(|c| *c == cut) {
                    if cut.held.is_empty() {
                        all[i].decided = Some(ad);
                    } else {
                        all.remove(i);
                        r.waiting = r.waiting.saturating_sub(1);
                        let (left, open) = (all.len(), r.open);
                        next = match open {
                            // Something else was opened while the server was asked.
                            Some(o) if o != i => {
                                r.open = Some(if o > i { o - 1 } else { o });
                                Task::none()
                            }
                            _ if left > 0 => self.open_cut(i.min(left - 1)),
                            _ => {
                                r.open = None;
                                Task::none()
                            }
                        };
                    }
                }
                let said = if ad {
                    "Noted: an ad."
                } else {
                    "Noted: not an ad."
                };
                self.notice = Some(Notice::done(said));
                return Task::batch([next, self.count_recuts()]);
            }
            ReviewEvent::Apply => {
                return self.call(|c| async move {
                    Event::Review(ReviewEvent::Applied(c.apply_recuts().await))
                });
            }
            ReviewEvent::Applied(result) => {
                match result {
                    Ok(0) => {
                        self.notice = Some(Notice::done(
                            "The server could not cut any of them again right now.",
                        ));
                    }
                    Ok(n) => {
                        let n = format::count(n as usize, "episode");
                        self.notice = Some(Notice::done(format!("Cutting {n} again.")));
                    }
                    Err(e) => self.problem(e),
                }
                return Task::batch([self.count_recuts(), self.event(Event::Poll)]);
            }
        }
        Task::none()
    }
}

/// The page itself. The list and what is open scroll on their own.
pub fn page(s: &Session) -> El<'_> {
    let r = &s.review;
    let chip = |kind: CutKind, name| {
        let on = if r.kind == kind {
            Kind::Primary
        } else {
            Kind::Secondary
        };
        btn(name, on, Some(ui(ReviewEvent::Show(kind))))
    };
    let ready = r.recuts.ready as usize;
    let waiting = (r.recuts.episodes > 0).then(|| {
        let text = if ready > 0 {
            format!(
                "Decisions for {} are not in the audio yet",
                format::count(r.recuts.episodes as usize, "episode")
            )
        } else {
            "The server has no original audio to cut again".into()
        };
        t(text, 13, TEXT2)
    });
    let apply = (ready > 0).then(|| {
        btn(
            "Cut them again",
            Kind::Primary,
            Some(ui(ReviewEvent::Apply)),
        )
    });
    let reload = icon_btn(
        icon!("sync", 18, TEXT2),
        "Reload",
        Event::Review(ReviewEvent::Reload),
    );
    let head = header(
        "Cut review",
        row![waiting, apply, reload].spacing(12).align_y(Center),
    );
    let hint = match r.kind {
        CutKind::Held => "The server was not sure about these, so it left them in the audio.",
        CutKind::Removed => "The server cut these. Say so if one was no ad.",
        CutKind::LeftIn => "The server took these for ads at first, but left them in.",
    };
    let chips = row![
        chip(CutKind::Held, "Needs review"),
        chip(CutKind::Removed, "Cut"),
        chip(CutKind::LeftIn, "Left in"),
        t(hint, 13, TEXT2)
    ];
    let body: El = match (&r.problem, &r.cuts) {
        (Some(e), None) => empty("Cut review does not work here", e),
        (_, None) => empty("Loading", ""),
        (_, Some(all)) if all.is_empty() => {
            let title = if r.kind == CutKind::Held {
                "Nothing waits for you"
            } else {
                "There are none"
            };
            empty(
                title,
                "What the server takes for ads later shows up here too.",
            )
        }
        (_, Some(all)) => {
            let rows = all.iter().enumerate().map(|(i, c)| entry(s, i, c));
            let more = r.more.then(|| {
                let on = (!r.loading).then(|| ui(ReviewEvent::More));
                container(btn("Show more", Kind::Secondary, on)).padding(8)
            });
            let list = column![column(rows).spacing(2), more].padding(iced::padding::right(12));
            let detail = r.cut().map(|c| {
                let inside = container(detail(s, c)).padding(iced::padding::right(16).bottom(24));
                scrollable(inside).width(Fill).height(Fill)
            });
            row![scrollable(list).width(330).height(Fill), detail]
                .spacing(24)
                .into()
        }
    };
    column![head, chips.spacing(8).align_y(Center), body]
        .spacing(18)
        .padding(iced::padding::top(24).horizontal(36))
        .into()
}

fn span_of(from: f64, to: f64) -> String {
    let (from, to, long) = (
        format::duration(from),
        format::duration(to),
        format::duration(to - from),
    );
    format!("{from} to {to}, {long} long")
}

/// With tenths, as the ends move by less than a second.
pub fn exact(at: f64) -> String {
    let tenths = (at * 10.0).round() as u64;
    let clock = format::duration((tenths / 10) as f64);
    format!("{clock}.{}", tenths % 10)
}

fn entry<'a>(s: &'a Session, i: usize, c: &'a Cut) -> El<'a> {
    let why = [&c.sponsor, &c.held, &c.reason]
        .into_iter()
        .find(|w| !w.is_empty());
    let decided = c.decided.map(|ad| {
        let said = if ad {
            "You said: an ad"
        } else {
            "You said: not an ad"
        };
        t(said, 12, OK)
    });
    let names = column![
        line(&c.title, 14, TEXT, BOLD),
        t(span_of(c.start, c.end), 12, CUT),
        why.map(|w| line(w, 12, TEXT2, FONT)),
        decided
    ];
    let row = row![
        episode_cover(s, &c.key, &c.podcast, 48.0),
        names.spacing(2).width(Fill)
    ];
    button(row.spacing(12).align_y(Center))
        .width(Fill)
        .padding(10)
        .style(theme::btn(Kind::Quiet(s.review.open == Some(i))))
        .on_press(ui(ReviewEvent::Open(i)))
        .into()
}

fn detail<'a>(s: &'a Session, c: &'a Cut) -> El<'a> {
    let r = &s.review;
    let window = r.window;
    let fact = |name: &str, text: &String| {
        (!text.is_empty()).then(|| t(format!("{name}{text}"), 14, TEXT2))
    };
    let sure = c
        .confidence
        .map(|n| t(format!("The server is {:.0}% sure.", n * 100.0), 14, TEXT2));
    let about = column![
        b("Is this an ad?", 22),
        t(format!("{}, {}", c.podcast, c.title), 14, TEXT2),
        fact("Held: ", &c.held),
        fact("Sponsor: ", &c.sponsor),
        fact("", &c.reason),
        sure
    ]
    .spacing(4);
    let sound = sound(r, c);
    let decide = |ad| (!r.deciding).then(|| ui(ReviewEvent::Decide(ad)));
    let decide: El = if c.settled {
        t(
            "This podcast's settings on the server leave this kind of segment in, so there is nothing to decide.",
            14,
            TEXT2,
        )
        .into()
    } else {
        column![
            steps(r),
            row![
                btn("Yes, cut it", Kind::Primary, decide(true)),
                btn("Not an ad", Kind::Secondary, decide(false))
            ]
            .spacing(8)
        ]
        .spacing(14)
        .into()
    };
    column![about, sound, decide, said(r, c, window)]
        .spacing(18)
        .into()
}

/// The waveform and what can be heard of it.
fn sound<'a>(r: &'a Review, c: &'a Cut) -> El<'a> {
    let (window, (start, end)) = (r.window, r.ends);
    if c.original {
        let listen = |name, from, to| {
            btn(
                name,
                Kind::Secondary,
                Some(ui(ReviewEvent::Listen(from, to))),
            )
        };
        let first = match r.passage {
            Some(p) => btn(
                if p.waiting { "Loading" } else { "Stop" },
                Kind::Secondary,
                Some(ui(ReviewEvent::Stop)),
            ),
            None => listen("Play segment", start, end),
        };
        let at = r.passage.map(|p| p.at);
        column![
            wave(&r.loud, window, r.ends, at, |start, to| ui(
                ReviewEvent::Move(start, to)
            )),
            row![
                t(format::duration(window.0), 12, TEXT3),
                space().width(Fill),
                b(span_of(start, end), 13),
                space().width(Fill),
                t(format::duration(window.1), 12, TEXT3)
            ],
            row![
                first,
                listen("Hear where it begins", start - 5.0, start + 4.0),
                listen("Hear where it ends", end - 4.0, end + 5.0)
            ]
            .spacing(8)
        ]
        .spacing(10)
        .into()
    } else {
        t(
            "The server no longer has the original audio of this episode, so there is nothing to listen \
             to and it cannot be cut again. Your decision still helps it with other episodes.",
            14,
            DANGER_TEXT,
        )
        .into()
    }
}

/// Moves both ends by a little.
fn steps<'a>(r: &Review) -> El<'a> {
    let (start, end) = r.ends;
    let step = |name, first: bool, at: f64| {
        let by = |sign, by: f64| {
            btn(
                sign,
                Kind::Secondary,
                Some(ui(ReviewEvent::Move(first, at + by))),
            )
        };
        row![
            t(name, 13, TEXT2),
            by("\u{2212}", -STEP),
            b(exact(at), 14),
            by("+", STEP)
        ]
        .spacing(10)
        .align_y(Center)
    };
    row![step("Begins", true, start), step("Ends", false, end)]
        .spacing(24)
        .into()
}

/// The page to mark an ad that the server missed.
pub fn missed(s: &Session) -> El<'_> {
    let r = &s.review;
    let Some(m) = &r.missed else {
        return space().into();
    };
    let back = icon_btn(
        icon!("back", 20, TEXT2),
        "Back",
        Event::Review(ReviewEvent::Leave),
    );
    let head = row![back, b("Mark a missed ad", 28)]
        .spacing(12)
        .align_y(Center);
    let Some(c) = &m.cut else {
        let body = match &m.problem {
            Some(e) => empty("This episode cannot be marked", e),
            None => empty("Looking for the place in the original", ""),
        };
        return page_of(head, body);
    };
    let (start, end) = r.ends;
    let further = |label, before: bool, on: bool| {
        let go = on.then(|| ui(ReviewEvent::Further(before)));
        btn(label, Kind::Secondary, go)
    };
    let last = c.duration.unwrap_or(f64::MAX);
    let more = row![
        further("Show earlier", true, r.window.0 > 0.0),
        further("Show later", false, r.window.1 < last),
        t(
            "Drag both ends until only the ad is marked. The first guess is where you were listening.",
            13,
            TEXT2
        )
    ]
    .spacing(8)
    .align_y(Center);
    let sponsor = text_input("Who is it for?", &m.sponsor)
        .on_input(|name| ui(ReviewEvent::Sponsor(name)))
        .padding(10)
        .size(14)
        .width(300);
    let long = end - start > LONGEST;
    let ready = !r.deciding && !long && !m.sponsor.trim().is_empty();
    let go = |cut_now| ready.then(|| ui(ReviewEvent::Mark(cut_now)));
    let why = if long {
        "The server takes ads of up to 15 minutes."
    } else if m.sponsor.trim().is_empty() {
        "The server wants to know the sponsor, to find its ads next time."
    } else {
        ""
    };
    let buttons = row![
        c.original
            .then(|| btn("Mark and cut it now", Kind::Primary, go(true))),
        btn("Only mark it", Kind::Secondary, go(false)),
        t(why, 13, TEXT2)
    ]
    .spacing(8)
    .align_y(Center);
    let body = column![
        t(&c.title, 14, TEXT2),
        sound(r, c),
        more,
        steps(r),
        sponsor,
        buttons,
        said(r, c, r.window)
    ];
    page_of(head, body.spacing(18))
}

fn page_of<'a>(head: impl Into<El<'a>>, body: impl Into<El<'a>>) -> El<'a> {
    crate::view::page(head, body)
}

/// What is said there. What would be cut stands out.
fn said<'a>(r: &'a Review, c: &Cut, window: (f64, f64)) -> Option<El<'a>> {
    let (_, all) = r.words.as_ref().filter(|w| w.0 == c.key)?;
    let here = all
        .iter()
        .filter(|s| s.end > window.0 && s.start < window.1);
    let spans: Vec<_> = here
        .map(|s| {
            let middle = f64::midpoint(s.start, s.end);
            let inside = middle >= r.ends.0 && middle <= r.ends.1;
            let color = look(if inside { TEXT } else { TEXT3 });
            span::<(), iced::Font>(format!("{} ", s.text.trim())).color(color)
        })
        .collect();
    if spans.is_empty() {
        return None;
    }
    let text = rich_text(spans)
        .size(14)
        .line_height(1.6)
        .wrapping(Wrapping::Word);
    Some(
        container(text)
            .width(Fill)
            .padding(16)
            .style(theme::panel(RAISED, 10.0))
            .into(),
    )
}
