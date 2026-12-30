use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/logo.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("assets").join("logo.ico");
    if !ico_path.exists() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("app_icon.rc");
    let res_path = out_dir.join("app_icon.o");

    let ico_escaped = ico_path.to_string_lossy().replace('\\', "/");
    std::fs::write(&rc_path, format!("1 ICON \"{ico_escaped}\"\n")).expect("écriture .rc impossible");

    let target = env::var("TARGET").unwrap_or_default();
    let windres = if target.starts_with("x86_64-pc-windows-gnu") {
        "x86_64-w64-mingw32-windres"
    } else {
        "windres"
    };

    let status = Command::new(windres)
        .args(["-i"])
        .arg(&rc_path)
        .args(["-o"])
        .arg(&res_path)
        .status();

    if let Ok(st) = status {
        if st.success() {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
    }
}
