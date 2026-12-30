//! Compiles D3D12 Memory Allocator and the layer's two C functions over it (`d3d12ma/`), for
//! `src/texheap.rs`. Only a Windows target has D3D12.

fn main() {
    println!("cargo:rerun-if-changed=d3d12ma");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        // Avoid MSVC 17.10+ constexpr std::mutex ABI break (0xc0000005 in MSVCP140.dll!_Mtx_lock
        // on machines with Visual C++ Redistributable < 14.40).
        .define("_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR", None)
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp")
        .warnings(false);
    // The shim catches what its counts throw (`d3d12ma/shim.cpp`); without
    // `/EHsc` MSVC catches it but runs no destructor on the way, so a lock
    // taken by a guard stays taken. GCC and Clang unwind by default.
    // (LarpCity PR #5691.)
    if build.get_compiler().is_like_msvc() {
        build.flag("/EHsc");
    } else if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        // Link libstdc++ statically on MinGW GNU so congac.exe never requires external libstdc++-6.dll.
        let compiler = build.get_compiler();
        if let Ok(out) = compiler.to_command().arg("-print-file-name=libstdc++.a").output() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if let Some(dir) = std::path::Path::new(&path).parent() {
                if !dir.as_os_str().is_empty() && std::path::Path::new(&path).is_file() {
                    build.cpp_link_stdlib(None);
                    println!("cargo:rustc-link-search=native={}", dir.display());
                    println!("cargo:rustc-link-lib=static=stdc++");
                }
            }
        }
    }
    build.compile("larp_d3d12ma");
}
