//! The title's reactive mask for DLSS Super Resolution (settings row
//! `dlss_reactive_mask`, off by default, live).
//!
//! The title tells its own FidelityFX upscaler where the frames before
//! mislead, which is as a rule particles, glass and water: the dispatch's
//! `reactive` resource (0 goes by the history, towards 1 by the frame at
//! hand). FSR gets it with the rest of the description ([`crate::fsr`]);
//! DLSS did not, and takes a mask of the same meaning as its bias towards
//! the current colour ("DLSS.Input.Bias.Current.Color.Mask", red channel,
//! of the render size). FidelityFX reads the mask by the pixel of the
//! render size, so one that is larger than that is read from its origin by
//! both.
//!
//! The title leaves the mask in the layout its mask pass wrote it in and
//! states that in the description (`crate::fsr`'s module comment). It is
//! moved for the evaluation's read and back behind it, by transitions of
//! the title's kind, on every way out. A mask that is not given, not yet
//! written, smaller than the render size, stated in a state no texture can
//! be in, or a view of another texture where that one is not readable is
//! not passed: the evaluation is then the one of the row off. Where NGX
//! refuses an evaluation with the mask, it is made again without it in the
//! same place, so no picture is lost, and none is passed until the row is
//! switched again.
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! crates/larp-gpu/src/dlss.rs (`reactive_input`, `RestoreMask`) and
//! dlss/bias_mask.rs; its changelog (0.7.1, "Water reflections") has it from
//! ZerefDragnee1l's work (LarpCity #1558). Ours is for Super Resolution
//! alone, checks the mask's size, and falls back where NGX refuses.
//!
//! Off by default: nobody has seen it in the game, and neither whether the
//! title's mask has what its name says nor how much DLSS's presets K and M
//! go by it is known. The plan: an A/B from F10 on one spot with rain, glass
//! or smoke ahead of moving lights; on by default if trails go and nothing
//! flickers that did not, else removed.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D};

use super::{read, result_text, succeeded};
use crate::host::HostList;
use crate::object::This;

/// In `ffxDispatchDescUpscale`: the mask, and the state it is stated in.
const MASK: usize = 0xD8;
const MASK_STATE: usize = MASK + std::mem::offset_of!(crate::ffx::Resource, state);
const _: () = assert!(MASK_STATE == 0x100);

/// What NGX reads its inputs in (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE).
const READ: u32 = 0x40;

/// The row is on.
static ON: AtomicBool = AtomicBool::new(false);
/// NGX refused a mask since the row was last switched.
static REFUSED: AtomicBool = AtomicBool::new(false);
/// What the last DLSS dispatch did ([`Source`]), and the lines said of it.
static LAST: AtomicU32 = AtomicU32::new(Source::Off as u32);
static LINES: AtomicU32 = AtomicU32::new(0);
/// Lines a run says of the mask at most: a title that gives it now and then
/// does not fill the log.
const MOST_LINES: u32 = 16;

/// The settings' row `dlss_reactive_mask`, from any thread: from the next
/// dispatch on.
pub fn ask(on: bool) {
    if ON.swap(on, Relaxed) != on {
        REFUSED.store(false, Relaxed);
    }
}

/// What an evaluation gets of the title's mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// Nothing, the row being off.
    Off,
    /// The title's mask.
    Title,
    /// Nothing, for the reason [`Source::why`] has.
    NotGiven,
    Unwritten,
    Unfit,
    State,
    View,
    Refused,
}

impl Source {
    const ALL: [Source; 8] = [
        Source::Off,
        Source::Title,
        Source::NotGiven,
        Source::Unwritten,
        Source::Unfit,
        Source::State,
        Source::View,
        Source::Refused,
    ];

    /// Why the mask is not passed with the row on; none where it is.
    fn why(self) -> Option<&'static str> {
        Some(match self {
            Source::Off | Source::Title => return None,
            Source::NotGiven => "the title gives none",
            Source::Unwritten => "nothing on the card has written it yet",
            Source::Unfit => "it is smaller than the rendered picture or no plain texture",
            Source::State => "the title states it in a state no texture can be in",
            Source::View => "it is a view of another texture, which is not readable there",
            Source::Refused => "NGX refused an evaluation with it",
        })
    }
}

