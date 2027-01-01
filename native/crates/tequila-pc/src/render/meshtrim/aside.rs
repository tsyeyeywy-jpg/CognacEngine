//! Leaves what a mesh program hands on in a buffer, where the pixel program fetches it, and hands on only where that is.
//!
//! The title's surfaces are made of triangles smaller than a pixel: of 147 million groups counted in 129 frames, 99 in a hundred colour fewer than
//! fifty pixels each. What they cost is their mesh programs, which are long, and of which the card runs only two to five groups at a time: it keeps
//! room for every number of every vertex from the beginning of a group to its end ([`super::groups`]). With a position and one number more it runs
//! sixteen. An RTX 3060 took so many microseconds a group with 28 numbers, handed on and left in a buffer: 0.086 and 0.065 with 16 reads in a row,
//! 0.26 and 0.11 with 64, 0.52 and 0.16 with 160. A pixel costs 0.1 to 0.2 ms more a million. `LARP_MESH_ASIDE=0`: not.
//!
//! Each wave of a group takes the next piece of the buffer, which goes round: its vertices lie there by fours of numbers, and the 32 threads beside
//! each other in each four. The pixel program weighs the three corners as [`super::halves`] does. A piece is written again after the buffer went
//! round once, 32 MiB of others later, which is some two thousand groups: the card has no more than a few hundred on their way at a time.
use super::halves::{Change, Element, F32, FLOAT, Grown, I8, I32, LINEAR, NOT, Needs, Of, Operand, Raw, Step, VOID, Value, WEIGHTS, WHOLE, way};
use super::*;

/// The name of the number that says where the others are.
const NAME: &[u8] = b"ASIDE";
/// The bytes of four numbers for a wave's threads, and of a thread's four.
const ROW: u32 = 32 * FOUR;
const FOUR: u32 = 16;
/// The bytes that go round, and how many there are behind them for what begins at their end.
pub(in super::super) const ROOM: u32 = 32 << 20;
pub(in super::super) const SPARE: u32 = MOST as u32 / 4 * ROW;
/// More numbers than this are not left.
const MOST: usize = 64;
/// A place past the end of the counter.
const NOWHERE: i64 = 1 << 30;
/// Kinds of views: raw bytes, to write; and seen by all at once.
const TO_WRITE: i64 = 11 | 1 << 12;
const SEEN_BY_ALL: i64 = TO_WRITE | 1 << 14;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_MESH_ASIDE"))
}

/// Whether the two buffers are there, with their views ([`super::super::views`]).
pub(in super::super) fn asked() -> bool {
    on() && below() != 0 && !says_vertices()
}

/// A number that is left: the store of it, and where the pixel program has it.
struct Left {
    /// The record of the store, its number among the instructions, and the value made next.
    store: usize,
    instruction: u64,
    next: u64,
    input: usize,
    column: u32,
    float: bool,
    linear: bool,
}

/// Whether [`rewritten`] has something to do.
pub(super) fn may(mesh: &[u8], pixel: &[u8], below: u32) -> bool {
    planned(mesh, pixel, below, |_, _, _| Some(())).is_some()
}

/// The pair with what is handed on left in a buffer, if the card then holds more groups of it at a time. What nothing reads any more is still
/// declared ([`super::trimmed`]).
pub(super) fn rewritten(mesh: &[u8], pixel: &[u8], below: u32) -> Option<Pair> {
    planned(mesh, pixel, below, |m, p, left| Some([mesh_side(m, left)?, pixel_side(p, left)?]))
}

