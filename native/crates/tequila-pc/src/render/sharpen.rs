//! The picture DLSS made, sharpened: with AMD's RCAS or CAS or NVIDIA's Image Scaling (NIS), small programs: Tequila's own
//! (`shaders/sharpen.hlsl`) and NVIDIA's (`nis.hlsl`). DLSS has no
//! sharpening any more. It writes into a texture of ours then, and the program from that into the engine's. From Darner (GPL-3.0-or-later).
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::passes::{Is, Pass, plain, texture, turn_batch, turn_pair};
#[cfg(test)]
use super::passes::turn;
use super::textures::Tex;

/// How strong if nothing is said.
const USUAL: f32 = 0.2;
static STRENGTH: AtomicU32 = AtomicU32::new(USUAL.to_bits());
static KIND: AtomicU32 = AtomicU32::new(Kind::Rcas as u32);

/// By their numbers in the settings, and in [`PROGRAMS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Rcas,
    Cas,
    Nis,
}

impl Kind {
    fn now() -> Kind {
        match KIND.load(Relaxed) {
            1 => Kind::Cas,
            2 => Kind::Nis,
            _ => Kind::Rcas,
        }
    }
}

/// How strong, 0 (not at all) to 1; none: as usual.
pub(crate) fn ask(strength: Option<f64>) {
    STRENGTH.store((strength.map_or(USUAL, |s| s as f32)).clamp(0.0, 1.0).to_bits(), Relaxed);
}

/// With which: 0 RCAS, 1 CAS, 2 NIS.
pub(crate) fn ask_kind(kind: u32) {
    KIND.store(kind, Relaxed);
}

pub(super) fn strength() -> f32 {
    f32::from_bits(STRENGTH.load(Relaxed))
}

/// RCAS, CAS, NIS; each for a picture of numbers from 0 to 1 and for one of light. The last two are RCAS for light once more ([`TILE`], [`MOVES`]).
const PROGRAMS: [&[u8]; 8] = [
    include_bytes!("../../shaders/rcas.dxbc"),
    include_bytes!("../../shaders/rcas_hdr.dxbc"),
    include_bytes!("../../shaders/cas.dxbc"),
    include_bytes!("../../shaders/cas_hdr.dxbc"),
    include_bytes!("../../shaders/nis.dxil"),
    include_bytes!("../../shaders/nis_hdr.dxil"),
    include_bytes!("../../shaders/rcas_hdr_tile.dxbc"),
    include_bytes!("../../shaders/rcas_hdr_moves.dxbc"),
];

/// HDR RCAS shares full-precision taps. Even lanes outside a partial 8x8 tile load clamped
/// neighbours and reach the group barrier before returning. SDR, CAS and NIS keep their programs.
const TILE: usize = 6;

/// The same, and what grows or shrinks from picture to picture is made crisper than the rest ([`Moves`]).
const MOVES: usize = 7;

/// `moves`: it is known how the picture moved.
fn which(kind: Kind, hdr: bool, tile: bool, moves: bool) -> usize {
    match (kind, hdr && tile) {
        (Kind::Rcas, true) if moves => MOVES,
        (Kind::Rcas, true) => TILE,
        _ => 2 * kind as usize + usize::from(hdr),
    }
}

/// How the picture moved since the one before. Ray Reconstruction keeps less of the fine detail of what it has to scale anew for every picture: of a
/// house somebody drives towards half of it, of cloth that goes by as fast, but sideways, all (`picture_bench.rs`, against the scene drawn right). So
/// not what moves is made crisper, but what grows or shrinks, and only where more is made of the picture than is drawn.
#[derive(Clone, Copy)]
pub(super) struct Moves<'a> {
    /// At home; it can be read there.
    pub(super) vectors: &'a ID3D12Resource,
    /// As much of it as is used.
    pub(super) size: [u32; 2],
    /// From what it counts in to pixels of the drawn picture, and how large that is.
    pub(super) scale: [f32; 2],
    pub(super) render: [u32; 2],
}

/// By such a part of itself a picture, and from the second on all the way.
const GROWS: [f32; 2] = [0.0003, 0.002];

/// `LARP_SHARPEN_MOVES`: how crisp that is made, 0 to 1; 0: as the rest.
fn for_moves() -> f32 {
    static MOST: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| of_moves(std::env::var("LARP_SHARPEN_MOVES").ok().as_deref()))
}

