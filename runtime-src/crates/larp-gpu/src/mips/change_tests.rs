//! What a handle shows when a change of its levels did not all come, with no
//! device: the textures here are described and never made, and what
//! `super::exchange` would put on the queue is noted instead.
//!
//! The cases follow VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! mips/allocation_tests.rs and mips/volume_tests.rs.

use super::*;

/// The handle's content, at the level it shows first in these tests.
const BASE: Name = Name { path: 3, index: 2, first: 2 };

fn named(first: u32) -> Name {
    Name { first, ..BASE }
}

/// An in-place handle of a texture of description `key` that shows nothing
/// yet, its levels from [`BASE`]'s on asked for.
fn record(key: [u32; 14]) -> Record {
    let shape = crate::texevents::handle_shape(&key, BASE.first).expect("a layout");
    Record {
        range: Range {
            kind: Kind::InPlace,
            texinfo: 0,
            class: 0,
            desc: key,
            first: BASE.first,
            size: shape.layout().size,
            cpu_read: false,
            shifted: false,
            content: Some(Content { path: BASE.path, index: BASE.index }),
        },
        key,
        shown: None,
        shown_name: None,
        shown_whole: false,
        shown_hashes: None,
        target: BASE.first,
        changes: VecDeque::new(),
        next_change: 0,
        to_show: None,
        cpu_slices: BTreeMap::new(),
        cpu_image: None,
        loaded: None,
    }
}

/// 64x64 RGBA8 in seven levels, `slices` of them, SW_64KB_S.
fn flat(slices: u32) -> Record {
    let r = record([3, 0, 0, 0, 64, 0, 64, 0x7_0000 | slices, 28, 1, 0, 0x109, 0, 0]);
    let shape = crate::texevents::handle_shape(&r.key, 0).expect("a layout");
    assert_eq!((shape.layout().desc.mips, shape.layout().slices), (7, slices));
    r
}

/// 64x64x32 RGBA8 in all its levels, SW_64KB_S.
fn volume() -> Record {
    let r = record([4, 0, 0, 0, 64, 0, 64, 32, 28, 1, 0, 0x109, 0, 0]);
    assert_eq!(levels_of(&r), 7);
    r
}

/// Every piece of `levels` of `slices` slices.
fn pieces(levels: std::ops::Range<u32>, slices: u32) -> Vec<(u32, u32)> {
    levels.flat_map(|level| (0..slices).map(move |slice| (level, slice))).collect()
}

/// A change of `r` to the levels from `new.0` on that brings `new`, issued,
/// its reads landed with the pieces `done`: its texture. (As [`open_change`]
/// opens one the store has no texture for, which asks for a device.)
fn change(r: &mut Record, new: (u32, u32), done: Vec<(u32, u32)>) -> Arc<Hosted> {
    let shape = crate::texevents::handle_shape(&r.key, new.0).expect("a layout");
    let hosted = Hosted::for_test(&shape);
    r.changes.push_back(Change {
        id: r.next_change,
        asked: (new.0 < new.1).then(Instant::now),
        first: new.0,
        new,
        shape: Some(shape),
        hosted: Some(hosted.clone()),
        open: 0,
        issued: true,
        done: done.into_iter().collect(),
        name: r.range.content.map(|_| named(new.0)),
        found: false,
        found_hashes: None,
        hashes: Hashes::new(),
    });
    r.next_change += 1;
    r.target = new.0;
    hosted
}

/// The change [`set_levels`] would open to the levels from `first` on.
fn levels_from(r: &mut Record, first: u32, done: Vec<(u32, u32)>) -> Arc<Hosted> {
    let new = (first, r.target.max(first));
    change(r, new, done)
}

/// One texture shown, as [`exchange`] is told: its first level, the texture
/// and the card copies into it, each with its source.
struct Shown {
    first: u32,
    hosted: Arc<Hosted>,
    copies: Vec<(Arc<Hosted>, Vec<(u32, u32)>)>,
}

