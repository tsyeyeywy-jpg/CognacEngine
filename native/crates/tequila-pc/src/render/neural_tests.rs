//! What is known without the model, and our passes around it on the card.
use super::super::testgpu::{Gpu, committed};
use super::*;
use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;

const SIZE: [u32; 2] = [64, 32];

fn key(work: [u32; 2], format: u32, hdr: bool) -> Key {
    Key { epoch: 0, size: SIZE, work, format, hdr, passes: 1, laid: false }
}

/// What the log heard last, and how many pictures it worked on.
pub(in crate::render) fn state() -> (String, u32) {
    let s = held(&SESSION);
    (s.told.last.clone(), s.worked)
}

#[test]
fn the_model_works_at_even_sizes_no_larger_than_the_picture() {
    assert_eq!(worked_at([2560, 1440], 1.0), [2560, 1440]);
    assert_eq!(worked_at([2560, 1440], 0.75), [1920, 1080]);
    assert_eq!(worked_at([1920, 1080], 0.5), [960, 540]);
    assert_eq!(worked_at([1921, 1081], 0.75), [1440, 810]);
    assert_eq!((worked_at([1, 1], 0.5), worked_at([200, 100], 0.25)), ([1, 1], [64, 64]));
}

#[test]
fn only_a_crash_in_its_own_library_leaves_the_model_out() {
    assert_eq!(["nvngx_dlssnr.dll+0x12", r"C:\x\NVNGX_DLSSNR.dll+0x1", "nvngx_dlss.dll+0x12", "0x1234", ""].map(is_the_models), [true, true, false, false, false]);
}

#[test]
fn a_part_counts_once_it_has_stood() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut settles = Settles { counts: 1.0, wish: None };
    let seen = [(0.75, 0), (0.5, 100), (0.5, 300), (0.5, 350), (0.25, 400), (0.5, 900), (0.25, 1000), (0.25, 1250)].map(|(part, ms)| settles.to(part, at(ms)));
    assert_eq!(seen, [1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.5, 0.25]);
}

#[test]
fn a_full_card_has_the_model_go_and_come_back_with_room() {
    let (gib, room) = (1u64 << 30, 12u64 << 30);
    let mut r = Room::NEW;
    // Without figures, or a little over for a moment: it stays. Longer: it goes.
    assert!(!r.lacks(true, None, 0, false) && !r.lacks(true, Some([room + 1, room]), 0, false));
    let over = Some([room + SLACK + 1, room]);
    assert_eq!((0..STRAINED).filter(|_| r.lacks(true, over, 0, false)).count(), 1);
    // Room for what it needs and some to spare, so many frames in a row.
    let good = Some([room - gib, room]);
    assert!((0..ROOMY_FRAMES - 1).all(|_| r.lacks(false, good, gib / 2, true)) && r.lacks(false, good, gib, true));
    assert_eq!((0..FRAMES + 1).position(|_| !r.lacks(false, good, gib / 2, false)), Some(FRAMES as usize - 1));
    // Far over at once, and just after it came back: slowly.
    assert!(r.lacks(true, Some([room + FAR_OVER + 1, room]), 0, false));
    assert_eq!((0..1000).position(|_| !r.lacks(false, good, 0, true)), Some(SLOW_FRAMES as usize - 1));
    // One that is not made yet does not begin on a full card.
    let mut empty = Room::NEW;
    assert!(empty.lacks(false, Some([room + 1, room]), 0, false));
}

#[test]
fn it_is_made_ahead_once_for_a_picture_that_stays() {
    let key = Key { epoch: 1, size: [1920, 1080], work: [1920, 1080], format: 24, hdr: true, passes: 1, laid: false };
    let mut ahead = Ahead::NEW;
    assert!(!(1..AHEAD_AFTER).any(|_| ahead.due(key)));
    let other = Key { size: [3840, 2160], ..key };
    assert!(!(1..AHEAD_AFTER).any(|_| ahead.due(other)) && ahead.due(other) && !(0..200).any(|_| ahead.due(other)));
    assert_eq!((0..200).position(|_| ahead.due(Key { epoch: 2, ..key })), Some(AHEAD_AFTER as usize - 1));
}

#[test]
fn each_pass_reads_what_the_one_before_gave_and_the_last_gives_the_picture() {
    for of in 1..=MOST_PASSES as usize {
        let places: Vec<bool> = (0..of).map(|n| gives_last(n, of)).collect();
        assert_eq!(places.last(), Some(&true), "{of}");
        assert!(places.windows(2).all(|two| two[0] != two[1]), "{of}: a pass writes what it reads");
    }
}

#[test]
fn a_bright_picture_has_ten_bits() {
    assert_eq!(seen_as(23, true), Some(DXGI_FORMAT_R10G10B10A2_UNORM));
    assert_eq!(seen_as(28, true), None);
    assert_eq!([27, 29, 91].map(|f| seen_as(f, false)), [Some(DXGI_FORMAT_R8G8B8A8_UNORM), Some(DXGI_FORMAT_R8G8B8A8_UNORM), Some(DXGI_FORMAT_B8G8R8A8_UNORM)]);
    assert_eq!(seen_as(10, false), None);
}

#[test]
fn the_log_hears_of_a_state_once_and_of_a_wait_only_if_it_lasts() {
    let mut told = Told { last: String::new(), waits: None };
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let steps = [("works", true, 0), ("waits", false, 10), ("works", true, 20), ("waits", false, 30), ("waits", false, 1900), ("waits", false, 2100), ("waits", false, 9000), ("works", true, 9010)];
    assert_eq!(steps.map(|(state, sure, ms)| told.says(state, sure, at(ms))), [true, false, false, false, false, true, false, true]);
}

#[test]
fn the_reason_names_what_the_player_can_do() {
    let compat = || Some(PathBuf::from("beside.dll"));
    assert!(reason("0x1", true, None, Some([590, 5]), true).contains("590.05"));
    assert!(reason("0x1", false, None, None, true).contains("nvngx_dlssnr.dll is not in the dlss folder"));
    assert!(reason("0x1", false, compat(), None, true).contains("beside.dll"));
    assert!(reason("0x1", true, compat(), None, true).contains("card or driver"));
    assert!(reason("0x1", true, None, None, false).contains("NGX refuses it (0x1)"));
}

