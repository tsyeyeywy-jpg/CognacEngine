//! Real-time SDR & HDR10/scRGB color grading pass (`settings.ini` + F10 + Launcher).
//!
//! When disabled or when every control sits at its exact default value, [`active`]
//! returns `false` and the presentation path executes its untouched `CopyResource`
//! fast path with zero GPU overhead. When active, [`record`] replaces that
//! `CopyResource` with a single fullscreen-triangle pixel shader of identical
//! 1x memory bandwidth (<0.05 ms on RTX 3060) supporting:
//! - SDR (`R8G8B8A8_UNORM`, `B8G8R8A8_UNORM`, non-HDR `R10G10B10A2_UNORM`)
//! - HDR10 PQ / BT.2020 (`R10G10B10A2_UNORM` when `hdr::hdr_active()`)
//! - scRGB linear (`R16G16B16A16_FLOAT`)

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// Identifiers for every individual live color-grading control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Enabled,
    Exposure,
    Brightness,
    Contrast,
    Gamma,
    Shadows,
    Highlights,
    BlackLevel,
    Saturation,
    Vibrance,
    Temperature,
    Tint,
    RedGain,
    GreenGain,
    BlueGain,
    Clarity,
    HdrKnee,
}

impl Control {
    pub const fn default_f32(self) -> f32 {
        match self {
            Self::Enabled => 0.0,
            Self::Exposure
            | Self::Brightness
            | Self::Shadows
            | Self::Highlights
            | Self::BlackLevel
            | Self::Vibrance
            | Self::Temperature
            | Self::Tint
            | Self::Clarity
            | Self::HdrKnee => 0.0,
            Self::Contrast
            | Self::Gamma
            | Self::Saturation
            | Self::RedGain
            | Self::GreenGain
            | Self::BlueGain => 1.0,
        }
    }

