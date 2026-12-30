//! The icon beside the clock, which is there while SubCast may go on without its window.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayClick {
    Open,
    Toggle,
    Quit,
}

#[cfg(windows)]
pub use real::{Tray, show_on_taskbar, wake};

#[cfg(windows)]
mod real {
    use std::{cell::RefCell, sync::mpsc, thread::JoinHandle};

    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                Shell::{
                    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                    Shell_NotifyIconW,
                },
                WindowsAndMessaging::*,
            },
        },
        core::{HSTRING, PCWSTR, w},
    };

    use super::TrayClick;

    const CLASS: PCWSTR = w!("SubCastTray");
    /// The mouse did something on the icon.
    const MOUSE: u32 = WM_APP + 1;
    /// SubCast was started once more.
    const WAKE: u32 = WM_APP + 2;

    struct Inside {
        on: Box<dyn Fn(TrayClick)>,
        /// Sent to all windows when the taskbar was started anew, without the icon.
        taskbar: u32,
    }

    thread_local! {
        static INSIDE: RefCell<Option<Inside>> = const { RefCell::new(None) };
    }

    /// It has a thread of its own, which ends when this is dropped.
    pub struct Tray {
        window: isize,
        thread: Option<JoinHandle<()>>,
    }

    impl Tray {
        /// `name` is how another SubCast finds this one.
        pub fn start(name: &str, on: impl Fn(TrayClick) + Send + 'static) -> Option<Self> {
            let (tx, rx) = mpsc::channel();
            let name = HSTRING::from(name);
            let thread = std::thread::spawn(move || {
                let window = open(&name, Box::new(on));
                let _ = tx.send(window.map(|w| w.0 as isize));
                if window.is_none() {
                    return;
                }
                let mut m = MSG::default();
                // SAFETY: `m` is a valid place for the message.
                unsafe {
                    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                        DispatchMessageW(&m);
                    }
                }
            });
            let window = rx.recv().ok().flatten()?;
            Some(Self {
                window,
                thread: Some(thread),
            })
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            let window = HWND(self.window as *mut _);
            // SAFETY: a window that is gone already only makes the call fail.
            let sent = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            if sent.is_ok()
                && let Some(thread) = self.thread.take()
            {
                // Else the icon would stay until the mouse passes over it.
                let _ = thread.join();
            }
        }
    }

    fn open(name: &HSTRING, on: Box<dyn Fn(TrayClick)>) -> Option<HWND> {
        // SAFETY: plain calls with texts that end with a zero. `handle` has the right signature.
        unsafe {
            let program = GetModuleHandleW(None).ok()?;
            // Fails the second time, when the class is there already.
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(handle),
                hInstance: program.into(),
                lpszClassName: CLASS,
                ..Default::default()
            });
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            INSIDE.set(Some(Inside { on, taskbar }));
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS,
                name,
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(program.into()),
                None,
            )
            .ok()?;
            if !add(window) {
                let _ = DestroyWindow(window);
                return None;
            }
            Some(window)
        }
    }

    fn about(window: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            ..Default::default()
        }
    }

    fn add(window: HWND) -> bool {
        let mut icon = about(window);
        icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        icon.uCallbackMessage = MOUSE;
        let mut tip = [0; 128];
        for (to, c) in tip.iter_mut().zip("SubCast".encode_utf16()) {
            *to = c;
        }
        icon.szTip = tip;
        // SAFETY: plain calls. All data lives until the end.
        unsafe {
            icon.hIcon = match own_icon(SM_CXSMICON, SM_CYSMICON) {
                Some(own) => own,
                None => LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            };
            Shell_NotifyIconW(NIM_ADD, &icon).as_bool()
        }
    }

    fn own_icon(width: SYSTEM_METRICS_INDEX, height: SYSTEM_METRICS_INDEX) -> Option<HICON> {
        // SAFETY: plain calls. The first icon of the program has the number 1.
        unsafe {
            let program = GetModuleHandleW(None).ok().map(Into::into);
            let (w, h) = (GetSystemMetrics(width), GetSystemMetrics(height));
            let own = LoadImageW(program, PCWSTR(1 as _), IMAGE_ICON, w, h, LR_DEFAULTCOLOR);
            own.ok().map(|own| HICON(own.0))
        }
    }

    /// Gives the window the large icon, which iced leaves out. Without it the taskbar shows what
    /// Windows remembers of the program file, and that can be nothing right after an update.
    pub fn show_on_taskbar(window: u64) {
        let Some(icon) = own_icon(SM_CXICON, SM_CYICON) else {
            return;
        };
        let (big, icon) = (WPARAM(ICON_BIG as usize), LPARAM(icon.0 as isize));
        // SAFETY: plain values. The icon stays for as long as the program runs.
        unsafe {
            let _ = PostMessageW(Some(HWND(window as _)), WM_SETICON, big, icon);
        }
    }

    fn tell(click: TrayClick) {
        INSIDE.with_borrow(|inside| {
            if let Some(inside) = inside {
                (inside.on)(click);
            }
        });
    }

    fn menu(window: HWND) {
        // SAFETY: the menu is destroyed after its last use.
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open SubCast"));
            let _ = AppendMenuW(menu, MF_STRING, 2, w!("Play or pause"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, 3, w!("Quit SubCast"));
            let _ = SetMenuDefaultItem(menu, 1, 0);
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            // Without it, the menu would not close when the mouse is clicked elsewhere.
            let _ = SetForegroundWindow(window);
            let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let chosen = TrackPopupMenu(menu, how, at.x, at.y, None, window, None);
            let _ = DestroyMenu(menu);
            chosen.0
        };
        match chosen {
            1 => tell(TrayClick::Open),
            2 => tell(TrayClick::Toggle),
            3 => tell(TrayClick::Quit),
            _ => {}
        }
    }

    extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match message {
            MOUSE => match l.0 as u32 {
                WM_LBUTTONUP => tell(TrayClick::Open),
                WM_RBUTTONUP => menu(window),
                _ => {}
            },
            WAKE => tell(TrayClick::Open),
            WM_DESTROY => {
                // SAFETY: plain calls for a window that is still there.
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &about(window));
                    PostQuitMessage(0);
                }
            }
            _ => {
                let taskbar = INSIDE.with_borrow(|i| i.as_ref().map(|i| i.taskbar));
                if Some(message) == taskbar {
                    add(window);
                }
                // SAFETY: passes on what Windows has sent.
                return unsafe { DefWindowProcW(window, message, w, l) };
            }
        }
        LRESULT(0)
    }

    /// Has the SubCast of this name open its window. False if it has no icon beside the clock.
    pub fn wake(name: &str) -> bool {
        // SAFETY: plain calls. A window that is gone meanwhile only makes them fail.
        unsafe {
            let Ok(window) = FindWindowW(CLASS, &HSTRING::from(name)) else {
                return false;
            };
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            // Only the program that the user has just started may let another come to the front.
            let _ = AllowSetForegroundWindow(process);
            PostMessageW(Some(window), WAKE, WPARAM(0), LPARAM(0)).is_ok()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_second_start_wakes_the_first() {
            let (tx, rx) = mpsc::channel();
            let name = format!("SubCast test {}", std::process::id());
            assert!(!wake(&name));
            // There is no taskbar on a build server.
            let Some(tray) = Tray::start(&name, move |click| tx.send(click).unwrap()) else {
                return;
            };
            assert!(wake(&name));
            let wait = std::time::Duration::from_secs(5);
            assert_eq!(rx.recv_timeout(wait), Ok(TrayClick::Open));
            drop(tray);
            assert!(!wake(&name));
        }
    }
}

#[cfg(not(windows))]
pub fn show_on_taskbar(_: u64) {}

#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
impl Tray {
    pub fn start(_: &str, _: impl Fn(TrayClick) + Send + 'static) -> Option<Self> {
        None
    }
}
