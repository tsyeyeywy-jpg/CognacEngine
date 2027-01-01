//! Puts two 16-bit numbers that a mesh program hands on into the place of one, and leaves out those that are the same for every vertex.
//!
//! The title's programs were made for a card that hands on 16-bit numbers as such. The translation keeps their values (each goes through
//! `f32tof16` and back) but hands them on as 32-bit ones, and the card keeps room for those: 26 of the 49 numbers of a car's body are such halves,
//! and with them the card holds one group at a time where it could hold two. (A number declared as 16 bits wide takes as much room as any other on
//! an RTX 3060, so this has to put them together itself.) Parts of a colour, whole numbers of 8 bits by 1/255, are taken for halves as well.
//!
//! Here the mesh program gets one more store for each two halves, of both as one whole number that is not interpolated, and the pixel program
//! takes them apart and weighs the three corners' values as the card would have. The old outputs stay where they are, read by nothing: what
//! follows ([`super::trimmed`]) leaves them out.
//!
//! Where that does not do, two more things may ([`Cross`], `LARP_MESH_CROSS=0`: not). Parts of a colour go by fours. And a surface comes with
//! three directions, the third of which the mesh program works out of the other two: the pixel program does that again, for each corner. The two
//! dearest programs of leaves hand on 29 numbers, 27 with halves together and 23 so: the card holds four groups of them instead of three.

use super::*;

/// The name of the outputs with two halves in each column.
const NAME: &[u8] = b"PAIRS";
pub(super) const WEIGHTS: &[u8] = b"SV_Barycentrics";
/// From sixteen bits to a number.
const BACK: &str = "dx.op.legacyF16ToF32";

/// Kinds of numbers in a signature.
pub(super) const WHOLE: u32 = 1;
pub(super) const FLOAT: u32 = 3;
/// Ways to interpolate, as the metadata has them.
pub(super) const NOT: i64 = 1;
pub(super) const LINEAR: i64 = 2;

/// What a program says it needs, in its metadata and in the container.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Needs(pub(super) i64, pub(super) u32);

impl Needs {
    /// For one that weighs corners itself.
    pub(super) const WEIGHTS: Self = Self(1 << 22, 1 << 17);
    /// For one that names a view by its number in the heap.
    pub(super) const HEAP: Self = Self(1 << 30, 1 << 25);
    /// For one whose threads know of each other.
    pub(super) const WAVES: Self = Self(1 << 19, 1 << 14);

    pub(super) fn and(self, other: Self) -> Self {
        Self(self.0 | other.0, self.1 | other.1)
    }

    fn any(self) -> bool {
        self != Self::default()
    }
}

/// A column handed on: the mesh program's store of it and where the pixel program has it.
#[derive(Clone, Copy)]
struct Half {
    /// The store, its number among the instructions, and the value made next.
    store: usize,
    instruction: u64,
    next: u64,
    from: Origin,
    input: usize,
    column: u32,
    /// Not interpolated.
    flat: bool,
    /// How often the pixel program names it.
    reads: usize,
}

/// Where the bits of a half come from.
#[derive(Clone, Copy)]
enum Origin {
    /// The low half of this whole number.
    Word(u64),
    /// This number, which is one of several halves: the program chooses (nought for a vertex past the last, for one). It loses nothing on its way back.
    Number(u64),
    /// This number, which is a whole one of sixteen bits by the constant with these bits. The whole one is handed on. Whether it is one of eight.
    Scaled(u64, u64, bool),
    /// This number as it is: all of its bits.
    Whole(u64),
}

/// What shares a new column, from its low bits on: one whole number, two halves, or up to four parts of eight bits.
struct Word {
    parts: Vec<Half>,
    /// The cross product whose turn is in the last bit: that of one of its numbers, which is then off by as much as any sum of it would be.
    turn: Option<usize>,
}

impl Word {
    fn bits(&self) -> u32 {
        match self.parts.len() {
            1 => 32,
            2 => 16,
            _ => 8,
        }
    }

    fn saves(&self) -> usize {
        self.parts.len() - 1
    }

    /// What it costs the pixel program, more or less.
    fn costs(&self) -> usize {
        self.parts.iter().map(|h| h.reads * if h.flat { 1 } else { 4 }).sum()
    }
}

/// Three columns that are the cross product of six others, turned round or not.
struct Cross {
    /// The product, then the first and the second it is of: x, y and z of each.
    of: [[Half; 3]; 3],
}

/// The axes of the two products whose difference an axis of a cross product is: of the first and the second, less of the first and the second.
const fn axes(axis: usize) -> [usize; 4] {
    [(axis + 1) % 3, (axis + 2) % 3, (axis + 2) % 3, (axis + 1) % 3]
}

/// A column that is the same number for every vertex.
struct Same {
    input: usize,
    column: u32,
    bits: u64,
}

struct Plan {
    same: Vec<Same>,
    words: Vec<Word>,
    crosses: Vec<Cross>,
}

impl Plan {
    /// Whether it has more than two halves in a column.
    fn more(&self) -> bool {
        self.words.iter().any(|w| w.parts.len() != 2)
    }

    /// The new columns of what the cross product is of.
    fn words_of(&self, cross: usize) -> Option<[[usize; 3]; 2]> {
        let word = |h: &Half| self.words.iter().position(|w| w.parts.len() == 1 && (w.parts[0].input, w.parts[0].column) == (h.input, h.column));
        let of = &self.crosses[cross].of;
        let three = |n: usize| Some([word(&of[n][0])?, word(&of[n][1])?, word(&of[n][2])?]);
        Some([three(1)?, three(2)?])
    }
}

/// The pair with its halves put together, if the card then holds more groups of it at a time than of the pair without what is not read.
pub(super) fn joined(mesh: &[u8], pixel: &[u8], below: u32) -> Option<Pair> {
    planned(mesh, pixel, below, |m, p, plan| Some([mesh_side(m, plan)?, pixel_side(p, plan)?]))
}

/// Whether [`joined`] has something to do, and then whether that is more than to put halves together.
pub(super) fn may(mesh: &[u8], pixel: &[u8], below: u32) -> Option<bool> {
    planned(mesh, pixel, below, |_, _, plan| Some(plan.more()))
}

/// Whether parts of colours go by fours and cross products are left to the pixel program.
pub(super) fn crosses() -> bool {
    static CROSSES: OnceLock<bool> = OnceLock::new();
    *CROSSES.get_or_init(|| super::super::dlss_inputs::says("LARP_MESH_CROSS"))
}

fn planned<T>(mesh: &[u8], pixel: &[u8], below: u32, then: impl FnOnce(&Program, &Program, &Plan) -> Option<T>) -> Option<T> {
    let (mesh, pixel) = (Container::parse(mesh)?, Container::parse(pixel)?);
    let (outputs, inputs) = (rows(part(&mesh, OSG1)?)?, rows(part(&pixel, ISG1)?)?);
    let pixel = Pixel::new(&pixel, &inputs);
    let (read, holds) = reads(&mesh, &outputs, &pixel)?;
    let holds = |numbers: usize| holds(&mut std::iter::repeat_n(1, numbers));
    let numbers: usize = read.iter().map(|r| r.1.count_ones() as usize).sum();
    // The signatures alone tell of most that there is enough room, or that nothing would bring more.
    let of = outputs.iter().zip(&read).filter(|(o, r)| r.0.is_some() && o.at(16) == FLOAT);
    let could: usize = of.map(|(_, r)| r.1.count_ones() as usize).sum();
    let held = holds(numbers);
    if held >= below || holds(numbers - could) <= held {
        return None;
    }
    let m = Program::read(&mesh, 1, &outputs)?;
    let p = pixel.program()?;
    let plan = plan(&m, p, &read, numbers, &holds, crosses())?;
    then(&m, p, &plan)
}

