//! Builds libdeflate's decompression (Eric Biggers, MIT: `COPYING` beside its
//! sources) from `third-party/libdeflate-1.27`: the DEFLATE and zlib
//! decompressors, Adler-32 and the look at what the processor has (the fast
//! ways are chosen at run time, so one program suits every processor). No
//! compression, no gzip, no CRC-32. Adapted from VODKA v0.7.4
//! (skuza-oss/vodka, GPL-3.0-or-later), `crates/larp-deflate/build.rs`.

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third-party/libdeflate-1.27");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", root.display());
    let lib = root.join("lib");
    let files = [
        "utils.c",
        "x86/cpu_features.c",
        "arm/cpu_features.c",
        "deflate_decompress.c",
        "zlib_decompress.c",
        "adler32.c",
    ];
    cc::Build::new()
        .include(&root)
        // (`stdatomic.h` needs C11: `/std:c11` with Microsoft's compiler.)
        .std("c11")
        .files(files.map(|file| lib.join(file)))
        .warnings(false)
        // Also in a debug build: it is what the tests measure and time.
        .opt_level(2)
        .compile("larp_deflate");
}
