//! Fewer group barriers where the two host waves of a console wave exchange values.
//!
//! A console wave of 64 lanes on a host of 32-lane waves is two host waves, which give each other
//! what a wave-wide value needs through group memory (`lower::Lower::exchange_halves`): each
//! stores its own, the group meets, both load. The lowering then has the group meet a second time,
//! so that the dwords are not written again before both have read them. That second barrier is
//! only needed where the same dwords may be written again with no other barrier in between; the
//! exchanges take their dwords by turns ([`SETS`]), so mostly they are not.
//!
//! Two steps, over the exchanges the lowering noted ([`Meet`]):
//! - [`Module::join_meets`]: two exchanges in a row in one block, the second of which gives
//!   nothing made of what the first got, meet once: the first one's loads, and what is
//!   computed from them, go behind the second one's barrier.
//! - [`Module::single_meets`]: the second barrier goes where no store to the exchange's dwords
//!   is reached from it before another group barrier.
//!
//! Why that is exact. Every thread of the group passes the same barriers in the same order (the
//! lowering exchanges only where every lane is; what it had before relies on it too). A dword is
//! read behind the exchange's first barrier and ahead of the next barrier the thread passes. A
//! store to it by another thread is, by the walk, behind some later barrier of that thread, which
//! it cannot leave before the reader has come to it, past its read. Group memory of the title's
//! own is not touched between the two barriers, and accesses to it on both sides stay on the two
//! sides of the first.
//!
//! What it is worth: an RTX 3060 at full clock and full load drew two thirds of its power, that
//! is, it waited; a quarter of a frame went to programs with 5 to 424 of these barriers.

use super::{Attr, Module, Op, V, for_each_operand};

/// How many sets of dwords the exchanges of a program take by turns.
pub(crate) const SETS: u32 = 8;

/// One exchange: a barrier behind its stores, and one behind its loads.
#[derive(Debug, Clone)]
pub(crate) struct Meet {
    /// The barrier the values cross at.
    pub first: V,
    /// The barrier ahead of the next use of the dwords; gone once left out.
    pub second: Option<V>,
    pub stores: Vec<V>,
    pub loads: Vec<V>,
    /// The sets of dwords it uses, a bit each.
    pub sets: u64,
}

const BARRIER: i64 = 80;

impl Module {
    /// Whether instruction `i` is a barrier every thread of the group waits at.
    fn meets_group(&self, i: u32) -> bool {
        let Op::Call(f, args) = &self.insts[i as usize].op else { return false };
        self.funcs[*f as usize].name.starts_with("dx.op.barrier")
            && args.first().and_then(|&v| self.int_value(v)) == Some(BARRIER)
            && args.get(1).and_then(|&v| self.int_value(v)).is_none_or(|mode| mode & 1 != 0)
    }

