use crate::{
    card_probe as probe,
    config::{ConsoleTarget, LauncherConfig},
    runner::{self, RtxGen},
};
use windows::{
    Win32::Graphics::{Direct3D::*, Direct3D12::*, Dxgi::IDXGIDevice},
    core::Interface,
};
#[path = "../../native/crates/tequila-overlay/src/common/estimate.rs"]
mod estimate;

/// The kind of every pack before the launcher asked what card there is.
pub const PACK_NVIDIA: &str = "nvidia-32+half";

#[derive(Debug, Default, Clone)]
pub struct Card {
    pub name: String,
    pub vendor: u32,
    /// The maker's own number of it (PCI's).
    pub device: u32,
    pub driver: String,
    pub mb: u64,
    pub luid: u64,
    pub uma: bool,
    pub dxr: bool,
    pub upload: bool,
    /// The most lanes of a wave (nought: not known), and whether it works with 16-bit floats by itself.
    pub lanes: u32,
    pub half: bool,
    pub details: String,
    pub missing: Vec<&'static str>,
}
impl Card {
    pub fn generation(&self) -> RtxGen {
        if self.vendor == 0x10de { runner::classify_gpu_name(&self.name) } else { RtxGen::None }
    }
    pub fn rtx(&self) -> bool {
        self.generation() != RtxGen::None
    }
    pub fn fits(&self, filter: &str) -> bool {
        match filter {
            "RTX" | "NGX" => self.rtx(),
            "RTX 20/30" => matches!(self.generation(), RtxGen::Rtx20 | RtxGen::Rtx30),
            "RTX 20/30/40" => matches!(self.generation(), RtxGen::Rtx20 | RtxGen::Rtx30 | RtxGen::Rtx40),
            _ => true,
        }
    }
    /// The kind of card the shader pack is made for, in the word `congac-pack --card` takes. Nothing: it is not known what the card is.
    ///
    /// The translator has other forms for AMD's cards and for Intel's than for NVIDIA's: for AMD's those its compiler neither crashes nor stands still
    /// on, checks of a view's kind before it is read, and lane numbers that are right in waves of 64. A pack made for NVIDIA's has none of it.
    pub fn pack(&self) -> Option<String> {
        // (By what has to be there for the renderer at all: a card that failed the probe says nothing of itself.)
        if self.details.is_empty() {
            return None;
        }
        let rest = |half: bool| if half { "+half" } else { "" };
        let word = match self.vendor {
            // All that the renderer takes have waves of 32 and 16-bit floats, and packs made so far are of this kind.
            0x10de => PACK_NVIDIA.to_owned(),
            0x1002 => {
                // (As `larp-shader` tells them apart: `rdna2_device`, `rx_9000_device`.)
                let rdna2 = self.device != 0x73f0 && matches!(self.device, 0x73a0..=0x73ff | 0x7420..=0x743f);
                let rx_9000 = matches!(self.device, 0x7550 | 0x7590);
                let wine = if probe::on_wine() { "+wine" } else { "" };
                let kind = if rdna2 { "+rdna2" } else if rx_9000 { "+rx9000" } else { "" };
                format!("amd-{}{}{kind}{wine}", if self.lanes == 0 { 64 } else { self.lanes }, rest(self.half))
            }
            _ => format!("other-{}{}", if self.lanes == 0 { 32 } else { self.lanes }, rest(self.half)),
        };
        Some(if self.dxr { word } else { word + "+without-rays" })
    }
    /// The card [`crate::config::STEADY_3060`] is made for: the desktop RTX 3060 with 12 GB. (The Ti and the laptop's have 8 and 6.)
    pub fn steady_3060(&self) -> bool {
        self.vendor == 0x10de && self.name.contains("RTX 3060") && self.mb > 9216 && self.dxr
    }
    /// What this card is short of for [`crate::config::ENHANCED`]. Nothing: it can have it.
    pub fn lacks_for_enhanced(&self) -> Vec<String> {
        let mut all = Vec::new();
        if self.details.is_empty() {
            all.push("a card Direct3D 12 can be asked about".into());
        }
        all.extend(self.missing.iter().map(|s| (*s).to_owned()));
        if !self.rtx() {
            all.push("an NVIDIA RTX card (Ray Reconstruction)".into());
        }
        if !self.dxr && !self.details.is_empty() {
            all.push("DXR 1.1 (ray tracing)".into());
        }
        if self.mb <= 9216 {
            all.push(format!("10 GB of its own memory (this one has {})", self.mb.div_ceil(1024)));
        } else if ["2060", "3050"].iter().any(|n| self.name.contains(n)) {
            all.push("the speed of an RTX 3060".into());
        }
        all
    }
    /// The preset and the size that suit this card. They are offered, and nobody starts with them. (Rays only where [`Self::advice`] has them too.)
    pub fn suits(&self) -> (&'static str, &'static str) {
        let known = !self.details.is_empty() && self.missing.is_empty() && !self.uma;
        if self.lacks_for_enhanced().is_empty() && !self.uma {
            (crate::config::ENHANCED, "1600x900")
        } else if known && self.dxr && self.mb > 9216 {
            ("Medium", "1600x900")
        } else if known && self.mb > 5120 {
            ("Balanced", "1600x900")
        } else {
            ("Low", "1280x720")
        }
    }
    pub fn own_upscaler(&self) -> &'static str {
        if self.rtx() {
            "dlss"
        } else if self.vendor == 0x8086 {
            "xess"
        } else {
            "fsr"
        }
    }
    pub fn recommended(&self, cfg: &LauncherConfig, launch: bool) -> Vec<String> {
        let mut ids = vec!["d3d", "sdl"];
        if !launch && self.missing.is_empty() {
            ids.push(if self.rtx() {
                "dlss"
            } else if self.vendor == 0x8086 {
                "xess"
            } else {
                "fsr"
            });
        }
        // (Max Ray Tracing draws with DLSS, whatever is chosen. ANR has a Ray Reconstruction of its own.)
        let max_rays = cfg.beer_rr && cfg.ray_tracing;
        let own_rays = cfg.upscaler == "anr" && !max_rays;
        match cfg.upscaler.as_str() {
            "xess" => ids.push("xess"),
            "fsr" => ids.push("fsr"),
            "anr" if !max_rays => ids.push("anr"),
            "dlss" if self.rtx() => ids.push("dlss"),
            _ => {}
        }
        if self.rtx() {
            if cfg.ray_tracing && self.dxr && !own_rays && (cfg.beer_rr || matches!(cfg.ray_reconstruction.as_str(), "on" | "force on")) {
                ids.extend(["dlss", "rr"])
            }
            if cfg.frame_warp {
                ids.push("warp")
            }
            if cfg.optiscaler_f5 && launch {
                // (Its Neural Rendering is in the place of the engine's own for that start.)
                ids.extend(["dlss", "f5"]);
                ids.extend(crate::f5::model_for(self.generation()))
            } else if cfg.ini_values.get("neural_rendering").is_some_and(|v| v == "on") && launch {
                ids.push(if cfg.direct_nr && self.fits("RTX 20/30/40") { "open_nr" } else { "nr" })
            }
            if launch
                && (!matches!(cfg.dlss_int8_mode.as_str(), "" | "off" | "auto")
                    || cfg.int8_auto_opt_in && cfg.dlss_int8_mode == "auto" && ids.contains(&"rr"))
                && self.fits("RTX 20/30")
            {
                ids.push("int8")
            }
        }
        if !matches!(cfg.frame_generation.as_str(), "off" | "default" | "") {
            match cfg.frame_generator.as_str() {
                "fsr" => ids.push("fsr"),
                "xess" => ids.push("xess"),
                "dlss" | "default" | "xefg_sm86" if self.rtx() => {
                    ids.extend(["dlss", "sl"]);
                    if launch && cfg.mfg_unlocker {
                        ids.push("mfg")
                    }
                    if cfg.frame_generator == "xefg_sm86" {
                        ids.push("xess");
                        if launch {
                            ids.push("int8")
                        }
                    }
                }
                _ => {}
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().map(String::from).collect()
    }
    pub fn advice(&self, cfg: &LauncherConfig, goal: usize, fps: u32) -> Vec<Change> {
        let class = match self.mb {
            0..=5120 => 0,
            5121..=7168 => 1,
            7169..=9216 => 2,
            9217..=14336 => 3,
            _ => 4,
        };
        let cautious = self.uma || !matches!(self.vendor, 0x1002 | 0x8086 | 0x10de) || self.details.is_empty();
        let slow = cautious
            || !self.missing.is_empty()
            || self.name.contains("1650")
            || self.name.contains("2060")
            || self.name.contains("6600");
        let small = class <= 2 || slow;
        let fast = fps >= 60 || goal == 2;
        let res = if class == 0 || cautious {
            "1280x720"
        } else if small || fast {
            "1600x900"
        } else if class >= 4 && goal == 0 {
            "2560x1440"
        } else {
            "1920x1080"
        };
        let up = self.own_upscaler();
        let tier = if slow || class < 2 {
            "low"
        } else if small || fast {
            "medium"
        } else {
            "high"
        };
        let textures = if class == 0 || cautious {
            "2 levels down"
        } else if class <= 2 {
            "1 level down"
        } else {
            "full"
        };
        let rt = self.dxr && !small && goal == 0 && fps == 30;
        let mut rows = Vec::new();
        let mut add = |key: &'static str, old: &str, value: &str, why: usize| {
            rows.push(Change { key, old: old.into(), value: value.into(), why })
        };
        add("resolution", &cfg.resolution, res, 0);
        add("upscaler", &cfg.upscaler, up, 1);
        add("upscaler_scale", &cfg.upscaler_scale.to_string(), if fast { "0.58" } else { "0.67" }, 0);
        if up == "dlss" && small {
            add("dlss_preset", &cfg.dlss_preset, "E", 0)
        }
        add("texture_detail", &cfg.texture_detail, textures, 2);
        add("ray_tracing", if cfg.ray_tracing { "on" } else { "off" }, if rt { "on" } else { "off" }, 3);
        if !rt || !self.rtx() {
            add("ray_reconstruction", &cfg.ray_reconstruction, "off", 3)
        }
        if !self.rtx() {
            add("beer_rr", if cfg.beer_rr { "on" } else { "off" }, "off", 1);
            add("reflex", &cfg.reflex, "off", 1);
            add("frame_warp", if cfg.frame_warp { "on" } else { "off" }, "off", 1)
        }
        add("frame_rate", &cfg.frame_rate, &if small { 30 } else { fps }.to_string(), 4);
        add("frame_generation", &cfg.frame_generation, "off", 2);
        add(
            "frame_generator",
            &cfg.frame_generator,
            if self.vendor == 0x8086 {
                "xess"
            } else if matches!(self.generation(), RtxGen::Rtx40 | RtxGen::Rtx50) {
                "dlss"
            } else {
                "fsr"
            },
            1,
        );
        if !self.upload {
            add("native_shared_fallback", if cfg.native_shared_fallback { "on" } else { "off" }, "on", 5)
        }
        for key in ["directional_shadow_quality", "lighting_quality", "reflection_quality", "water_quality", "grass_lod", "lod_scale"]
        {
            let v = if key.ends_with("lod") || key == "lod_scale" {
                if slow {
                    "0.25"
                } else if small {
                    "0.5"
                } else {
                    "1"
                }
            } else {
                tier
            };
            add(key, cfg.ini_values.get(key).map_or("default", String::as_str), v, 0)
        }
        rows
    }
}
pub fn estimate(cfg: &LauncherConfig) -> f64 {
    let output = cfg.resolution.split_once('x').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))).unwrap_or((1920, 1080));
    estimate::estimate(
        matches!(cfg.console, ConsoleTarget::SeriesX),
        output,
        cfg.frame_generation.trim_end_matches('x').parse().unwrap_or(1),
        cfg.ray_tracing && cfg.ray_reconstruction == "on",
        cfg.ini_values.get("neural_rendering").is_some_and(|v| v == "on"),
        cfg.frame_warp,
    )
}
pub struct Change {
    pub key: &'static str,
    pub old: String,
    pub value: String,
    pub why: usize,
}
impl Change {
    pub fn apply(&self, c: &mut LauncherConfig, undo: bool) {
        let v = if undo { &self.old } else { &self.value };
        match self.key {
            "resolution" => c.resolution = v.clone(),
            "frame_rate" => c.frame_rate = v.clone(),
            "upscaler" => c.upscaler = v.clone(),
            "upscaler_scale" => c.upscaler_scale = v.parse().unwrap_or(c.upscaler_scale),
            "texture_detail" => c.texture_detail = v.clone(),
            "ray_tracing" => c.ray_tracing = v == "on",
            "ray_reconstruction" => c.ray_reconstruction = v.clone(),
            "reflex" => c.reflex = v.clone(),
            "beer_rr" => c.beer_rr = v == "on",
            "frame_warp" => c.frame_warp = v == "on",
            "native_shared_fallback" => c.native_shared_fallback = v == "on",
            "frame_generation" => c.frame_generation = v.clone(),
            "frame_generator" => c.frame_generator = v.clone(),
            "dlss_preset" => c.dlss_preset = v.clone(),
            key => {
                if v == "default" {
                    c.ini_values.remove(key);
                } else {
                    c.ini_values.insert(key.to_owned(), v.clone());
                }
            }
        }
    }
}
/// What the card is called that comes first in [`detect`]. Only names are asked for: no device is made for it.
pub fn first_name() -> Option<String> {
    let all = probe::cards().ok()?;
    let first = *probe::order(&all, None, None).ok()?.first()?;
    Some(probe::name_of(&all[first].1)).filter(|name| !name.is_empty())
}
pub fn detect() -> Vec<Card> {
    let Ok(all) = probe::cards() else { return vec![] };
    let order = probe::order(&all, None, None).unwrap_or_default();
    order
        .into_iter()
        .map(|i| {
            let (adapter, desc) = &all[i];
            // SAFETY: adapter and device live through all synchronous feature queries.
            unsafe {
                let ver = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).unwrap_or_default() as u64;
                let mut c = Card {
                    name: probe::name_of(desc),
                    vendor: desc.VendorId,
                    device: desc.DeviceId,
                    luid: probe::luid(desc.AdapterLuid),
                    mb: (desc.DedicatedVideoMemory >> 20) as u64,
                    driver: (0..4).rev().map(|i| ((ver >> (16 * i)) & 65535).to_string()).collect::<Vec<_>>().join("."),
                    ..Default::default()
                };
                let mut dev: Option<ID3D12Device> = None;
                let _ = D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_12_0, &mut dev);
                let Some(dev) = dev else {
                    c.missing.push("D3D12 FL 12.0");
                    return c;
                };
                macro_rules! ask {
                    ($feature:ident,$val:expr) => {{
                        let mut v = $val;
                        dev.CheckFeatureSupport($feature, (&raw mut v).cast(), size_of_val(&v) as _).ok().map(|_| v)
                    }};
                }
                let can = probe::Can::of(&dev, true);
                c.missing = can.lacks();
                c.dxr = can.traces();
                c.upload = probe::windows_upload(&dev) == probe::WindowsUpload::Supported
                    || (c.vendor == probe::NVIDIA && probe::seen(&dev).is_ok_and(|(bytes, _)| bytes >= (256 << 20)));
                c.uma =
                    ask!(D3D12_FEATURE_ARCHITECTURE1, D3D12_FEATURE_DATA_ARCHITECTURE1::default()).is_some_and(|v| v.UMA.as_bool());
                let waves = ask!(D3D12_FEATURE_D3D12_OPTIONS1, D3D12_FEATURE_DATA_D3D12_OPTIONS1::default()).unwrap_or_default();
                let half = ask!(D3D12_FEATURE_D3D12_OPTIONS4, D3D12_FEATURE_DATA_D3D12_OPTIONS4::default())
                    .is_some_and(|v| v.Native16BitShaderOpsSupported.as_bool());
                (c.lanes, c.half) = (waves.WaveLaneCountMax, half);
                let sm = (0x60..=0x69)
                    .rev()
                    .find_map(|v| {
                        ask!(D3D12_FEATURE_SHADER_MODEL, D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL(v) })
                            .map(|s| s.HighestShaderModel.0)
                    })
                    .unwrap_or(0);
                let levels = [D3D_FEATURE_LEVEL_12_2, D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_12_0];
                let fl = ask!(
                    D3D12_FEATURE_FEATURE_LEVELS,
                    D3D12_FEATURE_DATA_FEATURE_LEVELS {
                        NumFeatureLevels: 3,
                        pFeatureLevelsRequested: levels.as_ptr(),
                        ..Default::default()
                    }
                )
                .unwrap_or_default()
                .MaxSupportedFeatureLevel
                .0;
                let mesh = ask!(D3D12_FEATURE_D3D12_OPTIONS7, D3D12_FEATURE_DATA_D3D12_OPTIONS7::default())
                    .is_some_and(|v| v.MeshShaderTier.0 > 0);
                let dxr = ask!(D3D12_FEATURE_D3D12_OPTIONS5, D3D12_FEATURE_DATA_D3D12_OPTIONS5::default())
                    .unwrap_or_default()
                    .RaytracingTier
                    .0;
                let mark = |b| if b { "+" } else { "–" };
                c.details = format!(
                    "FL {}.{}   SM {}.{}   Mesh {}   DXR {}.{}   Wave {}–{}   FP16 {}   GPU Upload {}",
                    fl >> 12,
                    (fl >> 8) & 15,
                    sm >> 4,
                    sm & 15,
                    mark(mesh),
                    dxr / 10,
                    dxr % 10,
                    waves.WaveLaneCountMin,
                    waves.WaveLaneCountMax,
                    mark(half),
                    mark(c.upload)
                );
                c
            }
        })
        .collect()
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct SavedRuns {
    pub gpu: String,
    pub driver: String,
    pub current: Bench,
    pub previous: Option<Bench>,
}
#[derive(Default, Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Bench {
    pub seconds: f64,
    pub fps: f64,
    pub vram_median: u64,
    pub vram_peak: u64,
    pub frames: usize,
    pub direct: usize,
    pub official: usize,
    pub knows_nr: bool,
    pub p95: f64,
    pub p99: f64,
    pub low: f64,
    pub stalls: usize,
    pub cause: usize,
}
pub fn measure(csv: &str) -> Option<Bench> {
    let mut lines = csv.lines();
    let headers = lines.next()?.split(',').collect::<Vec<_>>();
    let idx = |n| headers.iter().position(|h| *h == n);
    let (world, ms) = (idx("in_world")?, idx("frame_ms")?);
    let mut times = vec![];
    let mut memory = Vec::new();
    let (mut direct, mut official) = (0, 0);
    let (mut total, mut gpu, mut compile, mut mem) = (0., 0., 0., 0.);
    for line in lines {
        let row = line.split(',').collect::<Vec<_>>();
        if row.len() != headers.len() || row[world] != "1" {
            continue;
        }
        let Ok(t) = row[ms].parse::<f64>() else { continue };
        if !t.is_finite() || t <= 0. {
            continue;
        }
        let value = |k| idx(k).and_then(|i| row[i].parse::<f64>().ok()).unwrap_or(0.);
        if value("menu") > 0. || value("loading") > 0. || (idx("draws").is_some() && value("draws") < 1000.) {
            continue;
        }
        let used = value("vram_mib") as u64;
        if used > 0 {
            memory.push(used)
        }
        match value("nr_dispatch") as u32 {
            2 => direct += 1,
            1 => official += 1,
            _ => {}
        }
        total += t;
        gpu += value("card_ms");
        compile += value("wait_compiled_ms") + value("wait_programs_ms");
        if value("vram_budget_mib") > 0. && value("vram_mib") >= value("vram_budget_mib") * 0.95 {
            mem += t
        }
        times.push(t);
        if total >= 150000. {
            break;
        }
    }
    let n = times.len();
    if n < 2 {
        return None;
    }
    times.sort_by(f64::total_cmp);
    memory.sort_unstable();
    let k = n.div_ceil(100);
    Some(Bench {
        seconds: total / 1000.,
        frames: n,
        direct,
        official,
        knows_nr: idx("nr_dispatch").is_some(),
        vram_median: memory.get(memory.len() / 2).copied().unwrap_or(0),
        vram_peak: memory.last().copied().unwrap_or(0),
        fps: n as f64 * 1000. / total,
        p95: times[(95 * n).div_ceil(100) - 1],
        p99: times[(99 * n).div_ceil(100) - 1],
        low: 1000. * k as f64 / times[n - k..].iter().sum::<f64>(),
        stalls: times.iter().filter(|x| **x > 100.).count(),
        cause: if total < 120000. {
            0
        } else if mem > total * 0.2 {
            1
        } else if compile > total * 0.05 {
            2
        } else if gpu > total * 0.92 {
            3
        } else if gpu > 0. && gpu < total * 0.75 {
            4
        } else {
            0
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profiles() {
        let cfg = LauncherConfig::default();
        for (name, vendor, gb, up) in [
            ("RTX 2060", 0x10de, 6, "dlss"),
            ("GTX 1650", 0x10de, 4, "fsr"),
            ("RTX 4060", 0x10de, 8, "dlss"),
            ("RX 6600", 0x1002, 8, "fsr"),
            ("RX 7800 XT", 0x1002, 16, "fsr"),
            ("RX 9070", 0x1002, 16, "fsr"),
            ("Arc A750", 0x8086, 8, "xess"),
            ("iGPU", 0x8086, 1, "xess"),
            ("Unknown", 0, 12, "fsr"),
        ] {
            let card = Card {
                name: name.into(),
                vendor,
                mb: gb * 1024,
                uma: name == "iGPU",
                dxr: true,
                details: "fixture".into(),
                ..Default::default()
            };
            let mut next = cfg.clone();
            let rows = card.advice(&cfg, 0, 60);
            for c in &rows {
                c.apply(&mut next, false)
            }
            assert_eq!(next.upscaler, up, "{name}");
            if gb <= 8 {
                assert_eq!(next.frame_rate, "30");
                assert!(!next.ray_tracing)
            }
            let ids = card.recommended(&next, false);
            assert!(!ids.iter().any(|s| matches!(s.as_str(), "mfg" | "int8" | "nr" | "opti")));
            for c in &rows {
                c.apply(&mut next, true)
            }
            assert_eq!(cfg.upscaler, next.upscaler);
            assert_eq!(cfg.frame_rate, next.frame_rate);
        }
    }
    #[test]
    fn the_shader_pack_is_made_for_the_card_that_is_there() {
        let card = |vendor, device, lanes, half, dxr| Card { vendor, device, lanes, half, dxr, details: "probed".into(), ..Default::default() };
        let word = |c: Card| c.pack().unwrap();
        // What every pack was until now stays as it is.
        assert_eq!(word(card(0x10de, 0x2504, 32, true, true)), PACK_NVIDIA);
        // RX 9060 XT, 9070, 7900, 6800, 7600M XT (among the numbers of the RX 6000).
        assert_eq!(word(card(0x1002, 0x7590, 64, true, true)), "amd-64+half+rx9000");
        assert_eq!(word(card(0x1002, 0x7550, 64, true, true)), "amd-64+half+rx9000");
        assert_eq!(word(card(0x1002, 0x744c, 64, true, true)), "amd-64+half");
        assert_eq!(word(card(0x1002, 0x73bf, 64, true, true)), "amd-64+half+rdna2");
        assert_eq!(word(card(0x1002, 0x73f0, 64, true, true)), "amd-64+half");
        // Arc; one whose lanes could not be asked for; a GTX 16.
        assert_eq!(word(card(0x8086, 0xe20b, 32, true, true)), "other-32+half");
        assert_eq!(word(card(0x1002, 0x744c, 0, true, true)), "amd-64+half");
        assert_eq!(word(card(0x10de, 0x2184, 32, true, false)), "nvidia-32+half+without-rays");
        assert_eq!(Card { vendor: 0x1002, ..Default::default() }.pack(), None, "nobody could ask it");
    }
    #[test]
    fn the_steady_profile_is_offered_for_its_card_alone() {
        let card = |name: &str, vendor, gb: u64| Card { name: name.into(), vendor, mb: gb * 1024 - 100, dxr: true, ..Default::default() };
        assert!(card("NVIDIA GeForce RTX 3060", 0x10de, 12).steady_3060());
        for (name, vendor, gb) in [("NVIDIA GeForce RTX 3060 Ti", 0x10de, 8), ("NVIDIA GeForce RTX 3060 Laptop GPU", 0x10de, 6), ("NVIDIA GeForce RTX 3080", 0x10de, 12), ("AMD Radeon RX 6700 XT", 0x1002, 12)] {
            assert!(!card(name, vendor, gb).steady_3060(), "{name}");
        }
    }
    #[test]
    fn optional_plugins_are_explicit() {
        let mut cfg = LauncherConfig {
            frame_warp: true,
            upscaler: "dlss".into(),
            dlss_int8_mode: "off".into(),
            ray_tracing: false,
            ..Default::default()
        };
        let card = Card { name: "NVIDIA GeForce RTX 3060".into(), vendor: 0x10de, ..Default::default() };
        assert_eq!(card.recommended(&cfg, false), ["d3d", "dlss", "sdl", "warp"]);
        cfg.ini_values.insert("neural_rendering".into(), "on".into());
        assert!(card.recommended(&cfg, true).iter().any(|id| id == "nr"));
        cfg.direct_nr = true;
        assert!(card.recommended(&cfg, true).iter().any(|id| id == "open_nr"));
        assert!(!card.recommended(&cfg, false).iter().any(|id| id == "open_nr"));
        let amd = Card { name: "Radeon RX 6600".into(), vendor: 0x1002, ..Default::default() };
        assert_eq!(amd.recommended(&cfg, false), ["d3d", "fsr", "sdl"]);
    }
    #[test]
    fn nr_metrics_count_only_rendered_world_frames() {
        let data = "frame_ms,in_world,vram_mib,nr_dispatch,loading\n100,0,10000,2,1\n40,1,7100,2,0\n20,1,7000,0,0\n30,1,7300,1,0\n";
        let b = measure(data).unwrap();
        assert_eq!((b.frames, b.direct, b.official, b.vram_median, b.vram_peak), (3, 1, 1, 7100, 7300));
        assert!(b.knows_nr);
        assert!(!measure("frame_ms,in_world\n30,1\n32,1\n").unwrap().knows_nr);
    }
    #[test]
    fn only_gameplay() {
        let csv = "frame_ms,in_world,menu,loading,draws,card_ms\n2000,0,0,0,9000,100\n1200,1,1,0,3000,300\n1000,1,0,1,9000,10\n40,1,0,0,2000,39\n120,1,0,0,2000,115\n";
        let b = measure(csv).unwrap();
        assert_eq!(b.stalls, 1);
        assert_eq!(b.p99, 120.);
        assert_eq!(b.fps, 12.5);
        assert_eq!(b.cause, 0);
    }
}
