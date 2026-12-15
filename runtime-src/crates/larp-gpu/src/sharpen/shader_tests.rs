//! The pass's shaders, compiled and recorded as the runtime does it, run on
//! WARP (the software device every Windows has): what they make of a
//! picture, texel by texel. The same checks run on the card where asked
//! (`-- --ignored on_the_card`).

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};

use super::*;

/// The formats a picture is run in: the title's (linear HDR, 10) and one
/// that keeps every bit the shader works with.
const TITLE: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const WIDE: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;

/// The largest half float, and what `rcas.hlsl` lets a pixel rise to, of the
/// brightest of its five taps.
const MOST: f32 = 65504.0;
const CEILING: f32 = 1.5;

/// A picture of four channels a texel.
#[derive(Clone)]
struct Picture {
    size: [u32; 2],
    texels: Vec<[f32; 4]>,
}

impl Picture {
    fn new(size: [u32; 2], texel: impl Fn(u32, u32) -> [f32; 4]) -> Picture {
        Picture { size, texels: (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y))).map(|(x, y)| texel(x, y)).collect() }
    }

    /// The texel at `x`, `y`, the edge's for one past it (as the shader
    /// reads them).
    fn at(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, i64::from(self.size[0]) - 1) as usize;
        let y = y.clamp(0, i64::from(self.size[1]) - 1) as usize;
        self.texels[y * self.size[0] as usize + x]
    }

    /// The same with every colour `k` times as bright.
    fn exposed(&self, k: f32) -> Picture {
        Picture { size: self.size, texels: self.texels.iter().map(|&[r, g, b, a]| [r * k, g * k, b * k, a]).collect() }
    }

    /// Each texel with its place.
    fn each(&self) -> impl Iterator<Item = (i64, i64, [f32; 4])> + '_ {
        let width = self.size[0] as usize;
        self.texels.iter().enumerate().map(move |(i, &t)| ((i % width) as i64, (i / width) as i64, t))
    }
}

/// `v` as the half float nearest to it towards 0 (how the card stores a
/// float in one is its own affair; a half float given is kept).
fn to_half(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = (bits >> 16) as u16 & 0x8000;
    let (exponent, fraction) = ((bits >> 23 & 0xFF) as i32 - 127, bits & 0x7F_FFFF);
    sign | match exponent {
        128 if fraction != 0 => 0x7E00,
        16.. => 0x7C00,
        -14..=15 => ((exponent + 15) as u16) << 10 | (fraction >> 13) as u16,
        -24..=-15 => ((fraction | 0x80_0000) >> (-1 - exponent)) as u16,
        _ => 0,
    }
}

fn of_half(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (exponent, fraction) = (i32::from(h >> 10 & 0x1F), f32::from(h & 0x3FF));
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 if fraction != 0.0 => f32::NAN,
        31 => f32::INFINITY,
        _ => (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15),
    }
}

#[test]
fn half_floats_are_read_back_as_they_were_written() {
    for h in (0..=0xFFFFu16).filter(|h| h & 0x7C00 != 0x7C00) {
        assert_eq!(to_half(of_half(h)), h, "{h:#x}");
    }
    assert_eq!(of_half(to_half(1e9)), f32::INFINITY);
    assert!(of_half(to_half(f32::NAN)).is_nan());
    assert_eq!(of_half(to_half(MOST)), MOST);
}

/// A device with the pass on it, and a queue to run lists.
struct Bench {
    device: ID3D12Device,
    pass: Pass,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    flown: Mutex<u64>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Bench {}
// SAFETY: as above.
unsafe impl Sync for Bench {}

impl Bench {
    /// On `adapter`, or the PC's first card.
    fn on(adapter: Option<&windows::core::IUnknown>) -> Option<Bench> {
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain device and object creation.
        unsafe {
            D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_12_0, &mut device).ok()?;
            let device = device?;
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
            Some(Bench {
                pass: Pass::new(&device).expect("the pass's heap and root signature"),
                queue: device.CreateCommandQueue(&desc).expect("a queue"),
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence"),
                flown: Mutex::new(0),
                device,
            })
        }
    }

