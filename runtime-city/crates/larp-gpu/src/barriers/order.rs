//! With the title's exact scopes (`crate::perf_flags::EXACT_BARRIERS`) the
//! layer's own copies must still see what was written before them, and what
//! is written after them must wait for their read. Checked on this machine's
//! own card, without the game: a texture is drawn slowly in one value, goes
//! to a shader's read as the title states it, is copied by the layer behind
//! its own barrier, and is drawn in another value at once.
//!
//! `cargo test --release -p larp-gpu a_copy_behind_exact -- --ignored --nocapture`
//!
//! And the barriers a refused pair is split into ([`Global::split`]): that
//! D3D12 takes each of them (a list with one it does not take fails to
//! close, which ends the game), and that a read behind them sees the write.
//!
//! `cargo test --release -p larp-gpu split_barriers_ -- --ignored --nocapture`

use super::cost::{bytecode, compiled};
use super::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const WIDTH: u32 = 1536;
const HEIGHT: u32 = 864;
const PITCH: u32 = WIDTH * 8;
const PS: u32 = 0x10;
const RT: u32 = 0x40;
const RT_ACCESS: u32 = 0x8;

/// The copy's own barriers, as the layer records them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Own {
    /// [`ahead_of_copy`] and [`behind_copy`]: two global barriers.
    Global,
    /// [`bracket`]'s of one layout ([`in_place`]).
    InPlace,
}

