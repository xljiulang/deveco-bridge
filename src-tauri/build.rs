use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn main() {
    let icon_paths = ["icons/icon.ico", "icons/icon.png"];
    let mut icon_fingerprint = DefaultHasher::new();

    for path in icon_paths {
        println!("cargo:rerun-if-changed={path}");
        let bytes = std::fs::read(path)
            .unwrap_or_else(|error| panic!("failed to read application icon {path}: {error}"));
        bytes.hash(&mut icon_fingerprint);
    }
    println!(
        "cargo:rustc-env=DEVECO_BRIDGE_ICON_FINGERPRINT={:016x}",
        icon_fingerprint.finish()
    );

    tauri_build::build()
}
