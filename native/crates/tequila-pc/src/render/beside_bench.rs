//! What Ray Reconstruction's models cost beside the next frame's work, not only alone: draws of small triangles, small dispatches behind each other and
//! large ones on the graphics queue, and the model on a queue for dispatches, both begun at once. No game. (`LARP_DLSS_INT8` and `LARP_DLSS_INT8_DIR`
//! as for the game.)
//!
//!   LARP_DLSS_PATH=<nvngx_dlssd.dll's folder> <tests> beside_bench --ignored --nocapture
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

use super::super::passes::{texture, turn};
use super::super::testgpu::{Gpu, committed};
use super::*;

const WORK: &str = r"
cbuffer C : register(b0) { uint rounds; };
RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint a = id.x;
    [loop] for (uint i = 0; i < rounds; i++) a = a * 1664525u + o.Load(((id.x * 64u + i * 4096u) + (a & 0xf0u)) & 0x3ffffcu);
    if (a == 0x12345678u) o.Store(0, a);
}";
const DRAW: &str = r"
float4 vs(uint v : SV_VertexID) : SV_Position {
    uint t = v / 3; float2 at = float2((t * 73u) % 1600u, (t / 7u) % 900u) / float2(800, 450) - 1.0;
    return float4(at + float2(v % 3 == 1 ? 0.0025 : 0.0, v % 3 == 2 ? 0.0044 : 0.0), 0.5, 1.0);
}
float4 ps(float4 p : SV_Position) : SV_Target { return frac(p.xyxy * 0.013); }";

fn compiled(text: &str, name: windows::core::PCSTR, to: windows::core::PCSTR) -> ID3DBlob {
    let (mut code, mut said) = (None, None);
    // SAFETY: the text lives through the call.
    let done = unsafe { D3DCompile(text.as_ptr().cast(), text.len(), None, None, None, name, to, 0, 0, &mut code, Some(&mut said)) };
    done.expect("a program");
    code.unwrap()
}

fn code(blob: &ID3DBlob) -> D3D12_SHADER_BYTECODE {
    // SAFETY: the caller keeps the blob.
    unsafe { D3D12_SHADER_BYTECODE { pShaderBytecode: blob.GetBufferPointer(), BytecodeLength: blob.GetBufferSize() } }
}

struct Loads {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    work: ID3D12PipelineState,
    draw: ID3D12PipelineState,
    bytes: ID3D12Resource,
    target: ID3D12Resource,
    views: ID3D12DescriptorHeap,
}

enum What {
    Work(u32),
    /// Triangles, and dispatches behind them.
    Draws(u32, u32),
    /// So many small dispatches, each behind the one before: most of the engine's frame.
    Small(u32),
}

type List = (ID3D12GraphicsCommandList7, ID3D12CommandAllocator);

