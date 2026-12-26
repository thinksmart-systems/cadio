//! 110-case dirty-STEP regression corpus (`>= 105` cases across all 10 categories, `11` per
//! category) + end-to-end STEP import -> curved secondary fillet -> STEP re-export closure for
//! `fixtures/exchange/bored-bspline-cap.step` and `fixtures/exchange/single_solid.step`.

#[path = "../../examples/step_corpus_bench/dirty_corpus/mod.rs"]
mod dirty_corpus;

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use cadio_exchange::step::{
    read_assembly_with_report, read_step, read_step_with_report, write_step,
};
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::error::KernelError;
use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{BodyKind, Point3, SurfaceDef, Unit};

use dirty_corpus::{DirtyCase, DirtyCategory, DirtyExpectation, generate_dirty_corpus};

static DIR_SEQ: AtomicU64 = AtomicU64::new(0);

/// RAII temporary directory inside `std::env::temp_dir()`, removed on drop (never inside repo).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "cadio-dirty-step-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create TempDir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CategoryScore {
    total: usize,
    recoverable: usize,
    negative: usize,
    passed: usize,
    panics: usize,
}

fn verify_occt_solid_readback(
    path: &Path,
    cadio_vol: f64,
    label: &str,
    vol_tol_rel: f64,
) -> Result<(), String> {
    let Some(reader) = std::env::var_os("CADIO_STEP_READER") else {
        return Ok(());
    };
    let out = std::process::Command::new(&reader)
        .arg(path)
        .arg("--measure-solids")
        .output()
        .map_err(|e| format!("{label}: failed to invoke CADIO_STEP_READER: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(format!(
            "{label}: OCCT rejected STEP re-export {}:\nstdout: {stdout}\nstderr: {stderr}",
            path.display()
        ));
    }
    let solid_vols: Vec<f64> = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("SOLID "))
        .filter_map(|rest| rest.split_whitespace().nth(12))
        .filter_map(|s| s.parse::<f64>().ok())
        .collect();
    if solid_vols.is_empty() {
        return Err(format!(
            "{label}: OCCT returned no SOLID volume lines for {}:\nstdout: {stdout}",
            path.display()
        ));
    }
    let occt_vol: f64 = solid_vols.iter().sum();
    let rel = (occt_vol - cadio_vol).abs() / cadio_vol.abs().max(1.0);
    if rel > vol_tol_rel {
        return Err(format!(
            "{label}: OCCT volume {occt_vol:.6} vs Cadio {cadio_vol:.6} (rel {rel:.6} > {vol_tol_rel})"
        ));
    }
    Ok(())
}

fn evaluate_dirty_case(case: &DirtyCase, tmp_dir: &Path, run_occt: bool) -> Result<(), String> {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        evaluate_dirty_case_inner(case, tmp_dir, run_occt)
    }));
    match outcome {
        Ok(res) => res,
        Err(_) => Err(format!("PANIC while evaluating {}", case.id)),
    }
}

fn evaluate_dirty_case_inner(
    case: &DirtyCase,
    tmp_dir: &Path,
    run_occt: bool,
) -> Result<(), String> {
    let heal_opts = HealOptions::industrial();
    match &case.expectation {
        DirtyExpectation::RecoverableSolid {
            expected_vol,
            vol_tol_rel,
            expect_pre_open,
            expect_pre_inverted,
            expect_pre_sliver,
            expect_pre_missing_pcurves,
            expect_pre_degenerate,
        } => {
            let (body, _report) = read_step_with_report(&case.path)
                .map_err(|e| format!("{}: import failed: {e}", case.id))?;
            let (healed, hrep) = heal_body(&body, heal_opts)
                .map_err(|e| format!("{}: heal failed: {e}", case.id))?;
            if *expect_pre_open && hrep.pre_check.open_edges == 0 {
                return Err(format!(
                    "{}: expected pre_check.open_edges > 0, got {:?}",
                    case.id, hrep.pre_check
                ));
            }
            if *expect_pre_inverted && hrep.pre_check.inverted_faces == 0 {
                return Err(format!(
                    "{}: expected pre_check.inverted_faces > 0, got {:?}",
                    case.id, hrep.pre_check
                ));
            }
            if *expect_pre_sliver && hrep.pre_check.sliver_faces == 0 {
                return Err(format!(
                    "{}: expected pre_check.sliver_faces > 0, got {:?}",
                    case.id, hrep.pre_check
                ));
            }
            if *expect_pre_missing_pcurves && hrep.pre_check.missing_pcurves == 0 {
                return Err(format!(
                    "{}: expected pre_check.missing_pcurves > 0, got {:?}",
                    case.id, hrep.pre_check
                ));
            }
            if *expect_pre_degenerate && hrep.pre_check.degenerate_edges == 0 {
                return Err(format!(
                    "{}: expected pre_check.degenerate_edges > 0, got {:?}",
                    case.id, hrep.pre_check
                ));
            }
            if hrep.post_check.open_edges != 0
                || hrep.post_check.inverted_faces != 0
                || hrep.post_check.sliver_faces != 0
                || hrep.post_check.degenerate_edges != 0
                || hrep.post_check.missing_pcurves != 0
                || hrep.post_check.divergent_pcurves != 0
            {
                return Err(format!(
                    "{}: residual defects after heal: {:?}",
                    case.id, hrep.post_check
                ));
            }
            validate(&healed)
                .map_err(|e| format!("{}: validate failed: {}", case.id, e.check()))?;
            let mesh = tessellate(&healed, healed.tolerance)
                .map_err(|e| format!("{}: tessellate failed: {e}", case.id))?;
            if !is_closed(&mesh) {
                return Err(format!("{}: healed mesh is not watertight", case.id));
            }
            let vol = mass::volume(&healed);
            if let Some(exp) = expected_vol {
                let rel = (vol - exp).abs() / exp.abs().max(1.0);
                if rel > *vol_tol_rel {
                    return Err(format!(
                        "{}: volume {vol:.4} vs expected {exp:.4} (rel {rel:.7} > {vol_tol_rel})",
                        case.id
                    ));
                }
            }
            // Round-trip healed body through STEP write -> read (and independent OCCT check on pass 1).
            let rt_path = tmp_dir.join(format!("{}_rt.step", case.id.replace('/', "_")));
            write_step(&rt_path, &healed, Unit::Millimetre)
                .map_err(|e| format!("{}: write_step failed: {e}", case.id))?;
            if run_occt {
                verify_occt_solid_readback(&rt_path, vol, &case.id, 1e-3)?;
            }
            let (back, _) = read_step(&rt_path)
                .map_err(|e| format!("{}: round-trip read_step failed: {e}", case.id))?;
            validate(&back)
                .map_err(|e| format!("{}: round-trip validate failed: {}", case.id, e.check()))?;
            let vol_rt = mass::volume(&back);
            if (vol_rt - vol).abs() / vol.abs().max(1.0) > 1e-2 {
                return Err(format!(
                    "{}: round-trip volume drift {vol_rt:.4} vs {vol:.4}",
                    case.id
                ));
            }
            Ok(())
        }
        DirtyExpectation::RecoverableSurfaceCurveFallback { expected_vol } => {
            let (body, report) = read_step_with_report(&case.path)
                .map_err(|e| format!("{}: import failed: {e}", case.id))?;
            let has_fallback_log = report.diagnostic.warnings.iter().any(|w| {
                w.contains("SURFACE_CURVE") && w.contains("falling back to 3D edge curve")
            });
            if !has_fallback_log {
                return Err(format!(
                    "{}: missing SURFACE_CURVE PCURVE fallback warning in {:?}",
                    case.id, report.diagnostic.warnings
                ));
            }
            let (healed, hrep) = heal_body(&body, heal_opts)
                .map_err(|e| format!("{}: heal failed: {e}", case.id))?;
            if hrep.post_check.open_edges != 0
                || hrep.post_check.inverted_faces != 0
                || hrep.post_check.sliver_faces != 0
                || hrep.post_check.degenerate_edges != 0
                || hrep.post_check.divergent_pcurves != 0
                || hrep.post_check.missing_pcurves != 0
            {
                return Err(format!(
                    "{}: residual defects after SURFACE_CURVE fallback heal: {:?}",
                    case.id, hrep.post_check
                ));
            }
            validate(&healed)
                .map_err(|e| format!("{}: validate failed: {}", case.id, e.check()))?;
            let mesh = tessellate(&healed, healed.tolerance)
                .map_err(|e| format!("{}: tessellate failed: {e}", case.id))?;
            if !is_closed(&mesh) {
                return Err(format!("{}: healed mesh not watertight", case.id));
            }
            let vol = mass::volume(&healed);
            let rel = (vol - expected_vol).abs() / expected_vol.abs().max(1.0);
            if rel > 2e-2 {
                return Err(format!(
                    "{}: volume {vol:.4} vs expected {expected_vol:.4}",
                    case.id
                ));
            }
            let rt_path = tmp_dir.join(format!("{}_rt.step", case.id.replace('/', "_")));
            write_step(&rt_path, &healed, Unit::Millimetre)
                .map_err(|e| format!("{}: write_step failed: {e}", case.id))?;
            if run_occt {
                verify_occt_solid_readback(&rt_path, vol, &case.id, 1e-3)?;
            }
            let (back, _) = read_step(&rt_path)
                .map_err(|e| format!("{}: round-trip read_step failed: {e}", case.id))?;
            validate(&back)
                .map_err(|e| format!("{}: round-trip validate failed: {}", case.id, e.check()))?;
            Ok(())
        }
        DirtyExpectation::RecoverableWire { min_edges } => {
            let (body, _report) = read_step_with_report(&case.path)
                .map_err(|e| format!("{}: wire import failed: {e}", case.id))?;
            if body.kind != BodyKind::Wire {
                return Err(format!("{}: expected Wire, got {:?}", case.id, body.kind));
            }
            if body.edges.len() < *min_edges {
                return Err(format!(
                    "{}: expected >= {min_edges} wire edges, got {}",
                    case.id,
                    body.edges.len()
                ));
            }
            validate(&body)
                .map_err(|e| format!("{}: wire validate failed: {}", case.id, e.check()))?;
            Ok(())
        }
        DirtyExpectation::RecoverableAssembly {
            expected_instances,
            expected_total_vol,
            expected_placements,
        } => {
            let (asm, _report) = read_assembly_with_report(&case.path)
                .map_err(|e| format!("{}: assembly import failed: {e}", case.id))?;
            if asm.instances.len() != *expected_instances {
                return Err(format!(
                    "{}: expected {expected_instances} instances, got {}",
                    case.id,
                    asm.instances.len()
                ));
            }
            let mut total_vol = 0.0;
            for (idx, inst) in asm.instances.iter().enumerate() {
                validate(&inst.body).map_err(|e| {
                    format!(
                        "{}: instance[{idx}] validate failed: {}",
                        case.id,
                        e.check()
                    )
                })?;
                total_vol += mass::volume(&inst.body);
            }
            let rel = (total_vol - expected_total_vol).abs() / expected_total_vol.abs().max(1.0);
            if rel > 2e-2 {
                return Err(format!(
                    "{}: assembly total volume {total_vol:.4} vs expected {expected_total_vol:.4}",
                    case.id
                ));
            }
            for (exp_name, [ex, ey, ez]) in expected_placements {
                let Some(inst) = asm.instances.iter().find(|i| i.name == *exp_name) else {
                    return Err(format!(
                        "{}: missing expected instance `{exp_name}` (got {:?})",
                        case.id,
                        asm.instances.iter().map(|i| &i.name).collect::<Vec<_>>()
                    ));
                };
                let dx = (inst.placement.x - ex).abs();
                let dy = (inst.placement.y - ey).abs();
                let dz = (inst.placement.z - ez).abs();
                if dx > 1e-6 || dy > 1e-6 || dz > 1e-6 {
                    return Err(format!(
                        "{}: instance `{exp_name}` placement ({:.6}, {:.6}, {:.6}) != expected ({ex:.6}, {ey:.6}, {ez:.6})",
                        case.id, inst.placement.x, inst.placement.y, inst.placement.z
                    ));
                }
            }
            Ok(())
        }
        DirtyExpectation::UnrecoverableRefusal => {
            let r_part = read_step_with_report(&case.path);
            let r_asm = read_assembly_with_report(&case.path);
            if r_part.is_ok() || r_asm.is_ok() {
                return Err(format!(
                    "{}: negative control unexpectedly succeeded (part={}, asm={})",
                    case.id,
                    r_part.is_ok(),
                    r_asm.is_ok()
                ));
            }
            Ok(())
        }
        DirtyExpectation::UnrecoverableOpenShell {
            min_surviving_faces,
        } => {
            let (body, _report) = read_step_with_report(&case.path)
                .map_err(|e| format!("{}: open-shell import failed: {e}", case.id))?;
            let (healed, hrep) = heal_body(&body, heal_opts)
                .map_err(|e| format!("{}: open-shell heal failed: {e}", case.id))?;
            if hrep.post_check.open_edges == 0 {
                return Err(format!(
                    "{}: negative open-shell falsely reported 0 open_edges after heal",
                    case.id
                ));
            }
            if healed.face_count() < *min_surviving_faces {
                return Err(format!(
                    "{}: valid faces dropped ({} < {min_surviving_faces})",
                    case.id,
                    healed.face_count()
                ));
            }
            Ok(())
        }
    }
}