impl Program<'_> {
    pub(super) fn name(&self, function: u64) -> &str {
        self.functions.get(&function).map_or("", String::as_str)
    }

    /// The name of the function that the call `item` calls, `next` being the number of the value made next.
    pub(super) fn called(&self, item: usize, next: u64) -> &str {
        next.checked_sub(self.module.record(item)[4]).map_or("", |f| self.name(f))
    }

    /// Whether a number is a half whatever way the program came to it: one of `words`' values, a constant that is one, or either of two such.
    fn half(&self, words: &Map<u64, u64>, value: u64, deep: u32) -> bool {
        if words.contains_key(&value) || self.float(value).is_some_and(fits_a_half) {
            return true;
        }
        if deep == 0 {
            return false;
        }
        if let Some(whole) = self.widened(value) {
            // Up to here halves have no gaps.
            return self.most(whole, deep) <= 2048;
        }
        self.one_of(value).is_some_and(|of| of.iter().all(|&v| self.half(words, v, deep - 1)))
    }

    /// The bits of the constant by which a number is a whole one of sixteen bits, or nought, whatever way the program came to it. With the most that
    /// the whole one may be.
    fn scaled(&self, value: u64, deep: u32) -> Option<(u64, u64)> {
        if deep == 0 {
            return None;
        }
        if let Some(&[2, a, b, 2, ..]) = self.made.get(&value).map(|&item| self.module.record(item)) {
            let (a, b) = (value.checked_sub(a)?, value.checked_sub(b)?);
            let (whole, by) = self.float(b).map(|by| (a, by)).or_else(|| Some((b, self.float(a)?)))?;
            let step = f32::from_bits(by as u32);
            let whole = self.widened(whole)?;
            let most = self.most(whole, deep);
            return ((1e-6..1e6).contains(&step) && most <= 0xffff).then_some((by, most));
        }
        let mut by: Option<(u64, u64)> = None;
        for v in self.one_of(value)? {
            if self.float(v) != Some(0) {
                let (of, most) = self.scaled(v, deep - 1)?;
                let all = by.get_or_insert((of, most));
                if all.0 != of {
                    return None;
                }
                all.1 = all.1.max(most);
            }
        }
        by
    }

    /// The whole number without a sign that this number was.
    fn widened(&self, value: u64) -> Option<u64> {
        match self.module.record(*self.made.get(&value)?) {
            &[3, whole, _, 5, ..] => value.checked_sub(whole),
            _ => None,
        }
    }

    /// What a value may be, if the program chooses between several.
    fn one_of(&self, value: u64) -> Option<Vec<u64>> {
        match self.module.record(*self.made.get(&value)?) {
            [29, yes, no, _, ..] => Some(vec![value.checked_sub(*yes)?, value.checked_sub(*no)?]),
            // Values count back with their sign in the last bit, for some come later on.
            [16, _, from @ ..] if from.len() >= 2 => {
                from.as_chunks::<2>().0.iter().map(|&[v, _]| if v & 1 == 0 { value.checked_sub(v >> 1) } else { value.checked_add(v >> 1) }).collect()
            }
            _ => None,
        }
    }

    /// No whole number that this value may be is above this.
    fn most(&self, value: u64, deep: u32) -> u64 {
        let whole = |v: u64| self.integer(v).and_then(|v| u64::try_from(v).ok());
        let most = || {
            if let Some(of) = self.one_of(value) {
                return of.iter().map(|&v| self.most(v, deep - 1)).max();
            }
            let Some(&item) = self.made.get(&value) else {
                // Some bits out of a number: how many, from where, of what.
                let call = self.calls.partition_point(|c| c.1 < value);
                let &(item, next) = self.calls[call..].iter().take_while(|c| c.1 == value).last()?;
                let &[34, _, _, _, _, op, bits, ..] = self.module.record(item) else { return None };
                let of = |v: u64| whole(next.checked_sub(v)?);
                return (self.called(item, next) == "dx.op.tertiary.i32" && of(op) == Some(52)).then(|| of(bits)).flatten().map(|n| (1 << (n & 31)) - 1);
            };
            let &[2, a, b, how, ..] = self.module.record(item) else { return None };
            let (a, b) = (value.checked_sub(a)?, value.checked_sub(b)?);
            match how {
                8 => {
                    let &[7, width] = self.module.record(*self.types.get(self.constants.get(&b)?.0 as usize)?) else { return None };
                    let all = u64::MAX.checked_shr(64u32.checked_sub(width as u32)?)?;
                    Some(self.most(a, deep - 1).min(all) >> whole(b).filter(|&n| n < width)?)
                }
                10 => Some(self.most(a, deep - 1).min(self.most(b, deep - 1))),
                _ => None,
            }
        };
        whole(value).or_else(|| (deep > 0).then(most).flatten()).unwrap_or(u64::MAX)
    }

    /// What this number is worked out of in this way: 0 a sum, 1 a difference, 2 a product.
    fn two(&self, value: u64, way: u64) -> Option<[u64; 2]> {
        match self.module.record(*self.made.get(&value)?) {
            &[2, a, b, how, ..] if how == way => Some([value.checked_sub(a)?, value.checked_sub(b)?]),
            _ => None,
        }
    }

    /// What this number is the negative of.
    fn negated(&self, value: u64) -> Option<u64> {
        let [nought, of] = self.two(value, 1)?;
        (self.float(nought)? << 1 & 0xffff_ffff == 0).then_some(of)
    }

    /// The numbers of the two products whose difference this is.
    fn products(&self, value: u64) -> Option<[u64; 4]> {
        if let Some([a, b]) = self.two(value, 1) {
            let ([a, b], [c, d]) = (self.two(a, 2)?, self.two(b, 2)?);
            return Some([a, b, c, d]);
        }
        let call = self.calls.partition_point(|c| c.1 < value);
        let &(item, next) = self.calls[call..].iter().take_while(|c| c.1 == value).last()?;
        let &[34, _, _, _, _, op, a, b, c, ..] = self.module.record(item) else { return None };
        // A product and a sum in one.
        if self.called(item, next) != "dx.op.tertiary.f32" || !matches!(self.integer(next.checked_sub(op)?)?, 46 | 47) {
            return None;
        }
        let [c, d] = self.two(self.negated(next.checked_sub(c)?)?, 2)?;
        Some([next.checked_sub(a)?, next.checked_sub(b)?, c, d])
    }

    /// The same of a number that may be turned round.
    fn turned_products(&self, value: u64) -> Option<[u64; 4]> {
        let one = |v: u64| self.float(v).is_some_and(|bits| bits & 0x7fff_ffff == 0x3f80_0000);
        let turns = |v: u64| one(v) || self.one_of(v).is_some_and(|of| of.into_iter().all(one));
        self.products(value).or_else(|| match self.two(value, 2)? {
            [of, turn] if turns(turn) => self.products(of),
            [turn, of] if turns(turn) => self.products(of),
            _ => None,
        })
    }

    /// The number that a choice of it and nought is, by the way that led there, and these ways. Any other is itself.
    fn or_nought(&self, value: u64) -> (u64, Option<[u64; 2]>) {
        let choice = || {
            let &[16, _, _, from, _, other] = self.module.record(*self.made.get(&value)?) else { return None };
            let of = self.one_of(value)?;
            match [self.float(of[0]), self.float(of[1])] {
                [Some(0), None] => Some((of[1], Some([other, from]))),
                [None, Some(0)] => Some((of[0], Some([from, other]))),
                _ => None,
            }
        };
        choice().unwrap_or((value, None))
    }

    /// The bits of a 32-bit constant.
    fn float(&self, value: u64) -> Option<u64> {
        let &(kind, item) = self.constants.get(&value)?;
        match (self.module.record(*self.types.get(kind as usize)?), self.module.record(item)) {
            // (What is not defined may as well be nothing.)
            ([3], [2 | 3]) => Some(0),
            ([3], &[6, bits]) => Some(bits),
            _ => None,
        }
    }

    /// The metadata of the element that `row` is.
    fn element(&self, row: usize) -> Option<&[u64]> {
        self.meta(self.elements.iter().find(|e| e.1 == row)?.0)
    }

    pub(super) fn interpolation(&self, row: usize) -> Option<i64> {
        self.meta_integer(self.element(row)?[6])
    }
}

/// Whether a 32-bit number has a 16-bit one of the same value.
fn fits_a_half(bits: u64) -> bool {
    let number = f32::from_bits(bits as u32);
    let size = number.abs();
    let step = if size < 2f32.powi(-14) { 2f32.powi(-24) } else { 2f32.powi(size.log2().floor() as i32 - 10) };
    size == 0.0 || size <= 65504.0 && (number / step).fract() == 0.0
}

fn plan(m: &Program, p: &Program, read: &Read, numbers: usize, holds: &impl Fn(usize) -> u32, crosses: bool) -> Option<Plan> {
    // The whole number that a half came from.
    let mut words: Map<u64, u64> = Map::default();
    for &(item, next) in &m.calls {
        if m.called(item, next) == BACK {
            words.insert(next, next.checked_sub(*m.module.record(item).get(6)?)?);
        }
    }
    let origin = |value: u64| match words.get(&value) {
        Some(&word) => Origin::Word(word),
        // (Without any the program has no way from one to the other that what is new could be called like.)
        None if !words.is_empty() && m.half(&words, value, 4) => Origin::Number(value),
        None => m.scaled(value, 4).map_or(Origin::Whole(value), |(by, most)| Origin::Scaled(value, by, most <= 0xff)),
    };
    // The one store of each column.
    let mut stores: Map<(usize, u32), Option<&Use>> = Map::default();
    for u in &m.uses {
        stores.entry((m.elements[u.element].1, u.column)).and_modify(|s| *s = None).or_insert(Some(u));
    }
    let mut taken: Map<(usize, u32), (usize, bool)> = Map::default();
    for u in &p.uses {
        let (times, usual) = taken.entry((p.elements[u.element].1, u.column)).or_insert((0, true));
        *times += 1;
        *usual &= matches!(p.name(u.function), "dx.op.loadInput.f32" | "dx.op.attributeAtVertex.f32");
    }

    let mut same = Vec::new();
    // By the block and the vertex they are stored in and for. The whole ones are by their elements too.
    let mut halves: BTreeMap<(usize, u64), Vec<Half>> = BTreeMap::new();
    let mut wholes: BTreeMap<(usize, u64, usize), [Option<(Half, u64)>; 4]> = BTreeMap::new();
    for (row, &(input, columns)) in read.iter().enumerate() {
        let Some(input) = input.filter(|&i| m.rows[row].at(16) == FLOAT && p.rows[i].at(16) == FLOAT) else { continue };
        for column in (0..4u32).filter(|c| columns >> c & 1 != 0).map(|c| c - m.rows[row].first()) {
            let (Some(&Some(u)), Some(&(reads, true))) = (stores.get(&(row, column)), taken.get(&(input, column))) else { continue };
            let &[_, _, _, _, _, _, _, _, _, value, vertex] = m.module.record(u.item) else { return None };
            let (value, vertex) = (u.next.checked_sub(value)?, u.next.checked_sub(vertex)?);
            if let Some(bits) = m.float(value) {
                same.push(Same { input, column, bits });
            } else if let Some(way @ (NOT | LINEAR)) = p.interpolation(input) {
                let from = origin(value);
                let block = m.ends.partition_point(|&end| end < u.instruction);
                let half = Half { store: u.item, instruction: u.instruction, next: u.next, from, input, column, flat: way == NOT, reads };
                match from {
                    Origin::Whole(_) => wholes.entry((block, vertex, row)).or_default()[column as usize] = Some((half, value)),
                    _ => halves.entry((block, vertex)).or_default().push(half),
                }
            }
        }
    }
    let before = holds(numbers);
    let numbers = numbers - same.len();
    for of in halves.values_mut() {
        // Those that cost the pixel program least come first.
        of.sort_by_key(|h| (!h.flat, h.reads));
    }
    let two = |of: &[Half]| -> Vec<Word> { of.as_chunks::<2>().0.iter().map(|two| Word { parts: two.to_vec(), turn: None }).collect() };
    let mut pairs: Vec<Word> = halves.values().flat_map(|of| two(of)).collect();
    pairs.sort_by_key(|w| (w.parts.iter().filter(|h| !h.flat).count(), w.parts.iter().map(|h| h.reads).sum::<usize>()));
    let most = holds(numbers - pairs.len());
    if let Some(plan) = crosses.then(|| more(m, &halves, &wholes, numbers, holds, most.max(before), two)).flatten() {
        return Some(Plan { same, ..plan });
    }
    if most <= before {
        return None;
    }
    // No more than it takes.
    while pairs.len().checked_sub(1).is_some_and(|fewer| holds(numbers - fewer) == most) {
        pairs.pop();
    }
    Some(Plan { same, words: pairs, crosses: Vec::new() })
}

