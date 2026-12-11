use std::{env,path::PathBuf};

fn main(){
    println!("cargo:rerun-if-env-changed=MINIAUDIO_DIR");
    println!("cargo:rerun-if-changed=native/device.c");
    let source=PathBuf::from(env::var_os("MINIAUDIO_DIR").expect("Prepare miniaudio with packaging/rust/prepare-miniaudio.sh and set MINIAUDIO_DIR"));
    let header=source.join("miniaudio.h");
    assert!(header.is_file(),"MINIAUDIO_DIR must contain the pinned miniaudio header");
    println!("cargo:rerun-if-changed={}",header.display());
    let target=env::var("CARGO_CFG_TARGET_OS").expect("target OS");
    let mut build=cc::Build::new();
    build.file("native/device.c").include(&source).warnings(false).opt_level_str("s");
    for feature in ["MA_NO_DECODING","MA_NO_ENCODING","MA_NO_RESOURCE_MANAGER",
        "MA_NO_NODE_GRAPH","MA_NO_ENGINE","MA_NO_GENERATION","MA_ENABLE_ONLY_SPECIFIC_BACKENDS"]{
        build.define(feature,None);
    }
    match target.as_str(){
        "windows"=>{build.define("MA_ENABLE_WASAPI",None);},
        "linux"=>{build.define("MA_ENABLE_PULSEAUDIO",None).define("MA_ENABLE_ALSA",None);},
        _=>panic!("Only Windows/Linux device backends are supported"),
    }
    if env::var_os("CARGO_FEATURE_NULL_PROBE").is_some(){
        build.define("MA_ENABLE_NULL",None).define("R2M_ENABLE_NULL_PROBE",None);
    }
    build.compile("respect2mania_miniaudio");
    if target=="linux"{
        for lib in ["pthread","dl","m"]{println!("cargo:rustc-link-lib={lib}");}
    }else{
        for lib in ["ole32","uuid","winmm"]{println!("cargo:rustc-link-lib={lib}");}
    }
}