fn run_scorecard_pass(
    cases: &[DirtyCase],
    tmp_dir: &Path,
    run_occt: bool,
) -> BTreeMap<DirtyCategory, CategoryScore> {
    let mut scores: BTreeMap<DirtyCategory, CategoryScore> = BTreeMap::new();
    let mut failures = Vec::new();
    for case in cases {
        let entry = scores.entry(case.category).or_insert(CategoryScore {
            total: 0,
            recoverable: 0,
            negative: 0,
            passed: 0,
            panics: 0,
        });
        entry.total += 1;
        match case.expectation {
            DirtyExpectation::UnrecoverableRefusal
            | DirtyExpectation::UnrecoverableOpenShell { .. } => entry.negative += 1,
            _ => entry.recoverable += 1,
        }
        match evaluate_dirty_case(case, tmp_dir, run_occt) {
            Ok(()) => entry.passed += 1,
            Err(msg) => {
                if msg.starts_with("PANIC") {
                    entry.panics += 1;
                }
                failures.push(msg);
            }
        }
    }
    assert!(
        failures.is_empty(),
        "dirty STEP corpus had {} failure(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
    scores
}

#[test]
fn dirty_step_corpus_110_cases_all_ten_categories_pass_deterministically() {
    let corpus_dir = TempDir::new("corpus");
    let rt_dir = TempDir::new("roundtrip");

    let cases = generate_dirty_corpus(corpus_dir.path()).expect("generate 110 dirty STEP cases");
    assert!(
        cases.len() >= 105,
        "corpus must contain >= 105 cases, got {}",
        cases.len()
    );
    for cat in DirtyCategory::ALL {
        let count = cases.iter().filter(|c| c.category == cat).count();
        assert!(
            count >= 10,
            "category {} must have >= 10 cases, got {count}",
            cat.slug()
        );
    }

    let run1 = run_scorecard_pass(&cases, rt_dir.path(), true);
    let run2 = run_scorecard_pass(&cases, rt_dir.path(), false);
    assert_eq!(
        run1, run2,
        "dirty-STEP corpus scorecard must be deterministic"
    );

    let total_passed: usize = run1.values().map(|s| s.passed).sum();
    let total_panics: usize = run1.values().map(|s| s.panics).sum();
    assert_eq!(total_passed, cases.len());
    assert_eq!(total_panics, 0);
}

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/exchange")
        .join(name)
}

