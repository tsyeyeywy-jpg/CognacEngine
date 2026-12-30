//! Built-in NativeQuit for Congac Classic: adds a "Quit Game" row at the bottom of the
//! in-game Pause Menu and opens a clean confirmation modal on `larp_gpu::overlay`.
//!
//! Pause Menu row cloning adapted from Darner's `achievements/pause.rs` (GPL-3.0-or-later);
//! confirmation modal UX inspired by 0xAuro/NativeQuit v0.5.1 (GPL-3.0-or-later).
//! Byte-verified for build 1.0.2.1; skips automatically if another hook (e.g. VISE) is active.

use std::collections::HashSet;
use std::ffi::{CString, c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_gpu::overlay::{self, Band, Panel, Row as PanelRow, Span, Tone};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualProtect, VirtualQuery};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::settings::{BACK, CONFIRM, DOWN, LEFT, RIGHT, TOGGLE, UP};

const O: Ordering = Ordering::SeqCst;

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SIZE: usize = 0xB06_D000;
const LANDING: u32 = 0xEC21_20BE;
const SLOTS: [usize; 2] = [0x062F_6DA8, 0x062F_6DB0];
const TARGETS: [usize; 2] = [0x057E_5680, 0x057E_5970];
const TARGET_CODE: [&str; 2] = [
    "41 56 56 57 53 48 83 EC 38 48 89 CF 8B 89 48 01",
    "56 57 48 83 EC 38 48 8B 01 48 8D 7C 24 28 48 89",
];
const TEXT: usize = 0x0375_D280;
const TEXT_CODE: &str = "56 57 53 48 83 EC 40 45 31 C9 31 F6";
const TEXT_DISPLACED: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40];
const RESOLVE: usize = 0x0001_9DA0;
const VIEW: usize = 0x0169_DA90;
const CONTAINER: usize = 0x0059_3240;
const PATH_KEY: usize = 0x01A3_F210;
const LOOKUPS: [(usize, &str); 4] = [
    (RESOLVE, "89 0A C3 CC CC CC CC CC CC CC CC CC CC CC CC CC"),
    (VIEW, "56 48 83 EC 30 48 8D 54 24 2C 48 8D 74 24 28 89"),
    (CONTAINER, "56 57 48 83 EC 28 48 8D 7C 24 24 48 89 CE 48 89"),
    (PATH_KEY, "56 57 48 83 EC 28 49 C7 00 00 00 00 00 48 85 D2"),
];
const CLONE: usize = 0x019D_49E0;
const INIT: usize = 0x0195_C2C0;
const ASSIGN_ID: usize = 0x0066_BD60;
const INSERT: usize = 0x0199_8580;
const REFRESH: usize = 0x00B8_51E0;
const SET_FOCUS: usize = 0x0230_B020;
const MUTATION: [(usize, &str); 6] = [
    (CLONE, "56 57 48 83 EC 28 49 8B 00 4C 89 C6 4C 89 4C 24"),
    (INIT, "56 48 83 EC 50 48 8D 54 24 30 48 8D 44 24 2F 4C"),
    (ASSIGN_ID, "41 57 41 56 56 57 55 53 48 83 EC 28 8B A9 34 01"),
    (INSERT, "41 57 41 56 56 57 55 53 48 83 EC 48 44 89 C3 44"),
    (REFRESH, "56 48 83 EC 20 48 89 CE E8 43 00 00 00 48 89 F1"),
    (SET_FOCUS, "56 57 55 53 48 83 EC 28 40 8A 69 40 89 D3 40 38"),
];
const DESCRIPTOR: usize = 0x0067_EE90;
const CLONE_REGISTRY: usize = 0x0697_35F0;
const LIST: usize = 0x0631_AD00;
const BUTTON: usize = 0x0631_0470;
const TEXT_WIDGET: usize = 0x061A_2C90;
const GROUP: usize = 0x061B_9F10;
const FOCUSABLE: usize = 0x061B_9AE0;
const ICON: usize = 0x0619_DBA0;
const PANEL_ID: u32 = 0x2482_E34C;
const SETTINGS_LABEL: u32 = 0x2226_FB22;
const SETTINGS_ID: u32 = 0xFAD7_56AB;
const PATH_PREFIX: [u32; 10] = [
    0x770F_1A11, 0x2CAE_0838, 0x0EFA_3D24, 0x8C61_D597, 0xBB74_F894,
    0xDE87_BB8C, 0x6316_6C4B, 0xB0E3_0C26, 0x0632_3067, PANEL_ID,
];
const RESET_DTOR: usize = 0x0233_4030;
const RESET_DIRECT_DTOR: usize = 0x0233_E060;
const RESET_THUNK: usize = 0x0232_D3E0;
const RESET_LEAF: usize = 0x01B6_D2C0;
const RESET_DTOR_CODE: &str = "56 57 48 83 EC 28 89 D7 48 89 CE E8 A0 93 FF FF 85 FF 74 0D BA 48 00 00 00 48 89 F1 E8 DF 80 A6 02 48 89 F0 48 83 C4 28 5F 5E C3";
const RESET_DIRECT_CODE: &str = "56 57 48 83 EC 28 89 D7 48 89 CE E8 50 F2 82 FF 85 FF 74 0D BA 90 00 00 00 48 89 F1 E8 AF E0 A5 02 48 89 F0 48 83 C4 28 5F 5E C3";
const RESET_THUNK_CODE: &str = "E9 DB FE 83 FF";
const RESET_LEAF_CODE: &str = "48 8D 05 D9 C9 63 04 48 8D 15 6A CA 63 04 4C 8D 05 73 CA 63 04 48 89 01 48 89 51 08 48 8D 15 75 CA 63 04 4C 89 41 10 4C 8D 05 7A CA 63 04 48 89 51 18 48 8D 15 7F CA 63 04 4C 89 41 20 48 89 51 28 C3";

