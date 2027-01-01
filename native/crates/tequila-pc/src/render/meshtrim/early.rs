//! Has a mesh program ask the renderer's table for the numbers of what it reads at its beginning, and for each of them once.
//!
//! The title's programs name what they read by numbers in a table of the renderer's own (t252 in space 1), a few of them for each draw. The
//! programs for leaves ask for them where they need them: behind one branch after the other, twenty-three times in one that the card takes
//! through them all, and each read waits for its number first. The table is always bound, as long as it says, and nothing writes to it while it is
//! read, so these reads may stand anywhere. What is read by way of the numbers stays where it was, for that may not be there on another way.
//!
//! On an RTX 3060 groups of a long program took 10 to 16 % less time so. `LARP_MESH_EARLY=0`: not.
use super::*;

/// With fewer reads than this, do not move any. An entry-block value can still replace a duplicate.
const FEW: usize = 8;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_MESH_EARLY"))
}

/// Whether [`rewritten`] has something to do.
pub(super) fn may(mesh: &[u8]) -> bool {
    worked(mesh, false, |_, _| Some(())).is_some()
}

/// Without a packing gain, restrict the transform to programs with actual duplicate
/// table reads. Plain resource loads (including texture reads) do not qualify.
pub(super) fn repeated(mesh: &[u8]) -> bool {
    worked(mesh, true, |_, _| Some(())).is_some()
}

/// Count completed rewrites, excluding eligibility checks. These count static
/// instructions in generated programs, not executed groups or saved GPU time.
static SHARED: AtomicU64 = AtomicU64::new(0);
static READS: AtomicU64 = AtomicU64::new(0);

pub(super) fn counts() -> [u64; 2] {
    [SHARED.load(Relaxed), READS.load(Relaxed)]
}

pub(super) fn shared(mesh: &[u8]) -> Option<Vec<u8>> {
    worked(mesh, true, |p, (edits, _, removed)| {
        let result = written(p, &edits)?;
        SHARED.fetch_add(1, Relaxed);
        READS.fetch_add(removed as u64, Relaxed);
        Some(result)
    })
}

/// The program with its questions first.
pub(super) fn rewritten(mesh: &[u8]) -> Option<Vec<u8>> {
    rewrite(mesh).map(|r| r.0)
}

#[derive(Clone, Copy)]
struct Instruction {
    item: usize,
    next: u64,
    makes: bool,
}

struct Body {
    list: Vec<Instruction>,
    first: u64,
    definitions: Vec<usize>,
    branch: usize,
}

impl Body {
    fn of(p: &Program) -> Option<Self> {
        let mut inside = false;
        let (mut first, mut next) = (p.own, p.own);
        let mut list = Vec::new();
        let mut definitions = Vec::new();
        for (item, part) in p.module.items.iter().enumerate() {
            match (&part.what, part.block, p.module.record(item)) {
                (What::Enter | What::Leave, FUNCTION, _) => inside = matches!(part.what, What::Enter),
                (_, _, []) | (_, FUNCTION, [1, ..]) | (_, CONSTANTS, [1, ..]) => {}
                (_, CONSTANTS, _) if inside && list.is_empty() => {
                    first += 1;
                    next += 1;
                }
                (_, CONSTANTS | SYMBOLS, _) if inside => return None,
                (_, FUNCTION, r) => {
                    let makes = p.module.makes(&p.types, r)?;
                    if makes {
                        definitions.push(list.len());
                    }
                    list.push(Instruction { item, next, makes });
                    next += u64::from(makes);
                }
                _ => {}
            }
        }
        let branch = usize::try_from(*p.ends.first()?).ok()?;
        (p.ends.len() > 1 && branch < list.len()).then_some(Self { list, first, definitions, branch })
    }

    fn def(&self, value: u64) -> Option<usize> {
        self.definitions.get(usize::try_from(value.checked_sub(self.first)?).ok()?).copied()
    }

