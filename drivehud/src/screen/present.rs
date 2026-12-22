//! DriveHUD on every picture vodka shows: inline hooks on DXGI's own `Present`, `Present1`,
//! `ResizeBuffers`, `ResizeBuffers1` and `SetColorSpace1` (in dxgi.dll, under Streamline's and any
//! other layer's proxies), so the gauge is drawn on each picture that reaches the screen, those that
//! frame generation makes too. The functions are found on a swap chain of our own, made on a WARP
//! device for a moment (as ViceHook does); no Direct3D 12 device is ever made here.
//!
//! At a present, the queue the swap chain presents on comes from the swap chain itself
//! (`GetDevice` gives a Direct3D 12 swap chain's queue), its device from the queue. One command list
//! a back buffer draws the gauge and the menu (`super::record`) and goes on that queue before the
//! picture is presented.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Foundation::{E_FAIL, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDeviceAndSwapChain, ID3D11Device, ID3D11DeviceContext};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW, GetModuleHandleW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, HRESULT, Interface, w};

use super::gpu::{Gpu, Kept, Lists, transition};

type PresentFn = unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT;
type Present1Fn = unsafe extern "system" fn(*mut c_void, u32, u32, *const DXGI_PRESENT_PARAMETERS) -> HRESULT;
type ResizeFn = unsafe extern "system" fn(*mut c_void, u32, u32, u32, DXGI_FORMAT, u32) -> HRESULT;
type Resize1Fn = unsafe extern "system" fn(*mut c_void, u32, u32, u32, DXGI_FORMAT, u32, *const u32, *const *mut c_void) -> HRESULT;
type ColorSpaceFn = unsafe extern "system" fn(*mut c_void, DXGI_COLOR_SPACE_TYPE) -> HRESULT;

static PRESENT: AtomicUsize = AtomicUsize::new(0);
static PRESENT1: AtomicUsize = AtomicUsize::new(0);
static RESIZE: AtomicUsize = AtomicUsize::new(0);
static RESIZE1: AtomicUsize = AtomicUsize::new(0);
static COLOR_SPACE: AtomicUsize = AtomicUsize::new(0);

/// Where DXGI's functions were when the inline hooks went on them (Present, Present1,
/// ResizeBuffers, ResizeBuffers1, SetColorSpace1): a swap chain whose table has those is caught
/// by the inline hooks.
static INLINE: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];
/// Top-level presents that came into our present detours (DXGI's own functions or a swap chain's table): a nested call from one into the other is not counted.
static CALLS: AtomicUsize = AtomicUsize::new(0);

/// The swap chains' colour spaces as set (the last one; vodka has one swap chain at a time).
static SPACE: Mutex<Option<(usize, i32)>> = Mutex::new(None);
/// The HDR10 colour space was set on the swap chain drawn on.
static PQ: AtomicBool = AtomicBool::new(false);
/// The count of presents drawn on, and of those that could not be.
static DRAWN: AtomicUsize = AtomicUsize::new(0);
static MISSED: AtomicUsize = AtomicUsize::new(0);
/// The last swap chain's buffer format (for the log).
static FORMAT: AtomicI32 = AtomicI32::new(0);

thread_local! {
    /// Inside our own present already (Present1 may call Present inside dxgi).
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// The graphics card drawn on (its device's LUID; for the log).
static CARD: AtomicU64 = AtomicU64::new(0);

/// The graphics card the game draws on, in words: its name, maker, memory and driver.
pub fn card() -> Option<String> {
    let luid = CARD.load(Ordering::Relaxed);
    let luid = windows::Win32::Foundation::LUID { LowPart: luid as u32, HighPart: (luid >> 32) as i32 };
    // SAFETY: plain queries.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().ok()?;
        let adapter: IDXGIAdapter = factory.EnumAdapterByLuid(luid).ok()?;
        let desc = adapter.GetDesc().ok()?;
        let name = String::from_utf16_lossy(&desc.Description);
        let driver = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).map(|v| format!("{}.{}.{}.{}", v >> 48, v >> 32 & 0xFFFF, v >> 16 & 0xFFFF, v & 0xFFFF)).unwrap_or_else(|_| "unknown".into());
        Some(format!("graphics card {} (maker {:#06x}, {} MB), driver {driver}", name.trim_end_matches('\0'), desc.VendorId, desc.DedicatedVideoMemory >> 20))
    }
}

/// Whether the swap chain's pictures are HDR10 (PQ, BT.2020).
pub fn pq() -> bool {
    PQ.load(Ordering::Relaxed)
}

/// How many presents were drawn on and missed.
pub fn counts() -> (usize, usize) {
    (DRAWN.load(Ordering::Relaxed), MISSED.load(Ordering::Relaxed))
}

/// How many calls came into our present detours.
pub fn calls() -> usize {
    CALLS.load(Ordering::Relaxed)
}

unsafe extern "system" fn probe_window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the default handling.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// The function at `slot` of a COM object's table.
unsafe fn slot(object: *mut c_void, slot: usize) -> usize {
    // SAFETY: as the caller says, a live object with at least `slot + 1` entries.
    unsafe { *(*(object as *const *const usize)).add(slot) }
}

/// The module an address lies in, for the log.
fn module_of(at: usize) -> Option<HMODULE> {
    let mut m = HMODULE::default();
    // SAFETY: a plain query.
    unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, windows::core::PCWSTR(at as *const u16), &mut m) }
        .ok()
        .map(|_| m)
}

/// Finds DXGI's swap chain functions and hooks them. Called once, early (before vodka makes its
/// swap chain at its first present).
pub fn start() -> Result<(), String> {
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    DONE.get_or_init(start_once).clone()
}

/// How Direct3D 11 is asked for the probe's device and swap chain (another way in the tests).
type Make = fn(D3D_DRIVER_TYPE, &DXGI_SWAP_CHAIN_DESC, &mut Option<IDXGISwapChain>, &mut Option<ID3D11Device>) -> windows::core::Result<()>;

fn make_d3d11(driver: D3D_DRIVER_TYPE, desc: &DXGI_SWAP_CHAIN_DESC, chain: &mut Option<IDXGISwapChain>, device: &mut Option<ID3D11Device>) -> windows::core::Result<()> {
    let mut context: Option<ID3D11DeviceContext> = None;
    // SAFETY: our own description and out pointers. The device and its context are asked for too:
    // a layer over Direct3D 11 (ReShade, for one) takes a call without them for a question about
    // feature levels and makes no swap chain at all.
    unsafe {
        D3D11CreateDeviceAndSwapChain(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(desc),
            Some(chain),
            Some(device),
            None,
            Some(&mut context),
        )
    }
}

/// The probe's swap chain, in its window: made on WARP or, failing that, on the card; if what was
/// asked made the device but gave no swap chain, made on the device's own factory.
fn probe_chain(make: Make, hwnd: HWND) -> Result<(IDXGISwapChain, ID3D11Device), String> {
    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC { Width: 8, Height: 8, Format: DXGI_FORMAT_R8G8B8A8_UNORM, ..Default::default() },
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        OutputWindow: hwnd,
        Windowed: true.into(),
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        ..Default::default()
    };
    let mut why = Vec::new();
    for (driver, name) in [(D3D_DRIVER_TYPE_WARP, "WARP"), (D3D_DRIVER_TYPE_HARDWARE, "card")] {
        let (mut chain, mut device) = (None, None);
        match make(driver, &desc, &mut chain, &mut device) {
            Err(e) => why.push(format!("{name}: {e}")),
            Ok(()) => match (chain, device) {
                (Some(chain), Some(device)) => return Ok((chain, device)),
                (None, Some(device)) => match chain_on(&device, &desc) {
                    Ok(chain) => return Ok((chain, device)),
                    Err(e) => why.push(format!("{name}: a device but no swap chain, none made on its factory ({e})")),
                },
                _ => why.push(format!("{name}: no device and no swap chain")),
            },
        }
    }
    Err(why.join("; "))
}

/// A swap chain made on the device's own factory.
fn chain_on(device: &ID3D11Device, desc: &DXGI_SWAP_CHAIN_DESC) -> windows::core::Result<IDXGISwapChain> {
    // SAFETY: plain queries on a live device; the description is ours.
    unsafe {
        let factory = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent::<IDXGIFactory>()?;
        let mut chain = None;
        factory.CreateSwapChain(device, desc, &mut chain).ok()?;
        chain.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
    }
}

/// The swap chain functions (`Present`, `Present1`, `ResizeBuffers`, `ResizeBuffers1`,
/// `SetColorSpace1`) and the factory's two ways of making one (`CreateSwapChainForHwnd`,
/// `CreateSwapChain`), read on a probe swap chain that is let go at once.
fn probe(make: Make) -> Result<[usize; 7], String> {
    // SAFETY: a window class and a window of our own, a device and swap chain made and let go at
    // once; their functions' addresses are read before that.
    unsafe {
        let class = w!("DriveHUDProbe");
        let wc = WNDCLASSW { lpfnWndProc: Some(probe_window), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class, w!(""), WS_POPUP, 0, 0, 8, 8, None, None, None, None).map_err(|e| format!("no probe window ({e})"))?;
        let result = probe_chain(make, hwnd).map_err(|e| format!("no probe swap chain ({e})")).and_then(|(chain, device)| {
            let raw = chain.as_raw();
            // The factory's two ways of making a swap chain, found on the one that made ours.
            let factory = chain.GetParent::<IDXGIFactory2>().map_err(|e| format!("no factory ({e})"))?;
            let f = factory.as_raw();
            let a = [slot(raw, 8), slot(raw, 22), slot(raw, 13), slot(raw, 39), slot(raw, 38), slot(f, 15), slot(f, 10)];
            drop(factory);
            drop(chain);
            drop(device);
            Ok(a)
        });
        let _ = DestroyWindow(hwnd);
        result
    }
}

