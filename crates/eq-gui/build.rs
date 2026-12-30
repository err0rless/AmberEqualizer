//! Embeds the plugin library, whose path is given by `RUST_EQ_BRIDGE`, and what Windows
//! shows of the program file.

use std::path::PathBuf;
use std::{env, fs};

#[allow(dead_code)]
#[path = "src/logo.rs"]
mod logo;
#[path = "build/resources.rs"]
mod resources;

/// From the title bar to the largest view of the Explorer, at all usual scales.
const ICON_SIZES: [u16; 9] = [16, 20, 24, 32, 40, 48, 64, 96, 256];

fn main() {
    println!("cargo::rerun-if-env-changed=RUST_EQ_BRIDGE");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=build");
    println!("cargo::rerun-if-changed=src/logo.rs");
    println!("cargo::rerun-if-changed=assets/logo");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));
    let library = match env::var("RUST_EQ_BRIDGE") {
        Ok(path) => {
            println!("cargo::rerun-if-changed={path}");
            fs::read(&path).expect("RUST_EQ_BRIDGE must be readable")
        }
        // The app then runs without the features that need the plugin.
        Err(_) => Vec::new(),
    };
    fs::write(out.join("eq_bridge.dll"), library).expect("OUT_DIR is writable");

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let part = |name| env::var(name).ok()?.parse().ok();
        let version = ["MAJOR", "MINOR", "PATCH"]
            .map(|name| part(format!("CARGO_PKG_VERSION_{name}")).expect("set by cargo"));
        let icons = logo::Logo::ALL.map(|logo| move |size: u16| logo.paint(size.into()));
        let file = out.join("amber-eq.res");
        let data = resources::compile(logo::NAME, "amber-eq.exe", version, &ICON_SIZES, &icons);
        fs::write(&file, data).expect("OUT_DIR is writable");
        println!("cargo::rustc-link-arg-bins={}", file.display());
    }
}
