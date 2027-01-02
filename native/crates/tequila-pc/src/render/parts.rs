//! Dispatches of more groups than the card runs in one go (`docs/PC_RENDER.md`, "Lists of rays").
//!
//! A console's card takes any number of groups in a row, D3D12's 65,535: what is beyond that it leaves out. The engine's lists of rays and of tiles
//! pass that from pictures of about 2560x1440 on, and with one ray for every pixel above 1920x1080. Our programs that work through such a list take the
//! number of their first group as a word ([`Source::FirstGroupX`]), so such a dispatch runs in parts, each from its own first group on.
//!
//! How many groups there are only the card knows, as a rule: a small program of ours makes commands of the engine's numbers (`shaders/parts.hlsl`).
//! The whole parts stand ready in a table ([`table`]) with a row for each that 32 bits can name, the shorter last one is the program's own, and two
//! `ExecuteIndirect` run them: every group once, however many there are. Which lists need that is Tequila's to say (`crates/larp-gpu/src/indirect.rs`,
//! which has the programs' names and where each number comes from).
use std::collections::HashMap;
use std::sync::Mutex;
use std::mem::ManuallyDrop;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

use super::plan::{Plan, Source, WordsAt};
use crate::d3d::err;

/// The most groups in a row.
pub(super) const PART: u32 = 65_535;
/// As many parts as a picture of 5120x2160 has with a ray from every pixel. Only what [`needed`] says of a list whose size nobody knows: that it may
/// be more than one. (No list ends there.)
pub(super) const MANY: u32 = 6;
/// The whole parts the longest row has.
pub(super) const WHOLE: u32 = u32::MAX / PART;
/// A command: the number of its first group, and its groups in x, y and z.
const COMMAND: u64 = 16;
/// Commands of a slot, behind four words of which the first two are how many of the table's and how many of these there are.
pub(super) const ROWS: u32 = 7;
const SLOT: u64 = COMMAND * (1 + ROWS as u64);
/// Dispatches whose numbers are kept. (A frame has some sixty of these; the card is a few frames behind.)
const SLOTS: u64 = 4096;
const CODE: &[u8] = include_bytes!("../../shaders/parts.dxil");

/// Programs with a group for so many pixels of the picture the engine draws.
const BY_32: &[u64] = &[
    0x08e5_0a38_1bf0_a55d, 0x0fa0_a1fc_b90a_8d21, 0x2dc3_64df_5d32_78b8, 0x3257_f01e_42c5_5983, 0x3592_426e_3e91_42d8, 0x36f0_4a4e_d0ad_1d9b,
    0x381b_0f53_73ee_35d4, 0x381e_f164_94cc_782d, 0x3b91_b8b7_fbd3_6f87, 0x3d12_1c93_c7f9_a057, 0x41d9_4341_5588_0e8a, 0x6d7f_e774_5ab9_c6d8,
    0x8e5d_070d_8d47_93ea, 0x940c_2635_dc13_12f4, 0xa647_8bc7_f371_1c07, 0xaeb9_3e08_8825_0bd3, 0xbb85_ae39_b748_72a7,
];
const BY_64: &[u64] = &[
    0x03e3_e267_83a5_799b, 0x0494_59e0_c78e_0d50, 0x09a7_3f5b_cb3e_e2e8, 0x0ffd_3b91_1e35_e7d0, 0x1127_6d0c_8bbe_180a, 0x1250_dc06_56b3_c091,
    0x1a90_e862_51be_0059, 0x1f1f_bd86_759b_3da2, 0x2d16_a9b3_0ad8_b6bb, 0x3499_2f2b_65a7_89a5, 0x534b_3645_dd34_4ab2, 0x6547_aeee_f562_cc81,
    0x6fad_2980_c277_4c90, 0x7168_dd78_1ca7_efb9, 0x7188_3e40_620a_567a, 0x731a_3917_1b56_8298, 0x8137_8347_8ebb_80e6, 0x8673_2016_6013_5e58,
    0x88de_f822_f75b_d744, 0x89ed_0b98_1f99_573c, 0x9a33_a94e_2820_9a2f, 0xb795_3a05_b189_dfc1, 0xb968_8048_2a17_f632, 0xc418_3d3c_bee2_8e8e,
    0xcad2_edef_5ece_a3ba, 0xcdaa_46da_629c_a631, 0xd2b1_69b8_2f67_ec5b, 0xdce0_85c0_7b94_14b6, 0xdd41_1d22_d78b_3625, 0xe4a9_f58e_3acf_cf7b,
    0xedb8_e662_37fc_38e6, 0xfb51_5ca9_5d69_4c18, 0xfd83_93c7_f4e0_e3da,
];
const BY_128: &[u64] = &[
    0xa41f_0b55_3a07_e79d, 0xffd9_788b_a9fe_c033,
];
/// Programs whose lists go by what is in the picture, and can pass that.
const BY_CONTENT: &[u64] = &[
    0x002e_93a6_cc2a_a355, 0x04e3_6794_ef6f_df63, 0x07c9_3bfb_77fe_cebb, 0x0e64_f14f_ae06_0d04, 0x0ea6_fac3_8d09_6770, 0x0f30_3afc_7d91_c03a,
    0x1963_cfb4_71a3_cf19, 0x4e81_6e1e_f600_ddcf, 0x559d_9f01_84e1_5fe3, 0x96cc_b14e_f981_fd85, 0xa7ea_75e2_653e_54d1, 0xb1eb_5db3_61c1_0621,
    0xc078_2359_1d4c_66c0, 0xdbdb_f362_9872_7135, 0xe6ac_855a_4cdd_b16d, 0xeb9a_057a_81d1_8c42,
];

