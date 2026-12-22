//! The hook on the game's pad-input job (`Cheat_ProcessPadInput`, game+0x1BAE8B0), which runs about
//! 30 times a second on the game's worker threads and is where the Z-ROX runtime does its work.
//!
//! The design is causeway-bank's `hook.rs` (RavenLorr, MIT), cut down to this one place: a fresh
//! 64 KB block within 2 GB of the job holds a relay (`jmp [rip]; dq entry`) and, 16 bytes in, the
//! trampoline (the job's first 7 bytes, `push rsi; push rdi; push rbx; sub rsp, 30h`, then
//! `jmp [rip]; dq job+7`). The job then starts with `jmp rel32` to the relay and two `int3`, the
//! shape Z-ROX's own patcher writes, so causeway-bank (patched to live beside the speedometer)
//! recognises it and goes in front.
//!
//! Another mod may ride the job already: a `jmp rel32` over its first 5 bytes, then `int3 int3`
//! (Z-ROX, an older DriveHUD) or the job's own two bytes (causeway-bank). DriveHUD then goes in
//! front of it: its trampoline is `jmp [rip]; dq <where that jump went>`.
//!
//! Writing: every other thread is suspended first, and one stopped inside the 7 bytes is moved onto
//! the same instruction in the trampoline. Nothing allocates while they are suspended (one of them
//! may hold the heap's lock), and the 8 bytes at the job (8-aligned) are stored in one go.

use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, CONTEXT_CONTROL_AMD64, FlushInstructionCache};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualAlloc,
    VirtualFree, VirtualProtect,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION,
    THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
};

use super::mem;

/// `jmp qword ptr [rip+0]`, the 8-byte address follows.
pub const JMP_ABS: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];
const JMP_REL: u8 = 0xE9;
const INT3: u8 = 0xCC;
/// The block: one allocation granule.
pub const BLOCK: usize = 0x1_0000;
/// Where in the block the trampoline starts (the relay is at its start).
pub const TRAMP_AT: usize = 16;
/// Blocks stay this close to the job (below 2 GB, with room for the block itself).
const REACH: usize = 0x7FF0_0000;
/// Blocks are never put below 4 GB: vodka keeps room there for the title's 32-bit heap.
pub const FLOOR: usize = 0x1_0000_0000;

/// What follows another rider's `jmp rel32` at the job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filler {
    /// `int3`s: Z-ROX's patcher, an older DriveHUD, the DriveHUD build that wrote this one.
    Int3,
    /// The job's own bytes left in place: causeway-bank's hook.
    Prologue,
}

/// How the job starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// As the game has it.
    Free,
    /// Another mod rides it: its `jmp rel32` goes to `to`.
    Ridden { to: usize, filler: Filler },
}

impl State {
    pub fn describe(&self) -> String {
        match *self {
            State::Free => "free".into(),
            State::Ridden { to, filler: Filler::Int3 } => format!("ridden by another mod (jmp to {to:#x}, then int3: Z-ROX's shape)"),
            State::Ridden { to, filler: Filler::Prologue } => format!("ridden by another mod (jmp to {to:#x}, then the job's own bytes: causeway-bank's shape)"),
        }
    }
}

/// How the job at `at` starts, from its first bytes `now`; `orig` are the bytes the game has there
/// and `len` how many of them a hook moves. `None`: neither the game's code nor a rider DriveHUD
/// knows.
pub fn classify(at: usize, now: &[u8], orig: &[u8], len: usize) -> Option<State> {
    if now.len() != orig.len() || orig.len() < len || len < 5 {
        return None;
    }
    if now == orig {
        return Some(State::Free);
    }
    if now[0] != JMP_REL || now[len..] != orig[len..] {
        return None;
    }
    let filler = if now[5..len].iter().all(|&b| b == INT3) {
        Filler::Int3
    } else if now[5..len] == orig[5..len] {
        Filler::Prologue
    } else {
        return None;
    };
    let rel = i32::from_le_bytes(now[1..5].try_into().unwrap());
    let to = (at + 5).wrapping_add_signed(rel as isize);
    Some(State::Ridden { to, filler })
}

