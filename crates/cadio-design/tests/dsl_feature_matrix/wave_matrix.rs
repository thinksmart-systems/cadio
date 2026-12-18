use super::*;

#[test]
fn wave27_kernel_operators_analytical_and_closure_matrix() {
    // 1. Extrude-to-limit: Offset solid, thin-wall, Next, ThroughAll, Last, UntilGeometry.
    let rect_10 = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
    let solid_offset = Part::new("w27_ext_off")
        .extrude_to_limit(
            "ext",
            LoftSection::points(rect_10),
            ExtrudeToLimitOptions::new()
                .limit(LimitKind::Offset)
                .offset(8.0)
                .below(2.0),
        )
        .body()
        .expect("solid extrude_to_limit");
    verify_solid_analytical(
        &solid_offset,
        "w27_extrude_offset_solid",
        ExpectedMass {
            volume: 1000.0,
            area: 600.0,
            centroid: [0.0, 0.0, 3.0],
            bbox_min: [-5.0, -5.0, -2.0],
            bbox_max: [5.0, 5.0, 8.0],
            vol_tol: 1e-4,
            area_tol: 1e-4,
            pos_tol: 1e-4,
        },
    );

    let rect_20x10 = [[-10.0, -5.0], [10.0, -5.0], [10.0, 5.0], [-10.0, 5.0]];
    let thin_wall = Part::new("w27_ext_thin")
        .extrude_to_limit(
            "ext",
            LoftSection::points(rect_20x10),
            ExtrudeToLimitOptions::new()
                .limit(LimitKind::Offset)
                .offset(12.0)
                .thickness(2.0),
        )
        .body()
        .expect("thin-wall extrude_to_limit");
    let expected_thin_vol = (20.0 * 10.0 - 16.0 * 6.0) * 12.0;
    verify_solid_analytical(
        &thin_wall,
        "w27_extrude_thin_wall",
        ExpectedMass {
            volume: expected_thin_vol,
            area: 2.0 * (20.0 * 10.0 - 16.0 * 6.0) + (2.0 * 30.0 + 2.0 * 22.0) * 12.0,
            centroid: [0.0, 0.0, 6.0],
            bbox_min: [-10.0, -5.0, 0.0],
            bbox_max: [10.0, 5.0, 12.0],
            vol_tol: 1e-3,
            area_tol: 1e-3,
            pos_tol: 1e-4,
        },
    );

    for (kind, label, exp_max_z) in [
        (LimitKind::Next, "next", 10.0),
        (LimitKind::UntilGeometry, "until", 10.0),
        (LimitKind::ThroughAll, "through_all", 20.0),
        (LimitKind::Last, "last", 20.0),
    ] {
        let stop =
            LoftSection::points([[-15.0, -15.0], [15.0, -15.0], [15.0, 15.0], [-15.0, 15.0]])
                .at(10.0);
        let limited = Part::new(format!("w27_{label}"))
            .extrude_to_limit(
                "stop",
                stop,
                ExtrudeToLimitOptions::new()
                    .limit(LimitKind::Offset)
                    .offset(10.0),
            )
            .extrude_to_limit(
                "boss",
                LoftSection::points([[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]]),
                ExtrudeToLimitOptions::new().limit(kind).target("stop"),
            )
            .body()
            .expect(label);
        verify_solid_analytical(
            &limited,
            label,
            ExpectedMass {
                volume: 8.0 * 8.0 * exp_max_z,
                area: 2.0 * 64.0 + 4.0 * 8.0 * exp_max_z,
                centroid: [0.0, 0.0, 0.5 * exp_max_z],
                bbox_min: [-4.0, -4.0, 0.0],
                bbox_max: [4.0, 4.0, exp_max_z],
                vol_tol: 1e-3,
                area_tol: 1e-3,
                pos_tol: 1e-4,
            },
        );
    }

    // Helper lookup on a centered 10x10x10 box (`[0..10]` in z from below=5, above=5).
    let base_box = Part::new("w27_base")
        .box_("b", 10.0, 10.0, 5.0, 5.0)
        .body()
        .expect("base box");
    let edge_idx_at = |target_mid: Point3| -> usize {
        base_box
            .edges
            .iter()
            .position(|edge| {
                let p0 = base_box.vertex(edge.vertices[0]).unwrap().point;
                let p1 = base_box.vertex(edge.vertices[1]).unwrap().point;
                let mid = Point3::new(
                    0.5 * (p0.x + p1.x),
                    0.5 * (p0.y + p1.y),
                    0.5 * (p0.z + p1.z),
                );
                mid.distance(target_mid) < 1e-4
            })
            .expect("edge at midpoint")
    };
    let face_idx_with_normal = |target_n: Vector3| -> usize {
        base_box.shells[0]
            .faces
            .iter()
            .position(|face| {
                matches!(
                    base_box.surface(face.surface),
                    Some(SurfaceDef::Plane { normal, .. }) if normal.dot(target_n) > 0.99
                )
            })
            .expect("face with normal")
    };

    let vert_edge = edge_idx_at(Point3::new(5.0, 5.0, 0.0));
    let top_keep_edge = edge_idx_at(Point3::new(5.0, 0.0, 5.0));
    let bottom_keep_edge = edge_idx_at(Point3::new(5.0, 0.0, -5.0));
    let face_pos_x = face_idx_with_normal(Vector3::new(1.0, 0.0, 0.0)) as u64;

    // 2. Asymmetric chamfer & Distance x Angle chamfer.
    let asym = Part::new("w27_asym")
        .box_("b", 10.0, 10.0, 5.0, 5.0)
        .chamfer_asymmetric("c", "b", [vert_edge], Some(face_pos_x), 1.0, 2.0)
        .body()
        .expect("asymmetric chamfer");
    validate(&asym).expect("valid asym");
    assert_complete_pcurves(&asym, "w27_asym");
    assert!(is_closed(&tessellate(&asym, asym.tolerance).unwrap()));
    assert!((volume(&asym) - (1000.0 - 0.5 * 1.0 * 2.0 * 10.0)).abs() < 1e-3);

    let dist_ang = Part::new("w27_da")
        .box_("b", 10.0, 10.0, 5.0, 5.0)
        .chamfer_distance_angle("c", "b", [vert_edge], Some(face_pos_x), 2.0, 30.0)
        .body()
        .expect("distance-angle chamfer");
    validate(&dist_ang).expect("valid dist-angle");
    assert_complete_pcurves(&dist_ang, "w27_da");
    assert!(is_closed(
        &tessellate(&dist_ang, dist_ang.tolerance).unwrap()
    ));
    let angle_rad = 30.0_f64.to_radians();
    let d2 = 2.0 * angle_rad.sin() / (std::f64::consts::FRAC_PI_2 - angle_rad).sin();
    let expected_da = 1000.0 - 0.5 * 2.0 * d2 * 10.0;
    assert!((volume(&dist_ang) - expected_da).abs() < 1e-3);

    // 3. Chordal fillet on circular rim & Overflow fillet on vertical edge.
    let cyl_body = Part::new("w27_cyl_base")
        .cylinder("c", 10.0, 10.0)
        .body()
        .expect("cyl base");
    let top_rim_idx = cyl_body
        .edges
        .iter()
        .position(|e| {
            matches!(
                cyl_body.curve(e.curve),
                Some(cadio_model::CurveDef::Circle { centre, .. }) if centre.z > 1.0
            )
        })
        .expect("cylinder top rim");
    let chord_w = 2.0 * std::f64::consts::SQRT_2; // equivalent to r = 2.0 on 90 deg corner
    let chordal = Part::new("w27_chord")
        .cylinder("c", 10.0, 10.0)
        .fillet_chordal("f", "c", [top_rim_idx], chord_w)
        .body()
        .expect("chordal fillet");
    validate(&chordal).expect("valid chordal");
    assert_complete_pcurves(&chordal, "w27_chord");
    assert!(is_closed(&tessellate(&chordal, chordal.tolerance).unwrap()));
    let r2_cyl = Part::new("w27_cyl_r2")
        .cylinder("c", 10.0, 10.0)
        .fillet_edges("f", "c", [top_rim_idx], 2.0)
        .body()
        .expect("const r=2 rim");
    let v_chord = volume(&chordal);
    let v_r2 = volume(&r2_cyl);
    assert!(
        v_chord < volume(&cyl_body) && (v_chord - v_r2).abs() / v_r2 < 5e-3,
        "chordal volume {v_chord} vs r=2.0 ({v_r2})"
    );

    for (mode, label) in [
        (OverflowMode::TrimAtKeepEdge, "overflow_trim"),
        (OverflowMode::RollOverKeepEdge, "overflow_roll"),
    ] {
        let ov = Part::new(format!("w27_{label}"))
            .box_("b", 10.0, 10.0, 5.0, 5.0)
            .fillet_overflow(
                "f",
                "b",
                [vert_edge],
                [top_keep_edge, bottom_keep_edge],
                1.5,
                mode,
            )
            .body()
            .expect(label);
        validate(&ov).expect(label);
        assert_complete_pcurves(&ov, label);
        assert!(is_closed(&tessellate(&ov, ov.tolerance).unwrap()));
        assert!(volume(&ov) < 1000.0);
    }

    // 4. Tritangent fillet on narrow 4x10x10 box (between x=-2, x=+2, removing top z=+5).
    let narrow_box = Part::new("w27_narrow")
        .box_("b", 4.0, 10.0, 5.0, 5.0)
        .body()
        .expect("narrow box");
    let narrow_face = |target_n: Vector3| -> u64 {
        narrow_box.shells[0]
            .faces
            .iter()
            .position(|face| {
                matches!(
                    narrow_box.surface(face.surface),
                    Some(SurfaceDef::Plane { normal, .. }) if normal.dot(target_n) > 0.99
                )
            })
            .expect("narrow face") as u64
    };
    let n_left = narrow_face(Vector3::new(-1.0, 0.0, 0.0));
    let n_right = narrow_face(Vector3::new(1.0, 0.0, 0.0));
    let n_top = narrow_face(Vector3::new(0.0, 0.0, 1.0));
    let tri = Part::new("w27_tri")
        .box_("b", 4.0, 10.0, 5.0, 5.0)
        .fillet_tritangent("f", "b", n_left, n_right, n_top)
        .body()
        .expect("tritangent fillet");
    validate(&tri).expect("valid tritangent");
    assert!(is_closed(&tessellate(&tri, tri.tolerance).unwrap()));
    let expected_tri = 4.0 * 10.0 * 8.0 + 0.5 * PI * 4.0 * 10.0;
    assert!(
        (volume(&tri) - expected_tri).abs() < 0.25,
        "tritangent volume {} vs {expected_tri}",
        volume(&tri)
    );

    // 5. Loft with tangent options & Loft with guide curve.
    let loft_tan = Part::new("w27_loft_tan")
        .loft_with_options(
            "l",
            [
                LoftSection::points(rect_10).at(0.0),
                LoftSection::points([[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0]]).at(12.0),
            ],
            LoftOptions::new()
                .start_tangent("z")
                .end_tangent("z")
                .start_magnitude(1.5)
                .end_magnitude(1.5),
        )
        .body()
        .expect("loft with tangents");
    validate(&loft_tan).expect("valid tangent loft");
    assert_complete_pcurves(&loft_tan, "w27_loft_tan");
    let aabb_tan = mesh_aabb(&loft_tan, "w27_loft_tan");
    assert!(volume(&loft_tan) > 500.0);
    assert!(aabb_tan.min.z.abs() < 1e-3 && (aabb_tan.max.z - 12.0).abs() < 1e-3);

    let loft_guided = Part::new("w27_loft_guide")
        .loft_with_options(
            "l",
            [
                LoftSection::points([[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]]).at(0.0),
                LoftSection::points([[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]]).at(10.0),
            ],
            LoftOptions::new().guides([
                SweepCurve::Line {
                    start: [4.0, 0.0, 0.0],
                    end: [2.0, 0.0, 10.0],
                },
                SweepCurve::Line {
                    start: [0.0, 4.0, 0.0],
                    end: [0.0, 2.0, 10.0],
                },
            ]),
        )
        .body()
        .expect("loft with guide");
    validate(&loft_guided).expect("valid guided loft");
    assert_complete_pcurves(&loft_guided, "w27_loft_guide");
    assert!(is_closed(
        &tessellate(&loft_guided, loft_guided.tolerance).unwrap()
    ));
    let expected_frustum = 10.0 / 3.0 * (64.0 + (64.0 * 16.0_f64).sqrt() + 16.0);
    assert!(
        (volume(&loft_guided) - expected_frustum).abs() < 1.0,
        "guided loft volume {} vs {expected_frustum}",
        volume(&loft_guided)
    );
}