fn planned<T>(mesh: &[u8], pixel: &[u8], below: u32, then: impl FnOnce(&Program, &Program, &[Left]) -> Option<T>) -> Option<T> {
    let (mesh, pixel) = (Container::parse(mesh)?, Container::parse(pixel)?);
    let (outputs, inputs) = (rows(part(&mesh, OSG1)?)?, rows(part(&pixel, ISG1)?)?);
    let pixel = Pixel::new(&pixel, &inputs);
    let (read, holds) = reads(&mesh, &outputs, &pixel)?;
    let holds = |numbers: usize| holds(&mut std::iter::repeat_n(1, numbers));
    let numbers: usize = read.iter().map(|r| r.1.count_ones() as usize).sum();
    // The signatures alone tell of most that there is enough room, or that nothing would bring more.
    let could: usize = read.iter().filter(|r| r.0.is_some()).map(|r| r.1.count_ones() as usize).sum();
    let held = holds(numbers);
    if held >= below || could < 2 || holds(numbers - could + 1) <= held {
        return None;
    }
    let m = Program::read(&mesh, 1, &outputs)?;
    let p = pixel.program()?;
    let left = left(&m, p, &read)?;
    if left.len() > MOST || holds(numbers - left.len() + 1) <= held {
        return None;
    }
    then(&m, p, &left)
}

/// What can be left: numbers that are stored once, all in one block that a thread comes through once at most and for one vertex, and that the pixel
/// program takes as they are, or weighed by the corners.
fn left(m: &Program, p: &Program, read: &Read) -> Option<Vec<Left>> {
    let mut stores: Map<(usize, u32), Option<&Use>> = Map::default();
    for u in &m.uses {
        stores.entry((m.elements[u.element].1, u.column)).and_modify(|s| *s = None).or_insert(Some(u));
    }
    // By the block and the vertex.
    let mut all: BTreeMap<(usize, u64), Vec<Left>> = BTreeMap::new();
    for (row, &(input, columns)) in read.iter().enumerate() {
        let Some(input) = input.filter(|_| columns != 0) else { continue };
        let kind = m.rows[row].at(16);
        let (float, linear) = (kind == FLOAT, p.interpolation(input) == Some(LINEAR));
        let fits = kind == p.rows[input].at(16) && matches!(kind, WHOLE | 2 | FLOAT) && (linear && float || p.interpolation(input) == Some(NOT));
        let usual = p.uses.iter().filter(|u| p.elements[u.element].1 == input).all(|u| match p.name(u.function) {
            "dx.op.loadInput.f32" | "dx.op.loadInput.i32" => true,
            "dx.op.attributeAtVertex.f32" | "dx.op.attributeAtVertex.i32" => corner(p, u).is_some(),
            _ => false,
        });
        if !fits || !usual {
            continue;
        }
        let mut of_row = Vec::new();
        for column in (0..4u32).filter(|c| columns >> c & 1 != 0).map(|c| c - m.rows[row].first()) {
            let Some(&Some(u)) = stores.get(&(row, column)) else { break };
            let &[_, _, _, _, _, _, _, _, _, _, vertex] = m.module.record(u.item) else { return None };
            if !matches!(m.name(u.function), "dx.op.storeVertexOutput.f32" | "dx.op.storeVertexOutput.i32") {
                break;
            }
            let place = (m.ends.partition_point(|&end| end < u.instruction), u.next.checked_sub(vertex)?);
            of_row.push((place, Left { store: u.item, instruction: u.instruction, next: u.next, input, column, float, linear }));
        }
        // (A row goes whole or not at all.)
        if of_row.len() == columns.count_ones() as usize && of_row.iter().all(|l| l.0 == of_row[0].0) {
            let place = of_row[0].0;
            all.entry(place).or_default().extend(of_row.into_iter().map(|l| l.1));
        }
    }
    let ((block, _), mut left) = all.into_iter().max_by_key(|(_, of)| of.len())?;
    if comes_again(m, block)? {
        return None;
    }
    // A function that nothing calls any more is no valid DXIL: what is the last of its kind stays handed on. (What is new calls the others.)
    for name in ["dx.op.loadInput.f32", "dx.op.attributeAtVertex.f32"] {
        let of = |u: &&Use| p.name(u.function) == name;
        let goes = |u: &&Use, left: &[Left]| left.iter().any(|l| l.input == p.elements[u.element].1);
        while p.uses.iter().any(|u| of(&u))
            && p.uses.iter().filter(of).all(|u| goes(&u, &left))
            && !(name == "dx.op.loadInput.f32" && left.iter().any(|l| l.linear))
        {
            let count = |input: usize| left.iter().filter(|l| l.input == input).count();
            let last = p.uses.iter().filter(of).map(|u| p.elements[u.element].1).min_by_key(|&input| count(input))?;
            left.retain(|l| l.input != last);
        }
    }
    (!left.is_empty()).then_some(left)
}

