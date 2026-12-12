use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=FFMPEG_DIR");
    println!("cargo:rerun-if-changed=src/ffmpeg.c");
    let prefix = PathBuf::from(
        env::var_os("FFMPEG_DIR")
            .expect("Set FFMPEG_DIR to the install prefix of the pinned minimal FFmpeg libraries"),
    );
    cc::Build::new()
        .file("src/ffmpeg.c")
        .include(prefix.join("include"))
        .opt_level_str("s")
        .compile("respect2mania_video");
    println!(
        "cargo:rustc-link-search=native={}",
        prefix.join("lib").display()
    );
    for library in ["avformat", "avcodec", "swscale", "avutil"] {
        println!("cargo:rustc-link-lib=dylib={library}");
    }
}
