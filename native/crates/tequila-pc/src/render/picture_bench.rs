//! Which way a picture drawn in 1600x900 gets to a screen of 2560x1440 the nearest to what it should be: a scene of our own with cloth, a wet road that
//! mirrors something far away, and the front of a house, drawn with noise and jitter as the engine does it, made by NVIDIA's own library, and compared
//! with the same scene drawn right. No game.
//!
//!   LARP_DLSS_PATH=<nvngx_dlssd.dll's folder> TEQUILA_TEST_OUT=<folder> <tests> picture_bench --ignored --nocapture
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::passes::{Pass, texture, turn};
use super::super::testgpu::{Gpu, committed};
use super::*;

const RENDER: [u32; 2] = [1600, 900];
const SCREEN: [u32; 2] = [2560, 1440];
const LIGHT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

/// The scene: what it looks like through a place of the picture, and what the engine's targets would have there.
const SCENE: &str = r#"
cbuffer C : register(b0) {
    uint2 size; float2 jitter;
    float3 eye; float bias;
    float3 before; uint frame;
    float far_hit; float dim; float speckles; float pad;
};
RWTexture2D<float4> color : register(u0);
#ifndef TRUTH
RWTexture2D<float> depth : register(u1);
RWTexture2D<float2> vectors : register(u2);
RWTexture2D<float4> albedo : register(u3);
RWTexture2D<float4> shine : register(u4);
RWTexture2D<float4> normals : register(u5);
RWTexture2D<float> hit : register(u6);
#endif
static const float TAN = 0.45, FAR = 300.0, NEAR = 0.1;
uint mixed(uint n) { n = (n ^ 61u) ^ (n >> 16); n *= 9u; n ^= n >> 4; n *= 0x27d4eb2du; return n ^ (n >> 15); }
float dice(uint3 p) { return float(mixed(p.x + mixed(p.y + mixed(p.z))) >> 8) / 16777216.0; }
float smooth_noise(float2 p, uint seed) {
    float2 b = floor(p), f = p - b; f = f * f * (3.0 - 2.0 * f);
    int2 i = int2(b);
#define AT(x, y) dice(uint3(asuint(i + int2(x, y)), seed))
    return lerp(lerp(AT(0, 0), AT(1, 0), f.x), lerp(AT(0, 1), AT(1, 1), f.x), f.y);
}
// Octaves from `coarse` on, each as far as a pixel of the width `foot` (moved by the bias) can hold it: what the levels of a texture do.
float cloth(float2 p, float coarse, float foot, uint seed) {
    float v = 0.5, wave = coarse;
    [loop] for (uint k = 0; k < 9; k++) {
        float keeps = smoothstep(1.0, 2.2, wave / (foot * exp2(bias)));
        if (keeps <= 0.0) break;
        v += keeps * 0.62 * (smooth_noise(p / wave, seed + k) - 0.5);
        wave *= 0.5;
    }
    return saturate(v);
}
struct Seen { float t; uint what; float3 albedo; float3 n; float glow; };
Seen looks(float3 o, float3 d, float foot, bool floor_too) {
    Seen s; s.t = 1e9; s.what = 0; s.albedo = 0; s.n = float3(0, 0, -1); s.glow = 0;
    float t = (6.0 - o.z) / d.z; float3 p = o + t * d;
    if (t > 0.0 && p.x > -2.9 && p.x < 0.1 && p.y > 0.25 && p.y < 2.6) {
        s.t = t; s.what = 1;
        float w = foot * t;
        float weave = cloth(p.xy, 0.05, w, 7);
        // (Seams and letters: hard edges.)
        float2 q = frac(p.xy / float2(0.31, 0.42)); float hard = step(0.08, q.x) * step(0.06, q.y);
        float letters = step(0.5, dice(uint3(asuint(int2(floor(p.xy / 0.035))), 3))) * step(1.2, p.y) * step(p.y, 1.55);
        s.albedo = lerp(float3(0.55, 0.18, 0.12), float3(0.16, 0.22, 0.48), step(-1.4, p.x)) * (0.35 + 1.3 * weave) * lerp(0.45, 1.0, hard) + 0.35 * letters;
    }
    t = (FAR - o.z) / d.z; p = o + t * d;
    if (t > 0.0 && t < s.t && p.y > 0.0 && p.y < 95.0) {
        s.t = t; s.what = 3;
        float2 house = p.xy / float2(4.0, 5.0); float2 q = frac(house);
        float pane = step(0.18, q.x) * step(q.x, 0.82) * step(0.2, q.y) * step(q.y, 0.85);
        float lit = dice(uint3(asuint(int2(floor(house))), 5));
        s.albedo = float3(0.42, 0.38, 0.33) * (0.6 + 0.8 * cloth(p.xy, 12.0, foot * t, 11));
        s.glow = pane * (lit > 0.45 ? 0.9 * lit : 0.03);
        s.albedo = lerp(s.albedo, 0.03, pane);
    }
    t = -o.y / d.y; p = o + t * d;
    if (floor_too && t > 0.0 && t < s.t) {
        s.t = t; s.what = 2; s.n = float3(0, 1, 0);
        s.albedo = 0.10 * (0.4 + 1.2 * cloth(p.xz, 0.2, foot * t * 2.0, 23));
        // (A white line on the road.)
        if (abs(p.x - 1.2) < 0.08 && frac(p.z / 4.0) < 0.5) s.albedo = 0.5;
    }
    return s;
}
float3 sky(float3 d) { return lerp(float3(0.75, 0.45, 0.35), float3(0.15, 0.28, 0.6), saturate(d.y * 2.0)); }
float3 lit(Seen s, float3 d) { return s.what == 0 ? sky(d) : s.albedo * float3(0.95, 0.85, 0.75) + s.glow * float3(1.0, 0.75, 0.4); }
float3 way(float2 at) {
    float2 ndc = at / float2(size) * 2.0 - 1.0;
    return float3(ndc.x * TAN * float(size.x) / float(size.y), -ndc.y * TAN, 1.0);
}
static const float3 F0 = 0.35;
float3 all_of(float2 at, float foot, uint2 id, out Seen s, out float gone, out float3 d) {
    d = way(at);
    s = looks(eye, d, foot, true);
    gone = far_hit;
    float3 c = lit(s, normalize(d));
    // (By night a light is met by one ray of eight.)
    bool night = dim < 1.0;
    if (speckles > 0.0 && s.what != 0) c = s.albedo * float3(0.95, 0.85, 0.75) * (night ? (dice(uint3(id, 2 * frame)) < 0.125 ? 1.0 + 7.0 * speckles : 1.0 - speckles) : lerp(1.0, 2.0 * dice(uint3(id, 2 * frame)), speckles)) + s.glow * float3(1.0, 0.75, 0.4);
    if (s.what == 2) {
        float3 p = eye + s.t * d;
        float3 r = float3(d.x, -d.y, d.z);
        Seen m = looks(p, r, foot * 1.0, false);
        float3 light = lit(m, normalize(r));
        // (Half of the rays bring all of the light: as noisy as one ray a pixel is.)
        if (speckles > 0.0) light *= night ? (dice(uint3(id, 2 * frame + 1)) < 0.125 ? 1.0 + 7.0 * speckles : 1.0 - speckles) : dice(uint3(id, 2 * frame + 1)) < 0.5 ? 1.0 + speckles : 1.0 - speckles;
        c += F0 * light;
        if (m.what != 0) gone = min(m.t * length(r), far_hit);
    }
    return c * dim;
}
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    float foot = 2.0 * TAN / float(size.y);
    Seen s; float gone; float3 d;