/// `FfxApiResourceState` bits of a texture as the legacy D3D12 state the
/// FidelityFX runtime's barriers give them
/// (`ffxGetDX12StateFromResourceState`). States it is read in may stand
/// together, one it is written in stands alone. None for any other: an
/// empty state is not the common one, which has a bit of its own.
fn texture_state(state: u32) -> Option<u32> {
    const READS: [(u32, u32); 3] = [
        (crate::ffx::STATE_COMPUTE_READ, 0x40),
        (1 << 3, 0x80),  // pixel read
        (1 << 4, 0x800), // copy source
    ];
    const ALONE: [(u32, u32); 5] = [
        (1 << 0, 0), // common
        (crate::ffx::STATE_UNORDERED_ACCESS, 0x8),
        (1 << 5, 0x400), // copy destination
        (1 << 8, 0x4),   // render target
        (1 << 9, 0x10),  // depth attachment
    ];
    if let Some((_, alone)) = ALONE.iter().find(|(bit, _)| state == *bit) {
        return Some(*alone);
    }
    let named = READS.iter().filter(|(bit, _)| state & bit != 0);
    let (bits, reads) = named.fold((0, 0), |(bits, reads), (bit, read)| (bits | bit, reads | read));
    (state != 0 && bits == state).then_some(reads)
}

/// The mask's host texture, as far as it matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    size: [u32; 2],
    format: i32,
    /// A 2D texture of one layer and one sample.
    plain: bool,
}

impl Shape {
    fn of(desc: &D3D12_RESOURCE_DESC) -> Shape {
        Shape {
            size: [desc.Width.min(u64::from(u32::MAX)) as u32, desc.Height],
            format: desc.Format.0,
            plain: desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                && desc.DepthOrArraySize == 1
                && desc.SampleDesc.Count <= 1,
        }
    }
}

/// What to do with the mask for an evaluation of `render`: the state it is
/// moved from and back to (none: it is readable as it is), or why it is not
/// passed. `state`: as the title states it, none where it names no mask;
/// `view`: it lies in the memory of another texture, in another format, and
/// is read by a copy of that one where the dispatch stands
/// (`crate::texture::alias`), which a state without the read does not
/// allow. `shape` is asked only where the rest holds: none where nothing
/// on the card has used the mask.
fn plan(state: Option<u32>, view: bool, render: [u32; 2], shape: impl FnOnce() -> Option<Shape>) -> Result<Option<u32>, Source> {
    let before = texture_state(state.ok_or(Source::NotGiven)?).ok_or(Source::State)?;
    let readable = before & READ != 0;
    if view && !readable {
        return Err(Source::View);
    }
    let shape = shape().ok_or(Source::Unwritten)?;
    if !shape.plain || shape.size[0] < render[0] || shape.size[1] < render[1] {
        return Err(Source::Unfit);
    }
    Ok((!readable).then_some(before))
}

/// A texture moved for the evaluation's read, and back as this goes: on
/// every way out of the dispatch.
struct Moved<F: Fn(u32, u32)> {
    before: Option<u32>,
    transition: F,
}

impl<F: Fn(u32, u32)> Moved<F> {
    /// From `before`, or not at all.
    fn new(before: Option<u32>, transition: F) -> Moved<F> {
        if let Some(before) = before {
            transition(before, READ);
        }
        Moved { before, transition }
    }
}

impl<F: Fn(u32, u32)> Drop for Moved<F> {
    fn drop(&mut self) {
        if let Some(before) = self.before {
            (self.transition)(READ, before);
        }
    }
}

/// The mask of an evaluation, readable until this goes.
pub(super) struct Mask<F: Fn(u32, u32)> {
    pub(super) resource: *mut c_void,
    _moved: Moved<F>,
}

