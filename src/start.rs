//! The moment to load the mods: vodka has mapped the game and placed its own
//! hooks, and no instruction of the game has run. vodka's last step is a
//! thread it names `title-main`; a thread gives itself its name before it
//! does anything else. vodka looks the naming function up through
//! `GetProcAddress`, so we stand in for that one import of vodka.exe and
//! hand out our own naming function. No code of vodka's is changed.

use std::ffi::{CStr, c_void};
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

type Lookup = unsafe extern "system" fn(*mut c_void, *const u8) -> usize;
type Name = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;

static LOOKUP: AtomicUsize = AtomicUsize::new(0);
static NAME: AtomicUsize = AtomicUsize::new(0);

unsafe fn read<T: Copy>(at: usize) -> T {
    // SAFETY: the caller's.
    unsafe { (at as *const T).read_unaligned() }
}

/// The import slot of `wanted` in the module at `base`.
///
/// # Safety
/// `base` is a module Windows loaded.
unsafe fn slot(base: usize, wanted: &CStr) -> Option<usize> {
    // SAFETY: the headers and import tables of a loaded module.
    unsafe {
        let pe = base + read::<u32>(base + 0x3C) as usize;
        let table = read::<u32>(pe + 24 + 112 + 8) as usize;
        if table == 0 {
            return None;
        }
        let mut entry = base + table;
        while read::<u32>(entry + 12) != 0 {
            let names = base + read::<u32>(entry) as usize;
            let slots = base + read::<u32>(entry + 16) as usize;
            if read::<u32>(entry) != 0 {
                for i in 0.. {
                    let name = read::<u64>(names + i * 8);
                    if name == 0 {
                        break;
                    }
                    if name >> 63 == 0 && CStr::from_ptr((base + name as usize + 2) as *const _) == wanted {
                        return Some(slots + i * 8);
                    }
                }
            }
            entry += 20;
        }
        None
    }
}

/// Called while Windows loads us: only memory of vodka.exe is touched.
pub fn watch() -> bool {
    // SAFETY: vodka.exe's own module, whose imports Windows has already
    // bound; its code does not run yet.
    unsafe {
        let base = GetModuleHandleW(std::ptr::null()) as usize;
        let Some(slot) = slot(base, c"GetProcAddress") else { return false };
        let mut old = 0;
        if VirtualProtect(slot as *const _, 8, PAGE_READWRITE, &mut old) == 0 {
            return false;
        }
        LOOKUP.store(read(slot), Relaxed);
        (slot as *mut usize).write_volatile(lookup as Lookup as usize);
        VirtualProtect(slot as *const _, 8, old, &mut old);
    }
    true
}

unsafe extern "system" fn lookup(module: *mut c_void, name: *const u8) -> usize {
    // SAFETY: the function that was in the slot, with vodka's arguments.
    let found = unsafe { std::mem::transmute::<usize, Lookup>(LOOKUP.load(Relaxed))(module, name) };
    // A low "pointer" is an ordinal.
    // SAFETY: else a NUL-terminated name.
    if found != 0 && name as usize >> 16 != 0 && unsafe { CStr::from_ptr(name.cast()) } == c"SetThreadDescription" {
        NAME.store(found, Relaxed);
        return name_thread as Name as usize;
    }
    found
}

fn is_title_main(name: *const u16) -> bool {
    // SAFETY: a NUL-terminated name; read no further than the first difference.
    !name.is_null() && "title-main\0".encode_utf16().enumerate().all(|(i, c)| unsafe { *name.add(i) } == c)
}

unsafe extern "system" fn name_thread(thread: *mut c_void, name: *const u16) -> i32 {
    static ONCE: Once = Once::new();
    if is_title_main(name) {
        ONCE.call_once(crate::host::load);
    }
    // SAFETY: the real function, set before this one was handed out.
    unsafe { std::mem::transmute::<usize, Name>(NAME.load(Relaxed))(thread, name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_games_main_thread_counts() {
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        assert!(is_title_main(w("title-main").as_ptr()));
        for other in ["", "title", "title-main-2", "gpu"] {
            assert!(!is_title_main(w(other).as_ptr()), "{other}");
        }
        assert!(!is_title_main(std::ptr::null()));
    }

    #[test]
    fn an_import_is_found_by_name() {
        // SAFETY: this test program.
        unsafe {
            let base = GetModuleHandleW(std::ptr::null()) as usize;
            assert!(slot(base, c"GetProcAddress").is_some_and(|s| read::<usize>(s) != 0));
            assert!(slot(base, c"NoSuchFunction").is_none());
        }
    }
}