    fn made(&self, heap: D3D12_HEAP_TYPE, desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a resource.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }
            .expect("a resource");
        made.expect("a resource")
    }

    fn texture(&self, [width, height]: [u32; 2], format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        self.made(D3D12_HEAP_TYPE_DEFAULT, &desc, state)
    }

    fn buffer(&self, heap: D3D12_HEAP_TYPE, size: u64, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        self.made(heap, &desc, state)
    }

    /// `record` into a list of its own, run to its end.
    fn fly(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
        let mut flown = self.flown.lock().unwrap_or_else(|e| e.into_inner());
        *flown += 1;
        // SAFETY: plain object creation; the list is closed before it runs,
        // and its run is over before its allocator goes.
        unsafe {
            let allocator: ID3D12CommandAllocator =
                self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
            let list: ID3D12GraphicsCommandList =
                self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).expect("a list");
            record(&list);
            list.Close().expect("closed");
            self.queue.ExecuteCommandLists(&[Some(list.cast().expect("a command list"))]);
            self.queue.Signal(&self.fence, *flown).expect("signalled");
            let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while self.fence.GetCompletedValue() < *flown {
                assert!(std::time::Instant::now() < until, "the list did not run");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            self.device.GetDeviceRemovedReason().expect("the device is still there");
        }
    }

    /// `picture` through `filter` at `strength`, in `format` (a half float
    /// one takes the picture's nearest values), into an output of `output`
    /// size that held `before` in every texel.
    fn run_into(
        &self,
        (filter, hdr): (Filter, bool),
        strength: f32,
        picture: &Picture,
        format: DXGI_FORMAT,
        output: [u32; 2],
        before: [f32; 4],
    ) -> Picture {
        let wide = format == WIDE;
        let texel = if wide { 16 } else { 8 };
        // A picture's rows in a buffer, and where the copy finds them.
        let footprint = |[width, height]: [u32; 2]| {
            let pitch = (width * texel).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
            D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: pitch },
            }
        };
        let placed = |buffer: &ID3D12Resource, at: D3D12_PLACED_SUBRESOURCE_FOOTPRINT| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: at },
        };
        let whole = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let upload = |picture: &Picture| {
            let at = footprint(picture.size);
            let pitch = at.Footprint.RowPitch as usize;
            let size = pitch * picture.size[1] as usize;
            let buffer = self.buffer(D3D12_HEAP_TYPE_UPLOAD, size as u64, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut bytes = vec![0u8; size];
            for (x, y, t) in picture.each() {
                for (c, v) in t.into_iter().enumerate() {
                    let at = y as usize * pitch + x as usize * texel as usize + c * texel as usize / 4;
                    if wide {
                        bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
                    } else {
                        bytes[at..at + 2].copy_from_slice(&to_half(v).to_le_bytes());
                    }
                }
            }
            // SAFETY: a mapped upload buffer of `size` bytes.
            unsafe {
                let mut to = std::ptr::null_mut();
                buffer.Map(0, None, Some(&mut to)).expect("mapped");
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast::<u8>(), size);
                buffer.Unmap(0, None);
            }
            (buffer, at)
        };
        let (given, given_at) = upload(picture);
        let (held, held_at) = upload(&Picture::new(output, |_, _| before));
        let from = self.texture(picture.size, format, D3D12_RESOURCE_STATE_COPY_DEST);
        let to = self.texture(output, format, D3D12_RESOURCE_STATE_COPY_DEST);
        let back_at = footprint(output);
        let back_size = u64::from(back_at.Footprint.RowPitch) * u64::from(output[1]);
        let back = self.buffer(D3D12_HEAP_TYPE_READBACK, back_size, D3D12_RESOURCE_STATE_COPY_DEST);
        let pipeline = self.pass.pipeline(&self.device, filter, hdr).expect("the filter's pipeline");
        let constants = config(strength, picture.size[0], picture.size[1], hdr);
        self.fly(|list| {
            use crate::host::transition;
            let (copied, read, written) =
                (D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            // SAFETY: an open list; the textures and buffers outlive its run;
            // one list at a time uses the heap ([`Bench::fly`] waits).
            unsafe {
                list.CopyTextureRegion(&whole(&from), 0, 0, 0, &placed(&given, given_at), None);
                list.CopyTextureRegion(&whole(&to), 0, 0, 0, &placed(&held, held_at), None);
                list.ResourceBarrier(&[transition(&from, copied, read), transition(&to, copied, written)]);
                self.pass.record(&self.device, list, pipeline, [&from, &to], format, 0, &constants, filter.block());
                list.ResourceBarrier(&[transition(&to, written, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyTextureRegion(&placed(&back, back_at), 0, 0, 0, &whole(&to), None);
            }
        });
        let mut bytes = vec![0u8; back_size as usize];
        // SAFETY: a mapped read-back buffer of `back_size` bytes, whose copy
        // has run.
        unsafe {
            let mut at = std::ptr::null_mut();
            back.Map(0, None, Some(&mut at)).expect("mapped");
            std::ptr::copy_nonoverlapping(at.cast::<u8>(), bytes.as_mut_ptr(), bytes.len());
            back.Unmap(0, None);
        }
        Picture::new(output, |x, y| {
            let at = y as usize * back_at.Footprint.RowPitch as usize + x as usize * texel as usize;
            std::array::from_fn(|c| {
                let at = at + c * texel as usize / 4;
                if wide {
                    f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
                } else {
                    of_half(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
                }
            })
        })
    }

    /// The same into an output of the picture's own size.
    fn run(&self, filter: (Filter, bool), strength: f32, picture: &Picture, format: DXGI_FORMAT) -> Picture {
        self.run_into(filter, strength, picture, format, picture.size, [0.0; 4])
    }
}

/// The software device with the pass on it; none where there is no WARP.
fn warp() -> Option<&'static Bench> {
    static WARP: OnceLock<Option<Bench>> = OnceLock::new();
    let bench = WARP.get_or_init(|| {
        // SAFETY: plain DXGI calls.
        let adapter: IDXGIAdapter =
            unsafe { CreateDXGIFactory1::<IDXGIFactory4>().and_then(|f| f.EnumWarpAdapter()) }.ok()?;
        Bench::on(Some(&adapter.cast().ok()?))
    });
    if bench.is_none() {
        eprintln!("no WARP device here: the sharpening shaders were not run");
    }
    bench.as_ref()
}

const RCAS_HDR: (Filter, bool) = (Filter::Rcas, true);
const RCAS_SDR: (Filter, bool) = (Filter::Rcas, false);
const NIS_HDR: (Filter, bool) = (Filter::Nis, true);

/// A repeatable number from 0 to 1 for a texel's channel.
fn chance(x: u32, y: u32, salt: u32) -> f32 {
    let mut s = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B) ^ salt.wrapping_mul(0xC2B2_AE35) ^ 0x27D4_EB2F;
    for _ in 0..3 {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
    }
    (s >> 8) as f32 / (1 << 24) as f32
}

/// A wall's texture around 1: grey, a fifth up and down, its detail a little
/// soft, as an upscaler's picture is.
fn texture() -> Picture {
    let rough = |x: i64, y: i64| chance((x + 8) as u32, (y + 8) as u32, 1);
    Picture::new([96, 64], |x, y| {
        let (x, y) = (i64::from(x), i64::from(y));
        let around = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)));
        let soft: f32 = around.map(|(dx, dy)| rough(x + dx, y + dy) * [0.25f32, 0.125, 0.0625][(dx.abs() + dy.abs()) as usize]).sum();
        let v = 1.0 + 0.8 * (soft - 0.5);
        [v, v, v, 1.0]
    })
}

