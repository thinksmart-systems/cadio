//! Unit tests for Wave 4B Mold & Castings and Piping / Wire Routing data contracts
//! and typed command payloads (`cadio-model::mold`, `cadio-model::routing`,
//! `cadio-model::commands::verticals`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::collections::BTreeMap;

use cadio_model::commands::{
    ADD_ROUTING_FITTING, AddRoutingFittingParams, CREATE_PIPE_ROUTE, CREATE_WIRE_HARNESS,
    CreatePipeRouteParams, CreateWireHarnessParams, MOLD_SHRINKAGE, MOLD_SPLIT,
    MoldShrinkageParams, MoldSplitParams, OBSERVE_DRAFT_ANALYSIS, OBSERVE_ROUTING_BOM,
    ObserveDraftAnalysisParams, ObserveRoutingBomParams, validate_record,
};
use cadio_model::{
    BendViolationEntry, DraftAnalysisReport, DraftClassification, FaceDraftEntry, FittingBomRow,
    FittingSpec, HarnessBomRow, HarnessSpec, MoldBlockSpec, MoldSide, MoldSplitSpec, PipeSpec,
    PipeSpoolBomRow, RoutingBomReport, RoutingClashEntry, ShrinkageSpec, WireCutListRow, WireSpec,
};

#[test]
fn mold_contracts_round_trip_deterministically_and_refuse_invalid_params() {
    let iso = ShrinkageSpec::isotropic(1.5);
    assert!(iso.is_isotropic());
    assert_eq!(iso.scale_factors().unwrap(), [1.015, 1.015, 1.015]);
    assert!((iso.expected_volume_ratio().unwrap() - 1.015_f64.powi(3)).abs() < 1e-12);

    let aniso = ShrinkageSpec::anisotropic(1.2, 1.8, 1.0);
    assert!(!aniso.is_isotropic());
    assert_eq!(aniso.scale_factors().unwrap(), [1.012, 1.018, 1.010]);

    // Invalid shrinkage factors refuse upfront.
    assert!(ShrinkageSpec::isotropic(-100.0).validate().is_err());
    assert!(ShrinkageSpec::isotropic(-120.0).validate().is_err());
    assert!(ShrinkageSpec::isotropic(f64::NAN).validate().is_err());
    assert!(
        ShrinkageSpec::anisotropic(1.0, -100.0, 1.0)
            .validate()
            .is_err()
    );

    let split_spec = MoldSplitSpec {
        pull_direction: [0.0, 0.0, 1.0],
        min_draft_angle_deg: 2.0,
        shrinkage: Some(aniso),
        shrinkage_origin: Some([0.0, 0.0, 0.0]),
        block: MoldBlockSpec::padding(15.0, 20.0, 20.0),
        parting_plane_z: None,
    };
    assert!(split_spec.validate().is_ok());
    let json = serde_json::to_string(&split_spec).unwrap();
    let rt: MoldSplitSpec = serde_json::from_str(&json).unwrap();
    assert_eq!(split_spec, rt);

    // Invalid pull direction, draft angle, and block bounds refuse upfront.
    let mut bad_pull = split_spec.clone();
    bad_pull.pull_direction = [0.0, 0.0, 0.0];
    assert!(bad_pull.validate().is_err());

    let mut bad_draft = split_spec.clone();
    bad_draft.min_draft_angle_deg = 0.0;
    assert!(bad_draft.validate().is_err());
    bad_draft.min_draft_angle_deg = 90.0;
    assert!(bad_draft.validate().is_err());

    assert!(MoldBlockSpec::padding(0.0, 10.0, 10.0).validate().is_err());
    assert!(
        MoldBlockSpec::bounds([10.0, 0.0, 0.0], [5.0, 10.0, 10.0])
            .validate()
            .is_err()
    );

    // DraftAnalysisReport deterministic BTreeMap serialization.
    let mut faces = BTreeMap::new();
    faces.insert(
        42,
        FaceDraftEntry {
            face_id: 42,
            min_draft_deg: 2.5,
            max_draft_deg: 2.5,
            side: MoldSide::Cavity,
            classification: DraftClassification::PositiveDraft,
            ray_undercut: false,
        },
    );
    faces.insert(
        7,
        FaceDraftEntry {
            face_id: 7,
            min_draft_deg: -90.0,
            max_draft_deg: -90.0,
            side: MoldSide::Core,
            classification: DraftClassification::Undercut,
            ray_undercut: true,
        },
    );
    let report = DraftAnalysisReport {
        pull_direction: [0.0, 0.0, 1.0],
        min_draft_angle_deg: 2.0,
        faces,
        undercut_face_ids: vec![7],
        positive_draft_count: 1,
        insufficient_draft_count: 0,
        zero_draft_count: 0,
        undercut_count: 1,
    };
    let s1 = serde_json::to_string(&report).unwrap();
    let s2 = serde_json::to_string(&report).unwrap();
    assert_eq!(s1, s2);
    let rt_report: DraftAnalysisReport = serde_json::from_str(&s1).unwrap();
    assert_eq!(report, rt_report);
    assert_eq!(
        rt_report.faces.keys().copied().collect::<Vec<_>>(),
        vec![7, 42]
    );
}

