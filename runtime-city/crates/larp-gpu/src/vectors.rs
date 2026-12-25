//! The title's motion vectors, cleaned of the noise of single pixels ahead of DLSS, and that noise measured.
//!
//! Why: on a driving scene whose right answer is known (`crate::dlss`, the bench `a_drive_against_the_picture...`), of
//! all the wrong inputs tried only one gives what play at speed shows (wires as teeth, crumbs along the edges, leaves as
//! blots, while what stands is clean): vectors half a pixel off at random from pixel to pixel. Whether the title's are,
//! only play can say, so the pass counts it: a line of the log every [`SAID_EACH`] dispatches has how much the vectors of
//! one surface differ within two pixels, by how fast it moves, and once a run a picture of the vectors at speed goes to
//! the run's folder (`vectors.bin`).
//!
//! It takes the card some 0.35 ms a frame at 1536x864. Where what moves has gone by without noise the title's own vectors
//! go on ([`quiet`]), and one frame in [`QUIET_EACH`] is still measured, so that noise that comes later is found.
//!
//! Vectors that agree with those around them go through unchanged, and so do those of things that move each its own way
//! at one depth, as leaves in the wind (`vectors.hlsl`), so a title that hands over clean ones gets the same picture.
//!
//! Off unless asked for since 1.4.3.0. The drive of 1.4.2.9 had the title's vectors written out (`vectors.bin`): on a
//! plane laid through the neighbours they are 0.014 px off, which is no noise. The counters call it noise because they
//! measure against the mean of the neighbours, and on a road that runs away from the camera the vectors grow from pixel
//! to pixel. `COGNAC_CLEAN_VECTORS`: `0` the title's own, `measure` its own and the count, `1` cleaned.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::barriers::{ACCESS_COMMON, ACCESS_UNORDERED_ACCESS, LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS, SYNC_ALL};
use crate::host::HostList;

const SOURCE: &str = include_str!("vectors.hlsl");
/// What the card's time goes under (`crate::cardzones`).
const CARD: &str = "layer: motion vectors cleaned for DLSS";
/// What DLSS reads, and `crate::dlssfg` copies.
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16_FLOAT;
/// Places in the heap of views for as many dispatches, three views each; and in the buffer the counts are read back in.
const RING: u32 = 16;
/// The shader's counters, and their bytes to a place of the ring.
pub(crate) const COUNTS: usize = 12;
const PLACE: u64 = 64;
/// Dispatches between two readings of the counters (they wrap round after some hundreds) and between two lines.
const READ_EACH: u64 = 64;
const SAID_EACH: u64 = 1024;
/// Solid pixels moving by 4 render pixels a frame and more that a judgement needs (some 80 frames of a drive), the part
/// of them in a hundred from which they have noise, and the frames to one measured where they have none.
const JUDGED_BY: u64 = 2_000_000;
const NOISE: u64 = 1;
const QUIET_EACH: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Constants {
    pub(crate) size: [u32; 2],
    pub(crate) scale: [f32; 2],
    pub(crate) inverted: u32,
    pub(crate) clean: u32,
    pub(crate) unused: [u32; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    Off,
    Measure,
    Clean,
}

/// What `COGNAC_CLEAN_VECTORS` says; the title's own where it says nothing.
fn asked(said: Option<&str>) -> Asked {
    match said {
        Some("measure") => Asked::Measure,
        Some("1") => Asked::Clean,
        _ => Asked::Off,
    }
}

/// The solid pixels, how far their vectors are from the mean, in pixels times 64, and those taken for noise, for what stands, and for what moves by less
/// than 4, less than 12 and more render pixels a frame.
pub(crate) type Counts = [u64; COUNTS];

/// Counters that only grow and wrap round, `now` after `before`.
pub(crate) fn grown(before: [u32; COUNTS], now: [u32; COUNTS]) -> Counts {
    std::array::from_fn(|i| u64::from(now[i].wrapping_sub(before[i])))
}

/// "still 12% off by 0.000 px, 0.0% noise; ...": each speed's share of the pixels, how far its vectors are from their
/// mean, and how many of them are noise.
pub(crate) fn text(counts: &Counts) -> String {
    let all: u64 = (0..4).map(|b| counts[b * 3]).sum();
    ["still", "to 4 px", "to 12 px", "faster"]
        .iter()
        .enumerate()
        .map(|(b, name)| {
            let (n, rough, bad) = (counts[b * 3], counts[b * 3 + 1], counts[b * 3 + 2]);
            let part = |a: u64, b: u64| if b == 0 { 0.0 } else { a as f64 / b as f64 };
            format!("{name} {:.0}% off by {:.3} px, {:.1}% noise", 100.0 * part(n, all), part(rough, n) / 64.0, 100.0 * part(bad, n))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Of `pixels` solid ones on the move `noisy` ones: whether the vectors need no cleaning; None while there are too few.
fn quiet(pixels: u64, noisy: u64) -> Option<bool> {
    (pixels >= JUDGED_BY).then(|| noisy * 100 < pixels * NOISE)
}

pub(crate) struct Pass {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    counts: ID3D12Resource,
    back: ID3D12Resource,
    /// Where `back` is mapped, for as long as it lives.
    read: usize,
    next: AtomicU32,
}

// SAFETY: D3D12 objects are free-threaded; the mapped address is only read.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn buffer(device: &ID3D12Device, kind: D3D12_HEAP_TYPE, bytes: u64) -> windows::core::Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
    let back = kind == D3D12_HEAP_TYPE_READBACK;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if back { D3D12_RESOURCE_FLAG_NONE } else { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS },
        ..Default::default()
    };
    let state = if back { D3D12_RESOURCE_STATE_COPY_DEST } else { D3D12_RESOURCE_STATE_COMMON };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a buffer, zeroed by the system.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)? };
    let made = made.ok_or_else(windows::core::Error::empty)?;
    crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, &made);
    Ok(made)
}

