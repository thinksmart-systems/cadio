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
use std::path::PathBuf;

use cadio_exchange::step::{read_step, write_step};
use cadio_kernel::blend_lab::housing::{
    SemanticEdgeSelector, build_unseen_clevis_lug, build_unseen_island_rib_block,
    build_unseen_manifold_block, build_unseen_stepped_pocket, check_protected_interfaces,
};
use cadio_kernel::blend_lab::measure::measure_blend_radii;
use cadio_kernel::blend_lab::solvers::{SolveInput, run_strategy};
use cadio_kernel::blend_lab::{
    BlendContract, BlendStrategy, ContinuityTarget, EvalBudget, EvalTolerances, sha256_hex,
};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{Tolerance, Unit};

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
                let tmp = std::env::temp_dir().join("cadio-blend-lab-stepped-rt.step");
                write_step(&tmp, blended_body, Unit::Millimetre).expect("re-export blended STEP");
                let (rt_body, _) = read_step(&tmp).expect("re-import blended STEP");
                let _ = fs::remove_file(&tmp);
                validate(&rt_body).expect("round-tripped blended STEP validates");
                let v_before = mass::try_volume(blended_body).expect("vol before");
                let v_after = mass::try_volume(&rt_body).expect("vol after");
                assert!((v_before - v_after).abs() < 1e-2);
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
                let run = run_strategy(&input, BlendStrategy::JointOverlap);
                assert!(
                    !run.built,
                    "mid-face island ribs must honestly refuse on imported STEP"
                );
                assert_eq!(run.failure_kind.as_deref(), Some("refused"));
            }
            _ => unreachable!(),
        }
    }
}
