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

    let expected_valid = [
        "02_simple_part.rs",
        "03_loop_and_assembly.rs",
        "06_deep_nesting.rs",
        "07_unicode_and_control.rs",
    ];
    let mut verified_valid = 0usize;

    for seed in &seeds {
        let bytes = fs::read(seed)?;
        if let Ok(source) = std::str::from_utf8(&bytes) {
            let _ = cadio_design::tokenize_rust_dsl(source);
            let result = cadio_design::eval_rust_dsl(source);
            let name = seed.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if expected_valid.contains(&name) {
                let eval = result.map_err(|err| format!("valid seed `{name}` failed: {err}"))?;
                assert!(
                    !eval.parts.is_empty(),
                    "valid seed `{name}` should lower at least one part"
                );
                verified_valid += 1;
            }
        }
    }

    assert_eq!(
        verified_valid,
        expected_valid.len(),
        "every expected valid DSL fuzz seed must be present and evaluated"
    );

    Ok(())
}