/// The same with parts of eight bits by fours and the cross products left to the pixel program, if the card then holds more than `most` groups.
fn more(
    m: &Program,
    halves: &BTreeMap<(usize, u64), Vec<Half>>,
    wholes: &BTreeMap<(usize, u64, usize), [Option<(Half, u64)>; 4]>,
    numbers: usize,
    holds: &impl Fn(usize) -> u32,
    most: u32,
    two: impl Fn(&[Half]) -> Vec<Word>,
) -> Option<Plan> {
    let mut words = Vec::new();
    for of in halves.values() {
        let small = |h: &Half| matches!(h.from, Origin::Scaled(_, _, true));
        let (bytes, mut others): (Vec<Half>, Vec<Half>) = of.iter().partition(|h| small(h));
        let (fours, rest) = bytes.as_chunks::<4>();
        words.extend(fours.iter().map(|four| Word { parts: four.to_vec(), turn: None }));
        if rest.len() == 3 {
            words.push(Word { parts: rest.to_vec(), turn: None });
        } else {
            others.extend(rest);
            others.sort_by_key(|h| (!h.flat, h.reads));
        }
        words.extend(two(&others));
    }
    let mut crosses = cross_products(m, wholes);
    let saved = |words: &[Word], crosses: &[Cross]| words.iter().map(Word::saves).sum::<usize>() + 3 * crosses.len();
    let best = holds(numbers - saved(&words, &crosses));
    if best <= most {
        return None;
    }
    // No more than it takes: what costs the pixel program most for what it saves goes first. A cross product does.
    for n in (0..crosses.len()).rev() {
        if holds(numbers - (saved(&words, &crosses) - 3)) == best {
            crosses.remove(n);
        }
    }
    words.sort_by_key(|w| w.costs() * 12 / w.saves());
    for n in (0..words.len()).rev() {
        if holds(numbers - (saved(&words, &crosses) - words[n].saves())) == best {
            words.remove(n);
        }
    }
    for (n, cross) in crosses.iter().enumerate() {
        for (i, half) in cross.of[1..].iter().flatten().enumerate() {
            words.push(Word { parts: vec![*half], turn: (i == 3).then_some(n) });
        }
    }
    Some(Plan { same: Vec::new(), words, crosses })
}

/// The elements that are cross products of others, each of these in one product only.
fn cross_products(m: &Program, wholes: &BTreeMap<(usize, u64, usize), [Option<(Half, u64)>; 4]>) -> Vec<Cross> {
    type Three = [(Half, u64); 3];
    let mut found: Vec<(Cross, [usize; 3])> = Vec::new();
    let all: Vec<((usize, u64), usize, Three)> = wholes
        .iter()
        .filter_map(|(&(block, vertex, row), &[x, y, z, _])| Some(((block, vertex), row, [x?, y?, z?])))
        .filter(|(_, _, of)| of.iter().all(|(h, _)| !h.flat))
        .collect();
    // (A vertex past the last has nought for all of them, by one way.)
    let numbers = |of: &Three| {
        let of = of.map(|(_, value)| m.or_nought(value));
        (of[0].1 == of[1].1 && of[1].1 == of[2].1).then_some((of.map(|o| o.0), of[0].1))
    };
    for (at, row, product) in &all {
        let Some((of, way)) = numbers(product) else { continue };
        let [Some(x), Some(y), Some(z)] = of.map(|v| m.turned_products(v)) else { continue };
        let taken = |row: usize| found.iter().any(|f| f.1.contains(&row));
        let others = || all.iter().filter(|o| o.0 == *at && o.1 != *row && !taken(o.1));
        let fits = |first: &[u64; 3], second: &[u64; 3]| {
            [x, y, z].iter().enumerate().all(|(axis, &[a, b, c, d])| {
                let [i, j, k, l] = axes(axis);
                let same = |p: [u64; 2], q: [u64; 2]| p == q || p == [q[1], q[0]];
                same([a, b], [first[i], second[j]]) && same([c, d], [first[k], second[l]])
            })
        };
        let pair = others().flat_map(|a| others().map(move |b| (a, b))).find(|(a, b)| {
            let (Some(a), Some(b)) = (numbers(&a.2), numbers(&b.2)) else { return false };
            a.1 == way && b.1 == way && fits(&a.0, &b.0)
        });
        if let (Some((a, b)), false) = (pair, taken(*row)) {
            let rows = [*row, a.1, b.1];
            found.push((Cross { of: [product, &a.2, &b.2].map(|three| three.map(|(half, _)| half)) }, rows));
        }
    }
    found.into_iter().map(|f| f.0).collect()
}

/// A value: one the program has, or a new one.
#[derive(Clone, Copy)]
pub(super) enum Value {
    Old(u64),
    Constant(usize),
    Function(usize),
    /// What a step of the same change made, counted among those that make one.
    Step(usize),
    /// The same of the change at the function's first instruction.
    First(usize),
}

#[derive(Clone, Copy)]
pub(super) enum Operand {
    Raw(u64),
    Of(Value),
}
pub(super) use Operand::{Of, Raw};

/// A new instruction.
pub(super) struct Step {
    pub(super) record: Vec<Operand>,
    pub(super) makes: bool,
}

/// New instructions in front of an old one, or in its place.
#[derive(Default)]
pub(super) struct Change {
    pub(super) steps: Vec<Step>,
    /// What stands for the value of the old one, which goes.
    pub(super) instead: Option<Value>,
}

impl Change {
    pub(super) fn makes(&mut self, record: Vec<Operand>) -> Value {
        self.steps.push(Step { record, makes: true });
        Value::Step(self.steps.iter().filter(|s| s.makes).count() - 1)
    }
}

/// An element that is new to a signature.
pub(super) struct Element {
    pub(super) name: &'static [u8],
    pub(super) index: u32,
    pub(super) system: u32,
    /// The kind of its numbers in the signature, and what it means in the metadata.
    pub(super) numbers: u32,
    pub(super) means: u8,
    pub(super) way: i64,
    pub(super) register: Option<usize>,
    pub(super) columns: u32,
    /// The columns used.
    pub(super) used: u8,
}

impl Element {
    fn mask(&self) -> u8 {
        (1 << self.columns) - 1
    }
}

/// A program with more in it.
pub(super) struct Grown<'a, 'b> {
    pub(super) p: &'b Program<'a>,
    types: Vec<Vec<u64>>,
    /// Type and record.
    constants: Vec<(u64, Vec<u64>)>,
    /// Name and record.
    functions: Vec<(String, Vec<u64>)>,
    metadata: Vec<Vec<u64>>,
    pub(super) changes: Map<usize, Change>,
    edits: Edits,
    /// The number behind the module's constants: what is new comes there. Only functions follow, in a program that went through this before.
    behind: u64,
}

impl<'a, 'b> Grown<'a, 'b> {
    pub(super) fn new(p: &'b Program<'a>) -> Self {
        Self {
            p,
            types: Vec::new(),
            constants: Vec::new(),
            functions: Vec::new(),
            metadata: Vec::new(),
            changes: Map::default(),
            edits: Edits::default(),
            behind: p.constants.keys().filter(|&&v| v < p.own).max().map_or(p.own, |v| v + 1),
        }
    }

    pub(super) fn kind(&mut self, record: &[u64]) -> u64 {
        let old = self.p.types.iter().position(|&t| self.p.module.record(t) == record);
        let new = || self.types.iter().position(|t| t == record).map(|n| n + self.p.types.len());
        (match old.or_else(new) {
            Some(number) => number,
            None => {
                self.types.push(record.to_vec());
                self.p.types.len() + self.types.len() - 1
            }
        }) as u64
    }

    pub(super) fn constant(&mut self, kind: u64, record: Vec<u64>) -> Value {
        let at = self.constants.iter().position(|(k, r)| *k == kind && *r == record);
        Value::Constant(at.unwrap_or_else(|| {
            self.constants.push((kind, record));
            self.constants.len() - 1
        }))
    }

    pub(super) fn integer(&mut self, width: u64, value: i64) -> Value {
        if let Some(&old) = self.p.shared.get(&(width, value)) {
            return Value::Old(old);
        }
        let kind = self.kind(&[7, width]);
        let record = if value == 0 { vec![2] } else { vec![4, value.unsigned_abs() << 1 | u64::from(value < 0)] };
        self.constant(kind, record)
    }

    pub(super) fn i32(&mut self, value: impl Into<i64>) -> Operand {
        Of(self.integer(32, value.into()))
    }

    pub(super) fn i8(&mut self, value: impl Into<i64>) -> Operand {
        Of(self.integer(8, value.into()))
    }