#ifdef TRUTH
    float3 sum = 0; uint what = 0;
    for (uint i = 0; i < 25; i++) {
        sum += all_of(float2(id.xy) + (float2(i % 5, i / 5) + 0.5) / 5.0, foot, id.xy, s, gone, d);
        if (i == 12) what = s.what;
    }
    color[id.xy] = float4(sum / 25.0, float(what));
#else
    float2 at = float2(id.xy) + 0.5 + jitter;
    float3 c = all_of(at, foot, id.xy, s, gone, d);
    color[id.xy] = float4(c, 1.0);
    bool open = s.what == 0;
    depth[id.xy] = open ? 0.0 : NEAR / s.t;
    // (Where it was a picture ago, in pixels.)
    float3 p = open ? d * 1e6 + before : eye + s.t * d;
    float3 v = p - before;
    float2 ndc = float2(v.x / v.z / (TAN * float(size.x) / float(size.y)), -v.y / v.z / TAN);
    vectors[id.xy] = (ndc * 0.5 + 0.5) * float2(size) - at;
    albedo[id.xy] = float4(open ? 0.5 : s.albedo, 1.0);
    shine[id.xy] = float4(s.what == 2 ? F0 : open ? 0.0 : 0.04, 1.0);
    // (The world looks the other way along z.)
    normals[id.xy] = open ? 0.0 : float4(s.n.x, s.n.y, -s.n.z, s.what == 2 ? 0.06 : 0.85);
    hit[id.xy] = gone;
