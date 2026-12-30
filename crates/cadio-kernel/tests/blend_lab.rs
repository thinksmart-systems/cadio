//! Integration tests for Gearbox Blend Lab housing geometry, signed reference sections,
//! protected interfaces, overlapping trim-region clustering, replay equality, and unseen families.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "integration tests fail fast with clear diagnostics"
)]

use cadio_kernel::blend::fillet_edges;
use cadio_kernel::blend_lab::housing::{
    GearboxHousingSpec, SelectionOutcome, SemanticEdgeSelector, build_unseen_clevis_lug,
    build_unseen_island_rib_block, build_unseen_manifold_block, build_unseen_stepped_pocket,
    check_protected_interfaces, resolve_selector,
};
use cadio_kernel::blend_lab::measure::{
    canonical_body_digest, measure_blend_continuity, measure_blend_radii,
};
use cadio_kernel::blend_lab::solvers::{
    SolveInput, cluster_overlapping_trim_regions, execute_recipe_in_process,
    run_strategy_with_executor,
};
use cadio_kernel::blend_lab::suite::{
    build_frozen_v2_cases, build_frozen_v2_cases_filtered, evaluate_case,
};
use cadio_kernel::blend_lab::{
    AttemptExecOutcome, BlendStrategy, EvalBudget, EvalTolerances, sha256_hex,
};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsCurve,
    NurbsCurve2, NurbsSurface, PCurve, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, TopologyJournal, Vector3, Vertex,
};

#[test]
fn sha256_matches_nist_fips_180_4_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn gearbox_housing_variants_match_analytical_volume_and_protected_interfaces() {
    let tol = Tolerance::default();
    for (name, spec) in [
        ("default", GearboxHousingSpec::default()),
        ("narrow_pitch", GearboxHousingSpec::narrow_pitch()),
        ("close_boss", GearboxHousingSpec::close_boss()),
        ("thin_wall", GearboxHousingSpec::thin_wall()),
    ] {
        let body = spec
            .build(tol)
            .unwrap_or_else(|e| panic!("housing `{name}` failed to build: {e}"));
        validate(&body).unwrap_or_else(|e| panic!("housing `{name}` failed validate: {e:?}"));
        let mesh = tessellate(&body, tol).expect("tessellate housing");
        assert!(is_closed(&mesh), "housing `{name}` mesh must be closed");

        let actual_vol = mass::try_volume(&body).expect("housing volume");
        let expected_vol = spec.analytical_stock_volume_mm3();
        assert!(
            (actual_vol - expected_vol).abs() < 1e-3,
            "housing `{name}` volume mismatch: actual={actual_vol:.6}, expected={expected_vol:.6}"
        );

        let prot = check_protected_interfaces(&body, &spec.protected_interfaces(), tol);
        assert!(
            prot.mounting_dev_mm.is_some_and(|d| d <= 1e-6),
            "housing `{name}` mounting plane dev: {prot:?}"
        );
        assert!(
            prot.mounting_area_err_mm2.is_some_and(|e| e <= 1e-3),
            "housing `{name}` mounting area err: {prot:?}"
        );
        assert!(
            prot.bore_dev_mm.is_some_and(|d| d <= 1e-6) && prot.bore_span_ok == Some(true),
            "housing `{name}` bore check failed: {prot:?}"
        );

        let mut rib_ids = Vec::new();
        for sel in spec.outer_bay_rib_root_selectors() {
            match resolve_selector(&body, &sel) {
                SelectionOutcome::Unique(eid) => rib_ids.push(eid),
                other => panic!("housing `{name}` selector `{}` -> {other:?}", sel.label()),
            }
        }
        assert!(
            matches!(
                resolve_selector(&body, &spec.boss_top_rim_selector()),
                SelectionOutcome::Unique(_) | SelectionOutcome::Ring(_)
            ),
            "housing `{name}` boss top rim selector failed"
        );
        for sel in spec.rib_to_boss_junction_selectors() {
            assert!(
                matches!(resolve_selector(&body, &sel), SelectionOutcome::Unique(_)),
                "housing `{name}` rib-to-boss selector `{}` failed",
                sel.label()
            );
        }

        // Verify overlapping trim-region clustering detects the disjoint opposing ribs sharing
        // the flange floor face and measures their exact clear channel gap.
        let analysis = cluster_overlapping_trim_regions(&body, &rib_ids, 2.5, tol);
        assert_eq!(analysis.clusters.len(), 1);
        assert_eq!(analysis.overlap_pair_count, 1);
        let gap = analysis.min_opposing_gap_by_cluster[&0];
        assert!(
            (gap - spec.rib_gap).abs() < 1e-6,
            "housing `{name}` measured opposing gap {gap:.6} != {}",
            spec.rib_gap
        );
    }
}