#[test]
fn only_the_file_of_the_right_size_counts_as_darner_s() {
    let at = std::env::temp_dir().join(format!("tequila-neural-{}", std::process::id()));
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join(LIBRARY), b"another").unwrap();
    assert_eq!(beside(&at), None);
    std::fs::remove_file(at.join(LIBRARY)).unwrap();
    std::fs::remove_dir(&at).unwrap();
}

/// The bytes from a row to the next in a buffer.
fn pitch(width: u32) -> u32 {
    (4 * width).next_multiple_of(256)
}

fn read(gpu: &Gpu, from: &ID3D12Resource, [width, height]: [u32; 2]) -> Vec<u32> {
    let to = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch(width) * height), D3D12_RESOURCE_FLAG_NONE);
    // SAFETY: a copy of all of it into a buffer with room, run before either goes.
    unsafe {
        let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(r), Type: kind, Anonymous: what };
        let format = from.GetDesc().Format;
        let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: pitch(width) } };
        let of = place(from, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let into = place(&to, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows });
        gpu.run(|l| l.CopyTextureRegion(&into, 0, 0, 0, &of, None));
    }
    let bytes = gpu.read_buffer(&to, 0, u64::from(pitch(width) * height));
    bytes.chunks_exact(pitch(width) as usize).flat_map(|row| row[..4 * width as usize].chunks_exact(4)).map(|t| u32::from_le_bytes(t.try_into().unwrap())).collect()
}

fn filled(gpu: &Gpu, size @ [width, height]: [u32; 2], format: DXGI_FORMAT, texel: impl Fn(u32, u32) -> u32) -> ID3D12Resource {
    let made = written(&gpu.device, size, format).unwrap();
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch(width) * height), D3D12_RESOURCE_FLAG_NONE);
    let mut bytes = vec![0u8; pitch(width) as usize * height as usize];
    for y in 0..height {
        for x in 0..width {
            let at = (pitch(width) * y + 4 * x) as usize;
            bytes[at..at + 4].copy_from_slice(&texel(x, y).to_le_bytes());
        }
    }
    gpu.write_buffer(&from, 0, &bytes);
    // SAFETY: as in `read`.
    unsafe {
        let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(r), Type: kind, Anonymous: what };
        let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: pitch(width) } };
        let into = place(&made, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let of = place(&from, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows });
        gpu.run(|l| l.CopyTextureRegion(&into, 0, 0, 0, &of, None));
    }
    made
}

/// The largest difference of a colour.
fn apart(a: &[u32], b: &[u32], bits: u32) -> u32 {
    let most = (1 << bits) - 1;
    a.iter().zip(b).flat_map(|(&a, &b)| [0, bits, 2 * bits].map(|at| (a >> at & most).abs_diff(b >> at & most))).max().unwrap()
}

#[test]
fn only_the_half_size_sdr_edge_resolve_uses_a_tile() {
    let c = Constants { edges: EDGES, ..constants(key([32, 16], 28, false), None, true, 1.0) };
    assert!(tiled_resolve(c));
    assert!(!tiled_resolve(Constants { resolve: 0, ..c }));
    assert!(!tiled_resolve(Constants { hdr: 1, ..c }));
    assert!(!tiled_resolve(Constants { edges: 0.0, ..c }));
    assert!(!tiled_resolve(Constants { work: [32, 17], ..c }));
    assert!(!tiled_resolve(Constants { work: [31, 16], ..c }));
}

/// Every output pixel, including the last partial group. High-contrast diagonals cross both group and proxy boundaries.
#[test]
fn tiled_resolve_matches_the_original_at_silhouettes_and_partial_groups() {
    let Some(gpu) = Gpu::get() else { return };
    let plain = Bridge::with(&gpu.device, false, false).unwrap();
    let tile = Bridge::with(&gpu.device, true, false).unwrap();
    assert!(tile.tile.is_some());
    for size in [[70, 34], [1600, 900]] {
        let key = Key { size, ..key(size.map(|v| v / 2), 28, false) };
        let picture = filled(&gpu, size, PROXY, |x, y| {
            let edge = if (x + y * 3) % 37 < 19 { 0x101010 } else { 0xc0c0c0 };
            edge | ((x * 29 + y * 71) & 0x1f) << 8 | (x & 255) << 24
        });
        let given = filled(&gpu, key.work, PROXY, |x, y| (x * 7919 + y * 3571).wrapping_mul(0x7345_892f));
        let shown = written(&gpu.device, key.work, PROXY).unwrap();
        let out = [(); 2].map(|()| written(&gpu.device, size, PROXY).unwrap());
        let params = Constants { edges: EDGES, calm: CALM, keep: KEEPS, ..constants(key, None, true, 1.0) };
        // SAFETY: independent output textures and common read-only inputs, all kept until this list completes.
        gpu.run(|l| unsafe {
            encode(&plain, l, (&picture, PROXY), &shown, key, None);
            for (bridge, target) in [&plain, &tile].into_iter().zip(&out) {
                resolve(bridge, l, (&picture, PROXY), [&shown, &given], target, params);
            }
        });
        let [a, b] = out.each_ref().map(|texture| read(&gpu, texture, size));
        assert!(a.iter().zip(&b).all(|(x, y)| x >> 24 == y >> 24));
        let difference = apart(&a, &b, 8);
        let different = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        eprintln!("tiled resolve {size:?}: {different} pixels differ, max channel error {difference}/255");
        assert!(difference <= 1, "{size:?}: {difference} apart");
    }
    assert!(gpu.complaints().is_empty());
}

