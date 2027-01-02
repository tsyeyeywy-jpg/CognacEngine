//! Pairs of programs drawn on the card, as they are and with their halves put together: it has to be the same picture.
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface as _;

use super::super::pipelines::tests::compiled;
use super::super::testgpu::{Gpu, committed};
use super::*;

const SIZE: u32 = 512;
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;

/// What both programs hand on and take.
const HANDED: &str = "
    struct V {
        float4 at : SV_Position; float4 a : TEXCOORD0; float4 b : TEXCOORD1; float4 c : TEXCOORD2; float4 d : TEXCOORD3;
        nointerpolation float4 e : TEXCOORD4; float4 f : TEXCOORD5; nointerpolation float4 g : TEXCOORD6; float4 whole : TEXCOORD7;
        nointerpolation float plain : TEXCOORD8; float4 colour : COLOR0; nointerpolation float3 parts : COLOR1; float count : TEXCOORD9;
    };";

/// Forty triangles a group, each somewhere else, some of them far and some near (so that the weights are not those of the screen).
const MESH: &str = "
    uint next(inout uint s) { s = s * 747796405u + 2891336453u; uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u; return (w >> 22u) ^ w; }
    float some(inout uint s) { return (next(s) & 0xffffff) / 16777216.0; }
    float4 halves(inout uint s, float most) { float4 v = float4(some(s), some(s), some(s), some(s)) * 2 - 1; return f16tof32(f32tof16(v * most)); }
    [outputtopology(\"triangle\")] [numthreads(120, 1, 1)]
    void main(uint n : SV_GroupIndex, uint3 group : SV_GroupID, out vertices V v[120], out indices uint3 t[40]) {
        SetMeshOutputCounts(120, 40);
        if (n < 40) t[n] = uint3(n * 3, n * 3 + 1, n * 3 + 2);
        uint place = (group.x * 40 + n / 3) * 7919 + 17, own = (group.x * 120 + n) * 104729 + 3;
        next(place); next(own);
        float2 middle = float2(some(place), some(place)) * 2 - 1;
        float z = some(place), w = 0.5 + 4 * some(own);
        float2 at = middle + (float2(some(own), some(own)) - 0.5) * EXTENT;
        V o;
        o.at = float4(at * w, z * w, w);
        o.a = float4(halves(own, 1).xyz, 0.5);
        o.b = halves(own, 8); o.c = halves(own, 1); o.d = halves(own, 200); o.e = halves(own, 1);
        o.f = halves(own, 0.01); o.g = halves(own, 30);
        // Halves that the program chooses, by a condition and by the way it takes.
        o.b = o.b.x > 0.5 ? 0 : o.b;
        [branch] if (next(own) & 1) { float4 more = halves(own, 2); o.f = more; o.c.w = more.w; } else o.c.w = -1.5;
        // Parts of a colour, whole numbers of eight, ten and sixteen bits by a step, and a small whole number.
        uint colour = next(own), more = next(own);
        o.colour = float4(colour & 0xff, colour >> 8 & 0xff, colour >> 16 & 0xff, colour >> 24) * (1 / 255.0);
        if (next(own) % 5 == 0) o.colour = 0;
        o.parts = float3((more & 0x3ff) * (1 / 1023.0), (more >> 16) * (1 / 65535.0), (more >> 10 & 0x3f) * 0.37);
        o.count = float(colour & 0x3ff);
        o.whole = float4(some(own), some(own), some(own), some(own)); o.plain = some(own);
        v[n] = o;
    }";

/// One that has the card weigh everything, and one that does some of it itself, as the title's programs for skin and cloth do.
const PIXELS: [&str; 2] = [
    "float4 main(V v) : SV_Target {
        float4 sum = v.whole * v.a + v.e;
        [loop] for (uint i = 0; i < ((uint)v.at.x & 7); ++i) {
            [call] switch (i % 4) { case 0: sum += v.b; break; case 1: sum *= v.c; break; case 2: sum = sin(sum + v.d * 0.01); break; default: sum += v.g; }
        }
        return sum + v.f + v.plain + v.colour * v.count + v.parts.xyzz;
    }",
    "float4 main(V v, float3 own : SV_Barycentrics) : SV_Target {
        float4 g = GetAttributeAtVertex(v.g, 0) * own.x + GetAttributeAtVertex(v.g, 1) * own.y + GetAttributeAtVertex(v.g, 2) * own.z;
        g += GetAttributeAtVertex(v.plain, 0) * own.x + GetAttributeAtVertex(v.plain, 1) * own.y + GetAttributeAtVertex(v.plain, 2) * own.z;
        return v.whole * v.a + v.e + v.b * v.c + v.d * 0.01 + g + v.f + v.colour * v.count + v.parts.zxyx;
    }",
];

/// A pipeline's description: each part behind its kind.
#[derive(Default)]
struct Parts(Vec<u64>);

impl Parts {
    fn with<T>(mut self, kind: D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, value: T) -> Self {
        let (first, at) = (self.0.len(), align_of::<T>().max(4));
        self.0.resize(first + (at + size_of::<T>()).div_ceil(8), 0);
        // SAFETY: inside what was just added, aligned for it: a part begins on eight bytes and its value on four or eight more.
        unsafe {
            let part = self.0.as_mut_ptr().add(first).cast::<u8>();
            part.cast::<i32>().write(kind.0);
            part.add(at).cast::<T>().write(value);
        }
        self
    }
}

fn pipeline(gpu: &Gpu, root: &ID3D12RootSignature, [mesh, pixel]: [&[u8]; 2]) -> ID3D12PipelineState {
    let code = |c: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: c.as_ptr().cast(), BytecodeLength: c.len() };
    let mut targets = D3D12_RT_FORMAT_ARRAY { NumRenderTargets: 1, ..Default::default() };
    targets.RTFormats[0] = FORMAT;
    let raster = D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, DepthClipEnable: true.into(), ..Default::default() };
    let mut parts = Parts::default()
        .with(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw())
        .with(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, code(mesh))
        .with(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, code(pixel))
        .with(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, raster)
        .with(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, D3D12_DEPTH_STENCIL_DESC::default())
        .with(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE)
        .with(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, targets);
    let desc = D3D12_PIPELINE_STATE_STREAM_DESC { SizeInBytes: size_of_val(&parts.0[..]), pPipelineStateSubobjectStream: parts.0.as_mut_ptr().cast() };
    // SAFETY: whole parts; what they point at lives through the call.
    unsafe { gpu.device.cast::<ID3D12Device2>().unwrap().CreatePipelineState(&desc) }.expect("the card takes the pair")
}

