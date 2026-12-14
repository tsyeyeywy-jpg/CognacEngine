//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

/// The least anisotropy a heap sampler the title made anisotropic gets
/// (the layer's `anisotropy` option, [`ask_anisotropy`]): 0 leaves the
/// title's own. Samplers without the title's anisotropic filter keep
/// theirs (point and bilinear lookups, comparison and min/max reductions of
/// screen-space passes are never made anisotropic), and so do the static
/// samplers of root signatures: a change there would make every cached
/// pipeline blob unusable.
static ANISOTROPY: AtomicU32 = AtomicU32::new(0);

/// Heap samplers whose anisotropy [`finish`] raised.
static RAISED: AtomicU64 = AtomicU64::new(0);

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

/// How the anisotropy option stands, for the menu.
pub fn anisotropy_status() -> String {
    match ANISOTROPY.load(Relaxed) {
        0 => String::new(),
        n => format!("at least {n}x; {} samplers raised so far", RAISED.load(Relaxed)),
    }
}

/// Whether a host filter is one of the anisotropic ones
/// (`D3D12_ANISOTROPIC_FILTERING_BIT`).
const fn anisotropic(filter: D3D12_FILTER) -> bool {
    filter.0 & 0x40 != 0
}

/// The anisotropy of `desc`, raised to the least asked ([`ANISOTROPY`])
/// if the title made it anisotropic.
pub(crate) fn finish(desc: &mut D3D12_SAMPLER_DESC) {
    let least = ANISOTROPY.load(Relaxed);
    if raise(desc, least) {
        RAISED.fetch_add(1, Relaxed);
    }
}

fn raise(desc: &mut D3D12_SAMPLER_DESC, least: u32) -> bool {
    if least == 0 || !anisotropic(desc.Filter) || desc.MaxAnisotropy >= least {
        return false;
    }
    desc.MaxAnisotropy = least.min(16);
    true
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
}
