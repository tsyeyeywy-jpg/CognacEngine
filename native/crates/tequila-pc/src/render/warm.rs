//! One state for each pair of programs the world may want next, there before anything is drawn with it.
//!
//! What a draw stands still for is not a state but a pair of programs the driver has not had in this run. On an RTX 3060 (32.0.16.1088), in half an hour of
//! driving, 293 pipelines were drawn with for the first time whose pair was there in some other state: two of them held a draw up for 20 ms or more,
//! 45 ms together. Of 217 with a pair that was not, 40 did, for 24.9 s together and 2.3 s the longest. Compiled anew, a state of a pair that is there
//! takes the driver 5 to 10 ms; of one that is not, 0.5 to 2.3 s. So all of the engine's 105,000 pipelines need not be in memory, only one for each
//! pair ([`choose`]): some ten thousand, of 0.1 MB each until they are drawn with.
//!
//! The form of a surface for mirrors and probes ([`mirrored`]) has its programs, and so its pair. Where the engine is known to create it, 46 of 59 were
//! drawn with sooner or later: those go first.
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

use windows::Win32::Graphics::Direct3D12::D3D12_RT_FORMAT_ARRAY;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_UNKNOWN};

use super::ahead::{Kind, Targets, Wanted, fixed_kind, may_fade, name_of};
use super::desc::Pipeline;
use super::fast::Sum;
use super::pipelines::{PairKey, pair_key, with_key};

type Set<T> = HashSet<T, BuildHasherDefault<Sum>>;
type Map<K, V> = HashMap<K, V, BuildHasherDefault<Sum>>;

/// The world's surfaces, six targets of them ([`super::ahead::WORLD`]).
const SURFACES: [&[i32]; 2] = [&[29, 28, 28, 28, 34, 28], &[29, 28, 28, 28, 28, 28]];

/// The form in which the engine draws a surface into a mirror or a probe: one target and a depth of sixteen bits, and all else as it is. (All 169 of them
/// a PC's list had were that of a surface with the same programs, and all of those had one of two pairs of stencil masks.) None: it is no such surface.
pub(super) fn mirrored(of: &Pipeline) -> Option<Pipeline> {
    let g = of.graphics.as_ref()?;
    let targets = g.targets.RTFormats.map(|f| f.0);
    let surface = of.pixel.is_some() && SURFACES.contains(&&targets[..g.targets.NumRenderTargets.min(8) as usize]) && g.depth_format.0 == 20;
    if !surface || !matches!((g.depth.StencilReadMask, g.depth.StencilWriteMask), (0xff, 0xff | 0)) {
        return None;
    }
    let mut formats = [DXGI_FORMAT_UNKNOWN; 8];
    formats[0] = DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
    let mut g = g.clone();
    g.targets = D3D12_RT_FORMAT_ARRAY { RTFormats: formats, NumRenderTargets: 1 };
    g.depth_format = DXGI_FORMAT_D16_UNORM;
    Some(Pipeline { graphics: Some(g), ..of.clone() })
}

fn is_mirrors(of: &Pipeline) -> bool {
    of.pixel.is_some() && of.graphics.as_ref().is_some_and(|g| g.targets.NumRenderTargets == 1 && g.targets.RTFormats[0].0 == 29 && g.depth_format.0 == 55)
}

/// All a description says but its programs.
fn state(of: &Pipeline) -> u64 {
    /// Whether with the quad mask, and four programs of nine bytes ([`super::pipelines::key_into`]).
    const PROGRAMS: usize = 1 + 4 * 9;
    with_key(of, false, |key| {
        let mut sum = Sum::default();
        sum.write(&key[PROGRAMS..]);
        sum.finish()
    })
}

fn programs(of: &Pipeline) -> impl Iterator<Item = u64> {
    [of.compute, of.mesh, of.vertex, of.pixel].into_iter().flatten()
}

/// The pairs of a kind ([`fixed_kind`]) that are known, and those drawn with.
#[derive(Default)]
struct Seen {
    known: Set<PairKey>,
    drawn: Set<PairKey>,
}

impl Seen {
    fn share(&self) -> f32 {
        self.drawn.len() as f32 / self.known.union(&self.drawn).count().max(1) as f32
    }
}

/// A state nobody drew with yet, in a kind where that is so of all: hardly ever one that comes.
const UNSEEN: f32 = 0.2;
/// The form with the quad mask: a pair of its own, which a draw wants when something comes into sight.
const FADES: f32 = 0.6;
/// Without a pixel program the driver has next to nothing to compile: two of 164 held a draw up.
const DEPTH: f32 = 0.1;