/// What the programs draw to.
struct Canvas {
    target: ID3D12Resource,
    views: ID3D12DescriptorHeap,
}

impl Canvas {
    fn new(gpu: &Gpu) -> Self {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: SIZE.into(),
            Height: SIZE,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut target: Option<ID3D12Resource> = None;
        // SAFETY: plain creations.
        unsafe {
            gpu.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut target).unwrap();
            let target = target.unwrap();
            let views: ID3D12DescriptorHeap =
                gpu.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() }).unwrap();
            gpu.device.CreateRenderTargetView(&target, None, views.GetCPUDescriptorHandleForHeapStart());
            Self { target, views }
        }
    }

    /// Has the card run what `draws` records, with the emptied target set.
    fn draw(&self, gpu: &Gpu, root: &ID3D12RootSignature, draws: impl FnOnce(&ID3D12GraphicsCommandList7)) {
        // SAFETY: a list that draws to what lives until it has run.
        unsafe {
            let view = self.views.GetCPUDescriptorHandleForHeapStart();
            let turn = |l: &ID3D12GraphicsCommandList7, from, to| {
                let barrier = D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                            pResource: std::mem::transmute_copy(&self.target),
                            Subresource: 0,
                            StateBefore: from,
                            StateAfter: to,
                        }),
                    },
                    ..Default::default()
                };
                l.ResourceBarrier(&[barrier]);
            };
            gpu.run(|l| {
                turn(l, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_RENDER_TARGET);
                l.ClearRenderTargetView(view, &[-7.0; 4], None);
                l.OMSetRenderTargets(1, Some(&view), false, None);
                l.RSSetViewports(&[D3D12_VIEWPORT { Width: SIZE as f32, Height: SIZE as f32, MaxDepth: 1.0, ..Default::default() }]);
                l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 }]);
                l.SetGraphicsRootSignature(root);
                draws(l);
                turn(l, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COMMON);
            });
        }
    }
}

/// The picture of so many groups.
fn drawn(gpu: &Gpu, root: &ID3D12RootSignature, with: &ID3D12PipelineState, groups: u32) -> Vec<[f32; 4]> {
    let canvas = Canvas::new(gpu);
    let pitch = SIZE * 16;
    let back = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * SIZE), D3D12_RESOURCE_FLAG_NONE);
    // SAFETY: a draw with a pipeline that lives until it has run.
    canvas.draw(gpu, root, |l| unsafe {
        l.SetPipelineState(with);
        l.DispatchMesh(groups, 1, 1);
    });
    gpu.copy_rows(&canvas.target, &back, FORMAT, [SIZE; 2], pitch, false);
    let picture = gpu.read_buffer(&back, 0, u64::from(pitch * SIZE));
    picture.chunks_exact(16).map(|p| std::array::from_fn(|c| f32::from_le_bytes(p[c * 4..][..4].try_into().unwrap()))).collect()
}

/// How many microseconds a group takes with each pipeline: the middle one of many draws. The card lowers its clock to a tenth when it has gaps
/// between short pieces of work, so it is kept at it without any for a while first, and the pipelines take turns.
fn in_turns(gpu: &Gpu, root: &ID3D12RootSignature, with: &[ID3D12PipelineState], groups: u32, binds: impl Fn(&ID3D12GraphicsCommandList7)) -> Vec<f64> {
    const MOST: usize = 512;
    let canvas = Canvas::new(gpu);
    let times = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 8 * MOST as u64, D3D12_RESOURCE_FLAG_NONE);
    let mut queries: Option<ID3D12QueryHeap> = None;
    // SAFETY: a plain creation and a question.
    let a_second = unsafe {
        gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: MOST as u32, NodeMask: 0 }, &mut queries).unwrap();
        gpu.queue.GetTimestampFrequency().unwrap() as f64
    };
    let queries = queries.unwrap();
    let mut took = vec![Vec::new(); with.len()];
    let (mut rounds, mut worked) = (1, 0.0);
    while worked < 2.4 {
        let draws = rounds * with.len();
        // SAFETY: draws with pipelines that live until they have run, timed into a heap and a buffer with room for them.
        canvas.draw(gpu, root, |l| unsafe {
            binds(l);
            for (n, with) in with.iter().cycle().take(draws).enumerate() {
                l.SetPipelineState(with);
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * n as u32);
                l.DispatchMesh(groups, 1, 1);
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * n as u32 + 1);
            }
            l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2 * draws as u32, &times, 0);
        });
        let ticks: Vec<_> = gpu.read_buffer(&times, 0, 16 * draws as u64).chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
        let of_list = (ticks[2 * draws - 1] - ticks[0]) as f64 / a_second;
        worked += of_list;
        // The first second and a half is for the clock.
        if worked > 1.6 {
            for (n, pair) in ticks.chunks_exact(2).enumerate() {
                took[n % with.len()].push((pair[1] - pair[0]) as f64 * 1e6 / a_second / f64::from(groups));
            }
        }
        rounds = ((0.2 * rounds as f64 / of_list) as usize).clamp(1, MOST / 2 / with.len());
    }
    took.iter_mut().for_each(|t| t.sort_by(f64::total_cmp));
    took.iter().map(|t| t[t.len() / 2]).collect()
}

fn root(gpu: &Gpu) -> ID3D12RootSignature {
    rooted(gpu, &D3D12_ROOT_SIGNATURE_DESC::default())
}

fn rooted(gpu: &Gpu, desc: &D3D12_ROOT_SIGNATURE_DESC) -> ID3D12RootSignature {
    let mut blob = None;
    // SAFETY: a whole description of the caller's.
    unsafe {
        D3D12SerializeRootSignature(desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob: ID3DBlob = blob.unwrap();
        gpu.device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap()
    }
}

fn takes_meshes(gpu: &Gpu) -> bool {
    let mut has = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    // SAFETY: a question with a structure of its size.
    unsafe { gpu.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS7, (&raw mut has).cast(), size_of_val(&has) as u32) }.is_ok() && has.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED
}