#[test]
fn wave_b1_fillet_variable_radius_law_and_backward_compat() {
    use cadio_model::commands::{
        FILLET_VARIABLE, FilletRadiusLaw, FilletVariableParams, validate_record,
    };

    // 1. Serde backward compatibility: legacy payload without `law`.
    let legacy_json = serde_json::json!({
        "id": "p/b",
        "edge": 0,
        "r0": 1.0,
        "r1": 2.0
    });
    let parsed: FilletVariableParams =
        serde_json::from_value(legacy_json.clone()).expect("legacy FilletVariableParams");
    assert_eq!(parsed.law, None);
    let reserialized = serde_json::to_value(&parsed).expect("serialize");
    assert!(reserialized.get("law").is_none());
    validate_record(FILLET_VARIABLE, &legacy_json).expect("valid legacy record");

    // 2. Law variants serialize/validate cleanly and invalid laws are refused.
    let smooth_json = serde_json::json!({
        "id": "p/b",
        "edge": 0,
        "law": { "kind": "smooth", "r0": 1.0, "r1": 2.5 }
    });
    validate_record(FILLET_VARIABLE, &smooth_json).expect("valid smooth law");

    let bad_table = serde_json::json!({
        "id": "p/b",
        "edge": 0,
        "law": { "kind": "table", "samples": [] }
    });
    assert!(validate_record(FILLET_VARIABLE, &bad_table).is_err());

    let bad_s = serde_json::json!({
        "id": "p/b",
        "edge": 0,
        "law": { "kind": "table", "samples": [[1.5, 1.0]] }
    });
    assert!(validate_record(FILLET_VARIABLE, &bad_s).is_err());

    // 3. Execution via Wave 12 `fillet_edges_variable` (linear on box, smooth & table on cylinder rim).
    let box_vol = 20.0 * 20.0 * 10.0;
    let linear_body = Part::new("fv_lin")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .fillet_variable("f", "b", 0, 1.0, 2.5)
        .body()
        .expect("linear variable fillet builds");
    validate(&linear_body).expect("linear variable fillet validates");
    assert_complete_pcurves(&linear_body, "fv_lin");
    assert!(is_closed(
        &tessellate(&linear_body, linear_body.tolerance).unwrap()
    ));
    assert!(volume(&linear_body) < box_vol && volume(&linear_body) > box_vol * 0.85);

    let cyl_base = Part::new("fv_cyl")
        .cylinder("c", 10.0, 20.0)
        .body()
        .expect("cylinder base");
    let rim_idx = cyl_base
        .edges
        .iter()
        .position(|e| {
            matches!(
                cyl_base.curve(e.curve),
                Some(cadio_model::CurveDef::Circle { centre, .. }) if centre.z > 0.0
            )
        })
        .expect("top circular rim edge");
    let cyl_vol = volume(&cyl_base);

    let smooth_body = Part::new("fv_smooth")
        .cylinder("c", 10.0, 20.0)
        .fillet_variable_law(
            "f",
            "c",
            rim_idx,
            FilletRadiusLaw::Smooth { r0: 1.0, r1: 2.0 },
        )
        .body()
        .expect("smooth variable fillet builds");
    validate(&smooth_body).expect("smooth variable fillet validates");
    assert_complete_pcurves(&smooth_body, "fv_smooth");
    assert!(is_closed(
        &tessellate(&smooth_body, smooth_body.tolerance).unwrap()
    ));
    assert!(volume(&smooth_body) < cyl_vol && volume(&smooth_body) > cyl_vol * 0.85);

    let table_body = Part::new("fv_table")
        .cylinder("c", 10.0, 20.0)
        .fillet_variable_law(
            "f",
            "c",
            rim_idx,
            FilletRadiusLaw::Table {
                samples: vec![(0.0, 1.0), (0.5, 2.0), (1.0, 1.0)],
            },
        )
        .body()
        .expect("table variable fillet builds");
    validate(&table_body).expect("table variable fillet validates");
    assert_complete_pcurves(&table_body, "fv_table");
    assert!(is_closed(
        &tessellate(&table_body, table_body.tolerance).unwrap()
    ));
    assert!(volume(&table_body) < cyl_vol && volume(&table_body) > cyl_vol * 0.85);
}