    fn call<'a>(&self, p: &'a Program, value: u64, name: &str) -> Option<&'a [u64]> {
        let r = p.module.record(self.list[self.def(value)?].item);
        (r.first() == Some(&34) && p.functions.get(&value.checked_sub(*r.get(4)?)?)? == name).then_some(r)
    }

    /// Both byte-address and constant-buffer handles must have been defined in the entry block.
    fn bound(&self, p: &Program, value: u64, binding: [i64; 4]) -> Option<()> {
        if self.def(value)? >= self.branch {
            return None;
        }
        let annotate = self.call(p, value, "dx.op.annotateHandle")?;
        let created = value.checked_sub(*annotate.get(6)?)?;
        let r = self.call(p, created, "dx.op.createHandleFromBinding")?;
        let aggregate = created.checked_sub(*r.get(6)?)?;
        let &[7, a, b, space, class] = p.module.record(p.constants.get(&aggregate)?.1) else { return None };
        ([p.integer(a)?, p.integer(b)?, p.integer(space)?, p.integer(class)?] == binding
            && p.integer(created.checked_sub(*r.get(7)?)?)? == binding[0]).then_some(())
    }

    /// The index is a word from b0, divided by 32 to get the entry, times four for the byte address, plus a constant.
    fn address(&self, p: &Program, at: u64, share: bool) -> Option<([u64; 2], i64, Vec<usize>)> {
        let mut needed = Vec::new();
        let mut bin = |id: u64, op: u64| {
            let i = self.def(id)?;
            let &[2, left, right, code] = p.module.record(self.list[i].item) else { return None };
            if code != op {
                return None;
            }
            needed.push(i);
            Some((id.checked_sub(left)?, id.checked_sub(right)?))
        };
        let (shift, offset) = if let Some((a, b)) = bin(at, 0) {
            if let Some(n) = p.integer(b) { (a, n) } else { (b, p.integer(a)?) }
        } else {
            (at, 0)
        };
        let (div, two) = bin(shift, 7)?;
        let (word, five) = bin(div, 8)?;
        if p.integer(two)? != 2 || p.integer(five)? != 5 || !offset_ok(offset) {
            return None;
        }
        let i = self.def(word)?;
        let &[26, src, col] = p.module.record(self.list[i].item) else { return None };
        let root = word.checked_sub(src)?;
        let r = self.call(p, root, "dx.op.cbufferLoadLegacy.i32")?;
        if col >= 4 || self.def(root)? >= self.branch {
            return None;
        }
        self.bound(p, root.checked_sub(*r.get(6)?)?, [0, 0, 0, 2])?;
        needed.push(i);
        // Two extractvalue instructions for the exact same load and column yield
        // the same word. Never merge two loads merely because they use the same b0.
        let source = if share { [root, col] } else { [word, 0] };
        Some((source, offset, needed))
    }

    fn table(&self, p: &Program, load: u64, share: bool) -> Option<([u64; 5], Vec<usize>)> {
        let call = self.call(p, load, "dx.op.rawBufferLoad.i32")?;
        let handle = load.checked_sub(*call.get(6)?)?;
        self.bound(p, handle, [252, 252, 1, 0])?;
        // Aligned scalar reads only. There is no promoted raw SRV or descriptor-heap lookup in this path.
        if call.len() != 11 || p.integer(load.checked_sub(call[9])?)? != 1 || p.integer(load.checked_sub(call[10])?)? != 4 {
            return None;
        }
        let ([source, column], offset, needed) = self.address(p, load.checked_sub(call[7])?, share)?;
        let element = if share { load.checked_sub(call[8])? } else { 0 };
        Some(([handle, source, column, offset as u64, element], needed))
    }
}

fn offset_ok(offset: i64) -> bool {
    (0..=0x3ffc).contains(&offset) && offset & 3 == 0
}

/// Keep the original order within each group. Instructions elsewhere in the function can still have
/// forward references (phi), so assign all new numbers before writing a single record.
fn reordered(p: &Program, body: &Body, share: bool) -> Option<(Edits, usize, usize)> {
    let mut ahead = vec![false; body.list.len()];
    let mut replaces = Map::default();
    let mut same = Map::default();
    let mut reads = 0;
    for &(item, load) in &p.calls {
        let Some(i) = body.def(load).filter(|&i| body.list[i].item == item) else { continue };
        let Some((address, parents)) = body.table(p, load, share) else { continue };
        if let Some(&old) = same.get(&address) {
            replaces.insert(load, old);
        } else {
            same.insert(address, load);
            if i > body.branch {
                ahead[i] = true;
                for j in parents {
                    if j > body.branch {
                        ahead[j] = true;
                    }
                }
                reads += 1;
            }
        }
    }
    if reads < FEW {
        if !share {
            return None;
        }
        // No speculative reads in shorter programs. Only a value defined in the
        // entry block is available along every path without moving instructions.
        ahead.fill(false);
        reads = 0;
        replaces.retain(|_, original| body.def(*original).is_some_and(|i| i < body.branch));
    }
    if share && replaces.len() < 4 {
        return None;
    }
    let removed = |i: usize| body.list[i].makes && replaces.contains_key(&body.list[i].next);
    let rest = body.branch..body.list.len();
    let order: Vec<_> = (0..body.branch)
        .chain(rest.clone().filter(|&i| ahead[i]))
        .chain(rest.filter(|&i| !ahead[i]))
        .filter(|&i| !removed(i))
        .collect();

    let mut new = vec![None; body.definitions.len()];
    let mut numbers = vec![None; body.list.len()];
    let mut next = body.first;
    for (number, &old) in order.iter().enumerate() {
        let inst = body.list[old];
        numbers[old] = Some(number as u64);
        if inst.makes {
            new[(inst.next - body.first) as usize] = Some(next);
            next += 1;
        }
    }
    let of = |v: u64| {
        if v < body.first {
            return Some(v);
        }
        let unique = replaces.get(&v).copied().unwrap_or(v);
        new.get((unique - body.first) as usize).copied().flatten()
    };
    let mut edits = Edits::default();
    next = body.first;
    for (place, &i) in body.list.iter().zip(&order) {
        let inst = body.list[i];
        let r = halves::moved_on(p.module.record(inst.item), inst.next, next, &of)?;
        if r != p.module.record(place.item) {
            edits.insert(place.item, vec![r]);
        }
        next += u64::from(inst.makes);
    }
    for place in &body.list[order.len()..] {
        edits.insert(place.item, Vec::new());
    }
    for (i, item) in p.module.items.iter().enumerate() {
        let r = p.module.record(i);
        if item.block == ATTACHMENTS && r.len() % 2 == 0 && !r.is_empty() {
            // If a removed read carried instruction metadata its flags might be significant. Leave this program alone.
            let number = (*numbers.get(r[1] as usize)?)?;
            if number != r[1] {
                let mut adjusted = r.to_vec();
                adjusted[1] = number;
                edits.insert(i, vec![adjusted]);
            }
        }
    }
    Some((edits, reads, replaces.len()))
}

