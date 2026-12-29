//! Notifications of Windows.

use std::path::{Path, PathBuf};

use crate::news::Click;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub title: String,
    pub about: String,
    pub picture: Option<PathBuf>,
    /// What a click beside the buttons does.
    pub open: Click,
    pub buttons: Vec<(&'static str, Click)>,
}

fn escaped(text: &str) -> String {
    // Titles come from publishers. Some characters are not allowed in XML at all.
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{FFFE}' | '\u{FFFF}'))
        .collect();
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl Toast {
    /// The buttons say their number when they are clicked.
    fn xml(&self) -> String {
        let picture = self.picture.as_ref().map(|p| {
            let path = p.to_string_lossy().replace('\\', "/");
            let path = path.replace('%', "%25").replace('#', "%23");
            let path = escaped(&path.replace(' ', "%20"));
            format!(r#"<image placement="appLogoOverride" src="file:///{path}"/>"#)
        });
        let buttons = self.buttons.iter().enumerate().map(|(i, (name, _))| {
            let name = escaped(name);
            format!(r#"<action content="{name}" arguments="{i}" activationType="foreground"/>"#)
        });
        format!(
            r#"<toast launch="open"><visual><binding template="ToastGeneric"><text hint-maxLines="1">{}</text><text>{}</text>{}</binding></visual><actions>{}</actions></toast>"#,
            escaped(&self.title),
            escaped(&self.about),
            picture.unwrap_or_default(),
            buttons.collect::<String>()
        )
    }

    fn clicked(&self, arguments: &str) -> Click {
        let button = arguments.parse::<usize>().ok();
        let button = button.and_then(|i| self.buttons.get(i));
        button.map_or(&self.open, |(_, click)| click).clone()
    }
}

#[cfg(windows)]
mod real {
    use std::{ffi::c_void, path::Path, sync::Mutex};

    use windows::{
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager},
        Win32::{
            Foundation::ERROR_SUCCESS,
            System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
        },
        core::{HSTRING, IInspectable, Interface, Result, h},
    };

    use super::{Click, Toast};

    /// Who the notifications are from. The installer clears its key when SubCast is removed.
    const APP: &HSTRING = h!("GarmonBz.SubCast");
    const ICON: &[u8] = include_bytes!("../../../assets/windows/icon-256.png");
    /// Windows only reports clicks for those that are still held here.
    static SHOWN: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());

    /// Tells Windows the name and icon to show above notifications.
    fn introduce(dir: &Path) -> Result<()> {
        let icon = dir.join("icon.png");
        if !icon.exists() {
            // Without it there is only no icon.
            let _ = std::fs::write(&icon, ICON);
        }
        let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{APP}"));
        let icon = icon.to_string_lossy().into_owned();
        for (name, value) in [("DisplayName", "SubCast"), ("IconUri", &icon)] {
            let text: Vec<u16> = value.encode_utf16().chain([0]).collect();
            let data = Some(text.as_ptr().cast::<c_void>());
            let name = HSTRING::from(name);
            // SAFETY: the texts end with a zero and live until the call is over.
            let done = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    &name,
                    REG_SZ.0,
                    data,
                    (text.len() * 2) as u32,
                )
            };
            if done != ERROR_SUCCESS {
                return Err(done.into());
            }
        }
        Ok(())
    }

    pub fn show(toast: &Toast, dir: &Path, on: impl Fn(Click) + Send + 'static) -> Result<()> {
        introduce(dir)?;
        let xml = XmlDocument::new()?;
        xml.LoadXml(&HSTRING::from(toast.xml()))?;
        let note = ToastNotification::CreateToastNotification(&xml)?;
        let toast = toast.clone();
        note.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
            move |_, args| {
                let args = args.ok()?.cast::<ToastActivatedEventArgs>()?;
                on(toast.clicked(&args.Arguments()?.to_string()));
                Ok(())
            },
        ))?;
        ToastNotificationManager::CreateToastNotifierWithId(APP)?.Show(&note)?;
        let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        shown.push(note);
        if shown.len() > 20 {
            shown.remove(0);
        }
        Ok(())
    }

    pub fn clear() {
        let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        if !std::mem::take(&mut *shown).is_empty() {
            // A click would do nothing any more. If this fails, that is all that happens.
            let _ = ToastNotificationManager::History().and_then(|all| all.ClearWithId(APP));
        }
    }
}

/// Shows it, and calls `on` with what was clicked.
#[cfg(windows)]
pub fn show(toast: &Toast, dir: &Path, on: impl Fn(Click) + Send + 'static) -> Result<(), String> {
    real::show(toast, dir, on).map_err(|e| e.message())
}

#[cfg(not(windows))]
pub fn show(_: &Toast, _: &Path, _: impl Fn(Click) + Send + 'static) -> Result<(), String> {
    Ok(())
}

/// Takes back what is still shown when SubCast ends.
pub fn clear() {
    #[cfg(windows)]
    real::clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_says_which_button_was_clicked() {
        let toast = Toast {
            title: "Q&A <live>\u{1}".into(),
            about: "Night Freight · 3 ads removed".into(),
            picture: Some("C:\\My covers\\a#1.png".into()),
            open: Click::Releases,
            buttons: vec![("Show them", Click::Releases)],
        };
        let xml = toast.xml();
        assert!(xml.contains("Q&amp;A &lt;live&gt;</text>"), "{xml}");
        assert!(xml.contains("file:///C:/My%20covers/a%231.png"), "{xml}");
        #[cfg(windows)]
        {
            let read = windows::Data::Xml::Dom::XmlDocument::new().unwrap();
            read.LoadXml(&windows::core::HSTRING::from(xml)).unwrap();
        }
        let key = |id: &str| minuspod_core::EpisodeKey {
            slug: "a".into(),
            episode_id: id.into(),
        };
        let toast = Toast {
            open: Click::Open(key("1")),
            buttons: vec![
                ("Play", Click::Play(key("1"))),
                ("Up next", Click::Queue(key("1"))),
            ],
            ..toast
        };
        assert_eq!(toast.clicked("0"), Click::Play(key("1")));
        assert_eq!(toast.clicked("1"), Click::Queue(key("1")));
        assert_eq!(toast.clicked("open"), Click::Open(key("1")));
    }
}
