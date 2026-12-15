//! Sharpening of the upscaled picture, one strength for whichever upscaler
//! answers the title's (the layer's settings, [`ask`]): FSR sharpens with
//! its own RCAS, given the strength in its dispatch (`crate::fsr`); DLSS
//! has no sharpening of its own, so a pass of ours runs on DLSS's output,
//! in the title's list where the dispatch stands: NVIDIA Image Scaling in
//! its sharpen-only mode, or AMD's RCAS ([`ask_sharpener`]). With the
//! title's own upscaler nothing is sharpened.
//!
//! The title sharpens neither: its FidelityFX dispatch asks for none (the
//! FSR object's sharpness, 0 from its constructor), and its own sharpening
//! pass runs only below upscaler mode 2, so never with TAA2 (6) or
//! FidelityFX (7). Off
//! by default, as on the console.
//!
//! # The pass ([`ahead`], [`after`])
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
//! In a dark scene most of the picture is under that threshold and is not
//! sharpened at all (4 to 8 % of a model picture at 0.02 is, 80 % at 0.5).
//!
//! # RCAS (`sharpen/rcas.hlsl`)
//!
//! The second filter has no such threshold: the same picture k times as
//! bright comes out k times as bright, sharpened the same (adapted from
//! VODKA v0.7.4, which replaced NIS with it; the shader's comment says what
//! is ours). It takes the pass as NIS does: the same two views, root
//! signature and constants, no texture or copy of its own. It is milder: on a
//! model picture as soft as an upscaler's it raises the finest detail 1.2,
//! 1.7 and 2.3 times at 0.4, 0.8 and 1, at every exposure; NIS at 0.4 does
//! 1.7 times at an exposure of 0.02, 2.2 and 2.3 at 0.1 and 0.5 and 1.4 at 2.
//! So RCAS at 1 is about NIS at 0.4 in a mid-bright scene.
//!
//! The plan for the choice (`upscaler_sharpener`, NIS by default): the owner
//! compares the two in game on one spot, in the dark and by day, at strengths
//! that match. RCAS becomes the default if it is at least as sharp without
//! more shimmer; if not, it goes and NIS stays alone.
//!
//! A failure (the host's objects, a format the host cannot sample or store)
//! is said once and gives the pass up for the run: the picture stays as DLSS
//! made it. One of a filter's own (the compiler) gives that filter up alone.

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

/// The sharpeners asked for by number ([`ask_sharpener`]; the settings'
/// `upscaler_sharpener`).
pub const NIS: u32 = 0;
pub const RCAS: u32 = 1;

static SHARPENER: AtomicU32 = AtomicU32::new(NIS);

/// Asks for the filter of DLSS's picture, [`NIS`] or [`RCAS`] (any other
/// number is NIS); taken at the next dispatch.
pub fn ask_sharpener(which: u32) {
    SHARPENER.store(if which == RCAS { RCAS } else { NIS }, Relaxed);
}

/// A filter that can take the pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    /// NVIDIA Image Scaling, sharpening alone.
    Nis,
    /// AMD FidelityFX RCAS.
    Rcas,
    /// The city profile's own, linear HDR only (`COGNAC_CITY_DETAIL=1`).
    CityDetail,
}

// The alternate filters occupy the existing post-DLSS pass. No extra
// texture, queue submission or copy. Keep SDR and stock profiles on NIS.
const CITY_DETAIL: &str = include_str!("city_detail.hlsl");
const RCAS_SHADER: &str = include_str!("sharpen/rcas.hlsl");

fn city_detail_on() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| larp_core::switch::on("COGNAC_CITY_DETAIL"))
}

/// The filter that runs where `asked` is asked for ([`ask_sharpener`]):
/// `city` (`COGNAC_CITY_DETAIL=1`) puts the city's in its place in linear HDR
/// (`hdr`), whichever it is.
fn filter_for(asked: u32, hdr: bool, city: bool) -> Filter {
    match asked {
        _ if hdr && city => Filter::CityDetail,
        RCAS => Filter::Rcas,
        _ => Filter::Nis,
    }
}

