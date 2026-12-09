//! Offline STEP corpus benchmark & interop diagnostic harness.
//!
//! Walks one or more `--corpus-dir` directories for `.step`/`.stp` files and optionally generates
//! a self-authored synthetic STEP suite into `--synthetic-out <DIR>` (never inside the repository).
//! Supports `--max-file-mb <F64>` to skip oversized assemblies cleanly and `--dedup-bytes` (SHA-256)
//! to avoid double-counting duplicate files. Runs non-panicking probes (`import`, `validate`,
//! `watertight`, `secondary_edit`, `offset_faces_ok`, `shell_ok`, and `roundtrip_ok`) and outputs
//! a Markdown or JSON scorecard with ranked Top Failure Clusters.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, TAU};
use std::fs::{self, File};
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use cadio_exchange::step::{
    StepAssemblyChild, StepAssemblyNode, StepExportAssembly, StepImportReport, StepNestedAssembly,
    StepPartSpec, read_assembly_with_report, read_step_with_report, write_step,
    write_step_assembly, write_step_nested_assembly,
};
use cadio_kernel::blend::{chamfer_edges, fillet_edges};
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::direct::offset_faces;
use cadio_kernel::loft::{
    LoftOptions, LoftSection, SweepOptions, loft_sections, loft_sections_with_options,
    sweep_along_curve,
};
use cadio_kernel::pcurve;
use cadio_kernel::revolve::{plane_for, ring_profile};
use cadio_kernel::shell::shell;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::sweep::{sweep_along, sweep_with_guides};
use cadio_kernel::validate::validate;
use cadio_kernel::{
    Hole, Limit, Rod, cut_through_hole, extrude, extrude_on, is_closed, mass, revolve, tessellate,
    union_through_rod,
};
use cadio_model::commands::ShellParams;
use cadio_model::{
    Axis, Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, NurbsSurface, OccurrencePlacement, Plane, Point2, Point3, Profile, Segment, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Turn, Unit, Vector3, Vertex,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Markdown,
    Json,
}

struct CliArgs {
    corpus_dirs: Vec<PathBuf>,
    synthetic_out: Option<PathBuf>,
    max_file_mb: Option<f64>,
    dedup_bytes: bool,
    dedup_stem: bool,
    format: OutputFormat,
}

#[derive(Clone, Debug)]
struct FileResult {
    path: String,
    status: String,
    file_bytes: u64,
    duration_ms: f64,
    import_ok: bool,
    is_assembly: bool,
    body_count: usize,
    body_kinds: Vec<String>,
    open_edges: usize,
    validate_ok: bool,
    tessellate_ok: bool,
    triangle_count: usize,
    watertight: bool,
    secondary_edit_ok: bool,
    secondary_edit_kind: Option<String>,
    offset_faces_ok: bool,
    shell_ok: bool,
    roundtrip_ok: bool,
    roundtrip_rel_vol_delta: Option<f64>,
    failure_cluster: Option<String>,
    failure_clusters: Vec<String>,
    diagnostic: Option<String>,
}

#[derive(Clone, Debug)]
struct RankedCluster {
    cluster: String,
    count: usize,
    sample_files: Vec<String>,
}

struct Scorecard {
    discovered_files: usize,
    dedup_skipped: usize,
    synthetic_generated: usize,
    total_files: usize,
    evaluated_files: usize,
    skipped_size_limit: usize,
    import_ok: usize,
    validate_ok: usize,
    watertight: usize,
    secondary_edit_ok: usize,
    offset_faces_ok: usize,
    shell_ok: usize,
    roundtrip_ok: usize,
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
    failure_clusters: BTreeMap<String, usize>,
    top_failure_clusters: Vec<RankedCluster>,
    files: Vec<FileResult>,
}

/// RAII temp STEP file inside `std::env::temp_dir()`, removed immediately on drop.
struct TempStepFile(PathBuf);

impl TempStepFile {
    fn new(tag: &str) -> Self {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "cadio-step-bench-{tag}-{}-{seq}.step",
            process::id()
        ));
        Self(path)
    }

    fn path(&self) -> &Path {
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

    if corpus_dirs.is_empty() && synthetic_out.is_none() {
        return Err("at least one --corpus-dir <PATH> or --synthetic-out <DIR> is required".into());
    }

    Ok(CliArgs {
        corpus_dirs,
        synthetic_out,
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

fn ensure_synthetic_outside_repo(out_dir: &Path) -> Result<(), String> {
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

fn body_kind_label(kind: BodyKind) -> &'static str {
    match kind {
        BodyKind::Solid => "Solid",
        BodyKind::Sheet => "Sheet",
        BodyKind::Wire => "Wire",
        BodyKind::NonManifold => "NonManifold",
    }
}

fn import_step_bodies(path: &Path) -> Result<(Vec<Body>, StepImportReport, bool), String> {
    match read_assembly_with_report(path) {
        Ok((assembly, report)) if !assembly.instances.is_empty() => {
            let bodies = assembly.instances.into_iter().map(|i| i.body).collect();
            Ok((bodies, report, true))
        }
        Ok((_, _)) => {
            let (body, report) = read_step_with_report(path).map_err(|e| e.to_string())?;
            Ok((vec![body], report, false))
        }
        Err(err) => {
            let msg = err.to_string();
            if msg.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE") {
                let (body, report) = read_step_with_report(path).map_err(|e| e.to_string())?;
                Ok((vec![body], report, false))
            } else {
                Err(msg)
            }
        }
    }
}

fn body_bounds(body: &Body) -> Option<(Point3, Point3)> {
    let first = body.vertices.first()?.point;
    let mut min = first;
    let mut max = first;
    for v in &body.vertices {
        min.x = min.x.min(v.point.x);
        min.y = min.y.min(v.point.y);
        min.z = min.z.min(v.point.z);
        max.x = max.x.max(v.point.x);
        max.y = max.y.max(v.point.y);
        max.z = max.z.max(v.point.z);
    }
    Some((min, max))
}

fn body_min_span(body: &Body) -> f64 {
    body_bounds(body)
        .map(|(min, max)| (max.x - min.x).min(max.y - min.y).min(max.z - min.z))
        .unwrap_or(1.0)
}

fn edge_approx_length(body: &Body, edge: &cadio_model::Edge) -> Option<f64> {
    if let Some(curve) = body.curve(edge.curve) {
        match curve {
            CurveDef::Line { length, .. } => return Some(*length),
            CurveDef::Circle { radius, .. } => return Some(TAU * *radius),
            _ => {}
        }
    }
    let v0 = body.vertex(edge.vertices[0])?.point;
    let v1 = body.vertex(edge.vertices[1])?.point;
    let dx = v1.x - v0.x;
    let dy = v1.y - v0.y;
    let dz = v1.z - v0.z;
    Some((dx * dx + dy * dy + dz * dz).sqrt())
}

fn panic_to_string(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

fn run_secondary_edit_probe(body: &Body) -> Result<&'static str, String> {
    if body.kind != BodyKind::Solid {
        return Err(format!("non-solid body ({})", body_kind_label(body.kind)));
    }

    let mut first_err: Option<String> = None;

    // Probe 1: deterministic candidate edge fillet on up to 32 edges.
    for edge in body.edges.iter().take(32) {
        let len = edge_approx_length(body, edge).unwrap_or(1.0);
        if !len.is_finite() || len <= body.tolerance.linear * 10.0 {
            continue;
        }
        let radius = (len * 0.05).clamp(0.05, 1.0);
        match catch_unwind(AssertUnwindSafe(|| {
            fillet_edges(body, &[edge.id], radius, body.tolerance)
        })) {
            Ok(Ok(res)) => {
                if validate(&res.body).is_ok() {
                    return Ok("fillet_edge");
                }
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(format!("fillet: {err}"));
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("fillet panic: {}", panic_to_string(payload)));
                }
            }
        }
    }

    // Probe 2: deterministic through-hole cut at the XY bounding box center.
    if let Some((min, max)) = body_bounds(body) {
        let span_x = max.x - min.x;
        let span_y = max.y - min.y;
        let min_span = span_x.min(span_y);
        if min_span > body.tolerance.linear * 20.0 {
            let hole = Hole {
                centre_x: 0.5 * (min.x + max.x),
                centre_y: 0.5 * (min.y + max.y),
                radius: (min_span * 0.05).clamp(0.05, 1.0),
            };
            match catch_unwind(AssertUnwindSafe(|| cut_through_hole(body, hole))) {
                Ok(Ok(cut_body)) => {
                    if validate(&cut_body).is_ok() {
                        return Ok("cut_through_hole");
                    }
                }
                Ok(Err(err)) => {
                    if first_err.is_none() {
                        first_err = Some(format!("cut_through_hole: {err}"));
                    }
                }
                Err(payload) => {
                    if first_err.is_none() {
                        first_err = Some(format!(
                            "cut_through_hole panic: {}",
                            panic_to_string(payload)
                        ));
                    }
                }
            }
        }
    }

    Err(first_err.unwrap_or_else(|| "no valid secondary edit candidate".to_string()))
}

