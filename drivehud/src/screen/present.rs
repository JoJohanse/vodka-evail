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

use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDeviceAndSwapChain, ID3D11Device, ID3D11DeviceContext};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW, GetModuleHandleW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, HRESULT, Interface, w};

use super::gpu::{Gpu, Lists, transition};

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

/// Whether the swap chain's pictures are HDR10 (PQ, BT.2020).
pub fn pq() -> bool {
    PQ.load(Ordering::Relaxed)
}

/// How many presents were drawn on and missed.
pub fn counts() -> (usize, usize) {
    (DRAWN.load(Ordering::Relaxed), MISSED.load(Ordering::Relaxed))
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
    // Something not ready yet (a layer still starting) is given a few more seconds.
    let mut tries = 0;
    let addresses = loop {
        match probe(make_d3d11) {
            Ok(a) => break a,
            Err(e) if tries < 5 => {
                if tries == 0 {
                    crate::log!("screen: {e}; trying again");
                }
                tries += 1;
                std::thread::sleep(std::time::Duration::from_secs(1));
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

// ---- The detours -------------------------------------------------------------------------------

unsafe extern "system" fn present(this: *mut c_void, interval: u32, flags: u32) -> HRESULT {
    on_present(this, flags);
    // SAFETY: the original, with what it was given.
    unsafe { std::mem::transmute::<usize, PresentFn>(PRESENT.load(Ordering::Acquire))(this, interval, flags) }
}

unsafe extern "system" fn present1(this: *mut c_void, interval: u32, flags: u32, params: *const DXGI_PRESENT_PARAMETERS) -> HRESULT {
    on_present(this, flags);
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, Present1Fn>(PRESENT1.load(Ordering::Acquire))(this, interval, flags, params) }
}

unsafe extern "system" fn resize(this: *mut c_void, count: u32, w: u32, h: u32, format: DXGI_FORMAT, flags: u32) -> HRESULT {
    forget(this);
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, ResizeFn>(RESIZE.load(Ordering::Acquire))(this, count, w, h, format, flags) }
}

unsafe extern "system" fn resize1(this: *mut c_void, count: u32, w: u32, h: u32, format: DXGI_FORMAT, flags: u32, masks: *const u32, queues: *const *mut c_void) -> HRESULT {
    forget(this);
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, Resize1Fn>(RESIZE1.load(Ordering::Acquire))(this, count, w, h, format, flags, masks, queues) }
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
    /// Its buffers (held until a resize; their addresses are in [`BACKS`]), their size and format.
    #[allow(dead_code)]
    backs: Vec<ID3D12Resource>,
    size: [u32; 2],
    format: DXGI_FORMAT,
}

static CHAIN: Mutex<Option<Chain>> = Mutex::new(None);

/// The addresses of the swap chain's buffers, for [`copy_resource`].
static BACKS: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
/// The buffer the gauge was last drawn on under the game's interface (0: none since the last
/// present).
static UNDER: AtomicUsize = AtomicUsize::new(0);
/// Presents with the gauge drawn under the interface.
static UNDER_COUNT: AtomicUsize = AtomicUsize::new(0);

fn set_backs(backs: &[ID3D12Resource]) {
    for (i, b) in BACKS.iter().enumerate() {
        b.store(backs.get(i).map_or(0, |r| r.as_raw() as usize), Ordering::Release);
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

fn on_present(this: *mut c_void, flags: u32) {
    // DXGI_PRESENT_TEST shows nothing.
    if flags & 1 != 0 || !super::shown() {
        UNDER.store(0, Ordering::Relaxed);
        return;
    }
    let Some(_depth) = Depth::enter() else { return };
    if draw(this) {
        DRAWN.fetch_add(1, Ordering::Relaxed);
    } else if MISSED.fetch_add(1, Ordering::Relaxed) % 600 == 0 {
        crate::log!("screen: a present not drawn on ({} so far)", MISSED.load(Ordering::Relaxed));
    }
}

fn draw(this: *mut c_void) -> bool {
    // SAFETY: `this` is the swap chain being presented, alive through the call; borrowed, not
    // released.
    let Some(chain) = (unsafe { IDXGISwapChain::from_raw_borrowed(&this) }) else { return false };
    let Ok(chain3) = chain.cast::<IDXGISwapChain3>() else { return false };
    // SAFETY: plain queries on a live swap chain.
    let Ok(desc) = (unsafe { chain3.GetDesc1() }) else { return false };
    let mut kept = CHAIN.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.as_ref().is_none_or(|c| c.at != this as usize || c.buffers != desc.BufferCount) {
        set_backs(&[]);
        if let Some(mut old) = kept.take() {
            old.lists.idle();
        }
        *kept = attach(&chain3, this as usize, desc.BufferCount);
        if kept.is_none() {
            return false;
        }
    }
    let Some(c) = kept.as_mut() else { return false };
    (c.size, c.format) = ([desc.Width, desc.Height], desc.Format);
    OUT_FORMAT.store(desc.Format.0, Ordering::Release);
    OUT_W.store(desc.Width, Ordering::Release);
    OUT_H.store(desc.Height, Ordering::Release);
    let space = SPACE.lock().unwrap_or_else(PoisonError::into_inner).filter(|(at, _)| *at == this as usize).map(|(_, s)| s);
    PQ.store(desc.Format == DXGI_FORMAT_R10G10B10A2_UNORM && space == Some(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020.0), Ordering::Relaxed);
    if FORMAT.swap(desc.Format.0, Ordering::Relaxed) != desc.Format.0 {
        crate::log!("screen: drawing on {}x{} pictures, format {}, {} buffers{}", desc.Width, desc.Height, desc.Format.0, desc.BufferCount, if pq() { ", HDR10" } else { "" });
    }
    // SAFETY: plain queries; the buffer is held only through this present.
    let index = unsafe { chain3.GetCurrentBackBufferIndex() } as usize;
    let Ok(back) = (unsafe { chain3.GetBuffer::<ID3D12Resource>(index as u32) }) else { return false };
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

/// Gets what drawing on this swap chain needs: its queue (a Direct3D 12 swap chain gives it as its
/// "device"), the queue's device, our lists.
fn attach(chain: &IDXGISwapChain3, at: usize, buffers: u32) -> Option<Chain> {
    // The queue it was made with; swap chains made before DriveHUD was there are not known.
    let known = QUEUES.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(c, _)| *c == at).map(|(_, q)| q.clone());
    // SAFETY: plain queries on live objects.
    let queue: ID3D12CommandQueue = match known.map(Ok).unwrap_or_else(|| unsafe { chain.GetDevice::<ID3D12CommandQueue>() }) {
        Ok(q) => q,
        Err(e) => {
            static SAID: AtomicUsize = AtomicUsize::new(0);
            if SAID.swap(at, Ordering::Relaxed) != at {
                crate::log!("screen: the queue of this swap chain is not known ({e}): nothing drawn on it");
            }
            return None;
        }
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
    let gpu = Gpu::new(device.clone()).inspect_err(|e| crate::log!("screen: no views ({e})")).ok()?;
    let lists = Lists::new(&device, queue, buffers).inspect_err(|e| crate::log!("screen: no command lists ({e})")).ok()?;
    // SAFETY: plain queries; the buffers are held until a resize.
    let backs: Vec<ID3D12Resource> = (0..buffers).filter_map(|i| unsafe { chain.GetBuffer::<ID3D12Resource>(i) }.ok()).collect();
    set_backs(&backs);
    hook_copy(&device);
    crate::log!("screen: drawing on the port's swap chain ({buffers} buffers)");
    Some(Chain { at, gpu, lists, buffers, backs, size: [0; 2], format: DXGI_FORMAT_UNKNOWN })
}

// ---- Under the game's interface ------------------------------------------------------------

type CopyFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void);
static COPY: AtomicUsize = AtomicUsize::new(0);
/// What the gauges drawn under the interface drew from, kept a while (the lists are vodka's: we
/// do not know when they have run; two seconds is many frames).
static UNDER_HELD: Mutex<Vec<(std::time::Instant, ID3D12Resource)>> = Mutex::new(Vec::new());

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
    at != 0 && now_ms().saturating_sub(at) < 150
}

/// Formats a view of `format` can be made for.
fn same_family(a: DXGI_FORMAT, b: DXGI_FORMAT) -> bool {
    let family = |f: DXGI_FORMAT| match f {
        DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => 1,
        DXGI_FORMAT_B8G8R8A8_TYPELESS | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => 2,
        DXGI_FORMAT_R10G10B10A2_TYPELESS | DXGI_FORMAT_R10G10B10A2_UNORM => 3,
        DXGI_FORMAT_R16G16B16A16_TYPELESS | DXGI_FORMAT_R16G16B16A16_FLOAT => 4,
        _ => 0,
    };
    family(a) != 0 && family(a) == family(b)
}

/// Whether the copy being made was asked for by the program itself (vodka.exe), and not by a
/// layer between it and the card: Streamline's frame generation copies the finished picture, the
/// game's interface in it, into the swap chain's buffer, and a gauge drawn after that copy would
/// lie over the interface.
#[inline(never)]
fn from_the_app() -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW, GetModuleHandleW};
    let mut frames = [std::ptr::null_mut::<c_void>(); 8];
    // SAFETY: our own buffer.
    let n = unsafe { RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) } as usize;
    // SAFETY: plain queries.
    let (exe, own) = unsafe { (GetModuleHandleW(std::ptr::null()) as usize, crate::log::own_module()) };
    for &f in &frames[..n] {
        let mut m = std::ptr::null_mut();
        // SAFETY: an address looked up, the module's count left as it is.
        if unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, f as *const u16, &mut m) } == 0 {
            return false;
        }
        let m = m as usize;
        if m == own {
            continue;
        }
        if m == exe {
            return true;
        }
        let mut name = [0u16; 260];
        // SAFETY: our buffer.
        let len = unsafe { GetModuleFileNameW(m as _, name.as_mut_ptr(), name.len() as u32) } as usize;
        let name = String::from_utf16_lossy(&name[..len]).to_ascii_lowercase();
        let file = name.rsplit('\\').next().unwrap_or("");
        // Direct3D's own layers, and Streamline's interposer, between the program and the card.
        if matches!(file, "d3d12.dll" | "d3d12core.dll" | "d3d12sdklayers.dll" | "sl.interposer.dll") {
            continue;
        }
        return false;
    }
    false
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
    if !native {
        // A buffer like the swap chain's: Streamline's, that vodka draws its pictures on.
        // SAFETY: a plain query.
        let desc = unsafe { back.GetDesc() };
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || desc.Width != u64::from(w)
            || desc.Height != h
            || desc.MipLevels != 1
            || desc.DepthOrArraySize != 1
            || desc.SampleDesc.Count != 1
            || (desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0) == 0
            || !same_family(desc.Format, format)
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
        kept.retain(|(at, _)| now.duration_since(*at) < std::time::Duration::from_secs(2));
        kept.push((now, held));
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
}
