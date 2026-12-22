//! DriveHUD's log: `DriveHUD.log` beside `drivehud.dll` (vodka's `mods` folder), started anew at
//! each start, with the time of each line; where nothing can be written there (vodka under Program
//! Files), in [`spare_folder`]. `log!` writes a line.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

struct Log {
    file: Option<std::fs::File>,
    from: Instant,
    lines: u32,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// The folder `drivehud.dll` lies in.
pub fn own_folder() -> Option<PathBuf> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            use windows_sys::Win32::System::LibraryLoader::{
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
            };
            let mut module = std::ptr::null_mut();
            let here = own_folder as *const ();
            // SAFETY: an address inside this module; out pointer ours.
            let found = unsafe {
                GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, here.cast(), &mut module)
            };
            if found == 0 {
                return None;
            }
            let mut name = vec![0u16; 1024];
            // SAFETY: our buffer and its length.
            let len = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) } as usize;
            let path = PathBuf::from(String::from_utf16_lossy(&name[..len]));
            path.parent().map(PathBuf::from)
        })
        .clone()
}

/// Where DriveHUD's files go when its own folder takes none: `%LOCALAPPDATA%\DriveHUD`, made here.
pub fn spare_folder() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?).join("DriveHUD");
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// Writes one line (the `log!` macro).
pub fn write(text: std::fmt::Arguments<'_>) {
    let mut log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
    let log = log.get_or_insert_with(|| Log {
        file: [own_folder as fn() -> Option<PathBuf>, spare_folder].iter().find_map(|d| std::fs::File::create(d()?.join("DriveHUD.log")).ok()),
        from: Instant::now(),
        lines: 0,
    });
    // A runaway message must not fill the disk.
    if log.lines > 200_000 {
        return;
    }
    log.lines += 1;
    let t = log.from.elapsed().as_secs_f64();
    if let Some(f) = log.file.as_mut() {
        let _ = writeln!(f, "{:>9.3} {}", t, text);
        let _ = f.flush();
    }
    #[cfg(test)]
    println!("{:>9.3} {}", t, text);
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(format_args!($($t)*)) };
}

/// Time since DriveHUD's first moment (the first call).
pub fn since_start() -> std::time::Duration {
    static FROM: OnceLock<Instant> = OnceLock::new();
    FROM.get_or_init(Instant::now).elapsed()
}

/// The address `drivehud.dll` is loaded at (0 if not known).
pub fn own_module() -> usize {
    static AT: OnceLock<usize> = OnceLock::new();
    *AT.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW};
        let mut module = std::ptr::null_mut();
        // SAFETY: an address inside this module; out pointer ours.
        let found = unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (own_module as *const ()).cast(), &mut module) };
        if found == 0 { 0 } else { module as usize }
    })
}
