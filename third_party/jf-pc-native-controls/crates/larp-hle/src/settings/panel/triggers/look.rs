//! The trigger box's picture, in the menu's colours and letters (`super::super::paint`).

use super::super::paint::{
    BODY_FACE, BORDER, Brush, Canvas, DANGER, DIM, ELEVATED, GOLD, HEAD_FACE, HOVER, INK, IVORY, LILAC, MARK_FACE, PINK, Picture, RAIL, Rgb, SURFACE, WHITE,
};
use super::model::Mode;
use super::{BAR, CLOSE, H, HANDLE_R, HELP, MINI, HELP_TOP, help_bottom, HELP_W, help_bar, help_max, help_thumb, set_help_max, KEEP, LINK, RING_R, RING_T, Rect, Scene, Spot, W, card, centre, check, chip, latch, mode, number, on_ring, reset, unbind};

/// The range's band on the ring.
const BAND: Rgb = (0x16, 0x2B, 0x21);

const HELP_TEXT: [(&str, &str); 16] = [
    ("WHAT IT IS", "A stand-in for a controller's triggers (LT and RT), worked by hand. Use it when a minigame wants a trigger held part way, filled slowly or mashed, and native input doesn't handle that minigame yet. Set it up while paused, unpause, and play the minigame with it."),
    ("OPENING IT", "Shift+F2 (Shift plus your menu key) opens and closes it. In the F2 menu, the \"Stuck? TRIGGER SIMULATOR\" button in the top right opens it too.\nWhile the game is paused, you can click the simulator. To click it while the game runs, use your launcher's key that lets go of the mouse.\nEverywhere outside the simulator, the game keeps the mouse."),
    ("THE KEYS", "The key at the top right of each side works that trigger: the left and right mouse buttons to start with.\n• Click a key, then press the new one (Esc cancels).\n• Right click a key, or the X beside it, to take it off.\n• The round arrow puts it back to its default.\nWhile the simulator is open, a ticked trigger's key works only that trigger: the game no longer sees it. A trigger you untick gives its key back to the game. Close the simulator to get all your clicks back."),
    ("THE RING", "• The big number is how far down the trigger is right now.\n• The pink band is its range: the trigger never goes below or above it. Drag the two handles on the outer edge to set it (hollow = bottom, filled = top).\n• The white tick is where Pin holds it. Click or drag on the ring to move it there. The wheel over the ring moves it 1% at a time (5% with Shift)."),
    ("PIN", "Holding the key sends the trigger to the white tick; letting go drops it to the bottom of the range.\nExample: Wyatt's car outside the motel wants the gas held inside a pink zone, about a third of the way down. Set the pin to 30%, then hold the left mouse. If the needle overshoots, pause and lower the pin a few percent.\nIn play, the wheel moves the pin (Shift for 5%), so you can adjust it without pausing. Those keys can be changed in the F2 menu (Trigger simulator: pin up, pin down, bigger pin steps); the line under the modes shows the ones set."),
    ("RAMP", "Holding the key makes the trigger climb toward the top of the range at the speed shown; letting go makes it fall back.\nExample: a meter you have to fill steadily without rushing. Set the speed to 40% / s and the top of the range to where the meter is full. Hold to fill, and let go to back off.\nThe wheel over the line under the modes changes the speed."),
    ("DEPTH", "Hold the key and move the mouse up to press the trigger further, down to ease off. The depth is kept between presses.\nReach is how far the mouse has to move to go from the bottom of the range to the top: more reach means finer control.\nExample: you don't know where the sweet spot is. Set the range from 0 to 100, hold, and move slowly until the minigame reacts. Then narrow the range around that spot, so the whole mouse movement covers only the part that matters."),
    ("PULSE", "Holding the key makes the trigger tap between the bottom and the top of the range at the rate shown.\nExample: a prompt that wants a trigger mashed. Set the range from 0 to 100 and the rate to 8 / s, and hold. If the game misses taps, lower the rate; if it wants them faster, raise it."),
    ("LATCH", "With Latch ticked, a click turns the trigger on and the next click turns it off: no holding.\nExample: a minigame that wants a trigger held for a long time while you look around. Pin plus Latch: one click and it stays there."),
    ("LINK", "With Link ticked, either key works both triggers, and both rings are set as one. It's on at first, because most minigames so far want both triggers (the gym's weights, prying something open).\nUntick it when the triggers have to do different things, or when one of them does something else in that scene (braking, aiming). Then untick the trigger you don't need."),
    ("STUCK? STEP BY STEP", "1. Pause, and open the simulator with Shift+F2.\n2. Read the game's prompt: one trigger or both? Held in a zone, filled, or mashed?\n3. Pick the mode: a zone: Pin. Filling: Ramp. Mashing: Pulse. Not sure: Depth.\n4. Leave the range at 0 to 100 at first. Unpause and try.\n5. Pause again and adjust: move the pin, narrow the range around what worked, change the speed or rate.\n6. Once it works, close the simulator with Shift+F2 to get your mouse back."),
    ("RECIPES", "• Keep it in a zone: Pin at the zone's middle, the range around the zone.\n• Fill slowly: Ramp at 30 to 60% / s.\n• Mash: Pulse at 6 to 10 / s, range 0 to 100.\n• Find the spot: Depth, range 0 to 100, then narrow it.\n• Hold for a long time: Pin plus Latch.\n• Full press to start something: drag the top handle to 100."),
    ("DISABLED WHEN WINDOW HIDDEN", "Ticked (at first), closing the simulator stops it: the triggers rest and every key goes back to the game.\nUntick it to have closing (Shift+F2 or the X) only hide it: the triggers and their keys stay the simulator's, with nothing on screen. For a long minigame where the window is in the way. Shift+F2 brings it back."),
    ("OUT OF THE WAY", "The – button shrinks the simulator to its title bar, which still shows how far down each trigger is. Click it again to bring the rest back. Drag the title bar to move it.\nTo hide it whole and keep the triggers working, untick \"Disabled when window hidden\" and press Shift+F2."),
    ("SAVED", "Everything you set here is kept and comes back the next time you open it."),
    ("WHAT IT CAN'T DO (YET)", "It works the triggers only. Minigames that want a stick turned (screws, dials), a stick flicked (golf, pool) or a button tapped (cardio) need a later version."),
];