/// The graphics layers between the program and the card that are not Windows' own (a dxgi.dll in
/// the game's folder, an overlay), for the log.
fn layers() -> Vec<String> {
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    let system = std::env::var("SystemRoot").map(|r| format!("{}\\system32\\", r.trim_end_matches('\\')).to_ascii_lowercase()).unwrap_or_default();
    let mut found = Vec::new();
    for (name, own) in [
        (w!("dxgi.dll"), true),
        (w!("d3d11.dll"), true),
        (w!("d3d12.dll"), true),
        (w!("dinput8.dll"), true),
        (w!("winmm.dll"), true),
        (w!("version.dll"), true),
        (w!("ReShade64.dll"), false),
        (w!("SpecialK64.dll"), false),
        (w!("RTSSHooks64.dll"), false),
        (w!("GameOverlayRenderer64.dll"), false),
        (w!("DiscordHook64.dll"), false),
        (w!("graphics-hook64.dll"), false),
    ] {
        // SAFETY: plain queries; the module's count is not changed.
        let Ok(m) = (unsafe { GetModuleHandleW(name) }) else { continue };
        let mut path = [0u16; 520];
        // SAFETY: our buffer.
        let len = unsafe { GetModuleFileNameW(Some(m), &mut path) } as usize;
        let path = String::from_utf16_lossy(&path[..len]);
        // Windows' own copy of a system DLL is no layer.
        if own && !system.is_empty() && path.to_ascii_lowercase().starts_with(&system) {
            continue;
        }
        found.push(path);
    }
    found
}

