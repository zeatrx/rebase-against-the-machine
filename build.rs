use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    if env::var_os("CARGO_FEATURE_DESKTOP").is_none() {
        return;
    }

    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("icons.gresource");
    let status = Command::new("glib-compile-resources")
        .args(["--sourcedir", "assets", "--target"])
        .arg(output)
        .arg("assets/icons.gresource.xml")
        .status()
        .expect("Building the desktop app requires glib-compile-resources");
    assert!(status.success(), "Failed to compile the desktop icon");
}
