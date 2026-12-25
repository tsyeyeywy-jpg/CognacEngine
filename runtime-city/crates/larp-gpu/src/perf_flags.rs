//! Environment-variable feature flags for GPU CPU-overhead optimizations.
//! Every optimization defaults to ON; set `<FLAG>=0` or `<FLAG>=off` to
//! disable it for A/B testing without rebuilding.

use std::sync::OnceLock;

#[inline]
pub(crate) fn env_bool(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_on(std::env::var_os(var).as_deref());
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

/// Whether a flag's value leaves its optimization on: unset, or anything but
/// `0` / `off`. The value is trimmed first: `set COGNAC_OPT_COPY_BATCH=0 ` in a
/// `.cmd` keeps the space, and the switch must still turn the path off.
fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"))
}

#[inline]
pub(crate) fn fast_heap_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "COGNAC_FAST_HEAP_TABLES", "fast heap table cache")
}

#[inline]
pub(crate) fn opt_copy_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "COGNAC_OPT_COPY_BATCH", "copy-upload batching & coalescing")
}

#[inline]
pub(crate) fn opt_view_mirror() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "COGNAC_OPT_VIEW_MIRROR", "descriptor view mirror fast path")
}

#[inline]
pub(crate) fn opt_list_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "COGNAC_OPT_LIST_REUSE", "command-list reset/recycle fast path")
}

#[inline]
pub(crate) fn opt_release_held() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "COGNAC_OPT_RELEASE_HELD",
        "non-blocking release_held + bounded COM reaper",
    )
}

/// Whether to install the title's native fence wait detour on supported builds.
pub fn opt_fence_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "COGNAC_OPT_FENCE_WAIT", "title fence wait")
}

#[inline]
pub(crate) fn opt_skip_untouched_lists() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "COGNAC_OPT_SKIP_UNTOUCHED_LISTS",
        "skip submitting untouched title command lists",
    )
}

/// Whether the placed buffers' spare heaps go back to the system once idle
/// (`crate::heaps::trim_idle`); `0` keeps each kind's spares however long
/// they idle, as before.
pub(crate) fn opt_idle_heaps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "COGNAC_OPT_IDLE_HEAPS", "idle spare heaps of placed buffers released")
}

/// A switch that can also be set while the title runs: 0 not read yet, 1 off,
/// 2 on. Unset, it takes its variable's value at the first read
/// ([`env_bool`]); [`Live::set`] wins over the variable from then on.
pub(crate) struct Live {
    state: std::sync::atomic::AtomicU8,
    read: OnceLock<bool>,
    var: &'static str,
    label: &'static str,
    /// What it is with the variable unset.
    unset: bool,
}

impl Live {
    pub(crate) const fn new(var: &'static str, label: &'static str) -> Self {
        Self { state: std::sync::atomic::AtomicU8::new(0), read: OnceLock::new(), var, label, unset: true }
    }

    /// One that is off with its variable unset.
    pub(crate) const fn off(var: &'static str, label: &'static str) -> Self {
        Self { state: std::sync::atomic::AtomicU8::new(0), read: OnceLock::new(), var, label, unset: false }
    }

    /// What the variable says, read once.
    fn variable(&self) -> bool {
        if self.unset || std::env::var_os(self.var).is_some_and(|v| !v.is_empty()) {
            env_bool(&self.read, self.var, self.label)
        } else {
            false
        }
    }

    #[inline]
    pub(crate) fn on(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        match self.state.load(Relaxed) {
            1 => false,
            2 => true,
            _ => {
                let on = self.variable();
                let _ = self.state.compare_exchange(0, if on { 2 } else { 1 }, Relaxed, Relaxed);
                self.state.load(Relaxed) == 2
            }
        }
    }

