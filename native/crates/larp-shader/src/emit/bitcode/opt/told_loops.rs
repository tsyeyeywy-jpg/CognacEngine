//! Loops that say themselves how far they still have to go (`LARP_TOLD_LOOPS`).
//!
//! Every loop whose end the code does not state has a limit (`lower::LOOP_LIMIT`): data that is
//! not there yet, or garbage, can make four billion passes of it, which hangs the card. The limit
//! is low (128 passes of a pixel program, 256 of a vertex or mesh program, 4,096 of a compute
//! program), and it also cut a loop short that has more to do than that and would have ended by
//! itself: its lane left the program with the rest undone.
//!
//! Most loops count. They step a number by a constant and go on while it has not reached another
//! one: how many passes that makes is known when the loop is entered. So such a loop is asked
//! there, once. An answer that can be meant ([`believed`]) lets it run to its own end; any other
//! one (a count of millions, a place in memory or a float where the count should be, a bound
//! that lies behind the start) leaves the limit as it was. Nothing here takes the limit away: a
//! loop that was believed and goes on all the same is stopped two passes later than it said.
//!
//! Where the bound is read anew in each pass it is not known in front of the loop. There the
//! loop is asked at the limit's own test, in programs of the graphics stages only: 4,096 passes
//! of a compute program are more than any list the title keeps, and a question costs three
//! operations a pass.
//!
//! The lowering names the tests of its limits (`guards`). Found by their looks they could be
//! taken for the title's own (`i < 128` is a usual end of a loop), which must stay as they are.

use super::bounded_loops::{LoopProof, invert_int_pred, swap_int_pred};
use super::*;

/// The most passes that are believed of a loop whose limit is `cap`: what the limits were before
/// they were lowered, and 4,096 for pixels.
pub(crate) const fn believed(cap: u32) -> Option<u32> {
    match cap {
        crate::emit::lower::PIXEL_PASSES | crate::emit::lower::VERTEX_PASSES => Some(1 << 12),
        crate::emit::lower::COMPUTE_PASSES => Some(1 << 16),
        _ => None,
    }
}

/// The longest step: with it, and the most passes, no distance leaves 32 bits.
const LONGEST: u32 = 1 << 12;

/// What a loop says of its end.
struct Told {
    /// What the limit's test looks at it with: the test and its block.
    guard: u32,
    block: usize,
    cap: u32,
    /// The block in front of the loop, if the bound is known there; the count as the first test
    /// of it sees it is then `from` plus `ahead`. Else `from` is the count at the limit's test.
    entry: Option<usize>,
    from: V,
    ahead: u32,
    /// Where it goes, and how: up (`rises`) or down by `step`.
    to: V,
    rises: bool,
    step: u32,
}

impl Module {
    /// The block each instruction stands in.
    fn places(&self) -> Vec<usize> {
        let mut at = vec![usize::MAX; self.insts.len()];
        for (b, block) in self.blocks.iter().enumerate() {
            for &i in block.phis.iter().chain(&block.body) {
                at[i as usize] = b;
            }
        }
        at
    }

    /// See the module. `guards`: the tests of the limits, as the lowering made them. How many of
    /// them ask now.
    pub(crate) fn let_told_loops_run(&mut self, guards: &[V]) -> usize {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if guards.is_empty() || !*ON.get_or_init(|| crate::emit::lower::env_switch_on("LARP_TOLD_LOOPS")) {
            return 0;
        }
        let tree = self.dominator_tree();
        if !self.is_reducible_cfg(&tree) {
            return 0;
        }
        let at = self.places();
        let told: Vec<Told> = guards.iter().filter_map(|&g| self.told(&tree, &at, g)).collect();
        for t in &told {
            self.ask(t);
        }
        told.len()
    }