const QUIT_LABEL: u32 = 0x5155_4954;
const MAX_TRIES: usize = 24;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);
static ORIGINAL: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static ORIGINAL_TEXT: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static TRIES: AtomicUsize = AtomicUsize::new(0);
static CLONE_DISABLED: AtomicBool = AtomicBool::new(false);
static SCENE: Mutex<Option<Scene>> = Mutex::new(None);

#[derive(Clone)]
struct FocusRef {
    owner: usize,
    owner_kind: usize,
    set: usize,
    index: usize,
    behaviour: usize,
}

#[derive(Clone)]
struct MenuRow {
    index: usize,
    label: u32,
    node: usize,
    text: usize,
    focus: Vec<FocusRef>,
}

#[derive(Clone)]
struct Scene {
    host: usize,
    panel: usize,
    group: usize,
    rows: Vec<MenuRow>,
    agreed: Option<usize>,
}

fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    if at < 0x10000 || at.checked_add(N).is_none() {
        return None;
    }
    let mut data = [0u8; N];
    let mut got = 0usize;
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, data.as_mut_ptr().cast(), N, &mut got) };
    (ok != 0 && got == N).then_some(data)
}

fn ptr(p: usize, offset: usize) -> Option<usize> {
    read::<8>(p.checked_add(offset)?).map(|x| u64::from_le_bytes(x) as usize)
}

fn word(p: usize, offset: usize) -> Option<u32> {
    read::<4>(p.checked_add(offset)?).map(u32::from_le_bytes)
}

fn half(p: usize, offset: usize) -> Option<u16> {
    read::<2>(p.checked_add(offset)?).map(u16::from_le_bytes)
}

fn protection(at: usize, len: usize) -> Option<u32> {
    if at < 0x10000 || len == 0 {
        return None;
    }
    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { VirtualQuery(at as *const c_void, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
        return None;
    }
    let start = mbi.BaseAddress as usize;
    if mbi.State != 0x1000 || mbi.Protect & 0x101 != 0 || at.checked_add(len)? > start.checked_add(mbi.RegionSize)? {
        return None;
    }
    Some(mbi.Protect)
}

fn executable_ranges(from: usize, to: usize) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut at = from;
    while at < to {
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let got = unsafe { VirtualQuery(at as *const c_void, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>()) };
        let end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize).min(to);
        if got == 0 || end <= at {
            break;
        }
        if mbi.State == 0x1000 && mbi.Protect & 0x101 == 0 && matches!(mbi.Protect & 0xFF, 0x20 | 0x40 | 0x80) {
            match out.last_mut() {
                Some(last) if last.end == at => last.end = end,
                _ => out.push(at..end),
            }
        }
        at = end;
    }
    out
}

fn executable(at: usize) -> bool {
    let base = BASE.load(O);
    if base != 0 {
        static CODE: OnceLock<Vec<std::ops::Range<usize>>> = OnceLock::new();
        if CODE.get_or_init(|| executable_ranges(base, base + SIZE)).iter().any(|r| r.contains(&at)) {
            return true;
        }
    }
    protection(at, 1).is_some_and(|p| matches!(p & 0xFF, 0x20 | 0x40 | 0x80))
}

fn code(at: usize, pattern: &str) -> bool {
    executable(at)
        && pattern
            .split_whitespace()
            .enumerate()
            .all(|(i, t)| u8::from_str_radix(t, 16).ok().is_some_and(|want| read::<1>(at + i) == Some([want])))
}

fn in_image(base: usize, p: usize) -> bool {
    p >= base && p - base < SIZE
}

fn class(base: usize, p: usize) -> Option<usize> {
    let vt = ptr(p, 0)?;
    if !in_image(base, vt) {
        return None;
    }
    let entry = ptr(vt, 0)?;
    (in_image(base, entry) && executable(entry)).then(|| vt - base)
}

fn helpers_ok(base: usize) -> bool {
    LOOKUPS.iter().chain(MUTATION.iter()).all(|&(rva, c)| code(base + rva, c))
        && [LIST, BUTTON, TEXT_WIDGET, GROUP, FOCUSABLE]
            .iter()
            .all(|rva| (0..4).all(|i| ptr(base + rva, i * 8).is_some_and(|v| in_image(base, v) && executable(v))))
        && ptr(base + BUTTON, 16) == Some(base + DESCRIPTOR)
        && executable(base + DESCRIPTOR)
}

fn layout_ok(base: usize, size: usize) -> bool {
    size == SIZE
        && code(base + TEXT, TEXT_CODE)
        && helpers_ok(base)
        && code(base + RESET_LEAF, RESET_LEAF_CODE)
        && (0..SLOTS.len()).all(|i| ptr(base + SLOTS[i], 0) == Some(base + TARGETS[i]) && code(base + TARGETS[i], TARGET_CODE[i]))
}