    pub const fn range(self) -> (f32, f32) {
        match self {
            Self::Enabled => (0.0, 1.0),
            Self::Exposure => (-2.0, 2.0),
            Self::Brightness => (-0.5, 0.5),
            Self::Contrast => (0.5, 2.0),
            Self::Gamma => (0.5, 2.0),
            Self::Shadows => (-0.5, 1.0),
            Self::Highlights => (-0.5, 1.0),
            Self::BlackLevel => (-0.2, 0.2),
            Self::Saturation => (0.0, 2.0),
            Self::Vibrance => (-1.0, 1.0),
            Self::Temperature => (-1.0, 1.0),
            Self::Tint => (-1.0, 1.0),
            Self::RedGain | Self::GreenGain | Self::BlueGain => (0.5, 1.5),
            Self::Clarity | Self::HdrKnee => (0.0, 1.0),
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static EXPOSURE: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static BRIGHTNESS: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static CONTRAST: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static GAMMA: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static SHADOWS: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static HIGHLIGHTS: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static BLACK_LEVEL: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static SATURATION: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static VIBRANCE: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static TEMPERATURE: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static TINT: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static RED_GAIN: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static GREEN_GAIN: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static BLUE_GAIN: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static CLARITY: AtomicU32 = AtomicU32::new(0.0f32.to_bits());
static HDR_KNEE: AtomicU32 = AtomicU32::new(0.0f32.to_bits());

/// Cached fast flag: `true` iff `ENABLED` is on AND at least one parameter
/// deviates from its neutral identity value.
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn load_f32(slot: &AtomicU32) -> f32 {
    f32::from_bits(slot.load(Ordering::Relaxed))
}

fn recompute_active() {
    if !ENABLED.load(Ordering::Relaxed) {
        ACTIVE.store(false, Ordering::Release);
        return;
    }
    let eps = 1e-4f32;
    let non_neutral = (load_f32(&EXPOSURE)).abs() > eps
        || (load_f32(&BRIGHTNESS)).abs() > eps
        || (load_f32(&CONTRAST) - 1.0).abs() > eps
        || (load_f32(&GAMMA) - 1.0).abs() > eps
        || (load_f32(&SHADOWS)).abs() > eps
        || (load_f32(&HIGHLIGHTS)).abs() > eps
        || (load_f32(&BLACK_LEVEL)).abs() > eps
        || (load_f32(&SATURATION) - 1.0).abs() > eps
        || (load_f32(&VIBRANCE)).abs() > eps
        || (load_f32(&TEMPERATURE)).abs() > eps
        || (load_f32(&TINT)).abs() > eps
        || (load_f32(&RED_GAIN) - 1.0).abs() > eps
        || (load_f32(&GREEN_GAIN) - 1.0).abs() > eps
        || (load_f32(&BLUE_GAIN) - 1.0).abs() > eps
        || (load_f32(&CLARITY)).abs() > eps
        || (load_f32(&HDR_KNEE)).abs() > eps;
    ACTIVE.store(non_neutral, Ordering::Release);
}

/// Updates a single color-grading control live (`None` restores its default).
pub fn set(control: Control, value: Option<f64>) {
    let v = match value {
        Some(n) if n.is_finite() => {
            let (lo, hi) = control.range();
            (n as f32).clamp(lo, hi)
        }
        _ => control.default_f32(),
    };
    match control {
        Control::Enabled => ENABLED.store(v >= 0.5, Ordering::Relaxed),
        Control::Exposure => EXPOSURE.store(v.to_bits(), Ordering::Relaxed),
        Control::Brightness => BRIGHTNESS.store(v.to_bits(), Ordering::Relaxed),
        Control::Contrast => CONTRAST.store(v.to_bits(), Ordering::Relaxed),
        Control::Gamma => GAMMA.store(v.to_bits(), Ordering::Relaxed),
        Control::Shadows => SHADOWS.store(v.to_bits(), Ordering::Relaxed),
        Control::Highlights => HIGHLIGHTS.store(v.to_bits(), Ordering::Relaxed),
        Control::BlackLevel => BLACK_LEVEL.store(v.to_bits(), Ordering::Relaxed),
        Control::Saturation => SATURATION.store(v.to_bits(), Ordering::Relaxed),
        Control::Vibrance => VIBRANCE.store(v.to_bits(), Ordering::Relaxed),
        Control::Temperature => TEMPERATURE.store(v.to_bits(), Ordering::Relaxed),
        Control::Tint => TINT.store(v.to_bits(), Ordering::Relaxed),
        Control::RedGain => RED_GAIN.store(v.to_bits(), Ordering::Relaxed),
        Control::GreenGain => GREEN_GAIN.store(v.to_bits(), Ordering::Relaxed),
        Control::BlueGain => BLUE_GAIN.store(v.to_bits(), Ordering::Relaxed),
        Control::Clarity => CLARITY.store(v.to_bits(), Ordering::Relaxed),
        Control::HdrKnee => HDR_KNEE.store(v.to_bits(), Ordering::Relaxed),
    }
    recompute_active();
}

/// Resets every color-grading control to its default value.
pub fn reset_all() {
    for c in [
        Control::Enabled,
        Control::Exposure,
        Control::Brightness,
        Control::Contrast,
        Control::Gamma,
        Control::Shadows,
        Control::Highlights,
        Control::BlackLevel,
        Control::Saturation,
        Control::Vibrance,
        Control::Temperature,
        Control::Tint,
        Control::RedGain,
        Control::GreenGain,
        Control::BlueGain,
        Control::Clarity,
        Control::HdrKnee,
    ] {
        set(c, None);
    }
}

/// Whether the color-grading pass should run on the next present.
/// Returns `false` when disabled or all parameters are neutral (0.00 ms overhead).
#[inline]
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

/// Status string shown in the in-game F10 menu.
pub fn status() -> String {
    if active() {
        if crate::hdr::hdr_active() {
            "Active (HDR10 PQ single-pass grading)".into()
        } else {
            "Active (SDR single-pass grading)".into()
        }
    } else if ENABLED.load(Ordering::Relaxed) {
        "On (all values at default, zero GPU cost)".into()
    } else {
        "Off (zero GPU cost)".into()
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ShaderParams {
    exposure: f32,
    brightness: f32,
    contrast: f32,
    gamma: f32,
    shadows: f32,
    highlights: f32,
    black_level: f32,
    saturation: f32,
    vibrance: f32,
    temperature: f32,
    tint: f32,
    red_gain: f32,
    green_gain: f32,
    blue_gain: f32,
    clarity: f32,
    hdr_knee: f32,
    paper_white_nits: f32,
    peak_nits: f32,
    src_mode: u32,
    dst_mode: u32,
    flags: u32,
}

const PARAM_DWORDS: u32 = (size_of::<ShaderParams>() / 4) as u32;
const _: () = assert!(PARAM_DWORDS == 21);

const SOURCE: &str = r#"
Texture2D<float4> src_tex : register(t0);
SamplerState lin_samp : register(s0);

cbuffer Params : register(b0) {
    float p_exposure;
    float p_brightness;
    float p_contrast;
    float p_gamma;
    float p_shadows;
    float p_highlights;
    float p_black_level;
    float p_saturation;
    float p_vibrance;
    float p_temperature;
    float p_tint;
    float p_red_gain;
    float p_green_gain;
    float p_blue_gain;
    float p_clarity;
    float p_hdr_knee;
    float p_paper_white;
    float p_peak_nits;
    uint  p_src_mode; // 0 = SDR gamma 2.2, 1 = HDR10 PQ BT.2020, 2 = scRGB linear
    uint  p_dst_mode; // 0 = SDR gamma 2.2, 1 = HDR10 PQ BT.2020, 2 = scRGB linear
    uint  p_flags;    // bit 0 = 1:1 Load(), bit 1 = src SRV is already linear (_SRGB)
};

struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};

Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    c.at = float4(c.uv.x * 2.0 - 1.0, 1.0 - c.uv.y * 2.0, 0.0, 1.0);
    return c;
}

float3 pq_to_linear_nits(float3 pq) {
    float3 p = pow(saturate(pq), 1.0 / 78.84375);
    float3 num = max(p - 0.8359375, 0.0);
    float3 den = max(18.8515625 - 18.6875 * p, 1e-5);
    return pow(num / den, 1.0 / 0.1593017578125) * 10000.0;
}

float3 linear_nits_to_pq(float3 nits) {
    float3 y = saturate(nits / 10000.0);
    float3 p = pow(y, 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}

float4 grade_ps(Corner c) : SV_Target {
    float4 col = ((p_flags & 1u) != 0u)
        ? src_tex.Load(int3(int2(c.at.xy), 0))
        : src_tex.Sample(lin_samp, c.uv);

    float paper = max(p_paper_white, 80.0);
    float3 luma_w = (p_src_mode == 1u || p_dst_mode == 1u)
        ? float3(0.2627, 0.6780, 0.0593)
        : float3(0.2126, 0.7152, 0.0722);

    // 1. Decode to normalized linear light (1.0 = SDR white / HDR paper white).
    float3 lin;
    if (p_src_mode == 1u) {
        lin = pq_to_linear_nits(col.rgb) / paper;
    } else if (p_src_mode == 2u) {
        lin = max(col.rgb, 0.0) * (80.0 / paper);
    } else if ((p_flags & 2u) != 0u) {
        lin = max(col.rgb, 0.0);
    } else {
        lin = pow(saturate(col.rgb), 2.2);
    }

    // 2. White balance (Temperature + Tint) & RGB channel gains (luma-balanced).
    float3 wb = float3(
        1.0 + p_temperature * 0.18 + p_tint * 0.08,
        1.0 - p_tint * 0.14,
        1.0 - p_temperature * 0.18 + p_tint * 0.08
    );
    float wb_luma = max(dot(wb, luma_w), 0.2);
    wb = (wb / wb_luma) * float3(p_red_gain, p_green_gain, p_blue_gain);
    lin = max(lin * wb, 0.0);

    // 3. Linear exposure (EV).
    lin *= exp2(p_exposure);

    // 4. Shadow lift (daylight recovery) & Highlight recovery in linear space.
    float y0 = dot(lin, luma_w);
    if (abs(p_shadows) > 1e-4) {
        float py = pow(saturate(y0), 0.454545);
        float sw = pow(max(1.0 - py, 0.0), 2.2);
        float lift = p_shadows * 0.32 * sw;
        if (y0 > 1e-4) {
            lin *= max((y0 + lift) / y0, 0.0);
        } else if (lift > 0.0) {
            lin += lift * 0.22;
        }
    }
    if (abs(p_highlights) > 1e-4) {
        float hw = (p_dst_mode == 0u) ? pow(saturate(y0), 2.0) : smoothstep(0.5, 2.5, y0);
        lin *= max(1.0 + p_highlights * 0.35 * hw, 0.1);
    }

    // 5. Perceptual tone shaping: Black level, Brightness, Gamma, Contrast, Clarity.
    float3 t = pow(max(lin, 0.0), 0.45454545);
    t = max(t + p_black_level * 0.15 + p_brightness * 0.30, 0.0);
    t = pow(max(t, 0.0), 1.0 / max(p_gamma, 0.1));
    t = max((t - 0.46) * p_contrast + 0.46, 0.0);

    if (p_clarity > 1e-4) {
        // Subtle filmic S-curve micro-contrast + daylight haze removal on [0, 1] range.
        float3 u = saturate(t);
        float3 scurve = u * u * (3.0 - 2.0 * u);
        float3 delta = (scurve - u) * (p_clarity * 0.45);
        // Dark-channel inspired micro-dehaze without crushing shadows
        float min_c = min(u.r, min(u.g, u.b));
        float haze = min_c * (1.0 - min_c) * (p_clarity * 0.10);
        t = max(t + delta - haze, 0.0);
    }

    lin = pow(max(t, 0.0), 2.2);

    // 6. Saturation & skin-safe Smart Vibrance.
    float y1 = dot(lin, luma_w);
    lin = max(lerp(y1.xxx, lin, p_saturation), 0.0);

    if (abs(p_vibrance) > 1e-4) {
        float mx = max(lin.r, max(lin.g, lin.b));
        float mn = min(lin.r, min(lin.g, lin.b));
        float sat_est = (mx > 1e-4) ? saturate((mx - mn) / mx) : 0.0;
        float vib = 1.0 + p_vibrance * (1.0 - sat_est) * 0.85;
        float y2 = dot(lin, luma_w);
        lin = max(lerp(y2.xxx, lin, vib), 0.0);
    }

    // 7. HDR soft-knee highlight compression toward display peak nits.
    if (p_dst_mode != 0u && p_hdr_knee > 1e-4) {
        float peak = max(p_peak_nits / paper, 1.5);
        float knee = lerp(peak * 0.90, peak * 0.55, p_hdr_knee);
        float mc = max(lin.r, max(lin.g, lin.b));
        if (mc > knee) {
            float over = mc - knee;
            float room = max(peak - knee, 0.05);
            float compressed = knee + room * (over / (over + room));
            lin *= compressed / mc;
        }
    }

    // 8. Re-encode to output swapchain color space.
    float3 out_rgb;
    if (p_dst_mode == 1u) {
        out_rgb = linear_nits_to_pq(lin * paper);
    } else if (p_dst_mode == 2u) {
        out_rgb = lin * (paper / 80.0);
    } else {
        out_rgb = pow(saturate(lin), 0.45454545);
    }
    return float4(out_rgb, col.a);
}
"#;

const VIEWS: u32 = 64;
const RTVS: u32 = 64;

struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    rtvs: ID3D12DescriptorHeap,
    rtv_cpu: usize,
    rtv_step: u32,
    rtv_next: AtomicU32,
    root: ID3D12RootSignature,
    made: Mutex<Vec<(i32, Option<ID3D12PipelineState>)>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| match Pass::new(device) {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::warn!(error = %e, "colorgrade: could not initialize pass; grading skipped");
            None
        }
    })
    .as_ref()
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &range,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: PARAM_DWORDS,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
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
            let rtvs: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: RTVS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                NodeMask: 0,
            })?;
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                rtv_cpu: rtvs.GetCPUDescriptorHandleForHeapStart().ptr,
                rtv_step: device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV),
                rtvs,
                rtv_next: AtomicU32::new(0),
                root,
                made: Mutex::default(),
            })
        }
    }

    fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, pso)) = made.iter().find(|m| m.0 == format.0) {
            return pso.clone();
        }
        let pso = match self.make(device, format) {
            Ok(p) => Some(p),
            Err(e) => {
                tracing::warn!(error = %e, format = format.0, "colorgrade: pipeline creation failed");
                None
            }
        };
        made.push((format.0, pso.clone()));
        pso
    }

    fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
        let ps = crate::host::compile(SOURCE, s!("grade_ps"), s!("ps_5_1"))?;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
            pShaderBytecode: bytes.as_ptr().cast(),
            BytecodeLength: bytes.len(),
        };
        let mut blending = D3D12_BLEND_DESC::default();
        blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: false.into(),
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
        targets[0] = format;
        unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                VS: code(&vs[..]),
                PS: code(&ps[..]),
                BlendState: blending,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: targets,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            device.CreateGraphicsPipelineState(&desc)
        }
    }
}