    /// The function `name`: one like `like`, which the program has, if it does not have it.
    pub(super) fn function(&mut self, name: &str, returns: &[u64], takes: &[&[u64]], like: &str) -> Option<Value> {
        let returns = self.kind(returns);
        let takes: Vec<u64> = takes.iter().map(|t| self.kind(t)).collect();
        self.function_of(name, returns, &takes, like)
    }

    /// [`Self::function`], by the numbers of the types it gives and takes.
    pub(super) fn function_of(&mut self, name: &str, returns: u64, takes: &[u64], like: &str) -> Option<Value> {
        let find = |name: &str| self.p.functions.iter().find(|f| f.1 == name).map(|f| *f.0);
        if let Some(old) = find(name) {
            return Some(Value::Old(old));
        }
        if let Some(new) = self.functions.iter().position(|f| f.0 == name) {
            return Some(Value::Function(new));
        }
        let mut record = self.p.module.record(*self.p.declared.get(&find(like)?)?).to_vec();
        let kind = [&[21, 0, returns][..], takes].concat();
        record[1] = self.kind(&kind);
        self.functions.push((name.to_owned(), record));
        Some(Value::Function(self.functions.len() - 1))
    }

    /// A call of `function` with what the call `like` says of itself.
    pub(super) fn call(&mut self, like: usize, function: Value, takes: Vec<Operand>) -> Option<Vec<Operand>> {
        let r = self.p.module.record(like);
        let kind = match function {
            Value::Old(f) => self.p.module.record(*self.p.declared.get(&f)?)[1],
            Value::Function(f) => self.functions[f].1[1],
            _ => return None,
        };
        Some([vec![Raw(34), Raw(r[1]), Raw(r[2]), Raw(kind), Of(function)], takes].concat())
    }

    /// A new record of metadata: the reference to it.
    fn note(&mut self, record: Vec<u64>) -> u64 {
        self.metadata.push(record);
        (self.p.metadata.len() + self.metadata.len()) as u64
    }

    fn number(&mut self, width: u64, value: i64) -> u64 {
        let (kind, value) = (self.kind(&[7, width]), self.integer(width, value));
        let value = self.module_value(value);
        self.note(vec![2, kind, value])
    }

    /// The number of a value that stands outside of the function. (Constants come before functions. Numbers of functions are not asked for before
    /// all constants are there.)
    pub(super) fn module_value(&self, value: Value) -> u64 {
        match value {
            Value::Old(value) => value + if value < self.behind { 0 } else { (self.constants.len() + self.functions.len()) as u64 },
            Value::Constant(n) => self.behind + n as u64,
            Value::Function(n) => self.behind + (self.constants.len() + n) as u64,
            Value::Step(_) | Value::First(_) => unreachable!("a step's value outside of its change"),
        }
    }

    /// The register behind the last one in use.
    pub(super) fn free(&self) -> usize {
        self.p.columns(&self.p.rows.iter().map(Row::mask).collect::<Vec<_>>()).div_ceil(4)
    }

    /// The program with these elements behind its own, `used` being the columns used of its own now, and `parts` the old columns that each new
    /// one is for.
    pub(super) fn whole(mut self, elements: &[Element], used: &[u8], parts: &[Vec<(usize, u32)>], needs: Needs) -> Option<Vec<u8>> {
        let p = self.p;
        let registers = elements.iter().filter_map(|e| e.register).map(|r| r + 1).max().unwrap_or_else(|| self.free());
        // (The last register's last column in use: with what is packed, that of the last new one.)
        let packed = elements.iter().rev().find_map(|e| Some(e.register? * 4 + e.columns as usize));
        let columns = packed.unwrap_or_else(|| p.columns(&p.rows.iter().map(Row::mask).collect::<Vec<_>>()));
        let place = |(row, column): (usize, u32)| Some(p.rows[row].register()? * 4 + (p.rows[row].first() + column) as usize);
        let first_new = self.free() * 4;
        // A new column goes wherever its halves went.
        let table = |old: &[u32], each: usize, columns: usize| -> Option<Vec<u32>> {
            let mut new = old.to_vec();
            new.resize(each * columns, 0);
            for (n, of) in parts.iter().enumerate() {
                for &part in of {
                    let from = place(part)?;
                    for word in 0..each {
                        let bits = *old.get(each * from + word)?;
                        *new.get_mut(each * (first_new + n) + word)? |= bits;
                    }
                }
            }
            Some(new)
        };

        self.view_state(columns, &table)?;
        self.describe(elements, used, needs)?;
        self.body()?;
        self.append_all()?;
        let code = p.module.with(&self.edits)?;

        let mut dxil = part(p.container, DXIL)?[..24].to_vec();
        put(&mut dxil, 4, ((24 + code.len()) / 4) as u32);
        put(&mut dxil, 20, code.len() as u32);
        dxil.extend(code);
        let signature = [ISG1, OSG1][p.side];
        let mut all = Vec::with_capacity(p.container.parts.len());
        for part in &p.container.parts {
            all.push((part.fourcc, match part.fourcc {
                DXIL => Cow::Owned(std::mem::take(&mut dxil)),
                PSV0 => Cow::Owned(self.validation(part.data, elements, registers, &table)?),
                HASH => Cow::Owned(vec![0; part.data.len()]),
                FEATURES if needs.any() => {
                    let mut data = part.data.to_vec();
                    let features = word(&data, 0)? | needs.1;
                    put(&mut data, 0, features);
                    Cow::Owned(data)
                }
                name if name == signature => Cow::Owned(self.signature(part.data, elements, used)?),
                _ => Cow::Borrowed(part.data),
            }));
        }
        Some(super::whole(&all))
    }

    /// The array that says which outputs depend on which inputs, for `columns` of this side.
    fn view_state(&mut self, columns: usize, table: &impl Fn(&[u32], usize, usize) -> Option<Vec<u32>>) -> Option<()> {
        let Some(old) = self.p.view_state()? else { return Some(()) };
        let new = match (&old.words[..], self.p.side) {
            ([0, _, rest @ ..], 1) => [&[0, columns as u64][..], rest].concat(),
            ([inputs, outputs, rest @ ..], 0) => {
                let each = outputs.div_ceil(32) as usize;
                if rest.len() != *inputs as usize * each {
                    return None;
                }
                let rest: Vec<u32> = rest.iter().map(|&w| w as u32).collect();
                let new = table(&rest, each, columns)?;
                [vec![columns as u64, *outputs], new.into_iter().map(u64::from).collect()].concat()
            }
            _ => return None,
        };
        let kind = self.kind(&[11, new.len() as u64, old.of]);
        self.edits.insert(old.constant, vec![vec![1, kind], [vec![22], new].concat(), vec![1, old.kind]]);
        self.edits.insert(old.reference, vec![vec![2, kind, old.value]]);
        Some(())
    }

    /// The metadata: the elements, their list and what leads to it, written anew behind the old ones.
    fn describe(&mut self, elements: &[Element], used: &[u8], needs: Needs) -> Option<()> {
        let p = self.p;
        let mut list = vec![3];
        for &(reference, row) in &p.elements {
            let (of, used) = (&p.rows[row], used[row]);
            if used == p.used(of) {
                list.push(reference);
                continue;
            }
            let mut element = p.meta(reference)?.to_vec();
            element[11] = self.usage(used >> of.first());
            list.push(self.note(element));
        }
        for e in elements {
            let id = self.number(32, list.len() as i64 - 1);
            let name = self.note([vec![1], e.name.iter().map(|&c| u64::from(c)).collect()].concat());
            let kind = self.number(8, if e.numbers == FLOAT { 9 } else { 5 });
            let means = self.number(8, e.means.into());
            let index = self.number(32, e.index.into());
            let indices = self.note(vec![3, index]);
            let (way, one, columns) = (self.number(8, e.way), self.number(32, 1), self.number(8, e.columns.into()));
            let register = self.number(32, e.register.map_or(-1, |r| r as i64));
            let first = self.number(8, if e.register.is_some() { 0 } else { -1 });
            let usage = self.usage(e.used);
            list.push(self.note(vec![3, id, name, kind, means, indices, way, one, columns, register, first, usage]));
        }
        let mut signatures = p.meta(p.signatures)?.to_vec();
        signatures[1 + p.side] = self.note(list);
        let mut entry = p.meta(p.entry)?.to_vec();
        entry[3] = self.note(signatures);
        if needs.any() {
            entry[5] = self.needs(entry[5], needs.0)?;
        }
        let entry = self.note(entry);
        self.edits.insert(*p.named.get(&text("dx.entryPoints"))?, vec![vec![10, entry - 1]]);
        Some(())
    }

    /// What an element says of the columns used.
    fn usage(&mut self, used: u8) -> u64 {
        if used == 0 {
            return 0;
        }
        let (tag, used) = (self.number(32, 3), self.number(32, used.into()));
        self.note(vec![3, tag, used])
    }

    /// The entry's properties, with what else it needs.
    fn needs(&mut self, properties: u64, needs: i64) -> Option<u64> {
        const FLAGS: i64 = 0;
        let mut node = if properties == 0 { vec![3] } else { self.p.meta(properties)?.to_vec() };
        let flags = (1..node.len()).step_by(2).find(|&i| self.p.meta_integer(node[i]) == Some(FLAGS));
        if let Some(at) = flags {
            let old = self.p.meta_integer(*node.get(at + 1)?)?;
            node[at + 1] = self.number(64, old | needs);
        } else {
            let (tag, value) = (self.number(32, FLAGS), self.number(64, needs));
            node.splice(1..1, [tag, value]);
        }
        Some(self.note(node))
    }

