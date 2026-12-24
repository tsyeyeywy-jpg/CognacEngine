//! Work whose result every lane of a wave throws away is not run ([`Module::skip_private_work`]).
//!
//! The console's compiler makes both sides of a choice and picks one (`v_cndmask_b32`) where it
//! holds that cheaper than a branch: its wave has 64 lanes that seldom agree. Where all lanes of
//! the host's wave pick the other side (a light out of reach, a shadow map not asked for), what
//! was made for the side not taken, texture and buffer reads among it, is for nothing. Here the
//! instructions only such picks use move into a block the wave enters when any of its lanes takes
//! their side (`waveAnyTrue`); inside it each lane picks as before.
//!
//! Exact: what moves has no effect and no result but the picks'; it is made from the same values
//! after the same writes (nothing that writes, and no wave operation, lies between where it was
//! and where it goes); a lane whose side it is not gets the other side's value both ways. Whether
//! it is faster hangs on how alike the lanes of a wave are, so it is one of the forms the runtime
//! has the card choose between (`larp-gpu`, `pipeline/forms.rs`) and no part of any other
//! translation.
//!
//! Compute only: in a pixel program the vote does not see helper lanes, and derivatives would
//! read what was skipped.
//!
//! After `guarded.rs` of VIctory Suspect 1.2.0 (GPL-3.0-or-later), which has it from
//! @frizzynero's Whiskey v0.1.1.

use super::{Attr, Bin, Effect, FxHashMap, Inst, Module, Op, Term, TypeDef, V, for_each_operand, successors};

/// The least that is worth a vote and a branch: in the measure of [`Module::movable`], and with a
/// texture read, three reads of memory or this many instructions.
const LEAST_COST: u32 = 24;
const LEAST_INSTS: usize = 18;
/// Picks of one condition taken together, instructions looked back over, blocks made a program.
const MOST_PICKS: usize = 16;
const LOOK_BACK: usize = 192;
const MOST_SKIPS: usize = 16;
const MOST_BLOCKS: usize = 2048;

struct Skip {
    condition: V,
    /// The side the moved instructions are for.
    side: bool,
    picks: std::ops::Range<usize>,
    moved: Vec<u32>,
}

impl Module {
    /// Moves what only one side of a pick needs into a block of its own; how many were made.
    pub(crate) fn skip_private_work(&mut self) -> usize {
        if self.blocks.len() > MOST_BLOCKS {
            return 0;
        }
        let effects = self.effects();
        let mut uses = vec![0usize; self.insts.len()];
        for block in &self.blocks {
            for &id in block.phis.iter().chain(&block.body) {
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(i) = v {
                        uses[i as usize] += 1;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(i), ..)) = block.term {
                uses[i as usize] += 1;
            }
        }
        let mut made = 0;
        for b in 0..self.blocks.len() {
            if made == MOST_SKIPS {
                break;
            }
            if self.blocks[b].term.is_none() {
                continue;
            }
            if let Some(skip) = self.dearest_skip(b, &uses, &effects) {
                self.take_apart(b, skip);
                made += 1;
            }
        }
        made
    }

    /// The picks of block `b` whose one side costs the most to make, if any is worth a block.
    fn dearest_skip(&self, b: usize, uses: &[usize], effects: &[Effect]) -> Option<Skip> {
        let body = &self.blocks[b].body;
        let mut best: Option<(u32, Skip)> = None;
        let mut start = 0;
        while start < body.len() {
            let Op::Select(condition @ V::Inst(_), ..) = self.insts[body[start] as usize].op else {
                start += 1;
                continue;
            };
            let same = |id: &u32| matches!(self.insts[*id as usize].op, Op::Select(c, ..) if c == condition);
            let end = start + body[start..].iter().take(MOST_PICKS).take_while(|id| same(id)).count();
            let joins = |id: &u32| {
                let ty = self.insts[*id as usize].ty;
                matches!(self.types[ty.0 as usize], TypeDef::Int(32) | TypeDef::Int(1) | TypeDef::Float)
            };
            if body[start..end].iter().all(joins) {
                for side in [true, false] {
                    if let Some((cost, moved)) = self.private_to(body, start..end, side, uses, effects)
                        && best.as_ref().is_none_or(|(c, _)| cost > *c)
                    {
                        best = Some((cost, Skip { condition, side, picks: start..end, moved }));
                    }
                }
            }
            start = end;
        }
        best.map(|(_, skip)| skip)
    }

