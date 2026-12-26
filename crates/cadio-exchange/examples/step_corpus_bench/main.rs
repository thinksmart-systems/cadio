//! Offline STEP corpus benchmark & interop diagnostic harness.
//!
//! Walks one or more `--corpus-dir` directories for `.step`/`.stp` files and optionally generates
//! a self-authored synthetic STEP suite into `--synthetic-out <DIR>` (never inside the repository).
//! Supports `--max-file-mb <F64>` to skip oversized assemblies cleanly and `--dedup-bytes` (SHA-256)
//! to avoid double-counting duplicate files. Runs non-panicking probes (`import`, `validate`,
//! `watertight`, `secondary_edit`, `offset_faces_ok`, `shell_ok`, and `roundtrip_ok`) and outputs
//! a Markdown or JSON scorecard with ranked Top Failure Clusters.

mod dirty_corpus;
mod probes;
mod report;
mod synth_corpus;
mod synth_geom;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use probes::evaluate_file;
use report::{build_scorecard, render_json, render_markdown};
use synth_corpus::generate_synthetic_corpus;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Markdown,
    Json,
}

struct CliArgs {
    corpus_dirs: Vec<PathBuf>,
    synthetic_out: Option<PathBuf>,
    dirty_out: Option<PathBuf>,
    max_file_mb: Option<f64>,
    dedup_bytes: bool,
    dedup_stem: bool,
    format: OutputFormat,
}

