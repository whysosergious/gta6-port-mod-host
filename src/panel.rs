//! The mods' text panel: a window of our own over the top right corner of
//! the game, see-through for the mouse and never in focus. Nothing of the
//! game's or vodka's drawing is touched, so it does not matter how the
//! picture is made. It exists only once a mod shows something, and it is
//! hidden while the game is not in front. (Exclusive fullscreen covers it;
//! vodka's window and borderless modes do not.)

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static TEXT: Mutex<String> = Mutex::new(String::new());
static WINDOW: AtomicUsize = AtomicUsize::new(0);
const CHANGED: u32 = WM_APP;
const MARGIN: i32 = 16;

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | g << 8 | b << 16
}
const BACK: u32 = rgb(16, 18, 24);
const PICKED: u32 = rgb(48, 58, 84);

/// A line's colours and text by its first character (`Api::panel`).
fn style(line: &str) -> (u32, u32, &str) {
    match line.as_bytes().first() {
        Some(b'#') => (rgb(255, 200, 90), BACK, &line[1..]),
        Some(b'>') => (rgb(255, 255, 255), PICKED, &line[1..]),
        Some(b'~') => (rgb(140, 146, 160), BACK, &line[1..]),
        _ => (rgb(222, 226, 234), BACK, line),
    }
}

/// Shows `text`, or hides the panel for an empty one.
pub fn show(text: &str) {
    static START: Once = Once::new();
    {
        let mut t = TEXT.lock().unwrap_or_else(|e| e.into_inner());
        if *t == text {
            return;
        }
        text.clone_into(&mut t);
    }
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("mod-panel".into()).spawn(run);
    });
    let w = WINDOW.load(Ordering::Acquire);
    if w != 0 {
        // SAFETY: our own window, which lives as long as the process.
        unsafe { PostMessageW(w as HWND, CHANGED, 0, 0) };
    }
}

fn run() {
    let class: Vec<u16> = "mod-host-panel\0".encode_utf16().collect();
    // SAFETY: a window of our own on this thread, with its message loop.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let c = WNDCLASSW { lpfnWndProc: Some(message), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&c);
        let w = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            module,
            std::ptr::null(),
        );
        if w.is_null() {
            return crate::log::line("the panel's window could not be made: mods show no menu");
        }
        SetLayeredWindowAttributes(w, 0, 225, LWA_ALPHA);
        WINDOW.store(w as usize, Ordering::Release);
        // For the text set before the window was there, and to follow the game's window.
        PostMessageW(w, CHANGED, 0, 0);
        SetTimer(w, 1, 250, None);
        let mut m = std::mem::zeroed();
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}

unsafe extern "system" fn message(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // SAFETY: called by Windows for our own window.
    unsafe {
        match m {
            CHANGED => {
                follow(w);
                InvalidateRect(w, std::ptr::null(), 0);
                0
            }
            WM_TIMER => {
                follow(w);
                0
            }
            WM_PAINT => {
                paint(w);
                0
            }
            // Asked to close from outside (`taskkill`): that is meant for the game.
            WM_CLOSE => {
                EnumWindows(Some(close_others), w as LPARAM);
                0
            }
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            _ => DefWindowProcW(w, m, a, b),
        }
    }
}

/// Passes a close request on to this process's other windows on screen.
unsafe extern "system" fn close_others(w: HWND, panel: LPARAM) -> i32 {
    let mut owner = 0;
    // SAFETY: plain calls on a window Windows names.
    unsafe {
        GetWindowThreadProcessId(w, &mut owner);
        if w as LPARAM != panel && owner == GetCurrentProcessId() && IsWindowVisible(w) != 0 {
            PostMessageW(w, WM_CLOSE, 0, 0);
        }
    }
    1
}

unsafe fn font() -> (HFONT, i32, i32) {
    // SAFETY: plain calls; the font is made once and kept.
    unsafe {
        static FONT: std::sync::OnceLock<(usize, i32, i32)> = std::sync::OnceLock::new();
        let f = *FONT.get_or_init(|| {
            // Sized by the screen: 14 px at 1080 lines.
            let px = (GetSystemMetrics(SM_CYSCREEN) / 75).clamp(12, 40);
            let face: Vec<u16> = "Consolas\0".encode_utf16().collect();
            let f = CreateFontW(-px, 0, 0, 0, 400, 0, 0, 0, u32::from(DEFAULT_CHARSET), 0, 0, u32::from(CLEARTYPE_QUALITY), 0, face.as_ptr());
            let dc = GetDC(std::ptr::null_mut());
            let was = SelectObject(dc, f);
            let mut t: TEXTMETRICW = std::mem::zeroed();
            GetTextMetricsW(dc, &mut t);
            SelectObject(dc, was);
            ReleaseDC(std::ptr::null_mut(), dc);
            (f as usize, t.tmAveCharWidth.max(1), t.tmHeight.max(1) + 4)
        });
        (f.0 as HFONT, f.1, f.2)
    }
}

