//! DLSS on a scene of our own, without the title: how close each preset, render size and jitter sign comes to the
//! picture as it should be, and what each costs this card.
//!
//! The scene is a function of the place on it, so the picture as it should be (64 samples a pixel) is known. Every frame
//! draws it at the render size, one sample a pixel at the jittered place, moved by the camera, as a game does.
use super::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const OUT: [u32; 2] = [2560, 1440];
const FRAMES: u32 = 48;

const SCENE: &str = "
cbuffer P : register(b0) { uint mode; float ratio; float2 jitter; float2 camera; float2 motion; float footprint; float light; uint2 size; };
RWTexture2D<float4> o : register(u0);
float hash(int2 p) { uint h = uint(p.x) * 374761393u + uint(p.y) * 668265263u; h = (h ^ (h >> 13)) * 1274126177u; return ((h ^ (h >> 16)) & 0xFFFF) / 65535.0; }
float noise(float2 p) { int2 i = int2(floor(p)); float2 f = frac(p); f = f * f * (3 - 2 * f);
    return lerp(lerp(hash(i), hash(i + int2(1,0)), f.x), lerp(hash(i + int2(0,1)), hash(i + int2(1,1)), f.x), f.y); }
// A texture: waves too fine for the footprint are filtered out, as a mip level does.
float cloth(float2 p, float foot) { float s = 0, w = 0; [unroll] for (int k = 0; k < 5; ++k) { float len = 1.6 * pow(2.0, k);
    float a = pow(1.35, k) * saturate(1.5 - foot / len); s += a * (noise(p / len + k * 17.3) - 0.5); w += pow(1.35, k); } return 0.5 + 1.6 * s / w; }
float3 scene(float2 p, float foot) {
    float band = fmod(p.y + 48000.0, 480.0);
    float3 c;
    if (band < 160) { c = lerp(float3(0.05,0.09,0.03), float3(0.55,0.6,0.3), cloth(p, foot)); }
    else if (band < 320) { // wires, railings, foliage edges: geometry, never filtered
        c = float3(0.5, 0.62, 0.8);
        float2 q = float2(p.x * 0.97 + p.y * 0.24, -p.x * 0.24 + p.y * 0.97);
        if (abs(fmod(q.x + 48000.0, 23.0) - 11.0) < 0.75) c = 0.06;
        if (abs(fmod(q.y + 48000.0, 61.0) - 30.0) < 1.1) c = 0.9;
        if (noise(p / 9.0) > 0.62) c = float3(0.1, 0.2, 0.05) * (0.6 + noise(p / 3.0));
    } else { // bricks and signs
        float2 b = float2(p.x + (fmod(floor(p.y / 12.0) + 4000.0, 2.0) * 14.0), p.y);
        float2 m = float2(fmod(b.x + 48000.0, 28.0), fmod(b.y + 48000.0, 12.0));
        c = lerp(float3(0.45, 0.2, 0.13), float3(0.6, 0.3, 0.2), cloth(p, foot));
        if (m.x < 1.6 || m.y < 1.6) c = float3(0.62, 0.6, 0.56);
        int2 g = int2(floor(p / 3.0)); if (fmod(p.x + 48000.0, 400.0) < 130.0 && hash(g) > 0.5) c = float3(0.95, 0.9, 0.2);
    }
    return c;
}
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    if (mode == 0) { o[id.xy] = float4(scene((id.xy + 0.5 - jitter) * ratio + camera, footprint) * light, 1); return; }
    if (mode == 1) { float3 s = 0; [loop] for (int i = 0; i < 64; ++i) s += scene(id.xy + (float2(i % 8, i / 8) + 0.5) / 8.0 + camera, 0.5); o[id.xy] = float4(s / 64 * light, 1); return; }
    if (mode == 2) { o[id.xy] = float4(motion, 0, 0); return; }
    o[id.xy] = 0.02;
}";

/// Half floats.
fn half(h: u16) -> f32 {
    let (sign, exp, frac) = ((h >> 15) as u32, ((h >> 10) & 31) as i32, (h & 1023) as f32);
    let v = if exp == 0 { frac * 2f32.powi(-24) } else { (1.0 + frac / 1024.0) * 2f32.powi(exp - 15) };
    if sign == 1 { -v } else { v }
}

struct Bench<'a> {
    host: &'a crate::host::Host,
    ngx: &'static Ngx,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    at: u64,
    root: ID3D12RootSignature,
    scene: ID3D12PipelineState,
    crisp: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    queries: ID3D12QueryHeap,
    ticks: ID3D12Resource,
    back: ID3D12Resource,
    truth: ID3D12Resource,
    output: ID3D12Resource,
    sharp: ID3D12Resource,
}

const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const WRITE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;