#[test]
fn unseen_family_stocks_validate_and_match_analytical_volumes() {
    let tol = Tolerance::default();
    let families: [(&str, Result<_, _>); 4] = [
        ("unseen_stepped_pocket", build_unseen_stepped_pocket(tol)),
        ("unseen_clevis_lug", build_unseen_clevis_lug(tol)),
        ("unseen_manifold_block", build_unseen_manifold_block(tol)),
        ("unseen_island_ribs", build_unseen_island_rib_block(tol)),
    ];
    for (name, res) in families {
        let (body, prot_spec, expected_vol) =
            res.unwrap_or_else(|e| panic!("unseen `{name}` build failed: {e}"));
        validate(&body).unwrap_or_else(|e| panic!("unseen `{name}` failed validate: {e:?}"));
        let mesh = tessellate(&body, tol).expect("tessellate unseen");
        assert!(is_closed(&mesh), "unseen `{name}` mesh must be closed");
        let actual_vol = mass::try_volume(&body).expect("unseen volume");
        assert!(
            (actual_vol - expected_vol).abs() < 1e-3,
            "unseen `{name}` volume mismatch: actual={actual_vol:.6}, expected={expected_vol:.6}"
        );
        let prot = check_protected_interfaces(&body, &prot_spec, tol);
        assert!(
            prot.mounting_dev_mm.is_some_and(|d| d <= 1e-6)
                && prot.mounting_area_err_mm2.is_some_and(|e| e <= 1e-3),
            "unseen `{name}` mounting interface failed: {prot:?}"
        );
        if prot_spec.bore.is_some() {
            assert!(
                prot.bore_dev_mm.is_some_and(|d| d <= 1e-6) && prot.bore_span_ok == Some(true),
                "unseen `{name}` bore check failed: {prot:?}"
            );
        }
    }
}

#[test]
fn comparative_strategies_preserve_contracts_and_replay_identically() {
    let cases = build_frozen_v2_cases().expect("build frozen v2 cases");
    assert_eq!(cases.len(), 32, "expected exact 32 frozen v2 cases");
    let budget = EvalBudget::default();
    let tols = EvalTolerances::default();

    let find_case = |id: &str| {
        cases
            .iter()
            .find(|c| c.case_id == id)
            .unwrap_or_else(|| panic!("missing frozen case `{id}`"))
    };

    // 1. Gearbox overlapping design blend: one_shot refuses, bounded_search succeeds in 5 attempts,
    //    joint_overlap succeeds in 1 attempt with exact tangent seam and zero protected drift.
    let gb_overlap = find_case("gearbox_outer_bay_design_overlap_r3_50");
    let os = evaluate_case(gb_overlap, BlendStrategy::OneShot, budget, tols);
    let bs = evaluate_case(gb_overlap, BlendStrategy::BoundedSearch, budget, tols);
    let jo = evaluate_case(gb_overlap, BlendStrategy::JointOverlap, budget, tols);
    assert_eq!(os["built"], false);
    assert_eq!(os["failure"], "refused");
    assert_eq!(bs["built"], true);
    assert!(bs["attempt_count"].as_u64().unwrap() > 1);
    assert_eq!(jo["built"], true);
    assert_eq!(jo["attempt_count"], 1);
    assert_eq!(jo["topology_events"]["flat_consumed"], true);
    assert_eq!(jo["topology_events"]["shared_seam_created"], true);
    assert_eq!(jo["topology_events"]["protected_mounting_dev_mm"], 0.0);
    assert_eq!(jo["topology_events"]["protected_bore_dev_mm"], 0.0);
    assert_eq!(jo["replay"]["identities_equal"], true);

    // 2. Negative strict control: zero false acceptances across all 3 strategies.
    let gb_neg = find_case("gearbox_outer_bay_strict_r3_20");
    for strat in [
        BlendStrategy::OneShot,
        BlendStrategy::BoundedSearch,
        BlendStrategy::JointOverlap,
    ] {
        let obs = evaluate_case(gb_neg, strat, budget, tols);
        assert_eq!(obs["built"], false);
        assert_eq!(obs["failure"], "refused");
    }

    // 3. Unseen mixed collar rim + opposing rails: one_shot drops to NURBS (4 faces, no land),
    //    bounded_search finds exact analytic solution on attempt 2, joint_overlap solves in 1 attempt!
    let mb_mixed = find_case("unseen_manifold_mixed_rim_and_rails_strict_r1_50");
    let mb_os = evaluate_case(mb_mixed, BlendStrategy::OneShot, budget, tols);
    let mb_bs = evaluate_case(mb_mixed, BlendStrategy::BoundedSearch, budget, tols);
    let mb_jo = evaluate_case(mb_mixed, BlendStrategy::JointOverlap, budget, tols);
    assert_eq!(mb_os["curved_faces"], 4);
    assert_eq!(mb_os["radius_sampled"], true);
    assert_eq!(mb_bs["curved_faces"], 3);
    assert_eq!(mb_bs["radius_sampled"], false);
    assert_eq!(mb_bs["attempt_count"], 2);
    assert_eq!(mb_bs["replay"]["identities_equal"], true);
    assert_eq!(mb_jo["curved_faces"], 3);
    assert_eq!(mb_jo["radius_sampled"], false);
    assert_eq!(mb_jo["attempt_count"], 1);
    assert_eq!(mb_jo["land_mm"], 4.0);
    assert_eq!(mb_jo["replay"]["identities_equal"], true);

    // 4. Unseen ambiguous selector: cleanly reported as selection_ambiguous with 0 attempts.
    let amb = find_case("unseen_clevis_lug_ambiguous_selector");
    let amb_obs = evaluate_case(amb, BlendStrategy::JointOverlap, budget, tols);
    assert_eq!(amb_obs["built"], false);
    assert_eq!(amb_obs["selector_status"], "ambiguous");
    assert_eq!(amb_obs["failure"], "selection_ambiguous");
}