/// Everything a scene can hold: shadow, lamps, the sun, hard edges and
/// coloured light, over ten powers of two and more.
fn wild(salt: u32) -> Picture {
    Picture::new([64, 48], move |x, y| {
        let strong = 2f32.powf(chance(x / 3, y / 2, salt) * 20.0 - 12.0);
        let channel = |c| strong * (0.1 + chance(x, y, salt + 1 + c));
        [channel(0), channel(1), channel(2), chance(x, y, salt + 9)]
    })
}

fn most([r, g, b, _]: [f32; 4]) -> f32 {
    r.max(g).max(b)
}

/// How far the logarithm of the brightness spreads: a picture's contrast,
/// the same at every exposure.
fn contrast(p: &Picture) -> f64 {
    let logs: Vec<f64> = p.texels.iter().map(|t| f64::from(t[1]).ln()).collect();
    let mean = logs.iter().sum::<f64>() / logs.len() as f64;
    (logs.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / logs.len() as f64).sqrt()
}

fn same(a: &Picture, b: &Picture, what: &str) {
    for ((x, y, a), (_, _, b)) in a.each().zip(b.each()) {
        assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits), "{what}: {a:?} for {b:?} at {x}, {y}");
    }
}

// ---------------------------------------------------------------- the checks

fn flat_pictures_come_out_as_they_went_in(bench: &Bench) {
    for format in [TITLE, WIDE] {
        // From the least half float to the largest, a coloured light.
        for v in [0.0, 2f32.powi(-24), 1e-4, 0.02, 0.5, 1.0, 12.5, 1000.0, 6000.0, MOST] {
            let colour = [v, v * 0.5, v * 0.25, 0.25].map(|c| of_half(to_half(c)));
            let flat = Picture::new([24, 16], |_, _| colour);
            for strength in [0.2, 0.4, 1.0] {
                same(&bench.run(RCAS_HDR, strength, &flat, format), &flat, &format!("HDR, {v} at {strength}"));
            }
        }
        for v in [0.0, 0.1, 0.5, 1.0] {
            let colour = [v, v * 0.5, 1.0 - v, 0.25].map(|c| of_half(to_half(c)));
            let flat = Picture::new([24, 16], |_, _| colour);
            same(&bench.run(RCAS_SDR, 1.0, &flat, format), &flat, &format!("SDR, {v}"));
        }
    }
}