#[derive(Clone, Debug)]
pub(crate) struct FileResult {
    pub(crate) path: String,
    pub(crate) status: String,
    pub(crate) file_bytes: u64,
    pub(crate) duration_ms: f64,
    pub(crate) import_ok: bool,
    pub(crate) is_assembly: bool,
    pub(crate) body_count: usize,
    pub(crate) body_kinds: Vec<String>,
    pub(crate) open_edges: usize,
    pub(crate) validate_ok: bool,
    pub(crate) tessellate_ok: bool,
    pub(crate) triangle_count: usize,
    pub(crate) watertight: bool,
    pub(crate) secondary_edit_ok: bool,
    pub(crate) secondary_edit_kind: Option<String>,
    pub(crate) offset_faces_ok: bool,
    pub(crate) shell_ok: bool,
    pub(crate) roundtrip_ok: bool,
    pub(crate) roundtrip_rel_vol_delta: Option<f64>,
    pub(crate) failure_cluster: Option<String>,
    pub(crate) failure_clusters: Vec<String>,
    pub(crate) diagnostic: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct RankedCluster {
    pub(crate) cluster: String,
    pub(crate) count: usize,
    pub(crate) sample_files: Vec<String>,
}

pub(crate) struct Scorecard {
    pub(crate) discovered_files: usize,
    pub(crate) dedup_skipped: usize,
    pub(crate) synthetic_generated: usize,
    pub(crate) total_files: usize,
    pub(crate) evaluated_files: usize,
    pub(crate) skipped_size_limit: usize,
    pub(crate) import_ok: usize,
    pub(crate) validate_ok: usize,
    pub(crate) watertight: usize,
    pub(crate) secondary_edit_ok: usize,
    pub(crate) offset_faces_ok: usize,
    pub(crate) shell_ok: usize,
    pub(crate) roundtrip_ok: usize,
    pub(crate) p50_ms: f64,
    pub(crate) p95_ms: f64,
    pub(crate) max_ms: f64,
    pub(crate) failure_clusters: BTreeMap<String, usize>,
    pub(crate) top_failure_clusters: Vec<RankedCluster>,
    pub(crate) files: Vec<FileResult>,
}

/// RAII temp STEP file inside `std::env::temp_dir()`, removed immediately on drop.
pub(crate) struct TempStepFile(pub(crate) PathBuf);

impl TempStepFile {
    pub(crate) fn new(tag: &str) -> Self {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "cadio-step-bench-{tag}-{}-{seq}.step",
            process::id()
        ));
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempStepFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn print_usage() {
    eprintln!(
        "\
Usage: step_corpus_bench [--corpus-dir <PATH> ...] [--synthetic-out <DIR>] [options]

Options:
  --corpus-dir <PATH>   Directory to scan recursively for .step / .stp files (repeatable)
  --synthetic-out <DIR> Generate 45+ self-authored synthetic STEP files into <DIR> (outside repo)
  --dirty-out <DIR>     Generate 110 clean-provenance dirty STEP cases across 10 categories (outside repo)
  --max-file-mb <F64>   Skip files larger than <F64> MiB with status 'skipped_size_limit'
  --dedup-bytes         Deduplicate byte-identical STEP files via SHA-256
  --dedup-stem          Deduplicate copy-suffixed stems (e.g. 'foo (1).step' vs 'foo.step')
  --format <FMT>        Output format: markdown (default) or json
  -h, --help            Print this help message"
    );
}

fn take_arg_val(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{flag} requires an argument"))
}

fn parse_args() -> Result<CliArgs, String> {
    let mut corpus_dirs = Vec::new();
    let mut synthetic_out: Option<PathBuf> = None;
    let mut dirty_out: Option<PathBuf> = None;
    let mut max_file_mb: Option<f64> = None;
    let mut dedup_bytes = false;
    let mut dedup_stem = false;
    let mut format = OutputFormat::Markdown;
    let mut args = env::args().skip(1);

    while let Some(arg) = args.next() {
        if arg == "-h" || arg == "--help" {
            print_usage();
            process::exit(0);
        } else if arg == "--corpus-dir" {
            corpus_dirs.push(PathBuf::from(take_arg_val(&mut args, "--corpus-dir")?));
        } else if let Some(val) = arg.strip_prefix("--corpus-dir=") {
            if val.is_empty() {
                return Err("--corpus-dir= requires a non-empty path".to_string());
            }
            corpus_dirs.push(PathBuf::from(val));
        } else if arg == "--synthetic-out" {
            synthetic_out = Some(PathBuf::from(take_arg_val(&mut args, "--synthetic-out")?));
        } else if let Some(val) = arg.strip_prefix("--synthetic-out=") {
            if val.is_empty() {
                return Err("--synthetic-out= requires a non-empty path".to_string());
            }
            synthetic_out = Some(PathBuf::from(val));
        } else if arg == "--dirty-out" {
            dirty_out = Some(PathBuf::from(take_arg_val(&mut args, "--dirty-out")?));
        } else if let Some(val) = arg.strip_prefix("--dirty-out=") {
            if val.is_empty() {
                return Err("--dirty-out= requires a non-empty path".to_string());
            }
            dirty_out = Some(PathBuf::from(val));
        } else if arg == "--max-file-mb" {
            max_file_mb = Some(parse_positive_f64(&take_arg_val(
                &mut args,
                "--max-file-mb",
            )?)?);
        } else if let Some(val) = arg.strip_prefix("--max-file-mb=") {
            max_file_mb = Some(parse_positive_f64(val)?);
        } else if arg == "--dedup-bytes" {
            dedup_bytes = true;
        } else if arg == "--dedup-stem" {
            dedup_stem = true;
        } else if arg == "--format" {
            format = parse_format(&take_arg_val(&mut args, "--format")?)?;
        } else if let Some(val) = arg.strip_prefix("--format=") {
            format = parse_format(val)?;
        } else {
            return Err(format!("unknown argument: {arg}"));
        }
    }

    if corpus_dirs.is_empty() && synthetic_out.is_none() && dirty_out.is_none() {
        return Err(
            "at least one --corpus-dir <PATH>, --synthetic-out <DIR>, or --dirty-out <DIR> is required"
                .into(),
        );
    }

    Ok(CliArgs {
        corpus_dirs,
        synthetic_out,
        dirty_out,
        max_file_mb,
        dedup_bytes,
        dedup_stem,
        format,
    })
}

fn parse_positive_f64(val: &str) -> Result<f64, String> {
    let parsed: f64 = val
        .parse()
        .map_err(|_| format!("invalid --max-file-mb value '{val}'"))?;
    if !parsed.is_finite() || parsed <= 0.0 {
        return Err(format!("--max-file-mb must be > 0, got '{val}'"));
    }
    Ok(parsed)
}

fn parse_format(val: &str) -> Result<OutputFormat, String> {
    match val.to_ascii_lowercase().as_str() {
        "markdown" | "md" => Ok(OutputFormat::Markdown),
        "json" => Ok(OutputFormat::Json),
        other => Err(format!(
            "unsupported --format '{other}'; expected markdown or json"
        )),
    }
}

fn resolve_abs_normalized(path: &Path) -> Result<PathBuf, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("failed to read cwd: {e}"))?
            .join(path)
    };
    let mut stack = Vec::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => stack.push(PathBuf::from(p.as_os_str())),
            Component::RootDir => stack.push(PathBuf::from(Component::RootDir.as_os_str())),
            Component::CurDir => {}
            Component::ParentDir => {
                stack.pop();
            }
            Component::Normal(seg) => stack.push(PathBuf::from(seg)),
        }
    }
    let mut out = PathBuf::new();
    for seg in stack {
        out.push(seg);
    }
    // Canonicalize the deepest existing ancestor so symlinks cannot bypass the guard.
    let mut suffix = Vec::new();
    let mut probe = out.as_path();
    while !probe.exists() {
        if let Some(name) = probe.file_name() {
            suffix.push(name.to_os_string());
        }
        let Some(parent) = probe.parent() else {
            break;
        };
        probe = parent;
    }
    let mut resolved = fs::canonicalize(probe).unwrap_or_else(|_| probe.to_path_buf());
    for seg in suffix.into_iter().rev() {
        resolved.push(seg);
    }
    Ok(resolved)
}

