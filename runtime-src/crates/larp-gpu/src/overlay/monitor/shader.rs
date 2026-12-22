//! The panel's pass: one triangle over the panel's place on the finished
//! picture, before it is presented. Its pixel shader draws the ground, the
//! bars, the graph and the state's dot from numbers, and lays the painted
//! text over them, which it reads from an upload buffer. No texture, no
//! descriptor, one draw; the numbers and the graph's columns of a present
//! go through a slot of their own in a ring.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use super::graph::COLUMNS;

pub(super) const BARS: usize = 6;

const SOURCE: &str = r#"
#define RS "CBV(b0), SRV(t0), SRV(t1)"
cbuffer Set : register(b0) {
    int2 at; uint2 size;                    // the picture's place in the output, and its size
    uint pitch; uint light; float paper; float alpha;
    float4 panel;                           // the ground, from the picture's corner
    float4 ground;                          // colour, opacity
    float4 edge;                            // colour, opacity
    float radius; float edge_wide; float inside; float columns;
    float4 dot_at;                          // middle, radius, opacity
    float4 dot_rgb;
    float4 graph;
    float4 graph_rgb;
    float4 line_rgb;                        // colour, half the line's width
    float4 fill_top;                        // colour at the line, opacity
    float4 fill_low;
    float4 grid_rgb;                        // colour, opacity
    float4 grid;                            // between dots, a dot's half size, columns of dots, passed part of a column
    float4 rows;                            // heights of the guides, below 0: none
    float4 bars[6];
    float4 bar_rgb[6];                      // colour, how full
    float4 track;                           // colour, corner radius
};
ByteAddressBuffer picture : register(t0);
ByteAddressBuffer points : register(t1);

static const float PQ_M1 = 0.1593017578125, PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375, PQ_C2 = 18.8515625, PQ_C3 = 18.6875;
static const float3x3 BT709_TO_BT2020 = {
    0.6274039, 0.3292830, 0.0433131,
    0.0690973, 0.9195404, 0.0113623,
    0.0163914, 0.0880133, 0.8955953,
};

[RootSignature(RS)]
float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float(i & 1) * 4.0 - 1.0, float(i >> 1) * 4.0 - 1.0, 0.0, 1.0);
}

