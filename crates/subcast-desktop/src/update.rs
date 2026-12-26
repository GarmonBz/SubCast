//! Offers a newer SubCast on the main screen, and puts it in place when the listener wants it.
//! An installed SubCast runs the new installer. The program alone is replaced by the new one.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::Duration,
};

use iced::{
    Alignment::Center,
    Length::Fill,
    Task,
    futures::SinkExt,
    widget::{container, progress_bar, row},
};
use minuspod_core::{Error, Release, UpdateKind, Updates};

use crate::{
    app::{App, Message, Notice},
    format, once,
    theme::{self, *},
    view::{El, b, btn, t},
};

pub const LOOK_EVERY: Duration = Duration::from_secs(6 * 3600);

/// What to start once this SubCast is closed.
static NEXT: Mutex<Option<Next>> = Mutex::new(None);

#[derive(Debug)]
struct Next {
    program: PathBuf,
    setup: bool,
}

#[derive(Debug, Default)]
pub enum Update {
    #[default]
    None,
    Offered(Release),
    /// How many bytes are here.
    Coming(Release, u64),
}

#[derive(Debug, Clone)]
pub enum UpdateEvent {
    Look,
    Found(Result<Option<Release>, Error>),
    Start,
    Progress(u64),
    Here(Result<PathBuf, Error>),
}

impl App {
    pub(crate) fn update_event(&mut self, event: UpdateEvent) -> Task<Message> {
        match event {
            UpdateEvent::Look => {
                // What is on its way is not looked for again.
                if matches!(self.update, Update::Coming(..)) {
                    return Task::none();
                }
                return Task::future(async {
                    let found = match Updates::new() {
                        Ok(u) => u.look(kind()).await,
                        Err(e) => Err(e),
                    };
                    Message::Update(UpdateEvent::Found(found))
                });
            }
            UpdateEvent::Found(Ok(Some(new))) if !matches!(self.update, Update::Coming(..)) => {
                self.update = Update::Offered(new);
            }
            // Nothing new, or GitHub cannot be reached, which nobody needs to hear about.
            UpdateEvent::Found(_) => {}
            UpdateEvent::Start => return self.fetch_update(),
            UpdateEvent::Progress(got) => {
                if let Update::Coming(_, at) = &mut self.update {
                    *at = got;
                }
            }
            UpdateEvent::Here(Ok(file)) => match put_in_place(&file) {
                Ok(next) => {
                    *NEXT.lock().unwrap() = Some(next);
                    self.keep_prefs();
                    return self.sync_and_exit();
                }
                Err(e) => self.update_failed(e.into()),
            },
            UpdateEvent::Here(Err(e)) => self.update_failed(e),
        }
        Task::none()
    }

    /// The button comes back, to try again.
    fn update_failed(&mut self, e: Error) {
        if let Update::Coming(new, _) = std::mem::take(&mut self.update) {
            self.update = Update::Offered(new);
        }
        self.notice = Some(Notice::problem(match e {
            Error::BadUpdate => e.to_string(),
            e => format!("The update did not work. {e}"),
        }));
    }

    fn fetch_update(&mut self) -> Task<Message> {
        let Update::Offered(new) = std::mem::take(&mut self.update) else {
            return Task::none();
        };
        self.update = Update::Coming(new.clone(), 0);
        let dest = folder(&self.dir).join(kind().file());
        let stream = iced::stream::channel(8, async move |mut out| {
            let mut progress = out.clone();
            let mut shown = 0;
            let result = match Updates::new() {
                Ok(u) => {
                    let hear = |got: u64, _| {
                        if got - shown > 250_000 {
                            shown = got;
                            let _ = progress.try_send(UpdateEvent::Progress(got));
                        }
                    };
                    u.fetch(&new, &dest, hear).await
                }
                Err(e) => Err(e),
            };
            let _ = out.send(UpdateEvent::Here(result.map(|()| dest))).await;
        });
        Task::run(stream, Message::Update)
    }
}

fn folder(dir: &Path) -> PathBuf {
    dir.join("update")
}

