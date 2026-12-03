//! Compresses `data/catalog.json` into the build directory: about 6 MB of JSON become less
//! than 1 MB in the binary (it also runs on a Raspberry Pi Zero).

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let catalog = manifest.join("catalog.json");
    println!("cargo::rerun-if-changed={}", catalog.display());
    let json = std::fs::read(&catalog)
        .map_err(|e| format!("reading {}: {e} (see data/README.md)", catalog.display()))?;
    let deflated = miniz_oxide::deflate::compress_to_vec(&json, 10);
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("catalog.json.deflate");
    std::fs::write(out, deflated)?;
    Ok(())
}