/// Up to `most` pipelines of `all`: one for each pair of programs of a kind the player's world draws with that `drawn` (which is there already) has no
/// state of. The likeliest first: a kind most of whose pairs were drawn with sooner or later goes before one of which few were; and what has a program in
/// common with something drawn is near it. `quads`: also in the form that leaves out pixels.
pub(super) fn choose<'a>(all: impl Fn() -> Box<dyn Iterator<Item = &'a Pipeline> + 'a>, drawn: &[Wanted], quads: bool, most: usize) -> Vec<Wanted> {
    if most == 0 || drawn.is_empty() {
        return Vec::new();
    }
    let mut kinds = HashMap::<Option<Kind<Targets>>, Seen>::new();
    let (mut there, mut states, mut known) = (Set::default(), Map::<u64, u32>::default(), Set::default());
    for (of, quad) in drawn {
        there.insert(pair_key(of, *quad));
        known.extend(programs(of));
        kinds.entry(fixed_kind(of)).or_default().drawn.insert(pair_key(of, false));
        *states.entry(state(of)).or_default() += 1;
    }
    let mut mirrors = Set::default();
    for of in all() {
        if is_mirrors(of) {
            mirrors.insert(name_of(of, false));
        }
        // (A kind nothing was drawn in is not of this player's world: the engine creates whole families it never uses.)
        if let Some(seen) = kinds.get_mut(&fixed_kind(of)) {
            seen.known.insert(pair_key(of, false));
        }
    }
    let shares: HashMap<_, _> = kinds.into_iter().map(|(kind, seen)| (kind, seen.share())).collect();
    // Of each pair the state most was drawn in.
    let mut best = Map::<PairKey, (f32, u32, &Pipeline)>::default();
    for of in all() {
        let pair = pair_key(of, false);
        let Some(share) = shares.get(&fixed_kind(of)) else { continue };
        if there.contains(&pair) {
            continue;
        }
        let times = states.get(&state(of)).copied().unwrap_or(0);
        let near = programs(of).filter(|p| known.contains(p)).count();
        let kind = if of.compute.is_some() || of.pixel.is_some() { 1.0 } else { DEPTH };
        let score = share * kind * (1 + near) as f32 * if times > 0 { 1.0 } else { UNSEEN };
        if best.get(&pair).is_none_or(|b| (score, times) > (b.0, b.1)) {
            best.insert(pair, (score, times, of));
        }
    }
    let mut chosen: Vec<(f32, Wanted)> = Vec::with_capacity(best.len() * 2);
    let mut also = |score: f32, of: &Pipeline, chosen: &mut Vec<(f32, Wanted)>| {
        if quads && may_fade(of) && there.insert(pair_key(of, true)) {
            chosen.push((score * FADES, (of.clone(), true)));
        }
    };
    let mut named: Set<_> = drawn.iter().map(|(of, quad)| name_of(of, *quad)).collect();
    for (of, _) in drawn.iter().filter(|(_, quad)| !quad) {
        also(1.0, of, &mut chosen);
        // (Its pair is there: a few milliseconds.)
        if let Some(mirrored) = mirrored(of) {
            let name = name_of(&mirrored, false);
            if mirrors.contains(&name) && named.insert(name) {
                chosen.push((f32::INFINITY, (mirrored, false)));
            }
        }
    }
    for (score, _, of) in best.values() {
        chosen.push((*score, ((*of).clone(), false)));
        also(*score, of, &mut chosen);
    }
    chosen.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| pair_key(&a.1.0, a.1.1).cmp(&pair_key(&b.1.0, b.1.1))));
    chosen.truncate(most);
    chosen.into_iter().map(|(_, of)| of).collect()
}

#[cfg(test)]
mod tests {
    use super::super::created;
    use super::*;

    fn surface(mesh: u64, pixel: u64, formats: &[i32], depth: i32) -> Pipeline {
        let mut g = created::plain();
        g.targets.NumRenderTargets = formats.len() as u32;
        g.targets.RTFormats.iter_mut().zip(formats).for_each(|(to, f)| *to = DXGI_FORMAT(*f));
        g.depth_format = DXGI_FORMAT(depth);
        Pipeline { mesh: Some(mesh), pixel: (pixel != 0).then_some(pixel), compute: None, graphics: Some(g), ..Pipeline::compute(0, 0) }
    }

    #[test]
    fn a_surfaces_form_for_mirrors_differs_in_its_formats_alone() {
        for formats in SURFACES {
            let mut of = surface(1, 2, formats, 20);
            let g = of.graphics.as_mut().unwrap();
            (g.rasterizer.DepthBias, g.sample_mask, g.depth.StencilWriteMask) = (7, 5, 0);
            let to = mirrored(&of).unwrap();
            let is = to.graphics.as_ref().unwrap();
            assert_eq!((is.targets.NumRenderTargets, is.targets.RTFormats.map(|f| f.0), is.depth_format.0), (1, [29, 0, 0, 0, 0, 0, 0, 0], 55));
            assert_eq!((is.rasterizer.DepthBias, is.sample_mask, is.depth.StencilWriteMask, to.mesh, to.pixel), (7, 5, 0, Some(1), Some(2)));
            assert!(mirrored(&to).is_none());
            of.graphics.as_mut().unwrap().depth.StencilReadMask = 0x80;
            assert!(mirrored(&of).is_none(), "one the engine marks something with");
        }
        assert!(mirrored(&surface(1, 0, SURFACES[0], 20)).is_none() && mirrored(&surface(1, 2, &[10], 20)).is_none());
        assert!(mirrored(&surface(1, 2, SURFACES[0], 40)).is_none() && mirrored(&Pipeline::compute(1, 0)).is_none());
    }