impl Loads {
    fn new(gpu: &Gpu) -> Loads {
        use windows::core::s;
        let device = gpu.device.clone();
        // SAFETY: plain creations; all that is named lives through the calls.
        unsafe {
            let parameters = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { Num32BitValues: 1, ..Default::default() } },
                    ..Default::default()
                },
                D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV, ..Default::default() },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: parameters.as_ptr(), ..Default::default() };
            let mut blob = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            let root: ID3D12RootSignature = device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap();
            let cs = compiled(WORK, s!("main"), s!("cs_5_1"));
            let borrowed = || std::mem::ManuallyDrop::new(Some(root.clone()));
            let work = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC { pRootSignature: borrowed(), CS: code(&cs), ..Default::default() }).unwrap();
            let (vs, ps) = (compiled(DRAW, s!("vs"), s!("vs_5_1")), compiled(DRAW, s!("ps"), s!("ps_5_1")));
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: borrowed(),
                VS: code(&vs),
                PS: code(&ps),
                SampleMask: u32::MAX,
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                ..Default::default()
            };
            desc.BlendState.RenderTarget[0].RenderTargetWriteMask = 15;
            desc.RTVFormats[0] = DXGI_FORMAT_R16G16B16A16_FLOAT;
            let draw = device.CreateGraphicsPipelineState(&desc).unwrap();
            let bytes = committed(&device, D3D12_HEAP_TYPE_DEFAULT, 4 << 20, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let mut target = None;
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 1600,
                Height: 900,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target).unwrap();
            let target: ID3D12Resource = target.unwrap();
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() }).unwrap();
            device.CreateRenderTargetView(&target, None, views.GetCPUDescriptorHandleForHeapStart());
            Loads { device, root, work, draw, bytes, target, views }
        }
    }

    fn list(&self, kind: D3D12_COMMAND_LIST_TYPE, record: impl FnOnce(&ID3D12GraphicsCommandList7)) -> List {
        // SAFETY: plain creations; a list of ours.
        unsafe {
            let a: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind).unwrap();
            let l: ID3D12GraphicsCommandList7 = self.device.CreateCommandList(0, kind, &a, None).unwrap();
            record(&l);
            l.Close().unwrap();
            (l, a)
        }
    }

    fn of(&self, kind: D3D12_COMMAND_LIST_TYPE, what: &What) -> List {
        self.list(kind, |l| {
            // SAFETY: an open list; what it names is ours.
            unsafe {
                let work = |rounds: u32| {
                    l.SetComputeRootSignature(&self.root);
                    l.SetPipelineState(&self.work);
                    l.SetComputeRootUnorderedAccessView(1, self.bytes.GetGPUVirtualAddress());
                    // (Several behind each other, as the engine's are.)
                    for _ in 0..4 {
                        l.SetComputeRoot32BitConstant(0, rounds, 0);
                        l.Dispatch(1024, 1, 1);
                        let all = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
                        l.ResourceBarrier(&[all]);
                    }
                };
                match *what {
                    What::Work(rounds) => work(rounds),
                    What::Small(many) => {
                        l.SetComputeRootSignature(&self.root);
                        l.SetPipelineState(&self.work);
                        l.SetComputeRootUnorderedAccessView(1, self.bytes.GetGPUVirtualAddress());
                        l.SetComputeRoot32BitConstant(0, 12, 0);
                        for _ in 0..many {
                            l.Dispatch(256, 1, 1);
                            l.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
                        }
                    }
                    What::Draws(triangles, rounds) => {
                        l.SetGraphicsRootSignature(&self.root);
                        l.SetPipelineState(&self.draw);
                        l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                        l.RSSetViewports(&[D3D12_VIEWPORT { Width: 1600.0, Height: 900.0, MaxDepth: 1.0, ..Default::default() }]);
                        l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1600, bottom: 900 }]);
                        l.OMSetRenderTargets(1, Some(&self.views.GetCPUDescriptorHandleForHeapStart()), false, None);
                        for _ in 0..8 {
                            l.DrawInstanced(triangles / 8 * 3, 1, 0, 0);
                        }
                        if rounds != 0 {
                            work(rounds);
                        }
                    }
                }
            }
        })
    }

    fn queue(&self, kind: D3D12_COMMAND_LIST_TYPE, first: i32) -> ID3D12CommandQueue {
        // SAFETY: a plain creation.
        unsafe { self.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, Priority: first, ..Default::default() }) }.unwrap()
    }

    fn fence(&self) -> ID3D12Fence {
        // SAFETY: a plain creation.
        unsafe { self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap()
    }
}

fn middle(mut all: Vec<f64>) -> f64 {
    all.sort_by(f64::total_cmp);
    all[all.len() / 2]
}

const DIRECT: D3D12_COMMAND_LIST_TYPE = D3D12_COMMAND_LIST_TYPE_DIRECT;
const COMPUTE: D3D12_COMMAND_LIST_TYPE = D3D12_COMMAND_LIST_TYPE_COMPUTE;

