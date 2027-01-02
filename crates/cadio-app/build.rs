use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::DeflateEncoder;

fn main() {
    let src = PathBuf::from("assets/plugins/finned_heatsink.wasm");
    println!("cargo:rerun-if-changed={}", src.display());

    let raw = fs::read(&src).unwrap_or_else(|err| {
        panic!(
            "failed to read bundled Wasm plugin {}: {err}",
            src.display()
        )
    });

    let mut encoder = DeflateEncoder::new(Vec::with_capacity(raw.len() / 3), Compression::best());
    if let Err(err) = encoder.write_all(&raw) {
        panic!("compress bundled finned_heatsink.wasm: {err}");
    }
    let compressed = match encoder.finish() {
        Ok(bytes) => bytes,
        Err(err) => panic!("finish bundled finned_heatsink.wasm compression: {err}"),
    };

    let Some(out_dir_os) = env::var_os("OUT_DIR") else {
        panic!("OUT_DIR must be set by Cargo");
    };
    let out_dir = PathBuf::from(out_dir_os);
    let out_path = out_dir.join("finned_heatsink.wasm.deflate");
    if let Err(err) = fs::write(&out_path, &compressed) {
        panic!("failed to write {}: {err}", out_path.display());
    }
}
