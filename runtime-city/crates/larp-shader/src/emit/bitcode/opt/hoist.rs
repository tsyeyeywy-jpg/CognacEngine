//! [`HOIST`]: a word of the host's own tables (a view's slot in a table's list, the bytes its
//! raw view begins early) that several branches read, none of them above another, is read once,
//! at the end of the closest block above them all.
//!
//! [`FIXED`](super::FIXED) gives a read the result of one every path to it has run. The lowering
//! makes a view's handle where it is used, so a program of many branches reads the same words in
//! each: the irradiance cache's shading read 78 words at 304 places, and each branch waited for
//! its words before it could ask for its first texel.
//!
//! What runs that did not before is a read of a table through the view the host binds for the
//! stage, at an index made of root constants, constants and other such words. The lists' view
//! has bounds and the lowering stops the index of the other tables at their last word, so the
//! read is one the card may make whatever the index holds, and nothing but the branches that read
//! it anyway takes its result. No other read is moved: a view a branch asks for may be one the
//! title left empty where the branch is not taken.

use super::*;

struct State {
    /// Per instruction: the first one that computes the same.
    canon: Vec<V>,
    /// Per instruction: its block (`usize::MAX`: none).
    home: Vec<usize>,
    /// Per instruction: whether a copy of it may stand where its operands do.
    moves: Vec<bool>,
    up: Vec<usize>,
    depth: Vec<usize>,
    /// Per first instruction: the copies made of it, and their blocks.
    placed: FxHashMap<u32, Vec<(usize, u32)>>,
}

impl State {
    fn above(&self, a: usize, mut b: usize) -> bool {
        while self.depth[b] > self.depth[a] {
            b = self.up[b];
        }
        a == b
    }

    fn closest(&self, mut a: usize, mut b: usize) -> usize {
        while a != b {
            if self.depth[a] >= self.depth[b] {
                a = self.up[a];
            } else {
                b = self.up[b];
            }
        }
        a
    }
}

