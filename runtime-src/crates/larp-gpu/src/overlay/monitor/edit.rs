//! The panel arranged with the mouse: only while its edit mode is on, when
//! the title gets no input. The mouse's messages come from the window's
//! procedure.

use std::sync::{Mutex, MutexGuard};

use super::config::{self, Corner, Mode, SCALES, SECONDS};
use super::layout::Hit;
use super::{Picture, SCROLL, act, editing, wake};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mouse {
    Move,
    Down,
    Up,
    /// Notches, away from the hand above 0.
    Wheel(i32),
}

/// What is being dragged, from where the mouse and the panel were.
#[derive(Clone, Copy, Debug)]
enum Drag {
    Panel { mouse: (f32, f32), panel: (f32, f32) },
    Size { mouse: f32, wide: f32, scale: u32, right: bool },
}

#[derive(Default)]
struct Placed {
    hits: Vec<(Hit, [f32; 4])>,
    panel: [f32; 4],
    output: (f32, f32),
    drag: Option<Drag>,
}

static PLACED: Mutex<Option<Placed>> = Mutex::new(None);

fn held() -> MutexGuard<'static, Option<Placed>> {
    PLACED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the present drew the panel, and what is on it.
pub(super) fn placed(pic: &Picture, at: [f32; 2]) {
    if !pic.editing || !editing() {
        return;
    }
    let Ok(mut held) = PLACED.try_lock() else { return };
    let p = held.get_or_insert_with(Placed::default);
    let moved = |a: [f32; 4]| [a[0] + at[0], a[1] + at[1], a[2] + at[0], a[3] + at[1]];
    p.hits.clear();
    p.hits.extend(pic.scene.hits.iter().map(|(h, a)| (*h, moved(*a))));
    p.panel = moved(pic.scene.panel);
    p.output = (pic.output.0 as f32, pic.output.1 as f32);
}

pub(super) fn ended() {
    *held() = None;
}

/// How near an edge, in 1440ths of the output's height, a panel goes to it.
const SNAP: f32 = 16.0;

/// Where a panel of `size` dragged to `to` goes: a corner when it is near
/// two edges, else its share of the room beside it. Never off the output.
fn dropped(to: (f32, f32), size: (f32, f32), output: (f32, f32)) -> (Corner, (f32, f32)) {
    let inset = ((output.1 / 90.0) as u32).clamp(7, 24) as f32;
    let near = (SNAP * output.1 / 1440.0).max(8.0);
    let axis = |v: f32, room: f32| {
        let room = room.max(0.0);
        let v = v.clamp(0.0, room);
        let (low, high) = (inset.min(room), (room - inset).max(0.0));
        if (v - low).abs() <= near || v < low {
            (Some(false), low)
        } else if (v - high).abs() <= near || v > high {
            (Some(true), high)
        } else {
            (None, v)
        }
    };
    let room = (output.0 - size.0, output.1 - size.1);
    let ((sx, x), (sy, y)) = (axis(to.0, room.0), axis(to.1, room.1));
    let share = |v: f32, room: f32| if room > 0.5 { (v / room).clamp(0.0, 1.0) } else { 0.0 };
    let at = (share(x, room.0), share(y, room.1));
    let corner = match (sx, sy) {
        (Some(false), Some(false)) => Corner::TopLeft,
        (Some(true), Some(false)) => Corner::TopRight,
        (Some(false), Some(true)) => Corner::BottomLeft,
        (Some(true), Some(true)) => Corner::BottomRight,
        _ => Corner::Custom,
    };
    (corner, at)
}

fn nearest(scale: f32) -> u32 {
    SCALES.into_iter().min_by(|a, b| (*a as f32 - scale).abs().total_cmp(&(*b as f32 - scale).abs())).unwrap_or(100)
}

fn step(from: u32, by: i32) -> u32 {
    let i = SCALES.iter().position(|&s| s >= from).unwrap_or(SCALES.len() - 1) as i32;
    SCALES[(i + by).clamp(0, SCALES.len() as i32 - 1) as usize]
}

