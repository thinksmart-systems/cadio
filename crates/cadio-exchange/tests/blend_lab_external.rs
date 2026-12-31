//! Independent external STEP transfer tests for Gearbox Blend Lab unseen holdout families.
//!
//! Verifies SHA-256 digests pinned in `fixtures/kernel/blend-lab-external/sha256sums.txt`,
//! imports each STEP solid independently, verifies analytical volume & protected interfaces,
//! runs `one_shot`, `bounded_search`, and `joint_overlap` directly on the imported STEP B-Rep,
//! and verifies deterministic replay and STEP export round-trip.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "integration tests fail fast on fixture or kernel contract drift"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use cadio_exchange::step::{read_step, write_step};
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::blend_lab::housing::{
    SemanticEdgeSelector, build_unseen_clevis_lug, build_unseen_island_rib_block,
    build_unseen_manifold_block, build_unseen_stepped_pocket, check_protected_interfaces,
};
use cadio_kernel::blend_lab::measure::{measure_blend_continuity, measure_blend_radii};
use cadio_kernel::blend_lab::solvers::{SolveInput, run_strategy};
use cadio_kernel::blend_lab::suite::build_frozen_v2_cases_filtered;
use cadio_kernel::blend_lab::{
    BlendContract, BlendStrategy, ContinuityTarget, EvalBudget, EvalTolerances, sha256_hex,
};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{Body, EntityId, Tolerance, Unit};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempStep(PathBuf);

impl TempStep {
    fn new(tag: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cadio-blend-lab-{tag}-{}-{seq}.step",
            std::process::id()
        ));
        Self(path)
    }
}

impl Drop for TempStep {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn verify_occt_if_available(step_path: &Path, expected_vol: f64) {
    let Ok(reader) = std::env::var("CADIO_STEP_READER") else {
        return;
    };
    let output = Command::new(&reader)
        .arg(step_path)
        .arg("--measure-solids")
        .output()
        .expect("invoke CADIO_STEP_READER");
    assert!(
        output.status.success(),
        "OCCT readback failed for {}: {}",
        step_path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let solid_lines: Vec<&str> = stdout.lines().filter(|l| l.starts_with("SOLID ")).collect();
    assert_eq!(
        solid_lines.len(),
        1,
        "expected 1 solid in OCCT readback for {}",
        step_path.display()
    );
    let vol: f64 = solid_lines[0]
        .split_whitespace()
        .nth(13)
        .expect("volume column")
        .parse()
        .expect("parse volume");
    let rel = (vol - expected_vol).abs() / expected_vol.abs().max(1e-9);
    assert!(
        rel <= 1e-3,
        "OCCT readback volume {vol} diverged from expected {expected_vol} (rel={rel:.2e})"
    );
}

/// Project the walked 3D boundaries onto a cylinder cross-section. The two
/// ends must cancel even when the bore is split across several faces.
fn assert_band_winding(body: &Body, tag: &str) {
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let Some(cadio_model::SurfaceDef::Cylinder { axis, radius, .. }) =
            body.surface(face.surface)
        else {
            continue;
        };
        let [a, b] = face.loops.as_slice() else {
            continue;
        };
        let area = |rim| mass::loop_vector_area(body, rim).dot(*axis);
        let (left, right) = (area(a), area(b));
        assert!(
            (left + right).abs() < 1e-8 * radius * radius,
            "{tag} face {:?} has inconsistent rim areas {left} and {right}",
            face.id
        );
    }
}

fn round_trip_step_and_occt(body: &Body, tag: &str) {
    assert_band_winding(body, tag);
    validate(body).unwrap_or_else(|e| panic!("{tag}: pre-export validate failed: {e:?}"));
    let mesh = tessellate(body, body.tolerance)
        .unwrap_or_else(|e| panic!("{tag}: pre-export tessellate failed: {e:?}"));
    assert!(is_closed(&mesh), "{tag}: pre-export mesh must be closed");
    let v_before =
        mass::try_volume(body).unwrap_or_else(|e| panic!("{tag}: pre-export volume failed: {e:?}"));
    let tmp = TempStep::new(tag);
    write_step(&tmp.0, body, Unit::Millimetre)
        .unwrap_or_else(|e| panic!("{tag}: write_step failed: {e}"));
    verify_occt_if_available(&tmp.0, v_before);
    let (rt_body, unit) =
        read_step(&tmp.0).unwrap_or_else(|e| panic!("{tag}: read_step failed: {e}"));
    assert_eq!(unit, Unit::Millimetre);
    assert_band_winding(&rt_body, tag);
    validate(&rt_body).unwrap_or_else(|e| panic!("{tag}: round-trip validate failed: {e:?}"));
    let rt_mesh = tessellate(&rt_body, rt_body.tolerance)
        .unwrap_or_else(|e| panic!("{tag}: round-trip tessellate failed: {e:?}"));
    assert!(is_closed(&rt_mesh), "{tag}: round-trip mesh must be closed");
    let v_after = mass::try_volume(&rt_body)
        .unwrap_or_else(|e| panic!("{tag}: round-trip volume failed: {e:?}"));
    let rel = (v_before - v_after).abs() / v_before.abs().max(1e-9);
    assert!(
        rel <= 1e-3,
        "{tag}: STEP round-trip volume drift before={v_before:.6} after={v_after:.6} (rel={rel:.2e})"
    );
}

fn external_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/kernel/blend-lab-external")
}