fn run_offset_faces_probe(body: &Body) -> Result<(), String> {
    if body.kind != BodyKind::Solid {
        return Err(format!("non-solid body ({})", body_kind_label(body.kind)));
    }
    let min_span = body_min_span(body);
    let dist = (min_span * 0.02).clamp(0.01, 0.5);

    // Prefer planar faces first, then non-planar faces, bounded to 6 candidates for speed.
    let mut candidates: Vec<EntityId> = Vec::new();
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. })) {
            candidates.push(face.id);
            if candidates.len() >= 4 {
                break;
            }
        }
    }
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if !candidates.contains(&face.id) {
            candidates.push(face.id);
            if candidates.len() >= 6 {
                break;
            }
        }
    }

    let mut first_err: Option<String> = None;
    for face_id in candidates {
        match catch_unwind(AssertUnwindSafe(|| offset_faces(body, &[face_id], dist))) {
            Ok(Ok(out)) => {
                if let Err(verr) = validate(&out) {
                    if first_err.is_none() {
                        first_err = Some(format!("validate after offset_faces: {}", verr.check()));
                    }
                } else {
                    return Ok(());
                }
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err.to_string());
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("panic: {}", panic_to_string(payload)));
                }
            }
        }
    }

    Err(first_err.unwrap_or_else(|| "no candidate face for offset_faces".to_string()))
}

fn run_shell_probe(body: &Body) -> Result<(), String> {
    if body.kind != BodyKind::Solid {
        return Err(format!("non-solid body ({})", body_kind_label(body.kind)));
    }
    let min_span = body_min_span(body);
    let wall = (min_span * 0.05).clamp(0.05, 1.0);

    let mut first_err: Option<String> = None;
    for open in [Some("top".to_owned()), None] {
        let params = ShellParams {
            id: "bench_shell".to_owned(),
            wall,
            open,
        };
        match catch_unwind(AssertUnwindSafe(|| shell(body, &params, body.tolerance))) {
            Ok(Ok(shelled)) => {
                if let Err(verr) = validate(&shelled) {
                    if first_err.is_none() {
                        first_err = Some(format!("validate after shell: {}", verr.check()));
                    }
                } else {
                    return Ok(());
                }
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err.to_string());
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("panic: {}", panic_to_string(payload)));
                }
            }
        }
    }

    Err(first_err.unwrap_or_else(|| "shell probe failed".to_string()))
}

fn run_roundtrip_probe(body: &Body) -> Result<Option<f64>, String> {
    let tmp = TempStepFile::new("rt");
    match catch_unwind(AssertUnwindSafe(|| {
        write_step(tmp.path(), body, Unit::Millimetre)
    })) {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return Err(format!("write_step: {err}")),
        Err(payload) => return Err(format!("write_step panic: {}", panic_to_string(payload))),
    }

    let (rt_body, _rt_report) =
        match catch_unwind(AssertUnwindSafe(|| read_step_with_report(tmp.path()))) {
            Ok(Ok(ok)) => ok,
            Ok(Err(err)) => return Err(format!("read_step_with_report: {err}")),
            Err(payload) => {
                return Err(format!(
                    "read_step_with_report panic: {}",
                    panic_to_string(payload)
                ));
            }
        };

    if rt_body.kind != body.kind {
        return Err(format!(
            "kind changed across roundtrip ({} -> {})",
            body_kind_label(body.kind),
            body_kind_label(rt_body.kind)
        ));
    }

    match catch_unwind(AssertUnwindSafe(|| validate(&rt_body))) {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return Err(format!("validate: {}", err.check())),
        Err(payload) => return Err(format!("validate panic: {}", panic_to_string(payload))),
    }

    if body.kind != BodyKind::Solid {
        return Ok(None);
    }

    let vol_before = match catch_unwind(AssertUnwindSafe(|| mass::volume(body))) {
        Ok(v) => v,
        Err(payload) => {
            return Err(format!(
                "mass::volume(before) panic: {}",
                panic_to_string(payload)
            ));
        }
    };
    let vol_after = match catch_unwind(AssertUnwindSafe(|| mass::volume(&rt_body))) {
        Ok(v) => v,
        Err(payload) => {
            return Err(format!(
                "mass::volume(after) panic: {}",
                panic_to_string(payload)
            ));
        }
    };
    if !vol_before.is_finite() || !vol_after.is_finite() {
        return Err(format!(
            "non-finite volume across roundtrip (before={vol_before}, after={vol_after})"
        ));
    }
    let denom = vol_before.abs().max(1e-9);
    let rel_delta = (vol_after - vol_before).abs() / denom;
    if rel_delta > 1e-3 {
        return Err(format!(
            "volume delta {rel_delta:.3e} > 1e-3 (before={vol_before:.4}, after={vol_after:.4})"
        ));
    }
    Ok(Some(rel_delta))
}

fn evaluate_file(path: &Path, max_file_mb: Option<f64>) -> FileResult {
    let path_str = path.display().to_string();
    let file_bytes = fs::metadata(path).map_or(0, |m| m.len());

    if let Some(limit_mb) = max_file_mb {
        let size_mb = (file_bytes as f64) / (1024.0 * 1024.0);
        if size_mb > limit_mb {
            return FileResult {
                path: path_str,
                status: "skipped_size_limit".to_string(),
                file_bytes,
                duration_ms: 0.0,
                import_ok: false,
                is_assembly: false,
                body_count: 0,
                body_kinds: Vec::new(),
                open_edges: 0,
                validate_ok: false,
                tessellate_ok: false,
                triangle_count: 0,
                watertight: false,
                secondary_edit_ok: false,
                secondary_edit_kind: None,
                offset_faces_ok: false,
                shell_ok: false,
                roundtrip_ok: false,
                roundtrip_rel_vol_delta: None,
                failure_cluster: None,
                failure_clusters: Vec::new(),
                diagnostic: Some(format!(
                    "skipped: {size_mb:.2} MiB > --max-file-mb {limit_mb:.2}"
                )),
            };
        }
    }

    let start = Instant::now();
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        evaluate_file_inner(path, &path_str, file_bytes)
    }));
    let duration_ms = start.elapsed().as_secs_f64() * 1000.0;

    match panicked {
        Ok(mut res) => {
            res.duration_ms = duration_ms;
            res
        }
        Err(payload) => {
            let panic_msg = panic_to_string(payload);
            let cluster = classify_cluster("panic", &panic_msg);
            FileResult {
                path: path_str,
                status: "fail".to_string(),
                file_bytes,
                duration_ms,
                import_ok: false,
                is_assembly: false,
                body_count: 0,
                body_kinds: Vec::new(),
                open_edges: 0,
                validate_ok: false,
                tessellate_ok: false,
                triangle_count: 0,
                watertight: false,
                secondary_edit_ok: false,
                secondary_edit_kind: None,
                offset_faces_ok: false,
                shell_ok: false,
                roundtrip_ok: false,
                roundtrip_rel_vol_delta: None,
                failure_cluster: Some(cluster.clone()),
                failure_clusters: vec![cluster],
                diagnostic: Some(format!("panic: {panic_msg}")),
            }
        }
    }
}

