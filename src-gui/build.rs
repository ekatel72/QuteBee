// SPDX-License-Identifier: GPL-2.0-or-later
//
// Embeds `assets/qutebee.ico` into the Windows executable when targeting Windows.

fn main() {
    println!("cargo:rerun-if-changed=../assets/qutebee.ico");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("../assets/qutebee.ico");
    if !ico_path.is_file() {
        println!(
            "cargo:warning=Windows icon not found: {}",
            ico_path.display()
        );
        return;
    }

    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("qutebee_icon.rc");
    let ico_escaped = ico_path.to_string_lossy().replace('\\', "\\\\");
    let rc_body = format!("1 ICON \"{ico_escaped}\"\n");
    if std::fs::write(&rc_path, rc_body).is_err() {
        return;
    }

    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        let res_path = out_dir.join("qutebee_icon.res");
        let status = std::process::Command::new("rc.exe")
            .args(["/nologo", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status();
        if matches!(status, Ok(s) if s.success()) {
            println!("cargo:rustc-link-arg-bin=qutebee={}", res_path.display());
        } else {
            println!("cargo:warning=rc.exe unavailable; Windows executable icon skipped.");
        }
    } else {
        let obj_path = out_dir.join("qutebee_icon.o");
        let status = std::process::Command::new("windres")
            .arg(&rc_path)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&obj_path)
            .status();
        if matches!(status, Ok(s) if s.success()) {
            println!("cargo:rustc-link-arg-bin=qutebee={}", obj_path.display());
        } else {
            println!("cargo:warning=windres unavailable; Windows executable icon skipped.");
        }
    }
}
