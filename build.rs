// SPDX-License-Identifier: GPL-3.0-only
//! Bundles the CSS and icons into the binary, and builds the small libcamera bridge (cpp/).
//! For the phone (aarch64) it is built against libcamera's headers in CAMERACTRL_LIBCAMERA
//! (default ~/.cache/cameractrl-linux/overlay, see scripts/make-sysroot.sh); elsewhere without
//! libcamera a stub with no cameras is built, for quick compile checks.

fn main() {
    glib_build_tools::compile_resources(&["data"], "data/resources.gresource.xml", "cameractrl.gresource");
    println!("cargo:rerun-if-changed=cpp");
    println!("cargo:rerun-if-env-changed=CAMERACTRL_LIBCAMERA");
    // The frame size rule, as a symbol for the unit tests (the bridge uses it from its header).
    cc::Build::new().file("cpp/ccam_bounds.c").include("cpp").compile("ccambounds");
    let target = std::env::var("TARGET").unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    let overlay = std::env::var("CAMERACTRL_LIBCAMERA").unwrap_or_else(|_| format!("{home}/.cache/cameractrl-linux/overlay"));
    let inc = format!("{overlay}/usr/include/libcamera");
    if target.starts_with("aarch64") && std::path::Path::new(&inc).exists() {
        cc::Build::new().cpp(true).file("cpp/ccam.cpp").include("cpp").include(&inc).std("c++20").flag("-fno-exceptions").warnings(false).compile("ccam");
        println!("cargo:rustc-link-search=native={overlay}/usr/lib");
        println!("cargo:rustc-link-lib=dylib=camera");
        println!("cargo:rustc-link-lib=dylib=camera-base");
        println!("cargo:rustc-link-lib=dylib=stdc++");
    } else {
        cc::Build::new().file("cpp/ccam_stub.c").include("cpp").compile("ccam");
    }
}