fn find_edge_near(body: &cadio_model::Body, target_mid: Point3) -> cadio_model::EntityId {
    body.edges
        .iter()
        .filter_map(|e| {
            let mid = body.curve(e.curve)?.point_at(0.5);
            Some((mid.distance(target_mid), e.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("edge near target")
        .1
}

#[test]
fn step_import_fillet_reexport_bored_bspline_cap_and_single_solid() {
    let out_dir = TempDir::new("fillet-reexport");

    // 1. bored-bspline-cap.step: import -> fillet top perimeter edge -> preserve Ø6 bore -> re-export STEP
    let bored_path = fixture_path("bored-bspline-cap.step");
    let (bored, _) = read_step(&bored_path).expect("import bored-bspline-cap.step");
    validate(&bored).expect("imported bored-bspline-cap validates");
    let v_bored = mass::volume(&bored);
    assert!(
        (v_bored - (2000.0 - 90.0 * PI)).abs() < 0.05,
        "bored-bspline-cap volume {v_bored}"
    );

    let front_top = find_edge_near(&bored, Point3::new(0.0, -5.0, 5.0));
    let f1 = fillet_edges(&bored, &[front_top], 1.0, bored.tolerance)
        .expect("fillet bored-bspline-cap top perimeter edge");
    let f2 = fillet_edges(&bored, &[front_top], 1.0, bored.tolerance)
        .expect("K0 repeat fillet bored-bspline-cap");
    assert_eq!(f1.body, f2.body, "K0 byte-identical repeat fillet");
    validate(&f1.body).expect("filleted bored-bspline-cap validates");
    let m1 = tessellate(&f1.body, f1.body.tolerance).expect("tessellate bored fillet");
    assert!(is_closed(&m1), "filleted bored-bspline-cap is watertight");
    assert!(
        f1.body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .any(
                |f| matches!(f1.body.surface(f.surface), Some(SurfaceDef::Nurbs(_)))
                    && f.loops.iter().any(|l| l.internal)
            ),
        "internal Ø6 bore loop preserved on NURBS top cap"
    );

    // Bore-invasion refusal & degenerate radius refusal on imported STEP body.
    assert!(matches!(
        fillet_edges(&bored, &[front_top], 2.5, bored.tolerance),
        Err(KernelError::Unsupported { .. })
    ));
    assert!(matches!(
        fillet_edges(&bored, &[front_top], 0.0, bored.tolerance),
        Err(KernelError::Degenerate { .. })
    ));

    let bored_out = out_dir.path().join("bored-bspline-cap-filleted.step");
    write_step(&bored_out, &f1.body, Unit::Millimetre)
        .expect("re-export filleted bored-bspline-cap");
    let (bored_back, _) =
        read_step_with_report(&bored_out).expect("re-import filleted bored-bspline-cap");
    validate(&bored_back).expect("re-imported filleted bored-bspline-cap validates");
    let v_f1 = mass::try_volume(&f1.body).expect("volume(&f1.body) on filleted bored-bspline-cap");
    let v_bored_back = mass::try_volume(&bored_back)
        .expect("volume(&bored_back) on re-imported bored-bspline-cap");
    assert!(
        (v_bored_back - v_f1).abs() < 0.05,
        "bored-bspline-cap fillet STEP round-trip volume match ({v_bored_back} vs {v_f1})"
    );
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let out = std::process::Command::new(&reader)
            .arg(&bored_out)
            .arg("--measure-solids")
            .output()
            .expect("invoke independent STEP reader on filleted bored-bspline-cap");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "independent STEP reader rejected filleted bored-bspline-cap:\nstdout: {stdout}\nstderr: {stderr}"
        );
        let occt_vol: f64 = stdout
            .lines()
            .find_map(|l| l.strip_prefix("SOLID "))
            .and_then(|rest| rest.split_whitespace().nth(12))
            .and_then(|s| s.parse().ok())
            .expect("parse OCCT volume for filleted bored-bspline-cap");
        assert!(
            (occt_vol - v_f1).abs() < 1e-2,
            "OCCT volume {occt_vol} vs Cadio volume {v_f1} on filleted bored-bspline-cap"
        );
        eprintln!(
            "OCCT bored-bspline-cap-filleted: valid=1 volume_mm3={occt_vol:.6} (Cadio={v_f1:.6})"
        );
    }

    // 2. single_solid.step: import -> fillet curved semicircular arc & straight edge -> re-export STEP
    let single_path = fixture_path("single_solid.step");
    let (single, _) = read_step(&single_path).expect("import single_solid.step");
    validate(&single).expect("imported single_solid validates");
    let expected_single_vol = 2400.0 + 180.0 * PI;
    let v_single = mass::try_volume(&single).expect("volume(&single)");
    assert!(
        (v_single - expected_single_vol).abs() < 0.05,
        "single_solid volume {v_single} vs {expected_single_vol}",
    );

    let curved_arc = find_edge_near(&single, Point3::new(16.0, 0.0, 10.0));
    let s1 = fillet_edges(&single, &[curved_arc], 1.0, single.tolerance)
        .expect("fillet curved semicircular arc on single_solid.step");
    let s2 = fillet_edges(&single, &[curved_arc], 1.0, single.tolerance)
        .expect("K0 repeat single_solid curved fillet");
    assert_eq!(s1.body, s2.body, "K0 byte-identical curved fillet");
    validate(&s1.body).expect("filleted single_solid validates");
    let ms = tessellate(&s1.body, s1.body.tolerance).expect("tessellate single_solid fillet");
    assert!(is_closed(&ms), "filleted single_solid is watertight");

    let single_out = out_dir.path().join("single_solid-filleted.step");
    write_step(&single_out, &s1.body, Unit::Millimetre).expect("re-export filleted single_solid");
    let (single_back, _) = read_step(&single_out).expect("re-import filleted single_solid");
    validate(&single_back).expect("re-imported filleted single_solid validates");
    let v_s1 = mass::try_volume(&s1.body).expect("volume(&s1.body) on filleted single_solid");
    let v_single_back =
        mass::try_volume(&single_back).expect("volume(&single_back) on re-imported single_solid");
    assert!(
        (v_single_back - v_s1).abs() < 0.05,
        "single_solid fillet STEP round-trip volume match ({v_single_back} vs {v_s1})"
    );
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let out = std::process::Command::new(&reader)
            .arg(&single_out)
            .arg("--measure-solids")
            .output()
            .expect("invoke independent STEP reader on filleted single_solid");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "independent STEP reader rejected filleted single_solid:\nstdout: {stdout}\nstderr: {stderr}"
        );
        let occt_vol: f64 = stdout
            .lines()
            .find_map(|l| l.strip_prefix("SOLID "))
            .and_then(|rest| rest.split_whitespace().nth(12))
            .and_then(|s| s.parse().ok())
            .expect("parse OCCT volume for filleted single_solid");
        assert!(
            (occt_vol - v_s1).abs() < 1e-2,
            "OCCT volume {occt_vol} vs Cadio volume {v_s1} on filleted single_solid"
        );
        eprintln!("OCCT single_solid-filleted: valid=1 volume_mm3={occt_vol:.6} (Cadio={v_s1:.6})");
    }

    let straight_top = find_edge_near(&single, Point3::new(0.0, -6.0, 10.0));
    let s_straight = fillet_edges(&single, &[straight_top], 1.0, single.tolerance)
        .expect("fillet reversed straight top edge on single_solid.step");
    validate(&s_straight.body).expect("straight-filleted single_solid validates");
}

#[test]
fn trimmed_curve_surface_generators_extrusion_and_revolution() {
    let tmp = TempDir::new("trimmed-gen-surfaces");
    let frac_pi_2 = std::f64::consts::FRAC_PI_2;
    let slant_len = (3.0_f64 * 3.0 + 10.0 * 10.0).sqrt();
    let dx = -3.0 / slant_len;
    let dz = 10.0 / slant_len;

    // Quarter-frustum solid (theta in [0, pi/2], r(z=0)=6, r(z=10)=3, exact V = 52.5 * pi)
    // whose outer wall is a SURFACE_OF_REVOLUTION generated by a TRIMMED_CURVE on a LINE.
    let rev_step = format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('TRIMMED_CURVE SURFACE_OF_REVOLUTION quarter frustum'),'2;1');\n\
         FILE_NAME('trimmed_rev_gen.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(6.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(0.,6.,0.));\n\
         #13=CARTESIAN_POINT('',(0.,0.,10.));\n\
         #14=CARTESIAN_POINT('',(3.,0.,10.));\n\
         #15=CARTESIAN_POINT('',(0.,3.,10.));\n\
         #20=VERTEX_POINT('',#10);\n\
         #21=VERTEX_POINT('',#11);\n\
         #22=VERTEX_POINT('',#12);\n\
         #23=VERTEX_POINT('',#13);\n\
         #24=VERTEX_POINT('',#14);\n\
         #25=VERTEX_POINT('',#15);\n\
         #30=DIRECTION('',(1.,0.,0.));\n\
         #31=DIRECTION('',(0.,1.,0.));\n\
         #32=DIRECTION('',(0.,0.,1.));\n\
         #33=DIRECTION('',(-1.,0.,0.));\n\
         #34=DIRECTION('',(0.,-1.,0.));\n\
         #35=DIRECTION('',(0.,0.,-1.));\n\
         #36=DIRECTION('',({dx},0.,{dz}));\n\
         #37=DIRECTION('',(0.,{dx},{dz}));\n\
         #40=VECTOR('',#30,6.);\n\
         #41=VECTOR('',#34,6.);\n\
         #42=VECTOR('',#30,3.);\n\
         #43=VECTOR('',#34,3.);\n\
         #44=VECTOR('',#32,10.);\n\
         #45=VECTOR('',#36,1.);\n\
         #46=VECTOR('',#37,{slant_len});\n\
         #50=AXIS2_PLACEMENT_3D('',#10,#32,#30);\n\
         #51=AXIS2_PLACEMENT_3D('',#13,#32,#30);\n\
         #52=AXIS2_PLACEMENT_3D('',#10,#35,#30);\n\
         #53=AXIS2_PLACEMENT_3D('',#10,#34,#30);\n\
         #54=AXIS2_PLACEMENT_3D('',#10,#33,#31);\n\
         #55=AXIS1_PLACEMENT('',#10,#32);\n\
         #60=CIRCLE('',#50,6.);\n\
         #61=CIRCLE('',#51,3.);\n\
         #62=TRIMMED_CURVE('',#60,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({frac_pi_2})),.T.,.PARAMETER.);\n\
         #63=TRIMMED_CURVE('',#61,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({frac_pi_2})),.T.,.PARAMETER.);\n\
         #64=LINE('',#10,#40);\n\
         #65=LINE('',#12,#41);\n\
         #66=LINE('',#13,#42);\n\
         #67=LINE('',#15,#43);\n\
         #68=LINE('',#10,#44);\n\
         #69=LINE('',#11,#45);\n\
         #70=TRIMMED_CURVE('',#69,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({slant_len})),.T.,.PARAMETER.);\n\
         #71=LINE('',#12,#46);\n\
         #72=EDGE_CURVE('',#20,#21,#64,.T.);\n\
         #73=EDGE_CURVE('',#21,#22,#62,.T.);\n\
         #74=EDGE_CURVE('',#22,#20,#65,.T.);\n\
         #75=EDGE_CURVE('',#23,#24,#66,.T.);\n\
         #76=EDGE_CURVE('',#24,#25,#63,.T.);\n\
         #77=EDGE_CURVE('',#25,#23,#67,.T.);\n\
         #78=EDGE_CURVE('',#20,#23,#68,.T.);\n\
         #79=EDGE_CURVE('',#21,#24,#70,.T.);\n\
         #80=EDGE_CURVE('',#22,#25,#71,.T.);\n\
         #81=PLANE('',#52);\n\
         #82=PLANE('',#51);\n\
         #83=PLANE('',#53);\n\
         #84=PLANE('',#54);\n\
         #85=SURFACE_OF_REVOLUTION('',#70,#55);\n\
         #100=ORIENTED_EDGE('',*,*,#74,.F.);\n\
         #101=ORIENTED_EDGE('',*,*,#73,.F.);\n\
         #102=ORIENTED_EDGE('',*,*,#72,.F.);\n\
         #103=EDGE_LOOP('',(#100,#101,#102));\n\
         #104=FACE_OUTER_BOUND('',#103,.T.);\n\
         #105=ADVANCED_FACE('',(#104),#81,.T.);\n\
         #110=ORIENTED_EDGE('',*,*,#75,.T.);\n\
         #111=ORIENTED_EDGE('',*,*,#76,.T.);\n\
         #112=ORIENTED_EDGE('',*,*,#77,.T.);\n\
         #113=EDGE_LOOP('',(#110,#111,#112));\n\
         #114=FACE_OUTER_BOUND('',#113,.T.);\n\
         #115=ADVANCED_FACE('',(#114),#82,.T.);\n\
         #120=ORIENTED_EDGE('',*,*,#72,.T.);\n\
         #121=ORIENTED_EDGE('',*,*,#79,.T.);\n\
         #122=ORIENTED_EDGE('',*,*,#75,.F.);\n\
         #123=ORIENTED_EDGE('',*,*,#78,.F.);\n\
         #124=EDGE_LOOP('',(#120,#121,#122,#123));\n\
         #125=FACE_OUTER_BOUND('',#124,.T.);\n\
         #126=ADVANCED_FACE('',(#125),#83,.T.);\n\
         #130=ORIENTED_EDGE('',*,*,#74,.T.);\n\
         #131=ORIENTED_EDGE('',*,*,#78,.T.);\n\
         #132=ORIENTED_EDGE('',*,*,#77,.F.);\n\
         #133=ORIENTED_EDGE('',*,*,#80,.F.);\n\
         #134=EDGE_LOOP('',(#130,#131,#132,#133));\n\
         #135=FACE_OUTER_BOUND('',#134,.T.);\n\
         #136=ADVANCED_FACE('',(#135),#84,.T.);\n\
         #140=ORIENTED_EDGE('',*,*,#73,.T.);\n\
         #141=ORIENTED_EDGE('',*,*,#80,.T.);\n\
         #142=ORIENTED_EDGE('',*,*,#76,.F.);\n\
         #143=ORIENTED_EDGE('',*,*,#79,.F.);\n\
         #144=EDGE_LOOP('',(#140,#141,#142,#143));\n\
         #145=FACE_OUTER_BOUND('',#144,.T.);\n\
         #146=ADVANCED_FACE('',(#145),#85,.T.);\n\
         #150=CLOSED_SHELL('',(#105,#115,#126,#136,#146));\n\
         #151=MANIFOLD_SOLID_BREP('trimmed_rev_frustum',#150);\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );
    let rev_path = tmp.path().join("trimmed_rev_frustum.step");
    fs::write(&rev_path, rev_step).expect("write trimmed_rev_frustum.step");
    let (body, _) = read_step_with_report(&rev_path).expect("import TRIMMED_CURVE revolution");
    let (healed, hrep) = heal_body(&body, HealOptions::industrial()).expect("heal revolution");
    assert_eq!(
        hrep.post_check.total(),
        0,
        "post_check: {:?}",
        hrep.post_check
    );
    validate(&healed).expect("validate revolution");
    let mesh = tessellate(&healed, healed.tolerance).expect("tessellate revolution");
    assert!(is_closed(&mesh), "revolution solid must be watertight");
    let expected_vol = 52.5 * PI;
    let vol = mass::volume(&healed);
    let rel = (vol - expected_vol).abs() / expected_vol;
    assert!(
        rel <= 1e-4,
        "TRIMMED_CURVE SURFACE_OF_REVOLUTION volume {vol:.6} vs expected {expected_vol:.6} (rel {rel:.6})"
    );
    assert!(
        healed
            .surfaces
            .iter()
            .any(|s| matches!(s, SurfaceDef::Revolution { .. })),
        "imported body must retain SurfaceDef::Revolution from TRIMMED_CURVE generator"
    );
    let rt_path = tmp.path().join("trimmed_rev_frustum_rt.step");
    write_step(&rt_path, &healed, Unit::Millimetre).expect("re-export revolution");
    verify_occt_solid_readback(&rt_path, vol, "trimmed_rev_frustum", 1e-3)
        .expect("OCCT check on TRIMMED_CURVE SURFACE_OF_REVOLUTION");
}