#[test]
#[ignore = "requires a D3D12 card with enhanced barriers: run alone in release with --nocapture"]
fn a_copy_behind_exact_barriers_reads_what_was_drawn() {
    const FRAMES: u32 = 60;
    // SAFETY: plain use of a device of this test's own; every list is waited for.
    unsafe {
        // The debug layer says what the specification refuses, where Windows has it.
        let mut debug: Option<ID3D12Debug> = None;
        let checked = D3D12GetDebugInterface(&mut debug).is_ok();
        if let Some(debug) = &debug {
            debug.EnableDebugLayer();
        }
        let mut device: Option<ID3D12Device10> = None;
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a device with enhanced barriers");
        let device = device.unwrap();
        let said: Option<ID3D12InfoQueue> = device.cast().ok();
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        list.Close().unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();

        let heap = |kind| D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
        let mut back: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource(
                &heap(D3D12_HEAP_TYPE_READBACK),
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: u64::from(PITCH * HEIGHT) * 2,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut back,
            )
            .unwrap();
        let back = back.unwrap();
        let mut at = std::ptr::null_mut();
        back.Map(0, None, Some(&mut at)).unwrap();
        let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let mut target: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource3(
                &heap(D3D12_HEAP_TYPE_DEFAULT),
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC1 {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(WIDTH),
                    Height: HEIGHT,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                    ..Default::default()
                },
                D3D12_BARRIER_LAYOUT(LAYOUT_RENDER_TARGET as i32),
                None,
                None,
                None,
                &mut target,
            )
            .unwrap();
        let target = target.unwrap();
        let views: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() }).unwrap();
        let rtv = views.GetCPUDescriptorHandleForHeapStart();
        device.CreateRenderTargetView(&target, None, rtv);

        let parameters = [D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        }];
        let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: parameters.as_ptr(), ..Default::default() };
        let mut blob = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let root: ID3D12RootSignature =
            device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap();
        let (vs, ps) = (compiled("vs", "vs_5_1"), compiled("ps_value", "ps_5_1"));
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
        g.RTVFormats[0] = format;
        let pipeline: ID3D12PipelineState = device.CreateGraphicsPipelineState(&g).unwrap();

        let subresource = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&target),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let place = |which: u32| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&back),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: u64::from(which) * u64::from(PITCH * HEIGHT),
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: WIDTH, Height: HEIGHT, Depth: 1, RowPitch: PITCH },
                },
            },
        };
        // The title's two entries, as `side` passes them with exact scopes.
        let drawn = (LAYOUT_RENDER_TARGET, RT_ACCESS, RT);
        let read = side(LAYOUT_SHADER_RESOURCE, ACCESS_SHADER_RESOURCE, PS, false, true);
        let entry = |a: (u32, u32, u32), b: (u32, u32, u32)| texture(&target, WHOLE, [a.2, b.2], [a.1, b.1], [a.0, b.0]);
        let mut sent = 0;
        for own in [Own::Global, Own::InPlace] {
            for frame in 0..FRAMES {
                allocator.Reset().unwrap();
                list.Reset(&allocator, &pipeline).unwrap();
                list.SetGraphicsRootSignature(&root);
                list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                list.RSSetViewports(&[D3D12_VIEWPORT { Width: WIDTH as f32, Height: HEIGHT as f32, MaxDepth: 1.0, ..Default::default() }]);
                list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: WIDTH as i32, bottom: HEIGHT as i32 }]);
                list.OMSetRenderTargets(1, Some(&rtv), false, None);
                for part in 0..2 {
                    list.SetGraphicsRoot32BitConstants(0, 2, [2 * frame + part + 1, 400u32].as_ptr().cast(), 0);
                    list.DrawInstanced(3, 1, 0, 0);
                    record(&list, &[], &[entry(drawn, read)]);
                    let [ahead, behind] = in_place(&target, WHOLE, read.0, ACCESS_COPY_SOURCE);
                    match own {
                        Own::Global => record(&list, &[Wait::CopyBefore.global()], &[]),
                        Own::InPlace => record(&list, &[], &[ahead]),
                    }
                    list.CopyTextureRegion(&place(part), 0, 0, 0, &subresource, None);
                    match own {
                        Own::Global => record(&list, &[Wait::CopyAfter.global()], &[]),
                        Own::InPlace => record(&list, &[], &[behind]),
                    }
                    record(&list, &[], &[entry(read, drawn)]);
                }
                list.Close().expect("the barriers are ones D3D12 takes");
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                sent += 1;
                queue.Signal(&fence, sent).unwrap();
                while fence.GetCompletedValue() < sent {
                    std::thread::yield_now();
                }
                device.GetDeviceRemovedReason().unwrap();
                for part in 0..2 {
                    let start = (part * PITCH * HEIGHT) as usize;
                    let texels = std::slice::from_raw_parts(at.cast::<u8>().add(start).cast::<u16>(), (PITCH * HEIGHT / 2) as usize);
                    let wanted = half((2 * frame + part + 1) as f32);
                    let wrong = texels.iter().filter(|v| **v != wanted).count();
                    assert_eq!(wrong, 0, "{own:?}, frame {frame}, copy {part}: texels not of this draw");
                }
            }
            println!("{own:?}: {} copies hold their own draw whole", FRAMES * 2);
        }
        let mut refused = Vec::new();
        if let Some(said) = &said {
            for i in 0..said.GetNumStoredMessages() {
                let mut size = 0;
                let _ = said.GetMessage(i, None, &mut size);
                let mut bytes = vec![0u64; size.div_ceil(8)];
                let message = bytes.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if said.GetMessage(i, Some(message), &mut size).is_ok() && (*message).Severity.0 <= D3D12_MESSAGE_SEVERITY_WARNING.0 {
                    refused.push(std::ffi::CStr::from_ptr((*message).pDescription.cast()).to_string_lossy().into_owned());
                }
            }
        }
        println!("the debug layer {}: {refused:?}", if checked && said.is_some() { "ran" } else { "is not there" });
        assert!(refused.iter().all(|m| !m.to_ascii_lowercase().contains("barrier")), "{refused:?}");
    }
}

/// A small whole number as a half float.
fn half(v: f32) -> u16 {
    let bits = v.to_bits();
    ((((bits >> 23) & 0xff) as i32 - 112) << 10) as u16 | ((bits >> 13) & 0x3ff) as u16
}

