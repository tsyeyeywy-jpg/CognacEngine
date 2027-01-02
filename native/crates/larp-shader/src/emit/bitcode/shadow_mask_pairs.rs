//! The checkerboard shadow masks: a better value for the pixel of a pair that no ray was sent for.
//!
//! `CS_GenerateShadowMasks_Checkerboard*` traces one of two neighbours and writes both. The title gives the other one a copy out of its quad, and sorts
//! the two into left and right, but then writes the left one where the ray went: in every other row they change places. Soft edges on skin and cloth
//! are a pattern of dots then. Here the untraced pixel gets the mean of the traced ones beside it that lie on the same surface, and each value goes
//! where it belongs.
//!
//! A group is four columns by eight rows of traced pixels in one wave of 32 lanes, so the neighbours are lanes of the same wave. "The same surface" is
//! by one over the depth, which is even across a flat surface however it leans: the middle of two neighbours has to be there (1 %), and neither is far
//! from it (10 %). Where no neighbour is of use the title's own value stays.
//!
//! This is the source of what Congac 2.4.0 to 2.4.5 shipped as four compiled files (made by the same edit on the listing of the translated program).
//! It runs on the finished module, and changes nothing unless it finds every part of the pattern exactly once.

use super::{Attr, Bin, Cast, Module, Op, Ty, V, pred};

/// The programs (the first sixteen digits of the containers' hashes).
pub(crate) const PROGRAMS: [u64; 4] = [0x208e_39fa_fbdf_639d, 0x4760_8b6c_1315_2cd1, 0xb53d_d5ba_ea7a_c7da, 0xe6ac_855a_4cdd_b16d];

/// This one writes a packed value (the mask's root in six bits, and two flags): only the order of its two pixels is put right.
const ORDER_ALONE: u64 = 0xe6ac_855a_4cdd_b16d;

const QUAD_OP: u64 = 123;
const FMAD: u64 = 46;
const TEXTURE_STORE: u64 = 67;

/// Where an instruction stands: its block, and its place in it.
type At = (usize, usize);

/// What the edit has to know of the program.
struct Found {
    /// The traced pixel's value as the integer that is written.
    own: V,
    /// What the title gives the other one, and where that is chosen.
    out: V,
    at: At,
    /// The two choices between left and right, and whether each is written where the ray went.
    writes: [(u32, bool); 2],
    mean: Option<Around>,
}

/// What the mean of the neighbours is made of.
struct Around {
    /// The depth of the traced pixel, as an integer's bits, and that of the other one.
    depth: V,
    other: V,
    /// The traced pixel's value.
    mask: V,
    /// 1 in the rows whose traced pixel is the right one.
    row: V,
}

/// The only one there is.
fn one<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

impl Module {
    fn id(v: V) -> Option<u32> {
        if let V::Inst(i) = v { Some(i) } else { None }
    }

    fn defined(&self, v: V) -> Option<&Op> {
        Some(&self.insts.get(Self::id(v)? as usize)?.op)
    }

    /// The arguments of a call of one of DXIL's operations.
    fn arguments(&self, i: u32, opcode: u64) -> Option<&[V]> {
        let Op::Call(_, args) = &self.insts[i as usize].op else { return None };
        (self.int_k(*args.first()?)?.1 == opcode).then_some(&args[1..])
    }

    /// The parts of the pattern, or which of them is not there.
    fn find_pairs(&self, with_mean: bool) -> Result<Found, &'static str> {
        let all: Vec<(At, u32)> = self.blocks.iter().enumerate().flat_map(|(b, block)| block.body.iter().enumerate().map(move |(n, &i)| ((b, n), i))).collect();
        let op = |i: u32| &self.insts[i as usize].op;
        let is = |v: V, k: f32| self.float_k(v).is_some_and(|f| f.to_bits() == k.to_bits());
        // Three reads of the quad for the depth, and three for the value.
        let mut quads: Vec<(V, u32)> = Vec::new();
        for v in all.iter().filter_map(|&(_, i)| Some(self.arguments(i, QUAD_OP)?[0])) {
            match quads.iter_mut().find(|q| q.0 == v) {
                Some(q) => q.1 += 1,
                None => quads.push((v, 1)),
            }
        }
        let [(depth, 3), (value, 3)] = quads[..] else { return Err("two values are read across the quad") };
        let value_block = one(all.iter().filter(|&&(_, i)| self.arguments(i, QUAD_OP).is_some_and(|a| a[0] == value)).map(|&((b, _), _)| b).collect::<std::collections::BTreeSet<_>>().into_iter()).ok_or("the value is read in one block")?;
        let here = || all.iter().filter(move |((b, _), _)| *b == value_block);

        // Left and right: two choices between the traced one's value and the other's, by the same condition and each the other way round.
        let chosen: Vec<(u32, V, V, V)> = here().filter_map(|&(_, i)| if let Op::Select(c, a, b) = *op(i) && (a == value) != (b == value) { Some((i, c, a, b)) } else { None }).collect();
        let [(first, c, a, b), (second, c2, a2, b2)] = chosen[..] else { return Err("two choices of left and right") };
        if c != c2 || a != b2 || b != a2 {
            return Err("the choices are each other's opposite");
        }
        let out = if a == value { b } else { a };
        let at = here().find(|&&(_, i)| V::Inst(i) == out).ok_or("the other one's value is made beside them")?.0;