    /// The function's instructions, with the changes and every operand counting back to what it named.
    fn body(&mut self) -> Option<()> {
        let (p, module) = (self.p, &self.p.module);
        let added = (self.constants.len() + self.functions.len()) as u64;
        let (mut inside, mut begins, mut list, mut made_of) = (false, p.own, Vec::new(), Vec::new());
        for (i, item) in module.items.iter().enumerate() {
            match (&item.what, item.block, module.record(i)) {
                (What::Enter | What::Leave, FUNCTION, _) => inside = matches!(item.what, What::Enter),
                (_, _, []) => {}
                (_, CONSTANTS, [1, ..]) if inside => {}
                (_, CONSTANTS, [code, ..]) if inside => {
                    match code {
                        // Nothing, a number, a text, numbers.
                        2..=6 | 8 | 9 | 22 => {}
                        // One made of others, which it names.
                        7 => made_of.push(i),
                        _ => return None,
                    }
                    begins += 1;
                }
                // (Names of values would have to follow.)
                (_, SYMBOLS, _) if inside => return None,
                (_, FUNCTION, [1 | 33 | 35, ..]) => {}
                (_, FUNCTION, r) => list.push((i, module.makes(&p.types, r)?)),
                _ => {}
            }
        }
        // (What is made first comes before all others: nothing is counted in front of it.)
        let made_first = begins + added;
        // Where each value and each instruction is then.
        let (mut values, mut numbers) = (Vec::with_capacity(list.len()), Vec::with_capacity(list.len()));
        let (mut next, mut number) = (begins + added, 0);
        for &(item, makes) in &list {
            let change = self.changes.get(&item);
            let first = next;
            if let Some(change) = change {
                next += change.steps.iter().filter(|s| s.makes).count() as u64;
                number += change.steps.len() as u64;
            }
            if let Some(instead) = change.and_then(|c| c.instead) {
                numbers.push(None);
                values.push(match instead {
                    Value::Step(n) => first + n as u64,
                    Value::First(n) => made_first + n as u64,
                    outside => self.module_value(outside),
                });
                continue;
            }
            numbers.push(Some(number));
            number += 1;
            if makes {
                values.push(next);
                next += 1;
            }
        }
        let of = |value: u64| match value {
            v if v < self.behind => Some(v),
            v if v < begins => Some(v + added),
            v => values.get((v - begins) as usize).copied(),
        };

        for item in made_of {
            let record = module.record(item);
            let moved = record[1..].iter().map(|&value| of(value)).collect::<Option<Vec<_>>>()?;
            self.edits.insert(item, vec![[vec![7], moved].concat()]);
        }
        let (mut old, mut next) = (begins, begins + added);
        for &(item, makes) in &list {
            let (change, first) = (self.changes.get(&item), next);
            let mut new = Vec::new();
            for step in change.map_or(&[][..], |c| &c.steps) {
                let operand = |o: &Operand| match *o {
                    Raw(value) => Some(value),
                    Of(Value::Step(n)) => next.checked_sub(first + n as u64),
                    Of(Value::First(n)) => next.checked_sub(made_first + n as u64),
                    Of(Value::Old(value)) => next.checked_sub(of(value)?),
                    Of(outside) => next.checked_sub(self.module_value(outside)),
                };
                new.push(step.record.iter().map(operand).collect::<Option<Vec<u64>>>()?);
                next += u64::from(step.makes);
            }
            if change.is_some_and(|c| c.instead.is_some()) {
                self.edits.insert(item, new);
            } else {
                let record = moved_on(module.record(item), old, next, &of)?;
                if !new.is_empty() || record != module.record(item) {
                    new.push(record);
                    self.edits.insert(item, new);
                }
                next += u64::from(makes);
            }
            old += u64::from(makes);
        }
        for (i, item) in module.items.iter().enumerate() {
            let r = module.record(i);
            if item.block == ATTACHMENTS && r.len() % 2 == 0 && !r.is_empty() {
                let new = numbers.get(r[1] as usize)?.map(|number| [&[r[0], number], &r[2..]].concat());
                self.edits.insert(i, new.into_iter().collect());
            }
        }
        Some(())
    }

    /// Puts what is new behind what the module has of its kind.
    fn append_all(&mut self) -> Option<()> {
        let p = self.p;
        let last = |block: u32| {
            let mut inside = false;
            let mut last = None;
            for (i, item) in p.module.items.iter().enumerate() {
                match (&item.what, item.block) {
                    (What::Enter | What::Leave, FUNCTION) => inside = matches!(item.what, What::Enter),
                    (What::Record(_), of) if of == block && !inside => last = Some(i),
                    _ => {}
                }
            }
            last
        };
        if !self.types.is_empty() {
            self.edits.insert(p.type_count, vec![vec![1, (p.types.len() + self.types.len()) as u64]]);
            p.append(&mut self.edits, *p.types.last()?, std::mem::take(&mut self.types));
        }
        let added = (self.constants.len() + self.functions.len()) as u64;
        for (i, item) in p.module.items.iter().enumerate() {
            if let (SYMBOLS, [1, value, name @ ..]) = (item.block, p.module.record(i))
                && (self.behind..p.own).contains(value)
            {
                self.edits.insert(i, vec![[&[1, value + added][..], name].concat()]);
            }
        }
        let symbols: Vec<_> = (0..self.functions.len())
            .map(|n| [vec![1, self.module_value(Value::Function(n))], text(&self.functions[n].0)].concat())
            .collect();
        let constants = last(CONSTANTS)?;
        let new = self.constants.iter().flat_map(|(kind, record)| [vec![1, *kind], record.clone()]).collect();
        p.append(&mut self.edits, constants, new);
        if !symbols.is_empty() {
            p.append(&mut self.edits, last(SYMBOLS)?, symbols);
            // Behind the block of the constants, as they are numbered.
            let leave = (constants..p.module.items.len()).find(|&i| matches!(p.module.items[i].what, What::Leave))?;
            self.edits.insert(leave, self.functions.iter().map(|f| f.1.clone()).collect());
        }
        p.append(&mut self.edits, *p.metadata.last()?, std::mem::take(&mut self.metadata));
        Some(())
    }

    fn signature(&self, old: &[u8], elements: &[Element], used: &[u8]) -> Option<Vec<u8>> {
        let rows = &self.p.rows;
        let (start, more) = (8 + 32 * rows.len(), 32 * elements.len() as u32);
        let mut names = old.get(start..)?.to_vec();
        let mut all = Vec::with_capacity(rows.len() + elements.len());
        for (row, &used) in rows.iter().zip(used) {
            let mut bytes = *row.bytes;
            put(&mut bytes, 4, row.at(4) + more);
            if used != self.p.used(row) {
                bytes[25] = if self.p.side == 0 { used } else { !used & 15 };
            }
            all.push(bytes);
        }
        // The SDK's compiler has each name once, the title's names stand there for each row.
        let once = word(part(self.p.container, PSV0)?, 0)? >= 52;
        for e in elements {
            let mut bytes = [0; 32];
            let name = [e.name, &[0]].concat();
            let known = names.windows(name.len()).position(|n| n == name).filter(|_| once);
            let at = known.unwrap_or(names.len());
            put(&mut bytes, 4, (start + at) as u32 + more);
            put(&mut bytes, 8, e.index);
            put(&mut bytes, 12, e.system);
            put(&mut bytes, 16, e.numbers);
            put(&mut bytes, 20, e.register.map_or(u32::MAX, |r| r as u32));
            bytes[24] = e.mask();
            // (Microsoft's compiler does not say of an input that it is read corner by corner.)
            bytes[25] = if self.p.side == 0 { e.used } else { !e.used & 15 };
            all.push(bytes);
            if known.is_none() {
                names.extend(name);
            }
        }
        names.resize(names.len().next_multiple_of(4), 0);
        // By their registers: what the card gives, which has none, comes last.
        all.sort_by_key(|bytes| word(bytes, 20));
        let mut out = [(all.len() as u32).to_le_bytes(), 8u32.to_le_bytes()].concat();
        out.extend(all.concat());
        out.extend(names);
        Some(out)
    }

    /// The part with what the runtime checks a pipeline by.
    fn validation(
        &self,
        old: &[u8],
        elements: &[Element],
        registers: usize,
        table: &impl Fn(&[u32], usize, usize) -> Option<Vec<u32>>,
    ) -> Option<Vec<u8>> {
        let side = self.p.side;
        let size = word(old, 0)? as usize;
        let mut info = old.get(4..4 + size)?.to_vec();
        if size < 36 || info[25] != 0 {
            return None;
        }
        let mut at = 4 + size;
        let mut take = |n: usize| {
            at += n;
            old.get(at - n..at)
        };
        let count = word(take(4)?, 0)? as usize;
        let mut out = [&old[..4], &[0; 0]].concat();
        let mut resources = (count as u32).to_le_bytes().to_vec();
        if count != 0 {
            let each = take(4)?;
            resources.extend_from_slice(each);
            resources.extend_from_slice(take(count * word(each, 0)? as usize)?);
        }
        let length = word(take(4)?, 0)? as usize;
        let mut texts = take(length)?.to_vec();
        let length = word(take(4)?, 0)? as usize;
        let mut indices = take(4 * length)?.to_vec();
        let counts = [info[28], info[29], info[30]].map(usize::from);
        if counts.iter().sum::<usize>() == 0 || word(take(4)?, 0)? != 16 {
            return None;
        }
        let mut all = take(16 * counts.iter().sum::<usize>())?.to_vec();
        let mut new = Vec::new();
        for e in elements {
            // (What the card gives has no name here.)
            let name = if e.means == 0 { texts.len() as u32 } else { 0 };
            if e.means == 0 {
                texts.extend_from_slice(e.name);
                texts.push(0);
            }
            new.extend(name.to_le_bytes());
            new.extend((indices.len() as u32 / 4).to_le_bytes());
            indices.extend(e.index.to_le_bytes());
            let placed = u8::from(e.register.is_some()) << 6;
            new.extend([1, e.register.unwrap_or(0) as u8, e.columns as u8 | placed, e.means, e.numbers as u8, e.way as u8, 0, 0]);
        }
        texts.resize(texts.len().next_multiple_of(4), 0);
        let behind = 16 * (counts[0] * side + counts[side]);
        all.splice(behind..behind, new);

        let vectors = usize::from(info[31 + side]);
        let each = (usize::from(info[32]) * 4).div_ceil(32);
        let rest = &old[at..];
        let inputs = if side == 0 { vectors } else { 0 };
        if rest.len() != inputs * 4 * each * 4 || side == 1 && info[31] != 0 {
            return None;
        }
        let rest: Vec<u32> = rest.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let rest = if side == 0 { table(&rest, each, registers * 4)? } else { rest };
        info[31 + side] = registers as u8;
        info[28 + side] += elements.len() as u8;

        out.extend(info);
        out.extend(resources);
        out.extend((texts.len() as u32).to_le_bytes());
        out.extend(texts);
        out.extend((indices.len() as u32 / 4).to_le_bytes());
        out.extend(indices);
        out.extend(16u32.to_le_bytes());
        out.extend(all);
        out.extend(rest.into_iter().flat_map(u32::to_le_bytes));
        Some(out)
    }
}