fn swap_slot(at: usize, old: usize, new: usize) -> bool {
    if !at.is_multiple_of(8) || ptr(at, 0) != Some(old) {
        return false;
    }
    let mut was = 0u32;
    unsafe {
        if VirtualProtect(at as *const c_void, 8, 0x04, &mut was) == 0 {
            return false;
        }
        let done = (*(at as *const AtomicUsize)).compare_exchange(old, new, O, O).is_ok();
        let mut ignored = 0u32;
        VirtualProtect(at as *const c_void, 8, was, &mut ignored);
        done
    }
}

fn enabled_by_env() -> bool {
    !std::env::var("CONGAC_NATIVE_QUIT")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn skip_confirmation() -> bool {
    std::env::var("CONGAC_NATIVE_QUIT_SKIP_CONFIRM")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"))
}

/// Installs the Pause Menu "Quit Game" hook for build 1.0.2.1.
///
/// # Safety
/// The mapped title image lies at `base` with `size` bytes and no title thread runs yet.
pub unsafe fn install(hash: &str, base: usize, size: usize) {
    if !enabled_by_env() || hash != BUILD {
        return;
    }
    if !layout_ok(base, size) {
        tracing::info!("pause quit: skipped (pause menu already hooked or layout differs)");
        return;
    }
    BASE.store(base, O);
    if let Err(e) = unsafe { larp_loader::detour(base + TEXT, &TEXT_DISPLACED, &[], text_lookup as TextFn as usize, &ORIGINAL_TEXT) } {
        tracing::warn!("pause quit: text lookup detour failed: {e}");
        return;
    }
    let hooks = [enter as Callback as usize, exit as Callback as usize];
    for i in 0..SLOTS.len() {
        ORIGINAL[i].store(base + TARGETS[i], O);
    }
    for i in 0..SLOTS.len() {
        if !swap_slot(base + SLOTS[i], base + TARGETS[i], hooks[i]) {
            for j in (0..i).rev() {
                swap_slot(base + SLOTS[j], hooks[j], base + TARGETS[j]);
            }
            tracing::warn!("pause quit: callback slot {i} swap failed");
            return;
        }
    }
    ENABLED.store(true, O);
    tracing::info!("pause quit: ready (Quit Game entry in Pause Menu)");
}

type Callback = unsafe extern "system" fn(*mut c_void, usize, usize, usize) -> usize;
type TextFn = unsafe extern "system" fn(*mut c_void, u32, u32) -> *const c_char;

unsafe fn forward(index: usize, p: *mut c_void, a: usize, b: usize, c: usize) -> usize {
    let f: Callback = unsafe { std::mem::transmute(ORIGINAL[index].load(O)) };
    unsafe { f(p, a, b, c) }
}

unsafe extern "system" fn enter(p: *mut c_void, a: usize, b: usize, c: usize) -> usize {
    let result = unsafe { forward(0, p, a, b, c) };
    let page = p as usize;
    if word(page, 0x188) == Some(LANDING) {
        if ACTIVE.swap(page, O) != page {
            TRIES.store(0, O);
            if let Ok(mut s) = SCENE.try_lock() {
                *s = None;
            }
        }
        if read::<1>(page + 0x181).is_some_and(|[ready]| ready != 0) && ENABLED.load(O) {
            unsafe { inspect_page(page) };
        }
    }
    result
}

unsafe extern "system" fn exit(p: *mut c_void, a: usize, b: usize, c: usize) -> usize {
    let page = p as usize;
    if page != 0 && word(page, 0x188) == Some(LANDING) {
        let _ = ACTIVE.compare_exchange(page, 0, O, O);
    }
    unsafe { forward(1, p, a, b, c) }
}

unsafe extern "system" fn text_lookup(ctx: *mut c_void, key: u32, flag: u32) -> *const c_char {
    if key == QUIT_LABEL {
        static TEXT_C: OnceLock<CString> = OnceLock::new();
        return TEXT_C.get_or_init(|| CString::new("Quit Game").unwrap()).as_ptr();
    }
    let f: TextFn = unsafe { std::mem::transmute(ORIGINAL_TEXT.load(Ordering::Relaxed)) };
    unsafe { f(ctx, key, flag) }
}

unsafe fn kids(base: usize, node: usize) -> Option<Vec<usize>> {
    class(base, node)?;
    type Convert = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    let convert: Convert = unsafe { std::mem::transmute(base + CONTAINER) };
    let c = unsafe { convert(node as *mut c_void) } as usize;
    if c == 0 {
        return Some(Vec::new());
    }
    class(base, c)?;
    let n = word(c, 0x16C)? as usize;
    if n > 256 {
        return None;
    }
    if n == 0 {
        return Some(Vec::new());
    }
    let array = ptr(c, 0x170)?;
    (0..n).map(|i| ptr(array, i * 8).filter(|&p| p != 0)).collect()
}

unsafe fn walk(base: usize, root: usize, limit: usize, depth_limit: usize) -> Option<Vec<(usize, usize)>> {
    let mut todo = vec![(root, 0usize)];
    let mut seen: Vec<(usize, usize)> = Vec::new();
    while let Some((node, depth)) = todo.pop() {
        if seen.iter().any(|&(p, _)| p == node) {
            continue;
        }
        if seen.len() >= limit || depth > depth_limit {
            return None;
        }
        let kind = class(base, node)?;
        let children = unsafe { kids(base, node) }?;
        if todo.len() + children.len() > limit {
            return None;
        }
        seen.push((node, kind));
        todo.extend(children.into_iter().rev().map(|p| (p, depth + 1)));
    }
    Some(seen)
}

unsafe fn locate_panel(base: usize, root: usize) -> Option<usize> {
    let mut todo = std::collections::VecDeque::from([(root, 0usize)]);
    let mut seen = Vec::new();
    while let Some((node, depth)) = todo.pop_front() {
        if seen.contains(&node) {
            continue;
        }
        if seen.len() >= 768 {
            return None;
        }
        seen.push(node);
        if class(base, node) == Some(LIST) && word(node, 0x134) == Some(PANEL_ID) {
            return Some(node);
        }
        if depth >= 16 {
            continue;
        }
        if let Some(children) = unsafe { kids(base, node) } {
            if todo.len() + children.len() > 768 {
                return None;
            }
            todo.extend(children.into_iter().map(|p| (p, depth + 1)));
        }
    }
    None
}

fn own_focus(base: usize, owner: usize, kind: usize) -> Vec<FocusRef> {
    let mut out = Vec::new();
    let Some(set) = ptr(owner, 0x78).filter(|&s| s != 0) else { return out };
    let (Some(arr), Some(n)) = (ptr(set, 0), half(set, 8)) else { return out };
    if arr == 0 || n > 64 {
        return out;
    }
    for i in 0..usize::from(n) {
        if let Some(b) = ptr(arr, 8 * i) {
            if b != 0 && ptr(b, 0) == Some(base + FOCUSABLE) {
                out.push(FocusRef { owner, owner_kind: kind, set, index: i, behaviour: b });
            }
        }
    }
    out
}

unsafe fn scan(base: usize, host: usize) -> Result<Scene, &'static str> {
    if !helpers_ok(base) {
        return Err("helper code changed");
    }
    type Resolve = unsafe extern "system" fn(u32, *mut u32);
    type Lookup = unsafe extern "system" fn(u32) -> *mut c_void;
    let (resolve, lookup): (Resolve, Lookup) = unsafe { (std::mem::transmute(base + RESOLVE), std::mem::transmute(base + VIEW)) };
    let mut key = 0;
    unsafe { resolve(LANDING, &mut key) };
    if key == 0 {
        return Err("page key not resolved");
    }
    let view = unsafe { lookup(key) } as usize;
    if view == 0 {
        return Err("no live view");
    }
    let panel = unsafe { locate_panel(base, view) }.ok_or("no sidebar")?;
    let children = unsafe { kids(base, panel) }.ok_or("sidebar unreadable")?;
    let mut rows = Vec::new();
    for (index, node) in children.into_iter().enumerate() {
        if class(base, node) != Some(BUTTON) {
            continue;
        }
        let sub = unsafe { walk(base, node, 128, 8) }.ok_or("row tree incomplete")?;
        let labels: Vec<u32> = sub.iter().filter_map(|&(p, c)| (c == TEXT_WIDGET).then(|| word(p, 0x198)).flatten()).collect();
        let label = [QUIT_LABEL, SETTINGS_LABEL]
            .into_iter()
            .find(|l| labels.contains(l))
            .unwrap_or_else(|| labels.first().copied().unwrap_or(0));
        let text = sub.iter().find(|&&(p, c)| c == TEXT_WIDGET && word(p, 0x198) == Some(label)).map_or(0, |&(p, _)| p);
        let focus = sub.iter().flat_map(|&(owner, kind)| own_focus(base, owner, kind)).collect();
        rows.push(MenuRow { index, label, node, text, focus });
    }
    if rows.iter().filter(|r| r.label == SETTINGS_LABEL).count() != 1 {
        return Err("Settings row missing or twice");
    }
    let set = ptr(panel, 0x78).ok_or("no behaviour set")?;
    let values = ptr(set, 0).ok_or("no behaviour array")?;
    let n = half(set, 8).ok_or("no behaviour count")? as usize;
    if n == 0 || n > 64 {
        return Err("behaviour count out of bounds");
    }
    let groups: Vec<usize> = (0..n).filter_map(|i| ptr(values, i * 8)).filter(|&p| p != 0 && class(base, p) == Some(GROUP)).collect();
    if groups.len() != 1 {
        return Err("focus group missing or twice");
    }
    Ok(Scene { host, panel, group: groups[0], rows, agreed: None })
}