fn evaluate_file_inner(path: &Path, path_str: &str, file_bytes: u64) -> FileResult {
    let (bodies, report, is_assembly) = match import_step_bodies(path) {
        Ok(ok) => ok,
        Err(err) => {
            let cluster = classify_cluster("import", &err);
            return FileResult {
                path: path_str.to_string(),
                status: "fail".to_string(),
                file_bytes,
                duration_ms: 0.0,
                import_ok: false,
                is_assembly: false,
                body_count: 0,
                body_kinds: Vec::new(),
                open_edges: 0,
                validate_ok: false,
                tessellate_ok: false,
                triangle_count: 0,
                watertight: false,
                secondary_edit_ok: false,
                secondary_edit_kind: None,
                offset_faces_ok: false,
                shell_ok: false,
                roundtrip_ok: false,
                roundtrip_rel_vol_delta: None,
                failure_cluster: Some(cluster.clone()),
                failure_clusters: vec![cluster],
                diagnostic: Some(err),
            };
        }
    };

    let body_count = bodies.len();
    let body_kinds: Vec<String> = bodies
        .iter()
        .map(|b| body_kind_label(b.kind).to_string())
        .collect();
    let open_edges = report.diagnostic.open_edges;

    let mut all_validate = !bodies.is_empty();
    let mut all_tessellate = !bodies.is_empty();
    let mut all_watertight = !bodies.is_empty() && report.diagnostic.closed;
    let mut total_triangles = 0usize;
    let mut first_diag: Option<String> = None;
    let mut clusters: BTreeSet<String> = BTreeSet::new();
    let mut primary_cluster: Option<String> = None;

    let mut record_failure = |cluster: String, diag: String| {
        if primary_cluster.is_none() {
            primary_cluster = Some(cluster.clone());
        }
        if first_diag.is_none() {
            first_diag = Some(diag);
        }
        clusters.insert(cluster);
    };

    for (idx, body) in bodies.iter().enumerate() {
        match catch_unwind(AssertUnwindSafe(|| validate(body))) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                all_validate = false;
                all_watertight = false;
                record_failure(
                    format!("validate: {}", err.check()),
                    format!("body[{idx}] validate: {}", err.check()),
                );
            }
            Err(payload) => {
                all_validate = false;
                all_watertight = false;
                let pmsg = panic_to_string(payload);
                record_failure(
                    classify_cluster("validate", &format!("panic: {pmsg}")),
                    format!("body[{idx}] validate panic: {pmsg}"),
                );
            }
        }

        match catch_unwind(AssertUnwindSafe(|| tessellate(body, body.tolerance))) {
            Ok(Ok(tris)) => {
                total_triangles += tris.len();
                let closed = is_closed(&tris);
                if body.kind != BodyKind::Solid || !closed {
                    all_watertight = false;
                    if !closed {
                        record_failure(
                            "watertight: mesh_not_closed".to_string(),
                            format!("body[{idx}] mesh is not closed"),
                        );
                    } else {
                        record_failure(
                            format!("watertight: non_solid ({})", body_kind_label(body.kind)),
                            format!(
                                "body[{idx}] non-solid ({}) not watertight",
                                body_kind_label(body.kind)
                            ),
                        );
                    }
                }
            }
            Ok(Err(err)) => {
                all_tessellate = false;
                all_watertight = false;
                let emsg = err.to_string();
                record_failure(
                    classify_cluster("tessellate", &emsg),
                    format!("body[{idx}] tessellate: {emsg}"),
                );
            }
            Err(payload) => {
                all_tessellate = false;
                all_watertight = false;
                let pmsg = panic_to_string(payload);
                record_failure(
                    classify_cluster("tessellate", &format!("panic: {pmsg}")),
                    format!("body[{idx}] tessellate panic: {pmsg}"),
                );
            }
        }
    }

    if !report.diagnostic.closed {
        record_failure(
            "sewing: open_edges".to_string(),
            format!(
                "open_edges={} warnings={:?}",
                report.diagnostic.open_edges, report.diagnostic.warnings
            ),
        );
    }

    let mut edit_ok = false;
    let mut edit_kind = None;
    let mut offset_ok = false;
    let mut shell_ok = false;
    let mut roundtrip_ok = false;
    let mut roundtrip_delta = None;

    if let Some(primary) = bodies.first() {
        match run_secondary_edit_probe(primary) {
            Ok(kind) => {
                edit_ok = true;
                edit_kind = Some(kind.to_string());
            }
            Err(err) => {
                record_failure(
                    classify_cluster("secondary_edit", &err),
                    format!("secondary_edit: {err}"),
                );
            }
        }

        match run_offset_faces_probe(primary) {
            Ok(()) => offset_ok = true,
            Err(err) => {
                record_failure(
                    classify_cluster("offset_faces", &err),
                    format!("offset_faces: {err}"),
                );
            }
        }

        match run_shell_probe(primary) {
            Ok(()) => shell_ok = true,
            Err(err) => {
                record_failure(classify_cluster("shell", &err), format!("shell: {err}"));
            }
        }

        match run_roundtrip_probe(primary) {
            Ok(delta) => {
                roundtrip_ok = true;
                roundtrip_delta = delta;
            }
            Err(err) => {
                record_failure(
                    classify_cluster("roundtrip", &err),
                    format!("roundtrip: {err}"),
                );
            }
        }
    }

    let status =
        if all_validate && all_watertight && edit_ok && offset_ok && shell_ok && roundtrip_ok {
            "ok".to_string()
        } else if all_validate && all_watertight {
            "partial".to_string()
        } else {
            "fail".to_string()
        };

    FileResult {
        path: path_str.to_string(),
        status,
        file_bytes,
        duration_ms: 0.0,
        import_ok: true,
        is_assembly,
        body_count,
        body_kinds,
        open_edges,
        validate_ok: all_validate,
        tessellate_ok: all_tessellate,
        triangle_count: total_triangles,
        watertight: all_watertight,
        secondary_edit_ok: edit_ok,
        secondary_edit_kind: edit_kind,
        offset_faces_ok: offset_ok,
        shell_ok,
        roundtrip_ok,
        roundtrip_rel_vol_delta: roundtrip_delta,
        failure_cluster: primary_cluster,
        failure_clusters: clusters.into_iter().collect(),
        diagnostic: first_diag,
    }
}

fn normalize_entity_refs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'#' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            out.push_str("#N");
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            continue;
        }
        let rest = &text[i..];
        let mut matched_prefix = None;
        for prefix in ["Face(", "Edge(", "Vertex(", "Shell(", "Loop("] {
            if let Some(after) = rest.strip_prefix(prefix)
                && let Some(close) = after.find(')')
                && !after[..close].is_empty()
                && after[..close].bytes().all(|b| b.is_ascii_digit())
            {
                matched_prefix = Some((prefix, prefix.len() + close + 1));
                break;
            }
        }
        if let Some((prefix, skip_len)) = matched_prefix {
            out.push_str(prefix);
            out.push_str("N)");
            i += skip_len;
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn classify_cluster(stage: &str, msg: &str) -> String {
    let first_line = msg.lines().next().unwrap_or(msg).trim();
    let normalized = normalize_entity_refs(first_line);
    let cleaned = if let Some((head, tail)) = normalized.split_once(':') {
        let head = head.trim();
        let tail = tail.trim();
        if head.len() <= 32 && !tail.is_empty() {
            let sub: String = tail.chars().take(96).collect();
            format!("{head}: {sub}")
        } else {
            head.chars().take(96).collect()
        }
    } else {
        normalized.chars().take(96).collect()
    };
    format!("{stage}: {cleaned}")
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn build_scorecard(
    discovered_files: usize,
    dedup_skipped: usize,
    synthetic_generated: usize,
    files: Vec<FileResult>,
) -> Scorecard {
    let total_files = files.len();
    let skipped_size_limit = files
        .iter()
        .filter(|f| f.status == "skipped_size_limit")
        .count();
    let evaluated_files = total_files.saturating_sub(skipped_size_limit);
    let import_ok = files.iter().filter(|f| f.import_ok).count();
    let validate_ok = files.iter().filter(|f| f.validate_ok).count();
    let watertight = files.iter().filter(|f| f.watertight).count();
    let secondary_edit_ok = files.iter().filter(|f| f.secondary_edit_ok).count();
    let offset_faces_ok = files.iter().filter(|f| f.offset_faces_ok).count();
    let shell_ok = files.iter().filter(|f| f.shell_ok).count();
    let roundtrip_ok = files.iter().filter(|f| f.roundtrip_ok).count();

    let mut durations: Vec<f64> = files
        .iter()
        .filter(|f| f.status != "skipped_size_limit")
        .map(|f| f.duration_ms)
        .collect();
    durations.sort_by(|a, b| a.total_cmp(b));
    let p50_ms = percentile(&durations, 0.50);
    let p95_ms = percentile(&durations, 0.95);
    let max_ms = durations.last().copied().unwrap_or(0.0);

    let mut failure_clusters: BTreeMap<String, usize> = BTreeMap::new();
    let mut cluster_samples: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in &files {
        if f.status == "skipped_size_limit" {
            continue;
        }
        let sample_name = Path::new(&f.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&f.path)
            .to_string();
        for cluster in &f.failure_clusters {
            *failure_clusters.entry(cluster.clone()).or_insert(0) += 1;
            let samples = cluster_samples.entry(cluster.clone()).or_default();
            if samples.len() < 5 && !samples.contains(&sample_name) {
                samples.push(sample_name.clone());
            }
        }
    }

    let mut top_failure_clusters: Vec<RankedCluster> = failure_clusters
        .iter()
        .map(|(cluster, count)| RankedCluster {
            cluster: cluster.clone(),
            count: *count,
            sample_files: cluster_samples.get(cluster).cloned().unwrap_or_default(),
        })
        .collect();
    top_failure_clusters.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.cluster.cmp(&b.cluster))
    });

    Scorecard {
        discovered_files,
        dedup_skipped,
        synthetic_generated,
        total_files,
        evaluated_files,
        skipped_size_limit,
        import_ok,
        validate_ok,
        watertight,
        secondary_edit_ok,
        offset_faces_ok,
        shell_ok,
        roundtrip_ok,
        p50_ms,
        p95_ms,
        max_ms,
        failure_clusters,
        top_failure_clusters,
        files,
    }
}

fn pct(count: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        (count as f64 / total as f64) * 100.0
    }
}

fn ok_fail_label(flag: bool, skipped: bool) -> &'static str {
    if skipped {
        "skip"
    } else if flag {
        "ok"
    } else {
        "fail"
    }
}