unsafe fn picture(host: &crate::host::Host, size: [u32; 2], format: DXGI_FORMAT) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, REST, None, &mut made) }.unwrap();
    made.unwrap()
}

unsafe fn readback(host: &crate::host::Host, bytes: u64) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a buffer.
    unsafe {
        host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made)
    }
    .unwrap();
    made.unwrap()
}

fn turn(r: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: a borrowed pointer the barrier never releases.
                pResource: unsafe { std::mem::transmute_copy(r) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: from,
                StateAfter: to,
            }),
        },
        ..Default::default()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Constants {
    mode: u32,
    ratio: f32,
    jitter: [f32; 2],
    camera: [f32; 2],
    motion: [f32; 2],
    footprint: f32,
    light: f32,
    size: [u32; 2],
    rest: [u32; 16],
}

impl<'a> Bench<'a> {
    unsafe fn new(host: &'a crate::host::Host, ngx: &'static Ngx) -> Self {
        // SAFETY: plain objects of the test's own.
        unsafe {
            let d = &host.device;
            let queue: ID3D12CommandQueue = d
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .unwrap();
            let allocator: ID3D12CommandAllocator = d.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                d.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            list.Close().unwrap();
            let range = |kind, at| D3D12_DESCRIPTOR_RANGE {
                RangeType: kind,
                NumDescriptors: 1,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: at,
            };
            let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1)];
            let params = [
                crate::host::root_param_constants(0, 28),
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: params.as_ptr(), ..Default::default() };
            let mut blob = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = d.CreateRootSignature(0, bytes).unwrap();
            let pipeline = |source: &str| -> ID3D12PipelineState {
                let code = crate::host::compile(source, windows::core::s!("main"), windows::core::s!("cs_5_1")).unwrap();
                d.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap()
            };
            let mut queries: Option<ID3D12QueryHeap> = None;
            d.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2 * FRAMES, NodeMask: 0 },
                &mut queries,
            )
            .unwrap();
            let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
            Bench {
                host,
                ngx,
                queue,
                allocator,
                list,
                fence: d.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(),
                at: 0,
                scene: pipeline(SCENE),
                crisp: pipeline(include_str!("../crisp.hlsl")),
                root,
                heap: d
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: 16,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
                    .unwrap(),
                queries: queries.unwrap(),
                ticks: readback(host, u64::from(FRAMES) * 16),
                back: readback(host, u64::from(OUT[0]) * u64::from(OUT[1]) * 8),
                truth: picture(host, OUT, format),
                output: picture(host, OUT, format),
                sharp: picture(host, OUT, format),
            }
        }
    }

    unsafe fn go(&mut self, record: impl FnOnce(&Self, &ID3D12GraphicsCommandList)) {
        // SAFETY: the list's run is waited for before it is made again.
        unsafe {
            self.allocator.Reset().unwrap();
            self.list.Reset(&self.allocator, None).unwrap();
            record(self, &self.list);
            self.list.Close().unwrap();
            self.queue.ExecuteCommandLists(&[Some(self.list.cast().unwrap())]);
            self.at += 1;
            self.queue.Signal(&self.fence, self.at).unwrap();
            while self.fence.GetCompletedValue() < self.at {
                std::thread::yield_now();
            }
        }
    }

    /// One dispatch into `to` (kept readable between passes), reading `from`.
    unsafe fn pass(&self, l: &ID3D12GraphicsCommandList, slot: u32, what: &ID3D12PipelineState, from: Option<&ID3D12Resource>, to: &ID3D12Resource, constants: &[u32; 28], size: [u32; 2], group: u32) {
        // SAFETY: views in our heap, a slot of its own for each pass of a list.
        unsafe {
            let d = &self.host.device;
            let step = d.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            let cpu = self.heap.GetCPUDescriptorHandleForHeapStart().ptr;
            let place = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu + (n * step) as usize };
            d.CreateShaderResourceView(from.unwrap_or(&self.truth), None, place(slot * 2));
            d.CreateUnorderedAccessView(to, None, None, place(slot * 2 + 1));
            l.ResourceBarrier(&[turn(to, REST, WRITE)]);
            l.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            l.SetComputeRootSignature(&self.root);
            l.SetPipelineState(what);
            l.SetComputeRoot32BitConstants(0, 28, constants.as_ptr().cast(), 0);
            let gpu = self.heap.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(slot * 2 * step);
            l.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu });
            l.Dispatch(size[0].div_ceil(group), size[1].div_ceil(group), 1);
            l.ResourceBarrier(&[turn(to, WRITE, REST)]);
        }
    }

    unsafe fn read(&mut self, what: ID3D12Resource) -> Vec<f32> {
        // SAFETY: a texture of `OUT` in the read state and a buffer that holds it.
        unsafe {
            self.go(|b, l| {
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&what),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&b.back),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                                Width: OUT[0],
                                Height: OUT[1],
                                Depth: 1,
                                RowPitch: OUT[0] * 8,
                            },
                        },
                    },
                };
                l.ResourceBarrier(&[turn(&what, REST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                l.ResourceBarrier(&[turn(&what, D3D12_RESOURCE_STATE_COPY_SOURCE, REST)]);
            });
            let mut at = std::ptr::null_mut();
            self.back.Map(0, None, Some(&mut at)).unwrap();
            let px = std::slice::from_raw_parts(at.cast::<[u16; 4]>(), (OUT[0] * OUT[1]) as usize);
            let light = light();
            let luma = px
                .iter()
                .map(|p| {
                    let y = (0.2126 * half(p[0]) + 0.7152 * half(p[1]) + 0.0722 * half(p[2])).max(0.0) / light;
                    (y / (y + 0.25) * 1.25).max(0.0).powf(1.0 / 2.2)
                })
                .collect();
            self.back.Unmap(0, None);
            luma
        }
    }
}

