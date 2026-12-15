//! The ray pre-passes of the screen-space reflections that come out stripped on a host of 32-lane
//! waves without a rule, their masks then in 4 x 4 stair steps (`emit/by_hash/whole.rs`). Here,
//! not in `src/emit/by_hash.rs`, for the reason `shadow_atlas.rs` gives.
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! crates/larp-shader/src/emit/widen_tests.rs.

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

#[test]
fn the_stripped_prepasses_keep_their_skips_and_exchange() {
    // CS_RayPrePass_Opaque_SSR, CS_RayPrePass_Alpha
    for hash in [0x7168_dd78_1ca7_efb9, 0xd2b1_69b8_2f67_ec5b] {
        // one entry: the first one of a program is the one that counts
        let rules: Vec<Rule> = WHOLE.iter().filter(|e| e.0 == hash).map(|e| e.1).collect();
        assert_eq!(rules, [Rule::WaveWide], "{hash:016x}");
        // their reads of LDS[0] behind a skip stay guarded in the new form too
        assert!(IDLE_LDS_READS.contains(&hash), "{hash:016x}");
    }
}