#[test]
fn edge_curve_offset_curve_3d_bounds_line_and_partial_circle_to_vertices() {
    let tmp = TempDir::new("offset-edge-bounds");
    // Quarter-cylinder solid (r=5, z in [0, 10], theta in [0, pi/2], exact V = 62.5 * pi)
    // whose EDGE_CURVEs reference OFFSET_CURVE_3D (ISO 10303-42 §4.5.55: ref_dir x tangent) on:
    //   - a unit-length LINE (vector magnitude 1.0 along +Z, ref_dir=+Y) offset by +2.0 mm -> x=5,
    //     bounded to length-10 edge #77 (also exercising LOGICAL .U. self_intersect)
    //   - a full CIRCLE (r=6.0, CCW, ref_dir=+Z -> inward) offset by +1.0 mm -> r=5.0, bounded to
    //     90-deg arc edge #71
    //   - a full CIRCLE (r=4.0, CW, ref_dir=+Z -> outward) offset by +1.0 mm -> r=5.0 with
    //     same_sense=.F. on arc edge #74
    let step = "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('OFFSET_CURVE_3D bounded LINE and partial CIRCLE edges'),'2;1');\n\
         FILE_NAME('offset_edge_bounds.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(5.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(0.,5.,0.));\n\
         #13=CARTESIAN_POINT('',(0.,0.,10.));\n\
         #14=CARTESIAN_POINT('',(5.,0.,10.));\n\
         #15=CARTESIAN_POINT('',(0.,5.,10.));\n\
         #16=CARTESIAN_POINT('',(3.,0.,0.));\n\
         #20=VERTEX_POINT('',#10);\n\
         #21=VERTEX_POINT('',#11);\n\
         #22=VERTEX_POINT('',#12);\n\
         #23=VERTEX_POINT('',#13);\n\
         #24=VERTEX_POINT('',#14);\n\
         #25=VERTEX_POINT('',#15);\n\
         #30=DIRECTION('',(1.,0.,0.));\n\
         #31=DIRECTION('',(0.,1.,0.));\n\
         #32=DIRECTION('',(0.,0.,1.));\n\
         #33=DIRECTION('',(-1.,0.,0.));\n\
         #34=DIRECTION('',(0.,-1.,0.));\n\
         #35=DIRECTION('',(0.,0.,-1.));\n\
         #36=VECTOR('',#30,5.);\n\
         #37=VECTOR('',#34,5.);\n\
         #38=VECTOR('',#32,10.);\n\
         #39=VECTOR('',#32,1.);\n\
         #40=AXIS2_PLACEMENT_3D('',#10,#32,#30);\n\
         #41=AXIS2_PLACEMENT_3D('',#13,#32,#30);\n\
         #42=AXIS2_PLACEMENT_3D('',#10,#35,#30);\n\
         #43=AXIS2_PLACEMENT_3D('',#10,#34,#30);\n\
         #44=AXIS2_PLACEMENT_3D('',#10,#33,#31);\n\
         #45=AXIS2_PLACEMENT_3D('',#13,#35,#30);\n\
         #50=CIRCLE('',#40,6.);\n\
         #51=CIRCLE('',#45,4.);\n\
         #52=OFFSET_CURVE_3D('',#50,1.,.U.,#32);\n\
         #53=OFFSET_CURVE_3D('',#51,1.,.F.,#32);\n\
         #54=LINE('',#10,#36);\n\
         #55=LINE('',#12,#37);\n\
         #56=LINE('',#13,#36);\n\
         #57=LINE('',#15,#37);\n\
         #58=LINE('',#10,#38);\n\
         #59=LINE('',#16,#39);\n\
         #61=OFFSET_CURVE_3D('',#59,2.,.U.,#31);\n\
         #60=LINE('',#12,#38);\n\
         #70=EDGE_CURVE('',#20,#21,#54,.T.);\n\
         #71=EDGE_CURVE('',#21,#22,#52,.T.);\n\
         #72=EDGE_CURVE('',#22,#20,#55,.T.);\n\
         #73=EDGE_CURVE('',#23,#24,#56,.T.);\n\
         #74=EDGE_CURVE('',#24,#25,#53,.F.);\n\
         #75=EDGE_CURVE('',#25,#23,#57,.T.);\n\
         #76=EDGE_CURVE('',#20,#23,#58,.T.);\n\
         #77=EDGE_CURVE('',#21,#24,#61,.T.);\n\
         #78=EDGE_CURVE('',#22,#25,#60,.T.);\n\
         #80=PLANE('',#42);\n\
         #81=PLANE('',#41);\n\
         #82=PLANE('',#43);\n\
         #83=PLANE('',#44);\n\
         #84=CYLINDRICAL_SURFACE('',#40,5.);\n\
         #100=ORIENTED_EDGE('',*,*,#72,.F.);\n\
         #101=ORIENTED_EDGE('',*,*,#71,.F.);\n\
         #102=ORIENTED_EDGE('',*,*,#70,.F.);\n\
         #103=EDGE_LOOP('',(#100,#101,#102));\n\
         #104=FACE_OUTER_BOUND('',#103,.T.);\n\
         #105=ADVANCED_FACE('',(#104),#80,.T.);\n\
         #110=ORIENTED_EDGE('',*,*,#73,.T.);\n\
         #111=ORIENTED_EDGE('',*,*,#74,.T.);\n\
         #112=ORIENTED_EDGE('',*,*,#75,.T.);\n\
         #113=EDGE_LOOP('',(#110,#111,#112));\n\
         #114=FACE_OUTER_BOUND('',#113,.T.);\n\
         #115=ADVANCED_FACE('',(#114),#81,.T.);\n\
         #120=ORIENTED_EDGE('',*,*,#70,.T.);\n\
         #121=ORIENTED_EDGE('',*,*,#77,.T.);\n\
         #122=ORIENTED_EDGE('',*,*,#73,.F.);\n\
         #123=ORIENTED_EDGE('',*,*,#76,.F.);\n\
         #124=EDGE_LOOP('',(#120,#121,#122,#123));\n\
         #125=FACE_OUTER_BOUND('',#124,.T.);\n\
         #126=ADVANCED_FACE('',(#125),#82,.T.);\n\
         #130=ORIENTED_EDGE('',*,*,#72,.T.);\n\
         #131=ORIENTED_EDGE('',*,*,#76,.T.);\n\
         #132=ORIENTED_EDGE('',*,*,#75,.F.);\n\
         #133=ORIENTED_EDGE('',*,*,#78,.F.);\n\
         #134=EDGE_LOOP('',(#130,#131,#132,#133));\n\
         #135=FACE_OUTER_BOUND('',#134,.T.);\n\
         #136=ADVANCED_FACE('',(#135),#83,.T.);\n\
         #140=ORIENTED_EDGE('',*,*,#71,.T.);\n\
         #141=ORIENTED_EDGE('',*,*,#78,.T.);\n\
         #142=ORIENTED_EDGE('',*,*,#74,.F.);\n\
         #143=ORIENTED_EDGE('',*,*,#77,.F.);\n\
         #144=EDGE_LOOP('',(#140,#141,#142,#143));\n\
         #145=FACE_OUTER_BOUND('',#144,.T.);\n\
         #146=ADVANCED_FACE('',(#145),#84,.T.);\n\
         #150=CLOSED_SHELL('',(#105,#115,#126,#136,#146));\n\
         #151=MANIFOLD_SOLID_BREP('offset_edge_wedge',#150);\n\
         ENDSEC;\nEND-ISO-10303-21;\n";

    let path = tmp.path().join("offset_edge_bounds.step");
    fs::write(&path, step).expect("write offset_edge_bounds.step");
    let (body, _) = read_step_with_report(&path).expect("import OFFSET_CURVE_3D solid");
    validate(&body).expect("OFFSET_CURVE_3D bounded solid validates immediately");
    let (healed, hrep) = heal_body(&body, HealOptions::industrial()).expect("heal offset solid");
    assert_eq!(hrep.post_check.total(), 0, "{:?}", hrep.post_check);
    let mesh = tessellate(&healed, healed.tolerance).expect("tessellate offset solid");
    assert!(is_closed(&mesh), "OFFSET_CURVE_3D solid must be watertight");
    let expected_vol = 62.5 * PI;
    let vol = mass::volume(&healed);
    assert!(
        (vol - expected_vol).abs() / expected_vol <= 1e-4,
        "OFFSET_CURVE_3D solid volume {vol:.6} vs expected {expected_vol:.6}"
    );
    let rt_path = tmp.path().join("offset_edge_bounds_rt.step");
    write_step(&rt_path, &healed, Unit::Millimetre).expect("re-export offset solid");
    verify_occt_solid_readback(&rt_path, vol, "offset_edge_bounds", 1e-3)
        .expect("OCCT check on OFFSET_CURVE_3D bounded solid");
}