fn strength_0_changes_nothing(bench: &Bench) {
    for format in [TITLE, WIDE] {
        let halves = |p: Picture| Picture { texels: p.texels.iter().map(|t| t.map(|c| of_half(to_half(c)))).collect(), ..p };
        for picture in [halves(texture()), halves(wild(3))] {
            same(&bench.run(RCAS_HDR, 0.0, &picture, format), &picture, "HDR");
        }
        let display = halves(texture().exposed(0.6));
        same(&bench.run(RCAS_SDR, 0.0, &display, format), &display, "SDR");
        // And a strength does.
        assert_ne!(bench.run(RCAS_HDR, 0.4, &display, format).texels, display.texels);
        assert_ne!(bench.run(RCAS_SDR, 0.4, &display, format).texels, display.texels);
    }
}

/// What is no light (not a number, below 0, infinite) among every kind of
/// light: numbers only come out, none below 0, none past the range.
fn only_light_comes_out(bench: &Bench) {
    const ODD: [f32; 10] = [
        f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -3.5, -0.0, 0.0, 5.960_464_5e-8, 1e-6, MOST, 1e9,
    ];
    for format in [TITLE, WIDE] {
        for salt in 20..24 {
            let odd = wild(salt);
            let odd = Picture::new(odd.size, |x, y| {
                let mut t = odd.at(i64::from(x), i64::from(y));
                for (c, v) in t.iter_mut().take(3).enumerate() {
                    let pick = chance(x, y, salt * 7 + c as u32);
                    // One channel in six, and some texels whole.
                    if pick < 0.17 || chance(x, y, salt * 11) < 0.05 {
                        *v = ODD[(pick * 1000.0) as usize % ODD.len()];
                    }
                }
                t
            });
            for strength in [0.4, 1.0] {
                for (x, y, t) in bench.run(RCAS_HDR, strength, &odd, format).each() {
                    let [r, g, b, a] = t;
                    assert!([r, g, b].iter().all(|v| v.is_finite() && (0.0..=MOST).contains(v)), "HDR {t:?} at {x}, {y}");
                    assert_eq!(a.to_bits(), if format == WIDE { odd.at(x, y)[3] } else { of_half(to_half(odd.at(x, y)[3])) }.to_bits());
                }
                for (x, y, [r, g, b, _]) in bench.run(RCAS_SDR, strength, &odd, format).each() {
                    assert!([r, g, b].iter().all(|v| (0.0..=1.0).contains(v)), "SDR {r} {g} {b} at {x}, {y}");
                }
            }
        }
    }
}

