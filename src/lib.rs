//! The mod host: `xinput1_4.dll` beside vodka.exe. vodka uses that library
//! for controllers and Windows looks beside the exe first, so an unmodified
//! vodka loads us at its start. We pass the controller calls on
//! ([`xinput`]), wait for the moment before the game runs ([`start`]) and
//! then load `middleware\*.dll` and give them the interface of
//! `larp_middleware_api` ([`host`]).

mod code;
mod host;
mod log;
mod panel;
mod start;
mod xinput;

use std::os::windows::ffi::OsStrExt;

fn wide(path: &std::path::Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// vodka.exe's folder.
fn folder() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_owned())
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(_: usize, reason: u32, _: usize) -> i32 {
    const PROCESS_ATTACH: u32 = 1;
    // Nothing but memory writes here: Windows is still loading us. Without
    // the watch the controllers still work and no mods load.
    if reason == PROCESS_ATTACH {
        start::watch();
    }
    1
}