#[test]
fn non_unit_knot_domain_composite_and_point_trimmed_splines() {
    let tmp = TempDir::new("non-unit-knots");
    // Three continuous B-spline segments with non-[0, 1] knot domains:
    //   #14: quadratic [2, 10] from (0,0,0) via (5,4,0) to (10,0,0)
    //   #15: cubic [-5, -1] from (20,0,0) to (10,0,0), reversed via same_sense=.F.
    //   #16: linear [3, 7] from (20,0,0) to (30,0,0)
    // Plus #24: TRIMMED_CURVE on #14 bounded strictly by CARTESIAN_POINTs at u=4 -> (2.5, 1.5, 0)
    // and u=8 -> (7.5, 1.5, 0) (midpoint at u=6 is (5.0, 2.0, 0)).
    let step = "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Non-unit knot-domain composite and point-trimmed splines'),'2;1');\n\
         FILE_NAME('non_unit_knots.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(5.,4.,0.));\n\
         #12=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #13=CARTESIAN_POINT('',(13.,3.,0.));\n\
         #17=CARTESIAN_POINT('',(17.,3.,0.));\n\
         #18=CARTESIAN_POINT('',(20.,0.,0.));\n\
         #19=CARTESIAN_POINT('',(30.,0.,0.));\n\
         #30=CARTESIAN_POINT('',(2.5,1.5,0.));\n\
         #31=CARTESIAN_POINT('',(7.5,1.5,0.));\n\
         #14=B_SPLINE_CURVE_WITH_KNOTS('',2,(#10,#11,#12),.UNSPECIFIED.,.F.,.F.,(3,3),(2.,10.),.UNSPECIFIED.);\n\
         #15=B_SPLINE_CURVE_WITH_KNOTS('',3,(#18,#17,#13,#12),.UNSPECIFIED.,.F.,.F.,(4,4),(-5.,-1.),.UNSPECIFIED.);\n\
         #16=B_SPLINE_CURVE_WITH_KNOTS('',1,(#18,#19),.UNSPECIFIED.,.F.,.F.,(2,2),(3.,7.),.UNSPECIFIED.);\n\
         #20=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#14);\n\
         #21=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.F.,#15);\n\
         #22=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#16);\n\
         #23=COMPOSITE_CURVE('',(#20,#21,#22),.F.);\n\
         #24=TRIMMED_CURVE('',#14,(#30),(#31),.T.,.CARTESIAN.);\n\
         #25=GEOMETRIC_CURVE_SET('',(#23,#24));\n\
         ENDSEC;\nEND-ISO-10303-21;\n";

    let path = tmp.path().join("non_unit_knots.step");
    fs::write(&path, step).expect("write non_unit_knots.step");
    let (wire, _) =
        read_step_with_report(&path).expect("import non-[0,1] knot-domain composite & trimmed");
    assert_eq!(wire.kind, BodyKind::Wire);
    assert_eq!(wire.edges.len(), 2);
    validate(&wire).expect("non-unit knot wire validates");

    let comp = wire.curve(wire.edges[0].curve).expect("composite curve");
    assert!(
        comp.point_at(0.0).distance(Point3::new(0.0, 0.0, 0.0)) < 1e-6,
        "composite start {:?}",
        comp.point_at(0.0)
    );
    assert!(
        comp.point_at(1.0).distance(Point3::new(30.0, 0.0, 0.0)) < 1e-6,
        "composite end {:?}",
        comp.point_at(1.0)
    );

    let trimmed = wire
        .curve(wire.edges[1].curve)
        .expect("point-trimmed curve");
    assert!(
        trimmed.point_at(0.0).distance(Point3::new(2.5, 1.5, 0.0)) < 1e-5,
        "trimmed start {:?}",
        trimmed.point_at(0.0)
    );
    assert!(
        trimmed.point_at(0.5).distance(Point3::new(5.0, 2.0, 0.0)) < 1e-5,
        "trimmed midpoint {:?}",
        trimmed.point_at(0.5)
    );
    assert!(
        trimmed.point_at(1.0).distance(Point3::new(7.5, 1.5, 0.0)) < 1e-5,
        "trimmed end {:?}",
        trimmed.point_at(1.0)
    );

    // Also verify Kernel's 2D NURBS trimming on a non-[0, 1] knot domain [2.0, 10.0].
    let c2 = cadio_model::NurbsCurve2::new(
        2,
        vec![
            cadio_model::Point2::new(0.0, 0.0),
            cadio_model::Point2::new(5.0, 4.0),
            cadio_model::Point2::new(10.0, 0.0),
        ],
        vec![1.0, 1.0, 1.0],
        vec![2.0, 2.0, 2.0, 10.0, 10.0, 10.0],
    )
    .expect("2D quadratic spline on [2, 10]");
    let t2 = cadio_kernel::nurbs_ops::trim_nurbs_curve_2d(
        &c2,
        [None, None],
        [
            Some(cadio_model::Point2::new(2.5, 1.5)),
            Some(cadio_model::Point2::new(7.5, 1.5)),
        ],
        false,
    )
    .expect("trim 2D spline by point bounds with sense=false");
    let p_start = t2.point_at(0.0);
    let p_end = t2.point_at(1.0);
    assert!((p_start.x - 7.5).hypot(p_start.y - 1.5) < 1e-5);
    assert!((p_end.x - 2.5).hypot(p_end.y - 1.5) < 1e-5);
}