/// How many parts a program's list may need for a picture so large (none: it is not known). Of every other program no list comes near a part's groups:
/// it runs as the engine says it, without a dispatch of ours in front and a wait for that (as in Tequila's classic renderer).
fn needed(hash: u64, picture: Option<[u32; 2]>) -> u32 {
    let has = |all: &[u64]| all.binary_search(&hash).is_ok();
    let pixels_each = match () {
        () if has(BY_32) => 32,
        () if has(BY_64) => 64,
        () if has(BY_128) => 128,
        () if has(BY_CONTENT) => return MANY,
        () => return 1,
    };
    let Some([width, height]) = picture.filter(|_| fits()) else { return MANY };
    let pixels = u64::from(width.next_multiple_of(16)) * u64::from(height.next_multiple_of(16));
    pixels.div_ceil(pixels_each).div_ceil(PART.into()).clamp(1, MANY.into()) as u32
}

/// `LARP_SPLIT_FIT=0`: every such list goes through all the parts, whatever the picture's size.
fn fits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_SPLIT_FIT").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// Programs of ours of which a group of the card can do two of the engine's, 2g and 2g + 1, each in a wave of its own, where the number of the first
/// group has the bit [`PAIRED`]. Without it such a group does one, and its second wave leaves at once. (NVIDIA's cards keep 24 groups in a part of
/// theirs with 48 places for waves: with one wave each, half of it is empty.)
///
/// Both FinalGather lists have four (checkerboard) or eight groups per 16x16 tile. The cutter rounds up,
/// so a list that appends individual groups (e.g. Gather_Classified_2) cannot opt in without a tail check.
const PAIRS: &[u64] = &[0x2dc3_64df_5d32_78b8, 0x940c_2635_dc13_12f4];
pub(super) const PAIRED: u32 = 1 << 31;

/// Whether compute program `hash` runs so: as `code` in use has groups of two of the engine's (the engine's own code does not).
/// `LARP_PAIRED_GROUPS=0`: it does not.
pub(super) fn paired(hash: Option<u64>, code: &[u8]) -> bool {
    may_pair(hash)
        && !std::env::var("LARP_PAIRED_GROUPS").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
        && group(code) == Some([8, 8, 1])
}

pub(super) fn may_pair(hash: Option<u64>) -> bool {
    hash.is_some_and(|h| PAIRS.contains(&h))
}

/// The threads of a group of a compute program (`PSV0`, from its version 2 on).
fn group(code: &[u8]) -> Option<[u32; 3]> {
    let word = |at: usize| Some(u32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?));
    let part = (0..word(28)? as usize).filter_map(|i| Some(word(32 + 4 * i)? as usize)).find(|&at| code.get(at..at + 4) == Some(b"PSV0"))? + 8;
    (word(part)? >= 48).then_some([word(part + 40)?, word(part + 44)?, word(part + 48)?])
}

/// The size of the picture that was shown last: width, then height in the lower half.
static SHOWN: AtomicU64 = AtomicU64::new(0);

/// The window shows a picture of this size.
pub(super) fn shows([width, height]: [u32; 2]) {
    SHOWN.store(u64::from(width) << 32 | u64::from(height), Relaxed);
}