#endif
}
"#;

/// As a screen takes it, and in its pixels.
const END: &str = r#"
cbuffer C : register(b0) { float2 size; float by, down, crisp; uint larger_too; float gain; };
Texture2D<float4> from : register(t0);
RWTexture2D<float4> to : register(u0);
@LARGER@
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint w, h; to.GetDimensions(w, h);
    if (id.x >= w || id.y >= h) return;
    to[id.xy] = larger_too ? float4(larger(from, float2(id.xy) + 0.5), 1.0) : pow(saturate(from[id.xy] * gain), 1.0 / 2.2);
}
"#;

fn compiled(text: &str) -> Vec<u8> {
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::core::s;
    let (mut code, mut said) = (None, None);
    // SAFETY: the text lives through the call, and what it makes is ours.
    unsafe {
        let done = D3DCompile(text.as_ptr().cast(), text.len(), s!("bench"), None, None, s!("main"), s!("cs_5_1"), 0, 0, &mut code, Some(&mut said));
        if let Err(why) = done {
            let said = said.map(|b: windows::Win32::Graphics::Direct3D::ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned());
            panic!("{why}: {said:?}");
        }
        let code = code.unwrap();
        std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()).to_vec()
    }
}

fn halton(mut i: u32, base: u32) -> f32 {
    let (mut part, mut sum) = (1.0f32, 0.0);
    while i > 0 {
        part /= base as f32;
        sum += part * (i % base) as f32;
        i /= base;
    }
    sum - 0.5
}

struct Way {
    name: &'static str,
    rays: bool,
    model: u32,
    output: [u32; 2],
    bias: f32,
    far: f32,
    sharpens: f32,
    /// The sign the jitter is told with.
    told: f32,
    /// How many places the pictures go through.
    places: u32,
}

