use std::hash::{Hash, Hasher};

fn main() {
    // `embed-server` (portable single-file build): embed the sidecar
    // binary for this target into the app executable.
    if std::env::var_os("CARGO_FEATURE_EMBED_SERVER").is_some() {
        let target = std::env::var("TARGET").unwrap();
        let ext = if target.contains("windows") { ".exe" } else { "" };
        let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        let path = dir.join("binaries").join(format!("silverbullet-{target}{ext}"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| {
            panic!("embed-server: cannot read {} ({e}); run scripts/prepare-sidecar.sh first", path.display())
        });
        // Content hash, so a new server version unpacks to a new file.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        println!("cargo:rustc-env=SB_EMBED_SERVER_PATH={}", path.display());
        println!("cargo:rustc-env=SB_EMBED_SERVER_HASH={:016x}", h.finish());
        println!("cargo:rerun-if-changed={}", path.display());
    }
    tauri_build::build()
}