#[test]
fn trimmed_curve_on_offset_curve_3d_preserves_native_parameters() {
    let tmp = TempDir::new("trimmed-offset-params");
    let frac_pi_2 = std::f64::consts::FRAC_PI_2;
    // Parameter-trimmed OFFSET_CURVE_3D (ISO 10303-42 §4.5.55: ref_dir x tangent, plus .U.
    // LOGICAL self_intersect) over:
    //   1. CIRCLE (r=6, CCW, ref_dir=+Z -> inward, offset +1 -> r=5) trimmed with
    //      PARAMETER_VALUE(0) .. PARAMETER_VALUE(pi/2), both sense=.T. and reversed sense=.F.
    //   2. LINE (unit vector along +X, ref_dir=+Z -> +Y, offset +2) trimmed with
    //      PARAMETER_VALUE(3.0) .. PARAMETER_VALUE(10.0) -> (3,+2,0)..(10,+2,0)
    //   3. B_SPLINE_CURVE_WITH_KNOTS on non-unit knot domain [2.0, 10.0] along +X, ref_dir=+Z ->
    //      +Y, offset +1.0 (and d=0.0), trimmed with PARAMETER_VALUE(4.0) .. PARAMETER_VALUE(8.0).
    let step = format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('TRIMMED_CURVE on OFFSET_CURVE_3D native parameters'),'2;1');\n\
         FILE_NAME('trimmed_offset_params.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=DIRECTION('',(0.,0.,1.));\n\
         #14=VECTOR('',#12,1.);\n\
         #15=AXIS2_PLACEMENT_3D('',#10,#13,#12);\n\
         #20=CIRCLE('',#15,6.);\n\
         #21=OFFSET_CURVE_3D('',#20,1.,.U.,#13);\n\
         #22=TRIMMED_CURVE('',#21,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({frac_pi_2})),.T.,.PARAMETER.);\n\
         #23=TRIMMED_CURVE('',#21,(PARAMETER_VALUE({frac_pi_2})),(PARAMETER_VALUE(0.)),.F.,.PARAMETER.);\n\
         #30=LINE('',#10,#14);\n\
         #31=OFFSET_CURVE_3D('',#30,2.,.U.,#13);\n\
         #32=TRIMMED_CURVE('',#31,(PARAMETER_VALUE(3.)),(PARAMETER_VALUE(10.)),.T.,.PARAMETER.);\n\
         #40=B_SPLINE_CURVE_WITH_KNOTS('',1,(#10,#11),.UNSPECIFIED.,.F.,.F.,(2,2),(2.,10.),.UNSPECIFIED.);\n\
         #41=OFFSET_CURVE_3D('',#40,1.,.U.,#13);\n\
         #42=TRIMMED_CURVE('',#41,(PARAMETER_VALUE(4.)),(PARAMETER_VALUE(8.)),.T.,.PARAMETER.);\n\
         #43=OFFSET_CURVE_3D('',#40,0.,.U.,#13);\n\
         #44=TRIMMED_CURVE('',#43,(PARAMETER_VALUE(4.)),(PARAMETER_VALUE(8.)),.T.,.PARAMETER.);\n\
         #50=GEOMETRIC_CURVE_SET('',(#22,#23,#32,#42,#44));\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );

    let path = tmp.path().join("trimmed_offset_params.step");
    fs::write(&path, step).expect("write trimmed_offset_params.step");
    let (wire, _) = read_step_with_report(&path)
        .expect("import parameter-trimmed OFFSET_CURVE_3D on CIRCLE/LINE/NURBS");
    assert_eq!(wire.kind, BodyKind::Wire);
    assert_eq!(wire.edges.len(), 5);
    validate(&wire).expect("trimmed offset wire validates");

    // 1. Quarter-arc of offset circle (r=5): (5,0,0) -> (0,5,0), mid = (5/sqrt(2), 5/sqrt(2), 0).
    let arc_fwd = wire.curve(wire.edges[0].curve).expect("offset circle fwd");
    let mid_exp = Point3::new(
        5.0 * std::f64::consts::FRAC_1_SQRT_2,
        5.0 * std::f64::consts::FRAC_1_SQRT_2,
        0.0,
    );
    assert!(arc_fwd.point_at(0.0).distance(Point3::new(5.0, 0.0, 0.0)) < 1e-6);
    assert!(arc_fwd.point_at(0.5).distance(mid_exp) < 1e-5);
    assert!(arc_fwd.point_at(1.0).distance(Point3::new(0.0, 5.0, 0.0)) < 1e-6);

    // 2. Reversed quarter-arc of offset circle: (0,5,0) -> (5,0,0), same midpoint.
    let arc_rev = wire.curve(wire.edges[1].curve).expect("offset circle rev");
    assert!(arc_rev.point_at(0.0).distance(Point3::new(0.0, 5.0, 0.0)) < 1e-6);
    assert!(arc_rev.point_at(0.5).distance(mid_exp) < 1e-5);
    assert!(arc_rev.point_at(1.0).distance(Point3::new(5.0, 0.0, 0.0)) < 1e-6);

    // 3. Offset LINE trimmed [3, 10] -> (3,+2,0) .. (10,+2,0) per ISO 10303-42 ref_dir x tangent.
    let line_off = wire.curve(wire.edges[2].curve).expect("offset line");
    assert!(line_off.point_at(0.0).distance(Point3::new(3.0, 2.0, 0.0)) < 1e-6);
    assert!(line_off.point_at(1.0).distance(Point3::new(10.0, 2.0, 0.0)) < 1e-6);

    // 4. Offset non-[0,1] NURBS [2, 10] trimmed [4, 8] -> (2.5,+1,0) .. (7.5,+1,0).
    let nurbs_off = wire.curve(wire.edges[3].curve).expect("offset nurbs");
    assert!(nurbs_off.point_at(0.0).distance(Point3::new(2.5, 1.0, 0.0)) < 1e-4);
    assert!(nurbs_off.point_at(1.0).distance(Point3::new(7.5, 1.0, 0.0)) < 1e-4);

    // 5. Zero-distance offset on non-[0,1] NURBS [2, 10] trimmed [4, 8] -> (2.5,0,0) .. (7.5,0,0).
    let nurbs_zero = wire.curve(wire.edges[4].curve).expect("offset nurbs d=0");
    assert!(
        nurbs_zero
            .point_at(0.0)
            .distance(Point3::new(2.5, 0.0, 0.0))
            < 1e-6
    );
    assert!(
        nurbs_zero
            .point_at(1.0)
            .distance(Point3::new(7.5, 0.0, 0.0))
            < 1e-6
    );
}