#[test]
fn canonical_body_digest_detects_nurbs_knots_face_domains_and_coedge_pcurves() {
    // Regression test: canonical_body_digest must cover complete geometry and trimming data
    // (NURBS surface knots_u/knots_v, NURBS curve knots, face domains, loop metadata, coedge pcurves).
    let tol = Tolerance::default();
    let cases = build_frozen_v2_cases_filtered(Some("rib_roots_strict_r2_99"))
        .expect("build filtered case");
    assert_eq!(cases.len(), 1);
    let mut base = cases[0].stock.clone();

    // Attach a valid rational NURBS surface, NURBS 3D curve, face domain, and NURBS 2D pcurve.
    let ns = NurbsSurface {
        degree_u: 1,
        degree_v: 1,
        control: vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0)],
            vec![Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)],
        ],
        weights: vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        knots_u: vec![0.0, 0.0, 1.0, 1.0],
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
    };
    let ns_idx = base.surfaces.len();
    base.surfaces.push(SurfaceDef::nurbs(ns));
    base.shells[0].faces[0].surface = cadio_model::SurfaceRef(ns_idx);
    base.shells[0].faces[0].domain = Some(Domain::new(0.0, 1.0, 0.0, 1.0));

    let nc = NurbsCurve {
        degree: 2,
        control: vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.5, 0.25, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.5, 0.0, 0.0),
        ],
        weights: vec![1.0, 1.0, 1.0, 1.0],
        knots: vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
    };
    let nc_idx = base.curves.len();
    base.curves.push(CurveDef::Nurbs(nc));
    base.edges[0].curve = cadio_model::CurveRef(nc_idx);

    let pc = PCurve::Nurbs2(NurbsCurve2 {
        degree: 2,
        control: vec![
            Point2::new(0.0, 0.0),
            Point2::new(0.5, 0.1),
            Point2::new(1.0, 0.0),
            Point2::new(1.5, 0.0),
        ],
        weights: vec![1.0, 1.0, 1.0, 1.0],
        knots: vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
    });
    base.shells[0].faces[0].loops[0].coedges[0].pcurve = Some(pc);

    let orig_geom = canonical_body_digest(&base, false);
    let orig_id = canonical_body_digest(&base, true);
    assert_eq!(orig_geom.len(), 64);
    assert_eq!(orig_id.len(), 64);

    // 1. Mutating NURBS surface knots_u must change both digests.
    let mut m_ku = base.clone();
    if let SurfaceDef::Nurbs(ref mut surf) = m_ku.surfaces[ns_idx] {
        surf.knots_u[2] = 2.0;
        surf.knots_u[3] = 2.0;
    }
    assert_ne!(canonical_body_digest(&m_ku, false), orig_geom);
    assert_ne!(canonical_body_digest(&m_ku, true), orig_id);

    // 2. Mutating NURBS surface knots_v must change both digests.
    let mut m_kv = base.clone();
    if let SurfaceDef::Nurbs(ref mut surf) = m_kv.surfaces[ns_idx] {
        surf.knots_v[2] = 3.0;
        surf.knots_v[3] = 3.0;
    }
    assert_ne!(canonical_body_digest(&m_kv, false), orig_geom);
    assert_ne!(canonical_body_digest(&m_kv, true), orig_id);

    // 3. Mutating face.domain must change both digests.
    let mut m_dom = base.clone();
    m_dom.shells[0].faces[0].domain = Some(Domain::new(0.0, 0.9, 0.0, 1.0));
    assert_ne!(canonical_body_digest(&m_dom, false), orig_geom);
    assert_ne!(canonical_body_digest(&m_dom, true), orig_id);

    // 4. Mutating coedge.pcurve knots (and removing pcurve) must change both digests.
    let mut m_pc = base.clone();
    if let Some(PCurve::Nurbs2(ref mut p)) = m_pc.shells[0].faces[0].loops[0].coedges[0].pcurve {
        p.knots[3] = 0.6;
    }
    assert_ne!(canonical_body_digest(&m_pc, false), orig_geom);
    assert_ne!(canonical_body_digest(&m_pc, true), orig_id);

    let mut m_no_pc = base.clone();
    m_no_pc.shells[0].faces[0].loops[0].coedges[0].pcurve = None;
    assert_ne!(canonical_body_digest(&m_no_pc, false), orig_geom);

    // 5. Mutating 3D CurveDef::Nurbs interior knot must change both digests.
    let mut m_ck = base.clone();
    if let CurveDef::Nurbs(ref mut c) = m_ck.curves[nc_idx] {
        c.knots[3] = 0.65;
    }
    assert_ne!(canonical_body_digest(&m_ck, false), orig_geom);
    assert_ne!(canonical_body_digest(&m_ck, true), orig_id);

    // 6. Signed zero (-0.0 vs +0.0) normalizes identically, while 1-ULP difference is detected.
    let mut neg_zero = base.clone();
    neg_zero.vertices[0].point.x = if neg_zero.vertices[0].point.x == 0.0 {
        -0.0
    } else {
        neg_zero.vertices[0].point.x
    };
    assert_eq!(canonical_body_digest(&neg_zero, false), orig_geom);

    let mut one_ulp = base;
    one_ulp.vertices[0].point.x = f64::from_bits(one_ulp.vertices[0].point.x.to_bits() + 1);
    assert_ne!(canonical_body_digest(&one_ulp, false), orig_geom);
    let _ = tol;
}