/// Isolated, synthetic resolve only. GPU timings are per pass in a batch on a direct queue, not in-game frame times.
/// Run with --ignored --nocapture --test-threads=1 and capture GPU telemetry against the Unix timestamps.
#[test]
#[ignore = "four 60-second GPU samples, run only on an idle test machine"]
fn bench_neural_resolve_abba() {
    const BATCH: u32 = 32; // each Bridge owns PASSES descriptors sets, all live until the test list completes
    const PERIOD: Duration = Duration::from_nanos(33_333_334);
    let gpu = Gpu::get().expect("a D3D12 device");
    let a = Bridge::with(&gpu.device, false, false).unwrap();
    let b = Bridge::with(&gpu.device, true, false).unwrap();
    assert!(b.tile.is_some());
    let key = Key { size: [1600, 900], ..key([800, 450], 28, false) };
    let params = Constants { edges: EDGES, calm: CALM, keep: KEEPS, ..constants(key, None, true, 1.0) };
    assert!(tiled_resolve(params));
    let picture = filled(&gpu, key.size, PROXY, |x, y| {
        let base = if (x + y * 3) % 61 < 19 { 0x181010 } else { 0x90a0c0 };
        0xff00_0000 | base | (x * 139 + y * 373).wrapping_mul(0x51a5_dd33) & 0x3f3f3f
    });
    let given = filled(&gpu, key.work, PROXY, |x, y| (x * 7919 + y * 3571).wrapping_mul(0x7345_892f));
    let [shown, out] = [key.work, key.size].map(|size| written(&gpu.device, size, PROXY).unwrap());
    // SAFETY: a single input prepared once and used unchanged by both variants.
    gpu.run(|list| unsafe { encode(&a, list, (&picture, PROXY), &shown, key, None) });
    let mut queries: Option<ID3D12QueryHeap> = None;
    let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 };
    let answers = committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_FLAG_NONE);
    let mut mapped = std::ptr::null_mut();
    // SAFETY: plain creations and a persistent mapping of the two timestamps.
    let rate = unsafe {
        gpu.device.CreateQueryHeap(&desc, &mut queries).unwrap();
        answers.Map(0, None, Some(&mut mapped)).unwrap();
        gpu.queue.GetTimestampFrequency().unwrap() as f64
    };
    let queries = queries.unwrap();
    let batch = |bridge: &Bridge| {
        let started = Instant::now();
        // SAFETY: same resources, distinct descriptor sets for each resolve, all live through the list fence.
        gpu.run(|list| unsafe {
            list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            for _ in 0..BATCH {
                resolve(bridge, list, (&picture, PROXY), [&shown, &given], &out, params);
            }
            list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &answers, 0);
        });
        // SAFETY: the test runner has waited for this list, and no other list uses the mapping.
        let [start, end] = unsafe { mapped.cast::<[u64; 2]>().read_volatile() };
        assert!(end > start);
        // No more than 30 batches per second, with at least as much time idle as spent recording and executing.
        let elapsed = started.elapsed();
        std::thread::sleep(elapsed.max(PERIOD.saturating_sub(elapsed)));
        (end - start) as f64 * 1e6 / rate / f64::from(BATCH)
    };
    for bridge in [&a, &b].into_iter().cycle().take(90) {
        batch(bridge);
    }
    let unix_ms = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    for (name, bridge) in [("A1", &a), ("B1", &b), ("B2", &b), ("A2", &a)] {
        eprintln!("resolve {name} start_ms={}", unix_ms());
        let start = Instant::now();
        let mut times = Vec::new();
        while start.elapsed() < Duration::from_secs(60) {
            times.push(batch(bridge));
        }
        times.sort_by(f64::total_cmp);
        let n = times.len();
        let mean = times.iter().sum::<f64>() / n as f64;
        let [p50, p95, p99, max] = [50, 95, 99, 100].map(|p| times[(n - 1) * p / 100]);
        eprintln!("resolve {name} end_ms={} batches={n} passes_per_batch={BATCH} us/pass mean={mean:.3} p50={p50:.3} p95={p95:.3} p99={p99:.3} max={max:.3}", unix_ms());
        assert!(gpu.complaints().is_empty());
    }
}

/// A model that changes nothing leaves the picture as it was, at every size and in HDR.
#[test]
fn a_model_that_changes_nothing_leaves_the_picture() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let eight = |x: u32, y: u32| (4 * x) | (8 * y) << 8 | (255 - 4 * x) << 16 | 0xff00_0000;
    let ten = |x: u32, y: u32| (12 * x) | (24 * y) << 10 | (700 - 11 * x) << 20 | 3 << 30;
    let kinds = [(28, 8, false, SIZE), (28, 8, false, [48, 24]), (28, 8, false, [32, 16]), (24, 10, true, SIZE), (24, 10, true, [32, 16])];
    for ((format, bits, hdr, work), colour) in kinds.into_iter().flat_map(|kind| [1.0, 0.5, 0.0].map(|colour| (kind, colour))) {
        let seen = seen_as(format, hdr).unwrap();
        let (key, white) = (key(work, format, hdr), hdr.then_some(200.0));
        let picture = filled(&gpu, SIZE, seen, |x, y| if bits == 8 { eight(x, y) } else { ten(x, y) });
        let [shown, out] = [(work, PROXY), (SIZE, seen)].map(|(size, format)| written(&gpu.device, size, format).unwrap());
        // SAFETY: an open list; all live until it has run.
        gpu.run(|l| unsafe {
            encode(&bridge, l, (&picture, seen), &shown, key, white);
            resolve(&bridge, l, (&picture, seen), [&shown, &shown], &out, constants(key, white, true, colour));
        });
        let (before, after) = (read(&gpu, &picture, SIZE), read(&gpu, &out, SIZE));
        assert!(apart(&before, &after, bits) <= 1, "format {format}, {work:?}, {colour} of the colour: {} apart", apart(&before, &after, bits));
        assert!(read(&gpu, &shown, work).iter().any(|&t| t & 0xff_ffff != 0), "nothing is shown to the model");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// What the model darkens is darker in the picture.
#[test]
fn the_model_s_change_is_laid_on_the_picture() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let key = key([32, 16], 28, false);
    let picture = filled(&gpu, SIZE, PROXY, |_, _| 0xff80_8080);
    let given = filled(&gpu, key.work, PROXY, |_, _| 0xff40_4040);
    let [shown, out] = [key.work, SIZE].map(|size| written(&gpu.device, size, PROXY).unwrap());
    // SAFETY: as above.
    gpu.run(|l| unsafe {
        encode(&bridge, l, (&picture, PROXY), &shown, key, None);
        resolve(&bridge, l, (&picture, PROXY), [&shown, &given], &out, constants(key, None, true, 1.0));
    });
    let want = vec![0xff40_4040; (SIZE[0] * SIZE[1]) as usize];
    assert!(apart(&read(&gpu, &out, SIZE), &want, 8) <= 1);
}

