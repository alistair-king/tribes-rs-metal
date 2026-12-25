use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=native/loadout.h");
    println!("cargo:rerun-if-changed=native/voice.h");
    println!("cargo:rerun-if-changed=native/player.h");
    println!("cargo:rerun-if-changed=native/room.h");
    println!("cargo:rerun-if-changed=native/scene.h");
    println!("cargo:rerun-if-changed=native/sound.h");
    let out = env::var("OUT_DIR").unwrap();
    let mut ar = Command::new("ar");
    ar.args(["rcs", &format!("{out}/liblandscape.a")]);
    for source in ["view.m", "scene.m", "sound.m", "inflate.c", "texture.c"] {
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
    println!("cargo:rustc-link-lib=static=landscape");
    println!("cargo:rustc-link-lib=z");
    for framework in [
        "Cocoa",
        "AVFoundation",
        "Metal",
        "MetalKit",
        "QuartzCore",
        "CoreGraphics",
        "CoreFoundation",
        "ImageIO",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    println!("cargo:rustc-link-lib=objc");
}