fn render_markdown(card: &Scorecard) {
    let denom = card.evaluated_files;
    println!("# STEP Corpus Benchmark Scorecard\n");
    println!("| Metric | Value |");
    println!("| --- | --- |");
    println!("| Discovered files | {} |", card.discovered_files);
    println!("| Dedup skipped | {} |", card.dedup_skipped);
    println!("| Synthetic generated | {} |", card.synthetic_generated);
    println!("| Total files | {} |", card.total_files);
    println!("| Skipped (size limit) | {} |", card.skipped_size_limit);
    println!("| Evaluated files | {} |", card.evaluated_files);
    println!(
        "| Import OK | {} ({:.1}%) |",
        card.import_ok,
        pct(card.import_ok, denom)
    );
    println!(
        "| Validate OK | {} ({:.1}%) |",
        card.validate_ok,
        pct(card.validate_ok, denom)
    );
    println!(
        "| Watertight | {} ({:.1}%) |",
        card.watertight,
        pct(card.watertight, denom)
    );
    println!(
        "| Secondary edit OK | {} ({:.1}%) |",
        card.secondary_edit_ok,
        pct(card.secondary_edit_ok, denom)
    );
    println!(
        "| Offset faces OK | {} ({:.1}%) |",
        card.offset_faces_ok,
        pct(card.offset_faces_ok, denom)
    );
    println!(
        "| Shell OK | {} ({:.1}%) |",
        card.shell_ok,
        pct(card.shell_ok, denom)
    );
    println!(
        "| Roundtrip OK | {} ({:.1}%) |",
        card.roundtrip_ok,
        pct(card.roundtrip_ok, denom)
    );
    println!("| Duration P50 (ms) | {:.2} |", card.p50_ms);
    println!("| Duration P95 (ms) | {:.2} |", card.p95_ms);
    println!("| Duration Max (ms) | {:.2} |", card.max_ms);

    println!("\n## Top Failure Clusters\n");
    if card.top_failure_clusters.is_empty() {
        println!("None.\n");
    } else {
        println!("| Rank | Cluster | Count | Sample Files |");
        println!("| --- | --- | --- | --- |");
        for (idx, item) in card.top_failure_clusters.iter().enumerate() {
            let samples = item
                .sample_files
                .iter()
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join(", ");
            println!(
                "| {} | `{}` | {} | {} |",
                idx + 1,
                item.cluster.replace('|', "\\|"),
                item.count,
                samples
            );
        }
        println!();
    }

    println!("## Per-File Diagnostics\n");
    println!(
        "| File | Status | Size (MiB) | Import | Bodies | Kinds | Open Edges | Validate | Watertight | Edit | Offset | Shell | Roundtrip | Duration (ms) | Diagnostic |"
    );
    println!(
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
    );
    for f in &card.files {
        let skipped = f.status == "skipped_size_limit";
        let name = Path::new(&f.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&f.path);
        let size_mib = (f.file_bytes as f64) / (1024.0 * 1024.0);
        let kinds = if f.body_kinds.is_empty() {
            "-".to_string()
        } else {
            f.body_kinds.join(",")
        };
        let edit_label = if skipped {
            "skip".to_string()
        } else {
            match (f.secondary_edit_ok, &f.secondary_edit_kind) {
                (true, Some(kind)) => format!("ok ({kind})"),
                (true, None) => "ok".to_string(),
                (false, _) => "fail".to_string(),
            }
        };
        let rt_label = if skipped {
            "skip".to_string()
        } else if f.roundtrip_ok {
            match f.roundtrip_rel_vol_delta {
                Some(d) => format!("ok ({d:.1e})"),
                None => "ok".to_string(),
            }
        } else {
            "fail".to_string()
        };
        let diag = f
            .diagnostic
            .as_deref()
            .unwrap_or("-")
            .replace('|', "\\|")
            .replace('\n', " ");
        println!(
            "| `{name}` | {} | {:.2} | {} | {} | {kinds} | {} | {} | {} | {edit_label} | {} | {} | {rt_label} | {:.2} | {diag} |",
            f.status,
            size_mib,
            ok_fail_label(f.import_ok, skipped),
            f.body_count,
            f.open_edges,
            ok_fail_label(f.validate_ok, skipped),
            ok_fail_label(f.watertight, skipped),
            ok_fail_label(f.offset_faces_ok, skipped),
            ok_fail_label(f.shell_ok, skipped),
            f.duration_ms,
        );
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_opt_str(v: Option<&str>) -> String {
    match v {
        Some(s) => json_escape(s),
        None => "null".to_string(),
    }
}

fn json_opt_f64(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.6e}"),
        _ => "null".to_string(),
    }
}

fn render_json(card: &Scorecard) {
    let denom = card.evaluated_files;
    println!("{{");
    println!("  \"discovered_files\": {},", card.discovered_files);
    println!("  \"dedup_skipped\": {},", card.dedup_skipped);
    println!("  \"synthetic_generated\": {},", card.synthetic_generated);
    println!("  \"total_files\": {},", card.total_files);
    println!("  \"evaluated_files\": {},", card.evaluated_files);
    println!("  \"skipped_size_limit\": {},", card.skipped_size_limit);
    println!("  \"import_ok\": {},", card.import_ok);
    println!("  \"import_ok_pct\": {:.2},", pct(card.import_ok, denom));
    println!("  \"validate_ok\": {},", card.validate_ok);
    println!(
        "  \"validate_ok_pct\": {:.2},",
        pct(card.validate_ok, denom)
    );
    println!("  \"watertight\": {},", card.watertight);
    println!("  \"watertight_pct\": {:.2},", pct(card.watertight, denom));
    println!("  \"secondary_edit_ok\": {},", card.secondary_edit_ok);
    println!(
        "  \"secondary_edit_ok_pct\": {:.2},",
        pct(card.secondary_edit_ok, denom)
    );
    println!("  \"offset_faces_ok\": {},", card.offset_faces_ok);
    println!(
        "  \"offset_faces_ok_pct\": {:.2},",
        pct(card.offset_faces_ok, denom)
    );
    println!("  \"shell_ok\": {},", card.shell_ok);
    println!("  \"shell_ok_pct\": {:.2},", pct(card.shell_ok, denom));
    println!("  \"roundtrip_ok\": {},", card.roundtrip_ok);
    println!(
        "  \"roundtrip_ok_pct\": {:.2},",
        pct(card.roundtrip_ok, denom)
    );
    println!("  \"p50_ms\": {:.3},", card.p50_ms);
    println!("  \"p95_ms\": {:.3},", card.p95_ms);
    println!("  \"max_ms\": {:.3},", card.max_ms);

    println!("  \"failure_clusters\": {{");
    let cluster_len = card.failure_clusters.len();
    for (idx, (cluster, count)) in card.failure_clusters.iter().enumerate() {
        let comma = if idx + 1 < cluster_len { "," } else { "" };
        println!("    {}: {count}{comma}", json_escape(cluster));
    }
    println!("  }},");

    println!("  \"top_failure_clusters\": [");
    let ranked_len = card.top_failure_clusters.len();
    for (idx, item) in card.top_failure_clusters.iter().enumerate() {
        let comma = if idx + 1 < ranked_len { "," } else { "" };
        let samples_json: Vec<String> = item.sample_files.iter().map(|s| json_escape(s)).collect();
        println!("    {{");
        println!("      \"rank\": {},", idx + 1);
        println!("      \"cluster\": {},", json_escape(&item.cluster));
        println!("      \"count\": {},", item.count);
        println!("      \"sample_files\": [{}]", samples_json.join(", "));
        println!("    }}{comma}");
    }
    println!("  ],");

    println!("  \"files\": [");
    let files_len = card.files.len();
    for (idx, f) in card.files.iter().enumerate() {
        let comma = if idx + 1 < files_len { "," } else { "" };
        let kinds_json: Vec<String> = f.body_kinds.iter().map(|k| json_escape(k)).collect();
        let clusters_json: Vec<String> =
            f.failure_clusters.iter().map(|c| json_escape(c)).collect();
        println!("    {{");
        println!("      \"path\": {},", json_escape(&f.path));
        println!("      \"status\": {},", json_escape(&f.status));
        println!("      \"file_bytes\": {},", f.file_bytes);
        println!("      \"duration_ms\": {:.3},", f.duration_ms);
        println!("      \"import_ok\": {},", f.import_ok);
        println!("      \"is_assembly\": {},", f.is_assembly);
        println!("      \"body_count\": {},", f.body_count);
        println!("      \"body_kinds\": [{}],", kinds_json.join(", "));
        println!("      \"open_edges\": {},", f.open_edges);
        println!("      \"validate_ok\": {},", f.validate_ok);
        println!("      \"tessellate_ok\": {},", f.tessellate_ok);
        println!("      \"triangle_count\": {},", f.triangle_count);
        println!("      \"watertight\": {},", f.watertight);
        println!("      \"secondary_edit_ok\": {},", f.secondary_edit_ok);
        println!(
            "      \"secondary_edit_kind\": {},",
            json_opt_str(f.secondary_edit_kind.as_deref())
        );
        println!("      \"offset_faces_ok\": {},", f.offset_faces_ok);
        println!("      \"shell_ok\": {},", f.shell_ok);
        println!("      \"roundtrip_ok\": {},", f.roundtrip_ok);
        println!(
            "      \"roundtrip_rel_vol_delta\": {},",
            json_opt_f64(f.roundtrip_rel_vol_delta)
        );
        println!(
            "      \"failure_cluster\": {},",
            json_opt_str(f.failure_cluster.as_deref())
        );
        println!(
            "      \"failure_clusters\": [{}],",
            clusters_json.join(", ")
        );
        println!(
            "      \"diagnostic\": {}",
            json_opt_str(f.diagnostic.as_deref())
        );
        println!("    }}{comma}");
    }
    println!("  ]");
    println!("}}");
}

// -----------------------------------------------------------------------------
// Self-authored deterministic synthetic STEP corpus generator (50 diverse files)
// -----------------------------------------------------------------------------

fn synth_box(w: f64, h: f64, d: f64) -> Result<Body, String> {
    extrude(
        &Profile::rectangle(w, h),
        Limit::offset(d * 0.5),
        Limit::offset(d * 0.5),
        Tolerance::default(),
    )
    .map_err(|e| format!("box({w},{h},{d}): {e}"))
}

fn synth_cylinder(r: f64, h: f64) -> Result<Body, String> {
    extrude(
        &Profile::circle(r),
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        Tolerance::default(),
    )
    .map_err(|e| format!("cylinder({r},{h}): {e}"))
}

fn synth_sphere_ball(radius: f64) -> Body {
    let centre = Point3::new(0.0, 0.0, 0.0);
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::for_scale(radius),
        sweep: None,
        shells: vec![Shell { faces: Vec::new() }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere { centre, radius }],
        curves: Vec::new(),
    };
    let vertex = EntityId::new(2);
    body.vertices.push(Vertex {
        id: vertex,
        point: Point3::new(radius, 0.0, 0.0),
        tolerance: body.tolerance,
    });
    body.curves.push(CurveDef::Circle {
        centre,
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    });
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance: body.tolerance,
    });
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge,
                    sense,
                }],
            }],
            domain: None,
            tolerance: body.tolerance,
        });
    }
    pcurve::fill_pcurves(&mut body);
    body
}

