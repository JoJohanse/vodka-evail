//! Finding the game's image. vodka loads the mods before it maps the game, so DriveHUD waits for it:
//! the port maps the game as an ordinary module, `cache\images\larp-image-<hash>.dll`. Other
//! modules count when their CodeView name is the game's (`game_<console>_master.pdb`). Only real
//! mapped copies count, whose code is executable: ViceHook may map a second, read-only copy, which
//! is not a module and whose code can't run.

use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::mem::{self, Header, Mem};

/// How the image was told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// By the port's name for it.
    LarpImage,
    /// By its CodeView (PDB) name.
    PdbName,
}

/// The game's image, found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub base: usize,
    pub module: String,
    pub header: Header,
    pub how: How,
}

/// Every module of the process: base and file name.
fn modules() -> Vec<(usize, String)> {
    let mut mods: Vec<HMODULE> = vec![std::ptr::null_mut(); 512];
    loop {
        let mut needed = 0u32;
        // SAFETY: our own buffer and its size in bytes.
        let ok = unsafe { K32EnumProcessModules(GetCurrentProcess(), mods.as_mut_ptr(), (mods.len() * size_of::<HMODULE>()) as u32, &mut needed) };
        if ok == 0 {
            return Vec::new();
        }
        let n = needed as usize / size_of::<HMODULE>();
        if n <= mods.len() {
            mods.truncate(n);
            break;
        }
        mods.resize(n + 64, std::ptr::null_mut());
    }
    mods.into_iter()
        .map(|m| {
            let mut name = vec![0u16; 1024];
            // SAFETY: a module handle and our buffer.
            let len = unsafe { GetModuleFileNameW(m, name.as_mut_ptr(), name.len() as u32) } as usize;
            let path = String::from_utf16_lossy(&name[..len.min(name.len())]);
            let file = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
            (m as usize, file)
        })
        .collect()
}

/// A module that is a real, executable copy of a PE image: its header.
fn executable(base: usize) -> Option<Header> {
    let h = mem::header(&Mem(base))?;
    let code = h.code?;
    mem::executable_image(base + code as usize).then_some(h)
}

/// What one look found.
#[derive(Debug, PartialEq, Eq)]
pub enum Look {
    Nothing,
    One(Found),
    /// More than one copy: DriveHUD doesn't guess.
    Several(Vec<String>),
}

/// Looks once through `modules` (base, file name); `header_of` reads a real, executable copy's
/// header. The port's copies of the title's own DLLs are named `larp-image-*` too: only the one
/// built as the game counts, and that one before any other module built as the game.
pub fn look_in(modules: &[(usize, String)], header_of: impl Fn(usize) -> Option<Header>) -> Look {
    let game: Vec<(usize, String, Header)> = modules
        .iter()
        .filter_map(|(b, n)| header_of(*b).filter(|h| h.pdb.as_deref().is_some_and(mem::is_game_pdb)).map(|h| (*b, n.clone(), h)))
        .collect();
    let (larp, other): (Vec<_>, Vec<_>) = game.into_iter().partition(|(_, n, _)| n.to_ascii_lowercase().starts_with("larp-image-"));
    let (how, list) = if larp.is_empty() { (How::PdbName, other) } else { (How::LarpImage, larp) };
    match list.len() {
        0 => Look::Nothing,
        1 => {
            let (base, module, header) = list.into_iter().next().unwrap();
            Look::One(Found { base, module, header, how })
        }
        _ => Look::Several(list.iter().map(|(b, n, _)| format!("{n} at {b:#x}")).collect()),
    }
}

/// Looks once through the process's modules.
pub fn look() -> Look {
    look_in(&modules(), executable)
}

/// Waits for the game's image: a look every `every`, for at most `limit`.
pub fn wait(limit: Duration, every: Duration) -> Result<Found, String> {
    let start = Instant::now();
    let mut said = Duration::ZERO;
    loop {
        match look() {
            Look::One(f) => return Ok(f),
            Look::Several(list) => return Err(format!("more than one copy of the game is mapped ({}); not guessing which one runs", list.join(", "))),
            Look::Nothing => {}
        }
        let waited = start.elapsed();
        if waited >= limit {
            return Err(format!("the game's image did not show up in {} s", limit.as_secs()));
        }
        if waited >= said + Duration::from_secs(60) {
            said = waited;
            crate::log!("game: still waiting for the game's image ({} s)", waited.as_secs());
        }
        std::thread::sleep(every);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_has_no_game() {
        let mods = modules();
        assert!(mods.len() >= 2, "{mods:?}");
        assert!(mods.iter().any(|(_, n)| n.eq_ignore_ascii_case("kernel32.dll")));
        assert_eq!(look(), Look::Nothing);
    }

    fn built_as(pdb: &str) -> Header {
        Header { timestamp: 1, size_of_image: 0x1000, pdb: Some(pdb.into()), code: Some(0x1000) }
    }

    /// Fake modules at "addresses" 1, 2, 3...: the header says what each was built as.
    fn fake(list: &[(&str, &str)]) -> (Vec<(usize, String)>, impl Fn(usize) -> Option<Header> + use<>) {
        let mods: Vec<(usize, String)> = list.iter().enumerate().map(|(i, (n, _))| (i + 1, n.to_string())).collect();
        let pdbs: Vec<String> = list.iter().map(|(_, p)| p.to_string()).collect();
        (mods, move |b: usize| pdbs.get(b - 1).filter(|p| !p.is_empty()).map(|p| built_as(p)))
    }

    /// vodka maps the game and the title's own DLLs as `larp-image-*`: only the game counts, and it
    /// before another module built as the game.
    #[test]
    fn names_and_pdbs() {
        let game = r"X:\b\game_scarlett_master.pdb";
        let (m, h) = fake(&[("vodka.exe", "vodka.pdb"), ("larp-image-2d3f.dll", "xcurl.pdb"), ("larp-image-b99f.dll", game), ("larp-image-cb71.dll", "")]);
        assert!(matches!(look_in(&m, h), Look::One(Found { base: 3, how: How::LarpImage, .. })));
        let (m, h) = fake(&[("other.dll", game), ("larp-image-b99f.dll", game)]);
        assert!(matches!(look_in(&m, h), Look::One(Found { base: 2, how: How::LarpImage, .. })), "the port's copy first");
        let (m, h) = fake(&[("vodka.exe", "vodka.pdb"), ("game_scarlett_master.exe", game)]);
        assert!(matches!(look_in(&m, h), Look::One(Found { base: 2, how: How::PdbName, .. })), "another port");
        let (m, h) = fake(&[("larp-image-a.dll", game), ("LARP-IMAGE-b.dll", game)]);
        assert!(matches!(look_in(&m, h), Look::Several(v) if v.len() == 2), "never a guess");
        let (m, h) = fake(&[("larp-image-2d3f.dll", "xcurl.pdb"), ("vodka.exe", "")]);
        assert_eq!(look_in(&m, h), Look::Nothing, "the game not mapped yet");
    }

    /// The game file mapped read-only (as ViceHook's second copy) never counts: its code does not
    /// run. Its PDB name is the game's.
    #[test]
    fn a_read_only_copy_does_not_count() {
        let Some(copy) = super::super::tests::map_game_file() else { return };
        let h = mem::header(&Mem(copy)).unwrap();
        assert!(h.pdb.as_deref().is_some_and(mem::is_game_pdb), "{:?}", h.pdb);
        assert_eq!(executable(copy), None);
        assert_eq!(look_in(&[(copy, "larp-image-readonly.dll".into())], executable), Look::Nothing);
    }
}