fn programs(pixel: &str, extent: &str) -> Option<Pair> {
    let mesh = compiled("ms_6_5", &format!("{HANDED}\n#define EXTENT {extent}\n{MESH}"))?;
    Some([mesh, compiled("ps_6_1", &format!("{HANDED}\n{pixel}"))?])
}

#[test]
fn halves_put_together_draw_the_same_picture() {
    let Some(gpu) = Gpu::get().filter(takes_meshes) else { return };
    let root = root(&gpu);
    for (n, pixel) in PIXELS.iter().enumerate() {
        let Some(pair) = programs(pixel, "0.5") else { return };
        let (_, apart) = apart(&gpu, &root, &format!("pixel program {n}"), &pair);
        assert!(apart < 2e-3, "{apart} apart");
    }
}

/// How many groups of a pair the card holds at a time once it is put together, and how far the two pictures are from one another at the most.
fn apart(gpu: &Gpu, root: &ID3D12RootSignature, name: &str, [mesh, pixel]: &Pair) -> (u32, f32) {
    let joined = halves::joined(mesh, pixel, ENOUGH).and_then(|[mesh, pixel]| trimmed(&mesh, &pixel, u32::MAX)).expect("the pair goes together");
    let (before, after) = (room(mesh, pixel).unwrap(), room(&joined[0], &joined[1]).unwrap());
    assert!(after > before, "{before} groups at a time, then {after}");
    let [was, is] = [[mesh, pixel], [&joined[0], &joined[1]]].map(|pair| drawn(gpu, root, &pipeline(gpu, root, pair.map(|c| &c[..])), 60));
    let empty = was.iter().filter(|p| p[0] == -7.0).count();
    assert!(empty < was.len() / 2, "{empty} pixels are empty");
    let (mut most, mut sum) = (0f32, 0f64);
    for (i, (a, b)) in was.iter().zip(&is).enumerate() {
        assert_eq!(a[0] == -7.0, b[0] == -7.0, "pixel {i}: another outline");
        for c in 0..4 {
            assert!(b[c].is_finite());
            let apart = (a[c] - b[c]).abs() / a[c].abs().max(1.0);
            most = most.max(apart);
            sum += f64::from(apart);
        }
    }
    let mean = sum / (4 * was.len()) as f64;
    println!("{name}: {before} groups at a time, then {after}; at the most {most:e} apart, {mean:e} on average");
    assert!(mean < 1e-5, "{mean} apart on average");
    (after, most)
}

/// A leaf as the title hands it on: 29 numbers, three of which are what two directions have in common, turned round for some, and four parts of
/// a colour. What a vertex past the last has is nought.
const LEAF: &str = "
    struct V {
        float4 at : SV_Position; float2 uv : TEXCOORD0; float3 normal : TEXCOORD1; float mask : COLOR3; float3 beside : TEXCOORD11;
        float3 along : TEXCOORD2; float3 across : TEXCOORD3; float3 seen : TEXCOORD4; float4 colour : COLOR1; float3 before : TEXCOORD6;
    };";
