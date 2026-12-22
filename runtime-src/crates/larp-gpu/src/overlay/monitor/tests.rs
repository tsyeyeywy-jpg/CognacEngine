//! The panel drawn by its own shader on the system's software adapter and
//! read back, as a present draws it: without the game.

use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

use super::*;
use snapshot::tests::of_the_picture;

struct Bench {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    pass: shader::Pass,
    ring: Arc<shader::Ring>,
    at: u64,
}

fn buffer(device: &ID3D12Device, size: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> (ID3D12Resource, *mut u8) {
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
    let mut made: Option<ID3D12Resource> = None;
    let mut at = std::ptr::null_mut();
    // SAFETY: plain creation, and a mapping that stays.
    unsafe {
        let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).unwrap();
        let made = made.unwrap();
        made.Map(0, None, Some(&mut at)).unwrap();
        (made, at.cast())
    }
}

impl Bench {
    fn new() -> Bench {
        // SAFETY: plain creation.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
            Bench::on(factory.EnumWarpAdapter().unwrap())
        }
    }

    fn on(adapter: IDXGIAdapter) -> Bench {
        // SAFETY: plain creation of a device and what it takes to use it.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
            let device = device.unwrap();
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            list.Close().unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let pass = shader::Pass::new(&device).unwrap();
            let ring = Arc::new(shader::Ring::new(buffer(&device, shader::RING_BYTES as u64, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ)));
            Bench { device, queue, allocator, list, fence, pass, ring, at: 0 }
        }
    }

    /// A panel over a flat picture of `behind`: the output's RGBA.
    fn draw(&mut self, show: &mut Show, pic: &Picture, behind: [f32; 4]) -> Vec<u8> {
        let (w, h) = pic.output;
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        assert!(self.pass.ready(&self.device, format));
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(w),
            Height: h,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let pitch = (w * 4).next_multiple_of(256);
        // SAFETY: plain use of a device of this test's own, waited for.
        unsafe {
            let mut target: Option<ID3D12Resource> = None;
            let own = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            self.device
                .CreateCommittedResource(&own, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target)
                .unwrap();
            let target = target.unwrap();
            let heap: ID3D12DescriptorHeap = self
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() })
                .unwrap();
            let rtv = heap.GetCPUDescriptorHandleForHeapStart();
            self.device.CreateRenderTargetView(&target, None, rtv);
            let (back, bytes) = buffer(&self.device, u64::from(pitch) * u64::from(h), D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            self.allocator.Reset().unwrap();
            self.list.Reset(&self.allocator, None).unwrap();
            self.list.ClearRenderTargetView(rtv, &behind, None);
            let (set, area, points) = show.set(pic, format);
            let (text, _) = pic.surface.on_card(&self.list);
            assert!(self.pass.draw(&self.list, rtv, format, (w, h), area, &self.ring, &set, &show.points[..points], text));
            self.list.ResourceBarrier(&[crate::host::transition(&target, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            let mut to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::ManuallyDrop::new(Some(back.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: w, Height: h, Depth: 1, RowPitch: pitch },
                    },
                },
            };
            let mut from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::ManuallyDrop::new(Some(target.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            self.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            std::mem::ManuallyDrop::drop(&mut to.pResource);
            std::mem::ManuallyDrop::drop(&mut from.pResource);
            self.list.Close().unwrap();
            self.queue.ExecuteCommandLists(&[Some(self.list.cast().unwrap())]);
            self.at += 1;
            self.queue.Signal(&self.fence, self.at).unwrap();
            while self.fence.GetCompletedValue() < self.at {
                std::thread::sleep(Duration::from_millis(1));
            }
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                out.extend_from_slice(std::slice::from_raw_parts(bytes.add(y * pitch as usize), w as usize * 4));
            }
            out
        }
    }

    fn surface(&self, px: &[u8]) -> Arc<Surface> {
        let size = px.len() as u64;
        let upload = buffer(&self.device, size, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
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
        let own = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut card = None;
        // SAFETY: plain creation.
        unsafe { self.device.CreateCommittedResource(&own, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut card).unwrap() };
        let surface = Arc::new(Surface::new(upload, px.len(), card));
        surface.fill(px);
        surface
    }

    fn picture(&self, letters: &mut text::Letters, config: &Config, output: (u32, u32), snap: &snapshot::Snapshot, editing: bool) -> Picture {
        let look = Look { config, output, dpi: 0.0, squeeze: 1.0, editing, scroll: 0 };
        let scene = layout::scene(letters, &look, snap);
        let canvas = scene.paint(letters, 1.0);
        let surface = self.surface(&canvas.px);
        Picture { scene, config: config.clone(), editing, output, surface }
    }
}

/// Frame times much as the picture's own line has them.
fn line() -> Vec<u32> {
    let mut seed = 7u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16 & 0x7FFF) as f32 / 32_767.0
    };
    (0..190)
        .map(|i| {
            let wave = 57.0 + 4.5 * (i as f32 * 0.55).sin() + 9.0 * next();
            let peak = match i {
                23 | 87 | 131 => 26.0,
                44 | 109 | 160 => 15.0,
                _ => 0.0,
            };
            ((wave + peak) * 1000.0) as u32
        })
        .collect()
}

