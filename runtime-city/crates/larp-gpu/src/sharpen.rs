//! Sharpening of the upscaled picture, one strength for whichever upscaler
//! answers the title's (the layer's settings, [`ask`]): FSR sharpens with
//! its own RCAS, given the strength in its dispatch (`crate::fsr`); DLSS
//! has no sharpening of its own, so an NVIDIA Image Scaling pass of ours in
//! its sharpen-only mode runs on DLSS's output, in the title's list where
//! the dispatch stands. With the title's own upscaler nothing is sharpened.
//!
//! The title sharpens neither: its FidelityFX dispatch asks for none (the
//! FSR object's sharpness, 0 from its constructor), and its own sharpening
//! pass runs only below upscaler mode 2, so never with TAA2 (6) or
//! FidelityFX (7). Off
//! by default, as on the console.
//!
//! # The pass ([`ahead`], [`after`])
//!
//! In linear HDR, the title's, the filter is `crisp.hlsl`: RCAS's lobe over
//! the neighbours' own range (NIS's thresholds there are absolute light, and
//! the title's output is unexposed: dark scenes stayed soft, bright edges got
//! a halo). In SDR it is NIS; what follows on the textures is of both.
//!
//! NVIDIA's sources (Image Scaling SDK 1.0.3, MIT: `nis/LICENSE.txt`),
//! unchanged, `NVSharpen` with the options NVIDIA's `NISOptimizer` gives
//! sharpening alone on its own cards (DLSS runs on no other), compiled by
//! `D3DCompile` at the first pass (`crate::host::compile`, cs_5_1; NIS's
//! HLSL 5 path takes both compilers it may be, Microsoft's and Wine's
//! vkd3d-shader). NIS reads one texture and writes another: DLSS writes a
//! texture of ours in the title's output's place (made for the upscaled
//! picture's size and the output's format, again when they change;
//! [`ahead`]), and NIS reads that and writes as much of the output
//! ([`after`]), the texels a copy of the output would have held, with no
//! copy. NIS writes whole blocks of 32 by 32: an output larger than the
//! upscaled picture also gets, up to the next multiple of 32 past it, the
//! picture's edge (sampled clamped), sharpened, and keeps the rest. The
//! output stands in the unordered access layout the title hands it in
//! (`crate::dlss` `output`), and NIS writes it there, ordered against the
//! title's work on it by the title's own barriers around its dispatch, as
//! DLSS's writes were. Our texture rests in the common layout, which holds
//! the shader's read: it is taken to the unordered access layout for DLSS
//! and back for NIS; those barriers order DLSS's writes after the previous
//! pass's read and before this one's. Root signature, pipeline and the
//! shader-visible heap of the two views are ours; the title's next draw or
//! dispatch sets its own again (`crate::draw::State::after_foreign`, as
//! after NGX).
//!
//! The mode follows the context's FFX_HDR. With it the upscaler's output
//! is linear and scene-referred (the title's tone mapping comes after it):
//! NIS's linear HDR mode, which sharpens the square root of the luminance
//! and scales the colour by the change, never below 0, and with no clamp
//! (its clamp, at 12.5, would cut the highlights the tone mapping has yet
//! to compress). Without it the input is in [0, 1], as FSR takes it: the
//! SDR mode, which adds the change to each channel, clamped to [0, 1].
//! Not known: where the title's unexposed values lie against the scale
//! NIS's linear mode is tuned for (1.0 is 80 nits, 12.5 is 1000); its edge
//! threshold and its luminance ramp are absolute, its correction relative.
//!
//! A failure (the compiler, the host's objects, a format the host cannot
//! sample or store) is said once and gives the pass up for the run: the
//! picture stays as DLSS made it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::barriers::{ACCESS_COMMON, ACCESS_UNORDERED_ACCESS, LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS, SYNC_ALL};
use crate::host::HostList;

/// The strength asked for, 0 (off) to 1, as an `f32`'s bits.
static ASKED: AtomicU32 = AtomicU32::new(0);

/// Asks for a strength, 0 (off) to 1; taken at the next dispatch.
pub fn ask(strength: f64) {
    let s = if strength.is_finite() { strength.clamp(0.0, 1.0) as f32 } else { 0.0 };
    ASKED.store(s.to_bits(), Relaxed);
}

/// The strength asked for, 0 (off) to 1.
pub fn strength() -> f32 {
    f32::from_bits(ASKED.load(Relaxed))
}

// The alternate filter occupies the existing post-DLSS pass. No extra
// texture, queue submission or copy. Keep SDR and stock profiles on NIS.
const CITY_DETAIL: &str = include_str!("city_detail.hlsl");
const CITY_BLOCK: u32 = 16;

/// The linear HDR mode's filter: the title's output is unexposed, so its
/// strength may not go by absolute light (the shader's comment).
const CRISP: &str = include_str!("crisp.hlsl");
/// The same, over two sizes of detail: City Stable 25's, whose picture is
/// drawn at 0.6 of its side (the shader's comment).
const CLEAR: &str = include_str!("clear.hlsl");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    Nis,
    Crisp,
    CityDetail,
    Clear,
}

/// How many there are.
const FILTERS: usize = 4;

impl Filter {
    fn name(self) -> &'static str {
        match self {
            Filter::Nis => "NVIDIA Image Scaling",
            Filter::Crisp => "relative-contrast sharpening (RCAS's lobe)",
            Filter::CityDetail => "Cognac City Detail",
            Filter::Clear => "relative-contrast sharpening at two sizes",
        }
    }

    /// Pixels a side of the block a group writes.
    fn block(self) -> u32 {
        match self {
            Filter::Nis => BLOCK,
            Filter::Crisp | Filter::CityDetail | Filter::Clear => CITY_BLOCK,
        }
    }
}