/// What the model makes lighter is held back, the more the lighter it is, and its colour with it; what it makes darker and what it leaves are not.
/// Changes of a hundredth or two fade. (Needs `neural.dxil` of this `neural.hlsl`.)
#[test]
fn shadows_keep_their_depth() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let light = |t: u32| [0, 8, 16].map(|at| ((t >> at & 255) as f32 / 255.0).powf(2.2)).iter().zip([0.2126, 0.7152, 0.0722]).map(|(c, w)| c * w).sum::<f32>();
    let laid = |was: u32, model: u32, [keep, calm]: [f32; 2]| {
        let [picture, given] = [was, model].map(|t| filled(&gpu, SIZE, PROXY, |_, _| t));
        let [shown, out] = [(); 2].map(|()| written(&gpu.device, SIZE, PROXY).unwrap());
        // SAFETY: as above.
        gpu.run(|l| unsafe {
            encode(&bridge, l, (&picture, PROXY), &shown, key(SIZE, 28, false), None);
            resolve(&bridge, l, (&picture, PROXY), [&shown, &given], &out, Constants { keep, calm, ..constants(key(SIZE, 28, false), None, true, 1.0) });
        });
        read(&gpu, &out, SIZE)[0]
    };
    let (shade, lighter, little, darker) = (0xff60_6060, 0xff90_9090, 0xff66_6666, 0xff40_4040);
    let (off, on) = ([0.0; 2], [1.25, 0.04]);
    assert!(apart(&[laid(shade, lighter, off)], &[lighter], 8) <= 1, "switched off it is as the model has it");
    let kept = laid(shade, lighter, on);
    let gain = light(kept) / light(shade);
    assert!(gain > 1.15 && gain < 1.3, "{gain} of {}", light(lighter) / light(shade));
    // A little light goes through nearly whole, and none is added where there was no change.
    let gain = [light(laid(shade, little, on)) / light(shade), light(little) / light(shade)];
    assert!(gain[0] > 1.0 + 0.55 * (gain[1] - 1.0) && gain[0] <= gain[1] + 0.01, "{gain:?}");
    for (was, model) in [(shade, shade), (shade, darker), (0xff00_0000, 0xff00_0000), (0xffff_ffff, 0xffff_ffff)] {
        assert!(apart(&[laid(was, model, on)], &[model], 8) <= 1, "{was:x} to {model:x}");
    }
    // A cloudy patch on white cloth nearly goes, darker or lighter.
    for (was, model) in [(0xffe0_e0e0, 0xffe2_e2e2), (0xffe0_e0e0, 0xffde_dede)] {
        assert!(apart(&[laid(was, model, off)], &[model], 8) <= 1 && apart(&[laid(was, model, on)], &[was], 8) <= 1, "{was:x} to {model:x}");
    }
    // The colour comes along, by as much as the light does.
    let [all, some] = [off, on].map(|how| [0, 8, 16].map(|at| (laid(shade, 0xff70_90b0, how) >> at & 255) as i32));
    assert!(some[0] > some[1] && some[1] > some[2] && some[0] - some[2] < all[0] - all[2], "{some:?} of {all:?}");
}

/// At half the size: what was done to the dark side of an edge does not lie on the bright side. (Needs `neural.dxil` of this `neural.hlsl`.)
#[test]
fn a_change_stays_on_its_side_of_an_edge() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let key = key([32, 16], 28, false);
    let (dark, bright, darker) = (0xff30_3030, 0xffd0_d0d0, 0xff18_1818);
    let picture = filled(&gpu, SIZE, PROXY, |x, _| if x < 32 { dark } else { bright });
    let given = filled(&gpu, key.work, PROXY, |x, _| if x < 16 { darker } else { bright });
    let [shown, out] = [key.work, SIZE].map(|size| written(&gpu.device, size, PROXY).unwrap());
    let [strict, even] = [EDGES, 0.0].map(|edges| {
        // SAFETY: as above.
        gpu.run(|l| unsafe {
            encode(&bridge, l, (&picture, PROXY), &shown, key, None);
            resolve(&bridge, l, (&picture, PROXY), [&shown, &given], &out, Constants { edges, ..constants(key, None, true, 1.0) });
        });
        let row = read(&gpu, &out, SIZE);
        [row[31], row[32]]
    });
    assert!(apart(&strict, &[darker, bright], 8) <= 2, "{strict:x?}");
    assert!(apart(&[even[1]], &[bright], 8) > 3, "drawn evenly it does lie there: {even:x?}");
}