/// Ahead of an evaluation of `render` recorded into `list`: the mask the
/// title's dispatch `desc` names, made readable there. None: nothing is
/// passed, and the mask is as the title has it.
pub(super) fn ahead(list: &HostList, desc: *const u8, render: [u32; 2]) -> Option<Mask<impl Fn(u32, u32)>> {
    if !ON.load(Relaxed) {
        told(Source::Off, String::new);
        return None;
    }
    if REFUSED.load(Relaxed) {
        // (Said where it was refused.)
        return None;
    }
    let mask = read::<usize>(desc, MASK) as This;
    let state = (!mask.is_null()).then(|| read::<u32>(desc, MASK_STATE));
    let view = crate::resource::alias_of(mask).is_some();
    let mut copy = None;
    let plan = plan(state, view, render, || {
        // What nothing used has no host copy yet and nothing in it. (A
        // view's own is made as it is first read.)
        copy = if view { crate::resource::host_copy(mask) } else { crate::resource::host_copy_made(mask) };
        // SAFETY: a live resource.
        copy.as_ref().map(|copy| Shape::of(&unsafe { copy.texture.GetDesc() }))
    });
    let said = |source: Source| {
        told(source, || {
            let shape = copy.as_ref().map(|copy| {
                // SAFETY: a live resource.
                let shape = Shape::of(&unsafe { copy.texture.GetDesc() });
                (shape, list.layout_now(copy))
            });
            detail(state, view, shape)
        });
    };
    let before = match plan {
        Ok(before) => before,
        Err(source) => {
            said(source);
            return None;
        }
    };
    said(Source::Title);
    let moved = Moved::new(before, move |from, to| {
        crate::barriers::title_transition(list, mask as usize, u32::MAX, from, to);
    });
    // (Its host copy was there above.)
    let resource = super::input(list, mask)?;
    Some(Mask { resource, _moved: moved })
}

/// An evaluation by `run` with `mask`, if there is one; where NGX refuses
/// that and takes one without it, that is the picture's, and the mask is
/// passed no more.
pub(super) fn evaluate(mask: Option<*mut c_void>, run: impl Fn(Option<*mut c_void>) -> u32) -> u32 {
    let result = run(mask);
    if mask.is_none() || succeeded(result) {
        return result;
    }
    let without = run(None);
    if succeeded(without) {
        REFUSED.store(true, Relaxed);
        told(Source::Refused, || result_text(result));
    }
    without
}

/// The evaluation gets `source` of the mask: said in the log where the last
/// got another. With the row never switched on, nothing is.
fn told(source: Source, detail: impl FnOnce() -> String) {
    if LAST.load(Relaxed) == source as u32 || LAST.swap(source as u32, Relaxed) == source as u32 {
        return;
    }
    if LINES.fetch_add(1, Relaxed) >= MOST_LINES {
        return;
    }
    let line = line(source, &detail());
    match source {
        Source::Refused => tracing::warn!("{line}"),
        _ => tracing::info!("{line}"),
    }
}

/// The log's line for a change to `source`.
fn line(source: Source, detail: &str) -> String {
    let what = match (source, source.why()) {
        (Source::Off, _) => "is passed no more: dlss_reactive_mask is off".to_owned(),
        (_, None) => "is passed as its bias towards the current colour".to_owned(),
        (_, Some(why)) => format!("is not passed, {why}: evaluated as without it"),
    };
    let detail = if detail.is_empty() { String::new() } else { format!(" ({detail})") };
    format!("DLSS: the title's reactive mask {what}{detail}")
}

/// The mask in the log: its size and format, how the title states it and
/// the host layout the layer has it in, where each is known.
fn detail(state: Option<u32>, view: bool, shape: Option<(Shape, Option<u32>)>) -> String {
    let mut said = Vec::new();
    if let Some((shape, _)) = shape {
        said.push(format!("{}x{} format {}", shape.size[0], shape.size[1], shape.format));
    }
    if let Some(state) = state {
        said.push(format!("stated as {state:#x}"));
    }
    if let Some((_, Some(layout))) = shape {
        said.push(format!("in host layout {layout}"));
    }
    if view {
        said.push("a view of another texture".to_owned());
    }
    said.join(", ")
}