fn filter(hdr: bool) -> Filter {
    static CITY: OnceLock<bool> = OnceLock::new();
    if !hdr {
        Filter::Nis
    } else if *CITY.get_or_init(|| larp_core::switch::on("COGNAC_CITY_DETAIL")) {
        Filter::CityDetail
    } else if crate::cardmem::city().is_some_and(|c| c.fine()) {
        // (The profile may be taken in the menu while the title runs.)
        Filter::Clear
    } else {
        Filter::Crisp
    }
}

const NIS_MAIN: &str = include_str!("nis/NIS_Main.hlsl");
const NIS_SCALER: &str = include_str!("nis/NIS_Scaler.h");

/// `NISOptimizer` (`NIS_Config.h`) for sharpening alone on NVIDIA's cards:
/// 32 by 32 pixels to a group of 128 threads.
const BLOCK: u32 = 32;
const THREADS: u32 = 128;

/// Views in our heap, used as a ring: a pass writes two (our texture's
/// shader view, the output's unordered access view), which last until its
/// list has run.
const VIEWS: u32 = 64;

/// The first subresource, as a barrier's range.
const FIRST: [u32; 6] = [0; 6];

/// Why the pass was given up for the run.
static GIVEN_UP: OnceLock<String> = OnceLock::new();
/// The frame of the last DLSS evaluation ([`evaluated`]; 0: none yet) and
/// whether it was HDR.
static LAST_DLSS: AtomicU64 = AtomicU64::new(0);
static HDR: AtomicBool = AtomicBool::new(false);
/// Passes recorded since the last report; textures of ours made for the
/// output since the start.
static PASSES: AtomicU64 = AtomicU64::new(0);
static MADE: AtomicU64 = AtomicU64::new(0);

fn give_up(why: String) {
    if GIVEN_UP.set(why.clone()).is_ok() {
        tracing::warn!("sharpening: post-DLSS filter given up for the run; DLSS's picture is not sharpened: {why}");
    }
}

/// `NISConfig` (`NIS_Config.h`), the shader's constants in their order
/// (read by the shader alone, from the bytes).
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Config {
    detect_ratio: f32,
    detect_thres: f32,
    min_contrast_ratio: f32,
    ratio_norm: f32,
    contrast_boost: f32,
    eps: f32,
    sharp_start_y: f32,
    sharp_scale_y: f32,
    sharp_strength_min: f32,
    sharp_strength_scale: f32,
    sharp_limit_min: f32,
    sharp_limit_scale: f32,
    scale: [f32; 2],
    dst_norm: [f32; 2],
    src_norm: [f32; 2],
    input_viewport: [u32; 4],
    output_viewport: [u32; 4],
    reserved: [f32; 2],
}

/// The constants' 32-bit values.
const CONSTANTS: u32 = (size_of::<Config>() / 4) as u32;
const _: () = assert!(CONSTANTS == 28);

/// `NVSharpenUpdateConfig` (`NIS_Config.h`) for the whole of a `width` x
/// `height` texture, sharpness `sharpness`, linear HDR (`hdr`) or SDR.
fn config(sharpness: f32, width: u32, height: u32, hdr: bool) -> Config {
    let slider = sharpness.clamp(0.0, 1.0) - 0.5;
    // Different scales below and above the middle: 0 sharpens nothing, 1
    // not too much.
    let (max_scale, min_scale, limit_scale) = if slider >= 0.0 { (1.25, 1.25, 1.25) } else { (1.75, 1.0, 1.0) };
    let (detect_thres, min_contrast, max_contrast, start_y, end_y) =
        if hdr { (32.0 / 1024.0, 1.5, 5.0, 0.3, 0.5) } else { (64.0 / 1024.0, 2.0, 10.0, 0.45, 0.9) };
    let (strength_min, strength_max, limit_min, limit_max) = if hdr {
        (
            (0.4 + slider * min_scale * 1.1f32).max(0.0),
            2.2 + slider * max_scale * 1.8,
            (0.10 + slider * limit_scale * 0.28f32).max(0.06),
            0.6 + slider * limit_scale * 0.6,
        )
    } else {
        (
            (0.4 + slider * min_scale * 1.2f32).max(0.0),
            1.6 + slider * max_scale * 1.8,
            (0.14 + slider * limit_scale * 0.32f32).max(0.1),
            0.5 + slider * limit_scale * 0.6,
        )
    };
    let norm = [1.0 / width as f32, 1.0 / height as f32];
    Config {
        detect_ratio: 2.0 * 1127.0 / 1024.0,
        detect_thres,
        min_contrast_ratio: min_contrast,
        ratio_norm: 1.0 / (max_contrast - min_contrast),
        contrast_boost: 1.0,
        eps: 1.0 / 255.0,
        sharp_start_y: start_y,
        sharp_scale_y: 1.0 / (end_y - start_y),
        sharp_strength_min: strength_min,
        sharp_strength_scale: strength_max - strength_min,
        sharp_limit_min: limit_min,
        sharp_limit_scale: limit_max - limit_min,
        scale: [1.0, 1.0],
        dst_norm: norm,
        src_norm: norm,
        input_viewport: [0, 0, width, height],
        output_viewport: [0, 0, width, height],
        reserved: [sharpness.clamp(0.0, 1.0), 0.0],
    }
}

/// The shader's source: NIS's options ahead of its main file, its header
/// in the place the main file includes it.
fn source(filter: Filter) -> String {
    match filter {
        Filter::CityDetail => return CITY_DETAIL.to_owned(),
        Filter::Crisp => return CRISP.to_owned(),
        Filter::Clear => return CLEAR.to_owned(),
        Filter::Nis => {}
    }
    // (NIS is the SDR mode's alone.)
    let hdr = false;
    let options = format!(
        "#define NIS_SCALER 0\n#define NIS_HDR_MODE {}\n#define NIS_CLAMP_OUTPUT {}\n#define NIS_BLOCK_WIDTH {BLOCK}\n\
         #define NIS_BLOCK_HEIGHT {BLOCK}\n#define NIS_THREAD_GROUP_SIZE {THREADS}\n",
        u8::from(hdr),
        u8::from(!hdr)
    );
    options + &NIS_MAIN.replacen("#include \"NIS_Scaler.h\"", NIS_SCALER, 1)
}