/// The block's code for a hook at `site` that goes to `entry`: the relay, and at [`TRAMP_AT`] the
/// trampoline (the moved `len` bytes of `orig` and a jump back, or a jump to the other rider).
pub fn pack(site: usize, entry: usize, state: State, orig: &[u8], len: usize) -> Vec<u8> {
    let mut b = vec![INT3; TRAMP_AT + len + 14];
    b[..6].copy_from_slice(&JMP_ABS);
    b[6..14].copy_from_slice(&(entry as u64).to_le_bytes());
    let t = &mut b[TRAMP_AT..];
    let (moved, then) = match state {
        State::Free => (len, site + len),
        State::Ridden { to, .. } => (0, to),
    };
    t[..moved].copy_from_slice(&orig[..moved]);
    t[moved..moved + 6].copy_from_slice(&JMP_ABS);
    t[moved + 6..moved + 14].copy_from_slice(&(then as u64).to_le_bytes());
    b
}

/// What a block's code says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unpacked {
    /// Where the relay goes.
    pub entry: usize,
    /// The bytes the trampoline runs before its jump.
    pub moved: Vec<u8>,
    /// Where the trampoline then goes.
    pub then: usize,
}

/// Reads a block's code back (`None` when it isn't a relay and a trampoline).
pub fn unpack(b: &[u8]) -> Option<Unpacked> {
    let abs = |at: usize| -> Option<usize> {
        (b.get(at..at + 6)? == JMP_ABS).then(|| u64::from_le_bytes(b[at + 6..at + 14].try_into().unwrap()) as usize)
    };
    let entry = abs(0)?;
    let k = (0..=16).find(|&k| b.get(TRAMP_AT + k..TRAMP_AT + k + 6) == Some(&JMP_ABS[..]))?;
    Some(Unpacked { entry, moved: b[TRAMP_AT..TRAMP_AT + k].to_vec(), then: abs(TRAMP_AT + k)? })
}

/// The `len` bytes the job gets: `jmp rel32` to `relay`, then `int3`s; `None` out of reach.
pub fn site_code(site: usize, relay: usize, len: usize) -> Option<Vec<u8>> {
    let rel = i32::try_from(relay as i64 - (site as i64 + 5)).ok()?;
    let mut c = vec![INT3; len];
    c[0] = JMP_REL;
    c[1..5].copy_from_slice(&rel.to_le_bytes());
    Some(c)
}

/// The block in memory.
#[derive(Debug)]
pub struct Block {
    pub at: usize,
}

impl Block {
    pub fn relay(&self) -> usize {
        self.at
    }
    pub fn tramp(&self) -> usize {
        self.at + TRAMP_AT
    }

    /// Makes the block for a hook at `site` (code `pack` gives), executable, read back to check.
    pub fn make(site: usize, entry: usize, state: State, orig: &[u8], len: usize, floor: usize) -> Result<Block, String> {
        let at = alloc_near(site, floor).ok_or("no free memory within 2 GB of the pad-input job")?;
        let block = Block { at };
        let code = pack(site, entry, state, orig, len);
        // SAFETY: our fresh read-write block, larger than the code.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len()) };
        let mut old: PAGE_PROTECTION_FLAGS = 0;
        // SAFETY: our own block.
        if unsafe { VirtualProtect(at as *const _, BLOCK, PAGE_EXECUTE_READ, &mut old) } == 0 {
            block.free();
            return Err("the relay block cannot be made executable".into());
        }
        // SAFETY: plain call on our own block.
        unsafe { FlushInstructionCache(GetCurrentProcess(), at as *const _, code.len()) };
        let back = mem::bytes(at, code.len()).and_then(unpack);
        let (moved, then) = match state {
            State::Free => (orig[..len].to_vec(), site + len),
            State::Ridden { to, .. } => (Vec::new(), to),
        };
        if back != Some(Unpacked { entry, moved, then }) || site_code(site, at, len).is_none() {
            block.free();
            return Err("the relay block did not read back as written".into());
        }
        Ok(block)
    }