    /// Whether instruction `i` may go behind a group barrier of its block: a value made of its
    /// operands and, for a wave operation, of the lanes that run the block, the same behind it.
    fn moves(&self, i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) | Op::Gep(..) => true,
            Op::Call(f, _) => {
                let f = &self.funcs[*f as usize];
                f.attr == Some(Attr::ReadNone) || f.name.starts_with("dx.op.wave")
            }
            _ => false,
        }
    }

    /// Whether instruction `i` may stand ahead of a barrier it stood behind: as [`Self::moves`],
    /// or a read of a resource (the barrier is the lowering's own and orders group memory alone).
    fn stays_ahead(&self, i: u32) -> bool {
        self.moves(i)
            || matches!(&self.insts[i as usize].op, Op::Call(f, _) if self.funcs[*f as usize].attr == Some(Attr::ReadOnly))
    }

    /// Joins exchanges that follow each other in a block (the module's notes). How many.
    pub(crate) fn join_meets(&mut self, meets: &mut Vec<Meet>) -> usize {
        use std::collections::{HashMap, HashSet};
        let id = |v: V| match v {
            V::Inst(i) => i,
            _ => u32::MAX,
        };
        let mut firsts: HashMap<u32, usize> = meets.iter().enumerate().map(|(n, m)| (id(m.first), n)).collect();
        let mut gone = vec![false; meets.len()];
        let mut joined = 0;
        for b in 0..self.blocks.len() {
            loop {
                let body = &self.blocks[b].body;
                let at: Vec<(usize, usize)> =
                    body.iter().enumerate().filter_map(|(p, i)| firsts.get(i).map(|&n| (p, n))).collect();
                let mut new: Option<(Vec<u32>, usize, usize)> = None;
                for pair in at.windows(2) {
                    let [(from, x), (to, y)] = [pair[0], pair[1]];
                    let (a, c) = (&meets[x], &meets[y]);
                    let Some(second) = a.second else { continue };
                    if a.sets & c.sets != 0 {
                        continue;
                    }
                    let loads: HashSet<u32> = a.loads.iter().map(|&v| id(v)).collect();
                    let stores: HashSet<u32> = c.stores.iter().map(|&v| id(v)).collect();
                    let (mut ahead, mut behind) = (Vec::new(), Vec::new());
                    let mut made: HashSet<u32> = HashSet::new();
                    let mut fits = true;
                    let mut seen = [0usize; 2];
                    for &i in &body[from + 1..to] {
                        if i == id(second) {
                            continue;
                        }
                        if loads.contains(&i) {
                            seen[0] += 1;
                            made.insert(i);
                            behind.push(i);
                            continue;
                        }
                        let mut of = false;
                        for_each_operand(&self.insts[i as usize].op, |v| of |= made.contains(&id(v)));
                        if stores.contains(&i) {
                            seen[1] += 1;
                            fits &= !of;
                            ahead.push(i);
                        } else if of {
                            fits &= self.moves(i);
                            made.insert(i);
                            behind.push(i);
                        } else {
                            fits &= self.stays_ahead(i);
                            ahead.push(i);
                        }
                        if !fits {
                            break;
                        }
                    }
                    // (Every load of the first and every store of the second lies there.)
                    if !fits || seen != [loads.len(), stores.len()] {
                        continue;
                    }
                    let mut order = body[..from].to_vec();
                    order.extend(ahead);
                    order.push(body[to]);
                    order.extend(behind);
                    order.extend(&body[to + 1..]);
                    new = Some((order, x, y));
                    break;
                }
                let Some((order, x, y)) = new else { break };
                self.blocks[b].body = order;
                let a = meets[x].clone();
                firsts.remove(&id(a.first));
                gone[x] = true;
                let c = &mut meets[y];
                c.sets |= a.sets;
                c.stores.extend(a.stores);
                c.loads.extend(a.loads);
                joined += 1;
            }
        }
        let mut n = 0;
        meets.retain(|_| {
            n += 1;
            !gone[n - 1]
        });
        joined
    }

    /// Leaves out the second barriers nothing needs (the module's notes). How many.
    pub(crate) fn single_meets(&mut self, meets: &mut [Meet]) -> usize {
        use std::collections::{HashMap, HashSet};
        let mut stores: HashMap<V, u64> = HashMap::new();
        for m in meets.iter() {
            for &s in &m.stores {
                *stores.entry(s).or_default() |= m.sets;
            }
        }
        let place: HashMap<u32, (usize, usize)> = self
            .blocks
            .iter()
            .enumerate()
            .flat_map(|(b, k)| k.body.iter().enumerate().map(move |(p, &i)| (i, (b, p))))
            .collect();
        let mut out: HashSet<u32> = HashSet::new();
        for m in meets.iter_mut() {
            let Some(V::Inst(second)) = m.second else { continue };
            let Some(&(b, p)) = place.get(&second) else { continue };
            let mut met = 0;
            let mut seen = HashSet::new();
            // (The block it stands in may be come to again, from its start.)
            let mut open = vec![(b, p + 1)];
            while let Some((b, from)) = open.pop() {
                let mut on = true;
                for &i in &self.blocks[b].body[from..] {
                    if let Some(&sets) = stores.get(&V::Inst(i)) {
                        met |= sets;
                    }
                    if self.meets_group(i) {
                        on = false;
                        break;
                    }
                }
                if on {
                    open.extend(self.successors(b).iter().filter(|&&s| seen.insert(s)).map(|&s| (s, 0)));
                }
            }
            if met & m.sets == 0 {
                out.insert(second);
                m.second = None;
            }
        }
        for b in &mut self.blocks {
            b.body.retain(|i| !out.contains(i));
        }
        out.len()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Attr, Bin, Module, Term, V, pred};
    use super::{Meet, SETS};

    /// A program of exchanges: group memory of `SETS` dwords, and the barrier.
    struct Made {
        m: Module,
        lds: V,
        sync: V,
        meets: Vec<Meet>,
    }

    impl Made {
        fn new() -> Self {
            let mut m = Module::default();
            let (void, i32t) = (m.void(), m.int(32));
            let ty = m.func_ty(void, vec![i32t, i32t]);
            m.ptr(ty);
            let sync = m.function("dx.op.barrier", ty, Some(Attr::NoDuplicate), false);
            let array = m.array(SETS, i32t);
            m.ptr_in(array, 3);
            m.ptr_in(i32t, 3);
            let lds = m.global("lds", array, 3);
            Made { m, lds, sync, meets: Vec::new() }
        }

        fn meet(&mut self, b: usize) -> V {
            let (code, mode) = (self.m.i32(80), self.m.i32(9));
            self.m.call(b, self.sync, vec![code, mode])
        }

        fn exchange(&mut self, b: usize, set: u32, x: V) -> V {
            let k = self.m.i32(set);
            let at = self.m.element(b, self.lds, k);
            self.m.store(b, at, x);
            let store = V::Inst(*self.m.blocks[b].body.last().unwrap());
            let first = self.meet(b);
            let got = self.m.load(b, at);
            let second = Some(self.meet(b));
            self.meets.push(Meet { first, second, stores: vec![store], loads: vec![got], sets: 1 << set });
            got
        }

        fn barriers(&self) -> usize {
            self.m.blocks.iter().flat_map(|b| &b.body).filter(|&&i| self.m.meets_group(i)).count()
        }

        /// Every value of a block is made ahead of its use there.
        fn in_order(&self) {
            for b in &self.m.blocks {
                let at = |i: u32| b.body.iter().position(|&x| x == i);
                for (p, &i) in b.body.iter().enumerate() {
                    super::for_each_operand(&self.m.insts[i as usize].op, |v| {
                        if let V::Inst(k) = v
                            && let Some(q) = at(k)
                        {
                            assert!(q < p, "{i} uses {k} ahead of it");
                        }
                    });
                }
            }
        }
    }

    #[test]
    fn exchanges_of_values_already_there_meet_once() {
        let mut t = Made::new();
        let b = t.m.new_block();
        let (x, y) = (t.m.i32(5), t.m.i32(6));
        let one = t.exchange(b, 0, x);
        let sum = t.m.bin(b, Bin::Add, one, y);
        let y = t.m.bin(b, Bin::Add, x, y);
        let two = t.exchange(b, 1, y);
        t.m.bin(b, Bin::Add, sum, two);
        t.m.terminate(b, Term::Ret);
        let mut meets = std::mem::take(&mut t.meets);
        assert_eq!(t.m.join_meets(&mut meets), 1);
        assert_eq!((meets.len(), meets[0].sets), (1, 3));
        assert_eq!(t.m.single_meets(&mut meets), 1);
        assert_eq!(t.barriers(), 1);
        t.in_order();
    }

    #[test]
    fn what_the_second_gives_is_made_of_what_the_first_got() {
        let mut t = Made::new();
        let b = t.m.new_block();
        let x = t.m.i32(5);
        let one = t.exchange(b, 0, x);
        t.exchange(b, 1, one);
        t.m.terminate(b, Term::Ret);
        let mut meets = std::mem::take(&mut t.meets);
        assert_eq!(t.m.join_meets(&mut meets), 0);
        // (One barrier each is still enough.)
        assert_eq!(t.m.single_meets(&mut meets), 2);
        assert_eq!(t.barriers(), 2);
        t.in_order();
    }

    #[test]
    fn the_same_dwords_written_again_keep_the_barrier() {
        let mut t = Made::new();
        let b = t.m.new_block();
        let x = t.m.i32(5);
        let one = t.exchange(b, 0, x);
        t.exchange(b, 0, one);
        t.m.terminate(b, Term::Ret);
        let mut meets = std::mem::take(&mut t.meets);
        assert_eq!(t.m.join_meets(&mut meets), 0);
        assert_eq!(t.m.single_meets(&mut meets), 1);
        assert_eq!(t.barriers(), 3);
    }

    /// A loop of one exchange writes its dwords again with no barrier but its own second one
    /// between; of two, each has the other's.
    #[test]
    fn a_loop_of_one_exchange_keeps_its_barrier() {
        for (count, left) in [(1u32, 2usize), (2, 2), (3, 3)] {
            let mut t = Made::new();
            let [entry, body, out] = [(); 3].map(|()| t.m.new_block());
            t.m.terminate(entry, Term::Br(body));
            let mut x = t.m.i32(5);
            for set in 0..count {
                x = t.exchange(body, set, x);
            }
            let zero = t.m.i32(0);
            let again = t.m.cmp(body, pred::NE, x, zero);
            t.m.terminate(body, Term::CondBr(again, body, out));
            t.m.terminate(out, Term::Ret);
            let mut meets = std::mem::take(&mut t.meets);
            t.m.join_meets(&mut meets);
            t.m.single_meets(&mut meets);
            assert_eq!(t.barriers(), left, "{count} exchanges");
        }
    }

    /// A store of the title's to group memory between two exchanges keeps its side of both.
    #[test]
    fn group_memory_of_the_titles_is_not_crossed() {
        let mut t = Made::new();
        let b = t.m.new_block();
        let (x, y) = (t.m.i32(5), t.m.i32(6));
        t.exchange(b, 0, x);
        let k = t.m.i32(7);
        let at = t.m.element(b, t.lds, k);
        t.m.store(b, at, y);
        t.exchange(b, 1, y);
        t.m.terminate(b, Term::Ret);
        let mut meets = std::mem::take(&mut t.meets);
        assert_eq!(t.m.join_meets(&mut meets), 0);
        assert_eq!(t.m.single_meets(&mut meets), 2);
        assert_eq!(t.barriers(), 2);
    }
}