#[test]
#[ignore = "measures how the queues share NVIDIA's card (`LARP_DLSS_PATH`)"]
fn ray_reconstruction_beside_a_frame() {
    super::super::unlock::before_the_device();
    let gpu = Gpu::get().expect("a card");
    println!("{:?}", prepare(&gpu.device, &super::super::nvidia_files::folders()));
    let ngx = NGX.get().expect("the driver's part");
    let loads = Loads::new(&gpu);
    let (wide, render) = (DXGI_FORMAT_R16G16B16A16_FLOAT, [1600, 900]);
    let of = |size, format| texture(&gpu.device, size, format).unwrap();
    let given = [
        (c"Color", of(render, wide)),
        (c"Depth", of(render, DXGI_FORMAT_R32_FLOAT)),
        (c"MotionVectors", of(render, DXGI_FORMAT_R16G16_FLOAT)),
        (c"ExposureTexture", of([1, 1], DXGI_FORMAT_R32_FLOAT)),
        (c"DLSS.Input.Bias.Current.Color.Mask", of(render, DXGI_FORMAT_R8_UNORM)),
        (c"DLSS.Input.DiffuseAlbedo", of(render, wide)),
        (c"DLSS.Input.SpecularAlbedo", of(render, wide)),
        (c"GBuffer.Normals", of(render, wide)),
        (c"DLSSD.SpecularHitDistance", of(render, DXGI_FORMAT_R16_FLOAT)),
    ];
    let (graphics, last) = (loads.queue(DIRECT, 0), loads.queue(COMPUTE, 0));
    // What the frame has to do, and how long that takes alone: draws of small triangles, small dispatches behind each other, large ones.
    let pieces = [("draws", What::Draws(1_600_000, 0), 12), ("small dispatches", What::Small(300), 12), ("large dispatches", What::Work(200), 12)];
    // Both queues begin at once: when each is through.
    let together = |rays: Option<&dyn Fn() -> List>, piece: Option<(&What, u32)>| {
        let (mut frame, mut end) = (Vec::new(), Vec::new());
        for _ in 0..11 {
            let (go, g, r) = (loads.fence(), loads.fence(), loads.fence());
            let mut kept = Vec::new();
            // SAFETY: closed lists of ours, which live until all has run.
            unsafe {
                graphics.Wait(&go, 1).unwrap();
                last.Wait(&go, 1).unwrap();
                if let Some(rays) = rays {
                    kept.push(rays());
                    last.ExecuteCommandLists(&[kept.last().unwrap().0.cast().ok()]);
                }
                last.Signal(&r, 1).unwrap();
                for _ in 0..piece.map_or(0, |p| p.1) {
                    kept.push(loads.of(DIRECT, piece.unwrap().0));
                    graphics.ExecuteCommandLists(&[kept.last().unwrap().0.cast().ok()]);
                }
                graphics.Signal(&g, 1).unwrap();
                std::thread::sleep(Duration::from_millis(2));
                let began = Instant::now();
                go.Signal(1).unwrap();
                let wait = |fence: &ID3D12Fence| {
                    fence.SetEventOnCompletion(1, Default::default()).unwrap();
                    began.elapsed().as_secs_f64() * 1e3
                };
                let shared = super::super::testgpu::Shared(r.clone());
                let (a, b) = std::thread::scope(|s| {
                    let b = s.spawn(move || {
                        let shared = shared;
                        shared.0.SetEventOnCompletion(1, Default::default()).unwrap();
                        began.elapsed().as_secs_f64() * 1e3
                    });
                    (wait(&g), b.join().unwrap())
                });
                frame.push(a);
                end.push(b);
            }
        }
        (middle(frame), middle(end))
    };
    let alone = pieces.each_ref().map(|(_, what, many)| together(None, Some((what, *many))).0);
    for ((name, ..), took) in pieces.iter().zip(alone) {
        println!("{name}: {took:.2} ms alone");
    }
    // (Presets by their letters' numbers: D 4, E 5, F 6.)
    for (model, output) in [(4, [1600, 900]), (5, [1600, 900]), (6, [1600, 900]), (4, [2560, 1440]), (5, [2560, 1440]), (6, [2560, 1440])] {
        let request = Request::of(HDR | DEPTH_INVERTED, render, render, output, false);
        let made = match on_a_list_of_ours(&gpu.device, |list| feature_with(ngx, list.as_raw(), request, true, Some(model), model, [model; 6])) {
            Ok(made) => made,
            Err(why) => {
                println!("model {model}, {output:?}: {why}");
                continue;
            }
        };
        let out = of(output, wide);
        let map = Map(made.params as *mut Params);
        given.iter().for_each(|(name, t)| map.resource(name, t.as_raw()));
        map.resource(c"Output", out.as_raw());
        for (name, value) in [(c"MV.Scale.X", 1.0), (c"MV.Scale.Y", 1.0), (c"DLSS.Pre.Exposure", 1.0), (c"DLSS.Exposure.Scale", 1.0), (c"Sharpness", 0.0), (c"FrameTimeDeltaInMsec", 36.0), (c"Jitter.Offset.X", 0.2), (c"Jitter.Offset.Y", -0.1)] {
            map.f32(name, value);
        }
        map.i32(c"Reset", 0);
        map.u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
        map.u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
        gpu.run(|l| turn(l, &out, Is::Home, Is::Written));
        let rays = || {
            loads.list(COMPUTE, |l| {
                // SAFETY: an open list; all that is named lives until it has run.
                let said = unsafe { (ngx.evaluate)(l.as_raw(), made.handle as *const c_void, map.0, std::ptr::null()) };
                assert!(well(said), "{said:#x}");
            })
        };
        together(Some(&rays), None);
        let by_itself = together(Some(&rays), None).1;
        println!("model {model}, {output:?}: {by_itself:.2} ms alone");
        for ((name, what, many), took) in pieces.iter().zip(alone) {
            let (frame, end) = together(Some(&rays), Some((what, *many)));
            let whole = frame.max(end);
            println!("    beside {name}: the frame {took:.2} -> {frame:.2}, Ray Reconstruction {by_itself:.2} -> {end:.2}; both {whole:.2} of {:.2}, {:.2} saved", took + by_itself, took + by_itself - whole);
        }
        // SAFETY: made by the library for us; the card is through with it.
        unsafe {
            (ngx.release)(made.handle as *mut c_void);
            (ngx.destroy)(made.params as *mut Params);
        }
    }
}