/// Completes what is complete: the textures shown for it.
fn advanced(store: &mut Store, r: &mut Record) -> Vec<Shown> {
    let mut shown = Vec::new();
    advance_with(store, HANDLE, r, |_, _, first, _, hosted, ops| {
        let copies = ops
            .into_iter()
            .map(|op| match op {
                Op::Copy { from, into, subresources } => {
                    assert!(Arc::ptr_eq(&into, &hosted), "a copy into the texture shown");
                    (from, subresources)
                }
                _ => panic!("only card copies go with a texture shown"),
            })
            .collect();
        shown.push(Shown { first, hosted, copies });
    });
    shown
}

/// `r` shows its levels from [`BASE`]'s on, all of them: the texture.
fn shows_base(store: &mut Store, r: &mut Record) -> Arc<Hosted> {
    assert!(r.changes.is_empty());
    let levels = levels_of(r);
    let slices = slices_of(r);
    let hosted = change(r, (BASE.first, levels), pieces(BASE.first..levels, slices));
    let shown = advanced(store, r);
    assert_eq!(shown.len(), 1);
    assert!(Arc::ptr_eq(&shown[0].hosted, &hosted) && shown[0].copies.is_empty());
    assert_shows(store, r, &hosted, BASE.first);
    hosted
}

fn slices_of(r: &Record) -> u32 {
    let shape = crate::texevents::handle_shape(&r.key, 0).expect("a layout");
    if shape.layout().desc.dimension == larp_formats::texture::Dimension::Tex3d { 1 } else { shape.layout().slices }
}

/// The handle shows `hosted`, complete, from level `first` on, and is its one
/// user in the store.
fn assert_shows(store: &Store, r: &Record, hosted: &Arc<Hosted>, first: u32) {
    assert!(r.changes.is_empty());
    let (from, _, shown) = r.shown.as_ref().expect("a texture shown");
    assert_eq!(*from, first);
    assert!(Arc::ptr_eq(shown, hosted) && r.shown_whole);
    assert_eq!(r.shown_name, Some(named(first)));
    let kept = &store.by_name[&named(first)];
    assert!(Arc::ptr_eq(&kept.hosted, hosted));
    assert_eq!(kept.users, 1);
}

/// What worked before works as it did: a growth with every piece is shown,
/// its kept levels copied on the card, and the texture before it let go.
#[test]
fn a_growth_that_came_whole_is_shown_with_the_levels_it_keeps_copied() {
    for slices in [1, 2] {
        let mut store = Store::default();
        let mut r = flat(slices);
        let old = shows_base(&mut store, &mut r);
        let new = levels_from(&mut r, 0, pieces(0..2, slices));
        let shown = advanced(&mut store, &mut r);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].first, 0);
        assert!(Arc::ptr_eq(&shown[0].hosted, &new));
        // Levels 2 to 6 of each slice: from the five levels of the old
        // texture into the seven of the new one.
        let copies: Vec<(u32, u32)> =
            (2..7).flat_map(|level| (0..slices).map(move |s| (s * 5 + level - 2, s * 7 + level))).collect();
        assert!(Arc::ptr_eq(&shown[0].copies[0].0, &old));
        assert_eq!(shown[0].copies[0].1, copies);
        assert_shows(&store, &r, &new, 0);
        assert!(!store.by_name.contains_key(&BASE), "no one shows the old one (never made here: not kept)");
        // A drop brings nothing and copies what it keeps.
        let coarse = levels_from(&mut r, 3, Vec::new());
        let shown = advanced(&mut store, &mut r);
        assert_eq!(shown.len(), 1);
        assert!(Arc::ptr_eq(&shown[0].copies[0].0, &new));
        assert_shows(&store, &r, &coarse, 3);
    }
}

