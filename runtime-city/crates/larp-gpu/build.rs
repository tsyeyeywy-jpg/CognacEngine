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
        let bytes = match name.as_str() {
            "src/pipeline/make.rs" => as_before(&name, bytes, &WAITS),
            "src/pipeline/forms.rs" => as_before(&name, bytes, &KEPT_FORMS),
            _ => bytes,
        };
        for (i, lane) in lanes.iter_mut().enumerate() {
            for &b in name.as_bytes().iter().chain([0xffu8, i as u8].iter()).chain(&bytes) {
                *lane = (*lane ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(i as u32);
            }
        }
    }
    let code: String = lanes.iter().map(|l| format!("{l:016x}")).collect();
    println!("cargo:rustc-env=COGNAC_PIPELINE_CODE={code}");
}

/// Lines of a file as they are and as they count for the code's name.
type Lines = [(&'static str, &'static str)];

/// How long a draw waits for its pipeline in play makes no pipeline different, and a new code has every pipeline of the
/// player's cache asked for anew. These lines of `make.rs` count as they stood in 1.4.2.8.
const WAITS: [(&str, &str); 3] = [
    (
        "/// (1.4.2.9: 50 ms in place of 120, 60 a frame in place of 160: a city run of 25 December 2026 stood the whole 120 ms four\n\
         /// times in eight minutes, each a freeze seen, and drew without the pipeline after all.)\n\
         const IN_PLAY_FIRST: Duration = Duration::from_millis(50);\n",
        "const IN_PLAY_FIRST: Duration = Duration::from_millis(120);\n",
    ),
    (
        "const IN_PLAY_FRAME: Duration = Duration::from_millis(60);\n",
        "const IN_PLAY_FRAME: Duration = Duration::from_millis(160);\n",
    ),
    ("assert!(IN_PLAY_FIRST >= Duration::from_millis(45));\n", "assert!(IN_PLAY_FIRST >= Duration::from_millis(80));\n"),
];

/// Nor does the switch that has the forms of earlier runs used and no new ones tried (1.4.3.0). These lines of
/// `forms.rs` count as they stood in 1.4.2.9.
const KEPT_FORMS: [(&str, &str); 4] = [
    ("//!\n//! `COGNAC_AUTO_FORMS=kept` runs what earlier runs chose and tries nothing new.\n", ""),
    ("    None,\n    Kept,\n", "    None,\n"),
    ("        Ok(v) if v.trim().eq_ignore_ascii_case(\"kept\") => Asked::Kept,\n", ""),
    ("        None if asked == Asked::Kept || asked == Asked::Heavy", "        None if asked == Asked::Heavy"),
];

/// `bytes` with `lines` as they were; a line that is not there is an error of the build, not a new code.
fn as_before(file: &str, bytes: Vec<u8>, lines: &Lines) -> Vec<u8> {
    let mut text = String::from_utf8(bytes).expect("a source is UTF-8");
    for (now, then) in lines {
        assert!(text.matches(now).count() == 1, "{file}: a line build.rs counts as it stood before has changed: {now}");
        text = text.replace(now, then);
    }
    text.into_bytes()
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