/// The installer leaves its uninstaller beside the program.
fn kind() -> UpdateKind {
    let installed = std::env::current_exe().is_ok_and(|e| is_installed(&e));
    if installed {
        UpdateKind::WindowsSetup
    } else {
        UpdateKind::WindowsProgram
    }
}

fn is_installed(program: &Path) -> bool {
    program.with_file_name("unins000.exe").exists()
}

fn put_in_place(file: &Path) -> std::io::Result<Next> {
    let me = std::env::current_exe()?;
    if is_installed(&me) {
        return Ok(Next {
            program: file.to_owned(),
            setup: true,
        });
    }
    replace(&me, file)?;
    Ok(Next {
        program: me,
        setup: false,
    })
}

fn old(program: &Path) -> PathBuf {
    program.with_extension("exe.old")
}

/// Windows lets a program that is running be renamed, but not overwritten.
fn replace(program: &Path, new: &Path) -> std::io::Result<()> {
    // Copied first, because the folder can be on another drive or closed to us.
    let beside = program.with_extension("exe.new");
    let done = std::fs::copy(new, &beside)
        .and_then(|_| std::fs::rename(program, old(program)))
        .and_then(|()| {
            std::fs::rename(&beside, program)
                .inspect_err(|_| drop(std::fs::rename(old(program), program)))
        });
    if done.is_err() {
        let _ = std::fs::remove_file(beside);
    }
    done
}

/// Removes what an update has left behind.
pub fn tidy(dir: &Path) {
    let _ = std::fs::remove_dir_all(folder(dir));
    if let Ok(me) = std::env::current_exe() {
        let _ = std::fs::remove_file(old(&me));
    }
}

/// Starts the new version if there is one. For the very end, when the window is gone.
pub fn finish() {
    let Some(next) = NEXT.lock().unwrap().take() else {
        return;
    };
    // Otherwise the installer or the new SubCast would think that this one is still open.
    once::let_go();
    let mut start = Command::new(&next.program);
    if next.setup {
        start.args(["/SILENT", "/NORESTART", "/relaunch=yes"]);
    }
    if start.spawn().is_err()
        && let Ok(me) = std::env::current_exe()
    {
        let _ = Command::new(me).spawn();
    }
}

/// The line at the top of the main screen.
pub fn offer(app: &App) -> Option<El<'_>> {
    let (new, got) = match &app.update {
        Update::None => return None,
        Update::Offered(new) => (new, None),
        Update::Coming(new, got) => (new, Some(*got)),
    };
    let title = b(format!("SubCast {} is here", new.version), 15);
    let state: El = match got {
        None => {
            let about = format!(
                "{}. SubCast closes and opens again.",
                format::size(new.size)
            );
            row![
                t(about, 14, TEXT2).width(Fill),
                btn(
                    "Update",
                    Kind::Primary,
                    Some(Message::Update(UpdateEvent::Start))
                )
            ]
        }
        Some(got) => row![
            t("Downloading", 14, TEXT2),
            progress_bar(0.0..=new.size as f32, got as f32).girth(6)
        ],
    }
    .spacing(16)
    .align_y(Center)
    .into();
    let line = row![title, state].spacing(16).align_y(Center);
    let bar = container(line).padding([12, 18]).width(Fill);
    Some(bar.style(theme::panel(RAISED, 10.0)).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_replaced_by_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let (me, new) = (dir.path().join("SubCast.exe"), dir.path().join("new"));
        std::fs::write(&me, "old").unwrap();
        assert!(replace(&me, &new).is_err());
        assert_eq!(std::fs::read(&me).unwrap(), b"old");
        std::fs::write(&new, "new").unwrap();
        replace(&me, &new).unwrap();
        assert_eq!(std::fs::read(&me).unwrap(), b"new");
        assert_eq!(std::fs::read(old(&me)).unwrap(), b"old");
        assert!(!is_installed(&me));
        std::fs::write(dir.path().join("unins000.exe"), "").unwrap();
        assert!(is_installed(&me));
    }
}
