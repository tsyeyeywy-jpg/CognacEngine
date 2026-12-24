// The entries of `by_hash::HALF`: data only, read by the code there (which says what
// an entry means); not part of the translator's identity (`crate::sources`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
&[
    // CS_IrradianceCache_Shade and _ShadeSecondary. The wave ORs its lanes' light masks and walks
    // the bits: at each light a lane tests its own bit before it adds anything. The walks over
    // probe volumes and over descriptors take the wave's lowest index still asked for: a volume a
    // lane does not lie in weighs nothing for it, and a descriptor another lane asked for is
    // sampled for that lane alone.
    0xa53a_7977_fe76_2268,
    0xbe14_e72d_8636_2031,
]
