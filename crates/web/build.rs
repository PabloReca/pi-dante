//! The UI is built separately. Without it, the API still works and a notice is shown.

use std::{fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=ui/dist");
    let dist = Path::new("ui/dist");
    if !dist.join("index.html").exists() {
        fs::create_dir_all(dist).unwrap();
        fs::write(
            dist.join("index.html"),
            "<!doctype html><title>pi-dante</title><p>UI not built. See crates/web/ui.</p>",
        )
        .unwrap();
    }
}