fn opened(pic: &Picture) -> Show {
    let mut show = Show::new();
    if let Some(g) = pic.scene.graph {
        show.graph.shape((g[2] - g[0]).round() as usize, pic.config.seconds);
    }
    for us in line() {
        show.graph.add(us);
    }
    for _ in 0..80 {
        show.graph.aim(58.2, 69.2, 0.1);
    }
    show.open = 1.0;
    for (shown, bar) in show.bars.iter_mut().zip(&pic.scene.bars) {
        *shown = bar.fill;
    }
    show
}

fn save(name: &str, size: (u32, u32), pixels: &[u8]) {
    let Some(folder) = std::env::var_os("COGNAC_F9_PICTURES") else { return };
    // (A plain PAM: the header, then the pixels.)
    let mut out = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", size.0, size.1).into_bytes();
    out.extend(pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], 255]));
    std::fs::write(std::path::Path::new(&folder).join(format!("{name}.pam")), out).unwrap();
}

fn at(pixels: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = (y * w + x) as usize * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2]]
}

/// What each form costs the card and the CPU, on the first adapter, over a
/// 1440p target; both without the game.
#[test]
#[ignore = "requires a D3D12 card; timing: run alone in release with --nocapture"]
fn what_each_form_costs_on_this_card() {
    const LISTS: usize = 200;
    // SAFETY: plain creation.
    let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap() };
    // SAFETY: as above.
    let mut b = Bench::on(unsafe { factory.EnumAdapters(0).unwrap() });
    let mut letters = text::Letters::new().expect("the fonts");
    let mut snap = of_the_picture();
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let output = (2560, 1440);
    assert!(b.pass.ready(&b.device, format));
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(output.0),
        Height: output.1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    // SAFETY: plain use of a device of this test's own, waited for.
    unsafe {
        let own = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut target: Option<ID3D12Resource> = None;
        b.device.CreateCommittedResource(&own, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target).unwrap();
        let target = target.unwrap();
        let heap: ID3D12DescriptorHeap = b
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() })
            .unwrap();
        let rtv = heap.GetCPUDescriptorHandleForHeapStart();
        b.device.CreateRenderTargetView(&target, None, rtv);
        let mut times: Option<ID3D12QueryHeap> = None;
        b.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut times).unwrap();
        let times = times.unwrap();
        let (back, stamps) = buffer(&b.device, 16, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        let hz = b.queue.GetTimestampFrequency().unwrap() as f64;
        for mode in Mode::ALL {
            if mode == Mode::Advanced {
                snap.details = details();
            }
            let config = Config { mode, ..Config::default() };
            let began = Instant::now();
            let pic = b.picture(&mut letters, &config, output, &snap, false);
            let painted = began.elapsed();
            let mut show = opened(&pic);
            let (mut card, mut cpu, mut fresh) = (Vec::new(), Vec::new(), Vec::new());
            // One draw a list, as a present has it; every tenth with the
            // text new, four of them a second in the game.
            for i in 0..LISTS {
                if i % 10 == 0 {
                    pic.surface.due.store(pic.surface.room, Release);
                }
                b.allocator.Reset().unwrap();
                b.list.Reset(&b.allocator, None).unwrap();
                b.list.ClearRenderTargetView(rtv, &[0.2, 0.3, 0.4, 1.0], None);
                b.list.EndQuery(&times, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                let began = Instant::now();
                let (set, area, points) = show.set(&pic, format);
                let (text, copied) = pic.surface.on_card(&b.list);
                assert!(b.pass.draw(&b.list, rtv, format, output, area, &b.ring, &set, &show.points[..points], text));
                cpu.push(began.elapsed().as_secs_f64() * 1e6);
                b.list.EndQuery(&times, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                b.list.ResolveQueryData(&times, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
                b.list.Close().unwrap();
                b.queue.ExecuteCommandLists(&[Some(b.list.cast().unwrap())]);
                b.at += 1;
                b.queue.Signal(&b.fence, b.at).unwrap();
                while b.fence.GetCompletedValue() < b.at {
                    std::thread::yield_now();
                }
                let t = std::slice::from_raw_parts(stamps.cast::<u64>(), 2);
                (if copied { &mut fresh } else { &mut card }).push((t[1] - t[0]) as f64 / hz * 1e6);
            }
            let len = card.len();
            card.sort_by(f64::total_cmp);
            fresh.sort_by(f64::total_cmp);
            cpu.sort_by(f64::total_cmp);
            println!(
                "{mode:?}: card {:.1} us a frame (median; p95 {:.1}), {:.1} us with new text, recording {:.1} us, the text painted in {} us off the frame, {} KiB",
                card[len / 2],
                card[len * 95 / 100],
                fresh[fresh.len() / 2],
                cpu[LISTS / 2],
                painted.as_micros(),
                pic.surface.room >> 10,
            );
        }
    }
}

#[test]
fn every_mode_draws_inside_its_panel_and_leaves_the_rest() {
    let mut bench = Bench::new();
    let mut letters = text::Letters::new().expect("the fonts");
    let mut snap = of_the_picture();
    let behind = [0.25, 0.5, 0.75, 1.0];
    let clear = [64u8, 128, 191];
    for mode in Mode::ALL {
        for (output, corner) in [((2560, 1440), Corner::TopLeft), ((1280, 720), Corner::BottomRight), ((3840, 2160), Corner::Custom)] {
            if mode == Mode::Advanced {
                snap.details = details();
            }
            let config = Config { mode, corner, at: (0.5, 0.5), ..Config::default() };
            let pic = bench.picture(&mut letters, &config, output, &snap, false);
            let mut show = opened(&pic);
            let out = bench.draw(&mut show, &pic, behind);
            let g = show.ground;
            assert!(g[0] >= 0.0 && g[1] >= 0.0 && g[2] <= output.0 as f32 && g[3] <= output.1 as f32, "{mode:?} {output:?} {g:?}");
            let mut lit = 0;
            for y in 0..output.1 {
                for x in 0..output.0 {
                    let inside = (x as f32) >= g[0] - 1.0 && (x as f32) < g[2] + 1.0 && (y as f32) >= g[1] - 1.0 && (y as f32) < g[3] + 1.0;
                    let c = at(&out, output.0, x, y);
                    if inside {
                        lit += u32::from(c.iter().any(|&v| v > 235));
                    } else if c.iter().zip(clear).any(|(a, b)| a.abs_diff(b) > 1) {
                        panic!("{mode:?} {output:?}: {x},{y} outside {g:?} is {c:?}");
                    }
                }
            }
            assert!(lit > 100, "{mode:?} {output:?}: {lit} bright pixels");
            if output.1 == 1440 || mode == Mode::Full {
                save(&format!("{}-{}", mode.key(), output.1), output, &out);
            }
        }
    }
}

/// The picture's own panel at its own size, to lay beside it.
#[test]
fn the_full_panel_at_the_pictures_size() {
    let mut bench = Bench::new();
    let mut letters = text::Letters::new().expect("the fonts");
    // 1015 units across are 1015 pixels when a unit is one.
    let config = Config { scale: 100, ..Config::default() };
    let output = (3000, 1600);
    let k = layout::unit(1440, 0.0, 100);
    let look = Look { config: &config, output, dpi: 1.0 / (k * 1440.0 / 1440.0), squeeze: 1.0, editing: false, scroll: 0 };
    let snap = of_the_picture();
    let scene = layout::scene(&letters, &look, &snap);
    let canvas = scene.paint(&mut letters, 1.0);
    let surface = bench.surface(&canvas.px);
    let pic = Picture { scene, config: config.clone(), editing: false, output, surface };
    let mut show = opened(&pic);
    let out = bench.draw(&mut show, &pic, [0.0, 0.0, 0.0, 1.0]);
    assert!((pic.scene.panel[2] - pic.scene.panel[0] - 1015.0).abs() < 8.0, "{:?}", pic.scene.panel);
    save("reference-size", output, &out);
}

#[test]
fn the_tools_show_while_it_is_edited() {
    let mut bench = Bench::new();
    let mut letters = text::Letters::new().expect("the fonts");
    let output = (2560, 1440);
    for (mode, corner) in [(Mode::Full, Corner::TopLeft), (Mode::Mini, Corner::BottomRight), (Mode::Fps, Corner::TopRight)] {
        let config = Config { mode, corner, ..Config::default() };
        let pic = bench.picture(&mut letters, &config, output, &of_the_picture(), true);
        assert!(pic.scene.hits.iter().any(|h| h.0 == layout::Hit::Done));
        let mut show = opened(&pic);
        let out = bench.draw(&mut show, &pic, [0.2, 0.25, 0.3, 1.0]);
        save(&format!("edit-{}", mode.key()), output, &out);
    }
}

fn details() -> Vec<snapshot::Section> {
    use snapshot::{Section, Tone};
    config::SECTIONS
        .iter()
        .map(|&key| Section { key, title: "SECTION", rows: (0..9).map(|i| ("Some value", format!("{}.5 ms", i * 7), Tone::Plain)).collect() })
        .collect()
}

#[test]
fn a_change_of_form_moves_the_ground_and_a_closed_panel_is_gone() {
    let bench = Bench::new();
    let mut letters = text::Letters::new().expect("the fonts");
    let output = (2560, 1440);
    let full = bench.picture(&mut letters, &Config::default(), output, &of_the_picture(), false);
    let mini = bench.picture(&mut letters, &Config { mode: Mode::Mini, ..Config::default() }, output, &of_the_picture(), false);
    let mut show = opened(&full);
    let (set, ..) = show.set(&full, DXGI_FORMAT_R8G8B8A8_UNORM);
    let tall = set.panel[3];
    show.step(&mini, true, 0.016);
    let (set, ..) = show.set(&mini, DXGI_FORMAT_R8G8B8A8_UNORM);
    assert!((set.panel[3] - tall).abs() < 1.0 && set.inside == 0.0, "it starts from the form before: {:?}", set.panel);
    for _ in 0..20 {
        show.step(&mini, true, 0.016);
        show.set(&mini, DXGI_FORMAT_R8G8B8A8_UNORM);
    }
    let (set, ..) = show.set(&mini, DXGI_FORMAT_R8G8B8A8_UNORM);
    assert!((set.panel[3] - mini.scene.panel[3]).abs() < 1.0 && set.inside == 1.0);
    for _ in 0..10 {
        show.step(&mini, false, 0.016);
    }
    assert_eq!(show.open, 0.0);
}

/// Present after present, as the title's: with every kind of animation the
/// panel is there from the first present after F9, wholly open soon, and
/// gone after the second F9, as often as it is pressed.
#[test]
fn f9_opens_and_closes_the_panel_present_after_present() {
    let bench = Bench::new();
    let mut letters = text::Letters::new().expect("the fonts");
    for motion in [Motion::On, Motion::Reduced, Motion::Off] {
        for frame in [4u64, 17, 58, 400] {
            let pic = bench.picture(&mut letters, &Config { motion, ..Config::default() }, (2560, 1440), &of_the_picture(), false);
            let mut show = Show::new();
            let mut now = Instant::now();
            let mut present = |wanted: bool| {
                now += Duration::from_millis(frame);
                show.present(&pic, wanted, now)
            };
            for _ in 0..3 {
                assert!(!present(false), "{motion:?} {frame} ms: closed, nothing is drawn");
                assert!(present(true), "{motion:?} {frame} ms: drawn at the first present");
                for _ in 0..60 {
                    assert!(present(true), "{motion:?} {frame} ms: and at each after it");
                }
                assert!((0..60).any(|_| !present(false)), "{motion:?} {frame} ms: closed again");
            }
        }
    }
}
