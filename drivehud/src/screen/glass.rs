//! Draws Evail's speedometer and its small menu over the frame, on the same frosted glass as the
//! title's own map (2026-12-16): the picture behind them blurred, with the map's colours over it,
//! light by day and dark by night, in the map's light frame. What is painted on the glass
//! (`gauge.rs`) comes from an upload buffer (after Darner's see-through pass, host/overlay.rs).
//!
//! The glass, measured on the title's map at every hour of the game's clock: some 46 % of the
//! blurred picture and 54 % of a colour, mixed as they are shown and not as light. The map has two
//! colours by day and two by night, its roads' and its land's.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use super::gpu::{Gpu as Host, transition};

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=24, b0), SRV(t0), DescriptorTable(SRV(t1)), StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP)"
cbuffer Set : register(b0) {
    uint left; uint top; uint pitch; uint glass_at;
    uint wide; uint high; uint linear_light; uint pq;
    float2 behind_at; float2 behind_size;
    float3 road; float paper_white;
    float3 land; float day;
    float fade; float whole; float scale; float block;
};
ByteAddressBuffer picture : register(t0);
Texture2D<float4> behind : register(t1);
SamplerState stretch : register(s0);
static const float PQ_M1 = 0.1593017578125, PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375, PQ_C2 = 18.8515625, PQ_C3 = 18.6875;
static const float3x3 BT709_TO_BT2020 = {
    0.6274039, 0.3292830, 0.0433131,
    0.0690973, 0.9195404, 0.0113623,
    0.0163914, 0.0880133, 0.8955953,
};
static const float3x3 BT2020_TO_BT709 = {
    1.6604910, -0.5876411, -0.0728499,
    -0.1245505, 1.1328999, -0.0083494,
    -0.0181508, -0.1005789, 1.1187297,
};
[RootSignature(RS)]
float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float(i & 1) * 4.0 - 1.0, float(i >> 1) * 4.0 - 1.0, 0.0, 1.0);
}
// The frame's colour as it is shown (sRGB), and back.
float3 shown(float3 c) {
    if (pq != 0) {
        float3 p = pow(saturate(c), 1.0 / PQ_M2);
        float3 nits = 10000.0 * pow(max(p - PQ_C1, 0.0) / (PQ_C2 - PQ_C3 * p), 1.0 / PQ_M1);
        return pow(saturate(mul(BT2020_TO_BT709, nits / paper_white)), 1.0 / 2.2);
    }
    if (linear_light != 0) {
        c = saturate(c);
        return lerp(1.055 * pow(c, 1.0 / 2.4) - 0.055, c * 12.92, step(c, 0.0031308));
    }
    return c;
}
float3 stored(float3 c) {
    if (linear_light != 0) {
        c = lerp(pow((c + 0.055) / 1.055, 2.4), c / 12.92, step(c, 0.04045));
    }
    if (pq != 0) {
        c = mul(BT709_TO_BT2020, pow(c, 2.2)) * (paper_white / 10000.0);
        float3 q = pow(saturate(c), PQ_M1);
        c = pow((PQ_C1 + PQ_C2 * q) / (1 + PQ_C3 * q), PQ_M2);
    }
    return c;
}
// The frame behind the glass, a block of its pixels to each of these.
[RootSignature(RS)]
float4 shrink(float4 at : SV_Position) : SV_Target {
    float3 sum = 0;
    for (int y = 0; y < 4; y++) {
        for (int x = 0; x < 4; x++) {
            float2 p = (floor(at.xy) + (float2(x, y) + 0.5) / 4.0) * block;
            sum += shown(behind.SampleLevel(stretch, p / behind_size, 0).rgb);
        }
    }
    return float4(sum / 16.0, 1.0);
}
float4 word(uint at) {
    uint w = picture.Load(at);
    return float4(w & 255, (w >> 8) & 255, (w >> 16) & 255, w >> 24) / 255.0;
}
// What is painted on the glass at `p`, times its alpha; what is drawn light on the night's glass
// is drawn dark on the day's.
float4 painted(int2 p) {
    if (any(p < 0) || any(p >= int2(wide, high))) {
        return 0;
    }
    uint at = uint(p.y) * pitch + uint(p.x) * 4;
    float4 c = word(at);
    float ink = word(at + glass_at).a * day;
    // White to near black, as the game's own text; a colour to a deeper one.
    float most = max(c.r, max(c.g, c.b));
    float hue = smoothstep(0.15, 0.4, most - min(c.r, min(c.g, c.b)));
    float3 dark = lerp(float3(26, 30, 40) / 255.0 + (1.0 - c.rgb) * 0.9, c.rgb * 0.42, hue);
    return float4(lerp(c.rgb, dark, ink) * c.a, c.a);
}
[RootSignature(RS)]
float4 shade(float4 at : SV_Position) : SV_Target {
    // Kept inside the picture: helper lanes past its edge must not read
    // outside the buffer (a root view has no bounds check).
    int2 p = clamp(int2(at.xy) - int2(left, top), int2(0, 0), int2(wide, high) - 1);
    float4 g = word(uint(p.y) * pitch + uint(p.x) * 4 + glass_at);
    float4 c = painted(p);
    float across = (float(p.x) + 0.5) / float(wide);
    // Looked past, the gauge goes out of focus and out of sight toward its right side.
    float soft = smoothstep(0.1, 1.0, across) * fade;
    if (soft > 0.01) {
        float4 sum = 0;
        float all_of = 0;
        for (int y = -2; y <= 2; y++) {
            for (int x = -2; x <= 2; x++) {
                float w = exp(-0.25 * float(x * x + y * y));
                sum += painted(p + int2(round(float2(x, y) * 1.5 * scale))) * w;
                all_of += w;
            }
        }
        c = lerp(c, sum / all_of, soft);
    }
    if (g.x > 0.0) {
        float3 blurred = 0;
        float all_of = 0;
        for (int y = -3; y <= 3; y++) {
            for (int x = -3; x <= 3; x++) {
                float2 off = float2(x, y) * 1.5;
                float w = exp(-dot(off, off) / (2.0 * 2.25 * 2.25));
                blurred += behind.SampleLevel(stretch, (at.xy - behind_at + off * block) / behind_size, 0).rgb * w;
                all_of += w;
            }
        }
        float3 glass = lerp(lerp(road, land, g.y), blurred / all_of, 0.46);
        glass += (1.0 - glass) * 0.22 * g.z;
        // Half a step of noise, so that the soft picture shows no steps.
        glass += (frac(52.9829189 * frac(dot(floor(at.xy), float2(0.06711056, 0.00583715)))) - 0.5) / 255.0;
        c += float4(saturate(glass), 1.0) * g.x * (1.0 - c.a);
    }
    float gone = smoothstep(lerp(0.05, -0.9, whole), lerp(0.85, 0.0, whole), across) * lerp(0.94, 1.0, whole) * fade;
    float a = c.a * (1.0 - gone);
    return float4(stored(saturate(c.rgb / max(c.a, 1e-4))), a);
}
"#;

