use std::process::Command;
fn main() {
    println!("cargo:rerun-if-changed=macos/ModelBridge.mm");
    let dir = std::env::var("OUT_DIR").unwrap();
    let obj = format!("{dir}/ModelBridge.o");
    assert!(Command::new("xcrun")
        .args([
            "clang++",
            "-O3",
            "-std=c++17",
            "-fobjc-arc",
            "-mmacosx-version-min=15.0",
            "-c",
            "macos/ModelBridge.mm",
            "-o",
            &obj
        ])
        .status()
        .unwrap()
        .success());
    assert!(Command::new("xcrun")
        .args(["ar", "rcs", &format!("{dir}/libxqbridge.a"), &obj])
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-search=native={dir}");
    for name in [
        "static=xqbridge",
        "framework=Foundation",
        "framework=CoreML",
        "framework=Accelerate",
        "c++",
        "objc",
    ] {
        println!("cargo:rustc-link-lib={name}");
    }
}