pub(super) fn paint(s: &Scene, k: f32) -> Option<Picture> {
    let wide = s.wide();
    let (w, h) = ((wide * k).round() as u32, (s.tall() * k).round() as u32);
    let mut b = Brush::english(Canvas::new(w, h)?, k);
    b.c.background();
    header(&mut b, s);
    if s.minimised {
        b.outline((0.0, 0.0, W, BAR), LILAC);
        b.rect((0.0, 0.0, RAIL, BAR), PINK, 1.0);
        return Some(Picture { width: w, height: h, pixels: b.c.finish() });
    }
    for i in 0..2 {
        keys(&mut b, s, i);
        ring_card(&mut b, s, i);
    }
    let font = b.font(BODY_FACE, 16.0);
    tick(&mut b, LINK, "Link both triggers", s.link, s.under == Some(Spot::Link), font);
    tick(&mut b, KEEP, "Disabled when window hidden", !s.keep, s.under == Some(Spot::Keep), font);
    if s.helping() {
        help(&mut b, s);
    }
    if !s.conflicts.is_empty() {
        warning(&mut b, s);
    }
    b.outline((0.0, 0.0, W, H + s.warning_tall()), LILAC);
    if s.helping() {
        b.outline((W - 1.0, 0.0, wide, s.tall()), LILAC);
    }
    b.rect((0.0, 0.0, RAIL, 40.0), PINK, 1.0);
    let pixels = b.c.finish();
    Some(Picture { width: w, height: h, pixels })
}

fn header(b: &mut Brush, s: &Scene) {
    b.rect((0.0, 0.0, W, 40.0), if s.under == Some(Spot::Title) { SURFACE } else { ELEVATED }, 1.0);
    b.rect((0.0, 39.0, W, 40.0), BORDER, 1.0);
    let title = b.font(HEAD_FACE, 22.0);
    b.text(14.0, MINI.0 - 8.0, 20.0, "TRIGGER SIMULATOR", title, WHITE);
    if s.minimised {
        // What the triggers are at, small, after the title.
        let small = b.font(BODY_FACE, 15.0);
        let x = 14.0 + b.width("TRIGGER SIMULATOR", title) + 14.0;
        let shown: Vec<String> = (0..2).filter(|&i| s.setups[i].on).map(|i| format!("{} {}%", ["LT", "RT"][i], s.values[i])).collect();
        b.text(x, MINI.0 - 8.0, 20.0, &shown.join("  "), small, DIM);
        if !s.conflicts.is_empty() {
            let after = x + b.width(&shown.join("  "), small) + 10.0;
            b.text(after, MINI.0 - 8.0, 20.0, "keys taken", small, GOLD);
        }
    }
    let marks = b.font(MARK_FACE, 15.0);
    let mini = if s.minimised { "\u{25A1}" } else { "\u{2013}" };
    let mut buttons = vec![(MINI, mini, Spot::Mini, false)];
    if !s.minimised {
        buttons.push((HELP, "?", Spot::Help, s.help));
    }
    for (r, mark, spot, on) in buttons {
        let over = s.under == Some(spot);
        if on || over {
            b.rect(r, if on { PINK } else { HOVER }, 1.0);
        }
        b.centred(r, mark, marks, if on { INK } else { WHITE });
    }
    let over = s.under == Some(Spot::Close);
    if over {
        b.rect(CLOSE, DANGER, 1.0);
    }
    b.cross(CLOSE, 6.0, if over { WHITE } else { DIM });
}