/// The filter that runs now on DLSS's picture, in linear HDR (`hdr`) or not.
fn filter(hdr: bool) -> Filter {
    filter_for(SHARPENER.load(Relaxed), hdr, city_detail_on())
}

impl Filter {
    /// Its name, in the log and the menu.
    fn name(self) -> &'static str {
        match self {
            Filter::Nis => "NVIDIA Image Scaling",
            Filter::Rcas => "AMD RCAS",
            Filter::CityDetail => "Cognac City Detail",
        }
    }

    /// The side of the pixels a group of it takes.
    fn block(self) -> u32 {
        match self {
            Filter::Nis => BLOCK,
            Filter::Rcas => 8,
            Filter::CityDetail => 16,
        }
    }

    /// What its card time goes under (`crate::cardzones`).
    fn card_name(self) -> &'static str {
        match self {
            Filter::Nis => "layer: NIS sharpening of DLSS's picture",
            Filter::Rcas => "layer: RCAS sharpening of DLSS's picture",
            Filter::CityDetail => "layer: Cognac City Detail",
        }
    }

    /// Where [`Pass::pipelines`] has its pipeline of the linear HDR mode
    /// (`hdr`) or the SDR one.
    fn index(self, hdr: bool) -> usize {
        self as usize * 2 + usize::from(hdr)
    }

    /// Why it was given up for the run, if it was.
    fn given_up(self) -> Option<&'static str> {
        FILTER_GIVEN_UP[self as usize].get().map(String::as_str)
    }
}

const FILTERS: usize = 3;

/// The end of the line that names the filter that runs: that it runs in
/// place of the one chosen. Nothing with none chosen, where the line is what
/// it was before there was a choice.
fn stands_in(filter: Filter, asked: u32) -> &'static str {
    match (filter, asked) {
        (Filter::CityDetail, RCAS) => " in place of AMD RCAS, which upscaler_sharpener asks for (COGNAC_CITY_DETAIL=1)",
        _ => "",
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

/// Why the pass was given up for the run, and why a filter alone was (by
/// [`Filter`]).
static GIVEN_UP: OnceLock<String> = OnceLock::new();
static FILTER_GIVEN_UP: [OnceLock<String>; FILTERS] = [const { OnceLock::new() }; FILTERS];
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

/// `filter` cannot run: given up for the run, the other ones not.
fn give_up_filter(filter: Filter, why: String) {
    if FILTER_GIVEN_UP[filter as usize].set(why.clone()).is_ok() {
        tracing::warn!("sharpening: {} given up for the run; DLSS's picture is not sharpened by it: {why}", filter.name());
    }
}

/// `NISConfig` (`NIS_Config.h`), the shader's constants in their order
/// (read by the shader alone, from the bytes). The other filters read two
/// of them: the output's size and the strength (`reserved`).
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

/// The shader's source of `filter`: NIS's options ahead of its main file,
/// its header in the place the main file includes it; RCAS's mode ahead of
/// its file.
fn source(filter: Filter, hdr: bool) -> String {
    match filter {
        Filter::Nis => {}
        Filter::Rcas => return format!("#define SHARPEN_HDR {}\n{RCAS_SHADER}", u8::from(hdr)),
        Filter::CityDetail => return CITY_DETAIL.to_owned(),
    }
    let options = format!(
        "#define NIS_SCALER 0\n#define NIS_HDR_MODE {}\n#define NIS_CLAMP_OUTPUT {}\n#define NIS_BLOCK_WIDTH {BLOCK}\n\
         #define NIS_BLOCK_HEIGHT {BLOCK}\n#define NIS_THREAD_GROUP_SIZE {THREADS}\n",
        u8::from(hdr),
        u8::from(!hdr)
    );
    options + &NIS_MAIN.replacen("#include \"NIS_Scaler.h\"", NIS_SCALER, 1)
}

/// What the pass records with: the heap of its views, the root signature,
/// a pipeline for each filter and mode (SDR, linear HDR; made at its first
/// pass, None if it could not be), and our texture, with what was last said
/// of the pass.
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    pipelines: [OnceLock<Option<ID3D12PipelineState>>; 2 * FILTERS],
    copy: Mutex<Ours>,
}

