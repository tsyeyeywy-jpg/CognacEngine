//! Times small compute programs on the host GPU, one against the other: what a form the
//! translator emits costs beside another form of it.
//!
//! `cargo run --release -p larp-shader --example gpubench -- <a.dxil> <b.dxil> ...`
//!
//! Each program reads raw buffer views of one 1 MiB buffer from the view heap (slots 0 to 7) and
//! constant buffer views of its first 64 KiB (slots 8 to 15), typed views of four floats (16 to
//! 23) and of four words (32 to 39), structured views of 16 bytes (24 to 31) and of 4 (56 to 63), writable raw views (40 to 47) and
//! structured ones (48 to 55); a root SRV at `t0` and
//! a root CBV at `b1` show it too. It takes four words at `b0` and writes
//! to `u0`. Rounds go over all programs in turn, so that a change of the card's clock falls on
//! each alike; the line gives the median of a program's rounds. The first four words of `u0` are
//! printed too, for a program that counts what it found wrong.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    if let Err(e) = bench::run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod bench {
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    const BYTES: u64 = 1 << 20;
    const ROUNDS: usize = 41;

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let files: Vec<String> = std::env::args().skip(1).collect();
        // SAFETY: plain D3D12 calls on live objects; every buffer a command names lives to the
        // fence's end.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device)?;
            let device = device.ok_or("no device")?;
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                ..Default::default()
            })?;
            let buffer = |heap: D3D12_HEAP_TYPE, bytes: u64, flags, state| -> windows::core::Result<ID3D12Resource> {
                let mut r: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                        Width: bytes,
                        Height: 1,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                        Flags: flags,
                        ..Default::default()
                    },
                    state,
                    None,
                    &mut r,
                )?;
                Ok(r.unwrap())
            };
            let none = D3D12_RESOURCE_FLAG_NONE;
            let up = buffer(D3D12_HEAP_TYPE_UPLOAD, BYTES, none, D3D12_RESOURCE_STATE_GENERIC_READ)?;
            let src = buffer(
                D3D12_HEAP_TYPE_DEFAULT,
                BYTES,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COMMON,
            )?;
            let out = buffer(
                D3D12_HEAP_TYPE_DEFAULT,
                1 << 22,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COMMON,
            )?;
            let back = buffer(D3D12_HEAP_TYPE_READBACK, 65536, none, D3D12_RESOURCE_STATE_COPY_DEST)?;
            let mut at = std::ptr::null_mut();
            up.Map(0, None, Some(&mut at))?;
            for i in 0..(BYTES / 4) as usize {
                at.cast::<f32>().add(i).write(1.0 + (i % 977) as f32 * 1.0e-3);
            }
            up.Unmap(0, None);
            let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 64,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let slot = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i * step,
            };
            for i in 0..8 {
                device.CreateShaderResourceView(
                    &src,
                    Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                        Format: DXGI_FORMAT_R32_TYPELESS,
                        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                            Buffer: D3D12_BUFFER_SRV {
                                FirstElement: i as u64 * 4,
                                NumElements: (BYTES / 4) as u32 - i as u32 * 4,
                                StructureByteStride: 0,
                                Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                            },
                        },
                    }),
                    slot(i),
                );
                device.CreateConstantBufferView(
                    Some(&D3D12_CONSTANT_BUFFER_VIEW_DESC {
                        BufferLocation: src.GetGPUVirtualAddress() + i as u64 * 256,
                        SizeInBytes: 65536 - 2048,
                    }),
                    slot(8 + i),
                );
                let typed = |format, stride: u32| D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV {
                            FirstElement: i as u64,
                            NumElements: (BYTES / 16) as u32 - i as u32,
                            StructureByteStride: stride,
                            Flags: D3D12_BUFFER_SRV_FLAG_NONE,
                        },
                    },
                };
                device.CreateShaderResourceView(&src, Some(&typed(DXGI_FORMAT_R32G32B32A32_FLOAT, 0)), slot(16 + i));
                device.CreateShaderResourceView(&src, Some(&typed(DXGI_FORMAT_UNKNOWN, 16)), slot(24 + i));
                device.CreateShaderResourceView(&src, Some(&typed(DXGI_FORMAT_R32G32B32A32_UINT, 0)), slot(32 + i));
                let written = |format, elements: u64, stride: u32, flags| D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            FirstElement: i as u64 * elements,
                            NumElements: (BYTES / 16 - i as u64) as u32 * elements as u32,
                            StructureByteStride: stride,
                            CounterOffsetInBytes: 0,
                            Flags: flags,
                        },
                    },
                };
                let raw = written(DXGI_FORMAT_R32_TYPELESS, 4, 0, D3D12_BUFFER_UAV_FLAG_RAW);
                device.CreateUnorderedAccessView(&src, None, Some(&raw), slot(40 + i));
                let four = written(DXGI_FORMAT_UNKNOWN, 1, 16, D3D12_BUFFER_UAV_FLAG_NONE);
                device.CreateUnorderedAccessView(&src, None, Some(&four), slot(48 + i));
                let mut one = typed(DXGI_FORMAT_UNKNOWN, 4);
                one.Anonymous.Buffer.FirstElement = i as u64 * 4;
                one.Anonymous.Buffer.NumElements = (BYTES / 4) as u32 - i as u32 * 4;
                device.CreateShaderResourceView(&src, Some(&one), slot(56 + i));
            }
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 4 },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 1, RegisterSpace: 0 },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: 4,
                pParameters: params.as_ptr(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
                ..Default::default()
            };
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or("no root signature")?;
            let root: ID3D12RootSignature = device.CreateRootSignature(
                0,
                std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()),
            )?;
            let mut made = Vec::new();
            for f in &files {
                let code = std::fs::read(f)?;
                let pso: ID3D12PipelineState =
                    device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                        ..Default::default()
                    })?;
                made.push(pso);
            }
            let queries = (made.len() * 2) as u32;
            let mut stamps: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: queries, NodeMask: 0 },
                &mut stamps,
            )?;
            let stamps = stamps.ok_or("no query heap")?;
            let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let mut times = vec![Vec::new(); made.len()];
            let mut value = 0;
            let mut first = Vec::new();
            for round in 0..=ROUNDS {
                if round == 0 {
                    list.CopyBufferRegion(&src, 0, &up, 0, BYTES);
                    list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                        Anonymous: D3D12_RESOURCE_BARRIER_0 {
                            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                                pResource: std::mem::transmute_copy(&src),
                                Subresource: 0,
                                StateBefore: D3D12_RESOURCE_STATE_COPY_DEST,
                                StateAfter: D3D12_RESOURCE_STATE_GENERIC_READ,
                            }),
                        },
                    }]);
                }
                list.SetDescriptorHeaps(&[Some(heap.clone())]);
                list.SetComputeRootSignature(&root);
                for (k, pso) in made.iter().enumerate() {
                    list.SetPipelineState(pso);
                    let words = [0u32, 16, 1, 0x3F80_0000];
                    list.SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
                    list.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                    list.SetComputeRootShaderResourceView(2, src.GetGPUVirtualAddress());
                    list.SetComputeRootConstantBufferView(3, src.GetGPUVirtualAddress());
                    list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * k as u32);
                    list.Dispatch(1024, 4, 1);
                    list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                        ..Default::default()
                    }]);
                    list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * k as u32 + 1);
                }
                list.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, queries, &back, 0);
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                    Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                            pResource: std::mem::transmute_copy(&out),
                            Subresource: 0,
                            StateBefore: D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                            StateAfter: D3D12_RESOURCE_STATE_COPY_SOURCE,
                        }),
                    },
                }]);
                list.CopyBufferRegion(&back, 32768, &out, 0, 16);
                list.Close()?;
                queue.ExecuteCommandLists(&[Some(list.cast()?)]);
                value += 1;
                queue.Signal(&fence, value)?;
                while fence.GetCompletedValue() < value {
                    std::thread::yield_now();
                }
                device.GetDeviceRemovedReason()?;
                let mut at = std::ptr::null_mut();
                back.Map(0, None, Some(&mut at))?;
                let ticks = std::slice::from_raw_parts(at.cast::<u64>(), queries as usize);
                if round > 0 {
                    let hz = queue.GetTimestampFrequency()? as f64;
                    for (k, t) in times.iter_mut().enumerate() {
                        t.push((ticks[2 * k + 1] - ticks[2 * k]) as f64 * 1000.0 / hz);
                    }
                }
                first = std::slice::from_raw_parts(at.cast::<u8>().add(32768).cast::<u32>(), 4).to_vec();
                back.Unmap(0, None);
                alloc.Reset()?;
                list.Reset(&alloc, None)?;
            }
            println!("the first words written: {first:x?}");
            for (f, t) in files.iter().zip(&mut times) {
                t.sort_by(f64::total_cmp);
                let name = f.rsplit(['/', '\\']).next().unwrap_or(f);
                println!("{name:28} median {:8.3} ms   fastest {:8.3}", t[t.len() / 2], t[0]);
            }
        }
        Ok(())
    }
}