    /// What `id` costs, and whether it reads a texture or other memory; `None` for what may not
    /// move: effects, wave and quad operations, derivatives, shared memory, anything unknown.
    fn movable(&self, id: u32, effects: &[Effect]) -> Option<(u32, bool, bool)> {
        if matches!(self.class(effects, id), Effect::Writes | Effect::Lanes) {
            return None;
        }
        let Op::Call(f, args) = &self.insts[id as usize].op else {
            return match self.insts[id as usize].op {
                Op::Bin(Bin::SDiv | Bin::UDiv | Bin::URem, ..) => Some((2, false, false)),
                Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Extract(..) | Op::Select(..) => Some((1, false, false)),
                _ => None,
            };
        };
        let name = self.funcs[*f as usize].name.strip_prefix("dx.op.")?;
        // (the overload: `.f32`, `.i32`)
        match name.split('.').next()? {
            "textureLoad" | "sampleLevel" | "sampleCmpLevelZero" | "textureGather" | "textureGatherCmp" => {
                Some((10, true, true))
            }
            "rawBufferLoad" | "bufferLoad" => Some((4, false, true)),
            "cbufferLoadLegacy" => Some((2, false, true)),
            "createHandleFromBinding" | "createHandleFromHeap" | "annotateHandle" | "getDimensions" => {
                Some((1, false, false))
            }
            "dot2" | "dot3" | "dot4" => Some((2, false, false)),
            "unary" => {
                // 83 to 86 are the derivatives; 12 to 25 the functions a slower unit works out.
                let code = args.first().and_then(|&v| self.int_k(v)).map(|(_, k)| k)?;
                (!(83..=86).contains(&code)).then(|| (1 + u32::from((12..=25).contains(&code)), false, false))
            }
            "tertiary" => Some((2, false, false)),
            "binary" | "unaryBits" | "isSpecialFloat" | "legacyF16ToF32" | "legacyF32ToF16" => Some((1, false, false)),
            _ => None,
        }
    }

    /// The instructions before `picks` that nothing uses but their `side`, in order, and what they
    /// cost; `None` if that is not worth a block.
    fn private_to(
        &self,
        body: &[u32],
        picks: std::ops::Range<usize>,
        side: bool,
        uses: &[usize],
        effects: &[Effect],
    ) -> Option<(u32, Vec<u32>)> {
        let mut needed: FxHashMap<u32, usize> = FxHashMap::default();
        for &id in &body[picks.clone()] {
            let Op::Select(_, t, f) = self.insts[id as usize].op else { return None };
            // (All picks of a block become joins side by side: none may take another's result.)
            if [t, f].iter().any(|v| matches!(v, V::Inst(i) if body[picks.clone()].contains(i))) {
                return None;
            }
            if let V::Inst(i) = if side { t } else { f } {
                *needed.entry(i).or_default() += 1;
            }
        }
        let (mut moved, mut cost, mut textures, mut reads) = (Vec::new(), 0u32, 0, 0);
        for &id in body[..picks.start].iter().rev().take(LOOK_BACK) {
            // (Nothing moves past what may not move: a read stays behind the same writes.)
            let Some((its, texture, read)) = self.movable(id, effects) else { break };
            if needed.get(&id) != Some(&uses[id as usize]) {
                continue;
            }
            moved.push(id);
            cost += its;
            textures += u32::from(texture);
            reads += u32::from(read);
            for_each_operand(&self.insts[id as usize].op, |v| {
                if let V::Inst(i) = v {
                    *needed.entry(i).or_default() += 1;
                }
            });
        }
        moved.reverse();
        (cost >= LEAST_COST && (textures > 0 || reads >= 3 || moved.len() >= LEAST_INSTS)).then_some((cost, moved))
    }