fn synth_hemisphere(radius: f64) -> Body {
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let tol = Tolerance::for_scale(radius);
    let v_eq = Vertex {
        id: EntityId::new(1),
        point: Point3::new(radius, 0.0, 0.0),
        tolerance: tol,
    };
    let eq_edge = Edge {
        id: EntityId::new(2),
        curve: CurveRef(0),
        vertices: [v_eq.id, v_eq.id],
        tolerance: tol,
    };
    let mut body = Body {
        id: EntityId::new(3),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            faces: vec![
                Face {
                    id: EntityId::new(10),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: eq_edge.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: tol,
                },
                Face {
                    id: EntityId::new(11),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: eq_edge.id,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: tol,
                },
            ],
        }],
        edges: vec![eq_edge],
        vertices: vec![v_eq],
        surfaces: vec![
            SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius),
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, -1.0),
            },
        ],
        curves: vec![CurveDef::circle(Point3::new(0.0, 0.0, 0.0), z_axis, radius)],
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut body);
    body
}

fn synth_torus(major: f64, minor: f64) -> Body {
    let centre = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let tolerance = Tolerance::for_scale(major + minor);
    let at = |u: f64, v: f64| -> Point3 {
        centre
            + Vector3::new(u.cos(), u.sin(), 0.0) * (major + minor * v.cos())
            + axis * (minor * v.sin())
    };
    let arc = |curve_centre: Point3,
               normal: Vector3,
               radius: f64,
               from: Point3,
               middle: Point3,
               to: Point3|
     -> CurveDef {
        let start = CurveDef::angle_of(curve_centre, normal, from);
        let end = CurveDef::angle_of(curve_centre, normal, to);
        let mut span = end - start;
        while span <= 0.0 {
            span += TAU;
        }
        let candidate = CurveDef::Circle {
            centre: curve_centre,
            normal,
            radius,
            start,
            span,
        };
        if candidate.point_at(0.5).distance(middle) <= radius * 1e-6 {
            candidate
        } else {
            CurveDef::Circle {
                centre: curve_centre,
                normal,
                radius,
                start,
                span: span - TAU,
            }
        }
    };
    let surface = SurfaceDef::torus(centre, axis, major, minor);
    let (turn, roll) = surface
        .invert(at(0.0, 0.0), None, 1e-9)
        .unwrap_or((0.0, 0.0));

    let mut body = Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell { faces: Vec::new() }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance,
    };

    let mut grid_v = [[EntityId::new(0); 4]; 2];
    for (vi, &v) in [0.0, PI].iter().enumerate() {
        for (ui, slot) in grid_v[vi].iter_mut().enumerate() {
            let u = ui as f64 * FRAC_PI_2;
            let id = EntityId::new(100 + (vi * 4 + ui) as u64);
            body.vertices.push(Vertex {
                id,
                point: at(u, v),
                tolerance,
            });
            *slot = id;
        }
    }

    let mut next_edge = 200u64;
    let mut push_edge = |curve: CurveDef, v0: EntityId, v1: EntityId| -> EntityId {
        let c_ref = CurveRef(body.curves.len());
        body.curves.push(curve);
        let id = EntityId::new(next_edge);
        next_edge += 1;
        body.edges.push(Edge {
            id,
            curve: c_ref,
            vertices: [v0, v1],
            tolerance,
        });
        id
    };

    let mut az_outer = [EntityId::new(0); 4];
    let mut az_inner = [EntityId::new(0); 4];
    for ui in 0..4 {
        let u0 = ui as f64 * FRAC_PI_2;
        let u1 = (ui + 1) as f64 * FRAC_PI_2;
        let um = 0.5 * (u0 + u1);
        let ui_next = (ui + 1) % 4;
        az_outer[ui] = push_edge(
            arc(
                centre,
                axis,
                major + minor,
                at(u0, 0.0),
                at(um, 0.0),
                at(u1, 0.0),
            ),
            grid_v[0][ui],
            grid_v[0][ui_next],
        );
        az_inner[ui] = push_edge(
            arc(
                centre,
                axis,
                major - minor,
                at(u0, PI),
                at(um, PI),
                at(u1, PI),
            ),
            grid_v[1][ui],
            grid_v[1][ui_next],
        );
    }

    let mut mer_top = [EntityId::new(0); 4];
    let mut mer_bot = [EntityId::new(0); 4];
    for ui in 0..4 {
        let u = ui as f64 * FRAC_PI_2;
        let m_centre = centre + Vector3::new(u.cos(), u.sin(), 0.0) * major;
        let m_normal = Vector3::new(-u.sin(), u.cos(), 0.0);
        mer_top[ui] = push_edge(
            arc(
                m_centre,
                m_normal,
                minor,
                at(u, 0.0),
                at(u, FRAC_PI_2),
                at(u, PI),
            ),
            grid_v[0][ui],
            grid_v[1][ui],
        );
        mer_bot[ui] = push_edge(
            arc(
                m_centre,
                m_normal,
                minor,
                at(u, PI),
                at(u, 3.0 * FRAC_PI_2),
                at(u, TAU),
            ),
            grid_v[1][ui],
            grid_v[0][ui],
        );
    }

    let mut next_face = 300u64;
    for ui in 0..4 {
        let ui_next = (ui + 1) % 4;
        let u0 = turn + ui as f64 * FRAC_PI_2;
        let u1 = u0 + FRAC_PI_2;
        body.shells[0].faces.push(Face {
            id: EntityId::new(next_face),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    Coedge {
                        edge: az_outer[ui],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_top[ui_next],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: az_inner[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_top[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
            }],
            domain: Some(Domain::new(u0, u1, roll, roll + PI)),
            tolerance,
        });
        next_face += 1;

        body.shells[0].faces.push(Face {
            id: EntityId::new(next_face),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    Coedge {
                        edge: az_inner[ui],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_bot[ui_next],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: az_outer[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_bot[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
            }],
            domain: Some(Domain::new(u0, u1, roll + PI, roll + TAU)),
            tolerance,
        });
        next_face += 1;
    }

    pcurve::fill_pcurves(&mut body);
    body
}

fn polygon_profile(pts: &[(f64, f64)]) -> Profile {
    let segs = (0..pts.len())
        .map(|i| {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % pts.len()];
            Segment::Line {
                from: Point2::new(x0, y0),
                to: Point2::new(x1, y1),
            }
        })
        .collect();
    Profile::from_segments(segs)
}

fn cw_circle_hole(cx: f64, cy: f64, radius: f64, sides: usize) -> Vec<Segment> {
    (0..sides)
        .map(|index| {
            let angle = |step: usize| {
                let turn = step as f64 / sides as f64 * TAU;
                Point2::new(cx + radius * turn.cos(), cy + radius * turn.sin())
            };
            Segment::Line {
                from: angle(sides - index),
                to: angle(sides - index - 1),
            }
        })
        .collect()
}

fn cw_rect_hole(cx: f64, cy: f64, w: f64, h: f64) -> Vec<Segment> {
    let hw = w * 0.5;
    let hh = h * 0.5;
    let pts = [
        Point2::new(cx - hw, cy - hh),
        Point2::new(cx - hw, cy + hh),
        Point2::new(cx + hw, cy + hh),
        Point2::new(cx + hw, cy - hh),
    ];
    (0..4)
        .map(|i| Segment::Line {
            from: pts[i],
            to: pts[(i + 1) % 4],
        })
        .collect()
}

fn rounded_square_profile(side: f64, radius: f64) -> Profile {
    let half = side * 0.5;
    let flat = half - radius;
    let arc = |centre: Point2, from: Point2, to: Point2| Segment::Arc {
        centre,
        radius,
        from,
        to,
        turn: Turn::Ccw,
    };
    let p = Point2::new;
    Profile::from_segments(vec![
        Segment::Line {
            from: p(-flat, -half),
            to: p(flat, -half),
        },
        arc(p(flat, -flat), p(flat, -half), p(half, -flat)),
        Segment::Line {
            from: p(half, -flat),
            to: p(half, flat),
        },
        arc(p(flat, flat), p(half, flat), p(flat, half)),
        Segment::Line {
            from: p(flat, half),
            to: p(-flat, half),
        },
        arc(p(-flat, flat), p(-flat, half), p(-half, flat)),
        Segment::Line {
            from: p(-half, flat),
            to: p(-half, -flat),
        },
        arc(p(-flat, -flat), p(-half, -flat), p(-flat, -half)),
    ])
}

fn rotated_square_profile(side: f64, angle_rad: f64) -> Profile {
    let h = side * 0.5;
    let corners = [(-h, -h), (h, -h), (h, h), (-h, h)];
    let (s, c) = angle_rad.sin_cos();
    let rot: Vec<(f64, f64)> = corners
        .iter()
        .map(|&(x, y)| (x * c - y * s, x * s + y * c))
        .collect();
    polygon_profile(&rot)
}

