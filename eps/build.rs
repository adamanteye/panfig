//! generate the font tables only when compiling the actual Typst plugin.
use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=fonts.py");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        return;
    }
    let result = Command::new("python3")
        .arg("fonts.py")
        .arg(env::var_os("OUT_DIR").unwrap())
        .status()
        .expect("failed to run the EPS font extractor");
    // stale glyph tables could compile successfully after an extraction error.
    assert!(result.success(), "failed to build EPS fonts, use nix develop");
}
