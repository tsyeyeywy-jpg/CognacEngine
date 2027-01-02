//! Loops that count to a literal: a loop whose one back edge is taken on a
//! compare of a counter with a constant, where the counter starts at a
//! constant and is stepped by a constant once a pass, ends after a number
//! of passes the code states. The lowering leaves the iteration limit
//! a diagnostics build can name (`lower::LOOP_LIMIT`; there is none else) off such a loop: it is for a loop whose end
//! depends on data, and it cut these short where the title counts past it
//! (three pixel programs that take 1,024 samples a pixel were left after
//! 128: a run's loop report).
//!
//! The shape, on the IR's values: the header has one back edge, from a
//! block that ends in `s_cbranch_scc0` or `s_cbranch_scc1`; SCC there is
//! made by `s_cmp_*` or `s_cmpk_*` (32 bits) of a value with a constant;
//! that value is one of the header's joins plus a constant (through
//! `s_add_*`, `s_sub_*`, `s_addk_i32` of constants and plain copies: a
//! loop the title's compiler unrolled steps its counter several times a
//! pass), and the join takes a constant from every entry and itself plus a
//! constant from the back edge. The values are SSA, so each is that
//! function of the join wherever its instruction stands in the loop; a
//! scalar instruction runs in every thread that reaches it
//! (`structure::Structured::guards`), so every thread makes the same
//! passes.

use std::collections::HashMap;

use crate::gfx10::{Fields, Operand};
use crate::ir::{Exit, Inst, Program, Reg, Value};

/// The most passes a count is followed for. A loop that counts further is
/// not told from one that does not end, and keeps the limit.
const FOLLOWED: u32 = 1 << 20;

#[derive(Clone, Copy)]
enum Rel {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

fn holds(rel: Rel, signed: bool, a: u32, b: u32) -> bool {
    let order = if signed { (a as i32).cmp(&(b as i32)) } else { a.cmp(&b) };
    match rel {
        Rel::Eq => order.is_eq(),
        Rel::Ne => order.is_ne(),
        Rel::Gt => order.is_gt(),
        Rel::Ge => order.is_ge(),
        Rel::Lt => order.is_lt(),
        Rel::Le => order.is_le(),
    }
}

fn immediate(op: Operand) -> Option<u32> {
    match op {
        // (the integers 0 to 64 and -1 to -16; not the floats and the flags)
        Operand::Const(c @ 128..=208) => crate::resource::inline(c),
        Operand::Literal(n) => Some(n),
        _ => None,
    }
}

/// A 32-bit scalar compare of a register with a constant: the relation,
/// whether it is signed, the constant, and the register's value.
fn compare(inst: &Inst) -> Option<(Rel, bool, u32, Value)> {
    let name = inst.name();
    let (immediate_form, rest) = match name.strip_prefix("s_cmpk_") {
        Some(rest) => (true, rest),
        None => (false, name.strip_prefix("s_cmp_")?),
    };
    let (rel, ty) = rest.split_once('_')?;
    let signed = match ty {
        "i32" => true,
        "u32" => false,
        _ => return None,
    };
    let rel = match rel {
        "eq" => Rel::Eq,
        "lg" => Rel::Ne,
        "gt" => Rel::Gt,
        "ge" => Rel::Ge,
        "lt" => Rel::Lt,
        "le" => Rel::Le,
        _ => return None,
    };
    let Fields::Sop { src, imm, .. } = &inst.fields else { return None };
    let k = match (immediate_form, src.as_slice(), imm) {
        (true, [Operand::Scalar { dwords: 1, .. }], Some(k)) => {
            if signed {
                *k as i16 as i32 as u32
            } else {
                u32::from(*k)
            }
        }
        (false, [Operand::Scalar { dwords: 1, .. }, k], _) => immediate(*k)?,
        _ => return None,
    };
    let [(Reg::S(_), v)] = inst.reads.as_slice() else { return None };
    Some((rel, signed, k, *v))
}

/// A register stepped by a constant: the value stepped and the step.
fn stepped(inst: &Inst) -> Option<(Value, u32)> {
    let Fields::Sop { src, imm, .. } = &inst.fields else { return None };
    let [(Reg::S(_), from)] = inst.reads.as_slice() else { return None };
    let step = match (inst.name(), src.as_slice(), imm) {
        ("s_add_i32" | "s_add_u32", [Operand::Scalar { dwords: 1, .. }, k], _)
        | ("s_add_i32" | "s_add_u32", [k, Operand::Scalar { dwords: 1, .. }], _) => immediate(*k)?,
        ("s_sub_i32" | "s_sub_u32", [Operand::Scalar { dwords: 1, .. }, k], _) => immediate(*k)?.wrapping_neg(),
        ("s_addk_i32", [], Some(k)) => *k as i16 as i32 as u32,
        _ => return None,
    };
    (step != 0).then_some((*from, step))
}

/// A program's values by the instruction that makes each.
pub(super) struct Counted<'a> {
    p: &'a Program,
    made: HashMap<Value, (usize, usize)>,
}

