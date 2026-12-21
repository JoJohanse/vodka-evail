//! Reading memory of this process with care (nothing is read that isn't committed and readable),
//! and the few parts of a PE image DriveHUD looks at: its header's build stamp and size, its
//! CodeView (PDB) name, its first code section and, in tests, its import table. The same readers
//! work on a mapped image ([`Mem`]) and on the file's bytes ([`File`]).

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
    PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
};

const READ: u32 = PAGE_READONLY | PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
const EXECUTE: u32 = PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;

/// What `VirtualQuery` says about the region at `at`.
pub fn region(at: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    // SAFETY: a plain query into our own process, into our own struct.
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let got = unsafe { VirtualQuery(at as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) };
    (got != 0).then_some(m)
}

/// Whether the `len` bytes at `at` are committed and readable (across as many regions as they span).
pub fn readable(at: usize, len: usize) -> bool {
    let Some(end) = at.checked_add(len) else { return false };
    let mut p = at;
    while p < end {
        let Some(m) = region(p) else { return false };
        if m.State != MEM_COMMIT || m.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0 || m.Protect & READ == 0 {
            return false;
        }
        let next = (m.BaseAddress as usize).saturating_add(m.RegionSize);
        if next <= p {
            return false;
        }
        p = next;
    }
    true
}

/// Whether `at` lies in committed, executable memory of a mapped image (not a data copy).
pub fn executable_image(at: usize) -> bool {
    region(at).is_some_and(|m| m.State == MEM_COMMIT && m.Type == MEM_IMAGE && m.Protect & EXECUTE != 0 && m.Protect & PAGE_GUARD == 0)
}

/// Whether `at` lies in committed, executable memory of any kind (another mod's relay block, too).
pub fn executable(at: usize) -> bool {
    region(at).is_some_and(|m| m.State == MEM_COMMIT && m.Protect & EXECUTE != 0 && m.Protect & PAGE_GUARD == 0)
}

/// The `len` bytes at `at`, when they are readable.
pub fn bytes(at: usize, len: usize) -> Option<&'static [u8]> {
    // SAFETY: checked readable just now; the game's image stays mapped for the process's life.
    readable(at, len).then(|| unsafe { std::slice::from_raw_parts(at as *const u8, len) })
}

/// Bytes of an image by RVA.
pub trait Source {
    fn get(&self, rva: usize, len: usize) -> Option<&[u8]>;