const LEAF_MESH: &str = "
    uint next(inout uint s) { s = s * 747796405u + 2891336453u; uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u; return (w >> 22u) ^ w; }
    float some(inout uint s) { return (next(s) & 0xffffff) / 16777216.0; }
    float3 three(inout uint s) { return float3(some(s), some(s), some(s)) * 2 - 1; }
    [outputtopology(\"triangle\")] [numthreads(120, 1, 1)]
    void main(uint n : SV_GroupIndex, uint3 group : SV_GroupID, out vertices V v[120], out indices uint3 t[40]) {
        SetMeshOutputCounts(120, 40);
        if (n < 40) t[n] = uint3(n * 3, n * 3 + 1, n * 3 + 2);
        uint place = (group.x * 40 + n / 3) * 7919 + 17, own = (group.x * 120 + n) * 104729 + 3;
        next(place); next(own);
        float2 middle = float2(some(place), some(place)) * 2 - 1;
        V o = (V)0;
        [branch] if (group.x % 7 != 6 || n < 60) {
            float z = some(place), w = 0.5 + 4 * some(own);
            o.at = float4((middle + (float2(some(own), some(own)) - 0.5) * 0.5) * w, z * w, w);
            o.uv = float2(some(own), some(own)) * 9; o.beside = three(own) * 30; o.seen = three(own) * 90; o.before = three(own);
            float3 a = three(own), b = three(own); float round = (next(own) >> 9 & 1) == 1 ? -1.0 : 1.0;
            o.normal = b; o.along = a; o.across = PRODUCT;
            uint bytes = next(own);
            o.mask = (bytes & 0xff) * (1 / 255.0);
            o.colour = float4(float3(bytes >> 8 & 0xff, bytes >> 16 & 0xff, bytes >> 24) * (1 / 255.0), some(own) * some(own));
        }
        v[n] = o;
    }";
const LEAF_PIXELS: &str = "float4 main(V v) : SV_Target {
    float3 n = v.normal * 0.9 + v.along * 0.3 + v.across * 0.4;
    return float4(n * v.mask + v.beside * 0.01 + v.before, v.uv.x) + v.colour * v.seen.xyzz * 0.01 + v.uv.y * 0.1;
}";

#[test]
fn a_direction_left_to_the_pixel_program_draws_the_same_picture() {
    let Some(gpu) = Gpu::get().filter(takes_meshes) else { return };
    let root = root(&gpu);
    // As the title's programs work it out, each product less the other in one, and as anyone else does.
    for product in ["float3(mad(a.y, b.z, -(a.z * b.y)), mad(a.z, b.x, -(a.x * b.z)), mad(a.x, b.y, -(b.x * a.y))) * round", "cross(a, b) * round", "cross(a, b)"] {
        let mesh = compiled("ms_6_5", &format!("{LEAF}\n{}", LEAF_MESH.replace("PRODUCT", product)));
        let Some((mesh, pixel)) = mesh.zip(compiled("ps_6_1", &format!("{LEAF}\n{LEAF_PIXELS}"))) else { return };
        assert_eq!(halves::may(&mesh, &pixel, ENOUGH), Some(true), "{product}");
        let (held, apart) = apart(&gpu, &root, product, &[mesh, pixel]);
        assert!(held == 4 && apart < 1e-4, "{held} groups at a time, {apart} apart");
    }
    // Something else than a product, and one of it that is not handed on whole.
    for other in ["float3(mad(a.y, b.z, -(a.z * b.y)), mad(a.z, b.x, -(a.x * b.z)), mad(a.x, b.y, -(b.x * a.x)))", "cross(a, b) * 2", "cross(a, b) * (round + 0.5)", "cross(a, b + 1)"] {
        let mesh = compiled("ms_6_5", &format!("{LEAF}\n{}", LEAF_MESH.replace("PRODUCT", other))).unwrap();
        let pixel = compiled("ps_6_1", &format!("{LEAF}\n{LEAF_PIXELS}")).unwrap();
        assert_eq!(halves::may(&mesh, &pixel, ENOUGH), None, "{other}");
    }
}

/// What it is for: small triangles in great number, as of a car or a crowd.
#[test]
#[ignore = "a measurement"]
fn how_long_groups_take() {
    let gpu = Gpu::get().filter(takes_meshes).unwrap();
    let root = root(&gpu);
    // Triangles of about so many pixels.
    for extent in ["0.002", "0.02", "0.06", "0.2"] {
        let [mesh, pixel] = programs(PIXELS[0], extent).unwrap();
        let whole = trimmed(&mesh, &pixel, u32::MAX).unwrap_or([mesh.clone(), pixel.clone()]);
        let joined = halves::joined(&mesh, &pixel, ENOUGH).and_then(|[mesh, pixel]| trimmed(&mesh, &pixel, u32::MAX)).unwrap();
        let pairs = [&whole, &joined];
        let took = in_turns(&gpu, &root, &pairs.map(|pair| pipeline(&gpu, &root, [&pair[0], &pair[1]])), 4_000, |_| ());
        let held = pairs.map(|pair| room(&pair[0], &pair[1]).unwrap());
        println!("extent {extent}: {} groups at a time {:.3} us a group, halves together {} at a time {:.3}", held[0], took[0], held[1], took[1]);
    }
}

/// The title's programs for leaves and bodies are long: they read up to 450 times in a row. There what the card holds at a time counts for more
/// than in [`how_long_groups_take`]. This has groups with so many reads, each of which waits for the one before, hand on so many numbers.
#[test]
#[ignore = "a measurement"]
fn how_long_groups_of_long_programs_take() {
    const GROUPS: u32 = 3_000;
    const BYTES: u32 = 64 << 20;
    let gpu = Gpu::get().filter(takes_meshes).unwrap();
    let parameter = D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV, ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL, ..Default::default() };
    let root = rooted(&gpu, &D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: &parameter, ..Default::default() });
    let mut state = 88172645463325252u64;
    let words: Vec<u8> = (0..BYTES / 8)
        .flat_map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()
        })
        .collect();
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, BYTES.into(), D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&from, 0, &words);
    // SAFETY: a question about a resource that lives.
    let at = unsafe { from.GetGPUVirtualAddress() };
    for reads in [0, 16, 64, 160] {
        let shapes = [48u32, 36, 25, 21, 18, 14, 10].map(|numbers| {
            let more = numbers - 4;
            let (fours, rest) = (more / 4, more % 4);
            let last = if rest > 0 { format!("float{rest} r : R;") } else { String::new() };
            let handed = format!("struct V {{ float4 at : SV_Position; float4 x[{fours}] : X; {last} }};");
            let fill = if rest > 0 { "o.r = o.x[0].x * 3;" } else { "" };
            let mesh = format!(
                "{handed} ByteAddressBuffer from : register(t0);
                uint next(inout uint s) {{ s = s * 747796405u + 2891336453u; uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u; return (w >> 22u) ^ w; }}
                float some(inout uint s) {{ return (next(s) & 0xffffff) / 16777216.0; }}
                [outputtopology(\"triangle\")] [numthreads(128, 1, 1)]
                void main(uint n : SV_GroupIndex, uint3 group : SV_GroupID, out vertices V v[128], out indices uint3 t[64]) {{
                    SetMeshOutputCounts(128, 64);
                    if (n < 42) t[n] = uint3(n * 3, n * 3 + 1, n * 3 + 2); else if (n < 64) t[n] = 0;
                    uint place = (group.x * 42 + n / 3) * 7919 + 17, own = (group.x * 128 + n) * 104729 + 3;
                    next(place); next(own);
                    // Threads of a group read near each other, as those of a piece of a mesh do.
                    uint seen = group.x * 7919;
                    for (uint i = 0; i < {reads}; ++i) seen = from.Load(((WaveReadLaneFirst(seen) * 512 + n * 4) & {mask}) & ~3) >> 8 | (i << 24);
                    float2 middle = float2(some(place), some(place)) * 2 - 1;
                    V o;
                    o.at = float4(middle + (float2(some(own), some(own)) - 0.5) * 0.002, some(place), 1);
                    o.at.z += (seen == 0x12345) * 0.001;
                    for (uint k = 0; k < {fours}; ++k) o.x[k] = float4(some(own), some(own), some(own), k);
                    {fill}
                    v[n] = o;
                }}",
                mask = BYTES - 1,
            );
            let read = if rest > 0 { "sum += v.r.x;" } else { "" };
            let pixel = format!("{handed} float4 main(V v) : SV_Target {{ float4 sum = 0; for (uint k = 0; k < {fours}; ++k) sum += v.x[k]; {read} return sum; }}");
            let (mesh, pixel) = (compiled("ms_6_5", &mesh).unwrap(), compiled("ps_6_1", &pixel).unwrap());
            (numbers, room(&mesh, &pixel).unwrap(), pipeline(&gpu, &root, [&mesh, &pixel]))
        });
        let took = in_turns(&gpu, &root, &shapes.each_ref().map(|s| s.2.clone()), GROUPS, |l| unsafe { l.SetGraphicsRootShaderResourceView(0, at) });
        let mut line = format!("{reads:>3} reads:");
        for ((numbers, held, _), took) in shapes.iter().zip(&took) {
            line += &format!("  {numbers} ({held}) {took:.3}");
        }
        println!("{line}  | numbers a vertex (groups at a time) and microseconds a group");
    }
}

/// The title's programs name what they read by numbers in a table of its own: each read waits for its number first. Where a branch comes before
/// that, the number is asked for only behind it. This has a chain of such branches, as it is and with all numbers asked for at the beginning.
#[test]
#[ignore = "a measurement"]
fn how_long_groups_take_that_look_up_what_they_read() {
    const GROUPS: u32 = 4_000;
    const BYTES: u32 = 16 << 20;
    let gpu = Gpu::get().filter(takes_meshes).unwrap();
    let range = D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV, NumDescriptors: 1, BaseShaderRegister: 252, RegisterSpace: 1, OffsetInDescriptorsFromTableStart: 0 };
    let table = D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range };
    let parameter = D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE, Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: table }, ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL };
    let root = rooted(&gpu, &D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: &parameter, Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED, ..Default::default() });
    let mut state = 88172645463325252u64;
    let words: Vec<u8> = (0..BYTES / 4)
        .flat_map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 40) as f32 / 16777216.0).to_le_bytes()
        })
        .collect();
    let numbers: Vec<u8> = (0..4096u32).flat_map(|n| (1 + n % 8).to_le_bytes()).collect();
    let [data, table] = [&words, &numbers].map(|bytes| {
        let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&buffer, 0, bytes);
        buffer
    });
    // SAFETY: plain creations; the views lie inside the heap and the buffers.
    let heap = unsafe {
        let heap: ID3D12DescriptorHeap = gpu
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 9, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, ..Default::default() })
            .unwrap();
        let (first, step) = (heap.GetCPUDescriptorHandleForHeapStart(), gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV));
        for n in 0..9 {
            let (buffer, bytes) = if n == 0 { (&table, numbers.len() as u32) } else { (&data, BYTES) };
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: D3D12_BUFFER_SRV { NumElements: bytes / 4, Flags: D3D12_BUFFER_SRV_FLAG_RAW, ..Default::default() } },
            };
            gpu.device.CreateShaderResourceView(buffer, Some(&view), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + n * step as usize });
        }
        heap
    };
    for (steps, reach) in [(8, 32 << 10), (26, 32 << 10), (52, 32 << 10), (80, 32 << 10), (26, BYTES), (52, BYTES)] {
        let states = [(false, false), (true, false), (false, true)].map(|(ahead, looped)| {
            let (mut before, mut chain) = (String::new(), String::new());
            for n in 0..steps {
                let ask = format!("numbers.Load({})", 24 + n * 52);
                if ahead {
                    before += &format!("uint d{n} = {ask};\n");
                }
                let of = if ahead { format!("d{n}") } else { ask };
                chain += &format!(
                    "[branch] if (sum.w < {n}.0 + 1.5) {{ uint d = {of}; ByteAddressBuffer b = ResourceDescriptorHeap[min(d & 0x0fffffff, 8)];
                        sum += asfloat(b.Load4(((uint(WaveReadLaneFirst(sum.x) * 4096) * 4096 + group.x * 2048 + n * 16) & {last}) + (d >> 26 & 12))); sum.w = frac(sum.w); }}\n",
                    last = (reach - 32) & !15,
                );
            }
            if looped {
                chain = format!(
                    "[loop] for (uint i = 0; i < {steps}; ++i) [branch] if (sum.w < i + 1.5) {{ uint d = numbers.Load(24 + i * 52); ByteAddressBuffer b = ResourceDescriptorHeap[min(d & 0x0fffffff, 8)];
                        sum += asfloat(b.Load4((((uint(WaveReadLaneFirst(sum.x) * 4096) * 4096 + group.x * 2048 + i * 16) & {last}) + (d >> 26 & 12)))); sum.w = frac(sum.w); }}\n",
                    last = (reach - 32) & !15,
                );
            }
            let mesh = format!(
                "struct V {{ float4 at : SV_Position; float4 x[6] : X; float3 r : R; }};
                ByteAddressBuffer numbers : register(t252, space1);
                uint next(inout uint s) {{ s = s * 747796405u + 2891336453u; uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u; return (w >> 22u) ^ w; }}
                float some(inout uint s) {{ return (next(s) & 0xffffff) / 16777216.0; }}
                [outputtopology(\"triangle\")] [numthreads(128, 1, 1)]
                void main(uint n : SV_GroupIndex, uint3 group : SV_GroupID, out vertices V v[128], out indices uint3 t[128]) {{
                    SetMeshOutputCounts(128, 42);
                    if (n < 42) t[n] = uint3(n * 3, n * 3 + 1, n * 3 + 2);
                    uint place = (group.x * 42 + n / 3) * 7919 + 17, own = (group.x * 128 + n) * 104729 + 3;
                    next(place); next(own);
                    float4 sum = float4(some(place), some(place), some(own), some(own));
                    {before}{chain}
                    V o;
                    o.at = float4(float2(some(place), some(place)) * 2 - 1 + (float2(some(own), some(own)) - 0.5) * 0.002, some(place), 1);
                    for (uint k = 0; k < 6; ++k) o.x[k] = float4(some(own), some(own), some(own), sum.x);
                    o.r = sum.yzw;
                    v[n] = o;
                }}"
            );
            let pixel = "struct V { float4 at : SV_Position; float4 x[6] : X; float3 r : R; }; float4 main(V v) : SV_Target { float4 sum = v.r.xyzx; for (uint k = 0; k < 6; ++k) sum += v.x[k]; return sum; }";
            let (mesh, pixel) = (compiled("ms_6_6", &mesh).unwrap(), compiled("ps_6_1", pixel).unwrap());
            (room(&mesh, &pixel).unwrap(), pipeline(&gpu, &root, [&mesh, &pixel]))
        });
        let took = in_turns(&gpu, &root, &states.each_ref().map(|s| s.1.clone()), GROUPS, |l| {
            // SAFETY: the heap lives until the list has run.
            unsafe {
                l.SetDescriptorHeaps(&[Some(heap.clone())]);
                l.SetGraphicsRootSignature(&root);
                l.SetGraphicsRootDescriptorTable(0, heap.GetGPUDescriptorHandleForHeapStart());
            }
        });
        println!("{steps:>2} steps through {:>5} KiB, {} groups at a time: {:.3} us a group as it is, {:.3} asked ahead, {:.3} as a loop", reach >> 10, states[0].0, took[0], took[1], took[2]);
    }
}