/// What the pass records with: the heap of its views, the root signature,
/// a pipeline for each filter (made at its first pass, None if it could not
/// be), and our texture.
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    pipelines: [OnceLock<Option<ID3D12PipelineState>>; FILTERS],
    copy: Mutex<Option<ID3D12Resource>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| Pass::new(device).map_err(|e| give_up(format!("its heap or root signature ({e})"))).ok())
        .as_ref()
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = |kind, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        // t0, then u0.
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1)];
        let params = [
            crate::host::root_param_constants(0, CONSTANTS),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        // s0: NIS's `samplerLinearClamp`.
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: the description points at the live parameters, ranges and
        // sampler; the blob's bytes are used before it is dropped; plain
        // heap creation and queries.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                pipelines: [const { OnceLock::new() }; FILTERS],
                copy: Mutex::new(None),
            })
        }
    }

    /// The pipeline of `filter`.
    fn pipeline(&self, device: &ID3D12Device, filter: Filter) -> Option<&ID3D12PipelineState> {
        self.pipelines[filter as usize]
            .get_or_init(|| {
                let made = self.make(device, filter);
                made.map_err(|e| give_up(format!("its pipeline, {} ({e})", filter.name()))).ok()
            })
            .as_ref()
    }

    fn make(&self, device: &ID3D12Device, filter: Filter) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let code = crate::host::compile(&source(filter), s!("main"), s!("cs_5_1"))?;
        // SAFETY: the description points at the live code and root
        // signature through the call.
        unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
        }
    }

    /// Our texture for DLSS to write in the output's place, of `desc` (the
    /// output's, at the upscaled size): the one there is if it has that
    /// size and format, else a new one in the common layout, with unordered
    /// access.
    fn copy(&self, device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC, hdr: bool) -> Option<ID3D12Resource> {
        let mut copy = self.copy.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = copy.as_ref() {
            // SAFETY: a live resource.
            let d = unsafe { c.GetDesc() };
            if (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format) {
                return Some(c.clone());
            }
        }
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || desc.DepthOrArraySize != 1 || desc.SampleDesc.Count != 1 {
            give_up(format!("the output is no plain 2D texture ({desc:?})"));
            return None;
        }
        if !usable(device, desc.Format) {
            give_up(format!("the output's format {} cannot be sampled and stored by shaders on this host", desc.Format.0));
            return None;
        }
        let made_desc = D3D12_RESOURCE_DESC {
            MipLevels: 1,
            Alignment: 0,
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            // DLSS writes it through an unordered access view.
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..*desc
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a texture; the common state is the
        // common layout.
        let result = unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &made_desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut made,
            )
        };
        let made = match (result, made) {
            (Ok(()), Some(t)) => t,
            (result, _) => {
                give_up(format!(
                    "our texture for DLSS's picture ({}x{} upscaled, format {}: {result:?})",
                    desc.Width, desc.Height, desc.Format.0
                ));
                return None;
            }
        };
        crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &made);
        crate::residency::set_resource(device, &made, crate::residency::Priority::Critical);
        MADE.fetch_add(1, Relaxed);
        tracing::info!(
            size = format_args!("{}x{}", desc.Width, desc.Height),
            format = desc.Format.0,
            mode = if hdr { "linear HDR" } else { "SDR" },
            strength = strength(),
            filter = filter(hdr).name(),
            "sharpening: post-DLSS filter"
        );
        *copy = Some(made.clone());
        Some(made)
    }
}

/// Whether shaders on the host can sample `format` and store to it through
/// a typed unordered access view.
fn usable(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: format, ..Default::default() };
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
        && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0
}

/// Whether an upscale size fits the output DLSS writes it into: none of
/// it empty, none larger than the output (DLSS would refuse the dispatch).
fn fits(upscale: [u32; 2], output: &D3D12_RESOURCE_DESC) -> bool {
    upscale[0] != 0 && upscale[1] != 0 && u64::from(upscale[0]) <= output.Width && upscale[1] <= output.Height
}

/// A DLSS evaluation readied for the pass behind it ([`ahead`]): our
/// texture, which DLSS writes in the title's output's place, and all the
/// pass needs, found before the evaluation: once DLSS has written our
/// texture, nothing stands between it and NIS's writing the output.
pub(crate) struct Ahead {
    texture: ID3D12Resource,
    /// The host texture of the title's output.
    output: ID3D12Resource,
    host: &'static crate::host::Host,
    pass: &'static Pass,
    pipeline: &'static ID3D12PipelineState,
    desc: D3D12_RESOURCE_DESC,
    strength: f32,
    hdr: bool,
    filter: Filter,
}

impl Ahead {
    /// What DLSS writes: our texture, in the unordered access layout.
    pub(crate) fn texture(&self) -> *mut c_void {
        self.texture.as_raw()
    }
}

