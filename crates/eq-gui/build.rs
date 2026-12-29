//! Embeds the plugin library, whose path is given by `RUST_EQ_BRIDGE`.

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo::rerun-if-env-changed=RUST_EQ_BRIDGE");
    let target = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo")).join("eq_bridge.dll");
    let library = match env::var("RUST_EQ_BRIDGE") {
        Ok(path) => {
            println!("cargo::rerun-if-changed={path}");
            fs::read(&path).expect("RUST_EQ_BRIDGE must be readable")
        }
        // The app then runs without the features that need the plugin.
        Err(_) => Vec::new(),
    };
    fs::write(target, library).expect("OUT_DIR is writable");
}