/// The instruction `record`, which stood in front of the value `old`, in front of the value `next`: `of` says where each value is now.
pub(super) fn moved_on(record: &[u64], old: u64, next: u64, of: &impl Fn(u64) -> Option<u64>) -> Option<Vec<u64>> {
    let mut new = record.to_vec();
    let end = new.len();
    // The operands that count back, by the instruction.
    let back = match new[0] {
        // Two values; one; three.
        2 | 28 | 38 | 44 => 1..3,
        3 | 20 | 26 => 1..2,
        29 | 46 => 1..4,
        // An address: all behind its type. A call: what it calls and with what.
        43 => 3..end,
        34 => 4..end,
        // A return, a branch, a switch.
        10 => 1..end,
        11 => end.min(3)..end,
        12 => 2..3,
        16 | 19 => 0..0,
        _ => return None,
    };
    for operand in new.get_mut(back)? {
        // (A value that comes later would bring its type along.)
        let value = old.checked_sub(*operand).filter(|&v| v < old)?;
        *operand = next.checked_sub(of(value)?)?;
    }
    match new[0] {
        // The numbers of the values themselves: of the cases, of a count.
        12 => {
            for case in (4..end).step_by(2) {
                new[case] = of(new[case])?;
            }
        }
        19 => *new.get_mut(3)? = of(record[3])?,
        // Counted back with a sign.
        16 => {
            for value in (2..end).step_by(2) {
                let back = (new[value] >> 1) as i64 * if new[value] & 1 == 0 { 1 } else { -1 };
                let back = next as i64 - of(u64::try_from(old as i64 - back).ok()?)? as i64;
                new[value] = back.unsigned_abs() << 1 | u64::from(back < 0);
            }
        }
        _ => {}
    }
    Some(new)
}

pub(super) const VOID: &[u64] = &[2];
pub(super) const F32: &[u64] = &[3];
pub(super) const I32: &[u64] = &[7, 32];
pub(super) const I8: &[u64] = &[7, 8];
const FEATURES: Name = *b"SFI0";

fn elements(words: usize, first: usize, used: bool) -> Vec<Element> {
    (0..words.div_ceil(4))
        .map(|n| {
            let columns = (words - 4 * n).min(4) as u32;
            let used = if used { (1 << columns) - 1 } else { 0 };
            Element { name: NAME, index: n as u32, system: 0, numbers: WHOLE, means: 0, way: NOT, register: Some(first + n), columns, used }
        })
        .collect()
}

/// Ways to work with two numbers, and from a number of one kind to one of another, as the code has them.
pub(super) mod way {
    pub(in super::super) const SUM: u64 = 0;
    pub(in super::super) const LESS: u64 = 1;
    pub(in super::super) const TIMES: u64 = 2;
    pub(in super::super) const UP: u64 = 7;
    pub(in super::super) const DOWN: u64 = 8;
    pub(in super::super) const AND: u64 = 10;
    pub(in super::super) const OR: u64 = 11;
    pub(in super::super) const XOR: u64 = 12;
    /// To a whole number, from one, and the same bits.
    pub(in super::super) const WHOLE: u64 = 3;
    pub(in super::super) const NUMBER: u64 = 5;
    pub(in super::super) const BITS: u64 = 11;
}

impl Change {
    pub(super) fn two(&mut self, a: Value, b: impl Into<Operand>, how: u64) -> Value {
        self.makes(vec![Raw(2), Of(a), b.into(), Raw(how)])
    }

    /// The difference of two products: an axis of a cross product.
    fn axis(&mut self, [a, b, c, d]: [Value; 4]) -> Value {
        let (one, other) = (self.two(a, b, way::TIMES), self.two(c, d, way::TIMES));
        self.two(one, other, way::LESS)
    }

    pub(super) fn to(&mut self, value: Value, kind: u64, how: u64) -> Value {
        self.makes(vec![Raw(3), Of(value), Raw(kind), Raw(how)])
    }
}

impl From<Value> for Operand {
    fn from(value: Value) -> Self {
        Of(value)
    }
}

fn mesh_side(m: &Program, plan: &Plan) -> Option<Vec<u8>> {
    if plan.words.is_empty() {
        return Some(m.container.raw.to_vec());
    }
    /// What a column is given.
    fn stored(m: &Program, h: &Half) -> Option<Value> {
        h.next.checked_sub(m.module.record(h.store)[9]).map(Value::Old)
    }
    let mut g = Grown::new(m);
    for (n, word) in plan.words.iter().enumerate() {
        let store = g.function("dx.op.storeVertexOutput.i32", VOID, &[I32, I32, I32, I8, I32, I32], "dx.op.storeVertexOutput.f32")?;
        let cross = word.turn.map(|c| &plan.crosses[c]);
        // At the last of the stores: all numbers are there.
        let needs = word.parts.iter().chain(cross.iter().flat_map(|c| c.of.iter().flatten()));
        let later = needs.max_by_key(|h| h.instruction)?;
        let mut change = Change::default();
        let whole = g.kind(I32);
        let mut all: Option<Value> = None;
        for (part, half) in word.parts.iter().enumerate() {
            let bits = match half.from {
                Origin::Word(word) => Value::Old(word),
                Origin::Number(number) => {
                    let like = m.calls.iter().find(|&&(item, next)| m.called(item, next) == BACK)?.0;
                    let narrow = g.function("dx.op.legacyF32ToF16", I32, &[I32, F32], BACK)?;
                    let takes = vec![g.i32(130), Of(Value::Old(number))];
                    change.makes(g.call(like, narrow, takes)?)
                }
                // Back to the whole number: it is off by less than a hundredth before the last step, which cuts off what follows the point.
                Origin::Scaled(number, by, _) => {
                    let kind = g.kind(F32);
                    let back = g.constant(kind, vec![6, (1.0 / f32::from_bits(by as u32)).to_bits().into()]);
                    let middle = g.constant(kind, vec![6, 0.5f32.to_bits().into()]);
                    let number = change.two(Value::Old(number), back, way::TIMES);
                    let number = change.two(number, middle, way::SUM);
                    change.to(number, whole, way::WHOLE)
                }
                Origin::Whole(number) => change.to(Value::Old(number), whole, way::BITS),
            };
            // (Of sixteen bits only these count: a half's word has others beside it. The last part has none above it that stay.)
            let (wide, place) = (word.bits(), word.bits() * part as u32);
            let mut bits = bits;
            if wide == 16 && place == 0 {
                let low = g.i32(0xffff);
                bits = change.two(bits, low, way::AND);
            }
            if place != 0 {
                let up = g.i32(place);
                bits = change.two(bits, up, way::UP);
            }
            all = Some(match all {
                Some(all) => change.two(all, bits, way::OR),
                None => bits,
            });
        }
        let mut all = all?;
        if let Some(cross) = cross {
            // Whether what the program has for the product is turned round: where the two go together, the sum is positive.
            let [product, first, second] = &cross.of;
            let mut sum: Option<Value> = None;
            for axis in 0..3 {
                let [i, j, k, l] = axes(axis);
                let of = [stored(m, &first[i])?, stored(m, &second[j])?, stored(m, &first[k])?, stored(m, &second[l])?];
                let along = change.axis(of);
                let along = change.two(along, stored(m, &product[axis])?, way::TIMES);
                sum = Some(match sum {
                    Some(sum) => change.two(sum, along, way::SUM),
                    None => along,
                });
            }
            let (last, but) = (g.i32(31), g.i32(-2));
            let turn = change.to(sum?, whole, way::BITS);
            let turn = change.two(turn, last, way::DOWN);
            all = change.two(all, but, way::AND);
            all = change.two(all, turn, way::OR);
        }
        let vertex = later.next - m.module.record(later.store)[10];
        let takes = vec![
            g.i32(171),
            g.i32((m.rows.len() + n / 4) as i64),
            g.i32(0),
            g.i8((n % 4) as i64),
            Of(all),
            Of(Value::Old(vertex)),
        ];
        let record = g.call(later.store, store, takes)?;
        change.steps.push(Step { record, makes: false });
        // (Another word may have the same last store.)
        g.changes.entry(later.store).or_default().follow(change);
    }
    let elements = elements(plan.words.len(), g.free(), true);
    let used: Vec<u8> = m.rows.iter().map(|r| m.used(r)).collect();
    g.whole(&elements, &used, &[], Needs::default())
}

