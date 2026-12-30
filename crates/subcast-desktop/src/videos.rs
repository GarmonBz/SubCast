//! A YouTube link in the search box of Discover: a video to save as an episode, or a channel or
//! playlist to follow like a podcast.

use iced::{
    Alignment::Center,
    ContentFit,
    Length::Fill,
    Task,
    widget::{column, container, image, row, space, svg},
};
use minuspod_core::{EpisodeKey, Error, SavedVideo, VIDEOS, Video, VideoKind};

use crate::{
    app::{App, Event, Message, Notice, Page, Session},
    artwork::Cover,
    format,
    theme::{self, *},
    view::{El, b, btn, icon, t},
};

type Loaded<T> = Result<T, Error>;

/// Each answer has the link it is for, as another one may have been pasted since.
#[derive(Debug, Clone)]
pub enum VideoEvent {
    Look(String),
    /// None is a server where YouTube is off.
    Seen(String, Loaded<Option<Video>>),
    Save,
    Saved(String, Loaded<Option<SavedVideo>>),
    Follow,
    Followed(String, Loaded<String>),
    Allow,
    Allowed(String, Loaded<()>),
}

/// The link that is looked at.
pub struct Linked {
    link: String,
    answer: Answer,
    /// Whether the server is doing what a button asked for.
    busy: bool,
    saved: Option<EpisodeKey>,
}

enum Answer {
    Waiting,
    Off,
    Found(Video),
    Failed(String),
}

fn on(event: VideoEvent) -> Message {
    Message::Ui(Event::Video(event))
}

impl App {
    pub(crate) fn video(&mut self, event: VideoEvent) -> Task<Message> {
        let Some(s) = &mut self.session else {
            return Task::none();
        };
        let shown = |s: &Session, link: &str| s.linked.as_ref().is_some_and(|l| l.link == link);
        match event {
            VideoEvent::Look(link) => {
                s.results = None;
                s.linked = Some(Linked {
                    link: link.clone(),
                    answer: Answer::Waiting,
                    busy: false,
                    saved: None,
                });
                return self.call(|c| async move {
                    let seen = c.look_at_video(&link).await;
                    Event::Video(VideoEvent::Seen(link, seen))
                });
            }
            VideoEvent::Seen(link, seen) => {
                let Some(l) = s.linked.as_mut().filter(|l| l.link == link) else {
                    return Task::none();
                };
                l.answer = match seen {
                    Ok(Some(video)) => Answer::Found(video),
                    Ok(None) => Answer::Off,
                    Err(e) => Answer::Failed(e.to_string()),
                };
                if let Answer::Found(v) = &l.answer
                    && !v.artwork_url.is_empty()
                {
                    let cover = Cover::Large(v.artwork_url.clone());
                    return self.fetch_covers(vec![cover]);
                }
            }
            VideoEvent::Save => {
                let Some(l) = s.linked.as_mut().filter(|l| !l.busy) else {
                    return Task::none();
                };
                l.busy = true;
                let link = l.link.clone();
                return self.call(|c| async move {
                    let saved = c.save_video(&link).await;
                    Event::Video(VideoEvent::Saved(link, saved))
                });
            }
            VideoEvent::Saved(link, saved) => {
                if let Some(l) = s.linked.as_mut().filter(|l| l.link == link) {
                    l.busy = false;
                    match &saved {
                        Ok(Some(saved)) => l.saved = Some(saved.key.clone()),
                        Ok(None) => l.answer = Answer::Off,
                        Err(_) => {}
                    }
                }
                match saved {
                    Ok(Some(saved)) => {
                        if saved.new_podcast {
                            self.podcasts_changed();
                        }
                        self.notice = Some(Notice::done(if saved.new {
                            "Saved. Your server gets the sound and removes the ads."
                        } else {
                            "Your server has this video already."
                        }));
                        return self.podcasts_again();
                    }
                    Ok(None) => {}
                    Err(e) => self.problem(e),
                }
            }
            VideoEvent::Follow => {
                let Some(l) = s.linked.as_mut().filter(|l| !l.busy) else {
                    return Task::none();
                };
                let Answer::Found(of) = &l.answer else {
                    return Task::none();
                };
                l.busy = true;
                let (link, of) = (l.link.clone(), of.clone());
                let mode = self.prefs.new_mode;
                return self.call(move |c| async move {
                    let slug = c.follow_videos(&of, mode).await;
                    Event::Video(VideoEvent::Followed(link, slug))
                });
            }
            VideoEvent::Followed(link, slug) => {
                if let Some(l) = s.linked.as_mut().filter(|l| l.link == link) {
                    l.busy = false;
                    if let (Answer::Found(v), Ok(slug)) = (&mut l.answer, &slug) {
                        v.added = Some(slug.clone());
                    }
                }
                match slug {
                    Ok(_) => {
                        self.podcasts_changed();
                        self.notice = Some(Notice::done("Podcast added to your server."));
                        return self.podcasts_again();
                    }
                    Err(e) => self.problem(e),
                }
            }
            VideoEvent::Allow => {
                let Some(l) = s.linked.as_mut().filter(|l| !l.busy) else {
                    return Task::none();
                };
                l.busy = true;
                let link = l.link.clone();
                return self.call(|c| async move {
                    let done = c.allow_videos().await;
                    Event::Video(VideoEvent::Allowed(link, done))
                });
            }
            VideoEvent::Allowed(link, done) => {
                if let Some(l) = s.linked.as_mut().filter(|l| l.link == link) {
                    l.busy = false;
                }
                match done {
                    Ok(()) if shown(s, &link) => return self.video(VideoEvent::Look(link)),
                    Ok(()) => {}
                    Err(e) => self.problem(e),
                }
            }
        }
        Task::none()
    }