fn of_moves(value: Option<&str>) -> f32 {
    const USUAL: f32 = 0.8;
    value.map_or(USUAL, |v| v.trim().parse::<f32>().ok().filter(|v| v.is_finite()).unwrap_or(USUAL)).clamp(0.0, 1.0)
}

/// What [`MOVES`] takes behind the others' four.
pub(super) fn constants_of_moves(moves: &Moves, most: f32) -> [u32; 8] {
    let by = [0, 1].map(|i| (moves.scale[i] * moves.size[i] as f32 / moves.render[i].max(1) as f32).to_bits());
    [by[0], by[1], moves.size[0], moves.size[1], most.to_bits(), GROWS[0].to_bits(), GROWS[1].to_bits(), 0]
}

fn tiled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_SHARPEN_RCAS_TILE") && super::dlss_inputs::says("LARP_SHARPEN_RCAS_TILE"))
}

/// What the programs take: the size and the strength, NIS a good deal more ([`of_nis`]).
fn constants(kind: Kind, strength: f32, size: [u32; 2], hdr: bool) -> Vec<u32> {
    match kind {
        Kind::Rcas | Kind::Cas => vec![size[0], size[1], strength.to_bits(), 0],
        Kind::Nis => of_nis(strength, size, hdr).to_vec(),
    }
}

/// How many pixels a group of a program does, in each direction.
fn block(kind: Kind) -> u32 {
    if kind == Kind::Nis { 32 } else { 8 }
}

/// The constants of NVIDIA's program in its order, as its `NVSharpenUpdateConfig` (`NIS_Config.h`) reckons them for all of a picture; `hdr`: of light.
fn of_nis(strength: f32, size: [u32; 2], hdr: bool) -> [u32; 28] {
    let slider = strength.clamp(0.0, 1.0) - 0.5;
    // (Nought sharpens nothing, and one not too much.)
    let (most, least, limit) = if slider >= 0.0 { (1.25, 1.25, 1.25) } else { (1.75, 1.0, 1.0) };
    let (threshold, contrast, contrast_most, start, end) = if hdr { (32.0 / 1024.0, 1.5, 5.0, 0.3, 0.5) } else { (64.0 / 1024.0, 2.0, 10.0, 0.45, 0.9) };
    let ([low, high], [limit_low, limit_high]): ([f32; 2], [f32; 2]) = if hdr {
        ([(0.4 + slider * least * 1.1f32).max(0.0), 2.2 + slider * most * 1.8], [(0.10 + slider * limit * 0.28f32).max(0.06), 0.6 + slider * limit * 0.6])
    } else {
        ([(0.4 + slider * least * 1.2f32).max(0.0), 1.6 + slider * most * 1.8], [(0.14 + slider * limit * 0.32f32).max(0.1), 0.5 + slider * limit * 0.6])
    };
    let [w, h] = size.map(|n| 1.0 / n as f32);
    #[rustfmt::skip]
    let numbers: [f32; 18] = [
        2.0 * 1127.0 / 1024.0, threshold, contrast, 1.0 / (contrast_most - contrast),
        1.0, 1.0 / 255.0, start, 1.0 / (end - start),
        low, high - low, limit_low, limit_high - limit_low,
        1.0, 1.0, w, h, w, h,
    ];
    let mut all = [0; 28];
    all[..18].copy_from_slice(&numbers.map(f32::to_bits));
    all[20..22].copy_from_slice(&size);
    // (The program writes up to and with this column and row.)
    all[24..26].copy_from_slice(&size.map(|n| n.saturating_sub(1)));
    all
}

/// A texture of ours that takes the picture, and what it was made for.
struct Between {
    texture: ID3D12Resource,
    size: [u32; 2],
    format: i32,
}

#[derive(Default)]
struct All {
    passes: [Option<Pass>; PROGRAMS.len()],
    between: Option<Between>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, ID3D12Resource)>,
    broken: bool,
    said: Option<usize>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for All {}

static ALL: Mutex<Option<All>> = Mutex::new(None);

/// The settings of a sharpening pass.
#[derive(Clone, Copy)]
struct Choice {
    kind: Kind,
    strength: f32,
    hdr: bool,
    program: usize,
}

