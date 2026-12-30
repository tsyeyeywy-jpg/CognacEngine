//! Which of the title's widgets draw the prompts' button pictures now, for
//! the mouse to click them.
//!
//! The title makes each prompt of a few widgets of its own and gives each one's
//! movie clip the widget's address as its name (16 hex digits). The live icons
//! (`super::live_classes`) run a method of ours every frame, so while
//! [`ask`]ed they say the names of all they sit in: they look up a class named
//! after them, and the lookup hook hands that name to [`note`]. The clips' own
//! places are no use: the title lays the widgets out itself.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_core::pad::PadControl;

/// An icon not heard of for this long is gone from the screen.
const GONE: Duration = Duration::from_millis(250);
/// The most icons kept.
const MOST: usize = 64;

/// One live icon on the stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The title's icon number.
    pub icon: u32,
    /// The addresses of the widgets it sits in, innermost first.
    pub widgets: Vec<u64>,
}

impl Place {
    /// The buttons its picture shows, more than one for a stick or a pair.
    #[must_use]
    pub fn controls(&self) -> Option<&'static [PadControl]> {
        super::ICONS.iter().find(|(number, _)| *number == self.icon).map(|(_, controls)| *controls)
    }
}

static ASKED: AtomicBool = AtomicBool::new(false);
static PLACES: Mutex<Vec<(Place, Instant)>> = Mutex::new(Vec::new());

/// Has the live icons say where they are, or stop.
pub fn ask(on: bool) {
    ASKED.store(on, Ordering::Relaxed);
}

pub(crate) fn asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

/// `<icon>|<name>|<name>...`, innermost first; other names than addresses are
/// clips of the icon movie itself.
fn parse(report: &str) -> Option<Place> {
    let mut parts = report.split('|');
    let icon = parts.next()?.parse().ok()?;
    let widgets: Vec<u64> =
        parts.filter(|name| name.len() == 16).filter_map(|name| u64::from_str_radix(name, 16).ok()).collect();
    (!widgets.is_empty()).then_some(Place { icon, widgets })
}

/// A live icon's report, after its name's start.
pub(crate) fn note(report: &[u8]) {
    let Some(place) = std::str::from_utf8(report).ok().and_then(parse) else {
        return;
    };
    let now = Instant::now();
    let mut places = PLACES.lock().unwrap_or_else(PoisonError::into_inner);
    places.retain(|(known, at)| now.duration_since(*at) < GONE && *known != place);
    if places.len() < MOST {
        places.push((place, now));
    }
}

/// The live icons on the stage now.
pub fn now() -> Vec<Place> {
    let now = Instant::now();
    let places = PLACES.lock().unwrap_or_else(PoisonError::into_inner);
    places.iter().filter(|(_, at)| now.duration_since(*at) < GONE).map(|(place, _)| place.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::{Place, parse};

    #[test]
    fn a_report_gives_the_widgets_and_leaves_out_the_movies_own_clips() {
        let place = parse("32|instance85|k_7_0_0|0000000D18B9D6B0|0000000D18B9CDA0|root1").unwrap();
        assert_eq!(place, Place { icon: 32, widgets: vec![0xD_18B9_D6B0, 0xD_18B9_CDA0] });
        assert!(place.controls().is_some());
        for bad in ["", "32", "32|instance85|root1", "x|0000000D18B9D6B0"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