/// For the settings menu: whether the mask reaches DLSS, or why not; empty
/// with the row off, without DLSS and before its first dispatch.
pub fn status() -> String {
    if !ON.load(Relaxed) || super::upscaler() != super::DLSS {
        return String::new();
    }
    let last = LAST.load(Relaxed);
    let source = Source::ALL.into_iter().find(|&s| s as u32 == last).unwrap_or(Source::Off);
    match (source, source.why()) {
        (Source::Off, _) => String::new(),
        (_, None) => larp_core::i18n::text("status.mask_passed").to_owned(),
        (_, Some(why)) => larp_core::i18n::format("status.mask_not_passed", &[&why]),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const RENDER: [u32; 2] = [1712, 960];
    const UNORDERED_ACCESS: u32 = crate::ffx::STATE_UNORDERED_ACCESS;
    const COMPUTE_READ: u32 = crate::ffx::STATE_COMPUTE_READ;

    fn shape(width: u32, height: u32) -> Shape {
        Shape { size: [width, height], format: 61, plain: true }
    }

    #[test]
    fn a_mask_the_title_left_as_written_is_moved_and_one_readable_is_not() {
        let fits = || Some(shape(1712, 960));
        assert_eq!(plan(Some(UNORDERED_ACCESS), false, RENDER, fits), Ok(Some(0x8)));
        for readable in [COMPUTE_READ, COMPUTE_READ | 1 << 3, COMPUTE_READ | 1 << 4] {
            assert_eq!(plan(Some(readable), false, RENDER, fits), Ok(None), "{readable:#x}");
        }
        // Readable, but not by a compute shader.
        assert_eq!(plan(Some(1 << 3), false, RENDER, fits), Ok(Some(0x80)));
        // The common layout has a bit of its own.
        assert_eq!(plan(Some(1 << 0), false, RENDER, fits), Ok(Some(0)));
        // A target larger than the picture is read from its origin.
        assert_eq!(plan(Some(UNORDERED_ACCESS), false, RENDER, || Some(shape(2560, 1440))), Ok(Some(0x8)));
    }

    #[test]
    fn what_is_no_mask_for_the_picture_is_not_passed_and_says_why() {
        let unasked = || -> Option<Shape> { panic!("its texture was asked for") };
        assert_eq!(plan(None, false, RENDER, unasked), Err(Source::NotGiven));
        // No state, one a texture is never in, two it is written in.
        for state in [0, 1 << 6, 1 << 7, 0x8000_0004, 1 << 1 | 1 << 2, 1 << 0 | 1 << 2] {
            assert_eq!(plan(Some(state), false, RENDER, unasked), Err(Source::State), "{state:#x}");
        }
        assert_eq!(plan(Some(UNORDERED_ACCESS), false, RENDER, || None), Err(Source::Unwritten));
        for small in [shape(1711, 960), shape(1712, 959), shape(856, 480), shape(0, 0)] {
            assert_eq!(plan(Some(UNORDERED_ACCESS), false, RENDER, || Some(small)), Err(Source::Unfit), "{small:?}");
        }
        let layered = Shape { plain: false, ..shape(1712, 960) };
        assert_eq!(plan(Some(UNORDERED_ACCESS), false, RENDER, || Some(layered)), Err(Source::Unfit));
    }

    /// A view is brought up to date by a copy of the texture whose memory it
    /// lies in, which has to be readable where the dispatch stands.
    #[test]
    fn a_view_of_another_texture_is_passed_only_where_that_is_readable() {
        let fits = || Some(shape(1712, 960));
        assert_eq!(plan(Some(COMPUTE_READ), true, RENDER, fits), Ok(None));
        for state in [UNORDERED_ACCESS, 1 << 3, 1 << 8, 1 << 0] {
            let unasked = || -> Option<Shape> { panic!("its texture was made") };
            assert_eq!(plan(Some(state), true, RENDER, unasked), Err(Source::View), "{state:#x}");
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        Barrier(u32, u32),
        Evaluation(bool),
    }

    /// Every way out of the dispatch leaves the mask as the title has it.
    #[test]
    fn the_mask_is_read_between_its_two_moves() {
        let trace = RefCell::new(Vec::new());
        let transition = |from, to| trace.borrow_mut().push(Step::Barrier(from, to));
        {
            let _moved = Moved::new(Some(0x8), transition);
            trace.borrow_mut().push(Step::Evaluation(true));
        }
        assert_eq!(trace.take(), [Step::Barrier(0x8, READ), Step::Evaluation(true), Step::Barrier(READ, 0x8)]);
        // Left before the evaluation.
        let early = || -> Option<()> {
            let _moved = Moved::new(Some(0x4), transition);
            None?;
            trace.borrow_mut().push(Step::Evaluation(true));
            Some(())
        };
        assert_eq!(early(), None);
        assert_eq!(trace.take(), [Step::Barrier(0x4, READ), Step::Barrier(READ, 0x4)]);
        // Readable as it is: nothing is recorded.
        drop(Moved::new(None, transition));
        assert_eq!(trace.take(), []);
    }

    /// No picture is lost to the mask. (The only test that may refuse one:
    /// the flag is the process's.)
    #[test]
    fn an_evaluation_ngx_refuses_with_the_mask_is_made_without_it() {
        const OK: u32 = 1;
        const REFUSAL: u32 = 0xBAD0_0008;
        let mask = Some(std::ptr::without_provenance_mut::<c_void>(0x1000));
        let runs = RefCell::new(Vec::new());
        let evaluation = |with: u32, without: u32| {
            let runs = &runs;
            move |mask: Option<*mut c_void>| {
                runs.borrow_mut().push(mask.is_some());
                if mask.is_some() { with } else { without }
            }
        };
        // With no mask there is one evaluation, whatever it gives.
        assert_eq!(evaluate(None, evaluation(OK, REFUSAL)), REFUSAL);
        assert_eq!(runs.take(), [false]);
        assert_eq!(evaluate(mask, evaluation(OK, OK)), OK);
        assert_eq!(runs.take(), [true]);
        // Both fail: the mask is not what is wrong.
        assert_eq!(evaluate(mask, evaluation(REFUSAL, REFUSAL)), REFUSAL);
        assert_eq!(runs.take(), [true, false]);
        assert!(!REFUSED.load(Relaxed));
        assert_eq!(evaluate(mask, evaluation(REFUSAL, OK)), OK);
        assert_eq!(runs.take(), [true, false]);
        assert!(REFUSED.load(Relaxed));
        // Switched on again: tried again.
        ask(true);
        assert!(!REFUSED.load(Relaxed));
        ask(false);
    }

    #[test]
    fn every_line_says_what_dlss_gets() {
        let lines: Vec<String> = Source::ALL.into_iter().map(|source| line(source, "")).collect();
        for (source, line) in Source::ALL.into_iter().zip(&lines) {
            assert!(line.starts_with("DLSS: the title's reactive mask is "), "{line}");
            assert_eq!(source.why().is_some(), line.contains("is not passed"), "{line}");
            assert_eq!(lines.iter().filter(|other| *other == line).count(), 1, "{line}");
        }
        let told = line(Source::Title, &detail(Some(0x2), false, Some((shape(1712, 960), Some(3)))));
        assert!(told.ends_with("current colour (1712x960 format 61, stated as 0x2, in host layout 3)"), "{told}");
        assert_eq!(detail(None, false, None), "");
        assert_eq!(detail(Some(0x4), true, None), "stated as 0x4, a view of another texture");
        // The kinds are told apart by their number.
        for (i, source) in Source::ALL.into_iter().enumerate() {
            assert_eq!(source as usize, i);
        }
    }

    #[test]
    fn a_textures_states_are_the_runtimes() {
        for (state, legacy) in [(1 << 0, 0), (1 << 1, 0x8), (1 << 2, 0x40), (1 << 3, 0x80), (1 << 4, 0x800), (1 << 5, 0x400), (1 << 8, 0x4), (1 << 9, 0x10)] {
            assert_eq!(texture_state(state), Some(legacy), "{state:#x}");
        }
        assert_eq!(texture_state(1 << 2 | 1 << 3), Some(0xC0));
        assert_eq!(texture_state(0), None);
    }
}