/// Puts the panel at the game's window, or hides it.
unsafe fn follow(w: HWND) {
    // SAFETY: plain window calls on our own window and the one in front.
    unsafe {
        let front = GetForegroundWindow();
        let mut owner = 0;
        GetWindowThreadProcessId(front, &mut owner);
        let (columns, rows) = {
            let t = TEXT.lock().unwrap_or_else(|e| e.into_inner());
            (t.lines().map(|l| style(l).2.chars().count()).max().unwrap_or(0) as i32, t.lines().count() as i32)
        };
        if rows == 0 || owner != GetCurrentProcessId() {
            if IsWindowVisible(w) != 0 {
                ShowWindow(w, SW_HIDE);
            }
            return;
        }
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(front, &mut r);
        let mut corner = POINT { x: r.right, y: 0 };
        ClientToScreen(front, &mut corner);
        let (_, cw, ch) = font();
        let (width, height) = ((columns + 2) * cw, rows * ch + 8);
        let (x, y) = (corner.x - width - MARGIN, corner.y + MARGIN);
        let mut now: RECT = std::mem::zeroed();
        GetWindowRect(w, &mut now);
        if IsWindowVisible(w) == 0 || (now.left, now.top, now.right - now.left, now.bottom - now.top) != (x, y, width, height) {
            SetWindowPos(w, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
}

unsafe fn paint(w: HWND) {
    // SAFETY: the usual paint calls; everything made here is given back.
    unsafe {
        let mut p: PAINTSTRUCT = std::mem::zeroed();
        let screen = BeginPaint(w, &mut p);
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(w, &mut r);
        // Drawn aside first, so it does not flicker.
        let dc = CreateCompatibleDC(screen);
        let sheet = CreateCompatibleBitmap(screen, r.right.max(1), r.bottom.max(1));
        let old_sheet = SelectObject(dc, sheet);
        let (font, cw, ch) = font();
        let old_font = SelectObject(dc, font);
        SetBkColor(dc, BACK);
        ExtTextOutW(dc, 0, 0, ETO_OPAQUE, &r, std::ptr::null(), 0, std::ptr::null());
        let text = TEXT.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for (i, line) in text.lines().enumerate() {
            let (ink, back, line) = style(line);
            let y = 4 + i as i32 * ch;
            let row = RECT { left: 0, top: y, right: r.right, bottom: y + ch };
            let line: Vec<u16> = line.encode_utf16().collect();
            SetTextColor(dc, ink);
            SetBkColor(dc, back);
            ExtTextOutW(dc, cw, y + 2, ETO_OPAQUE | ETO_CLIPPED, &row, line.as_ptr(), line.len() as u32, std::ptr::null());
        }
        BitBlt(screen, 0, 0, r.right, r.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old_font);
        SelectObject(dc, old_sheet);
        DeleteObject(sheet);
        DeleteDC(dc);
        EndPaint(w, &p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_drawn_by_its_first_character() {
        assert_eq!(style("#Title").2, "Title");
        assert_eq!((style(">Row").1, style(">Row").2), (PICKED, "Row"));
        assert_eq!(style("~dim").2, "dim");
        assert_eq!(style(" plain").2, " plain");
        assert_eq!(style("").2, "");
    }

    /// A close request from outside may land on the panel: the game's window
    /// gets it, and the panel stays.
    #[test]
    fn a_close_request_goes_to_the_games_window() {
        static CLOSED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn game(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
            if m == WM_CLOSE {
                CLOSED.fetch_add(1, Ordering::Relaxed);
                return 0;
            }
            // SAFETY: our own window.
            unsafe { DefWindowProcW(w, m, a, b) }
        }
        let class: Vec<u16> = "test-game\0".encode_utf16().collect();
        // SAFETY: windows of this test.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let c = WNDCLASSW { lpfnWndProc: Some(game), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&c);
            let none = std::ptr::null_mut();
            let style = WS_POPUP | WS_VISIBLE;
            assert!(!CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), style, 0, 0, 1, 1, none, none, module, std::ptr::null()).is_null());
            show("#a menu");
            let start = std::time::Instant::now();
            while CLOSED.load(Ordering::Relaxed) == 0 && start.elapsed().as_secs() < 5 {
                let panel = WINDOW.load(Ordering::Acquire);
                if panel != 0 {
                    PostMessageW(panel as HWND, WM_CLOSE, 0, 0);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                let mut m = std::mem::zeroed();
                while PeekMessageW(&mut m, none, 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
            assert!(CLOSED.load(Ordering::Relaxed) > 0);
            assert!(IsWindow(WINDOW.load(Ordering::Acquire) as HWND) != 0);
        }
    }
}