unsafe fn inspect_page(host: usize) {
    let base = BASE.load(O);
    let Ok(mut current) = SCENE.try_lock() else { return };
    if current.as_ref().is_some_and(|s| s.host == host) {
        return;
    }
    let attempt = TRIES.fetch_add(1, O);
    if attempt >= MAX_TRIES {
        return;
    }
    let mut scene = match unsafe { scan(base, host) } {
        Ok(s) => s,
        Err(_) => return,
    };
    if !scene.rows.iter().any(|r| r.label == QUIT_LABEL) && !CLONE_DISABLED.load(O) {
        let added = unsafe { add_quit_entry(base, &scene) };
        match added.and_then(|()| unsafe { scan(base, host) }.map_err(String::from)) {
            Ok(fresh) => scene = fresh,
            Err(why) => {
                tracing::warn!(why, "pause quit: entry not added");
                CLONE_DISABLED.store(true, O);
            }
        }
    }
    *current = Some(scene);
}

fn row_is_live(base: usize, scene: &Scene, r: &MenuRow) -> bool {
    let Some(count) = word(scene.panel, 0x16C) else { return false };
    let Some(arr) = ptr(scene.panel, 0x170) else { return false };
    count <= 256
        && r.index < count as usize
        && ptr(arr, r.index * 8) == Some(r.node)
        && ptr(r.node, 0) == Some(base + BUTTON)
        && r.text != 0
        && ptr(r.text, 0) == Some(base + TEXT_WIDGET)
        && word(r.text, 0x198) == Some(r.label)
}