/// The largest picture the engine can be drawing now.
fn picture() -> Option<[u32; 2]> {
    let shown = SHOWN.load(Relaxed);
    let whole = [(shown >> 32) as u32, shown as u32];
    (shown != 0).then(|| super::upscaler::draws_for(whole).map_or(whole, |(_, size)| size))
}

/// Whether the programs take the number of their first group.
pub(super) fn told(plan: &Plan) -> bool {
    plan.stages.iter().filter_map(|s| s.words.as_ref()).any(|w| w.from.iter().any(|(_, from)| *from == Source::FirstGroupX))
}

/// In how many parts a dispatch goes to the card. `across`: how many groups in a row, if that is known here.
pub(super) fn of(plan: &Plan, hash: Option<u64>, across: Option<u32>) -> u32 {
    match across {
        Some(n) if n <= PART => 1,
        _ if !told(plan) => 1,
        Some(n) => n.div_ceil(PART),
        None => hash.map_or(MANY, |hash| needed(hash, picture())),
    }
}

/// `count` groups in a row as the card takes them, each of them once: the first of a part, and how many it has.
///
/// A console's card numbers the groups of a mesh draw in one row, as long as it may be, and the engine's calls say one number (D3D12's other two
/// dimensions have nothing to stand for: a program of the engine's reads its group's number in x alone). So a longer row is cut, and a program has
/// to be told where its part begins ([`told`]): without that each part would draw the first groups again.
pub(super) fn row(count: u32) -> impl Iterator<Item = (u32, u32)> {
    (0..count.div_ceil(PART)).map(move |part| (part * PART, (count - part * PART).min(PART)))
}

/// How many of these groups a dispatch in so many parts leaves out, because a dimension is longer than the card takes.
pub(super) fn beyond([x, y, z]: [u32; 3], parts: u32) -> u64 {
    let all = |x: u64, y: u32, z: u32| x.saturating_mul(y.into()).saturating_mul(z.into());
    all(x.into(), y, z) - all(u64::from(x).min(u64::from(parts) * u64::from(PART)), y.min(PART), z.min(PART))
}

/// The whole parts of the longest row there can be, one command after the other; those of `pairs` say so. (Every row the card may be given begins with
/// some of these.)
fn table(pairs: bool) -> impl Iterator<Item = [u32; 4]> {
    let (whole, mark) = if pairs { (u32::MAX.div_ceil(2) / PART, PAIRED) } else { (WHOLE, 0) };
    (0..whole).map(move |i| [i * PART | mark, PART, 1, 1])
}

/// Where a compute program's words hold the number of its first group: the root parameter, and the word in it. None where the words are behind a view:
/// commands cannot write there.
pub(super) fn place_of(plan: &Plan) -> Option<(u32, u32)> {
    plan.stages.iter().filter_map(|s| s.words.as_ref()).find_map(|w| {
        let word = w.from.iter().find(|(_, from)| *from == Source::FirstGroupX)?.0;
        match w.at {
            WordsAt::Constants { param } => Some((param, word)),
            WordsAt::View { .. } => None,
        }
    })
}

/// How the commands of one dispatch are run.
#[derive(Clone)]
pub(super) enum Way {
    /// The card does it all.
    Commands(ID3D12CommandSignature),
    /// A call for each part, with the program's words set for it before: no more than [`ROWS`] of them.
    Calls,
}

/// What makes the commands, and the table of them.
pub(super) struct Parts {
    signature: ID3D12RootSignature,
    program: ID3D12PipelineState,
    numbers: ID3D12Resource,
    table: ID3D12Resource,
    /// What could not be run whole, as the card counts it: memory the processor reads, too.
    left: ID3D12Resource,
    left_at: usize,
    next: AtomicU64,
    /// By the root signature, and where the word is in it.
    signatures: Mutex<HashMap<(usize, u32, u32), ID3D12CommandSignature>>,
}

// SAFETY: D3D12's objects are free-threaded; the mapped words are only read, and atomically.
unsafe impl Send for Parts {}
// SAFETY: as above.
unsafe impl Sync for Parts {}

fn buffer(device: &ID3D12Device, heap: &D3D12_HEAP_PROPERTIES, bytes: u64, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.map_err(err("memory for the parts of dispatches"))?;
    made.ok_or_else(|| "no memory for the parts of dispatches".into())
}

