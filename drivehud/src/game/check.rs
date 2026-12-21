//! Is the image the game build DriveHUD knows? The header's stamp and size, then every game address
//! the Z-ROX runtime uses, as `zrox-patch` checks them in the file, but in memory (each read checked
//! readable first). The pad-input job is left to `patch::classify`: another mod may ride it.

use std::time::{Duration, Instant};

use zrox_layout::game::{self, SIZE_OF_IMAGE, SUPPORTED, TIMESTAMP};
use zrox_layout::{Build, Hook, Image, Mismatch};

use super::mem;

/// The image mapped at `base`, read by RVA.
pub struct MemImage {
    pub base: usize,
    pub size: usize,
}

impl Image for MemImage {
    fn read(&self, rva: u32, len: usize) -> Option<&[u8]> {
        let end = (rva as usize).checked_add(len)?;
        if end > self.size {
            return None;
        }
        mem::bytes(self.base + rva as usize, len)
    }
}

/// The supported build as it should look mapped at `base`: vtables hold pointers rebased to
/// `base`, and the pad-input job is not looked at here.
pub fn at_base(base: u64) -> Build {
    Build {
        preferred_base: base,
        input_dispatch: Hook::placeholder(game::INPUT_DISPATCH.site.name),
        ..SUPPORTED
    }
}

/// How much was checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checked {
    pub sites: usize,
    pub vtables: usize,
}

/// Checks the header's stamp and size.
pub fn header(timestamp: u32, size: u32) -> Result<(), String> {
    if timestamp != TIMESTAMP {
        return Err(format!(
            "unsupported game build: timestamp {timestamp:#010x} (DriveHUD knows {}, timestamp {TIMESTAMP:#010x})",
            SUPPORTED.name
        ));
    }
    if size != SIZE_OF_IMAGE {
        return Err(format!(
            "unsupported game build: image size {size:#x} (DriveHUD knows {}, image size {SIZE_OF_IMAGE:#x})",
            SUPPORTED.name
        ));
    }
    Ok(())
}

/// Checks every site and vtable slot of the image `img`, its vtables rebased to `vtables_at`, its
/// 64-bit code addresses moved by `delta`. What a loader or a mod rewrote is counted in `seen`;
/// a vtable slot may point outside `image` (start, size), into a hook of another module's.
pub fn sites(img: &impl Image, vtables_at: u64, delta: u64, image: (usize, usize), seen: &mut Rewrites) -> Result<Checked, Mismatch> {
    let b = at_base(vtables_at);
    let known: Vec<_> = b.sites.iter().filter(|s| s.is_known()).collect();
    for s in &known {
        let Some(found) = img.read(s.rva, s.bytes.len()) else { return Err(Mismatch::Site(**s)) };
        compare(s.bytes, found, delta, seen).map_err(|_| Mismatch::Site(**s))?;
    }
    for v in b.vtable_slots {
        let want = vtables_at + v.target as u64;
        let found = img.read(v.vtable + v.slot, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8]))).unwrap_or(0);
        if found == want {
            continue;
        }
        let outside = image.1 > 0 && !(image.0 as u64..(image.0 + image.1) as u64).contains(&found);
        if outside && found != 0 && mem::executable(found as usize) {
            seen.vtables += 1;
            continue;
        }
        return Err(Mismatch::VtableSlot { slot: *v, found });
    }
    Ok(Checked { sites: known.len(), vtables: b.vtable_slots.len() })
}

/// A mismatch in words.
pub fn describe(m: Mismatch, img: &impl Image, base: usize) -> String {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
    match m {
        Mismatch::Site(s) => {
            let found = img.read(s.rva, s.bytes.len()).map(hex).unwrap_or_else(|| "nothing readable".into());
            format!(
                "{} at game+{:#x}: expected {}, found {found} (another game build, or another program changed it)",
                s.name,
                s.rva,
                hex(s.bytes)
            )
        }
        Mismatch::VtableSlot { slot, found } => format!(
            "vtable game+{:#x} +{:#x} ({}) holds {found:#x}, expected {:#x}",
            slot.vtable,
            slot.slot,
            slot.name,
            base as u64 + slot.target as u64
        ),
        Mismatch::Timestamp { found } => format!("unsupported game build: timestamp {found:#010x}"),
        Mismatch::SizeOfImage { found } => format!("unsupported game build: image size {found:#x}"),
        Mismatch::ImageBase { found } => format!("unexpected image base {found:#x}"),
        Mismatch::HookShape(s) => format!("{} at game+{:#x} has the wrong shape", s.name, s.rva),
    }
}