/// At three quarters: lines two pixels apart look alike in every column the model sees, and its own fine lines come back nearer to what it gave.
#[test]
fn three_quarters_of_the_size_has_no_pattern_of_its_own() {
    let Some(gpu) = Gpu::get() else { return };
    let [usual, fine] = [false, true].map(|fine| Bridge::with(&gpu.device, false, fine).expect("our passes"));
    assert!(fine.fine.is_some());
    let key = key([48, 24], 28, false);
    let green = |t: u32| (t >> 8 & 255) as f32;
    // How unlike each other the three columns are that lie differently over the picture, in how sharp they are.
    let grain = filled(&gpu, SIZE, PROXY, |x, y| 0xff00_0000 | (96 + ((x * 7919 + y * 3571).wrapping_mul(0x7345_892f) >> 24) % 64) * 0x0001_0101);
    let uneven = |bridge: &Bridge| {
        let shown = written(&gpu.device, key.work, PROXY).unwrap();
        // SAFETY: as above.
        gpu.run(|l| unsafe { encode(bridge, l, (&grain, PROXY), &shown, key, None) });
        let t = read(&gpu, &shown, key.work);
        let mut sharp = [0.0f32; 3];
        for y in 1..23usize {
            for x in 3..45usize {
                sharp[x % 3] += (2.0 * green(t[y * 48 + x]) - green(t[y * 48 + x - 1]) - green(t[y * 48 + x + 1])).abs();
            }
        }
        (sharp.iter().copied().fold(0.0, f32::max) - sharp.iter().copied().fold(f32::MAX, f32::min)) / sharp.iter().sum::<f32>() * 3.0
    };
    let [was, now] = [&usual, &fine].map(uneven);
    eprintln!("columns apart: {was:.3} before, {now:.3} now");
    assert!(now < 0.6 * was, "{now} of {was}");
    // A wave the model laid on an even picture, and what of it is in the picture.
    let even = filled(&gpu, SIZE, PROXY, |_, _| 0xff80_8080);
    let wave = |at: f32| 128.0 - 40.0 - 40.0 * (at * std::f32::consts::TAU / 3.2).cos();
    let given = filled(&gpu, key.work, PROXY, |x, _| 0xff00_0000 | wave(x as f32 + 0.5).round() as u32 * 0x0001_0101);
    let off = |bridge: &Bridge| {
        let [shown, out] = [key.work, SIZE].map(|size| written(&gpu.device, size, PROXY).unwrap());
        // SAFETY: as above.
        gpu.run(|l| unsafe {
            encode(bridge, l, (&even, PROXY), &shown, key, None);
            resolve(bridge, l, (&even, PROXY), [&shown, &given], &out, Constants { edges: EDGES, ..constants(key, None, true, 1.0) });
        });
        let t = read(&gpu, &out, SIZE);
        (4..60usize).map(|x| (green(t[10 * 64 + x]) - wave((x as f32 + 0.5) * 0.75)).abs()).sum::<f32>() / 56.0
    };
    let [was, now] = [&usual, &fine].map(off);
    eprintln!("off the model's own: {was:.2} before, {now:.2} now");
    assert!(now < 0.85 * was, "{now} of {was}");
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// The same at three quarters as [`a_change_stays_on_its_side_of_an_edge`] at half, for every place an edge can have between the model's pixels.
#[test]
fn a_change_stays_on_its_side_at_three_quarters() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::with(&gpu.device, false, true).expect("our passes");
    let key = key([48, 24], 28, false);
    let (dark, bright, darker) = (0xff30_3030, 0xffd0_d0d0, 0xff18_1818);
    for edge in 28..36u32 {
        let picture = filled(&gpu, SIZE, PROXY, |x, _| if x < edge { dark } else { bright });
        let given = filled(&gpu, key.work, PROXY, |x, _| if (x as f32 + 0.5) / 0.75 < edge as f32 { darker } else { bright });
        let [shown, out] = [key.work, SIZE].map(|size| written(&gpu.device, size, PROXY).unwrap());
        // SAFETY: as above.
        gpu.run(|l| unsafe {
            encode(&bridge, l, (&picture, PROXY), &shown, key, None);
            resolve(&bridge, l, (&picture, PROXY), [&shown, &given], &out, Constants { edges: EDGES, ..constants(key, None, true, 1.0) });
        });
        let row = &read(&gpu, &out, SIZE)[10 * 64..11 * 64];
        for (x, &t) in row.iter().enumerate() {
            let want = if (x as u32) < edge { darker } else { bright };
            let near = (x as u32).abs_diff(edge) < 2;
            assert!(apart(&[t], &[want], 8) <= if near { 24 } else { 3 }, "edge {edge}, column {x}: {t:x}");
        }
    }
}

/// At a quarter of the size the model is shown all of the picture's pixels, not four of sixteen. (Needs `neural.dxil` of this `neural.hlsl`.)
#[test]
fn thin_things_are_shown_to_the_model_at_any_size() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let key = key([16, 8], 28, false);
    let shown = written(&gpu.device, key.work, PROXY).unwrap();
    for at in 0..4 {
        let picture = filled(&gpu, SIZE, PROXY, |x, _| if x % 4 == at { 0xffff_ffff } else { 0xff00_0000 });
        // SAFETY: as above.
        gpu.run(|l| unsafe { encode(&bridge, l, (&picture, PROXY), &shown, key, None) });
        // (A quarter of the light, as it is shown.)
        assert!(apart(&read(&gpu, &shown, key.work), &[0xff89_8989; 16 * 8], 8) <= 1, "a line at {at} of 4");
    }
}

#[test]
fn how_strictly_edges_are_kept_is_read_from_the_switch() {
    assert_eq!([None, Some("1"), Some("on"), Some("")].map(strictly), [EDGES; 4]);
    assert_eq!([Some("0"), Some("off"), Some("16"), Some("-5")].map(strictly), [0.0, 0.0, 16.0, 0.0]);
}

#[test]
fn how_much_lighter_it_may_get_is_read_from_the_switch() {
    assert_eq!([None, Some("1"), Some("on"), Some(""), Some("nan")].map(kept), [KEEPS; 5]);
    assert_eq!([Some("0"), Some(" off "), Some("1.5"), Some("100")].map(kept), [0.0, 0.0, 1.5, 16.0]);
    assert_eq!([None, Some("on"), Some("0"), Some("OFF"), Some("0.1"), Some("-3")].map(calm), [CALM, CALM, 0.0, 0.0, 0.1, 0.0]);
}

#[test]
fn each_time_it_goes_again_it_waits_longer() {
    let room = 12u64 << 30;
    let (good, full) = (Some([room / 2, room]), Some([room + FAR_OVER + 1, room]));
    let mut r = Room::NEW;
    let waited: Vec<_> = (0..7)
        .map(|_| {
            assert!(r.lacks(true, full, 0, false));
            (1..).find(|_| !r.lacks(false, good, 0, true)).unwrap()
        })
        .collect();
    assert_eq!(waited, [1, 1, 2, 4, 8, 8, 8].map(|n| n * SLOW_FRAMES));
    // It held for long enough: from the start again.
    assert!((0..=JUST).all(|_| !r.lacks(true, good, 0, true)) && r.lacks(true, full, 0, false));
    assert_eq!((1..).find(|_| !r.lacks(false, good, 0, true)), Some(SLOW_FRAMES));
}

