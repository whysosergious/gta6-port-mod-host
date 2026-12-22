//! The interface between the mod host and mod DLLs.
//!
//! The host loads the DLLs in `<vodka.exe folder>\middleware\` after vodka's
//! own hooks are placed and before the game's first instruction, and calls
//! each one's export:
//!
//! ```text
//! #[no_mangle] extern "C" fn larp_middleware_init(api: *const Api) -> i32  // 0 = keep me
//! ```
//!
//! `api` and everything it points to live for the whole run. Check
//! `api.version` (>= the version you need) and `api.size` before reading
//! fields added after version 1: fields are only ever appended.
//!
//! Costs nothing when unused: no DLLs, no calls. Hooks run as native code;
//! frame callbacks are called from a fixed list without locks.
#![no_std]

/// The interface version this file describes.
pub const VERSION: u32 = 3;

/// Name of the export vodka calls.
pub const INIT_EXPORT: &str = "larp_middleware_init";

/// Results of the hook functions.
pub const OK: i32 = 0;
/// The bytes at the address are not the ones the caller expected.
pub const ERR_OTHER_CODE: i32 = 1;
/// The patch could not be placed (length, reach, protection).
pub const ERR_PLACE: i32 = 2;
/// Asked after init returned: hooks and frame callbacks are only taken
/// during `larp_middleware_init`, before the game runs.
pub const ERR_TOO_LATE: i32 = 3;

/// Log levels for [`Api::log`].
pub const LOG_INFO: u32 = 0;
pub const LOG_WARN: u32 = 1;
pub const LOG_DEBUG: u32 = 2;

/// Called once a frame on the game's thread: the last presented frame's
/// interval in microseconds and its draw count (0 before two presents).
pub type FrameFn = extern "C" fn(frame_us: u32, draws: u32);

/// Called from the input poll for every keyboard key held (`vk` a Windows
/// virtual key), `pressed` 1 on the first poll it is held. Return non-zero
/// to hide the key from the game. Keep it short; it is not the game thread.
pub type KeyFn = extern "C" fn(vk: u32, pressed: i32) -> i32;

#[repr(C)]
pub struct Api {
    /// [`VERSION`] of the vodka that loaded you.
    pub version: u32,
    /// `size_of::<Api>()` on vodka's side.
    pub size: u32,
    /// The game image: load address and size.
    pub image_base: usize,
    pub image_size: usize,
    /// The game build's BLAKE3 hash, lowercase hex, not NUL-terminated.
    pub image_hash: *const u8,
    pub image_hash_len: usize,
    /// Writes a line to the launcher log, tagged with your DLL's name.
    pub log: extern "C" fn(level: u32, text: *const u8, len: usize),
    /// Detours the function at `target`: from now on calls to it run `hook`;
    /// `*original` receives the address that runs the original. The first
    /// instructions are decoded inside `[target, end)` (`end` 0: target+256)
    /// and must not be branched into. Init only.
    pub hook: extern "C" fn(target: usize, end: usize, hook: usize, original: *mut usize) -> i32,
    /// Writes `len` bytes `new` at `target` if `old` is what is there. Init only.
    pub patch: extern "C" fn(target: usize, old: *const u8, new: *const u8, len: usize) -> i32,
    /// Retargets the 5-byte `call rel32` at `site` (whose bytes must be `old`)
    /// to `hook`. Init only.
    pub call_site: extern "C" fn(site: usize, old: *const [u8; 5], hook: usize) -> i32,
    /// Adds a per-frame callback. Init only.
    pub on_frame: extern "C" fn(f: FrameFn) -> i32,
    /// Looks up something vodka knows, by name: its address, or 0 when the
    /// name is unknown. New names come without a new version; see
    /// `QUERY_NAMES` on vodka's side for the list.
    pub query: extern "C" fn(name: *const u8, len: usize) -> usize,
    // Version 2.
    /// Adds a key callback ([`KeyFn`]). Init only.
    pub on_key: extern "C" fn(f: KeyFn) -> i32,
    /// Shows `len` bytes of UTF-8 text as a panel in the top right corner
    /// from the next present on; `len` 0 hides it. One row a line; a line
    /// starting with `#` is a title row, `>` the selected row, `~` dim text.
    /// Any thread, any time; only call it when the text changes.
    pub panel: extern "C" fn(text: *const u8, len: usize),
    // Version 3.
    /// A game setting by its key (the F10 table, e.g. `lod_scale`,
    /// `particle_quality`): with `value` non-null, first sets it to that choice
    /// (text, number or `default`) as the F10 menu would (live where the
    /// game allows, saved to settings.ini). Writes `current|choice|...` into
    /// `out` (cut at `out_len`) and returns its full length; 0 = unknown key,
    /// settings not loaded yet, or not a choice. Not on the game thread
    /// holding the settings lock: call it from a frame or key callback.
    pub setting: extern "C" fn(key: *const u8, key_len: usize, value: *const u8, value_len: usize, out: *mut u8, out_len: usize) -> usize,
}

impl Api {
    /// The game build's hash as text.
    pub fn hash(&self) -> &str {
        // SAFETY: vodka hands out a live ASCII string of this length.
        unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(self.image_hash, self.image_hash_len)) }
    }
    /// [`Api::log`] for a `&str`.
    pub fn info(&self, text: &str) {
        (self.log)(LOG_INFO, text.as_ptr(), text.len());
    }
    /// [`Api::panel`] for a `&str` (empty hides). Needs version 2.
    pub fn show_panel(&self, text: &str) {
        if self.version >= 2 {
            (self.panel)(text.as_ptr(), text.len());
        }
    }
    /// [`Api::query`] for a `&str`.
    pub fn find(&self, name: &str) -> usize {
        (self.query)(name.as_ptr(), name.len())
    }
}

// SAFETY: every field is read-only after vodka fills it in, and the one
// pointer points at a string that lives for the whole run.
unsafe impl Send for Api {}
// SAFETY: as above.
unsafe impl Sync for Api {}