/// Our texture, and what the log was last told runs on it.
#[derive(Default)]
struct Ours {
    texture: Option<ID3D12Resource>,
    said: Option<Said>,
}

/// What the log's line names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Said {
    filter: Filter,
    asked: u32,
    hdr: bool,
    size: (u64, u32),
    format: i32,
    /// The strength, as an `f32`'s bits.
    strength: u32,
}

impl Said {
    /// Whether the log is told, `last` the last it was: the first pass, and a
    /// change of the filter, the mode, the size or the format. One of the
    /// strength too while another filter than the first is asked for: the two
    /// are compared in the game at strengths that match, and the settings
    /// menu's changes are in no other line. With NIS a change of the strength
    /// says nothing, as ever.
    fn is_news(&self, last: Option<Said>) -> bool {
        last.is_none_or(|last| {
            let strength = if self.asked == NIS { last.strength } else { self.strength };
            last != Said { strength, ..*self }
        })
    }

    /// The line: which filter runs on DLSS's picture, and how.
    fn say(&self) {
        tracing::info!(
            size = format_args!("{}x{}", self.size.0, self.size.1),
            format = self.format,
            mode = if self.hdr { "linear HDR" } else { "SDR" },
            strength = f32::from_bits(self.strength),
            filter = self.filter.name(),
            "sharpening: post-DLSS filter{}",
            stands_in(self.filter, self.asked)
        );
    }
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
                pipelines: [const { OnceLock::new() }; 2 * FILTERS],
                copy: Mutex::new(Ours::default()),
            })
        }
    }

    /// The pipeline of `filter` in the linear HDR mode (`hdr`) or the SDR
    /// one.
    fn pipeline(&self, device: &ID3D12Device, filter: Filter, hdr: bool) -> Option<&ID3D12PipelineState> {
        self.pipelines[filter.index(hdr)]
            .get_or_init(|| {
                let made = self.make(device, filter, hdr);
                made.map_err(|e| give_up_filter(filter, format!("its pipeline, HDR {hdr} ({e})"))).ok()
            })
            .as_ref()
    }

    fn make(&self, device: &ID3D12Device, filter: Filter, hdr: bool) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let code = crate::host::compile(&source(filter, hdr), s!("main"), s!("cs_5_1"))?;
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
    /// access. `now` is what runs on it, for the log ([`Said::is_news`]).
    fn copy(&self, device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC, now: Said) -> Option<ID3D12Resource> {
        let mut ours = self.copy.lock().unwrap_or_else(|e| e.into_inner());
        let there = ours.texture.as_ref().filter(|c| {
            // SAFETY: a live resource.
            let d = unsafe { c.GetDesc() };
            (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format)
        });
        let texture = match there {
            Some(c) => c.clone(),
            None => {
                let made = Self::texture(device, desc)?;
                ours.texture = Some(made.clone());
                made
            }
        };
        if now.is_news(ours.said) {
            ours.said = Some(now);
            now.say();
        }
        Some(texture)
    }

    /// A new texture of `desc`'s size and format for [`Pass::copy`].
    fn texture(device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC) -> Option<ID3D12Resource> {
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
        Some(made)
    }

    /// Records the pass into `list`: `pipeline` reads `from` and writes as
    /// much of `to` (both of `format`) as `constants` say the picture is, in
    /// groups of `block` by `block` pixels, through views in the two slots
    /// of our heap at `slot`.
    ///
    /// # Safety
    /// An open list of the pass's device; `from` readable by its shaders and
    /// `to` in the unordered access state where the list stands, both alive
    /// until it has run; no list still to run uses the two slots.
    #[allow(clippy::too_many_arguments)]
    unsafe fn record(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        pipeline: &ID3D12PipelineState,
        [from, to]: [&ID3D12Resource; 2],
        format: DXGI_FORMAT,
        slot: u32,
        constants: &Config,
        block: u32,
    ) {
        let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + ((slot + at) * self.step) as usize };
        let read = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
            },
        };
        let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
        };
        let [_, _, width, height] = constants.output_viewport;
        // SAFETY: the caller's list and textures; slots of our heap; our
        // heap, root signature and pipeline, live as long as the pass;
        // constants of the root signature's count.
        unsafe {
            device.CreateShaderResourceView(from, Some(&read), cpu(0));
            device.CreateUnorderedAccessView(to, None::<&ID3D12Resource>, Some(&write), cpu(1));
            list.SetDescriptorHeaps(&[Some(self.views.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(pipeline);
            list.SetComputeRoot32BitConstants(0, CONSTANTS, std::ptr::from_ref(constants).cast(), 0);
            list.SetComputeRootDescriptorTable(
                1,
                D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu + u64::from(slot * self.step) },
            );
            list.Dispatch(width.div_ceil(block), height.div_ceil(block), 1);
        }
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
/// texture, nothing stands between it and the filter's writing the output.
pub(crate) struct Ahead {
    texture: ID3D12Resource,
    /// The host texture of the title's output.
    output: ID3D12Resource,
    host: &'static crate::host::Host,
    pass: &'static Pass,
    pipeline: &'static ID3D12PipelineState,
    /// The filter `pipeline` is of: one asked for since is the next
    /// dispatch's.
    filter: Filter,
    desc: D3D12_RESOURCE_DESC,
    strength: f32,
    hdr: bool,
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
/// the list. The filter then writes the output from it ([`after`]). None:
/// DLSS writes the output, and nothing is sharpened.
///
/// DLSS writes `upscale` (the dispatch's upscale size) from the output's
/// origin, which may be less than the output: our texture is that size, so
/// the filter reads only what DLSS wrote and writes that much of the output,
/// and, NIS in whole blocks of 32 by 32, as much past it up to the next
/// multiple of 32 (the picture's edge, sampled clamped, sharpened); the rest
/// of the output keeps what it had, as with DLSS alone. (Before, the whole
/// output was copied and sharpened.)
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
    let asked = SHARPENER.load(Relaxed);
    let filter = filter_for(asked, hdr, city_detail_on());
    let pipeline = pass.pipeline(&host.device, filter, hdr)?;
    // SAFETY: a live resource.
    let desc = unsafe { output.GetDesc() };
    if !fits(upscale, &desc) {
        return None;
    }
    let desc = D3D12_RESOURCE_DESC { Width: u64::from(upscale[0]), Height: upscale[1], ..desc };
    let now = Said {
        filter,
        asked,
        hdr,
        size: (desc.Width, desc.Height),
        format: desc.Format.0,
        strength: strength.to_bits(),
    };
    let texture = pass.copy(&host.device, &desc, now)?;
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
    Some(Ahead { texture, output: output.clone(), host, pass, pipeline, filter, desc, strength, hdr })
}

/// Behind the DLSS evaluation [`ahead`] readied, into `list`: our texture
/// back to the common layout, which holds the shader's read; where the
/// evaluation `succeeded`, the filter reads it and writes the title's output
/// (in the unordered access layout), and the title's state is set again by
/// its next draw or dispatch.
pub(crate) fn after(list: &HostList, state: &mut crate::draw::State, ahead: Ahead, succeeded: bool) {
    let Ahead { texture: copy, output, host, pass, pipeline, filter, desc, strength, hdr } = ahead;
    // Behind DLSS's writes, ahead of the filter's read (or the next
    // evaluation's barrier, where it failed).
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
    let constants = config(strength, desc.Width as u32, desc.Height, hdr);
    let slot = pass.next.fetch_add(1, Relaxed) % (VIEWS / 2) * 2;
    crate::cardzones::own(list, filter.card_name());
    #[cfg(feature = "diagnostics")]
    list.note_op(|| format!("Post-DLSS sharpening ({}): DLSS's picture in our texture, sharpened into the output", filter.name()));
    // SAFETY: an open list; the output, live, in the unordered access layout
    // the title hands it in, and our texture, which the list keeps
    // ([`ahead`]), in the common layout; the ring's slots, whose lists of
    // half a ring ago have run.
    unsafe {
        pass.record(&host.device, &list.list, pipeline, [&copy, &output], desc.Format, slot, &constants, filter.block());
    }
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + at) * pass.step) as usize };
    crate::shows::wrote(cpu(0), Some(&copy), "as the sharpener's view of the upscaled picture DLSS wrote for it");
    crate::shows::wrote(cpu(1), Some(&output), "as the sharpener's view of the title's upscaled picture");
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
    let hdr = HDR.load(Relaxed);
    let filter = filter(hdr);
    status_of(
        strength(),
        GIVEN_UP.get().map(String::as_str).or(filter.given_up()),
        crate::dlss::upscaler(),
        (LAST_DLSS.load(Relaxed) != 0).then_some(hdr),
        filter,
    )
}