    #[test]
    fn one_state_is_chosen_for_each_pair_the_world_may_want() {
        let glass = &[10][..];
        let other = |mut of: Pipeline| {
            of.graphics.as_mut().unwrap().rasterizer.DepthBias = 9;
            of
        };
        let all = [
            surface(1, 2, glass, 20), surface(3, 2, glass, 20), other(surface(3, 2, glass, 20)), surface(5, 6, glass, 20), surface(5, 6, glass, 20),
            surface(7, 8, &[61], 0), Pipeline::compute(30, 0), Pipeline::compute(31, 0), surface(9, 0, &[], 55), surface(10, 0, &[], 55),
        ];
        let drawn = [(surface(1, 2, glass, 20), false), (Pipeline::compute(30, 0), false), (surface(9, 0, &[], 55), false)];
        let of = |most| choose(|| Box::new(all.iter()), &drawn, true, most);
        let said = |all: &[Wanted]| all.iter().map(|(p, quad)| (p.compute.or(p.mesh).unwrap(), *quad)).collect::<Vec<_>>();
        let chosen = of(100);
        // With a program that was drawn with before those with none, one with next to nothing to compile last; none of a kind nobody drew in.
        assert_eq!(said(&chosen), [(3, false), (31, false), (5, false), (10, false)]);
        assert_eq!(chosen[0].0.graphics.as_ref().unwrap().rasterizer.DepthBias, 0, "the state that was drawn with");
        assert_eq!(said(&of(1)), [(3, false)]);
        assert!(of(0).is_empty() && choose(|| Box::new(all.iter()), &[], true, 9).is_empty());
    }

    #[test]
    fn what_fades_and_what_is_mirrored_comes_with_a_surface() {
        let mut all = vec![surface(1, 2, SURFACES[0], 20), surface(3, 4, SURFACES[0], 20)];
        all.push(mirrored(&all[0]).unwrap());
        let drawn = [(all[0].clone(), false)];
        let is = |quads| choose(|| Box::new(all.iter()), &drawn, quads, 100).iter().map(|(p, quad)| (p.mesh.unwrap(), p.graphics.as_ref().unwrap().depth_format.0, *quad)).collect::<Vec<_>>();
        assert_eq!(is(true), [(1, 55, false), (1, 20, true), (3, 20, false), (3, 20, true)]);
        assert_eq!(is(false), [(1, 55, false), (3, 20, false)]);
        // Once a mirror's form was drawn with it comes from that list.
        let drawn = [(all[0].clone(), false), (mirrored(&all[0]).unwrap(), false), (all[0].clone(), true)];
        assert_eq!(choose(|| Box::new(all.iter()), &drawn, true, 100).len(), 2);
    }

    /// `TEQUILA_TEST_LIST`: a PC's own list (`created.bin`), `TEQUILA_TEST_DRAWN`: what it drew with (`drawn.bin`), of which the last `TEQUILA_TEST_NEW` were
    /// new in the last run. No game and no card: how many of those had their pair there, and whether every form for mirrors is one that follows.
    #[test]
    #[ignore = "needs the lists runs of the game kept"]
    fn what_a_run_wanted_was_there() {
        let list = created::pipelines(&created::real()).unwrap();
        let drawn = super::super::ahead::met_in(&std::fs::read(std::env::var_os("TEQUILA_TEST_DRAWN").expect("TEQUILA_TEST_DRAWN")).unwrap());
        let new = std::env::var("TEQUILA_TEST_NEW").map_or(562, |n| n.parse().unwrap());
        let follows: Set<_> = list.iter().filter_map(mirrored).map(|m| name_of(&m, false)).collect();
        let mirrors: Vec<_> = list.iter().filter(|p| is_mirrors(p)).collect();
        let derived = mirrors.iter().filter(|p| follows.contains(&name_of(p, false))).count();
        println!("{} forms for mirrors, {derived} of them follow from a surface; {} would", mirrors.len(), follows.len());
        let (before, last) = drawn.split_at(drawn.len() - new);
        let pairs = |some: &[Wanted]| some.iter().map(|(of, quad)| pair_key(of, *quad)).collect::<Set<_>>();
        let wants = |there: &Set<PairKey>| pairs(last).difference(there).count();
        let mut there = pairs(before);
        println!("{} drawn before; of the {} new ones {} pairs were not there", before.len(), last.len(), wants(&there));
        let began = std::time::Instant::now();
        let chosen = choose(|| Box::new(list.iter()), before, true, usize::MAX);
        println!("{} chosen in {:.0} ms", chosen.len(), began.elapsed().as_secs_f64() * 1000.0);
        for (n, some) in chosen.chunks(1000).enumerate() {
            there.extend(pairs(some));
            println!("{:6} there: {} pairs are not", (n + 1) * 1000, wants(&there));
        }
        assert_eq!(derived, mirrors.len());
    }
}