fn sample_flag(base: usize, f: &FocusRef) -> Option<[u8; 2]> {
    if ptr(f.owner, 0) != Some(base + f.owner_kind) || ptr(f.owner, 0x78) != Some(f.set) {
        return None;
    }
    let count = half(f.set, 8)? as usize;
    if count > 64 || f.index >= count {
        return None;
    }
    let array = ptr(f.set, 0)?;
    if ptr(array, f.index * 8) != Some(f.behaviour) || ptr(f.behaviour, 0) != Some(base + FOCUSABLE) {
        return None;
    }
    let bytes = read::<2>(f.behaviour + 0x40)?;
    (ptr(f.behaviour, 0) == Some(base + FOCUSABLE) && ptr(array, f.index * 8) == Some(f.behaviour)).then_some(bytes)
}

#[derive(Clone, Copy)]
enum Alias {
    Reject,
    Clear,
    ClearArray(usize),
}

struct Owned {
    address: usize,
    owner: usize,
    offset: usize,
    value: usize,
    policy: Alias,
}

struct Tree {
    nodes: Vec<(usize, usize)>,
    identities: HashSet<usize>,
    slots: Vec<Owned>,
    keys: Vec<(usize, usize)>,
    description: Vec<usize>,
}

fn add_owned(tree: &mut Tree, p: usize, offset: usize, policy: Alias) -> Result<(), String> {
    let address = p.checked_add(offset).ok_or("overflow")?;
    let value = ptr(address, 0).ok_or_else(|| format!("field +{offset:#x} unreadable"))?;
    tree.slots.push(Owned { address, owner: p, offset, value, policy });
    Ok(())
}

fn reset_only_behaviour(base: usize, kind: usize) -> bool {
    if kind >= SIZE || !code(base + RESET_LEAF, RESET_LEAF_CODE) {
        return false;
    }
    match ptr(base + kind, 0) {
        Some(d) if d == base + RESET_DTOR => code(d, RESET_DTOR_CODE) && code(base + RESET_THUNK, RESET_THUNK_CODE),
        Some(d) if d == base + RESET_DIRECT_DTOR => code(d, RESET_DIRECT_CODE),
        _ => false,
    }
}

unsafe fn inventory(base: usize, root: usize) -> Result<Tree, String> {
    use Alias::*;
    let nodes = unsafe { walk(base, root, 128, 8) }.ok_or("incomplete widget tree")?;
    let mut tree = Tree { nodes: nodes.clone(), identities: HashSet::new(), slots: Vec::new(), keys: Vec::new(), description: Vec::new() };
    for &(node, kind) in &nodes {
        if !tree.identities.insert(node) {
            return Err("widget twice".into());
        }
        tree.description.push(kind);
        for off in [0x78, 0x90, 0xB8, 0xE8, 0xF0, 0xF8, 0x100, 0x140] {
            add_owned(&mut tree, node, off, Reject)?;
        }
        tree.keys.push((node + 0x80, ptr(node, 0x80).ok_or("widget key unreadable")?));
        match kind {
            BUTTON | ICON => {}
            TEXT_WIDGET => {
                for off in [0x168, 0x1B8] {
                    add_owned(&mut tree, node, off, Reject)?;
                }
                for off in [0x190, 0x1B0] {
                    add_owned(&mut tree, node, off, Clear)?;
                }
            }
            0x0631_00A0 => {
                add_owned(&mut tree, node, 0x1C8, ClearArray(0x1C0))?;
                add_owned(&mut tree, node, 0x1D8, ClearArray(0x1D0))?;
            }
            0x061A_0F90 => {
                for off in [0x168, 0x170, 0x178] {
                    add_owned(&mut tree, node, off, Clear)?;
                }
            }
            0x061A_7660 => {
                for off in [0x168, 0x170] {
                    add_owned(&mut tree, node, off, Clear)?;
                }
            }
            _ => return Err(format!("widget class {kind:#x} not audited")),
        }
        type Convert = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
        let convert: Convert = unsafe { std::mem::transmute(base + CONTAINER) };
        let c = unsafe { convert(node as *mut c_void) } as usize;
        if c != 0 {
            if class(base, c).is_none() {
                return Err("container class unreadable".into());
            }
            for off in [0x160, 0x170, 0x1B0] {
                add_owned(&mut tree, c, off, Reject)?;
            }
        }
        let set = ptr(node, 0x78).ok_or("behaviour set unreadable")?;
        if set == 0 {
            continue;
        }
        if !tree.identities.insert(set) {
            return Err("behaviour set shared in the row".into());
        }
        add_owned(&mut tree, set, 0, Reject)?;
        let array = ptr(set, 0).ok_or("behaviour array unreadable")?;
        let count = half(set, 8).ok_or("behaviour count unreadable")? as usize;
        if count > 64 {
            return Err("behaviour count out of bounds".into());
        }
        if count == 0 {
            continue;
        }
        if array == 0 || !tree.identities.insert(array) {
            return Err("behaviour array shared or missing".into());
        }
        for i in 0..count {
            let b = ptr(array, i * 8).ok_or("behaviour unreadable")?;
            if b == 0 {
                continue;
            }
            if !tree.identities.insert(b) {
                return Err("behaviour shared in the row".into());
            }
            let k = class(base, b).ok_or("behaviour class unreadable")?;
            tree.description.push(k);
            match k {
                FOCUSABLE => {}
                k if reset_only_behaviour(base, k) => {}
                0x061B_ED90 => {
                    add_owned(&mut tree, b, 0x80, Clear)?;
                    for off in [0x60, 0x68, 0x70] {
                        add_owned(&mut tree, b, off, Reject)?;
                    }
                }
                0x061B_D1E0 => {
                    for off in [0x80, 0x1C0] {
                        add_owned(&mut tree, b, off, Clear)?;
                    }
                    add_owned(&mut tree, b, 0xB8, Reject)?;
                }
                0x061B_0380 => add_owned(&mut tree, b, 0x50, Clear)?,
                0x061A_9EF0 => add_owned(&mut tree, b, 0x70, Reject)?,
                0x061B_3B00 => add_owned(&mut tree, b, 0x150, Clear)?,
                _ => return Err(format!("behaviour class {k:#x} not audited")),
            }
        }
    }
    Ok(tree)
}

