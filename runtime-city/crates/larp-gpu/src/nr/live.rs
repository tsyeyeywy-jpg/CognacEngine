//! DLSS 5 started while the title runs.
//!
//! Until 1.4.2.5 the model could only run in a session the launcher had
//! started with it: the profiles with rays and the city's start without, and
//! `neural_rendering` in the menu (F10) then had nothing to switch on. Here a
//! pick there makes ready what [`super::prepare`] and the first frame did:
//! the same checks of the card, the driver and the library's checksum, on a
//! thread of its own. NGX's lock, which the title's own upscaling waits for,
//! is held for the library's initialization alone, not while 276 MB are read.
//! [`super::present`] comes here as well wherever it has no session, so that
//! no frame of the title's stands for it.
use super::*;

/// Why it does not run, as the menu says it: the message's key, and what
/// the message leaves room for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    pub(super) key: &'static str,
    pub(super) why: String,
}

impl Refusal {
    pub(super) fn new(key: &'static str, why: impl Into<String>) -> Refusal {
        Refusal { key, why: why.into() }
    }

    pub(super) fn failed(why: impl Into<String>) -> Refusal {
        Refusal::new("status.neural_failed", why)
    }

    pub(super) fn text(&self) -> String {
        larp_core::i18n::format(self.key, &[&self.why])
    }
}

static STARTING: AtomicBool = AtomicBool::new(false);
/// The player asked for it in this session.
static PICKED: AtomicBool = AtomicBool::new(false);

pub(super) fn starting() -> bool {
    STARTING.load(Relaxed)
}

/// Whether this session has to do with it at all: the launcher started it
/// with the model, or the player picked it in the menu.
pub(super) fn asked() -> bool {
    static LAUNCHED: OnceLock<bool> = OnceLock::new();
    PICKED.load(Relaxed) || *LAUNCHED.get_or_init(super::launched)
}

/// The menu's pick. [`super::ask`] alone is for what a settings file says at
/// the start: there the launcher decides whether the model is loaded.
pub fn pick(mode: Mode) {
    super::ask(mode);
    if mode == Mode::Off {
        return;
    }
    PICKED.store(true, Relaxed);
    if !on() {
        start();
    }
}

/// Makes a session ready on a thread of its own, unless one is at it.
pub(super) fn start() {
    if STARTING.swap(true, Relaxed) {
        return;
    }
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            STARTING.store(false, Relaxed);
        }
    }
    let done = Done;
    let made = std::thread::Builder::new().name("DLSS 5 start".to_owned()).spawn(move || {
        let _done = done;
        let began = std::time::Instant::now();
        let Some(host) = crate::host::host() else { return };
        match ready(host, &STATE) {
            Ok(times) => tracing::info!(
                "neural: ready {} ms after it was asked for, on a thread of its own ({times})",
                began.elapsed().as_millis()
            ),
            Err(refusal) => super::give_up(refusal),
        }
    });
    if let Err(why) = made {
        super::give_up(Refusal::failed(format!("no thread ({why})")));
    }
}

/// How long what is left of an earlier run may take to go.
const LEAVES_IN: std::time::Duration = std::time::Duration::from_secs(5);

/// Every check, then a session of the library's in `slot`; from then on
/// [`on`]. What the title waits for meanwhile is in the answer.
pub(super) fn ready(host: &Host, slot: &Mutex<Option<State>>) -> Result<String, Refusal> {
    if super::safe_mode() {
        return Err(Refusal::new("status.neural_safe_mode", ""));
    }
    let ngx = crate::dlss::ngx().ok_or_else(|| Refusal::new("status.neural_needs_dlss", ""))?;
    let began = std::time::Instant::now();
    if PIN.get().is_none() {
        let compat = super::allowed(host)?;
        let pinned = super::pin(crate::dlss::model_folder().as_deref(), compat)
            .map_err(|why| Refusal::new("status.neural_library", why))?;
        // (Not yet `on`: the refusal below stands until the session is there.)
        REFUSED.store(true, Relaxed);
        let _ = PIN.set(pinned);
    }
    let checked = began.elapsed();
    // The library can be mapped once: what an earlier run left has to be
    // gone, and `present` lets go of it once its lists have run.
    while held(slot).is_some() {
        if began.elapsed() > checked + LEAVES_IN {
            return Err(Refusal::failed("an earlier run of it has not ended"));
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut state = State::new(host).map_err(Refusal::failed)?;
    let (session, held_for) = super::session(host, ngx).map_err(Refusal::failed)?;
    state.session = session;
    let mut slot = held(slot);
    *slot = Some(state);
    // Under the lock `present` takes before it asks whether it is `on`.
    super::take_back();
    Ok(format!(
        "the checks {} ms, NGX held {:.0} ms",
        checked.as_millis(),
        held_for.as_secs_f64() * 1000.0
    ))
}