float round_box(float2 p, float4 box, float r) {
    float2 q = abs(p - (box.xy + box.zw) * 0.5) - (box.zw - box.xy) * 0.5 + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// Colour over what is there, both already multiplied by their opacity.
void lay(inout float4 c, float3 rgb, float a) {
    c = float4(rgb * a, a) + c * (1.0 - a);
}

[RootSignature(RS)]
float4 shade(float4 sv : SV_Position) : SV_Target {
    float2 p = sv.xy - float2(at);
    float4 c = 0;
    float d = round_box(p, panel, radius);
    float in_panel = saturate(0.5 - d);
    if (in_panel > 0) {
        lay(c, ground.rgb, ground.a * in_panel);
        if (all(p > graph.xy) && all(p < graph.zw)) {
            float2 g = p - graph.xy;
            float2 wide = graph.zw - graph.xy;
            lay(c, graph_rgb.rgb, graph_rgb.a * inside);
            // The guides, dots along them; and the upright ones, which stand still.
            float near = 1e3;
            [unroll] for (uint r = 0; r < 4; r++) {
                if (rows[r] >= 0) {
                    float along = abs(frac(g.x / grid.x) - 0.5) * grid.x;
                    near = min(near, max(abs(g.y - rows[r]), grid.x * 0.5 - along));
                }
            }
            {
                float n = round(g.x / wide.x * grid.z);
                float x = clamp(n / grid.z * wide.x, 1.0, wide.x - 1.0);
                float along = abs(frac(g.y / grid.x) - 0.5) * grid.x;
                near = min(near, max(abs(g.x - x), grid.x * 0.5 - along));
            }
            // The line: how far the nearest column's stretch of it is.
            float from_right = wide.x + 0.5 - grid.w - g.x;
            int k = int(round(from_right));
            float away = 1e3, top = 1e3;
            [unroll] for (int j = -2; j <= 2; j++) {
                int i = k + j;
                if (i >= 0 && i < int(columns)) {
                    // (A root view has no bounds check, and the compiler may read
                    // before it asks: every address is one inside, used or not.)
                    uint word = points.Load(uint(clamp(i, 0, max(int(columns) - 1, 0))) * 4);
                    if (word != 0xFFFFFFFF) {
                        float2 v = float2(word & 0xFFFF, word >> 16) / 65000.0;
                        // (The whole line stays inside the graph.)
                        float room = wide.y - 2.0 * line_rgb.a - 1.0;
                        float2 y = line_rgb.a + 0.5 + (1.0 - v.yx) * room;
                        float dy = max(max(y.x - g.y, g.y - y.y), 0.0);
                        away = min(away, length(float2(from_right - i, dy)));
                        if (j == 0) top = y.y;
                    }
                }
            }
            if (top < g.y) {
                float down = saturate((g.y - top) / max(wide.y - top, 1.0));
                lay(c, lerp(fill_top.rgb, fill_low.rgb, down), lerp(fill_top.a, fill_low.a, down) * inside);
            }
            lay(c, grid_rgb.rgb, grid_rgb.a * saturate(grid.y + 0.5 - near) * inside);
            lay(c, line_rgb.rgb, saturate(line_rgb.a + 0.5 - away) * inside);
        }
        [loop] for (uint b = 0; b < 6; b++) {
            float4 box = bars[b];
            if (box.z > box.x) {
                float cover = saturate(0.5 - round_box(p, box, track.w)) * inside;
                if (cover > 0) {
                    float full = saturate(box.x + (box.z - box.x) * bar_rgb[b].a - p.x + 0.5);
                    lay(c, lerp(track.rgb, bar_rgb[b].rgb, full), cover);
                }
            }
        }
        lay(c, dot_rgb.rgb, saturate(dot_at.z + 0.5 - length(p - dot_at.xy)) * dot_at.w * inside);
        lay(c, edge.rgb, edge.a * saturate(edge_wide * 0.5 + 0.5 - abs(d + edge_wide * 0.5)));
        c *= in_panel;
    }
    int2 q = int2(floor(p));
    if (all(q >= 0) && all(q < int2(size))) {
        uint2 at_text = uint2(clamp(q, int2(0, 0), int2(size) - 1));
        uint word = picture.Load(at_text.y * pitch + at_text.x * 4);
        float4 t = float4(word & 255, (word >> 8) & 255, (word >> 16) & 255, word >> 24) / 255.0;
        c = t * inside + c * (1.0 - t.a * inside);
    }
    c *= alpha;
    if (light != 0 && c.a > 0) {
        float3 rgb = c.rgb / c.a;
        if (light == 1) {
            rgb = lerp(pow((rgb + 0.055) / 1.055, 2.4), rgb / 12.92, step(rgb, 0.04045));
        } else {
            rgb = mul(BT709_TO_BT2020, pow(saturate(rgb), 2.2)) * (paper / 10000.0);
            float3 q2 = pow(saturate(rgb), PQ_M1);
            rgb = pow((PQ_C1 + PQ_C2 * q2) / (1 + PQ_C3 * q2), PQ_M2);
        }
        c.rgb = rgb * c.a;
    }
    return c;
}
"#;

/// The shader's constants, in its order.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Set {
    pub at: [i32; 2],
    pub size: [u32; 2],
    pub pitch: u32,
    /// 0 as is, 1 linear light, 2 HDR10's curve.
    pub light: u32,
    pub paper: f32,
    pub alpha: f32,
    pub panel: [f32; 4],
    pub ground: [f32; 4],
    pub edge: [f32; 4],
    pub radius: f32,
    pub edge_wide: f32,
    /// What is on the panel, beside the panel itself: faded in after a change.
    pub inside: f32,
    pub columns: f32,
    pub dot_at: [f32; 4],
    pub dot_rgb: [f32; 4],
    pub graph: [f32; 4],
    pub graph_rgb: [f32; 4],
    pub line_rgb: [f32; 4],
    pub fill_top: [f32; 4],
    pub fill_low: [f32; 4],
    pub grid_rgb: [f32; 4],
    pub grid: [f32; 4],
    pub rows: [f32; 4],
    pub bars: [[f32; 4]; BARS],
    pub bar_rgb: [[f32; 4]; BARS],
    pub track: [f32; 4],
}

const SET_ROOM: usize = 512;
const SLOT: usize = (SET_ROOM + (COLUMNS + 2) * 4).next_multiple_of(256);
/// Presents the ring holds: far more than can be under way.
const SLOTS: usize = 48;
pub(super) const RING_BYTES: usize = SLOT * SLOTS;
const _: () = assert!(size_of::<Set>() <= SET_ROOM);