fn replace_word(at: usize, old: usize, new: usize) -> bool {
    replace(at, &(old as u64).to_le_bytes(), &(new as u64).to_le_bytes())
}

fn replace_u32(at: usize, old: u32, new: u32) -> bool {
    replace(at, &old.to_le_bytes(), &new.to_le_bytes())
}

fn replace(at: usize, old: &[u8], new: &[u8]) -> bool {
    let mut now = [0u8; 8];
    let now = &mut now[..old.len()];
    let mut got = 0usize;
    unsafe {
        if ReadProcessMemory(GetCurrentProcess(), at as *const c_void, now.as_mut_ptr().cast(), old.len(), &mut got) == 0 || now != old {
            return false;
        }
        let mut written = 0usize;
        WriteProcessMemory(GetCurrentProcess(), at as *const c_void, new.as_ptr().cast(), new.len(), &mut written) != 0 && written == new.len()
    }
}

fn separate(base: usize, stock: &Tree, copy: &Tree) -> Result<usize, String> {
    use Alias::*;
    if stock.description != copy.description || stock.nodes.len() != copy.nodes.len() {
        return Err("copy differs from the stock row".into());
    }
    if !stock.identities.is_disjoint(&copy.identities) {
        return Err("copy shares an object with the stock row".into());
    }
    let mut owned = stock.identities.clone();
    owned.extend(stock.slots.iter().filter_map(|f| (f.value != 0).then_some(f.value)));
    let mut edits: Vec<(usize, usize)> = Vec::new();
    for f in &copy.slots {
        if f.value == 0 || !owned.contains(&f.value) {
            continue;
        }
        match f.policy {
            Reject => {
                let owner = ptr(f.owner, 0).filter(|&p| in_image(base, p)).map(|p| p - base);
                return Err(format!("copy shares a protected field +{:#x} (class {owner:x?})", f.offset));
            }
            Clear => edits.push((f.address, f.value)),
            ClearArray(count_at) => {
                let object = f.address.checked_sub(count_at + 8).ok_or("bad array field")?;
                let count_addr = object.checked_add(count_at).ok_or("bad count field")?;
                edits.push((count_addr, ptr(count_addr, 0).ok_or("array count unreadable")?));
                edits.push((f.address, f.value));
            }
        }
    }
    let stock_keys: HashSet<usize> = stock.keys.iter().map(|k| k.1).filter(|&v| v != 0).collect();
    edits.extend(copy.keys.iter().filter(|&&(_, k)| k != 0 && stock_keys.contains(&k)).copied());
    edits.sort_unstable_by_key(|e| e.0);
    edits.dedup_by_key(|e| e.0);
    if edits.iter().any(|&(at, old)| ptr(at, 0) != Some(old)) {
        return Err("copy changed before it was separated".into());
    }
    if !edits.iter().all(|&(at, old)| replace_word(at, old, 0)) {
        return Err("a separating write failed".into());
    }
    Ok(edits.len())
}

