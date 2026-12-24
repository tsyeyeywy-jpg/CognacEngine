//! Compiles D3D12 Memory Allocator and the layer's two C functions over it (`d3d12ma/`), for
//! `src/texheap.rs`. Only a Windows target has D3D12.

use std::path::{Path, PathBuf};

/// The files a translated program or a host pipeline's description follows from: the translator whole, and the
/// layer's files that describe pipelines. What of them only runs or tests pipelines is left out.
fn pipeline_code(out: &mut Vec<PathBuf>, dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for path in entries.flatten().map(|e| e.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if path.is_dir() {
            pipeline_code(out, &path);
        } else if name.ends_with(".rs") && !name.contains("test") && name != "lab.rs" {
            out.push(path);
        }
    }
}

/// `COGNAC_PIPELINE_CODE`: 256 bits over those files' names and bytes, for the warm manifest's identity
/// (`src/pipeline/manifest.rs`): a build that changes none of them starts on the pipelines verified before.
fn name_pipeline_code() {
    let mut files = Vec::new();
    for dir in ["../larp-shader/src", "src/pipeline"] {
        println!("cargo:rerun-if-changed={dir}");
        pipeline_code(&mut files, Path::new(dir));
    }
    files.extend(["src/pipeline.rs", "src/shader_cache.rs", "src/shader_replace.rs"].map(PathBuf::from));
    files.sort();
    let mut lanes = [0xcbf2_9ce4_8422_2325u64, 0x9e37_79b9_7f4a_7c15, 0xc2b2_ae3d_27d4_eb4f, 0x1656_67b1_9e37_79f9];
    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());
        // (line endings are the checkout's, not the code's)
        let bytes: Vec<u8> = std::fs::read(file).unwrap_or_default().into_iter().filter(|&b| b != b'\r').collect();
        let name = file.to_string_lossy().replace('\\', "/");
        for (i, lane) in lanes.iter_mut().enumerate() {
            for &b in name.as_bytes().iter().chain([0xffu8, i as u8].iter()).chain(&bytes) {
                *lane = (*lane ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(i as u32);
            }
        }
    }
    let code: String = lanes.iter().map(|l| format!("{l:016x}")).collect();
    println!("cargo:rustc-env=COGNAC_PIPELINE_CODE={code}");
}

fn main() {
    name_pipeline_code();
    println!("cargo:rerun-if-changed=d3d12ma");
    // The directory line covers files added or removed; these name the files
    // compiled below and the header both of them include, so an edit of one
    // reruns the build even where a directory timestamp would not.
    println!("cargo:rerun-if-changed=d3d12ma/D3D12MemAlloc.cpp");
    println!("cargo:rerun-if-changed=d3d12ma/D3D12MemAlloc.h");
    println!("cargo:rerun-if-changed=d3d12ma/shim.cpp");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp")
        .warnings(false)
        .compile("larp_d3d12ma");
}