fn start_once() -> Result<(), String> {
    let layers = layers();
    if !layers.is_empty() {
        crate::log!("screen: graphics layers loaded: {}", layers.join(", "));
    }
    // Something not ready yet (a layer still starting) is given a few more seconds, asked often: a
    // port makes its swap chain less than a second after its mods are loaded.
    let mut tries = 0;
    let addresses = loop {
        match probe(make_d3d11) {
            Ok(a) => break a,
            Err(e) if tries < 25 => {
                if tries == 0 {
                    crate::log!("screen: {e}; trying again");
                }
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Err(e) => {
                let layers = self::layers();
                if !layers.is_empty() {
                    crate::log!("screen: graphics layers loaded now: {}", layers.join(", "));
                }
                return Err(e);
            }
        }
    };
    // SAFETY: a plain query.
    let dxgi = unsafe { GetModuleHandleW(w!("dxgi.dll")) }.ok();
    let in_dxgi = addresses.map(|at| dxgi.is_some() && module_of(at) == dxgi);
    for i in 0..5 {
        INLINE[i].store(addresses[i], Ordering::Release);
    }
    let names = ["Present", "Present1", "ResizeBuffers", "ResizeBuffers1", "SetColorSpace1", "CreateSwapChainForHwnd", "CreateSwapChain"];
    let detours: [*mut c_void; 7] = [
        present as *mut c_void,
        present1 as *mut c_void,
        resize as *mut c_void,
        resize1 as *mut c_void,
        color_space as *mut c_void,
        create_for_hwnd as *mut c_void,
        create as *mut c_void,
    ];
    let keep = [&PRESENT, &PRESENT1, &RESIZE, &RESIZE1, &COLOR_SPACE, &CREATE_FOR_HWND, &CREATE];
    for i in 0..7 {
        // SAFETY: the start of DXGI's own function (or of a hook already on it), and ours has its
        // signature.
        unsafe { crate::hooks::hook(addresses[i] as *mut c_void, detours[i], &keep[i]) }.map_err(|e| format!("{}: {e}", names[i]))?;
        if !in_dxgi[i] {
            crate::log!("screen: {} is not in dxgi.dll (another layer hooked its table first): hooked where it is", names[i]);
        }
    }
    crate::log!("screen: DXGI's presentation is hooked");
    Ok(())
}

// ---- The swap chain's own table ---------------------------------------------------------------

/// A swap chain whose table was copied, with ours put in place of its Present, Present1 and
/// resizes: a layer between the game and DXGI (Streamline's frame generation) copied DXGI's table
/// and put its own functions in those entries, so DXGI's own are never called and the inline hooks
/// on them are never reached.
struct Proxied {
    /// The swap chain (its address; no reference is held).
    object: usize,
    /// The table now in it: the copy, with ours in those entries.
    table: usize,
    /// The table copied (kept alive: the original functions are read from it at each call).
    original: usize,
}

static PROXIED: Mutex<Vec<Proxied>> = Mutex::new(Vec::new());
/// The most entries of a swap chain's table copied (IDXGISwapChain4 has 39).
const TABLE_MAX: usize = 64;

/// The file name of the module an address lies in (for the log).
fn module_name(at: usize) -> String {
    let Some(m) = module_of(at) else { return "an unknown module".into() };
    let mut path = [0u16; 520];
    // SAFETY: our buffer.
    let len = unsafe { GetModuleFileNameW(Some(m), &mut path) } as usize;
    let path = String::from_utf16_lossy(&path[..len]);
    path.rsplit('\\').next().unwrap_or(&path).into()
}

/// How many bytes can be read from `at` on (0: not committed, or not to be read).
fn readable(at: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};
    if at == 0 {
        return 0;
    }
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query about an address; the answer is ours.
    let known = unsafe { VirtualQuery(at as *const c_void, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
    if known && m.State == MEM_COMMIT && m.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 { m.BaseAddress as usize + m.RegionSize - at } else { 0 }
}

/// Whether the trace lines are on (DRIVEHUD_TRACE=1).
fn trace() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DRIVEHUD_TRACE").is_some_and(|v| v == "1"))
}

/// Says a trace line once per (object, reason); only when [trace] is on.
fn said_once(object: usize, reason: &'static str, text: impl FnOnce() -> String) {
    static SAID: Mutex<Vec<(usize, &'static str)>> = Mutex::new(Vec::new());
    if !trace() {
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    if said.contains(&(object, reason)) || said.len() >= 256 {
        return;
    }
    said.push((object, reason));
    drop(said);
    crate::log!("screen: trace: {}", text());
}

/// Hooks one interface pointer's table: a copy of it, with our Present, Present1, ResizeBuffers
/// and ResizeBuffers1 in it, and the interface's table pointer to the copy. A table that is ours
/// already is left as it is. A DXGI table is hooked as well: the present that comes through the
/// copy is let through the inline hook's depth guard, so the gauge is drawn on once.
fn hook_one(what: &str, this: *mut c_void) {
    let object = this as usize;
    if object < 0x10000 || object % size_of::<usize>() != 0 {
        said_once(object, "misaligned", || format!("{what} at {object:#x}: not an aligned COM interface; not hooked"));
        return;
    }
    // SAFETY: the caller says this is a live swap chain interface; its first word is its table.
    let table = unsafe { *(object as *const usize) };
    if table == 0 {
        said_once(object, "no-table", || format!("{what} at {object:#x}: its table is null; not hooked"));
        return;
    }
    let bytes = readable(table);
    let n = (bytes / size_of::<usize>()).min(TABLE_MAX);
    if n < 40 {
        let present = if n > 8 { unsafe { *((table as *const usize).add(8)) } } else { 0 };
        said_once(object, "short-table", || {
            format!("{what} at {object:#x}: table {table:#x} has {bytes} readable bytes ({n} entries), slot 8 {present:#x} ({}); not hooked", module_name(present))
        });
        return;
    }
    // SAFETY: at least 40 entries are readable from the table.
    let (present, present1) = unsafe { (*((table as *const usize).add(8)), *((table as *const usize).add(22))) };
    if present == table_present as *mut c_void as usize {
        said_once(object, "ours", || format!("{what} at {object:#x}: table {table:#x} already has our Present; not hooked again"));
        return;
    }
    if present == 0 {
        said_once(object, "null-present", || format!("{what} at {object:#x}: table {table:#x} slot 8 is null; not hooked"));
        return;
    }
    if PROXIED.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|p| p.object == object && p.table == table) {
        return;
    }
    // SAFETY: the table has at least 40 entries and they are readable; the copy is ours.
    let mut copy = unsafe { std::slice::from_raw_parts(table as *const usize, n) }.to_vec();
    copy[8] = table_present as *mut c_void as usize;
    copy[22] = table_present1 as *mut c_void as usize;
    copy[13] = table_resize as *mut c_void as usize;
    copy[39] = table_resize1 as *mut c_void as usize;
    let ours = Vec::leak(copy).as_mut_ptr() as usize;
    {
        let mut known = PROXIED.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|p| p.object != object);
        known.push(Proxied { object, table: ours, original: table });
    }
    // The interface's table pointer: its own memory, made writable for the write, then as it was.
    let swapped = unsafe {
        let mut was = 0u32;
        if windows_sys::Win32::System::Memory::VirtualProtect(object as *const c_void, size_of::<usize>(), windows_sys::Win32::System::Memory::PAGE_READWRITE, &mut was) != 0 {
            *(object as *mut usize) = ours;
            let mut back = 0u32;
            windows_sys::Win32::System::Memory::VirtualProtect(object as *const c_void, size_of::<usize>(), was, &mut back);
            true
        } else {
            false
        }
    };
    if swapped {
        let inline_present = INLINE[0].load(Ordering::Acquire);
        crate::log!("screen: hooked table at {ours:#x} ({what}, Present in {})", module_name(present));
        if inline_present == 0 || present != inline_present {
            crate::log!("screen: Present is proxied ({}), hooked on the swap chain's vtable", module_name(present));
        }
        if trace() {
            crate::log!(
                "screen: trace: hooked {what} at {object:#x}: table {table:#x} -> {ours:#x}; slot8 {present:#x} ({}) [inline {inline_present:#x}], slot22 {present1:#x} ({}) [inline {:#x}], readable {bytes} bytes",
                module_name(present), module_name(present1), INLINE[1].load(Ordering::Acquire)
            );
        }
    } else {
        PROXIED.lock().unwrap_or_else(PoisonError::into_inner).retain(|p| p.object != object);
        crate::log!("screen: the swap chain's table could not be written: {what} at {object:#x} not hooked (Present in {})", module_name(present));
    }
}

/// Puts our Present, Present1, ResizeBuffers and ResizeBuffers1 on the swap chain's tables: the
/// interface pointer this is, and each interface version it can be queried for (a layer's proxy,
/// such as Streamline's, may put each on a table of its own). Does nothing when the table of this
/// is ours already.
fn hook_table(this: *mut c_void) {
    if this.is_null() {
        return;
    }
    let object = this as usize;
    // SAFETY: the caller says this is a live swap chain interface; its first word is its table.
    let table = unsafe { *(object as *const usize) };
    if table != 0 && unsafe { *((table as *const usize).add(8)) } == table_present as *mut c_void as usize {
        said_once(object, "already", || format!("this={object:#x}: table {table:#x} is ours already"));
        return;
    }
    // The object's interface versions, each with its own table possibly.
    let mut interfaces: Vec<(&'static str, *mut c_void)> = vec![("the swap chain", this)];
    // SAFETY: a live COM object; each interface queried is let go at once (the caller holds one).
    unsafe {
        if let Some(unknown) = windows::core::IUnknown::from_raw_borrowed(&this) {
            if let Ok(one) = unknown.cast::<IDXGISwapChain>() {
                interfaces.push(("IDXGISwapChain", one.as_raw()));
            }
            if let Ok(one) = unknown.cast::<IDXGISwapChain1>() {
                interfaces.push(("IDXGISwapChain1", one.as_raw()));
            }
            if let Ok(one) = unknown.cast::<IDXGISwapChain2>() {
                interfaces.push(("IDXGISwapChain2", one.as_raw()));
            }
            if let Ok(one) = unknown.cast::<IDXGISwapChain3>() {
                interfaces.push(("IDXGISwapChain3", one.as_raw()));
            }
            if let Ok(one) = unknown.cast::<IDXGISwapChain4>() {
                interfaces.push(("IDXGISwapChain4", one.as_raw()));
            }
        }
    }
    for (what, at) in interfaces {
        hook_one(what, at);
    }
}

/// The function the swap chain `this` had at `slot` before its table was copied (0: not one of
/// ours).
fn original_slot(this: *mut c_void, slot: usize) -> usize {
    let known = PROXIED.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(p) = known.iter().find(|p| p.object == this as usize) else { return 0 };
    if slot >= TABLE_MAX {
        return 0;
    }
    // SAFETY: the copied table is alive (leaked) with at least 40 entries.
    unsafe { *((p.original as *const usize).add(slot)) }
}

/// The table's Present and Present1: said the first time each comes in (for the log).
static TABLE_SAID: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

unsafe extern "system" fn table_present(this: *mut c_void, interval: u32, flags: u32) -> HRESULT {
    // Held until the original is through: it may call our other detours in its turn.
    let depth = Depth::enter();
    if depth.is_some() {
        CALLS.fetch_add(1, Ordering::Relaxed);
        on_present(this, flags);
    }
    let original = original_slot(this, 8);
    if original == 0 {
        return E_FAIL;
    }
    if !TABLE_SAID[0].swap(true, Ordering::Relaxed) {
        crate::log!("screen: table_present ran (first time): this={:#x}, original Present={:#x} ({})", this as usize, original, module_name(original));
    }
    // SAFETY: the function the swap chain's table had there, with what it was given.
    unsafe { std::mem::transmute::<usize, PresentFn>(original)(this, interval, flags) }
}

unsafe extern "system" fn table_present1(this: *mut c_void, interval: u32, flags: u32, params: *const DXGI_PRESENT_PARAMETERS) -> HRESULT {
    let depth = Depth::enter();
    if depth.is_some() {
        CALLS.fetch_add(1, Ordering::Relaxed);
        on_present(this, flags);
    }
    let original = original_slot(this, 22);
    if original == 0 {
        return E_FAIL;
    }
    if !TABLE_SAID[1].swap(true, Ordering::Relaxed) {
        crate::log!("screen: table_present1 ran (first time): this={:#x}, original Present1={:#x} ({})", this as usize, original, module_name(original));
    }
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, Present1Fn>(original)(this, interval, flags, params) }
}

unsafe extern "system" fn table_resize(this: *mut c_void, count: u32, w: u32, h: u32, format: DXGI_FORMAT, flags: u32) -> HRESULT {
    forget(this);
    let original = original_slot(this, 13);
    if original == 0 {
        return E_FAIL;
    }
    // SAFETY: the function the swap chain's table had there, with what it was given.
    let r = unsafe { std::mem::transmute::<usize, ResizeFn>(original)(this, count, w, h, format, flags) };
    if r.is_ok() {
        // After a resize a layer may have put a new table in: checked (and hooked) again.
        hook_table(this);
    }
    r
}

unsafe extern "system" fn table_resize1(this: *mut c_void, count: u32, w: u32, h: u32, format: DXGI_FORMAT, flags: u32, masks: *const u32, queues: *const *mut c_void) -> HRESULT {
    forget(this);
    let original = original_slot(this, 39);
    if original == 0 {
        return E_FAIL;
    }
    // SAFETY: as above.
    let r = unsafe { std::mem::transmute::<usize, Resize1Fn>(original)(this, count, w, h, format, flags, masks, queues) };
    if r.is_ok() {
        hook_table(this);
    }
    r
}

// ---- The detours -------------------------------------------------------------------------------

unsafe extern "system" fn present(this: *mut c_void, interval: u32, flags: u32) -> HRESULT {
    hook_table(this);
    // Held until the original is through: it may call `Present1` in its turn.
    let depth = Depth::enter();
    if depth.is_some() {
        CALLS.fetch_add(1, Ordering::Relaxed);
        on_present(this, flags);
    }
    // SAFETY: the original, with what it was given.
    unsafe { std::mem::transmute::<usize, PresentFn>(PRESENT.load(Ordering::Acquire))(this, interval, flags) }
}

unsafe extern "system" fn present1(this: *mut c_void, interval: u32, flags: u32, params: *const DXGI_PRESENT_PARAMETERS) -> HRESULT {
    hook_table(this);
    let depth = Depth::enter();
    if depth.is_some() {
        CALLS.fetch_add(1, Ordering::Relaxed);
        on_present(this, flags);
    }
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, Present1Fn>(PRESENT1.load(Ordering::Acquire))(this, interval, flags, params) }
}

unsafe extern "system" fn resize(this: *mut c_void, count: u32, w: u32, h: u32, format: DXGI_FORMAT, flags: u32) -> HRESULT {
    forget(this);
    // SAFETY: as above.
    let r = unsafe { std::mem::transmute::<usize, ResizeFn>(RESIZE.load(Ordering::Acquire))(this, count, w, h, format, flags) };
    if r.is_ok() {
        hook_table(this);
    }
    r
}

unsafe extern "system" fn resize1(this: *mut c_void, count: u32, w: u32, h: u32, format: DXGI_FORMAT, flags: u32, masks: *const u32, queues: *const *mut c_void) -> HRESULT {
    forget(this);
    // SAFETY: as above.
    let r = unsafe { std::mem::transmute::<usize, Resize1Fn>(RESIZE1.load(Ordering::Acquire))(this, count, w, h, format, flags, masks, queues) };
    if r.is_ok() {
        hook_table(this);
    }
    r
}

type CreateForHwndFn = unsafe extern "system" fn(*mut c_void, *mut c_void, HWND, *const c_void, *const c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type CreateFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *const c_void, *mut *mut c_void) -> HRESULT;
static CREATE_FOR_HWND: AtomicUsize = AtomicUsize::new(0);
static CREATE: AtomicUsize = AtomicUsize::new(0);

