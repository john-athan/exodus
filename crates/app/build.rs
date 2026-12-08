//! Windows only: puts the manifest (per-monitor DPI, common controls 6, UTF-8, long paths) and
//! the icon into exodus.exe. No crate: it runs the resource compiler the toolchain brings,
//! `windres` for the gnu target and `rc.exe` for msvc. If there is none, the exe still builds,
//! without the resources, and says so.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=windows");
    println!("cargo:rerun-if-changed=build.rs");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("windows");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = dir.join("exodus.rc");
    let done = if target.ends_with("gnu") {
        gnu(&target, &dir, &rc, &out)
    } else {
        msvc(&dir, &rc, &out)
    };
    if !done {
        println!("cargo:warning=no resource compiler found: exodus.exe has no manifest or icon");
    }
}

fn gnu(target: &str, dir: &Path, rc: &Path, out: &Path) -> bool {
    let arch = target.split('-').next().unwrap_or("x86_64");
    let obj = out.join("exodus-res.o");
    for tool in [format!("{arch}-w64-mingw32-windres"), "windres".to_string()] {
        let ok = Command::new(&tool)
            .arg("--include-dir")
            .arg(dir)
            .arg("-i")
            .arg(rc)
            .arg("-o")
            .arg(&obj)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg-bins={}", obj.display());
            return true;
        }
    }
    false
}

fn msvc(dir: &Path, rc: &Path, out: &Path) -> bool {
    let res = out.join("exodus.res");
    for tool in rc_candidates() {
        let ok = Command::new(&tool)
            .arg("/nologo")
            .arg(format!("/I{}", dir.display()))
            .arg(format!("/fo{}", res.display()))
            .arg(rc)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg-bins={}", res.display());
            return true;
        }
    }
    false
}

/// `rc.exe` from the PATH, or from the newest Windows SDK.
fn rc_candidates() -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("rc.exe")];
    if let Some(pf) = std::env::var_os("ProgramFiles(x86)") {
        let bin = PathBuf::from(pf)
            .join("Windows Kits")
            .join("10")
            .join("bin");
        if let Ok(rd) = std::fs::read_dir(bin) {
            let mut vers: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
            vers.sort();
            vers.reverse();
            for p in vers {
                v.push(p.join("x64").join("rc.exe"));
            }
        }
    }
    v
}