/// A colour of the map's, as shown.
const fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

/// The map's two colours, its roads' and its land's, by night and by day.
const NIGHT: [[f32; 3]; 2] = [rgb(101, 100, 114), rgb(19, 23, 51)];
const DAY: [[f32; 3]; 2] = [rgb(199, 196, 200), rgb(177, 181, 187)];

/// The blocks of pixels the frame behind the glass is shrunk by at 1440p, and how much of it
/// round the glass takes part in the blur.
const BLOCK: f32 = 8.0;
const MARGIN: f32 = 40.0;
/// The shrunk picture's format: as shown, finer than eight bits.
const SHRUNK: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
/// Views in the ring: two to a drawing; a view lasts until its list has run.
const VIEWS: u32 = 128;
/// Textures not used any more are kept this long for the lists that still name them.
const KEPT: Duration = Duration::from_secs(3);

struct Pass {
    root: ID3D12RootSignature,
    vs: Vec<u8>,
    ps: Vec<u8>,
    shrink: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    made: Mutex<Vec<(i32, Option<ID3D12PipelineState>)>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass(host: &Host) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| Pass::new(host).inspect_err(|e| crate::log!("screen: no glass pass ({e}): nothing is drawn")).ok())
        .as_ref()
}

impl Pass {
    fn new(host: &Host) -> windows::core::Result<Pass> {
        let vs = super::gpu::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
        let ps = super::gpu::compile(SOURCE, s!("shade"), s!("ps_5_1"))?;
        let shrink = super::gpu::compile(SOURCE, s!("shrink"), s!("ps_5_1"))?;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: the root signature is inside the pixel shader; plain heap creation and queries.
        unsafe {
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &ps[..])?;
            let views: ID3D12DescriptorHeap = host.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            Ok(Pass {
                shrink: made(host, &root, &vs, &shrink, SHRUNK, false)?,
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: host.device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                vs,
                ps,
                made: Mutex::default(),
            })
        }
    }

    fn pipeline(&self, host: &Host, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
        let mut kept = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, p)) = kept.iter().find(|m| m.0 == format.0) {
            return p.clone();
        }
        let p = made(host, &self.root, &self.vs, &self.ps, format, true)
            .inspect_err(|e| crate::log!("screen: no glass pipeline for the format {} ({e})", format.0))
            .ok();
        kept.push((format.0, p.clone()));
        p
    }

    /// A view of `texture` (texels as `format`) for pixel shaders, in the ring.
    fn view(&self, host: &Host, texture: &ID3D12Resource, format: DXGI_FORMAT) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        let slot = self.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
            },
        };
        let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + (slot * self.step) as usize };
        // SAFETY: a slot of our heap, and a live texture.
        unsafe { host.device.CreateShaderResourceView(texture, Some(&desc), cpu) };
        D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu + u64::from(slot * self.step) }
    }
}