impl Change {
    /// Puts the steps of another behind these.
    fn follow(&mut self, other: Change) {
        let before = self.steps.iter().filter(|s| s.makes).count();
        self.steps.extend(other.steps.into_iter().map(|mut step| {
            for operand in &mut step.record {
                if let Of(Value::Step(n)) = operand {
                    *n += before;
                }
            }
            step
        }));
        if let Some(Value::Step(n)) = other.instead {
            self.instead = Some(Value::Step(n + before));
        } else if other.instead.is_some() {
            self.instead = other.instead;
        }
    }
}

/// What the pixel program finds in the place of a column.
#[derive(Clone, Copy)]
enum Found {
    Same(u64),
    /// In the new column of this number, from this bit on, so many bits, and whether the value is not weighed.
    Part { word: usize, from: u32, bits: u32, flat: bool, how: How },
    /// An axis of a cross product.
    Axis { cross: usize, axis: usize },
}

/// How the bits become the number: as they are, as a half, as a whole number by a constant.
#[derive(Clone, Copy)]
enum How {
    Whole,
    Half,
    Scaled(u64),
}

/// The pixel program while its reads are replaced.
struct Taking<'a, 'b, 'c> {
    g: Grown<'a, 'b>,
    plan: &'c Plan,
    /// The new columns of what each cross product is of.
    of: Vec<[[usize; 3]; 2]>,
}

impl Taking<'_, '_, '_> {
    /// The new column `word` at a corner. What the program asks for twice the driver asks for once.
    fn word(&mut self, change: &mut Change, like: usize, word: usize, corner: Operand) -> Option<Value> {
        let at = self.g.function("dx.op.attributeAtVertex.i32", I32, &[I32, I32, I32, I8, I8], "dx.op.loadInput.f32")?;
        let element = self.g.p.elements.len() + word / 4;
        let takes = vec![self.g.i32(137), self.g.i32(element as i64), self.g.i32(0), self.g.i8((word % 4) as i64), corner];
        Some(change.makes(self.g.call(like, at, takes)?))
    }

    /// The value of `found` at a corner.
    fn at(&mut self, change: &mut Change, like: usize, found: Found, corner: Operand) -> Option<Value> {
        let number = self.g.kind(F32);
        match found {
            Found::Same(_) => None,
            Found::Part { word, from, bits, how, .. } => {
                let mut value = self.word(change, like, word, corner)?;
                if from != 0 {
                    let down = self.g.i32(from);
                    value = change.two(value, down, way::DOWN);
                }
                match how {
                    How::Whole => Some(change.to(value, number, way::BITS)),
                    How::Half => {
                        let widen = self.g.function(BACK, F32, &[I32, I32], "dx.op.loadInput.f32")?;
                        let takes = vec![self.g.i32(131), Of(value)];
                        Some(change.makes(self.g.call(like, widen, takes)?))
                    }
                    How::Scaled(by) => {
                        if from + bits < 32 {
                            let low = self.g.i32((1i64 << bits) - 1);
                            value = change.two(value, low, way::AND);
                        }
                        let value = change.to(value, number, way::NUMBER);
                        let by = self.g.constant(number, vec![6, by]);
                        Some(change.two(value, by, way::TIMES))
                    }
                }
            }
            Found::Axis { cross, axis } => {
                let [first, second] = self.of[cross];
                let [i, j, k, l] = axes(axis);
                let mut of = [Value::Old(0); 4];
                for (value, word) in of.iter_mut().zip([first[i], second[j], first[k], second[l]]) {
                    let bits = self.word(change, like, word, corner)?;
                    *value = change.to(bits, number, way::BITS);
                }
                let value = change.axis(of);
                // Turned round by its turn: that is the first bit of a number.
                let word = self.plan.words.iter().position(|w| w.turn == Some(cross))?;
                let turn = self.word(change, like, word, corner)?;
                let (up, whole) = (self.g.i32(31), self.g.kind(I32));
                let turn = change.two(turn, up, way::UP);
                let bits = change.to(value, whole, way::BITS);
                let bits = change.two(bits, turn, way::XOR);
                Some(change.to(bits, number, way::BITS))
            }
        }
    }
}

