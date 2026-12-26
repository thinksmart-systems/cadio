//! Integration tests for exact B-Rep multi-axis CAM toolpaths, closed-form scallop height
//! bounds, gouge detection, and negative-control refusals.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use cadio_kernel::cam::{
    CamError, CamRequest, analytical_stepover_mm, generate_toolpath, verify_toolpath,
};
use cadio_kernel::{BooleanOperation, Hole, Limit, cut_through_hole, extrude, extrude_on};
use cadio_model::{
    Axis, Body, CamOperation, CamWorkPlane, FaceId, Plane, Point2, Point3, Profile,
    RotaryConvention, Segment, Sense, SurfaceDef, Tolerance, ToolSpec, ToolpathMove, Unit, Vector3,
};

fn find_planar_face_by_normal_and_z(body: &Body, want_nz: f64, target_z: f64) -> FaceId {
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { origin, normal }) = body.surfaces.get(face.surface.0) {
                let outward = match face.sense {
                    Sense::Forward => *normal,
                    Sense::Reversed => *normal * -1.0,
                };
                if (outward.z - want_nz).abs() < 1e-3 && (origin.z - target_z).abs() < 0.25 {
                    return face.face_id();
                }
            }
        }
    }
    panic!("no planar face matching nz={want_nz}, z={target_z}");
}

fn find_cylindrical_faces(body: &Body) -> Vec<FaceId> {
    let mut ids = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            if matches!(
                body.surfaces.get(face.surface.0),
                Some(SurfaceDef::Cylinder { .. })
            ) {
                ids.push(face.face_id());
            }
        }
    }
    ids
}