/// Ahead of a DLSS evaluation recorded into `list` (`crate::dlss`
/// `dispatch`) whose output is `output` (the host texture of the title's
/// output), in linear HDR (`hdr`, the context's FFX_HDR) or not: where a
/// strength is asked and the pass can run, our texture for DLSS to write
/// in the output's place, taken to the unordered access layout, kept by
/// the list. NIS then writes the output from it ([`after`]). None: DLSS
/// writes the output, and nothing is sharpened.
///
/// DLSS writes `upscale` (the dispatch's upscale size) from the output's
/// origin, which may be less than the output: our texture is that size, so
/// NIS reads only what DLSS wrote and writes that much of the output, and,
/// in whole blocks of 32 by 32, as much past it up to the next multiple of
/// 32 (the picture's edge, sampled clamped, sharpened); the rest of the
/// output keeps what it had, as with DLSS alone. (Before, the whole output
/// was copied and sharpened.)
pub(crate) fn ahead(list: &HostList, output: *mut c_void, hdr: bool, upscale: [u32; 2]) -> Option<Ahead> {
    let strength = strength();
    if strength <= 0.0 || GIVEN_UP.get().is_some() {
        return None;
    }
    // SAFETY: the host texture of the title's output, alive while the
    // title's resource is, through this call.
    let output = unsafe { ID3D12Resource::from_raw_borrowed(&output) }?;
    let host = crate::host::host()?;
    let pass = pass(&host.device)?;
    let filter = filter(hdr);
    let pipeline = pass.pipeline(&host.device, filter)?;
    // SAFETY: a live resource.
    let desc = unsafe { output.GetDesc() };
    if !fits(upscale, &desc) {
        return None;
    }
    let desc = D3D12_RESOURCE_DESC { Width: u64::from(upscale[0]), Height: upscale[1], ..desc };
    let texture = pass.copy(&host.device, &desc, hdr)?;
    // From the common layout it rests in, behind the previous pass's read.
    let to_write = crate::barriers::texture(
        &texture,
        FIRST,
        [SYNC_ALL, SYNC_ALL],
        [ACCESS_COMMON, ACCESS_UNORDERED_ACCESS],
        [LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS],
    );
    crate::barriers::record_textures(&list.list, &[to_write]);
    list.keep(&texture);
    Some(Ahead { texture, output: output.clone(), host, pass, pipeline, desc, strength, hdr, filter })
}

/// Behind the DLSS evaluation [`ahead`] readied, into `list`: our texture
/// back to the common layout, which holds the shader's read; where the
/// evaluation `succeeded`, NIS reads it and writes the title's output (in
/// the unordered access layout), and the title's state is set again by its
/// next draw or dispatch.
pub(crate) fn after(list: &HostList, state: &mut crate::draw::State, ahead: Ahead, succeeded: bool) {
    let Ahead { texture: copy, output, host, pass, pipeline, desc, strength, hdr, filter } = ahead;
    // Behind DLSS's writes, ahead of NIS's read (or the next evaluation's
    // barrier, where it failed).
    let to_read = crate::barriers::texture(
        &copy,
        FIRST,
        [SYNC_ALL, SYNC_ALL],
        [ACCESS_UNORDERED_ACCESS, ACCESS_COMMON],
        [LAYOUT_UNORDERED_ACCESS, LAYOUT_COMMON],
    );
    crate::barriers::record_textures(&list.list, &[to_read]);
    if !succeeded {
        return;
    }
    evaluated(hdr);
    let (width, height) = (desc.Width as u32, desc.Height);
    let constants = config(strength, width, height, hdr);
    let slot = pass.next.fetch_add(1, Relaxed) % (VIEWS / 2) * 2;
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + at) * pass.step) as usize };
    let read = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    };
    let block = filter.block();
    crate::cardzones::own(
        list,
        match filter {
            Filter::Nis => "layer: NIS sharpening of DLSS's picture",
            Filter::Crisp => "layer: sharpening of DLSS's picture",
            Filter::CityDetail => "layer: Cognac City Detail",
            Filter::Clear => "layer: sharpening of DLSS's picture at two sizes",
        },
    );
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "Post-DLSS sharpening: DLSS's picture in our texture, sharpened into the output".to_owned());
    let l = &list.list;
    // SAFETY: an open list; slots of our heap; the output, live, and our
    // texture, which the list keeps ([`ahead`]); our heap, root signature
    // and pipeline, live as long as the process; constants of the root
    // signature's count.
    unsafe {
        host.device.CreateShaderResourceView(&copy, Some(&read), cpu(0));
        crate::shows::wrote(cpu(0), Some(&copy), "as NIS's view of the upscaled picture DLSS wrote for it");
        host.device.CreateUnorderedAccessView(&output, None::<&ID3D12Resource>, Some(&write), cpu(1));
        crate::shows::wrote(cpu(1), Some(&output), "as NIS's view of the title's upscaled picture");
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(pipeline);
        l.SetComputeRoot32BitConstants(0, CONSTANTS, (&raw const constants).cast(), 0);
        l.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) });
        l.Dispatch(width.div_ceil(block), height.div_ceil(block), 1);
    }
    state.after_foreign(list);
    PASSES.fetch_add(1, Relaxed);
}

/// A DLSS evaluation succeeded, in linear HDR (`hdr`) or not (for the
/// menu's status).
pub(crate) fn evaluated(hdr: bool) {
    LAST_DLSS.store(crate::frame::current().max(1), Relaxed);
    HDR.store(hdr, Relaxed);
}

/// For the settings menu: which sharpener runs, or why none.
pub fn status() -> String {
    if strength() <= 0.0 {
        return larp_core::i18n::text("status.sharpen_off").to_owned();
    }
    if let Some(why) = GIVEN_UP.get() {
        return larp_core::i18n::format("status.sharpen_nis_failed", &[why]);
    }
    match crate::dlss::upscaler() {
        crate::dlss::DLSS if LAST_DLSS.load(Relaxed) != 0 => {
            match filter(HDR.load(Relaxed)) {
                Filter::CityDetail => return "Cognac City Detail (HDR)".to_owned(),
                Filter::Crisp => return format!("RCAS ({})", larp_core::i18n::text("status.sharpen_mode_hdr")),
                Filter::Clear => return format!("Cognac Clear ({})", larp_core::i18n::text("status.sharpen_mode_hdr")),
                Filter::Nis => {}
            }
            let mode = "SDR";
            larp_core::i18n::format("status.sharpen_nis_mode", &[&mode])
        }
        crate::dlss::DLSS => larp_core::i18n::text("status.sharpen_nis").to_owned(),
        crate::dlss::FSR => larp_core::i18n::text("status.sharpen_fsr").to_owned(),
        _ => larp_core::i18n::text("status.sharpen_title_unsupported").to_owned(),
    }
}