/// The queue each swap chain was made with (a Direct3D 12 swap chain's "device"), by its address;
/// the last few.
static QUEUES: Mutex<Vec<(usize, ID3D12CommandQueue)>> = Mutex::new(Vec::new());

fn made(device: *mut c_void, out: *mut *mut c_void) {
    if device.is_null() || out.is_null() {
        return;
    }
    // SAFETY: the device given and the swap chain made, both alive here.
    let chain = unsafe { *out } as usize;
    // A table a layer put its own Present and Present1 in (Streamline's frame generation).
    hook_table(chain as *mut c_void);
    // A new swap chain may lie where an old one did: nothing known of that one holds for it.
    UNKNOWN.store(0, Ordering::Release);
    {
        let mut kept = CHAIN.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.as_ref().is_some_and(|c| c.at == chain) {
            set_backs(&[]);
            if let Some(mut old) = kept.take() {
                old.lists.idle();
            }
        }
    }
    {
        let mut space = SPACE.lock().unwrap_or_else(PoisonError::into_inner);
        if space.is_some_and(|(at, _)| at == chain) {
            *space = None;
        }
    }
    let Some(device) = (unsafe { windows::core::IUnknown::from_raw_borrowed(&device) }) else { return };
    match device.cast::<ID3D12CommandQueue>() {
        Ok(queue) => {
            let mut q = QUEUES.lock().unwrap_or_else(PoisonError::into_inner);
            q.retain(|(at, _)| *at != chain);
            if q.len() >= 4 {
                q.remove(0);
            }
            q.push((chain, queue));
            crate::log!("screen: a swap chain made on a Direct3D 12 queue");
        }
        Err(_) => crate::log!("screen: a swap chain made on another device than a Direct3D 12 queue (not drawn on)"),
    }
}

unsafe extern "system" fn create_for_hwnd(
    this: *mut c_void,
    device: *mut c_void,
    hwnd: HWND,
    desc: *const c_void,
    full: *const c_void,
    output: *mut c_void,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the original, with what it was given.
    let r = unsafe { std::mem::transmute::<usize, CreateForHwndFn>(CREATE_FOR_HWND.load(Ordering::Acquire))(this, device, hwnd, desc, full, output, out) };
    if r.is_ok() {
        made(device, out);
    }
    r
}

unsafe extern "system" fn create(this: *mut c_void, device: *mut c_void, desc: *const c_void, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: as above.
    let r = unsafe { std::mem::transmute::<usize, CreateFn>(CREATE.load(Ordering::Acquire))(this, device, desc, out) };
    if r.is_ok() {
        made(device, out);
    }
    r
}

unsafe extern "system" fn color_space(this: *mut c_void, space: DXGI_COLOR_SPACE_TYPE) -> HRESULT {
    // SAFETY: as above.
    let r = unsafe { std::mem::transmute::<usize, ColorSpaceFn>(COLOR_SPACE.load(Ordering::Acquire))(this, space) };
    if r.is_ok() {
        *SPACE.lock().unwrap_or_else(PoisonError::into_inner) = Some((this as usize, space.0));
        crate::log!("screen: the swap chain's colour space is {}", space.0);
        // The first sight of a swap chain a layer made: its making never came through DXGI's own
        // functions, so `made` did not see it.
        hook_table(this);
    }
    r
}

/// Counts our own way through presents on this thread.
struct Depth;
impl Depth {
    fn enter() -> Option<Depth> {
        DEPTH.with(|d| if d.get() > 0 { None } else { d.set(1); Some(Depth) })
    }
}
impl Drop for Depth {
    fn drop(&mut self) {
        DEPTH.with(|d| d.set(0));
    }
}

// ---- Drawing at a present ----------------------------------------------------------------------

/// What is kept for the swap chain drawn on.
struct Chain {
    /// The swap chain's address (identity only; no reference is held).
    at: usize,
    gpu: Gpu,
    lists: Lists,
    buffers: u32,
    /// The screen's colour space as it was first drawn on, for one whose own was set before
    /// DriveHUD was there.
    screen: Option<i32>,
}

static CHAIN: Mutex<Option<Chain>> = Mutex::new(None);

/// The addresses of the swap chain's buffers, for [`copy_resource`]. Only their addresses: with one
/// of its buffers held, a swap chain that was let go lives on, and Windows makes no other on its
/// window.
static BACKS: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
/// The buffer the gauge was last drawn on under the game's interface (0: none since the last
/// present).
static UNDER: AtomicUsize = AtomicUsize::new(0);
/// Presents in a row with nothing to draw, and after how many what was drawn from is let go.
static IDLE: AtomicU32 = AtomicU32::new(0);
const IDLE_PRESENTS: u32 = 240;
/// The swap chain whose queue could not be found (0: none).
static UNKNOWN: AtomicUsize = AtomicUsize::new(0);
/// When finding it was last tried (ms since DriveHUD started): tried again after two seconds.
static UNKNOWN_AT: AtomicU64 = AtomicU64::new(0);
/// Presents with the gauge drawn under the interface.
static UNDER_COUNT: AtomicUsize = AtomicUsize::new(0);

fn set_backs(backs: &[usize]) {
    for (i, b) in BACKS.iter().enumerate() {
        b.store(backs.get(i).copied().unwrap_or(0), Ordering::Release);
    }
}

/// How many presents had the gauge under the game's interface.
pub fn under_count() -> usize {
    UNDER_COUNT.load(Ordering::Relaxed)
}

/// Before a resize: the card done with our lists, nothing of the old buffers kept.
fn forget(this: *mut c_void) {
    let mut chain = CHAIN.lock().unwrap_or_else(PoisonError::into_inner);
    if chain.as_ref().is_some_and(|c| c.at == this as usize) {
        set_backs(&[]);
        if let Some(mut c) = chain.take() {
            c.lists.idle();
        }
    }
}

/// Says once every few seconds why a swap chain is not drawn on.
static MISSED_SAID: AtomicU64 = AtomicU64::new(0);
fn missed(this: *mut c_void, why: &str) {
    let now = now_ms();
    let last = MISSED_SAID.load(Ordering::Relaxed);
    if now.saturating_sub(last) >= 5000 && MISSED_SAID.compare_exchange(last, now, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
        crate::log!("screen: the swap chain at {:#x} is not drawn on: {why}", this as usize);
    }
}

fn on_present(this: *mut c_void, flags: u32) {
    // DXGI_PRESENT_TEST shows nothing.
    if flags & 1 != 0 || !super::shown() {
        UNDER.store(0, Ordering::Relaxed);
        // On foot or in a menu: what the last gauges drew from is let go once their lists have long run.
        if IDLE.fetch_add(1, Ordering::Relaxed) == IDLE_PRESENTS {
            UNDER_HELD.lock().unwrap_or_else(PoisonError::into_inner).clear();
        }
        return;
    }
    IDLE.store(0, Ordering::Relaxed);
    if draw(this) {
        DRAWN.fetch_add(1, Ordering::Relaxed);
    } else if MISSED.fetch_add(1, Ordering::Relaxed) % 600 == 0 {
        crate::log!("screen: a present not drawn on ({} so far)", MISSED.load(Ordering::Relaxed));
    }
}

fn draw(this: *mut c_void) -> bool {
    // A layer's own table (Streamline's frame generation): put the same hook on its entries.
    hook_table(this);
    // SAFETY: `this` is the swap chain being presented, alive through the call; borrowed, not
    // released.
    let Some(chain) = (unsafe { IDXGISwapChain::from_raw_borrowed(&this) }) else { return false };
    let Ok(chain3) = chain.cast::<IDXGISwapChain3>() else {
        missed(this, "it has no IDXGISwapChain3");
        return false;
    };
    // SAFETY: plain queries on a live swap chain.
    let Ok(desc) = (unsafe { chain3.GetDesc1() }) else {
        missed(this, "GetDesc1 failed");
        return false;
    };
    // A swap chain whose queue was not found is tried again after two seconds, not given up.
    if UNKNOWN.load(Ordering::Acquire) == this as usize && now_ms().saturating_sub(UNKNOWN_AT.load(Ordering::Acquire)) < 2000 {
        return false;
    }
    let mut kept = CHAIN.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.as_ref().is_none_or(|c| c.at != this as usize || c.buffers != desc.BufferCount) {
        set_backs(&[]);
        if let Some(mut old) = kept.take() {
            old.lists.idle();
        }
        *kept = attach(&chain3, this as usize, desc.BufferCount);
        if kept.is_none() {
            if UNKNOWN.load(Ordering::Acquire) != this as usize {
                UNKNOWN.store(this as usize, Ordering::Release);
                UNKNOWN_AT.store(now_ms(), Ordering::Release);
            }
            return false;
        }
    }
    let Some(c) = kept.as_mut() else { return false };
    OUT_FORMAT.store(desc.Format.0, Ordering::Release);
    OUT_W.store(desc.Width, Ordering::Release);
    OUT_H.store(desc.Height, Ordering::Release);
    let space = SPACE.lock().unwrap_or_else(PoisonError::into_inner).filter(|(at, _)| *at == this as usize).map(|(_, s)| s).or(c.screen);
    PQ.store(desc.Format == DXGI_FORMAT_R10G10B10A2_UNORM && space == Some(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020.0), Ordering::Relaxed);
    if FORMAT.swap(desc.Format.0, Ordering::Relaxed) != desc.Format.0 {
        crate::log!("screen: drawing on {}x{} pictures, format {}, {} buffers{}", desc.Width, desc.Height, desc.Format.0, desc.BufferCount, if pq() { ", HDR10" } else { "" });
    }
    // SAFETY: plain queries; the buffer is held only through this present.
    let index = unsafe { chain3.GetCurrentBackBufferIndex() } as usize;
    let Ok(back) = (unsafe { chain3.GetBuffer::<ID3D12Resource>(index as u32) }) else {
        missed(this, "GetBuffer failed");
        return false;
    };
    // A look's answer, once vodka's list with its copies has run.
    super::aside::answer();
    // Drawn under the game's interface already ([`copy_resource`]), on this buffer or, with
    // Streamline's frame generation, on vodka's own: only the menu is left.
    let under = UNDER.swap(0, Ordering::AcqRel) == back.as_raw() as usize || proxied_just_now();
    if under {
        UNDER_COUNT.fetch_add(1, Ordering::Relaxed);
        if !super::menu_shown() {
            return true;
        }
    }
    if !c.lists.open(index) {
        return false;
    }
    let list = c.lists.list.clone();
    // SAFETY: an open list; the back buffer is in the present state between presents.
    unsafe { list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST)]) };
    let keep = super::record(&c.gpu, &list, &back, desc.Format, desc.Width, desc.Height, !under);
    // SAFETY: as above.
    unsafe { list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT)]) };
    c.lists.send(index, keep)
}