impl Module {
    /// Whether a copy of `i` may run where the program did not run it: arithmetic without a
    /// fault, a handle of the host's binding, a root constant.
    fn runs_anywhere(&self, i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Bin(op, ..) => matches!(
                op,
                Bin::Add | Bin::Sub | Bin::Mul | Bin::And | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr
            ),
            Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                match name.strip_prefix("dx.op.").unwrap_or(name) {
                    "createHandleFromBinding" | "annotateHandle" | "binary.i32" => true,
                    n if n.starts_with("cbufferLoadLegacy") => args.get(1).is_some_and(|&h| self.bound(h)),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Whether `handle` is one of a binding (not one picked from the view heap).
    fn bound(&self, handle: V) -> bool {
        let V::Inst(i) = handle else { return false };
        match &self.insts[i as usize].op {
            Op::Call(f, args) => match self.funcs[*f as usize].name.as_str() {
                "dx.op.createHandleFromBinding" => true,
                "dx.op.annotateHandle" => args.get(1).is_some_and(|&h| self.bound(h)),
                _ => false,
            },
            _ => false,
        }
    }

    /// `v` for the end of block `at`: itself where it is computed above, else a copy made there.
    fn stand_at(&mut self, v: V, at: usize, st: &mut State, deep: u32) -> Option<V> {
        let V::Inst(i) = v else { return Some(v) };
        let V::Inst(first) = st.canon[i as usize] else { return None };
        if let Some(made) = st.placed.get(&first)
            && let Some(&(_, copy)) = made.iter().find(|&&(b, _)| st.above(b, at))
        {
            return Some(V::Inst(copy));
        }
        let home = st.home[i as usize];
        if home != usize::MAX && st.above(home, at) {
            return Some(v);
        }
        if deep == 0 || !st.moves[i as usize] {
            return None;
        }
        let mut op = self.insts[i as usize].op.clone();
        let mut operands = Vec::new();
        for_each_operand(&op, |o| operands.push(o));
        let mut stand = Vec::with_capacity(operands.len());
        for o in operands {
            stand.push(self.stand_at(o, at, st, deep - 1)?);
        }
        let mut next = stand.into_iter();
        map_operands(&mut op, |o| next.next().unwrap_or(o));
        let copy = self.insts.len() as u32;
        let ty = self.insts[i as usize].ty;
        self.insts.push(Inst { ty, op });
        self.blocks[at].body.push(copy);
        st.canon.push(V::Inst(first));
        st.home.push(at);
        st.moves.push(true);
        st.placed.entry(first).or_default().push((at, copy));
        Some(V::Inst(copy))
    }

    /// Reads the tables' words that branches share above them (the module's notes). How many
    /// reads went.
    pub(super) fn hoist_tables(&mut self, effects: &[Effect]) -> usize {
        if self.blocks.len() < 3 {
            return 0;
        }
        let tree = self.dominator_tree();
        let mut st = State {
            canon: (0..self.insts.len() as u32).map(V::Inst).collect(),
            home: vec![usize::MAX; self.insts.len()],
            moves: vec![false; self.insts.len()],
            up: vec![0; self.blocks.len()],
            depth: vec![0; self.blocks.len()],
            placed: FxHashMap::default(),
        };
        // (A block's dominator comes before it in the order.)
        for &b in &tree.order {
            for &c in &tree.children[b] {
                (st.up[c], st.depth[c]) = (b, st.depth[b] + 1);
            }
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                st.home[i as usize] = b;
            }
        }
        let ff = self.fixed_funcs();
        let kinds = self.heap_index_kinds();
        let mut same = self.insts.clone();
        let mut set = InstSet::default();
        let mut groups: Vec<Vec<u32>> = Vec::new();
        let mut group_of: FxHashMap<(V, u8), usize> = FxHashMap::default();
        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                let table = match self.class(effects, i) {
                    Effect::Pure => false,
                    Effect::Reads if self.fixed_read(i, false, &ff) => true,
                    _ => continue,
                };
                map_operands(&mut same[i as usize].op, |v| match v {
                    V::Inst(k) => st.canon[k as usize],
                    _ => v,
                });
                if let Lookup::Hit(first) = set.get_or_insert(&same, &self.types, i) {
                    st.canon[i as usize] = first;
                }
                st.moves[i as usize] = table || self.runs_anywhere(i);
                if table {
                    // (Two that index handles of different kinds stay two: `heap_index_kinds`.)
                    let g = *group_of.entry((st.canon[i as usize], kinds[i as usize])).or_insert_with(|| {
                        groups.push(Vec::new());
                        groups.len() - 1
                    });
                    groups[g].push(i);
                }
            }
        }
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut gone = 0;
        for group in groups.iter().filter(|g| g.len() > 1) {
            let at = group[1..].iter().fold(st.home[group[0] as usize], |b, &i| st.closest(b, st.home[i as usize]));
            // (One that stands above the others is `FIXED`'s to give.)
            if group.iter().any(|&i| st.home[i as usize] == at) {
                continue;
            }
            let Some(v) = self.stand_at(V::Inst(group[0]), at, &mut st, 24) else { continue };
            for &i in group {
                repl[i as usize] = Some(v);
            }
            gone += group.len() - 1;
        }
        if gone == 0 {
            return 0;
        }
        repl.resize(self.insts.len(), None);
        let (blocks, insts) = (&mut self.blocks, &mut self.insts);
        for blk in blocks {
            blk.body.retain(|&i| repl[i as usize].is_none());
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The buffer reads by block of a program that goes one of two ways and meets again, each
    /// way reading word `at[k]` of the binding `t<slot>` in the space of the host's tables;
    /// `below`: of a word the way reads from there first.
    fn reads(slot: u8, at: [u32; 2], below: bool) -> Vec<usize> {
        let mut m = Module::default();
        let (i32t, i8t, i1, void) = (m.int(32), m.int(8), m.int(1), m.void());
        let ptr = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let mut declare = |name: &str, ret, params: Vec<_>, attr| {
            let ty = m.func_ty(ret, params);
            m.ptr(ty);
            m.function(name, ty, Some(attr), false)
        };
        let from_binding = declare("dx.op.createHandleFromBinding", handle_ty, vec![i32t, bind_ty, i32t, i1], Attr::ReadNone);
        let annotate = declare("dx.op.annotateHandle", handle_ty, vec![i32t, handle_ty, props_ty], Attr::ReadNone);
        let load = declare("dx.op.rawBufferLoad.i32", i32t, vec![i32t, handle_ty, i32t], Attr::ReadOnly);
        let lane = declare("dx.op.threadId.i32", i32t, vec![i32t], Attr::ReadNone);
        let sink = declare("dx.op.storeOutput.i32", void, vec![i32t, i32t], Attr::NoUnwind);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let [entry, left, right, join] = [(); 4].map(|()| m.new_block());
        let (zero, kind, no) = (m.i32(0), m.i32(11), m.bool(false));
        let (range, space, class) = (m.i32(u32::from(slot)), m.i32(u32::from(ROOT_CBV_SPACE)), m.i8(0));
        let bind = m.aggregate(bind_ty, &[range, range, space, class]);
        let props = m.aggregate(props_ty, &[kind, zero]);
        let x = m.call(entry, lane, vec![zero]);
        let c = m.cmp(entry, pred::EQ, x, zero);
        m.terminate(entry, Term::CondBr(c, left, right));
        for (b, at) in [left, right].into_iter().zip(at) {
            let raw = m.call(b, from_binding, vec![zero, bind, range, no]);
            let handle = m.call(b, annotate, vec![zero, raw, props]);
            let mut place = m.i32(at);
            if below {
                let word = m.call(b, load, vec![zero, handle, place]);
                let two = m.i32(2);
                place = m.bin(b, Bin::Shl, word, two);
            }
            let word = m.call(b, load, vec![zero, handle, place]);
            m.call(b, sink, vec![zero, word]);
            m.terminate(b, Term::Br(join));
        }
        m.terminate(join, Term::Ret);
        m.optimise(REUSE | FIXED | DEAD | HOIST);
        let is_load = |i: u32| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name.contains("Load"));
        m.blocks.iter().map(|b| b.body.iter().filter(|&&i| is_load(i)).count()).collect()
    }

    #[test]
    fn a_table_word_two_ways_read_is_read_above_them() {
        assert_eq!(reads(SLOT_TABLES, [16, 16], false), [1, 0, 0, 0]);
        // Another word each: both stay.
        assert_eq!(reads(SLOT_TABLES, [16, 20], false), [0, 1, 1, 0]);
        // A word at the place another one names goes with it.
        assert_eq!(reads(SLOT_SHIFTS, [16, 16], true), [2, 0, 0, 0]);
        // Not one of the host's tables: read where it was.
        assert_eq!(reads(7, [16, 16], false), [0, 1, 1, 0]);
    }
}
