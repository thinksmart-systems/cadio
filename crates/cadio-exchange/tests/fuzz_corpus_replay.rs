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
fn step_parser_fuzz_corpus_replays_without_panic() -> Result<(), Box<dyn std::error::Error>> {
    let corpus_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/step_parser");
    let seeds = collect_seeds(&corpus_dir)?;
    assert!(
        seeds.len() >= 6,
        "expected at least 6 STEP fuzz corpus seeds in {}, found {}",
        corpus_dir.display(),
        seeds.len()
    );

    for seed in &seeds {
        let bytes = fs::read(seed)?;
        let text = String::from_utf8_lossy(&bytes);
        let _ = cadio_exchange::step::parse_step_with_report(&text);
        let _ = cadio_exchange::step::parse_assembly(&text);
        let _ = cadio_exchange::step::parse_assembly_with_report(&text);
    }

    Ok(())
}

#[test]
fn unfinished_rows_are_malformed_in_all_step_readers() {
    use cadio_exchange::step::{
        StepError, parse_assembly, parse_assembly_with_report, parse_step_with_report,
    };

    let input = include_str!("../../../fuzz/corpus/step_parser/08_unfinished_row.stp");
    for result in [
        parse_step_with_report(input).map(|_| ()),
        parse_assembly(input).map(|_| ()),
        parse_assembly_with_report(input).map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(StepError::Malformed { line: 1, .. })),
            "{result:?}"
        );
    }
}
