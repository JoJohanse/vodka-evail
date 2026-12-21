//! The page the mod and its host share (Z-ROX's `pad_share`, `zrox/src/runtime.rs`): at a fixed
//! address, 64 KiB, made by the host. The mod finds it by its magic word (it looks again every 5 s
//! while it isn't there) and, as the version is 2 or more, writes its readings and what its menu
//! shows there and takes the menu's keys from a ring in it. Layout: vodka's
//! `gameinput/evail.rs` (the host's side) and `runtime.rs` (the mod's).

use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_FREE, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

use super::mem;

pub const PAGE: usize = 0x5A52_4F58_0000;
pub const PAGE_SIZE: usize = 0x1_0000;
/// The first word, `"XORZ"`.
pub const MAGIC: u32 = 0x5A52_4F58;
/// The word with the page's version: 2 and up, the host draws the menu.
pub const VERSION: usize = 4;
pub const HOST_DRAWS: u32 = 2;

/// Whether the page's place is free. A page that is there with its magic is another host's: an
/// older vodka.exe with Evail's evail.bin, or DriveHUD twice.
pub fn check_free() -> Result<(), String> {
    let m = mem::region(PAGE).ok_or("the shared page's address cannot be queried")?;
    if m.State == MEM_FREE {
        return Ok(());
    }
    if mem::readable(PAGE, 4) && word(0).load(Ordering::Acquire) == MAGIC {
        return Err(format!(
            "another host already made the shared page at {PAGE:#x} (version {}): an older vodka.exe with Evail's evail.bin, or DriveHUD twice; standing down",
            word(VERSION).load(Ordering::Acquire)
        ));
    }
    Err(format!("the shared page's address {PAGE:#x} is taken by something else (allocation {:#x}, state {:#x})", m.AllocationBase as usize, m.State))
}

/// Makes the page: the version first, the magic last, so a mod that sees the magic sees the rest.
pub fn create() -> Result<usize, String> {
    // SAFETY: a reservation at a fixed address; it fails if anything is there.
    let p = unsafe { VirtualAlloc(PAGE as *const _, PAGE_SIZE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
    if p != PAGE {
        if p != 0 {
            // SAFETY: ours, just made (somewhere else).
            unsafe { VirtualFree(p as *mut _, 0, MEM_RELEASE) };
        }
        return Err(format!("the shared page at {PAGE:#x} was not made: {}", std::io::Error::last_os_error()));
    }
    word(VERSION).store(HOST_DRAWS, Ordering::Release);
    word(0).store(MAGIC, Ordering::Release);
    Ok(PAGE)
}

/// Gives the page back (only before the mod can have found it: before the hook is in).
pub fn free() {
    // SAFETY: the page `create` made.
    unsafe { VirtualFree(PAGE as *mut _, 0, MEM_RELEASE) };
}

/// A word of the page.
pub fn word(offset: usize) -> &'static AtomicU32 {
    debug_assert!(offset % 4 == 0 && offset < PAGE_SIZE);
    // SAFETY: only used once the page is there (made, or found readable); it stays for the process.
    unsafe { &*((PAGE + offset) as *const AtomicU32) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In this test process the address is free: make, find it taken by "another host", give back.
    #[test]
    fn make_then_stand_down() {
        let _turn = crate::game::tests::ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(check_free().is_ok());
        assert_eq!(create(), Ok(PAGE));
        assert_eq!(word(0).load(Ordering::Acquire), MAGIC);
        assert_eq!(word(VERSION).load(Ordering::Acquire), HOST_DRAWS);
        let e = check_free().unwrap_err();
        assert!(e.contains("standing down"), "{e}");
        assert!(create().is_err(), "not twice");
        free();
        assert!(check_free().is_ok());
    }
}
