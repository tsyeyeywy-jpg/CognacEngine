//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

/// The least anisotropy a heap sampler the title made anisotropic gets
/// (the layer's `anisotropy` option, [`ask_anisotropy`]): 0 leaves the
/// title's own. Samplers without the title's anisotropic filter keep
/// theirs (point and bilinear lookups, comparison and min/max reductions of
/// screen-space passes are never made anisotropic), and so do the static
/// samplers of root signatures: a change there would make every cached
/// pipeline blob unusable. [`ALL`] adds the plain trilinear samplers of
/// repeating textures.
static ANISOTROPY: AtomicU32 = AtomicU32::new(0);

/// The plain trilinear heap samplers of repeating textures
/// ([`Class::TrilinearRepeating`]) get [`ANISOTROPY`] too (the layer's
/// `anisotropy_all` option, [`ask_anisotropy_all`]). Off by default: not seen
/// in the game yet. The plan: [`census`] says in any run how many samplers it
/// would change, and an A/B at the same place shows the picture and the
/// card's time; on by default if surfaces seen at a slant are sharper and
/// neither shimmer nor cost says otherwise, else it goes.
static ALL: AtomicBool = AtomicBool::new(false);

/// What a heap sampler of the title's is for, as far as its description
/// says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    /// The title made it anisotropic.
    Anisotropic,
    /// Trilinear over a range of levels, with the texture repeating in U and
    /// V: the surfaces of the world (roads, walls) the title filters without
    /// anisotropy.
    TrilinearRepeating,
    /// Trilinear otherwise: clamped or with a border (screen passes, decals,
    /// tables), or held at one level.
    TrilinearOther,
    PointOrBilinear,
    /// It compares, or takes a minimum or a maximum.
    CompareOrReduce,
}

const CLASSES: usize = 5;

/// Heap samplers made so far by [`Class`], and those of them that [`finish`]
/// gave more anisotropy.
static MADE: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static RAISED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
/// Of the anisotropic and the trilinear repeating ones, how many by their LOD
/// bias ([`bias_group`]): a surface's sharpness under an upscaler hangs on it.
static BIAS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn class(desc: &D3D12_SAMPLER_DESC) -> Class {
    let repeats = |m: D3D12_TEXTURE_ADDRESS_MODE| {
        m == D3D12_TEXTURE_ADDRESS_MODE_WRAP || m == D3D12_TEXTURE_ADDRESS_MODE_MIRROR
    };
    // Bits 7 and 8: none 0, comparison 1, minimum 2, maximum 3.
    if desc.Filter.0 >> 7 & 3 != 0 {
        Class::CompareOrReduce
    } else if anisotropic(desc.Filter) {
        Class::Anisotropic
    } else if desc.Filter != D3D12_FILTER_MIN_MAG_MIP_LINEAR {
        Class::PointOrBilinear
    } else if repeats(desc.AddressU) && repeats(desc.AddressV) && desc.MaxLOD > desc.MinLOD {
        Class::TrilinearRepeating
    } else {
        Class::TrilinearOther
    }
}

/// -1 or less, to -0.25, about none, more.
fn bias_group(bias: f32) -> usize {
    match bias {
        b if b <= -1.0 => 0,
        b if b < -0.25 => 1,
        b if b <= 0.25 => 2,
        _ => 3,
    }
}

/// Sets the least anisotropy of the title's anisotropic heap samplers:
/// 0 the title's own, else 2, 4, 8 or 16 (other numbers to the next of
/// those). Samplers made from then on have it.
pub fn ask_anisotropy(n: u32) {
    let n = if n == 0 { 0 } else { n.clamp(2, 16).next_power_of_two().min(16) };
    if ANISOTROPY.swap(n, Relaxed) != n {
        if n == 0 {
            tracing::info!("samplers: the title's own anisotropy");
        } else {
            tracing::info!(at_least = n, "samplers: the title's anisotropic heap samplers get at least this anisotropy");
        }
    }
}

/// Gives the plain trilinear heap samplers of repeating textures the
/// anisotropy of [`ask_anisotropy`] too, or leaves them as the title makes
/// them. Samplers made from then on have it.
pub fn ask_anisotropy_all(on: bool) {
    if ALL.swap(on, Relaxed) != on {
        if on {
            tracing::info!("samplers: the title's trilinear heap samplers of repeating textures are made anisotropic");
        } else {
            tracing::info!("samplers: the title's trilinear heap samplers stay trilinear");
        }
    }
}

