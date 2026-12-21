//! Evail's DriveHUD as a mod of its own: `drivehud.dll` in vodka's `mods` folder (up to v1.3.3 it
//! came inside a patched vodka.exe). vodka loads it before the game starts; it waits for the game,
//! checks that it is the build it knows, links the DriveHUD mod into it (`game`), and draws the
//! gauge and the menu over vodka's pictures (`screen`), with the keys of `host` and `input`.
//! Anything it does not recognise, it leaves alone: the game then runs without DriveHUD.

pub mod bindings;
pub mod draw;
pub mod game;
mod hooks;
pub mod host;
pub mod input;
pub mod log;
pub mod screen;

use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// DriveHUD's own thread: everything but `DllMain`'s two calls.
fn worker() {
    let exe = std::env::current_exe().map(|e| e.display().to_string()).unwrap_or_default();
    let exe_name = std::path::Path::new(&exe).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    log!("DriveHUD {VERSION} in {exe_name} (process {})", std::process::id());
    // DXGI first, so the swap chain vodka makes at its first present is seen being made (with the
    // queue it presents on). Until the game is known, the hooks only pass everything on.
    if let Err(e) = screen::present::start() {
        log!("DriveHUD does not start: the screen could not be hooked ({e})");
        return;
    }
    let demo = std::env::var_os("DRIVEHUD_DEMO").is_some_and(|v| v == "1");
    if demo {
        if !host::demo() {
            return;
        }
    } else {
        match game::attach() {
            Ok(_) => {}
            Err(e) => {
                log!("DriveHUD does not start: {e}");
                return;
            }
        }
    }
    input::start();
    let play = host::play_folder().unwrap_or_default();
    host::start(&play);
    let mut said = Instant::now();
    loop {
        host::poll();
        if said.elapsed() >= Duration::from_secs(60) {
            said = Instant::now();
            let (drawn, missed) = screen::present::counts();
            log!("screen: {drawn} presents drawn on ({} with the gauge under the game's interface), {missed} missed", screen::present::under_count());
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

#[cfg(windows)]
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
extern "system" fn DllMain(module: *mut std::ffi::c_void, reason: u32, _: *mut std::ffi::c_void) -> i32 {
    use windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        // SAFETY: our own module.
        unsafe { DisableThreadLibraryCalls(module) };
        // The thread runs once the loader is done with us; nothing else happens under its lock.
        let _ = std::thread::Builder::new().name("DriveHUD".into()).spawn(worker);
    }
    1
}
