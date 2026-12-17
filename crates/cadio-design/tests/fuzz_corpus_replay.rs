use std::fs;
use std::path::{Path, PathBuf};

fn collect_seeds(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut seeds = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() {
            seeds.push(path);
        }
    }
    seeds.sort();
    Ok(seeds)
}

#[test]
fn dsl_eval_fuzz_corpus_replays_without_panic() -> Result<(), Box<dyn std::error::Error>> {
    let corpus_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/dsl_eval");
    let seeds = collect_seeds(&corpus_dir)?;
    assert!(
        seeds.len() >= 6,
        "expected at least 6 DSL fuzz corpus seeds in {}, found {}",
        corpus_dir.display(),
        seeds.len()
    );

    for seed in &seeds {
        let bytes = fs::read(seed)?;
        if let Ok(source) = std::str::from_utf8(&bytes) {
            let _ = cadio_design::tokenize_rust_dsl(source);
            let _ = cadio_design::eval_rust_dsl(source);
        }
    }

    Ok(())
}