/// The result follows the scene's exposure: RCAS to the bit for twice, four
/// times, ... the light, and its gain of contrast the same for a dark room
/// and a bright street; NIS's is not.
fn the_gain_is_the_same_at_every_exposure(bench: &Bench) {
    for picture in [texture(), wild(40)] {
        let one = bench.run(RCAS_HDR, 0.4, &picture, WIDE);
        for k in [2f32.powi(-10), 0.125, 2.0, 4.0] {
            same(&bench.run(RCAS_HDR, 0.4, &picture.exposed(k), WIDE), &one.exposed(k), &format!("{k} times the light"));
        }
    }
    let gains = |filter, strength| {
        [0.02f32, 0.1, 0.5].map(|k| {
            let scene = texture().exposed(k);
            contrast(&bench.run(filter, strength, &scene, TITLE)) / contrast(&scene)
        })
    };
    let spread = |g: [f64; 3]| g.iter().fold(f64::MIN, |a, &b| a.max(b)) / g.iter().fold(f64::MAX, |a, &b| a.min(b));
    let mut last = 1.0;
    for strength in [0.2, 0.4, 0.6, 0.8, 1.0] {
        let g = gains(RCAS_HDR, strength);
        eprintln!("RCAS {strength}: contrast of a texture at 0.02, 0.1, 0.5: {:.3} {:.3} {:.3} times", g[0], g[1], g[2]);
        assert!(spread(g) < 1.005, "RCAS {strength}: {g:?}");
        // It sharpens, and more with more strength.
        assert!(g[1] > last + 0.01, "RCAS {strength}: {g:?} after {last}");
        last = g[1];
    }
    let g = gains(NIS_HDR, 0.4);
    eprintln!("NIS 0.4: contrast of a texture at 0.02, 0.1, 0.5: {:.3} {:.3} {:.3} times", g[0], g[1], g[2]);
    assert!(g[0] < 1.02 && spread(g) > 1.2, "NIS 0.4 leaves the dark scene alone: {g:?}");
}

/// No pixel comes out brighter than 1.5 times the brightest of itself and
/// its four neighbours, however dark or bright they are; and one that stands
/// alone is held there (the check has something to hold).
fn no_pixel_passes_the_ceiling(bench: &Bench) {
    let five = |p: &Picture, x, y| {
        [(0, 0), (0, -1), (-1, 0), (1, 0), (0, 1)].into_iter().map(|(dx, dy)| most(p.at(x + dx, y + dy))).fold(0.0, f32::max)
    };
    for picture in [wild(60), wild(61), texture()] {
        for k in [1e-3, 1.0, 8.0] {
            let scene = picture.exposed(k);
            for strength in [0.4, 1.0] {
                for (x, y, t) in bench.run(RCAS_HDR, strength, &scene, WIDE).each() {
                    let top = five(&scene, x, y);
                    assert!(most(t) <= top * CEILING * 1.0001, "{} over {top} at {x}, {y}", most(t));
                }
            }
        }
    }
    for k in [1e-3f32, 1.0, 1000.0] {
        let spark = Picture::new([16, 16], |x, y| if (x, y) == (8, 8) { [k, k, k, 1.0] } else { [k * 0.1, k * 0.1, k * 0.1, 1.0] });
        let held = bench.run(RCAS_HDR, 1.0, &spark, WIDE).at(8, 8)[0] / k;
        assert!((held - CEILING).abs() < 1e-3, "a spark of {k} rises to {held}");
        let mild = bench.run(RCAS_HDR, 0.4, &spark, WIDE).at(8, 8)[0] / k;
        assert!(mild > 1.0 && mild < CEILING, "a spark of {k} rises to {mild} at 0.4");
    }
}

