//! The stutter counter over recorded play (tests only).
//!
//! A few stretches of two sessions are kept here as numbers ([`STRETCHES`]):
//! the pauses the counter must not lose, and the ordinary frames of a world
//! behind a menu, a load or the map, which it counted before. A whole
//! session is checked offline ([`f9_replay`]): copies of its frame-times
//! file (`crate::frametimes`) go into `target/f9-replay/*.csv`, and
//!
//! ```text
//! cargo test -p larp-gpu f9_replay -- --ignored --nocapture
//! ```
//!
//! says what the counter's own logic ([`super::Window`]) counts in each, and
//! what it counted before ([`former`]).

use std::collections::VecDeque;
use std::path::Path;

use super::{AFTER_FRAMES, Cause, Timings, WARM_FRAMES, Window, hitch_us, recent_median, severe_us};

/// Recorded frames, in tenths of a millisecond, behind `before.1` frames of
/// `before.0`: what stood before them, as long as a baseline looks back.
struct Stretch {
    what: &'static str,
    before: (u32, usize),
    frames: &'static [u32],
    /// The frames that are hitches of the scene they stand in.
    hitches: &'static [u32],
    /// How many the counter counted before, with its reads of the panel's
    /// worker from the stretch's start.
    former: u64,
}

/// The session of 2026-12-14 11:11 (a drive), and of 21:43 the same day.
const STRETCHES: &[Stretch] = &[
    Stretch {
        what: "11:11, frames 20285 to 20325: the world behind the menu",
        before: (83, 150),
        frames: &[
            88, 84, 84, 77, 81, 87, 82, 86, 12741, 1384, 941, 836, 746, 2786, 661, 464, 667, 734, 728, 720, 703, 687,
            724, 686, 703, 689, 693, 776, 623, 669, 685, 675, 675, 676, 700, 685, 706, 679, 694, 689, 709,
        ],
        hitches: &[12741, 1384, 2786],
        former: 9,
    },
    Stretch {
        what: "11:11, frames 20629 to 20675: the world behind a load",
        before: (83, 150),
        frames: &[
            87, 42, 62, 60, 80, 96, 2295, 1006, 800, 750, 640, 668, 920, 458, 484, 469, 439, 523, 507, 517, 522, 503,
            517, 534, 498, 526, 503, 541, 555, 585, 588, 583, 656, 653, 740, 608, 678, 581, 540, 602, 582, 478, 621,
            586, 569, 509, 509,
        ],
        hitches: &[2295, 1006, 800, 920],
        former: 12,
    },
    Stretch {
        what: "11:11, frames 21272 to 21300: one pause",
        before: (575, 30),
        frames: &[
            561, 595, 531, 570, 584, 579, 578, 571, 585, 575, 581, 575, 576, 5530, 549, 616, 399, 694, 396, 854, 513,
            581, 536, 455, 533, 505, 555, 591, 536,
        ],
        hitches: &[5530],
        former: 1,
    },
    Stretch {
        what: "11:11, frames 21985 to 22062: the world's map closed",
        before: (150, 70),
        frames: &[
            140, 175, 128, 166, 156, 141, 146, 163, 146, 152, 132, 164, 125, 132, 254, 159, 149, 134, 159, 116, 176,
            124, 188, 138, 153, 142, 135, 150, 128, 146, 155, 131, 166, 105, 189, 185, 451, 399, 526, 321, 485, 693,
            1107, 492, 475, 487, 465, 541, 476, 575, 572, 563, 590, 545, 516, 469, 545, 545, 536, 545, 534, 542, 522,
            529, 513, 545, 523, 536, 532, 532, 542, 507, 523, 541, 527, 529, 533, 533,
        ],
        hitches: &[1107],
        former: 14,
    },
    Stretch {
        what: "11:11, frames 23045 to 23080: two pauses",
        before: (720, 20),
        frames: &[
            749, 675, 751, 946, 696, 680, 744, 749, 746, 1030, 570, 698, 570, 706, 806, 3190, 547, 806, 699, 409, 685,
            666, 712, 1441, 609, 926, 700, 568, 641, 1036, 507, 558, 490, 545, 651, 1027,
        ],
        hitches: &[3190, 1441],
        former: 3,
    },
    Stretch {
        what: "11:11, frames 23276 to 23305: one pause",
        before: (680, 20),
        frames: &[
            639, 667, 675, 761, 622, 604, 686, 664, 690, 657, 682, 692, 703, 714, 3055, 614, 515, 599, 642, 740, 641,
            666, 602, 698, 723, 654, 696, 671, 713, 711,
        ],
        hitches: &[3055],
        former: 1,
    },
    Stretch {
        what: "21:43, frames 24228 to 24265: the world behind the menu",
        before: (83, 150),
        frames: &[
            85, 81, 82, 88, 79, 87, 83, 83, 13805, 1175, 1050, 851, 984, 1213, 404, 545, 723, 699, 722, 705, 723, 694,
            705, 698, 708, 682, 748, 953, 590, 558, 610, 743, 717, 558, 675, 693, 717, 690,
        ],
        hitches: &[13805, 1175, 1213],
        former: 10,
    },
    Stretch {
        what: "21:43, frames 26060 to 26130: the world's map closed",
        before: (150, 70),
        frames: &[
            141, 186, 103, 175, 106, 136, 143, 142, 171, 123, 170, 113, 129, 204, 174, 123, 161, 121, 149, 157, 112,
            161, 129, 178, 107, 150, 122, 149, 142, 125, 183, 115, 161, 99, 188, 167, 437, 378, 509, 589, 563, 824,
            1115, 503, 584, 551, 551, 530, 590, 590, 597, 645, 562, 638, 658, 612, 636, 603, 607, 601, 624, 537, 587,
            582, 599, 628, 616, 547, 568, 600, 581,
        ],
        hitches: &[1115],
        former: 14,
    },
];