/// What it would be to hand on only where a vertex is and where the rest of it lies, and to leave that rest in a buffer for the pixel program:
/// the card keeps room for five numbers a vertex then, whatever there is of others. Triangles of a part of a pixel, and some of several.
#[test]
#[ignore = "a measurement"]
fn how_long_groups_take_that_leave_their_numbers_in_a_buffer() {
    const GROUPS: u32 = 3_000;
    const BYTES: u32 = 64 << 20;
    // Pieces of four KiB, one for each wave: 32 threads with up to 32 numbers.
    const PIECES: u32 = 8_192;
    let gpu = Gpu::get().filter(takes_meshes).unwrap();
    let parameter = |kind, register| D3D12_ROOT_PARAMETER {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let parameters = [parameter(D3D12_ROOT_PARAMETER_TYPE_SRV, 0), parameter(D3D12_ROOT_PARAMETER_TYPE_UAV, 1), parameter(D3D12_ROOT_PARAMETER_TYPE_UAV, 2)];
    let root = rooted(&gpu, &D3D12_ROOT_SIGNATURE_DESC { NumParameters: 3, pParameters: parameters.as_ptr(), ..Default::default() });
    let mut state = 88172645463325252u64;
    let words: Vec<u8> = (0..BYTES / 8)
        .flat_map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()
        })
        .collect();
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, BYTES.into(), D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&from, 0, &words);
    let [left, next] = [u64::from(PIECES) * 4096, 256].map(|bytes| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS));
    // SAFETY: questions about resources that live.
    let at = unsafe { [from.GetGPUVirtualAddress(), left.GetGPUVirtualAddress(), next.GetGPUVirtualAddress()] };
    for (numbers, extent) in [(20u32, "0.002"), (28, "0.002"), (28, "0.02"), (28, "0.08")] {
        for reads in [0, 16, 64, 160] {
            let fours = (numbers - 4) / 4;
            let shapes = [0, 1, 2].map(|way| {
                let handed = if way == 0 { format!("struct V {{ float4 at : SV_Position; float4 x[{fours}] : X; }};") } else { "struct V { float4 at : SV_Position; nointerpolation uint where : W; };".into() };
                let of = format!("struct Of {{ float4 x[{fours}]; }};");
                // (By a counter for each wave, or as if the place followed from the group alone.)
                let piece = if way == 1 { "uint piece; if (WaveIsFirstLane()) next_piece.InterlockedAdd(0, 1, piece); piece = WaveReadLaneFirst(piece);" } else { "uint piece = group.x * 4 + n / 32;" };
                let hand = if way == 0 {
                    format!("for (uint k = 0; k < {fours}; ++k) o.x[k] = r.x[k];")
                } else {
                    format!("o.where = (piece & {}) * 4096 + (n & 31) * 16; for (uint k = 0; k < {fours}; ++k) left.Store4(o.where + k * 512, asuint(r.x[k]));", PIECES - 1)
                };
                let piece = if way == 0 { "" } else { piece };
                let mesh = format!(
                    "{handed} {of} ByteAddressBuffer from : register(t0); globallycoherent RWByteAddressBuffer left : register(u1); RWByteAddressBuffer next_piece : register(u2);
                    uint next(inout uint s) {{ s = s * 747796405u + 2891336453u; uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u; return (w >> 22u) ^ w; }}
                    float some(inout uint s) {{ return (next(s) & 0xffffff) / 16777216.0; }}
                    [outputtopology(\"triangle\")] [numthreads(128, 1, 1)]
                    void main(uint n : SV_GroupIndex, uint3 group : SV_GroupID, out vertices V v[128], out indices uint3 t[128]) {{
                        SetMeshOutputCounts(128, 128);
                        t[n] = n < 126 ? uint3(n, n + 1, n + 2) : 0;
                        {piece}
                        uint place = group.x * 7919 + 17, own = (group.x * 128 + n) * 104729 + 3;
                        next(place); next(own);
                        uint seen = group.x * 7919;
                        for (uint i = 0; i < {reads}; ++i) seen = from.Load(((WaveReadLaneFirst(seen) * 512 + n * 4) & {mask}) & ~3) >> 8 | (i << 24);
                        float2 middle = float2(some(place), some(place)) * 2 - 1;
                        V o; Of r;
                        o.at = float4(middle + (float2(some(own), some(own)) - 0.5) * {extent}, some(place), 1);
                        o.at.z += (seen == 0x12345) * 0.001;
                        for (uint j = 0; j < {fours}; ++j) r.x[j] = float4(some(own), some(own), some(own), j);
                        {hand}
                        v[n] = o;
                    }}",
                    mask = BYTES - 1,
                );
                let pixel = if way == 0 {
                    format!("{handed} float4 main(V v) : SV_Target {{ float4 sum = 0; for (uint k = 0; k < {fours}; ++k) sum += v.x[k]; return sum; }}")
                } else {
                    format!(
                        "{handed} globallycoherent RWByteAddressBuffer left : register(u1);
                        float4 main(V v, float3 w : SV_Barycentrics) : SV_Target {{
                            uint a = GetAttributeAtVertex(v.where, 0), b = GetAttributeAtVertex(v.where, 1), c = GetAttributeAtVertex(v.where, 2);
                            float4 sum = 0;
                            for (uint k = 0; k < {fours}; ++k) sum += asfloat(left.Load4(a + k * 512)) * w.x + asfloat(left.Load4(b + k * 512)) * w.y + asfloat(left.Load4(c + k * 512)) * w.z;
                            return sum;
                        }}"
                    )
                };
                let (mesh, pixel) = (compiled("ms_6_5", &mesh).unwrap(), compiled("ps_6_1", &pixel).unwrap());
                (room(&mesh, &pixel).unwrap(), pipeline(&gpu, &root, [&mesh, &pixel]))
            });
            // SAFETY: the buffers live until the list has run.
            let took = in_turns(&gpu, &root, &shapes.each_ref().map(|s| s.1.clone()), GROUPS, |l| unsafe {
                l.SetGraphicsRootShaderResourceView(0, at[0]);
                l.SetGraphicsRootUnorderedAccessView(1, at[1]);
                l.SetGraphicsRootUnorderedAccessView(2, at[2]);
            });
            println!(
                "{numbers} numbers, extent {extent}, {reads:>3} reads: {} groups at a time {:.3} us a group; in a buffer {} at a time {:.3}, with places known beforehand {:.3}",
                shapes[0].0, took[0], shapes[1].0, took[1], took[2]
            );
        }
    }
}

/// A heap with the two views that [`aside`] names, as the renderer has them, and the signature to draw with it: a buffer at t0 besides.
struct Aside {
    root: ID3D12RootSignature,
    heap: ID3D12DescriptorHeap,
    from: ID3D12Resource,
    _buffers: [ID3D12Resource; 2],
}

impl Aside {
    fn new(gpu: &Gpu, words: &[u8]) -> Self {
        use super::super::views::ASIDE;
        let parameter = D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV, ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL, ..Default::default() };
        let flags = D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED;
        let root = rooted(gpu, &D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: &parameter, Flags: flags, ..Default::default() });
        let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, words.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&from, 0, words);
        let bytes = [4, aside::ROOM + aside::SPARE];
        let buffers = bytes.map(|bytes| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.into(), D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS));
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: ASIDE + 2,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            ..Default::default()
        };
        // SAFETY: plain creations; the views lie inside the heap and the buffers.
        let heap: ID3D12DescriptorHeap = unsafe { gpu.device.CreateDescriptorHeap(&desc) }.unwrap();
        for ((buffer, bytes), slot) in buffers.iter().zip(bytes).zip(ASIDE..) {
            let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Buffer: D3D12_BUFFER_UAV { NumElements: bytes / 4, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() } },
            };
            // SAFETY: as above.
            unsafe {
                let step = gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
                let at = heap.GetCPUDescriptorHandleForHeapStart().ptr + (slot * step) as usize;
                gpu.device.CreateUnorderedAccessView(buffer, None, Some(&view), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at });
            }
        }
        Self { root, heap, from, _buffers: buffers }
    }

    fn binds(&self, l: &ID3D12GraphicsCommandList7) {
        // SAFETY: what is bound lives until the list has run.
        unsafe {
            l.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            l.SetGraphicsRootSignature(&self.root);
            l.SetGraphicsRootShaderResourceView(0, self.from.GetGPUVirtualAddress());
        }
    }

    fn drawn(&self, gpu: &Gpu, with: &ID3D12PipelineState, groups: u32) -> Vec<[f32; 4]> {
        let canvas = Canvas::new(gpu);
        let pitch = SIZE * 16;
        let back = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * SIZE), D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: a draw with a pipeline that lives until it has run.
        canvas.draw(gpu, &self.root, |l| unsafe {
            self.binds(l);
            l.SetPipelineState(with);
            l.DispatchMesh(groups, 1, 1);
        });
        gpu.copy_rows(&canvas.target, &back, FORMAT, [SIZE; 2], pitch, false);
        let picture = gpu.read_buffer(&back, 0, u64::from(pitch * SIZE));
        picture.chunks_exact(16).map(|p| std::array::from_fn(|c| f32::from_le_bytes(p[c * 4..][..4].try_into().unwrap()))).collect()
    }
}

