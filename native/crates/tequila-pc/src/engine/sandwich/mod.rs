//! SHI8: what LarpSandwich Native 0.2.0 by MochaMishu has that this engine lacked (GPL-3.0-or-later), brought here on 2026-12-28. Both run the same build
//! of the title, and each of these compares the code before it changes any of it: one that does not fit stays out, and the log says so. Each file says
//! whose work it is; much of it is Darner's or Vodka's before it was LarpSandwich's.
//!
//! `SHI8_SANDWICH=0` leaves all of them out, `SHI8_SANDWICH_OUT=hand_over,water` those it names.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{before, change};

mod early;
mod fade_in;
mod filling;
mod gone;
mod hand_over;
mod people_slack;
mod requests;
mod shared_pages;
mod shared_shader;
mod uploads;
mod visible;
mod water_step;

/// How often each has helped. The log hears of the 1st, 2nd, 4th, 8th and so on.
fn helped(times: &AtomicU64) -> Option<u64> {
    Some(times.fetch_add(1, Relaxed) + 1).filter(|n| n.is_power_of_two())
}

/// Puts one in place, of the program mapped at a base. It compares the code first.
type Install = unsafe fn(usize) -> Result<(), String>;

/// (These two say themselves what they did.)
unsafe fn quietly(base: usize, install: unsafe fn(usize)) -> Result<(), String> {
    // SAFETY: the caller's.
    unsafe { install(base) };
    Ok(())
}

/// What it is called, what it is about, and what puts it there.
const ALL: [(&str, &str, Install); 12] = [
    ("requests", "a request that is emptied while it is worked on", requests::install),
    ("shader", "a shader that is given up while a frame draws with it", shared_shader::install),
    ("uploads", "a list of loading work that goes on after its end", uploads::install),
    ("filling", "a car's list of parts that is looked at while it is filled", filling::install),
    ("visible", "the list of what a frame sees, kept within its room", visible::install),
    ("early", "a frame heap that is asked before it is there", early::install),
    ("gone", "scripts, searches and lists that meet what is gone", gone::install),
    ("people", "people who change body and face to and fro", people_slack::install),
    ("pages", "the pictures' shared memory after a change of preset", |base| unsafe { quietly(base, shared_pages::install) }),
    ("fade_in", "what is loaded in sight", |base| unsafe { quietly(base, fade_in::install) }),
    ("water", "shallow water's own clock", |base| unsafe { quietly(base, water_step::install) }),
    ("hand_over", "finished lists that wait for others", hand_over::install),
];

fn left_out(all: Option<&str>, list: Option<&str>, name: &str) -> bool {
    all.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false")) || list.is_some_and(|l| l.split(',').any(|n| n.trim().eq_ignore_ascii_case(name)))
}

/// Puts all of them in place.
///
/// # Safety
/// The program of this build is mapped at `base` for good, nothing of it runs yet, and the recording threads and their order are chosen.
pub(super) unsafe fn install(base: usize) {
    let (all, list) = (std::env::var("SHI8_SANDWICH").ok(), std::env::var("SHI8_SANDWICH_OUT").ok());
    let mut there = Vec::new();
    for (name, about, put_in) in ALL {
        let short = format!("SHI8_{}", name.to_ascii_uppercase());
        if left_out(all.as_deref(), list.as_deref(), name) || std::env::var(short).is_ok_and(|v| v.trim() == "0") {
            tracing::info!("the engine: {about}: left as it is, as was asked");
            continue;
        }
        // SAFETY: by contract.
        match unsafe { put_in(base) } {
            Ok(()) => there.push(name),
            Err(why) => tracing::info!("the engine: {about}: left as it is: {why}"),
        }
    }
    tracing::info!("the engine: from LarpSandwich, in place: {}", there.join(", "));
}

/// Once in a while: what those that count have to say.
pub(crate) fn line() -> Option<String> {
    hand_over::line()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_or_all_are_left_out_by_name() {
        assert!(!left_out(None, None, "water") && !left_out(Some("1"), Some("early, people"), "water"));
        assert!(left_out(Some(" Off "), None, "water") && left_out(None, Some("early, Water"), "water"));
    }

    #[test]
    fn it_speaks_seldom() {
        let times = AtomicU64::new(0);
        assert_eq!((0..9).filter_map(|_| helped(&times)).collect::<Vec<_>>(), [1, 2, 4, 8]);
    }
}