pub(crate) fn ensure_synthetic_outside_repo(out_dir: &Path) -> Result<(), String> {
    let resolved_out = resolve_abs_normalized(out_dir)?;
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(repo_root) = manifest_dir.parent().and_then(Path::parent) {
        let resolved_repo = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
        if resolved_out == resolved_repo || resolved_out.starts_with(&resolved_repo) {
            return Err(format!(
                "provenance guard: --synthetic-out ({}) must be outside the repository ({})",
                resolved_out.display(),
                resolved_repo.display()
            ));
        }
    }
    Ok(())
}

fn is_step_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            let lower = ext.to_ascii_lowercase();
            lower == "step" || lower == "stp"
        })
}

fn collect_step_files(dirs: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut seen = BTreeSet::new();
    for dir in dirs {
        if !dir.exists() {
            return Err(format!(
                "corpus directory does not exist: {}",
                dir.display()
            ));
        }
        if !dir.is_dir() {
            return Err(format!("corpus path is not a directory: {}", dir.display()));
        }
        walk_dir(dir, &mut seen)?;
    }
    Ok(seen.into_iter().collect())
}

fn walk_dir(dir: &Path, out: &mut BTreeSet<PathBuf>) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|err| format!("failed to read {}: {err}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk_dir(&path, out)?;
        } else if is_step_file(&path) {
            out.insert(path);
        }
    }
    Ok(())
}