#[test]
fn bounded_search_budget_exhaustion_tracks_cap_independently_of_candidate_success() {
    // Regression test for budget_exhausted polarity and early-stop semantics.
    let tol = Tolerance::default();
    let tols = EvalTolerances::default();

    // Case A: Truncated recipe list (cap=1 out of 3 recipes), attempt 1 is unadjusted hard-met ->
    // stops early, so cap did NOT prevent further search -> budget_exhausted MUST be false!
    let nominal =
        &build_frozen_v2_cases_filtered(Some("rib_roots_strict_r2_99")).expect("build nominal")[0];
    let input_nom = SolveInput {
        stock: &nominal.stock,
        selectors: &nominal.selectors,
        keep_selectors: &nominal.keep_selectors,
        contract: &nominal.contract,
        protected: nominal.protected.as_ref(),
        budget: EvalBudget {
            max_attempts: 1,
            timeout_ms_per_attempt: 5_000,
            seed: 0,
        },
        tolerances: tols,
        body_tol: tol,
    };
    let run_early = run_strategy_with_executor(
        &input_nom,
        BlendStrategy::BoundedSearch,
        execute_recipe_in_process,
    );
    assert!(run_early.built);
    assert_eq!(run_early.attempts.len(), 1);
    assert!(
        !run_early.budget_exhausted,
        "unadjusted first-attempt hit stopped early; must not report budget_exhausted=true"
    );

    // Case B: Built candidate fails hard checks (`narrow_face_strict_r2_00` or `rib_roots_strict_r3_50`
    // where attempt 1 builds a mismatch under strict contract), and cap truncates remaining candidates ->
    // MUST report budget_exhausted=true!
    let mismatch_case = &build_frozen_v2_cases_filtered(Some("rib_roots_strict_r3_50"))
        .expect("build mismatch case")[0];
    let input_mis = SolveInput {
        stock: &mismatch_case.stock,
        selectors: &mismatch_case.selectors,
        keep_selectors: &mismatch_case.keep_selectors,
        contract: &mismatch_case.contract,
        protected: mismatch_case.protected.as_ref(),
        budget: EvalBudget {
            max_attempts: 2, // 3 recipes exist (together, seq_forward, seq_reverse) -> truncated!
            timeout_ms_per_attempt: 5_000,
            seed: 0,
        },
        tolerances: tols,
        body_tol: tol,
    };
    let run_cap_mis = run_strategy_with_executor(
        &input_mis,
        BlendStrategy::BoundedSearch,
        execute_recipe_in_process,
    );
    assert_eq!(run_cap_mis.attempts.len(), 2);
    assert!(
        run_cap_mis.budget_exhausted,
        "truncated search that did not stop early must report budget_exhausted=true even if a mismatch built"
    );

    // Case C: Same case with cap=8 (all 3 recipes fit, nothing truncated) -> budget_exhausted MUST be false!
    let input_full = SolveInput {
        budget: EvalBudget::default(),
        ..input_mis.clone()
    };
    let run_full = run_strategy_with_executor(
        &input_full,
        BlendStrategy::BoundedSearch,
        execute_recipe_in_process,
    );
    assert!(
        !run_full.budget_exhausted,
        "exhausting all 3 generated recipes under cap=8 must not claim budget_exhausted=true"
    );

    // Case D: Truncated design_blend where an adjusted hit does NOT early-stop and cap cuts off
    // later candidates -> budget_exhausted MUST be true!
    let design_case = &build_frozen_v2_cases_filtered(Some("rib_roots_design_overlap_r3_50"))
        .expect("build design case")[0];
    let input_des = SolveInput {
        stock: &design_case.stock,
        selectors: &design_case.selectors,
        keep_selectors: &design_case.keep_selectors,
        contract: &design_case.contract,
        protected: design_case.protected.as_ref(),
        budget: EvalBudget {
            max_attempts: 4, // 5 recipes exist -> truncates design_min_r!
            timeout_ms_per_attempt: 5_000,
            seed: 0,
        },
        tolerances: tols,
        body_tol: tol,
    };
    let run_des = run_strategy_with_executor(
        &input_des,
        BlendStrategy::BoundedSearch,
        execute_recipe_in_process,
    );
    assert!(run_des.built);
    assert_eq!(run_des.attempts.len(), 4);
    assert!(
        run_des.budget_exhausted,
        "adjusted hit did not stop early and cap=4 truncated candidate 5; must report budget_exhausted=true"
    );
}