/// One slice of an array did not land: the complete texture stays, with its
/// place in the store, and so it does for the growth after that, which would
/// keep the level that never came. A drop to what is shown changes nothing,
/// and the same growth with every piece is then shown.
#[test]
fn a_growth_that_lacks_a_slice_leaves_the_complete_texture() {
    let mut store = Store::default();
    let mut r = flat(2);
    let old = shows_base(&mut store, &mut r);
    levels_from(&mut r, 1, vec![(1, 0)]);
    assert!(advanced(&mut store, &mut r).is_empty());
    assert_shows(&store, &r, &old, BASE.first);
    assert_eq!(store.by_name.len(), 1, "the incomplete one is under no name");

    levels_from(&mut r, 0, pieces(0..1, 2));
    assert!(advanced(&mut store, &mut r).is_empty(), "level 1 is nowhere");
    assert_shows(&store, &r, &old, BASE.first);

    levels_from(&mut r, BASE.first, Vec::new());
    assert!(advanced(&mut store, &mut r).is_empty(), "shown already");
    assert_shows(&store, &r, &old, BASE.first);

    let new = levels_from(&mut r, 1, pieces(1..2, 2));
    let shown = advanced(&mut store, &mut r);
    assert_eq!(shown.len(), 1);
    assert!(Arc::ptr_eq(&shown[0].copies[0].0, &old));
    assert_shows(&store, &r, &new, 1);
}

/// No read of the change landed: its texture holds nothing, and is not shown
/// even where the handle shows no other.
#[test]
fn a_change_that_brought_nothing_is_not_shown() {
    let mut store = Store::default();
    let mut r = flat(1);
    let levels = levels_of(&r);
    change(&mut r, (BASE.first, levels), Vec::new());
    assert!(advanced(&mut store, &mut r).is_empty());
    assert!(r.changes.is_empty() && r.shown.is_none() && r.shown_name.is_none() && !r.shown_whole);
    assert!(store.by_name.is_empty());

    let mut r = flat(1);
    let old = shows_base(&mut store, &mut r);
    levels_from(&mut r, 1, Vec::new());
    assert!(advanced(&mut store, &mut r).is_empty());
    assert_shows(&store, &r, &old, BASE.first);
}

/// With no complete texture to keep, what came is shown, as before: a first
/// texture that lacks a level, and a growth of that one.
#[test]
fn a_first_texture_that_lacks_a_piece_is_shown_under_no_name() {
    let mut store = Store::default();
    let mut r = flat(1);
    let levels = levels_of(&r);
    let part = change(&mut r, (BASE.first, levels), pieces(BASE.first..levels - 1, 1));
    assert_eq!(advanced(&mut store, &mut r).len(), 1);
    assert!(Arc::ptr_eq(&r.shown.as_ref().expect("shown").2, &part));
    assert!(!r.shown_whole && r.shown_name.is_none());
    let more = levels_from(&mut r, 1, pieces(1..2, 1));
    let shown = advanced(&mut store, &mut r);
    assert_eq!(shown.len(), 1);
    assert!(Arc::ptr_eq(&shown[0].copies[0].0, &part));
    assert!(Arc::ptr_eq(&r.shown.as_ref().expect("shown").2, &more));
    assert!(!r.shown_whole && r.shown_name.is_none());
    assert!(store.by_name.is_empty(), "an incomplete texture is never another handle's");
}