/// What the card takes over the bus, and what of its memory lies beside it, while Ray Reconstruction runs alone: nothing of a frame's is there, so
/// whatever `nvidia-smi dmon -s t` shows meanwhile is the library's own. `BUS_SECONDS`: how long (6).
#[test]
#[ignore = "a card for itself and NVIDIA's files (`LARP_DLSS_PATH`); measures"]
fn what_ray_reconstruction_takes_over_the_bus() {
    super::super::unlock::before_the_device();
    let gpu = Gpu::get().expect("a card");
    println!("{:?}", prepare(&gpu.device, &super::super::nvidia_files::folders()));
    let ngx = NGX.get().expect("the driver's part");
    let loads = Loads::new(&gpu);
    let seconds = std::env::var("BUS_SECONDS").ok().and_then(|v| v.parse().ok()).unwrap_or(6.0);
    // (On the card, and beside it.)
    let memory = || {
        // SAFETY: plain questions to Windows about the card of this device.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
            let adapter: IDXGIAdapter3 = factory.EnumAdapterByLuid(gpu.device.GetAdapterLuid()).unwrap();
            [DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL].map(|group| {
                let mut said = Default::default();
                adapter.QueryVideoMemoryInfo(0, group, &mut said).unwrap();
                said.CurrentUsage >> 20
            })
        }
    };
    let clock = || {
        let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() % 86400;
        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    };
    let (wide, render, output) = (DXGI_FORMAT_R16G16B16A16_FLOAT, [1600, 900], [2560, 1440]);
    let of = |size, format| texture(&gpu.device, size, format).unwrap();
    let given = [
        (c"Color", of(render, wide)),
        (c"Depth", of(render, DXGI_FORMAT_R32_FLOAT)),
        (c"MotionVectors", of(render, DXGI_FORMAT_R16G16_FLOAT)),
        (c"ExposureTexture", of([1, 1], DXGI_FORMAT_R32_FLOAT)),
        (c"DLSS.Input.Bias.Current.Color.Mask", of(render, DXGI_FORMAT_R8_UNORM)),
        (c"DLSS.Input.DiffuseAlbedo", of(render, wide)),
        (c"DLSS.Input.SpecularAlbedo", of(render, wide)),
        (c"GBuffer.Normals", of(render, wide)),
        (c"DLSSD.SpecularHitDistance", of(render, DXGI_FORMAT_R16_FLOAT)),
    ];
    let run = |name: &str, list: &dyn Fn() -> List| {
        let queue = loads.queue(COMPUTE, 0);
        let (began, mut times) = (Instant::now(), 0);
        println!("{} begins {name}", clock());
        while began.elapsed().as_secs_f64() < seconds {
            let (l, fence) = (list(), loads.fence());
            // SAFETY: a closed list of ours, which lives until it has run.
            unsafe {
                queue.ExecuteCommandLists(&[l.0.cast().ok()]);
                queue.Signal(&fence, 1).unwrap();
                fence.SetEventOnCompletion(1, Default::default()).unwrap();
            }
            times += 1;
        }
        println!("{} ends {name}: {times} times, {:.2} ms each; memory on the card and beside it {:?} MiB", clock(), began.elapsed().as_secs_f64() * 1e3 / f64::from(times), memory());
    };
    println!("before the feature: {:?} MiB", memory());
    run("plain dispatches", &|| loads.of(COMPUTE, &What::Work(200)));
    let request = Request::of(HDR | DEPTH_INVERTED, render, render, output, false);
    let made = on_a_list_of_ours(&gpu.device, |list| feature_with(ngx, list.as_raw(), request, true, Some(6), 6, [6; 6])).unwrap();
    println!("with the feature: {:?} MiB", memory());
    let out = of(output, wide);
    let map = Map(made.params as *mut Params);
    given.iter().for_each(|(name, t)| map.resource(name, t.as_raw()));
    map.resource(c"Output", out.as_raw());
    for (name, value) in [(c"MV.Scale.X", 1.0), (c"MV.Scale.Y", 1.0), (c"DLSS.Pre.Exposure", 1.0), (c"DLSS.Exposure.Scale", 1.0), (c"Sharpness", 0.0), (c"FrameTimeDeltaInMsec", 36.0), (c"Jitter.Offset.X", 0.2), (c"Jitter.Offset.Y", -0.1)] {
        map.f32(name, value);
    }
    map.i32(c"Reset", 0);
    map.u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
    map.u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
    gpu.run(|l| turn(l, &out, Is::Home, Is::Written));
    run("Ray Reconstruction", &|| {
        loads.list(COMPUTE, |l| {
            // SAFETY: an open list; all that is named lives until it has run.
            let said = unsafe { (ngx.evaluate)(l.as_raw(), made.handle as *const c_void, map.0, std::ptr::null()) };
            assert!(well(said), "{said:#x}");
        })
    });
    run("plain dispatches again", &|| loads.of(COMPUTE, &What::Work(200)));
    // SAFETY: made by the library for us; the card is through with it.
    unsafe {
        (ngx.release)(made.handle as *mut c_void);
        (ngx.destroy)(made.params as *mut Params);
    }
}