fn pixel_side(p: &Program, plan: &Plan) -> Option<Vec<u8>> {
    let mut found: Map<(usize, u32), Found> = Map::default();
    found.extend(plan.same.iter().map(|s| ((s.input, s.column), Found::Same(s.bits))));
    for (word, of) in plan.words.iter().enumerate() {
        let bits = of.bits();
        for (half, from) in of.parts.iter().zip((0..32).step_by(bits as usize)) {
            let how = match half.from {
                Origin::Whole(_) => How::Whole,
                Origin::Word(_) | Origin::Number(_) => How::Half,
                Origin::Scaled(_, by, _) => How::Scaled(by),
            };
            found.insert((half.input, half.column), Found::Part { word, from, bits, flat: half.flat, how });
        }
    }
    let of = (0..plan.crosses.len()).map(|n| plan.words_of(n)).collect::<Option<Vec<_>>>()?;
    for (cross, of) in plan.crosses.iter().enumerate() {
        found.extend(of.of[0].iter().enumerate().map(|(axis, half)| ((half.input, half.column), Found::Axis { cross, axis })));
    }

    let g = Grown::new(p);
    let mut elements = elements(plan.words.len(), g.free(), false);
    let mut used: Vec<u8> = p.rows.iter().map(|r| p.used(r)).collect();
    // The weights of the corners: the program's own, or new ones.
    let interpolated = plan.words.iter().flat_map(|w| &w.parts).any(|h| !h.flat);
    let own = (0..p.rows.len()).find(|&r| p.rows[r].system() == 23);
    let weights = match own {
        _ if !interpolated => 0,
        Some(row) if p.interpolation(row) == Some(LINEAR) => {
            used[row] |= 0b110;
            p.elements.iter().position(|e| e.1 == row)?
        }
        Some(_) => return None,
        None => {
            let (index, system) = (0, 23);
            elements.push(Element { name: WEIGHTS, index, system, numbers: FLOAT, means: 28, way: LINEAR, register: None, columns: 3, used: 0b110 });
            p.elements.len() + elements.len() - 1
        }
    };

    // What the program still calls must be there: a function that nothing calls is no valid DXIL.
    let mut left: Map<u64, usize> = Map::default();
    for u in &p.uses {
        *left.entry(u.function).or_default() += 1;
    }
    let load = p.uses.iter().find(|u| p.name(u.function) == "dx.op.loadInput.f32")?;
    let nothing = Value::Old(load.next.checked_sub(*p.module.record(load.item).get(9)?)?);
    let load_from = Value::Old(load.function);
    let mut taking = Taking { g, plan, of };
    for u in &p.uses {
        let row = p.elements[u.element].1;
        let Some(&found) = found.get(&(row, u.column)) else { continue };
        used[row] &= !(1 << (p.rows[row].first() + u.column));
        *left.get_mut(&u.function)? -= 1;
        let mut change = Change::default();
        if let Found::Same(bits) = found {
            let kind = taking.g.kind(F32);
            change.instead = Some(taking.g.constant(kind, if bits == 0 { vec![2] } else { vec![6, bits] }));
            taking.g.changes.insert(u.item, change);
            continue;
        }
        change.instead = Some(if p.name(u.function) == "dx.op.attributeAtVertex.f32" {
            let vertex = u.next.checked_sub(*p.module.record(u.item).get(9)?)?;
            taking.at(&mut change, u.item, found, Of(Value::Old(vertex)))?
        } else {
            let first = taking.g.i8(0);
            let first = taking.at(&mut change, u.item, found, first)?;
            if let Found::Part { flat: true, .. } = found {
                first
            } else {
                const FAST: Operand = Raw(31);
                let mut sum = first;
                for n in [1, 2] {
                    let vertex = taking.g.i8(n);
                    let corner = taking.at(&mut change, u.item, found, vertex)?;
                    let takes = vec![taking.g.i32(4), taking.g.i32(weights as i64), taking.g.i32(0), taking.g.i8(n), Of(nothing)];
                    let weight = change.makes(taking.g.call(load.item, load_from, takes)?);
                    *left.get_mut(&load.function)? += 1;
                    let apart = change.makes(vec![Raw(2), Of(corner), Of(first), Raw(way::LESS), FAST]);
                    let weighed = change.makes(vec![Raw(2), Of(apart), Of(weight), Raw(way::TIMES), FAST]);
                    sum = change.makes(vec![Raw(2), Of(sum), Of(weighed), Raw(way::SUM), FAST]);
                }
                sum
            }
        });
        taking.g.changes.insert(u.item, change);
    }
    if left.values().any(|&n| n == 0) {
        return None;
    }
    // The product depends on what each of its numbers does.
    let product = |h: &Half| {
        let of = plan.crosses.iter().filter(|c| c.of[1..].iter().flatten().any(|o| (o.input, o.column) == (h.input, h.column)));
        of.flat_map(|c| c.of[0].iter().map(|o| (o.input, o.column))).collect::<Vec<_>>()
    };
    let parts: Vec<Vec<_>> =
        plan.words.iter().map(|w| w.parts.iter().flat_map(|h| [vec![(h.input, h.column)], product(h)].concat()).collect()).collect();
    let needs = if parts.is_empty() { Needs::default() } else { Needs::WEIGHTS };
    taking.g.whole(&elements, &used, &parts, needs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::pipelines::tests::compiled;

    const MESH: &str = "
        struct V {
            float4 at : SV_Position; float4 a : TEXCOORD0; float4 b : TEXCOORD1; float4 c : TEXCOORD2; float4 d : TEXCOORD3;
            nointerpolation float4 e : TEXCOORD4; float4 f : TEXCOORD5; float4 g : TEXCOORD6; float4 full : TEXCOORD7;
        };
        ByteAddressBuffer from : register(t0);
        float4 halves(uint at) { return f16tof32(from.Load4(at) & 0xffff); }
        [outputtopology(\"triangle\")] [numthreads(128, 1, 1)]
        void main(uint n : SV_GroupIndex, out vertices V v[128], out indices uint3 t[128]) {
            SetMeshOutputCounts(128, 128);
            t[n] = n;
            V o;
            o.at = asfloat(from.Load4(n * 16));
            // One number of it is the same for every vertex.
            o.a = float4(halves(n).xyz, 0.5);
            o.b = halves(n + 16); o.c = halves(n + 32); o.d = halves(n + 48); o.e = halves(n + 64);
            o.f = f16tof32(f32tof16(o.at * 3)); o.g = halves(n + 96);
            o.full = o.at * 2;
            v[n] = o;
        }";
    const PIXEL: &str = "
        struct V {
            float4 at : SV_Position; float4 a : TEXCOORD0; float4 b : TEXCOORD1; float4 c : TEXCOORD2; float4 d : TEXCOORD3;
            nointerpolation float4 e : TEXCOORD4; float4 f : TEXCOORD5; float4 g : TEXCOORD6; float4 full : TEXCOORD7;
        };
        float4 main(V v) : SV_Target {
            float4 sum = v.full * v.a;
            // A loop and a branch: values that come from later on, and cases.
            [loop] for (uint i = 0; i < (uint)v.at.x; ++i) {
                [call] switch (i % 5) { case 0: sum += v.b; break; case 1: sum *= v.c; break; case 3: sum = sin(sum + v.d); break; default: sum += v.e; }
            }
            return sum + v.f * v.g;
        }";

    #[test]
    fn halves_go_together_until_the_card_holds_as_many_groups_as_it_can() {
        let (Some(mesh), Some(pixel)) = (compiled("ms_6_5", MESH), compiled("ps_6_1", PIXEL)) else { return };
        // Four numbers for the place, four whole ones, one that is always the same and 27 halves.
        assert_eq!(room(&mesh, &pixel), Some(2));
        let [grown, taking] = joined(&mesh, &pixel, ENOUGH).unwrap();
        let pair = trimmed(&grown, &taking, u32::MAX).unwrap();
        // 35 numbers less five are 30: three groups. As many as with all thirteen pairs would be more yet, 22: four.
        assert_eq!(room(&pair[0], &pair[1]), Some(4));
        if let Some(folder) = std::env::var_os("LARP_TEST_MESH_PAIRS") {
            for (code, name) in pair.iter().zip(["mesh", "pixel"]) {
                std::fs::write(std::path::Path::new(&folder).join(format!("made.{name}")), code).unwrap();
            }
        }

        let [m, p] = [&pair[0], &pair[1]].map(|code| Container::parse(code).unwrap());
        let (outputs, inputs) = (rows(part(&m, OSG1).unwrap()).unwrap(), rows(part(&p, ISG1).unwrap()).unwrap());
        let (m, p) = (Program::read(&m, 1, &outputs).unwrap(), Program::read(&p, 0, &inputs).unwrap());
        // Nothing is stored that is not read, and each column once.
        let stored: std::collections::BTreeSet<_> = m.uses.iter().map(|u| (outputs[m.elements[u.element].1].name, u.element, u.column)).collect();
        assert_eq!(stored.len(), m.uses.len());
        let words = outputs.iter().filter(|r| r.name == NAME).map(|r| r.mask().count_ones()).sum::<u32>();
        assert_eq!(words as usize, m.uses.iter().filter(|u| m.name(u.function).ends_with(".i32")).count());
        for u in &p.uses {
            let corner = p.name(u.function) == "dx.op.attributeAtVertex.i32";
            assert_eq!(corner, inputs[p.elements[u.element].1].name == NAME);
        }
        assert!(inputs.iter().any(|r| r.system() == 23 && r.used() == 0b110));
        // What is always the same is handed on no more: the row of it goes, or its last column.
        assert!(outputs.iter().filter(|r| r.name == b"TEXCOORD" && r.index() == 0).all(|r| r.mask().count_ones() < 4));
        // Nothing is left to do.
        assert!(joined(&pair[0], &pair[1], ENOUGH).is_none());
    }

    #[test]
    fn whole_numbers_come_back_from_their_part_of_one() {
        for most in [15u32, 31, 63, 127, 255, 1023, 2047, 4095, 32767, 65535] {
            let step = 1.0 / most as f32;
            for whole in 0..=most {
                let back = (whole as f32 * step * (1.0 / step) + 0.5) as u32;
                assert_eq!(back, whole, "of {most}");
            }
        }
        assert!((0..=2048).all(|n| fits_a_half(f32::to_bits(n as f32).into())));
        assert!(!fits_a_half(f32::to_bits(2049.0).into()));
    }

    /// Of a program that hands on four whole numbers through `from`: the kinds of what it puts together.
    fn put_together(from: &str) -> Option<usize> {
        let mesh = MESH.replace("o.f = f16tof32(f32tof16(o.at * 3));", &format!("uint4 w = from.Load4(n * 16 + 4096); o.f = {from};"));
        let (mesh, pixel) = (compiled("ms_6_5", &mesh)?, compiled("ps_6_1", PIXEL)?);
        planned(&mesh, &pixel, u32::MAX, |m, p, _| {
            let read = reads(&Container::parse(&mesh)?, m.rows, &Pixel::new(&Container::parse(&pixel)?, p.rows))?.0;
            // With room for one more with each number less, all of them go together.
            let plan = plan(m, p, &read, 100, &|numbers| 100 - numbers as u32, false)?;
            let of = p.rows.iter().position(|r| r.name == b"TEXCOORD" && r.index() == 5)?;
            Some(plan.words.iter().flat_map(|w| &w.parts).filter(|h| h.input == of).count())
        })
    }

    #[test]
    fn only_whole_numbers_that_fit_go_together() {
        let Some(bytes) = put_together("float4(w & 0xff) * (1 / 255.0)") else { return };
        assert_eq!(bytes, 4);
        for (from, takes) in [
            // Sixteen bits by a step, by any way they were cut out, or nought.
            ("float4(w >> 16) * (1 / 65535.0)", 4),
            ("float4(w >> 20 & 0xff) * 0.25", 4),
            ("w.x > 7 ? 0 : float4(w & 0xffff) * 0.1", 4),
            ("(w.x & 1) ? float4(w & 0xff) * 0.1 : float4(w >> 24) * 0.1", 4),
            // One bit more, two steps, a step of nothing, something else than nought.
            ("float4(w >> 15) * (1 / 131071.0)", 0),
            ("float4(w & 0x1ffff) * (1 / 131071.0)", 0),
            ("(w.x & 1) ? float4(w & 0xff) * 0.1 : float4(w >> 24) * 0.2", 0),
            ("float4(w & 0xff) * 1e-20", 0),
            ("(w.x & 1) ? float4(w & 0xff) * 0.1 : 0.3", 0),
            ("float4(w) * (1 / 255.0)", 0),
            // Numbers with a sign would not come back.
            ("float4(int4(w) >> 24) * (1 / 127.0)", 0),
            // Without a step they are halves themselves up to 2,048.
            ("float4(w & 0x7ff)", 4),
            ("float4(w & 0xfff)", 0),
        ] {
            assert_eq!(put_together(from), Some(takes), "{from}");
        }
    }

    #[test]
    fn a_pair_with_room_or_without_halves_stays() {
        let (Some(mesh), Some(pixel)) = (compiled("ms_6_5", MESH), compiled("ps_6_1", PIXEL)) else { return };
        assert!(joined(&mesh, &pixel, 2).is_none());
        // Whole numbers all of them.
        let mesh = compiled("ms_6_5", &MESH.replace("f16tof32(from.Load4(at) & 0xffff)", "asfloat(from.Load4(at))").replace("f16tof32(f32tof16(o.at * 3))", "o.at * 3"));
        assert!(joined(&mesh.unwrap(), &pixel, ENOUGH).is_none());
    }

    #[test]
    fn operands_count_back_from_where_they_are() {
        // One value more in front of the function's, two more in front of the value 12.
        let of = |v: u64| Some(if v < 10 { v } else if v < 12 { v + 1 } else { v + 3 });
        let moved = |record: &[u64], old, next| moved_on(record, old, next, &of).unwrap();
        assert_eq!(moved(&[2, 1, 3, 0, 31], 13, 16), [2, 1, 5, 0, 31]);
        assert_eq!(moved(&[2, 1, 5, 0], 13, 16), [2, 1, 8, 0]);
        assert_eq!(moved(&[34, 0, 1 << 15, 7, 12, 3], 13, 16), [34, 0, 1 << 15, 7, 15, 5]);
        // Of a phi: 11 then 14, which comes later. The blocks stay.
        assert_eq!(moved(&[16, 5, 2 << 1, 0, 1 << 1 | 1, 4], 13, 16), [16, 5, 4 << 1, 0, 1 << 1 | 1, 4]);
        // Of a switch: what is looked at, then the cases as they are numbered.
        assert_eq!(moved(&[12, 1, 1, 3, 10, 1, 9, 2], 13, 16), [12, 1, 1, 3, 11, 1, 9, 2]);
        assert_eq!(moved(&[11, 1, 2, 2], 13, 16), [11, 1, 2, 4]);
        assert_eq!((moved(&[11, 1], 13, 16), moved(&[10], 13, 16)), (vec![11, 1], vec![10]));
        // One that comes later brings its type along, and is left alone.
        assert!(moved_on(&[2, (1u64 << 32) - 1, 1, 0], 13, 16, &of).is_none());
    }
}