#[test]
fn what_the_model_took_counts_for_the_same_size_alone() {
    let (made, other) = (key([32, 16], 28, false), key(SIZE, 28, false));
    let mut took = Took { at: None, bytes: 0 };
    assert_eq!(took.of(&made), 0);
    took.seen(&made, Some([1 << 30, 12 << 30]), Some([(1 << 30) + needs(&made) + (230 << 20), 12 << 30]));
    assert_eq!((took.of(&made), took.of(&other)), (230 << 20, 0));
    // Without figures it stays; what somebody else took at the same time does not count without end.
    took.seen(&other, None, Some([0, 1]));
    assert_eq!(took.of(&made), 230 << 20);
    took.seen(&made, Some([0, 12 << 30]), Some([5 << 30, 12 << 30]));
    assert_eq!(took.of(&made), Took::MOST);
}

/// Of an answer that is brighter and of another colour, only the light is taken where the colours are to stay.
#[test]
fn the_picture_keeps_its_colours_if_they_are_to_stay() {
    let Some(gpu) = Gpu::get() else { return };
    let bridge = Bridge::new(&gpu.device).expect("our passes");
    let linear = |t: u32| [0, 8, 16].map(|at| ((t >> at & 255) as f32 / 255.0).powf(2.2));
    let light = |c: [f32; 3]| c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
    let (was, model) = (0xff40_5060, 0xff30_60b0);
    let [picture, given] = [was, model].map(|t| filled(&gpu, SIZE, PROXY, |_, _| t));
    let [shown, out] = [(); 2].map(|()| written(&gpu.device, SIZE, PROXY).unwrap());
    let laid = |colour| {
        // SAFETY: as above.
        gpu.run(|l| unsafe {
            encode(&bridge, l, (&picture, PROXY), &shown, key(SIZE, 28, false), None);
            // (As bright as the model has it: how much of that is held back is another matter.)
            resolve(&bridge, l, (&picture, PROXY), [&shown, &given], &out, Constants { keep: 0.0, calm: 0.0, ..constants(key(SIZE, 28, false), None, true, colour) });
        });
        read(&gpu, &out, SIZE)[0]
    };
    assert!(apart(&[laid(1.0)], &[model], 8) <= 1);
    let (kept, before, asked) = (linear(laid(0.0)), linear(was), linear(model));
    assert!((light(kept) / light(asked) - 1.0).abs() < 0.04, "{kept:?} is not as bright as {asked:?}");
    for i in 0..3 {
        let (now, then) = (kept[i] / light(kept), before[i] / light(before));
        assert!((now / then - 1.0).abs() < 0.06, "colour {i}: {now} was {then}");
    }
    let half = linear(laid(0.5));
    assert!(half[0] > kept[0] && half[0] < asked[0], "{half:?}");
}

