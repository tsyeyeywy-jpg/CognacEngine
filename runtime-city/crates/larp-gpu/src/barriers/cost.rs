//! What a barrier of each kind costs the card, on this machine's own card
//! and without the game: the same small work many times over in one list,
//! with nothing between, or with one kind of barrier between.
//!
//! `cargo test --release -p larp-gpu what_a_barrier_costs -- --ignored --nocapture`

use super::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::PCSTR;

const HLSL: &str = r#"
RWByteAddressBuffer o : register(u0);
cbuffer c : register(b0) { uint at; uint loops; };
float work(float x) { for (uint i = 0; i < loops; i++) x = sin(x * 1.37 + i); return x; }
[numthreads(64, 1, 1)] void cs(uint3 t : SV_DispatchThreadID) {
    float x = work(t.x); if (x > 5) o.Store(at * 4, asuint(x));
}
float4 vs(uint i : SV_VertexID) : SV_Position { return float4(i == 1 ? 3 : -1, i == 2 ? 3 : -1, 0.5, 1); }
float4 ps(float4 p : SV_Position) : SV_Target { return work(p.x + p.y); }
// A buffer written after such work, and one read from it (`super::order`).
ByteAddressBuffer written : register(t0);
[numthreads(64, 1, 1)] void cs_write(uint3 t : SV_DispatchThreadID) { o.Store(t.x * 4, work(t.x) > 5 ? 0 : at); }
[numthreads(64, 1, 1)] void cs_read(uint3 t : SV_DispatchThreadID) { o.Store(t.x * 4, written.Load(t.x * 4)); }
// The draw's number, after work the compiler cannot leave out.
float4 ps_value(float4 p : SV_Position) : SV_Target { return work(p.x + p.y) > 5 ? -1 : (float)at; }
"#;

pub(super) fn compiled(entry: &str, target: &str) -> ID3DBlob {
    let (entry, target) = (format!("{entry}\0"), format!("{target}\0"));
    let mut code = None;
    // SAFETY: valid strings and an out pointer.
    unsafe {
        D3DCompile(HLSL.as_ptr().cast(), HLSL.len(), None, None, None, PCSTR(entry.as_ptr()), PCSTR(target.as_ptr()), 0, 0, &mut code, None)
    }
    .expect("the bench's shaders");
    code.unwrap()
}