#[test]
fn isolated_attempt_executor_recovers_after_timeout_and_crash_and_enforces_wall_budget() {
    let tol = Tolerance::default();
    let tols = EvalTolerances::default();
    let nominal =
        &build_frozen_v2_cases_filtered(Some("rib_roots_strict_r2_99")).expect("build nominal")[0];
    let input = SolveInput {
        stock: &nominal.stock,
        selectors: &nominal.selectors,
        keep_selectors: &nominal.keep_selectors,
        contract: &nominal.contract,
        protected: nominal.protected.as_ref(),
        budget: EvalBudget {
            max_attempts: 6,
            timeout_ms_per_attempt: 5_000,
            seed: 0,
        },
        tolerances: tols,
        body_tol: tol,
    };

    // 1. Attempt 1 times out, Attempt 2 crashes, Attempt 3 succeeds cleanly (and replay succeeds).
    let mut call_idx = 0usize;
    let run = run_strategy_with_executor(&input, BlendStrategy::BoundedSearch, |inp, recipe| {
        call_idx += 1;
        match call_idx {
            1 => AttemptExecOutcome::TimedOut {
                duration_us: 5_000_000,
                reason: "simulated attempt timeout".to_string(),
            },
            2 => AttemptExecOutcome::Crashed {
                duration_us: 12_000,
                exit_code: Some(101),
                reason: "simulated attempt panic".to_string(),
            },
            _ => execute_recipe_in_process(inp, recipe),
        }
    });
    assert!(run.built, "attempt 3 must recover after timeout + crash");
    assert_eq!(run.attempts.len(), 3);
    assert_eq!(run.attempts[0].status, "timeout");
    assert_eq!(run.attempts[0].exit_code, None);
    assert_eq!(run.attempts[1].status, "crash");
    assert_eq!(run.attempts[1].exit_code, Some(101));
    assert_eq!(run.attempts[2].status, "met");
    assert!(run.replay.as_ref().is_some_and(|r| r.identities_equal));

    // 2. Cumulative attempt budget (`max_attempts * timeout_ms_per_attempt = 120 ms`) stops search
    //    before attempting remaining recipes.
    let tight_wall = SolveInput {
        budget: EvalBudget {
            max_attempts: 6,
            timeout_ms_per_attempt: 20, // total cumulative budget = 120 ms
            seed: 0,
        },
        ..input
    };
    let mut wall_calls = 0usize;
    let run_wall =
        run_strategy_with_executor(&tight_wall, BlendStrategy::BoundedSearch, |_inp, _rec| {
            wall_calls += 1;
            AttemptExecOutcome::Failed {
                kind: "refused".to_string(),
                reason: "slow refusal".to_string(),
                duration_us: 150_000, // 150 ms > 100 ms wall budget
                exit_code: Some(0),
            }
        });
    assert_eq!(wall_calls, 1, "wall budget must stop before attempt 2");
    assert!(!run_wall.built);
    assert!(run_wall.budget_exhausted);
    assert_eq!(run_wall.failure_kind.as_deref(), Some("timeout"));
}