impl Choice {
    /// `larger`: more is made of the picture than is drawn. Only then the model loses so much of what moves; of one made as large as it is drawn what is
    /// made crisper comes to a decibel less of what is right (`picture_bench.rs`, the ways from 20 on).
    fn now(hdr: bool, larger: bool) -> Self {
        let (kind, strength) = (Kind::now(), strength());
        Self { kind, strength, hdr, program: which(kind, hdr, tiled(), larger && for_moves() > strength) }
    }

    /// How many numbers and textures its program takes.
    fn takes(self) -> [u32; 2] {
        let plain = constants(self.kind, self.strength, [1, 1], self.hdr).len() as u32;
        if self.program == MOVES { [plain + 8, 2] } else { [plain, 1] }
    }
}

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_PASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn new_pass(device: &ID3D12Device, choice: Choice) -> Result<Pass, String> {
    #[cfg(test)]
    if FAIL_NEXT_PASS.replace(false) {
        return Err("injected sharpening pass failure".into());
    }
    let [constants, reads] = choice.takes();
    Pass::shared(device, PROGRAMS[choice.program], constants, reads, 1)
}

/// A guaranteed pass, and the destination/settings it was prepared for. The pass stays in All for the session.
pub(super) struct Prepared {
    pub(super) texture: ID3D12Resource,
    choice: Choice,
    size: [u32; 2],
    format: DXGI_FORMAT,
}

/// Where a picture of `size`, drawn in `render`, for `out` is to be made first, at home; none: it is made in its place, and not sharpened.
pub(super) fn between(device: &ID3D12Device, out: &Tex, size: [u32; 2], render: [u32; 2], hdr: bool) -> Option<Prepared> {
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    all.between(device, plain(DXGI_FORMAT(out.format as i32)), size, Choice::now(hdr, render[0] < size[0]))
}

impl All {
    fn between(&mut self, device: &ID3D12Device, format: DXGI_FORMAT, size: [u32; 2], choice: Choice) -> Option<Prepared> {
        self.left.retain(|(since, _)| since.elapsed() < Duration::from_secs(5));
        // Do not redirect the upscaler unless the selected program can actually write the real output.
        if choice.strength > 0.0 && !self.broken && self.passes[choice.program].is_none() {
            match new_pass(device, choice) {
                Ok(pass) => self.passes[choice.program] = Some(pass),
                Err(why) => self.fails(&why),
            }
        }
        let wanted = choice.strength > 0.0 && !self.broken;
        if self.between.as_ref().is_some_and(|b| !wanted || b.size != size || b.format != format.0) {
            self.left.extend(self.between.take().map(|b| (Instant::now(), b.texture)));
        }
        if wanted && self.between.is_none() {
            match texture(device, size, format) {
                Ok(texture) => self.between = Some(Between { texture, size, format: format.0 }),
                Err(why) => self.fails(&why),
            }
        }
        self.between.as_ref().map(|b| Prepared { texture: b.texture.clone(), choice, size, format })
    }

    fn fails(&mut self, why: &str) {
        self.broken = true;
        tracing::warn!("sharpening: none from now on: {why}");
    }

    fn sharpen(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, prepared: &Prepared, out: &ID3D12Resource, moves: &Moves) {
        // The settings may have changed (or another program failed) while the upscaler recorded.
        let Choice { kind, strength, hdr, program: which } = prepared.choice;
        let (from, size, format) = (&prepared.texture, prepared.size, prepared.format);
        let mut constants = constants(kind, strength, size, hdr);
        let pass = self.passes[which].as_mut().expect("the prepared sharpening pass");
        turn_batch(list, &[(from, Is::Written, Is::Read)]);
        let mut reads = [Some((from, format)), None];
        if which == MOVES {
            constants.extend(constants_of_moves(moves, if super::without::crisper() { 0.0 } else { for_moves() }));
            // SAFETY: a plain query.
            reads[1] = Some((moves.vectors, plain(unsafe { moves.vectors.GetDesc() }.Format)));
        }
        pass.run(device, list, &constants, &reads[..prepared.choice.takes()[1] as usize], &[(out, format)], size.map(|s| s.div_ceil(block(kind))));
        if self.said.replace(which) != Some(which) {
            let of = if hdr { "light" } else { "colours" };
            let fast = if which == MOVES { format!(", {:.2} where it grows or shrinks", for_moves()) } else { String::new() };
            tracing::info!("sharpening: {} at {:.1}{fast} on a picture of {of}, {}x{}", format!("{kind:?}").to_uppercase(), strength, size[0], size[1]);
        }
        turn_batch(list, &[(from, Is::Read, Is::Home), (out, Is::Written, Is::Home)]);
    }
}

