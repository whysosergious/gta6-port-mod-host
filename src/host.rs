//! The interface of `larp_middleware_api`, given to the mods by this DLL.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use larp_middleware_api::{self as mw, Api, FrameFn, KeyFn};
use crate::code::{self, Error};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// A build of the game we know.
struct Game {
    label: &'static str,
    /// Its link time and size, from its headers.
    stamp: u32,
    size: u32,
    /// BLAKE3 of the exe, as vodka gives it to the mods.
    hash: &'static str,
    /// A function its main loop calls once a frame
    /// (`frame_settings_mgr_needs_update`, `larp_game::hooks`).
    each_frame: usize,
}

const GAMES: &[Game] = &[Game {
    label: "Series X 1.0.2.1",
    stamp: 0x6af7_83d4,
    size: 0x0b06_d000,
    hash: "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93",
    each_frame: 0x4F_6C90,
}];

/// True only while the mods' init runs.
static OPEN: AtomicBool = AtomicBool::new(false);
static PENDING: Mutex<(Vec<FrameFn>, Vec<KeyFn>)> = Mutex::new((Vec::new(), Vec::new()));
static FRAME: OnceLock<Box<[FrameFn]>> = OnceLock::new();
static EACH_FRAME: AtomicUsize = AtomicUsize::new(0);
static LAST_US: AtomicU32 = AtomicU32::new(0);
/// Not known here: stays 0.
static LAST_DRAWS: AtomicU32 = AtomicU32::new(0);
static API: OnceLock<Api> = OnceLock::new();

/// # Safety
/// `len` readable bytes at `p`, or null.
unsafe fn text<'a>(p: *const u8, len: usize) -> std::borrow::Cow<'a, str> {
    if p.is_null() {
        return "".into();
    }
    // SAFETY: the caller's.
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(p, len) })
}

extern "C" fn log(level: u32, p: *const u8, len: usize) {
    // SAFETY: the mod's own string.
    let s = unsafe { text(p, len) };
    match level {
        mw::LOG_DEBUG => {}
        mw::LOG_WARN => crate::log::line(&format!("warning: {s}")),
        _ => crate::log::line(&s),
    }
}

fn answer(r: Result<(), Error>) -> i32 {
    match r {
        Ok(()) => mw::OK,
        Err(Error::OtherCode) => mw::ERR_OTHER_CODE,
        Err(Error::Place) => mw::ERR_PLACE,
    }
}

extern "C" fn hook(target: usize, _end: usize, hook: usize, original: *mut usize) -> i32 {
    if !OPEN.load(Acquire) {
        return mw::ERR_TOO_LATE;
    }
    if original.is_null() || hook == 0 {
        return mw::ERR_PLACE;
    }
    // SAFETY: the mod's `*mut usize`, which lives as long as the mod.
    let original = unsafe { AtomicUsize::from_ptr(original) };
    // SAFETY: the mod promises that `target` is a function of the game, and
    // none of the game's code runs yet.
    answer(unsafe { code::hook(target, hook, original) })
}

extern "C" fn patch(target: usize, old: *const u8, new: *const u8, len: usize) -> i32 {
    if !OPEN.load(Acquire) {
        return mw::ERR_TOO_LATE;
    }
    if old.is_null() || new.is_null() {
        return mw::ERR_PLACE;
    }
    // SAFETY: the mod's two buffers; the game's bytes are checked first.
    answer(unsafe { code::patch(target, std::slice::from_raw_parts(old, len), std::slice::from_raw_parts(new, len)) })
}

extern "C" fn call_site(site: usize, old: *const [u8; 5], hook: usize) -> i32 {
    if !OPEN.load(Acquire) {
        return mw::ERR_TOO_LATE;
    }
    if old.is_null() {
        return mw::ERR_PLACE;
    }
    // SAFETY: the mod's five bytes, checked against the game's first.
    answer(unsafe { code::call_site(site, &*old, hook) })
}

extern "C" fn on_frame(f: FrameFn) -> i32 {
    if !OPEN.load(Acquire) {
        return mw::ERR_TOO_LATE;
    }
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).0.push(f);
    mw::OK
}

extern "C" fn on_key(f: KeyFn) -> i32 {
    if !OPEN.load(Acquire) {
        return mw::ERR_TOO_LATE;
    }
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).1.push(f);
    mw::OK
}

extern "C" fn panel(p: *const u8, len: usize) {
    // SAFETY: the mod's own string.
    crate::panel::show(&unsafe { text(p, len) });
}

/// The F10 table is vodka's: every key is unknown here.
extern "C" fn setting(_: *const u8, _: usize, _: *const u8, _: usize, _: *mut u8, _: usize) -> usize {
    0
}

extern "C" fn query(name: *const u8, len: usize) -> usize {
    // SAFETY: the mod's own string.
    match &*unsafe { text(name, len) } {
        "frame.last_us" => LAST_US.as_ptr() as usize,
        "frame.last_draws" => LAST_DRAWS.as_ptr() as usize,
        "image.base" => API.get().map_or(0, |a| a.image_base),
        _ => 0,
    }
}