    fn u16(&self, rva: usize) -> Option<u16> {
        self.get(rva, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&self, rva: usize) -> Option<u32> {
        self.get(rva, 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    #[cfg_attr(not(test), allow(dead_code))]
    fn u64(&self, rva: usize) -> Option<u64> {
        self.get(rva, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    }
    /// A NUL-terminated string of at most `max` bytes.
    fn c_str(&self, rva: usize, max: usize) -> Option<String> {
        let mut out = Vec::new();
        for i in 0..max {
            let b = self.get(rva + i, 1)?[0];
            if b == 0 {
                return Some(String::from_utf8_lossy(&out).into_owned());
            }
            out.push(b);
        }
        None
    }
}

/// An image mapped at `base` in this process.
pub struct Mem(pub usize);

impl Source for Mem {
    fn get(&self, rva: usize, len: usize) -> Option<&[u8]> {
        bytes(self.0.checked_add(rva)?, len)
    }
}

/// An image file's bytes, read by RVA through its section table.
#[cfg_attr(not(test), allow(dead_code))]
pub struct File<'a> {
    data: &'a [u8],
    headers: usize,
    /// (RVA, size in memory, file offset, size in the file)
    sections: Vec<(usize, usize, usize, usize)>,
}

#[cfg_attr(not(test), allow(dead_code))]
impl<'a> File<'a> {
    pub fn new(data: &'a [u8]) -> Option<Self> {
        let raw = |o: usize, n: usize| data.get(o..o + n);
        let u16_at = |o: usize| raw(o, 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let u32_at = |o: usize| raw(o, 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        let nt = u32_at(0x3C)? as usize;
        let count = u16_at(nt + 6)? as usize;
        let opt = nt + 24;
        let table = opt + u16_at(nt + 20)? as usize;
        let headers = u32_at(opt + 60)? as usize;
        let mut sections = Vec::with_capacity(count);
        for i in 0..count {
            let s = table + 40 * i;
            sections.push((u32_at(s + 12)? as usize, u32_at(s + 8)? as usize, u32_at(s + 20)? as usize, u32_at(s + 16)? as usize));
        }
        Some(Self { data, headers, sections })
    }
}

impl Source for File<'_> {
    fn get(&self, rva: usize, len: usize) -> Option<&[u8]> {
        if rva + len <= self.headers {
            return self.data.get(rva..rva + len);
        }
        let &(va, _, off, raw) = self.sections.iter().find(|&&(va, vsize, _, raw)| rva >= va && rva + len <= va + vsize.max(raw))?;
        let at = rva - va;
        if at + len > raw {
            return None;
        }
        self.data.get(off + at..off + at + len)
    }
}

/// What DriveHUD reads from an image's headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub timestamp: u32,
    pub size_of_image: u32,
    /// The CodeView record's PDB path, when there is one.
    pub pdb: Option<String>,
    /// The RVA of the first section that holds code.
    pub code: Option<u32>,
}

const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const DEBUG_TYPE_CODEVIEW: u32 = 2;

/// Reads the headers of a 64-bit PE image (`None` when it isn't one, or can't be read).
pub fn header(s: &impl Source) -> Option<Header> {
    if s.u16(0)? != 0x5A4D {
        return None;
    }
    let nt = s.u32(0x3C)? as usize;
    if nt > 0x1000 || s.u32(nt)? != 0x4550 || s.u16(nt + 4)? != 0x8664 {
        return None;
    }
    let opt = nt + 24;
    if s.u16(opt)? != 0x20B {
        return None;
    }
    let timestamp = s.u32(nt + 8)?;
    let size_of_image = s.u32(opt + 56)?;
    let count = s.u16(nt + 6)? as usize;
    let table = opt + s.u16(nt + 20)? as usize;
    let code = (0..count.min(96)).find_map(|i| {
        let sec = table + 40 * i;
        (s.u32(sec + 36)? & IMAGE_SCN_MEM_EXECUTE != 0).then(|| s.u32(sec + 12)).flatten()
    });
    let dirs = s.u32(opt + 108)? as usize;
    let pdb = if dirs > 6 { codeview(s, s.u32(opt + 112 + 6 * 8)? as usize, s.u32(opt + 112 + 6 * 8 + 4)? as usize) } else { None };
    Some(Header { timestamp, size_of_image, pdb, code })
}

fn codeview(s: &impl Source, dir: usize, size: usize) -> Option<String> {
    if dir == 0 {
        return None;
    }
    (0..(size / 28).min(16)).find_map(|k| {
        let e = dir + 28 * k;
        if s.u32(e + 12)? != DEBUG_TYPE_CODEVIEW {
            return None;
        }
        let at = s.u32(e + 20)? as usize;
        let len = s.u32(e + 16)? as usize;
        if at == 0 || len < 25 || s.get(at, 4)? != b"RSDS" {
            return None;
        }
        s.c_str(at + 24, (len - 24).min(1024))
    })
}

/// Whether a PDB path names one of the game's own builds: `game_<console>_master.pdb`.
pub fn is_game_pdb(pdb: &str) -> bool {
    let file = pdb.rsplit(['\\', '/']).next().unwrap_or(pdb).to_ascii_lowercase();
    file.starts_with("game_") && file.ends_with("_master.pdb")
}

/// Every import of the image: `(dll, function, RVA of its import-address-table slot)`; imports by
/// ordinal are left out. Only used on the game *file*: at run time the loader may not keep the
/// name tables (`zrox_layout::ImportSlot`).
#[cfg(test)]
pub fn imports(s: &impl Source) -> Option<Vec<(String, String, u32)>> {
    let nt = s.u32(0x3C)? as usize;
    let opt = nt + 24;
    let dir = s.u32(opt + 112 + 8)? as usize;
    let mut out = Vec::new();
    for d in 0.. {
        let desc = dir + 20 * d;
        let (int, name, iat) = (s.u32(desc)? as usize, s.u32(desc + 12)? as usize, s.u32(desc + 16)? as usize);
        if name == 0 && iat == 0 {
            break;
        }
        let dll = s.c_str(name, 256)?;
        let names = if int != 0 { int } else { iat };
        for i in 0.. {
            let thunk = s.u64(names + 8 * i)?;
            if thunk == 0 {
                break;
            }
            if thunk & (1 << 63) == 0 {
                out.push((dll.clone(), s.c_str(thunk as usize + 2, 512)?, (iat + 8 * i) as u32));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_pdb_names() {
        assert!(is_game_pdb("X:/americas/src/sub_story/game/vs_project/Gaming.Xbox.Scarlett.x64/Build/master/game_scarlett_master.pdb"));
        assert!(is_game_pdb(r"D:\b\GAME_XBOXONE_MASTER.PDB"));
        assert!(!is_game_pdb("vodka.pdb"));
        assert!(!is_game_pdb("game_scarlett_release.pdb"));
        assert!(!is_game_pdb(r"C:\x\mygame_scarlett_master.pdb"));
    }

    #[test]
    fn reading_guards() {
        let v = [1u8, 2, 3, 4];
        assert_eq!(bytes(v.as_ptr() as usize, 4), Some(&v[..]));
        assert!(readable(v.as_ptr() as usize, 0));
        assert!(!readable(0x10, 4), "the first page is never mapped");
        assert!(!readable(usize::MAX - 2, 8), "no wrap-around");
        let code = reading_guards as *const () as usize;
        assert!(executable_image(code), "this test's own code");
        assert!(!executable_image(v.as_ptr() as usize), "the stack");
    }

    /// This test executable's own header, read in memory.
    #[test]
    fn own_header() {
        let base = {
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            // SAFETY: the main module's handle.
            unsafe { GetModuleHandleW(std::ptr::null()) as usize }
        };
        let h = header(&Mem(base)).expect("a PE header");
        assert!(h.size_of_image > 0x1000);
        let code = h.code.expect("a code section");
        assert!(executable_image(base + code as usize));
    }
}