/// The library itself, from where a player's would be found.
#[test]
#[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
fn the_library_works_on_a_picture() {
    let gpu = Gpu::get().expect("a card");
    let folders = folders();
    println!("NGX: {folders:?}, {:?}", super::super::dlss::prepare(&gpu.device, &folders));
    let &(ngx, able) = CORE.get().expect("the driver's part");
    let size = [1280, 720];
    // (Darner's file, past NGX: its whole path.)
    let direct = std::env::var_os("TEQUILA_NR_DIRECT").map(|file| neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself"));
    let mut feature = Err(String::new());
    gpu.run(|l| feature = Feature::new(ngx, direct, l, size));
    let feature = feature.map_err(|said| why_not(able, ngx, &said)).expect("the model");
    let [picture, out] = [(); 2].map(|()| written(&gpu.device, size, PROXY).unwrap());
    let depth = written(&gpu.device, size, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, size, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: size, vectors_size: size, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said, eye: None };
    let mut done = Err(String::new());
    // SAFETY: an open list; all live until it has run.
    gpu.run(|l| unsafe {
        turn(l, &[&out], Lie::Home, Lie::Written);
        done = feature.evaluate(l, &picture, &out, size, &inputs, true);
        turn(l, &[&out], Lie::Written, Lie::Home);
    });
    done.expect("a picture");
}

/// What more passes take of the card, and that each goes on from the one before. `TEQUILA_NR_DIRECT`: Darner's file; `TEQUILA_NR_PASSES` (10).
#[test]
#[ignore = "needs a card and a driver that have it, and the file"]
fn several_passes_work_on_one_picture() {
    let gpu = Gpu::get().expect("a card");
    println!("NGX: {:?}", super::super::dlss::prepare(&gpu.device, &folders()));
    let &(ngx, able) = CORE.get().expect("the driver's part");
    let direct = std::env::var_os("TEQUILA_NR_DIRECT").map(|file| neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself"));
    let most = std::env::var("TEQUILA_NR_PASSES").ok().and_then(|n| n.parse().ok()).unwrap_or(MOST_PASSES as usize);
    let size = [2560, 1440];
    let picture = filled(&gpu, size, PROXY, |x, y| (x * 5 & 255) | (y * 3 & 255) << 8 | ((x / 64 + y / 64) % 2 * 200) << 16 | 0xff00_0000);
    let [last, aside] = [(); 2].map(|()| written(&gpu.device, size, PROXY).unwrap());
    let depth = written(&gpu.device, size, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, size, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: size, vectors_size: size, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said, eye: None };
    let mut features = Vec::new();
    let mut before = read(&gpu, &picture, size);
    for of in 1..=most {
        let mut feature = Err(String::new());
        gpu.run(|l| feature = Feature::new(ngx, direct, l, size));
        match feature {
            Ok(feature) => features.push(feature),
            Err(said) => {
                println!("no pass {of}: {}", why_not(able, ngx, &said));
                break;
            }
        }
        let mut time = Duration::ZERO;
        for n in 0..12 {
            let mut done = Err(String::new());
            let begun = Instant::now();
            // SAFETY: an open list; all live until it has run.
            gpu.run(|l| done = unsafe { passes(&features, l, &picture, [&last, &aside], size, &inputs, n == 0) });
            done.expect("a picture");
            if n >= 2 {
                time += begun.elapsed() / 10;
            }
        }
        let after = read(&gpu, &last, size);
        println!("{of} passes: {:.1} ms; the last changed the one before by up to {}", time.as_secs_f64() * 1e3, apart(&before, &after, 8));
        assert!(after.iter().any(|&t| t & 0xff_ffff != 0), "the picture is black");
        before = after;
    }
    assert!(features.len() > 1);
    // SAFETY: a plain question.
    unsafe { gpu.device.GetDeviceRemovedReason() }.expect("the device");
}

/// Each value of the menus' rows for the model is taken, and what it does to a picture; for F1's styles and presets it is only said.
/// `TEQUILA_NR_DIRECT`: Darner's file.
#[test]
#[ignore = "needs a card and a driver that have it, and the file"]
fn every_level_of_the_menu_is_taken() {
    let gpu = Gpu::get().expect("a card");
    println!("NGX: {:?}", super::super::dlss::prepare(&gpu.device, &folders()));
    let &(ngx, able) = CORE.get().expect("the driver's part");
    let direct = std::env::var_os("TEQUILA_NR_DIRECT").map(|file| neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself"));
    let size = [1280, 720];
    // Soft shapes in the color of skin, with a grain, light on one side.
    let picture = filled(&gpu, size, PROXY, |x, y| {
        let grain = (x.wrapping_mul(73) ^ y.wrapping_mul(151)).wrapping_mul(2_654_435_761) >> 28;
        let light = 40 + x * 150 / 1280 + if (x / 160 + y / 120) % 2 == 0 { 40 } else { 0 } + grain;
        light | (light * 3 / 4) << 8 | (light * 3 / 5) << 16 | 0xff00_0000
    });
    let out = written(&gpu.device, size, PROXY).unwrap();
    let depth = written(&gpu.device, size, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, size, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: size, vectors_size: size, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said, eye: None };
    let make = || {
        let mut feature = Err(String::new());
        gpu.run(|l| feature = Feature::new(ngx, direct, l, size));
        feature.map_err(|said| why_not(able, ngx, &said))
    };
    let works = |feature: &Feature| {
        for _ in 0..3 {
            let mut done = Err(String::new());
            // SAFETY: an open list; all live until it has run.
            gpu.run(|l| unsafe {
                turn(l, &[&out], Lie::Home, Lie::Written);
                done = feature.evaluate(l, &picture, &out, size, &inputs, true);
                turn(l, &[&out], Lie::Written, Lie::Home);
            });
            done?;
        }
        Ok::<_, String>(read(&gpu, &out, size))
    };
    // The mean difference of a color, of 255.
    let far = |a: &[u32], b: &[u32]| {
        let of = |a: u32, b: u32| [0, 8, 16].map(|at| (a >> at & 255).abs_diff(b >> at & 255)).iter().sum::<u32>();
        a.iter().zip(b).map(|(&a, &b)| u64::from(of(a, b))).sum::<u64>() as f64 / (a.len() * 3) as f64
    };
    configure(DEFAULTS);
    let of_levels = [NrLevel::Intensity, NrLevel::Structure, NrLevel::Tone, NrLevel::Skin];
    of_levels.iter().for_each(|&of| ask_level(of, None));
    let feature = make().expect("the model");
    let (plain, usual) = (read(&gpu, &picture, size), works(&feature).expect("a picture"));
    println!("as it was: {:.2} from the picture; the same again: {:.2}", far(&plain, &usual), far(&usual, &works(&feature).unwrap()));
    for of in of_levels {
        let row = larp_game::settings::SETTINGS.iter().find(|s| s.target == larp_game::settings::Target::NrLevel(of)).unwrap();
        let mut told = Vec::new();
        for choice in row.choices {
            ask_level(of, Some(choice.value as f32));
            let now = works(&feature).unwrap_or_else(|e| panic!("{} = {}: {e}", row.key, choice.text));
            assert!(now.iter().any(|&t| t & 0xff_ffff != 0), "{} = {}: black", row.key, choice.text);
            told.push(format!("{} {:.2}/{:.2}", choice.text, far(&plain, &now), far(&usual, &now)));
        }
        ask_level(of, None);
        println!("{} (from the picture / from as it was): {}", row.key, told.join(", "));
    }
    assert!(far(&usual, &works(&feature).unwrap()) < 0.5, "back to as it was");
    drop(feature);
    for n in 0..4 {
        for (what, options) in [("style", Options { style: n, ..DEFAULTS }), ("preset", Options { preset: n, ..DEFAULTS })] {
            configure(options);
            match make().and_then(|feature| works(&feature)) {
                Ok(now) => println!("{what} {n}: {:.2} from as it was", far(&usual, &now)),
                Err(said) => println!("{what} {n}: refused, {said}"),
            }
        }
    }
    configure(DEFAULTS);
    // SAFETY: a plain question.
    unsafe { gpu.device.GetDeviceRemovedReason() }.expect("the device");
}

/// Darner's file called past NGX, picture after picture for `TEQUILA_NR_SECONDS` (120): without Streamline Darner's own renderer lost the card's device
/// with it within half a minute. `TEQUILA_NR_DIRECT`: the file.
#[test]
#[ignore = "needs a card that has it, Tequila's file, and minutes of the card"]
fn darner_s_file_holds_for_a_while() {
    let gpu = Gpu::get().expect("a card");
    println!("NGX: {:?}", super::super::dlss::prepare(&gpu.device, &folders()));
    let &(ngx, _) = CORE.get().expect("the driver's part");
    let file = std::env::var_os("TEQUILA_NR_DIRECT").expect("the file");
    let direct = neural_direct::get(&gpu.device, Some(file.into())).expect("the library itself");
    let of = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (size, work, seconds) = ([2560u32, 1440], of("TEQUILA_NR_WORK", 1440) as u32, of("TEQUILA_NR_SECONDS", 120));
    let work = [work * 16 / 9, work];
    let mut feature = Err(String::new());
    gpu.run(|l| feature = Feature::new(ngx, Some(direct), l, work));
    let feature = feature.expect("the model");
    println!("made at {work:?} for {size:?}");
    let pictures: Vec<_> = (0..6u32)
        .map(|n| filled(&gpu, work, PROXY, |x, y| ((x + 24 * n) * 5 & 255) | ((y * 3 + 11 * n) & 255) << 8 | (((x + 24 * n) / 64 + y / 64) % 2 * 200) << 16 | 0xff00_0000))
        .collect();
    let out = written(&gpu.device, work, PROXY).unwrap();
    let depth = written(&gpu.device, work, DXGI_FORMAT_R32_FLOAT).unwrap();
    let vectors = written(&gpu.device, work, DXGI_FORMAT_R16G16_FLOAT).unwrap();
    let said = Said { render: work, vectors_size: work, vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: true, planes: [0.1, 1000.0], fov: 1.0, inverted: true, vectors_jittered: false };
    let mut inputs = Inputs { copies: Arc::new(Copies { depth, vectors, of: Default::default() }), said, eye: None };
    let mut shown = std::env::var_os("TEQUILA_NR_WINDOW").map(|_| Shown::new(&gpu, work));
    let begun = Instant::now();
    let mut n = 0;
    while begun.elapsed().as_secs() < seconds {
        let mut done = Err(String::new());
        let mut record = |l: &ID3D12GraphicsCommandList7| unsafe {
            turn(l, &[&out], Lie::Home, Lie::Written);
            done = feature.evaluate(l, &pictures[n % pictures.len()], &out, work, &inputs, n == 0);
            turn(l, &[&out], Lie::Written, Lie::Home);
        };
        match &mut shown {
            Some(shown) => shown.picture(&gpu, &out, record),
            // (An open list; all live until it has run.)
            None => gpu.run(&mut record),
        }
        done.unwrap_or_else(|e| panic!("picture {n}, after {:?}: {e}", begun.elapsed()));
        // SAFETY: a plain question.
        unsafe { gpu.device.GetDeviceRemovedReason() }.unwrap_or_else(|e| panic!("the device is lost at picture {n}, after {:?}: {e}", begun.elapsed()));
        inputs.said.reset = false;
        n += 1;
    }
    if let Some(shown) = &mut shown {
        shown.end();
    }
    let (before, after) = (read(&gpu, &pictures[(n - 1) % pictures.len()], work), read(&gpu, &out, work));
    println!("{n} pictures in {:?}; the last is changed by up to {} of 255", begun.elapsed(), apart(&before, &after, 8));
    assert!(after.iter().any(|&t| t & 0xff_ffff != 0), "the picture is black");
}

/// A window that shows each picture, with three on their way at once, as the game's has them.
struct Shown {
    swap: IDXGISwapChain3,
    fence: ID3D12Fence,
    frames: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList7, u64)>,
    n: u64,
}

impl Shown {
    fn new(gpu: &Gpu, [width, height]: [u32; 2]) -> Shown {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE};
        use windows::Win32::Graphics::Dxgi::*;
        // SAFETY: plain creations, for a window of ours.
        unsafe {
            let class = windows::core::w!("STATIC");
            let window = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class, class, WS_POPUP | WS_VISIBLE, 40, 40, 640, 360, None, None, None, None).expect("a window");
            let factory: IDXGIFactory5 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("DXGI");
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: PROXY,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 3,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32,
                ..Default::default()
            };
            let swap = factory.CreateSwapChainForHwnd(&gpu.queue, window, &desc, None, None).expect("its buffers").cast().expect("its buffers");
            let frame = |_| {
                let of: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
                let list: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &of, None).expect("a list");
                list.Close().expect("a list closes");
                (of, list, 0)
            };
            Shown { swap, fence: gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence"), frames: (0..3).map(frame).collect(), n: 0 }
        }
    }

    fn picture(&mut self, gpu: &Gpu, out: &ID3D12Resource, record: impl FnOnce(&ID3D12GraphicsCommandList7)) {
        use windows::Win32::Graphics::Dxgi::DXGI_PRESENT_ALLOW_TEARING;
        let at = (self.n % 3) as usize;
        self.n += 1;
        let (of, list, last) = &mut self.frames[at];
        // SAFETY: the list has run before it is written anew; the window's buffer goes back to how a present wants it.
        unsafe {
            self.fence.SetEventOnCompletion(*last, Default::default()).expect("a wait");
            of.Reset().expect("the allocator");
            list.Reset(&*of, None).expect("the list");
            record(list);
            let buffer: ID3D12Resource = self.swap.GetBuffer(self.swap.GetCurrentBackBufferIndex()).expect("a buffer");
            let change = |before, after| {
                let change = D3D12_RESOURCE_TRANSITION_BARRIER { pResource: std::mem::transmute_copy(&buffer), Subresource: 0, StateBefore: before, StateAfter: after };
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, Anonymous: D3D12_RESOURCE_BARRIER_0 { Transition: std::mem::ManuallyDrop::new(change) }, ..Default::default() }]);
            };
            change(D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST);
            let whole = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(r), Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 } };
            list.CopyTextureRegion(&whole(&buffer), 0, 0, 0, &whole(out), None);
            change(D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT);
            list.Close().expect("the list closes");
            gpu.queue.ExecuteCommandLists(&[Some(list.cast().expect("a list"))]);
            self.swap.Present(0, DXGI_PRESENT_ALLOW_TEARING).ok().expect("a present");
            gpu.queue.Signal(&self.fence, self.n).expect("a signal");
            *last = self.n;
        }
    }

    fn end(&mut self) {
        // SAFETY: a plain wait.
        unsafe { self.fence.SetEventOnCompletion(self.n, Default::default()) }.expect("a wait");
    }
}