/// The ring of the presents' numbers: an upload buffer, mapped for good.
pub(super) struct Ring {
    buffer: ID3D12Resource,
    data: usize,
    next: AtomicU64,
}

impl Ring {
    pub(super) fn new((buffer, data): (ID3D12Resource, *mut u8)) -> Ring {
        Ring { buffer, data: data as usize, next: AtomicU64::new(0) }
    }

    /// Writes a present's numbers; their address on the card.
    fn put(&self, set: &Set, points: &[u32]) -> u64 {
        let slot = self.next.fetch_add(1, Relaxed) as usize % SLOTS * SLOT;
        let points = &points[..points.len().min(COLUMNS + 2)];
        // SAFETY: within the mapped buffer; no present that is under way
        // reads this slot, the ring being far longer than their number.
        unsafe {
            let to = (self.data + slot) as *mut u8;
            to.cast::<Set>().write(*set);
            std::ptr::copy_nonoverlapping(points.as_ptr().cast(), to.add(SET_ROOM), points.len() * 4);
            self.buffer.GetGPUVirtualAddress() + slot as u64
        }
    }
}

pub(super) struct Pass {
    root: ID3D12RootSignature,
    vs: Vec<u8>,
    ps: Vec<u8>,
    made: Mutex<Vec<(i32, Option<ID3D12PipelineState>)>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

impl Pass {
    pub(super) fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
        let ps = crate::host::compile(SOURCE, s!("shade"), s!("ps_5_1"))?;
        // SAFETY: the root signature is inside the pixel shader.
        let root = unsafe { device.CreateRootSignature(0, &ps[..])? };
        Ok(Pass { root, vs, ps, made: Mutex::default() })
    }

    /// Makes the pipeline for `format` if it is not made: for the monitor's
    /// thread, before anything is shown in that format.
    pub(super) fn ready(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
        if ![DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT].contains(&format) {
            return false;
        }
        if let Some((_, p)) = self.made.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|m| m.0 == format.0) {
            return p.is_some();
        }
        let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ZERO,
            DestBlendAlpha: D3D12_BLEND_ONE,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            RenderTargetWriteMask: 0x7,
            ..Default::default()
        };
        let mut formats = [DXGI_FORMAT(0); 8];
        formats[0] = format;
        // SAFETY: the description points at live data and never releases its pointer.
        let made = unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                VS: code(&self.vs),
                PS: code(&self.ps),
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
            device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&desc)
        }
        .inspect_err(|e| tracing::warn!(error = %e, format = format.0, "F9 monitor: no pipeline for this format"))
        .ok();
        let there = made.is_some();
        self.made.lock().unwrap_or_else(|e| e.into_inner()).push((format.0, made));
        there
    }

    /// Records the panel over the render target `rtv`, `output` pixels
    /// large, within `area` of it. False: this format's pipeline is not made.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &self,
        list: &ID3D12GraphicsCommandList,
        rtv: D3D12_CPU_DESCRIPTOR_HANDLE,
        format: DXGI_FORMAT,
        output: (u32, u32),
        area: [i32; 4],
        ring: &Ring,
        set: &Set,
        points: &[u32],
        picture: u64,
    ) -> bool {
        let Ok(made) = self.made.try_lock() else { return false };
        let Some(pipeline) = made.iter().find(|m| m.0 == format.0).and_then(|m| m.1.as_ref()) else { return false };
        let rect = RECT {
            left: area[0].max(0),
            top: area[1].max(0),
            right: area[2].min(output.0 as i32),
            bottom: area[3].min(output.1 as i32),
        };
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return false;
        }
        let set_at = ring.put(set, points);
        // SAFETY: an open list; live resources; the pass and the ring live as long as the process.
        unsafe {
            list.SetGraphicsRootSignature(&self.root);
            list.SetPipelineState(pipeline);
            list.SetGraphicsRootConstantBufferView(0, set_at);
            list.SetGraphicsRootShaderResourceView(1, picture);
            list.SetGraphicsRootShaderResourceView(2, set_at + SET_ROOM as u64);
            list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: output.0 as f32,
                Height: output.1 as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]);
            list.RSSetScissorRects(&[rect]);
            list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
            list.DrawInstanced(3, 1, 0, 0);
        }
        true
    }
}

/// The pass and its ring, made once on the monitor's thread.
pub(super) static PASS: OnceLock<Option<(Pass, Arc<Ring>)>> = OnceLock::new();