pub(super) fn bytecode(b: &ID3DBlob) -> D3D12_SHADER_BYTECODE {
    // SAFETY: a live blob.
    unsafe { D3D12_SHADER_BYTECODE { pShaderBytecode: b.GetBufferPointer(), BytecodeLength: b.GetBufferSize() } }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Work {
    Compute,
    Draw,
    /// A draw, then a dispatch.
    Both,
}

const CS: u32 = SYNC_COMPUTE_SHADING;
const PS: u32 = 0x10;
const RT: u32 = 0x40;
const DS: u32 = SYNC_DEPTH_STENCIL;
const SRV: u32 = ACCESS_SHADER_RESOURCE;
const SRC: u32 = ACCESS_COPY_SOURCE;

#[test]
#[ignore = "requires a D3D12 card with enhanced barriers; timing: run alone in release with --nocapture"]
fn what_a_barrier_costs() {
    const UNITS: u32 = 300;
    const LISTS: usize = 40;
    // SAFETY: plain use of a device of this test's own; every list is waited for.
    unsafe {
        let mut device: Option<ID3D12Device10> = None;
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a device with enhanced barriers");
        let device = device.unwrap();
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        list.Close().unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let buffer = |bytes: u64, kind, flags, state| {
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: flags,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).unwrap();
            made.unwrap()
        };
        let out = buffer(65536, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON);
        let back = buffer(256, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
        let image = |format, flags, layout: u32| {
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC1 {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 1536,
                Height: 864,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT(layout as i32), None, None, None, &mut made)
                .unwrap();
            made.unwrap()
        };
        let colour = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let both = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let target = image(colour, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, LAYOUT_RENDER_TARGET);
        let read: Vec<ID3D12Resource> = (0..8).map(|_| image(colour, both, LAYOUT_GENERIC_READ)).collect();
        let depth = image(DXGI_FORMAT_R32_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, LAYOUT_GENERIC_READ);
        let views: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() }).unwrap();
        let rtv = views.GetCPUDescriptorHandleForHeapStart();
        device.CreateRenderTargetView(&target, None, rtv);

        let parameters = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: parameters.as_ptr(), ..Default::default() };
        let mut blob = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let root: ID3D12RootSignature =
            device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap();
        let (cs, vs, ps) = (compiled("cs", "cs_5_1"), compiled("vs", "vs_5_1"), compiled("ps", "ps_5_1"));
        let compute: ID3D12PipelineState = device
            .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: bytecode(&cs),
                ..Default::default()
            })
            .unwrap();
        let mut g = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            VS: bytecode(&vs),
            PS: bytecode(&ps),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        g.BlendState.RenderTarget[0].RenderTargetWriteMask = 15;
        g.RTVFormats[0] = colour;
        let draw: ID3D12PipelineState = device.CreateGraphicsPipelineState(&g).unwrap();
        let mut times: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut times).unwrap();
        let times = times.unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let mut stamps = std::ptr::null_mut();
        back.Map(0, None, Some(&mut stamps)).unwrap();

        let tex = |r: &ID3D12Resource, sync, access, layout| Texture { sync, access, layout, resource: r.as_raw(), sub: WHOLE, flags: 0 };
        // Read and read again, as the layer passes it and as the title states it.
        let again = |r, sync: [u32; 2]| tex(r, sync, [SRV | SRC; 2], [LAYOUT_GENERIC_READ; 2]);
        // There and back by turns.
        let turn = |r: &ID3D12Resource, i: u32, a: (u32, u32, u32), b: (u32, u32, u32)| {
            let (a, b) = if i % 2 == 0 { (a, b) } else { (b, a) };
            tex(r, [a.0, b.0], [a.1, b.1], [a.2, b.2])
        };
        type Between<'a> = (&'a str, Box<dyn Fn(u32) -> (Vec<Global>, Vec<Texture>) + 'a>);
        let r = &read[0];
        let read_all = (SYNC_ALL_SHADING, SRV, LAYOUT_GENERIC_READ);
        let read_copy = (SYNC_ALL_SHADING | SYNC_COPY, SRV | SRC, LAYOUT_GENERIC_READ);
        let kinds: Vec<Between> = vec![
            ("nothing", Box::new(|_| (vec![], vec![]))),
            ("one texture read, read again: PS|COPY > CS|COPY", Box::new(|_| (vec![], vec![again(r, [PS | SYNC_COPY, CS | SYNC_COPY])]))),
            ("the same, PS > CS", Box::new(|_| (vec![], vec![again(r, [PS, CS])]))),
            ("the same, ALL_SHADING > ALL_SHADING", Box::new(|_| (vec![], vec![again(r, [SYNC_ALL_SHADING; 2])]))),
            ("the same, ALL > ALL", Box::new(|_| (vec![], vec![again(r, [SYNC_ALL; 2])]))),
            ("eight textures read, read again: PS|COPY > CS|COPY", Box::new(|_| (vec![], read.iter().map(|r| again(r, [PS | SYNC_COPY, CS | SYNC_COPY])).collect()))),
            ("global UAV > UAV, CS > CS", Box::new(|_| (vec![Global { sync: [CS, CS], access: [ACCESS_UNORDERED_ACCESS; 2] }], vec![]))),
            ("global any > any, ALL > ALL", Box::new(|_| (vec![FULL], vec![]))),
            ("global UAV > read, CS > ALL_SHADING", Box::new(|_| (vec![Global { sync: [CS, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, SRV] }], vec![]))),
            ("global UAV > read and constants, CS > ALL_SHADING", Box::new(|_| (vec![Global { sync: [CS, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, SRV | ACCESS_CONSTANT_BUFFER] }], vec![]))),
            ("global UAV > indirect, CS > EXECUTE_INDIRECT", Box::new(|_| (vec![Global { sync: [CS, SYNC_EXECUTE_INDIRECT], access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT] }], vec![]))),
            ("global UAV > indirect and read, CS > EXECUTE_INDIRECT|CS", Box::new(|_| (vec![Global { sync: [CS, SYNC_EXECUTE_INDIRECT | CS], access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT | SRV] }], vec![]))),
            ("global UAV > UAV, ALL_SHADING > ALL_SHADING", Box::new(|_| (vec![Global { sync: [SYNC_ALL_SHADING, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS] }], vec![]))),
            ("global any > any, CS > ALL_SHADING", Box::new(|_| (vec![Global { sync: [CS, SYNC_ALL_SHADING], access: [ACCESS_COMMON, ACCESS_COMMON] }], vec![]))),
            ("global any > any, CS > CS", Box::new(|_| (vec![Global { sync: [CS, CS], access: [ACCESS_COMMON, ACCESS_COMMON] }], vec![]))),
            ("global copied > read, COPY > ALL_SHADING", Box::new(|_| (vec![Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_DEST, SRV] }], vec![]))),
            ("global read > copied, ALL_SHADING > COPY", Box::new(|_| (vec![Global { sync: [SYNC_ALL_SHADING, SYNC_COPY], access: [SRV, ACCESS_COPY_DEST] }], vec![]))),
            ("global UAV > read, ALL > ALL", Box::new(|_| (vec![Global { sync: [SYNC_ALL, SYNC_ALL], access: [ACCESS_UNORDERED_ACCESS, SRV] }], vec![]))),
            ("unordered access <> read", Box::new(|i| (vec![], vec![turn(r, i, read_all, (CS, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS))]))),
            ("unordered access <> read with the layer's COPY", Box::new(|i| (vec![], vec![turn(r, i, read_copy, (CS, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS))]))),
            ("target <> read", Box::new(|i| (vec![], vec![turn(r, i, read_all, (RT, 0x8, LAYOUT_RENDER_TARGET))]))),
            ("target <> read with the layer's COPY", Box::new(|i| (vec![], vec![turn(r, i, read_copy, (RT, 0x8, LAYOUT_RENDER_TARGET))]))),
            ("depth write <> read with the layer's COPY", Box::new(|i| (vec![], vec![turn(&depth, i, read_copy, (DS, ACCESS_DEPTH_STENCIL_WRITE, LAYOUT_DEPTH_STENCIL_WRITE))]))),
            ("depth read <> read with the layer's COPY", Box::new(|i| (vec![], vec![turn(&depth, i, read_copy, (DS, 0x40, LAYOUT_DEPTH_STENCIL_READ))]))),
        ];
        let mut at = 0;
        for work in [Work::Compute, Work::Draw, Work::Both] {
            let mut none = 0.0;
            for (name, between) in &kinds {
                let mut took = Vec::new();
                for _ in 0..LISTS {
                    allocator.Reset().unwrap();
                    list.Reset(&allocator, None).unwrap();
                    list.SetComputeRootSignature(&root);
                    list.SetGraphicsRootSignature(&root);
                    list.SetComputeRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
                    list.SetGraphicsRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
                    list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    list.RSSetViewports(&[D3D12_VIEWPORT { Width: 1536.0, Height: 864.0, MaxDepth: 1.0, ..Default::default() }]);
                    list.OMSetRenderTargets(1, Some(&rtv), false, None);
                    list.EndQuery(&times, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    for i in 0..UNITS {
                        let (globals, textures) = between(i);
                        if !(globals.is_empty() && textures.is_empty()) {
                            record(&list, &globals, &textures);
                        }
                        let one = work == Work::Draw || work == Work::Both && i % 2 == 0;
                        if one {
                            let x = (i as i32 % 8) * 160;
                            list.RSSetScissorRects(&[RECT { left: x, top: 0, right: x + 160, bottom: 200 }]);
                            list.SetPipelineState(&draw);
                            list.SetGraphicsRoot32BitConstants(1, 2, [i, 60u32].as_ptr().cast(), 0);
                            list.DrawInstanced(3, 1, 0, 0);
                        } else {
                            list.SetPipelineState(&compute);
                            list.SetComputeRoot32BitConstants(1, 2, [i, 60u32].as_ptr().cast(), 0);
                            list.Dispatch(500, 1, 1);
                        }
                    }
                    // Layouts back where the next list finds them: an even number of turns.
                    const { assert!(UNITS % 2 == 0) };
                    list.EndQuery(&times, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    list.ResolveQueryData(&times, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
                    list.Close().unwrap();
                    queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                    at += 1;
                    queue.Signal(&fence, at).unwrap();
                    while fence.GetCompletedValue() < at {
                        std::thread::yield_now();
                    }
                    device.GetDeviceRemovedReason().unwrap();
                    let t = std::slice::from_raw_parts(stamps.cast::<u64>(), 2);
                    took.push((t[1] - t[0]) as f64 / hz * 1e6);
                }
                took.sort_by(f64::total_cmp);
                let us = took[LISTS / 2];
                if *name == "nothing" {
                    none = us;
                }
                println!("{work:?}: {us:8.1} us, {:6.2} us a barrier: {name}", (us - none) / f64::from(UNITS));
            }
        }
    }
}