impl Pass {
    pub(crate) fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 2, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1, 2)];
        let table = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: ranges.len() as u32, pDescriptorRanges: ranges.as_ptr() },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let root = crate::host::root_signature_from_params(
            device,
            &[
                crate::host::root_param_constants(0, (size_of::<Constants>() / 4) as u32),
                table,
                crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
            ],
        )?;
        let code = crate::host::compile(SOURCE, windows::core::s!("main"), windows::core::s!("cs_5_1"))?;
        let (counts, back) = (buffer(device, D3D12_HEAP_TYPE_DEFAULT, PLACE)?, buffer(device, D3D12_HEAP_TYPE_READBACK, PLACE * u64::from(RING))?);
        let mut read = std::ptr::null_mut();
        // SAFETY: the description points at the live code and root signature through the call; a read-back buffer, mapped
        // for as long as it lives.
        unsafe {
            let pipeline = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })?;
            let views = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: RING * 3,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            back.Map(0, None, Some(&mut read))?;
            Ok(Pass { device: device.clone(), root, pipeline, views, counts, back, read: read as usize, next: AtomicU32::new(0) })
        }
    }

    /// The dispatch, and the counters' copy out, into `list`: `depth` and `vectors` in a layout shaders read, `cleaned`
    /// in the unordered access one. The list's heaps, root signature and pipeline are the pass's from here on.
    ///
    /// # Safety
    /// An open list, and live textures it keeps until it has run.
    pub(crate) unsafe fn record(&self, list: &ID3D12GraphicsCommandList, depth: &ID3D12Resource, vectors: &ID3D12Resource, cleaned: &ID3D12Resource, constants: Constants) {
        let place = self.next.fetch_add(1, Relaxed) % RING;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: the caller's word; slots of our heap the card is done with (`RING` dispatches ago); our objects, live as
        // long as the process.
        unsafe {
            let step = self.device.GetDescriptorHandleIncrementSize(kind);
            let cpu = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.views.GetCPUDescriptorHandleForHeapStart().ptr + ((place * 3 + n) * step) as usize };
            for (n, texture) in [depth, vectors].into_iter().enumerate() {
                let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: crate::mvfg::read_format(texture.GetDesc().Format),
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
                };
                self.device.CreateShaderResourceView(texture, Some(&view), cpu(n as u32));
                crate::shows::wrote(cpu(n as u32), Some(texture), "as the vector pass's view of the title's depth or motion vectors");
            }
            let view = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: FORMAT, ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D, ..Default::default() };
            self.device.CreateUnorderedAccessView(cleaned, None::<&ID3D12Resource>, Some(&view), cpu(2));
            crate::shows::wrote(cpu(2), Some(cleaned), "as the vector pass's view of what it writes");
            list.SetDescriptorHeaps(&[Some(self.views.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, (size_of::<Constants>() / 4) as u32, (&raw const constants).cast(), 0);
            let gpu = self.views.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(place * 3 * step);
            list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu });
            list.SetComputeRootUnorderedAccessView(2, self.counts.GetGPUVirtualAddress());
            list.Dispatch(constants.size[0].div_ceil(8), constants.size[1].div_ceil(8), 1);
            // (A buffer is in the common state again behind every submission, and goes to unordered access of itself.)
            list.ResourceBarrier(&[crate::host::transition(&self.counts, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyBufferRegion(&self.back, u64::from(place) * PLACE, &self.counts, 0, (COUNTS * 4) as u64);
            list.ResourceBarrier(&[crate::host::transition(&self.counts, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
        }
    }

    /// The counters as the dispatch furthest back in the ring left them.
    pub(crate) fn counted(&self) -> [u32; COUNTS] {
        let place = self.next.load(Relaxed) % RING;
        // SAFETY: a place of the mapped buffer, written by the card `RING` dispatches ago; were it being written still,
        // a number of the line would be off and nothing else.
        unsafe { std::ptr::read_volatile((self.read + place as usize * PLACE as usize) as *const [u32; COUNTS]) }
    }
}

/// What the run has counted.
struct Seen {
    before: [u32; COUNTS],
    total: Counts,
    /// Solid pixels on the move since the last judgement ([`quiet`]), and the noisy ones of them.
    moving: [u64; 2],
    /// The vectors at speed on their way to the PC's memory: the buffer, its rows' bytes, the picture's size, the
    /// format and the dispatch they were copied at.
    sample: Option<(ID3D12Resource, u32, [u32; 2], DXGI_FORMAT, u64)>,
    sampled: bool,
}

struct Kept {
    pass: Pass,
    cleaned: Mutex<Option<ID3D12Resource>>,
    seen: Mutex<Seen>,
    dispatches: AtomicU64,
    /// The vectors were judged clean, and the frames since then.
    quiet: AtomicBool,
    skipped: AtomicU32,
}

fn give_up(why: std::fmt::Arguments) {
    static SAID: OnceLock<()> = OnceLock::new();
    if SAID.set(()).is_ok() {
        tracing::warn!("motion vectors: the title's own go to DLSS for the run, uncleaned: {why}");
    }
}

fn kept(device: &ID3D12Device) -> Option<&'static Kept> {
    static KEPT: OnceLock<Option<Kept>> = OnceLock::new();
    KEPT.get_or_init(|| match Pass::new(device) {
        Ok(pass) => Some(Kept {
            pass,
            cleaned: Mutex::new(None),
            seen: Mutex::new(Seen { before: [0; COUNTS], total: [0; COUNTS], moving: [0; 2], sample: None, sampled: false }),
            dispatches: AtomicU64::new(0),
            quiet: AtomicBool::new(false),
            skipped: AtomicU32::new(0),
        }),
        Err(e) => {
            give_up(format_args!("the pass could not be made ({e})"));
            None
        }
    })
    .as_ref()
}

/// The title's textures and what its dispatch says of them.
pub(crate) struct Given {
    pub(crate) depth: *mut c_void,
    pub(crate) vectors: *mut c_void,
    pub(crate) render: [u32; 2],
    pub(crate) scale: [f32; 2],
    pub(crate) depth_inverted: bool,
}

/// Ahead of a DLSS evaluation recorded into `list`: the frame's motion vectors cleaned into a texture of ours, in the
/// common layout, for DLSS and frame generation to read in the place of the title's. None where the title's own go on.
pub(crate) fn clean(list: &HostList, given: &Given) -> Option<ID3D12Resource> {
    static ASKED: AtomicU8 = AtomicU8::new(0);
    let asked = {
        static SAID: OnceLock<Option<&'static str>> = OnceLock::new();
        let said = *SAID.get_or_init(|| larp_core::switch::word("COGNAC_CLEAN_VECTORS", &["0", "measure", "1"]));
        asked(said)
    };
    if ASKED.swap(asked as u8 + 1, Relaxed) != asked as u8 + 1 {
        tracing::info!(?asked, "motion vectors: what goes to DLSS (COGNAC_CLEAN_VECTORS)");
    }
    if asked == Asked::Off {
        return None;
    }
    let host = crate::host::host()?;
    // SAFETY: the host textures of the title's, alive while the title's resources are, through this call.
    let (depth, vectors) = unsafe { (ID3D12Resource::from_raw_borrowed(&given.depth)?, ID3D12Resource::from_raw_borrowed(&given.vectors)?) };
    // SAFETY: live resources.
    let (depth_desc, desc) = unsafe { (depth.GetDesc(), vectors.GetDesc()) };
    let holds = |d: &D3D12_RESOURCE_DESC| {
        d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && d.SampleDesc.Count == 1 && d.Width >= u64::from(given.render[0]) && d.Height >= given.render[1]
    };
    if !holds(&depth_desc) || !holds(&desc) || given.render.contains(&0) {
        give_up(format_args!("a depth of {}x{} and vectors of {}x{} for a picture of {:?}", depth_desc.Width, depth_desc.Height, desc.Width, desc.Height, given.render));
        return None;
    }
    let kept = kept(&host.device)?;
    if kept.quiet.load(Relaxed) && kept.skipped.fetch_add(1, Relaxed) % QUIET_EACH != 0 {
        return None;
    }
    let cleaned = {
        let mut slot = kept.cleaned.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a live resource.
        let fits = slot.as_ref().is_some_and(|t| unsafe { t.GetDesc() }.Width == desc.Width && unsafe { t.GetDesc() }.Height == desc.Height);
        if !fits {
            let ours = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: desc.Width,
                Height: desc.Height,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            tracing::info!(
                size = format_args!("{}x{}", desc.Width, desc.Height),
                format = desc.Format.0,
                depth_format = depth_desc.Format.0,
                "motion vectors: the title's, cleaned for DLSS"
            );
            *slot = crate::dlssfg::texture(&ours, D3D12_RESOURCE_STATE_COMMON);
        }
        slot.clone()?
    };
    let turned = |access: [u32; 2], layout: [u32; 2]| {
        crate::barriers::record_textures(&list.list, &[crate::barriers::texture(&cleaned, [0; 6], [SYNC_ALL; 2], access, layout)]);
    };
    crate::cardzones::own(list, CARD);
    turned([ACCESS_COMMON, ACCESS_UNORDERED_ACCESS], [LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS]);
    let one = |s: f32| if s == 0.0 { 1.0 } else { s };
    let constants = Constants {
        size: given.render,
        scale: given.scale.map(one),
        inverted: u32::from(given.depth_inverted),
        clean: u32::from(asked == Asked::Clean),
        unused: [0; 2],
    };
    // SAFETY: an open list; the title's textures in the layouts it hands them to its upscaler in, which shaders read; ours
    // in the unordered access layout, kept by the list.
    unsafe { kept.pass.record(&list.list, depth, vectors, &cleaned, constants) };
    turned([ACCESS_UNORDERED_ACCESS, ACCESS_COMMON], [LAYOUT_UNORDERED_ACCESS, LAYOUT_COMMON]);
    list.keep(&cleaned);
    kept.count(list, vectors, &desc, given.render);
    (asked == Asked::Clean).then_some(cleaned)
}

impl Kept {
    /// The counters read and said, and the picture of the vectors at speed taken, once each is due.
    fn count(&self, list: &HostList, vectors: &ID3D12Resource, desc: &D3D12_RESOURCE_DESC, render: [u32; 2]) {
        let n = self.dispatches.fetch_add(1, Relaxed) + 1;
        if n % READ_EACH != 0 {
            return;
        }
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.pass.counted();
        let since = grown(seen.before, now);
        seen.before = now;
        for (total, more) in seen.total.iter_mut().zip(since) {
            *total += more;
        }
        seen.moving[0] += since[6] + since[9];
        seen.moving[1] += since[8] + since[11];
        if let Some(now) = quiet(seen.moving[0], seen.moving[1]) {
            let [pixels, noisy] = std::mem::take(&mut seen.moving);
            if self.quiet.swap(now, Relaxed) != now {
                tracing::info!(
                    "motion vectors: {:.1}% of what moves is noise: {}",
                    100.0 * noisy as f64 / pixels as f64,
                    if now { "the title's own go to DLSS, one frame in four is still measured" } else { "cleaned for DLSS" }
                );
            }
        }
        if n % SAID_EACH == 0 {
            let total = std::mem::replace(&mut seen.total, [0; COUNTS]);
            tracing::info!("motion vectors: how far those of one surface are from their mean within two pixels: {}", text(&total));
        }
        if seen.sample.as_ref().is_some_and(|s| n >= s.4 + READ_EACH) {
            if let Some((back, pitch, size, format, _)) = seen.sample.take() {
                write_sample(back, pitch, size, format);
            }
        } else if !seen.sampled && at_speed(&since) && sample_path().is_some() {
            seen.sampled = true;
            seen.sample = copy_out(&self.pass.device, list, vectors, desc, render).map(|(back, pitch)| (back, pitch, render, desc.Format, n));
        }
    }
}

/// Whether a good part of the picture moves by more than 12 render pixels a frame.
fn at_speed(counts: &Counts) -> bool {
    let all: u64 = (0..4).map(|b| counts[b * 3]).sum();
    all != 0 && counts[9] * 4 > all
}

/// `vectors.bin` beside the run's frame times; none without them.
fn sample_path() -> Option<std::path::PathBuf> {
    let times = std::env::var_os("COGNAC_FRAME_TIMES").filter(|p| !p.is_empty())?;
    Some(std::path::Path::new(&times).parent()?.join("vectors.bin"))
}

/// The title's vectors into a buffer of the PC's memory, recorded into `list`; with its rows' bytes.
fn copy_out(device: &ID3D12Device, list: &HostList, vectors: &ID3D12Resource, desc: &D3D12_RESOURCE_DESC, render: [u32; 2]) -> Option<(ID3D12Resource, u32)> {
    let mut at = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut bytes = 0;
    // SAFETY: a plain query of the device into two values of ours.
    unsafe { device.GetCopyableFootprints(desc, 0, 1, 0, Some(&mut at), None, None, Some(&mut bytes)) };
    if bytes == 0 || bytes > 64 << 20 {
        return None;
    }
    let back = buffer(device, D3D12_HEAP_TYPE_READBACK, bytes).ok()?;
    let pitch = at.Footprint.RowPitch;
    crate::barriers::ahead_of_copy(list);
    // SAFETY: an open list; the title's texture in a layout shaders read and so a copy may (`crate::dlssfg`, which copies
    // it whole at the same point); a buffer that holds it, kept by the list.
    unsafe {
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(vectors),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&back),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: at },
        };
        let part = D3D12_BOX { right: render[0], bottom: render[1], back: 1, ..Default::default() };
        list.list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&part));
    }
    crate::barriers::behind_copy(list);
    list.keep(&back);
    Some((back, pitch))
}

