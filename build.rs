use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/logo.ico");
    println!("cargo:rerun-if-changed=assets/FileD.exe.manifest");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("filed_res.rc");
    let res_obj = out_dir.join("filed_res.o");

    let ico_path = manifest_dir.join("assets/logo.ico");
    let man_path = manifest_dir.join("assets/FileD.exe.manifest");

    let mut rc = String::new();
    if ico_path.exists() {
        rc.push_str(&format!(
            "1 ICON \"{}\"\n",
            ico_path.display().to_string().replace('\\', "/")
        ));
    }
    rc.push_str(&format!(
        "1 24 \"{}\"\n",
        man_path.display().to_string().replace('\\', "/")
    ));
    std::fs::write(&rc_path, rc).expect("Impossible d'écrire filed_res.rc");

    let status = Command::new("x86_64-w64-mingw32-windres")
        .arg(&rc_path)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&res_obj)
        .status()
        .expect("x86_64-w64-mingw32-windres introuvable");

    println!("cargo:warning=filed_res généré : {}", res_obj.display());
    assert!(status.success(), "Échec de windres pour les ressources Windows");
    println!("cargo:rustc-link-arg-bin=FileD={}", res_obj.display());
}