#[test]
fn wave_b1_boolean_fuzzy_and_fuse_many() {
    use cadio_model::commands::{BOOLEAN, BooleanParams, validate_record};

    // 1. Serde backward compatibility & validation.
    let legacy_json = serde_json::json!({ "a": "p/a", "b": "p/b" });
    let parsed: BooleanParams = serde_json::from_value(legacy_json).expect("legacy BooleanParams");
    assert_eq!(parsed.fuzzy_tolerance, None);
    assert!(parsed.tools.is_empty());
    let reserialized = serde_json::to_value(&parsed).expect("serialize");
    assert!(reserialized.get("fuzzy_tolerance").is_none());
    assert!(reserialized.get("tools").is_none());

    assert!(
        validate_record(
            BOOLEAN,
            &serde_json::json!({ "a": "p/a", "b": "p/b", "fuzzy_tolerance": -0.01 })
        )
        .is_err()
    );
    assert!(
        validate_record(
            BOOLEAN,
            &serde_json::json!({ "a": "p/a", "b": "p/b", "tools": ["p/a"] })
        )
        .is_err()
    );

    // 2. Fuzzy union on two overlapping boxes.
    let fuzzy = Part::new("bf")
        .box_("a", 10.0, 10.0, 5.0, 5.0)
        .box_("b_raw", 10.0, 10.0, 5.0, 5.0)
        .place_feature("b", "b_raw", Placement::at(mm(5.0), mm(0.0), mm(0.0)))
        .union_fuzzy("u", "a", "b", 1e-3)
        .body()
        .expect("fuzzy union builds");
    validate(&fuzzy).expect("fuzzy union validates");
    assert_complete_pcurves(&fuzzy, "bf");
    assert!(is_closed(&tessellate(&fuzzy, fuzzy.tolerance).unwrap()));
    assert!((volume(&fuzzy) - 15.0 * 10.0 * 10.0).abs() < 1e-3);

    // 3. Multi-body union via `general_fuse_many`.
    let many = Part::new("bm")
        .box_("a", 10.0, 10.0, 5.0, 5.0)
        .box_("b_raw", 10.0, 10.0, 5.0, 5.0)
        .place_feature("b", "b_raw", Placement::at(mm(5.0), mm(0.0), mm(0.0)))
        .box_("c_raw", 10.0, 10.0, 5.0, 5.0)
        .place_feature("c", "c_raw", Placement::at(mm(10.0), mm(0.0), mm(0.0)))
        .fuse_many("u", "union", "a", "b", ["c"], None)
        .body()
        .expect("fuse_many builds");
    validate(&many).expect("fuse_many validates");
    assert_complete_pcurves(&many, "bm");
    assert!(is_closed(&tessellate(&many, many.tolerance).unwrap()));
    assert!((volume(&many) - 20.0 * 10.0 * 10.0).abs() < 1e-3);
}

