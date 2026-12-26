#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "kernel PMI integration tests fail fast"
)]

use cadio_kernel::boolean::{Hole, cut, cut_through_hole};
use cadio_kernel::capability::Limit;
use cadio_kernel::extrude::{extrude, extrude_on};
use cadio_kernel::hlr::ProjectionView;
use cadio_kernel::pmi::{PmiFrameStatus, PmiViolationKind, project_pmi_to_view, validate_pmi};
use cadio_model::{
    Body, CurveDef, DatumFeature, DatumGeometryKind, DatumRefEntry, FaceSelector,
    MaterialCondition, NurbsCurve, NurbsSurface, Plane, PmiAnchor, PmiStandard, Point3, Profile,
    SemanticFeatureControlFrame, SemanticGdtKind, SurfaceDef, SurfaceKindFilter, Tolerance,
    Vector3,
};

fn build_holed_plate() -> Body {
    let profile = Profile::rectangle(40.0, 30.0);
    let plate = extrude(
        &profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("plate");
    cut_through_hole(&plate, Hole::at(0.0, 0.0, 5.0)).expect("holed plate")
}

fn build_coaxial_shaft_and_bore() -> Body {
    let outer = extrude(
        &Profile::circle(15.0),
        Limit::offset(6.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("outer cylinder");
    let inner = extrude(
        &Profile::circle(6.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("inner bore tool");
    cut(&outer, &inner).expect("coaxial sleeve")
}

fn find_face_by_normal(body: &Body, normal: Vector3) -> u64 {
    let unit = normal.normalized().unwrap();
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|face| {
            let Some(SurfaceDef::Plane { normal: fn_n, .. }) = body.surface(face.surface) else {
                return false;
            };
            let n = if face.sense == cadio_model::Sense::Reversed {
                *fn_n * -1.0
            } else {
                *fn_n
            };
            n.normalized().is_some_and(|v| v.dot(unit) > 0.999)
        })
        .map(|f| f.id.value())
        .expect("matching planar face")
}

fn find_cylindrical_faces(body: &Body) -> Vec<(u64, f64)> {
    let mut out = Vec::new();
    for face in body.shells.iter().flat_map(|s| s.faces.iter()) {
        if let Some(SurfaceDef::Cylinder { radius, .. }) = body.surface(face.surface) {
            out.push((face.id.value(), *radius));
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

#[test]
fn valid_semantic_pmi_all_eight_characteristics_pass_and_project_deterministically() {
    let plate = build_holed_plate();
    let sleeve = build_coaxial_shaft_and_bore();

    let bot_face = find_face_by_normal(&plate, Vector3::new(0.0, 0.0, -1.0));
    let top_face = find_face_by_normal(&plate, Vector3::new(0.0, 0.0, 1.0));
    let side_x_face = find_face_by_normal(&plate, Vector3::new(1.0, 0.0, 0.0));
    let side_y_face = find_face_by_normal(&plate, Vector3::new(0.0, 1.0, 0.0));
    let bore_face = find_cylindrical_faces(&plate)[0].0;

    let sleeve_cyls = find_cylindrical_faces(&sleeve);
    assert_eq!(sleeve_cyls.len(), 2, "inner bore and outer OD");
    let inner_cyl = sleeve_cyls[0].0;
    let outer_cyl = sleeve_cyls[1].0;

    let datums = vec![
        DatumFeature {
            id: "d_a".to_owned(),
            label: 'A',
            anchor: PmiAnchor::face("plate", bot_face),
            datum_kind: DatumGeometryKind::Plane,
        },
        DatumFeature {
            id: "d_b".to_owned(),
            label: 'B',
            anchor: PmiAnchor::face("sleeve", inner_cyl),
            datum_kind: DatumGeometryKind::Axis,
        },
        DatumFeature {
            id: "d_c".to_owned(),
            label: 'C',
            anchor: PmiAnchor::face("plate", side_x_face),
            datum_kind: DatumGeometryKind::Plane,
        },
    ];

    let frames = vec![
        SemanticFeatureControlFrame {
            id: "f_flat".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("plate", bot_face),
        },
        SemanticFeatureControlFrame {
            id: "f_para".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", top_face),
        },
        SemanticFeatureControlFrame {
            id: "f_perp".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Perpendicularity,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", side_y_face),
        },
        SemanticFeatureControlFrame {
            id: "f_conc".to_owned(),
            standard: PmiStandard::GbT1182,
            characteristic: SemanticGdtKind::Concentricity,
            diameter_zone: true,
            tolerance_mm: 0.04,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("sleeve", outer_cyl),
        },
        SemanticFeatureControlFrame {
            id: "f_pos".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Position,
            diameter_zone: true,
            tolerance_mm: 0.08,
            material_condition: MaterialCondition::Mmc,
            datum_frame: vec![
                DatumRefEntry::new('A'),
                DatumRefEntry::with_modifier('B', MaterialCondition::Mmc),
                DatumRefEntry::new('C'),
            ],
            target: PmiAnchor::face("plate", bore_face),
        },
        SemanticFeatureControlFrame {
            id: "f_cyl".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Cylindricity,
            diameter_zone: false,
            tolerance_mm: 0.02,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::selector(
                "plate",
                FaceSelector::SurfaceKind {
                    surface: SurfaceKindFilter::Cylinder,
                },
            ),
        },
        SemanticFeatureControlFrame {
            id: "f_runout_circ".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: false },
            diameter_zone: false,
            tolerance_mm: 0.03,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("sleeve", outer_cyl),
        },
        SemanticFeatureControlFrame {
            id: "f_runout_tot".to_owned(),
            standard: PmiStandard::GbT1182,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.03,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("sleeve", outer_cyl),
        },
        SemanticFeatureControlFrame {
            id: "f_profile".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::ProfileOfSurface {
                bilateral: true,
                unequal_outer_mm: None,
            },
            diameter_zone: false,
            tolerance_mm: 0.10,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", top_face),
        },
    ];

    let bodies = [("plate", &plate), ("sleeve", &sleeve)];
    let report_1 = validate_pmi(&bodies, &datums, &frames);
    let report_2 = validate_pmi(&bodies, &datums, &frames);
    assert_eq!(report_1, report_2, "K0 bit-identical repeat PMI validation");
    assert_eq!(report_1.datums.len(), 3);
    assert!(report_1.datums.iter().all(|d| d.valid));
    assert_eq!(report_1.frames.len(), 9);
    // All 7 directly measurable GD&T kinds (8 frames) pass live B-Rep measurement cleanly,
    // while `ProfileOfSurface` reports `Unsupported` rather than falsely certifying by self-projection.
    for fe in &report_1.frames {
        if matches!(fe.characteristic, SemanticGdtKind::ProfileOfSurface { .. }) {
            assert_eq!(
                fe.status,
                PmiFrameStatus::Unsupported,
                "ProfileOfSurface without nominal reference must report Unsupported"
            );
            assert!(fe.measured_deviation_mm.is_none());
            assert!(
                fe.violations
                    .iter()
                    .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
            );
        } else {
            assert_eq!(fe.status, PmiFrameStatus::Valid, "frame {}", fe.frame_id);
            let dev = fe.measured_deviation_mm.expect("measured deviation");
            assert!(dev.is_finite() && dev <= fe.tolerance_mm + 1e-9);
        }
    }
    assert!(
        !report_1.valid,
        "report containing an unmeasured ProfileOfSurface must not certify valid=true"
    );

    // Verify deterministic, finite, non-overlapping 2D projection.
    let proj_1 = project_pmi_to_view("front", ProjectionView::Front, &bodies, &datums, &frames);
    let proj_2 = project_pmi_to_view("front", ProjectionView::Front, &bodies, &datums, &frames);
    assert_eq!(proj_1, proj_2, "K0 bit-identical 2D PMI projection");
    assert_eq!(proj_1.datums.len(), 3);
    assert_eq!(proj_1.frames.len(), 9);

    let mut boxes = Vec::new();
    for d in &proj_1.datums {
        assert!(d.anchor_2d.iter().all(|v| v.is_finite()));
        assert!(d.flag_pos_2d.iter().all(|v| v.is_finite()));
        boxes.push(d.box_bounds());
    }
    for f in &proj_1.frames {
        assert!(f.anchor_2d.iter().all(|v| v.is_finite()));
        assert!(f.box_origin_2d.iter().all(|v| v.is_finite()));
        assert!(f.width_mm > 0.0 && f.height_mm > 0.0);
        boxes.push(f.box_bounds());
    }
    for i in 0..boxes.len() {
        for j in (i + 1)..boxes.len() {
            let a = boxes[i];
            let b = boxes[j];
            let overlap = a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1];
            assert!(!overlap, "projected PMI boxes {i} and {j} must not overlap");
        }
    }
}

#[test]
fn semantic_pmi_negative_controls_return_named_violations() {
    let plate = build_holed_plate();
    let bot_face = find_face_by_normal(&plate, Vector3::new(0.0, 0.0, -1.0));
    let top_face = find_face_by_normal(&plate, Vector3::new(0.0, 0.0, 1.0));
    let bore_face = find_cylindrical_faces(&plate)[0].0;

    let datums = vec![DatumFeature {
        id: "d_a".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("plate", bot_face),
        datum_kind: DatumGeometryKind::Plane,
    }];

    let frames = vec![
        // (a1) Flatness with datum reference -> ForbiddenDatumOnFormTolerance
        SemanticFeatureControlFrame {
            id: "bad_flat_datum".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", top_face),
        },
        // (a2) Cylindricity with datum + MMC -> ForbiddenDatumOnFormTolerance + InvalidMaterialModifier
        SemanticFeatureControlFrame {
            id: "bad_cyl_datum_mmc".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Cylindricity,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Mmc,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", bore_face),
        },
        // (b) MMC attached to single non-feature-of-size planar face -> ModifierRequiresFeatureOfSize
        SemanticFeatureControlFrame {
            id: "bad_mmc_plane".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Mmc,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", top_face),
        },
        // (c1) Cylindricity targeting planar face -> IncompatibleTargetGeometry
        SemanticFeatureControlFrame {
            id: "bad_cyl_plane".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Cylindricity,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("plate", top_face),
        },
        // (c2) Runout targeting planar face -> IncompatibleTargetGeometry
        SemanticFeatureControlFrame {
            id: "bad_runout_plane".to_owned(),
            standard: PmiStandard::GbT1182,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", top_face),
        },
        // (d) Undeclared datum letter Z -> UnknownDatumReference
        SemanticFeatureControlFrame {
            id: "bad_unknown_datum".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Perpendicularity,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('Z')],
            target: PmiAnchor::face("plate", bore_face),
        },
        // (e) Dangling anchor referencing non-existent face ID after upstream face deletion -> DanglingAnchor
        SemanticFeatureControlFrame {
            id: "bad_dangling".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("plate", 999_999),
        },
    ];

    let report = validate_pmi(&[("plate", &plate)], &datums, &frames);
    assert!(!report.valid);

    let has_violation = |frame_id: &str, kind: PmiViolationKind| {
        report
            .violations
            .iter()
            .any(|v| v.entity_id == frame_id && v.kind == kind)
    };
    assert!(has_violation(
        "bad_flat_datum",
        PmiViolationKind::ForbiddenDatumOnFormTolerance
    ));
    assert!(has_violation(
        "bad_cyl_datum_mmc",
        PmiViolationKind::ForbiddenDatumOnFormTolerance
    ));
    assert!(has_violation(
        "bad_cyl_datum_mmc",
        PmiViolationKind::InvalidMaterialModifier
    ));
    assert!(has_violation(
        "bad_mmc_plane",
        PmiViolationKind::ModifierRequiresFeatureOfSize
    ));
    assert!(has_violation(
        "bad_cyl_plane",
        PmiViolationKind::IncompatibleTargetGeometry
    ));
    assert!(has_violation(
        "bad_runout_plane",
        PmiViolationKind::IncompatibleTargetGeometry
    ));
    assert!(has_violation(
        "bad_unknown_datum",
        PmiViolationKind::UnknownDatumReference
    ));
    assert!(has_violation(
        "bad_dangling",
        PmiViolationKind::DanglingAnchor
    ));
}

#[test]
fn live_brep_measurement_detects_out_of_tolerance_concentricity_and_flatness_on_nurbs() {
    // 1. Eccentric hole vs datum bore detects exact 2 * eccentricity concentricity deviation.
    let plate = build_holed_plate();
    let offset_tool = cadio_kernel::extrude::extrude_on(
        &Profile::circle(3.0),
        Plane {
            origin: Point3::new(10.0, 0.0, 0.0),
            ..Plane::xy()
        },
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("offset hole tool");
    let plate_2 = cut(&plate, &offset_tool).expect("two-hole plate");
    let cyls = find_cylindrical_faces(&plate_2);
    assert_eq!(cyls.len(), 2);
    let small_hole = cyls[0].0; // r = 3 at x = 10
    let big_hole = cyls[1].0; // r = 5 at x = 0

    let datums = vec![DatumFeature {
        id: "d_axis".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("p", big_hole),
        datum_kind: DatumGeometryKind::Axis,
    }];
    let frames = vec![SemanticFeatureControlFrame {
        id: "f_ecc".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Concentricity,
        diameter_zone: true,
        tolerance_mm: 0.1,
        material_condition: MaterialCondition::Rfs,
        datum_frame: vec![DatumRefEntry::new('A')],
        target: PmiAnchor::face("p", small_hole),
    }];
    let rep = validate_pmi(&[("p", &plate_2)], &datums, &frames);
    assert!(!rep.valid);
    assert_eq!(rep.frames[0].status, PmiFrameStatus::OutOfTolerance);
    let dev = rep.frames[0].measured_deviation_mm.unwrap();
    assert!(
        (dev - 20.0).abs() < 1e-6,
        "concentricity diameter zone for 10mm offset is 20mm, got {dev}"
    );
    assert!(
        rep.violations
            .iter()
            .any(|v| { v.entity_id == "f_ecc" && v.kind == PmiViolationKind::ToleranceExceeded })
    );

    // 2. Curved NURBS surface fails tight flatness tolerance with positive live deviation.
    let mut curved_plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .unwrap();
    let top_id = find_face_by_normal(&curved_plate, Vector3::new(0.0, 0.0, 1.0));
    let nurbs = NurbsSurface::new(
        2,
        2,
        vec![
            vec![
                Point3::new(-10.0, -10.0, 5.0),
                Point3::new(0.0, -10.0, 5.0),
                Point3::new(10.0, -10.0, 5.0),
            ],
            vec![
                Point3::new(-10.0, 0.0, 5.0),
                Point3::new(0.0, 0.0, 7.0), // 2mm dome crown in center
                Point3::new(10.0, 0.0, 5.0),
            ],
            vec![
                Point3::new(-10.0, 10.0, 5.0),
                Point3::new(0.0, 10.0, 5.0),
                Point3::new(10.0, 10.0, 5.0),
            ],
        ],
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("domed nurbs");
    let nurbs_idx = curved_plate.surfaces.len();
    curved_plate.surfaces.push(SurfaceDef::nurbs(nurbs));
    for face in curved_plate.shells[0].faces.iter_mut() {
        if face.id.value() == top_id {
            face.surface = cadio_model::SurfaceRef(nurbs_idx);
        }
    }

    let flat_frame = vec![SemanticFeatureControlFrame {
        id: "f_nurbs_flat".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Flatness,
        diameter_zone: false,
        tolerance_mm: 0.05,
        material_condition: MaterialCondition::Rfs,
        datum_frame: Vec::new(),
        target: PmiAnchor::face("domed", top_id),
    }];
    let flat_rep = validate_pmi(&[("domed", &curved_plate)], &[], &flat_frame);
    assert_eq!(flat_rep.frames[0].status, PmiFrameStatus::OutOfTolerance);
    assert!(
        flat_rep.frames[0].measured_deviation_mm.unwrap() > 0.3,
        "domed NURBS surface flatness deviation must be > 0.3 mm, got {:?}",
        flat_rep.frames[0].measured_deviation_mm
    );
    let _ = Plane::xy();
}

#[test]
fn position_evaluates_secondary_datum_axis_and_parallelism_rejects_plane_perpendicular_to_axis() {
    // Build a 40x30x10 mm plate with primary bore at (0, 0) and displaced bore at (10, 0).
    let plate = build_holed_plate();
    let offset_tool = cadio_kernel::extrude::extrude_on(
        &Profile::circle(3.0),
        Plane {
            origin: Point3::new(10.0, 0.0, 0.0),
            ..Plane::xy()
        },
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("offset hole tool");
    let two_hole = cut(&plate, &offset_tool).expect("two-hole plate");

    let bot_face = find_face_by_normal(&two_hole, Vector3::new(0.0, 0.0, -1.0));
    let top_face = find_face_by_normal(&two_hole, Vector3::new(0.0, 0.0, 1.0));
    let side_x_face = find_face_by_normal(&two_hole, Vector3::new(1.0, 0.0, 0.0));
    let cyls = find_cylindrical_faces(&two_hole);
    assert_eq!(cyls.len(), 2);
    let displaced_bore = cyls[0].0; // r = 3 at x = 10
    let datum_bore = cyls[1].0; // r = 5 at x = 0

    let datums = vec![
        DatumFeature {
            id: "d_a".to_owned(),
            label: 'A',
            anchor: PmiAnchor::face("p", bot_face),
            datum_kind: DatumGeometryKind::Plane,
        },
        DatumFeature {
            id: "d_b".to_owned(),
            label: 'B',
            anchor: PmiAnchor::face("p", datum_bore),
            datum_kind: DatumGeometryKind::Axis,
        },
    ];

    let frames = vec![
        // 1. Displaced bore is perpendicular to primary plane A, but 10 mm off secondary axis B
        //    => Position [A, B] diameter zone must report 2 * 10 = 20 mm (OutOfTolerance).
        SemanticFeatureControlFrame {
            id: "f_pos_displaced".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Position,
            diameter_zone: true,
            tolerance_mm: 0.10,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A'), DatumRefEntry::new('B')],
            target: PmiAnchor::face("p", displaced_bore),
        },
        // 2. Top plane (+Z) is perpendicular to vertical bore axis B (+Z) => 90-deg Parallelism violation.
        SemanticFeatureControlFrame {
            id: "f_para_perp_plane_to_axis".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("p", top_face),
        },
        // 3. Side plane (+X) is truly parallel to vertical bore axis B (+Z) => 0.0 mm Valid.
        SemanticFeatureControlFrame {
            id: "f_para_valid_plane_to_axis".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("p", side_x_face),
        },
    ];

    let rep = validate_pmi(&[("p", &two_hole)], &datums, &frames);
    assert!(!rep.valid);

    let pos_eval = rep
        .frames
        .iter()
        .find(|f| f.frame_id == "f_pos_displaced")
        .unwrap();
    assert_eq!(pos_eval.status, PmiFrameStatus::OutOfTolerance);
    let pos_dev = pos_eval.measured_deviation_mm.unwrap();
    assert!(
        (pos_dev - 20.0).abs() < 1e-6,
        "Position [A, B] must evaluate secondary axis B displacement (20.0 mm), got {pos_dev}"
    );

    let bad_para = rep
        .frames
        .iter()
        .find(|f| f.frame_id == "f_para_perp_plane_to_axis")
        .unwrap();
    assert_eq!(bad_para.status, PmiFrameStatus::OutOfTolerance);
    let bad_para_dev = bad_para.measured_deviation_mm.unwrap();
    assert!(
        bad_para_dev > 30.0,
        "plane perpendicular to datum axis must fail Parallelism with > 30 mm span, got {bad_para_dev}"
    );

    let ok_para = rep
        .frames
        .iter()
        .find(|f| f.frame_id == "f_para_valid_plane_to_axis")
        .unwrap();
    assert_eq!(ok_para.status, PmiFrameStatus::Valid);
    assert!(ok_para.measured_deviation_mm.unwrap() < 1e-9);
}

#[test]
fn trimmed_nurbs_face_ignores_discarded_carrier_curvature_outside_trim() {
    // Build a 10x10x10 mm box (top face spans x in [-5, 5], y in [-5, 5], z = 5).
    // Attach a bilinear/piecewise-planar-on-[0,0.5] NURBS carrier whose u in [0, 0.5] region is
    // strictly flat at z = 5.0 (covering x in [-5, 5], y in [-5, 5]), while its discarded
    // carrier region u in (0.5, 1.0] rises steeply to z = 15.0!
    let mut trimmed_box = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let top_id = find_face_by_normal(&trimmed_box, Vector3::new(0.0, 0.0, 1.0));

    // Degree-1 in u with knot break at u = 0.5: strictly planar z = 5.0 on u in [0, 0.5],
    // tilted ramp up to z = 15.0 on discarded carrier region u in [0.5, 1.0].
    let carrier = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(-5.0, -5.0, 5.0), Point3::new(-5.0, 5.0, 5.0)],
            vec![Point3::new(5.0, -5.0, 5.0), Point3::new(5.0, 5.0, 5.0)],
            vec![Point3::new(15.0, -5.0, 15.0), Point3::new(15.0, 5.0, 15.0)],
        ],
        vec![vec![1.0; 2]; 3],
        vec![0.0, 0.0, 0.5, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("trimmed NURBS carrier");
    let nurbs_idx = trimmed_box.surfaces.len();
    trimmed_box.surfaces.push(SurfaceDef::nurbs(carrier));
    for face in trimmed_box.shells[0].faces.iter_mut() {
        if face.id.value() == top_id {
            face.surface = cadio_model::SurfaceRef(nurbs_idx);
            face.domain = Some(cadio_model::Domain {
                u0: 0.0,
                u1: 0.5,
                v0: 0.0,
                v1: 1.0,
            });
        }
    }

    let datums = vec![DatumFeature {
        id: "d_trim".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("trimmed", top_id),
        datum_kind: DatumGeometryKind::Plane,
    }];
    let frames = vec![SemanticFeatureControlFrame {
        id: "f_trim_flat".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Flatness,
        diameter_zone: false,
        tolerance_mm: 0.05,
        material_condition: MaterialCondition::Rfs,
        datum_frame: Vec::new(),
        target: PmiAnchor::face("trimmed", top_id),
    }];

    let rep = validate_pmi(&[("trimmed", &trimmed_box)], &datums, &frames);
    assert!(
        rep.valid,
        "trimmed planar NURBS face must ignore discarded carrier curvature outside [0, 0.5]: {:?}",
        rep.violations
    );
    assert!(rep.datums[0].valid);
    assert_eq!(rep.frames[0].status, PmiFrameStatus::Valid);
    assert!(
        rep.frames[0].measured_deviation_mm.unwrap() < 1e-9,
        "trimmed planar NURBS flatness must be ~0.0 mm, got {:?}",
        rep.frames[0].measured_deviation_mm
    );
}

#[test]
fn profile_of_surface_reports_unsupported_instead_of_certifying_by_self_projection() {
    // Displaced/tilted planar face + curved NURBS face: neither has an independent nominal
    // reference surface, so ProfileOfSurface must report Unsupported (never Valid via self-projection),
    // while semantic errors (e.g. unknown datum) still report Invalid upfront.
    let plate = build_holed_plate();
    let bot = find_face_by_normal(&plate, Vector3::new(0.0, 0.0, -1.0));
    let top = find_face_by_normal(&plate, Vector3::new(0.0, 0.0, 1.0));

    let datums = vec![DatumFeature {
        id: "d_a".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("plate", bot),
        datum_kind: DatumGeometryKind::Plane,
    }];
    let frames = vec![
        SemanticFeatureControlFrame {
            id: "prof_datum".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::ProfileOfSurface {
                bilateral: true,
                unequal_outer_mm: None,
            },
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", top),
        },
        SemanticFeatureControlFrame {
            id: "prof_unequal".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::ProfileOfSurface {
                bilateral: false,
                unequal_outer_mm: Some(0.02),
            },
            diameter_zone: false,
            tolerance_mm: 0.08,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("plate", top),
        },
        SemanticFeatureControlFrame {
            id: "prof_bad_datum".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::ProfileOfSurface {
                bilateral: true,
                unequal_outer_mm: None,
            },
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('Z')],
            target: PmiAnchor::face("plate", top),
        },
    ];

    let rep = validate_pmi(&[("plate", &plate)], &datums, &frames);
    assert!(!rep.valid);
    assert_eq!(rep.frames[0].status, PmiFrameStatus::Unsupported);
    assert!(rep.frames[0].measured_deviation_mm.is_none());
    assert!(
        rep.frames[0]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
    assert_eq!(rep.frames[1].status, PmiFrameStatus::Unsupported);
    assert!(rep.frames[1].measured_deviation_mm.is_none());
    assert!(
        rep.frames[1]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
    assert_eq!(rep.frames[2].status, PmiFrameStatus::Invalid);
    assert!(
        rep.frames[2]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnknownDatumReference)
    );
}

#[test]
fn position_without_coaxial_datum_axis_or_on_planar_face_reports_unsupported() {
    // Build a plate with an off-center bore at (10, 0) plus a centered bore at (0, 0).
    let plate = build_holed_plate();
    let offset_tool = cadio_kernel::extrude::extrude_on(
        &Profile::circle(3.0),
        Plane {
            origin: Point3::new(10.0, 0.0, 0.0),
            ..Plane::xy()
        },
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("offset bore tool");
    let two_hole = cut(&plate, &offset_tool).expect("plate with two holes");

    let bot = find_face_by_normal(&two_hole, Vector3::new(0.0, 0.0, -1.0));
    let top = find_face_by_normal(&two_hole, Vector3::new(0.0, 0.0, 1.0));
    let side_x = find_face_by_normal(&two_hole, Vector3::new(1.0, 0.0, 0.0));
    let cyls = find_cylindrical_faces(&two_hole);
    let displaced_bore = cyls[0].0; // R = 3 at (10, 0)
    let center_bore = cyls[1].0; // R = 5 at (0, 0)

    let datums = vec![
        DatumFeature {
            id: "d_a".to_owned(),
            label: 'A',
            anchor: PmiAnchor::face("p", bot),
            datum_kind: DatumGeometryKind::Plane,
        },
        DatumFeature {
            id: "d_b".to_owned(),
            label: 'B',
            anchor: PmiAnchor::face("p", center_bore),
            datum_kind: DatumGeometryKind::Axis,
        },
        DatumFeature {
            id: "d_c".to_owned(),
            label: 'C',
            anchor: PmiAnchor::face("p", side_x),
            datum_kind: DatumGeometryKind::Plane,
        },
    ];
    let frames = vec![
        // 1. Displaced bore against planar-only datums [A, C]: cannot evaluate lateral offset
        //    without basic dimensions -> MUST report Unsupported, never Valid.
        SemanticFeatureControlFrame {
            id: "pos_planar_datums".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Position,
            diameter_zone: true,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A'), DatumRefEntry::new('C')],
            target: PmiAnchor::face("p", displaced_bore),
        },
        // 2. Planar target face against planar datum [A]: cannot evaluate location without basic
        //    dimensions -> MUST report Unsupported, never Valid.
        SemanticFeatureControlFrame {
            id: "pos_planar_target".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Position,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("p", top),
        },
        // 3. Coaxial bore against [A, B (axis)]: radial offset IS directly measurable -> Valid.
        SemanticFeatureControlFrame {
            id: "pos_coaxial_axis".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Position,
            diameter_zone: true,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A'), DatumRefEntry::new('B')],
            target: PmiAnchor::face("p", center_bore),
        },
    ];

    let rep = validate_pmi(&[("p", &two_hole)], &datums, &frames);
    assert!(!rep.valid);
    assert_eq!(rep.frames[0].status, PmiFrameStatus::Unsupported);
    assert!(rep.frames[0].measured_deviation_mm.is_none());
    assert!(
        rep.frames[0]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
    assert_eq!(rep.frames[1].status, PmiFrameStatus::Unsupported);
    assert!(rep.frames[1].measured_deviation_mm.is_none());
    assert!(
        rep.frames[1]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
    assert_eq!(rep.frames[2].status, PmiFrameStatus::Valid);
    assert!(rep.frames[2].measured_deviation_mm.unwrap() <= 1e-9);
}

#[test]
fn eccentric_cylinder_runout_measures_exact_analytic_extrema_at_off_grid_angle() {
    // Datum axis cylinder at origin (R = 5 mm) and target cylinder (R = 10 mm) offset by
    // e = 0.1 mm along 22.5° (midway between 45° / 8-step rim sample stations).
    // Exact circular and total runout is 2 * e = 0.200 mm, so tol = 0.19 mm MUST fail
    // while tol = 0.21 mm MUST pass.
    let datum_cyl = extrude(
        &Profile::circle(5.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("datum cylinder");

    let angle = 22.5_f64.to_radians();
    let e = 0.1_f64;
    let dx = e * angle.cos();
    let dy = e * angle.sin();
    let target_cyl = extrude_on(
        &Profile::circle(10.0),
        Plane {
            origin: Point3::new(dx, dy, 0.0),
            ..Plane::xy()
        },
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("eccentric cylinder");

    let datum_face = find_cylindrical_faces(&datum_cyl)[0].0;
    let target_face = find_cylindrical_faces(&target_cyl)[0].0;

    let datums = vec![DatumFeature {
        id: "d_a".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("datum", datum_face),
        datum_kind: DatumGeometryKind::Axis,
    }];
    let frames = vec![
        SemanticFeatureControlFrame {
            id: "circ_fail".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: false },
            diameter_zone: false,
            tolerance_mm: 0.19,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("target", target_face),
        },
        SemanticFeatureControlFrame {
            id: "tot_fail".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.19,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("target", target_face),
        },
        SemanticFeatureControlFrame {
            id: "circ_pass".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: false },
            diameter_zone: false,
            tolerance_mm: 0.21,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("target", target_face),
        },
        SemanticFeatureControlFrame {
            id: "tot_pass".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.21,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("target", target_face),
        },
    ];

    let rep = validate_pmi(
        &[("datum", &datum_cyl), ("target", &target_cyl)],
        &datums,
        &frames,
    );
    assert!(!rep.valid, "0.200 mm runout must fail 0.19 mm tolerance");
    for idx in [0, 1] {
        assert_eq!(rep.frames[idx].status, PmiFrameStatus::OutOfTolerance);
        let measured = rep.frames[idx].measured_deviation_mm.unwrap();
        assert!(
            (measured - 0.2).abs() < 1e-9,
            "frame {} expected exact 0.200 mm runout, got {measured}",
            rep.frames[idx].frame_id
        );
        assert!(
            rep.frames[idx]
                .violations
                .iter()
                .any(|v| v.kind == PmiViolationKind::ToleranceExceeded)
        );
    }
    for idx in [2, 3] {
        assert_eq!(rep.frames[idx].status, PmiFrameStatus::Valid);
        let measured = rep.frames[idx].measured_deviation_mm.unwrap();
        assert!(
            (measured - 0.2).abs() < 1e-9,
            "frame {} expected exact 0.200 mm runout, got {measured}",
            rep.frames[idx].frame_id
        );
    }

    // Tilted cylinder (axis tilted 1° in XZ about origin, length 20 mm -> half-length 10 mm):
    // Total runout >= 2 * 10 * sin(1°) ~= 0.34905 mm; circular runout > 0.34 mm at the ends.
    let tilt = 1.0_f64.to_radians();
    let tilted_plane = Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(tilt.sin(), 0.0, tilt.cos()),
        x_axis: Vector3::new(tilt.cos(), 0.0, -tilt.sin()),
    };
    let tilted_cyl = extrude_on(
        &Profile::circle(10.0),
        tilted_plane,
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("tilted cylinder");
    let tilted_face = find_cylindrical_faces(&tilted_cyl)[0].0;
    let tilted_frames = vec![
        SemanticFeatureControlFrame {
            id: "tilt_circ".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: false },
            diameter_zone: false,
            tolerance_mm: 0.1,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("tilted", tilted_face),
        },
        SemanticFeatureControlFrame {
            id: "tilt_tot".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.1,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("tilted", tilted_face),
        },
    ];
    let tilt_rep = validate_pmi(
        &[("datum", &datum_cyl), ("tilted", &tilted_cyl)],
        &datums,
        &tilted_frames,
    );
    let circ_m = tilt_rep.frames[0].measured_deviation_mm.unwrap();
    let tot_m = tilt_rep.frames[1].measured_deviation_mm.unwrap();
    let expected_end_ecc = 2.0 * 10.0 * tilt.sin();
    assert!(
        tot_m >= expected_end_ecc - 1e-4,
        "tilted total runout {tot_m} should reflect full end eccentricity >= {expected_end_ecc}"
    );
    assert!(
        circ_m > 0.30 && circ_m <= tot_m + 1e-6,
        "tilted circular runout {circ_m} should be > 0.30 mm and <= total runout {tot_m}"
    );
}

#[test]
fn nurbs_localized_bump_never_falsely_certifies_flatness_or_planar_datum() {
    // 10x10x10 mm box with a degree-1 NURBS top face on [0, 1]^2 whose interior knots
    // localize a narrow bump strictly inside u, v in (0.02, 0.12) (completely between the
    // uniform 1/6..5/6 grid stations!).
    let make_bumped_box = |bump_z: f64| -> (Body, u64) {
        let mut bx = extrude(
            &Profile::rectangle(10.0, 10.0),
            Limit::offset(5.0),
            Limit::offset(5.0),
            Tolerance::default(),
        )
        .expect("box");
        let top_id = find_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
        let xs = [-5.0, -4.8, -4.3, -3.8, 5.0];
        let ys = [-5.0, -4.8, -4.3, -3.8, 5.0];
        let mut control = Vec::with_capacity(xs.len());
        for (i, &x) in xs.iter().enumerate() {
            let mut row = Vec::with_capacity(ys.len());
            for (j, &y) in ys.iter().enumerate() {
                let z = if i == 2 && j == 2 { 5.0 + bump_z } else { 5.0 };
                row.push(Point3::new(x, y, z));
            }
            control.push(row);
        }
        let knots = vec![0.0, 0.0, 0.02, 0.07, 0.12, 1.0, 1.0];
        let patch = NurbsSurface::new(1, 1, control, vec![vec![1.0; 5]; 5], knots.clone(), knots)
            .expect("localized bump NURBS");
        let idx = bx.surfaces.len();
        bx.surfaces.push(SurfaceDef::nurbs(patch));
        for face in bx.shells[0].faces.iter_mut() {
            if face.id.value() == top_id {
                face.surface = cadio_model::SurfaceRef(idx);
                face.domain = Some(cadio_model::Domain {
                    u0: 0.0,
                    u1: 1.0,
                    v0: 0.0,
                    v1: 1.0,
                });
            }
        }
        (bx, top_id)
    };

    // Case 1: 0.25 mm localized bump in (0.02, 0.12)^2 vs 0.05 mm flatness tolerance ->
    // knot-span midpoint sampling witnesses the bump directly (`OutOfTolerance`) AND planar
    // datum extraction rejects the non-planar NURBS face.
    let (bumped, top_id) = make_bumped_box(0.25);
    let datums = vec![DatumFeature {
        id: "d_bump".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("b", top_id),
        datum_kind: DatumGeometryKind::Plane,
    }];
    let frames = vec![SemanticFeatureControlFrame {
        id: "f_bump_flat".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Flatness,
        diameter_zone: false,
        tolerance_mm: 0.05,
        material_condition: MaterialCondition::Rfs,
        datum_frame: Vec::new(),
        target: PmiAnchor::face("b", top_id),
    }];
    let rep = validate_pmi(&[("b", &bumped)], &datums, &frames);
    assert!(!rep.valid);
    assert!(
        !rep.datums[0].valid,
        "localized bump NURBS must be rejected as a planar datum"
    );
    assert_eq!(rep.frames[0].status, PmiFrameStatus::OutOfTolerance);
    assert!(
        rep.frames[0].measured_deviation_mm.unwrap() > 0.05,
        "knot-span sampling should witness bump deviation > 0.05 mm"
    );

    // Case 2: Tolerance lies strictly between sampled deviation (0.0625 mm at bilinear
    // knot-span midpoints of a 0.25 mm apex) and the active control-net convex-hull upper
    // bound (0.25 mm): MUST report `Unsupported`, NEVER falsely certify `Valid`!
    let frames_hull = vec![SemanticFeatureControlFrame {
        id: "f_bump_hull".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Flatness,
        diameter_zone: false,
        tolerance_mm: 0.10,
        material_condition: MaterialCondition::Rfs,
        datum_frame: Vec::new(),
        target: PmiAnchor::face("b", top_id),
    }];
    let rep_hull = validate_pmi(&[("b", &bumped)], &[], &frames_hull);
    assert!(!rep_hull.valid);
    assert_eq!(rep_hull.frames[0].status, PmiFrameStatus::Unsupported);
    assert!(rep_hull.frames[0].measured_deviation_mm.is_none());
    assert!(
        rep_hull.frames[0]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );

    // Case 3: Tolerance >= active control-net hull bound (0.30 mm >= 0.25 mm) -> provably Valid.
    let frames_provably_ok = vec![SemanticFeatureControlFrame {
        id: "f_bump_ok".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Flatness,
        diameter_zone: false,
        tolerance_mm: 0.30,
        material_condition: MaterialCondition::Rfs,
        datum_frame: Vec::new(),
        target: PmiAnchor::face("b", top_id),
    }];
    let rep_ok = validate_pmi(&[("b", &bumped)], &[], &frames_provably_ok);
    assert!(rep_ok.valid);
    assert_eq!(rep_ok.frames[0].status, PmiFrameStatus::Valid);
}

#[test]
fn revolved_nurbs_narrow_shoulder_never_falsely_certifies_runout() {
    // Revolved shaft face (`r = 10 mm`, z in [-10, 10]) backed by a degree-1 NURBS generator
    // carrying a narrow 1.0 mm radial shoulder strictly inside `v in (0.020, 0.021)` (missed
    // by fixed 17-station v sampling).
    let datum_cyl = extrude(
        &Profile::circle(5.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("datum cylinder");
    let mut shaft = extrude(
        &Profile::circle(10.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("target cylinder");
    let datum_face = find_cylindrical_faces(&datum_cyl)[0].0;
    let target_face = find_cylindrical_faces(&shaft)[0].0;

    let generator = NurbsCurve::new(
        1,
        vec![
            Point3::new(10.0, 0.0, -10.0),
            Point3::new(10.0, 0.0, -9.6),
            Point3::new(11.0, 0.0, -9.59),
            Point3::new(10.0, 0.0, -9.58),
            Point3::new(10.0, 0.0, 10.0),
        ],
        vec![1.0; 5],
        vec![0.0, 0.0, 0.020, 0.0205, 0.021, 1.0, 1.0],
    )
    .expect("narrow-shoulder NURBS generator");
    let rev_idx = shaft.surfaces.len();
    shaft.surfaces.push(SurfaceDef::revolution(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        CurveDef::Nurbs(generator),
    ));
    for face in shaft.shells[0].faces.iter_mut() {
        if face.id.value() == target_face {
            face.surface = cadio_model::SurfaceRef(rev_idx);
            face.domain = Some(cadio_model::Domain {
                u0: 0.0,
                u1: std::f64::consts::TAU,
                v0: 0.0,
                v1: 1.0,
            });
        }
    }

    let datums = vec![DatumFeature {
        id: "d_rev".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("datum", datum_face),
        datum_kind: DatumGeometryKind::Axis,
    }];
    let frames = vec![
        SemanticFeatureControlFrame {
            id: "rev_tot_runout".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.10,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("shaft", target_face),
        },
        SemanticFeatureControlFrame {
            id: "rev_cylindricity".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Cylindricity,
            diameter_zone: false,
            tolerance_mm: 0.10,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("shaft", target_face),
        },
    ];

    let rep = validate_pmi(
        &[("datum", &datum_cyl), ("shaft", &shaft)],
        &datums,
        &frames,
    );
    assert!(
        !rep.valid,
        "1 mm shoulder must fail 0.1 mm total runout and cylindricity"
    );
    for idx in [0, 1] {
        assert_eq!(rep.frames[idx].status, PmiFrameStatus::OutOfTolerance);
        assert!(
            (rep.frames[idx].measured_deviation_mm.unwrap() - 1.0).abs() < 1e-6,
            "frame {} expected 1.0 mm shoulder deviation, got {:?}",
            rep.frames[idx].frame_id,
            rep.frames[idx].measured_deviation_mm
        );
    }

    // Rational degree-2 shoulder whose sampled peak is small (<= 0.50 mm) while its active
    // control-polygon radial upper bound is 1.0 mm (> 0.50 mm): MUST report `Unsupported`,
    // never falsely certify `Valid`; and when tol >= 1.05 mm, provably `Valid`.
    let mut rational_shaft = extrude(
        &Profile::circle(10.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("rational target");
    let rat_face = find_cylindrical_faces(&rational_shaft)[0].0;
    let rat_gen = NurbsCurve::new(
        2,
        vec![
            Point3::new(10.0, 0.0, -10.0),
            Point3::new(10.0, 0.0, -2.0),
            Point3::new(11.0, 0.0, 2.0),
            Point3::new(10.0, 0.0, 10.0),
        ],
        vec![1.0, 1.0, 0.1, 1.0],
        vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
    )
    .expect("low-weight rational shoulder");
    let rat_idx = rational_shaft.surfaces.len();
    rational_shaft.surfaces.push(SurfaceDef::revolution(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        CurveDef::Nurbs(rat_gen),
    ));
    for face in rational_shaft.shells[0].faces.iter_mut() {
        if face.id.value() == rat_face {
            face.surface = cadio_model::SurfaceRef(rat_idx);
            face.domain = Some(cadio_model::Domain {
                u0: 0.0,
                u1: std::f64::consts::TAU,
                v0: 0.0,
                v1: 1.0,
            });
        }
    }
    let rat_frames = vec![
        SemanticFeatureControlFrame {
            id: "rat_unsup".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.50,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("rat", rat_face),
        },
        SemanticFeatureControlFrame {
            id: "rat_valid".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 1.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("rat", rat_face),
        },
        SemanticFeatureControlFrame {
            id: "rat_cyl_unsup".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Cylindricity,
            diameter_zone: false,
            tolerance_mm: 0.50,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("rat", rat_face),
        },
        SemanticFeatureControlFrame {
            id: "rat_cyl_valid".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Cylindricity,
            diameter_zone: false,
            tolerance_mm: 1.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("rat", rat_face),
        },
    ];
    let rat_rep = validate_pmi(
        &[("datum", &datum_cyl), ("rat", &rational_shaft)],
        &datums,
        &rat_frames,
    );
    assert_eq!(rat_rep.frames[0].status, PmiFrameStatus::Unsupported);
    assert!(
        rat_rep.frames[0]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
    assert_eq!(rat_rep.frames[1].status, PmiFrameStatus::Valid);
    assert_eq!(rat_rep.frames[2].status, PmiFrameStatus::Unsupported);
    assert!(
        rat_rep.frames[2]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
    assert_eq!(rat_rep.frames[3].status, PmiFrameStatus::Valid);
}

#[test]
fn coaxial_tapered_revolution_circular_runout_is_zero_without_taper_bucket_leakage() {
    // Coaxial tapered SurfaceDef::Revolution (r = 10 -> 11 mm over z in [0, 100]):
    // circular runout = 0.0 mm (Valid @ 0.01), total runout = 1.0 mm (OutOfTolerance @ 0.01),
    // and tilted Revolution circular runout = Unsupported (no coarse z-bucketing).
    let datum_cyl = extrude(
        &Profile::circle(5.0),
        Limit::offset(50.0),
        Limit::offset(50.0),
        Tolerance::default(),
    )
    .expect("datum");
    let mut tapered = extrude(
        &Profile::circle(10.0),
        Limit::offset(50.0),
        Limit::offset(50.0),
        Tolerance::default(),
    )
    .expect("taper");
    let datum_face = find_cylindrical_faces(&datum_cyl)[0].0;
    let tapered_face = find_cylindrical_faces(&tapered)[0].0;

    let taper_gen = NurbsCurve::new(
        1,
        vec![Point3::new(10.0, 0.0, -50.0), Point3::new(11.0, 0.0, 50.0)],
        vec![1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("taper NURBS line");
    let rev_idx = tapered.surfaces.len();
    tapered.surfaces.push(SurfaceDef::revolution(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        CurveDef::Nurbs(taper_gen.clone()),
    ));
    for face in tapered.shells[0]
        .faces
        .iter_mut()
        .filter(|f| f.id.value() == tapered_face)
    {
        face.surface = cadio_model::SurfaceRef(rev_idx);
        face.domain = Some(cadio_model::Domain {
            u0: 0.0,
            u1: std::f64::consts::TAU,
            v0: 0.0,
            v1: 1.0,
        });
    }
    let mut tilted_rev = tapered.clone();
    let tilt = 2.0_f64.to_radians();
    tilted_rev.surfaces[rev_idx] = SurfaceDef::revolution(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(tilt.sin(), 0.0, tilt.cos()),
        CurveDef::Nurbs(taper_gen),
    );

    let datums = vec![DatumFeature {
        id: "d_taper".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("datum", datum_face),
        datum_kind: DatumGeometryKind::Axis,
    }];
    let mk = |id: &str, total: bool, body: &str| SemanticFeatureControlFrame {
        id: id.to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Runout { total },
        diameter_zone: false,
        tolerance_mm: 0.01,
        material_condition: MaterialCondition::Rfs,
        datum_frame: vec![DatumRefEntry::new('A')],
        target: PmiAnchor::face(body, tapered_face),
    };
    let frames = vec![
        mk("taper_circ", false, "taper"),
        mk("taper_tot", true, "taper"),
        mk("tilted_rev_circ", false, "tilted"),
    ];
    let rep = validate_pmi(
        &[
            ("datum", &datum_cyl),
            ("taper", &tapered),
            ("tilted", &tilted_rev),
        ],
        &datums,
        &frames,
    );
    assert_eq!(rep.frames[0].status, PmiFrameStatus::Valid);
    assert!(rep.frames[0].measured_deviation_mm.unwrap() <= 1e-12);
    assert_eq!(rep.frames[1].status, PmiFrameStatus::OutOfTolerance);
    assert!((rep.frames[1].measured_deviation_mm.unwrap() - 1.0).abs() < 1e-6);
    assert_eq!(rep.frames[2].status, PmiFrameStatus::Unsupported);
    assert!(
        rep.frames[2]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
}