    /// Gives the block back (only while no code can reach it).
    pub fn free(self) {
        // SAFETY: ours, made by `alloc_near`.
        unsafe { VirtualFree(self.at as *mut _, 0, MEM_RELEASE) };
    }
}

/// A fresh 64 KB read-write block within reach of `target` and not below `floor`: the nearest free
/// one below it, else above.
pub fn alloc_near(target: usize, floor: usize) -> Option<usize> {
    let down = |a: usize| a & !(BLOCK - 1);
    let (lo, hi) = (target.saturating_sub(REACH).max(floor).max(BLOCK), target.saturating_add(REACH));
    let try_at = |a: usize| -> Option<usize> {
        // SAFETY: an allocation at a free, 64 KB-aligned address (fails harmlessly when taken meanwhile).
        let p = unsafe { VirtualAlloc(a as *const _, BLOCK, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        (p != 0).then_some(p)
    };
    let mut a = down(target).checked_sub(BLOCK);
    while let Some(at) = a.filter(|&at| at >= lo) {
        let Some(m) = mem::region(at) else { break };
        if m.State == MEM_FREE {
            if let Some(p) = try_at(at) {
                return Some(p);
            }
        }
        let next = if m.State == MEM_FREE { at } else { at.min(m.AllocationBase as usize) };
        a = down(next).checked_sub(BLOCK);
    }
    let mut a = down(target).saturating_add(BLOCK).max(down(lo));
    while a.saturating_add(BLOCK) <= hi {
        let Some(m) = mem::region(a) else { break };
        if m.State == MEM_FREE {
            if let Some(p) = try_at(a) {
                return Some(p);
            }
            a += BLOCK;
        } else {
            a = (a + BLOCK).max(down((m.BaseAddress as usize).saturating_add(m.RegionSize).saturating_add(BLOCK - 1)));
        }
    }
    None
}

/// What the write did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    /// Threads held while writing.
    pub held: usize,
    /// Threads that could not be held (none expected).
    pub missed: usize,
    /// Threads moved off the changed bytes.
    pub moved: usize,
}

/// Why a write did not happen (no text: made while threads are held).
#[derive(Clone, Copy, Debug)]
enum Fail {
    Changed,
    Protect,
    Stuck,
}

/// Puts the hook in: the job at `site`, last seen as `seen` (classified as `state`), gets the
/// `jmp` to the block's relay. Refused when the job changed since.
pub fn install(site: usize, block: &Block, state: State, seen: &[u8], len: usize) -> Result<Written, String> {
    let code = site_code(site, block.relay(), len).ok_or("the relay is out of reach of the job")?;
    if seen.len() < 8 || len > 8 {
        return Err("internal: the job's bytes are too few".into());
    }
    // The 8 bytes at the job as they will be: the jump and int3s, then the job's own byte(s).
    let mut eight = [0u8; 8];
    eight.copy_from_slice(&seen[..8]);
    eight[..len].copy_from_slice(&code);
    let frozen = Frozen::all_but_me();
    let done = write_held(&frozen, site, block, state, seen, len, eight);
    let (held, missed) = (frozen.threads.len(), frozen.missed);
    drop(frozen);
    match done {
        Ok(moved) => Ok(Written { held, missed, moved }),
        Err(Fail::Changed) => Err("the pad-input job changed while DriveHUD went in (another mod at the same moment?)".into()),
        Err(Fail::Protect) => Err("the pad-input job cannot be made writable".into()),
        Err(Fail::Stuck) => Err("a thread stood inside the other rider's jump; try again".into()),
    }
}

/// The write itself, every other thread held: nothing here allocates.
fn write_held(frozen: &Frozen, site: usize, block: &Block, state: State, seen: &[u8], len: usize, eight: [u8; 8]) -> Result<usize, Fail> {
    // SAFETY: readable (checked when classified); the image stays mapped.
    let now = unsafe { std::slice::from_raw_parts(site as *const u8, seen.len()) };
    if now != seen {
        return Err(Fail::Changed);
    }
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    // SAFETY: the job's first 8 bytes.
    if unsafe { VirtualProtect(site as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        return Err(Fail::Protect);
    }
    let mut moved = 0;
    let mut stuck = false;
    for &h in &frozen.threads {
        let mut ctx = Context::control();
        // SAFETY: a thread we hold (GetThreadContext also waits until it really stopped).
        if unsafe { GetThreadContext(h, &mut ctx.0) } == 0 {
            continue;
        }
        let rip = ctx.0.Rip as usize;
        if !(site..site + len).contains(&rip) {
            continue;
        }
        let to = match state {
            State::Free => block.tramp() + (rip - site),
            State::Ridden { .. } if rip == site => block.tramp(),
            State::Ridden { .. } => {
                stuck = true;
                break;
            }
        };
        ctx.0.Rip = to as u64;
        // SAFETY: as above.
        if unsafe { SetThreadContext(h, &ctx.0) } != 0 {
            moved += 1;
        } else {
            stuck = true;
            break;
        }
    }
    if !stuck {
        // SAFETY: writable now; every other thread held and out of the changed bytes.
        unsafe {
            if site % 8 == 0 {
                (*(site as *const AtomicU64)).store(u64::from_le_bytes(eight), Ordering::SeqCst);
            } else {
                std::ptr::copy_nonoverlapping(eight.as_ptr(), site as *mut u8, len);
            }
        }
    }
    let mut was: PAGE_PROTECTION_FLAGS = 0;
    // SAFETY: as above; back to what it was.
    unsafe {
        VirtualProtect(site as *const _, 8, old, &mut was);
        FlushInstructionCache(GetCurrentProcess(), site as *const _, 8);
    }
    if stuck { Err(Fail::Stuck) } else { Ok(moved) }
}

/// A thread's control registers, aligned as `GetThreadContext` wants.
#[repr(C, align(16))]
struct Context(CONTEXT);

impl Context {
    fn control() -> Self {
        // SAFETY: plain data.
        let mut c: Context = unsafe { std::mem::zeroed() };
        c.0.ContextFlags = CONTEXT_CONTROL_AMD64;
        c
    }
}

#[repr(C)]
struct ThreadEntry32 {
    size: u32,
    usage: u32,
    thread_id: u32,
    owner_process_id: u32,
    base_pri: i32,
    delta_pri: i32,
    flags: u32,
}

const TH32CS_SNAPTHREAD: u32 = 4;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> HANDLE;
    fn Thread32First(snap: HANDLE, entry: *mut ThreadEntry32) -> i32;
    fn Thread32Next(snap: HANDLE, entry: *mut ThreadEntry32) -> i32;
    // Declared here: windows-sys has them only with its `Win32_System_Kernel` feature.
    fn GetThreadContext(thread: HANDLE, context: *mut CONTEXT) -> i32;
    fn SetThreadContext(thread: HANDLE, context: *const CONTEXT) -> i32;
}

/// Every other thread of the process, suspended until drop.
struct Frozen {
    threads: Vec<HANDLE>,
    missed: usize,
    /// Their numbers, kept only so that this memory is given back after they run again: one of them
    /// may have been stopped while it held the heap's lock, and then freeing would wait for ever.
    _ids: Vec<u32>,
}

impl Frozen {
    fn all_but_me() -> Self {
        let mut ids = Vec::new();
        // SAFETY: plain Win32 calls with our own buffers.
        unsafe {
            let (me, pid) = (GetCurrentThreadId(), GetCurrentProcessId());
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap != INVALID_HANDLE_VALUE {
                let mut e: ThreadEntry32 = std::mem::zeroed();
                e.size = size_of::<ThreadEntry32>() as u32;
                let mut more = Thread32First(snap, &mut e) != 0;
                while more {
                    if e.owner_process_id == pid && e.thread_id != me {
                        ids.push(e.thread_id);
                    }
                    more = Thread32Next(snap, &mut e) != 0;
                }
                CloseHandle(snap);
            }
        }
        // From here on no allocation and nothing freed: `threads` has its room already.
        let mut threads = Vec::with_capacity(ids.len());
        let mut missed = 0;
        for &id in &ids {
            // SAFETY: as above.
            unsafe {
                let h = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id);
                if h.is_null() {
                    // A thread that ended since the snapshot, as a rule.
                    continue;
                }
                if SuspendThread(h) != u32::MAX {
                    threads.push(h);
                } else {
                    missed += 1;
                    CloseHandle(h);
                }
            }
        }
        Self { threads, missed, _ids: ids }
    }
}