/// The sample to its file, on a thread of its own: a line of text, then the rows as the card has them.
fn write_sample(back: ID3D12Resource, pitch: u32, size: [u32; 2], format: DXGI_FORMAT) {
    let Some(path) = sample_path() else { return };
    let written = std::thread::Builder::new().name("vectors.bin".into()).spawn(move || {
        let mut at = std::ptr::null_mut();
        // SAFETY: a read-back buffer the card wrote `READ_EACH` dispatches ago, mapped while it is read.
        let bytes = unsafe {
            if back.Map(0, None, Some(&mut at)).is_err() {
                return;
            }
            let whole = back.GetDesc().Width as usize;
            std::slice::from_raw_parts(at.cast::<u8>(), whole.min(pitch as usize * size[1] as usize))
        };
        let mut file = format!("width={} height={} pitch={pitch} dxgi_format={}\n", size[0], size[1], format.0).into_bytes();
        file.extend_from_slice(bytes);
        // SAFETY: mapped above, and not read after.
        unsafe { back.Unmap(0, None) };
        match std::fs::write(&path, &file) {
            Ok(()) => tracing::info!(path = %path.display(), "motion vectors: a picture of the title's at speed"),
            Err(e) => tracing::warn!(path = %path.display(), "motion vectors: the picture could not be written ({e})"),
        }
    });
    if let Err(e) = written {
        tracing::warn!("motion vectors: no thread for the picture ({e})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_titles_own_vectors_go_to_dlss_unless_asked() {
        assert_eq!(asked(None), Asked::Off);
        assert_eq!(asked(Some("0")), Asked::Off);
        assert_eq!(asked(Some("measure")), Asked::Measure);
        assert_eq!(asked(Some("1")), Asked::Clean);
    }

    #[test]
    fn vectors_without_noise_are_left_alone_once_enough_has_moved() {
        // Standing tells nothing: no judgement, and the pass goes on.
        assert_eq!(quiet(0, 0), None);
        assert_eq!(quiet(JUDGED_BY - 1, 0), None);
        assert_eq!(quiet(JUDGED_BY, 0), Some(true));
        assert_eq!(quiet(JUDGED_BY, JUDGED_BY / 100 - 1), Some(true));
        assert_eq!(quiet(JUDGED_BY, JUDGED_BY / 100), Some(false));
        assert_eq!(quiet(u64::from(u32::MAX) * 8, u64::from(u32::MAX) * 4), Some(false));
    }

    #[test]
    fn counters_that_wrapped_round_are_still_a_difference() {
        let mut before = [0; COUNTS];
        before[1] = u32::MAX - 4;
        let mut now = before;
        (now[0], now[1]) = (7, 5);
        let since = grown(before, now);
        assert_eq!((since[0], since[1], since[2]), (7, 10, 0));
    }

    #[test]
    fn the_line_says_each_speeds_share_and_noise() {
        // 75 % stand and are clean, 25 % go fast and are a quarter of a pixel off, half of them rough.
        let counts = [300, 0, 0, 0, 0, 0, 0, 0, 0, 100, 1600, 50];
        let said = text(&counts);
        assert!(said.starts_with("still 75% off by 0.000 px, 0.0% noise; to 4 px 0%"), "{said}");
        assert!(said.ends_with("faster 25% off by 0.250 px, 50.0% noise"), "{said}");
        assert!(!at_speed(&counts) && at_speed(&[290, 0, 0, 0, 0, 0, 0, 0, 0, 100, 0, 0]));
        assert!(!text(&[0; COUNTS]).contains("NaN"));
    }

    fn half(v: f32) -> u16 {
        // (Too small for a whole exponent: 0.)
        if v.abs() < 1.0 / 16384.0 {
            return 0;
        }
        let bits = v.abs().to_bits();
        let exp = (bits >> 23) as i32 - 127 + 15;
        ((v.is_sign_negative() as u16) << 15) | ((exp as u16) << 10) | ((bits >> 13) & 1023) as u16
    }

    fn whole(h: u16) -> f32 {
        let v = if h & 0x7C00 == 0 { 0.0 } else { (1.0 + f32::from(h & 1023) / 1024.0) * 2f32.powi(i32::from((h >> 10) & 31) - 15) };
        if h >> 15 == 1 { -v } else { v }
    }

    /// The pass on the card: a wall that stands and a pole of eight pixels that goes by at 20 pixels a frame, both with
    /// half a pixel of noise in the left half; in the right one leaves of three pixels a side on it, each a motion of its
    /// own by as much. The noise goes, the pole keeps its own motion, the leaves come out as they were to the bit, and the counters say which is which:
    /// `cargo test -p larp-gpu --lib -- --ignored the_noise_goes`.
    #[test]
    #[ignore = "requires a D3D12 device"]
    fn the_noise_goes_and_motions_of_their_own_stay_on_this_card() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        const SIZE: [usize; 2] = [256, 64];
        // SAFETY: plain objects of the test's own, every run waited for.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("D3D12CreateDevice");
            let device = device.expect("a device");
            let pass = Pass::new(&device).expect("the pass");
            let texture = |format, state| {
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: SIZE[0] as u64,
                    Height: SIZE[1] as u32,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                    ..Default::default()
                };
                let mut made: Option<ID3D12Resource> = None;
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).expect("a texture");
                made.expect("a texture")
            };
            let (read, write) = (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let dest = D3D12_RESOURCE_STATE_COPY_DEST;
            let (depth, vectors, cleaned) = (texture(DXGI_FORMAT_R32_FLOAT, dest), texture(FORMAT, dest), texture(FORMAT, write));
            // The two pictures, four bytes a pixel: rows of 1024 bytes.
            let pole = |x: usize| x % 64 >= 28 && x % 64 < 36;
            let mut seed = 1u32;
            let mut noise = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as f32 / 65535.0 - 0.5
            };
            let given: Vec<[f32; 2]> = (0..SIZE[0] * SIZE[1])
                .map(|i| {
                    let x = i % SIZE[0];
                    let own = if pole(x) { [20.0, 5.0] } else { [0.0, 0.0] };
                    let off = [noise(), noise()];
                    let off = if x < SIZE[0] / 2 {
                        off
                    } else {
                        let mut leaf = (i / SIZE[0] / 3 * 97 + x / 3) as u32 + 7;
                        [(); 2].map(|()| {
                            leaf = leaf.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            (leaf >> 16) as f32 / 65535.0 - 0.5
                        })
                    };
                    [own[0] + off[0], own[1] + off[1]]
                })
                .collect();
            let bytes = (SIZE[0] * SIZE[1] * 4) as u64;
            let up = {
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: bytes * 2,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                };
                let mut made: Option<ID3D12Resource> = None;
                device
                    .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut made)
                    .expect("a buffer");
                made.expect("a buffer")
            };
            let mut at = std::ptr::null_mut();
            up.Map(0, None, Some(&mut at)).expect("Map");
            let to = std::slice::from_raw_parts_mut(at.cast::<u32>(), given.len() * 2);
            for (i, v) in given.iter().enumerate() {
                to[i] = (if pole(i % SIZE[0]) { 0.02f32 } else { 0.004 }).to_bits();
                to[given.len() + i] = u32::from(half(v[0])) | u32::from(half(v[1])) << 16;
            }
            up.Unmap(0, None);
            let back = buffer(&device, D3D12_HEAP_TYPE_READBACK, bytes).expect("a buffer");
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .expect("a queue");
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).expect("a list");
            let picture = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(r),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let rows = |r: &ID3D12Resource, offset: u64, format| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(r),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: offset,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: SIZE[0] as u32, Height: SIZE[1] as u32, Depth: 1, RowPitch: 1024 },
                    },
                },
            };
            list.CopyTextureRegion(&picture(&depth), 0, 0, 0, &rows(&up, 0, DXGI_FORMAT_R32_FLOAT), None);
            list.CopyTextureRegion(&picture(&vectors), 0, 0, 0, &rows(&up, bytes, FORMAT), None);
            list.ResourceBarrier(&[crate::host::transition(&depth, dest, read), crate::host::transition(&vectors, dest, read)]);
            let constants = Constants { size: [SIZE[0] as u32, SIZE[1] as u32], scale: [1.0; 2], inverted: 1, clean: 1, unused: [0; 2] };
            // Around the ring, so that the counters of the first are read; each counts the same.
            for _ in 0..RING {
                pass.record(&list, &depth, &vectors, &cleaned, constants);
            }
            list.ResourceBarrier(&[crate::host::transition(&cleaned, write, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyTextureRegion(&rows(&back, 0, FORMAT), 0, 0, 0, &picture(&cleaned), None);
            list.Close().expect("Close");
            queue.ExecuteCommandLists(&[Some(list.cast().expect("a list"))]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
            queue.Signal(&fence, 1).expect("Signal");
            fence.SetEventOnCompletion(1, windows::Win32::Foundation::HANDLE::default()).expect("the card");
            back.Map(0, None, Some(&mut at)).expect("Map");
            let made = std::slice::from_raw_parts(at.cast::<u32>(), given.len());
            let (mut was, mut is, mut n) = (0.0, 0.0, 0);
            for (i, v) in given.iter().enumerate() {
                let (x, y) = (i % SIZE[0], i / SIZE[0]);
                let raw = u32::from(half(v[0])) | u32::from(half(v[1])) << 16;
                if x >= SIZE[0] / 2 + 2 {
                    assert_eq!(made[i], raw, "{x} {y}");
                } else if x < SIZE[0] / 2 - 2 {
                    let own = if pole(x) { [20.0, 5.0] } else { [0.0, 0.0] };
                    let got = [whole(made[i] as u16), whole((made[i] >> 16) as u16)];
                    let off = |a: [f32; 2]| f64::from((a[0] - own[0]).hypot(a[1] - own[1]));
                    assert!(off(got) < 0.45, "{x} {y}: {got:?} for {own:?}");
                    (was, is, n) = (was + off(*v), is + off(got), n + 1);
                }
            }
            back.Unmap(0, None);
            println!("off by {:.3} px before and {:.3} after", was / f64::from(n), is / f64::from(n));
            assert!(is < was / 3.0, "{is} {was}");
            let counts = grown([0; COUNTS], pass.counted());
            println!("{}", text(&counts));
            // Half the wall and half the pole are rough; nothing goes at the speeds between.
            assert!(counts[0] > 0 && counts[2] > 0 && counts[2] < counts[0], "{counts:?}");
            assert!(counts[3] == 0 && counts[6] == 0 && counts[9] > 0, "{counts:?}");
        }
    }
}