/// The report's line (diagnostics builds), once DLSS has evaluated.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if LAST_DLSS.load(Relaxed) == 0 {
        return;
    }
    tracing::debug!(
        "  sharpening (post-DLSS) per frame: {:.2} passes; strength {:.2}; since the start {} textures made \
         for DLSS to write in the output's place{}",
        PASSES.swap(0, Relaxed) as f64 / frames,
        strength(),
        MADE.load(Relaxed),
        GIVEN_UP.get().map_or(String::new(), |why| format!("; given up: {why}")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn city_detail_compiles_with_the_runtime_compiler() {
        use windows::core::s;
        assert_eq!(std::mem::offset_of!(Config, output_viewport) + 8, 96);
        assert_eq!(std::mem::offset_of!(Config, reserved), 104);
        let params = config(0.4, 2560, 1440, true);
        assert_eq!(params.output_viewport, [0, 0, 2560, 1440]);
        assert_eq!(params.reserved[0], 0.4);
        crate::host::compile(CITY_DETAIL, s!("main"), s!("cs_5_1")).unwrap();
    }

    #[test]
    fn the_linear_mode_sharpens_by_ratios_and_compiles() {
        use windows::core::s;
        crate::host::compile(CRISP, s!("main"), s!("cs_5_1")).unwrap();
        assert_eq!(filter(false), Filter::Nis);
        assert_eq!(Filter::Crisp.block(), 16);
        // It reads the constants where the shared structure has them.
        assert!(CRISP.contains("extent : packoffset(c6.x)") && CRISP.contains("amount : packoffset(c6.z)"));
    }

    #[test]
    fn the_filter_of_two_sizes_compiles_and_reads_the_shared_constants() {
        use windows::core::s;
        crate::host::compile(CLEAR, s!("main"), s!("cs_5_1")).unwrap();
        assert_eq!(Filter::Clear.block(), 16);
        assert!(CLEAR.contains("numthreads(16, 16, 1)"));
        assert!(CLEAR.contains("extent : packoffset(c6.x)") && CLEAR.contains("amount : packoffset(c6.z)"));
        // A pipeline of its own for each.
        assert_eq!([Filter::Nis, Filter::Crisp, Filter::CityDetail, Filter::Clear].map(|f| f as usize), [0, 1, 2, 3]);
        assert_eq!(FILTERS, 4);
    }

    fn output(width: u64, height: u32) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC { Width: width, Height: height, ..Default::default() }
    }

    #[test]
    fn upscale_fits_only_inside_the_output() {
        assert!(fits([2560, 1440], &output(2560, 1440)));
        assert!(fits([1920, 1080], &output(2560, 1440)));
        assert!(!fits([2561, 1440], &output(2560, 1440)));
        assert!(!fits([2560, 1441], &output(2560, 1440)));
        assert!(!fits([0, 1440], &output(2560, 1440)));
        assert!(!fits([2560, 0], &output(2560, 1440)));
    }

    /// `clear.hlsl` worked out here, for one pixel of `src` (`width` wide).
    fn clear_of(src: &[[f32; 4]], width: usize, x: usize, y: usize, amount: f32) -> [f32; 4] {
        let height = src.len() / width;
        let at = |dx: i32, dy: i32| {
            let x = (x as i32 + dx).clamp(0, width as i32 - 1) as usize;
            let y = (y as i32 + dy).clamp(0, height as i32 - 1) as usize;
            let c = src[y * width + x];
            let light = 0.25 * c[0] + 0.5 * c[1] + 0.25 * c[2];
            if light.is_finite() { light.max(0.0).sqrt() } else { 0.0 }
        };
        let step = |from: f32, to: f32, v: f32| {
            let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let whole = src[y * width + x];
        let e = at(0, 0);
        let cross = [at(0, -1), at(-1, 0), at(1, 0), at(0, 1)];
        let corner = [at(-1, -1), at(1, -1), at(-1, 1), at(1, 1)];
        let far = [at(0, -2), at(-2, 0), at(2, 0), at(0, 2)].iter().sum::<f32>() * 0.25;
        let all = || cross.iter().chain(&corner).copied().chain([e]);
        let (low, high) = (all().fold(f32::MAX, f32::min), all().fold(0.0, f32::max));
        if high <= 1e-6 || e <= 1e-6 {
            return whole;
        }
        let (cross, corner) = (cross.iter().sum::<f32>() * 0.25, corner.iter().sum::<f32>() * 0.25);
        let (range, contrast) = (high - low, (high - low) / high);
        let much = step(0.006, 0.03, contrast) * (1.0 - 0.4 * step(0.4, 1.0, contrast));
        let near = e - (2.0 * cross + corner) / 3.0;
        let wide = 0.4 * e + 0.4 * cross + 0.2 * corner - far;
        let made = (e + 0.5 * amount * much * (1.4 * near + 2.0 * wide)).clamp((low - 0.05 * range).max(0.0), high + 0.05 * range);
        let ratio = (made * made / (e * e)).min(3.0);
        let of = |c: f32| if c.is_finite() { c.max(0.0) * ratio + c.min(0.0) } else { c };
        [of(whole[0]), of(whole[1]), of(whole[2]), whole[3]]
    }

    /// A picture for [`clear_of`]: a wall with grain, an edge two pixels soft,
    /// lines a pixel wide, a dark corner, one pixel below zero and one that
    /// is no number; all of it times `light`.
    fn drawn(width: usize, height: usize, light: f32) -> Vec<[f32; 4]> {
        let mut seed = 0x9E37_79B9_u32;
        let mut picture: Vec<[f32; 4]> = (0..width * height)
            .map(|i| {
                let (x, y) = ((i % width) as f32, i / width);
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let grain = 1.0 + 0.004 * (seed % 1000) as f32 / 1000.0;
                let edge = ((x - 0.5 * width as f32) / 4.0 + 0.5).clamp(0.0, 1.0);
                let line = if y % 9 == 4 && x > 0.75 * width as f32 { 0.6 } else { 0.0 };
                let v = (0.18 + 1.6 * edge + line) * grain * light;
                let v = if x < 6.0 && y < 6 { 0.0 } else { v };
                [v, 0.8 * v, 0.6 * v, 0.5]
            })
            .collect();
        picture[width * 20 + 20] = [-0.1 * light, 0.3 * light, 0.2 * light, 1.0];
        picture[width * 24 + 40] = [f32::NAN, 0.3 * light, 0.2 * light, 1.0];
        picture
    }

    #[test]
    fn the_filter_of_two_sizes_sharpens_an_edge_and_leaves_grain_and_light_alone() {
        const W: usize = 64;
        let picture = drawn(W, 48, 1.0);
        let light = |c: [f32; 4]| 0.25 * c[0] + 0.5 * c[1] + 0.25 * c[2];
        let row = 30;
        let before: Vec<f32> = (0..W).map(|x| light(picture[row * W + x])).collect();
        let after: Vec<f32> = (0..W).map(|x| light(clear_of(&picture, W, x, row, 0.5))).collect();
        // Steeper in the middle of the edge.
        let steep = |v: &[f32]| (28..36).map(|x| v[x + 1] - v[x]).fold(0.0, f32::max);
        assert!(steep(&after) > steep(&before) * 1.15, "{} {}", steep(&before), steep(&after));
        // No halo: past the edge's two ends by no more than a tenth of what there is.
        let (low, high) = (before.iter().copied().fold(f32::MAX, f32::min), before.iter().copied().fold(0.0, f32::max));
        assert!(after.iter().all(|&v| v >= low * 0.9 && v <= high * 1.1));
        // The wall's grain (0.4 %) is not lifted.
        for x in 8..24 {
            assert!((after[x] / before[x] - 1.0).abs() < 1e-3, "{x}: {} {}", before[x], after[x]);
        }
        // The same picture in any light, and unchanged at no strength.
        let bright = drawn(W, 48, 900.0);
        for x in 24..44 {
            let v = light(clear_of(&bright, W, x, row, 0.5)) / 900.0;
            assert!((v / after[x] - 1.0).abs() < 1e-3, "{x}: {v} {}", after[x]);
            assert_eq!(clear_of(&picture, W, x, row, 0.0), picture[row * W + x]);
        }
    }

    /// `clear.hlsl` on the card against [`clear_of`], pixel by pixel, and
    /// what it takes of the card at 2560x1440 beside `crisp.hlsl`:
    /// `cargo test --release -p larp-gpu --lib -- --ignored the_filter_of_two_sizes_on --nocapture`.
    #[test]
    #[ignore = "requires a D3D12 device with typed stores"]
    fn the_filter_of_two_sizes_on_this_card_is_the_one_worked_out_here() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
        const SMALL: [usize; 2] = [320, 192];
        const RUNS: u32 = 40;
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain device creation.
        unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.expect("D3D12CreateDevice");
        let device = device.expect("a device");
        let pass = Pass::new(&device).expect("the pass's objects");
        let made = |kind: D3D12_HEAP_TYPE, desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES| {
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let mut r: Option<ID3D12Resource> = None;
            // SAFETY: plain creation.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut r) }.expect("a resource");
            r.expect("a resource")
        };
        let texture = |size: [usize; 2], format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES| {
            made(D3D12_HEAP_TYPE_DEFAULT, &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: size[0] as u64,
                Height: size[1] as u32,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            }, state)
        };
        let buffer = |kind: D3D12_HEAP_TYPE, bytes: usize, state: D3D12_RESOURCE_STATES| {
            made(kind, &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            }, state)
        };
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        // A row of the small picture is a multiple of 256 bytes.
        let row = SMALL[0] * 16;
        assert_eq!(row % 256, 0);
        let picture = drawn(SMALL[0], SMALL[1], 2.5);
        let up = buffer(D3D12_HEAP_TYPE_UPLOAD, row * SMALL[1], D3D12_RESOURCE_STATE_GENERIC_READ);
        let down = buffer(D3D12_HEAP_TYPE_READBACK, row * SMALL[1], D3D12_RESOURCE_STATE_COPY_DEST);
        let ticks = buffer(D3D12_HEAP_TYPE_READBACK, 32 * RUNS as usize, D3D12_RESOURCE_STATE_COPY_DEST);
        let (from, to) = (texture(SMALL, FORMAT, D3D12_RESOURCE_STATE_COPY_DEST), texture(SMALL, FORMAT, write));
        const FULL: [usize; 2] = [2560, 1440];
        let hdr = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let (full_from, full_to) = (texture(FULL, hdr, read), texture(FULL, hdr, write));
        let at = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let laid = |buffer: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: FORMAT,
                        Width: SMALL[0] as u32,
                        Height: SMALL[1] as u32,
                        Depth: 1,
                        RowPitch: row as u32,
                    },
                },
            },
        };
        // SAFETY: objects of the test's own, alive until the queue has run
        // the one list; mapped buffers are read and written within their bytes.
        let (out, took) = unsafe {
            let mut map = std::ptr::null_mut();
            up.Map(0, None, Some(&mut map)).expect("mapped");
            std::ptr::copy_nonoverlapping(picture.as_ptr().cast::<u8>(), map.cast(), row * SMALL[1]);
            up.Unmap(0, None);
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .expect("a queue");
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).expect("a list");
            let mut stamps: Option<ID3D12QueryHeap> = None;
            device
                .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 4 * RUNS, NodeMask: 0 }, &mut stamps)
                .expect("a timestamp heap");
            let stamps = stamps.expect("a timestamp heap");
            let crisp = pass.pipeline(&device, Filter::Crisp).expect("the filter of one size");
            let clear = pass.pipeline(&device, Filter::Clear).expect("the filter of two sizes");
            let run = |slot: u32, pipeline: &ID3D12PipelineState, read: &ID3D12Resource, write: &ID3D12Resource, size: [usize; 2]| {
                let cpu = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + n) * pass.step) as usize };
                device.CreateShaderResourceView(read, None, cpu(0));
                device.CreateUnorderedAccessView(write, None::<&ID3D12Resource>, None, cpu(1));
                let constants = config(0.5, size[0] as u32, size[1] as u32, true);
                list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
                list.SetComputeRootSignature(&pass.root);
                list.SetPipelineState(pipeline);
                list.SetComputeRoot32BitConstants(0, CONSTANTS, (&raw const constants).cast(), 0);
                list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) });
                list.Dispatch((size[0] as u32).div_ceil(16), (size[1] as u32).div_ceil(16), 1);
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
            };
            list.CopyTextureRegion(&at(&from), 0, 0, 0, &laid(&up), None);
            list.ResourceBarrier(&[crate::host::transition(&from, D3D12_RESOURCE_STATE_COPY_DEST, read)]);
            run(0, clear, &from, &to, SMALL);
            list.ResourceBarrier(&[crate::host::transition(&to, write, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyTextureRegion(&laid(&down), 0, 0, 0, &at(&to), None);
            for n in 0..RUNS {
                for (k, pipeline) in [crisp, clear].into_iter().enumerate() {
                    let q = 4 * n + 2 * k as u32;
                    list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, q);
                    run(2 + 2 * k as u32, pipeline, &full_from, &full_to, FULL);
                    list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, q + 1);
                }
            }
            list.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4 * RUNS, &ticks, 0);
            list.Close().expect("closed");
            queue.ExecuteCommandLists(&[Some(list.cast().expect("a command list"))]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
            queue.Signal(&fence, 1).expect("signalled");
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while fence.GetCompletedValue() < 1 {
                assert!(std::time::Instant::now() < until, "the list did not run");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            device.GetDeviceRemovedReason().expect("the device is there");
            down.Map(0, None, Some(&mut map)).expect("mapped");
            let out = std::slice::from_raw_parts(map.cast::<[f32; 4]>(), SMALL[0] * SMALL[1]).to_vec();
            down.Unmap(0, None);
            ticks.Map(0, None, Some(&mut map)).expect("mapped");
            let t = std::slice::from_raw_parts(map.cast::<u64>(), 4 * RUNS as usize).to_vec();
            ticks.Unmap(0, None);
            let hz = queue.GetTimestampFrequency().expect("a frequency") as f64;
            let median = |k: usize| {
                let mut ms: Vec<f64> = t.chunks_exact(4).map(|c| c[2 * k + 1].saturating_sub(c[2 * k]) as f64 * 1e3 / hz).collect();
                ms.sort_by(f64::total_cmp);
                ms[ms.len() / 2]
            };
            (out, [median(0), median(1)])
        };
        let mut worst = 0.0f32;
        for y in 0..SMALL[1] {
            for x in 0..SMALL[0] {
                let (is, should) = (out[y * SMALL[0] + x], clear_of(&picture, SMALL[0], x, y, 0.5));
                for (a, b) in is.iter().zip(should) {
                    if b.is_nan() {
                        assert!(a.is_nan(), "{x} {y}: {is:?} for {should:?}");
                        continue;
                    }
                    worst = worst.max((a - b).abs() / b.abs().max(1e-3));
                    assert!((a - b).abs() <= 2e-3 * b.abs().max(1e-3), "{x} {y}: {is:?} for {should:?}");
                }
            }
        }
        eprintln!(
            "{} pixels alike, the farthest by {:.4} %; at 2560x1440 one size {:.3} ms, two sizes {:.3} ms",
            out.len(), worst * 100.0, took[0], took[1]
        );
    }

    /// What the copy of DLSS's picture that [`ahead`] does away with costs
    /// the card, against the two barriers of our texture in its place: the
    /// copy's barriers and `CopyTextureRegion` as the pass recorded them
    /// before, of a 2560x1440 R16G16B16A16_FLOAT output (the title's at
    /// 1440p, linear HDR) holding noise (a picture of zeros compresses, and
    /// its copy runs faster than the card's memory could carry a picture),
    /// timed by timestamps on a direct queue of a device of its own,
    /// alternated, after a warm-up of the card's clocks:
    /// `cargo test --release -p larp-gpu --lib -- --ignored copy_of_dlss --nocapture`.
    ///
    /// The barriers' figure is a floor: here nothing is in flight for them
    /// to wait on, and nothing writes our texture between them. In a frame,
    /// the first drains the title's work ahead of DLSS (where no barrier of
    /// ours stood before), and the second DLSS's writes (as the copy's first
    /// barrier did). A game A/B under `COGNAC_CARD_TIMES` sums the stretches
    /// `layer: upscaler (DLSS)`, `layer: DLSS upscaling` and `layer: NIS
    /// sharpening of DLSS's picture` (which held the copy before).
    #[test]
    #[ignore = "benchmark: requires a D3D12 device with enhanced barriers"]
    fn copy_of_dlss_picture_against_the_barriers_in_its_place() {
        use crate::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE};
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        const RUNS: u32 = 60;
        const WARM: u32 = 1000;
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain device creation.
        unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.expect("D3D12CreateDevice");
        let device = device.expect("a device");
        let texture = |flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 2560,
                Height: 1440,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                Flags: flags,
                Alignment: 0,
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain creation of a texture.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }
                .expect("a texture");
            made.expect("a texture")
        };
        // The title's output, in the unordered access layout; the copy the
        // pass made of it; our texture DLSS writes now.
        let output = texture(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let copy = texture(D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COMMON);
        let ours = texture(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON);
        let stamps = 4 * RUNS;
        let back_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: u64::from(stamps) * 8,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        // Noise for the output (xorshift64), through an upload buffer.
        let bytes = 2560 * 1440 * 8;
        let upload = {
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC { Width: bytes as u64, ..back_desc };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain creation of a buffer.
            unsafe {
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut made)
            }
            .expect("an upload buffer");
            let made = made.expect("an upload buffer");
            let mut at = std::ptr::null_mut();
            // SAFETY: a mapped upload buffer of `bytes` bytes, written whole
            // before it is unmapped.
            unsafe {
                made.Map(0, None, Some(&mut at)).expect("mapped");
                let words = std::slice::from_raw_parts_mut(at.cast::<u64>(), bytes / 8);
                let mut x = 0x9E37_79B9_7F4A_7C15_u64;
                for w in words {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    *w = x;
                }
                made.Unmap(0, None);
            }
            made
        };
        let location = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // SAFETY: plain object creation and queries; each list is closed
        // before it runs and its run is over before it is reset; the
        // textures, heap and buffer outlive the runs; the read-back buffer
        // holds `stamps` timestamps.
        let (ticks, frequency): (Vec<u64>, u64) = unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .expect("a queue");
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).expect("a list");
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
            let mut heap: Option<ID3D12QueryHeap> = None;
            device
                .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: stamps, NodeMask: 0 }, &mut heap)
                .expect("a timestamp heap");
            let heap = heap.expect("a timestamp heap");
            let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let mut back: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(&readback, D3D12_HEAP_FLAG_NONE, &back_desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back)
                .expect("a read-back buffer");
            let back = back.expect("a read-back buffer");
            let run = |value: u64| {
                list.Close().expect("closed");
                queue.ExecuteCommandLists(&[Some(list.cast().expect("a command list"))]);
                queue.Signal(&fence, value).expect("signalled");
                let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
                while fence.GetCompletedValue() < value {
                    assert!(std::time::Instant::now() < until, "the list did not run");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            };
            let old_pass = || {
                let [output_there, output_back] =
                    crate::barriers::around(&output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_SOURCE);
                let [copy_there, copy_back] = crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_COPY_DEST);
                crate::barriers::record_textures(&list, &[output_there, copy_there]);
                list.CopyTextureRegion(&location(&copy), 0, 0, 0, &location(&output), None);
                crate::barriers::record_textures(&list, &[output_back, copy_back]);
            };
            let new_pass = || {
                let to_write = crate::barriers::texture(
                    &ours,
                    FIRST,
                    [SYNC_ALL, SYNC_ALL],
                    [ACCESS_COMMON, ACCESS_UNORDERED_ACCESS],
                    [LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS],
                );
                let to_read = crate::barriers::texture(
                    &ours,
                    FIRST,
                    [SYNC_ALL, SYNC_ALL],
                    [ACCESS_UNORDERED_ACCESS, ACCESS_COMMON],
                    [LAYOUT_UNORDERED_ACCESS, LAYOUT_COMMON],
                );
                crate::barriers::record_textures(&list, &[to_write]);
                crate::barriers::record_textures(&list, &[to_read]);
            };
            let [fill_there, fill_back] = crate::barriers::around(&output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_DEST);
            let noise = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&upload),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                            Width: 2560,
                            Height: 1440,
                            Depth: 1,
                            RowPitch: 2560 * 8,
                        },
                    },
                },
            };
            crate::barriers::record_textures(&list, &[fill_there]);
            list.CopyTextureRegion(&location(&output), 0, 0, 0, &noise, None);
            crate::barriers::record_textures(&list, &[fill_back]);
            for _ in 0..WARM {
                old_pass();
            }
            run(1);
            allocator.Reset().expect("reset");
            list.Reset(&allocator, None).expect("reset");
            for i in 0..RUNS {
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 4 * i);
                old_pass();
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 4 * i + 1);
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 4 * i + 2);
                new_pass();
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 4 * i + 3);
            }
            list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, stamps, &back, 0);
            run(2);
            let frequency = queue.GetTimestampFrequency().expect("a timestamp frequency");
            let mut at = std::ptr::null_mut();
            back.Map(0, None, Some(&mut at)).expect("mapped");
            let ticks = std::slice::from_raw_parts(at.cast::<u64>(), stamps as usize).to_vec();
            back.Unmap(0, None);
            (ticks, frequency)
        };
        // Nanoseconds between a run's two timestamps (the ticks themselves,
        // counted from the card's start, would overflow scaled first).
        let median = |first: usize| {
            let mut ns: Vec<u64> = (0..RUNS as usize)
                .map(|i| {
                    let ticks = ticks[4 * i + first + 1].saturating_sub(ticks[4 * i + first]);
                    (u128::from(ticks) * 1_000_000_000 / u128::from(frequency)) as u64
                })
                .collect();
            ns.sort_unstable();
            (ns[ns.len() / 2], ns[0], ns[ns.len() - 1])
        };
        let (old, new) = (median(0), median(2));
        eprintln!(
            "copy of a 2560x1440 R16G16B16A16_FLOAT picture of noise with its 4 barriers: median {:.3} ms (min {:.3}, \
             max {:.3}; {:.0} GB/s read and written); the 2 barriers of our texture in its place: median {:.3} ms (min \
             {:.3}, max {:.3}); {RUNS} runs each",
            old.0 as f64 / 1e6,
            old.1 as f64 / 1e6,
            old.2 as f64 / 1e6,
            2.0 * bytes as f64 / old.0 as f64,
            new.0 as f64 / 1e6,
            new.1 as f64 / 1e6,
            new.2 as f64 / 1e6,
        );
        assert!(old.0 > new.0, "the copy costs more than two barriers");
    }
}
