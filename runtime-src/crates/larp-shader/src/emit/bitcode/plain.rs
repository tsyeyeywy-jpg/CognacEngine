//! The console's product rule, left out where it changes nothing.
//!
//! `v_mul_legacy_f32` and its accumulating forms give +0 where a factor is zero, whatever
//! the other is (`Lower::legacy_mul`). The console's compiler uses them for nearly every
//! product. The host has no such instruction, so each is a product, two compares and a
//! select: on an RTX 3060 a chain of them takes 4.5 times as long as one of plain products
//! (15.5 ms against 3.45, same count). The rule differs from the plain product only where
//! one factor is a zero and the other an infinity or a NaN (and in the sign of a zero, which is
//! followed to where it could matter: [`Module::zero_signs_asked`]).
//!
//! [`Module::plain_products`] follows which values can be an infinity or a NaN ([`May`]):
//! - they come from texture and buffer reads, reciprocals, reciprocal square roots, logarithms, exponentials, roots
//!   and logarithms of what may be negative, differences of infinities, halves, integers
//!   taken as floats, and values of other lanes or shared memory;
//! - a clamp, a saturate, a minimum or maximum with a number take them away.
//!
//! A test of one factor for zero goes where the *other* factor cannot be an infinity or a
//! NaN; where neither test stays, the plain product does.
//!
//! Taken to be numbers: constant buffers and interpolated inputs, and sums and products of
//! numbers (no overflow). What textures and other buffers hold may be an infinity or a NaN:
//! a float render target can keep one, and a zero weight is what stops it from spreading.
//!
//! For NVIDIA hosts, with the native 16-bit forms (`emit::native_half_enabled`).

use super::opt::{Effect, effect};
use super::{Bin, Cast, Module, Op, V, pred};

/// What a value may be: the bits below, 0 a number not known to be negative.
type May = u8;
const NAN: May = 1;
const PLUS: May = 2;
const MINUS: May = 4;
/// Below zero (infinity apart).
const NEGATIVE: May = 8;
const INFINITE: May = PLUS | MINUS;
const ANY: May = NAN | PLUS | MINUS | NEGATIVE;

/// The value may be an infinity or a NaN.
fn odd(m: May) -> bool {
    m & (NAN | INFINITE) != 0
}

fn negated(m: May) -> May {
    let swapped = (u8::from(m & PLUS != 0) * MINUS) | (u8::from(m & MINUS != 0) * PLUS);
    // (What is not negative may be above zero.)
    (m & NAN) | swapped | NEGATIVE
}

fn sum(a: May, b: May) -> May {
    let apart = (a & PLUS != 0 && b & MINUS != 0) || (a & MINUS != 0 && b & PLUS != 0);
    a | b | if apart { NAN } else { 0 }
}

/// A product by the plain rule, or with `legacy` by the console's (a zero makes no NaN).
fn product(a: May, b: May, squared: bool, legacy: bool) -> May {
    let below = !squared && (a | b) & (NEGATIVE | MINUS) != 0;
    let mut m = (a | b) & NAN;
    if (a | b) & INFINITE != 0 {
        m |= if below { INFINITE } else { PLUS };
        if !legacy {
            m |= NAN;
        }
    }
    m | if below { NEGATIVE } else { 0 }
}

/// The greater (`max`) or lesser of two, a NaN giving the other.
fn extreme(max: bool, a: May, b: May) -> May {
    let (kept, dropped) = if max { (PLUS, MINUS | NEGATIVE) } else { (MINUS | NEGATIVE, PLUS) };
    let mut m = ((a | b) & kept) | (a & b & (dropped | NAN));
    if a & NAN != 0 {
        m |= b & dropped;
    }
    if b & NAN != 0 {
        m |= a & dropped;
    }
    m
}

/// A legacy product found in the module: its select, its factors and the tests it makes.
struct Product {
    select: u32,
    mul: V,
    a: V,
    b: V,
    /// The compare of each factor with zero, where the select asks it.
    tests: [Option<V>; 2],
}

