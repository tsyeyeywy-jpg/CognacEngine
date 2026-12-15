//! The decoder in use against the two references ([`reference`]): VODKA's
//! corrected one, which follows the console's decoder and takes every stream,
//! and the one Cognac had before, which refuses some good streams and counts
//! where it takes one. Each test says which of them it asks.
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! `crates/larp-formats/src/bcpack/{parity,tests}.rs`, by Sergey Aksenov, with
//! streams by wish131400 (larpcity/larp#1855) and from Darner (GPL-3.0-or-later,
//! TrustNo1), whose output the console's own decoder gave.

use fast_bcpack::encode::{self, Fragment, Rng};

use super::reference::{self, Schedule};
use super::*;

const MODES: [(u8, Mode); 6] =
    [(1, Mode::Bc1), (3, Mode::Bc3), (4, Mode::Bc4), (5, Mode::Bc5), (6, Mode::Bc6h), (7, Mode::Bc7)];

struct Pair {
    fast: Tables,
    reference: reference::Tables,
}

impl Pair {
    fn new(old_bc7: bool) -> Pair {
        Pair {
            fast: Tables::parse_with(BUILTIN, old_bc7).unwrap(),
            reference: reference::Tables::parse_with(BUILTIN, old_bc7).unwrap(),
        }
    }

    /// A stream through the decoder in use and the corrected reference: the same
    /// answer, and the same output after an error too. The decoder in use does it
    /// twice, between bytes it must not change, at an odd address, and with its
    /// input and output each at the edge of the memory there is. Whether it is a
    /// good stream.
    fn check(&self, bc: u8, src: &[u8], len: usize) -> bool {
        let mut expected = vec![0xa5; len + 2];
        let mut actual = expected.clone();
        let want = reference::decode(bc, src, &mut expected[1..=len], &self.reference, Schedule::Corrected);
        let got = decode(bc, src, &mut actual[1..=len], &self.fast);
        let same = |got: &Result<(), Error>, actual: &[u8], expected: &[u8]| {
            assert_eq!(got.is_ok(), want.is_ok(), "BC{bc}, {} -> {len} bytes: {got:?} and {want:?}", src.len());
            if let Some(at) = actual.iter().zip(expected).position(|(a, b)| a != b) {
                panic!("BC{bc}, {} -> {len} bytes, {got:?}: byte {at} is {} and {}", src.len(), actual[at], expected[at]);
            }
        };
        same(&got, &actual, &expected);
        #[cfg(windows)]
        {
            let (mut input, mut actual) = (Edge::new(src.len()), Edge::new(len));
            input.bytes().copy_from_slice(src);
            actual.bytes().fill(0xa5);
            same(&decode(bc, input.bytes(), actual.bytes(), &self.fast), actual.bytes(), &expected[1..=len]);
        }
        got.is_ok()
    }

    /// The same stream through the decoder Cognac had before, which must give
    /// the same blocks if it takes it. Whether it did.
    fn check_before(&self, bc: u8, src: &[u8], len: usize) -> bool {
        let mut expected = vec![0; len];
        let mut actual = vec![0; len];
        if reference::decode(bc, src, &mut expected, &self.reference, Schedule::Before).is_err() {
            return false;
        }
        assert_eq!(decode(bc, src, &mut actual, &self.fast).map_err(|e| e.to_string()), Ok(()));
        assert!(actual == expected, "BC{bc}, {} -> {len} bytes", src.len());
        true
    }
}

/// Memory that ends where a page begins that nobody may touch: a step too far,
/// to read or to write, ends the test run there and then.
#[cfg(windows)]
struct Edge {
    base: *mut u8,
    start: usize,
    len: usize,
}