/// The host had no memory for a change's texture and it is known when the
/// change completes: every piece landed, and the texture shown stays.
#[test]
fn a_texture_the_host_had_no_memory_for_takes_no_ones_place() {
    let mut store = Store::default();
    let mut r = flat(1);
    let levels = levels_of(&r);
    let first = change(&mut r, (BASE.first, levels), pieces(BASE.first..levels, 1));
    first.refuse_for_test();
    assert!(advanced(&mut store, &mut r).is_empty());
    assert!(r.shown.is_none() && store.by_name.is_empty());

    let mut r = flat(1);
    let old = shows_base(&mut store, &mut r);
    let finer = levels_from(&mut r, 1, pieces(1..2, 1));
    finer.refuse_for_test();
    assert!(advanced(&mut store, &mut r).is_empty());
    assert_shows(&store, &r, &old, BASE.first);

    // One found in the store: the change's hold on it goes, the other
    // handle's and the one on the texture shown stay.
    let shape = crate::texevents::handle_shape(&r.key, 1).expect("a layout");
    let others = Hosted::for_test(&shape);
    assert!(store.enter(named(1), r.key, &others, None));
    let (found, _) = store.find(named(1), &r.key, 0).expect("the other handle's");
    assert_eq!(store.by_name[&named(1)].users, 2);
    r.target = BASE.first;
    levels_from(&mut r, 1, Vec::new());
    let c = r.changes.back_mut().expect("the change");
    (c.hosted, c.found) = (Some(found), true);
    others.refuse_for_test();
    assert!(advanced(&mut store, &mut r).is_empty());
    assert_shows(&store, &r, &old, BASE.first);
    assert_eq!(store.by_name[&named(1)].users, 1);
}

/// A volume is detiled from a read of all of it or not at all: a growth read
/// in part brings nothing, and the volume shown stays.
#[test]
fn a_volume_read_in_part_leaves_the_volume_shown() {
    let mut store = Store::default();
    let mut r = volume();
    let detiled = |r: &Record, hosted: &Arc<Hosted>, new: (u32, u32)| {
        let shape = crate::texevents::handle_shape(&r.key, new.0).expect("a layout");
        let d = detile(&shape, hosted, new, 4096, &[0; 4096], false, None, DETILED_BYTES, false);
        assert!(d.misplaced && d.upload.is_none());
        d.done
    };
    // The first texture of a handle: nothing to show.
    let levels = levels_of(&r);
    let first = change(&mut r, (BASE.first, levels), Vec::new());
    let done = detiled(&r, &first, (BASE.first, levels));
    assert!(done.is_empty());
    r.changes[0].done.extend(done);
    assert!(advanced(&mut store, &mut r).is_empty());
    assert!(r.shown.is_none() && store.by_name.is_empty());

    let mut r = volume();
    let old = shows_base(&mut store, &mut r);
    let finer = levels_from(&mut r, 1, Vec::new());
    let done = detiled(&r, &finer, (1, 2));
    r.changes[0].done.extend(done);
    assert!(advanced(&mut store, &mut r).is_empty());
    assert_shows(&store, &r, &old, BASE.first);
    assert_eq!(subresource(&r.shown.as_ref().expect("shown").1, &old, 1, 0), None, "level 1 is not in it");
}

/// Changes complete in the order they were opened also where the first of
/// them is refused: the one behind it waits, and is judged by what the
/// handle shows then.
#[test]
fn a_refused_change_lets_the_next_one_be_judged_in_its_turn() {
    for lands in [false, true] {
        let mut store = Store::default();
        let mut r = flat(2);
        let old = shows_base(&mut store, &mut r);
        let one = levels_from(&mut r, 1, vec![(1, 0)]);
        r.changes[0].open = 1;
        let zero = levels_from(&mut r, 0, pieces(0..1, 2));
        assert!(advanced(&mut store, &mut r).is_empty(), "a slice of the first is on its way");
        assert_eq!(r.changes.len(), 2);
        assert!(Arc::ptr_eq(&r.shown.as_ref().expect("shown").2, &old));
        if lands {
            r.changes[0].done.insert((1, 1));
        }
        r.changes[0].open = 0;
        let shown = advanced(&mut store, &mut r);
        if lands {
            assert_eq!(shown.iter().map(|s| s.first).collect::<Vec<_>>(), [1, 0]);
            assert!(Arc::ptr_eq(&shown[0].copies[0].0, &old) && Arc::ptr_eq(&shown[1].copies[0].0, &one));
            assert_shows(&store, &r, &zero, 0);
        } else {
            assert!(shown.is_empty());
            assert_shows(&store, &r, &old, BASE.first);
        }
    }
}