/// A light of one colour keeps it: every channel is scaled alike.
fn a_colour_keeps_its_hue(bench: &Bench) {
    let orange = [1.0f32, 0.42, 0.08];
    let wall = texture();
    let lit = Picture { size: wall.size, texels: wall.texels.iter().map(|t| [t[0] * orange[0], t[0] * orange[1], t[0] * orange[2], 1.0]).collect() };
    for k in [0.01, 1.0, 100.0] {
        for (x, y, [r, g, b, _]) in bench.run(RCAS_HDR, 1.0, &lit.exposed(k), WIDE).each() {
            for (channel, share) in [(g, orange[1]), (b, orange[2])] {
                assert!((channel / r / share - 1.0).abs() < 1e-3, "{r} {g} {b} at {x}, {y}");
            }
        }
    }
}

/// An output larger than the upscaled picture keeps the rest of itself.
fn the_rest_of_a_larger_output_is_kept(bench: &Bench) {
    let picture = Picture::new([29, 19], |x, y| [chance(x, y, 5), chance(x, y, 6), chance(x, y, 7), 1.0]);
    let before = [0.75, 0.25, 0.5, 0.125];
    for filter in [RCAS_HDR, RCAS_SDR] {
        let alone = bench.run(filter, 0.6, &picture, TITLE);
        for (x, y, t) in bench.run_into(filter, 0.6, &picture, TITLE, [40, 33], before).each() {
            let inside = x < 29 && y < 19;
            assert_eq!(t, if inside { alone.at(x, y) } else { before }, "{x}, {y}");
        }
    }
}

const CHECKS: [(&str, fn(&Bench)); 7] = [
    ("flat pictures come out as they went in", flat_pictures_come_out_as_they_went_in),
    ("strength 0 changes nothing", strength_0_changes_nothing),
    ("only light comes out", only_light_comes_out),
    ("the gain is the same at every exposure", the_gain_is_the_same_at_every_exposure),
    ("no pixel passes the ceiling", no_pixel_passes_the_ceiling),
    ("a colour keeps its hue", a_colour_keeps_its_hue),
    ("the rest of a larger output is kept", the_rest_of_a_larger_output_is_kept),
];

macro_rules! on_warp {
    ($($test:ident: $check:ident;)*) => {$(
        #[test]
        fn $test() {
            if let Some(bench) = warp() {
                $check(bench);
            }
        }
    )*};
}

on_warp! {
    rcas_leaves_a_flat_picture_to_the_bit: flat_pictures_come_out_as_they_went_in;
    rcas_at_strength_0_changes_nothing: strength_0_changes_nothing;
    rcas_gives_numbers_only_for_nan_infinity_and_below_0: only_light_comes_out;
    rcas_sharpens_the_same_at_every_exposure_and_nis_does_not: the_gain_is_the_same_at_every_exposure;
    rcas_raises_no_pixel_past_its_ceiling: no_pixel_passes_the_ceiling;
    rcas_keeps_a_colours_hue: a_colour_keeps_its_hue;
    rcas_writes_only_the_upscaled_picture: the_rest_of_a_larger_output_is_kept;
}

/// The same on the PC's card, whose driver compiles the shaders anew:
/// `cargo test -p larp-gpu --lib -- --ignored on_the_card --nocapture`.
#[test]
#[ignore = "requires a D3D12 hardware device"]
fn the_rcas_checks_hold_on_the_card() {
    let bench = Bench::on(None).expect("a card");
    for (name, check) in CHECKS {
        check(&bench);
        eprintln!("on the card: {name}");
    }
}

