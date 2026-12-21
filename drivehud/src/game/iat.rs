//! Where the game keeps the import slots the Z-ROX runtime calls the OS through.
//!
//! The mod reaches the OS and the C runtime only through the game's own import slots
//! (`zrox_layout::IMPORTS`): the same functions the game uses, as the port (vodka) bound them, so
//! the mod's files land where they always did. `zrox-patch` finds the slots by reading the game
//! file's import names; in the running game those names can't be relied on, so the slots of build
//! 1.0.2.1 are written down here.
//!
//! Made 2026-12-21 with `zrox_patch::resolve_imports` (Z-ROX 0.2.7) against a
//! `game_scarlett_master.exe` of build 1.0.2.1 (timestamp 0x6AF783D4), by a test of the
//! `evail-pack` of DriveHUD 1.x. The test below
//! reads the slots again from the game file with DriveHUD's own reader, when the file is there.

use zrox_layout::IMPORT_COUNT;

/// The RVA of the game's import-address-table slot for each of `zrox_layout::IMPORTS`, in order.
pub const IAT_RVA: [u32; IMPORT_COUNT] = [
    0x067948f0, // api-ms-win-crt-heap-l1-1-0.dll!malloc
    0x067948e8, // api-ms-win-crt-heap-l1-1-0.dll!free
    0x067948f8, // api-ms-win-crt-heap-l1-1-0.dll!realloc
    0x06794548, // api-ms-win-crt-runtime-l1-1-0.dll!abort
    0x06794358, // VCRUNTIME140.dll!memcpy
    0x06794360, // VCRUNTIME140.dll!memmove
    0x06794368, // VCRUNTIME140.dll!memset
    0x06794350, // VCRUNTIME140.dll!memcmp
    0x067942e8, // VCRUNTIME140.dll!__CxxFrameHandler3
    0x067934a0, // api-ms-win-core-processthreads-l1-1-0.dll!CreateThread
    0x067934b8, // api-ms-win-core-processthreads-l1-1-0.dll!GetCurrentThreadId
    0x06793b98, // api-ms-win-core-synch-l1-2-0.dll!Sleep
    0x06793aa8, // api-ms-win-core-synch-l1-1-0.dll!AcquireSRWLockExclusive
    0x06793b00, // api-ms-win-core-synch-l1-1-0.dll!ReleaseSRWLockExclusive
    0x06793550, // api-ms-win-core-profile-l1-1-0.dll!QueryPerformanceCounter
    0x06793558, // api-ms-win-core-profile-l1-1-0.dll!QueryPerformanceFrequency
    0x06793be8, // api-ms-win-core-debug-l1-1-0.dll!OutputDebugStringA
    0x06793900, // api-ms-win-core-file-l1-1-0.dll!CreateFileW
    0x06793970, // api-ms-win-core-file-l1-1-0.dll!ReadFile
    0x067939a0, // api-ms-win-core-file-l1-1-0.dll!WriteFile
    0x06793930, // api-ms-win-core-file-l1-1-0.dll!FlushFileBuffers
    0x067939e0, // api-ms-win-core-handle-l1-1-0.dll!CloseHandle
    0x06793518, // api-ms-win-core-libraryloader-l1-2-0.dll!GetModuleFileNameW
];

/// The game file the table was made from (`DRIVEHUD_GAME_EXE` overrides it in the test).
#[cfg(test)]
pub const GAME_EXE: &str = r"game_scarlett_master.exe";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::mem::{File, header, imports};

    pub fn game_file() -> Option<Vec<u8>> {
        let path = std::env::var_os("DRIVEHUD_GAME_EXE").map(std::path::PathBuf::from).unwrap_or_else(|| GAME_EXE.into());
        std::fs::read(path).ok()
    }

    #[test]
    fn slots_lie_in_the_image_and_differ() {
        for (i, &a) in IAT_RVA.iter().enumerate() {
            assert!(a % 8 == 0 && a < zrox_layout::game::SIZE_OF_IMAGE, "{a:#x}");
            assert!(!IAT_RVA[i + 1..].contains(&a), "{a:#x} twice");
        }
        // The optional slots zrox reads by RVA sit in the same table.
        for s in zrox_layout::game::optional_imports(zrox_layout::game::TIMESTAMP) {
            assert!((0x0679_0000..0x0679_8000).contains(&s.rva), "{}", s.name);
        }
    }

    /// Reads every slot again from the game file, when it is on this PC, the way
    /// `zrox_patch::resolve_imports` does: each import found exactly once, by DLL (any case) and name.
    #[test]
    fn table_matches_the_game_file() {
        let Some(exe) = game_file() else {
            println!("no game file: skipped");
            return;
        };
        let file = File::new(&exe).expect("a PE file");
        let h = header(&file).expect("a header");
        assert_eq!((h.timestamp, h.size_of_image), (zrox_layout::game::TIMESTAMP, zrox_layout::game::SIZE_OF_IMAGE));
        assert!(h.pdb.as_deref().is_some_and(crate::game::mem::is_game_pdb), "{:?}", h.pdb);
        let all = imports(&file).expect("the import table");
        for (i, (dll, name)) in zrox_layout::IMPORTS.iter().enumerate() {
            let hits: Vec<_> = all.iter().filter(|(d, n, _)| d.eq_ignore_ascii_case(dll) && n == name).collect();
            assert_eq!(hits.len(), 1, "{dll}!{name}");
            assert_eq!(hits[0].2, IAT_RVA[i], "{dll}!{name}");
        }
        for s in zrox_layout::game::optional_imports(zrox_layout::game::TIMESTAMP) {
            assert!(all.iter().any(|(d, n, r)| d.eq_ignore_ascii_case(s.dll) && n == s.name && *r == s.rva), "{}", s.name);
        }
    }
}