/// The time a change took is the drain's to count once it is shown: of one
/// that waited for reads, not of a drop, and a refused one changes nothing.
#[test]
fn a_change_that_waited_for_reads_is_timed_by_the_drain_that_shows_it() {
    let mut store = Store::default();
    let mut r = flat(1);
    shows_base(&mut store, &mut r);
    let (asked, complete) = r.to_show.expect("the base waited for its reads");
    assert!(asked <= complete);
    levels_from(&mut r, 1, Vec::new());
    assert!(advanced(&mut store, &mut r).is_empty());
    assert_eq!(r.to_show, Some((asked, complete)), "refused: the drain still shows the base");
    r.target = BASE.first;
    levels_from(&mut r, 3, Vec::new());
    assert_eq!(advanced(&mut store, &mut r).len(), 1);
    assert_eq!(r.to_show, None, "a drop waits for no read");
    r.target = 3;
    levels_from(&mut r, 2, pieces(2..3, 1));
    assert_eq!(advanced(&mut store, &mut r).len(), 1);
    assert!(r.to_show.is_some());

    let (_, shape, hosted) = r.shown.clone().expect("level 2 and up");
    let handle = with_mips(|m| insert(m, r));
    let waits = || with_mips(|m| super::record(m, handle).expect("the record").to_show.is_some());
    sent(handle, &Hosted::for_test(&shape));
    assert!(waits(), "a drain of a texture shown before is not this one's");
    sent(handle, &hosted);
    assert!(!waits(), "counted, once");
    with_mips(|m| free(m, handle));
    sent(handle, &hosted);
}

#[test]
fn the_interval_line_says_the_mean_and_the_longest_and_starts_again() {
    let after = SentAfter::new();
    assert_eq!(after.words(), "");
    let at = Instant::now();
    let ms = |n| at + std::time::Duration::from_millis(n);
    after.note(at, ms(30), ms(50));
    after.note(at, ms(140), ms(150));
    assert_eq!(
        after.words(),
        ", 2 changes read and sent to the card 100.0 ms after the title's ask on average (15.0 of it after the last \
         read landed), 150.0 at the longest"
    );
    assert_eq!(after.words(), "");
    // A clock that went back counts as no time.
    after.note(ms(10), ms(10), at);
    assert!(after.words().starts_with(", 1 changes read and sent to the card 0.0 ms"));
}

/// A handle that shows a complete texture from [`BASE`]'s level on, with a
/// growth to every level under way: for what [`landed`] does after the
/// detiling ([`bring`]), on the handles and the queue every thread has.
struct Growing {
    handle: u64,
    id: u64,
    shape: Arc<Shape>,
    old: Arc<Hosted>,
    new: Arc<Hosted>,
}

impl Growing {
    /// The growth waits for `reads` reads.
    fn with(reads: u32) -> Growing {
        let mut r = flat(1);
        // (Under no name: the store is every test's here.)
        r.range.content = None;
        let old = change(&mut r, (BASE.first, 7), pieces(BASE.first..7, 1));
        assert_eq!(advanced(&mut Store::default(), &mut r).len(), 1);
        let new = levels_from(&mut r, 0, Vec::new());
        let c = &mut r.changes[0];
        c.open = reads;
        let (id, shape) = (c.id, c.shape.clone().expect("a layout"));
        Growing { handle: with_mips(|m| insert(m, r)), id, shape, old, new }
    }

    /// A read that brought `level` ends on this thread, with `make` in the
    /// place of the texture's making. (No upload: its memory is a device's.)
    fn read(&self, level: u32, make: impl FnOnce()) {
        let d = Detiled {
            upload: None,
            base: std::ptr::null(),
            done: vec![(level, 0)],
            misplaced: false,
            cpu: Vec::new(),
            hashes: Vec::new(),
        };
        bring(self.handle, self.id, &self.shape, (Kind::InPlace, false), d, make);
    }