/// [`status`] at strength `strength`, the pass or its filter `given_up`, with
/// `upscaler` answering; `evaluated`: DLSS has made a picture, in linear HDR
/// or not; `filter` runs on it.
fn status_of(strength: f32, given_up: Option<&str>, upscaler: u32, evaluated: Option<bool>, filter: Filter) -> String {
    use larp_core::i18n::{format, text};
    if strength <= 0.0 {
        return text("status.sharpen_off").to_owned();
    }
    match (upscaler, given_up) {
        (crate::dlss::DLSS, None) => {}
        (crate::dlss::FSR, _) => return text("status.sharpen_fsr").to_owned(),
        (crate::dlss::DLSS, Some(why)) => return format("status.sharpen_failed", &[&filter.name(), &why]),
        _ => return text("status.sharpen_title_unsupported").to_owned(),
    }
    match evaluated {
        None => format("status.sharpen_filter", &[&filter.name()]),
        Some(true) if filter == Filter::CityDetail => format("status.sharpen_city", &[&filter.name()]),
        Some(hdr) => {
            let mode = if hdr { text("status.sharpen_mode_hdr") } else { "SDR" };
            format("status.sharpen_filter_mode", &[&filter.name(), &mode])
        }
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
mod shader_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_asked_for_runs_unless_the_citys_takes_linear_hdr() {
        for hdr in [false, true] {
            assert_eq!(filter_for(NIS, hdr, false), Filter::Nis);
            assert_eq!(filter_for(RCAS, hdr, false), Filter::Rcas);
            // No other number is a filter's.
            assert_eq!(filter_for(7, hdr, false), Filter::Nis);
        }
        for asked in [NIS, RCAS] {
            assert_eq!(filter_for(asked, true, true), Filter::CityDetail);
            assert_eq!(filter_for(asked, false, true), filter_for(asked, false, false));
        }
    }

    /// The log's line says when the filter chosen is not the one that runs,
    /// and with none chosen it is the line it was.
    #[test]
    fn the_line_says_that_the_citys_filter_takes_the_chosen_ones_place() {
        assert_eq!(stands_in(Filter::Nis, NIS), "");
        assert_eq!(stands_in(Filter::CityDetail, NIS), "");
        assert_eq!(stands_in(Filter::Rcas, RCAS), "");
        let said = stands_in(Filter::CityDetail, RCAS);
        assert!(said.contains(Filter::Rcas.name()) && said.contains("COGNAC_CITY_DETAIL=1"), "{said}");
    }

    /// A switch of the filter is said, either way; the strength only while
    /// another filter than the first is asked for.
    #[test]
    fn the_log_follows_what_runs_and_is_as_it_was_with_nis() {
        let nis = Said {
            filter: Filter::Nis,
            asked: NIS,
            hdr: true,
            size: (2560, 1440),
            format: DXGI_FORMAT_R16G16B16A16_FLOAT.0,
            strength: 0.4f32.to_bits(),
        };
        let rcas = Said { filter: Filter::Rcas, asked: RCAS, ..nis };
        for now in [nis, rcas] {
            assert!(now.is_news(None));
            assert!(!now.is_news(Some(now)));
            for other in [
                Said { hdr: false, ..now },
                Said { size: (3840, 2160), ..now },
                Said { format: DXGI_FORMAT_R11G11B10_FLOAT.0, ..now },
            ] {
                assert!(other.is_news(Some(now)) && now.is_news(Some(other)));
            }
        }
        assert!(rcas.is_news(Some(nis)) && nis.is_news(Some(rcas)));
        let stronger = |said: Said| Said { strength: 1f32.to_bits(), ..said };
        assert!(!stronger(nis).is_news(Some(nis)));
        assert!(stronger(rcas).is_news(Some(rcas)));
        // The city's filter in RCAS's place: the choice itself is said.
        let city = Said { filter: Filter::CityDetail, ..nis };
        assert!(Said { asked: RCAS, ..city }.is_news(Some(city)));
    }

    /// The menu names the filter that runs, never another one.
    #[test]
    fn the_status_names_the_filter_that_runs() {
        use crate::dlss::{DLSS, FSR, OWN};
        let names = [Filter::Nis, Filter::Rcas, Filter::CityDetail].map(Filter::name);
        for filter in [Filter::Nis, Filter::Rcas, Filter::CityDetail] {
            for evaluated in [None, Some(true), Some(false)] {
                for given_up in [None, Some("no compiler")] {
                    let said = status_of(0.4, given_up, DLSS, evaluated, filter);
                    let named: Vec<_> = names.iter().filter(|n| said.contains(**n)).collect();
                    assert_eq!(named, [&filter.name()], "{said}");
                    assert_eq!(said.contains("no compiler"), given_up.is_some(), "{said}");
                }
            }
            // Nothing of it where it does not run: off, under FSR (which
            // sharpens by itself), with the title's own upscaler.
            for said in [
                status_of(0.0, None, DLSS, Some(true), filter),
                status_of(0.4, None, FSR, Some(true), filter),
                status_of(0.4, None, OWN, Some(true), filter),
            ] {
                assert!(names.iter().all(|n| !said.contains(n)), "{said}");
            }
        }
        // The city's says that it runs in place of the choice.
        assert!(status_of(0.4, None, DLSS, Some(true), Filter::CityDetail).contains("COGNAC_CITY_DETAIL=1"));
    }

    #[test]
    fn each_filter_and_mode_has_a_pipeline_of_its_own() {
        let mut at: Vec<usize> = [Filter::Nis, Filter::Rcas, Filter::CityDetail]
            .iter()
            .flat_map(|f| [f.index(false), f.index(true)])
            .collect();
        at.sort_unstable();
        assert_eq!(at, (0..2 * FILTERS).collect::<Vec<_>>());
    }

    #[test]
    fn every_filter_compiles_in_both_modes_with_the_runtime_compiler() {
        use windows::core::s;
        for filter in [Filter::Nis, Filter::Rcas, Filter::CityDetail] {
            for hdr in [false, true] {
                crate::host::compile(&source(filter, hdr), s!("main"), s!("cs_5_1"))
                    .unwrap_or_else(|e| panic!("{}, HDR {hdr}: {e}", filter.name()));
            }
        }
    }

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