impl Module {
    fn op_of(&self, v: V) -> Option<&Op> {
        match v {
            V::Inst(i) => Some(&self.insts[i as usize].op),
            _ => None,
        }
    }

    fn zero_test(&self, v: V) -> Option<V> {
        match self.op_of(v)? {
            Op::Cmp(pred::OEQ, x, z) if self.const_bits(*z) == Some(0) => Some(*x),
            _ => None,
        }
    }

    /// `select(a == 0 || b == 0, 0, a * b)`, or with one test.
    fn legacy_product(&self, i: u32) -> Option<Product> {
        let Op::Select(c, z, m) = self.insts[i as usize].op else { return None };
        if self.const_bits(z) != Some(0) {
            return None;
        }
        let Some(&Op::Bin(Bin::Mul, a, b)) = self.op_of(m) else { return None };
        if Some(self.type_of(m)) != self.ty_f32 {
            return None;
        }
        let mut tests = [None, None];
        let asked = match self.op_of(c)? {
            &Op::Bin(Bin::Or, x, y) => vec![x, y],
            _ => vec![c],
        };
        for t in asked {
            let x = self.zero_test(t)?;
            let k = if x == a && tests[0].is_none() {
                0
            } else if x == b {
                1
            } else {
                return None;
            };
            tests[k] = Some(t);
        }
        // One test alone is the rule only beside a constant that is no zero; the title's own
        // `x == 0 ? 0 : x * y` is not.
        for (t, x) in tests.iter().zip([a, b]) {
            if t.is_none() && a != b && !self.float_k(x).is_some_and(|k| k.is_finite() && k != 0.0) {
                return None;
            }
        }
        Some(Product { select: i, mul: m, a, b, tests })
    }

    fn may(&self, known: &[May], v: V) -> May {
        match v {
            V::Inst(i) => known[i as usize],
            _ => match self.const_bits(v) {
                Some(bits) => {
                    let (a, below) = (bits & 0x7FFF_FFFF, bits >> 31 != 0);
                    match a.cmp(&0x7F80_0000) {
                        std::cmp::Ordering::Greater => NAN,
                        std::cmp::Ordering::Equal => if below { MINUS | NEGATIVE } else { PLUS },
                        // (-0 too: its reciprocal is below zero.)
                        std::cmp::Ordering::Less => if below { NEGATIVE } else { 0 },
                    }
                }
                None => ANY,
            },
        }
    }