/// Returns `true` if `dst` can legally be bound as a render target and `src`
/// can legally be bound as a 2D shader resource view.
pub(crate) fn can_grade(dst: &ID3D12Resource, src: &ID3D12Resource) -> bool {
    // SAFETY: live D3D12 resources.
    let (dst_desc, src_desc) = unsafe { (dst.GetDesc(), src.GetDesc()) };
    dst_desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && src_desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && dst_desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)
        && !src_desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
}

fn resolve_srv_format(resource_format: DXGI_FORMAT, requested: DXGI_FORMAT) -> (DXGI_FORMAT, bool) {
    match resource_format {
        DXGI_FORMAT_R8G8B8A8_TYPELESS
        | DXGI_FORMAT_B8G8R8A8_TYPELESS
        | DXGI_FORMAT_R10G10B10A2_TYPELESS
        | DXGI_FORMAT_R16G16B16A16_TYPELESS => (requested, false),
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => (resource_format, true),
        other => (other, false),
    }
}

/// Records the single-pass SDR/HDR color grading draw from `src` (in
/// `PIXEL_SHADER_RESOURCE`) into `dst` (in `RENDER_TARGET`).
/// Returns `true` if drawn; on `false` the caller should fall back to copy/blit.
pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    dst: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    src: &ID3D12Resource,
    src_format: DXGI_FORMAT,
    exact_1to1: bool,
) -> bool {
    if !can_grade(dst, src) {
        return false;
    }
    let Some(pass) = pass(&host.device) else { return false };
    record_with_pass(&host.device, pass, list, dst, size, format, src, src_format, exact_1to1)
}