#[test]
fn routing_contracts_round_trip_and_refuse_invalid_specs() {
    let pipe = PipeSpec {
        outer_diameter_mm: 20.0,
        wall_thickness_mm: 2.0,
        min_bend_radius_mm: 30.0,
        bend_radius_mm: Some(35.0),
        nominal_size_mm: Some(20.0),
        material_density_g_cm3: Some(7.85),
    };
    assert!(pipe.validate().is_ok());
    assert_eq!(pipe.inner_diameter_mm(), 16.0);
    let rt_pipe: PipeSpec = serde_json::from_str(&serde_json::to_string(&pipe).unwrap()).unwrap();
    assert_eq!(pipe, rt_pipe);

    // Invalid wall thickness (2 * wall >= od) and bend radius below min_bend_radius refuse upfront.
    let bad_wall = PipeSpec::new(20.0, 10.0, 30.0);
    assert!(bad_wall.validate().is_err());
    let bad_bend = PipeSpec {
        bend_radius_mm: Some(25.0),
        ..pipe.clone()
    };
    assert!(bad_bend.validate().is_err());
    let tight_min = PipeSpec::new(20.0, 2.0, 10.0);
    assert!(tight_min.validate().is_err());

    // Wire harness validation.
    let harness = HarnessSpec::new(
        vec![
            WireSpec::new("W1", 2.0),
            WireSpec::new("W2", 3.0),
            WireSpec::new("W3", 2.5),
            WireSpec::new("W4", 1.5),
        ],
        1.0,
        25.0,
    );
    assert!(harness.validate().is_ok());
    let rt_h: HarnessSpec =
        serde_json::from_str(&serde_json::to_string(&harness).unwrap()).unwrap();
    assert_eq!(harness, rt_h);

    // Empty wires & duplicate wire IDs refuse upfront.
    assert!(HarnessSpec::new(vec![], 1.0, 25.0).validate().is_err());
    assert!(
        HarnessSpec::new(
            vec![WireSpec::new("W1", 2.0), WireSpec::new("W1", 3.0)],
            0.5,
            20.0
        )
        .validate()
        .is_err()
    );

    // Fittings validation: Elbow, Tee, Flange.
    let elbow = FittingSpec::Elbow {
        nominal_size_mm: 20.0,
        bend_radius_mm: 30.0,
        angle_deg: 90.0,
        wall_thickness_mm: Some(2.0),
    };
    let tee = FittingSpec::Tee {
        main_size_mm: 20.0,
        branch_size_mm: 16.0,
        run_length_mm: 50.0,
        branch_length_mm: 25.0,
        wall_thickness_mm: Some(2.0),
    };
    let flange = FittingSpec::Flange {
        nominal_size_mm: 20.0,
        outer_diameter_mm: 70.0,
        thickness_mm: 10.0,
        bolt_count: 4,
        bolt_circle_diameter_mm: 50.0,
        bolt_hole_diameter_mm: 8.0,
    };
    for fitting in [&elbow, &tee, &flange] {
        assert!(fitting.validate().is_ok(), "fitting failed: {fitting:?}");
        let rt: FittingSpec =
            serde_json::from_str(&serde_json::to_string(fitting).unwrap()).unwrap();
        assert_eq!(*fitting, rt);
    }

    // Invalid fittings refuse.
    assert!(
        FittingSpec::Elbow {
            nominal_size_mm: 20.0,
            bend_radius_mm: 10.0,
            angle_deg: 90.0,
            wall_thickness_mm: None,
        }
        .validate()
        .is_err()
    );
    assert!(
        FittingSpec::Tee {
            main_size_mm: 20.0,
            branch_size_mm: 24.0,
            run_length_mm: 50.0,
            branch_length_mm: 25.0,
            wall_thickness_mm: None,
        }
        .validate()
        .is_err()
    );
    assert!(
        FittingSpec::Flange {
            nominal_size_mm: 20.0,
            outer_diameter_mm: 40.0,
            thickness_mm: 10.0,
            bolt_count: 4,
            bolt_circle_diameter_mm: 38.0,
            bolt_hole_diameter_mm: 8.0,
        }
        .validate()
        .is_err()
    );

    // RoutingBomReport serde round-trip.
    let bom = RoutingBomReport {
        pipes: vec![PipeSpoolBomRow {
            route_id: "p1".to_owned(),
            sketch_3d_id: "sk1".to_owned(),
            nominal_size_mm: 20.0,
            outer_diameter_mm: 20.0,
            wall_thickness_mm: 2.0,
            straight_length_mm: 120.0,
            bend_length_mm: 47.123_889_8,
            spline_length_mm: 0.0,
            total_length_mm: 167.123_889_8,
            bend_count: 1,
            min_measured_bend_radius_mm: Some(30.0),
            mass_kg: Some(0.148),
        }],
        fittings: vec![FittingBomRow {
            kind: "elbow".to_owned(),
            nominal_size_mm: 20.0,
            branch_size_mm: None,
            count: 2,
            feature_ids: vec!["el1".to_owned(), "el2".to_owned()],
        }],
        harnesses: vec![HarnessBomRow {
            harness_id: "h1".to_owned(),
            sketch_3d_id: "sk2".to_owned(),
            centerline_length_mm: 200.0,
            bundle_outer_diameter_mm: 8.4,
            jacket_thickness_mm: 1.0,
            wire_count: 1,
            wires: vec![WireCutListRow {
                wire_id: "W1".to_owned(),
                outer_diameter_mm: 2.0,
                conductor_gauge: Some("18 AWG".to_owned()),
                color: Some("red".to_owned()),
                centerline_length_mm: 200.0,
                strip_allowance_mm: 10.0,
                cut_length_mm: 210.0,
            }],
            mass_kg: None,
        }],
        total_pipe_length_mm: 167.123_889_8,
        total_wire_cut_length_mm: 210.0,
        total_fitting_count: 2,
        clashes: vec![RoutingClashEntry {
            a: "p1".to_owned(),
            b: "obs1".to_owned(),
            overlap_volume_mm3: 12.5,
        }],
        bend_violations: vec![BendViolationEntry {
            route_id: "p2".to_owned(),
            segment_id: 1,
            measured_radius_mm: 12.0,
            min_bend_radius_mm: 30.0,
        }],
        passed: false,
    };
    let rt_bom: RoutingBomReport =
        serde_json::from_str(&serde_json::to_string(&bom).unwrap()).unwrap();
    assert_eq!(bom, rt_bom);
}

