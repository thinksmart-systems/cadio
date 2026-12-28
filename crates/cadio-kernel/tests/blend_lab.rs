//! Integration tests for Gearbox Blend Lab housing geometry, signed reference sections,
//! protected interfaces, overlapping trim-region clustering, replay equality, and unseen families.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "integration tests fail fast with clear diagnostics"
)]

use cadio_kernel::blend_lab::housing::{
    GearboxHousingSpec, SelectionOutcome, build_unseen_clevis_lug, build_unseen_island_rib_block,
    build_unseen_manifold_block, build_unseen_stepped_pocket, check_protected_interfaces,
    resolve_selector,
};
use cadio_kernel::blend_lab::solvers::cluster_overlapping_trim_regions;
use cadio_kernel::blend_lab::suite::{build_frozen_v2_cases, evaluate_case};
use cadio_kernel::blend_lab::{BlendStrategy, EvalBudget, EvalTolerances, sha256_hex};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::Tolerance;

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