/// The queue a swap chain made before DriveHUD was there presents on. It has it in itself and tells
/// it no one (`GetDevice` knows the device only): found by its table of functions, which is that of
/// every queue of its device.
fn queue_in(chain: &IDXGISwapChain3) -> windows::core::Result<ID3D12CommandQueue> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};
    const WORD: usize = size_of::<usize>();
    // The bytes that can be read from `at` on.
    let readable = |at: usize| {
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query about an address; the answer is ours.
        let known = unsafe { VirtualQuery(at as *const c_void, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
        if known && m.State == MEM_COMMIT && m.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 { m.BaseAddress as usize + m.RegionSize - at } else { 0 }
    };
    // SAFETY: plain queries and creation; a queue of our own, only for its table.
    let (device, table) = unsafe {
        let device = chain.GetDevice::<ID3D12Device>()?;
        let own: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })?;
        let table = *(own.as_raw() as *const usize);
        (device, table)
    };
    let from = chain.as_raw() as usize;
    for at in (from..from + readable(from).min(0x400)).step_by(WORD) {
        // SAFETY: readable, as asked just now.
        let object = unsafe { *(at as *const usize) };
        // SAFETY: as above.
        if object == 0 || object % WORD != 0 || readable(object) < WORD || unsafe { *(object as *const usize) } != table {
            continue;
        }
        let raw = object as *mut c_void;
        // SAFETY: an object with a queue's table, held by the live swap chain; borrowed, then a
        // reference of our own.
        let Some(queue) = (unsafe { ID3D12CommandQueue::from_raw_borrowed(&raw) }) else { continue };
        let mut its: Option<ID3D12Device> = None;
        // SAFETY: a plain query.
        if unsafe { queue.GetDevice(&mut its) }.is_ok() && its.is_some_and(|d| d == device) {
            return Ok(queue.clone());
        }
    }
    Err(windows::Win32::Foundation::E_NOINTERFACE.into())
}

/// The colour space of the screen a swap chain shows on.
fn screen_space(chain: &IDXGISwapChain3) -> Option<i32> {
    // SAFETY: plain queries on live objects.
    unsafe { chain.GetContainingOutput().ok()?.cast::<IDXGIOutput6>().ok()?.GetDesc1().ok().map(|d| d.ColorSpace.0) }
}

/// Gets what drawing on this swap chain needs: the queue it presents on, the queue's device, our
/// lists.
fn attach(chain: &IDXGISwapChain3, at: usize, buffers: u32) -> Option<Chain> {
    // The queue it was made with; for one made before DriveHUD was there, the one it has in it.
    let known = QUEUES.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(c, _)| *c == at).map(|(_, q)| q.clone());
    let queue: ID3D12CommandQueue = match known {
        Some(q) => q,
        None => match queue_in(chain) {
            Ok(q) => {
                crate::log!("screen: the swap chain was made before DriveHUD was there: its queue is found in it");
                q
            }
            Err(e) => {
                if UNKNOWN.load(Ordering::Acquire) != at {
                    crate::log!("screen: the queue of this swap chain is not known ({e}): nothing drawn on it yet (tried again in two seconds)");
                }
                UNKNOWN.store(at, Ordering::Release);
                UNKNOWN_AT.store(now_ms(), Ordering::Release);
                return None;
            }
        },
    };
    // SAFETY: as above.
    let desc = unsafe { queue.GetDesc() };
    if desc.Type != D3D12_COMMAND_LIST_TYPE_DIRECT {
        crate::log!("screen: the swap chain's queue is not a direct one ({}): nothing drawn", desc.Type.0);
        return None;
    }
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: as above.
    if let Err(e) = unsafe { queue.GetDevice(&mut device) } {
        crate::log!("screen: no device for the queue ({e})");
        return None;
    }
    let device = device?;
    // SAFETY: a plain query.
    let luid = unsafe { device.GetAdapterLuid() };
    CARD.store(u64::from(luid.LowPart) | (luid.HighPart as u32 as u64) << 32, Ordering::Relaxed);
    let gpu = Gpu::new(device.clone()).inspect_err(|e| crate::log!("screen: no views ({e})")).ok()?;
    let lists = Lists::new(&device, queue, buffers).inspect_err(|e| crate::log!("screen: no command lists ({e})")).ok()?;
    // SAFETY: plain queries; the buffers are let go at once.
    let backs: Vec<usize> = (0..buffers).filter_map(|i| unsafe { chain.GetBuffer::<ID3D12Resource>(i) }.ok()).map(|b| b.as_raw() as usize).collect();
    set_backs(&backs);
    hook_copy(&device);
    crate::log!("screen: drawing on the port's swap chain ({buffers} buffers)");
    Some(Chain { at, gpu, lists, buffers, screen: screen_space(chain) })
}

// ---- Under the game's interface ------------------------------------------------------------

type CopyFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void);
static COPY: AtomicUsize = AtomicUsize::new(0);
/// What the gauges drawn under the interface drew from (the lists are vodka's).
static UNDER_HELD: Mutex<Kept<ID3D12Resource>> = Mutex::new(Kept::new());
const UNDER_KEPT: std::time::Duration = std::time::Duration::from_secs(2);

/// Hooks the command lists' `CopyResource` (slot 17), found on a list of our own on the game's
/// device. vodka puts each picture into the swap chain's buffer with it, and then draws the game's
/// interface over it: the gauge drawn right after the copy is under the interface, as it was inside
/// vodka up to v1.3.3, so what the game shows in its corner (choices, a call) is over the gauge.
fn hook_copy(device: &ID3D12Device) {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        // SAFETY: a list of our own, only for its table; let go at once.
        let found = unsafe {
            device
                .CreateCommandAllocator::<ID3D12CommandAllocator>(D3D12_COMMAND_LIST_TYPE_DIRECT)
                .and_then(|a| device.CreateCommandList::<_, _, ID3D12GraphicsCommandList>(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &a, None))
                .map(|l| {
                    let at = (slot(l.as_raw(), 17), slot(l.as_raw(), 26));
                    let _ = l.Close();
                    at
                })
        };
        match found {
            Ok((copy, barrier)) => {
                // The barrier first: a copy hooked without it would wait for a second copy forever.
                match unsafe { crate::hooks::hook(barrier as *mut c_void, resource_barrier as *mut c_void, &BARRIER) } {
                    Ok(()) => {}
                    Err(e) => {
                        crate::log!("screen: ResourceBarrier not hooked ({e}): the gauge is drawn over the interface");
                        return;
                    }
                }
                match unsafe { crate::hooks::hook(copy as *mut c_void, copy_resource as *mut c_void, &COPY) } {
                    Ok(()) => {
                        crate::log!("screen: CopyResource hooked: the gauge goes under the game's interface");
                    }
                    Err(e) => crate::log!("screen: CopyResource not hooked ({e}): the gauge is drawn over the interface"),
                }
            }
            Err(e) => crate::log!("screen: no list to find CopyResource ({e}): the gauge is drawn over the interface"),
        }
    });
}