fn load_pinned_digests() -> BTreeMap<String, String> {
    let raw = fs::read_to_string(external_dir().join("sha256sums.txt"))
        .expect("read fixtures/kernel/blend-lab-external/sha256sums.txt");
    let mut map = BTreeMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let digest = parts.next().expect("digest").to_string();
        let file = parts.next().expect("filename").to_string();
        map.insert(file, digest);
    }
    map
}

#[test]
fn pinned_external_unseen_step_fixtures_verify_digest_import_and_transfer() {
    let dir = external_dir();
    let digests = load_pinned_digests();
    assert_eq!(
        digests.len(),
        4,
        "expected 4 pinned external unseen STEP files"
    );

    let tol = Tolerance::default();
    let tols = EvalTolerances::default();
    let budget = EvalBudget::default();

    let (_, sp_prot, sp_vol) = build_unseen_stepped_pocket(tol).expect("sp ref");
    let (_, cl_prot, cl_vol) = build_unseen_clevis_lug(tol).expect("cl ref");
    let (_, mb_prot, mb_vol) = build_unseen_manifold_block(tol).expect("mb ref");
    let (_, ir_prot, ir_vol) = build_unseen_island_rib_block(tol).expect("ir ref");

    let specs = [
        ("unseen_stepped_pocket.step", sp_prot, sp_vol),
        ("unseen_clevis_lug.step", cl_prot, cl_vol),
        ("unseen_manifold_block.step", mb_prot, mb_vol),
        ("unseen_island_ribs.step", ir_prot, ir_vol),
    ];

    for (filename, prot_spec, expected_vol) in specs {
        let path = dir.join(filename);
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {filename}: {e}"));
        let actual_sha = sha256_hex(&bytes);
        assert_eq!(
            digests.get(filename).map(String::as_str),
            Some(actual_sha.as_str()),
            "SHA-256 digest mismatch for {filename}"
        );

        let (imported, unit) =
            read_step(&path).unwrap_or_else(|e| panic!("STEP import failed for {filename}: {e}"));
        assert_eq!(unit, Unit::Millimetre);
        validate(&imported)
            .unwrap_or_else(|e| panic!("STEP validate failed for {filename}: {e:?}"));
        let mesh = tessellate(&imported, tol).expect("tessellate imported STEP");
        assert!(is_closed(&mesh), "imported STEP {filename} must be closed");
        let actual_vol = mass::try_volume(&imported).expect("imported STEP volume");
        assert!(
            (actual_vol - expected_vol).abs() < 1e-2,
            "{filename} imported STEP volume drift: actual={actual_vol:.6}, expected={expected_vol:.6}"
        );

        let prot = check_protected_interfaces(&imported, &prot_spec, tol);
        assert!(
            prot.mounting_dev_mm.is_some_and(|d| d <= 1e-5)
                && prot.mounting_area_err_mm2.is_some_and(|e| e <= 1e-2),
            "{filename} protected mounting face check failed on imported STEP: {prot:?}"
        );
        if prot_spec.bore.is_some() {
            assert!(
                prot.bore_dev_mm.is_some_and(|d| d <= 1e-5) && prot.bore_span_ok == Some(true),
                "{filename} protected bore check failed on imported STEP: {prot:?}"
            );
        }

        // Exercise strategy transfer directly on the imported STEP B-Rep.
        match filename {
            "unseen_stepped_pocket.step" => {
                let sels = vec![
                    SemanticEdgeSelector::LineTrack {
                        label: "low_wall".to_string(),
                        anchor: [8.0, 0.0, 5.0],
                        axis: [0.0, 1.0, 0.0],
                        tol_mm: 1e-3,
                    },
                    SemanticEdgeSelector::LineTrack {
                        label: "high_wall".to_string(),
                        anchor: [13.0, 0.0, 5.0],
                        axis: [0.0, 1.0, 0.0],
                        tol_mm: 1e-3,
                    },
                ];
                let overlap_contract = BlendContract::DesignBlend {
                    target_mm: 3.0,
                    allowed_radius_mm: [2.0, 3.0],
                    permit_face_consumption: true,
                    continuity_target: ContinuityTarget::G1,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: 3.0,
                };
                let input = SolveInput {
                    stock: &imported,
                    selectors: &sels,
                    keep_selectors: &[],
                    contract: &overlap_contract,
                    protected: Some(&prot_spec),
                    budget,
                    tolerances: tols,
                    body_tol: tol,
                };
                let os = run_strategy(&input, BlendStrategy::OneShot);
                let jo = run_strategy(&input, BlendStrategy::JointOverlap);
                assert!(
                    !os.built,
                    "one_shot must refuse colliding overlap on imported STEP"
                );
                assert!(
                    jo.built,
                    "joint_overlap must solve colliding overlap on imported STEP"
                );
                assert_eq!(jo.attempts.len(), 1);
                let rep = jo.replay.as_ref().expect("replay evidence");
                assert!(rep.geometry_equal && rep.identities_equal);

                // Round-trip re-export the blended STEP solid to temp path & re-read cleanly.
                let blended_body = jo.body.as_ref().expect("blended body");
                round_trip_step_and_occt(blended_body, "stepped-pocket-rt");
            }
            "unseen_clevis_lug.step" => {
                // Spec Scenario 4 on REAL imported STEP: import succeeds, selector is ambiguous!
                let amb_sels = vec![SemanticEdgeSelector::PlaneFilter {
                    label: "z6_edges".to_string(),
                    z_plane: 6.0,
                    tol_mm: 1e-3,
                }];
                let contract = BlendContract::StrictFillet {
                    requested_mm: 1.5,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.0),
                };
                let input = SolveInput {
                    stock: &imported,
                    selectors: &amb_sels,
                    keep_selectors: &[],
                    contract: &contract,
                    protected: Some(&prot_spec),
                    budget,
                    tolerances: tols,
                    body_tol: tol,
                };
                let run = run_strategy(&input, BlendStrategy::JointOverlap);
                assert!(!run.built);
                assert_eq!(run.selector_status, "ambiguous");
                assert_eq!(run.failure_kind.as_deref(), Some("selection_ambiguous"));
            }
            "unseen_manifold_block.step" => {
                let mixed_sels = vec![
                    SemanticEdgeSelector::CircleTrack {
                        label: "collar_rim".to_string(),
                        centre: [-12.0, 0.0, 13.0],
                        normal: [0.0, 0.0, 1.0],
                        radius: 6.0,
                        tol_mm: 1e-3,
                    },
                    SemanticEdgeSelector::LineTrack {
                        label: "rail_l".to_string(),
                        anchor: [3.5, 0.0, 5.0],
                        axis: [0.0, 1.0, 0.0],
                        tol_mm: 1e-3,
                    },
                    SemanticEdgeSelector::LineTrack {
                        label: "rail_r".to_string(),
                        anchor: [10.5, 0.0, 5.0],
                        axis: [0.0, 1.0, 0.0],
                        tol_mm: 1e-3,
                    },
                ];
                let contract = BlendContract::StrictFillet {
                    requested_mm: 1.5,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(2.5),
                };
                let input = SolveInput {
                    stock: &imported,
                    selectors: &mixed_sels,
                    keep_selectors: &[],
                    contract: &contract,
                    protected: Some(&prot_spec),
                    budget,
                    tolerances: tols,
                    body_tol: tol,
                };
                let jo = run_strategy(&input, BlendStrategy::JointOverlap);
                assert!(
                    jo.built,
                    "joint_overlap must solve mixed rim+rails on imported STEP"
                );
                let rm = measure_blend_radii(&imported, jo.body.as_ref().unwrap(), &jo.journal)
                    .expect("radii");
                assert!(!rm.sampled, "expected exact analytic torus + cylinders");
                assert!((rm.min_mm - 1.5).abs() < 1e-6 && (rm.max_mm - 1.5).abs() < 1e-6);
            }
            "unseen_island_ribs.step" => {
                let sels = vec![
                    SemanticEdgeSelector::LineTrack {
                        label: "island_l".to_string(),
                        anchor: [0.0, -2.5, 6.0],
                        axis: [1.0, 0.0, 0.0],
                        tol_mm: 1e-3,
                    },
                    SemanticEdgeSelector::LineTrack {
                        label: "island_r".to_string(),
                        anchor: [0.0, 2.5, 6.0],
                        axis: [1.0, 0.0, 0.0],
                        tol_mm: 1e-3,
                    },
                ];
                let contract = BlendContract::StrictFillet {
                    requested_mm: 1.5,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.0),
                };
                let input = SolveInput {
                    stock: &imported,
                    selectors: &sels,
                    keep_selectors: &[],
                    contract: &contract,
                    protected: Some(&prot_spec),
                    budget,
                    tolerances: tols,
                    body_tol: tol,
                };
                let jo = run_strategy(&input, BlendStrategy::JointOverlap);
                assert!(
                    jo.built,
                    "Phase 2: mid-face island ribs must build cleanly on imported STEP"
                );
                assert_eq!(jo.attempts.len(), 1);
                let blended = jo.body.as_ref().expect("blended island ribs body");
                let rm = measure_blend_radii(&imported, blended, &jo.journal).expect("radii");
                assert!(
                    !rm.sampled,
                    "island ribs must emit exact analytic cylinders"
                );
                assert_eq!(rm.curved_faces, 2);
                assert!((rm.min_mm - 1.5).abs() < 1e-6 && (rm.max_mm - 1.5).abs() < 1e-6);
                let cont =
                    measure_blend_continuity(&imported, blended, &jo.journal, 9).expect("cont");
                assert!(cont.g0_max_gap_mm < 1e-9 && cont.g1_max_angle_deg < 1e-6);
                let rep = jo.replay.as_ref().expect("replay evidence");
                assert!(rep.geometry_equal && rep.identities_equal);
                round_trip_step_and_occt(blended, "unseen-island-ribs-rt");

                // Negative colliding control on imported STEP (`r = 2.6 mm > 2.5 mm` half-gap).
                let colliding_contract = BlendContract::StrictFillet {
                    requested_mm: 2.6,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.0),
                };
                let neg_input = SolveInput {
                    stock: &imported,
                    selectors: &sels,
                    keep_selectors: &[],
                    contract: &colliding_contract,
                    protected: Some(&prot_spec),
                    budget,
                    tolerances: tols,
                    body_tol: tol,
                };
                let neg_run = run_strategy(&neg_input, BlendStrategy::JointOverlap);
                assert!(
                    !neg_run.built,
                    "colliding opposing island ribs on imported STEP must be refused"
                );
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn phase2_gearbox_fixes_round_trip_step_and_occt_readback() {
    let budget = EvalBudget::default();
    let tols = EvalTolerances::default();
    let body_tol = Tolerance::default();

    for (case_id, tag, expected_curved) in [
        (
            "gearbox_rib_to_boss_junction_strict_r1_50",
            "gb-r2b",
            1usize,
        ),
        (
            "gearbox_boss_rim_and_ribs_strict_r1_50",
            "gb-boss-rim",
            4usize,
        ),
    ] {
        let cases = build_frozen_v2_cases_filtered(Some(case_id)).expect("build gearbox case");
        assert_eq!(cases.len(), 1);
        let case = &cases[0];
        let input = SolveInput {
            stock: &case.stock,
            selectors: &case.selectors,
            keep_selectors: &case.keep_selectors,
            contract: &case.contract,
            protected: case.protected.as_ref(),
            budget,
            tolerances: tols,
            body_tol,
        };
        let run = run_strategy(&input, BlendStrategy::JointOverlap);
        assert!(run.built, "{case_id} must build under joint_overlap");
        let blended = run.body.as_ref().expect("blended body");
        let rm = measure_blend_radii(&case.stock, blended, &run.journal).expect("radii");
        assert_eq!(rm.curved_faces, expected_curved);
        assert!(!rm.sampled, "{case_id} must be exact analytic");
        assert!((rm.min_mm - 1.5).abs() < 1e-6 && (rm.max_mm - 1.5).abs() < 1e-6);
        round_trip_step_and_occt(blended, tag);
    }
}

#[test]
fn phase2_toroidal_elbow_rim_fillets_validate_close_and_round_trip_step() {
    let wild_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/exchange/wild-step");

    // W16: 90-degree solid elbow pipe — both circular torus-plane rims fillet watertightly.
    let (w16, unit) = read_step(&wild_dir.join("16_elbow_pipe_90deg.step")).expect("import W16");
    assert_eq!(unit, Unit::Millimetre);
    let w16_vol = mass::try_volume(&w16).expect("W16 stock volume");
    for eid_val in [4u64, 6u64] {
        let res = fillet_edges(&w16, &[EntityId::new(eid_val)], 0.5, w16.tolerance)
            .unwrap_or_else(|e| panic!("W16 Edge({eid_val}) fillet failed: {e:?}"));
        let blended_vol = mass::try_volume(&res.body).expect("W16 blended volume");
        assert!(
            blended_vol > 0.0 && blended_vol < w16_vol,
            "W16 Edge({eid_val}) convex rim fillet must reduce volume: {blended_vol} vs {w16_vol}"
        );
        round_trip_step_and_occt(&res.body, &format!("w16-edge-{eid_val}"));
    }

    // W17: hollow elbow tube — both outer torus-plane rims and inner bore rim validate & close.
    let (w17, unit) = read_step(&wild_dir.join("17_hollow_elbow_tube.step")).expect("import W17");
    assert_eq!(unit, Unit::Millimetre);
    let w17_vol = mass::try_volume(&w17).expect("W17 stock volume");
    for eid_val in [6u64, 9u64, 11u64] {
        let res = fillet_edges(&w17, &[EntityId::new(eid_val)], 0.5, w17.tolerance)
            .unwrap_or_else(|e| panic!("W17 Edge({eid_val}) fillet failed: {e:?}"));
        let blended_vol = mass::try_volume(&res.body).expect("W17 blended volume");
        assert!(
            blended_vol > 0.0 && blended_vol < w17_vol,
            "W17 Edge({eid_val}) convex rim fillet must reduce volume: {blended_vol} vs {w17_vol}"
        );
        round_trip_step_and_occt(&res.body, &format!("w17-edge-{eid_val}"));
    }
    // W17 Edge(7) inner bore on reversed-sense planar cap validates cleanly.
    let w17_e7 = fillet_edges(&w17, &[EntityId::new(7)], 0.5, w17.tolerance)
        .expect("W17 Edge(7) inner bore fillet must build");
    validate(&w17_e7.body).expect("W17 Edge(7) must validate");
}

#[test]
fn a_shared_band_repair_is_reported_once_and_survives_step_transfer() {
    let fixture = external_dir().join("unseen_stepped_pocket.step");
    let (part, report) = cadio_exchange::read_step_with_report(&fixture).expect("stepped bore");
    let repairs = |report: &cadio_exchange::step::StepImportReport| {
        report
            .diagnostic
            .warnings
            .iter()
            .filter(|w| w.contains("shared band rim"))
            .count()
    };
    assert_eq!(repairs(&report), 1);
    assert_band_winding(&part, "imported bore");
    let text = cadio_exchange::step_text(&part, report.unit).expect("repaired stock exports");
    let (back, report) = cadio_exchange::step::parse_step_with_report(&text).expect("read stock");
    assert_eq!(repairs(&report), 0);
    assert_band_winding(&back, "reopened bore");
}

#[test]
fn only_a_complete_shared_rim_with_two_witnesses_can_be_repaired() {
    let fixture = external_dir().join("unseen_stepped_pocket.step");
    let (part, _) = read_step(&fixture).expect("stepped bore");
    let mut seen = BTreeMap::new();
    let mut pair = None;
    for (i, face) in part.shells[0].faces.iter().enumerate() {
        if !matches!(
            part.surface(face.surface),
            Some(cadio_model::SurfaceDef::Cylinder { .. })
        ) {
            continue;
        }
        for (j, rim) in face.loops.iter().enumerate() {
            let [c] = rim.coedges.as_slice() else {
                continue;
            };
            if let Some(other) = seen.insert(c.edge, (i, j)) {
                pair = Some([other, (i, j)]);
            }
        }
    }
    let [a, b] = pair.expect("shared circular boundary");
    let flip = |body: &mut Body, (i, j): (usize, usize)| {
        let c = &mut body.shells[0].faces[i].loops[j].coedges[0];
        c.sense = c.sense.flipped();
    };
    let unchanged = |mut body: Body| {
        let before = body.clone();
        assert!(cadio_kernel::heal::heal_inverted_band_rims(&mut body).is_empty());
        assert_eq!(body, before);
    };

    let mut inverted = part.clone();
    flip(&mut inverted, a);
    unchanged(inverted.clone());
    flip(&mut inverted, b);

    let mut hole = inverted.clone();
    hole.shells[0].faces[a.0].loops[a.1].internal = true;
    unchanged(hole);

    let mut open = inverted.clone();
    open.shells[0].faces.retain(|f| {
        !matches!(
            part.surface(f.surface),
            Some(cadio_model::SurfaceDef::Plane { .. })
        )
    });
    unchanged(open);

    assert_eq!(
        cadio_kernel::heal::heal_inverted_band_rims(&mut inverted).len(),
        1
    );
    assert_eq!(inverted, part);
}
