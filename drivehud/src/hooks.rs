//! Inline hooks by MinHook (built in, `build.rs`): a function's first bytes jump to ours, and the
//! trampoline runs what they did. Never taken out again: taking one out in another order than
//! another mod's would break the chain.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

unsafe extern "system" {
    fn MH_Initialize() -> i32;
    fn MH_CreateHook(target: *mut c_void, detour: *mut c_void, original: *mut *mut c_void) -> i32;
    fn MH_EnableHook(target: *mut c_void) -> i32;
}

const MH_OK: i32 = 0;
const MH_ERROR_ALREADY_INITIALIZED: i32 = 1;

fn ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    // SAFETY: MinHook's own start; it may be called once.
    *READY.get_or_init(|| matches!(unsafe { MH_Initialize() }, MH_OK | MH_ERROR_ALREADY_INITIALIZED))
}

/// Puts `detour` on `target`; the trampoline that runs the original is in `original` before the
/// hook is turned on (a call on another thread may reach the detour at once, and the detour calls
/// the original through it).
///
/// # Safety
/// `target` is a function's start, and `detour` has its signature.
pub unsafe fn hook(target: *mut c_void, detour: *mut c_void, original_at: &AtomicUsize) -> Result<(), String> {
    if !ready() {
        return Err("MinHook did not start".into());
    }
    let mut original = std::ptr::null_mut();
    // SAFETY: as the caller says.
    let made = unsafe { MH_CreateHook(target, detour, &mut original) };
    if made != MH_OK {
        return Err(format!("MinHook error {made} making the hook at {target:p}"));
    }
    original_at.store(original as usize, Ordering::Release);
    // SAFETY: just made, its original kept.
    let on = unsafe { MH_EnableHook(target) };
    if on != MH_OK {
        return Err(format!("MinHook error {on} turning on the hook at {target:p}"));
    }
    Ok(())
}