    fn told(&self, tree: &Tree, at: &[usize], guard: V) -> Option<Told> {
        let (V::Inst(id), &Op::Cmp(_, ticks, cap)) = (guard, self.op_of(guard)?) else { return None };
        let block = *at.get(id as usize).filter(|&&b| b != usize::MAX && tree.idom[b] != usize::MAX)?;
        let (32, cap) = self.int_k(cap)? else { return None };
        let cap = cap as u32;
        believed(cap)?;
        // The limit's own count: a join of the loop's header, one more with each pass.
        let count = match *self.op_of(ticks)? {
            Op::Phi(_) => ticks,
            Op::Bin(Bin::Add, count, _) => count,
            _ => return None,
        };
        let V::Inst(count) = count else { return None };
        let header = at[count as usize];
        if header == usize::MAX || !self.blocks[header].phis.contains(&count) {
            return None;
        }
        let (mut latches, mut entries) = (Vec::new(), Vec::new());
        for &p in &tree.preds[header] {
            let to = if tree.dominates(header, p) { &mut latches } else { &mut entries };
            if !to.contains(&p) {
                to.push(p);
            }
        }
        let ([latch], [entry]) = (&latches[..], &entries[..]) else { return None };
        let mut body = vec![false; self.blocks.len()];
        body[header] = true;
        let mut work = vec![*latch];
        while let Some(b) = work.pop() {
            if !std::mem::replace(&mut body[b], true) {
                work.extend(&tree.preds[b]);
            }
        }
        let l = LoopProof { m: self, tree, header, latch: *latch, body };
        // Every pass goes through the blocks between the header and the back edge that dominate
        // it: what one of them wants of a lane to keep it in the loop holds in each pass.
        let mut b = *latch;
        loop {
            if let Some(Term::CondBr(cond, yes, no)) = self.blocks[b].term
                && l.body[yes] != l.body[no]
            {
                let mut asked = Vec::new();
                l.conditions(cond, l.body[yes], guard, 8, &mut asked);
                let told = asked.into_iter().find_map(|(p, a, z)| {
                    self.said(&l, at, (*entry, block), p, a, z).map(|(entry, from, ahead, rises, step)| {
                        Told { guard: id, block, cap, entry, from, ahead, to: z, rises, step }
                    })
                });
                if let Some(told) = told.filter(|t| t.entry.is_some() || t.cap <= crate::emit::lower::VERTEX_PASSES) {
                    return Some(told);
                }
            }
            if b == header {
                return None;
            }
            b = tree.idom[b];
        }
    }

    /// Whether a lane that stays while `p` holds of `a` and `z` counts `a` towards `z`: the block
    /// in front of the loop if it can be asked there, what it counts from, the constant in front
    /// of the first test, whether it goes up, and its step.
    fn said(&self, l: &LoopProof<'_>, at: &[usize], (entry, block): (usize, usize), p: u8, a: V, z: V) -> Option<(Option<usize>, V, u32, bool, u32)> {
        let there = |v: V, b: usize| match v {
            V::Const(_) => self.int_k(v).is_some(),
            V::Inst(i) => at[i as usize] != usize::MAX && l.tree.dominates(at[i as usize], b),
            _ => false,
        };
        self.blocks[l.header].phis.iter().find_map(|&id| {
            let phi = V::Inst(id);
            let (init, next) = l.recurrence(phi)?;
            let ([init], true) = (&init[..], a == next || a == phi) else { return None };
            let step = l.step(phi, next)?;
            let (rises, by) = if (step as i32) > 0 { (true, step) } else { (false, step.wrapping_neg()) };
            let towards = match p {
                pred::IULT | pred::IULE | pred::SLT | pred::SLE => rises,
                pred::IUGT | pred::IUGE | pred::SGT | pred::SGE => !rises,
                // (It meets its end only if it comes by there.)
                pred::NE => by == 1,
                _ => false,
            };
            if !towards || by == 0 || by > LONGEST {
                return None;
            }
            if there(z, entry) {
                return Some((Some(entry), *init, if a == next { step } else { 0 }, rises, by));
            }
            let before = |v: V| match v {
                V::Inst(i) if at[i as usize] == block => {
                    let body = &self.blocks[block].body;
                    self.blocks[block].phis.contains(&i) || body.contains(&i)
                }
                v => there(v, block),
            };
            (before(a) && before(z)).then_some((None, a, 0, rises, by))
        })
    }