fn made(host: &Host, root: &ID3D12RootSignature, vs: &[u8], ps: &[u8], format: DXGI_FORMAT, over: bool) -> windows::core::Result<ID3D12PipelineState> {
    let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
    let mut blend = D3D12_BLEND_DESC::default();
    blend.RenderTarget[0] = if over {
        D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D12_BLEND_SRC_ALPHA,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ZERO,
            DestBlendAlpha: D3D12_BLEND_ONE,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            RenderTargetWriteMask: 0x7,
            ..Default::default()
        }
    } else {
        D3D12_RENDER_TARGET_BLEND_DESC { RenderTargetWriteMask: 0xF, ..Default::default() }
    };
    let mut formats = [DXGI_FORMAT(0); 8];
    formats[0] = format;
    // SAFETY: the description points at live data and never releases its pointer.
    unsafe {
        let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(root),
            VS: code(vs),
            PS: code(ps),
            BlendState: blend,
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            RTVFormats: formats,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        host.device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&desc)
    }
}

fn takes(format: DXGI_FORMAT) -> bool {
    [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT].contains(&format)
}

/// The copy of the frame behind a picture, and the same shrunk; both rest readable by pixel
/// shaders.
struct Behind {
    copy: ID3D12Resource,
    small: ID3D12Resource,
    size: [u32; 2],
    small_size: [u32; 2],
    format: DXGI_FORMAT,
}

/// One for the gauge and one for its menu.
static BEHIND: [Mutex<Option<Behind>>; 2] = [const { Mutex::new(None) }; 2];
static OLD: Mutex<Vec<(Instant, Behind)>> = Mutex::new(Vec::new());

const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

fn texture(host: &Host, size: [u32; 2], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS) -> Option<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, REST, None, &mut made) }
        .inspect_err(|e| crate::log!("screen: no texture for the frame behind the glass ({e})"))
        .ok()?;
    made
}

impl Behind {
    fn new(host: &Host, size: [u32; 2], small_size: [u32; 2], format: DXGI_FORMAT) -> Option<Behind> {
        Some(Behind {
            copy: texture(host, size, format, D3D12_RESOURCE_FLAG_NONE)?,
            small: texture(host, small_size, SHRUNK, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)?,
            size,
            small_size,
            format,
        })
    }
}

/// The piece of an output of `out` that shines through a picture of `size` at `at`, `margin` round
/// it taken in: left, top, right, bottom.
fn around(out: [u32; 2], at: [u32; 2], size: [u32; 2], margin: u32) -> [u32; 4] {
    [
        at[0].saturating_sub(margin),
        at[1].saturating_sub(margin),
        (at[0] + size[0] + margin).min(out[0]),
        (at[1] + size[1] + margin).min(out[1]),
    ]
}

/// How a picture is drawn: how far it is faded toward its right side (0 not, 1 as far as it goes),
/// how much of it that takes (0 the right side, 1 all of it), and how much of the day's colours it
/// has (0 the night's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Drawn {
    pub fade: f32,
    pub all: f32,
    pub day: f32,
}

/// The picture of [`draw`]: rows of RGBA `pitch` bytes apart, and behind them as many of its glass
/// (`super::gauge::Rgba`).
pub(super) struct Painted<'a> {
    pub buffer: &'a ID3D12Resource,
    pub pitch: u32,
    pub size: [u32; 2],
}