fn worked<T>(mesh: &[u8], share: bool, then: impl FnOnce(&Program, (Edits, usize, usize)) -> Option<T>) -> Option<T> {
    let m = Container::parse(mesh)?;
    let outputs = rows(part(&m, OSG1)?)?;
    let p = Program::read(&m, 1, &outputs)?;
    then(&p, reordered(&p, &Body::of(&p)?, share)?)
}

/// The program, how many questions moved and how many were asked twice.
fn rewrite(mesh: &[u8]) -> Option<(Vec<u8>, usize, usize)> {
    worked(mesh, false, |p, (edits, reads, removed)| Some((written(p, &edits)?, reads, removed)))
}

fn written(p: &Program, edits: &Edits) -> Option<Vec<u8>> {
    let m = p.container;
    let code = p.module.with(edits)?;
    let mut dxil = part(m, DXIL)?[..24].to_vec();
    put(&mut dxil, 4, ((24 + code.len()) / 4) as u32);
    put(&mut dxil, 20, code.len() as u32);
    dxil.extend(code);
    let parts: Vec<_> = m.parts.iter().map(|part| (part.fourcc, match part.fourcc {
        DXIL => Cow::Owned(std::mem::take(&mut dxil)),
        HASH => Cow::Owned(vec![0; part.data.len()]),
        _ => Cow::Borrowed(part.data),
    })).collect();
    Some(whole(&parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_aligned_offsets_in_the_table_and_valid_containers_are_candidates() {
        for n in [0, 4, 36, 0x3ffc] {
            assert!(offset_ok(n));
        }
        for n in [-4, 1, 2, 5, 0x4000, i64::MAX] {
            assert!(!offset_ok(n));
        }
        assert!(rewrite(b"DXBC").is_none());
    }

    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn early_reads_leave_every_signature_alone() {
        use super::super::super::desc::Stage;
        use super::super::super::pack::{Pack, tests::real};
        let pack = Pack::open(&real()).unwrap();
        for hash in [0x89a622617919c92a, 0xadc5c689b0552cc2] {
            let m = pack.find(hash, Stage::Mesh).unwrap();
            let (changed, reads, removed) = rewrite(&m.code).expect("the foliage program");
            println!("{hash:016x}: {reads} moved and {removed} shared");
            assert!(reads >= 8 && removed >= 4);
            let (before, after) = (Container::parse(&m.code).unwrap(), Container::parse(&changed).unwrap());
            assert_eq!(before.parts.len(), after.parts.len());
            for a in before.parts.iter().filter(|s| !matches!(s.fourcc, DXIL | HASH)) {
                assert_eq!(a.data, part(&after, a.fourcc).unwrap());
            }
            let rows = rows(part(&after, OSG1).unwrap()).unwrap();
            let p = Program::read(&after, 1, &rows).unwrap();
            let body = Body::of(&p).unwrap();
            let remaining = p.calls.iter().filter(|&&(i, value)| {
                body.def(value).is_some_and(|n| n > body.branch && body.list[n].item == i) && body.table(&p, value, false).is_some()
            });
            assert_eq!(remaining.count(), 0);
            assert!(rewrite(&changed).is_none());
        }
    }
}