        // Which of the two was traced: x | row, and its neighbour is that ^ 1.
        let ones = |a: V, b: V| if self.int_value(a) == Some(1) { Some(b) } else if self.int_value(b) == Some(1) { Some(a) } else { None };
        let is_row = |v: V| matches!(self.defined(v), Some(Op::Bin(Bin::And, a, b)) if ones(*a, *b).is_some());
        let (traced, beside, row) = one(here().filter_map(|&(_, i)| {
            let Op::Bin(Bin::Xor, a, b) = *op(i) else { return None };
            let traced = ones(a, b)?;
            let Op::Bin(Bin::Or, a, b) = *self.defined(traced)? else { return None };
            let row = match (is_row(a), is_row(b)) {
                (_, true) => b,
                (true, false) => a,
                _ => return None,
            };
            Some((traced, V::Inst(i), row))
        }))
        .ok_or("the two places")?;

        // Each of them is written to two textures at one of the two places.
        let mut writes = [(first, false), (second, false)];
        for (i, at_traced) in &mut writes {
            let bits = one(here().filter(|&&(_, j)| matches!(op(j), Op::Cast(Cast::Bitcast, v) if *v == V::Inst(*i))).map(|&(_, j)| V::Inst(j))).ok_or("the written bits")?;
            let stores: Vec<V> = all.iter().filter_map(|&(_, j)| self.arguments(j, TEXTURE_STORE)).filter(|a| a[4] == bits).map(|a| a[1]).collect();
            let [x, same] = stores[..] else { return Err("two writes of each") };
            if x != same || (x != traced && x != beside) {
                return Err("the writes' places");
            }
            *at_traced = x == traced;
        }
        if writes[0].1 == writes[1].1 {
            return Err("one write for each place");
        }
        if !with_mean {
            return Ok(Found { at, own: value, out, writes, mean: None });
        }

        // The value of the other one: round(255 mask), unless a neighbour in the quad has one.
        let Some(Op::Select(_, _, rounded)) = self.defined(out) else { return Err("the other one's choice") };
        let Some(Op::Cast(Cast::FpToUi, whole)) = self.defined(*rounded) else { return Err("the rounded value") };
        let mask = Self::id(*whole).and_then(|i| self.arguments(i, FMAD)).filter(|a| is(a[0], 255.0) && is(a[2], 0.5)).ok_or("255 times the mask")?[1];

