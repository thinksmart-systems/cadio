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

fn evaluate_dirty_case(case: &DirtyCase, tmp_dir: &Path) -> Result<(), String> {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        evaluate_dirty_case_inner(case, tmp_dir)
    }));
    match outcome {
        Ok(res) => res,
        Err(_) => Err(format!("PANIC while evaluating {}", case.id)),
    }
}

fn evaluate_dirty_case_inner(case: &DirtyCase, tmp_dir: &Path) -> Result<(), String> {
    let heal_opts = HealOptions::industrial();
    match &case.expectation {
        DirtyExpectation::RecoverableSolid {
            expected_vol,
            vol_tol_rel,
            expect_pre_open,
            expect_pre_inverted,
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
            if hrep.post_check.open_edges != 0 || hrep.post_check.inverted_faces != 0 {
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
                        "{}: volume {vol:.4} vs expected {exp:.4} (rel {rel:.5} > {vol_tol_rel})",
                        case.id
                    ));
                }
            }
            // Round-trip healed body through STEP write -> read.
            let rt_path = tmp_dir.join(format!("{}_rt.step", case.id.replace('/', "_")));
            write_step(&rt_path, &healed, Unit::Millimetre)
                .map_err(|e| format!("{}: write_step failed: {e}", case.id))?;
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
            if hrep.post_check.divergent_pcurves != 0 || hrep.post_check.missing_pcurves != 0 {
                return Err(format!(
                    "{}: pcurves not repaired cleanly: {:?}",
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
        match evaluate_dirty_case(case, tmp_dir) {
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

    let run1 = run_scorecard_pass(&cases, rt_dir.path());
    let run2 = run_scorecard_pass(&cases, rt_dir.path());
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