fn record_with_pass(
    device: &ID3D12Device,
    pass: &Pass,
    list: &ID3D12GraphicsCommandList,
    dst: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    src: &ID3D12Resource,
    src_format: DXGI_FORMAT,
    exact_1to1: bool,
) -> bool {
    let Some(pipeline) = pass.pipeline(device, format) else { return false };
    // SAFETY: live D3D12 resource.
    let src_desc = unsafe { src.GetDesc() };
    let (resolved_srv_fmt, src_is_srgb) = resolve_srv_format(src_desc.Format, src_format);
    let slot = pass.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: resolved_srv_fmt,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + (slot * pass.step) as usize };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) };
    let rtv_slot = pass.rtv_next.fetch_add(1, Ordering::Relaxed) % RTVS;
    let target = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.rtv_cpu + (rtv_slot * pass.rtv_step) as usize };
    let rtv_desc = D3D12_RENDER_TARGET_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_RENDER_TARGET_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_RTV { MipSlice: 0, PlaneSlice: 0 },
        },
    };

    let mode_for = |fmt: DXGI_FORMAT| -> u32 {
        if fmt == DXGI_FORMAT_R16G16B16A16_FLOAT {
            2
        } else if fmt == DXGI_FORMAT_R10G10B10A2_UNORM && crate::hdr::hdr_active() {
            1
        } else {
            0
        }
    };
    let src_mode = mode_for(resolved_srv_fmt);
    let dst_mode = mode_for(format);
    let peak_nits = crate::hdr::display_info().map_or(1000.0, |i| i[1]);
    let flags = u32::from(exact_1to1) | (u32::from(src_is_srgb) << 1);
    let params = ShaderParams {
        exposure: load_f32(&EXPOSURE),
        brightness: load_f32(&BRIGHTNESS),
        contrast: load_f32(&CONTRAST),
        gamma: load_f32(&GAMMA),
        shadows: load_f32(&SHADOWS),
        highlights: load_f32(&HIGHLIGHTS),
        black_level: load_f32(&BLACK_LEVEL),
        saturation: load_f32(&SATURATION),
        vibrance: load_f32(&VIBRANCE),
        temperature: load_f32(&TEMPERATURE),
        tint: load_f32(&TINT),
        red_gain: load_f32(&RED_GAIN),
        green_gain: load_f32(&GREEN_GAIN),
        blue_gain: load_f32(&BLUE_GAIN),
        clarity: load_f32(&CLARITY),
        hdr_knee: load_f32(&HDR_KNEE),
        paper_white_nits: crate::hdr::paper_white(),
        peak_nits,
        src_mode,
        dst_mode,
        flags,
    };

    unsafe {
        device.CreateShaderResourceView(src, Some(&view), cpu);
        crate::shows::wrote(cpu, Some(src), "colorgrade view");
        device.CreateRenderTargetView(dst, Some(&rtv_desc), target);
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.SetPipelineState(&pipeline);
        list.SetGraphicsRootDescriptorTable(0, gpu);
        list.SetGraphicsRoot32BitConstants(1, PARAM_DWORDS, (&raw const params).cast(), 0);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: size[0] as f32,
            Height: size[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }]);
        list.RSSetScissorRects(&[RECT {
            left: 0,
            top: 0,
            right: size[0] as i32,
            bottom: size[1] as i32,
        }]);
        list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
        list.DrawInstanced(3, 1, 0, 0);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_is_false_when_disabled_or_neutral() {
        reset_all();
        assert!(!active());
        set(Control::Enabled, Some(1.0));
        assert!(!active(), "enabled with all defaults stays zero-cost");
        set(Control::Shadows, Some(0.35));
        assert!(active());
        set(Control::Shadows, None);
        assert!(!active(), "resetting single control back to default returns to zero-cost");
        set(Control::Saturation, Some(1.25));
        assert!(active());
        set(Control::Enabled, Some(0.0));
        assert!(!active());
        reset_all();
    }

    #[test]
    fn shader_compiles_and_gpu_pass_executes_without_device_removal() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::core::s;

        // 1. Always verify HLSL shaders compile cleanly under D3DCompile.
        let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1")).expect("colorgrade VS compile failed");
        let ps = crate::host::compile(SOURCE, s!("grade_ps"), s!("ps_5_1")).expect("colorgrade PS compile failed");
        assert!(!vs.is_empty() && !ps.is_empty());

        // 2. Verify real D3D12 PSO creation, can_grade guards, and GPU execution.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            if D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).is_err() {
                return; // No D3D12 adapter in headless CI.
            }
            let device = device.unwrap();
            let pass = Pass::new(&device).expect("colorgrade Pass::new failed");

            for fmt in [
                DXGI_FORMAT_R8G8B8A8_UNORM,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_FORMAT_R10G10B10A2_UNORM,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
            ] {
                assert!(pass.pipeline(&device, fmt).is_some(), "PSO failed for format {}", fmt.0);
            }

            let heap = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            };
            let make_tex = |fmt: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES| -> ID3D12Resource {
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: 64,
                    Height: 64,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: fmt,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: flags,
                    ..Default::default()
                };
                let mut res: Option<ID3D12Resource> = None;
                device
                    .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut res)
                    .expect("CreateCommittedResource failed");
                res.unwrap()
            };

            let src_unorm = make_tex(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_NONE,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            );
            let src_typeless = make_tex(
                DXGI_FORMAT_R8G8B8A8_TYPELESS,
                D3D12_RESOURCE_FLAG_NONE,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            );
            let dst_uav_only = make_tex(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COMMON,
            );
            let dst_rt = make_tex(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );

            // Guard must reject UAV-only destination (previous 0x887A0001 crash cause).
            assert!(!can_grade(&dst_uav_only, &src_unorm));
            assert!(can_grade(&dst_rt, &src_unorm));
            assert!(can_grade(&dst_rt, &src_typeless));

            // Execute actual GPU draws with non-default exposure & grading enabled.
            set(Control::Enabled, Some(1.0));
            set(Control::Exposure, Some(0.15));
            set(Control::Saturation, Some(1.2));
            set(Control::Clarity, Some(0.3));

            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .expect("CreateCommandQueue failed");
            let alloc: ID3D12CommandAllocator = device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
                .expect("CreateCommandAllocator failed");
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
                .expect("CreateCommandList failed");

            assert!(record_with_pass(
                &device,
                &pass,
                &list,
                &dst_rt,
                [64, 64],
                DXGI_FORMAT_R8G8B8A8_UNORM,
                &src_unorm,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                true,
            ));
            assert!(record_with_pass(
                &device,
                &pass,
                &list,
                &dst_rt,
                [64, 64],
                DXGI_FORMAT_R8G8B8A8_UNORM,
                &src_typeless,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                false,
            ));
            list.Close().expect("list.Close failed");
            queue.ExecuteCommandLists(&[Some(list.into())]);

            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("CreateFence failed");
            queue.Signal(&fence, 1).expect("queue.Signal failed");
            while fence.GetCompletedValue() < 1 {
                std::thread::yield_now();
            }
            assert!(
                device.GetDeviceRemovedReason().is_ok(),
                "D3D12 device was removed: {:?}",
                device.GetDeviceRemovedReason()
            );
            reset_all();
        }
    }
}