/// The swap chain's size and format as last presented, for the hooks on vodka's lists.
static OUT_W: AtomicU32 = AtomicU32::new(0);
static OUT_H: AtomicU32 = AtomicU32::new(0);
static OUT_FORMAT: AtomicI32 = AtomicI32::new(0);
/// When the gauge was last drawn under the interface on a buffer of vodka's own that is no buffer
/// of the swap chain's (ms since DriveHUD started; 0: never), and how often.
static PROXY_AT: AtomicU64 = AtomicU64::new(0);
static PROXY_COUNT: AtomicUsize = AtomicUsize::new(0);
/// That buffer.
static PROXY: AtomicUsize = AtomicUsize::new(0);
/// What the gauges drawn under the interface are recorded with: views of their own, so that a
/// present on another thread at the same time does not share them.
static UNDER_GPU: Mutex<Option<(usize, Gpu)>> = Mutex::new(None);
/// The buffer (and the list) whose look's first copy waits for its second.
static PENDING: AtomicUsize = AtomicUsize::new(0);
static PENDING_LIST: AtomicUsize = AtomicUsize::new(0);

fn now_ms() -> u64 {
    crate::log::since_start().as_millis() as u64 + 1
}

/// Whether the gauge went under the interface on a buffer of vodka's own just now: with
/// Streamline's frame generation the swap chain vodka draws on is Streamline's, and its buffers are
/// not those presented here.
fn proxied_just_now() -> bool {
    let at = PROXY_AT.load(Ordering::Acquire);
    // A second: after a hitch the pictures made from the last one have the gauge on them still.
    at != 0 && now_ms().saturating_sub(at) < 1000
}

/// Whether a texture made as `made` can be drawn on as `format`: the same, or the same without a type.
fn seen_as(made: DXGI_FORMAT, format: DXGI_FORMAT) -> bool {
    let typeless = match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => DXGI_FORMAT_R8G8B8A8_TYPELESS,
        DXGI_FORMAT_B8G8R8A8_UNORM => DXGI_FORMAT_B8G8R8A8_TYPELESS,
        DXGI_FORMAT_R10G10B10A2_UNORM => DXGI_FORMAT_R10G10B10A2_TYPELESS,
        DXGI_FORMAT_R16G16B16A16_FLOAT => DXGI_FORMAT_R16G16B16A16_TYPELESS,
        _ => return false,
    };
    made == format || made == typeless
}

/// Whose code a frame of the stack is in.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Whose {
    /// DriveHUD's own, or Direct3D's.
    Passed,
    /// The program itself (the port).
    App,
    /// A maker of frames, whose copies are of finished pictures.
    Maker,
    /// Another module, at this address.
    Layer(usize),
}

/// What a module's file says of it.
fn whose_file(file: &str, module: usize) -> Whose {
    match file {
        "d3d12.dll" | "d3d12core.dll" | "d3d12sdklayers.dll" | "sl.interposer.dll" => Whose::Passed,
        _ if ["sl.", "nvngx", "_nvngx", "amd_fidelityfx", "ffx_", "libxe"].iter().any(|p| file.starts_with(p)) => Whose::Maker,
        _ => Whose::Layer(module),
    }
}

/// Whether the program asked, by the frames from the call up: nothing but Direct3D between, or layers
/// that hand each call on (ReShade, another mod's hook) in one frame each. One with more to it than
/// that is at work of its own.
fn asked_by_the_app(frames: impl IntoIterator<Item = Whose>) -> bool {
    let mut layers = Vec::new();
    for whose in frames {
        match whose {
            Whose::Passed => {}
            Whose::App => return true,
            Whose::Maker => return false,
            Whose::Layer(m) if layers.contains(&m) => return false,
            Whose::Layer(m) => layers.push(m),
        }
    }
    false
}

/// Whether the copy being made was asked for by the program itself (vodka.exe), and not by a
/// layer between it and the card: Streamline's frame generation copies the finished picture, the
/// game's interface in it, into the swap chain's buffer, and a gauge drawn after that copy would
/// lie over the interface.
#[inline(never)]
fn from_the_app() -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW, GetModuleHandleW};
    // In the tests the program is the module the hooks are in.
    if cfg!(test) {
        return true;
    }
    let mut frames = [std::ptr::null_mut::<c_void>(); 10];
    // SAFETY: our own buffer.
    let n = unsafe { RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) } as usize;
    // SAFETY: plain queries.
    let (exe, own) = unsafe { (GetModuleHandleW(std::ptr::null()) as usize, crate::log::own_module()) };
    asked_by_the_app(frames[..n].iter().map(|&f| {
        let mut m = std::ptr::null_mut();
        // SAFETY: an address looked up, the module's count left as it is.
        if unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, f as *const u16, &mut m) } == 0 {
            return Whose::Maker;
        }
        let m = m as usize;
        if m == own {
            return Whose::Passed;
        }
        if m == exe {
            return Whose::App;
        }
        let mut name = [0u16; 520];
        // SAFETY: our buffer.
        let len = unsafe { GetModuleFileNameW(m as _, name.as_mut_ptr(), name.len() as u32) } as usize;
        let name = String::from_utf16_lossy(&name[..len]).to_ascii_lowercase();
        whose_file(name.rsplit('\\').next().unwrap_or(""), m)
    }))
}