/// Where a buffer of the processor's lies.
fn mapped(of: &ID3D12Resource) -> Result<usize, String> {
    let mut at = std::ptr::null_mut();
    // SAFETY: a buffer in memory the processor sees; it stays mapped as long as it lives.
    unsafe { of.Map(0, None, Some(&mut at)) }.map_err(err("the parts of dispatches"))?;
    Ok(at as usize)
}

impl Parts {
    pub(super) fn new(device: &ID3D12Device) -> Result<Parts, String> {
        let of = |kind| D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
        let numbers = buffer(device, &of(D3D12_HEAP_TYPE_DEFAULT), SLOT * SLOTS, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON)?;
        let all = table(false).chain(table(true)).collect::<Vec<_>>();
        let table = buffer(device, &of(D3D12_HEAP_TYPE_UPLOAD), COMMAND * all.len() as u64, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_GENERIC_READ)?;
        // (Of a kind that both write and read.)
        let both = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        let left = buffer(device, &both, 16, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON)?;
        let left_at = mapped(&left)?;
        // SAFETY: room for all of them, and for the four words; plain creations, and the program's root signature stands in it.
        unsafe {
            std::ptr::copy_nonoverlapping(all.as_ptr(), mapped(&table)? as *mut [u32; 4], all.len());
            (left_at as *mut [u32; 4]).write_volatile([0; 4]);
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE).map_err(err("the parts' root signature"))?;
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(signature.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: CODE.as_ptr().cast(), BytecodeLength: CODE.len() },
                ..Default::default()
            };
            let program = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            let program = program.map_err(err("the program for the parts"))?;
            Ok(Parts { signature, program, numbers, table, left, left_at, next: AtomicU64::new(0), signatures: Mutex::default() })
        }
    }

    /// How the parts of a program's dispatches are run: its root signature, and where its word is ([`place_of`]).
    pub(super) fn way(&self, device: &ID3D12Device, of: Option<&ID3D12RootSignature>, place: Option<(u32, u32)>) -> Result<Way, String> {
        let (Some(of), Some((param, word))) = (of, place) else { return Ok(Way::Calls) };
        let mut all = self.signatures.lock().unwrap_or_else(|e| e.into_inner());
        let key = (of.as_raw() as usize, param, word);
        if let Some(made) = all.get(&key) {
            return Ok(Way::Commands(made.clone()));
        }
        let arguments = [
            D3D12_INDIRECT_ARGUMENT_DESC {
                Type: D3D12_INDIRECT_ARGUMENT_TYPE_CONSTANT,
                Anonymous: D3D12_INDIRECT_ARGUMENT_DESC_0 { Constant: D3D12_INDIRECT_ARGUMENT_DESC_0_1 { RootParameterIndex: param, DestOffsetIn32BitValues: word, Num32BitValuesToSet: 1 } },
            },
            D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() },
        ];
        let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: COMMAND as u32, NumArgumentDescs: 2, pArgumentDescs: arguments.as_ptr(), NodeMask: 0 };
        let mut made: Option<ID3D12CommandSignature> = None;
        // SAFETY: the description lives for the call.
        unsafe { device.CreateCommandSignature(&desc, of, &mut made) }.map_err(err("an indirect signature for parts"))?;
        let made = made.ok_or("no indirect signature for parts")?;
        // (The command signature holds its root signature, so the address stays that one's.)
        all.insert(key, made.clone());
        Ok(Way::Commands(made))
    }

    /// Records the making of the commands out of the numbers at `from` (`pairs`: half as many groups, [`paired`]); where their slot is. The list's compute state is ours then.
    ///
    /// # Safety
    /// An open list; three numbers are at `from`, and what wrote them is waited for.
    pub(super) unsafe fn cut(&self, list: &ID3D12GraphicsCommandList7, from: u64, pairs: bool, way: &Way) -> u64 {
        let at = self.next.fetch_add(1, Relaxed) % SLOTS * SLOT;
        let wait = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
        };
        let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &wait } };
        let words = [u32::from(pairs), u32::from(matches!(way, Way::Calls))];
        // SAFETY: the caller's; objects that live as long as the renderer does.
        unsafe {
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(&self.program);
            list.SetComputeRootShaderResourceView(0, from);
            list.SetComputeRootUnorderedAccessView(1, self.numbers.GetGPUVirtualAddress() + at);
            list.SetComputeRootUnorderedAccessView(2, self.left.GetGPUVirtualAddress());
            list.SetComputeRoot32BitConstants(3, 2, words.as_ptr().cast(), 0);
            list.Dispatch(1, 1, 1);
            list.Barrier(&[group]);
        }
        at
    }

    /// Runs them all. The program's word is not what was set for it afterwards.
    ///
    /// # Safety
    /// A program and all it wants are set in the list; `at` is of [`Self::cut`] with these `pairs` and this signature of the program's.
    pub(super) unsafe fn run(&self, list: &ID3D12GraphicsCommandList7, way: &ID3D12CommandSignature, at: u64, pairs: bool) {
        let (most, from) = if pairs { (u32::MAX.div_ceil(2) / PART, COMMAND * u64::from(WHOLE)) } else { (WHOLE, 0) };
        // SAFETY: the caller's.
        unsafe {
            list.ExecuteIndirect(way, most, &self.table, from, &self.numbers, at);
            list.ExecuteIndirect(way, ROWS, &self.numbers, at + COMMAND, &self.numbers, at + 4);
        }
    }

    /// Runs one of a slot's own commands, for [`Way::Calls`]: its three numbers alone, with `plain` for a signature.
    ///
    /// # Safety
    /// As [`Self::run`], and the number of the part's first group is set.
    pub(super) unsafe fn call(&self, list: &ID3D12GraphicsCommandList7, plain: &ID3D12CommandSignature, at: u64, part: u32) {
        // SAFETY: the caller's.
        unsafe { list.ExecuteIndirect(plain, 1, &self.numbers, at + COMMAND * u64::from(1 + part) + 4, None, 0) };
    }

    /// How many dispatches by the card's numbers could not be run whole up to now, and the numbers of one of the last.
    pub(super) fn left(&self) -> (u32, [u32; 3]) {
        // SAFETY: four words that stay mapped as long as this lives.
        let [n, x, y, z] = [0, 1, 2, 3].map(|i| unsafe { std::sync::atomic::AtomicU32::from_ptr((self.left_at as *mut u32).add(i)) }.load(Relaxed));
        (n, [x, y, z])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_gather_tiles_can_pair() {
        // Use the embedded gather as an 8x8 fixture. Change only NumThreadsY
        // in a copy to model the original 8x4 program in the pack.
        let native = include_bytes!("../../shaders/native_overrides/2dc364df5d3278b8.compute.dxil");
        let mut original = native.to_vec();
        let psv = original.windows(4).position(|s| s == b"PSV0").unwrap();
        original[psv + 52..psv + 56].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(group(native), Some([8, 8, 1]));
        assert_eq!(group(&original), Some([8, 4, 1]));

        for hash in [0x2dc3_64df_5d32_78b8, 0x940c_2635_dc13_12f4] {
            assert!(may_pair(Some(hash)));
            assert!(BY_32.binary_search(&hash).is_ok());
            assert_eq!(needed(hash, Some([3840, 2160])), 4);
            assert_eq!(needed(hash, None), MANY);
            assert!(!paired(Some(hash), &original));
        }
        assert_eq!(paired(Some(0x940c_2635_dc13_12f4), native), paired(Some(0x2dc3_64df_5d32_78b8), native));
        let classified = 0x8bbc_bda6_008e_aa37;
        assert!(!may_pair(Some(classified)));
        assert!(!paired(Some(classified), native));
        assert_eq!(needed(classified, None), 1);
    }

    #[test]
    fn paired_parts_cover_both_gather_layouts_once() {
        for per_tile in [4u32, 8] {
            for tiles in [0, 1, 2 * PART / per_tile, 2 * PART / per_tile + 1, 240 * 135, 320 * 135] {
                let groups = tiles * per_tile;
                let hosts = groups.div_ceil(2);
                let mut next = 0;
                for part in 0..groups.div_ceil(PART).div_ceil(2) {
                    let base = (part * PART) | PAIRED;
                    for x in 0..(hosts - part * PART).min(PART) {
                        for wave in 0..2 {
                            let group = ((x + (base & !PAIRED)) << (base >> 31)) + wave;
                            assert_eq!(group, next);
                            assert!(group / per_tile < tiles);
                            next += 1;
                        }
                    }
                }
                assert_eq!(next, groups);
            }
        }
    }

    #[test]
    fn a_row_of_groups_is_cut_without_a_gap_or_a_second_time() {
        assert_eq!(row(0).count(), 0);
        for count in [1, 2, PART - 1, PART, PART + 1, 2 * PART - 1, 2 * PART, 2 * PART + 1, 100_000, 1 << 22, u32::MAX - 1, u32::MAX] {
            let mut next = 0u64;
            for (first, groups) in row(count) {
                assert_eq!(u64::from(first), next, "{count}");
                assert!((1..=PART).contains(&groups));
                // (What Direct3D allows a mesh dispatch in all.)
                assert!(groups <= 1 << 22);
                next += u64::from(groups);
            }
            assert_eq!(next, u64::from(count));
            assert_eq!(row(count).count() as u32, count.div_ceil(PART));
        }
    }

    /// What `parts.hlsl` writes, for a row it can serve from the table: how many of the table's commands, and the one of its own.
    fn commands(x: u32, pairs: bool) -> (u32, Option<[u32; 2]>) {
        let p = u32::from(pairs);
        let x = (x >> p) + (x & p);
        let (whole, rest) = (x / PART, x % PART);
        (whole, (rest != 0).then_some([whole * PART | p << 31, rest]))
    }

    /// Every count there is, by the numbers alone: no group is missing, none runs twice, and no command is more than Direct3D takes.
    #[test]
    fn the_cards_rows_are_run_whole() {
        for pairs in [false, true] {
            let all = table(pairs).collect::<Vec<_>>();
            let mark = if pairs { PAIRED } else { 0 };
            for (i, row) in all.iter().enumerate() {
                assert_eq!(*row, [i as u32 * PART | mark, PART, 1, 1]);
                assert_eq!(row[0] & !mark, i as u32 * PART, "the mark is no part of the number");
            }
            let edges = [
                0, 1, 65_534, 65_535, 65_536, 131_070, 131_071, 393_210, 393_211, 458_745, 458_746, 1_048_575, 1_048_576, 1_048_577, 2_097_152, 1 << 31, u32::MAX - 1, u32::MAX,
            ];
            for x in edges {
                let wanted = u64::from(x).div_ceil(if pairs { 2 } else { 1 });
                let (whole, last) = commands(x, pairs);
                assert!(whole as usize <= all.len(), "{x}: the table ends at {}", all.len());
                let mut next = 0u64;
                let own = last.map(|[first, n]| [first, n, 1, 1]);
                for &[first, n, y, z] in all[..whole as usize].iter().chain(&own) {
                    assert_eq!(u64::from(first & !mark), next, "{x}: a gap, or groups that run twice");
                    assert!((1..=D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION).contains(&n) && (y, z) == (1, 1));
                    next += u64::from(n);
                }
                assert_eq!(next, wanted, "{x} groups");
            }
        }
        assert_eq!(table(false).count() as u32, WHOLE);
    }

    #[test]
    fn groups_beyond_a_dimension_are_counted() {
        assert_eq!(beyond([0, 1, 1], 1), 0);
        assert_eq!(beyond([PART, PART, 1], 1), 0);
        assert_eq!(beyond([PART + 1, 2, 3], 1), 6);
        assert_eq!(beyond([PART + 1, 2, 3], 2), 0);
        assert_eq!(beyond([3 * PART, 1, 1], 2), u64::from(PART));
        assert_eq!(beyond([1, PART + 2, 4], 1), 8);
        // Partial tiles at the picture's edge are whole groups: 1600x900 in tiles of 16.
        assert_eq!(beyond([1600u32.div_ceil(16), 900u32.div_ceil(16), 1], 1), 0);
        assert!(beyond([u32::MAX; 3], 1) > 0);
    }

    #[test]
    fn a_list_gets_the_parts_its_picture_fills() {
        for all in [BY_32, BY_64, BY_128, BY_CONTENT] {
            assert!(all.is_sorted());
        }
        assert_eq!([BY_32, BY_64, BY_128].map(<[_]>::len).iter().sum::<usize>(), 52);
        // The reflections' rays, a list of tiles, shadows at half the rate; one that goes by what is in the picture; particles.
        let parts = |size| [0x6d7f_e774_5ab9_c6d8, 0x03e3_e267_83a5_799b, 0xffd9_788b_a9fe_c033, 0x559d_9f01_84e1_5fe3, 0x6608_1415_3af4_3185].map(|h| needed(h, size));
        assert_eq!(parts(Some([1920, 1080])), [1, 1, 1, MANY, 1]);
        assert_eq!(parts(Some([2560, 1440])), [2, 1, 1, MANY, 1]);
        assert_eq!(parts(Some([3840, 2160])), [4, 2, 1, MANY, 1]);
        assert_eq!(parts(Some([5120, 2160])), [6, 3, 2, MANY, 1]);
        assert_eq!(parts(None), [MANY, MANY, MANY, MANY, 1]);
    }
}
