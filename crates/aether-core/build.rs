//! Links `zig/scan.zig` when the `zig-accel` feature is on and `zig` is installed. In every other case
//! the crate uses its own scanner, so nobody needs Zig to build it.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_ZIG_ACCEL").is_none() {
        return;
    }
    let zig =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default()).join("../../zig");
    println!("cargo::rerun-if-changed={}", zig.display());
    println!("cargo::rerun-if-env-changed=PATH");
    if env::var("HOST") != env::var("TARGET") {
        println!("cargo::warning=zig-accel is ignored when cross-compiling");
        return;
    }
    let installed = Command::new("zig")
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !installed || !zig.join("build.zig").exists() {
        println!("cargo::warning=zig not found, using the Rust scanner");
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    // The baseline processor keeps the binary usable on other machines.
    let status = Command::new("zig")
        .args(["build", "-Doptimize=ReleaseSafe", "-Dcpu=baseline"])
        .arg("--prefix")
        .arg(&out)
        .arg("--cache-dir")
        .arg(out.join("zig-cache"))
        .current_dir(&zig)
        .status();
    // Zig is there but the build failed: falling back quietly would hide a broken accelerator.
    assert!(
        status.is_ok_and(|s| s.success()),
        "zig build failed; Zig 0.14 is required, or build without the zig-accel feature"
    );
    println!(
        "cargo::rustc-link-search=native={}",
        out.join("lib").display()
    );
    println!("cargo::rustc-link-lib=static=aether_scan");
    println!("cargo::rustc-cfg=aether_zig");
}
