//! Which pipelines the start leaves cold, for the log.
//!
//! The host driver compiles a mesh shader at the first pipeline it comes
//! with in the process, from a blob too ([`super::Queue::pop_graphics`]), and
//! most pipelines end the start as blobs only: the first draw of one whose
//! mesh shader no live pipeline carries stands for that compile. All 58 of
//! the logged waits of 104 to 2,095 ms in play were such; with a live mesh
//! shader a first draw took 2 to 20 ms.
//!
//! [`tell`] says once, when the menu's hold ends, how many pipelines are in
//! that state. [`note_listed`] gives each listed creation its place among the
//! title's creations and its distance to the nearest one drawn in an earlier
//! run, so that the line of a wait in play ([`super::wait_for`]) says which
//! choice of the start would have reached the pipeline.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::Pending;

/// No place in the list, or no drawn creation in it
/// ([`Pending::listed_at`], [`Pending::drawn_off`]).
pub(super) const UNKNOWN: u32 = u32::MAX;

/// For each of the listed creations, in the title's order, how many
/// creations away the nearest one `drawn` in an earlier run is: 0 for a drawn
/// one itself, [`UNKNOWN`] throughout if none is drawn.
fn drawn_distances(drawn: &[bool]) -> Vec<u32> {
    let mut away = vec![UNKNOWN; drawn.len()];
    let mut pass = |order: &mut dyn Iterator<Item = usize>| {
        let mut last = UNKNOWN;
        for i in order {
            last = if drawn[i] { 0 } else { last.saturating_add(1) };
            away[i] = away[i].min(last);
        }
    };
    pass(&mut (0..drawn.len()));
    pass(&mut (0..drawn.len()).rev());
    away
}

/// Gives each of the `listed` creations its place in the title's order and
/// its distance to the nearest one a draw asked for in an earlier run
/// ([`place`]). With the drawn ones' retention off that list is not read, and
/// no distance is known.
pub(super) fn note_listed(listed: &[Arc<Pending>]) {
    let read = super::keep_drawn_pipelines_enabled();
    let drawn: Vec<bool> = listed.iter().map(|p| read && !p.computes() && super::drawn_before(p.key())).collect();
    place(listed, &drawn);
}

/// [`note_listed`], given which of them are `drawn`.
pub(super) fn place(listed: &[Arc<Pending>], drawn: &[bool]) {
    for ((i, p), away) in listed.iter().enumerate().zip(drawn_distances(drawn)) {
        p.listed_at.store(u32::try_from(i).unwrap_or(UNKNOWN), Ordering::Relaxed);
        p.drawn_off.store(away, Ordering::Relaxed);
    }
}

/// The place [`note_listed`] gave `p` and its distance to the nearest drawn
/// creation, each `None` if it has none; a quad mask variant's are its base's.
pub(super) fn place_of(p: &Pending) -> [Option<u32>; 2] {
    let p = p.base.as_deref().unwrap_or(p);
    [&p.listed_at, &p.drawn_off].map(|n| Some(n.load(Ordering::Relaxed)).filter(|&n| n != UNKNOWN))
}

/// What identifies `p`'s mesh shader: its shared container (never freed). A
/// quad mask variant has its base's mesh program ([`Pending::stage_keys`]).
pub(super) fn mesh_of(p: &Pending) -> Option<usize> {
    p.shaders.iter().find(|s| s.stage == "mesh").map(|s| Arc::as_ptr(s) as usize)
}

/// Whether `p`'s host pipeline is made and kept.
pub(super) fn live(p: &Pending) -> bool {
    matches!(p.made.get(), Some(Some(_)))
}

/// Every pipeline with a mesh stage: listed, created by the title, and quad
/// mask variants.
pub(super) fn mesh_pipelines() -> Vec<Arc<Pending>> {
    // Out of the table first and looked at then: the title takes its lock at
    // every creation.
    let all: Vec<Arc<Pending>> = {
        let shared = super::SHARED.lock().unwrap_or_else(|e| e.into_inner());
        shared.as_ref().map_or_else(Vec::new, |all| all.values().cloned().collect())
    };
    all.into_iter().filter(|p| mesh_of(p).is_some()).collect()
}

/// How the pipelines with a mesh stage stand ([`left_cold`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Left {
    /// Passed over or released at the start: there is only the blob.
    blob_only: u64,
    /// Of those, the ones whose mesh shader no live pipeline carries, and how
    /// many such mesh shaders there are.
    cold: u64,
    cold_shaders: u64,
}

