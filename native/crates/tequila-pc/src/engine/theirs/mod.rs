//! SHI8: faults of the title's own code that others found and put right, brought here from Suspect 3.0.1's classic engine (GPL-3.0-or-later). The native
//! version runs the same build at the same places, and every one of them compares the code before it changes any of it. Each file says whose work it is
//! and which switch leaves the title's code as it was.
mod entity_components;
mod event_pool;
mod first_speed;
mod interior_bounds;
mod model_check;
mod page_transitions;
mod script_rate;
mod title_code;
mod vehicle_lod_distances;
mod water_glass;

/// Puts all of them in place.
///
/// # Safety
/// The program of this build is mapped at `base` for good, and nothing of it runs yet.
pub(super) unsafe fn install(build: &str, base: usize) {
    model_check::install(build, base);
    water_glass::install(build, base);
    event_pool::install(build, base);
    vehicle_lod_distances::install(build, base);
    interior_bounds::install(build, base);
    entity_components::install(build, base);
    page_transitions::install(build, base);
    script_rate::install(build, base);
    // SAFETY: by contract.
    unsafe { first_speed::install(build, base) };
}

/// Once in a while: what the guards that count have to say.
pub(crate) fn say() {
    model_check::frame();
}