#[cfg(windows)]
unsafe extern "system" {
    fn VirtualAlloc(at: *mut u8, size: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualProtect(at: *mut u8, size: usize, protect: u32, before: *mut u32) -> i32;
    fn VirtualFree(at: *mut u8, size: usize, kind: u32) -> i32;
}

#[cfg(windows)]
impl Edge {
    fn new(len: usize) -> Edge {
        const PAGE: usize = 4096;
        const COMMIT_AND_RESERVE: u32 = 0x3000;
        const READ_WRITE: u32 = 4;
        const NO_ACCESS: u32 = 1;
        let room = len.next_multiple_of(PAGE);
        // SAFETY: new memory of our own, whose last page is then closed.
        unsafe {
            let base = VirtualAlloc(std::ptr::null_mut(), room + PAGE, COMMIT_AND_RESERVE, READ_WRITE);
            assert!(!base.is_null());
            assert_ne!(VirtualProtect(base.add(room), PAGE, NO_ACCESS, &mut 0), 0);
            Edge { base, start: room - len, len }
        }
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the open part's last `len` bytes, zero at first.
        unsafe { std::slice::from_raw_parts_mut(self.base.add(self.start), self.len) }
    }
}

#[cfg(windows)]
impl Drop for Edge {
    fn drop(&mut self) {
        const RELEASE: u32 = 0x8000;
        // SAFETY: what `new` got, whole.
        unsafe { VirtualFree(self.base, 0, RELEASE) };
    }
}

/// Every format at sizes around the ends of the history and of a vector, with
/// fragments short and long, as it is, one byte short and with more behind it:
/// against the corrected reference, and against the one before where it takes the
/// stream.
#[test]
fn every_format_and_size() {
    for old_bc7 in [false, true] {
        let pair = Pair::new(old_bc7);
        for (bc, mode) in MODES {
            if old_bc7 && bc != 7 {
                continue;
            }
            let (mut streams, mut before) = (0, 0);
            for blocks in (1..=33).chain([63, 64, 65, 127, 128, 129, 254, 255, 256, 257, 511, 512, 513, 4096]) {
                let len = blocks * mode.block_bytes();
                let fragment = [1, 7, 64, 1024][blocks % 4];
                let (mut src, _) = encode::synthetic(mode, blocks as u64 * 17, blocks, fragment, &pair.fast.0);
                assert!(pair.check(bc, &src, len));
                streams += 1;
                before += u32::from(pair.check_before(bc, &src, len));
                assert!(!pair.check(bc, &src[..src.len() - 1], len));
                src.extend([0xff, 0, 0x10, 1, 0, 0xff, 0]);
                assert!(pair.check(bc, &src, len));
            }
            assert!(before * 4 > streams, "BC{bc}: the decoder before took {before} of {streams}");
        }
    }
}

/// A fragment as the encoder makes it, with up to `keep` of the zero bytes it
/// leaves out behind it.
fn fragment_with_zeros(bits: u8, fragment: &Fragment, keep: usize) -> Vec<u8> {
    let made = encode::encode_fragment(bits, fragment).unwrap();
    let mut payload = made[if made[0] & 0x20 != 0 { 3 } else { 2 }..].to_vec();
    let group = encode::header_model(bits, fragment.z).unwrap();
    let (frequency, _) = rans::model(group, fragment.q).forward(*fragment.symbols.last().unwrap());
    let left_out = match frequency {
        0..=1 => 2,
        2..=256 => 1,
        _ => 0,
    };
    payload.resize(payload.len() + keep.min(left_out), 0);
    let mut out = match payload.len() {
        n @ 1..=256 => vec![made[0] & !0x20, (n - 1) as u8],
        n => vec![made[0] | 0x20, (n - 257) as u8, ((n - 257) >> 8) as u8],
    };
    out.extend(payload);
    out
}

/// A stream whose fragments keep none, one or two of their zeros by chance.
/// The encoder of `fast-bcpack` leaves out all it may, but a stream need not.
fn synthetic_with_zeros(mode: Mode, seed: u64, blocks: usize, most: usize, tables: &fast_bcpack::Tables) -> Vec<u8> {
    let mut rng = Rng(seed << 8 | 1);
    let widths = mode.alphabet_bits();
    let target = blocks * mode.symbols_per_block();
    // The control codes of a good stream, the lane's symbols in pairs.
    let (_, good) = encode::synthetic(mode, seed, blocks, most, tables);
    let mut lanes = Vec::new();
    for (lane, &bits) in widths.iter().enumerate() {
        let (mut bytes, mut done) = (Vec::new(), 0);
        while done < target {
            let n = (target - done).min(1 + rng.below(most as u64) as usize);
            let fragment = if lane == 15 {
                Fragment { symbols: good[15][done..done + n].to_vec(), q: 7, z: 0 }
            } else {
                let z = if rng.below(4) == 0 { rng.below(u64::from(bits) + 1).min(3) as u8 } else { 0 };
                let (group, q) = (encode::header_model(bits, z).unwrap(), rng.below(16) as u8);
                let symbols = (0..n).map(|_| encode::sample_symbol(&mut rng, group, q)).collect();
                Fragment { symbols, q, z }
            };
            bytes.extend(fragment_with_zeros(bits, &fragment, rng.below(3) as usize));
            done += n;
        }
        lanes.push(bytes);
    }
    encode::interleave(widths, target, &lanes).unwrap()
}

/// Against the corrected reference alone: the decoder before gets the lanes of
/// such a stream mixed up and may give other blocks without an error.
#[test]
fn fragments_that_keep_their_zeros() {
    let pair = Pair::new(false);
    for (bc, mode) in MODES {
        for blocks in (1..=24).chain([64, 255, 256, 257, 1000]) {
            for (seed, most) in [(1, 1), (2, 5), (3, 33), (4, 400)] {
                let src = synthetic_with_zeros(mode, seed * 1000 + blocks as u64, blocks, most, &pair.fast.0);
                let len = blocks * mode.block_bytes();
                assert!(pair.check(bc, &src, len), "BC{bc}, {blocks} blocks, fragments up to {most}");
                assert!(!pair.check(bc, &src[..src.len() - 1], len));
            }
        }
    }
}

/// Every cut and every wrong bit of small streams, some of larger ones, and
/// noise: against the corrected reference, whose answer and output the decoder
/// in use must have. Here it must not fail in any other way either.
#[test]
fn damaged_streams() {
    let pair = Pair::new(false);
    let mut rng = Rng(0xcafe_1855_f00d_0470);
    for (bc, mode) in MODES {
        let len = mode.block_bytes() * 3;
        let (mut src, _) = encode::synthetic(mode, rng.next_u64(), 3, 17, &pair.fast.0);
        for i in 0..src.len() {
            assert!(!pair.check(bc, &src[..i], len));
            for bit in 0..8 {
                src[i] ^= 1 << bit;
                pair.check(bc, &src, len);
                src[i] ^= 1 << bit;
            }
        }
        for blocks in [40, 300, 900] {
            let len = mode.block_bytes() * blocks;
            let (good, _) = encode::synthetic(mode, rng.next_u64(), blocks, 200, &pair.fast.0);
            for _ in 0..60 {
                let mut src = good.clone();
                for _ in 0..1 + rng.below(4) {
                    let at = rng.below(src.len() as u64) as usize;
                    src[at] = rng.next_u64() as u8;
                }
                src.truncate(src.len() - (rng.below(3) * rng.below(50)) as usize);
                pair.check(bc, &src, len);
            }
        }
        for n in 0..512 {
            let noise: Vec<_> = (0..n).map(|_| rng.next_u64() as u8).collect();
            pair.check(bc, &noise, mode.block_bytes() * (1 + n % 19));
        }
    }
}

/// Every control code of BC6H and BC7, those with bits that mean nothing and
/// those that stand for nothing too, between good ones: against the corrected
/// reference. After an unknown code the blocks before it are in the output.
#[test]
fn every_control_code() {
    let pair = Pair::new(false);
    for (bc, mode) in [(6, Mode::Bc6h), (7, Mode::Bc7)] {
        let known = |code: usize| {
            if bc == 6 { code & 31 < 14 } else { pair.fast.0.bc7.control[code & 511].is_some() }
        };
        let good = (0..).find(|&code| known(code)).unwrap() as u16;
        let mut lanes = vec![vec![Fragment { symbols: vec![0; 6], q: 7, z: 0 }]; 16];
        for code in 0..1024u16 {
            lanes[15][0].symbols = [good, code, good].iter().flat_map(|c| [c & 31, c >> 5]).collect();
            let src = encode::encode_lanes(mode.alphabet_bits(), &lanes).unwrap();
            assert_eq!(pair.check(bc, &src, 48), known(code.into()), "BC{bc}, code {code}");
        }
    }
}

/// Outputs that are no whole number of blocks, no output, no input and formats
/// there are not: refused, as by the corrected reference.
#[test]
fn requests_that_make_no_sense() {
    let pair = Pair::new(false);
    for bc in 0..=u8::MAX {
        for len in 0..=33 {
            assert!(!pair.check(bc, &[], len));
            assert!(!pair.check(bc, &[0; 128], len));
        }
    }
}

/// More blocks than a thread keeps room for, then a few: against the corrected
/// reference.
#[test]
fn a_large_request_and_a_small_one_after_it() {
    let pair = Pair::new(false);
    for blocks in [262_145, 7] {
        let (src, _) = encode::synthetic(Mode::Bc7, 0xbca7, blocks, 1024, &pair.fast.0);
        assert!(pair.check(7, &src, blocks * 16));
    }
}

/// Streams with the output the console's own decoder gives for them: against
/// that output and the corrected reference, cut anywhere and with more behind,
/// and against the decoder before, which takes all but the single blocks of BC1
/// and BC4.
#[test]
fn streams_the_console_has_decoded() {
    let pair = Pair::new(false);
    for case in GDK_CASES {
        let mut packed = unhex(case.packed);
        let mut out = vec![0; case.size];
        decode(case.bc, &packed, &mut out, &pair.fast).expect(case.name);
        assert_eq!(fnv(START, &out), case.hash, "{}", case.name);
        assert!(pair.check(case.bc, &packed, case.size));
        assert!(pair.check_before(case.bc, &packed, case.size), "{}", case.name);
        for cut in 0..packed.len() {
            assert!(!pair.check(case.bc, &packed[..cut], case.size), "{} at {cut}", case.name);
        }
        packed.extend([0, 1, 0xff, 0x10]);
        assert!(pair.check(case.bc, &packed, case.size));
    }
    for (bc, packed, expected) in SINGLE_BLOCKS {
        let packed = unhex(packed);
        let mut out = [0; 8];
        decode(bc, &packed, &mut out, &pair.fast).unwrap();
        assert_eq!(out, expected, "BC{bc}");
        for cut in 0..packed.len() {
            assert!(!pair.check(bc, &packed[..cut], 8));
        }
        assert!(pair.check(bc, &[&packed[..], &[0xff; 12]].concat(), 8));
        assert!(!pair.check_before(bc, &packed, 8), "the decoder before refuses it");
    }
}

/// Hand-made BC1 streams whose lanes end at different times; VODKA checked the
/// order of their bytes against the clocked model of the lanes in `fast-bcpack`.
/// Against the blocks they stand for and the corrected reference. The decoder
/// before gives none of them.
#[test]
fn lanes_that_do_not_end_together() {
    const BLOCK: [u8; 8] = [0x99, 0xce, 0x95, 0xad, 0x89, 0x11, 0xd9, 0x3f];
    let pair = Pair::new(false);
    // A run of (byte, how many lanes take it in turn).
    let stream = |runs: &[(u8, usize)]| -> Vec<u8> {
        runs.iter().flat_map(|&(byte, lanes)| std::iter::repeat_n(byte, lanes)).collect()
    };
    let gives = |src: &[u8], expected: &[u8]| {
        assert!(pair.check(1, src, expected.len()));
        let mut out = vec![0; expected.len()];
        decode(1, src, &mut out, &pair.fast).unwrap();
        assert_eq!(out, expected);
        let before = reference::decode(1, src, &mut out, &pair.reference, Schedule::Before);
        assert!(before.is_err() || out != expected, "the decoder before gives it as well");
    };
    // The first eight lanes' fragments declare up to two zeros behind what
    // their symbol needs, and have them.
    let declared = |zeros: u8, there: usize| {
        let mut runs = [0x1f, 3 + zeros, 1, 0, 0xff, 0xfe].map(|b| (b, 8)).to_vec();
        runs.push((0, 8 * there));
        runs.extend([0x1f, 3, 1, 0, 0xff, 0xfe].map(|b| (b, 4)));
        stream(&runs)
    };
    for zeros in 0..=2 {
        gives(&declared(zeros, zeros.into()), &BLOCK);
    }
    // Fewer there than declared, three, and one that is none.
    let mut wrong = declared(1, 1);
    wrong[48] = 1;
    for src in [declared(2, 1), declared(3, 3), wrong] {
        assert!(!pair.check(1, &src, 8));
    }
    // The first eight lanes' symbol comes in two fragments, and the other four
    // lanes' headers stand between them.
    let payload = [1, 0, 0xff, 0xfe];
    for cut in 1..=3 {
        let mut runs = vec![(0x0f, 8), (cut - 1, 8)];
        runs.extend(payload[..usize::from(cut)].iter().map(|&b| (b, 8)));
        runs.extend([(0x1f, 4), (0x1f, 8), (3 - cut, 8)]);
        runs.extend(payload[usize::from(cut)..].iter().map(|&b| (b, 8)));
        runs.extend([3, 1, 0, 0xff, 0xfe].map(|b| (b, 4)));
        gives(&stream(&runs), &BLOCK);
    }
    // Two blocks, with one of two zeros kept between them.
    let mut runs = [0x1f, 4, 1, 0, 0xff, 0xfe, 0].map(|b| (b, 8)).to_vec();
    runs.push((0x1f, 4));
    runs.extend([0x1f, 3, 1, 0, 0xff, 0xfe].map(|b| (b, 8)));
    runs.extend([3, 1, 0, 0xff, 0xfe, 0x1f, 3, 1, 0, 0xff, 0xfe].map(|b| (b, 4)));
    let two = [BLOCK, [0x9b, 0xf7, 0x77, 0xd6, 0x8d, 0x51, 0x89, 0x7f]].concat();
    gives(&stream(&runs), &two);
}

const START: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a of `bytes`, going on from `hash`.
fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// The names of the output and the output itself, pinned together: what the
/// decoder writes for fixed streams of every format, with BC6H modes and BC7
/// control codes drawn from all there are, references to the dictionaries and
/// to earlier blocks, and fragments of one symbol up to a thousand.
///
/// The seeds are of streams that the decoder before 15 December 2026 took as
/// well: these are the bytes it wrote, the ones players have stored.
///
/// If the names changed and `written` did not, put them back: the blocks
/// players have stored are still good. If `written` changed and `packed` (the
/// streams themselves) did not, the decoder writes other bytes than the
/// stored ones. That is a mistake, or, if it was meant, [`DECODED_BY`] needs
/// a new value in the same commit and the old ones go. If `packed` changed,
/// only the test's streams are others: check the new ones with the decoder as
/// it was, and pin them here.
#[test]
fn the_name_stands_for_what_the_decoder_writes() {
    let text = |name: &[u8; 32]| name.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(
        [false, true].map(|old_bc7| decoded_by(old_bc7).each_ref().map(text)),
        [
            [
                "47eae02f9fde4006659b42a569d97cbac76653b565780fc47f7120c885532bd4",
                "913d4d43c67dbb2f2f571ee9a1410152cccdbc719021a02a92637f1b0de8fa62",
            ],
            [
                "32a898788668aae14a50a3b9526fa7f8540f16273db6a0bddd5ce06295c2563c",
                "11806b0dfac062dae670a49c59b9b0fe3b25e7fbbe4794d8d951d910a9fe0234",
            ],
        ]
    );
    assert_eq!(decoded_by(false)[0], DECODED_BY);
    // Blocks, and the most symbols in a fragment.
    const SIZES: [(usize, usize); 4] = [(64, 17), (257, 1024), (1000, 5), (4096, 300)];
    let maker = fast_bcpack::Tables::parse(BUILTIN).unwrap();
    let found = [
        (1, Mode::Bc1, false, [1, 1, 1, 1]),
        (3, Mode::Bc3, false, [3, 1, 1, 1]),
        (4, Mode::Bc4, false, [1, 1, 1, 1]),
        (5, Mode::Bc5, false, [3, 1, 1, 1]),
        (6, Mode::Bc6h, false, [3, 1, 5, 1]),
        (7, Mode::Bc7, false, [3, 1, 5, 1]),
        (7, Mode::Bc7, true, [3, 1, 5, 1]),
    ]
    .map(|(bc, mode, old_bc7, seeds)| {
        let tables = Tables::parse_with(BUILTIN, old_bc7).unwrap();
        let (mut packed, mut written) = (START, START);
        for (seed, (blocks, fragment)) in seeds.into_iter().zip(SIZES) {
            let (stream, _) = encode::synthetic(mode, seed, blocks, fragment, &maker);
            let mut out = vec![0; blocks * mode.block_bytes()];
            let done = decode(bc, &stream, &mut out, &tables);
            assert_eq!(done, Ok(()), "BC{bc}, {blocks} blocks");
            packed = fnv(packed, &stream);
            written = fnv(written, &out);
        }
        let reading = if old_bc7 { " read the old way" } else { "" };
        format!("BC{bc}{reading}: packed {packed:016x}, written {written:016x}")
    });
    assert_eq!(
        found,
        [
            "BC1: packed d311a3229835c37b, written 169af2438bec8536",
            "BC3: packed f150f81affe778b2, written e0e79332f2012ca8",
            "BC4: packed 6cf3ed8f1d794542, written aa3c9aafe7e764c2",
            "BC5: packed 343231fdfb0bd09a, written d98d572a6249c60c",
            "BC6: packed 47ef96c14c9a9454, written 9a98aaca32dbeda8",
            "BC7: packed 8defa71ce2357d8d, written 0e2d5e5097e33e6e",
            "BC7 read the old way: packed 8defa71ce2357d8d, written 9f1b3f0bb1402d28",
        ]
    );
}

/// Both decoders on the same streams, in turn, so that what else the PC does
/// falls on both.
/// `cargo test --release -p larp-formats -- --ignored --nocapture benchmark`
#[test]
#[ignore = "benchmark"]
fn benchmark_against_the_decoder_before() {
    use std::time::{Duration, Instant};
    const TIMES: usize = 15;
    let pair = Pair::new(false);
    eprintln!("{TIMES} times each, in turn; MB/s of blocks at the median time (fastest)");
    for (bc, mode) in MODES {
        for blocks in [1024, 65_536] {
            let len = blocks * mode.block_bytes();
            // One that the decoder before takes as well.
            let src = (1..)
                .map(|seed| encode::synthetic(mode, seed, blocks, 2000, &pair.fast.0).0)
                .find(|src| pair.check_before(bc, src, len))
                .unwrap();
            let mut out = vec![0; len];
            let mut took: [Vec<Duration>; 2] = Default::default();
            for _ in 0..TIMES {
                let start = Instant::now();
                reference::decode(bc, &src, &mut out, &pair.reference, Schedule::Before).unwrap();
                took[0].push(start.elapsed());
                let start = Instant::now();
                decode(bc, &src, &mut out, &pair.fast).unwrap();
                took[1].push(start.elapsed());
            }
            let rate = |d: Duration| len as f64 / 1e6 / d.as_secs_f64();
            let [before, now] = took.map(|mut t| {
                t.sort();
                (rate(t[TIMES / 2]), rate(t[0]))
            });
            eprintln!(
                "BC{bc}, {blocks} blocks of {} bytes packed: before {:.0} ({:.0}), now {:.0} ({:.0}), {:.1} times",
                src.len(), before.0, before.1, now.0, now.1, now.0 / before.0
            );
        }
    }
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// Single blocks and what the console's decoder makes of them, by wish131400
/// (larpcity/larp#1855).
const SINGLE_BLOCKS: [(u8, &str, [u8; 8]); 2] = [
    (
        1,
        concat!(
            "101010101010101003030303030303030101204020204020010104100404100400000000000000000202051105051105",
            "101010100303030301010101010101010000000002020202",
        ),
        [0, 0, 0, 0, 0xaa, 0xaa, 0xaa, 0xaa],
    ),
    (
        4,
        concat!(
            "101010101010101003030303030303030101010140404040010101011010101000000000000000000202020211111111",
            "101010100303030340404040101010100000000011111111",
        ),
        [0x80, 0x80, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24],
    ),
];

struct Case {
    bc: u8,
    name: &'static str,
    size: usize,
    hash: u64,
    packed: &'static str,
}

/// Made streams of Darner's tests (`docs/bcpack.md` there), each with the length
/// and the FNV-1a of what the console's `BCPackDecompress` gives for it.
const GDK_CASES: &[Case] = &[
    Case {
        bc: 3,
        name: "bc3-ep1-ix92",
        size: 16,
        hash: 0x6959c6af874abaa5,
        packed: concat!(
            "101010101010101004040404040404040101011010101004000002080808080170e0000000000000",
            "c0200309090909020000021111111105101010100404040410040101080102020000000009020303",
            "11050202",
        ),
    },
    Case {
        bc: 3,
        name: "bc3-gdk-roundtrip-4",
        size: 4112,
        hash: 0x6de54e5a044a2261,
        packed: concat!(
            "dbdbdedddddddddc0303030303030303010101010101010104044810101010080c0ceb8d8d8d8d26",
            "2626a2e2e2e2e2aedddcdede0303030301010101100848488d26ebebe2aea2a2",
        ),
    },
    Case {
        bc: 3,
        name: "bc3-request",
        size: 1024,
        hash: 0x5de0ab2efdefac25,
        packed: concat!(
            "1f1f1f1f1f1f1f1f03830303030303030101010101010101083fa622222222101dff2e0a0a0a0a7c",
            "20f180c0c0c0c060131f1f1f1fe203030303010101012210a6a60a7c2e2ec060808013d213c213b2",
            "13a2139213821372136213521342133213221312130212f212e212d212c212b212a2129212821272",
            "126212521242123212221212120211f211e211d211c211b211a21192118211721162115211421132",
            "11221112110210f210e210d210c210b210a210921082107210621052104210321022101210021001",
        ),
    },
    Case {
        bc: 5,
        name: "bc5-ep1-ix92",
        size: 16,
        hash: 0x6d9df9ccaf4ea152,
        packed: concat!(
            "101010101010101004040404040404040101010110101010000002020808080870e0000000000000",
            "c0200303090909090000020211111111101010100404040410101010080808080000000009090909",
            "11111111",
        ),
    },
    Case {
        bc: 5,
        name: "bc5-gdk-roundtrip-1",
        size: 1024,
        hash: 0x8dd45b4f75066d25,
        packed: concat!(
            "90dbdededddddddd03030303030303030401010101010101000110100404040480007c7c06060606",
            "00826060a0a0a0a0ddddddddd003030303120101010180040404042d0606060601a0a0a0a0cfa1a1",
            "a1a1a1a1a1a1a1a1a1a01ff31e",
        ),
    },
    Case {
        bc: 5,
        name: "bc5-request",
        size: 1024,
        hash: 0x2d402e6ba5d6aea5,
        packed: concat!(
            "1f1f1f1f1f1f1f1f03830303030303030101010101010101083fa6a6222222221dff2e2e0a0a0a0a",
            "20f18080c0c0c0c0131f1f1f1fe20303030301010101222222220a0a0a0ac0c0c0c013d213c213b2",
            "13a2139213821372136213521342133213221312130212f212e212d212c212b212a2129212821272",
            "126212521242123212221212120211f211e211d211c211b211a21192118211721162115211421132",
            "11221112110210f210e210d210c210b210a210921082107210621052104210321022101210021001",
        ),
    },
    Case {
        bc: 6,
        name: "bc6-ep1-ix92",
        size: 16,
        hash: 0x0ea79b2452348c89,
        packed: concat!(
            "101010101010101004040404040404040101010101040404000002020201010170e0000000000000",
            "c0200303030202020000020202050505101010101010101004040404040404041010100101010104",
            "0808080202020201000000000000000009090903030303021111110202020205",
        ),
    },
    Case {
        bc: 6,
        name: "bc6-gdk-roundtrip-0",
        size: 512,
        hash: 0x5f48fa889a752ea5,
        packed: concat!(
            "1c11dedededcdcdc060303030303030344fe010101010101232e080808010101ffdb1d1d1d000000",
            "f835404040444444ffdddddddede9fdeec030303030305030101010101010111020202080810082a",
            "0101011d1dff1d165050504040ea40bb39187fb297276fd00a402c84237eaa2098847e5e8afad82f",
            "7e0c355329f27a82e4d89df1ba68702b5da49f5025d596e92060acc67e6c6f231a",
        ),
    },
    Case {
        bc: 6,
        name: "bc6-request",
        size: 1024,
        hash: 0x1f1924f92f74a325,
        packed: concat!(
            "1f1f1f1f1f1f1f1f03830303030303030101010101010101083fa6a6a61010101dff2e2e2e7c7c7c",
            "20f1808080606060131f1f1f1f1f1f1fe203030303030303010101010101011f222222a6a6a6a603",
            "0a0a0a2e2e2e2e01c0c0c080808080107c6013d213c213b213a21392138213721362135213421332",
            "13221312130212f212e212d212c212b212a2129212821272126212521242123212221212120211f2",
            "11e211d211c211b211a2119211821172116211521142113211221112110210f210e210d210c210b2",
            "10a210921082107210621052104210321022101210021001",
        ),
    },
    Case {
        bc: 6,
        name: "bc6-mode1-partition1",
        size: 16,
        hash: 0xdb8765aac1b58ce8,
        packed: concat!(
            "101010101010101004040404040404040101010101040404000002020201010102e0000000000000",
            "01200303030202020200020202050505101010101010101004040404040404041010100101010104",
            "0808080202020200000000000000000409090903030303091111110202020200",
        ),
    },
    Case {
        bc: 6,
        name: "bc6-mode11-partition0",
        size: 16,
        hash: 0x7f13062333c576ce,
        packed: concat!(
            "1010101010101010040404040404040401010101010404040000020202010101c050000000000000",
            "50100303030202020000020202050505101010101010101004040404040404041010100101010104",
            "0808080202020200000000000000005409090903030303001111110202020205",
        ),
    },
    Case {
        bc: 7,
        name: "bc7-ep1-ix92",
        size: 16,
        hash: 0x294124880dfc9244,
        packed: concat!(
            "101010101010101004040404040404040101010101010140000002020202024070e0000000000000",
            "c0200303030303410000020202020241101010101010101004040404040404044004100101010104",
            "4001080202020201000000000000000041020903030303024105110202020205",
        ),
    },
    Case {
        bc: 7,
        name: "bc7-gdk-roundtrip-0",
        size: 512,
        hash: 0xf645543ef6cbd325,
        packed: concat!(
            "1c10dededededede060303030303030301100101010101010c00080808080804ffc01d1d1d1d1d06",
            "f900404040404080fcdedcdddededede50d00303030303030a010101010101038004010208080801",
            "590600011d1d1d08848044504040401d23405023010077a7a7277ea7a7a7a77ea7a7a7a77ea7a7a7",
            "a77aa7a7a7a7baa7a7a7a79fa7a7a7a720a7a7a7a7a0a000",
        ),
    },
    Case {
        bc: 7,
        name: "bc7-request",
        size: 1024,
        hash: 0x774fba5eb1b54b25,
        packed: concat!(
            "1e1e1e1e1e1e1e1e03830a0a0a0a0a040101101010101070083f67676767671e1dff222222222248",
            "20f10e0e0e0e0ea2130202020202051ee2041e1e1e1e1e1e7003030a0a0a0a1e1e01021010101003",
            "4810256767676701a27c0322222222100560840e0e0e0e7c020202026013d213c213b213a2e3e3e3",
            "e3e3e3e313e3e3921382137213621352134213321322134d4d4d4d4d4d4d4d124d130212f212e212",
            "d212c212b212a2129229292929292929122929821272126212521242123212221212121f1f1f1f1f",
            "1f1f1f021f11f211e211d211c211b211a211921182a4a4a4a4a4a4a411a4a4721162115211421132",
            "112211121102109d9d9d9d9d9d9d9df29d10e210d210c210b210a210921082107210621052104210",
            "321022101210021001",
        ),
    },
    Case {
        bc: 7,
        name: "bc7-control100",
        size: 16,
        hash: 0x4d52b523c970c4f6,
        packed: concat!(
            "1010101010101010040404040404040401010101010101400000020202020240e070000000000000",
            "40900303030303410000020202020241101010101010101004040404040404044004100101010104",
            "4001080202020200000000000000002041020903030303184105110202020200",
        ),
    },
];