#[test]
fn nurbs_continuity_measures_defective_contact_rail_with_large_g1_kink() {
    // Regression test: a NURBS blend ribbon whose v=0 rail is G1-tangent (0 deg) but whose
    // v=1 rail has a 60 deg normal kink MUST NOT exclude the defective v=1 rail as an end cap,
    // while still excluding the transverse constant-u end caps at u=0 and u=1.
    let tol = Tolerance::default();
    let r = 1.0_f64;
    let w_mid = std::f64::consts::FRAC_1_SQRT_2;
    let ribbon_surf = SurfaceDef::nurbs(
        NurbsSurface::new(
            1,
            2,
            vec![
                vec![
                    Point3::new(0.0, 0.0, 0.0),
                    Point3::new(0.0, r, 0.0),
                    Point3::new(0.0, r, r),
                ],
                vec![
                    Point3::new(10.0, 0.0, 0.0),
                    Point3::new(10.0, r, 0.0),
                    Point3::new(10.0, r, r),
                ],
            ],
            vec![vec![1.0, w_mid, 1.0], vec![1.0, w_mid, 1.0]],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("valid quarter-cylinder NURBS ribbon"),
    );

    // At v=0 (y=0, z=0), ribbon normal is +Z (matches floor_surf normal (0, 0, 1) -> 0 deg G1).
    // At v=1 (y=1, z=1), ribbon normal is -Y (0, -1, 0). Give wall_surf a tilted normal
    // rotated 60 deg away from -Y -> 60 deg G1 kink (exceeds old 45 deg filter!).
    let angle = 60.0_f64.to_radians();
    let kinked_normal = Vector3::new(0.0, -angle.cos(), angle.sin());

    let surfaces = vec![
        ribbon_surf, // 0: blend ribbon
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0)), // 1: floor (0 deg)
        SurfaceDef::plane(Point3::new(0.0, r, r), kinked_normal), // 2: wall (60 deg kink!)
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(-1.0, 0.0, 0.0)), // 3: u=0 end cap
        SurfaceDef::plane(Point3::new(10.0, 0.0, 0.0), Vector3::new(1.0, 0.0, 0.0)), // 4: u=1 end cap
    ];

    let v00 = EntityId::new(1);
    let v10 = EntityId::new(2);
    let v11 = EntityId::new(3);
    let v01 = EntityId::new(4);
    let vertices = vec![
        Vertex {
            id: v00,
            point: Point3::new(0.0, 0.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: v10,
            point: Point3::new(10.0, 0.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: v11,
            point: Point3::new(10.0, r, r),
            tolerance: tol,
        },
        Vertex {
            id: v01,
            point: Point3::new(0.0, r, r),
            tolerance: tol,
        },
    ];

    let e_rail0 = EntityId::new(10); // v = 0 contact rail
    let e_cap1 = EntityId::new(11); // u = 1 transverse end cap
    let e_rail1 = EntityId::new(12); // v = 1 contact rail (60 deg kink!)
    let e_cap0 = EntityId::new(13); // u = 0 transverse end cap

    let arc_curve = |x: f64| {
        CurveDef::Nurbs(
            NurbsCurve::new(
                2,
                vec![
                    Point3::new(x, 0.0, 0.0),
                    Point3::new(x, r, 0.0),
                    Point3::new(x, r, r),
                ],
                vec![1.0, w_mid, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .expect("valid arc curve"),
        )
    };
    let curves = vec![
        CurveDef::line(Point3::new(0.0, 0.0, 0.0), Point3::new(10.0, 0.0, 0.0)),
        arc_curve(10.0),
        CurveDef::line(Point3::new(10.0, r, r), Point3::new(0.0, r, r)),
        arc_curve(0.0),
    ];
    let edges = vec![
        Edge {
            id: e_rail0,
            curve: CurveRef(0),
            vertices: [v00, v10],
            tolerance: tol,
        },
        Edge {
            id: e_cap1,
            curve: CurveRef(1),
            vertices: [v10, v11],
            tolerance: tol,
        },
        Edge {
            id: e_rail1,
            curve: CurveRef(2),
            vertices: [v11, v01],
            tolerance: tol,
        },
        Edge {
            id: e_cap0,
            curve: CurveRef(3),
            vertices: [v01, v00],
            tolerance: tol,
        },
    ];

    let blend_face_id = EntityId::new(100);
    let faces = vec![
        Face {
            id: blend_face_id,
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![
                Coedge {
                    edge: e_rail0,
                    sense: Sense::Forward,
                    pcurve: Some(PCurve::Line2 {
                        from: Point2::new(0.0, 0.0),
                        to: Point2::new(1.0, 0.0),
                    }),
                },
                Coedge {
                    edge: e_cap1,
                    sense: Sense::Forward,
                    pcurve: Some(PCurve::Line2 {
                        from: Point2::new(1.0, 0.0),
                        to: Point2::new(1.0, 1.0),
                    }),
                },
                Coedge {
                    edge: e_rail1,
                    sense: Sense::Forward,
                    pcurve: Some(PCurve::Line2 {
                        from: Point2::new(1.0, 1.0),
                        to: Point2::new(0.0, 1.0),
                    }),
                },
                Coedge {
                    edge: e_cap0,
                    sense: Sense::Forward,
                    pcurve: Some(PCurve::Line2 {
                        from: Point2::new(0.0, 1.0),
                        to: Point2::new(0.0, 0.0),
                    }),
                },
            ])],
            domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
            tolerance: tol,
        },
        Face {
            id: EntityId::new(101),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![Coedge {
                edge: e_rail0,
                sense: Sense::Reversed,
                pcurve: None,
            }])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(102),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![Coedge {
                edge: e_rail1,
                sense: Sense::Reversed,
                pcurve: None,
            }])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(103),
            surface: SurfaceRef(3),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![Coedge {
                edge: e_cap0,
                sense: Sense::Reversed,
                pcurve: None,
            }])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(104),
            surface: SurfaceRef(4),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![Coedge {
                edge: e_cap1,
                sense: Sense::Reversed,
                pcurve: None,
            }])],
            domain: None,
            tolerance: tol,
        },
    ];

    let body = Body {
        id: EntityId::new(999),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    };
    let mut stock = body.clone();
    stock.shells[0].faces.retain(|f| f.id != blend_face_id);
    let mut journal = TopologyJournal::default();
    journal.created(blend_face_id);

    let cont = measure_blend_continuity(&stock, &body, &journal, 7)
        .expect("continuity evidence must be produced");
    assert_eq!(
        cont.seam_count, 2,
        "must measure both contact rails and exclude both transverse end caps: {cont:?}"
    );
    assert!(
        (cont.g1_max_angle_deg - 60.0).abs() < 1e-3,
        "must detect the 60 deg G1 discontinuity on the defective v=1 contact rail: {cont:?}"
    );

    // Regression test: if ONE contact seam fails measurement (e.g., degenerate zero-normal surface
    // on wall face 102) while the other contact rail (floor face 101) measures cleanly,
    // `measure_blend_continuity` MUST return `None` (incomplete evidence) rather than silently
    // dropping the failed seam and certifying only the good seam!
    let mut degraded = body;
    degraded.surfaces[2] = SurfaceDef::Plane {
        origin: Point3::new(0.0, r, r),
        normal: Vector3::new(0.0, 0.0, 0.0),
    };
    assert!(
        measure_blend_continuity(&stock, &degraded, &journal, 7).is_none(),
        "failed contact-seam measurement must return incomplete continuity evidence (`None`)"
    );
}

