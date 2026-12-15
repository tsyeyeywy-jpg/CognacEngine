//! Issue #2806: the shadow-mask atlas of the ray-traced local shadows' constant-cost path is
//! written and read as `round(63 sqrt(v)) << 2 | min(class, 3)` by every program of it, so that
//! the tiled lighting's byte / 255 reads the visibility (`emit/by_hash/code.rs` says why the
//! console's `min(class, 3) << 6 | value` shows as square blocks). One program left with the
//! other layout is worse than none changed, so these look at all of them: the two translated
//! writers' rules, and the replacement shaders, where nothing else may decode the atlas either.
//!
//! Here, not in `src/emit/by_hash.rs`: that file is among the translator's sources
//! (`larp_shader::sources`), and a test added to it would change the key of every kept
//! translation. The data files are not.
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! crates/larp-shader/tests/shadow_atlas.rs.

use std::path::Path;

/// An entry of `code.rs` (`by_hash::Code`, which is the crate's own).
struct Code {
    len: usize,
    fnv: u64,
    from: usize,
    to: usize,
    words: &'static [u32],
    every_host: bool,
}

const DEFRAG_SCAN: &[u32] = include!("../src/emit/by_hash/defrag_scan.rs");
const CODE: &[Code] = include!("../src/emit/by_hash/code.rs");

/// The names the entries of `WHOLE` give their rule by (`by_hash::Rule`).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    WaveWide,
    LanePairs,
    ConsoleBranches,
    WaveWideMade,
    LocalWaves,
}

const WHOLE: &[(u64, Rule)] = include!("../src/emit/by_hash/whole.rs");
const IDLE_LDS_READS: &[u64] = include!("../src/emit/by_hash/idle_lds_reads.rs");

/// The rules of the program of `len` bytes of code with this key, in the table's order: the
/// stretch each replaces and its words in SP3 syntax.
fn rules(len: usize, fnv: u64) -> Vec<(usize, usize, Vec<String>)> {
    CODE.iter()
        .filter(|r| (r.len, r.fnv) == (len, fnv))
        .map(|r| {
            // The replacements of the path take the layout on every host.
            assert!(r.every_host, "{fnv:016x} at {:#x}", r.from);
            // No word of the title's left at the end of the stretch, none past it.
            assert_eq!(r.words.len() * 4, r.to - r.from, "{fnv:016x}");
            let mut bytes: Vec<u8> = r.words.iter().flat_map(|w| w.to_le_bytes()).collect();
            bytes.extend(0xBF81_0000u32.to_le_bytes()); // s_endpgm, so the decoder ends there
            let insts = larp_shader::gfx10::decode(&bytes).unwrap();
            let text = insts[..insts.len() - 1].iter().map(|i| i.text(false));
            (r.from, r.to, text.collect())
        })
        .collect()
}

fn stretch(from: usize, to: usize, text: &[&str]) -> (usize, usize, Vec<String>) {
    (from, to, text.iter().map(|t| t.to_string()).collect())
}

#[test]
fn translated_writers_keep_the_visibility_in_the_high_bits() {
    // eb9a057a81d18c42 (ScreenSpaceOnlyFullRes) shifts the value it stores with class 0, with
    // the EXEC save it drops read from the one it keeps.
    assert_eq!(
        rules(29632, 0x40c3_10aa_bce1_82f4),
        [
            stretch(
                0x60d8,
                0x60f0,
                &[
                    "s_mov_b64 s[36:37], exec",
                    "v_fma_f32 v5, lit(0x427c0000), v5, 0.5",
                    "v_cvt_u32_f32 v5, v5",
                    "v_lshlrev_b32 v5, 2, v5",
                ],
            ),
            stretch(0x6318, 0x631c, &["s_mov_b64 exec, s[36:37]"]),
        ]
    );
    // e6ac855a4cddb16d (ScreenSpaceOnlyCheckerboard) shifts the value it stores with class 0,
    // in the room two `s_and_b32` merged into one leave, and puts the value above the class in
    // the one it encodes.
    assert_eq!(
        rules(32896, 0x342a_9848_c7dc_1377),
        [
            stretch(
                0x6cd4,
                0x6cf0,
                &[
                    "s_and_b32 s39, s80, exec_lo",
                    "s_mov_b32 s36, exec_lo",
                    "v_fma_f32 v9, lit(0x427c0000), v9, 0.5",
                    "v_cvt_u32_f32 v5, v9",
                    "v_lshlrev_b32 v5, 2, v5",
                ],
            ),
            stretch(0x6f94, 0x6f9c, &["v_lshl_or_b32 v6, v6, 2, v7"]),
        ]
    );
}

