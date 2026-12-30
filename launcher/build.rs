use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=congac-launcher.rc");
    println!("cargo:rerun-if-changed=assets/congac.ico");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let res = out_dir.join("congac-launcher.res");
        let tool = env::var_os("RC").unwrap_or_else(|| "rc.exe".into());
        let ok = Command::new(tool)
            .args(["/nologo", "/fo"]).arg(&res).arg("congac-launcher.rc").status()
            .expect("Set RC to rc.exe from the Windows SDK");
        assert!(ok.success(), "failed to build Congac resources");
        println!("cargo:rustc-link-arg={}", res.display());
        return;
    }
    let res = out_dir.join("congac-launcher.res.o");
    let windres = if cfg!(windows) {
        "windres"
    } else {
        "x86_64-w64-mingw32-windres"
    };
    let status = Command::new(windres)
        .args(["congac-launcher.rc", "-O", "coff", "-o"])
        .arg(&res)
        .status();
    if let Ok(s) = status {
        if s.success() {
            println!("cargo:rustc-link-arg={}", res.display());
        }
    }
}