    /// What instruction `i` may give, by what its operands may be (integers: the float their
    /// bits are).
    fn may_of(&self, known: &[May], legacy: &[bool], i: u32) -> May {
        let m = |v: V| self.may(known, v);
        match &self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                let float = Some(self.insts[i as usize].ty) == self.ty_f32;
                match op {
                    Bin::Add if float => sum(m(*a), m(*b)),
                    Bin::Sub if float => sum(m(*a), negated(m(*b))),
                    Bin::Mul if float => product(m(*a), m(*b), a == b, false),
                    // A quotient by a number that is not zero is a product.
                    Bin::SDiv if float && self.float_k(*b).is_some_and(|k| k.is_normal()) => {
                        product(m(*a), m(*b), false, true)
                    }
                    // A reciprocal.
                    Bin::SDiv if float && self.float_k(*a).is_some_and(|k| k.is_normal() && k > 0.0) => {
                        let x = m(*b);
                        (x & NAN) | PLUS | if x & (NEGATIVE | MINUS) != 0 { MINUS | NEGATIVE } else { 0 }
                    }
                    // The sign taken off, or turned.
                    Bin::And if !float && self.const_bits(*b) == Some(0x7FFF_FFFF) => {
                        let x = m(*a);
                        (x & NAN) | if x & INFINITE != 0 { PLUS } else { 0 }
                    }
                    Bin::Xor if !float && self.const_bits(*b) == Some(0x8000_0000) => negated(m(*a)),
                    _ => ANY,
                }
            }
            Op::Cast(Cast::Bitcast, v) => m(*v),
            Op::Cast(Cast::UiToFp, _) => 0,
            Op::Cast(Cast::SiToFp, _) => NEGATIVE,
            Op::Cast(..) => ANY,
            Op::Select(_, t, f) => {
                if legacy[i as usize]
                    && let Some(&Op::Bin(_, a, b)) = self.op_of(*f)
                {
                    return product(m(a), m(b), a == b, true);
                }
                m(*t) | m(*f)
            }
            Op::Phi(incoming) => incoming.iter().fold(0, |all, x| all | m(x.0)),
            Op::Extract(v, _) => m(*v),
            Op::Call(f, args) => self.may_of_call(known, *f, args),
            _ => ANY,
        }
    }

    fn may_of_call(&self, known: &[May], f: u32, args: &[V]) -> May {
        let m = |k: usize| args.get(k).map_or(ANY, |&v| self.may(known, v));
        let name = self.funcs[f as usize].name.as_str();
        let name = name.strip_prefix("dx.op.").unwrap_or(name);
        let code = args.first().and_then(|&v| self.int_value(v));
        let kind = name.split('.').next().unwrap_or(name);
        match (kind, code) {
            ("unary", Some(code)) if name.ends_with(".f32") => {
                let x = m(1);
                let (nan, below) = (x & NAN, x & (NEGATIVE | MINUS) != 0);
                match code {
                    // Magnitude, saturate.
                    6 => nan | if x & INFINITE != 0 { PLUS } else { 0 },
                    7 => 0,
                    // Cosine, sine, fraction: none of an infinity.
                    12 | 13 | 22 => (u8::from(odd(x)) * NAN) | NEGATIVE,
                    // Exponential.
                    21 => nan | PLUS,
                    // Logarithm.
                    23 => nan | (u8::from(below) * NAN) | MINUS | NEGATIVE | (x & PLUS),
                    // Root, and its reciprocal.
                    24 => nan | (u8::from(below) * (NAN | NEGATIVE)) | (x & PLUS),
                    25 => nan | (u8::from(below) * (NAN | MINUS | NEGATIVE)) | PLUS,
                    // To a whole number.
                    26..=29 => x,
                    // Derivatives.
                    83..=86 => sum(x, negated(x)),
                    _ => ANY,
                }
            }
            ("binary", Some(35)) => extreme(true, m(1), m(2)),
            ("binary", Some(36)) => extreme(false, m(1), m(2)),
            ("tertiary", Some(46)) => sum(product(m(1), m(2), args[1] == args[2], false), m(3)),
            (
                "cbufferLoadLegacy" | "loadInput" | "evalSnapped" | "evalCentroid" | "evalSampleIndex"
                | "attributeAtVertex",
                _,
            ) => NEGATIVE,
            // The share of samples that pass: 0 to 1.
            ("sampleCmp" | "sampleCmpLevelZero" | "textureGatherCmp", _) => 0,
            _ => ANY,
        }
    }

    /// Per instruction: whether the sign of a zero it gives may come to matter, as the operand
    /// of a reciprocal (an infinity of that sign) or in the bits taken as an integer. What is
    /// only written out does not count.
    fn zero_signs_asked(&self) -> Vec<bool> {
        let n = self.insts.len();
        let mut asked = vec![false; n];
        let mut work = Vec::new();
        let ask = |asked: &mut Vec<bool>, work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !std::mem::replace(&mut asked[i as usize], true)
            {
                work.push(i);
            }
        };
        for inst in &self.insts {
            let float = Some(inst.ty) == self.ty_f32;
            match &inst.op {
                Op::Bin(Bin::SDiv, _, b) if float => ask(&mut asked, &mut work, *b),
                // Magnitudes and turned signs of a float's bits carry it on; the rest reads it.
                Op::Bin(Bin::And, _, k) if self.const_bits(*k) == Some(0x7FFF_FFFF) => {}
                Op::Bin(Bin::Xor, _, k) if self.const_bits(*k) == Some(0x8000_0000) => {}
                Op::Bin(_, a, b) if !float => {
                    ask(&mut asked, &mut work, *a);
                    ask(&mut asked, &mut work, *b);
                }
                Op::Cmp(p, a, b) if *p >= pred::EQ => {
                    ask(&mut asked, &mut work, *a);
                    ask(&mut asked, &mut work, *b);
                }
                Op::Cast(op, v) if *op != Cast::Bitcast => ask(&mut asked, &mut work, *v),
                Op::Call(f, args) => {
                    let code = args.first().and_then(|&v| self.int_value(v));
                    let name = &self.funcs[*f as usize].name;
                    let reads = match code {
                        Some(25) => name.starts_with("dx.op.unary"),
                        // Integer operations, half conversions.
                        _ => {
                            (name.starts_with("dx.op.unary") || name.starts_with("dx.op.binary") || name.starts_with("dx.op.tertiary"))
                                && !name.ends_with(".f32")
                        }
                    };
                    if reads {
                        args.iter().for_each(|&v| ask(&mut asked, &mut work, v));
                    }
                }
                _ => {}
            }
        }
        // Back to where the zero comes from.
        while let Some(i) = work.pop() {
            match &self.insts[i as usize].op {
                Op::Bin(_, a, b) => {
                    ask(&mut asked, &mut work, *a);
                    ask(&mut asked, &mut work, *b);
                }
                Op::Cast(Cast::Bitcast, v) => ask(&mut asked, &mut work, *v),
                Op::Select(_, t, f) => {
                    ask(&mut asked, &mut work, *t);
                    ask(&mut asked, &mut work, *f);
                }
                Op::Phi(incoming) => incoming.iter().for_each(|x| ask(&mut asked, &mut work, x.0)),
                Op::Call(f, args) => {
                    let name = &self.funcs[*f as usize].name;
                    // (A saturate, a magnitude and an exponential give no -0.)
                    let stops = matches!(args.first().and_then(|&v| self.int_value(v)), Some(6 | 7 | 21))
                        && name.starts_with("dx.op.unary");
                    if !stops && name.ends_with(".f32") && effect(&self.funcs[*f as usize]) != Effect::Writes {
                        args.iter().for_each(|&v| ask(&mut asked, &mut work, v));
                    }
                }
                _ => {}
            }
        }
        asked
    }

    /// Leaves out the tests of the console's product rule that cannot matter (the module's
    /// notes); what they were made of goes with the clean-up behind it. How many products
    /// became plain ones, and how many lost one of two tests.
    pub(crate) fn plain_products(&mut self) -> [usize; 2] {
        let n = self.insts.len();
        let products: Vec<Product> = (0..n as u32).filter_map(|i| self.legacy_product(i)).collect();
        if products.is_empty() {
            return [0; 2];
        }
        let mut legacy = vec![false; n];
        for p in &products {
            legacy[p.select as usize] = true;
        }
        // From nothing up: a value has what its operands were seen to have, until nothing is
        // new (four bits a value; joins of loops take a few rounds).
        let mut known = vec![0; n];
        loop {
            let mut changed = false;
            for i in 0..n as u32 {
                let now = known[i as usize] | self.may_of(&known, &legacy, i);
                if now != known[i as usize] {
                    known[i as usize] = now;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let signs = self.zero_signs_asked();
        let mut done = [0; 2];
        for p in products {
            // A factor's zero matters where the other can be odd; a constant's never (it is
            // one of the lowering's only where it is no zero, or folded already).
            let (a, b) = (self.may(&known, p.a), self.may(&known, p.b));
            // The rule's zero is +0, the plain product's has the factors' sign.
            if signs[p.select as usize] && p.a != p.b && (a | b) & (NEGATIVE | MINUS) != 0 {
                continue;
            }
            let stays = [p.tests[0].filter(|_| odd(b)), p.tests[1].filter(|_| odd(a))];
            let zero = self.f32(0);
            match stays {
                [None, None] => {
                    // The product under the select's own number: every reader has it.
                    let Some(&Op::Bin(op, a, b)) = self.op_of(p.mul) else { unreachable!() };
                    self.insts[p.select as usize].op = Op::Bin(op, a, b);
                    done[0] += 1;
                }
                [Some(t), None] | [None, Some(t)] if p.tests[0].is_some() && p.tests[1].is_some() => {
                    self.insts[p.select as usize].op = Op::Select(t, zero, p.mul);
                    done[1] += 1;
                }
                _ => {}
            }
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Attr, Term};
    use super::*;

    fn next(rng: &mut u64) -> usize {
        *rng ^= *rng << 13;
        *rng ^= *rng >> 7;
        *rng ^= *rng << 17;
        (*rng >> 16) as usize
    }

    const NUMBERS: [f32; 6] = [0.0, -0.0, 1.0, -2.0, 0.5, 3.0];
    const ANYTHING: [f32; 9] = [0.0, -0.0, 1.0, -2.0, 0.5, 3.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];

    /// The console's maximum and minimum (and this host's): -0 below +0, a number beside a NaN.
    fn extreme_of(max: bool, a: f32, b: f32) -> f32 {
        if a.is_nan() {
            b
        } else if b.is_nan() || (a.total_cmp(&b).is_gt() == max) {
            a
        } else {
            b
        }
    }

    /// Every instruction's value (a truth value as 0 or 1), the reads taken from `leaves`.
    fn run(m: &Module, leaves: &[f32]) -> Vec<f32> {
        let mut out: Vec<f32> = Vec::new();
        let mut leaf = leaves.iter();
        for inst in &m.insts {
            let v = |x: &V| match x {
                V::Inst(i) => out[*i as usize],
                _ => f32::from_bits(m.const_bits(*x).unwrap()),
            };
            let truth = |b: bool| f32::from(u8::from(b));
            let r = match &inst.op {
                Op::Bin(Bin::Mul, a, b) => v(a) * v(b),
                Op::Bin(Bin::Add, a, b) => v(a) + v(b),
                Op::Bin(Bin::Sub, a, b) => v(a) - v(b),
                Op::Bin(Bin::SDiv, a, b) => v(a) / v(b),
                Op::Bin(Bin::Or, a, b) => truth(v(a) != 0.0 || v(b) != 0.0),
                Op::Cmp(pred::OEQ, a, b) => truth(v(a) == v(b)),
                Op::Select(c, t, f) => if v(c) != 0.0 { v(t) } else { v(f) },
                Op::Call(_, args) => match m.int_value(args[0]) {
                    Some(25) => 1.0 / v(&args[1]).sqrt(),
                    Some(23) => v(&args[1]).log2(),
                    Some(7) => extreme_of(false, extreme_of(true, v(&args[1]), 0.0), 1.0),
                    Some(35) => extreme_of(true, v(&args[1]), v(&args[2])),
                    Some(36) => extreme_of(false, v(&args[1]), v(&args[2])),
                    Some(46) => v(&args[1]) * v(&args[2]) + v(&args[3]),
                    _ => *leaf.next().unwrap(),
                },
                op => panic!("{op:?}"),
            };
            out.push(r);
        }
        out
    }

    /// Programs of random operations over reads that may hold anything and constants that are
    /// numbers: every value but the taken-out tests is what it was, up to the sign of a zero
    /// and a NaN's payload (where a sign matters the products are left alone, so no infinity
    /// changes its own).
    #[test]
    fn products_without_their_tests_give_the_same_values() {
        let (mut rng, mut done) = (0x9E37_79B9_7F4A_7C15u64, [0; 2]);
        for _ in 0..4000 {
            let mut m = Module::default();
            let block = m.new_block();
            let f32t = m.float();
            let i32t = m.int(32);
            let ty = m.func_ty(f32t, vec![i32t, f32t, f32t, f32t]);
            let declared = |m: &mut Module, n: &str, a| m.function(n, ty, Some(a), false);
            let constant = declared(&mut m, "dx.op.cbufferLoadLegacy.f32", Attr::ReadOnly);
            let texture = declared(&mut m, "dx.op.textureLoad.f32", Attr::ReadOnly);
            let unary = declared(&mut m, "dx.op.unary.f32", Attr::ReadNone);
            let binary = declared(&mut m, "dx.op.binary.f32", Attr::ReadNone);
            let tertiary = declared(&mut m, "dx.op.tertiary.f32", Attr::ReadNone);
            let zero = m.f32(0);
            let mut values = vec![m.f32(1.0f32.to_bits()), m.f32((-0.5f32).to_bits())];
            for (f, code) in [(constant, 59), (constant, 59), (constant, 59), (texture, 66), (texture, 66)] {
                let code = m.i32(code);
                values.push(m.call(block, f, vec![code]));
            }
            for _ in 0..12 {
                let [a, b, c] = [0; 3].map(|_| values[next(&mut rng) % values.len()]);
                let op = |m: &mut Module, f, code, args: &[V]| {
                    let mut all = vec![m.i32(code)];
                    all.extend_from_slice(args);
                    m.call(block, f, all)
                };
                let r = match next(&mut rng) % 14 {
                    0 => op(&mut m, unary, 25, &[a]),
                    1 => op(&mut m, unary, 23, &[a]),
                    2 => op(&mut m, unary, 7, &[a]),
                    3 => op(&mut m, binary, 35, &[a, b]),
                    4 => op(&mut m, binary, 36, &[a, b]),
                    5 => op(&mut m, tertiary, 46, &[a, b, c]),
                    6 => {
                        let one = m.f32(1.0f32.to_bits());
                        m.bin(block, Bin::SDiv, one, a)
                    }
                    7 => m.bin(block, Bin::Add, a, b),
                    8 => m.bin(block, Bin::Sub, a, b),
                    // The title's own `a == 0 ? 0 : a * b`.
                    9 => {
                        let t = m.cmp(block, pred::OEQ, a, zero);
                        let p = m.bin(block, Bin::Mul, a, b);
                        m.select(block, t, zero, p)
                    }
                    _ => {
                        let p = m.bin(block, Bin::Mul, a, b);
                        let (x, y) = (m.cmp(block, pred::OEQ, a, zero), m.cmp(block, pred::OEQ, b, zero));
                        let t = m.bin(block, Bin::Or, x, y);
                        m.select(block, t, zero, p)
                    }
                };
                values.push(r);
            }
            m.terminate(block, Term::Ret);
            let before = m.insts.clone();
            let n = m.plain_products();
            done = [done[0] + n[0], done[1] + n[1]];
            let after = std::mem::replace(&mut m.insts, before);
            for _ in 0..12 {
                let mut leaves = [0; 5].map(|_| ANYTHING[next(&mut rng) % 9]);
                for l in &mut leaves[..3] {
                    *l = NUMBERS[next(&mut rng) % 6];
                }
                let old = run(&m, &leaves);
                let held = std::mem::replace(&mut m.insts, after.clone());
                let new = run(&m, &leaves);
                m.insts = held;
                for (i, (o, n)) in old.iter().zip(&new).enumerate() {
                    let same = o == n || (o.is_nan() && n.is_nan());
                    // (`==` takes -0 for +0; numbers past the range are out of the contract.)
                    if !same && old.iter().chain(&new).any(|x| x.is_finite() && x.abs() > 1e30) {
                        break;
                    }
                    assert!(same, "value {i}: {o} became {n}, reads {leaves:?}\n{:#?}\n{:#?}", m.insts, after);
                }
            }
        }
        assert!(done[0] > 1000 && done[1] > 1000, "the pass found {done:?}");
    }
}