impl<'a> Counted<'a> {
    pub(super) fn new(p: &'a Program) -> Self {
        let mut made = HashMap::new();
        for (b, block) in p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                for &(_, v) in &inst.writes {
                    made.insert(v, (b, i));
                }
            }
        }
        Self { p, made }
    }

    fn inst(&self, v: Value) -> Option<&'a Inst> {
        let &(b, i) = self.made.get(&v)?;
        Some(&self.p.blocks[b].insts[i])
    }

    /// `v`, or the value it is a plain copy of (`s_mov_b32` of a register).
    fn source(&self, mut v: Value) -> Value {
        for _ in 0..8 {
            let Some(inst) = self.inst(v) else { break };
            let Fields::Sop { src, .. } = &inst.fields else { break };
            let ("s_mov_b32", [Operand::Scalar { dwords: 1, .. }], [(Reg::S(_), from)]) =
                (inst.name(), src.as_slice(), inst.reads.as_slice())
            else {
                break;
            };
            v = *from;
        }
        v
    }

    /// `v` as a value plus a constant: the value under its constant steps
    /// and plain copies.
    fn plus(&self, v: Value) -> (Value, u32) {
        let (mut v, mut by) = (self.source(v), 0u32);
        for _ in 0..64 {
            let Some((from, step)) = self.inst(v).and_then(stepped) else { break };
            by = by.wrapping_add(step);
            v = self.source(from);
        }
        (v, by)
    }

    /// The constant `v` is, where one instruction says so.
    fn constant(&self, v: Value) -> Option<u32> {
        let inst = self.inst(self.source(v))?;
        let Fields::Sop { src, imm, .. } = &inst.fields else { return None };
        match (inst.name(), src.as_slice(), imm) {
            ("s_mov_b32", [k], _) => immediate(*k),
            ("s_movk_i32", [], Some(k)) => Some(*k as i16 as i32 as u32),
            _ => None,
        }
    }

    /// The passes the loop at `header` makes each time it is entered, if it
    /// counts to a literal (the module's comment). `back` tells the
    /// header's predecessors that are back edges.
    pub(super) fn passes(&self, header: usize, back: impl Fn(usize) -> bool) -> Option<u32> {
        let h = &self.p.blocks[header];
        let mut latches = h.preds.iter().enumerate().filter(|&(_, &q)| back(q));
        let (at, &latch) = latches.next()?;
        if latches.next().is_some() {
            return None;
        }
        let l = &self.p.blocks[latch];
        let Exit::Branch { taken, not_taken } = l.exit else { return None };
        if (taken == header) == (not_taken == header) {
            return None;
        }
        let branch = l.insts.last()?;
        let on = match branch.name() {
            "s_cbranch_scc1" => true,
            "s_cbranch_scc0" => false,
            _ => return None,
        };
        // The back edge is taken while the compare gives this.
        let stays = on == (taken == header);
        let scc = branch.reads.iter().find(|r| r.0 == Reg::Scc)?.1;
        let (rel, signed, k, tested) = compare(self.inst(scc)?)?;
        // The join the test reads, and what the back edge gives it.
        let (join, ahead) = self.plus(tested);
        let join = h.phis.iter().find(|f| f.value == join)?;
        if join.args.len() != h.preds.len() {
            return None;
        }
        let (mut start, mut step) = (None, 0);
        for (i, &arg) in join.args.iter().enumerate() {
            if i == at {
                let (from, by) = self.plus(arg);
                if from != join.value || by == 0 {
                    return None;
                }
                step = by;
            } else {
                let c = self.constant(arg)?;
                if start.is_some_and(|s| s != c) {
                    return None;
                }
                start = Some(c);
            }
        }
        let mut c = start?;
        for n in 1..=FOLLOWED {
            if holds(rel, signed, c.wrapping_add(ahead), k) != stays {
                return Some(n);
            }
            c = c.wrapping_add(step);
        }
        None
    }
}