/// Pure-Rust streaming SHA-256 (FIPS 180-4) so `--dedup-bytes` needs zero extra dependencies.
fn sha256_file(path: &Path) -> Result<[u8; 32], String> {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut file =
        File::open(path).map_err(|err| format!("failed to open {}: {err}", path.display()))?;
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut buf = [0u8; 65536];
    let mut block = [0u8; 64];
    let mut block_len = 0usize;
    let mut total_bits: u64 = 0;

    loop {
        let n = file
            .read(&mut buf)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
        if n == 0 {
            break;
        }
        total_bits = total_bits.wrapping_add((n as u64) * 8);
        let mut offset = 0usize;
        if block_len > 0 {
            let take = (64 - block_len).min(n);
            block[block_len..block_len + take].copy_from_slice(&buf[..take]);
            block_len += take;
            offset += take;
            if block_len == 64 {
                compress(&mut state, &block);
                block_len = 0;
            }
        }
        while offset + 64 <= n {
            let chunk: &[u8; 64] = buf[offset..offset + 64]
                .try_into()
                .map_err(|_| "chunk slice error".to_string())?;
            compress(&mut state, chunk);
            offset += 64;
        }
        if offset < n {
            let rem = n - offset;
            block[..rem].copy_from_slice(&buf[offset..n]);
            block_len = rem;
        }
    }

    block[block_len] = 0x80;
    block_len += 1;
    if block_len > 56 {
        block[block_len..64].fill(0);
        compress(&mut state, &block);
        block.fill(0);
    } else {
        block[block_len..56].fill(0);
    }
    block[56..64].copy_from_slice(&total_bits.to_be_bytes());
    compress(&mut state, &block);

    let mut digest = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        digest[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    Ok(digest)
}

fn normalized_stem_key(path: &Path) -> (bool, String) {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if let Some(open) = stem.rfind(" (")
        && let Some(inner) = stem[open + 2..].strip_suffix(')')
        && !inner.is_empty()
        && inner.chars().all(|c| c.is_ascii_digit())
    {
        return (true, stem[..open].to_ascii_lowercase());
    }
    (false, stem.to_ascii_lowercase())
}

fn deduplicate_files(
    paths: Vec<PathBuf>,
    dedup_bytes: bool,
    dedup_stem: bool,
) -> Result<(Vec<PathBuf>, usize), String> {
    if !dedup_bytes && !dedup_stem {
        return Ok((paths, 0));
    }

    // Order so canonical filenames (without ` (1)` copy suffixes) win over copy-suffixed files.
    let mut ordered: Vec<(bool, usize, PathBuf, u64)> = Vec::with_capacity(paths.len());
    for path in paths {
        let len = fs::metadata(&path)
            .map_err(|err| format!("failed to stat {}: {err}", path.display()))?
            .len();
        let (has_copy_suffix, _) = normalized_stem_key(&path);
        let name_len = path
            .file_name()
            .and_then(|n| n.to_str())
            .map_or(usize::MAX, str::len);
        ordered.push((has_copy_suffix, name_len, path, len));
    }
    ordered.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    // Only hash files whose byte length collides with at least one other file.
    let mut len_counts: BTreeMap<u64, usize> = BTreeMap::new();
    for (_, _, _, len) in &ordered {
        *len_counts.entry(*len).or_insert(0) += 1;
    }

    let mut seen_hashes: BTreeSet<(u64, [u8; 32])> = BTreeSet::new();
    let mut seen_stems: BTreeSet<String> = BTreeSet::new();
    let mut kept: Vec<PathBuf> = Vec::with_capacity(ordered.len());
    let mut skipped = 0usize;

    for (_, _, path, len) in ordered {
        if dedup_stem {
            let (_, stem_key) = normalized_stem_key(&path);
            if !seen_stems.insert(stem_key) {
                skipped += 1;
                continue;
            }
        }
        if dedup_bytes && len_counts.get(&len).copied().unwrap_or(0) > 1 {
            let hash = sha256_file(&path)?;
            if !seen_hashes.insert((len, hash)) {
                skipped += 1;
                continue;
            }
        }
        kept.push(path);
    }

    kept.sort();
    Ok((kept, skipped))
}

fn main() {
    let args = match parse_args() {
        Ok(args) => args,
        Err(err) => {
            eprintln!("error: {err}");
            print_usage();
            process::exit(2);
        }
    };

    let mut all_paths: BTreeSet<PathBuf> = BTreeSet::new();
    if !args.corpus_dirs.is_empty() {
        match collect_step_files(&args.corpus_dirs) {
            Ok(paths) => {
                for p in paths {
                    all_paths.insert(p);
                }
            }
            Err(err) => {
                eprintln!("error: {err}");
                process::exit(1);
            }
        }
    }

    let mut synthetic_generated = 0usize;
    if let Some(ref synth_dir) = args.synthetic_out {
        match generate_synthetic_corpus(synth_dir) {
            Ok(paths) => {
                synthetic_generated = paths.len();
                for p in paths {
                    all_paths.insert(p);
                }
            }
            Err(err) => {
                eprintln!("error generating synthetic corpus: {err}");
                process::exit(1);
            }
        }
    }

    if let Some(ref dirty_dir) = args.dirty_out {
        if let Err(err) = ensure_synthetic_outside_repo(dirty_dir) {
            eprintln!("error: {err}");
            process::exit(1);
        }
        match dirty_corpus::generate_dirty_corpus(dirty_dir) {
            Ok(cases) => {
                synthetic_generated += cases.len();
                for c in cases {
                    all_paths.insert(c.path);
                }
            }
            Err(err) => {
                eprintln!("error generating dirty corpus: {err}");
                process::exit(1);
            }
        }
    }

    let raw_files: Vec<PathBuf> = all_paths.into_iter().collect();
    let discovered_files = raw_files.len();
    let (files, dedup_skipped) =
        match deduplicate_files(raw_files, args.dedup_bytes, args.dedup_stem) {
            Ok(ok) => ok,
            Err(err) => {
                eprintln!("error deduplicating corpus: {err}");
                process::exit(1);
            }
        };

    let results: Vec<FileResult> = files
        .iter()
        .map(|p| evaluate_file(p, args.max_file_mb))
        .collect();
    let scorecard = build_scorecard(
        discovered_files,
        dedup_skipped,
        synthetic_generated,
        results,
    );

    match args.format {
        OutputFormat::Markdown => render_markdown(&scorecard),
        OutputFormat::Json => render_json(&scorecard),
    }
}