fn make_box_z_0_to(w: f64, h: f64, z_height: f64) -> Body {
    let half = z_height * 0.5;
    extrude(
        &Profile::rectangle(w, h),
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("box")
    .translated([0.0, 0.0, half])
}

fn build_pocketed_block() -> (Body, FaceId) {
    // 60 x 40 x 20 mm block (`z in [0, 20]`) with a 30 x 20 x 8 mm blind pocket (`floor at z = 12`).
    let tol = Tolerance::default();
    let stock = make_box_z_0_to(60.0, 40.0, 20.0);
    let pocket_plane = Plane::new(
        Point3::new(0.0, 0.0, 18.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let cavity = extrude_on(
        &Profile::rectangle(30.0, 20.0),
        pocket_plane,
        Limit::offset(6.0),
        Limit::offset(6.0),
        tol,
    )
    .expect("pocket cavity");
    let block = cadio_kernel::solid_boolean::combine_bodies(
        &stock,
        &cavity,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut pocket");
    let floor_face = find_planar_face_by_normal_and_z(&block, 1.0, 12.0);
    (block, floor_face)
}

#[test]
fn all_six_cam_operations_generate_zero_gouge_k0_deterministic_toolpaths() {
    let flat6 = ToolSpec::flat_end_mill(1, 6.0, 25.0, 12_000.0, 900.0, 250.0);
    let ball8 = ToolSpec::ball_end_mill(2, 8.0, 25.0, 16_000.0, 1_200.0, 300.0);
    let drill6 = ToolSpec::drill(3, 6.0, 30.0, 3_500.0, 200.0);

    // 1. Facing on a 60 x 40 x 20 mm block (`z in [0, 20]`), stock at 22 -> target 20.
    let block = make_box_z_0_to(60.0, 40.0, 20.0);
    let facing_req = CamRequest {
        id: "cam1".to_owned(),
        name: "Top Face".to_owned(),
        body_id: "b1".to_owned(),
        tool: flat6.clone(),
        operation: CamOperation::Facing {
            stock_z_top_mm: 22.0,
            target_z_mm: 20.0,
            stepover_mm: 4.0,
            axial_depth_mm: 1.0,
        },
        unit: Unit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
    };
    let tp_facing_1 = generate_toolpath(&block, &facing_req).expect("facing");
    let tp_facing_2 = generate_toolpath(&block, &facing_req).expect("facing repeat");
    assert_eq!(tp_facing_1, tp_facing_2, "Facing must be K0 bit-identical");
    assert_eq!(tp_facing_1.verification.gouge_count, 0);
    assert!(tp_facing_1.verification.max_gouge_mm <= 0.005);

    // 2. Pocket25D on exact B-Rep recessed pocket floor (`30 x 20 x 8 mm` pocket).
    let (pocket_body, floor_face) = build_pocketed_block();
    let pocket_req = CamRequest {
        id: "cam2".to_owned(),
        name: "Main Pocket".to_owned(),
        body_id: "b2".to_owned(),
        tool: flat6.clone(),
        operation: CamOperation::Pocket25D {
            floor_face_id: floor_face.value(),
            stepover_mm: 3.0,
            axial_depth_mm: 2.0,
            finish_allowance_mm: 0.2,
        },
        unit: Unit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
    };
    let tp_pocket = generate_toolpath(&pocket_body, &pocket_req).expect("pocket 2.5D");
    assert_eq!(tp_pocket.verification.gouge_count, 0);
    assert!(tp_pocket.verification.max_gouge_mm <= 0.005);
    assert!(tp_pocket.verification.cutting_move_count >= 10);

    // 3. Contour25D around exterior top profile of block (`depth = 10 mm`).
    let top_face = find_planar_face_by_normal_and_z(&block, 1.0, 20.0);
    let contour_req = CamRequest {
        id: "cam3".to_owned(),
        name: "Outer Contour".to_owned(),
        body_id: "b1".to_owned(),
        tool: flat6.clone(),
        operation: CamOperation::Contour25D {
            profile_face_id: Some(top_face.value()),
            edge_ids: vec![],
            depth_mm: 10.0,
            axial_depth_mm: 2.5,
            climb: true,
        },
        unit: Unit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
    };
    let tp_contour = generate_toolpath(&block, &contour_req).expect("contour 2.5D");
    assert_eq!(tp_contour.verification.gouge_count, 0);
    assert!(tp_contour.verification.max_gouge_mm <= 0.005);

    // 4. DrillCycle targeting a modeled cylindrical through-hole (diameter = 8 mm, drill = 6 mm).
    let holed = cut_through_hole(&block, Hole::at(0.0, 0.0, 4.0)).expect("holed block");
    let cyl_faces = find_cylindrical_faces(&holed);
    assert!(!cyl_faces.is_empty());
    let drill_req = CamRequest {
        id: "cam4".to_owned(),
        name: "Bore Drill".to_owned(),
        body_id: "b3".to_owned(),
        tool: drill6,
        operation: CamOperation::DrillCycle {
            hole_face_ids: cyl_faces.iter().map(|f| f.value()).collect(),
            peck_depth_mm: Some(4.0),
            retract_z_mm: 22.0,
        },
        unit: Unit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
    };
    let tp_drill = generate_toolpath(&holed, &drill_req).expect("drill cycle");
    assert_eq!(tp_drill.verification.gouge_count, 0);
    assert!(
        tp_drill
            .moves
            .iter()
            .any(|m| matches!(m, ToolpathMove::Drill { .. }))
    );

    // 5. BallEnd3Axis finishing (`target_scallop_mm = 0.02 mm`) on planar + curved cylindrical dome!
    let target_scallop = 0.02;
    let ball_req = CamRequest {
        id: "cam5".to_owned(),
        name: "Ball Finish".to_owned(),
        body_id: "b1".to_owned(),
        tool: ball8.clone(),
        operation: CamOperation::BallEnd3Axis {
            target_face_ids: vec![top_face.value()],
            target_scallop_mm: target_scallop,
            step_along_mm: 4.0,
        },
        unit: Unit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
    };
    let tp_ball = generate_toolpath(&block, &ball_req).expect("ball end 3-axis");
    assert_eq!(tp_ball.verification.gouge_count, 0);
    let measured = tp_ball
        .verification
        .max_measured_scallop_mm
        .expect("measured scallop");
    assert!(
        measured <= target_scallop,
        "measured scallop {measured:.6} mm must be <= {target_scallop} mm"
    );
    let expected_analytic = analytical_stepover_mm(4.0, target_scallop, 0.0).unwrap();
    assert!((expected_analytic - 2.0 * (2.0 * 4.0 * 0.02 - 0.02 * 0.02_f64).sqrt()).abs() < 1e-12);

    // 5b. BallEnd3Axis on a curved convex horizontal cylinder (`R = 20 mm`, axis along Y):
    // proves curvature-compensated `R_eff = R / (1 + k * R)` produces tighter stepover than flat
    // AND maintains `max_measured_scallop_mm <= target_scallop_mm` with zero gouge!
    let horiz_cyl_plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let dome_cyl = extrude_on(
        &Profile::circle(20.0),
        horiz_cyl_plane,
        Limit::offset(15.0),
        Limit::offset(15.0),
        Tolerance::default(),
    )
    .expect("horizontal cylinder");
    let dome_faces = find_cylindrical_faces(&dome_cyl);
    assert!(!dome_faces.is_empty());
    let tp_dome = generate_toolpath(
        &dome_cyl,
        &CamRequest {
            id: "cam5b".to_owned(),
            name: "Curved Dome Finish".to_owned(),
            body_id: "b_dome".to_owned(),
            tool: ball8,
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![dome_faces[0].value()],
                target_scallop_mm: target_scallop,
                step_along_mm: 5.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("curved cylindrical dome ball-end finishing");
    assert_eq!(tp_dome.verification.gouge_count, 0);
    let dome_stepover = tp_dome
        .verification
        .computed_stepover_mm
        .expect("dome stepover");
    let flat_stepover = tp_ball
        .verification
        .computed_stepover_mm
        .expect("flat stepover");
    assert!(
        dome_stepover < flat_stepover,
        "convex cylinder stepover ({dome_stepover:.4}) must be tighter than flat ({flat_stepover:.4})"
    );
    let dome_scallop = tp_dome
        .verification
        .max_measured_scallop_mm
        .expect("dome measured scallop");
    assert!(
        dome_scallop <= target_scallop,
        "curved dome measured scallop ({dome_scallop:.6} mm) must be <= {target_scallop} mm"
    );
    eprintln!(
        "BallEnd3Axis curved R=20mm dome: flat_step={flat_stepover:.4} mm, curved_step={dome_stepover:.4} mm, measured_scallop={dome_scallop:.6} mm <= {target_scallop} mm, gouges={}",
        tp_dome.verification.gouge_count
    );

    // 6. Indexed5Axis (`30 deg` tilted block face): exact rotary alignment + zero gouge!
    let tilted = block.rotated_about(Axis::X, 30.0);
    let theta = 30.0_f64.to_radians();
    // Rotating `+Z` by `+30 deg` about `+X` gives `(0, -sin 30, cos 30)`.
    let tilted_normal = Vector3::new(0.0, -theta.sin(), theta.cos());
    let tilted_plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        tilted_normal,
        Vector3::new(1.0, 0.0, 0.0),
    );
    let idx5_req = CamRequest {
        id: "cam6".to_owned(),
        name: "3+2 Tilted Face".to_owned(),
        body_id: "b4".to_owned(),
        tool: flat6,
        operation: CamOperation::Indexed5Axis {
            work_plane: CamWorkPlane::from_plane(tilted_plane),
            rotary_axes: RotaryConvention::Ab,
            sub_operation: Box::new(CamOperation::Facing {
                stock_z_top_mm: 22.0,
                target_z_mm: 20.0,
                stepover_mm: 4.0,
                axial_depth_mm: 1.0,
            }),
        },
        unit: Unit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
    };
    let tp_idx5 = generate_toolpath(&tilted, &idx5_req).expect("indexed 5-axis");
    assert_eq!(tp_idx5.verification.gouge_count, 0);
    let rot = tp_idx5
        .verification
        .indexed_rotary_deg
        .expect("indexed rotary angles");
    assert!((rot.a_deg.unwrap() - 30.0).abs() < 1e-6);
    assert!(rot.b_deg.unwrap().abs() < 1e-6);
}

#[test]
fn oversized_tools_and_gouging_paths_refuse_explicitly() {
    // 1. Oversized tool for Pocket25D (`25 mm` cutter inside `30 x 20 mm` pocket) -> InaccessibleFeature.
    let (pocket_body, floor_face) = build_pocketed_block();
    let huge_cutter = ToolSpec::flat_end_mill(1, 25.0, 25.0, 8_000.0, 600.0, 200.0);
    let pocket_err = generate_toolpath(
        &pocket_body,
        &CamRequest {
            id: "bad_pocket".to_owned(),
            name: "Oversized Pocket".to_owned(),
            body_id: "b2".to_owned(),
            tool: huge_cutter,
            operation: CamOperation::Pocket25D {
                floor_face_id: floor_face.value(),
                stepover_mm: 10.0,
                axial_depth_mm: 2.0,
                finish_allowance_mm: 0.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect_err("oversized pocket cutter must refuse");
    assert!(
        matches!(pocket_err, CamError::InaccessibleFeature { .. }),
        "expected InaccessibleFeature, got {pocket_err:?}"
    );

    // 2. Oversized drill for DrillCycle (`10 mm` drill on `8 mm` hole) -> InaccessibleFeature.
    let block = make_box_z_0_to(60.0, 40.0, 20.0);
    let holed = cut_through_hole(&block, Hole::at(0.0, 0.0, 4.0)).expect("holed");
    let cyl_faces = find_cylindrical_faces(&holed);
    let huge_drill = ToolSpec::drill(4, 10.0, 30.0, 2_500.0, 150.0);
    let drill_err = generate_toolpath(
        &holed,
        &CamRequest {
            id: "bad_drill".to_owned(),
            name: "Oversized Drill".to_owned(),
            body_id: "b3".to_owned(),
            tool: huge_drill,
            operation: CamOperation::DrillCycle {
                hole_face_ids: vec![cyl_faces[0].value()],
                peck_depth_mm: None,
                retract_z_mm: 22.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect_err("oversized drill must refuse");
    assert!(
        matches!(drill_err, CamError::InaccessibleFeature { .. }),
        "expected InaccessibleFeature, got {drill_err:?}"
    );

    // 3. Gouging toolpath cutting 2 mm below finished top surface -> GougeDetected naming face & depth!
    let flat6 = ToolSpec::flat_end_mill(1, 6.0, 25.0, 12_000.0, 900.0, 250.0);
    let gouge_err = generate_toolpath(
        &block,
        &CamRequest {
            id: "gouge_face".to_owned(),
            name: "Too Deep Face".to_owned(),
            body_id: "b1".to_owned(),
            tool: flat6.clone(),
            operation: CamOperation::Facing {
                stock_z_top_mm: 21.0,
                target_z_mm: 18.0, // cuts 2 mm into solid top face at z = 20!
                stepover_mm: 4.0,
                axial_depth_mm: 1.5,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect_err("facing below top face must trigger GougeDetected");
    match gouge_err {
        CamError::GougeDetected { penetration_mm, .. } => {
            // Pass 1 steps down 1.5 mm from z=21.0 to z=19.5, gouging the z=20.0 top face by exactly 0.5 mm!
            assert!(
                (penetration_mm - 0.5).abs() < 0.05,
                "expected ~0.5 mm penetration on first gouging pass, got {penetration_mm}"
            );
        }
        other => panic!("expected GougeDetected, got {other:?}"),
    }

    // 4. Direct verification of a perturbed toolpath cutting into a wall detects exact gouge.
    let mut valid_tp = generate_toolpath(
        &block,
        &CamRequest {
            id: "clean".to_owned(),
            name: "Clean Face".to_owned(),
            body_id: "b1".to_owned(),
            tool: flat6,
            operation: CamOperation::Facing {
                stock_z_top_mm: 21.0,
                target_z_mm: 20.0,
                stepover_mm: 4.0,
                axial_depth_mm: 1.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("clean facing");
    valid_tp.moves.push(ToolpathMove::Linear {
        to: [0.0, 0.0, 15.0],
        feed_mm_min: 500.0,
    });
    let verify_err = verify_toolpath(&block, &valid_tp, 0.005).expect_err("must detect gouge");
    assert!(matches!(verify_err, CamError::GougeDetected { .. }));
}

#[test]
fn ball_end_wide_face_generates_required_passes_and_refuses_above_safety_cap() {
    // 1. Wide 1,000 mm planar face (`1,000 x 20 x 10 mm`, where plane `v`-axis is `-X` = 1,000 mm
    //    stepover span) with R=4 mm ball end and 0.02 mm target scallop requires ~1,304 passes
    //    (well above the old 240 clamp!): must NOT silently widen!
    let wide = make_box_z_0_to(1_000.0, 20.0, 10.0);
    let top_face = find_planar_face_by_normal_and_z(&wide, 1.0, 10.0);
    let ball8 = ToolSpec::ball_end_mill(2, 8.0, 25.0, 16_000.0, 1_200.0, 300.0);
    let tp = generate_toolpath(
        &wide,
        &CamRequest {
            id: "wide_ball".to_owned(),
            name: "Wide Face Finish".to_owned(),
            body_id: "b_wide".to_owned(),
            tool: ball8.clone(),
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![top_face.value()],
                target_scallop_mm: 0.02,
                step_along_mm: 5.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("1000mm wide face within safety cap must generate all required passes");
    assert_eq!(tp.verification.gouge_count, 0);
    assert!(
        tp.verification.cutting_move_count > 1_000,
        "1,000 mm wide face must generate > 1,000 passes/cuts, got {}",
        tp.verification.cutting_move_count
    );
    let measured = tp
        .verification
        .max_measured_scallop_mm
        .expect("measured scallop");
    assert!(
        measured > 0.01 && measured <= 0.02,
        "1,000 mm wide face must measure true non-zero scallop in (0.01, 0.02], got {measured:.6}"
    );

    // 2. Extreme ultra-fine scallop (`1e-4 mm` -> ~18,430 passes > MAX_BALL_END_PASSES=4096)
    //    must explicitly refuse instead of silently clamping/widening!
    let refuse = generate_toolpath(
        &wide,
        &CamRequest {
            id: "too_many_passes".to_owned(),
            name: "Excessive Passes".to_owned(),
            body_id: "b_wide".to_owned(),
            tool: ball8,
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![top_face.value()],
                target_scallop_mm: 1e-4,
                step_along_mm: 5.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect_err("finishing job exceeding pass cap must refuse explicitly");
    assert!(
        matches!(refuse, CamError::InvalidParameters { .. }),
        "expected InvalidParameters refusal above pass cap, got {refuse:?}"
    );
}

#[test]
fn indexed_5axis_upside_down_180_deg_plane_maps_axes_accurately() {
    // Regression for `n = (0, 0, -1), x = (0, 1, 0)` (j = 180 deg):
    // local basis `(x, y, n) = ((0,1,0), (1,0,0), (0,0,-1))` must map onto world `(+X, +Y, +Z)`.
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, -1.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let (_, [i_deg, j_deg, k_deg]) =
        cadio_kernel::cam::compute_indexed_rotary(plane, RotaryConvention::Ab);
    assert!(
        (i_deg - 90.0).abs() < 1e-9,
        "expected I=+90 deg, got {i_deg}"
    );
    assert!(
        (j_deg - 180.0).abs() < 1e-9,
        "expected J=180 deg, got {j_deg}"
    );
    assert!(k_deg.abs() < 1e-9, "expected K=0 deg, got {k_deg}");

    // Place a box whose +Y side is at y = +30 and -Z bottom is at z = -10; after transforming to
    // the upside-down work plane `(x = +Y, y = +X, n = -Z)`, the box's +Y end must land at +X = +30
    // and its -Z bottom must land at +Z = +10!
    let raw = extrude(
        &Profile::rectangle(10.0, 60.0),
        Limit::offset(10.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("asymmetric box")
    .translated([0.0, 10.0, 0.0]);
    // In world coords: x in [-5, 5], y in [-20, 40], z in [-10, 5].
    let local = cadio_kernel::cam::transform_body_to_work_plane(&raw, plane);
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for v in &local.vertices {
        min_x = min_x.min(v.point.x);
        max_x = max_x.max(v.point.x);
        min_y = min_y.min(v.point.y);
        max_y = max_y.max(v.point.y);
        min_z = min_z.min(v.point.z);
        max_z = max_z.max(v.point.z);
    }
    assert!(
        (min_x - (-20.0)).abs() < 1e-6 && (max_x - 40.0).abs() < 1e-6,
        "local X = [{min_x}, {max_x}]"
    );
    assert!(
        (min_y - (-5.0)).abs() < 1e-6 && (max_y - 5.0).abs() < 1e-6,
        "local Y = [{min_y}, {max_y}]"
    );
    assert!(
        (min_z - (-5.0)).abs() < 1e-6 && (max_z - 10.0).abs() < 1e-6,
        "local Z = [{min_z}, {max_z}]"
    );
}

#[test]
fn pocket_25d_clears_large_200mm_pocket_completely_and_refuses_above_ring_cap() {
    // 240 x 240 x 20 mm block (`z in [0, 20]`) with a 200 x 200 x 6 mm blind pocket (`floor z = 14`).
    let tol = Tolerance::default();
    let stock = make_box_z_0_to(240.0, 240.0, 20.0);
    let pocket_plane = Plane::new(
        Point3::new(0.0, 0.0, 18.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let cavity = extrude_on(
        &Profile::rectangle(200.0, 200.0),
        pocket_plane,
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("large pocket cavity");
    let block = cadio_kernel::solid_boolean::combine_bodies(
        &stock,
        &cavity,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut large pocket");
    let floor_face = find_planar_face_by_normal_and_z(&block, 1.0, 14.0);
    let flat8 = ToolSpec::flat_end_mill(1, 8.0, 25.0, 12_000.0, 1_000.0, 300.0);

    // 1. 200 x 200 mm pocket with 8 mm cutter (R = 4) and 1 mm stepover requires 96 clearing rings
    //    (exceeds the old 65-ring cap!): must clear completely to center with zero gouge!
    let tp = generate_toolpath(
        &block,
        &CamRequest {
            id: "large_pocket".to_owned(),
            name: "Large 200x200 Pocket".to_owned(),
            body_id: "b_big".to_owned(),
            tool: flat8.clone(),
            operation: CamOperation::Pocket25D {
                floor_face_id: floor_face.value(),
                stepover_mm: 1.0,
                axial_depth_mm: 6.0,
                finish_allowance_mm: 0.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("200x200 pocket at 1 mm stepover must succeed");
    assert_eq!(tp.verification.gouge_count, 0);
    // Verify the innermost clearing ring comes within <= 2.0 mm of pocket center (0, 0)
    // (old 65-ring cap stopped ~31 mm from center leaving a 56 x 56 mm island!).
    let min_center_dist = tp
        .moves
        .iter()
        .filter_map(|m| match m {
            ToolpathMove::Linear { to, .. } if (to[2] - 14.0).abs() < 0.05 => {
                Some(to[0].hypot(to[1]))
            }
            _ => None,
        })
        .fold(f64::INFINITY, f64::min);
    assert!(
        min_center_dist <= 2.0,
        "pocket clearing must reach center (min radial dist {min_center_dist:.3} mm > 2.0 mm)"
    );

    // 2. Micro-stepover (`0.02 mm` -> ~4,800 rings > MAX_POCKET_RINGS=2048) must refuse explicitly!
    let err = generate_toolpath(
        &block,
        &CamRequest {
            id: "excessive_pocket".to_owned(),
            name: "Too Many Rings".to_owned(),
            body_id: "b_big".to_owned(),
            tool: flat8,
            operation: CamOperation::Pocket25D {
                floor_face_id: floor_face.value(),
                stepover_mm: 0.02,
                axial_depth_mm: 6.0,
                finish_allowance_mm: 0.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect_err("pocket exceeding MAX_POCKET_RINGS must refuse explicitly");
    assert!(
        matches!(err, CamError::InvalidParameters { .. }),
        "expected InvalidParameters refusal above ring cap, got {err:?}"
    );
}

#[test]
fn pocket_25d_clears_residual_center_when_stepover_exceeds_cutter_radius() {
    // Regression: 28 x 28 mm pocket with 6 mm cutter (R = 3 mm) and 6 mm stepover!
    // Primary rings sit at inset 3 mm and 9 mm; inset 15 mm collapses, leaving an uncut 4 x 4 mm
    // central island unless residual interior clearing steps fill the center.
    let tol = Tolerance::default();
    let stock = make_box_z_0_to(50.0, 50.0, 20.0);
    let pocket_plane = Plane::new(
        Point3::new(0.0, 0.0, 18.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let cavity = extrude_on(
        &Profile::rectangle(28.0, 28.0),
        pocket_plane,
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("28x28 pocket cavity");
    let block = cadio_kernel::solid_boolean::combine_bodies(
        &stock,
        &cavity,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut 28x28 pocket");
    let floor_face = find_planar_face_by_normal_and_z(&block, 1.0, 14.0);
    let flat6 = ToolSpec::flat_end_mill(1, 6.0, 25.0, 12_000.0, 900.0, 250.0);

    let tp = generate_toolpath(
        &block,
        &CamRequest {
            id: "residual_pocket".to_owned(),
            name: "Residual Center Pocket".to_owned(),
            body_id: "b_res".to_owned(),
            tool: flat6,
            operation: CamOperation::Pocket25D {
                floor_face_id: floor_face.value(),
                stepover_mm: 6.0,
                axial_depth_mm: 6.0,
                finish_allowance_mm: 0.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("28x28 pocket at 6 mm stepover");
    assert_eq!(tp.verification.gouge_count, 0);

    // Collect every 2D cutting segment on the z = 14 mm pocket floor.
    let mut segs: Vec<([f64; 2], [f64; 2])> = Vec::new();
    let mut prev: Option<[f64; 3]> = None;
    for mv in &tp.moves {
        match mv {
            ToolpathMove::Rapid { to } => prev = Some(*to),
            ToolpathMove::Linear { to, .. } => {
                if let Some(p) = prev
                    && (p[2] - 14.0).abs() < 0.05
                    && (to[2] - 14.0).abs() < 0.05
                {
                    segs.push(([p[0], p[1]], [to[0], to[1]]));
                }
                prev = Some(*to);
            }
            _ => prev = None,
        }
    }
    assert!(!segs.is_empty());

    // Verify EVERY interior point on a dense 1 mm grid across [-11..=11]^2 is covered within
    // cutter radius R = 3.0 mm (zero uncut central island!).
    let point_seg_dist = |px: f64, py: f64, a: [f64; 2], b: [f64; 2]| -> f64 {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq <= 1e-18 {
            0.0
        } else {
            (((px - a[0]) * dx + (py - a[1]) * dy) / len_sq).clamp(0.0, 1.0)
        };
        (px - (a[0] + t * dx)).hypot(py - (a[1] + t * dy))
    };
    for ix in -11..=11 {
        for iy in -11..=11 {
            let x = ix as f64;
            let y = iy as f64;
            let d = segs
                .iter()
                .map(|&(a, b)| point_seg_dist(x, y, a, b))
                .fold(f64::INFINITY, f64::min);
            assert!(
                d <= 3.0 + 1e-6,
                "uncut pocket interior at ({x}, {y}): nearest cutter pass is {d:.3} mm > R=3.0 mm"
            );
        }
    }
}

#[test]
fn long_cutting_move_detects_narrow_raised_boss_gouge_without_step_cap_skip() {
    // Regression: 1,000 mm wide base (`z in [0, 10]`) with a narrow 2 x 10 x 4 mm raised boss at
    // X = +15 mm (`x in [14, 16], z in [10, 14]`). A single 1,004 mm pass at z = 11 mm with a 2 mm
    // cutter MUST trigger `CamError::GougeDetected` (previously skipped by 32-step clamp!).
    let tol = Tolerance::default();
    let base = make_box_z_0_to(1_000.0, 40.0, 10.0);
    let boss_plane = Plane::new(
        Point3::new(15.0, 0.0, 12.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let boss = extrude_on(
        &Profile::rectangle(2.0, 10.0),
        boss_plane,
        Limit::offset(2.5),
        Limit::offset(2.0),
        tol,
    )
    .expect("narrow raised boss");
    let part =
        cadio_kernel::solid_boolean::combine_bodies(&base, &boss, BooleanOperation::Union, tol)
            .expect("union base and boss");

    let flat2 = ToolSpec::flat_end_mill(1, 2.0, 15.0, 18_000.0, 800.0, 200.0);
    let fake_tp = cadio_model::Toolpath {
        id: "long_pass".to_owned(),
        name: "Long Pass Across Boss".to_owned(),
        body_id: "b_boss".to_owned(),
        tool: flat2,
        operation: CamOperation::Facing {
            stock_z_top_mm: 15.0,
            target_z_mm: 11.0,
            stepover_mm: 1.5,
            axial_depth_mm: 4.0,
        },
        unit: cadio_model::CamUnit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
        moves: vec![
            ToolpathMove::Rapid {
                to: [-502.0, 0.0, 25.0],
            },
            ToolpathMove::Linear {
                to: [-502.0, 0.0, 11.0],
                feed_mm_min: 200.0,
            },
            ToolpathMove::Linear {
                to: [502.0, 0.0, 11.0],
                feed_mm_min: 800.0,
            },
            ToolpathMove::Rapid {
                to: [502.0, 0.0, 25.0],
            },
        ],
        verification: cadio_model::CamVerificationSummary {
            gouge_count: 0,
            max_gouge_mm: 0.0,
            gouge_tolerance_mm: 0.005,
            max_measured_scallop_mm: None,
            target_scallop_mm: None,
            computed_stepover_mm: None,
            cutting_move_count: 2,
            total_cutting_length_mm: 1_018.0,
            estimated_cycle_time_sec: 80.0,
            indexed_rotary_deg: None,
        },
    };

    let err = verify_toolpath(&part, &fake_tp, 0.005)
        .expect_err("1,004 mm pass through 2 mm raised boss must trigger GougeDetected");
    assert!(
        matches!(err, CamError::GougeDetected { .. }),
        "expected GougeDetected on narrow raised boss, got {err:?}"
    );
}

#[test]
fn drill_cycle_refuses_convex_exterior_cylinder_and_detects_solid_shaft_and_blind_floor_gouges() {
    let tol = Tolerance::default();
    let drill6 = ToolSpec::drill(3, 6.0, 30.0, 3_500.0, 200.0);

    // 1. Solid cylinder (`R = 10 mm`, `z in [0, 20]`, exterior wall has `Sense::Forward`):
    //    `generate_toolpath` MUST refuse targeting the exterior wall even with a smaller 6 mm drill.
    let solid_cyl = extrude(
        &Profile::circle(10.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("solid cylinder")
    .translated([0.0, 0.0, 10.0]);
    let cyl_faces = find_cylindrical_faces(&solid_cyl);
    assert!(!cyl_faces.is_empty());

    let gen_err = generate_toolpath(
        &solid_cyl,
        &CamRequest {
            id: "bad_ext_cyl".to_owned(),
            name: "Exterior Cylinder Drill".to_owned(),
            body_id: "b_cyl".to_owned(),
            tool: drill6.clone(),
            operation: CamOperation::DrillCycle {
                hole_face_ids: vec![cyl_faces[0].value()],
                peck_depth_mm: None,
                retract_z_mm: 22.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect_err("DrillCycle on a convex exterior cylinder wall must refuse");
    assert!(
        matches!(gen_err, CamError::InaccessibleFeature { .. }),
        "expected InaccessibleFeature for convex cylinder exterior wall, got {gen_err:?}"
    );

    // 2. Direct `verify_toolpath` of a forged `Drill` move through the center of the solid cylinder
    //    with `z_bottom = 0.0` (on the bottom boundary!) MUST detect a solid-shaft gouge.
    let forged_solid_drill = cadio_model::Toolpath {
        id: "forged_cyl_drill".to_owned(),
        name: "Forged Solid Cylinder Drill".to_owned(),
        body_id: "b_cyl".to_owned(),
        tool: drill6,
        operation: CamOperation::DrillCycle {
            hole_face_ids: vec![cyl_faces[0].value()],
            peck_depth_mm: None,
            retract_z_mm: 22.0,
        },
        unit: cadio_model::CamUnit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
        moves: vec![
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 30.0],
            },
            ToolpathMove::Drill {
                xy: [0.0, 0.0],
                z_bottom: 0.0,
                r_plane: 22.0,
                peck_depth_mm: None,
                feed_mm_min: 200.0,
            },
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 30.0],
            },
        ],
        verification: cadio_model::CamVerificationSummary {
            gouge_count: 0,
            max_gouge_mm: 0.0,
            gouge_tolerance_mm: 0.005,
            max_measured_scallop_mm: None,
            target_scallop_mm: None,
            computed_stepover_mm: None,
            cutting_move_count: 1,
            total_cutting_length_mm: 22.0,
            estimated_cycle_time_sec: 7.0,
            indexed_rotary_deg: None,
        },
    };
    let verify_err = verify_toolpath(&solid_cyl, &forged_solid_drill, 0.005)
        .expect_err("drilling through a solid cylinder must trigger GougeDetected");
    assert!(
        matches!(verify_err, CamError::GougeDetected { .. }),
        "expected GougeDetected on solid cylinder shaft, got {verify_err:?}"
    );

    // 3. Blind concave cylindrical bore (`R = 4 mm`, `z in [10, 20]`, solid floor `z in [0, 10]`):
    //    (a) Exact-diameter 8 mm drill stopping at `z = 10` succeeds cleanly with 0 gouges;
    //    (b) Forged drill plunging completely through the solid floor to `z_bottom = -2.0`
    //        (outside body bounds at tip!) MUST trigger `GougeDetected`.
    let stock = make_box_z_0_to(50.0, 50.0, 20.0);
    let blind_plane = Plane::new(
        Point3::new(0.0, 0.0, 16.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let blind_plug = extrude_on(
        &Profile::circle(4.0),
        blind_plane,
        Limit::offset(6.0),
        Limit::offset(6.0),
        tol,
    )
    .expect("blind hole plug");
    let blind_part = cadio_kernel::solid_boolean::combine_bodies(
        &stock,
        &blind_plug,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut blind bore");
    let bore_faces = find_cylindrical_faces(&blind_part);
    assert!(!bore_faces.is_empty());

    let drill8 = ToolSpec::drill(4, 8.0, 30.0, 3_000.0, 180.0);
    let mut exact_blind_tp = generate_toolpath(
        &blind_part,
        &CamRequest {
            id: "exact_blind".to_owned(),
            name: "Exact Blind Bore".to_owned(),
            body_id: "b_blind".to_owned(),
            tool: drill8,
            operation: CamOperation::DrillCycle {
                hole_face_ids: vec![bore_faces[0].value()],
                peck_depth_mm: Some(5.0),
                retract_z_mm: 22.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("exact-diameter drill in concave blind bore must succeed");
    assert_eq!(exact_blind_tp.verification.gouge_count, 0);

    // Perturb `z_bottom` to `-2.0` (punching completely through the 10 mm solid floor below bore).
    for mv in &mut exact_blind_tp.moves {
        if let ToolpathMove::Drill { z_bottom, .. } = mv {
            *z_bottom = -2.0;
        }
    }
    let floor_err = verify_toolpath(&blind_part, &exact_blind_tp, 0.005)
        .expect_err("drilling through blind hole solid floor must trigger GougeDetected");
    assert!(
        matches!(floor_err, CamError::GougeDetected { .. }),
        "expected GougeDetected for blind-hole floor punch-through, got {floor_err:?}"
    );
}

#[test]
fn wholly_embedded_linear_and_arc_moves_inside_solid_detect_gouge() {
    // Regression: 100 x 100 x 100 mm cube (`x,y in [-50, 50], z in [0, 100]`).
    // A 2 mm cutter (5 mm flutes) executing a short Linear `(0,0,40)->(1,0,40)` or small Arc
    // wholly embedded inside the cube overlaps ZERO boundary triangle AABBs, yet MUST trigger
    // `CamError::GougeDetected` via solid interior containment!
    let cube = make_box_z_0_to(100.0, 100.0, 100.0);
    let flat2 = ToolSpec::flat_end_mill(1, 2.0, 5.0, 18_000.0, 600.0, 150.0);

    let embedded_linear = cadio_model::Toolpath {
        id: "embedded_lin".to_owned(),
        name: "Embedded Linear".to_owned(),
        body_id: "b_cube".to_owned(),
        tool: flat2.clone(),
        operation: CamOperation::Facing {
            stock_z_top_mm: 101.0,
            target_z_mm: 40.0,
            stepover_mm: 1.0,
            axial_depth_mm: 1.0,
        },
        unit: cadio_model::CamUnit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
        moves: vec![
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 40.0],
            },
            ToolpathMove::Linear {
                to: [1.0, 0.0, 40.0],
                feed_mm_min: 600.0,
            },
        ],
        verification: cadio_model::CamVerificationSummary {
            gouge_count: 0,
            max_gouge_mm: 0.0,
            gouge_tolerance_mm: 0.005,
            max_measured_scallop_mm: None,
            target_scallop_mm: None,
            computed_stepover_mm: None,
            cutting_move_count: 1,
            total_cutting_length_mm: 1.0,
            estimated_cycle_time_sec: 0.1,
            indexed_rotary_deg: None,
        },
    };
    let lin_err = verify_toolpath(&cube, &embedded_linear, 0.005)
        .expect_err("wholly embedded Linear move inside 100 mm cube must detect gouge");
    assert!(
        matches!(lin_err, CamError::GougeDetected { .. }),
        "expected GougeDetected for embedded linear move, got {lin_err:?}"
    );

    let embedded_arc = cadio_model::Toolpath {
        id: "embedded_arc".to_owned(),
        name: "Embedded Arc".to_owned(),
        moves: vec![
            ToolpathMove::Rapid {
                to: [2.0, 0.0, 40.0],
            },
            ToolpathMove::Arc {
                to: [-2.0, 0.0, 40.0],
                center_offset_ij: [-2.0, 0.0],
                clockwise: false,
                feed_mm_min: 600.0,
            },
        ],
        ..embedded_linear
    };
    let arc_err = verify_toolpath(&cube, &embedded_arc, 0.005)
        .expect_err("wholly embedded Arc move inside 100 mm cube must detect gouge");
    assert!(
        matches!(arc_err, CamError::GougeDetected { .. }),
        "expected GougeDetected for embedded arc move, got {arc_err:?}"
    );
}

#[test]
fn nonconvex_l_and_u_pockets_clear_surviving_interior_with_zero_gouge() {
    let tol = Tolerance::default();

    let profile_from_pts = |pts: &[(f64, f64)]| -> Profile {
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
    };

    let collect_floor_segments =
        |tp: &cadio_model::Toolpath, floor_z: f64| -> Vec<([f64; 2], [f64; 2])> {
            let mut segs = Vec::new();
            let mut prev: Option<[f64; 3]> = None;
            for mv in &tp.moves {
                match mv {
                    ToolpathMove::Rapid { to } => prev = Some(*to),
                    ToolpathMove::Linear { to, .. } => {
                        if let Some(p) = prev
                            && (p[2] - floor_z).abs() < 0.05
                            && (to[2] - floor_z).abs() < 0.05
                        {
                            segs.push(([p[0], p[1]], [to[0], to[1]]));
                        }
                        prev = Some(*to);
                    }
                    _ => prev = None,
                }
            }
            segs
        };

    let point_seg_dist = |px: f64, py: f64, a: [f64; 2], b: [f64; 2]| -> f64 {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq <= 1e-18 {
            0.0
        } else {
            (((px - a[0]) * dx + (py - a[1]) * dy) / len_sq).clamp(0.0, 1.0)
        };
        (px - (a[0] + t * dx)).hypot(py - (a[1] + t * dy))
    };

    // 1. Exact L-shaped pocket: `(0,0),(60,0),(60,10),(40,10),(40,60),(0,60)`, 6 mm cutter, 2 mm stepover.
    //    Narrow arm collapses at 5 mm inset while wide arm `[0..40] x [0..60]` retains huge interior stock!
    let stock_l = make_box_z_0_to(90.0, 90.0, 20.0).translated([30.0, 30.0, 0.0]);
    let l_profile = profile_from_pts(&[
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 10.0),
        (40.0, 10.0),
        (40.0, 60.0),
        (0.0, 60.0),
    ]);
    let pocket_plane = Plane::new(
        Point3::new(0.0, 0.0, 18.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let l_cavity = extrude_on(
        &l_profile,
        pocket_plane,
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("L-pocket cavity");
    let l_block = cadio_kernel::solid_boolean::combine_bodies(
        &stock_l,
        &l_cavity,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut L-pocket");
    let l_floor = find_planar_face_by_normal_and_z(&l_block, 1.0, 14.0);
    let flat6 = ToolSpec::flat_end_mill(1, 6.0, 25.0, 12_000.0, 900.0, 250.0);

    let tp_l = generate_toolpath(
        &l_block,
        &CamRequest {
            id: "l_pocket".to_owned(),
            name: "L-Shaped Pocket".to_owned(),
            body_id: "b_l".to_owned(),
            tool: flat6.clone(),
            operation: CamOperation::Pocket25D {
                floor_face_id: l_floor.value(),
                stepover_mm: 2.0,
                axial_depth_mm: 6.0,
                finish_allowance_mm: 0.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("L-shaped pocket must clear cleanly with zero gouge");
    assert_eq!(tp_l.verification.gouge_count, 0);

    let l_segs = collect_floor_segments(&tp_l, 14.0);
    // Verify EVERY interior point of BOTH the wide arm `[3..=37] x [3..=57]` AND the narrow arm
    // `[37..=57] x [3..=7]` is cleared within cutter radius R = 3.0 mm (zero uncut stock!).
    for ix in 3..=37 {
        for iy in 3..=57 {
            let x = ix as f64;
            let y = iy as f64;
            let d = l_segs
                .iter()
                .map(|&(a, b)| point_seg_dist(x, y, a, b))
                .fold(f64::INFINITY, f64::min);
            assert!(
                d <= 3.0 + 1e-6,
                "uncut L-pocket wide arm at ({x}, {y}): nearest pass {d:.3} mm > R=3.0 mm"
            );
        }
    }
    for ix in 37..=57 {
        for iy in 3..=7 {
            let x = ix as f64;
            let y = iy as f64;
            let d = l_segs
                .iter()
                .map(|&(a, b)| point_seg_dist(x, y, a, b))
                .fold(f64::INFINITY, f64::min);
            assert!(
                d <= 3.0 + 1e-6,
                "uncut L-pocket narrow arm at ({x}, {y}): nearest pass {d:.3} mm > R=3.0 mm"
            );
        }
    }

    // 2. U-shaped pocket with a solid central peninsula `(20..40, 10..50)`: proves safe retract over
    //    the peninsula between the two surviving arms with 0 gouges and complete clearing of both arms!
    let stock_u = make_box_z_0_to(90.0, 90.0, 20.0).translated([30.0, 25.0, 0.0]);
    let u_profile = profile_from_pts(&[
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 50.0),
        (40.0, 50.0),
        (40.0, 10.0),
        (20.0, 10.0),
        (20.0, 50.0),
        (0.0, 50.0),
    ]);
    let u_cavity = extrude_on(
        &u_profile,
        pocket_plane,
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("U-pocket cavity");
    let u_block = cadio_kernel::solid_boolean::combine_bodies(
        &stock_u,
        &u_cavity,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut U-pocket");
    let u_floor = find_planar_face_by_normal_and_z(&u_block, 1.0, 14.0);

    let tp_u = generate_toolpath(
        &u_block,
        &CamRequest {
            id: "u_pocket".to_owned(),
            name: "U-Shaped Pocket".to_owned(),
            body_id: "b_u".to_owned(),
            tool: flat6,
            operation: CamOperation::Pocket25D {
                floor_face_id: u_floor.value(),
                stepover_mm: 2.0,
                axial_depth_mm: 6.0,
                finish_allowance_mm: 0.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("U-shaped pocket must clear both arms and safely retract over peninsula");
    assert_eq!(tp_u.verification.gouge_count, 0);

    let u_segs = collect_floor_segments(&tp_u, 14.0);
    // Verify centers of both arms (`(10, 30)` and `(50, 30)`) are cleared within R = 3.0 mm!
    for (cx, cy) in [(10.0, 30.0), (50.0, 30.0), (30.0, 5.0)] {
        let d = u_segs
            .iter()
            .map(|&(a, b)| point_seg_dist(cx, cy, a, b))
            .fold(f64::INFINITY, f64::min);
        assert!(
            d <= 3.0 + 1e-6,
            "uncut U-pocket region at ({cx}, {cy}): nearest pass {d:.3} mm > R=3.0 mm"
        );
    }
}
