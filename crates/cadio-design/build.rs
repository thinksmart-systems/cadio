//! A fingerprint of this crate's sources, so a cache of built bodies cannot outlive the code
//! that built them.
//!
//! A package version is bumped on purpose, and geometry code changes without one; a cache keyed
//! on the version alone would answer a question about this kernel with a body the previous one
//! built. The hash is of the crate's own sources, recomputed by cargo whenever one of them
//! changes.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn sources(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

fn main() {
    let mut found = Vec::new();
    sources(std::path::Path::new("src"), &mut found);
    found.sort();
    let mut hasher = DefaultHasher::new();
    for path in &found {
        println!("cargo:rerun-if-changed={}", path.display());
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .hash(&mut hasher);
    }
    println!("cargo:rustc-env=CADIO_BUILD={:016x}", hasher.finish());
}