#[test]
fn wave_b1_heal_industrial_preset() {
    use cadio_model::commands::{HEAL, HealParams, validate_record};

    let legacy: HealParams = serde_json::from_value(serde_json::json!({ "id": "b1" })).unwrap();
    assert_eq!(legacy.preset, None);
    assert!(
        validate_record(
            HEAL,
            &serde_json::json!({ "id": "b1", "preset": "unknown" })
        )
        .is_err()
    );
    validate_record(
        HEAL,
        &serde_json::json!({ "id": "b1", "preset": "industrial" }),
    )
    .expect("industrial preset valid");

    let part = Part::new("hi")
        .box_("b", 12.0, 8.0, 3.0, 3.0)
        .heal_industrial("h", "b");
    let body = part.body().expect("heal_industrial builds");
    validate(&body).expect("heal_industrial validates");
    assert!((volume(&body) - 12.0 * 8.0 * 6.0).abs() < 1e-6);

    // Lift + eval roundtrip for `heal_industrial`.
    let doc = part.program(Unit::Millimetre);
    let lifted = lift_document(&doc);
    assert!(lifted.is_complete());
    let evaled = eval_rust_dsl(&lifted.source).expect("eval_rust_dsl heal_industrial");
    assert_eq!(evaled.document.program.len(), doc.program.len());
}