    pub(crate) fn set(&self, on: bool) {
        let was = self.state.swap(if on { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
        if was != if on { 2 } else { 1 } {
            tracing::info!(on, "perf: {} ({}), set while running", self.label, self.var);
        }
    }

    /// `Some`: [`Live::set`]; `None`: back to the variable's value (unset:
    /// on), as at the start.
    pub(crate) fn ask(&self, on: Option<bool>) {
        match on {
            Some(on) => self.set(on),
            // Not read yet: it takes the variable's value at its first read.
            None if self.state.load(std::sync::atomic::Ordering::Relaxed) == 0 => {}
            None => {
                let read = self.variable();
                self.set(read);
            }
        }
    }
}

/// Table constant views read where they lie when their bytes are on 16
/// bytes of a host buffer (`crate::draw` `table_constants`), instead of on
/// 256 only: the shader reads a table's constants through a raw view, which
/// D3D12 places on 16 bytes (`D3D12_RAW_UAV_SRV_BYTE_ALIGNMENT`); 256 is a
/// constant buffer view's rule. Off, views off 256 bytes are copied on the
/// card first (a copy between two transitions behind a UAV barrier) or
/// filled from title memory, as before. `COGNAC_OPT_CONSTANTS_16`, default on.
pub(crate) static CONSTANTS_16: Live =
    Live::new("COGNAC_OPT_CONSTANTS_16", "table constants read in place on 16 bytes");

/// Sets [`CONSTANTS_16`] while the title runs (`None`: as the variable
/// says); the `layer_constants_16` option of `settings.ini`.
pub fn set_constants_16(on: Option<bool>) {
    CONSTANTS_16.ask(on);
}

/// The title's texture barriers of a shader's read pass with the scopes the
/// title states (`crate::barriers` `side`), and each copy the layer makes of
/// such a texture has a barrier of its own. Off, every such barrier also
/// names a copy, for those few copies: on an RTX 3060 that stops the card's
/// drawing for 1 to 1.7 us a barrier where the title's own costs none
/// (`crate::barriers::cost`). `COGNAC_OPT_EXACT_BARRIERS`, default off.
pub(crate) static EXACT_BARRIERS: Live =
    Live::off("COGNAC_OPT_EXACT_BARRIERS", "texture barriers with the title's own scopes");

/// Sets [`EXACT_BARRIERS`] while the title runs (`None`: as the variable
/// says); the `layer_exact_barriers` option of `settings.ini`.
pub fn set_exact_barriers(on: Option<bool>) {
    EXACT_BARRIERS.ask(on);
}

/// The copies for the copy queue queued before a host submission (the fed
/// heap's, the taken buffers' and buffer objects', the pieces') go to it
/// when the submission's preparation starts, not when it ends
/// (`crate::host::Host::submit`): the copy engine moves them over the bus
/// while the lists are made ready, and a submission that reaches an idle
/// card waits less for them. The same copies in the same order (what is
/// queued during the preparation goes at its end, behind these on the copy
/// queue); the lists still go behind every copy sent. `COGNAC_OPT_COPY_EARLY`,
/// default on.
pub(crate) static COPY_EARLY: Live =
    Live::new("COGNAC_OPT_COPY_EARLY", "copy-queue copies sent as a submission's preparation starts");

/// Sets [`COPY_EARLY`] while the title runs (`None`: as the variable
/// says); the `layer_copy_early` option of `settings.ini`.
pub fn set_copy_early(on: Option<bool>) {
    COPY_EARLY.ask(on);
}

/// The texture events' and mip handles' copies queued before a host
/// submission (`crate::texevents`, `crate::mips`) go to the graphics queue
/// when the submission's preparation starts as well as at the place they
/// went to before, after the lists' steps (`crate::host::Host::submit`,
/// `Host::texture_send`): the card runs them while the lists are made
/// ready, and not between the end of the preparation and the lists. The
/// same copies, each texture's in the same order, all of them ahead of the
/// submission's lists: the drain at the end still sends what the
/// preparation queued (the steps' own writes into a texture's memory among
/// it), and a slot still shows a new texture only once every list that can
/// read it runs after its copy (`crate::texevents::hold`). The early drain
/// takes the events' uploads only if the bytes of each are read already,
/// so that the preparation waits for no read. `COGNAC_OPT_MIPS_EARLY`,
/// default on.
pub(crate) static MIPS_EARLY: Live =
    Live::new("COGNAC_OPT_MIPS_EARLY", "texture copies sent as a submission's preparation starts");

/// A streamed level set's host texture is made by the storage worker that
/// landed its bytes, or by a thread for it, and not by the drain on the
/// submitting thread (`crate::mips::ahead`). `COGNAC_OPT_MIPS_AHEAD`,
/// default on.
pub(crate) static MIPS_AHEAD: Live =
    Live::new("COGNAC_OPT_MIPS_AHEAD", "streamed textures made ahead of the submission that needs them");

/// Sets [`MIPS_EARLY`] while the title runs (`None`: as the variable
/// says); the `layer_mips_early` option of `settings.ini`.
pub fn set_mips_early(on: Option<bool>) {
    MIPS_EARLY.ask(on);
}

/// A drain's uploads that the texture thread has not read yet are read and
/// detiled on several threads at once (`crate::texevents` `read_all`): the
/// submitting thread and three helper threads of the drain's own (not the
/// shared pool of a submission's refreshes), each taking the next upload
/// not started, instead of the submitting thread alone, one after another
/// (scene cuts and loads leave dozens; the submission waits for all of
/// them). Each upload's
/// bytes go to its own upload memory and the drain takes the uploads in
/// event order once all are read: the same copies of the same bytes in the
/// same order. `COGNAC_OPT_DRAIN_PARALLEL`, default on.
pub(crate) static DRAIN_PARALLEL: Live =
    Live::new("COGNAC_OPT_DRAIN_PARALLEL", "a drain's unread texture uploads read on several threads");

#[cfg(test)]
mod tests {
    use super::flag_on;
    use std::ffi::OsStr;

    #[test]
    fn unset_or_other_values_leave_the_optimization_on() {
        assert!(flag_on(None));
        assert!(flag_on(Some(OsStr::new("1"))));
        assert!(flag_on(Some(OsStr::new("on"))));
        assert!(flag_on(Some(OsStr::new(""))));
    }

    #[test]
    fn zero_or_off_turn_it_off_even_with_spaces() {
        for v in ["0", "off", "OFF", "Off", "0 ", " 0", "off ", "\t0\r\n"] {
            assert!(
                !flag_on(Some(OsStr::new(v))),
                "{v:?} should turn the flag off"
            );
        }
    }

    /// `settings.ini`'s `layer_mips_early` reaches the switch the
    /// submissions read, wins over its variable while set, and with no
    /// value takes the switch back to the variable's (unset: on).
    #[test]
    fn the_early_texture_copies_follow_their_option_and_then_their_variable() {
        let variable = flag_on(std::env::var_os("COGNAC_OPT_MIPS_EARLY").as_deref());
        super::set_mips_early(Some(false));
        assert!(!super::MIPS_EARLY.on());
        super::set_mips_early(Some(true));
        assert!(super::MIPS_EARLY.on());
        super::set_mips_early(None);
        assert_eq!(super::MIPS_EARLY.on(), variable);
    }

    #[test]
    fn a_switch_that_starts_off_goes_on_by_its_option_alone() {
        static ONE: super::Live = super::Live::off("COGNAC_TEST_NOT_SET", "a test");
        assert!(!ONE.on());
        ONE.ask(Some(true));
        assert!(ONE.on());
        ONE.ask(None);
        assert!(!ONE.on());
    }
}