/// The corner that such a call names.
fn corner(p: &Program, u: &Use) -> Option<usize> {
    let corner = p.integer(u.next.checked_sub(*p.module.record(u.item).get(9)?)?)?;
    usize::try_from(corner).ok().filter(|c| *c < 3)
}

/// The blocks that may follow each, in their order.
fn ways(p: &Program) -> Option<Vec<Vec<usize>>> {
    let mut ways = Vec::new();
    let mut inside = false;
    for (i, item) in p.module.items.iter().enumerate() {
        match (&item.what, item.block, p.module.record(i)) {
            (What::Enter | What::Leave, FUNCTION, _) => inside = matches!(item.what, What::Enter),
            (_, FUNCTION, [10, ..]) if inside => ways.push(Vec::new()),
            (_, FUNCTION, [11, to @ ..]) if inside => ways.push(to.iter().take(2).map(|&b| b as usize).collect()),
            (_, FUNCTION, [12, _, _, other, cases @ ..]) if inside => {
                ways.push(std::iter::once(other).chain(cases.iter().skip(1).step_by(2)).map(|&b| b as usize).collect());
            }
            _ => {}
        }
    }
    (ways.len() == p.ends.len() && ways.iter().flatten().all(|&b| b < ways.len())).then_some(ways)
}

/// Whether a thread may come through a block more than once.
fn comes_again(p: &Program, block: usize) -> Option<bool> {
    let ways = ways(p)?;
    let (mut seen, mut next) = (vec![false; ways.len()], ways.get(block)?.clone());
    while let Some(b) = next.pop() {
        if b == block {
            return Some(true);
        }
        if !std::mem::replace(&mut seen[b], true) {
            next.extend(&ways[b]);
        }
    }
    Some(false)
}

/// The record of the function's first instruction.
fn first_instruction(p: &Program) -> Option<usize> {
    let mut inside = false;
    p.module.items.iter().enumerate().find_map(|(i, item)| {
        if item.block == FUNCTION && matches!(item.what, What::Enter | What::Leave) {
            inside = matches!(item.what, What::Enter);
        }
        (inside && item.block == FUNCTION && matches!(p.module.record(i), [code, ..] if !matches!(code, 1 | 33 | 35))).then_some(i)
    })
}

/// The types that views come by: of a view, and of what is said of it.
struct Views {
    view: u64,
    said: u64,
}

impl Grown<'_, '_> {
    /// (Every program that reads anything through a view says so of it.)
    fn views(&self) -> Option<Views> {
        let p = self.p;
        let function = *p.functions.iter().find(|f| f.1 == "dx.op.annotateHandle")?.0;
        let kind = p.module.record(*p.declared.get(&function)?)[1];
        match *p.module.record(*p.types.get(kind as usize)?) {
            [21, _, view, _, of, said] if of == view => Some(Views { view, said }),
            _ => None,
        }
    }

    /// The view with this number in the heap, of raw bytes to write.
    fn view(&mut self, change: &mut Change, like: usize, views: &Views, number: u32, says: i64) -> Option<Value> {
        let (whole, bit) = (self.kind(I32), self.kind(&[7, 1]));
        let from_heap = self.function_of("dx.op.createHandleFromHeap", views.view, &[whole, whole, bit, bit], "dx.op.annotateHandle")?;
        let no: Operand = Of(self.integer(1, 0));
        let takes = vec![self.i32(218), self.i32(number), no, no];
        let view = change.makes(self.call(like, from_heap, takes)?);
        let (says, nought) = (self.integer(32, says), self.integer(32, 0));
        let of = vec![7, self.module_value(says), self.module_value(nought)];
        let says = self.constant(views.said, of);
        let say = self.function_of("dx.op.annotateHandle", views.view, &[whole, views.view, views.said], "dx.op.annotateHandle")?;
        let takes = vec![self.i32(216), Of(view), Of(says)];
        Some(change.makes(self.call(like, say, takes)?))
    }