fn light() -> f32 {
    std::env::var("BENCH_LIGHT").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0)
}

/// Decibels of `a` against `b`, and how much of `b`'s finest detail `a` has (1: as much), over three bands each.
fn judge(a: &[f32], b: &[f32]) -> (f32, f32) {
    let (w, h) = (OUT[0] as usize, OUT[1] as usize);
    let (mut error, mut fine, mut should, mut n) = (0f64, 0f64, 0f64, 0u32);
    for y in 40..h - 40 {
        for x in 40..w - 40 {
            let i = y * w + x;
            let lap = |p: &[f32]| f64::from((4.0 * p[i] - p[i - 1] - p[i + 1] - p[i - w] - p[i + w]).abs());
            error += f64::from(a[i] - b[i]).powi(2);
            fine += lap(a);
            should += lap(b);
            n += 1;
        }
    }
    ((-10.0 * (error / f64::from(n)).log10()) as f32, (fine / should) as f32)
}

/// `BENCH_PRESETS=EFJKLM`, `BENCH_SIZES=1536x864,1712x960`, `BENCH_LIGHT=1`; the DLSS folder in `COGNAC_DLSS_PATH`:
/// `cargo test --release -p larp-gpu --lib -- --ignored --nocapture presets_against_the_picture`.
#[test]
#[ignore = "measures on an NVIDIA RTX card with the DLSS library"]
fn presets_against_the_picture_as_it_should_be() {
    println!("{:?}", prepare());
    let host = crate::host::host().unwrap();
    let ngx = NGX.get().expect("NGX");
    let presets = std::env::var("BENCH_PRESETS").unwrap_or_else(|_| "EFJKLM".into());
    let sizes = std::env::var("BENCH_SIZES").unwrap_or_else(|_| "1536x864".into());
    let signs: Vec<f32> = if std::env::var("BENCH_SIGN").is_ok() { vec![1.0, -1.0] } else { vec![1.0] };
    let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
    // SAFETY: plain objects of the test's own, every run waited for.
    unsafe {
        let mut b = Bench::new(host, ngx);
        println!("preset render sign | motion px/frame: PSNR dB, fine detail; the same sharpened 0.4 | GPU ms median");
        for size in sizes.split(',') {
            let render: Vec<u32> = size.split('x').map(|v| v.parse().unwrap()).collect();
            let render = [render[0], render[1]];
            let ratio = OUT[0] as f32 / render[0] as f32;
            let (color, vectors, depth) =
                (picture(host, render, format), picture(host, render, DXGI_FORMAT_R16G16_FLOAT), picture(host, render, DXGI_FORMAT_R32_FLOAT));
            for letter in presets.chars() {
                for &sign in &signs {
                    let mut line = format!("{letter} {}x{} {sign:+} |", render[0], render[1]);
                    let mut costs = Vec::new();
                    for speed in [[0.0f32, 0.0], [3.3, 1.1], [14.7, 2.3], [38.4, 5.7]] {
                        let mut params = std::ptr::null_mut();
                        assert!(succeeded((ngx.allocate)(&mut params)));
                        let map = Map { params, layout: ngx.layout };
                        for (name, v) in [(c"CreationNodeMask", 1), (c"VisibilityNodeMask", 1), (c"Width", render[0]), (c"Height", render[1]), (c"OutWidth", OUT[0]), (c"OutHeight", OUT[1])] {
                            map.set_u32(name, v);
                        }
                        map.set_i32(c"PerfQualityValue", perf_quality(1.0 / ratio));
                        map.set_i32(c"DLSS.Feature.Create.Flags", 0x4B);
                        for hint in [c"DLSS.Hint.Render.Preset.DLAA", c"DLSS.Hint.Render.Preset.Quality", c"DLSS.Hint.Render.Preset.Balanced", c"DLSS.Hint.Render.Preset.Performance", c"DLSS.Hint.Render.Preset.UltraPerformance", c"DLSS.Hint.Render.Preset.UltraQuality"] {
                            map.set_u32(hint, letter as u32 - 'A' as u32 + 1);
                        }
                        let mut handle = std::ptr::null_mut();
                        let mut result = 0;
                        b.go(|b, l| result = (b.ngx.create)(l.as_raw(), NGX_FEATURE_SUPER_SAMPLING, params, &mut handle));
                        if !succeeded(result) {
                            line += &format!(" not made ({result:#x})");
                            break;
                        }
                        let phases = (8.0 * ratio * ratio) as i32;
                        for n in 0..FRAMES {
                            let i = n as i32 % phases + 1;
                            let jitter = [halton(i, 2) - 0.5, halton(i, 3) - 0.5];
                            let camera = [n as f32 * speed[0], n as f32 * speed[1]];
                            let base = Constants { ratio, jitter, camera, footprint: 2f32.powf((1.0 / ratio).log2() - 1.0) * ratio, light: light(), motion: [speed[0] / ratio, speed[1] / ratio], size: render, ..Default::default() };
                            let raw = |c: Constants| std::mem::transmute::<Constants, [u32; 28]>(c);
                            b.go(|b, l| {
                                b.pass(l, 0, &b.scene, None, &color, &raw(base), render, 8);
                                b.pass(l, 1, &b.scene, None, &vectors, &raw(Constants { mode: 2, ..base }), render, 8);
                                b.pass(l, 2, &b.scene, None, &depth, &raw(Constants { mode: 3, ..base }), render, 8);
                                l.ResourceBarrier(&[turn(&b.output, REST, WRITE)]);
                                map.set_resource(c"Color", color.as_raw());
                                map.set_resource(c"Output", b.output.as_raw());
                                map.set_resource(c"Depth", depth.as_raw());
                                map.set_resource(c"MotionVectors", vectors.as_raw());
                                map.set_resource(c"ExposureTexture", std::ptr::null_mut());
                                map.set_f32(c"Jitter.Offset.X", jitter[0] * sign);
                                map.set_f32(c"Jitter.Offset.Y", jitter[1] * sign);
                                map.set_f32(c"MV.Scale.X", 1.0);
                                map.set_f32(c"MV.Scale.Y", 1.0);
                                map.set_i32(c"Reset", i32::from(n == 0));
                                map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
                                map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
                                map.set_f32(c"DLSS.Pre.Exposure", 1.0);
                                map.set_f32(c"DLSS.Exposure.Scale", 1.0);
                                map.set_f32(c"FrameTimeDeltaInMsec", 46.0);
                                l.EndQuery(&b.queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * n);
                                result = (b.ngx.evaluate)(l.as_raw(), handle, params, std::ptr::null());
                                l.EndQuery(&b.queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * n + 1);
                                l.ResourceBarrier(&[turn(&b.output, WRITE, REST)]);
                                if n + 1 == FRAMES {
                                    b.pass(l, 3, &b.scene, None, &b.truth, &raw(Constants { mode: 1, size: OUT, ..base }), OUT, 8);
                                    let mut c = [0u32; 28];
                                    (c[24], c[25], c[26]) = (OUT[0], OUT[1], 0.4f32.to_bits());
                                    b.pass(l, 4, &b.crisp, Some(&b.output), &b.sharp, &c, OUT, 16);
                                    l.ResolveQueryData(&b.queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2 * FRAMES, &b.ticks, 0);
                                }
                            });
                            assert!(succeeded(result), "evaluate {result:#x}");
                        }
                        let (truth, got, sharp) = (b.truth.clone(), b.output.clone(), b.sharp.clone());
                        let (truth, got, sharp) = (b.read(truth), b.read(got), b.read(sharp));
                        let (p, f) = judge(&got, &truth);
                        let (ps, fs) = judge(&sharp, &truth);
                        line += &format!(" {}: {p:.2} {f:.2} / {ps:.2} {fs:.2};", speed[0]);
                        let mut at = std::ptr::null_mut();
                        b.ticks.Map(0, None, Some(&mut at)).unwrap();
                        let ticks = std::slice::from_raw_parts(at.cast::<u64>(), 2 * FRAMES as usize);
                        let per = 1000.0 / b.queue.GetTimestampFrequency().unwrap() as f64;
                        costs.extend(ticks.chunks(2).skip(16).map(|t| (t[1] - t[0]) as f64 * per));
                        b.ticks.Unmap(0, None);
                        (ngx.release)(handle);
                        (ngx.destroy)(params);
                    }
                    costs.sort_by(f64::total_cmp);
                    println!("{line} | {:.2}", costs.get(costs.len() / 2).copied().unwrap_or(0.0));
                }
            }
        }
    }
}