#[test]
fn trimmed_curve_on_polyline_and_composite_preserves_step_domains() {
    let tmp = TempDir::new("trimmed-poly-comp");
    // ISO 10303-42:
    //   - 4-point POLYLINE #20 has domain [0, 3]: (0,0)->(10,0)->(10,10)->(0,10)
    //     * #21 trimmed [1.0, 2.0] (.T.) => (10,0,0) -> (10,10,0)
    //     * #22 trimmed [1.5, 2.5] (.T.) => (10,5,0) -> (10,10,0) -> (5,10,0)
    //     * #23 trimmed [2.0, 1.0] (.F.) => (10,10,0) -> (10,0,0)
    //   - 2-segment COMPOSITE_CURVE #34 of two [0, 1] B-splines has accumulated domain [0, 2]:
    //     * #35 trimmed [1.0, 2.0] (.T.) => segment 1: (10,0,0) -> (10,10,0)
    //     * #36 trimmed [0.5, 1.5] (.T.) => (5,0,0) -> (10,5,0)
    //   - Asymmetric COMPOSITE_CURVE #44 combining 3-point POLYLINE [0, 2] + [2, 10] B-spline
    //     (span 8) => accumulated domain [0, 10]:
    //     * #45 trimmed [2.0, 6.0] (.T.) => first half of segment 1: (10,10,0) -> (5,10,0)
    //   - OFFSET_CURVE_3D of smooth 3-point collinear POLYLINE #48 (domain [0, 2]) trimmed [1, 2]:
    //     * #47 => second segment offset by +1 along ref_dir(+Z) x +X = (0, +1, 0) => (10,1)..(20,1)
    let step = "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('TRIMMED_CURVE on POLYLINE and COMPOSITE_CURVE STEP domains'),'2;1');\n\
         FILE_NAME('trimmed_poly_comp.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(10.,10.,0.));\n\
         #13=CARTESIAN_POINT('',(0.,10.,0.));\n\
         #15=CARTESIAN_POINT('',(20.,0.,0.));\n\
         #14=DIRECTION('',(0.,0.,1.));\n\
         #20=POLYLINE('',(#10,#11,#12,#13));\n\
         #21=TRIMMED_CURVE('',#20,(PARAMETER_VALUE(1.)),(PARAMETER_VALUE(2.)),.T.,.PARAMETER.);\n\
         #22=TRIMMED_CURVE('',#20,(PARAMETER_VALUE(1.5)),(PARAMETER_VALUE(2.5)),.T.,.PARAMETER.);\n\
         #23=TRIMMED_CURVE('',#20,(PARAMETER_VALUE(2.)),(PARAMETER_VALUE(1.)),.F.,.PARAMETER.);\n\
         #30=B_SPLINE_CURVE_WITH_KNOTS('',1,(#10,#11),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);\n\
         #31=B_SPLINE_CURVE_WITH_KNOTS('',1,(#11,#12),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);\n\
         #32=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#30);\n\
         #33=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#31);\n\
         #34=COMPOSITE_CURVE('',(#32,#33),.F.);\n\
         #35=TRIMMED_CURVE('',#34,(PARAMETER_VALUE(1.)),(PARAMETER_VALUE(2.)),.T.,.PARAMETER.);\n\
         #36=TRIMMED_CURVE('',#34,(PARAMETER_VALUE(0.5)),(PARAMETER_VALUE(1.5)),.T.,.PARAMETER.);\n\
         #40=POLYLINE('',(#10,#11,#12));\n\
         #41=B_SPLINE_CURVE_WITH_KNOTS('',1,(#12,#13),.UNSPECIFIED.,.F.,.F.,(2,2),(2.,10.),.UNSPECIFIED.);\n\
         #42=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#40);\n\
         #43=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#41);\n\
         #44=COMPOSITE_CURVE('',(#42,#43),.F.);\n\
         #45=TRIMMED_CURVE('',#44,(PARAMETER_VALUE(2.)),(PARAMETER_VALUE(6.)),.T.,.PARAMETER.);\n\
         #48=POLYLINE('',(#10,#11,#15));\n\
         #46=OFFSET_CURVE_3D('',#48,1.,.U.,#14);\n\
         #47=TRIMMED_CURVE('',#46,(PARAMETER_VALUE(1.)),(PARAMETER_VALUE(2.)),.T.,.PARAMETER.);\n\
         #60=TRIMMED_CURVE('',#41,(PARAMETER_VALUE(4.)),(PARAMETER_VALUE(8.)),.T.,.PARAMETER.);\n\
         #61=TRIMMED_CURVE('',#60,(PARAMETER_VALUE(5.)),(PARAMETER_VALUE(7.)),.T.,.PARAMETER.);\n\
         #62=TRIMMED_CURVE('',#20,(PARAMETER_VALUE(0.5)),(PARAMETER_VALUE(2.5)),.T.,.PARAMETER.);\n\
         #63=TRIMMED_CURVE('',#62,(PARAMETER_VALUE(1.)),(PARAMETER_VALUE(2.)),.T.,.PARAMETER.);\n\
         #50=GEOMETRIC_CURVE_SET('',(#21,#22,#23,#35,#36,#45,#47,#61,#63));\n\
         ENDSEC;\nEND-ISO-10303-21;\n";

    let path = tmp.path().join("trimmed_poly_comp.step");
    fs::write(&path, step).expect("write trimmed_poly_comp.step");
    let (wire, _) =
        read_step_with_report(&path).expect("import trimmed POLYLINE and COMPOSITE_CURVE");
    assert_eq!(wire.kind, BodyKind::Wire);
    assert_eq!(wire.edges.len(), 9);
    validate(&wire).expect("trimmed polyline/composite wire validates");

    // 1. POLYLINE [1, 2] (.T.) => (10,0,0) -> (10,10,0)
    let p12 = wire.curve(wire.edges[0].curve).expect("poly [1,2]");
    assert!(p12.point_at(0.0).distance(Point3::new(10.0, 0.0, 0.0)) < 1e-6);
    assert!(p12.point_at(1.0).distance(Point3::new(10.0, 10.0, 0.0)) < 1e-6);

    // 2. POLYLINE [1.5, 2.5] (.T.) => (10,5,0) -> (10,10,0) -> (5,10,0)
    let p_mid = wire.curve(wire.edges[1].curve).expect("poly [1.5,2.5]");
    assert!(p_mid.point_at(0.0).distance(Point3::new(10.0, 5.0, 0.0)) < 1e-6);
    assert!(p_mid.point_at(0.5).distance(Point3::new(10.0, 10.0, 0.0)) < 1e-6);
    assert!(p_mid.point_at(1.0).distance(Point3::new(5.0, 10.0, 0.0)) < 1e-6);

    // 3. POLYLINE [2, 1] (.F.) => (10,10,0) -> (10,0,0)
    let p_rev = wire.curve(wire.edges[2].curve).expect("poly [2,1] rev");
    assert!(p_rev.point_at(0.0).distance(Point3::new(10.0, 10.0, 0.0)) < 1e-6);
    assert!(p_rev.point_at(1.0).distance(Point3::new(10.0, 0.0, 0.0)) < 1e-6);

    // 4. 2-segment COMPOSITE_CURVE [1, 2] => segment 1: (10,0,0) -> (10,10,0)
    let c12 = wire.curve(wire.edges[3].curve).expect("comp [1,2]");
    assert!(c12.point_at(0.0).distance(Point3::new(10.0, 0.0, 0.0)) < 1e-6);
    assert!(c12.point_at(1.0).distance(Point3::new(10.0, 10.0, 0.0)) < 1e-6);

    // 5. 2-segment COMPOSITE_CURVE [0.5, 1.5] => (5,0,0) -> (10,5,0)
    let c_mid = wire.curve(wire.edges[4].curve).expect("comp [0.5,1.5]");
    assert!(c_mid.point_at(0.0).distance(Point3::new(5.0, 0.0, 0.0)) < 1e-6);
    assert!(c_mid.point_at(0.5).distance(Point3::new(10.0, 0.0, 0.0)) < 1e-6);
    assert!(c_mid.point_at(1.0).distance(Point3::new(10.0, 5.0, 0.0)) < 1e-6);

    // 6. Asymmetric COMPOSITE_CURVE (POLYLINE[0,2] + B-spline[2,10]) trimmed [2, 6] => (10,10) -> (5,10)
    let c_asym = wire.curve(wire.edges[5].curve).expect("asym comp [2,6]");
    assert!(c_asym.point_at(0.0).distance(Point3::new(10.0, 10.0, 0.0)) < 1e-6);
    assert!(c_asym.point_at(1.0).distance(Point3::new(5.0, 10.0, 0.0)) < 1e-6);

    // 7. OFFSET_CURVE_3D of smooth 3-point POLYLINE (domain [0, 2]) trimmed [1.0, 2.0] => (10,1)..(20,1)
    let p_off = wire.curve(wire.edges[6].curve).expect("offset poly [1,2]");
    assert!(p_off.point_at(0.0).distance(Point3::new(10.0, 1.0, 0.0)) < 1e-4);
    assert!(p_off.point_at(1.0).distance(Point3::new(20.0, 1.0, 0.0)) < 1e-4);

    // 8. Nested TRIMMED_CURVE on non-zero-start [2, 10] B-spline -> [4, 8] -> [5, 7]:
    //    #41 runs linearly from (10,10,0) at u=2 to (0,10,0) at u=10:
    //    u=5 => x=6.25, u=7 => x=3.75.
    let nested_bspline = wire
        .curve(wire.edges[7].curve)
        .expect("nested bspline [5,7]");
    assert!(
        nested_bspline
            .point_at(0.0)
            .distance(Point3::new(6.25, 10.0, 0.0))
            < 1e-5
    );
    assert!(
        nested_bspline
            .point_at(1.0)
            .distance(Point3::new(3.75, 10.0, 0.0))
            < 1e-5
    );

    // 9. Nested TRIMMED_CURVE on 4-pt POLYLINE [0, 3] -> [0.5, 2.5] -> [1.0, 2.0] => (10,0)..(10,10)
    let nested_poly = wire.curve(wire.edges[8].curve).expect("nested poly [1,2]");
    assert!(
        nested_poly
            .point_at(0.0)
            .distance(Point3::new(10.0, 0.0, 0.0))
            < 1e-5
    );
    assert!(
        nested_poly
            .point_at(1.0)
            .distance(Point3::new(10.0, 10.0, 0.0))
            < 1e-5
    );
}