    fn shows(&self, hosted: &Arc<Hosted>) -> bool {
        with_mips(|m| {
            let r = super::record(m, self.handle).expect("the record");
            Arc::ptr_eq(&r.shown.as_ref().expect("a texture shown").2, hosted)
        })
    }

    /// Takes what waits for a drain out of the queue: the copies into the
    /// new texture, and the exchanges that show it.
    fn queued(&self) -> [usize; 2] {
        let mut n = [0; 2];
        OPS.lock().unwrap_or_else(|e| e.into_inner()).retain(|op| {
            let what = match op {
                Op::Copy { into, .. } if Arc::ptr_eq(into, &self.new) => 0,
                Op::Shows { handle, hosted } if *handle == self.handle && Arc::ptr_eq(hosted, &self.new) => 1,
                _ => return true,
            };
            n[what] += 1;
            false
        });
        n
    }
}

/// With `layer_mips_off_thread` the worker makes the texture before anything
/// in the queue names it and before its change goes on, and with the
/// handles' lock free: no drain and no thread of the title's waits for it.
#[test]
fn a_worker_makes_the_texture_before_its_change_goes_on_and_under_no_lock() {
    let g = Growing::with(2);
    let mut made = 0;
    g.read(0, || made += 1);
    assert!(g.shows(&g.old));
    g.read(1, || {
        // (Asked from another thread: this one would wait for itself.)
        let (tell, told) = std::sync::mpsc::channel();
        let handle = g.handle;
        std::thread::spawn(move || tell.send(with_mips(|m| super::record(m, handle).is_ok())));
        let free = told.recv_timeout(std::time::Duration::from_secs(60));
        assert_eq!(free, Ok(true), "the handles' lock is free while the texture is made");
        assert!(g.shows(&g.old));
        assert_eq!(g.queued(), [0, 0]);
        made += 1;
    });
    assert_eq!(made, 2);
    assert!(g.shows(&g.new));
    assert_eq!(g.queued(), [1, 1]);
    with_mips(|m| free(m, g.handle));
}

/// The host had no memory for it: known by the time the change completes,
/// which is refused, and the handle shows the complete texture it showed.
#[test]
fn a_worker_that_got_no_texture_leaves_the_one_shown() {
    let g = Growing::with(2);
    g.read(0, || g.new.refuse_for_test());
    g.read(1, || ());
    assert!(g.shows(&g.old));
    assert_eq!(g.queued(), [0, 0]);
    with_mips(|m| free(m, g.handle));
}

/// The title releases the handle while a worker makes its texture: nothing
/// is queued, and nothing of the layer's holds the texture any more.
#[test]
fn a_handle_released_while_its_texture_is_made_takes_it_along() {
    let g = Growing::with(1);
    g.read(0, || with_mips(|m| free(m, g.handle)));
    assert_eq!(g.queued(), [0, 0]);
    assert_eq!(Arc::strong_count(&g.new), 1);
}

/// Two reads of one change end at once on two workers: the last of them
/// shows the texture, once.
#[test]
fn reads_that_end_together_show_the_texture_once() {
    for _ in 0..100 {
        let g = Growing::with(2);
        let both = std::sync::Barrier::new(2);
        std::thread::scope(|s| {
            for level in [0, 1] {
                let (g, both) = (&g, &both);
                s.spawn(move || {
                    g.read(level, || {
                        both.wait();
                    })
                });
            }
        });
        assert!(g.shows(&g.new));
        assert_eq!(g.queued(), [1, 1]);
        with_mips(|m| free(m, g.handle));
    }
}

/// `settings.ini`'s `layer_mips_off_thread`: off until it is asked for, and
/// off again with no value.
#[test]
fn textures_are_made_by_the_workers_only_where_asked_for() {
    let on = || OFF_THREAD.load(Relaxed);
    assert!(!on());
    set_off_thread(Some(true));
    assert!(on());
    set_off_thread(None);
    assert!(!on());
    set_off_thread(Some(true));
    set_off_thread(Some(false));
    assert!(!on());
}
