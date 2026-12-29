use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=native/scene.h");
    println!("cargo:rerun-if-changed=native/sound.h");
    println!("cargo:rerun-if-changed=native/dialogs.h");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let out = env::var("OUT_DIR").unwrap();
    // Objects of files that are gone would stay in an old one.
    let _ = std::fs::remove_file(format!("{out}/libnative.a"));
    let mut ar = Command::new("ar");
    ar.args(["rcs", &format!("{out}/libnative.a")]);
    for source in [
        "scene.m",
        "dialogs.m",
        "sound.m",
        "network.c",
        "keys.c",
        "thread.c",
    ] {
        println!("cargo:rerun-if-changed=native/{source}");
        let object = format!("{out}/{source}.o");
        let mut clang = Command::new("xcrun");
        clang.arg("clang");
        if source.ends_with(".m") {
            clang.arg("-fobjc-arc");
        }
        assert!(clang
            .args([
                "-Wall",
                "-O2",
                "-c",
                &format!("native/{source}"),
                "-o",
                &object
            ])
            .status()
            .unwrap()
            .success());
        ar.arg(object);
    }
    assert!(ar.status().unwrap().success());
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rustc-link-lib=static=native");
    for framework in [
        "Cocoa",
        "AVFoundation",
        "Metal",
        "MetalKit",
        "QuartzCore",
        "CoreGraphics",
        "CoreFoundation",
        "Security",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    println!("cargo:rustc-link-lib=objc");
}