/// Whether the card has more done when dispatches run on queues beside the graphics queue than behind its own work, and on how many of them.
#[test]
#[ignore = "a card for itself; measures"]
fn dispatches_beside_the_graphics_queue() {
    super::super::unlock::before_the_device();
    let gpu = Gpu::get().expect("a card");
    let loads = Loads::new(&gpu);
    // The same work every time, on queues as named; when the last of them is through.
    let took = |plan: &[(D3D12_COMMAND_LIST_TYPE, Vec<&What>)]| {
        let queues: Vec<_> = plan.iter().map(|(kind, _)| loads.queue(*kind, 0)).collect();
        middle(
            (0..13)
                .map(|_| {
                    let go = loads.fence();
                    let ends: Vec<_> = plan.iter().map(|_| loads.fence()).collect();
                    let mut kept = Vec::new();
                    // SAFETY: closed lists of ours, which live until all has run.
                    unsafe {
                        for ((queue, (kind, all)), end) in queues.iter().zip(plan).zip(&ends) {
                            queue.Wait(&go, 1).unwrap();
                            for what in all {
                                kept.push(loads.of(*kind, what));
                                queue.ExecuteCommandLists(&[kept.last().unwrap().0.cast().ok()]);
                            }
                            queue.Signal(end, 1).unwrap();
                        }
                        std::thread::sleep(Duration::from_millis(2));
                        let began = Instant::now();
                        go.Signal(1).unwrap();
                        ends.iter().for_each(|f| f.SetEventOnCompletion(1, Default::default()).unwrap());
                        began.elapsed().as_secs_f64() * 1e3
                    }
                })
                .collect(),
        )
    };
    let (draws, small, large) = (What::Draws(1_600_000, 0), What::Small(25), What::Work(50));
    let times = |what, n: usize| std::iter::repeat_n(what, n).collect::<Vec<&What>>();
    for (name, other) in [("small dispatches", &small), ("large dispatches", &large)] {
        for (own, own_name) in [(&draws, "draws"), (&small, "small dispatches")] {
            let side = 12;
            let mut one = times(own, 8);
            one.extend(times(other, side));
            let (a, b) = (took(&[(DIRECT, times(own, 8))]), took(&[(DIRECT, times(other, side))]));
            let whole = took(&[(DIRECT, one)]);
            let beside = took(&[(DIRECT, times(own, 8)), (COMPUTE, times(other, side))]);
            let three = took(&[(DIRECT, times(own, 8)), (COMPUTE, times(other, side / 3)), (COMPUTE, times(other, side / 3)), (COMPUTE, times(other, side / 3))]);
            let direct = took(&[(DIRECT, times(own, 8)), (DIRECT, times(other, side))]);
            println!("{own_name} {a:.2} ms and {name} {b:.2} ms: on one queue {whole:.2}; on a compute queue beside it {beside:.2}; on three {three:.2}; on another graphics queue {direct:.2}");
        }
    }
}