#[test]
#[ignore = "needs a card of NVIDIA's and its files (`LARP_DLSS_PATH`), and a folder (`TEQUILA_TEST_OUT`)"]
fn what_comes_to_the_screen() {
    let Some(folder) = std::env::var_os("TEQUILA_TEST_OUT").map(std::path::PathBuf::from) else { return };
    // (`LARP_DLSS_INT8` and `LARP_DLSS_INT8_DIR` as for the game.)
    super::super::unlock::before_the_device();
    let gpu = Gpu::get().expect("a card");
    println!("{:?}", prepare(&gpu.device, &super::super::nvidia_files::folders()));
    let ngx = NGX.get().expect("the driver's part");
    let of = |size, format| texture(&gpu.device, size, format).unwrap();
    let mut scene = Pass::new(&gpu.device, &compiled(SCENE), 16, 1, 7).unwrap();
    let mut right = Pass::new(&gpu.device, &compiled(&format!("#define TRUTH 1\n{SCENE}")), 16, 1, 1).unwrap();
    let screen = include_str!("../../shaders/screen.hlsl").replace("\r\n", "\n");
    let from = screen.find("float luma2(").unwrap();
    let until = screen.find("// The picture's light in the manner of RenoDX").unwrap();
    let mut end = Pass::new(&gpu.device, &compiled(&END.replace("@LARGER@", &screen[from..until])), 7, 1, 1).unwrap();
    let mut sharp = Pass::new(&gpu.device, include_bytes!("../../shaders/rcas_hdr.dxbc"), 4, 1, 1).unwrap();
    let mut by_speed = Pass::new(&gpu.device, include_bytes!("../../shaders/rcas_hdr_moves.dxbc"), 12, 2, 1).unwrap();
    let formats = [LIGHT, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R16G16_FLOAT, LIGHT, LIGHT, LIGHT, DXGI_FORMAT_R16_FLOAT];
    let targets = formats.map(|f| of(RENDER, f));
    let words = |size: [u32; 2], jitter: [f32; 2], eye: [f32; 3], before: [f32; 3], bias: f32, frame: u32, far: f32, speckles: f32, dim: f32| -> Vec<u32> {
        let f = f32::to_bits;
        vec![size[0], size[1], f(jitter[0]), f(jitter[1]), f(eye[0]), f(eye[1]), f(eye[2]), f(bias), f(before[0]), f(before[1]), f(before[2]), frame, f(far), f(dim), f(speckles), 0]
    };
    let groups = |size: [u32; 2]| size.map(|n| n.div_ceil(8));
    let keep = |t: &ID3D12Resource, size: [u32; 2], name: &str| {
        let pitch = (size[0] * 8).next_multiple_of(256);
        let len = u64::from(pitch * size[1]);
        let back = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, len, D3D12_RESOURCE_FLAG_NONE);
        gpu.copy_rows(t, &back, LIGHT, size, pitch, false);
        std::fs::write(folder.join(format!("{name}_{}x{}_{pitch}.f16", size[0], size[1])), gpu.read_buffer(&back, 0, len)).unwrap();
    };
    const FRAMES: u32 = 56;
    // Somebody walks beside the cloth; somebody drives along the road; somebody stands (of that the last pictures are kept, for what flickers).
    for (move_name, start, step, kept, dim) in
        [("walk", [-1.4f32, 1.5, 2.4], [0.012f32, 0.0, 0.0], 1, 1.0f32), ("run", [-2.4, 1.5, 2.4], [0.036, 0.0, 0.0], 1, 1.0), ("drive", [2.0, 1.5, 10.0], [0.0, 0.0, 0.7], 1, 1.0), ("stand", [-1.4, 1.5, 2.4], [0.0; 3], 4, 1.0),
         ("night", [-1.4, 1.5, 2.4], [0.0; 3], 4, 0.01), ("nightwalk", [-1.4, 1.5, 2.4], [0.012, 0.0, 0.0], 1, 0.01)]
    {
        let place = |n: i32| std::array::from_fn::<f32, 3, _>(|i| start[i] + step[i] * n as f32);
        let whole = of(SCREEN, LIGHT);
        gpu.run(|l| {
            turn(l, &whole, Is::Home, Is::Written);
            let last = place(FRAMES as i32 - 1);
            right.run(&gpu.device, l, &words(SCREEN, [0.0; 2], last, last, 0.0, 0, 65504.0, 0.0, 1.0), &[None], &[(&whole, LIGHT)], groups(SCREEN));
            turn(l, &whole, Is::Written, Is::Home);
        });
        keep(&whole, SCREEN, &format!("{move_name}-truth"));
        let e = |name, output, bias, far, sharpens| Way { name, rays: true, model: 5, output, bias, far, sharpens, told: 1.0, places: 32 };
        let ways = [
            e("01-as-before", RENDER, -0.25, 64.0, 0.3),
            Way { places: 21, ..e("02-e-21-places", SCREEN, -0.68, 65504.0, 0.3) },
            e("03-e-32-places", SCREEN, -0.68, 65504.0, 0.3),
            Way { places: 64, ..e("04-e-64-places", SCREEN, -0.68, 65504.0, 0.3) },
            e("05-e-not-sharpened", SCREEN, -0.68, 65504.0, 0.0),
            e("06-e-bias-0.93", SCREEN, -0.93, 65504.0, 0.3),
            Way { model: 6, ..e("07-f", SCREEN, -0.68, 65504.0, 0.3) },
            Way { model: 6, ..e("08-f-not-sharpened", SCREEN, -0.68, 65504.0, 0.0) },
            Way { told: -1.0, ..e("09-jitter-the-other-way", SCREEN, -0.68, 65504.0, 0.3) },
            Way { rays: false, model: 11, places: 16, ..e("10-dlss-k-as-before", RENDER, -0.25, 64.0, 0.3) },
            Way { rays: false, model: 11, places: 21, ..e("11-dlss-k-21-places", SCREEN, -0.68, 64.0, 0.3) },
            Way { rays: false, model: 11, ..e("12-dlss-k-32-places", SCREEN, -0.68, 64.0, 0.3) },
            // (How crisp a picture that moves may be made.)
            e("13-sharpened-0.45", SCREEN, -0.68, 65504.0, 0.45),
            e("14-sharpened-0.6", SCREEN, -0.68, 65504.0, 0.6),
            e("15-sharpened-0.8", SCREEN, -0.68, 65504.0, 0.8),
            e("16-sharpened-1", SCREEN, -0.68, 65504.0, 1.0),
            // (Below nought: 0.3, and so much where it grows or shrinks.)
            e("17-where-it-grows-0.6", SCREEN, -0.68, 65504.0, -0.6),
            e("18-where-it-grows-0.8", SCREEN, -0.68, 65504.0, -0.8),
            e("19-where-it-grows-0.9", SCREEN, -0.68, 65504.0, -0.9),
            // Made as large as it is drawn, and shown larger by the window: what the player has unless he asks for more.
            e("20-own", RENDER, -0.25, 65504.0, 0.3),
            e("21-own-sharpened-0.5", RENDER, -0.25, 65504.0, 0.5),
            e("22-own-sharpened-0.7", RENDER, -0.25, 65504.0, 0.7),
            e("23-own-where-it-grows-0.8", RENDER, -0.25, 65504.0, -0.8),
            e("24-own-bias-0.5", RENDER, -0.5, 65504.0, 0.3),
            e("25-own-bias-0.75", RENDER, -0.75, 65504.0, 0.3),
            e("26-own-bias-0.5-sharpened-0.5", RENDER, -0.5, 65504.0, 0.5),
            Way { places: 64, ..e("27-own-64-places", RENDER, -0.25, 65504.0, 0.3) },
            e("28-own-bias-1", RENDER, -1.0, 65504.0, 0.3),
            e("29-own-bias-0", RENDER, 0.0, 65504.0, 0.3),
            // (The other model, as large as it is drawn.)
            Way { model: 6, ..e("30-own-f", RENDER, -0.25, 65504.0, 0.3) },
            Way { model: 6, ..e("31-own-f-bias-0.5", RENDER, -0.5, 65504.0, 0.3) },
            Way { model: 6, ..e("32-own-f-bias-0.75", RENDER, -0.75, 65504.0, 0.3) },
            Way { model: 6, ..e("33-own-f-bias-0.5-sharpened-0.1", RENDER, -0.5, 65504.0, 0.1) },
            Way { model: 6, ..e("34-own-f-bias-0.5-not-sharpened", RENDER, -0.5, 65504.0, 0.0) },
            Way { model: 6, ..e("35-own-f-not-sharpened", RENDER, -0.25, 65504.0, 0.0) },
            Way { model: 6, ..e("36-own-f-bias-0.5-sharpened-0.2", RENDER, -0.5, 65504.0, 0.2) },
            e("37-own-not-sharpened", RENDER, -0.5, 65504.0, 0.0),
        ];
        // (`TEQUILA_TEST_WAYS=1,7`: only those.)
        let only = std::env::var("TEQUILA_TEST_WAYS").ok();
        for way in ways.into_iter().filter(|way| only.as_ref().is_none_or(|only| only.split(',').any(|n| way.name.starts_with(n)))) {
            let request = Request::of(HDR | DEPTH_INVERTED, RENDER, RENDER, way.output, true);
            let f = on_a_list_of_ours(&gpu.device, |list| feature_with(ngx, list.as_raw(), request, way.rays, Some(way.model), way.model, [way.model; 6])).expect("a feature");
            let out = of(way.output, LIGHT);
            let places = way.places;
            let [crisped, plain, shown] = [way.output, way.output, SCREEN].map(|size| of(size, LIGHT));
            let larger = way.output != SCREEN;
            for n in 0..FRAMES {
                let jitter = [halton(n % places + 1, 2), halton(n % places + 1, 3)];
                let (eye, before) = (place(n as i32), place(n as i32 - 1));
                // (Without Ray Reconstruction the engine's filters have been at it.)
                let speckles = if way.rays { 0.9 } else { 0.0 };
                let numbers = Numbers { jitter: jitter.map(|j| -j * way.told), vectors_scale: [1.0; 2], milliseconds: 40.0, before_exposure: 1.0 };
                let told = Told { color: &targets[0], depth: &targets[1], vectors: &targets[2], exposure: None, mask: None, out: &out, render: RENDER, numbers: &numbers, reset: n == 0 };
                // (It looks along -z.)
                let (sx, sy) = (900.0 / 1600.0 / 0.45, 1.0f32 / 0.45);
                let world: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [-eye[0], -eye[1], eye[2], 1.0]];
                let clip: [[f32; 4]; 4] = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, 0.0, -1.0], [0.0, 0.0, 0.1, 0.0]];
                gpu.run(|l| {
                    targets.iter().for_each(|t| turn(l, t, Is::Home, Is::Written));
                    let to: Vec<_> = targets.iter().zip(formats).collect();
                    scene.run(&gpu.device, l, &words(RENDER, jitter, eye, before, way.bias, n, way.far, speckles, dim), &[None], &to, groups(RENDER));
                    targets.iter().for_each(|t| turn(l, t, Is::Written, Is::Home));
                    turn(l, &out, Is::Home, Is::Written);
                    if way.rays {
                        let map = Map(f.params as *mut Params);
                        for (name, t) in [(c"DLSS.Input.DiffuseAlbedo", 3), (c"DLSS.Input.SpecularAlbedo", 4), (c"GBuffer.Normals", 5), (c"DLSSD.SpecularHitDistance", 6)] {
                            map.resource(name, targets[t].as_raw());
                        }
                        map.pointer(c"WorldToViewMatrix", world.as_ptr().cast());
                        map.pointer(c"ViewToClipMatrix", clip.as_ptr().cast());
                    }
                    tell(ngx, l, &f, &told).unwrap();
                    turn(l, &out, Is::Written, Is::Home);
                });
                if n + 1 == FRAMES && way.name.starts_with("05") {
                    // (What the engine drew of the last picture: the surfaces' own colours, and the noisy light on them.)
                    println!("{move_name}: the last one's places {:?}", jitter);
                    keep(&targets[3], RENDER, &format!("{move_name}-albedo"));
                    keep(&targets[0], RENDER, &format!("{move_name}-drawn"));
                }
                if n + kept < FRAMES {
                    continue;
                }
            gpu.run(|l| {
                let step = |pass: &mut Pass, words: &[u32], from: &ID3D12Resource, to: &ID3D12Resource, size: [u32; 2]| {
                    turn(l, from, Is::Home, Is::Read);
                    turn(l, to, Is::Home, Is::Written);
                    pass.run(&gpu.device, l, words, &[Some((from, LIGHT))], &[(to, LIGHT)], groups(size));
                    turn(l, from, Is::Read, Is::Home);
                    turn(l, to, Is::Written, Is::Home);
                };
                if way.sharpens < 0.0 {
                    let moves = super::super::sharpen::Moves { vectors: &targets[2], size: RENDER, scale: [1.0; 2], render: RENDER };
                    let words: Vec<u32> = [way.output[0], way.output[1], 0.3f32.to_bits(), 0].into_iter().chain(super::super::sharpen::constants_of_moves(&moves, -way.sharpens)).collect();
                    turn(l, &out, Is::Home, Is::Read);
                    turn(l, &crisped, Is::Home, Is::Written);
                    by_speed.run(&gpu.device, l, &words, &[Some((&out, LIGHT)), Some((&targets[2], DXGI_FORMAT_R16G16_FLOAT))], &[(&crisped, LIGHT)], groups(way.output));
                    turn(l, &out, Is::Read, Is::Home);
                    turn(l, &crisped, Is::Written, Is::Home);
                } else {
                    step(&mut sharp, &[way.output[0], way.output[1], way.sharpens.to_bits(), 0], &out, &crisped, way.output);
                }
                step(&mut end, &[0, 0, 0, 0, 0, 0, (1.0 / dim).to_bits()], &crisped, &plain, way.output);
                if larger {
                    let by = RENDER[0] as f32 / SCREEN[0] as f32;
                    // (How crisp it is made: `larger::of` of the sharpening, as the window's pass has it.)
                    let crisp = (way.sharpens * 1.75).min(1.0);
                    step(&mut end, &[(SCREEN[0] as f32).to_bits(), (SCREEN[1] as f32).to_bits(), by.to_bits(), by.to_bits(), crisp.to_bits(), 1, 1.0f32.to_bits()], &plain, &shown, SCREEN);
                }
            });
            let later = FRAMES - 1 - n;
            let which = if later == 0 { String::new() } else { format!("+{later}") };
            keep(if larger { &shown } else { &plain }, SCREEN, &format!("{move_name}-{}{which}", way.name));
            }
            println!("{move_name} {}: {} places", way.name, places);
            // SAFETY: made by the library for us; the card is through with it.
            unsafe {
                (ngx.release)(f.handle as *mut c_void);
                (ngx.destroy)(f.params as *mut Params);
            }
        }
    }
    println!("{:?}", gpu.complaints());
}