impl Stretch {
    fn us(&self) -> Vec<u32> {
        std::iter::repeat_n(self.before.0, self.before.1).chain(self.frames.iter().copied()).map(|t| t * 100).collect()
    }
}

/// The rule before [`super::scene`], as the panel's worker applied it: every
/// frame of a 250 ms read judged, as it came, against the median of the
/// latest second the read before had stored.
fn former(frames: impl IntoIterator<Item = (u32, Cause)>) -> Timings {
    let mut times = Timings::default();
    let (mut seen, mut scratch, mut base) = (VecDeque::new(), Vec::new(), 16_667);
    let (mut at, mut read_at, mut batch) = (0u64, 250_000u64, Vec::new());
    let mut read = |batch: &mut Vec<(u32, Cause)>, times: &mut Timings| {
        for (us, cause) in batch.drain(..) {
            seen.push_back(us);
            if seen.len() > WARM_FRAMES && us >= hitch_us(base) {
                times.stutters += 1;
                times.severe += u64::from(us >= severe_us(base));
                times.longest_stall = times.longest_stall.max(us);
                times.bottlenecks[cause as usize] += 1;
            }
        }
        base = recent_median(&seen, &mut scratch).unwrap_or(base);
    };
    for (us, cause) in frames {
        at += u64::from(us);
        while at >= read_at {
            read(&mut batch, &mut times);
            read_at += 250_000;
        }
        batch.push((us, cause));
    }
    read(&mut batch, &mut times);
    times
}

/// The counter as it is over `frames`, and the index of each it counted.
fn now(frames: impl IntoIterator<Item = (u32, Cause)>) -> (Timings, Vec<usize>) {
    let mut window = Window::new(0);
    let mut counted = Vec::new();
    for (i, (us, cause)) in frames.into_iter().enumerate() {
        let before = window.times.stutters;
        window.add(us, cause);
        if window.times.stutters != before {
            counted.push(i - AFTER_FRAMES);
        }
    }
    (window.times, counted)
}