    /// No number in particular.
    fn nothing(&mut self) -> Operand {
        let whole = self.kind(I32);
        Of(self.constant(whole, vec![3]))
    }
}

/// The value that the latest step makes is this one of the change.
fn named_first(value: Value) -> Value {
    match value {
        Value::Step(n) => Value::First(n),
        other => other,
    }
}

fn mesh_side(m: &Program, left: &[Left]) -> Option<Vec<u8>> {
    const STORE: &str = "dx.op.storeVertexOutput.i32";
    let mut g = Grown::new(m);
    let views = g.views()?;
    let whole = g.kind(I32);
    let last = left.iter().max_by_key(|l| l.instruction)?;
    let like = last.store;
    let stores = m.name(m.uses.iter().find(|u| u.item == like)?.function).to_owned();

    // At the beginning, for the answer takes its time: one thread of a wave takes the next piece for all of them. (The others ask for a place past
    // the end, where there is nothing: so it takes no branch.)
    let mut begin = Change::default();
    let counter = g.view(&mut begin, like, &views, super::super::views::ASIDE, TO_WRITE)?;
    let buffer = g.view(&mut begin, like, &views, super::super::views::ASIDE + 1, SEEN_BY_ALL)?;
    let bit = g.kind(&[7, 1]);
    let first_lane = g.function_of("dx.op.waveIsFirstLane", bit, &[whole], &stores)?;
    let takes = vec![g.i32(110)];
    let is_first = begin.makes(g.call(like, first_lane, takes)?);
    let (here, nowhere) = (g.i32(0), g.i32(NOWHERE));
    let at = begin.makes(vec![Raw(29), here, nowhere, Of(is_first)]);
    let add = g.function_of("dx.op.atomicBinOp.i32", whole, &[whole, views.view, whole, whole, whole, whole, whole], &stores)?;
    let nothing = g.nothing();
    let bytes = left.len().div_ceil(4) as u32 * ROW;
    let takes = vec![g.i32(78), Of(counter), g.i32(0), Of(at), nothing, nothing, g.i32(bytes)];
    let piece = begin.makes(g.call(like, add, takes)?);
    let of_first = g.function_of("dx.op.waveReadLaneFirst.i32", whole, &[whole, whole], &stores)?;
    let takes = vec![g.i32(118), Of(piece)];
    let piece = begin.makes(g.call(like, of_first, takes)?);
    let round = g.i32(ROOM - 1);
    let piece = begin.two(piece, round, way::AND);
    let lane = g.function_of("dx.op.waveGetLaneIndex", whole, &[whole], "dx.op.annotateHandle")?;
    let takes = vec![g.i32(111)];
    let lane = begin.makes(g.call(like, lane, takes)?);
    let four = g.i32(FOUR.trailing_zeros());
    let lane = begin.two(lane, four, way::UP);
    let place = named_first(begin.two(piece, lane, way::SUM));
    let buffer = named_first(buffer);
    g.changes.insert(first_instruction(m)?, begin);

    // At the last of the stores: all numbers are there.
    let mut change = Change::default();
    let (none, small) = (g.kind(VOID), g.kind(I8));
    let takes = [whole, views.view, whole, whole, whole, whole, whole, whole, small, whole];
    let write = g.function_of("dx.op.rawBufferStore.i32", none, &takes, &stores)?;
    for (row, four) in left.chunks(4).enumerate() {
        let mut numbers = [nothing; 4];
        for (number, l) in numbers.iter_mut().zip(four) {
            let value = Value::Old(l.next.checked_sub(m.module.record(l.store)[9])?);
            *number = Of(if l.float { change.to(value, whole, way::BITS) } else { value });
        }
        let at = if row == 0 {
            place
        } else {
            let on = g.i32(row as u32 * ROW);
            change.two(place, on, way::SUM)
        };
        let mask = (1i64 << four.len()) - 1;
        let [a, b, c, d] = numbers;
        let takes = vec![g.i32(140), Of(buffer), Of(at), nothing, a, b, c, d, g.i8(mask), g.i32(4)];
        let record = g.call(like, write, takes)?;
        change.steps.push(Step { record, makes: false });
    }
    let store = g.function(STORE, VOID, &[I32, I32, I32, I8, I32, I32], &stores)?;
    let vertex = Value::Old(last.next.checked_sub(m.module.record(last.store)[10])?);
    let takes = vec![g.i32(171), g.i32(m.rows.len() as i64), g.i32(0), g.i8(0), Of(place), Of(vertex)];
    let record = g.call(like, store, takes)?;
    change.steps.push(Step { record, makes: false });
    // (A program of one block that begins with its last store is none.)
    if g.changes.insert(last.store, change).is_some() {
        return None;
    }
    let elements = [element(g.free(), true)];
    let used: Vec<u8> = m.rows.iter().map(|r| m.used(r)).collect();
    g.whole(&elements, &used, &[], Needs::HEAP.and(Needs::WAVES))
}