/// Makes the program for pictures of this kind before one needs it.
pub(super) fn ahead(device: &ID3D12Device, hdr: bool) {
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    let choice = Choice::now(hdr, super::upscaler::drawn_part().is_some_and(|part| part < 0.99));
    if choice.strength > 0.0 && all.passes[choice.program].is_none() {
        // (If it fails, the first picture says so.)
        all.passes[choice.program] = new_pass(device, choice).ok();
    }
}

/// Return both written targets home. Only a successful intermediate picture needs the prepared pass.
fn finish_with(list: &ID3D12GraphicsCommandList7, between: Option<&Prepared>, out: &ID3D12Resource, success: bool, sharpen: impl FnOnce(&Prepared)) {
    if let Some(prepared) = between.filter(|_| success) {
        sharpen(prepared);
    } else {
        turn_pair(list, [Some(out), between.map(|p| &p.texture)], Is::Written, Is::Home);
    }
}

/// Sharpen a successful intermediate result and return both targets home, including on failure.
pub(super) fn finish(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, between: Option<&Prepared>, out: &Tex, success: bool, moves: &Moves) {
    finish_with(list, between, &out.resource, success, |prepared| {
        let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
        all.get_or_insert_default().sharpen(device, list, prepared, &out.resource, moves);
    });
}
#[cfg(test)]
#[path = "sharpen_tests.rs"]
mod tests;

#[test]
fn tiled_hdr_matches_every_channel_at_partial_tiles_and_clamped_edges() {
    use super::testgpu::{Gpu, committed};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16G16B16A16_FLOAT;

    let Some(gpu) = Gpu::get() else { return };
    let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
    let (extent, pitch) = ([32, 19], 256);
    let len = u64::from(pitch * extent[1]);
    let buffer = || committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, len, D3D12_RESOURCE_FLAG_NONE);
    let (upload, back) = (buffer(), buffer());
    let mut seed = 0x287a_80d5u32;
    let bytes: Vec<_> = (0..len / 2).flat_map(|i| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let v = match i % 37 {
            0 => 0x7e00, 1 => 0x7c00, 2 => 0xbc00, 3 => 0x7bff,
            _ => ((seed >> 16) % 0x5000) as u16,
        };
        v.to_le_bytes()
    }).collect();
    gpu.write_buffer(&upload, 0, &bytes);
    let from = texture(&gpu.device, extent, format).unwrap();
    gpu.copy_rows(&from, &upload, format, extent, pitch, true);
    let mut programs = [1, TILE].map(|n| (Pass::shared(&gpu.device, PROGRAMS[n], 4, 1, 1).unwrap(), texture(&gpu.device, extent, format).unwrap()));
    for size in [[1, 1], [7, 9], [17, 15], [31, 19], [32, 16], extent] {
        for strength in [0.2, 0.5, 1.0] {
            let [plain, tiled] = programs.each_mut().map(|(pass, to)| {
                gpu.run(|list| {
                    turn_batch(list, &[(&from, Is::Home, Is::Read), (to, Is::Home, Is::Written)]);
                    pass.run(&gpu.device, list, &constants(Kind::Rcas, strength, size, true), &[Some((&from, format))], &[(to, format)], size.map(|s| s.div_ceil(8)));
                    turn_batch(list, &[(&from, Is::Read, Is::Home), (to, Is::Written, Is::Home)]);
                });
                gpu.copy_rows(to, &back, format, extent, pitch, false);
                gpu.read_buffer(&back, 0, len)
            });
            for y in 0..size[1] {
                let row = (y * pitch) as usize..(y * pitch + 8 * size[0]) as usize;
                assert_eq!(plain[row.clone()], tiled[row], "{size:?} strength={strength} row={y}");
            }
        }
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{said:?}");
}