/// In place of the game's once-a-frame function; it answers as before.
extern "system" fn each_frame(manager: usize) -> usize {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let now = Instant::now();
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(now);
    let us = last.map_or(0, |l| now.duration_since(l).as_micros().min(u128::from(u32::MAX)) as u32);
    LAST_US.store(us, Relaxed);
    for f in FRAME.get().into_iter().flatten() {
        f(us, 0);
    }
    // SAFETY: what was at the function before us, with its own signature.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(EACH_FRAME.load(Relaxed))(manager) }
}

/// Calls the mods with the keys held, 60 times a second while the game has
/// the keyboard. A key cannot be hidden from the game here.
fn watch_keys(list: Vec<KeyFn>) {
    let mut before = [false; 256];
    loop {
        std::thread::sleep(std::time::Duration::from_millis(16));
        let mut owner = 0;
        // SAFETY: plain queries.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut owner) };
        // SAFETY: as above.
        let ours = owner == unsafe { GetCurrentProcessId() };
        for vk in 8..=254u8 {
            // SAFETY: as above.
            let held = ours && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
            let was = std::mem::replace(&mut before[usize::from(vk)], held);
            if held {
                for f in &list {
                    f(u32::from(vk), i32::from(!was));
                }
            }
        }
    }
}

/// The game among the modules of this process: its base and which it is.
fn game() -> Option<(usize, &'static Game)> {
    let mut modules = [std::ptr::null_mut(); 1024];
    let mut bytes = 0;
    // SAFETY: our buffer and its size.
    if unsafe { K32EnumProcessModules(GetCurrentProcess(), modules.as_mut_ptr(), size_of_val(&modules) as u32, &mut bytes) } == 0 {
        return None;
    }
    let count = (bytes as usize / size_of::<usize>()).min(modules.len());
    modules[..count].iter().find_map(|&m| {
        let base = m as usize;
        // SAFETY: the headers of a loaded module.
        let (stamp, size) = unsafe {
            let pe = base + (base as *const u32).byte_add(0x3C).read() as usize;
            ((pe as *const u32).byte_add(8).read_unaligned(), (pe as *const u32).byte_add(24 + 56).read_unaligned())
        };
        if size > 100 << 20 {
            crate::log::line(&format!("a large module at {base:#x}: stamp {stamp:#x}, size {size:#x}"));
        }
        GAMES.iter().find(|g| g.stamp == stamp && g.size == size).map(|g| (base, g))
    })
}

/// Whether this vodka.exe loads the mods itself: it has the loader (it names
/// the mods' export) and is told to use it.
fn built_in() -> bool {
    if !std::env::var("LARP_MIDDLEWARE").is_ok_and(|v| !matches!(v.trim(), "" | "0")) {
        return false;
    }
    std::env::current_exe().and_then(std::fs::read).is_ok_and(|b| {
        let name = mw::INIT_EXPORT.as_bytes();
        b.windows(name.len()).any(|w| w == name)
    })
}

/// On the game's main thread, before its first instruction.
pub fn load() {
    let Some(folder) = crate::folder().map(|d| d.join("middleware")) else { return };
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dll")))
        .collect();
    if files.is_empty() {
        return;
    }
    files.sort();
    crate::log::open(&folder);
    if built_in() {
        return crate::log::line("this vodka.exe loads the mods itself; the host stays idle");
    }
    let Some((base, game)) = game() else {
        return crate::log::line("not a version of the game the host knows: no mods loaded");
    };
    crate::log::line(&format!("game {} at {base:#x}, {} mods", game.label, files.len()));
    let api = API.get_or_init(|| Api {
        version: mw::VERSION,
        size: size_of::<Api>() as u32,
        image_base: base,
        image_size: game.size as usize,
        image_hash: game.hash.as_ptr(),
        image_hash_len: game.hash.len(),
        log,
        hook,
        patch,
        call_site,
        on_frame,
        query,
        on_key,
        panel,
        setting,
    });
    OPEN.store(true, Release);
    for path in files {
        // SAFETY: a NUL-terminated path; then the documented export.
        let init = unsafe {
            let module = LoadLibraryW(crate::wide(&path).as_ptr());
            if module.is_null() {
                crate::log::line(&format!("could not load {}: {}", path.display(), std::io::Error::last_os_error()));
                continue;
            }
            GetProcAddress(module, c"larp_middleware_init".as_ptr().cast())
        };
        let Some(init) = init else {
            crate::log::line(&format!("{} is not a mod for this host", path.display()));
            continue;
        };
        // SAFETY: the documented signature.
        let init: extern "C" fn(*const Api) -> i32 = unsafe { std::mem::transmute(init) };
        crate::log::line(&format!("{} loaded, answered {}", path.display(), init(api)));
    }
    let (frames, keys) = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    if !frames.is_empty() {
        let _ = FRAME.set(frames.into_boxed_slice());
        let r = hook(base + game.each_frame, 0, each_frame as *const () as usize, EACH_FRAME.as_ptr());
        if r != mw::OK {
            crate::log::line(&format!("the frame call could not be placed ({r}): mods that need it do nothing"));
        }
    }
    OPEN.store(false, Release);
    if !keys.is_empty() {
        let _ = std::thread::Builder::new().name("mod-keys".into()).spawn(move || watch_keys(keys));
    }
}