#[test]
fn wave_b1_class_a_concatenate_surfaces_and_fill_n_sided() {
    use cadio_model::commands::{CONCATENATE_SURFACES, FILL_N_SIDED, validate_record};
    use cadio_model::{BodyKind, NurbsCurve, NurbsSurface};

    // 1. Concatenate two planar NURBS patches along u: [0, 5] x [0, 4] and [5, 10] x [0, 4].
    let patch_a = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 4.0, 0.0)],
            vec![Point3::new(5.0, 0.0, 0.0), Point3::new(5.0, 4.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .unwrap();
    let patch_b = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(5.0, 0.0, 0.0), Point3::new(5.0, 4.0, 0.0)],
            vec![Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 4.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .unwrap();

    let sheet = Part::new("cat")
        .concatenate_surfaces("s", &[patch_a, patch_b], "G1")
        .body()
        .expect("concatenate_surfaces builds sheet");
    assert_eq!(sheet.kind, BodyKind::Sheet);
    validate(&sheet).expect("concatenated sheet validates");
    assert_complete_pcurves(&sheet, "cat");
    let tris = tessellate(&sheet, sheet.tolerance).expect("tessellate sheet");
    assert!(!tris.is_empty());
    assert!((area(&sheet) - 40.0).abs() < 1e-4, "area {}", area(&sheet));

    // Refusal: invalid continuity
    assert!(
        validate_record(
            CONCATENATE_SURFACES,
            &serde_json::json!({ "patches": [], "continuity": "G3" })
        )
        .is_err()
    );

    // 2. Fill a 4-sided square hole in XY plane with inward tangents.
    let line_curve = |a: Point3, b: Point3| {
        NurbsCurve::new(1, vec![a, b], vec![1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]).unwrap()
    };
    let p0 = Point3::new(0.0, 0.0, 0.0);
    let p1 = Point3::new(4.0, 0.0, 0.0);
    let p2 = Point3::new(4.0, 4.0, 0.0);
    let p3 = Point3::new(0.0, 4.0, 0.0);
    let curves = vec![
        line_curve(p0, p1),
        line_curve(p1, p2),
        line_curve(p2, p3),
        line_curve(p3, p0),
    ];
    let tangents = vec![
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
        [1.0, 0.0, 0.0],
    ];
    let filled = Part::new("fill")
        .fill_n_sided("f", &curves, &tangents)
        .body()
        .expect("fill_n_sided builds sheet");
    assert_eq!(filled.kind, BodyKind::Sheet);
    validate(&filled).expect("filled n-sided sheet validates");
    assert_complete_pcurves(&filled, "fill");
    let fill_tris = tessellate(&filled, filled.tolerance).expect("tessellate filled sheet");
    assert!(!fill_tris.is_empty());
    assert!(
        (area(&filled) - 16.0).abs() < 1e-2,
        "filled area {}",
        area(&filled)
    );

    // Refusal: fewer than 3 curves
    assert!(
        validate_record(
            FILL_N_SIDED,
            &serde_json::json!({ "curves": [], "tangents": [] })
        )
        .is_err()
    );
}

#[test]
fn wave_b1_exact_interference_in_rules() {
    let a = Part::new("a").box_("b", 10.0, 10.0, 5.0, 5.0);
    let b = Part::new("b").box_("b", 10.0, 10.0, 5.0, 5.0);
    let mut bodies = BTreeMap::new();
    bodies.insert("a".to_owned(), a.body().unwrap());
    bodies.insert("b".to_owned(), b.body().unwrap());
    let asm = Assembly::new("clash")
        .place("a", Placement::origin(), 1)
        .expect("place a")
        .place("b", Placement::at(mm(8.0), mm(0.0), mm(0.0)), 1)
        .expect("place b");
    let manifest = Manifest::parse("[project]\nunits = \"mm\"\n").expect("manifest");
    let ctx = Context::from_manifest(&manifest);
    let report = check_with_assembly(&[a, b], &bodies, &[], &ctx, &[asm]);
    let hit = report
        .findings
        .iter()
        .find(|f| f.kind == "hit" && f.subject == "interference")
        .expect("exact interference finding");
    assert_eq!(hit.outcome, cadio_design::Outcome::Failed);
    // Overlap is 2.0 * 10.0 * 10.0 = 200.0 mm³.
    assert!(
        hit.value.contains("200.0 mm³ (exact)"),
        "expected exact 200.0 mm³ finding, got: {}",
        hit.value
    );
}

#[test]
fn s1_partition_and_advanced_fillets_eval_and_lift_round_trip() {
    use cadio_design::{eval_rust_dsl, lift_document};
    use cadio_model::commands::{FilletRadiusLaw, PartitionKeepMode};

    let manifest = Manifest::parse("[project]\nunits = \"mm\"\n").expect("manifest");

    // 1. Part::partition builds a valid body and round-trips through lift -> eval_rust_dsl.
    let p_part = Part::new("part_box")
        .box_("a", 10.0, 10.0, 5.0, 5.0)
        .box_("b", 10.0, 10.0, 5.0, 5.0)
        .partition("p", ["a", "b"], PartitionKeepMode::AllVolumes);
    let body = p_part.body().expect("partition builds body");
    validate(&body).expect("partitioned body validates");

    let doc = cadio_design::emit(&[p_part], &manifest);
    let lifted = lift_document(&doc);
    assert!(
        lifted
            .source
            .contains(".partition(\"p\", [\"a\", \"b\"], PartitionKeepMode::AllVolumes)"),
        "unexpected lifted source:\n{}",
        lifted.source
    );
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted partition");
    assert_eq!(re_eval.document.program.len(), doc.program.len());
    assert_eq!(re_eval.document.program[2].params, doc.program[2].params);

    // 2. Part::fillet_chordal round-trips losslessly through lift -> eval_rust_dsl.
    let p_chordal = Part::new("chordal_box")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .fillet_chordal("fc", "b", [0], 2.0);
    let chordal_doc = cadio_design::emit(&[p_chordal], &manifest);
    let lifted_chordal = lift_document(&chordal_doc);
    assert!(
        lifted_chordal
            .source
            .contains(".fillet_chordal(\"fc\", \"b\", [0], 2.0)"),
        "unexpected lifted chordal:\n{}",
        lifted_chordal.source
    );
    let re_chordal = eval_rust_dsl(&lifted_chordal.source).expect("re-eval chordal");
    assert_eq!(
        re_chordal.document.program[1].params,
        chordal_doc.program[1].params
    );

    // 3. Part::fillet_variable_edges and Part::fillet_variable_law round-trip losslessly.
    let p_var_edges = Part::new("var_box")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .fillet_variable_edges(
            "fv",
            "b",
            [0, 1],
            FilletRadiusLaw::Smooth { r0: 1.0, r1: 2.5 },
        );
    let var_body = p_var_edges.body().expect("fillet_variable_edges builds");
    validate(&var_body).expect("variable edges body validates");
    let var_doc = cadio_design::emit(&[p_var_edges], &manifest);
    let lifted_var = lift_document(&var_doc);
    assert!(
        lifted_var
            .source
            .contains(".fillet_variable_edges(\"fv\", \"b\", [0, 1], FilletRadiusLaw::Smooth { r0: 1.0, r1: 2.5 })"),
        "unexpected lifted var edges:\n{}",
        lifted_var.source
    );
    let re_var = eval_rust_dsl(&lifted_var.source).expect("re-eval var edges");
    assert_eq!(re_var.document.program[1].params, var_doc.program[1].params);
}