/// The whole check of the image mapped at `base`. A vtable that still holds its unrelocated value
/// (the loader may not have rebased the image yet when it was first seen) is waited for, up to 5 s.
pub fn build(base: usize, timestamp: u32, size: u32) -> Result<(Checked, Rewrites), String> {
    header(timestamp, size)?;
    let img = MemImage { base, size: size as usize };
    let until = Instant::now() + Duration::from_secs(5);
    let delta = (base as u64).wrapping_sub(SUPPORTED.preferred_base);
    let (checked, seen) = loop {
        let mut seen = Rewrites::default();
        match sites(&img, base as u64, delta, (base, size as usize), &mut seen) {
            Ok(c) => break (c, seen),
            Err(Mismatch::VtableSlot { slot, found })
                if base as u64 != SUPPORTED.preferred_base
                    && found == SUPPORTED.preferred_base + slot.target as u64
                    && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(m) => return Err(describe(m, &img, base)),
        }
    };
    // The import slots the mod will call through: inside the image and readable.
    for (i, &rva) in super::iat::IAT_RVA.iter().enumerate() {
        if !mem::readable(base + rva as usize, 8) {
            let (dll, f) = zrox_layout::IMPORTS[i];
            return Err(format!("the game's import slot for {dll}!{f} at game+{rva:#x} is not readable"));
        }
    }
    Ok((checked, seen))
}

// ---- What a loader or another mod writes over the game's code ------------------------------
//
// vodka (larp's loader) maps the game as a DLL and, before it runs, rewrites some of its code:
// each of its 53,246 `mov r64, gs:[0x58]` (the thread's TLS array) becomes `call thunk; nop4`
// (`larp-loader/src/tls.rs`), some functions get `jmp rel32` over their first instructions with
// the rest filled with `int3` or `nop` (`detour.rs`, `callhook.rs`), and some calls are aimed at
// a stub of its own (`after.rs`): only their rel32 changes. Other mods hook functions the same
// way (MinHook: `jmp rel32`, the rest left as it was), or with a 64-bit jump. And where Windows
// put the image at another base than the file's, every 64-bit address in the code moved with it.
// None of that is another game build, so none of it fails the check: anything else does.

/// What was found rewritten in the game's code, by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rewrites {
    pub tls: usize,
    pub calls: usize,
    pub hooks: usize,
    pub moved: usize,
    pub vtables: usize,
}

impl Rewrites {
    pub fn any(&self) -> bool {
        *self != Rewrites::default()
    }
}

/// `mov r64, gs:[0x58]`, or as much of it as `e` holds.
fn tls_load(e: &[u8]) -> bool {
    const LOAD: [u8; 9] = [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0, 0, 0];
    !e.is_empty()
        && e.iter().enumerate().all(|(k, &b)| match k {
            1 => b == 0x48 || b == 0x4C,
            3 => b & 0xC7 == 0x04 && (b >> 3) & 7 != 4,
            _ => b == LOAD[k],
        })
}

/// `call rel32; nop4`, or as much of it as `f` holds.
fn tls_call(f: &[u8]) -> bool {
    f.first() == Some(&0xE8) && f.iter().skip(5).zip([0x0F, 0x1F, 0x40, 0x00]).all(|(a, b)| *a == b)
}

/// A jump written at the start of `f`: its length, or `None`.
fn jump_written(f: &[u8]) -> Option<usize> {
    let starts = |p: &[u8]| f.iter().zip(p).all(|(a, b)| a == b);
    match f.first()? {
        0xE9 | 0xE8 => Some(5),
        0xFF if starts(&[0xFF, 0x25, 0, 0, 0, 0]) => Some(14),
        0x48 if f.get(1) == Some(&0xB8) && f.get(10..12).is_none_or(|t| t == [0xFF, 0xE0]) => Some(12),
        0x49 if f.get(1) == Some(&0xBB) && f.get(10..13).is_none_or(|t| t == [0x41, 0xFF, 0xE3]) => Some(13),
        _ => None,
    }
}