unsafe fn add_quit_entry(base: usize, scene: &Scene) -> Result<(), String> {
    if !helpers_ok(base) {
        return Err("helper code changed".into());
    }
    let stock = scene.rows.iter().find(|r| r.label == SETTINGS_LABEL).ok_or("no Settings row")?;
    if !row_is_live(base, scene, stock) || word(stock.node, 0x134) != Some(SETTINGS_ID) {
        return Err("Settings row mismatch".into());
    }
    let before = unsafe { kids(base, scene.panel) }.ok_or("sidebar unreadable")?;
    if before.is_empty() || before.len() > 64 || word(scene.panel, 0x16C) != Some(before.len() as u32) {
        return Err("sidebar count out of bounds".into());
    }
    let stock_tree = unsafe { inventory(base, stock.node) }?;
    let registry = ptr(base + CLONE_REGISTRY, 0).ok_or("clone registry unreadable")?;
    if registry == 0 || ptr(registry, 0).is_none() {
        return Err("clone registry not ready".into());
    }
    type Descriptor = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    type CloneFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void, *mut c_void) -> u8;
    type Init = unsafe extern "system" fn(*mut c_void);
    type Assign = unsafe extern "system" fn(*mut c_void, *mut c_void, u32);
    type Insert = unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> u8;
    type Refresh = unsafe extern "system" fn(*mut c_void) -> u8;
    type SetFocus = unsafe extern "system" fn(*mut c_void, u8) -> u8;
    unsafe {
        let descriptor: Descriptor = std::mem::transmute(base + DESCRIPTOR);
        let clone_fn: CloneFn = std::mem::transmute(base + CLONE);
        let init: Init = std::mem::transmute(base + INIT);
        let desc = descriptor(stock.node as *mut c_void);
        if desc.is_null() {
            return Err("no clone descriptor".into());
        }
        let mut clone = std::ptr::null_mut();
        let made = clone_fn(stock.node as *mut c_void, desc, &mut clone, registry as *mut c_void);
        let c = clone as usize;
        if made == 0 || c == 0 || stock_tree.identities.contains(&c) || class(base, c) != Some(BUTTON) {
            return Err("clone failed".into());
        }
        let pre = walk(base, c, 128, 8).ok_or("copy unreadable")?;
        if pre.iter().any(|&(p, _)| stock_tree.identities.contains(&p)) {
            return Err("copy shares widget".into());
        }
        init(clone);
        let copy_tree = inventory(base, c)?;
        let _ = separate(base, &stock_tree, &copy_tree)?;
        let texts: Vec<usize> = copy_tree
            .nodes
            .iter()
            .filter_map(|&(p, k)| (k == TEXT_WIDGET && word(p, 0x198) == Some(SETTINGS_LABEL)).then_some(p))
            .collect();
        let [text] = texts[..] else { return Err("copy label not found".into()) };
        if !replace_u32(text + 0x198, SETTINGS_LABEL, QUIT_LABEL) {
            return Err("label write failed".into());
        }
        let assign: Assign = std::mem::transmute(base + ASSIGN_ID);
        let insert: Insert = std::mem::transmute(base + INSERT);
        let refresh: Refresh = std::mem::transmute(base + REFRESH);
        let set_focus: SetFocus = std::mem::transmute(base + SET_FOCUS);
        let count = word(scene.panel, 0x16C).ok_or("sidebar count unreadable")?;
        let slot = before.len();
        assign(scene.panel as *mut c_void, clone, count);
        if insert(scene.panel as *mut c_void, clone, slot as i32) == 0 {
            return Err("insert failed".into());
        }
        let _ = refresh(text as *mut c_void);
        for &(p, k) in &copy_tree.nodes {
            for f in own_focus(base, p, k) {
                if sample_flag(base, &f).is_some_and(|v| v[0] != 0) {
                    let _ = set_focus(f.behaviour as *mut c_void, 0);
                }
            }
        }
        tracing::info!(slot, "pause quit: added Quit Game entry to Pause Menu");
    }
    Ok(())
}

fn selected_id(base: usize, scene: &Scene) -> Option<u32> {
    let path = || (ptr(scene.group, 0) == Some(base + GROUP) && ptr(scene.group, 0x80) == Some(11)).then(|| ptr(scene.group, 0x78)).flatten();
    let at = path()?;
    let ids = read::<44>(at)?;
    let id = |i: usize| u32::from_le_bytes([ids[i * 4], ids[i * 4 + 1], ids[i * 4 + 2], ids[i * 4 + 3]]);
    (PATH_PREFIX.iter().enumerate().all(|(i, v)| id(i) == *v) && path() == Some(at)).then(|| id(10))
}

fn selected_row(base: usize, scene: &Scene) -> Result<usize, &'static str> {
    let id = selected_id(base, scene).ok_or("selection unreadable")?;
    let row = scene.rows.iter().find(|r| word(r.node, 0x134) == Some(id)).ok_or("not found")?;
    Ok(row.index)
}

fn focused_rows(base: usize, scene: &Scene) -> Option<Vec<usize>> {
    let mut focused = Vec::new();
    for r in &scene.rows {
        if !row_is_live(base, scene, r) || r.focus.is_empty() {
            return None;
        }
        let mut up = false;
        for f in &r.focus {
            up |= sample_flag(base, f)?[0] != 0;
        }
        if up {
            focused.push(r.index);
        }
    }
    Some(focused)
}

fn group_still_owned(base: usize, scene: &Scene) -> bool {
    if ptr(scene.panel, 0) != Some(base + LIST) || word(scene.panel, 0x134) != Some(PANEL_ID) || ptr(scene.group, 0) != Some(base + GROUP) {
        return false;
    }
    let Some(set) = ptr(scene.panel, 0x78) else { return false };
    let Some(array) = ptr(set, 0) else { return false };
    let Some(n) = half(set, 8) else { return false };
    if n == 0 || n > 64 {
        return false;
    }
    let mut unique = 0;
    for i in 0..n as usize {
        if ptr(array, i * 8) == Some(scene.group) {
            unique += 1;
        }
    }
    unique == 1
}

fn quit_row_selected() -> bool {
    if !ENABLED.load(O) {
        return false;
    }
    let Ok(mut guard) = SCENE.try_lock() else { return false };
    let Some(scene) = guard.as_mut() else { return false };
    let base = BASE.load(O);
    if word(scene.host, 0x188) != Some(LANDING) || !group_still_owned(base, scene) {
        return false;
    }
    let Ok(path) = selected_row(base, scene) else { return false };
    let Some(up) = focused_rows(base, scene) else { return false };
    if up == [path] {
        scene.agreed = Some(path);
    }
    let index = if up == [path] {
        path
    } else if scene.agreed.is_some_and(|a| a != path) {
        path
    } else {
        match up.iter().copied().find(|&r| r != path) {
            Some(other) => other,
            None => return false,
        }
    };
    scene.rows.iter().any(|r| r.index == index && r.label == QUIT_LABEL)
}

