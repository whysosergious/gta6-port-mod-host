//! The controller library this DLL stands in for: every call goes to the
//! real one. That is `xinput1_4_next.dll` beside vodka.exe if there is one
//! (another mod under the same name, renamed), else Windows' own.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

/// What the calls answer when there is no real library.
const NOT_CONNECTED: u32 = 1167;

fn load(path: &std::path::Path) -> usize {
    // SAFETY: a NUL-terminated wide path.
    unsafe { LoadLibraryW(crate::wide(path).as_ptr()) as usize }
}

/// The real library, opened at the first call (never while Windows loads us).
fn real() -> usize {
    static REAL: OnceLock<usize> = OnceLock::new();
    *REAL.get_or_init(|| {
        if let Some(next) = crate::folder().map(|d| d.join("xinput1_4_next.dll")).filter(|p| p.is_file()) {
            let m = load(&next);
            crate::log::line(&format!("controller calls go to {} ({})", next.display(), if m == 0 { "could not load it" } else { "loaded" }));
            if m != 0 {
                return m;
            }
        }
        let mut dir = [0u16; 260];
        // SAFETY: our buffer and its length.
        let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
        load(&std::path::Path::new(&String::from_utf16_lossy(&dir[..n.min(260)])).join("xinput1_4.dll"))
    })
}

/// The real function of this ordinal, 0 for none.
fn function(ordinal: usize) -> usize {
    match real() {
        0 => 0,
        // SAFETY: a loaded module; a low "pointer" is an ordinal.
        m => unsafe { GetProcAddress(m as _, ordinal as *const u8) }.map_or(0, |f| f as usize),
    }
}

macro_rules! pass {
    ($($name:ident = $ordinal:literal ($($arg:ident: $ty:ty),*);)*) => {$(
        #[unsafe(no_mangle)]
        extern "system" fn $name($($arg: $ty),*) -> u32 {
            static F: OnceLock<usize> = OnceLock::new();
            match *F.get_or_init(|| function($ordinal)) {
                0 => NOT_CONNECTED,
                f => {
                    // SAFETY: the real function of this ordinal, which has this signature.
                    let f: extern "system" fn($($ty),*) -> u32 = unsafe { std::mem::transmute(f) };
                    f($($arg),*)
                }
            }
        }
    )*};
}

pass! {
    host_get_state = 2 (user: u32, state: *mut c_void);
    host_set_state = 3 (user: u32, vibration: *mut c_void);
    host_get_capabilities = 4 (user: u32, flags: u32, out: *mut c_void);
    host_enable = 5 (on: i32);
    host_battery = 7 (user: u32, kind: u8, out: *mut c_void);
    host_keystroke = 8 (user: u32, reserved: u32, out: *mut c_void);
    host_audio_ids = 10 (user: u32, render: *mut u16, render_n: *mut u32, capture: *mut u16, capture_n: *mut u32);
    host_100 = 100 (user: u32, state: *mut c_void);
    host_101 = 101 (user: u32, flags: u32, out: *mut c_void);
    host_102 = 102 (user: u32);
    host_103 = 103 (user: u32);
    host_104 = 104 (user: u32, out: *mut c_void);
    host_108 = 108 (one: u32, user: u32, flags: u32, out: *mut c_void);
}