    /// Has the limit's test ask.
    fn ask(&mut self, t: &Told) {
        let most = believed(t.cap).expect("looked at");
        let b = t.entry.unwrap_or(t.block);
        let was = self.blocks[b].body.len();
        let ahead = self.i32(t.ahead);
        let from = match self.int_k(t.from) {
            _ if t.ahead == 0 => t.from,
            Some((_, k)) => self.i32((k as u32).wrapping_add(t.ahead)),
            None => self.bin(b, Bin::Add, t.from, ahead),
        };
        let (high, low) = if t.rises { (t.to, from) } else { (from, t.to) };
        let (near, far, cap) = (self.i32(most * t.step), self.i32(most + 2), self.i32(t.cap));
        let limit = match (self.int_k(high), self.int_k(low)) {
            (Some((_, h)), Some((_, l))) => if (h as u32).wrapping_sub(l as u32) <= most * t.step { far } else { cap },
            _ => {
                let left = self.bin(b, Bin::Sub, high, low);
                let meant = self.cmp(b, pred::IULE, left, near);
                self.select(b, meant, far, cap)
            }
        };
        if t.entry.is_none() {
            // In front of the test, and behind what it looks at: that was there before the test
            // was made.
            let body = &mut self.blocks[b].body;
            let new: Vec<u32> = body.drain(was..).collect();
            let to = body.iter().position(|&i| i == t.guard).expect("the test's block");
            body.splice(to..to, new);
        }
        let Op::Cmp(_, _, end) = &mut self.insts[t.guard as usize].op else { unreachable!("a test") };
        *end = limit;
    }
}