#[test]
fn recorded_pauses_are_counted_and_the_frames_behind_a_menu_are_not() {
    for s in STRETCHES {
        let us = s.us();
        let (times, counted) = now(us.iter().map(|&us| (us, Cause::Unknown)));
        let hitches: Vec<u32> = counted.iter().map(|&i| us[i] / 100).collect();
        assert_eq!(hitches, s.hitches, "{}", s.what);
        assert_eq!(times.longest_stall / 100, s.hitches.iter().copied().max().unwrap_or(0), "{}", s.what);
    }
    // What the fix is for: the rule before counted the ordinary frames too.
    let before: Vec<u64> =
        STRETCHES.iter().map(|s| former(s.us().into_iter().map(|us| (us, Cause::Unknown))).stutters).collect();
    assert_eq!(before, STRETCHES.iter().map(|s| s.former).collect::<Vec<_>>(), "by the rule before");
    // Every pause of 229 ms or more of the stretches is among them.
    let long = STRETCHES.iter().flat_map(|s| s.frames).filter(|&&t| t >= 2290).count();
    let counted = STRETCHES.iter().flat_map(|s| s.hitches).filter(|&&t| t >= 2290).count();
    assert_eq!((long, counted), (7, 7));
}

/// A frame of a frame-times file: its number, time and cause, as the panel
/// tags it. (The wait at a full streaming queue is not in the file.)
fn read_file(path: &Path) -> Vec<(u64, u32, Cause)> {
    let text = std::fs::read_to_string(path).expect("a frame-times file");
    let mut lines = text.lines();
    let names: Vec<&str> = lines.next().expect("its header").split(',').collect();
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap_or_else(|| panic!("no column {name}"));
    let [frame, interval, pipe, gpu, fence, prep, faults] =
        ["frame", "interval_us", "pipeline_wait_us", "gpu_wait_us", "title_wait_us", "prep_us", "faults"].map(at);
    lines
        .filter_map(|line| {
            let of: Vec<&str> = line.split(',').collect();
            let n = |i: usize| of.get(i)?.parse::<u64>().ok();
            let us = n(interval).filter(|&us| us != 0)? as u32;
            let waits = [n(pipe)?, n(gpu)?.max(n(fence)?), 0, n(prep)?];
            Some((n(frame)?, us, Cause::classify_with_faults(us, waits, n(faults)?)))
        })
        .collect()
}

#[test]
#[ignore = "reads copies of recorded frame-times files from target/f9-replay"]
fn f9_replay() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/f9-replay");
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
        .filter_map(|f| Some(f.ok()?.path()).filter(|p| p.extension().is_some_and(|e| e == "csv")))
        .collect();
    files.sort();
    for file in files {
        let frames = read_file(&file);
        let before = former(frames.iter().map(|&(_, us, cause)| (us, cause)));
        let (after, counted) = now(frames.iter().map(|&(_, us, cause)| (us, cause)));
        println!("{}: {} frames", file.file_stem().unwrap_or_default().to_string_lossy(), frames.len());
        for (name, t) in [("before", before), ("after", after)] {
            let [unknown, pipeline, gpu, streaming, prep, memory] = t.bottlenecks;
            println!(
                "  {name:6} stutters {:3}, severe {:2}, longest {:.0} ms; unknown {unknown}, pipeline {pipeline}, GPU wait \
                 {gpu}, streaming {streaming}, CPU prep {prep}, memory {memory}",
                t.stutters,
                t.severe,
                f64::from(t.longest_stall) / 1e3,
            );
        }
        let pauses: Vec<String> = (frames.iter().enumerate())
            .filter(|(_, f)| f.1 >= 229_000)
            .map(|(i, &(frame, us, _))| {
                let said = if counted.contains(&i) { "counted" } else { "NOT COUNTED" };
                format!("frame {frame} {:.0} ms {said}", f64::from(us) / 1e3)
            })
            .collect();
        println!("  pauses of 229 ms or more: {}", pauses.join(", "));
    }
}