/// [`aside::rewritten`] and then without what nothing reads, as the renderer has it.
fn left_aside(mesh: &[u8], pixel: &[u8]) -> Option<Pair> {
    let [mesh, pixel] = aside::rewritten(mesh, pixel, ENOUGH)?;
    trimmed(&mesh, &pixel, u32::MAX)
}

/// [`programs`] of a model with a heap to index, which read a buffer (of noughts) besides.
fn reading(pixel: &str, extent: &str) -> Option<Pair> {
    let from = "ByteAddressBuffer from : register(t0);";
    let mesh = MESH.replace("o.plain = some(own);", "o.plain = some(own) + asfloat(from.Load((own & 3) * 4));");
    let mesh = compiled("ms_6_6", &format!("{from} {HANDED}\n#define EXTENT {extent}\n{mesh}"))?;
    let pixel = pixel.replacen("return ", "return asfloat(from.Load(((uint)v.at.x & 3) * 4)) + ", 1);
    Some([mesh, compiled("ps_6_6", &format!("{from} {HANDED}\n{pixel}"))?])
}

#[test]
fn what_is_left_in_a_buffer_draws_the_same_picture() {
    let Some(gpu) = Gpu::get().filter(takes_meshes) else { return };
    let aside = Aside::new(&gpu, &[0; 64]);
    for (n, pixel) in PIXELS.iter().enumerate() {
        for extent in ["0.02", "0.3"] {
            let Some(pair) = reading(pixel, extent) else { return };
            let halved = halves::joined(&pair[0], &pair[1], ENOUGH).and_then(|[mesh, pixel]| trimmed(&mesh, &pixel, u32::MAX)).unwrap();
            let usual = aside.drawn(&gpu, &pipeline(&gpu, &aside.root, [&pair[0], &pair[1]]), 400);
            assert!(usual.iter().filter(|p| p[0] != -7.0).count() > 1000, "something is drawn");
            for (of, from) in [("the pair", &pair), ("its halves", &halved)] {
                let [mesh, pixel] = left_aside(&from[0], &from[1]).unwrap_or_else(|| panic!("{of} of {n} is left aside"));
                assert!(room(&mesh, &pixel) >= Some(8), "{of} of {n}: {:?} groups at a time", room(&mesh, &pixel));
                let picture = aside.drawn(&gpu, &pipeline(&gpu, &aside.root, [&mesh, &pixel]), 400);
                let mut most = 0.0f32;
                for (a, b) in usual.iter().flatten().zip(picture.iter().flatten()) {
                    most = most.max((a - b).abs() / a.abs().max(1.0));
                }
                println!("program {n}, extent {extent}, {of}: {:?} -> {:?} groups, off by {most}", room(&from[0], &from[1]), room(&mesh, &pixel));
                assert!(most < 2e-3, "{of} of {n}, extent {extent}: off by {most}");
            }
        }
    }
}