/// One loop of a program, for people ([`super::loops`]).
#[derive(Clone, Debug)]
pub struct Loop {
    /// Where its header lies in the console's code.
    pub offset: usize,
    /// The passes the code states, if it does: such a loop has no limit.
    pub literal: Option<u32>,
    /// What its ways out test.
    pub tests: Vec<String>,
    /// What stands in it that says what kind it is.
    pub marks: Vec<&'static str>,
    pub blocks: usize,
}

/// The loops of `p`, in the order of the code.
pub(super) fn loops(p: &Program) -> Vec<Loop> {
    let mut rpo = vec![usize::MAX; p.blocks.len()];
    for (n, &b) in crate::ir::reverse_postorder(&p.blocks).iter().enumerate() {
        rpo[b] = n;
    }
    let counted = Counted::new(p);
    let mut out = Vec::new();
    for (h, block) in p.blocks.iter().enumerate().filter(|&(h, _)| rpo[h] != usize::MAX) {
        let back = |q: usize| rpo[q] != usize::MAX && rpo[h] <= rpo[q];
        if !block.preds.iter().any(|&q| back(q)) {
            continue;
        }
        let mut body = vec![false; p.blocks.len()];
        body[h] = true;
        let mut work: Vec<usize> = block.preds.iter().copied().filter(|&q| back(q)).collect();
        while let Some(b) = work.pop() {
            if !std::mem::replace(&mut body[b], true) {
                work.extend(p.blocks[b].preds.iter().copied().filter(|&q| rpo[q] != usize::MAX));
            }
        }
        let within = |v: Value| match counted.made.get(&v) {
            Some(&(b, _)) => body[b],
            None => p.blocks.iter().enumerate().any(|(b, k)| body[b] && k.phis.iter().any(|f| f.value == v)),
        };
        let mut tests = Vec::new();
        for (_, k) in p.blocks.iter().enumerate().filter(|&(b, _)| body[b]) {
            if !k.exit.successors().iter().any(|&t| !body[t]) {
                continue;
            }
            let Some(last) = k.insts.last() else { continue };
            let mut text = last.name().to_owned();
            for &(r, v) in last.reads.iter().filter(|(r, _)| !matches!(r, Reg::S(125..))) {
                text.push_str(&format!(" {r:?}={}", counted.told(v, &within, 0)));
            }
            if last.name().contains("exec") {
                // (What EXEC was made of last in that block.)
                if let Some(w) = k.insts.iter().rev().flat_map(|i| &i.writes).find(|w| matches!(w.0, Reg::S(126))) {
                    text.push_str(&format!(" exec={}", counted.told(w.1, &within, 0)));
                }
            }
            tests.push(text);
        }
        let mut marks = Vec::new();
        for (name, mark) in [
            ("v_readfirstlane_b32", "first lane"),
            ("s_ff1_i32_b64", "ff1"),
            ("s_ff1_i32_b32", "ff1"),
            ("image_bvh_intersect_ray", "bvh"),
            ("image_bvh64_intersect_ray", "bvh"),
        ] {
            if body.iter().zip(&p.blocks).any(|(&is, k)| is && k.insts.iter().any(|i| i.name() == name)) {
                marks.push(mark);
            }
        }
        out.push(Loop {
            offset: block.offset,
            literal: counted.passes(h, back),
            tests,
            marks,
            blocks: body.iter().filter(|&&b| b).count(),
        });
    }
    out.sort_by_key(|l| l.offset);
    out
}

impl Counted<'_> {
    /// How a value is made, some steps back; `=` before what the loop (`within`) does not change.
    fn told(&self, v: Value, within: &dyn Fn(Value) -> bool, depth: usize) -> String {
        if !within(v) {
            return "=".into();
        }
        let Some(inst) = self.inst(v) else { return "join".into() };
        if depth == 3 {
            return inst.name().into();
        }
        let of: Vec<String> = inst.reads.iter().filter(|(r, _)| !matches!(r, Reg::S(126..=127))).take(4).map(|&(_, v)| self.told(v, within, depth + 1)).collect();
        format!("{}({})", inst.name(), of.join(","))
    }
}