#[test]
fn edge_curve_subinterval_of_analytic_trimmed_curve() {
    let tmp = TempDir::new("trimmed-subinterval-edge");
    // Quarter-cylinder solid (r=5, z in [2, 8], theta in [0, pi/2], exact V = 37.5 * pi) whose
    // EDGE_CURVEs reference wider analytic TRIMMED_CURVEs and bound them to edge vertices:
    //   - vertical edge #77 (z in [2, 8]) uses a LINE TRIMMED_CURVE over [0, 12]
    //   - bottom arc #71 ([0, pi/2]) uses a CCW CIRCLE TRIMMED_CURVE over [-pi/4, 3*pi/4]
    //   - top arc #74 ([0, pi/2], same_sense=.F.) uses a CW CIRCLE TRIMMED_CURVE over [-pi/4, 3*pi/4]
    let step = format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('EDGE_CURVE subinterval of analytic TRIMMED_CURVE'),'2;1');\n\
         FILE_NAME('trimmed_subinterval.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,2.));\n\
         #11=CARTESIAN_POINT('',(5.,0.,2.));\n\
         #12=CARTESIAN_POINT('',(0.,5.,2.));\n\
         #13=CARTESIAN_POINT('',(0.,0.,8.));\n\
         #14=CARTESIAN_POINT('',(5.,0.,8.));\n\
         #15=CARTESIAN_POINT('',(0.,5.,8.));\n\
         #16=CARTESIAN_POINT('',(5.,0.,0.));\n\
         #20=VERTEX_POINT('',#10);\n\
         #21=VERTEX_POINT('',#11);\n\
         #22=VERTEX_POINT('',#12);\n\
         #23=VERTEX_POINT('',#13);\n\
         #24=VERTEX_POINT('',#14);\n\
         #25=VERTEX_POINT('',#15);\n\
         #30=DIRECTION('',(1.,0.,0.));\n\
         #31=DIRECTION('',(0.,1.,0.));\n\
         #32=DIRECTION('',(0.,0.,1.));\n\
         #33=DIRECTION('',(-1.,0.,0.));\n\
         #34=DIRECTION('',(0.,-1.,0.));\n\
         #35=DIRECTION('',(0.,0.,-1.));\n\
         #36=VECTOR('',#30,5.);\n\
         #37=VECTOR('',#34,5.);\n\
         #38=VECTOR('',#32,6.);\n\
         #39=VECTOR('',#32,1.);\n\
         #40=AXIS2_PLACEMENT_3D('',#10,#32,#30);\n\
         #41=AXIS2_PLACEMENT_3D('',#13,#32,#30);\n\
         #42=AXIS2_PLACEMENT_3D('',#10,#35,#30);\n\
         #43=AXIS2_PLACEMENT_3D('',#10,#34,#30);\n\
         #44=AXIS2_PLACEMENT_3D('',#10,#33,#31);\n\
         #45=AXIS2_PLACEMENT_3D('',#13,#35,#30);\n\
         #50=CIRCLE('',#40,5.);\n\
         #51=CIRCLE('',#45,5.);\n\
         #52=TRIMMED_CURVE('',#50,(PARAMETER_VALUE({})),(PARAMETER_VALUE({})),.T.,.PARAMETER.);\n\
         #53=TRIMMED_CURVE('',#51,(PARAMETER_VALUE({})),(PARAMETER_VALUE({})),.T.,.PARAMETER.);\n\
         #54=LINE('',#10,#36);\n\
         #55=LINE('',#12,#37);\n\
         #56=LINE('',#13,#36);\n\
         #57=LINE('',#15,#37);\n\
         #58=LINE('',#10,#38);\n\
         #59=LINE('',#16,#39);\n\
         #61=TRIMMED_CURVE('',#59,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(12.)),.T.,.PARAMETER.);\n\
         #60=LINE('',#12,#38);\n\
         #70=EDGE_CURVE('',#20,#21,#54,.T.);\n\
         #71=EDGE_CURVE('',#21,#22,#52,.T.);\n\
         #72=EDGE_CURVE('',#22,#20,#55,.T.);\n\
         #73=EDGE_CURVE('',#23,#24,#56,.T.);\n\
         #74=EDGE_CURVE('',#24,#25,#53,.F.);\n\
         #75=EDGE_CURVE('',#25,#23,#57,.T.);\n\
         #76=EDGE_CURVE('',#20,#23,#58,.T.);\n\
         #77=EDGE_CURVE('',#21,#24,#61,.T.);\n\
         #78=EDGE_CURVE('',#22,#25,#60,.T.);\n\
         #80=PLANE('',#42);\n\
         #81=PLANE('',#41);\n\
         #82=PLANE('',#43);\n\
         #83=PLANE('',#44);\n\
         #84=CYLINDRICAL_SURFACE('',#40,5.);\n\
         #100=ORIENTED_EDGE('',*,*,#72,.F.);\n\
         #101=ORIENTED_EDGE('',*,*,#71,.F.);\n\
         #102=ORIENTED_EDGE('',*,*,#70,.F.);\n\
         #103=EDGE_LOOP('',(#100,#101,#102));\n\
         #104=FACE_OUTER_BOUND('',#103,.T.);\n\
         #105=ADVANCED_FACE('',(#104),#80,.T.);\n\
         #110=ORIENTED_EDGE('',*,*,#73,.T.);\n\
         #111=ORIENTED_EDGE('',*,*,#74,.T.);\n\
         #112=ORIENTED_EDGE('',*,*,#75,.T.);\n\
         #113=EDGE_LOOP('',(#110,#111,#112));\n\
         #114=FACE_OUTER_BOUND('',#113,.T.);\n\
         #115=ADVANCED_FACE('',(#114),#81,.T.);\n\
         #120=ORIENTED_EDGE('',*,*,#70,.T.);\n\
         #121=ORIENTED_EDGE('',*,*,#77,.T.);\n\
         #122=ORIENTED_EDGE('',*,*,#73,.F.);\n\
         #123=ORIENTED_EDGE('',*,*,#76,.F.);\n\
         #124=EDGE_LOOP('',(#120,#121,#122,#123));\n\
         #125=FACE_OUTER_BOUND('',#124,.T.);\n\
         #126=ADVANCED_FACE('',(#125),#82,.T.);\n\
         #130=ORIENTED_EDGE('',*,*,#72,.T.);\n\
         #131=ORIENTED_EDGE('',*,*,#76,.T.);\n\
         #132=ORIENTED_EDGE('',*,*,#75,.F.);\n\
         #133=ORIENTED_EDGE('',*,*,#78,.F.);\n\
         #134=EDGE_LOOP('',(#130,#131,#132,#133));\n\
         #135=FACE_OUTER_BOUND('',#134,.T.);\n\
         #136=ADVANCED_FACE('',(#135),#83,.T.);\n\
         #140=ORIENTED_EDGE('',*,*,#71,.T.);\n\
         #141=ORIENTED_EDGE('',*,*,#78,.T.);\n\
         #142=ORIENTED_EDGE('',*,*,#74,.F.);\n\
         #143=ORIENTED_EDGE('',*,*,#77,.F.);\n\
         #144=EDGE_LOOP('',(#140,#141,#142,#143));\n\
         #145=FACE_OUTER_BOUND('',#144,.T.);\n\
         #146=ADVANCED_FACE('',(#145),#84,.T.);\n\
         #150=CLOSED_SHELL('',(#105,#115,#126,#136,#146));\n\
         #151=MANIFOLD_SOLID_BREP('trimmed_subinterval_wedge',#150);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        -std::f64::consts::FRAC_PI_4,
        3.0 * std::f64::consts::FRAC_PI_4,
        -std::f64::consts::FRAC_PI_4,
        3.0 * std::f64::consts::FRAC_PI_4,
    );

    let path = tmp.path().join("trimmed_subinterval.step");
    fs::write(&path, step).expect("write trimmed_subinterval.step");
    let (body, _) = read_step_with_report(&path).expect("import subinterval TRIMMED_CURVE solid");
    validate(&body).expect("subinterval TRIMMED_CURVE solid validates");
    let (healed, hrep) = heal_body(&body, HealOptions::industrial()).expect("heal solid");
    assert_eq!(hrep.post_check.total(), 0, "{:?}", hrep.post_check);
    let mesh = tessellate(&healed, healed.tolerance).expect("tessellate solid");
    assert!(is_closed(&mesh), "subinterval solid must be watertight");
    let expected_vol = 37.5 * PI;
    let vol = mass::volume(&healed);
    assert!(
        (vol - expected_vol).abs() / expected_vol <= 1e-4,
        "subinterval TRIMMED_CURVE volume {vol:.6} vs expected {expected_vol:.6}"
    );
    let rt_path = tmp.path().join("trimmed_subinterval_rt.step");
    write_step(&rt_path, &healed, Unit::Millimetre).expect("re-export solid");
    verify_occt_solid_readback(&rt_path, vol, "trimmed_subinterval", 1e-3)
        .expect("OCCT check on subinterval analytic TRIMMED_CURVE solid");
}

#[test]
fn nested_trimmed_circle_and_ellipse_preserve_analytic_angle_parameterization() {
    let tmp = TempDir::new("nested-analytic-trims");
    let pi_2 = std::f64::consts::FRAC_PI_2;
    let pi_8 = std::f64::consts::FRAC_PI_8;
    // Nested TRIMMED_CURVE on CIRCLE [0, pi/2] -> [0, pi/8], ELLIPSE [0, pi/2] -> [0, pi/8],
    // plus reversed inner sense CIRCLE [pi/2 -> 0, .F.] -> [pi/8 -> 0, .T.].
    let step = format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Nested analytic TRIMMED_CURVE on CIRCLE and ELLIPSE'),'2;1');\n\
         FILE_NAME('nested_analytic.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #20=CIRCLE('',#13,10.);\n\
         #21=TRIMMED_CURVE('',#20,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_2})),.T.,.PARAMETER.);\n\
         #22=TRIMMED_CURVE('',#21,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_8})),.T.,.PARAMETER.);\n\
         #30=ELLIPSE('',#13,12.,6.);\n\
         #31=TRIMMED_CURVE('',#30,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_2})),.T.,.PARAMETER.);\n\
         #32=TRIMMED_CURVE('',#31,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_8})),.T.,.PARAMETER.);\n\
         #41=TRIMMED_CURVE('',#20,(PARAMETER_VALUE({pi_2})),(PARAMETER_VALUE(0.)),.F.,.PARAMETER.);\n\
         #42=TRIMMED_CURVE('',#41,(PARAMETER_VALUE({pi_8})),(PARAMETER_VALUE(0.)),.T.,.PARAMETER.);\n\
         #50=GEOMETRIC_CURVE_SET('',(#22,#32,#42));\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );

    let path = tmp.path().join("nested_analytic.step");
    fs::write(&path, step).expect("write nested_analytic.step");
    let (wire, _) =
        read_step_with_report(&path).expect("import nested analytic TRIMMED_CURVE wire");
    assert_eq!(wire.kind, BodyKind::Wire);
    assert_eq!(wire.edges.len(), 3);
    validate(&wire).expect("nested analytic TRIMMED_CURVE wire validates");

    let c_arc = wire.curve(wire.edges[0].curve).expect("nested circle arc");
    assert!(matches!(c_arc, cadio_model::CurveDef::Circle { .. }));
    let c_end = c_arc.point_at(1.0);
    let expected_c_end = Point3::new(10.0 * pi_8.cos(), 10.0 * pi_8.sin(), 0.0);
    assert!(
        c_end.distance(expected_c_end) < 1e-9,
        "nested CIRCLE end {:?} vs exact pi/8 {:?}",
        c_end,
        expected_c_end
    );
    assert!((c_end.y.atan2(c_end.x) - pi_8).abs() < 1e-9);

    let e_arc = wire.curve(wire.edges[1].curve).expect("nested ellipse arc");
    assert!(matches!(e_arc, cadio_model::CurveDef::Ellipse { .. }));
    let e_end = e_arc.point_at(1.0);
    let expected_e_end = Point3::new(12.0 * pi_8.cos(), 6.0 * pi_8.sin(), 0.0);
    assert!(
        e_end.distance(expected_e_end) < 1e-9,
        "nested ELLIPSE end {:?} vs exact pi/8 {:?}",
        e_end,
        expected_e_end
    );

    let rev_arc = wire
        .curve(wire.edges[2].curve)
        .expect("reversed nested circle arc");
    assert!(matches!(rev_arc, cadio_model::CurveDef::Circle { .. }));
    assert!(rev_arc.point_at(0.0).distance(expected_c_end) < 1e-9);
    assert!(rev_arc.point_at(1.0).distance(Point3::new(10.0, 0.0, 0.0)) < 1e-9);

    // Out-of-range outer trim [0, pi] on inner [0, pi/2] must be refused cleanly.
    let oob_step = format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Out-of-range nested TRIMMED_CURVE'),'2;1');\n\
         FILE_NAME('nested_oob.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #20=CIRCLE('',#13,10.);\n\
         #21=TRIMMED_CURVE('',#20,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_2})),.T.,.PARAMETER.);\n\
         #22=TRIMMED_CURVE('',#21,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({PI})),.T.,.PARAMETER.);\n\
         #50=GEOMETRIC_CURVE_SET('',(#22));\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );
    let oob_path = tmp.path().join("nested_oob.step");
    fs::write(&oob_path, oob_step).expect("write nested_oob.step");
    assert!(
        read_step_with_report(&oob_path).is_err(),
        "nested TRIMMED_CURVE outside inner arc must refuse cleanly"
    );
}
