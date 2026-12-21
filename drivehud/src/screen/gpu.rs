//! What the drawing needs of the graphics card: the game's own device and queue (from vodka's swap
//! chain), a heap of render target views, shaders compiled by Windows' own `d3dcompiler_47.dll`,
//! upload buffers that live until the card is done with them, and one command list a present.
//! In vodka DriveHUD had vodka's `Host` for all this.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Interface, PCSTR};

/// What the drawing has of the card.
pub struct Gpu {
    pub device: ID3D12Device,
    rtvs: ID3D12DescriptorHeap,
    rtv_start: usize,
    rtv_step: usize,
}

/// Render target views at a time: a draw needs two.
const RTVS: u32 = 4;

impl Gpu {
    pub fn new(device: ID3D12Device) -> windows::core::Result<Gpu> {
        // SAFETY: plain creation and queries on a live device.
        unsafe {
            let rtvs: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: RTVS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                NodeMask: 0,
            })?;
            let rtv_start = rtvs.GetCPUDescriptorHandleForHeapStart().ptr;
            let rtv_step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            Ok(Gpu { device, rtvs, rtv_start, rtv_step })
        }
    }

    /// A render target view of `texture` in `slot` (read by the list as it is recorded, so a slot
    /// can be used again for the next one).
    pub fn rtv(&self, slot: u32, texture: &ID3D12Resource) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.rtv_start + (slot % RTVS) as usize * self.rtv_step };
        // SAFETY: a slot of our heap and a live texture; its own format.
        unsafe { self.device.CreateRenderTargetView(texture, None, at) };
        let _ = &self.rtvs;
        at
    }

    /// An upload buffer of `size` bytes, mapped for writing as long as it lives.
    pub fn upload_buffer(&self, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(256),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut made) }
            .inspect_err(|e| crate::log!("screen: no upload buffer ({e})"))
            .ok()?;
        let buffer = made?;
        let mut data = std::ptr::null_mut();
        // SAFETY: an upload buffer, mapped whole; it stays mapped until released.
        unsafe { buffer.Map(0, None, Some(&mut data)) }.ok()?;
        Some((buffer, data.cast()))
    }
}

/// HLSL compiled to DXBC by Windows' own compiler.
pub fn compile(source: &str, entry: PCSTR, target: PCSTR) -> windows::core::Result<Vec<u8>> {
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D::ID3DBlob;
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe { D3DCompile(source.as_ptr().cast(), source.len(), windows::core::s!("drivehud"), None, None, entry, target, 0, 0, &mut code, Some(&mut errors)) };
    if let Err(e) = compiled {
        if let Some(errors) = errors {
            // SAFETY: the blob's own bytes.
            let text = unsafe { std::slice::from_raw_parts(errors.GetBufferPointer().cast::<u8>(), errors.GetBufferSize()) };
            crate::log!("screen: a shader did not compile: {}", String::from_utf8_lossy(text).trim());
        }
        return Err(e);
    }
    let code = code.ok_or_else(windows::core::Error::empty)?;
    // SAFETY: the blob's own bytes.
    Ok(unsafe { std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()) }.to_vec())
}

pub fn transition(resource: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: a borrowed pointer; the barrier never releases it.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

/// One command list for each back buffer of a swap chain, on the queue that presents it, with a
/// fence that says when the card is done with each.
pub struct Lists {
    pub queue: ID3D12CommandQueue,
    allocators: Vec<ID3D12CommandAllocator>,
    pub list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    /// The fence's value when the list of each back buffer was last sent.
    sent: Vec<u64>,
    next: u64,
    event: HANDLE,
    /// What a list drew from (upload buffers): kept until the fence passes that list's value.
    held: Vec<(u64, ID3D12Resource)>,
}

// SAFETY: D3D12 objects are free-threaded; the event is a plain handle. Used under one lock.
unsafe impl Send for Lists {}

impl Lists {
    pub fn new(device: &ID3D12Device, queue: ID3D12CommandQueue, buffers: u32) -> windows::core::Result<Lists> {
        // SAFETY: plain creation on a live device.
        unsafe {
            let allocators = (0..buffers.max(1))
                .map(|_| device.CreateCommandAllocator::<ID3D12CommandAllocator>(D3D12_COMMAND_LIST_TYPE_DIRECT))
                .collect::<windows::core::Result<Vec<_>>>()?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocators[0], None)?;
            list.Close()?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let event = CreateEventW(None, false, false, None)?;
            Ok(Lists { queue, sent: vec![0; allocators.len()], allocators, list, fence, next: 0, event, held: Vec::new() })
        }
    }

    /// Opens the list for back buffer `index`, once the card is done with its last one (waits at
    /// most a second; `false` then).
    pub fn open(&mut self, index: usize) -> bool {
        let i = index % self.allocators.len();
        if !self.wait_for(self.sent[i], 1000) {
            return false;
        }
        self.release_done();
        // SAFETY: the allocator's lists have run (waited above).
        unsafe { self.allocators[i].Reset().is_ok() && self.list.Reset(&self.allocators[i], None).is_ok() }
    }

    /// Closes and sends the list for back buffer `index`; `keep` lives until it has run.
    pub fn send(&mut self, index: usize, keep: Vec<ID3D12Resource>) -> bool {
        let i = index % self.allocators.len();
        // SAFETY: an open list of ours, sent on the queue it is for.
        unsafe {
            if self.list.Close().is_err() {
                return false;
            }
            let list: ID3D12CommandList = match self.list.cast() {
                Ok(l) => l,
                Err(_) => return false,
            };
            self.queue.ExecuteCommandLists(&[Some(list)]);
            self.next += 1;
            if self.queue.Signal(&self.fence, self.next).is_err() {
                return false;
            }
        }
        self.sent[i] = self.next;
        self.held.extend(keep.into_iter().map(|r| (self.next, r)));
        true
    }

    /// Waits until the card is done with everything sent (before a resize).
    pub fn idle(&mut self) {
        let last = self.next;
        self.wait_for(last, 2000);
        self.release_done();
    }

    fn wait_for(&self, value: u64, ms: u32) -> bool {
        // SAFETY: our fence and event.
        unsafe {
            if self.fence.GetCompletedValue() >= value {
                return true;
            }
            if self.fence.SetEventOnCompletion(value, self.event).is_err() {
                return false;
            }
            WaitForSingleObject(self.event, ms).0 == 0
        }
    }

    fn release_done(&mut self) {
        // SAFETY: a plain query.
        let done = unsafe { self.fence.GetCompletedValue() };
        self.held.retain(|(v, _)| *v > done);
    }
}

impl Drop for Lists {
    fn drop(&mut self) {
        self.idle();
        // SAFETY: our event.
        unsafe {
            let _ = CloseHandle(self.event);
        }
    }
}