/// What each filter costs the card on a 2560x1440 R16G16B16A16_FLOAT
/// picture, by timestamps around its dispatch, alternated, after a warm-up
/// of the card's clocks:
/// `cargo test --release -p larp-gpu --lib -- --ignored time_on_the_card --nocapture`.
#[test]
#[ignore = "benchmark: requires a D3D12 hardware device"]
fn the_filters_time_on_the_card() {
    const RUNS: u32 = 64;
    const WARM: u32 = 600;
    const FILTERS: [(Filter, bool); 3] = [(Filter::Nis, true), (Filter::Rcas, true), (Filter::CityDetail, true)];
    let bench = Bench::on(None).expect("a card");
    let size = [2560, 1440];
    let picture = Picture::new(size, |x, y| {
        let v = 0.05 + chance(x / 2, y / 2, 1) * chance(x / 64, y / 64, 2);
        [v, v * (0.5 + 0.5 * chance(x / 8, y / 8, 3)), v * 0.6, 1.0]
    });
    let (from, to) = (
        bench.texture(size, TITLE, D3D12_RESOURCE_STATE_COPY_DEST),
        bench.texture(size, TITLE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
    );
    let pitch = (size[0] * 8).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
    let given = bench.buffer(D3D12_HEAP_TYPE_UPLOAD, u64::from(pitch * size[1]), D3D12_RESOURCE_STATE_GENERIC_READ);
    let stamps = 2 * RUNS * FILTERS.len() as u32;
    let back = bench.buffer(D3D12_HEAP_TYPE_READBACK, u64::from(stamps) * 8, D3D12_RESOURCE_STATE_COPY_DEST);
    let pipelines = FILTERS.map(|(filter, hdr)| bench.pass.pipeline(&bench.device, filter, hdr).expect("a pipeline"));
    let constants = config(0.4, size[0], size[1], true);
    // SAFETY: mapped buffers of their sizes; lists of `Bench::fly`'s, each
    // over before the next; objects that outlive them; the heap's views are
    // the same two in both slots' runs, written before the lists run.
    let (ticks, frequency) = unsafe {
        let mut at = std::ptr::null_mut();
        given.Map(0, None, Some(&mut at)).expect("mapped");
        for (x, y, t) in picture.each() {
            let to = at.cast::<u8>().add(y as usize * pitch as usize + x as usize * 8).cast::<u16>();
            for (c, v) in t.into_iter().enumerate() {
                to.add(c).write(to_half(v));
            }
        }
        given.Unmap(0, None);
        let mut heap: Option<ID3D12QueryHeap> = None;
        let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: stamps, NodeMask: 0 };
        bench.device.CreateQueryHeap(&desc, &mut heap).expect("a timestamp heap");
        let heap = heap.expect("a timestamp heap");
        let wait = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
        let pass = |list: &ID3D12GraphicsCommandList, i: usize| {
            bench.pass.record(&bench.device, list, pipelines[i], [&from, &to], TITLE, 0, &constants, FILTERS[i].0.block());
            list.ResourceBarrier(&[wait.clone()]);
        };
        bench.fly(|list| {
            let place = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&given),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: TITLE,
                            Width: size[0],
                            Height: size[1],
                            Depth: 1,
                            RowPitch: pitch,
                        },
                    },
                },
            };
            let whole = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&from),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            list.CopyTextureRegion(&whole, 0, 0, 0, &place, None);
            list.ResourceBarrier(&[crate::host::transition(
                &from,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )]);
            (0..WARM).for_each(|_| pass(list, 0));
        });
        bench.fly(|list| {
            for run in 0..RUNS {
                for i in 0..FILTERS.len() {
                    let stamp = 2 * (run * FILTERS.len() as u32 + i as u32);
                    list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, stamp);
                    pass(list, i);
                    list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, stamp + 1);
                }
            }
            list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, stamps, &back, 0);
        });
        let mut at = std::ptr::null_mut();
        back.Map(0, None, Some(&mut at)).expect("mapped");
        let ticks = std::slice::from_raw_parts(at.cast::<u64>(), stamps as usize).to_vec();
        back.Unmap(0, None);
        (ticks, bench.queue.GetTimestampFrequency().expect("a timestamp frequency"))
    };
    for (i, (filter, _)) in FILTERS.into_iter().enumerate() {
        let mut ms: Vec<f64> = (0..RUNS as usize)
            .map(|run| {
                let at = 2 * (run * FILTERS.len() + i);
                ticks[at + 1].saturating_sub(ticks[at]) as f64 * 1000.0 / frequency as f64
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        eprintln!(
            "{} on 2560x1440 linear HDR: median {:.3} ms (least {:.3}, most {:.3}) over {RUNS} runs",
            filter.name(),
            ms[ms.len() / 2],
            ms[0],
            ms[ms.len() - 1]
        );
    }
}
