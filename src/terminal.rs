//! Tiny terminal helper: visible window size + cursor-home.
//!
//! Deliberately dependency-free. On Windows the console API is called
//! directly; on Unix a single ioctl. If neither works (piped output,
//! dumb terminal) the caller falls back to a sane default.

pub fn size() -> Option<(usize, usize)> {
    imp::size().or_else(|| {
        let cols = std::env::var("COLUMNS").ok()?.parse::<usize>().ok()?;
        let rows = std::env::var("LINES").ok()?.parse::<usize>().ok()?;
        if cols >= 20 && rows >= 10 {
            Some((cols, rows))
        } else {
            None
        }
    })
}

/// Move the cursor to the top-left of the visible window.
pub fn home() {
    imp::home();
}

/// True when stdout is an interactive terminal (so repainting in place is
/// meaningful and the user is not either recording or piping the output).
pub fn is_console() -> bool {
    imp::is_console()
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    #[repr(C)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[repr(C)]
    struct ScreenBufferInfo {
        _size: Coord,
        _cursor: Coord,
        _attributes: u16,
        window: SmallRect,
        _maximum_window_size: Coord,
    }

    extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn GetConsoleScreenBufferInfo(handle: *mut c_void, info: *mut ScreenBufferInfo) -> i32;
        fn SetConsoleCursorPosition(handle: *mut c_void, pos: Coord) -> i32;
        fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
    }

    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // (DWORD)-11

    fn handle() -> Option<*mut c_void> {
        let h = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        if h.is_null() || h as isize == -1 {
            None
        } else {
            Some(h)
        }
    }

    fn info() -> Option<(*mut c_void, ScreenBufferInfo)> {
        let h = handle()?;
        unsafe {
            let mut info: ScreenBufferInfo = std::mem::zeroed();
            if GetConsoleScreenBufferInfo(h, &mut info) == 0 {
                return None;
            }
            Some((h, info))
        }
    }

    pub fn size() -> Option<(usize, usize)> {
        let (_, info) = info()?;
        let cols = (info.window.right - info.window.left + 1) as usize;
        let rows = (info.window.bottom - info.window.top + 1) as usize;
        if cols == 0 || rows == 0 {
            None
        } else {
            Some((cols, rows))
        }
    }

    pub fn home() {
        if let Some((h, info)) = info() {
            unsafe {
                let _ = SetConsoleCursorPosition(
                    h,
                    Coord {
                        x: info.window.left,
                        y: info.window.top,
                    },
                );
            }
        }
    }

    pub fn is_console() -> bool {
        match handle() {
            Some(h) => unsafe {
                let mut mode: u32 = 0;
                GetConsoleMode(h, &mut mode) != 0
            },
            None => false,
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::os::raw::{c_int, c_ulong};

    #[repr(C)]
    struct WinSize {
        ws_row: u16,
        ws_col: u16,
        _ws_xpixel: u16,
        _ws_ypixel: u16,
    }

    extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        fn isatty(fd: c_int) -> c_int;
    }

    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: c_ulong = 0x5413;
    #[cfg(target_os = "macos")]
    const TIOCGWINSZ: c_ulong = 0x4008_7468;
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    const TIOCGWINSZ: c_ulong = 0x5413;

    pub fn size() -> Option<(usize, usize)> {
        unsafe {
            let mut ws = WinSize {
                ws_row: 0,
                ws_col: 0,
                _ws_xpixel: 0,
                _ws_ypixel: 0,
            };
            if ioctl(1, TIOCGWINSZ, &mut ws) != 0 {
                return None;
            }
            if ws.ws_row == 0 || ws.ws_col == 0 {
                None
            } else {
                Some((ws.ws_col as usize, ws.ws_row as usize))
            }
        }
    }

    pub fn home() {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(b"\x1b[H");
        let _ = out.flush();
    }

    pub fn is_console() -> bool {
        unsafe { isatty(1) == 1 }
    }
}

#[cfg(not(any(windows, unix)))]
mod imp {
    pub fn size() -> Option<(usize, usize)> {
        None
    }
    pub fn home() {}
    pub fn is_console() -> bool {
        false
    }
}