    fn podcasts_again(&self) -> Task<Message> {
        self.call(|c| async move { Event::Feeds(c.feeds().await) })
    }
}

/// The card below the search box.
pub fn card<'a>(s: &'a Session, l: &'a Linked) -> El<'a> {
    match &l.answer {
        Answer::Waiting => boxed(
            column![
                b("Looking up the link", 17),
                t(
                    "Your server asks YouTube. This can take a minute.",
                    14,
                    TEXT2
                )
            ]
            .spacing(6),
        ),
        Answer::Failed(why) => {
            let again = on(VideoEvent::Look(l.link.clone()));
            boxed(
                column![
                    b("This link could not be looked up", 17),
                    t(why, 14, TEXT2),
                    btn("Try again", Kind::Secondary, Some(again))
                ]
                .spacing(12),
            )
        }
        Answer::Off => {
            let label = if l.busy {
                "Turning on"
            } else {
                "Turn on YouTube"
            };
            let turn = (!l.busy).then_some(on(VideoEvent::Allow));
            let what = "Your MinusPod server can save videos as episodes, but YouTube is turned \
                        off in its settings.";
            boxed(
                column![
                    b("YouTube is off on your server", 17),
                    t(what, 14, TEXT2),
                    btn(label, Kind::Primary, turn)
                ]
                .spacing(12),
            )
        }
        Answer::Found(v) => found(s, l, v),
    }
}

fn found<'a>(s: &'a Session, l: &'a Linked, v: &'a Video) -> El<'a> {
    let video = v.kind == VideoKind::Video;
    let (wide, high) = if video {
        (288.0, 162.0)
    } else {
        (162.0, 162.0)
    };
    let art: El = match s.artwork.get(&Cover::Large(v.artwork_url.clone())) {
        Some(art) => image(art.clone())
            .width(wide)
            .height(high)
            .content_fit(ContentFit::Cover)
            .border_radius(8)
            .into(),
        None => container(space().width(wide).height(high))
            .style(theme::panel(LINE, 8.0))
            .into(),
    };
    let kind = match v.kind {
        VideoKind::Video => "YouTube video",
        VideoKind::Channel => "YouTube channel",
        VideoKind::Playlist => "YouTube playlist",
    };
    let count = v.count.filter(|_| !video);
    let kind = match count {
        Some(n) => format!("{kind}  ·  {}", format::count(n as usize, "video")),
        None => kind.into(),
    };
    let by = (!v.author.is_empty() && v.author != v.title).then(|| t(&v.author, 14, TEXT2));
    let open = |label, page| btn(label, Kind::Secondary, Some(Message::Ui(Event::Open(page))));
    let there = |label| {
        row![icon!("check", 18, OK), t(label, 14, OK).font(BOLD)]
            .spacing(6)
            .align_y(Center)
    };
    let button: El = if video {
        match &l.saved {
            Some(key) => row![
                there("Saved"),
                open("Open episode", Page::Episode(key.clone()))
            ]
            .spacing(16)
            .align_y(Center)
            .into(),
            None => {
                let label = if l.busy { "Saving" } else { "Save as episode" };
                btn(
                    label,
                    Kind::Primary,
                    (!l.busy).then_some(on(VideoEvent::Save)),
                )
            }
        }
    } else {
        match &v.added {
            Some(slug) => row![
                there("On your server"),
                open("Open podcast", Page::Podcast(slug.clone()))
            ]
            .spacing(16)
            .align_y(Center)
            .into(),
            None => {
                let label = if l.busy { "Adding" } else { "Add as podcast" };
                btn(
                    label,
                    Kind::Primary,
                    (!l.busy).then_some(on(VideoEvent::Follow)),
                )
            }
        }
    };
    let note = if video {
        format!(
            "Your server gets the sound and removes the ads. It goes to the podcast \u{201c}{VIDEOS}\u{201d}."
        )
    } else {
        "Your server follows it like a podcast: each video becomes an episode, sound only.".into()
    };
    let words = column![
        t(kind, 13, TEXT3),
        b(&v.title, 20),
        by,
        space().height(4),
        button,
        t(note, 13, TEXT3)
    ]
    .spacing(6)
    .width(Fill);
    boxed(row![art, words].spacing(22).align_y(Center))
}

fn boxed<'a>(inside: impl Into<El<'a>>) -> El<'a> {
    container(inside)
        .width(Fill)
        .padding(20)
        .style(theme::panel(RAISED, 10.0))
        .into()
}