    /// Block `b` in three: up to the picks, the moved instructions with the picks as they were,
    /// and what follows, where the picks are joins.
    fn take_apart(&mut self, b: usize, skip: Skip) {
        let (arm, join) = (self.new_block(), self.new_block());
        let mut body = std::mem::take(&mut self.blocks[b].body);
        self.blocks[join].body = body.split_off(skip.picks.end);
        let picks = body.split_off(skip.picks.start);
        let mut moving = skip.moved.iter().copied().peekable();
        body.retain(|id| moving.next_if_eq(id).is_none());
        debug_assert!(moving.next().is_none());
        self.blocks[b].body = body;
        self.blocks[arm].body = skip.moved;
        // What `b` went on to (itself, in a loop of one block) is reached from `join` now.
        let term = self.blocks[b].term.take();
        for &next in successors(term).iter() {
            for at in 0..self.blocks[next].phis.len() {
                let phi = self.blocks[next].phis[at];
                if let Op::Phi(incoming) = &mut self.insts[phi as usize].op {
                    incoming.iter_mut().filter(|(_, from)| *from == b).for_each(|(_, from)| *from = join);
                }
            }
        }
        self.blocks[join].term = term;
        self.blocks[arm].term = Some(Term::Br(join));

        let (i1, i32t) = (self.int(1), self.int(32));
        let taken = if skip.side {
            skip.condition
        } else {
            let yes = self.bool(true);
            self.bin(b, Bin::Xor, skip.condition, yes)
        };
        let sig = self.func_ty(i1, vec![i32t, i1]);
        let vote = self.function("dx.op.waveAnyTrue", sig, Some(Attr::NoUnwind), false);
        let code = self.i32(113);
        let any = self.call(b, vote, vec![code, taken]);
        self.blocks[b].term = Some(Term::CondBr(any, arm, join));
        for &id in &picks {
            let Inst { ty, op: Op::Select(c, t, f) } = self.insts[id as usize] else { unreachable!() };
            let inside = self.insts.len() as u32;
            self.insts.push(Inst { ty, op: Op::Select(c, t, f) });
            self.blocks[arm].body.push(inside);
            let other = if skip.side { f } else { t };
            self.insts[id as usize].op = Op::Phi(vec![(V::Inst(inside), arm), (other, b)]);
        }
        self.blocks[join].phis = picks;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::pred;
    use crate::emit::shader::Shader;

    /// A lane's condition, `steps` instructions of work on a value of memory, then what `last`
    /// makes of the two.
    fn program(steps: usize, last: impl FnOnce(&mut Shader, usize, V, V)) -> Shader {
        let mut s = Shader::new(false);
        let b = s.entry;
        let from = s.m.global("from", s.t.f32, 3);
        let lane = s.op(b, "waveGetLaneIndex", Attr::ReadNone, s.t.i32, 111, &[]);
        let zero = s.m.i32(0);
        let c = s.m.cmp(b, pred::NE, lane, zero);
        let x = s.m.load(b, from);
        let one = s.m.f32(1.0f32.to_bits());
        let mut v = x;
        for _ in 0..steps {
            v = s.op(b, "tertiary.f32", Attr::ReadNone, s.t.f32, 46, &[v, x, one]);
        }
        last(&mut s, b, c, v);
        s
    }

    fn stored(s: &mut Shader, b: usize, name: &str, v: V) {
        let to = s.m.global(name, s.t.f32, 3);
        s.m.store(b, to, v);
    }

    fn votes(s: &Shader, b: usize) -> usize {
        let vote = |id: &&u32| matches!(&s.m.insts[**id as usize].op, Op::Call(f, _) if s.m.funcs[*f as usize].name == "dx.op.waveAnyTrue");
        s.m.blocks[b].body.iter().filter(vote).count()
    }

    #[test]
    fn work_only_one_side_of_the_picks_uses_goes_behind_a_vote() {
        for side in [true, false] {
            let mut s = program(18, |s, b, c, v| {
                let zero = s.m.f32(0);
                let w = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 24, &[v]);
                let pick = |s: &mut Shader, v| if side { s.m.select(b, c, v, zero) } else { s.m.select(b, c, zero, v) };
                let (p, q) = (pick(s, v), pick(s, w));
                stored(s, b, "p", p);
                stored(s, b, "q", q);
                s.m.terminate(b, Term::Ret);
            });
            assert_eq!(s.m.skip_private_work(), 1);
            let (b, arm, join) = (s.entry, 1, 2);
            assert_eq!(votes(&s, b), 1);
            let picks = |b: usize| s.m.blocks[b].body.iter().filter(|&&i| matches!(s.m.insts[i as usize].op, Op::Select(..))).count();
            assert_eq!((picks(b), picks(arm), picks(join)), (0, 2, 0), "each lane still picks, inside");
            assert_eq!(s.m.blocks[arm].body.len(), 18 + 1 + 2);
            assert_eq!(s.m.blocks[join].phis.len(), 2);
            let nots = s.m.blocks[b].body.iter().filter(|&&i| matches!(s.m.insts[i as usize].op, Op::Bin(Bin::Xor, ..))).count();
            assert_eq!(nots, usize::from(!side));
        }
    }