fn element(register: usize, used: bool) -> Element {
    Element { name: NAME, index: 0, system: 0, numbers: WHOLE, means: 0, way: NOT, register: Some(register), columns: 1, used: used.into() }
}

fn pixel_side(p: &Program, left: &[Left]) -> Option<Vec<u8>> {
    const FAST: Operand = Raw(31);
    const LOAD: &str = "dx.op.loadInput.i32";
    const READ: &str = "dx.op.rawBufferLoad.i32";
    let mut g = Grown::new(p);
    let views = g.views()?;
    let (whole, number, small) = (g.kind(I32), g.kind(F32), g.kind(I8));
    let like = p.uses.first()?.item;
    let of = |u: &Use| left.iter().position(|l| (l.input, l.column) == (p.elements[u.element].1, u.column));

    // The weights of the corners: the program's own, or new ones.
    let mut used: Vec<u8> = p.rows.iter().map(|r| p.used(r)).collect();
    let mut elements = vec![element(g.free(), false)];
    let (own, weighs) = ((0..p.rows.len()).find(|&r| p.rows[r].system() == 23), left.iter().any(|l| l.linear));
    let weights = match own {
        _ if !weighs => 0,
        Some(row) if p.interpolation(row) == Some(LINEAR) => {
            used[row] |= 0b110;
            p.elements.iter().position(|e| e.1 == row)?
        }
        Some(_) => return None,
        None => {
            elements.push(Element { name: WEIGHTS, index: 0, system: 23, numbers: FLOAT, means: 28, way: LINEAR, register: None, columns: 3, used: 0b110 });
            p.elements.len() + elements.len() - 1
        }
    };

    // Which corners are asked for what: of a number that is weighed all three, of another the first, or those the program names.
    let mut asked = vec![[false; 3]; left.len()];
    for u in &p.uses {
        let Some(n) = of(u) else { continue };
        if p.name(u.function).starts_with("dx.op.attributeAtVertex") {
            asked[n][corner(p, u)?] = true;
        } else {
            let all = left[n].linear;
            asked[n] = [true, asked[n][1] | all, asked[n][2] | all];
        }
    }

    let mut begin = Change::default();
    let buffer = g.view(&mut begin, like, &views, super::super::views::ASIDE + 1, SEEN_BY_ALL)?;
    let corner_of = g.function("dx.op.attributeAtVertex.i32", I32, &[I32, I32, I32, I8, I8], "dx.op.loadInput.f32")?;
    let mine = p.elements.len() as i64;
    // (A function that nothing calls is no valid DXIL: where no whole number is left that comes as it is, where the others are does.)
    let whole_ones = || p.uses.iter().filter(|u| p.name(u.function) == LOAD);
    let as_is = (whole_ones().next().is_some() && whole_ones().all(|u| of(u).is_some())).then(|| whole_ones().next()).flatten();
    let mut places = [None; 3];
    for (n, place) in places.iter_mut().enumerate() {
        if !asked.iter().any(|a| a[n]) && !(n == 0 && as_is.is_some()) {
            continue;
        }
        *place = Some(begin.makes(if let (0, Some(u)) = (n, as_is) {
            let nothing = Of(Value::Old(u.next.checked_sub(*p.module.record(u.item).get(9)?)?));
            let takes = vec![g.i32(4), g.i32(mine), g.i32(0), g.i8(0), nothing];
            elements[0].used = 1;
            g.call(u.item, Value::Old(u.function), takes)?
        } else {
            let takes = vec![g.i32(137), g.i32(mine), g.i32(0), g.i8(0), g.i8(n as i64)];
            g.call(like, corner_of, takes)?
        }));
    }
    let mut weight = [None; 3];
    if weighs {
        let load = p.uses.iter().find(|u| p.name(u.function) == "dx.op.loadInput.f32")?;
        let nothing = Of(Value::Old(load.next.checked_sub(*p.module.record(load.item).get(9)?)?));
        for n in [1, 2] {
            let takes = vec![g.i32(4), g.i32(weights as i64), g.i32(0), g.i8(n as i64), nothing];
            weight[n] = Some(begin.makes(g.call(load.item, Value::Old(load.function), takes)?));
        }
    }

    // Everything at the beginning, each four of a corner once. (What it is read through keeps the card from doing so by itself.)
    let four = returned(p)?;
    let read = g.function_of(READ, four, &[whole, views.view, whole, whole, small, whole], READ)?;
    let nothing = g.nothing();
    let mut bits: Vec<[Option<Value>; 3]> = vec![[None; 3]; left.len()];
    for (row, of_row) in asked.chunks(4).enumerate() {
        for (n, place) in places.iter().enumerate() {
            if !of_row.iter().any(|a| a[n]) {
                continue;
            }
            let mut at = (*place)?;
            if row != 0 {
                let on = g.i32(row as u32 * ROW);
                at = begin.two(at, on, way::SUM);
            }
            let mask = (1i64 << of_row.len()) - 1;
            let takes = vec![g.i32(139), Of(buffer), Of(at), nothing, g.i8(mask), g.i32(4)];
            let four = begin.makes(g.call(like, read, takes)?);
            for (column, a) in of_row.iter().enumerate() {
                if a[n] {
                    let one = begin.makes(vec![Raw(26), Of(four), Raw(column as u64)]);
                    let float = left[row * 4 + column].float;
                    bits[row * 4 + column][n] = Some(if float { begin.to(one, number, way::BITS) } else { one });
                }
            }
        }
    }
    let weighed: Vec<Option<Value>> = left
        .iter()
        .zip(&bits)
        .map(|(l, of)| {
            let (true, [Some(first), Some(b), Some(c)]) = (l.linear, *of) else { return of[0] };
            let mut sum = first;
            for (corner, weight) in [(b, weight[1]), (c, weight[2])] {
                let Some(weight) = weight else { return None };
                let apart = begin.makes(vec![Raw(2), Of(corner), Of(first), Raw(way::LESS), FAST]);
                let part = begin.makes(vec![Raw(2), Of(apart), Of(weight), Raw(way::TIMES), FAST]);
                sum = begin.makes(vec![Raw(2), Of(sum), Of(part), Raw(way::SUM), FAST]);
            }
            Some(sum)
        })
        .collect();

    let first = first_instruction(p)?;
    for u in &p.uses {
        let Some(n) = of(u) else { continue };
        let row = p.elements[u.element].1;
        used[row] &= !(1 << (p.rows[row].first() + u.column));
        let value = if p.name(u.function).starts_with("dx.op.attributeAtVertex") { bits[n][corner(p, u)?]? } else { weighed[n]? };
        if u.item == first {
            begin.instead = Some(value);
        } else {
            g.changes.insert(u.item, Change { steps: Vec::new(), instead: Some(named_first(value)) });
        }
    }
    g.changes.insert(first, begin);
    let parts = [left.iter().map(|l| (l.input, l.column)).collect()];
    g.whole(&elements, &used, &parts, Needs::HEAP.and(Needs::WEIGHTS))
}

/// The type of what four numbers are read as: that of the function which the program has for it.
fn returned(p: &Program) -> Option<u64> {
    let function = *p.functions.iter().find(|f| f.1 == "dx.op.rawBufferLoad.i32")?.0;
    let kind = p.module.record(*p.declared.get(&function)?)[1];
    match *p.module.record(*p.types.get(kind as usize)?) {
        [21, _, returns, ..] => Some(returns),
        _ => None,
    }
}