#[test]
fn vertical_command_payloads_validate_via_validate_record() {
    let shrink = MoldShrinkageParams {
        id: "f1".to_owned(),
        shrinkage: ShrinkageSpec::isotropic(1.5),
        origin: None,
        name: Some("scaled".to_owned()),
    };
    assert!(validate_record(MOLD_SHRINKAGE, &serde_json::to_value(&shrink).unwrap()).is_ok());

    let split = MoldSplitParams {
        id: "f1".to_owned(),
        pull_direction: [0.0, 0.0, 1.0],
        min_draft_angle_deg: 2.0,
        shrinkage: Some(ShrinkageSpec::isotropic(1.5)),
        shrinkage_origin: None,
        block: MoldBlockSpec::padding(15.0, 15.0, 15.0),
        parting_plane_z: None,
        core_id: Some("part/core".to_owned()),
        cavity_id: Some("part/cavity".to_owned()),
        core_name: None,
        cavity_name: None,
    };
    assert!(validate_record(MOLD_SPLIT, &serde_json::to_value(&split).unwrap()).is_ok());

    let obs_draft = ObserveDraftAnalysisParams {
        id: Some("f1".to_owned()),
        pull_direction: [0.0, 0.0, 1.0],
        min_draft_angle_deg: 2.0,
    };
    assert!(
        validate_record(
            OBSERVE_DRAFT_ANALYSIS,
            &serde_json::to_value(&obs_draft).unwrap()
        )
        .is_ok()
    );

    let pipe_cmd = CreatePipeRouteParams {
        sketch_3d: "sk1".to_owned(),
        spec: PipeSpec::new(20.0, 2.0, 30.0),
        name: Some("main_line".to_owned()),
    };
    assert!(validate_record(CREATE_PIPE_ROUTE, &serde_json::to_value(&pipe_cmd).unwrap()).is_ok());

    let harness_cmd = CreateWireHarnessParams {
        sketch_3d: "sk1".to_owned(),
        spec: HarnessSpec::new(vec![WireSpec::new("W1", 2.0)], 0.8, 25.0),
        name: Some("bus".to_owned()),
    };
    assert!(
        validate_record(
            CREATE_WIRE_HARNESS,
            &serde_json::to_value(&harness_cmd).unwrap()
        )
        .is_ok()
    );

    let fitting_cmd = AddRoutingFittingParams {
        sketch_3d: Some("sk1".to_owned()),
        point_id: Some(1),
        origin: None,
        tangent_in: None,
        tangent_out: None,
        fitting: FittingSpec::Elbow {
            nominal_size_mm: 20.0,
            bend_radius_mm: 30.0,
            angle_deg: 90.0,
            wall_thickness_mm: None,
        },
        name: None,
    };
    assert!(
        validate_record(
            ADD_ROUTING_FITTING,
            &serde_json::to_value(&fitting_cmd).unwrap()
        )
        .is_ok()
    );

    let obs_bom = ObserveRoutingBomParams::default();
    assert!(
        validate_record(
            OBSERVE_ROUTING_BOM,
            &serde_json::to_value(&obs_bom).unwrap()
        )
        .is_ok()
    );

    // Negative controls via validate_record.
    let bad_fitting = AddRoutingFittingParams {
        sketch_3d: None,
        point_id: None,
        origin: None,
        tangent_in: None,
        tangent_out: None,
        fitting: fitting_cmd.fitting.clone(),
        name: None,
    };
    assert!(
        validate_record(
            ADD_ROUTING_FITTING,
            &serde_json::to_value(&bad_fitting).unwrap()
        )
        .is_err()
    );
    let mut bad_split = split;
    bad_split.core_id = Some("dup".to_owned());
    bad_split.cavity_id = Some("dup".to_owned());
    assert!(validate_record(MOLD_SPLIT, &serde_json::to_value(&bad_split).unwrap()).is_err());
}