/// What a draw costs apart from what it draws: a frame of the city has 8,400, and 3,000 of them have no group at all (the card's own programs
/// leave them out by writing nought into their numbers). One call after the other, and many with one call.
#[test]
#[ignore = "a measurement"]
fn what_a_draw_of_few_groups_costs() {
    const EACH: u32 = 2000;
    const STATES: usize = 8;
    let gpu = Gpu::get().filter(takes_meshes).unwrap();
    let parameters = [D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }];
    let root = rooted(&gpu, &D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: parameters.as_ptr(), ..Default::default() });
    let handed = "struct V { float4 at : SV_Position; float4 a : TEXCOORD0; };";
    let states: Vec<ID3D12PipelineState> = (0..STATES)
        .map(|i| {
            let mesh = compiled("ms_6_5", &format!("{handed} ByteAddressBuffer from : register(t0);
                [outputtopology(\"triangle\")] [numthreads(32, 1, 1)] void main(uint n : SV_GroupIndex, out vertices V v[32], out indices uint3 t[32]) {{
                    SetMeshOutputCounts(32, 30); if (n < 30) t[n] = uint3(n, n + 1, n + 2);
                    V o; o.at = float4(asfloat(from.Load(n * 4)) + 3, n & 1, 0.5, 1); o.a = n + {i}; v[n] = o; }}"));
            let pixel = compiled("ps_6_1", &format!("{handed} float4 main(V v) : SV_Target {{ return v.a * {i}; }}"));
            pipeline(&gpu, &root, [&mesh.expect("a compiler"), &pixel.unwrap()])
        })
        .collect();
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 1 << 20, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&from, 0, &vec![0; 1 << 20]);
    // SAFETY: plain creations, questions and lists of our own, run to their end.
    unsafe {
        let of = |kinds: &[D3D12_INDIRECT_ARGUMENT_DESC], stride, root: Option<&ID3D12RootSignature>| {
            let mut made: Option<ID3D12CommandSignature> = None;
            gpu.device.CreateCommandSignature(&D3D12_COMMAND_SIGNATURE_DESC { ByteStride: stride, NumArgumentDescs: kinds.len() as u32, pArgumentDescs: kinds.as_ptr(), NodeMask: 0 }, root, &mut made).unwrap();
            made.unwrap()
        };
        let mesh = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH_MESH, ..Default::default() };
        let view = D3D12_INDIRECT_ARGUMENT_DESC {
            Type: D3D12_INDIRECT_ARGUMENT_TYPE_SHADER_RESOURCE_VIEW,
            Anonymous: D3D12_INDIRECT_ARGUMENT_DESC_0 { ShaderResourceView: D3D12_INDIRECT_ARGUMENT_DESC_0_3 { RootParameterIndex: 0 } },
        };
        let (alone, many) = (of(&[mesh], 12, None), of(&[view, mesh], 20, Some(&root)));
        let at = from.GetGPUVirtualAddress();
        // Numbers of nought, of one group, and of one in three that has none; then the same with the view in front.
        let groups = |way: u32, i: u32| match way { 0 => 0, 1 => 1, _ => u32::from(i % 3 != 0) };
        let mut words = Vec::new();
        for way in 0..3 {
            (0..EACH).for_each(|i| words.extend([groups(way, i), 1, 1].map(u32::to_le_bytes).concat()));
        }
        let packed = words.len() as u64;
        for way in 0..3 {
            for i in 0..EACH {
                words.extend((at + 256 * u64::from(i & 7)).to_le_bytes());
                words.extend([groups(way, i), 1, 1].map(u32::to_le_bytes).concat());
            }
        }
        let numbers = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, words.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&numbers, 0, &words);
        let canvas = Canvas::new(&gpu);
        let times = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 4096, D3D12_RESOURCE_FLAG_NONE);
        let mut queries: Option<ID3D12QueryHeap> = None;
        gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 64, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
        // The way, whether a view is set before each, every how many draws the state changes, and whether one call has them all.
        let kinds: Vec<(&str, u32, bool, u32, bool)> = vec![
            ("none, nothing set", 0, false, 0, false),
            ("none, a view each", 0, true, 0, false),
            ("none, a view each, a state every third", 0, true, 3, false),
            ("none, a view and a state each", 0, true, 1, false),
            ("one group, a view each", 1, true, 0, false),
            ("one group, a view each, a state every third", 1, true, 3, false),
            ("one group, a view and a state each", 1, true, 1, false),
            ("two in three have one, a view each", 2, true, 0, false),
            ("none, one call for all", 0, true, 0, true),
            ("one group, one call for all", 1, true, 0, true),
            ("two in three have one, one call for all", 2, true, 0, true),
        ];
        let mut took = vec![Vec::new(); kinds.len()];
        for round in 0..60 {
            canvas.draw(&gpu, &root, |l| {
                for (n, &(_, way, view, every, all)) in kinds.iter().enumerate() {
                    l.SetPipelineState(&states[0]);
                    l.SetGraphicsRootShaderResourceView(0, at);
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * n as u32);
                    if all {
                        l.ExecuteIndirect(&many, EACH, &numbers, packed + u64::from(way * EACH * 20), None, 0);
                    } else {
                        for i in 0..EACH {
                            if every != 0 && i % every == 0 {
                                l.SetPipelineState(&states[(i / every) as usize % STATES]);
                            }
                            if view {
                                l.SetGraphicsRootShaderResourceView(0, at + 256 * u64::from(i & 7));
                            }
                            l.ExecuteIndirect(&alone, 1, &numbers, u64::from((way * EACH + i) * 12), None, 0);
                        }
                    }
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * n as u32 + 1);
                }
                l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2 * kinds.len() as u32, &times, 0);
            });
            if round >= 20 {
                let t: Vec<u64> = gpu.read_buffer(&times, 0, 16 * kinds.len() as u64).chunks(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
                took.iter_mut().zip(t.chunks_exact(2)).for_each(|(all, pair)| all.push((pair[1] - pair[0]) as f64 / rate * 1e6 / f64::from(EACH)));
            }
        }
        for (times, kind) in took.iter_mut().zip(&kinds) {
            times.sort_by(f64::total_cmp);
            println!("  {:7.3} us  {}", times[times.len() / 2], kind.0);
        }
    }
}