#[test]
fn protected_interface_check_detects_bore_axis_and_mounting_plane_tilt() {
    // Regression test: tilting the protected bore axis by 0.01 rad (while keeping origin,
    // radius, and boundary Z-span unchanged) or tilting the mounting plane normal MUST report
    // the full geometric displacement across the protected extent rather than 0.0 mm.
    let tol = Tolerance::default();
    let spec = GearboxHousingSpec::default();
    let base = spec.build(tol).expect("build default housing");
    let prot_spec = spec.protected_interfaces();

    let clean = check_protected_interfaces(&base, &prot_spec, tol);
    assert!(clean.bore_dev_mm.is_some_and(|d| d <= 1e-6));
    assert!(clean.mounting_dev_mm.is_some_and(|d| d <= 1e-6));

    // 1. Tilt the inward bore cylinder axis by 0.01 rad around Y (keeps origin & radius exact!).
    let mut tilted_bore = base.clone();
    let bore_spec = prot_spec.bore.expect("default housing has bore");
    let mut bore_surface_mutated = false;
    for face in tilted_bore.shells.iter().flat_map(|s| &s.faces) {
        if face.sense != Sense::Reversed {
            continue;
        }
        if let Some(SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        }) = tilted_bore.surfaces.get_mut(face.surface.0)
            && (*radius - bore_spec.radius).abs() < 1e-3
            && (origin.x - bore_spec.centre_x).hypot(origin.y - bore_spec.centre_y) < 1e-3
        {
            let tilt = 0.01_f64;
            *axis = Vector3::new(tilt.sin(), 0.0, tilt.cos());
            bore_surface_mutated = true;
        }
    }
    assert!(bore_surface_mutated, "must find bore cylinder surface");

    let tilted_bore_res = check_protected_interfaces(&tilted_bore, &prot_spec, tol);
    let bore_dev = tilted_bore_res
        .bore_dev_mm
        .expect("tilted bore must still be detected and scored");
    assert!(
        bore_dev >= 0.09,
        "0.01 rad bore tilt over 20 mm height must report >= 0.09 mm displacement, got {bore_dev}"
    );

    // 2. Tilt the protected mounting plane normal by 0.01 rad while keeping origin.z == 0.0.
    let mut tilted_mount = base;
    let mut mount_mutated = false;
    for face in tilted_mount.shells.iter().flat_map(|s| &s.faces) {
        if let Some(SurfaceDef::Plane { origin, normal }) =
            tilted_mount.surfaces.get_mut(face.surface.0)
        {
            let sign = if face.sense == Sense::Forward {
                1.0
            } else {
                -1.0
            };
            if origin.z.abs() < 1e-3 && normal.z * sign < -0.999 {
                let tilt = 0.01_f64;
                *normal = Vector3::new(tilt.sin() * sign, 0.0, -tilt.cos() * sign);
                mount_mutated = true;
            }
        }
    }
    assert!(mount_mutated, "must find mounting plane surface");

    let tilted_mount_res = check_protected_interfaces(&tilted_mount, &prot_spec, tol);
    assert!(
        tilted_mount_res.mounting_dev_mm.is_none_or(|d| d > 0.1),
        "0.01 rad mounting plane tilt must fail 1e-6 mm tolerance: {tilted_mount_res:?}"
    );
}

#[test]
fn phase2_vertical_rib_to_boss_junction_is_exact_analytic_cylinder_and_valid() {
    let cases = build_frozen_v2_cases_filtered(Some("gearbox_rib_to_boss_junction_strict_r1_50"))
        .expect("build rib-to-boss case");
    assert_eq!(cases.len(), 1);
    let case = &cases[0];
    let budget = EvalBudget::default();
    let tols = EvalTolerances::default();

    for strat in [
        BlendStrategy::OneShot,
        BlendStrategy::BoundedSearch,
        BlendStrategy::JointOverlap,
    ] {
        let obs = evaluate_case(case, strat, budget, tols);
        assert_eq!(obs["built"], true, "{strat:?} must build rib-to-boss");
        assert_eq!(obs["valid"], true, "{strat:?} must validate");
        assert_eq!(obs["mesh_closed"], true, "{strat:?} must tessellate closed");
        assert_eq!(obs["curved_faces"], 1, "{strat:?} expects 1 cylinder face");
        assert_eq!(obs["radius_sampled"], false, "{strat:?} must be analytic");
        assert!(
            (obs["radius_mm"][0].as_f64().unwrap() - 1.5).abs() < 1e-6
                && (obs["radius_mm"][1].as_f64().unwrap() - 1.5).abs() < 1e-6,
            "{strat:?} exact radius mismatch: {obs}"
        );
        assert!(
            obs["continuity"]["g0_max_gap_mm"].as_f64().unwrap() < 1e-9
                && obs["continuity"]["g1_max_angle_deg"].as_f64().unwrap() < 1e-6,
            "{strat:?} continuity mismatch: {obs}"
        );
        assert_eq!(obs["topology_events"]["protected_mounting_dev_mm"], 0.0);
        assert_eq!(obs["topology_events"]["protected_bore_dev_mm"], 0.0);
        assert_eq!(obs["replay"]["geometry_equal"], true);
        assert_eq!(obs["replay"]["identities_equal"], true);
    }

    // Verify both left and right vertical rib-to-boss junctions independently produce exact
    // analytic cylinders with 4-face setback cap closure and zero G1 deviation.
    let tol = Tolerance::default();
    let spec = GearboxHousingSpec::default();
    let stock = spec.build(tol).expect("build gearbox");
    for sel in spec.rib_to_boss_junction_selectors() {
        let SelectionOutcome::Unique(eid) = resolve_selector(&stock, &sel) else {
            panic!("expected unique vertical rib-to-boss edge for {sel:?}");
        };
        let res = fillet_edges(&stock, &[eid], 1.5, tol).expect("fillet rib-to-boss");
        validate(&res.body).expect("validate rib-to-boss");
        let mesh = tessellate(&res.body, res.body.tolerance).expect("tessellate rib-to-boss");
        assert!(is_closed(&mesh), "rib-to-boss mesh must be closed");
        let rm = measure_blend_radii(&stock, &res.body, &res.journal).expect("radii");
        assert_eq!(rm.curved_faces, 1);
        assert!(!rm.sampled);
        assert!((rm.min_mm - 1.5).abs() < 1e-6 && (rm.max_mm - 1.5).abs() < 1e-6);
        let cont = measure_blend_continuity(&stock, &res.body, &res.journal, 9).expect("cont");
        assert!(cont.g0_max_gap_mm < 1e-9 && cont.g1_max_angle_deg < 1e-6);
    }
}

