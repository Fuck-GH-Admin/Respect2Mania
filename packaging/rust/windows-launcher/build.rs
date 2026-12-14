use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-env-changed=R2M_WINDOWS_PAYLOAD");
    println!("cargo:rerun-if-env-changed=R2M_WINDOWS_PAYLOAD_HASH");
    println!("cargo:rerun-if-changed=launcher.rc");
    println!("cargo:rerun-if-changed=launcher.manifest");
    if env::var("TARGET").as_deref() != Ok("x86_64-pc-windows-gnu") {
        return;
    }
    if let Ok(payload) = env::var("R2M_WINDOWS_PAYLOAD") {
        println!("cargo:rerun-if-changed={payload}");
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("launcher.res.o");
    let success = Command::new("x86_64-w64-mingw32-windres")
        .args([
            "launcher.rc",
            "--input-format=rc",
            "--output-format=coff",
            "-o",
        ])
        .arg(&output)
        .status()
        .expect("compile the Windows launcher manifest");
    assert!(success.success(), "Windows manifest compilation failed");
    println!("cargo:rustc-link-arg={}", output.display());
}