/// The replaced programs of the path: how often each stores into the atlas (an encoded
/// visibility) and how often it reads from it.
const REPLACED: [(&str, usize, usize, &str); 7] = [
    ("002e93a6cc2aa355", 2, 2, "CS_TraceShadowRays_Half"),
    ("07c93bfb77fecebb", 1, 1, "CS_TraceShadowRays_Full"),
    ("0e64f14fae060d04", 4, 4, "CS_TraceShadowRays_Quarter"),
    ("96ccb14ef981fd85", 4, 8, "CS_TraceShadowRays_Eighth"),
    ("b1eb5db361c10621", 2, 9, "CS_DenoiseShadowMaskPoissonDisc"),
    (
        "c07823591d4c66c0",
        2,
        9,
        "CS_DenoiseShadowMaskPoissonDiscPacked",
    ),
    ("dbdbf36298727135", 2, 2, "CS_TraceShadowRays_FullAdaptive"),
];

/// 1 / 63 as the decompiler writes it: what every read of the atlas is multiplied by.
const ONE_63RD: &str = "0.01587301678955554962158203125f * _";

#[test]
fn replacements_keep_the_visibility_in_the_high_bits() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let mut seen = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        if !name.ends_with(".hlsl") && !name.ends_with(".hlsli") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let code: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with("//"))
            .collect();

        // The stores: `round(63 sqrt(v))` above the class.
        let stores: Vec<&&str> = code.iter().filter(|l| l.contains("mad(63.0f")).collect();
        for line in &stores {
            assert!(
                line.contains("<< 2u) |") && !line.contains("<< 6u"),
                "{name}: {line}"
            );
        }

        // The reads: each value divided by 63 comes from the byte's high six bits, and the
        // class beside it from the low two bits of the same byte.
        let mut reads = 0;
        for line in code.iter().filter(|l| l.contains(ONE_63RD)) {
            let value = line.split(ONE_63RD).nth(1).unwrap().trim_end_matches(';');
            let take = format!("float _{value} = float((");
            let made = code.iter().find(|l| l.starts_with(&take));
            let made = made.unwrap_or_else(|| panic!("{name}: no {take}"));
            let byte = made
                .strip_prefix(&take)
                .and_then(|l| l.strip_suffix(" >> 2u) & 255u);"))
                .unwrap_or_else(|| panic!("{name}: {made}"));
            let class = [
                format!("= {byte} & 3u;"),
                format!("= asuint(float(({byte} & 3u) & 255u));"),
            ];
            let classes = code.iter().filter(|l| class.iter().any(|c| l.ends_with(c)));
            assert_eq!(classes.count(), 1, "{name}: the class of {byte}");
            reads += 1;
        }
        // The console's class.
        for line in &code {
            assert!(!line.contains(">> 6u) & 3u"), "{name}: {line}");
        }

        if !stores.is_empty() || reads != 0 {
            let hash = name.split('.').next().unwrap().to_string();
            seen.push((hash, stores.len(), reads));
        }
    }
    seen.sort();
    let expected: Vec<_> = REPLACED
        .iter()
        .map(|&(hash, stores, reads, _)| (hash.to_string(), stores, reads))
        .collect();
    assert_eq!(seen, expected);
}

/// The path's two programs whose rule is their form, on a host of 32-lane waves.
#[test]
fn the_path_s_wave_wide_programs_keep_the_console_s_wave() {
    let rule = |hash: u64| WHOLE.iter().find(|e| e.0 == hash).map(|e| e.1);
    // CS_RTConstantCostShadowsTileClassificationNormalCones
    assert_eq!(rule(0x2620_6188_6907_2a85), Some(Rule::LanePairs));
    // CS_TraceShadowRays_ScreenSpaceOnlyFullRes; its read of LDS[0] at 0x6324 has the lanes
    // outside EXEC go to whatever their v1 holds.
    assert_eq!(rule(0xeb9a_057a_81d1_8c42), Some(Rule::WaveWide));
    assert!(IDLE_LDS_READS.contains(&0xeb9a_057a_81d1_8c42));
}