#[test]
fn phase2_split_circle_boss_rim_produces_exact_analytic_torus_panels() {
    let budget = EvalBudget::default();
    let tols = EvalTolerances::default();

    for case_id in [
        "gearbox_boss_rim_and_ribs_strict_r1_50",
        "gearbox_boss_rim_and_ribs_design_r1_50",
    ] {
        let cases = build_frozen_v2_cases_filtered(Some(case_id)).expect("build case");
        assert_eq!(cases.len(), 1);
        let jo = evaluate_case(&cases[0], BlendStrategy::JointOverlap, budget, tols);
        assert_eq!(jo["built"], true, "{case_id} joint_overlap must build");
        assert_eq!(jo["valid"], true);
        assert_eq!(jo["mesh_closed"], true);
        assert_eq!(jo["attempt_count"], 1);
        assert_eq!(
            jo["curved_faces"], 4,
            "{case_id} expects 2 analytic torus panels + 2 rib cylinders"
        );
        assert_eq!(jo["radius_sampled"], false);
        assert!(
            (jo["radius_mm"][0].as_f64().unwrap() - 1.5).abs() < 1e-6
                && (jo["radius_mm"][1].as_f64().unwrap() - 1.5).abs() < 1e-6
        );
        assert!(jo["continuity"]["g1_max_angle_deg"].as_f64().unwrap() < 1e-4);
        assert!(
            (jo["land_mm"].as_f64().unwrap() - 3.0).abs() < 1e-6,
            "{case_id} land_mm mismatch: {}",
            jo["land_mm"]
        );
        assert_eq!(jo["topology_events"]["protected_mounting_dev_mm"], 0.0);
        assert_eq!(jo["topology_events"]["protected_bore_dev_mm"], 0.0);
        assert_eq!(jo["replay"]["identities_equal"], true);

        if case_id == "gearbox_boss_rim_and_ribs_strict_r1_50" {
            let bs = evaluate_case(&cases[0], BlendStrategy::BoundedSearch, budget, tols);
            assert_eq!(bs["built"], true);
            assert_eq!(bs["curved_faces"], 4);
            assert_eq!(bs["radius_sampled"], false);
            assert_eq!(bs["attempt_count"], 2);
            assert_eq!(bs["replay"]["identities_equal"], true);
        }
    }
}

#[test]
fn phase2_midface_island_ribs_succeed_at_nominal_and_refuse_collision() {
    let cases = build_frozen_v2_cases_filtered(Some("unseen_island_ribs_midface_strict_r1_50"))
        .expect("build island ribs case");
    assert_eq!(cases.len(), 1);
    let budget = EvalBudget::default();
    let tols = EvalTolerances::default();

    for strat in [
        BlendStrategy::OneShot,
        BlendStrategy::BoundedSearch,
        BlendStrategy::JointOverlap,
    ] {
        let obs = evaluate_case(&cases[0], strat, budget, tols);
        assert_eq!(obs["built"], true, "{strat:?} must build island ribs");
        assert_eq!(obs["valid"], true);
        assert_eq!(obs["mesh_closed"], true);
        assert_eq!(obs["attempt_count"], 1);
        assert_eq!(obs["curved_faces"], 2);
        assert_eq!(obs["radius_sampled"], false);
        assert!(
            (obs["radius_mm"][0].as_f64().unwrap() - 1.5).abs() < 1e-6
                && (obs["radius_mm"][1].as_f64().unwrap() - 1.5).abs() < 1e-6
        );
        assert!(
            (obs["land_mm"].as_f64().unwrap() - 2.0).abs() < 1e-6,
            "{strat:?} land_mm mismatch: {}",
            obs["land_mm"]
        );
        assert!(obs["continuity"]["g0_max_gap_mm"].as_f64().unwrap() < 1e-9);
        assert!(obs["continuity"]["g1_max_angle_deg"].as_f64().unwrap() < 1e-6);
        assert_eq!(obs["replay"]["identities_equal"], true);
    }

    // Colliding opposing island ribs (`r = 2.6 mm > 2.5 mm` half-gap) and outer-boundary-escaping
    // radii (`r = 8.0 mm`) must both be cleanly refused with zero false acceptances.
    let tol = Tolerance::default();
    let (stock, _, _) = build_unseen_island_rib_block(tol).expect("build island stock");
    let sels = [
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
    let eids: Vec<EntityId> = sels
        .iter()
        .map(|s| match resolve_selector(&stock, s) {
            SelectionOutcome::Unique(id) => id,
            other => panic!("expected unique island edge, got {other:?}"),
        })
        .collect();
    assert!(
        fillet_edges(&stock, &eids, 2.6, tol).is_err(),
        "colliding opposing island ribs at r=2.6 mm must be refused"
    );
    assert!(
        fillet_edges(&stock, &eids, 8.0, tol).is_err(),
        "outer-boundary-escaping island rib fillet at r=8.0 mm must be refused"
    );
}