/// Records `picture` drawn over `back` (a copy destination of `out` pixels, left so) at `at`;
/// `slot` is the gauge's (1) or its menu's (0).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    out: [u32; 2],
    picture: &Painted<'_>,
    at: [u32; 2],
    how: Drawn,
    slot: usize,
) -> bool {
    if !takes(format) || at[0] >= out[0] || at[1] >= out[1] {
        return false;
    }
    let Some(pass) = pass(host) else { return false };
    let Some(pipeline) = pass.pipeline(host, format) else { return false };
    let k = out[1] as f32 / 1440.0;
    let block = (BLOCK * k).round().max(2.0);
    let [x0, y0, x1, y1] = around(out, at, picture.size, (MARGIN * k).round() as u32);
    let size = [x1 - x0, y1 - y0];
    let small_size = size.map(|v| (v as f32 / block).ceil() as u32);

    let now = Instant::now();
    let mut kept = BEHIND[slot].lock().unwrap_or_else(|e| e.into_inner());
    if kept.as_ref().is_none_or(|b| b.size != size || b.format != format || b.small_size != small_size) {
        let mut old = OLD.lock().unwrap_or_else(|e| e.into_inner());
        old.retain(|(since, _)| now.saturating_duration_since(*since) < KEPT);
        if let Some(b) = kept.take() {
            old.push((now, b));
        }
        *kept = Behind::new(host, size, small_size, format);
    }
    let Some(behind) = kept.as_ref() else { return false };

    let linear = u32::from(format == DXGI_FORMAT_R16G16B16A16_FLOAT);
    let pq = u32::from(format == DXGI_FORMAT_R10G10B10A2_UNORM && super::hdr_active());
    let colour = |i: usize| [0, 1, 2].map(|c: usize| (NIGHT[i][c] + (DAY[i][c] - NIGHT[i][c]) * how.day).to_bits());
    let (road, land) = (colour(0), colour(1));
    let [pw, ph] = picture.size;
    // The shrunk picture covers whole blocks: a little past the copy's right and lower edge.
    let of = |size: [f32; 2], at: [f32; 2]| {
        [
            at[0].to_bits(), at[1].to_bits(), size[0].to_bits(), size[1].to_bits(),
            road[0], road[1], road[2], super::paper_white().to_bits(),
            land[0], land[1], land[2], how.day.to_bits(),
            how.fade.to_bits(), how.all.to_bits(), k.to_bits(), block.to_bits(),
        ]
    };
    let head = [at[0], at[1], picture.pitch, picture.pitch * ph, pw.max(1), ph.max(1), linear, pq];
    let shrinking = of(size.map(|v| v as f32), [0.0; 2]);
    let drawing = of(small_size.map(|v| v as f32 * block), [x0 as f32, y0 as f32]);
    let view_of_copy = pass.view(host, &behind.copy, format);
    let view_of_small = pass.view(host, &behind.small, SHRUNK);
    let place = |width: u32, height: u32| D3D12_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: width as f32,
        Height: height as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    };
    let whole = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    // SAFETY: an open list; live resources; the piece lies in the back buffer and fills the copy;
    // the pass lives as long as the process, the textures until no list names them.
    unsafe {
        list.ResourceBarrier(&[
            transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE),
            transition(&behind.copy, REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&behind.small, REST, D3D12_RESOURCE_STATE_RENDER_TARGET),
        ]);
        let piece = D3D12_BOX { left: x0, top: y0, front: 0, right: x1, bottom: y1, back: 1 };
        list.CopyTextureRegion(&whole(&behind.copy), 0, 0, 0, &whole(back), Some(&piece));
        list.ResourceBarrier(&[
            transition(back, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET),
            transition(&behind.copy, D3D12_RESOURCE_STATE_COPY_DEST, REST),
        ]);
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.SetGraphicsRoot32BitConstants(0, head.len() as u32, head.as_ptr().cast(), 0);
        list.SetGraphicsRootShaderResourceView(1, picture.buffer.GetGPUVirtualAddress());
        list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));

        let target = host.rtv(0, &behind.small);
        list.SetPipelineState(&pass.shrink);
        list.SetGraphicsRoot32BitConstants(0, shrinking.len() as u32, shrinking.as_ptr().cast(), head.len() as u32);
        list.SetGraphicsRootDescriptorTable(2, view_of_copy);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[place(small_size[0], small_size[1])]);
        list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: small_size[0] as i32, bottom: small_size[1] as i32 }]);
        list.DrawInstanced(3, 1, 0, 0);
        list.ResourceBarrier(&[transition(&behind.small, D3D12_RESOURCE_STATE_RENDER_TARGET, REST)]);

        let target = host.rtv(1, back);
        list.SetPipelineState(&pipeline);
        list.SetGraphicsRoot32BitConstants(0, drawing.len() as u32, drawing.as_ptr().cast(), head.len() as u32);
        list.SetGraphicsRootDescriptorTable(2, view_of_small);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[place(out[0], out[1])]);
        list.RSSetScissorRects(&[RECT {
            left: at[0] as i32,
            top: at[1] as i32,
            right: (at[0] + pw).min(out[0]) as i32,
            bottom: (at[1] + ph).min(out[1]) as i32,
        }]);
        list.DrawInstanced(3, 1, 0, 0);
        list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shaders_compile() {
        for (entry, target) in [(s!("corner"), s!("vs_5_1")), (s!("shrink"), s!("ps_5_1")), (s!("shade"), s!("ps_5_1"))] {
            super::super::gpu::compile(SOURCE, entry, target).expect("compiled");
        }
    }

    #[test]
    fn the_frame_round_the_glass_stays_on_the_output() {
        assert_eq!(around([2560, 1440], [2217, 1060], [300, 343], 40), [2177, 1020, 2557, 1440]);
        assert_eq!(around([1280, 720], [10, 5], [150, 170], 20), [0, 0, 180, 195]);
    }
}
