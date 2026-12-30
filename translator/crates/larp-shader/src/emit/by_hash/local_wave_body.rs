// The entries of `by_hash::LOCAL_WAVE_BODY` (vodka #1850): data only, read by
// the code there; not part of the translator's identity (`crate::sources`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
&[
    // CS_GenerateShadowMasks_HairOnly / CS_GenerateShadowMasks / CS_GenerateShadowMasks_Raytraced
    // (8 x 8 threads, one 64-lane console wave per tile; `Rule::WaveWide` in `whole.rs`).
    // Keeps the shadow-sampling body wave-local on Wave32 (zero body barriers, avoids
    // ptxas register spilling: ~65.9 ms -> ~1.1 ms in close-up hair scenes) while
    // preserving exact 64-lane `WaveWide` for the epilogue reductions and atomics.
    (0x0a5ecfee6b79e13b, 0x10b0, 0x7048), // CS_GenerateShadowMasks_HairOnly
    (0xbc76_c37f_9fa3_672b, 0x1080, 0x7018), // CS_GenerateShadowMasks
    (0x12b0_005a_30bc_18a9, 0x1250, 0x6fb8), // CS_GenerateShadowMasks_Raytraced
]
