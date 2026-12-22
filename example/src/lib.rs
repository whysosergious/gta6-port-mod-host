//! The smallest mod. Build: `cargo build -p example-mod --release`, copy
//! `example_mod.dll` into `<vodka.exe folder>\middleware\`.
//!
//! Shows the three things middleware does: check the game build, take a
//! per-frame callback, and (commented) hook a game function.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use larp_middleware_api::{Api, OK};

static API: OnceLock<&'static Api> = OnceLock::new();
static FRAMES: AtomicU32 = AtomicU32::new(0);
static US: AtomicU64 = AtomicU64::new(0);
static DRAWS: AtomicU64 = AtomicU64::new(0);

/// Called once a frame on the game's thread: keep it short.
extern "C" fn frame(frame_us: u32, draws: u32) {
    if frame_us == 0 {
        return;
    }
    let n = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
    let us = US.fetch_add(u64::from(frame_us), Ordering::Relaxed) + u64::from(frame_us);
    let d = DRAWS.fetch_add(u64::from(draws), Ordering::Relaxed) + u64::from(draws);
    if us >= 10_000_000 {
        if let Some(api) = API.get() {
            api.info(&format!(
                "example: {:.1} fps, {} draws a frame over the last {:.0} s",
                f64::from(n) * 1e6 / us as f64,
                d / u64::from(n),
                us as f64 / 1e6
            ));
        }
        FRAMES.store(0, Ordering::Relaxed);
        US.store(0, Ordering::Relaxed);
        DRAWS.store(0, Ordering::Relaxed);
    }
}

// A hook looks like this (the address is the game's base plus the
// function's offset in the exe):
//
// static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
// extern "system" fn my_hook(a: usize) -> usize {
//     let original: extern "system" fn(usize) -> usize =
//         unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
//     original(a) // call through, before or after our own code
// }
// (api.hook)(api.image_base + 0x1234560, 0, my_hook as usize, ORIGINAL.as_ptr());

#[unsafe(no_mangle)]
pub extern "C" fn larp_middleware_init(api: *const Api) -> i32 {
    // SAFETY: vodka passes a table that lives for the whole run.
    let Some(api) = (unsafe { api.as_ref() }) else { return 1 };
    let _ = API.set(api);
    api.info(&format!(
        "example: loaded, interface {} , game {} at {:#x} ({} MB)",
        api.version,
        api.hash(),
        api.image_base,
        api.image_size >> 20
    ));
    if (api.on_frame)(frame) != OK {
        api.info("example: no frame callback");
    }
    0
}