impl LoopProof<'_> {
    /// The integer compares that must hold in a lane `cond` keeps in the loop (`stay`: where it
    /// is true), each as what holds then, with either side first. Without the limit's own test.
    fn conditions(&self, cond: V, stay: bool, guard: V, depth: usize, out: &mut Vec<(u8, V, V)>) {
        if depth == 0 || cond == guard {
            return;
        }
        let truth = |v: V| self.m.int_k(v).map(|(_, k)| k & 1 != 0);
        match self.m.op_of(cond) {
            Some(&Op::Bin(op @ (Bin::And | Bin::Or), a, b)) if stay == matches!(op, Bin::And) => {
                self.conditions(a, stay, guard, depth - 1, out);
                self.conditions(b, stay, guard, depth - 1, out);
            }
            // (`a && b` and `a || b` as the conditions of masks are written.)
            Some(&Op::Select(a, b, no)) if truth(no) == Some(!stay) => {
                self.conditions(a, true, guard, depth - 1, out);
                self.conditions(b, stay, guard, depth - 1, out);
            }
            Some(&Op::Select(a, yes, b)) if truth(yes) == Some(!stay) => {
                self.conditions(a, false, guard, depth - 1, out);
                self.conditions(b, stay, guard, depth - 1, out);
            }
            Some(Op::Bin(Bin::Xor, ..)) => {
                if let Some(v) = self.m.bool_not(cond) {
                    self.conditions(v, !stay, guard, depth - 1, out);
                }
            }
            Some(&Op::Cmp(p, a, b)) if self.m.int_bits(self.m.type_of(a)) == Some(32) => {
                if let Some(p) = if stay { Some(p) } else { invert_int_pred(p) } {
                    out.push((p, a, b));
                    out.extend(swap_int_pred(p).map(|q| (q, b, a)));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::lower::{COMPUTE_PASSES, PIXEL_PASSES, VERTEX_PASSES};

    /// A loop as the lowering writes it: a count that starts at `start`, is stepped by `step` and
    /// goes on while `p` holds of it and the bound. `reads`: the bound is made in the loop.
    /// `ahead`: the test is at the loop's top, and the limit's at the back edge.
    struct Made {
        m: Module,
        guard: V,
        start: V,
        bound: V,
        head: usize,
    }

    fn made(step: u32, p: u8, cap: u32, reads: bool, ahead: bool) -> Made {
        let mut m = Module::default();
        let [entry, head, latch, out, cut] = std::array::from_fn(|_| m.new_block());
        let ty = m.int(32);
        let (z, one, by, cap) = (m.i32(0), m.i32(1), m.i32(step), m.i32(cap));
        // (Two values the module cannot know: what they are is said when it is run.)
        let (start, known) = (m.bin(entry, Bin::Mul, one, one), m.bin(entry, Bin::Mul, one, z));
        m.terminate(entry, Term::Br(head));
        let (ticks, count) = (m.phi(head, ty), m.phi(head, ty));
        let bound = if reads { m.bin(head, Bin::Or, known, known) } else { known };
        let next = m.bin(if ahead { latch } else { head }, Bin::Add, count, by);
        let tested = if ahead { count } else { next };
        let on = m.cmp(head, p, tested, bound);
        let end = if ahead {
            m.terminate(head, Term::CondBr(on, latch, out));
            latch
        } else {
            head
        };
        let tick = m.bin(end, Bin::Add, ticks, one);
        let guard = m.cmp(end, pred::IULT, tick, cap);
        if ahead {
            m.terminate(latch, Term::CondBr(guard, head, cut));
        } else {
            let both = m.bin(head, Bin::And, on, guard);
            m.terminate(head, Term::CondBr(both, head, out));
            m.terminate(latch, Term::Ret);
        }
        m.set_phi(ticks, vec![(z, entry), (tick, end)]);
        m.set_phi(count, vec![(start, entry), (next, end)]);
        m.terminate(out, Term::Ret);
        m.terminate(cut, Term::Ret);
        Made { m, guard, start, bound: known, head }
    }

    /// Runs it: the passes it makes.
    fn run(l: &Made, start: u32, bound: u32) -> u32 {
        let m = &l.m;
        let mut values = vec![0u32; m.insts.len()];
        let of = |values: &[u32], v: V| match v {
            V::Inst(i) => values[i as usize],
            _ => m.int_k(v).unwrap().1 as u32,
        };
        let (mut b, mut from, mut passes) = (0, usize::MAX, 0);
        loop {
            let joins: Vec<(u32, u32)> = m.blocks[b].phis.iter().map(|&i| {
                let Op::Phi(all) = &m.insts[i as usize].op else { panic!() };
                (i, of(&values, all.iter().find(|e| e.1 == from).unwrap().0))
            }).collect();
            joins.into_iter().for_each(|(i, v)| values[i as usize] = v);
            passes += u32::from(b == l.head);
            for &i in &m.blocks[b].body {
                values[i as usize] = match m.insts[i as usize].op {
                    _ if V::Inst(i) == l.start => start,
                    _ if V::Inst(i) == l.bound => bound,
                    Op::Bin(op, x, y) => {
                        let (x, y) = (of(&values, x), of(&values, y));
                        match op {
                            Bin::Add => x.wrapping_add(y),
                            Bin::Sub => x.wrapping_sub(y),
                            Bin::And => x & y,
                            Bin::Or => x | y,
                            _ => panic!("no such operation here"),
                        }
                    }
                    Op::Cmp(p, x, y) => {
                        let (x, y) = (of(&values, x), of(&values, y));
                        u32::from(match p {
                            pred::EQ => x == y,
                            pred::NE => x != y,
                            pred::IULT => x < y,
                            pred::IULE => x <= y,
                            pred::IUGT => x > y,
                            pred::IUGE => x >= y,
                            pred::SLT => (x as i32) < y as i32,
                            pred::SLE => x as i32 <= y as i32,
                            pred::SGT => x as i32 > y as i32,
                            pred::SGE => x as i32 >= y as i32,
                            _ => panic!("no such test here"),
                        })
                    }
                    Op::Select(c, x, y) => if of(&values, c) != 0 { of(&values, x) } else { of(&values, y) },
                    _ => panic!("nothing else stands here"),
                };
            }
            let to = match m.blocks[b].term.unwrap() {
                Term::Br(to) => to,
                Term::CondBr(c, yes, no) => if of(&values, c) != 0 { yes } else { no },
                _ => return passes,
            };
            (from, b) = (b, to);
            assert!(passes < 200_000, "it does not end");
        }
    }

    /// The passes the title's own loop makes, as far as they are counted.
    fn titles(step: u32, p: u8, ahead: bool, start: u32, bound: u32) -> Option<u32> {
        let holds = |x: u32| match p {
            pred::NE => x != bound,
            pred::IULT => x < bound,
            pred::IULE => x <= bound,
            pred::IUGT => x > bound,
            pred::SLT => (x as i32) < bound as i32,
            pred::SGT => x as i32 > bound as i32,
            pred::SGE => x as i32 >= bound as i32,
            _ => panic!("no such test here"),
        };
        let mut x = start;
        for n in 1..150_000 {
            if !ahead {
                x = x.wrapping_add(step);
            }
            if !holds(x) {
                return Some(n);
            }
            if ahead {
                x = x.wrapping_add(step);
            }
        }
        None
    }

    #[test]
    fn a_loop_that_says_its_passes_makes_all_of_them() {
        let mut asked = 0;
        for cap in [PIXEL_PASSES, VERTEX_PASSES, COMPUTE_PASSES] {
            let most = believed(cap).unwrap();
            for (step, p) in [(1, pred::IULT), (1, pred::IULE), (1, pred::NE), (1, pred::SLT), (4, pred::IULT), (1u32.wrapping_neg(), pred::SGT), (1u32.wrapping_neg(), pred::NE), (3u32.wrapping_neg(), pred::SGE)] {
                for ahead in [false, true] {
                    let mut l = made(step, p, cap, false, ahead);
                    assert_eq!(l.m.let_told_loops_run(&[l.guard]), 1);
                    asked += 1;
                    let by = (step as i32).unsigned_abs();
                    for n in [1, 2, cap - 1, cap, cap + 1, cap + 2, 3 * cap, most - 1, most] {
                        let (start, bound) = if (step as i32) > 0 { (7, 7 + n * by) } else { (n * by, 0) };
                        let want = titles(step, p, ahead, start, bound).unwrap();
                        assert_eq!(run(&l, start, bound), want, "cap {cap} step {step} test {p} ahead {ahead} n {n}");
                    }
                }
            }
        }
        assert_eq!(asked, 48);
    }

    #[test]
    fn a_loop_that_says_nonsense_is_stopped_at_the_limit() {
        for cap in [PIXEL_PASSES, VERTEX_PASSES, COMPUTE_PASSES] {
            let most = believed(cap).unwrap();
            for ahead in [false, true] {
                let mut up = made(1, pred::IULT, cap, false, ahead);
                up.m.let_told_loops_run(&[up.guard]);
                // A place in memory, a float, everything set, and one more than is believed.
                for bound in [0x7ff6_1234, 1f32.to_bits(), u32::MAX, most + 2] {
                    assert_eq!(run(&up, 0, bound), cap, "{bound:#x}");
                }
                // No bound yet: one pass where it is tested behind it, the loop's own end.
                assert_eq!(run(&up, 0, 0), 1);
                let mut until = made(1, pred::NE, cap, false, ahead);
                until.m.let_told_loops_run(&[until.guard]);
                // (It has gone by its end already: four billion passes of the title's.)
                assert_eq!(run(&until, 5, 3), cap);
                assert_eq!(run(&until, 0, 0), if ahead { 1 } else { cap });
            }
        }
    }

    #[test]
    fn a_step_that_misses_its_end_is_not_asked_and_no_pass_is_run_twice() {
        // Never met, or the wrong way round: these say nothing.
        for (step, p) in [(2, pred::NE), (1, pred::IUGT), (1u32.wrapping_neg(), pred::IULT), (0, pred::IULT), (LONGEST + 1, pred::IULT), (1, pred::EQ)] {
            let mut l = made(step, p, PIXEL_PASSES, false, false);
            assert_eq!(l.m.let_told_loops_run(&[l.guard]), 0, "step {step} test {p}");
        }
        // A limit somebody named (`LARP_SHADER_LOOP_LIMIT`) is theirs.
        let mut named = made(1, pred::IULT, 64, false, false);
        assert_eq!(named.m.let_told_loops_run(&[named.guard]), 0);
    }

    #[test]
    fn a_bound_read_in_the_loop_is_asked_at_the_limits_test_and_still_ends() {
        for (cap, asks) in [(PIXEL_PASSES, 1), (VERTEX_PASSES, 1), (COMPUTE_PASSES, 0)] {
            for ahead in [false, true] {
                let mut l = made(1, pred::IULT, cap, true, ahead);
                assert_eq!(l.m.let_told_loops_run(&[l.guard]), asks);
                for n in [0, 1, cap - 1, cap, cap + 1, 4 * cap, 4096] {
                    let want = titles(1, pred::IULT, ahead, 0, n).unwrap();
                    let whole = if asks == 1 { want } else { want.min(cap) };
                    assert_eq!(run(&l, 0, n), whole, "cap {cap} ahead {ahead} n {n}");
                }
                if asks == 1 {
                    assert!(run(&l, 0, u32::MAX) <= cap);
                }
            }
        }
    }

    #[test]
    fn the_titles_own_test_that_looks_like_a_limit_stays() {
        // `i < 128` of the title's, beside a limit of 128 that counts alike.
        let mut l = made(1, pred::IULT, PIXEL_PASSES, false, false);
        let before = l.m.insts.len();
        assert_eq!(l.m.let_told_loops_run(&[]), 0);
        assert_eq!(l.m.insts.len(), before);
        assert_eq!(l.m.let_told_loops_run(&[l.guard]), 1);
        let on = l.m.blocks[l.head].body.iter().copied().find(|&i| matches!(l.m.insts[i as usize].op, Op::Cmp(..))).unwrap();
        assert!(matches!(l.m.insts[on as usize].op, Op::Cmp(_, _, b) if b == l.bound));
    }

    #[test]
    fn a_limit_that_asks_is_still_taken_off_where_the_bound_is_small() {
        // `i != n & 63`: proven by the pass behind this one, whose proof takes the lower limit.
        let mut l = made(1, pred::IULT, PIXEL_PASSES, false, false);
        let sixty = l.m.i32(63);
        let small = l.m.bin(0, Bin::And, l.bound, sixty);
        let on = l.m.blocks[l.head].body.iter().copied().find(|&i| matches!(l.m.insts[i as usize].op, Op::Cmp(..))).unwrap();
        let Op::Cmp(_, _, b) = &mut l.m.insts[on as usize].op else { panic!() };
        *b = small;
        let zero = l.m.i32(0);
        for i in l.m.blocks[l.head].phis.clone() {
            let Op::Phi(all) = &mut l.m.insts[i as usize].op else { panic!() };
            all[0].0 = zero;
        }
        assert_eq!(l.m.let_told_loops_run(&[l.guard]), 1);
        assert!(l.m.strip_bounded_loop_guards());
        assert!(matches!(l.m.blocks[l.head].term, Some(Term::CondBr(c, ..)) if c == V::Inst(on)));
    }
}
