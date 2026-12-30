//! Built-in NativeQuit confirmation modal for the Pause Menu "Quit Game" entry.
//!
//! Inspired by 0xAuro/NativeQuit v0.5.1 (GPL-3.0-or-later), integrated directly into Congac core
//! without requiring VISE. Supports keyboard, gamepad, and clean save-flushed process exit.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tequila_overlay::overlay::{self, Band, Panel, Row, Span, Tone};

use super::f1;

const COLUMNS: u16 = 56;
/// Debounce after opening so the Enter/A press that chose "Quit Game" in the Pause Menu
/// cannot immediately confirm exit.
const OPEN_DEBOUNCE: Duration = Duration::from_millis(200);
/// Hold game input while the closing button is still held down (at most this long).
const SWALLOW_MAX: Duration = Duration::from_secs(2);

static OPEN: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State::new());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Quit,
    Cancel,
}

struct State {
    open: bool,
    selected: Choice,
    opened_at: Option<Instant>,
    held: u32,
    swallow: Option<(u32, Instant)>,
}

impl State {
    const fn new() -> Self {
        Self {
            open: false,
            selected: Choice::Quit,
            opened_at: None,
            held: 0,
            swallow: None,
        }
    }
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the Quit Game confirmation modal is open (or swallowing its closing press).
pub(crate) fn is_open() -> bool {
    OPEN.load(Relaxed)
}

/// Whether `CONGAC_NATIVE_QUIT_SKIP_CONFIRM=1` bypasses the confirmation modal.
pub(crate) fn skip_confirmation() -> bool {
    std::env::var("CONGAC_NATIVE_QUIT_SKIP_CONFIRM")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"))
}

/// Opens the Quit Game confirmation modal (or exits immediately if skip-confirm is set).
pub(crate) fn open() {
    if skip_confirmation() {
        crate::system::ending::end("Quit Game from Pause Menu (skip confirmation)");
        return;
    }
    let mut s = lock();
    if s.open {
        return;
    }
    s.open = true;
    s.selected = Choice::Quit;
    s.opened_at = Some(Instant::now());
    s.held = f1::CONFIRM;
    s.swallow = None;
    OPEN.store(true, Relaxed);
    overlay::show(panel(s.selected));
    drop(s);
    super::changed();
}

/// Handles keyboard/pad input while the Quit Game modal is open. Returns `true` while input
/// is captured (open or swallowing the release of the button that dismissed it).
pub(crate) fn poll(held: u32, keys: &[u8]) -> bool {
    let mut s = lock();
    let extra = keys.iter().fold(0u32, |acc, &vk| {
        acc | match vk {
            0x20 => f1::CONFIRM,     // Space
            0x08 => f1::BACK,        // Backspace
            b'A' | b'W' => f1::LEFT,
            b'D' | b'S' => f1::RIGHT,
            _ => 0,
        }
    });
    let combined = held | extra;
    let pressed = combined & !std::mem::replace(&mut s.held, combined);
    let now = Instant::now();

    if !s.open {
        return match s.swallow {
            Some((by, until)) if combined & by != 0 && now < until => true,
            _ => {
                s.swallow = None;
                OPEN.store(false, Relaxed);
                false
            }
        };
    }

    // Ignore confirm/cancel during the initial debounce window so the opening press never triggers twice.
    if s.opened_at.is_some_and(|t| now.saturating_duration_since(t) < OPEN_DEBOUNCE) {
        return true;
    }

    if pressed & (f1::LEFT | f1::UP) != 0 {
        if s.selected != Choice::Quit {
            s.selected = Choice::Quit;
            overlay::show(panel(s.selected));
        }
    } else if pressed & (f1::RIGHT | f1::DOWN) != 0 {
        if s.selected != Choice::Cancel {
            s.selected = Choice::Cancel;
            overlay::show(panel(s.selected));
        }
    } else if pressed & (f1::BACK | f1::TOGGLE) != 0 {
        dismiss(&mut s, combined & (f1::BACK | f1::TOGGLE), now);
    } else if pressed & f1::CONFIRM != 0 {
        match s.selected {
            Choice::Quit => {
                s.open = false;
                s.swallow = None;
                OPEN.store(false, Relaxed);
                overlay::hide();
                drop(s);
                crate::system::ending::end("Quit Game from Pause Menu");
                return true;
            }
            Choice::Cancel => {
                dismiss(&mut s, combined & f1::CONFIRM, now);
            }
        }
    }
    true
}

fn dismiss(s: &mut State, by: u32, now: Instant) {
    s.open = false;
    s.opened_at = None;
    s.swallow = if by != 0 {
        Some((by, now + SWALLOW_MAX))
    } else {
        OPEN.store(false, Relaxed);
        None
    };
    overlay::hide();
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

fn panel(selected: Choice) -> Panel {
    let quit_sel = selected == Choice::Quit;
    let cancel_sel = selected == Choice::Cancel;
    let rows = vec![
        row(Band::Title, vec![span(1, "Congac", Tone::Heading), span(9, "Quit Game", Tone::Value)]),
        row(Band::Rule, Vec::new()),
        row(Band::Plain, vec![span(2, "Are you sure you want to quit to desktop?", Tone::Heading)]),
        row(Band::Plain, vec![span(2, "Any unsaved progress since your last autosave", Tone::Dim)]),
        row(Band::Plain, vec![span(2, "will be lost. Pending saves are flushed cleanly.", Tone::Dim)]),
        row(Band::Plain, Vec::new()),
        row(
            if quit_sel { Band::Selected } else { Band::Plain },
            vec![
                span(2, if quit_sel { ">" } else { " " }, Tone::Value),
                span(4, "Quit to Desktop", if quit_sel { Tone::Heading } else { Tone::Text }),
                span(36, "Enter / A", if quit_sel { Tone::Now } else { Tone::Dim }),
            ],
        ),
        row(
            if cancel_sel { Band::Selected } else { Band::Plain },
            vec![
                span(2, if cancel_sel { ">" } else { " " }, Tone::Value),
                span(4, "Cancel", if cancel_sel { Tone::Heading } else { Tone::Text }),
                span(36, "Esc / B", if cancel_sel { Tone::Later } else { Tone::Dim }),
            ],
        ),
        row(Band::Rule, Vec::new()),
        row(Band::Plain, vec![span(2, "Up/Down select   Enter/A confirm   Esc/B back", Tone::Dim)]),
    ];
    Panel { columns: COLUMNS, rows }
}