thread_local! {
    /// The list and the buffer of the last transition from the present state to a copy's
    /// destination recorded on this thread: how a port begins the picture it will present.
    static BEGUN: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// Notes a buffer that a port begins a picture in ([`BEGUN`]).
fn begun(list: *mut c_void, all: &[D3D12_RESOURCE_BARRIER]) {
    for b in all {
        if b.Type != D3D12_RESOURCE_BARRIER_TYPE_TRANSITION {
            continue;
        }
        // SAFETY: a transition barrier, as its type says.
        let t = unsafe { &b.Anonymous.Transition };
        if t.StateBefore == D3D12_RESOURCE_STATE_PRESENT && t.StateAfter == D3D12_RESOURCE_STATE_COPY_DEST {
            // SAFETY: the pointer in it, read without a reference taken.
            let at: usize = unsafe { std::mem::transmute_copy(&t.pResource) };
            BEGUN.with(|b| b.set((list as usize, at)));
        }
    }
}

unsafe extern "system" fn copy_resource(list: *mut c_void, dst: *mut c_void, src: *mut c_void) {
    // SAFETY: the original, with what it was given.
    unsafe { std::mem::transmute::<usize, CopyFn>(COPY.load(Ordering::Acquire))(list, dst, src) };
    let d = dst as usize;
    let (w, h) = (OUT_W.load(Ordering::Acquire), OUT_H.load(Ordering::Acquire));
    let format = DXGI_FORMAT(OUT_FORMAT.load(Ordering::Acquire));
    if d == 0 || w == 0 || !super::gauge_shown() {
        return;
    }
    let Some(_depth) = Depth::enter() else { return };
    // SAFETY: the list and the buffer are alive through the call that gave them; borrowed.
    let (Some(list), Some(back)) = (unsafe { ID3D12GraphicsCommandList::from_raw_borrowed(&list) }, unsafe { ID3D12Resource::from_raw_borrowed(&dst) }) else {
        return;
    };
    let native = BACKS.iter().any(|b| b.load(Ordering::Acquire) == d);
    if native && src as usize == PROXY.load(Ordering::Acquire) && proxied_just_now() {
        // The finished picture on its way from the buffer the port drew it in: the gauge is on it, the
        // game's interface over that (larp-more-better, with a queue of its own to present on).
        UNDER.store(d, Ordering::Release);
        return;
    }
    if !native {
        // A buffer like the swap chain's that the port draws its pictures in: Streamline's, or one of
        // its own. One the title copies a picture into for itself is not begun as a presented one is.
        if BEGUN.with(Cell::get) != (list.as_raw() as usize, d) {
            return;
        }
        // SAFETY: a plain query.
        let desc = unsafe { back.GetDesc() };
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || desc.Width != u64::from(w)
            || desc.Height != h
            || desc.MipLevels != 1
            || desc.DepthOrArraySize != 1
            || desc.SampleDesc.Count != 1
            || (desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0) == 0
            || !seen_as(desc.Format, format)
        {
            return;
        }
    }
    if !from_the_app() {
        return;
    }
    // Never wait here: another of vodka's threads may be in it.
    let Ok(mut slot) = UNDER_GPU.try_lock() else { return };
    // SAFETY: a plain query on a live list.
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: as above.
    if unsafe { list.GetDevice(&mut device) }.is_err() {
        return;
    }
    let Some(device) = device else { return };
    if slot.as_ref().is_none_or(|(at, _)| *at != device.as_raw() as usize) {
        *slot = Gpu::new(device.clone()).ok().map(|g| (device.as_raw() as usize, g));
    }
    let Some((_, gpu)) = slot.as_ref() else { return };
    // The buffer is a copy destination right after the copy, as the drawing wants it.
    if let Some(held) = super::record_gauge_under(gpu, list, back, format, w, h) {
        let now = std::time::Instant::now();
        let mut kept = UNDER_HELD.lock().unwrap_or_else(PoisonError::into_inner);
        match kept.last().filter(|(_, last)| *last == held) {
            // The same picture as in the last frame.
            Some((at, _)) => *at = now,
            None => kept.keep(now, held, UNDER_KEPT, 16),
        }
    }
    // The look's first copy of the corner, with the gauge on it (or gone), before the game's
    // interface goes over it; the second when vodka is done with the buffer ([`resource_barrier`]).
    if let Some((rect, room)) = super::look_rect([w, h])
        && super::aside::first(gpu, list, back, format, [w, h], rect, room)
    {
        PENDING_LIST.store(list.as_raw() as usize, Ordering::Release);
        PENDING.store(d, Ordering::Release);
    }
    if native {
        UNDER.store(d, Ordering::Release);
    } else {
        if PROXY_COUNT.fetch_add(1, Ordering::Relaxed) == 0 {
            crate::log!("screen: the gauge goes under the game's interface on the port's own buffer (Streamline's frame generation)");
        }
        PROXY.store(d, Ordering::Release);
        PROXY_AT.store(now_ms(), Ordering::Release);
    }
}

type BarrierFn = unsafe extern "system" fn(*mut c_void, u32, *const D3D12_RESOURCE_BARRIER);
static BARRIER: AtomicUsize = AtomicUsize::new(0);

/// The command lists' `ResourceBarrier` (slot 26): when vodka hands the buffer the gauge went under
/// on to be presented, the game's interface is on it: the look's second copy, in vodka's list.
unsafe extern "system" fn resource_barrier(list: *mut c_void, n: u32, barriers: *const D3D12_RESOURCE_BARRIER) {
    let original = BARRIER.load(Ordering::Acquire);
    if original == 0 {
        return;
    }
    if !barriers.is_null() && n > 0 && super::gauge_shown() {
        // SAFETY: the barriers the call was given.
        begun(list, unsafe { std::slice::from_raw_parts(barriers, n as usize) });
    }
    let pending = PENDING.load(Ordering::Acquire);
    if pending != 0 && list as usize == PENDING_LIST.load(Ordering::Acquire) && !barriers.is_null() && n > 0 {
        // SAFETY: the barriers the call was given.
        let all = unsafe { std::slice::from_raw_parts(barriers, n as usize) };
        for b in all {
            if b.Type != D3D12_RESOURCE_BARRIER_TYPE_TRANSITION {
                continue;
            }
            // SAFETY: a transition barrier, as its type says.
            let t = unsafe { &b.Anonymous.Transition };
            // SAFETY: the pointer in it, read without a reference taken.
            let at: usize = unsafe { std::mem::transmute_copy(&t.pResource) };
            if at == pending && t.StateAfter == D3D12_RESOURCE_STATE_PRESENT && t.StateBefore != D3D12_RESOURCE_STATE_PRESENT {
                PENDING.store(0, Ordering::Release);
                if let Some(_depth) = Depth::enter() {
                    let raw = at as *mut c_void;
                    // SAFETY: alive through the call that names them; borrowed.
                    if let (Some(l), Some(r)) = (unsafe { ID3D12GraphicsCommandList::from_raw_borrowed(&list) }, unsafe { ID3D12Resource::from_raw_borrowed(&raw) }) {
                        super::aside::second(l, r, t.StateBefore);
                    }
                }
                break;
            }
        }
    }
    // SAFETY: the original, with what it was given.
    unsafe { std::mem::transmute::<usize, BarrierFn>(original)(list, n, barriers) };
}

#[allow(dead_code)]
fn _types(_: BOOL, _: WINDOW_EX_STYLE) {}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{E_FAIL, S_FALSE};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::s;

    type CreateRaw = unsafe extern "system" fn(
        *mut c_void,
        i32,
        *mut c_void,
        u32,
        *const c_void,
        u32,
        u32,
        *const c_void,
        *mut *mut c_void,
        *mut *mut c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> HRESULT;
    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

    /// What ReShade's hook on `D3D11CreateDeviceAndSwapChain` does: the runtime is asked for the
    /// device only, and a call that asks for no device is taken as a question about feature levels:
    /// S_FALSE, no swap chain.
    unsafe extern "system" fn like_reshade(
        adapter: *mut c_void,
        driver: i32,
        software: *mut c_void,
        flags: u32,
        levels: *const c_void,
        count: u32,
        sdk: u32,
        desc: *const c_void,
        chain: *mut *mut c_void,
        device: *mut *mut c_void,
        level: *mut c_void,
        context: *mut *mut c_void,
    ) -> HRESULT {
        // SAFETY: the original, with what it was given.
        let original = unsafe { std::mem::transmute::<usize, CreateRaw>(ORIGINAL.load(Ordering::Acquire)) };
        if device.is_null() {
            let _ = unsafe { original(adapter, driver, software, flags, levels, count, sdk, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), level, std::ptr::null_mut()) };
            return S_FALSE;
        }
        unsafe { original(adapter, driver, software, flags, levels, count, sdk, desc, chain, device, level, context) }
    }

    #[test]
    fn found_on_warp() {
        let a = probe(make_d3d11).expect("a probe swap chain");
        let dxgi = unsafe { GetModuleHandleW(w!("dxgi.dll")) }.ok();
        assert!(dxgi.is_some());
        assert_eq!(module_of(a[0]), dxgi, "Present is dxgi's own");
    }

    /// The issue's case: with ReShade's hook on Direct3D 11, a probe that asked for no device got
    /// no swap chain ("no probe swap chain"); asking for the device gets one.
    #[test]
    fn found_under_a_layer_like_reshade() {
        // SAFETY: d3d11.dll's own export, hooked for this test process with the same signature.
        unsafe {
            let d3d11 = LoadLibraryW(w!("d3d11.dll")).expect("d3d11.dll");
            let export = GetProcAddress(d3d11, s!("D3D11CreateDeviceAndSwapChain")).expect("the export");
            crate::hooks::hook(export as *mut c_void, like_reshade as *mut c_void, &ORIGINAL).expect("hooked");
            // The old way, no device asked for: nothing.
            let mut chain: Option<IDXGISwapChain> = None;
            let desc = DXGI_SWAP_CHAIN_DESC {
                BufferDesc: DXGI_MODE_DESC { Width: 8, Height: 8, Format: DXGI_FORMAT_R8G8B8A8_UNORM, ..Default::default() },
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                ..Default::default()
            };
            let old = D3D11CreateDeviceAndSwapChain(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, Some(&desc), Some(&mut chain), None, None, None);
            assert!(old.is_ok() && chain.is_none(), "the layer gives no swap chain without a device");
        }
        let a = probe(make_d3d11).expect("a probe swap chain under the layer");
        assert!(a.iter().all(|&at| at != 0));
    }

    fn device_only(driver: D3D_DRIVER_TYPE, desc: &DXGI_SWAP_CHAIN_DESC, _: &mut Option<IDXGISwapChain>, device: &mut Option<ID3D11Device>) -> windows::core::Result<()> {
        let _ = desc;
        // SAFETY: our own out pointer.
        unsafe { D3D11CreateDeviceAndSwapChain(None, driver, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, None, None, Some(device), None, None) }
    }

    fn no_warp(driver: D3D_DRIVER_TYPE, desc: &DXGI_SWAP_CHAIN_DESC, chain: &mut Option<IDXGISwapChain>, device: &mut Option<ID3D11Device>) -> windows::core::Result<()> {
        if driver == D3D_DRIVER_TYPE_WARP {
            return Err(E_FAIL.into());
        }
        make_d3d11(driver, desc, chain, device)
    }

    fn nothing(_: D3D_DRIVER_TYPE, _: &DXGI_SWAP_CHAIN_DESC, _: &mut Option<IDXGISwapChain>, _: &mut Option<ID3D11Device>) -> windows::core::Result<()> {
        Err(E_FAIL.into())
    }

    /// A layer that makes the device and no swap chain: one is made on the device's factory.
    #[test]
    fn made_on_the_factory() {
        assert!(probe(device_only).is_ok());
    }

    /// No WARP (a Windows without it): the card.
    #[test]
    fn on_the_card_without_warp() {
        assert!(probe(no_warp).is_ok());
    }

    #[test]
    fn says_why() {
        let e = probe(nothing).unwrap_err();
        assert!(e.starts_with("no probe swap chain (WARP: ") && e.contains("; card: "), "{e}");
    }

    #[test]
    fn layers_listed_without_windows_own() {
        // The test runs without layers: Windows' own DLLs are not named.
        let _ = probe(make_d3d11);
        assert!(layers().iter().all(|p| !p.to_ascii_lowercase().ends_with("\\dxgi.dll")), "{:?}", layers());
    }

    // ---- With a Direct3D 12 device (WARP) ----

    /// A device, a queue and a window of our own, and a swap chain on them.
    struct Port {
        factory: IDXGIFactory4,
        device: ID3D12Device,
        queue: ID3D12CommandQueue,
        hwnd: HWND,
    }

    const OUT: [u32; 2] = [1280, 720];

    impl Port {
        fn new() -> Port {
            // SAFETY: plain creation.
            unsafe {
                let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("a factory");
                let warp: IDXGIAdapter = factory.EnumWarpAdapter().expect("WARP");
                let mut device: Option<ID3D12Device> = None;
                D3D12CreateDevice(&warp, windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0, &mut device).expect("a device");
                let device = device.expect("a device");
                let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).expect("a queue");
                let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP, 0, 0, OUT[0] as i32, OUT[1] as i32, None, None, None, None).expect("a window");
                Port { factory, device, queue, hwnd }
            }
        }

        fn chain(&self) -> windows::core::Result<IDXGISwapChain3> {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: OUT[0],
                Height: OUT[1],
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            // SAFETY: our queue and window.
            unsafe { self.factory.CreateSwapChainForHwnd(&self.queue, self.hwnd, &desc, None, None) }?.cast()
        }

        fn made(&self, desc: &D3D12_RESOURCE_DESC, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
            let mut made = None;
            // SAFETY: plain creation.
            unsafe { self.device.CreateCommittedResource(&D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() }, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }.expect("made");
            made.expect("made")
        }

        /// A texture like the swap chain's buffers.
        fn texture(&self, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(OUT[0]),
                Height: OUT[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            self.made(&desc, D3D12_HEAP_TYPE_DEFAULT, state)
        }

        /// Runs what `record` records, to its end.
        fn run(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
            let mut lists = Lists::new(&self.device, self.queue.clone(), 1).expect("lists");
            assert!(lists.open(0));
            record(&lists.list.clone());
            assert!(lists.send(0, Vec::new()));
            lists.idle();
        }

        /// The texels of `texture`, which rests in the present state.
        fn read(&self, texture: &ID3D12Resource) -> Vec<u32> {
            let pitch = (OUT[0] * 4).next_multiple_of(256);
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: u64::from(pitch * OUT[1]),
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let to = self.made(&desc, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            // SAFETY: an open list; the buffer holds the texture's rows; read once the card is done.
            unsafe {
                self.run(|list| {
                    list.ResourceBarrier(&[transition(texture, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    let dst = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&to),
                        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                                Offset: 0,
                                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R8G8B8A8_UNORM, Width: OUT[0], Height: OUT[1], Depth: 1, RowPitch: pitch },
                            },
                        },
                    };
                    let src = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(texture),
                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                    };
                    list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
                    list.ResourceBarrier(&[transition(texture, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT)]);
                });
                let mut data = std::ptr::null_mut();
                to.Map(0, None, Some(&mut data)).expect("mapped");
                let all = std::slice::from_raw_parts(data.cast::<u32>(), (pitch / 4 * OUT[1]) as usize);
                all.chunks_exact((pitch / 4) as usize).flat_map(|row| row[..OUT[0] as usize].to_vec()).collect()
            }
        }
    }

    impl Drop for Port {
        fn drop(&mut self) {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
    }

    /// Loaded late, DriveHUD finds the queue of the swap chain that is there already.
    #[test]
    fn the_queue_is_found_in_a_swap_chain() {
        let port = Port::new();
        let chain = port.chain().expect("a swap chain");
        // SAFETY: a plain query.
        assert!(unsafe { chain.GetDevice::<ID3D12CommandQueue>() }.is_err(), "it does not say");
        assert_eq!(queue_in(&chain).expect("found").as_raw(), port.queue.as_raw());
    }

    /// A swap chain drawn on and then let go leaves its window free for the next.
    #[test]
    fn a_swap_chain_drawn_on_can_be_made_again() {
        let _one = crate::screen::ONE_GAUGE.lock().unwrap_or_else(PoisonError::into_inner);
        let port = Port::new();
        let chain = port.chain().expect("a swap chain");
        let kept = attach(&chain, chain.as_raw() as usize, 2).expect("what drawing needs");
        assert!(BACKS.iter().filter(|b| b.load(Ordering::Acquire) != 0).count() == 2);
        drop(chain);
        port.chain().expect("another on the same window");
        drop(kept);
        set_backs(&[]);
    }

    /// The gauge under the interface, once: on the buffer the port draws its picture in, not again
    /// on the finished one on its way to the swap chain, nor on a texture of the title's.
    #[test]
    fn drawn_once_under_the_interface() {
        let _one = crate::screen::ONE_GAUGE.lock().unwrap_or_else(PoisonError::into_inner);
        let port = Port::new();
        let chain = port.chain().expect("a swap chain");
        let _kept = attach(&chain, chain.as_raw() as usize, 2).expect("what drawing needs");
        OUT_FORMAT.store(DXGI_FORMAT_R8G8B8A8_UNORM.0, Ordering::Release);
        OUT_W.store(OUT[0], Ordering::Release);
        OUT_H.store(OUT[1], Ordering::Release);
        crate::screen::show_gauge(crate::draw::gauge::Gauge { kind: 2, kmh: 120, top_kmh: 290, gear: Some(4), rpm: Some(4000), redline: 7000, flags: crate::draw::gauge::ENGINE_ON, ..Default::default() });
        const PRESENT_: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PRESENT;
        let (picture, own, titles) = (port.texture(D3D12_RESOURCE_STATE_COPY_SOURCE), port.texture(PRESENT_), port.texture(D3D12_RESOURCE_STATE_RENDER_TARGET));
        // SAFETY: a plain query.
        let back: ID3D12Resource = unsafe { chain.GetBuffer(chain.GetCurrentBackBufferIndex()) }.expect("a buffer");
        // A picture as a port puts it in a buffer: from the present state and back to it.
        let put = |to: &ID3D12Resource, from: &ID3D12Resource, rests: D3D12_RESOURCE_STATES| {
            // SAFETY: an open list and live textures in the states said.
            port.run(|list| unsafe {
                if rests != D3D12_RESOURCE_STATE_COPY_SOURCE {
                    list.ResourceBarrier(&[transition(from, rests, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                }
                list.ResourceBarrier(&[transition(to, PRESENT_, D3D12_RESOURCE_STATE_COPY_DEST)]);
                list.CopyResource(to, from);
                list.ResourceBarrier(&[transition(to, D3D12_RESOURCE_STATE_COPY_DEST, PRESENT_)]);
                if rests != D3D12_RESOURCE_STATE_COPY_SOURCE {
                    list.ResourceBarrier(&[transition(from, D3D12_RESOURCE_STATE_COPY_SOURCE, rests)]);
                }
            })
        };
        // The first ones have the gauge drawn on its own thread.
        let texels = |t: &ID3D12Resource| port.read(t);
        let bare = {
            crate::screen::hide_speed();
            put(&own, &picture, D3D12_RESOURCE_STATE_COPY_SOURCE);
            texels(&own)
        };
        crate::screen::show_gauge(crate::draw::gauge::Gauge { kind: 2, kmh: 120, top_kmh: 290, gear: Some(4), rpm: Some(4000), redline: 7000, flags: crate::draw::gauge::ENGINE_ON, ..Default::default() });
        let from = std::time::Instant::now();
        let with = loop {
            put(&own, &picture, D3D12_RESOURCE_STATE_COPY_SOURCE);
            let now = texels(&own);
            if now != bare {
                break now;
            }
            assert!(from.elapsed() < std::time::Duration::from_secs(20), "no gauge");
        };
        // The finished picture goes to the swap chain's buffer as it is.
        put(&own, &picture, D3D12_RESOURCE_STATE_COPY_SOURCE);
        let last = texels(&own);
        assert!(last != bare && with.len() == last.len());
        UNDER.store(0, Ordering::Release);
        put(&back, &own, PRESENT_);
        assert!(texels(&back) == last, "drawn on twice");
        assert_eq!(UNDER.load(Ordering::Acquire), back.as_raw() as usize, "the present knows that the gauge is on it");
        // A picture straight into the swap chain's buffer has the gauge too.
        put(&back, &picture, D3D12_RESOURCE_STATE_COPY_SOURCE);
        assert!(texels(&back) != bare);
        // The title's own copy into a texture like it stays as it is.
        // SAFETY: as above.
        port.run(|list| unsafe {
            list.ResourceBarrier(&[transition(&titles, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(&titles, &picture);
            list.ResourceBarrier(&[transition(&titles, D3D12_RESOURCE_STATE_COPY_DEST, PRESENT_)]);
        });
        assert!(texels(&titles) == bare, "a texture of the title's was drawn on");
        crate::screen::hide_speed();
        set_backs(&[]);
        for at in [&OUT_W, &OUT_H] {
            at.store(0, Ordering::Release);
        }
    }

    #[test]
    fn who_asked_for_a_copy() {
        use Whose::*;
        let file = |f: &str| whose_file(f, 7);
        assert!(asked_by_the_app([Passed, Passed, App]));
        assert!(asked_by_the_app([Passed, file("d3d12core.dll"), file("sl.interposer.dll"), App]));
        // ReShade's list, or another mod's hook, that hands the call on.
        assert!(asked_by_the_app([Passed, file("reshade64.dll"), App]));
        assert!(asked_by_the_app([Passed, Layer(1), Layer(2), App]));
        // A layer at work of its own as the program presents, and the makers of frames.
        assert!(!asked_by_the_app([Passed, Layer(1), Layer(1), App]));
        assert!(!asked_by_the_app([Passed, file("sl.dlss_g.dll"), App]));
        assert!(!asked_by_the_app([Passed, file("nvngx_dlssg.dll"), App]));
        assert!(!asked_by_the_app([Passed, Passed]));
    }

    #[test]
    fn textures_that_can_be_drawn_on() {
        assert!(seen_as(DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM));
        assert!(seen_as(DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM));
        assert!(!seen_as(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM));
        assert!(!seen_as(DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM));
    }
}