// ---- Confirmation Modal ----

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Quit,
    Cancel,
}

struct Modal {
    open: bool,
    selected: Choice,
    opened_at: Option<Instant>,
    prev_confirm: bool,
    held: u32,
    swallow: Option<(u32, Instant)>,
}

static MODAL: Mutex<Modal> = Mutex::new(Modal {
    open: false,
    selected: Choice::Quit,
    opened_at: None,
    prev_confirm: false,
    held: 0,
    swallow: None,
});

/// Polls Pause Menu "Quit Game" selection and drives the confirmation modal.
/// Returns `true` when input must be withheld from the title.
pub fn poll_input(held: u32, raw_vks: &[u8]) -> bool {
    let extra = raw_vks.iter().fold(0u32, |acc, &vk| {
        acc | match vk {
            0x20 => CONFIRM,
            0x08 => BACK,
            b'A' | b'W' => LEFT,
            b'D' | b'S' => RIGHT,
            _ => 0,
        }
    });
    let combined = held | extra;
    let mut m = MODAL.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();

    if !m.open {
        if let Some((by, until)) = m.swallow {
            if combined & by != 0 && now < until {
                m.held = combined;
                m.prev_confirm = combined & CONFIRM != 0;
                return true;
            }
            m.swallow = None;
        }
        let confirm_now = combined & CONFIRM != 0;
        let new_confirm = confirm_now && !m.prev_confirm;
        m.prev_confirm = confirm_now;
        m.held = combined;
        if new_confirm && quit_row_selected() {
            if skip_confirmation() {
                drop(m);
                crate::modules::lifecycle::end_title("Quit Game from Pause Menu", Box::new(|| {}));
                return true;
            }
            m.open = true;
            m.selected = Choice::Quit;
            m.opened_at = Some(now);
            overlay::show(modal_panel(m.selected));
            return true;
        }
        return false;
    }

    let pressed = combined & !std::mem::replace(&mut m.held, combined);
    m.prev_confirm = combined & CONFIRM != 0;
    if m.opened_at.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(200)) {
        return true;
    }
    if pressed & (LEFT | UP) != 0 {
        if m.selected != Choice::Quit {
            m.selected = Choice::Quit;
            overlay::show(modal_panel(m.selected));
        }
    } else if pressed & (RIGHT | DOWN) != 0 {
        if m.selected != Choice::Cancel {
            m.selected = Choice::Cancel;
            overlay::show(modal_panel(m.selected));
        }
    } else if pressed & (BACK | TOGGLE) != 0 {
        m.open = false;
        m.swallow = Some((combined & (BACK | TOGGLE), now + Duration::from_secs(2)));
        overlay::hide();
    } else if pressed & CONFIRM != 0 {
        match m.selected {
            Choice::Quit => {
                m.open = false;
                overlay::hide();
                drop(m);
                crate::modules::lifecycle::end_title("Quit Game from Pause Menu", Box::new(|| {}));
                return true;
            }
            Choice::Cancel => {
                m.open = false;
                m.swallow = Some((combined & CONFIRM, now + Duration::from_secs(2)));
                overlay::hide();
            }
        }
    }
    true
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

fn panel_row(band: Band, spans: Vec<Span>) -> PanelRow {
    PanelRow { band, spans }
}

fn modal_panel(selected: Choice) -> Panel {
    let quit_sel = selected == Choice::Quit;
    let cancel_sel = selected == Choice::Cancel;
    let rows = vec![
        panel_row(Band::Title, vec![span(1, "Congac", Tone::Heading), span(9, "Quit Game", Tone::Value)]),
        panel_row(Band::Rule, Vec::new()),
        panel_row(Band::Plain, vec![span(2, "Are you sure you want to quit to desktop?", Tone::Heading)]),
        panel_row(Band::Plain, vec![span(2, "Any unsaved progress since your last autosave", Tone::Dim)]),
        panel_row(Band::Plain, vec![span(2, "will be lost. Pending saves are flushed cleanly.", Tone::Dim)]),
        panel_row(Band::Plain, Vec::new()),
        panel_row(
            if quit_sel { Band::Selected } else { Band::Plain },
            vec![
                span(2, if quit_sel { ">" } else { " " }, Tone::Value),
                span(4, "Quit to Desktop", if quit_sel { Tone::Heading } else { Tone::Text }),
                span(36, "Enter / A", if quit_sel { Tone::Now } else { Tone::Dim }),
            ],
        ),
        panel_row(
            if cancel_sel { Band::Selected } else { Band::Plain },
            vec![
                span(2, if cancel_sel { ">" } else { " " }, Tone::Value),
                span(4, "Cancel", if cancel_sel { Tone::Heading } else { Tone::Text }),
                span(36, "Esc / B", if cancel_sel { Tone::Later } else { Tone::Dim }),
            ],
        ),
        panel_row(Band::Rule, Vec::new()),
        panel_row(Band::Plain, vec![span(2, "Up/Down select   Enter/A confirm   Esc/B back", Tone::Dim)]),
    ];
    Panel { columns: 56, rows }
}