/// Counts those of `meshes` with only their blob, and of them the ones whose
/// mesh shader none that is `live` carries. A quad mask variant carries its
/// base's, and is not counted itself: its draws have the base meanwhile.
fn left_cold(meshes: &[Arc<Pending>], live: impl Fn(&Pending) -> bool) -> Left {
    let warm: HashSet<usize> = meshes.iter().filter(|p| live(p)).filter_map(|p| mesh_of(p)).collect();
    let mut cold_shaders = HashSet::new();
    let mut left = Left::default();
    for p in meshes {
        if p.base.is_some() || !p.warmed.load(Ordering::Relaxed) || p.made.get().is_some() {
            continue;
        }
        left.blob_only += 1;
        if let Some(mesh) = mesh_of(p).filter(|mesh| !warm.contains(mesh)) {
            left.cold += 1;
            cold_shaders.insert(mesh);
        }
    }
    left.cold_shaders = cold_shaders.len() as u64;
    left
}

/// Says what the start left cold: once, by the progress thread, when the
/// menu's hold has ended.
pub(super) fn tell() {
    let began = Instant::now();
    let meshes = mesh_pipelines();
    let left = left_cold(&meshes, live);
    tracing::info!(
        mesh_pipelines = meshes.len(),
        blob_only = left.blob_only,
        with_a_cold_mesh_shader = left.cold,
        cold_mesh_shaders = left.cold_shaders,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: those with a mesh stage the start left as blobs only; the first draw with a mesh shader no live \
         pipeline carries stands for the host driver's compile of it"
    );
}

#[cfg(test)]
mod tests {
    use super::super::tests::shader;
    use super::*;

    fn of(stages: &[&Arc<super::super::Shader>]) -> Arc<Pending> {
        Arc::new(Pending::new(stages.iter().map(|&s| s.clone()).collect(), None))
    }

    #[test]
    fn a_creation_is_as_far_from_a_drawn_one_as_the_nearest_on_either_side() {
        let drawn = [false, false, true, false, false, false, false, true];
        assert_eq!(drawn_distances(&drawn), [2, 1, 0, 1, 2, 2, 1, 0]);
        // Only one side has one.
        assert_eq!(drawn_distances(&[true, false, false]), [0, 1, 2]);
        assert_eq!(drawn_distances(&[false, false, true]), [2, 1, 0]);
        // None drawn: not known, and no overflow on the way.
        assert_eq!(drawn_distances(&[false; 3]), [UNKNOWN; 3]);
        assert!(drawn_distances(&[]).is_empty());
    }

    #[test]
    fn a_listed_pipeline_says_its_place_and_its_variant_the_same() {
        let listed: Vec<Arc<Pending>> = (0..4).map(|i| of(&[&shader("mesh", &format!("m{i}"))])).collect();
        place(&listed, &[true, false, false, false]);
        assert_eq!(place_of(&listed[0]), [Some(0), Some(0)]);
        assert_eq!(place_of(&listed[3]), [Some(3), Some(3)]);
        assert_eq!(place_of(&Pending::quad_of(&listed[2])), [Some(2), Some(2)]);
        // No creation of the list drawn: a place, and no distance.
        place(&listed, &[false; 4]);
        assert_eq!(place_of(&listed[1]), [Some(1), None]);
        // Created by the title and not listed: neither.
        assert_eq!(place_of(&of(&[&shader("mesh", "new")])), [None, None]);
    }

    #[test]
    fn only_blob_only_mesh_pipelines_without_a_live_mesh_shader_are_cold() {
        let [m1, m2, m3] = ["m1", "m2", "m3"].map(|n| shader("mesh", n));
        let [a, b] = ["a", "b"].map(|n| shader("pixel", n));
        // m1: one live, one blob only. m2: two blob only. m3: its base blob
        // only, its quad mask variant live.
        let meshes = [of(&[&m1, &a]), of(&[&m1, &b]), of(&[&m2, &a]), of(&[&m2, &b]), of(&[&m3, &a])];
        let variant = Arc::new(Pending::quad_of(&meshes[4]));
        for p in &meshes[1..] {
            p.warmed.store(true, Ordering::Relaxed);
        }
        let all: Vec<Arc<Pending>> = meshes.iter().chain([&variant]).cloned().collect();
        let live = |p: &Pending| std::ptr::eq(p, &*meshes[0]) || std::ptr::eq(p, &*variant);
        assert_eq!(left_cold(&all, live), Left { blob_only: 4, cold: 2, cold_shaders: 1 });
        // Nothing live: every blob-only one is cold; the variant is none of them.
        variant.warmed.store(true, Ordering::Relaxed);
        assert_eq!(left_cold(&all, |_| false), Left { blob_only: 4, cold: 4, cold_shaders: 3 });

        // Refused by the host is an answer, not a blob; one still queued is
        // neither; and what is not live carries no shader.
        let _ = meshes[2].made.set(None);
        meshes[3].warmed.store(false, Ordering::Relaxed);
        assert!(!super::live(&meshes[2]));
        assert_eq!(left_cold(&all, live), Left { blob_only: 2, cold: 0, cold_shaders: 0 });
        assert_eq!(left_cold(&[], live), Left::default());
    }
}