fn keys(b: &mut Brush, s: &Scene, i: usize) {
    let setup = &s.setups[i];
    let c = chip(i);
    let head = b.font(HEAD_FACE, 16.0);
    b.text(c.0 - 21.0, c.0, (c.1 + c.3) / 2.0, ["LT", "RT"][i], head, WHITE);
    let label = b.font(HEAD_FACE, 14.0);
    b.text(card(i).0, c.0 - 30.0, (c.1 + c.3) / 2.0, "KEY", label, DIM);
    let waiting = s.waiting == Some(i);
    let default = setup.key == Some([1, 2][i]);
    let (fill, ink) = if waiting { (INK, WHITE) } else if !default { (GOLD, INK) } else { (SURFACE, WHITE) };
    b.rect(c, fill, if waiting { 0.8 } else { 1.0 });
    if s.under == Some(Spot::Chip(i)) || waiting {
        b.outline(c, PINK);
    }
    let name = if waiting { "Press a key".to_owned() } else { setup.key.map_or("-".to_owned(), cap) };
    let font = b.font(BODY_FACE, if waiting { 12.0 } else { 14.0 });
    b.centred(c, &name, font, ink);
    b.turn_back(reset(i), 4.5, if s.under == Some(Spot::Reset(i)) { PINK } else { DIM });
    b.cross(unbind(i), 4.0, if s.under == Some(Spot::Unbind(i)) { PINK } else { DIM });
}

/// A key's name as the menu's keyboard writes it on a cap.
fn cap(vk: u8) -> String {
    super::super::super::binds::cap_text(&super::super::super::binds::shown_name(vk))
}

fn tick(b: &mut Brush, r: Rect, text: &str, on: bool, over: bool, font: super::super::paint::Font) {
    let mid = (r.1 + r.3) / 2.0;
    let square = (r.0, mid - 7.0, r.0 + 14.0, mid + 7.0);
    if on {
        b.rect(square, PINK, 1.0);
    } else {
        b.outline(square, if over { WHITE } else { DIM });
    }
    b.text(r.0 + 20.0, r.2, mid, text, font, if over { WHITE } else { IVORY });
}

fn ring_card(b: &mut Brush, s: &Scene, i: usize) {
    let setup = &s.setups[i];
    b.rect(card(i), ELEVATED, 1.0);
    b.outline(card(i), BORDER);
    let font = b.font(BODY_FACE, 16.0);
    tick(b, check(i), ["LT", "RT"][i], setup.on, s.under == Some(Spot::Check(i)), font);
    let small = b.font(BODY_FACE, 14.0);
    tick(b, latch(i), "Latch", setup.latch, s.under == Some(Spot::Latch(i)), small);
    let c = centre(i);
    let dim = if setup.on { 1.0 } else { 0.35 };
    arc(b, c, RING_R, RING_T, (0.0, 1.0), SURFACE, dim);
    arc(b, c, RING_R, RING_T, (setup.lo(), setup.hi()), BAND, dim);
    let value = f32::from(s.values[i]) / 100.0;
    if setup.on && value > setup.lo() - 0.001 {
        arc(b, c, RING_R, RING_T * 0.5, (0.0, value.max(0.004)), PINK, 1.0);
    }
    if setup.mode == Mode::Pin {
        let p = f32::from(setup.pin) / 100.0;
        let (a, z) = (on_ring(p, RING_R - RING_T * 0.9, c), on_ring(p, RING_R + RING_T * 0.9, c));
        b.line(a, z, 2.0, WHITE);
    }
    arc(b, c, HANDLE_R, 2.0, (0.0, 1.0), LILAC, dim);
    for (top, share) in [(false, setup.lo()), (true, setup.hi())] {
        let (x, y) = on_ring(share, HANDLE_R, c);
        let over = s.under == Some(Spot::Handle(i, top));
        let r = if over { 7.5 } else { 6.0 };
        disc(b, (x, y), r, PINK);
        if !top {
            disc(b, (x, y), r - 2.5, INK);
        }
    }
    let big = b.font(HEAD_FACE, 30.0);
    let shown = if setup.on { format!("{}%", s.values[i]) } else { "off".to_owned() };
    b.centred((c.0 - 40.0, c.1 - 18.0, c.0 + 40.0, c.1 + 10.0), &shown, big, WHITE);
    b.centred((c.0 - 40.0, c.1 + 10.0, c.0 + 40.0, c.1 + 28.0), &format!("{}–{}", setup.min, setup.max), small, DIM);
    b.centred((c.0 - 90.0, 232.0, c.0 + 90.0, 248.0), setup.hint(), small, DIM);
    for (m, kind) in Mode::ALL.into_iter().enumerate() {
        b.button(mode(i, m), kind.name(), 14.0, setup.mode == kind, s.under == Some(Spot::Mode(i, kind)));
    }
    let n = number(i);
    let over = s.under == Some(Spot::Number(i));
    if over {
        b.outline(n, LILAC);
    }
    let line = if setup.mode == Mode::Pin && !s.pin_hint.is_empty() { s.pin_hint.clone() } else { setup.number() };
    b.centred(n, &line, small, if over { WHITE } else { DIM });
}

