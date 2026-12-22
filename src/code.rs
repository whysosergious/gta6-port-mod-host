//! Changes to the game's code, made before it runs. MinHook does the hooks;
//! patches and redirected calls are a checked write.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

unsafe extern "system" {
    fn MH_Initialize() -> i32;
    fn MH_CreateHook(target: *mut c_void, detour: *mut c_void, original: *mut *mut c_void) -> i32;
    fn MH_EnableHook(target: *mut c_void) -> i32;
}
const MH_OK: i32 = 0;
const MH_ERROR_ALREADY_INITIALIZED: i32 = 1;
const MH_ERROR_UNSUPPORTED_FUNCTION: i32 = 8;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Not the code that was expected there.
    OtherCode,
    /// No room near it, or not writable.
    Place,
}

/// Overwrites `new.len()` bytes at `at` and puts the protection back.
///
/// # Safety
/// Mapped memory that no thread is executing.
unsafe fn write(at: usize, new: &[u8]) -> Result<(), Error> {
    let mut before = 0;
    // SAFETY: the caller's.
    unsafe {
        if VirtualProtect(at as _, new.len(), PAGE_EXECUTE_READWRITE, &mut before) == 0 {
            return Err(Error::Place);
        }
        (at as *mut u8).copy_from_nonoverlapping(new.as_ptr(), new.len());
        VirtualProtect(at as _, new.len(), before, &mut before);
        FlushInstructionCache(GetCurrentProcess(), at as _, new.len());
    }
    Ok(())
}

/// The first free 64 KiB block above `from`, as a page of our own.
fn block_above(from: usize) -> Option<usize> {
    const STEP: usize = 1 << 16;
    let limit = from + (1 << 30);
    let mut at = from.next_multiple_of(STEP);
    while at < limit {
        // SAFETY: plain queries; the allocation is at an address said to be free.
        unsafe {
            let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            if VirtualQuery(at as _, &mut m, size_of_val(&m)) == 0 {
                return None;
            }
            if m.State == MEM_FREE {
                let p = VirtualAlloc(at as _, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE);
                if !p.is_null() {
                    return Some(p as usize);
                }
                at += STEP;
            } else {
                at = (m.BaseAddress as usize + m.RegionSize).next_multiple_of(STEP);
            }
        }
    }
    None
}

/// An address that a call or jump at `site` can reach and that goes on to
/// `hook`, which may be anywhere: `mov rax, hook; jmp rax`. (rax holds
/// nothing at the start of a function.)
fn bridge(site: usize, hook: usize) -> Result<usize, Error> {
    /// The block in use and how much of it is taken.
    static BLOCK: Mutex<(usize, usize)> = Mutex::new((0, 0));
    let mut b = BLOCK.lock().unwrap_or_else(|e| e.into_inner());
    if b.0 == 0 || b.0.abs_diff(site) > 1 << 30 || b.1 + 16 > 4096 {
        *b = (block_above(site).ok_or(Error::Place)?, 0);
    }
    let at = b.0 + b.1;
    b.1 += 16;
    let mut code = [0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xE0];
    code[2..10].copy_from_slice(&(hook as u64).to_le_bytes());
    // SAFETY: a free place in our own block.
    unsafe { write(at, &code)? };
    Ok(at)
}

/// Points the five-byte call or jump at `site` to `hook`.
///
/// # Safety
/// `site` is such an instruction, which no thread is executing.
unsafe fn aim(site: usize, hook: usize) -> Result<(), Error> {
    let to = bridge(site, hook)? as i64 - (site as i64 + 5);
    let to = i32::try_from(to).map_err(|_| Error::Place)?;
    // SAFETY: the four bytes after the opcode.
    unsafe { write(site + 1, &to.to_le_bytes()) }
}

/// Puts `hook` before the function at `target`; `original` gets what to call
/// for the function as it was. A function that starts with a jump was hooked
/// by vodka or another mod: ours then runs before theirs, and `original` is
/// theirs.
///
/// # Safety
/// `target` is a function in mapped code that no thread is running and whose
/// first five bytes nothing branches into; `hook` has its signature and
/// lives as long as the process.
pub unsafe fn hook(target: usize, hook: usize, original: &AtomicUsize) -> Result<(), Error> {
    // SAFETY: the caller's, throughout.
    unsafe {
        if *(target as *const u8) == 0xE9 {
            let step = (target as *const i32).byte_add(1).read_unaligned();
            original.store((target + 5).wrapping_add_signed(step as isize), Ordering::Release);
            return aim(target, hook);
        }
        if !matches!(MH_Initialize(), MH_OK | MH_ERROR_ALREADY_INITIALIZED) {
            return Err(Error::Place);
        }
        let mut before = std::ptr::null_mut();
        match MH_CreateHook(target as _, hook as _, &mut before) {
            MH_OK => {}
            MH_ERROR_UNSUPPORTED_FUNCTION => return Err(Error::OtherCode),
            _ => return Err(Error::Place),
        }
        original.store(before as usize, Ordering::Release);
        if MH_EnableHook(target as _) == MH_OK { Ok(()) } else { Err(Error::Place) }
    }
}