fn synth_nurbs_pillow(half: f64, rise: f64, center_weight: f64) -> Result<Body, String> {
    let patch = |bulge_sign: f64| -> Result<NurbsSurface, String> {
        let mut control = Vec::new();
        for i in 0..3 {
            let mut row = Vec::new();
            for j in 0..3 {
                let x = match i {
                    0 => -half,
                    2 => half,
                    _ => 0.0,
                };
                let y = match j {
                    0 => -half,
                    2 => half,
                    _ => 0.0,
                };
                let z = if i == 1 && j == 1 {
                    rise * bulge_sign
                } else {
                    0.0
                };
                row.push(Point3::new(x, y, z));
            }
            control.push(row);
        }
        let mut weights = vec![vec![1.0; 3]; 3];
        weights[1][1] = center_weight;
        NurbsSurface::new(
            2,
            2,
            control,
            weights,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .map_err(|e| format!("nurbs pillow: {e}"))
    };

    let mut builder = Builder::new();
    let corners = [
        Point3::new(-half, -half, 0.0),
        Point3::new(half, -half, 0.0),
        Point3::new(half, half, 0.0),
        Point3::new(-half, half, 0.0),
    ];
    let vertices: Vec<Vertex> = corners
        .iter()
        .map(|&pt| Vertex {
            id: builder.id(),
            point: pt,
            tolerance: Tolerance::default(),
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        curves.push(CurveDef::line(vertices[i].point, vertices[j].point));
        edges.push(Edge {
            id: builder.id(),
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[j].id],
            tolerance: Tolerance::default(),
        });
    }
    let forward: Vec<Coedge> = edges
        .iter()
        .map(|e| Coedge {
            edge: e.id,
            sense: Sense::Forward,
            pcurve: None,
        })
        .collect();
    let backward: Vec<Coedge> = edges
        .iter()
        .rev()
        .map(|e| Coedge {
            edge: e.id,
            sense: Sense::Reversed,
            pcurve: None,
        })
        .collect();
    let surfaces = vec![
        SurfaceDef::nurbs(patch(1.0)?),
        SurfaceDef::nurbs(patch(-1.0)?),
    ];
    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            faces: vec![
                Face {
                    id: builder.id(),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: forward,
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: builder.id(),
                    surface: SurfaceRef(1),
                    sense: Sense::Reversed,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: backward,
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

fn synth_bicubic_pillow(half: f64, rise: f64) -> Result<Body, String> {
    let patch = |sign: f64| -> Result<NurbsSurface, String> {
        let mut control = Vec::new();
        for i in 0..4 {
            let u = -half + (2.0 * half) * (i as f64 / 3.0);
            let mut row = Vec::new();
            for j in 0..4 {
                let v = -half + (2.0 * half) * (j as f64 / 3.0);
                let z = if (i == 1 || i == 2) && (j == 1 || j == 2) {
                    rise * sign
                } else {
                    0.0
                };
                row.push(Point3::new(u, v, z));
            }
            control.push(row);
        }
        NurbsSurface::new(
            3,
            3,
            control,
            vec![vec![1.0; 4]; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|e| format!("bicubic pillow: {e}"))
    };

    let mut builder = Builder::new();
    let corners = [
        Point3::new(-half, -half, 0.0),
        Point3::new(half, -half, 0.0),
        Point3::new(half, half, 0.0),
        Point3::new(-half, half, 0.0),
    ];
    let vertices: Vec<Vertex> = corners
        .iter()
        .map(|&pt| Vertex {
            id: builder.id(),
            point: pt,
            tolerance: Tolerance::default(),
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        curves.push(CurveDef::line(vertices[i].point, vertices[j].point));
        edges.push(Edge {
            id: builder.id(),
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[j].id],
            tolerance: Tolerance::default(),
        });
    }
    let forward: Vec<Coedge> = edges
        .iter()
        .map(|e| Coedge {
            edge: e.id,
            sense: Sense::Forward,
            pcurve: None,
        })
        .collect();
    let backward: Vec<Coedge> = edges
        .iter()
        .rev()
        .map(|e| Coedge {
            edge: e.id,
            sense: Sense::Reversed,
            pcurve: None,
        })
        .collect();
    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            faces: vec![
                Face {
                    id: builder.id(),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: forward,
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: builder.id(),
                    surface: SurfaceRef(1),
                    sense: Sense::Reversed,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: backward,
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![
            SurfaceDef::nurbs(patch(1.0)?),
            SurfaceDef::nurbs(patch(-1.0)?),
        ],
        curves,
        tolerance: Tolerance::default(),
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

fn plane_z(z: f64) -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, z),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    )
}

fn generate_synthetic_corpus(out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    ensure_synthetic_outside_repo(out_dir)?;
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;

    let tol = Tolerance::default();
    let xz_plane = plane_for(Axis::Z);
    let tilted_plane = Plane::new(
        Point3::new(3.0, -2.0, 5.0),
        Vector3::new(0.0, 0.5, 0.866_025_403_784_438_6),
        Vector3::new(1.0, 0.0, 0.0),
    );

    let mut single_bodies: Vec<(&str, Body)> = Vec::with_capacity(48);

    // 1. Boxes (4)
    single_bodies.push(("01_box_unit.step", synth_box(10.0, 10.0, 10.0)?));
    single_bodies.push(("02_box_rectangular.step", synth_box(40.0, 20.0, 8.0)?));
    single_bodies.push(("03_box_thin_plate.step", synth_box(60.0, 30.0, 1.5)?));
    single_bodies.push((
        "04_box_tilted_plane.step",
        extrude_on(
            &Profile::rectangle(16.0, 12.0),
            tilted_plane,
            Limit::offset(5.0),
            Limit::offset(5.0),
            tol,
        )
        .map_err(|e| format!("tilted box: {e}"))?,
    ));

    // 2. Cylinders (4)
    single_bodies.push(("05_cylinder_standard.step", synth_cylinder(8.0, 20.0)?));
    single_bodies.push(("06_cylinder_slender.step", synth_cylinder(1.5, 40.0)?));
    single_bodies.push(("07_cylinder_disk.step", synth_cylinder(25.0, 3.0)?));
    single_bodies.push((
        "08_cylinder_tilted.step",
        extrude_on(
            &Profile::circle(6.0),
            tilted_plane,
            Limit::offset(9.0),
            Limit::offset(9.0),
            tol,
        )
        .map_err(|e| format!("tilted cylinder: {e}"))?,
    ));

    // 3. Cones (3)
    let cone_frustum = polygon_profile(&[(1.0, 0.0), (10.0, 0.0), (4.0, 15.0), (1.0, 15.0)]);
    single_bodies.push((
        "09_cone_revolve_frustum.step",
        revolve(&cone_frustum, xz_plane, Axis::Z, tol).map_err(|e| format!("cone1: {e}"))?,
    ));
    let steep_cone = polygon_profile(&[(0.8, 0.0), (12.0, 0.0), (1.2, 24.0), (0.8, 24.0)]);
    single_bodies.push((
        "10_cone_steep_frustum.step",
        revolve(&steep_cone, xz_plane, Axis::Z, tol).map_err(|e| format!("cone2: {e}"))?,
    ));
    let bicone = polygon_profile(&[
        (2.0, 0.0),
        (8.0, 0.0),
        (11.0, 6.0),
        (5.0, 14.0),
        (2.0, 14.0),
    ]);
    single_bodies.push((
        "11_cone_double_taper.step",
        revolve(&bicone, xz_plane, Axis::Z, tol).map_err(|e| format!("cone3: {e}"))?,
    ));

    // 4. Spheres (3)
    single_bodies.push(("12_sphere_ball_r10.step", synth_sphere_ball(10.0)));
    single_bodies.push(("13_sphere_ball_r25.step", synth_sphere_ball(25.0)));
    single_bodies.push(("14_sphere_hemisphere_r8.step", synth_hemisphere(8.0)));

    // 5. Tori (3)
    single_bodies.push(("15_torus_ring_10_3.step", synth_torus(10.0, 3.0)));
    single_bodies.push(("16_torus_thick_8_3p5.step", synth_torus(8.0, 3.5)));
    single_bodies.push(("17_torus_slender_20_2.step", synth_torus(20.0, 2.0)));

    // 6. Revolves (4)
    single_bodies.push((
        "18_revolve_annular_ring.step",
        revolve(&ring_profile(5.0, 12.0, 12.0, 10.0), xz_plane, Axis::Z, tol)
            .map_err(|e| format!("revolve ring: {e}"))?,
    ));
    let stepped_bushing = polygon_profile(&[
        (3.0, 0.0),
        (10.0, 0.0),
        (10.0, 3.0),
        (6.0, 3.0),
        (6.0, 12.0),
        (3.0, 12.0),
    ]);
    single_bodies.push((
        "19_revolve_stepped_bushing.step",
        revolve(&stepped_bushing, xz_plane, Axis::Z, tol)
            .map_err(|e| format!("revolve bushing: {e}"))?,
    ));
    let flanged_collar = polygon_profile(&[
        (4.0, 0.0),
        (8.0, 0.0),
        (8.0, 5.0),
        (14.0, 5.0),
        (14.0, 8.0),
        (8.0, 8.0),
        (8.0, 13.0),
        (4.0, 13.0),
    ]);
    single_bodies.push((
        "20_revolve_flanged_collar.step",
        revolve(&flanged_collar, xz_plane, Axis::Z, tol)
            .map_err(|e| format!("revolve collar: {e}"))?,
    ));
    let pulley = polygon_profile(&[
        (3.0, 0.0),
        (12.0, 0.0),
        (12.0, 2.0),
        (9.0, 5.0),
        (12.0, 8.0),
        (12.0, 10.0),
        (3.0, 10.0),
    ]);
    single_bodies.push((
        "21_revolve_grooved_pulley.step",
        revolve(&pulley, xz_plane, Axis::Z, tol).map_err(|e| format!("revolve pulley: {e}"))?,
    ));

    // 7. Lofts (4)
    single_bodies.push((
        "22_loft_two_section_frustum.step",
        loft_sections(
            &[
                LoftSection::new(Profile::rectangle(12.0, 12.0), plane_z(0.0)),
                LoftSection::new(Profile::rectangle(6.0, 8.0), plane_z(15.0)),
            ],
            tol,
        )
        .map_err(|e| format!("loft1: {e}"))?,
    ));
    single_bodies.push((
        "23_loft_three_section_bulge.step",
        loft_sections(
            &[
                LoftSection::new(Profile::rectangle(8.0, 8.0), plane_z(0.0)),
                LoftSection::new(Profile::rectangle(14.0, 12.0), plane_z(10.0)),
                LoftSection::new(Profile::rectangle(8.0, 8.0), plane_z(20.0)),
            ],
            tol,
        )
        .map_err(|e| format!("loft2: {e}"))?,
    ));
    single_bodies.push((
        "24_loft_twisted_square.step",
        loft_sections(
            &[
                LoftSection::new(rotated_square_profile(10.0, 0.0), plane_z(0.0)),
                LoftSection::new(rotated_square_profile(10.0, 0.3), plane_z(8.0)),
                LoftSection::new(rotated_square_profile(10.0, 0.6), plane_z(16.0)),
                LoftSection::new(rotated_square_profile(10.0, 0.9), plane_z(24.0)),
            ],
            tol,
        )
        .map_err(|e| format!("loft3: {e}"))?,
    ));
    single_bodies.push((
        "25_loft_rounded_tangent.step",
        loft_sections_with_options(
            &[
                LoftSection::new(rounded_square_profile(12.0, 2.0), plane_z(0.0)),
                LoftSection::new(rounded_square_profile(8.0, 1.5), plane_z(16.0)),
            ],
            LoftOptions {
                start_tangent: Some(Vector3::new(0.0, 0.0, 1.0)),
                end_tangent: Some(Vector3::new(0.0, 0.0, 1.0)),
                start_magnitude: 5.0,
                end_magnitude: 5.0,
            },
            tol,
        )
        .map_err(|e| format!("loft4: {e}"))?,
    ));

    // 8. Sweeps (4)
    single_bodies.push((
        "26_sweep_z_polyline.step",
        sweep_along(
            &Profile::rectangle(4.0, 4.0),
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(15.0, 0.0, 0.0),
                Point3::new(15.0, 15.0, 0.0),
                Point3::new(30.0, 15.0, 0.0),
            ],
            Vector3::new(0.0, 0.0, 1.0),
            tol,
        )
        .map_err(|e| format!("sweep1: {e}"))?,
    ));
    single_bodies.push((
        "27_sweep_l_polyline.step",
        sweep_along(
            &Profile::rectangle(6.0, 3.0),
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(20.0, 0.0, 0.0),
                Point3::new(20.0, 20.0, 0.0),
            ],
            Vector3::new(0.0, 0.0, 1.0),
            tol,
        )
        .map_err(|e| format!("sweep2: {e}"))?,
    ));
    let cubic_spine = CurveDef::Nurbs(
        NurbsCurve::new(
            3,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 6.0, 8.0),
                Point3::new(8.0, -4.0, 16.0),
                Point3::new(8.0, 0.0, 24.0),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|e| format!("cubic spine: {e}"))?,
    );
    single_bodies.push((
        "28_sweep_curved_nurbs_spine.step",
        sweep_along_curve(
            &rounded_square_profile(4.0, 0.8),
            &cubic_spine,
            SweepOptions::default(),
            tol,
        )
        .map_err(|e| format!("sweep3: {e}"))?,
    ));
    let twist_guide = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            vec![
                Point3::new(3.0, 0.0, 0.0),
                Point3::new(3.0, 3.0, 7.5),
                Point3::new(0.0, 3.0, 15.0),
            ],
            vec![1.0, FRAC_1_SQRT_2, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .map_err(|e| format!("guide curve: {e}"))?,
    );
    let line_spine = CurveDef::Line {
        origin: Point3::new(0.0, 0.0, 0.0),
        direction: Vector3::new(0.0, 0.0, 1.0),
        length: 15.0,
    };
    single_bodies.push((
        "29_sweep_with_guide_twist.step",
        sweep_with_guides(
            &Profile::circle(1.5),
            &line_spine,
            &[twist_guide],
            Tolerance::for_scale(15.0),
        )
        .map_err(|e| format!("sweep4: {e}"))?,
    ));

    // 9. Multi-hole plates (4)
    single_bodies.push((
        "30_plate_one_hole.step",
        extrude(
            &Profile::rectangle(24.0, 24.0).with_holes(vec![cw_circle_hole(0.0, 0.0, 4.0, 16)]),
            Limit::offset(2.0),
            Limit::offset(2.0),
            tol,
        )
        .map_err(|e| format!("plate1: {e}"))?,
    ));
    single_bodies.push((
        "31_plate_four_holes.step",
        extrude(
            &Profile::rectangle(30.0, 30.0).with_holes(vec![
                cw_circle_hole(-8.0, -8.0, 2.5, 12),
                cw_circle_hole(8.0, -8.0, 2.5, 12),
                cw_circle_hole(8.0, 8.0, 2.5, 12),
                cw_circle_hole(-8.0, 8.0, 2.5, 12),
            ]),
            Limit::offset(2.5),
            Limit::offset(2.5),
            tol,
        )
        .map_err(|e| format!("plate4: {e}"))?,
    ));
    let eight_holes: Vec<Vec<Segment>> = (0..8)
        .map(|i| {
            let a = i as f64 * TAU / 8.0;
            cw_circle_hole(14.0 * a.cos(), 14.0 * a.sin(), 2.0, 12)
        })
        .collect();
    single_bodies.push((
        "32_plate_eight_holes.step",
        extrude(
            &Profile::rectangle(40.0, 40.0).with_holes(eight_holes),
            Limit::offset(3.0),
            Limit::offset(3.0),
            tol,
        )
        .map_err(|e| format!("plate8: {e}"))?,
    ));
    single_bodies.push((
        "33_plate_slotted_cutouts.step",
        extrude(
            &Profile::rectangle(40.0, 24.0).with_holes(vec![
                cw_rect_hole(-9.0, 0.0, 8.0, 10.0),
                cw_rect_hole(9.0, 0.0, 8.0, 10.0),
            ]),
            Limit::offset(2.0),
            Limit::offset(2.0),
            tol,
        )
        .map_err(|e| format!("plate slots: {e}"))?,
    ));

    // 10. Boolean combinations (4)
    let base_a = synth_box(16.0, 16.0, 12.0)?;
    let shifted_b = extrude_on(
        &Profile::rectangle(12.0, 12.0),
        Plane::new(
            Point3::new(6.0, 6.0, 3.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(6.0),
        Limit::offset(6.0),
        tol,
    )
    .map_err(|e| format!("bool shifted: {e}"))?;
    single_bodies.push((
        "34_bool_union_boxes.step",
        combine_bodies(&base_a, &shifted_b, BooleanOperation::Union, tol)
            .map_err(|e| format!("bool union: {e}"))?,
    ));
    let l_bracket = combine_bodies(&base_a, &shifted_b, BooleanOperation::Removal, tol)
        .map_err(|e| format!("bool cut: {e}"))?;
    single_bodies.push(("35_bool_cut_l_block.step", l_bracket.clone()));
    single_bodies.push((
        "36_bool_intersect_boxes.step",
        combine_bodies(&base_a, &shifted_b, BooleanOperation::Intersection, tol)
            .map_err(|e| format!("bool intersect: {e}"))?,
    ));
    single_bodies.push((
        "37_bool_box_with_rod_boss.step",
        union_through_rod(&base_a, Rod::new(Hole::at(0.0, 0.0, 3.0), -10.0, 10.0))
            .map_err(|e| format!("union rod: {e}"))?,
    ));

    // 11. Filleted & chamfered brackets (4)
    let fbox = synth_box(20.0, 14.0, 10.0)?;
    let one_edge = fbox.edges[0].id;
    single_bodies.push((
        "38_fillet_box_one_edge.step",
        fillet_edges(&fbox, &[one_edge], 1.5, tol)
            .map_err(|e| format!("fillet1: {e}"))?
            .body,
    ));
    let vert_edges: Vec<EntityId> = fbox
        .edges
        .iter()
        .filter(|e| {
            let p0 = fbox.vertex(e.vertices[0]).map(|v| v.point);
            let p1 = fbox.vertex(e.vertices[1]).map(|v| v.point);
            matches!((p0, p1), (Some(a), Some(b)) if (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6)
        })
        .map(|e| e.id)
        .collect();
    single_bodies.push((
        "39_fillet_box_four_edges.step",
        fillet_edges(&fbox, &vert_edges, 2.0, tol)
            .map_err(|e| format!("fillet4: {e}"))?
            .body,
    ));
    let l_profile = polygon_profile(&[
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 6.0),
        (6.0, 6.0),
        (6.0, 20.0),
        (0.0, 20.0),
    ]);
    let l_extruded = extrude(&l_profile, Limit::offset(5.0), Limit::offset(5.0), tol)
        .map_err(|e| format!("l_extruded: {e}"))?;
    let concave_edge = l_extruded
        .edges
        .iter()
        .find(|e| {
            let p0 = l_extruded.vertex(e.vertices[0]).map(|v| v.point);
            let p1 = l_extruded.vertex(e.vertices[1]).map(|v| v.point);
            matches!((p0, p1), (Some(a), Some(b))
                if (a.x - 6.0).abs() < 1e-6
                    && (a.y - 6.0).abs() < 1e-6
                    && (b.x - 6.0).abs() < 1e-6
                    && (b.y - 6.0).abs() < 1e-6)
        })
        .map(|e| e.id)
        .ok_or_else(|| "missing concave edge on L-bracket".to_string())?;
    single_bodies.push((
        "40_fillet_l_bracket.step",
        fillet_edges(&l_extruded, &[concave_edge], 1.5, tol)
            .map_err(|e| format!("fillet bracket: {e}"))?
            .body,
    ));
    single_bodies.push((
        "41_chamfer_box_edge.step",
        chamfer_edges(&fbox, &[one_edge], 1.5, tol)
            .map_err(|e| format!("chamfer: {e}"))?
            .body,
    ));

    // 12. Shelled boxes & cylinders (3)
    let shell_src = synth_box(24.0, 18.0, 12.0)?;
    single_bodies.push((
        "42_shell_box_open_top.step",
        shell(
            &shell_src,
            &ShellParams {
                id: "open_top".to_owned(),
                wall: 1.5,
                open: Some("top".to_owned()),
            },
            tol,
        )
        .map_err(|e| format!("shell open top: {e}"))?,
    ));
    single_bodies.push((
        "43_shell_box_closed_hollow.step",
        shell(
            &shell_src,
            &ShellParams {
                id: "closed_hollow".to_owned(),
                wall: 2.0,
                open: None,
            },
            tol,
        )
        .map_err(|e| format!("shell closed: {e}"))?,
    ));
    let cyl_src = synth_cylinder(10.0, 16.0)?;
    single_bodies.push((
        "44_shell_cylinder_cup.step",
        shell(
            &cyl_src,
            &ShellParams {
                id: "cyl_cup".to_owned(),
                wall: 1.5,
                open: Some("top".to_owned()),
            },
            tol,
        )
        .map_err(|e| format!("shell cyl cup: {e}"))?,
    ));

    // 13. Rational / polynomial NURBS (4)
    single_bodies.push((
        "45_nurbs_poly_pillow.step",
        synth_nurbs_pillow(6.0, 3.0, 1.0)?,
    ));
    single_bodies.push((
        "46_nurbs_rational_pillow.step",
        synth_nurbs_pillow(6.0, 3.0, 2.2)?,
    ));
    single_bodies.push((
        "47_nurbs_bicubic_pillow.step",
        synth_bicubic_pillow(8.0, 3.5)?,
    ));
    let mut nurbs_edge_box = synth_box(20.0, 10.0, 10.0)?;
    let (v0_id, v1_id, curve_ref) = (
        nurbs_edge_box.edges[0].vertices[0],
        nurbs_edge_box.edges[0].vertices[1],
        nurbs_edge_box.edges[0].curve,
    );
    let p0 = nurbs_edge_box
        .vertex(v0_id)
        .map_or(Point3::new(0.0, 0.0, 0.0), |v| v.point);
    let p1 = nurbs_edge_box
        .vertex(v1_id)
        .map_or(Point3::new(1.0, 0.0, 0.0), |v| v.point);
    let mid = Point3::new(
        0.5 * (p0.x + p1.x),
        0.5 * (p0.y + p1.y),
        0.5 * (p0.z + p1.z),
    );
    let rat_curve = NurbsCurve::new(
        2,
        vec![p0, mid, p1],
        vec![1.0, 1.5, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .map_err(|e| format!("rat edge curve: {e}"))?;
    nurbs_edge_box.curves[curve_ref.0] = CurveDef::Nurbs(rat_curve);
    single_bodies.push(("48_nurbs_rational_edge_box.step", nurbs_edge_box));

    let mut written_paths = Vec::with_capacity(52);
    for (filename, body) in &single_bodies {
        let out_path = out_dir.join(filename);
        write_step(&out_path, body, Unit::Millimetre)
            .map_err(|e| format!("write_step({filename}): {e}"))?;
        written_paths.push(out_path);
    }

    // 14. Multi-body assemblies (4 files -> 52 total synthetic STEP files)
    let asm_plate = synth_box(30.0, 20.0, 4.0)?;
    let asm_pin = synth_cylinder(3.0, 12.0)?;
    let asm_filleted = single_bodies
        .iter()
        .find(|(n, _)| *n == "38_fillet_box_one_edge.step")
        .map(|(_, b)| b.clone())
        .ok_or_else(|| "missing filleted part".to_string())?;

    let asm1 = StepExportAssembly {
        name: "synth_plate_pin_asm".to_owned(),
        unit: Unit::Millimetre,
        parts: vec![
            StepPartSpec {
                name: "base_plate".to_owned(),
                body: asm_plate.clone(),
                color_rgb: Some([0.2, 0.45, 0.85]),
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepPartSpec {
                name: "dowel_pin".to_owned(),
                body: asm_pin.clone(),
                color_rgb: Some([0.9, 0.3, 0.15]),
                placements: vec![
                    OccurrencePlacement {
                        x: 10.0,
                        y: 5.0,
                        z: 4.0,
                        spin: 0.0,
                        tilt: 0.0,
                        roll: 0.0,
                    },
                    OccurrencePlacement {
                        x: -10.0,
                        y: -5.0,
                        z: 4.0,
                        spin: 0.0,
                        tilt: 0.0,
                        roll: 0.0,
                    },
                ],
            },
        ],
    };
    let p49 = out_dir.join("49_asm_two_part_plate_pins.step");
    write_step_assembly(&p49, &asm1).map_err(|e| format!("write_step_assembly(49): {e}"))?;
    written_paths.push(p49);

    let asm2 = StepExportAssembly {
        name: "synth_three_part_bracket_asm".to_owned(),
        unit: Unit::Millimetre,
        parts: vec![
            StepPartSpec {
                name: "plate".to_owned(),
                body: asm_plate.clone(),
                color_rgb: Some([0.3, 0.6, 0.4]),
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepPartSpec {
                name: "filleted_block".to_owned(),
                body: asm_filleted,
                color_rgb: Some([0.7, 0.5, 0.2]),
                placements: vec![OccurrencePlacement {
                    x: 25.0,
                    y: 0.0,
                    z: 2.0,
                    spin: 90.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
            StepPartSpec {
                name: "guide_pin".to_owned(),
                body: asm_pin.clone(),
                color_rgb: Some([0.85, 0.2, 0.2]),
                placements: vec![OccurrencePlacement {
                    x: -20.0,
                    y: 10.0,
                    z: 0.0,
                    spin: 0.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
        ],
    };
    let p50 = out_dir.join("50_asm_three_part_bracket.step");
    write_step_assembly(&p50, &asm2).map_err(|e| format!("write_step_assembly(50): {e}"))?;
    written_paths.push(p50);

    let sub_cluster = StepAssemblyNode::SubAssembly {
        name: "pin_pair".to_owned(),
        children: vec![StepAssemblyChild {
            node: StepAssemblyNode::Part {
                name: "pin".to_owned(),
                body: Box::new(asm_pin.clone()),
                color_rgb: Some([0.8, 0.25, 0.2]),
            },
            placements: vec![
                OccurrencePlacement {
                    x: 5.0,
                    y: 0.0,
                    z: 2.0,
                    spin: 15.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
                OccurrencePlacement {
                    x: -5.0,
                    y: 0.0,
                    z: 2.0,
                    spin: -15.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
            ],
        }],
    };
    let nested_2 = StepNestedAssembly {
        name: "synth_nested_two_level".to_owned(),
        unit: Unit::Millimetre,
        children: vec![
            StepAssemblyChild {
                node: StepAssemblyNode::Part {
                    name: "carrier_plate".to_owned(),
                    body: Box::new(asm_plate.clone()),
                    color_rgb: Some([0.2, 0.4, 0.8]),
                },
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepAssemblyChild {
                node: sub_cluster.clone(),
                placements: vec![OccurrencePlacement {
                    x: 15.0,
                    y: 10.0,
                    z: 0.0,
                    spin: 45.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
        ],
    };
    let p51 = out_dir.join("51_asm_nested_two_level.step");
    write_step_nested_assembly(&p51, &nested_2)
        .map_err(|e| format!("write_step_nested_assembly(51): {e}"))?;
    written_paths.push(p51);

    let module_sub = StepAssemblyNode::SubAssembly {
        name: "module_unit".to_owned(),
        children: vec![
            StepAssemblyChild {
                node: StepAssemblyNode::Part {
                    name: "base".to_owned(),
                    body: Box::new(asm_plate),
                    color_rgb: Some([0.25, 0.5, 0.75]),
                },
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepAssemblyChild {
                node: sub_cluster,
                placements: vec![OccurrencePlacement {
                    x: 8.0,
                    y: 0.0,
                    z: 2.0,
                    spin: 90.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
        ],
    };
    let nested_3 = StepNestedAssembly {
        name: "synth_nested_three_level".to_owned(),
        unit: Unit::Millimetre,
        children: vec![StepAssemblyChild {
            node: module_sub,
            placements: vec![
                OccurrencePlacement {
                    x: 60.0,
                    y: 0.0,
                    z: 0.0,
                    spin: 0.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
                OccurrencePlacement {
                    x: 0.0,
                    y: 60.0,
                    z: 5.0,
                    spin: 90.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
            ],
        }],
    };
    let p52 = out_dir.join("52_asm_nested_three_level.step");
    write_step_nested_assembly(&p52, &nested_3)
        .map_err(|e| format!("write_step_nested_assembly(52): {e}"))?;
    written_paths.push(p52);

    Ok(written_paths)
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