/// Part of a ring, from share `from` to `to` of it, `thick` across.
fn arc(b: &mut Brush, (cx, cy): (f32, f32), r: f32, thick: f32, (from, to): (f32, f32), rgb: Rgb, a: f32) {
    if to <= from {
        return;
    }
    let k = b.k;
    let (cx, cy, r, half) = (cx * k, cy * k, r * k, thick * k / 2.0);
    let reach = r + half + 1.0;
    let sweep = 270.0f32.to_radians() * r;
    b.c.shape((cx - reach, cy - reach, cx + reach, cy + reach), rgb, a, true, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let across = (dx.hypot(dy) - r).abs() - half;
        let from_start = (dy.atan2(dx).to_degrees() - 135.0).rem_euclid(360.0);
        // Along the ring, past either end: how far, in pixels; the gap's middle splits the two ends.
        let share = if from_start < 315.0 { from_start / 270.0 } else { (from_start - 360.0) / 270.0 };
        let along = if share < from { (from - share) * sweep } else if share > to { (share - to) * sweep } else { -((share - from).min(to - share) * sweep) };
        across.max(along)
    });
}

/// Under the box: what its keys took from the game just now, so a click that acts oddly is no surprise.
fn warning(b: &mut Brush, s: &Scene) {
    let top = H;
    b.rect((0.0, top, W, top + s.warning_tall()), GOLD, 0.16);
    b.rect((0.0, top, W, top + 1.0), GOLD, 0.8);
    let (head, body) = (b.font(HEAD_FACE, 15.0), b.font(BODY_FACE, 15.0));
    b.text(16.0, W - 16.0, top + 22.0, "POSSIBLY BLOCKING THE FOLLOWING KEYS", head, GOLD);
    for (n, line) in s.conflicts.iter().enumerate() {
        b.text(16.0, W - 16.0, top + super::WARN_TOP + super::WARN_LINE * (n as f32 + 0.5), line, body, IVORY);
    }
}

fn disc(b: &mut Brush, (x, y): (f32, f32), r: f32, rgb: Rgb) {
    let k = b.k;
    b.c.disc(x * k, y * k, r * k, rgb);
}

fn help(b: &mut Brush, s: &Scene) {
    let k = b.k;
    let around = b.c.px().to_vec();
    let x0 = W + 14.0;
    let end = W + HELP_W - 18.0;
    let (title, body) = (b.font(HEAD_FACE, 14.0), b.font(BODY_FACE, 13.0));
    let scroll = s.help_scroll.clamp(0.0, help_max());
    let mut y = HELP_TOP + 14.0 - scroll;
    for (name, text) in HELP_TEXT {
        b.text(x0, end, y, name, title, PINK);
        y += 16.0;
        for paragraph in text.split('\n') {
            for line in b.c.wrap(paragraph, body, (end - x0) * k) {
                b.text(x0, end + 4.0, y, &line, body, IVORY);
                y += 14.5;
            }
            y += 3.0;
        }
        y += 7.0;
    }
    let bottom = help_bottom(s.tall());
    let max = (y + scroll - bottom).max(0.0);
    set_help_max(max);
    // The text is cut at the view's edges by putting back what was there.
    let row = around.len() / (s.tall() * k).round().max(1.0) as usize;
    let (cut_top, cut_bottom) = ((HELP_TOP * k).round() as usize * row, ((bottom * k).round() as usize * row).min(around.len()));
    let px = b.c.px();
    px[..cut_top].copy_from_slice(&around[..cut_top]);
    px[cut_bottom..].copy_from_slice(&around[cut_bottom..]);
    let head = b.font(HEAD_FACE, 18.0);
    b.text(x0, W + HELP_W, 20.0, "HOW IT WORKS", head, WHITE);
    b.rect((W + 8.0, HELP_TOP - 1.0, W + HELP_W - 8.0, HELP_TOP), BORDER, 1.0);
    if max > 0.0 {
        let bar = help_bar(bottom);
        let dragging = s.under == Some(Spot::HelpBar);
        b.rect(bar, SURFACE, 1.0);
        b.rect(help_thumb(scroll, max, bottom), if dragging { WHITE } else { PINK }, 1.0);
    }
}