/// The mouse at these shares of the window across and down. Whether the
/// panel took it: always, while it is being edited.
pub fn mouse(what: Mouse, across: f32, down: f32) -> bool {
    if !editing() {
        return false;
    }
    let mut guard = held();
    let Some(p) = guard.as_mut() else { return true };
    let (x, y) = (across * p.output.0, down * p.output.1);
    let inside = |a: &[f32; 4]| x >= a[0] && x < a[2] && y >= a[1] && y < a[3];
    match what {
        Mouse::Down => {
            let hit = p.hits.iter().rev().find(|(_, a)| inside(a)).map(|h| h.0);
            let panel = p.panel;
            let locked = config::get().locked;
            match hit {
                Some(Hit::Header) if !locked => {
                    p.drag = Some(Drag::Panel { mouse: (x, y), panel: (panel[0], panel[1]) });
                }
                Some(Hit::Resize) if !locked => {
                    let c = config::get();
                    let right = matches!(c.corner, Corner::TopRight | Corner::BottomRight);
                    p.drag = Some(Drag::Size { mouse: x, wide: panel[2] - panel[0], scale: c.scale, right });
                }
                Some(Hit::Header | Hit::Resize) | None => {}
                Some(hit) => {
                    drop(guard);
                    press(hit);
                }
            }
        }
        Mouse::Up => p.drag = None,
        Mouse::Move => {
            let (size, output) = ((p.panel[2] - p.panel[0], p.panel[3] - p.panel[1]), p.output);
            match p.drag {
                Some(Drag::Panel { mouse, panel }) => {
                    let to = (panel.0 + x - mouse.0, panel.1 + y - mouse.1);
                    let (corner, at) = dropped(to, size, output);
                    drop(guard);
                    config::change(|c| (c.corner, c.at) = (corner, at));
                    wake();
                }
                Some(Drag::Size { mouse, wide, scale, right }) => {
                    // (A panel that stands at the right grows to the left.)
                    let across = if right { wide + mouse - x } else { wide + x - mouse };
                    let to = nearest(scale as f32 * (across / wide.max(1.0)).clamp(0.2, 5.0));
                    drop(guard);
                    if config::get().scale != to {
                        config::change(|c| c.scale = to);
                        wake();
                    }
                }
                None => {}
            }
        }
        Mouse::Wheel(notches) => {
            drop(guard);
            if config::get().mode == Mode::Advanced {
                scroll(-notches * 3);
            } else {
                config::change(|c| c.scale = step(c.scale, notches.signum()));
            }
            wake();
        }
    }
    true
}

fn scroll(lines: i32) {
    use std::sync::atomic::Ordering::Relaxed;
    let to = (SCROLL.load(Relaxed) as i32 + lines).clamp(0, 200);
    SCROLL.store(to as u32, Relaxed);
}

fn press(hit: Hit) {
    use config::Act;
    match hit {
        Hit::Header | Hit::Resize => {}
        Hit::Mode(mode) => super::set_mode(mode),
        Hit::Collapse => {
            let to = match config::get().mode {
                Mode::Advanced => Mode::Full,
                Mode::Full => Mode::Compact,
                Mode::Compact => Mode::Mini,
                Mode::Mini | Mode::Fps => Mode::Fps,
            };
            super::set_mode(to);
        }
        Hit::Expand => {
            let to = match config::get().mode {
                Mode::Fps => Mode::Mini,
                Mode::Mini => Mode::Compact,
                Mode::Compact => Mode::Full,
                Mode::Full | Mode::Advanced => Mode::Advanced,
            };
            super::set_mode(to);
        }
        Hit::Fold(key) => config::change(|c| c.fold(key)),
        Hit::Opacity(by) => config::change(|c| c.opacity = (c.opacity as i32 + by).clamp(40, 100) as u32),
        Hit::Scale(by) => config::change(|c| c.scale = step(c.scale, by)),
        Hit::Corner(corner) => config::change(|c| {
            if !c.locked {
                c.corner = corner;
            }
        }),
        Hit::Pin => config::change(|c| c.locked = !c.locked),
        Hit::Seconds => config::change(|c| {
            let i = SECONDS.iter().position(|&s| s == c.seconds).unwrap_or(0);
            c.seconds = SECONDS[(i + 1) % SECONDS.len()];
        }),
        Hit::Done => act(Act::Edit),
        Hit::ResetStatistics => act(Act::ResetStatistics),
        Hit::ResetLayout => reset_layout(),
    }
    wake();
}

pub(super) fn reset_layout() {
    config::change(|c| {
        let d = config::Config::default();
        (c.corner, c.at, c.scale, c.opacity, c.folded, c.locked) = (d.corner, d.at, d.scale, d.opacity, d.folded, d.locked);
    });
    wake();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_panel_goes_to_near_corners_and_never_off_the_output() {
        let (size, output) = ((400.0, 600.0), (2560.0, 1440.0));
        assert_eq!(dropped((5.0, 25.0), size, output).0, Corner::TopLeft);
        assert_eq!(dropped((5000.0, -40.0), size, output).0, Corner::TopRight);
        assert_eq!(dropped((2140.0, 830.0), size, output).0, Corner::BottomRight);
        let (corner, at) = dropped((1080.0, 420.0), size, output);
        assert_eq!((corner, at), (Corner::Custom, (0.5, 0.5)));
        // A panel larger than the output stays at its upper left.
        assert_eq!(dropped((300.0, 300.0), (3000.0, 2000.0), output).1, (0.0, 0.0));
    }

    #[test]
    fn scales_go_by_their_list() {
        assert_eq!((step(100, 1), step(100, -1), step(200, 1), step(50, -1)), (110, 90, 200, 50));
        assert_eq!((nearest(97.0), nearest(400.0), nearest(1.0)), (100, 200, 50));
    }
}
