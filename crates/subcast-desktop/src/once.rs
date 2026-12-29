//! SubCast opens only once. Starting it again shows the window that is there, because two of them
//! would change the same lists and ask the server for everything twice.

/// What tells others that SubCast is open. Zero while nothing does.
#[cfg(windows)]
static MARK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// The installer looks for the same name. Another folder is another library, as in a test.
pub fn name() -> String {
    let mut name = "SubCastIsOpen".to_owned();
    // A backslash is not allowed in it.
    if let Some(dir) = std::env::var_os("SUBCAST_DATA_DIR") {
        name += &dir.to_string_lossy().replace('\\', "/");
    }
    name
}

#[cfg(windows)]
pub fn is_open_already() -> bool {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(security: *const c_void, owned: i32, name: *const u16) -> *mut c_void;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
        fn IsIconic(window: *mut c_void) -> i32;
        fn ShowWindow(window: *mut c_void, how: i32) -> i32;
        fn SetForegroundWindow(window: *mut c_void) -> i32;
    }
    const ALREADY_EXISTS: i32 = 183;
    const RESTORE: i32 = 9;

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let plain = name();
    // Windows drops it when the program ends.
    let name = wide(&plain);
    // The class is the one that winit gives its windows. A folder window can have the same title.
    let (class, title) = (wide("Window Class"), wide("SubCast"));
    // SAFETY: the texts end with a zero and live until the calls are over. The rest are plain
    // values, and a window that has closed meanwhile only makes the calls fail.
    unsafe {
        let mutex = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        let there = std::io::Error::last_os_error().raw_os_error() == Some(ALREADY_EXISTS);
        if mutex.is_null() || !there {
            MARK.store(mutex as isize, std::sync::atomic::Ordering::Relaxed);
            return false;
        }
        // Its window may be closed, which only the program itself can undo.
        if crate::tray::wake(&plain) {
            return true;
        }
        let window = FindWindowW(class.as_ptr(), title.as_ptr());
        if !window.is_null() {
            if IsIconic(window) != 0 {
                ShowWindow(window, RESTORE);
            }
            SetForegroundWindow(window);
        }
    }
    true
}

/// Lets a newer version take over while this one ends.
#[cfg(windows)]
pub fn let_go() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    let mark = MARK.swap(0, std::sync::atomic::Ordering::Relaxed);
    if mark != 0 {
        // SAFETY: the handle came from CreateMutexW, and nobody else can take it any more.
        unsafe { CloseHandle(mark as *mut std::ffi::c_void) };
    }
}

#[cfg(not(windows))]
pub fn let_go() {}

#[cfg(not(windows))]
pub fn is_open_already() -> bool {
    false
}