/// Writes `new` over `old` at `target`, if `old` is what is there.
///
/// # Safety
/// Mapped memory of the game that no thread is executing.
pub unsafe fn patch(target: usize, old: &[u8], new: &[u8]) -> Result<(), Error> {
    if old.is_empty() || old.len() != new.len() {
        return Err(Error::Place);
    }
    // SAFETY: the caller's.
    unsafe {
        if std::slice::from_raw_parts(target as *const u8, old.len()) != old {
            return Err(Error::OtherCode);
        }
        write(target, new)
    }
}

/// Makes the call at `site` (the five bytes `old`) go to `hook`.
///
/// # Safety
/// As [`patch`]; `hook` has the signature of what was called.
pub unsafe fn call_site(site: usize, old: &[u8; 5], hook: usize) -> Result<(), Error> {
    // SAFETY: the caller's.
    unsafe {
        if old[0] != 0xE8 || *(site as *const [u8; 5]) != *old {
            return Err(Error::OtherCode);
        }
        aim(site, hook)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type F = extern "system" fn(usize) -> u32;

    /// A page of code of our own.
    fn code(bytes: &[u8]) -> usize {
        // SAFETY: fresh memory.
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast(), bytes.len());
            p as usize
        }
    }
    fn call(f: usize, x: usize) -> u32 {
        // SAFETY: a function of this signature.
        unsafe { std::mem::transmute::<usize, F>(f)(x) }
    }

    #[test]
    fn two_hooks_on_a_function_that_reads_beside_itself() {
        static FIRST: AtomicUsize = AtomicUsize::new(0);
        static SECOND: AtomicUsize = AtomicUsize::new(0);
        extern "system" fn first(x: usize) -> u32 {
            call(FIRST.load(Ordering::Relaxed), x) + 100
        }
        extern "system" fn second(x: usize) -> u32 {
            call(SECOND.load(Ordering::Relaxed), x) * 2
        }
        // mov eax,[rip+9]; add eax,ecx; ret; the value 7 at 0x0F
        let f = code(&[0x8B, 0x05, 0x09, 0, 0, 0, 0x01, 0xC8, 0xC3, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(call(f, 5), 12);
        // SAFETY: code of our own, not running.
        unsafe {
            hook(f, first as *const () as usize, &FIRST).unwrap();
            assert_eq!(call(f, 5), 112);
            hook(f, second as *const () as usize, &SECOND).unwrap();
        }
        assert_eq!(call(f, 5), 224);
    }

    #[test]
    fn a_function_too_short_for_a_hook_is_left_alone() {
        // xor eax,eax; ret; then the next function
        let bytes = [0x31u8, 0xC0, 0xC3, 0x89, 0xC8, 0xC3];
        let f = code(&bytes);
        // SAFETY: code of our own.
        unsafe {
            assert_eq!(hook(f, f, &AtomicUsize::new(0)), Err(Error::OtherCode));
            assert_eq!(*(f as *const [u8; 6]), bytes);
        }
    }

    #[test]
    fn calls_and_patches_check_what_is_there() {
        extern "system" fn other(x: usize) -> u32 {
            x as u32 + 1
        }
        // sub rsp,28h; call +5; add rsp,28h; ret; (at 0x0E) mov eax,ecx; ret
        let f = code(&[0x48, 0x83, 0xEC, 0x28, 0xE8, 5, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3, 0x89, 0xC8, 0xC3]);
        assert_eq!(call(f, 5), 5);
        // SAFETY: code of our own, not running.
        unsafe {
            assert_eq!(call_site(f + 4, &[0xE8, 6, 0, 0, 0], other as *const () as usize), Err(Error::OtherCode));
            call_site(f + 4, &[0xE8, 5, 0, 0, 0], other as *const () as usize).unwrap();
            assert_eq!(call(f, 5), 6);
            assert_eq!(patch(f + 14, &[1, 2], &[0x31, 0xC0]), Err(Error::OtherCode));
            assert_eq!(patch(f + 14, &[0x89], &[0x31, 0xC0]), Err(Error::Place));
        }
    }
}