/// How the anisotropy option stands, for the menu.
pub fn anisotropy_status() -> String {
    match ANISOTROPY.load(Relaxed) {
        0 => String::new(),
        n => {
            let raised = counts(&RAISED);
            let raised = raised[Class::Anisotropic as usize] + raised[Class::CompareOrReduce as usize];
            format!("at least {n}x; {raised} samplers raised so far")
        }
    }
}

/// How the option for all surfaces stands, for the menu.
pub fn anisotropy_all_status() -> String {
    match (ALL.load(Relaxed), ANISOTROPY.load(Relaxed)) {
        (false, _) => String::new(),
        (true, 0) => "does nothing while the anisotropy is the title's own".to_owned(),
        (true, n) => {
            format!("{n}x; {} trilinear samplers changed so far", counts(&RAISED)[Class::TrilinearRepeating as usize])
        }
    }
}

fn counts<const N: usize>(of: &[AtomicU64; N]) -> [u64; N] {
    std::array::from_fn(|i| of[i].load(Relaxed))
}

/// Whether a host filter is one of the anisotropic ones
/// (`D3D12_ANISOTROPIC_FILTERING_BIT`).
const fn anisotropic(filter: D3D12_FILTER) -> bool {
    filter.0 & 0x40 != 0
}

/// The anisotropy of `desc`, a heap sampler of the title's, raised to the
/// least asked ([`ANISOTROPY`]) if the title made it anisotropic, and with
/// [`ALL`] if it is a plain trilinear one of a repeating texture. Counted for
/// the census.
pub(crate) fn finish(desc: &mut D3D12_SAMPLER_DESC) {
    let class = class(desc);
    MADE[class as usize].fetch_add(1, Relaxed);
    if matches!(class, Class::Anisotropic | Class::TrilinearRepeating) {
        BIAS[bias_group(desc.MipLODBias)].fetch_add(1, Relaxed);
    }
    if raise(desc, class, ANISOTROPY.load(Relaxed), ALL.load(Relaxed)) {
        RAISED[class as usize].fetch_add(1, Relaxed);
    }
}

fn raise(desc: &mut D3D12_SAMPLER_DESC, class: Class, least: u32, all: bool) -> bool {
    if least == 0 {
        return false;
    }
    if anisotropic(desc.Filter) {
        if desc.MaxAnisotropy >= least {
            return false;
        }
    } else if all && class == Class::TrilinearRepeating {
        desc.Filter = D3D12_FILTER_ANISOTROPIC;
    } else {
        return false;
    }
    desc.MaxAnisotropy = least.min(16);
    true
}

/// The draws of a frame of the world (a menu or a loading screen has fewer),
/// and the frames of it before the census: a minute or two, with the
/// materials of the first streets in.
const WORLD_DRAWS: u64 = 1000;
const WORLD_FRAMES: u32 = 1800;

/// The title's frames as [`frame_passed`] sees them.
struct Watch {
    frame: u64,
    drawn: u64,
    world: u32,
}

impl Watch {
    /// A call at the title's frame `frame` with `drawn` draws so far: true
    /// once the world has been drawn for long enough.
    fn passed(&mut self, frame: u64, drawn: u64) -> bool {
        let frames = frame.saturating_sub(self.frame);
        if frames == 0 {
            return false;
        }
        let draws = drawn.saturating_sub(self.drawn) / frames;
        (self.frame, self.drawn) = (frame, drawn);
        if draws >= WORLD_DRAWS {
            self.world += 1;
        }
        self.world >= WORLD_FRAMES
    }
}

/// Once a frame of the title's, from its settings manager's condition
/// (`larp_hle::settings::asking`): one line of the run's log says what kinds
/// of heap samplers the title made, when the world has been there a while.
pub fn frame_passed() {
    static SAID: AtomicBool = AtomicBool::new(false);
    static WATCH: Mutex<Watch> = Mutex::new(Watch { frame: 0, drawn: 0, world: 0 });
    if SAID.load(Relaxed) {
        return;
    }
    let due = WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .passed(crate::frame::current(), crate::draw::drawn());
    if due && !SAID.swap(true, Relaxed) {
        let line = census(counts(&MADE), counts(&RAISED), counts(&BIAS), ANISOTROPY.load(Relaxed), ALL.load(Relaxed));
        tracing::info!("{line}");
    }
}

