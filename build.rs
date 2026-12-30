use std::env;
use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(path) = env::var("RC_EXE") {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(path) = env::var("PATH") {
        for dir in env::split_paths(&path) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let mut roots = Vec::new();
    if let Ok(pf86) = env::var("ProgramFiles(x86)") {
        roots.push(PathBuf::from(pf86).join("Windows Kits").join("10").join("bin"));
    }
    if let Ok(pf) = env::var("ProgramFiles") {
        roots.push(PathBuf::from(pf).join("Windows Kits").join("10").join("bin"));
    }
    let mut candidates = Vec::new();
    for root in roots {
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let exe = entry.path().join("x64").join("rc.exe");
                if exe.is_file() {
                    candidates.push(exe);
                }
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon.png");
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("missing manifest dir"));
    let assets_dir = manifest_dir.join("assets");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("missing OUT_DIR"));
    let res_path = out_dir.join("app_icon.res");

    if let Some(rc) = find_rc() {
        let status = Command::new(&rc)
            .current_dir(&assets_dir)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_path)
            .arg(assets_dir.join("app.rc"))
            .status()
            .expect("failed to run rc.exe");
        assert!(status.success(), "rc.exe failed with status {status}");
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    } else if env::var("PROFILE").as_deref() == Ok("release") {
        panic!("rc.exe not found: cannot embed application icon into the executable");
    }

    slint_build::compile("ui/app.slint").expect("Slint UI compile failed");
}