/// The narrowest scope that goes with each access of the title's mapping.
pub(super) fn scope_of(access: u32) -> u32 {
    const SCOPES: [(u32, u32); 14] = [
        (0x1, 0x8),
        (0x2, SYNC_ALL_SHADING),
        (0x4, 0x4),
        (0x8, RT),
        (0x10, SYNC_COMPUTE_SHADING),
        (0x20, SYNC_DEPTH_STENCIL),
        (0x40, SYNC_DEPTH_STENCIL),
        (0x80, SYNC_COMPUTE_SHADING),
        (0x200, SYNC_EXECUTE_INDIRECT),
        (0x400, SYNC_COPY),
        (0x800, SYNC_COPY),
        (0x1000, 0x400),
        (0x2000, 0x400),
        (0x1_0000, PS),
    ];
    SCOPES.iter().filter(|(a, _)| access & a != 0).fold(0, |all, (_, s)| all | s)
}

#[test]
#[ignore = "requires a D3D12 card with enhanced barriers: run alone in release with --nocapture"]
fn split_barriers_are_taken_and_order_a_read_behind_a_write() {
    const GROUPS: u32 = 1024;
    const BYTES: u64 = GROUPS as u64 * 64 * 4;
    const FRAMES: u32 = 100;
    let bits: Vec<u32> = (0..17).map(|b| 1 << b).filter(|b| ACCESS_IMAGE & b != 0).collect();
    assert!(bits.iter().all(|&b| scope_of(b) != 0));
    let mut sets: Vec<u32> = bits.iter().flat_map(|&a| bits.iter().map(move |&b| a | b)).collect();
    sets.sort_unstable();
    sets.dedup();
    // SAFETY: plain use of a device of this test's own; every list is waited for.
    unsafe {
        let mut device: Option<ID3D12Device10> = None;
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a device with enhanced barriers");
        let device = device.unwrap();
        for (kind, compute) in [(D3D12_COMMAND_LIST_TYPE_DIRECT, false), (D3D12_COMMAND_LIST_TYPE_COMPUTE, true)] {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, kind, &allocator, None).unwrap();
            list.Close().unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut sent = 0;
            let mut run = |list: &ID3D12GraphicsCommandList7| {
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                sent += 1;
                queue.Signal(&fence, sent).unwrap();
                while fence.GetCompletedValue() < sent {
                    std::thread::yield_now();
                }
                device.GetDeviceRemovedReason().unwrap();
            };

            // What a compute queue's list can name at all.
            let of_queue = |a: u32| !compute || a & !(0x2 | 0x10 | 0x80 | 0x200 | 0x400 | 0x800) == 0;
            let (mut pairs, mut parts) = (0, 0);
            let mut refused: Vec<String> = Vec::new();
            let mut one_list: Option<(ID3D12CommandAllocator, ID3D12GraphicsCommandList7)> = None;
            for all in [true, false] {
                for &before in sets.iter().filter(|&&a| of_queue(a)) {
                    let mut taken = Vec::new();
                    for &after in sets.iter().filter(|&&a| of_queue(a)) {
                        let sync = if all { [SYNC_ALL; 2] } else { [scope_of(before), scope_of(after)] };
                        let whole = Global { sync, access: [before, after] };
                        let mut out = Vec::new();
                        if whole.global_takes() {
                            out.push(whole);
                        } else {
                            whole.split(&mut out);
                            pairs += 1;
                            parts += out.len();
                        }
                        // Each alone: a list says only that something in it was refused.
                        for one in out {
                            if one_list.as_ref().is_none_or(|(a, l)| a.Reset().and_then(|()| l.Reset(a, None)).is_err()) {
                                // A list that would not close is not taken up again.
                                let a: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
                                let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, kind, &a, None).unwrap();
                                one_list = Some((a, l));
                            }
                            let list = &one_list.as_ref().unwrap().1;
                            record(list, &[one], &[]);
                            match list.Close() {
                                Ok(()) => taken.push(one),
                                Err(_) => refused.push(format!("{} {:x?} > {:x?}", if one == whole { "whole" } else { "part" }, one.sync, one.access)),
                            }
                        }
                    }
                    allocator.Reset().unwrap();
                    list.Reset(&allocator, None).unwrap();
                    record(&list, &taken, &[]);
                    list.Close().unwrap();
                    run(&list);
                }
            }
            refused.sort();
            refused.dedup();
            assert!(refused.is_empty(), "compute queue {compute}, {} not taken: {refused:#?}", refused.len());
            println!("compute queue {compute}: {pairs} refused pairs as {parts} barriers, all taken");

            let buffer = |heap, flags| {
                let mut made: Option<ID3D12Resource> = None;
                device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &D3D12_RESOURCE_DESC {
                            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                            Width: BYTES,
                            Height: 1,
                            DepthOrArraySize: 1,
                            MipLevels: 1,
                            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                            Flags: flags,
                            ..Default::default()
                        },
                        if heap == D3D12_HEAP_TYPE_READBACK { D3D12_RESOURCE_STATE_COPY_DEST } else { D3D12_RESOURCE_STATE_COMMON },
                        None,
                        &mut made,
                    )
                    .unwrap();
                made.unwrap()
            };
            let write = buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let read = buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let back = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_FLAG_NONE);
            let mut at = std::ptr::null_mut();
            back.Map(0, None, Some(&mut at)).unwrap();
            let view = |kind| D3D12_ROOT_PARAMETER {
                ParameterType: kind,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            };
            let parameters = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 } },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                view(D3D12_ROOT_PARAMETER_TYPE_UAV),
                view(D3D12_ROOT_PARAMETER_TYPE_SRV),
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 3, pParameters: parameters.as_ptr(), ..Default::default() };
            let mut blob = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap();
            let pipeline = |entry| -> ID3D12PipelineState {
                let code = compiled(entry, "cs_5_1");
                device
                    .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        CS: bytecode(&code),
                        ..Default::default()
                    })
                    .unwrap()
            };
            let (writes, reads) = (pipeline("cs_write"), pipeline("cs_read"));

            // A pair of the title's kind that no global barrier takes: a copy's or a target's write
            // beside the shader's, to a read. Then nothing at all, to say whether the check can fail.
            let other = if compute { (ACCESS_INDIRECT_ARGUMENT, SYNC_EXECUTE_INDIRECT) } else { (RT_ACCESS, RT) };
            let refused = Global {
                sync: [SYNC_COMPUTE_SHADING | other.1, SYNC_ALL_SHADING],
                access: [ACCESS_UNORDERED_ACCESS | other.0, ACCESS_SHADER_RESOURCE],
            };
            let mut split = Vec::new();
            assert!(refused.split(&mut split));
            assert!(compute || !refused.global_takes());
            for barriers in [&split[..], &[]] {
                let mut wrong = 0;
                for frame in 0..FRAMES {
                    allocator.Reset().unwrap();
                    list.Reset(&allocator, &writes).unwrap();
                    list.SetComputeRootSignature(&root);
                    list.SetComputeRoot32BitConstants(0, 2, [2 * frame + u32::from(barriers.is_empty()) + 1, 400u32].as_ptr().cast(), 0);
                    list.SetComputeRootUnorderedAccessView(1, write.GetGPUVirtualAddress());
                    list.Dispatch(GROUPS, 1, 1);
                    if !barriers.is_empty() {
                        record(&list, barriers, &[]);
                    }
                    list.SetPipelineState(&reads);
                    list.SetComputeRootUnorderedAccessView(1, read.GetGPUVirtualAddress());
                    list.SetComputeRootShaderResourceView(2, write.GetGPUVirtualAddress());
                    list.Dispatch(GROUPS, 1, 1);
                    record(&list, &[Global { sync: [SYNC_COMPUTE_SHADING, SYNC_COPY], access: [ACCESS_UNORDERED_ACCESS, ACCESS_COPY_SOURCE] }], &[]);
                    list.CopyBufferRegion(&back, 0, &read, 0, BYTES);
                    list.Close().expect("the barriers are ones D3D12 takes");
                    run(&list);
                    let values = std::slice::from_raw_parts(at.cast::<u32>(), (BYTES / 4) as usize);
                    let wanted = 2 * frame + u32::from(barriers.is_empty()) + 1;
                    wrong += u32::from(values.iter().any(|v| *v != wanted));
                }
                println!("compute queue {compute}, {} barriers between: {wrong} of {FRAMES} reads wrong", barriers.len());
                assert!(barriers.is_empty() || wrong == 0, "a read ran ahead of the write: {barriers:?}");
            }
        }
    }
}