/// The census of the title's heap samplers: what `anisotropy` raised, and how
/// many `anisotropy_all` changes or would change. A sampler the title makes
/// again counts again.
fn census(made: [u64; CLASSES], raised: [u64; CLASSES], bias: [u64; 4], least: u32, all: bool) -> String {
    let [anisotropic, repeating, trilinear, plain, compare] = made;
    let [up, changed, _, _, up_compare] = raised;
    format!(
        "heap samplers the title has made: {anisotropic} anisotropic ({up} raised to {least}x), {repeating} trilinear \
         of repeating textures ({changed} made anisotropic, anisotropy_all {}), {trilinear} trilinear otherwise, \
         {plain} point or bilinear, {compare} comparing or min/max ({up_compare} raised); LOD bias of the first two \
         kinds: {} at -1 or less, {} to -0.25, {} about 0, {} above",
        if all { "on" } else { "off" },
        bias[0],
        bias[1],
        bias[2],
        bias[3],
    )
}

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    fn host(&self) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            // Tequila 94e3ef8: leave LARP_MIP_BIAS to the shared host policy.
            MipLODBias: self.bias,
            MaxAnisotropy: if aniso {
                self.anisotropy.clamp(1, 16)
            } else {
                1
            },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: self.min_lod,
            // Without a mip filter the console samples mip 0 only.
            MaxLOD: if self.mip == 0 {
                self.min_lod
            } else {
                self.max_lod
            },
        }
    }
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: f(11),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(filter: D3D12_FILTER, anisotropy: u32) -> D3D12_SAMPLER_DESC {
        D3D12_SAMPLER_DESC { Filter: filter, MaxAnisotropy: anisotropy, ..Default::default() }
    }

    /// `anisotropy` alone, as [`finish`] does it.
    fn raise(desc: &mut D3D12_SAMPLER_DESC, least: u32) -> bool {
        super::raise(desc, class(desc), least, false)
    }

    /// `anisotropy` and `anisotropy_all`.
    fn raise_all(desc: &mut D3D12_SAMPLER_DESC, least: u32) -> bool {
        super::raise(desc, class(desc), least, true)
    }

    /// A surface's sampler: trilinear, repeating, every level.
    fn surface() -> D3D12_SAMPLER_DESC {
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            MipLODBias: -1.5,
            MaxAnisotropy: 1,
            BorderColor: [0.25, 0.5, 0.75, 1.0],
            MinLOD: 0.0,
            MaxLOD: 13.0,
            ..Default::default()
        }
    }

    #[test]
    fn console_passes_title_bias_to_the_shared_policy_unchanged() {
        let mut words = [0; 27];
        words[10] = 8.0f32.to_bits();
        for filters in [[1, 1, 2], [3, 3, 2], [0, 0, 1], [1, 1, 0]] {
            words[1..=3].copy_from_slice(&filters);
            for bias in [-1.5f32, -0.0, 0.5] {
                words[11] = bias.to_bits();
                assert_eq!(console(&words).MipLODBias.to_bits(), words[11]);
            }
        }
    }

    #[test]
    fn only_anisotropic_samplers_are_raised() {
        let mut aniso = desc(D3D12_FILTER_ANISOTROPIC, 4);
        assert!(raise(&mut aniso, 16));
        assert_eq!(aniso.MaxAnisotropy, 16);

        let mut compare = desc(D3D12_FILTER_COMPARISON_ANISOTROPIC, 2);
        assert!(raise(&mut compare, 8));
        assert_eq!(compare.MaxAnisotropy, 8);

        for filter in [
            D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            D3D12_FILTER_MIN_MAG_MIP_POINT,
            D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT,
            D3D12_FILTER_MINIMUM_MIN_MAG_MIP_LINEAR,
        ] {
            let mut plain = desc(filter, 1);
            assert!(!raise(&mut plain, 16), "{filter:?}");
            assert_eq!(plain.MaxAnisotropy, 1);
        }
    }

    #[test]
    fn the_titles_own_is_kept_when_higher_or_when_off() {
        let mut aniso = desc(D3D12_FILTER_ANISOTROPIC, 16);
        assert!(!raise(&mut aniso, 8));
        assert_eq!(aniso.MaxAnisotropy, 16);
        let mut low = desc(D3D12_FILTER_ANISOTROPIC, 2);
        assert!(!raise(&mut low, 0));
        assert_eq!(low.MaxAnisotropy, 2);
    }

    #[test]
    fn a_console_anisotropic_sampler_maps_to_the_host_anisotropic_filter() {
        let mut words = [0u32; 27];
        words[1] = 3; // anisotropic bilinear magnification
        words[2] = 3; // and minification
        words[3] = 2; // linear mips
        words[10] = 13.0f32.to_bits();
        words[13] = 4;
        let mut host = console(&words);
        assert!(anisotropic(host.Filter));
        assert_eq!(host.MaxAnisotropy, 4);
        assert!(raise(&mut host, 16));
        assert_eq!(host.MaxAnisotropy, 16);
    }

    #[test]
    fn anisotropy_all_takes_in_the_trilinear_samplers_of_repeating_textures() {
        for (u, v) in [
            (D3D12_TEXTURE_ADDRESS_MODE_WRAP, D3D12_TEXTURE_ADDRESS_MODE_WRAP),
            (D3D12_TEXTURE_ADDRESS_MODE_MIRROR, D3D12_TEXTURE_ADDRESS_MODE_WRAP),
            (D3D12_TEXTURE_ADDRESS_MODE_WRAP, D3D12_TEXTURE_ADDRESS_MODE_MIRROR),
            (D3D12_TEXTURE_ADDRESS_MODE_MIRROR, D3D12_TEXTURE_ADDRESS_MODE_MIRROR),
        ] {
            let plain = D3D12_SAMPLER_DESC { AddressU: u, AddressV: v, ..surface() };
            assert_eq!(class(&plain), Class::TrilinearRepeating);
            let mut all = plain;
            assert!(raise_all(&mut all, 16));
            assert_eq!((all.Filter, all.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 16));
            // The rest is the title's: its level bias and range, its
            // addressing and its border.
            assert_eq!((all.AddressU, all.AddressV, all.AddressW), (u, v, plain.AddressW));
            assert_eq!((all.MipLODBias, all.MinLOD, all.MaxLOD), (-1.5, 0.0, 13.0));
            assert_eq!((all.BorderColor, all.ComparisonFunc), (plain.BorderColor, plain.ComparisonFunc));

            // With the option off, or no anisotropy asked, it stays as it is.
            let mut off = plain;
            assert!(!raise(&mut off, 16));
            assert_eq!((off.Filter, off.MaxAnisotropy), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));
            let mut none = plain;
            assert!(!raise_all(&mut none, 0));
            assert_eq!((none.Filter, none.MaxAnisotropy), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));
        }
        // The title's anisotropic ones are raised as without it.
        let mut aniso = desc(D3D12_FILTER_ANISOTROPIC, 4);
        assert!(raise_all(&mut aniso, 16));
        assert_eq!(aniso.MaxAnisotropy, 16);
        assert!(!raise_all(&mut aniso, 8));
    }

    /// Every other sampler: comparison, minimum and maximum, point and
    /// bilinear, clamped or bordered in U or V, and those held at one level
    /// or without a range that makes sense.
    #[test]
    fn anisotropy_all_leaves_every_other_sampler_alone() {
        let untouched = |plain: D3D12_SAMPLER_DESC, expected: Class| {
            assert_eq!(class(&plain), expected, "{:?}", plain.Filter);
            let mut all = plain;
            assert!(!raise_all(&mut all, 16), "{:?}", plain.Filter);
            assert_eq!((all.Filter, all.MaxAnisotropy), (plain.Filter, plain.MaxAnisotropy));
        };
        for filter in 0..0x200 {
            let filter = D3D12_FILTER(filter);
            let plain = D3D12_SAMPLER_DESC { Filter: filter, ..surface() };
            if filter == D3D12_FILTER_MIN_MAG_MIP_LINEAR || anisotropic(filter) {
                continue;
            }
            untouched(plain, if filter.0 >= 0x80 { Class::CompareOrReduce } else { Class::PointOrBilinear });
        }
        for (u, v) in [
            (D3D12_TEXTURE_ADDRESS_MODE_CLAMP, D3D12_TEXTURE_ADDRESS_MODE_CLAMP),
            (D3D12_TEXTURE_ADDRESS_MODE_WRAP, D3D12_TEXTURE_ADDRESS_MODE_CLAMP),
            (D3D12_TEXTURE_ADDRESS_MODE_CLAMP, D3D12_TEXTURE_ADDRESS_MODE_WRAP),
            (D3D12_TEXTURE_ADDRESS_MODE_BORDER, D3D12_TEXTURE_ADDRESS_MODE_WRAP),
            (D3D12_TEXTURE_ADDRESS_MODE_MIRROR, D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE),
        ] {
            untouched(D3D12_SAMPLER_DESC { AddressU: u, AddressV: v, ..surface() }, Class::TrilinearOther);
        }
        for (least, most) in [(0.0, 0.0), (3.0, 3.0), (4.0, 2.0), (0.0, f32::NAN), (f32::NAN, 13.0)] {
            untouched(D3D12_SAMPLER_DESC { MinLOD: least, MaxLOD: most, ..surface() }, Class::TrilinearOther);
        }
    }

    /// A console description without a mip filter is held at one level, so
    /// it is no surface's; with linear mips it is.
    #[test]
    fn a_console_trilinear_sampler_is_taken_in_by_its_levels() {
        let mut words = [0u32; 27];
        words[1] = 1; // bilinear magnification
        words[2] = 1; // and minification
        words[3] = 2; // linear mips
        (words[6], words[7], words[8]) = (1, 1, 1); // wrap
        words[10] = 13.0f32.to_bits();
        let mut host = console(&words);
        assert_eq!(class(&host), Class::TrilinearRepeating);
        assert!(raise_all(&mut host, 8));
        assert_eq!((host.Filter, host.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 8));
        words[3] = 0;
        assert_eq!(class(&console(&words)), Class::PointOrBilinear);
        // Comparing (less): a shadow lookup, whatever its addressing.
        (words[3], words[16]) = (2, 2);
        let mut shadow = console(&words);
        assert_eq!(class(&shadow), Class::CompareOrReduce);
        assert!(!raise_all(&mut shadow, 16));
    }

    /// The census waits for the world: frames with few draws, and calls in
    /// the same frame, do not count.
    #[test]
    fn the_census_waits_for_the_world() {
        let mut watch = Watch { frame: 0, drawn: 0, world: 0 };
        let (mut frame, mut drawn) = (0, 0);
        for _ in 0..10 * WORLD_FRAMES {
            frame += 1;
            drawn += WORLD_DRAWS - 1;
            assert!(!watch.passed(frame, drawn), "a menu");
        }
        for n in 1..=WORLD_FRAMES {
            frame += 1;
            drawn += 12_000;
            assert_eq!(watch.passed(frame, drawn), n == WORLD_FRAMES, "frame {n}");
            assert!(!watch.passed(frame, drawn), "the same frame again");
        }
        // Several frames between two calls count by their mean.
        let mut watch = Watch { frame: 0, drawn: 0, world: WORLD_FRAMES - 1 };
        assert!(!watch.passed(10, 10 * WORLD_DRAWS - 1));
        assert!(watch.passed(20, 20 * WORLD_DRAWS - 1));
    }

    #[test]
    fn the_census_says_every_kind() {
        let line = census([11, 22, 33, 44, 55], [7, 0, 0, 0, 2], [1, 2, 3, 4], 16, false);
        for part in [
            "11 anisotropic (7 raised to 16x)",
            "22 trilinear of repeating textures (0 made anisotropic, anisotropy_all off)",
            "33 trilinear otherwise",
            "44 point or bilinear",
            "55 comparing or min/max (2 raised)",
            "1 at -1 or less, 2 to -0.25, 3 about 0, 4 above",
        ] {
            assert!(line.contains(part), "{part}: {line}");
        }
        assert!(!line.contains("  "), "{line}");
        assert_eq!([-1.5, -1.0, -0.5, -0.25, 0.0, 0.25, 1.0].map(bias_group), [0, 0, 1, 2, 2, 2, 3]);
    }
}