        // How far away the other one is: what the four depths around are compared with, a z being 1 - other / z.
        let other = one(all.iter().filter_map(|&(_, i)| {
            let Op::Bin(Bin::Sub, zero, z) = *op(i) else { return None };
            if !is(zero, -0.0) {
                return None;
            }
            let compared = all.iter().filter_map(|&(_, j)| self.arguments(j, FMAD)).filter(|a| a[0] == V::Inst(i) && is(a[2], 1.0) && self.is_near(a[1], depth)).count();
            (compared == 4).then_some(z)
        }))
        .ok_or("the other one's depth")?;
        Ok(Found { at, own: value, out, writes, mean: Some(Around { depth, other, mask, row }) })
    }

    /// Whether a value comes of `depth`, its own or that of its quad, in the few steps that make one over it.
    fn is_near(&self, v: V, depth: V) -> bool {
        let mut next = vec![(v, 0)];
        while let Some((v, steps)) = next.pop() {
            // (The quad reads the depth's bits: here it may be the number they were taken from.)
            if v == depth || matches!(self.defined(depth), Some(Op::Cast(Cast::Bitcast, of)) if *of == v) {
                return true;
            }
            if steps == 6 {
                continue;
            }
            next.extend(match self.defined(v) {
                Some(Op::Bin(_, a, b)) => vec![(*a, steps + 1), (*b, steps + 1)],
                Some(Op::Cast(_, a)) => vec![(*a, steps + 1)],
                Some(Op::Select(_, a, b)) => vec![(*a, steps + 1), (*b, steps + 1)],
                Some(Op::Call(_, args)) if args.first().and_then(|&a| self.int_k(a)).is_some_and(|k| k.1 == QUAD_OP) => vec![(args[1], steps + 1)],
                _ => vec![],
            });
        }
        false
    }

    /// Makes the edit. An error names the part that is not as it is known: the program stays as it is then.
    pub(crate) fn mean_of_traced_neighbours(&mut self, hash: u64) -> Result<(), &'static str> {
        let found = self.find_pairs(hash != ORDER_ALONE)?;
        let (b, n) = found.at;
        let mut other = found.out;
        if let Some(around) = &found.mean {
            let behind = self.blocks[b].body.split_off(n + 1);
            other = self.mean(b, found.out, around);
            self.blocks[b].body.extend(behind);
        }
        let zero = self.i32(0);
        for (i, traced) in found.writes {
            self.insts[i as usize].op = Op::Bin(Bin::Or, if traced { found.own } else { other }, zero);
        }
        Ok(())
    }

    fn mean(&mut self, b: usize, out: V, found: &Around) -> V {
        let (i32t, f32t, i1) = (self.int(32), self.float(), self.int(1));
        let dx = |m: &mut Module, name: &str, attr: Attr, ret: Ty, opcode: u32, args: &[V]| {
            let op = m.i32(opcode);
            let args: Vec<V> = std::iter::once(op).chain(args.iter().copied()).collect();
            let types = args.iter().map(|&a| m.type_of(a)).collect();
            let ty = m.func_ty(ret, types);
            let f = m.function(&format!("dx.op.{name}"), ty, Some(attr), false);
            m.call(b, f, args)
        };
        let m = self;
        let f = |m: &mut Module, v: f32| m.f32(v.to_bits());
        let [c1, c2, c3, c4, c7, c31, less4] = [1, 2, 3, 4, 7, 31, 4u32.wrapping_neg()].map(|v| m.i32(v));
        let zero = m.i32(0);
        let (one, half) = (f(m, 1.0), f(m, 0.5));

        let lane = dx(m, "waveGetLaneIndex", Attr::ReadNone, i32t, 111, &[]);
        let column = m.bin(b, Bin::And, lane, c3);
        let line = m.bin(b, Bin::LShr, lane, c2);
        let line = m.bin(b, Bin::And, line, c7);
        // The traced pixel on the other side of this one's partner: the next lane, or the one before.
        let twice = m.bin(b, Bin::Shl, found.row, c1);
        let step = m.bin(b, Bin::Sub, c1, twice);
        let four = m.named_struct("dx.types.fouri32", vec![i32t; 4]);
        let yes = m.bool(true);
        let ballot = dx(m, "waveActiveBallot", Attr::NoUnwind, four, 116, &[yes]);
        let lanes = m.extract(b, ballot, 0);
        let side = m.bin(b, Bin::Add, column, step);
        let inside = [m.cmp(b, pred::IULT, side, c4), m.cmp(b, pred::NE, line, zero), m.cmp(b, pred::NE, line, c7)];
        let at = [m.bin(b, Bin::Add, lane, step), m.bin(b, Bin::Add, lane, less4), m.bin(b, Bin::Add, lane, c4)];
        let bits = m.cast(b, Cast::Bitcast, found.mask, i32t);
        let over = |m: &mut Module, bits: V| {
            let z = m.cast(b, Cast::Bitcast, bits, f32t);
            m.bin(b, Bin::SDiv, one, z)
        };
        let [side, up, down] = std::array::from_fn(|k| {
            let from = m.bin(b, Bin::And, at[k], c31);
            let bit = m.bin(b, Bin::Shl, c1, from);
            let there = m.bin(b, Bin::And, lanes, bit);
            let there = m.cmp(b, pred::NE, there, zero);
            let good = m.bin(b, Bin::And, inside[k], there);
            let depth = dx(m, "waveReadLaneAt.i32", Attr::NoUnwind, i32t, 117, &[found.depth, from]);
            let value = dx(m, "waveReadLaneAt.i32", Attr::NoUnwind, i32t, 117, &[bits, from]);
            (good, over(m, depth), m.cast(b, Cast::Bitcast, value, f32t))
        });
        let mine = over(m, found.depth);
        // Whether the other pixel is between two neighbours, by one over their depths.
        let between = |m: &mut Module, good: V, first: V, second: V| {
            let sum = m.bin(b, Bin::ExactAdd, first, second);
            let middle = m.bin(b, Bin::ExactMul, sum, half);
            let mut good = good;
            for (of, most) in [(middle, 0.01), (first, 0.1)] {
                let ratio = m.bin(b, Bin::ExactMul, found.other, of);
                let off = m.bin(b, Bin::Sub, one, ratio);
                let off = dx(m, "unary.f32", Attr::ReadNone, f32t, 6, &[off]);
                let most = f(m, most);
                let near = m.cmp(b, pred::OLT, off, most);
                good = m.bin(b, Bin::And, good, near);
            }
            good
        };
        let across = between(m, side.0, mine, side.1);
        let both = m.bin(b, Bin::And, up.0, down.0);
        let along = between(m, both, up.1, down.1);
        let none = f(m, 0.0);
        let sum = m.bin(b, Bin::ExactAdd, found.mask, side.2);
        let first = m.select(b, across, sum, none);
        let sum = m.bin(b, Bin::ExactAdd, up.2, down.2);
        let second = m.select(b, along, sum, none);
        let sum = m.bin(b, Bin::ExactAdd, first, second);
        let all = m.bin(b, Bin::And, across, along);
        let some = m.bin(b, Bin::Or, across, along);
        let (quarter, halves) = (f(m, 255.0 / 4.0), f(m, 255.0 / 2.0));
        let by = m.select(b, all, quarter, halves);
        let value = m.bin(b, Bin::ExactMul, sum, by);
        let value = m.bin(b, Bin::ExactAdd, value, half);
        let value = m.cast(b, Cast::FpToUi, value, i32t);
        debug_assert!(m.type_of(some) == i1);
        m.select(b, some, value, out)
    }
}