impl Drop for Frozen {
    fn drop(&mut self) {
        for &h in &self.threads {
            // SAFETY: handles we opened and suspended.
            unsafe {
                ResumeThread(h);
                CloseHandle(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    const MEM_TOP_DOWN: u32 = 0x0010_0000;

    const GAME: &[u8] = zrox_layout::game::CHEAT_PROCESS_PAD_INPUT.bytes;
    const LEN: usize = 7;

    #[test]
    fn the_game_hook_is_a_seven_byte_prologue() {
        assert_eq!(zrox_layout::game::INPUT_DISPATCH.kind, zrox_layout::HookKind::Prologue { len: LEN as u8 });
        assert_eq!(GAME.len(), 23);
        assert_eq!(zrox_layout::game::CHEAT_PROCESS_PAD_INPUT.rva % 16, 0, "8-byte store possible");
    }

    #[test]
    fn classify_the_three_shapes() {
        let at = 0x7ff6_0000_0000usize;
        assert_eq!(classify(at, GAME, GAME, LEN), Some(State::Free));
        let mut zrox = GAME.to_vec();
        zrox[..LEN].copy_from_slice(&[0xE9, 0x10, 0, 0, 0, 0xCC, 0xCC]);
        assert_eq!(classify(at, &zrox, GAME, LEN), Some(State::Ridden { to: at + 0x15, filler: Filler::Int3 }));
        let mut causeway = GAME.to_vec();
        causeway[..5].copy_from_slice(&[0xE9, 0xF0, 0xFF, 0xFF, 0xFF]);
        assert_eq!(classify(at, &causeway, GAME, LEN), Some(State::Ridden { to: at + 5 - 0x10, filler: Filler::Prologue }));
        // Anything else is refused.
        let mut other = zrox.clone();
        other[5] = 0x90;
        assert_eq!(classify(at, &other, GAME, LEN), None, "a filler DriveHUD doesn't know");
        let mut tail = zrox.clone();
        tail[9] ^= 1;
        assert_eq!(classify(at, &tail, GAME, LEN), None, "the job's code after the hook differs");
        let mut minhook = GAME.to_vec();
        minhook[..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(classify(at, &minhook, GAME, LEN), None, "an absolute jump");
        let mut changed = GAME.to_vec();
        changed[2] = 0x55;
        assert_eq!(classify(at, &changed, GAME, LEN), None, "another build");
        assert_eq!(classify(at, &GAME[..20], GAME, LEN), None);
    }

    #[test]
    fn pack_and_unpack() {
        let (site, entry) = (0x7ff6_01ba_e8b0usize, 0x7ff9_1234_5670usize);
        let free = pack(site, entry, State::Free, GAME, LEN);
        assert_eq!(&free[..6], &JMP_ABS);
        let u = unpack(&free).unwrap();
        assert_eq!(u, Unpacked { entry, moved: GAME[..LEN].to_vec(), then: site + LEN });
        let to = 0x7ff5_ffff_0000usize;
        let ridden = pack(site, entry, State::Ridden { to, filler: Filler::Prologue }, GAME, LEN);
        assert_eq!(unpack(&ridden).unwrap(), Unpacked { entry, moved: vec![], then: to });
        assert_eq!(unpack(&[0u8; 40]), None);
        // The job's bytes: jmp rel32 to the relay and int3s, the shape causeway-bank looks for.
        let relay = site - 0x2_0000;
        let c = site_code(site, relay, LEN).unwrap();
        assert_eq!(&c[5..], &[0xCC, 0xCC]);
        let mut now = GAME.to_vec();
        now[..LEN].copy_from_slice(&c);
        assert_eq!(classify(site, &now, GAME, LEN), Some(State::Ridden { to: relay, filler: Filler::Int3 }));
        assert_eq!(site_code(site, site + 0x8000_0005, LEN), None, "out of reach above");
        assert_eq!(site_code(site, site - 0x8000_0000, LEN), None, "out of reach below");
        assert!(site_code(site, site + 0x7FFF_FFFF, LEN).is_some(), "just in reach");
    }

    // ---- live: a stand-in for the job in memory, hooked in both orders ----

    /// `push rsi; push rdi; push rbx; sub rsp, 30h; mov eax, 21; add rsp, 30h; pop rbx; pop rdi;
    /// pop rsi; ret`, padded with int3 to the 23 bytes classified.
    const JOB: [u8; 23] = [
        0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0xb8, 0x15, 0, 0, 0, 0x48, 0x83, 0xc4, 0x30, 0x5b, 0x5f, 0x5e, 0xc3, 0xcc, 0xcc, 0xcc,
    ];

    /// `code` in a fresh RWX block high up (as the game's image is), at a 16-byte boundary.
    fn put(code: &[u8]) -> usize {
        // SAFETY: plain allocation, then our own block.
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), BLOCK, MEM_RESERVE | MEM_COMMIT | MEM_TOP_DOWN, PAGE_EXECUTE_READWRITE) as usize;
            assert!(p != 0);
            std::ptr::write_bytes(p as *mut u8, 0xcc, BLOCK);
            std::ptr::copy_nonoverlapping(code.as_ptr(), p as *mut u8, code.len());
            p
        }
    }

    fn now(at: usize) -> Vec<u8> {
        mem::bytes(at, JOB.len()).unwrap().to_vec()
    }

    static T_DOUBLE: AtomicUsize = AtomicUsize::new(0);
    static T_PLUS: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn doubles() -> i32 {
        let f: extern "C" fn() -> i32 = unsafe { std::mem::transmute(T_DOUBLE.load(SeqCst)) };
        f() * 2
    }
    extern "C" fn plus_one() -> i32 {
        let f: extern "C" fn() -> i32 = unsafe { std::mem::transmute(T_PLUS.load(SeqCst)) };
        f() + 1
    }

    static U_DOUBLE: AtomicUsize = AtomicUsize::new(0);
    static U_PLUS: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn doubles_u() -> i32 {
        let f: extern "C" fn() -> i32 = unsafe { std::mem::transmute(U_DOUBLE.load(SeqCst)) };
        f() * 2
    }
    extern "C" fn plus_one_u() -> i32 {
        let f: extern "C" fn() -> i32 = unsafe { std::mem::transmute(U_PLUS.load(SeqCst)) };
        f() + 1
    }

    fn call(at: usize) -> i32 {
        let f: extern "C" fn() -> i32 = unsafe { std::mem::transmute(at) };
        f()
    }

    /// DriveHUD first (int3 filler), then a causeway-shaped rider in front of it.
    #[test]
    fn drivehud_first_then_causeway() {
        let at = put(&JOB);
        assert_eq!(call(at), 21);
        // The trampoline must be known before the hook can be called: store it right away.
        let seen = now(at);
        let state = classify(at, &seen, &JOB, LEN).unwrap();
        assert_eq!(state, State::Free);
        let block = Block::make(at, doubles as *const () as usize, state, &JOB, LEN, 0).unwrap();
        T_DOUBLE.store(block.tramp(), SeqCst);
        install(at, &block, state, &seen, LEN).unwrap();
        assert_eq!(now(at)[5..7], [0xCC, 0xCC]);
        assert_eq!(now(at)[7..], JOB[7..]);
        assert_eq!(call(at), 42);
        // Then causeway-bank goes in front (it accepts the int3 shape) and leaves the job's bytes.
        let seen = now(at);
        assert!(matches!(classify(at, &seen, &JOB, LEN), Some(State::Ridden { filler: Filler::Int3, .. })));
        let state = classify(at, &seen, &JOB, LEN).unwrap();
        let block2 = Block::make(at, plus_one as *const () as usize, state, &JOB, LEN, 0).unwrap();
        T_PLUS.store(block2.tramp(), SeqCst);
        install(at, &block2, state, &seen, LEN).unwrap();
        let mut old = 0;
        unsafe {
            VirtualProtect(at as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old);
            std::ptr::copy_nonoverlapping(JOB[5..LEN].as_ptr(), (at + 5) as *mut u8, LEN - 5);
            VirtualProtect(at as *const _, 8, old, &mut old);
        }
        assert_eq!(call(at), 43, "the new rider first, then DriveHUD, then the job");
        // A DriveHUD started again (or a second copy) sees causeway's shape and would go in front.
        assert!(matches!(classify(at, &now(at), &JOB, LEN), Some(State::Ridden { filler: Filler::Prologue, .. })));
    }

    /// A causeway-shaped rider first, DriveHUD in front of it.
    #[test]
    fn causeway_first_then_drivehud() {
        let at = put(&JOB);
        // The first rider; its own trampoline published before it is called.
        let seen = now(at);
        let state = classify(at, &seen, &JOB, LEN).unwrap();
        let block = Block::make(at, plus_one_u as *const () as usize, state, &JOB, LEN, 0).unwrap();
        U_PLUS.store(block.tramp(), SeqCst);
        install(at, &block, state, &seen, LEN).unwrap();
        // causeway-bank's shape: its jump, then the job's own two bytes.
        let mut old = 0;
        unsafe {
            VirtualProtect(at as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old);
            std::ptr::copy_nonoverlapping(JOB[5..LEN].as_ptr(), (at + 5) as *mut u8, LEN - 5);
            VirtualProtect(at as *const _, 8, old, &mut old);
        }
        assert_eq!(call(at), 22);
        let seen = now(at);
        let state = classify(at, &seen, &JOB, LEN).unwrap();
        assert!(matches!(state, State::Ridden { filler: Filler::Prologue, .. }));
        let block2 = Block::make(at, doubles_u as *const () as usize, state, &JOB, LEN, 0).unwrap();
        U_DOUBLE.store(block2.tramp(), SeqCst);
        install(at, &block2, state, &seen, LEN).unwrap();
        assert_eq!(now(at)[5..7], [0xCC, 0xCC], "DriveHUD's shape again");
        assert_eq!(call(at), 44, "DriveHUD first, then the other rider, then the job");
    }

    #[test]
    fn a_changed_job_is_not_written() {
        let at = put(&JOB);
        let seen = now(at);
        let block = Block::make(at, doubles as *const () as usize, State::Free, &JOB, LEN, 0).unwrap();
        let mut stale = seen.clone();
        stale[10] ^= 0xFF;
        assert!(install(at, &block, State::Free, &stale, LEN).unwrap_err().contains("changed"));
        assert_eq!(now(at), seen, "untouched");
        block.free();
    }

    #[test]
    fn blocks_stay_near_and_above_the_floor() {
        let at = put(&JOB);
        let b = alloc_near(at, FLOOR).expect("a block");
        assert!(b >= FLOOR);
        assert!(i32::try_from(b as i64 - (at as i64 + 5)).is_ok());
        Block { at: b }.free();
        // A target under the floor gets nothing below the floor.
        assert!(alloc_near(0x2000_0000, FLOOR).is_none_or(|p| p >= FLOOR));
    }
}