    #[test]
    fn nothing_moves_that_is_cheap_shared_or_behind_a_write_or_a_derivative() {
        let end = |s: &mut Shader, b: usize, c: V, v: V| {
            let zero = s.m.f32(0);
            let p = s.m.select(b, c, v, zero);
            stored(s, b, "p", p);
            s.m.terminate(b, Term::Ret);
        };
        assert_eq!(program(18, end).m.skip_private_work(), 1);
        assert_eq!(program(6, end).m.skip_private_work(), 0, "cheap");
        let shared = |s: &mut Shader, b: usize, c: V, v: V| {
            end(s, b, c, v);
            stored(s, b, "too", v);
        };
        assert_eq!(program(18, shared).m.skip_private_work(), 0, "used elsewhere");
        let behind = |s: &mut Shader, b: usize, c: V, v: V| {
            let two = s.m.f32(2.0f32.to_bits());
            stored(s, b, "side", two);
            end(s, b, c, v);
        };
        assert_eq!(program(18, behind).m.skip_private_work(), 0, "a store between");
        let slope = |s: &mut Shader, b: usize, c: V, v: V| {
            let d = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 83, &[v]);
            end(s, b, c, d);
        };
        assert_eq!(program(18, slope).m.skip_private_work(), 0, "a derivative");
    }

    #[test]
    fn a_loop_of_one_block_goes_round_from_its_new_end() {
        let mut s = Shader::new(false);
        let (entry, round, out) = (s.entry, s.m.new_block(), s.m.new_block());
        let from = s.m.global("from", s.t.f32, 3);
        let x = s.m.load(entry, from);
        let (zero, one, four) = (s.m.i32(0), s.m.i32(1), s.m.i32(4));
        s.m.terminate(entry, Term::Br(round));
        let n = s.m.phi(round, s.t.i32);
        let lane = s.op(round, "waveGetLaneIndex", Attr::ReadNone, s.t.i32, 111, &[]);
        let c = s.m.cmp(round, pred::NE, lane, n);
        let onef = s.m.f32(1.0f32.to_bits());
        let mut v = x;
        for _ in 0..18 {
            v = s.op(round, "tertiary.f32", Attr::ReadNone, s.t.f32, 46, &[v, x, onef]);
        }
        let zerof = s.m.f32(0);
        let p = s.m.select(round, c, v, zerof);
        stored(&mut s, round, "p", p);
        let next = s.m.bin(round, Bin::Add, n, one);
        let more = s.m.cmp(round, pred::NE, next, four);
        s.m.set_phi(n, vec![(zero, entry), (next, round)]);
        s.m.terminate(round, Term::CondBr(more, round, out));
        s.m.terminate(out, Term::Ret);
        assert_eq!(s.m.skip_private_work(), 1);
        let (V::Inst(n), join) = (n, 4) else { unreachable!() };
        let Op::Phi(incoming) = &s.m.insts[n as usize].op else { panic!("the count is no join any more") };
        assert_eq!(*incoming, vec![(zero, entry), (next, join)]);
    }
}