/// Whether the expected bytes `e` and the found `f` from `at` on are one 64-bit address moved by
/// `delta` (the image's base minus the file's), or its start where the site ends inside it.
fn moved(e: &[u8], f: &[u8], at: usize, delta: u64) -> bool {
    if delta == 0 || at >= e.len() {
        return false;
    }
    let n = (e.len() - at).min(8);
    let word = |b: &[u8]| {
        let mut w = [0u8; 8];
        w[..n].copy_from_slice(&b[at..at + n]);
        u64::from_le_bytes(w)
    };
    let mask = if n == 8 { u64::MAX } else { (1u64 << (8 * n)) - 1 };
    word(e).wrapping_add(delta) & mask == word(f)
}

/// Compares a site's expected bytes `e` with those found `f` (as long): `Ok` when every
/// difference is one of the rewrites above (counted in `seen`), else the offset of the first other.
pub fn compare(e: &[u8], f: &[u8], delta: u64, seen: &mut Rewrites) -> Result<(), usize> {
    let len = e.len().min(f.len());
    let mut i = 0;
    'bytes: while i < len {
        if e[i] == f[i] {
            i += 1;
            continue;
        }
        // The game's TLS load, as vodka's call.
        let to = (i + 9).min(len);
        if tls_load(&e[i..to]) && tls_call(&f[i..to]) {
            seen.tls += 1;
            i = to;
            continue;
        }
        // A 64-bit address that moved with the image: it began up to 7 bytes back.
        for k in 0..8.min(i + 1) {
            if moved(e, f, i - k, delta) {
                seen.moved += 1;
                i = (i - k + 8).min(len);
                continue 'bytes;
            }
        }
        // A call or jump aimed elsewhere: its opcode is up to 4 bytes back.
        for k in 1..=4.min(i) {
            if e[i - k] == f[i - k] && matches!(e[i - k], 0xE8 | 0xE9) {
                seen.calls += 1;
                i = (i - k + 5).min(len);
                continue 'bytes;
            }
        }
        // A jump written over the first instructions, the rest of them filled.
        if let Some(n) = jump_written(&f[i..len]) {
            seen.hooks += 1;
            i = (i + n).min(len);
            while i < len && e[i] != f[i] && matches!(f[i], 0xCC | 0x90) {
                i += 1;
            }
            continue;
        }
        return Err(i);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake image: RVA = offset into a byte vector.
    struct Fake(Vec<u8>);
    impl Image for Fake {
        fn read(&self, rva: u32, len: usize) -> Option<&[u8]> {
            self.0.get(rva as usize..rva as usize + len)
        }
    }

    #[test]
    fn headers() {
        assert!(header(TIMESTAMP, SIZE_OF_IMAGE).is_ok());
        assert!(header(TIMESTAMP + 1, SIZE_OF_IMAGE).unwrap_err().contains("timestamp"));
        assert!(header(TIMESTAMP, 0x1000).unwrap_err().contains("image size"));
    }

    #[test]
    fn the_hook_site_is_left_out_and_vtables_follow_the_base() {
        let b = at_base(0x7ff0_0000_0000);
        assert!(!b.input_dispatch.is_known());
        assert_eq!(b.preferred_base, 0x7ff0_0000_0000);
        assert_eq!(b.sites.len(), SUPPORTED.sites.len());
        // An empty image fails on the first site, by name.
        let e = sites(&Fake(vec![0; 16]), 0, 0, (0, 0), &mut Rewrites::default()).unwrap_err();
        assert!(matches!(e, Mismatch::Site(_)));
        assert!(describe(e, &Fake(vec![0; 16]), 0).contains("nothing readable"));
    }

    #[test]
    fn mem_image_reads_only_inside() {
        let v = vec![7u8; 64];
        let img = MemImage { base: v.as_ptr() as usize, size: 64 };
        assert_eq!(img.read(60, 4), Some(&v[60..64]));
        assert_eq!(img.read(61, 4), None, "past its size");
    }

    /// The game file mapped read-only as an image resource (as ViceHook's second copy is): every
    /// code site matches in memory. Its vtables hold pointers for the base Windows chose for the
    /// image section, not for where the resource copy lies, so they are only checked to agree with
    /// each other: each points at its function from one and the same base.
    #[test]
    fn the_game_file_mapped_passes() {
        let Some(m) = super::super::tests::map_game_file() else {
            println!("no game file: skipped");
            return;
        };
        let h = mem::header(&mem::Mem(m)).expect("header");
        assert!(header(h.timestamp, h.size_of_image).is_ok());
        let img = MemImage { base: m, size: h.size_of_image as usize };
        let code_only = Build { vtable_slots: &[], ..at_base(0) };
        code_only.verify(&img).unwrap_or_else(|e| panic!("{}", describe(e, &img, m)));
        let bases: Vec<u64> = SUPPORTED
            .vtable_slots
            .iter()
            .map(|v| u64::from_le_bytes(img.read(v.vtable + v.slot, 8).unwrap().try_into().unwrap()) - v.target as u64)
            .collect();
        assert!(bases.iter().all(|&b| b == bases[0] && b % 0x1_0000 == 0), "{bases:x?}");
        let c = sites(&img, bases[0], 0, (0, 0), &mut Rewrites::default()).unwrap_or_else(|e| panic!("{}", describe(e, &img, m)));
        assert!(c.sites > 200 && c.vtables > 0, "{c:?}");
        assert!(!mem::executable_image(m + h.code.unwrap() as usize), "a resource mapping is not executable");
    }

    /// The rewrite of vodka's loader (`larp-loader/src/tls.rs`), over the bytes of a site.
    fn larp_tls(code: &mut [u8]) -> usize {
        let mut count = 0;
        let mut i = 0;
        while i + 9 <= code.len() {
            let c = &code[i..i + 9];
            let reg = usize::from((c[3] >> 3) & 7) | if c[1] & 4 != 0 { 8 } else { 0 };
            if c[0] == 0x65 && (c[1] == 0x48 || c[1] == 0x4C) && c[2] == 0x8B && c[3] & 0xC7 == 0x04 && c[4..] == [0x25, 0x58, 0, 0, 0] && reg != 4 {
                code[i] = 0xE8;
                code[i + 1..i + 5].copy_from_slice(&(0x1234_5000i32 + reg as i32 * 32).to_le_bytes());
                code[i + 5..i + 9].copy_from_slice(&[0x0F, 0x1F, 0x40, 0x00]);
                count += 1;
                i += 9;
            } else {
                i += 1;
            }
        }
        count
    }

    fn ok(e: &[u8], f: &[u8], delta: u64) -> Result<Rewrites, usize> {
        let mut seen = Rewrites::default();
        compare(e, f, delta, &mut seen).map(|()| seen)
    }

    #[test]
    fn what_vodka_and_mods_rewrite_is_no_other_build() {
        // The site that stopped the first run in the game (2026-12-21): READ_LOCK_LEAVE, its TLS
        // read turned into vodka's call.
        let e = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8b, 0x79, 0x18, 0x65, 0x48, 0x8b, 0x04, 0x25, 0x58, 0, 0];
        let f = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8b, 0x79, 0x18, 0xe8, 0xfb, 0xa5, 0xd2, 0xff, 0x0f, 0x1f, 0x40];
        assert_eq!(ok(&e, &f, 0).map(|s| s.tls), Ok(1));
        let mut whole = e.to_vec();
        whole.extend([0, 0x48, 0x8b, 0x00]);
        let mut patched = whole.clone();
        assert_eq!(larp_tls(&mut patched), 1);
        assert_eq!(ok(&whole, &patched, 0).map(|s| s.tls), Ok(1));
        // A call aimed at a stub: only its rel32.
        let e = [0x48, 0x8b, 0xcb, 0xe8, 0x10, 0x20, 0x30, 0x00, 0x48, 0x85, 0xc0];
        let mut f = e;
        f[4..8].copy_from_slice(&[0x99, 0x88, 0x77, 0x66]);
        assert_eq!(ok(&e, &f, 0).map(|s| s.calls), Ok(1));
        f[5] = 0x20;
        assert_eq!(ok(&e, &f, 0).map(|s| s.calls), Ok(1), "its first byte the same");
        // A function's first instructions under a jump, the rest int3 (vodka) or left (MinHook).
        let e = [0x48, 0x89, 0x5c, 0x24, 0x08, 0x57, 0x48, 0x83, 0xec, 0x20, 0x8b, 0xf9];
        let mut f = e;
        f[..10].copy_from_slice(&[0xe9, 1, 2, 3, 4, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc]);
        assert_eq!(ok(&e, &f, 0).map(|s| s.hooks), Ok(1));
        let mut f = e;
        f[..5].copy_from_slice(&[0xe9, 1, 2, 3, 4]);
        assert_eq!(ok(&e, &f, 0).map(|s| s.hooks), Ok(1));
        let mut f = e;
        f[..10].copy_from_slice(&[0xe9, 1, 2, 3, 4, 0x90, 0x90, 0x90, 0x90, 0x90]);
        assert_eq!(ok(&e, &f, 0).map(|s| s.hooks), Ok(1));
        // A 64-bit jump over them.
        let mut long = [0x90u8; 20];
        long[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
        let e20 = [0x11u8; 20];
        assert_eq!(ok(&e20, &long, 0).map(|s| s.hooks), Ok(1));
        // A 64-bit address moved with the image: whole, and cut by the site's end.
        let delta = 0x7ff6_1a2b_0000u64.wrapping_sub(0x1_4000_0000);
        let mut e = vec![0x48, 0xb8];
        e.extend(0x1_4123_4568u64.to_le_bytes());
        e.extend([0xff, 0xd0]);
        let mut f = e.clone();
        f[2..10].copy_from_slice(&0x1_4123_4568u64.wrapping_add(delta).to_le_bytes());
        assert_eq!(ok(&e, &f, delta).map(|s| s.moved), Ok(1));
        assert_eq!(ok(&e[..7], &f[..7], delta).map(|s| s.moved), Ok(1));
        assert_eq!(ok(&e, &f, 0), Err(4), "not without a move (its low two bytes stay: the base is 64 KiB aligned)");
        // Anything else is another build.
        let e = [0x48, 0x8b, 0x79, 0x18, 0x48, 0x85, 0xff];
        let mut f = e;
        f[2] = 0x7a;
        assert_eq!(ok(&e, &f, 0), Err(2));
        let mut f = e;
        f[6] = 0xcc;
        assert_eq!(ok(&e, &f, 0), Err(6), "an int3 alone is not a hook");
    }

    /// A sparse image: pieces at their RVAs.
    struct Sparse(Vec<(u32, Vec<u8>)>);
    impl Image for Sparse {
        fn read(&self, rva: u32, len: usize) -> Option<&[u8]> {
            self.0.iter().find(|(at, b)| rva >= *at && (rva - at) as usize + len <= b.len()).map(|(at, b)| &b[(rva - at) as usize..][..len])
        }
    }

    /// Every site of the build as vodka's loader leaves it (its TLS reads rewritten), a few with
    /// hooks of other mods, the image at a high base: it passes, and something else still fails.
    #[test]
    fn the_build_as_vodka_maps_it_passes() {
        let base = 0x7ff6_1a2b_0000u64;
        let mut pieces = Vec::new();
        let mut tls = 0;
        for (n, s) in SUPPORTED.sites.iter().filter(|s| s.is_known()).enumerate() {
            let mut b = s.bytes.to_vec();
            tls += larp_tls(&mut b);
            if n % 97 == 5 && b.len() >= 5 {
                b[..5].copy_from_slice(&[0xe9, 0x10, 0x20, 0x30, 0x40]);
            }
            pieces.push((s.rva, b));
        }
        for v in SUPPORTED.vtable_slots {
            pieces.push((v.vtable + v.slot, (base + v.target as u64).to_le_bytes().to_vec()));
        }
        assert!(tls >= 3, "the build's sites hold TLS reads: {tls}");
        let img = Sparse(pieces);
        let mut seen = Rewrites::default();
        let delta = base.wrapping_sub(SUPPORTED.preferred_base);
        let c = sites(&img, base, delta, (base as usize, SIZE_OF_IMAGE as usize), &mut seen).unwrap_or_else(|e| panic!("{}", describe(e, &img, base as usize)));
        assert_eq!(c.sites, SUPPORTED.sites.iter().filter(|s| s.is_known()).count());
        assert_eq!(seen.tls, tls);
        assert!(seen.hooks >= 5, "{seen:?}");
        // One byte of one site changed otherwise: another build.
        let mut img = img;
        let (rva, b) = img.0.iter_mut().find(|(_, b)| b.len() > 12 && b[8] != 0xE8 && b[8] != 0xCC).map(|(r, b)| (*r, b)).unwrap();
        b[8] ^= 0x01;
        let e = sites(&img, base, delta, (base as usize, SIZE_OF_IMAGE as usize), &mut Rewrites::default()).unwrap_err();
        assert!(matches!(e, Mismatch::Site(s) if s.rva == rva), "{}", describe(e, &img, base as usize));
    }
}
