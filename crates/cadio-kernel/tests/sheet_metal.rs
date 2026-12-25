use std::f64::consts::PI;

use cadio_kernel::sheet_metal::{
    FlatSegment, bend_allowance, bend_deduction, build_sheet_metal_body, evaluate_sheet_metal,
    extract_bend_table, outside_setback, unfold_flat_pattern, validate_sheet_metal_body,
};
use cadio_kernel::{is_closed, mass, tessellate, validate};
use cadio_model::sheet_metal::{
    BendDirection, BendSpec, CornerReliefKind, CornerReliefSpec, SheetMetalModel,
};
use cadio_model::{NurbsSurface, Point3, SurfaceDef, Tolerance};

#[test]
fn l_bracket_90_deg_matches_closed_form_bend_allowance_and_validates_watertight() {
    let mut model = SheetMetalModel::new_rectangle(100.0, 50.0, 2.0);
    model.default_k_factor = 0.40;
    model.default_inside_radius_mm = 3.0;
    model.bends.push(BendSpec {
        id: "b1".to_owned(),
        parent_flange: "base".to_owned(),
        edge_selector: "pos_x".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 3.0,
        flange_length_mm: 40.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });

    let eval_a = evaluate_sheet_metal(&model, Tolerance::default()).expect("L-bracket builds");
    let eval_b = evaluate_sheet_metal(&model, Tolerance::default()).expect("deterministic rebuild");

    // K0 byte-identical topology & flat-pattern determinism.
    assert_eq!(
        eval_a.body, eval_b.body,
        "3D B-Rep must be K0-deterministic"
    );
    assert_eq!(
        eval_a.flat_pattern, eval_b.flat_pattern,
        "2D flat pattern must be K0-deterministic"
    );

    // 3D solid validation & watertight tessellation.
    validate::validate(&eval_a.body).expect("folded 3D solid validates");
    let tris = tessellate(&eval_a.body, Tolerance::default()).expect("tessellate L-bracket");
    assert!(
        is_closed(&tris),
        "L-bracket triangle mesh must be watertight"
    );

    // Exact cylindrical inner (R = 3.0) and outer (R = 5.0) bend faces.
    let mut cyl_radii: Vec<f64> = eval_a
        .body
        .surfaces
        .iter()
        .filter_map(|s| match s {
            SurfaceDef::Cylinder { radius, .. } => Some(*radius),
            _ => None,
        })
        .collect();
    cyl_radii.sort_by(f64::total_cmp);
    assert_eq!(
        cyl_radii.len(),
        2,
        "must have exact inner and outer bend cylinders"
    );
    assert!((cyl_radii[0] - 3.0).abs() < 1e-12, "inner radius = 3.0 mm");
    assert!((cyl_radii[1] - 5.0).abs() < 1e-12, "outer radius = 5.0 mm");

    // Exact closed-form 3D solid volume:
    // base flat (95*50*2) + bend annulus ((pi/4)*(25-9)*50) + child flat (35*50*2) = 13000 + 200*pi.
    let expected_vol = 13_000.0 + 200.0 * PI;
    let actual_vol = mass::volume(&eval_a.body);
    assert!(
        (actual_vol - expected_vol).abs() < 1e-4,
        "volume mismatch: actual={actual_vol}, expected={expected_vol}"
    );

    // Exact closed-form K-factor bend allowance, bend deduction, and unfolded length.
    let expected_ossb = 5.0;
    let expected_ba = (PI / 2.0) * (3.0 + 0.40 * 2.0); // 5.969026041820607
    let expected_bd = 2.0 * expected_ossb - expected_ba; // 4.030973958179393
    let expected_unfolded_len = (100.0 - 5.0) + expected_ba + (40.0 - 5.0); // 135.96902604...

    assert!((outside_setback(90.0, 3.0, 2.0) - expected_ossb).abs() < 1e-12);
    assert!((bend_allowance(90.0, 3.0, 2.0, 0.40) - expected_ba).abs() < 1e-12);
    assert!((bend_deduction(90.0, 3.0, 2.0, 0.40) - expected_bd).abs() < 1e-12);

    let flat = &eval_a.flat_pattern;
    assert!(
        (flat.width_mm() - expected_unfolded_len).abs() < 1e-4,
        "unfolded length mismatch: actual={}, expected={expected_unfolded_len}",
        flat.width_mm()
    );
    assert!((flat.height_mm() - 50.0).abs() < 1e-6);
    assert!((flat.unfolded_area_mm2 - expected_unfolded_len * 50.0).abs() < 1e-4);

    assert_eq!(flat.bend_table.len(), 1);
    let row = &flat.bend_table[0];
    assert_eq!(row.bend_id, "b1");
    assert_eq!(row.direction, BendDirection::Up);
    assert_eq!(row.layer, "BEND_UP");
    assert!((row.outside_setback_mm - expected_ossb).abs() < 1e-9);
    assert!((row.bend_allowance_mm - expected_ba).abs() < 1e-9);
    assert!((row.bend_deduction_mm - expected_bd).abs() < 1e-9);
    let expected_cl_x = 45.0 + 0.5 * expected_ba;
    assert!((row.centerline_start[0] - expected_cl_x).abs() < 1e-9);
    assert!((row.centerline_end[0] - expected_cl_x).abs() < 1e-9);
    assert!((row.centerline_start[1] - (-25.0)).abs() < 1e-9);
    assert!((row.centerline_end[1] - 25.0).abs() < 1e-9);
}

#[test]
fn u_channel_and_non_90_sharp_bends_validate_and_match_closed_form() {
    // 1. Symmetric U-channel: 100x50 base, two opposing 90 deg Up flanges of length 40.
    let mut u = SheetMetalModel::new_rectangle(100.0, 50.0, 2.0);
    u.default_inside_radius_mm = 3.0;
    u.default_k_factor = 0.40;
    for (id, edge) in [("left", "neg_x"), ("right", "pos_x")] {
        u.bends.push(BendSpec {
            id: id.to_owned(),
            parent_flange: "base".to_owned(),
            edge_selector: edge.to_owned(),
            angle_deg: 90.0,
            inside_radius_mm: 3.0,
            flange_length_mm: 40.0,
            k_factor: 0.40,
            direction: BendDirection::Up,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: None,
        });
    }
    let u_eval = evaluate_sheet_metal(&u, Tolerance::default()).expect("U-channel builds");
    validate::validate(&u_eval.body).expect("U-channel validates");
    let u_tris = tessellate(&u_eval.body, Tolerance::default()).expect("tessellate U-channel");
    assert!(is_closed(&u_tris));
    let ba = bend_allowance(90.0, 3.0, 2.0, 0.40);
    let expected_u_span = (100.0 - 10.0) + 2.0 * ba + 2.0 * (40.0 - 5.0);
    assert!(
        (u_eval.flat_pattern.width_mm() - expected_u_span).abs() < 1e-4,
        "U-channel span mismatch: {} vs {expected_u_span}",
        u_eval.flat_pattern.width_mm()
    );

    // 2. Acute 45 deg and obtuse 135 deg bends + sharp R_i = 0.0 bend.
    for (angle_deg, r_i) in [(45.0, 2.0), (135.0, 2.5), (90.0, 0.0)] {
        let mut m = SheetMetalModel::new_rectangle(80.0, 40.0, 2.0);
        m.bends.push(BendSpec {
            id: "b1".to_owned(),
            parent_flange: "base".to_owned(),
            edge_selector: "pos_x".to_owned(),
            angle_deg,
            inside_radius_mm: r_i,
            flange_length_mm: 35.0,
            k_factor: 0.42,
            direction: BendDirection::Up,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: None,
        });
        let eval = evaluate_sheet_metal(&m, Tolerance::default())
            .unwrap_or_else(|e| panic!("angle={angle_deg}, r_i={r_i} failed: {e}"));
        validate::validate(&eval.body).expect("validates");
        let tris = tessellate(&eval.body, Tolerance::default()).expect("tessellate");
        assert!(
            is_closed(&tris),
            "mesh closed for angle={angle_deg}, r_i={r_i}"
        );
        let bd = bend_deduction(angle_deg, r_i, 2.0, 0.42);
        let expected_span = 80.0 + 35.0 - bd;
        assert!(
            (eval.flat_pattern.width_mm() - expected_span).abs() < 1e-4,
            "span mismatch for angle={angle_deg}, r_i={r_i}: {} vs {expected_span}",
            eval.flat_pattern.width_mm()
        );
    }
}

#[test]
fn adjacent_perpendicular_flanges_with_corner_reliefs_and_z_bend_separate_layers() {
    for relief_kind in [
        CornerReliefKind::Rectangular,
        CornerReliefKind::Obround,
        CornerReliefKind::Tear,
    ] {
        let relief = CornerReliefSpec::new(relief_kind, 2.5, 4.0);
        let mut model = SheetMetalModel::new_rectangle(100.0, 60.0, 2.0);
        model.default_inside_radius_mm = 3.0;
        model.default_k_factor = 0.40;
        model.bends.push(BendSpec {
            id: "b1_east".to_owned(),
            parent_flange: "base".to_owned(),
            edge_selector: "pos_x".to_owned(),
            angle_deg: 90.0,
            inside_radius_mm: 3.0,
            flange_length_mm: 35.0,
            k_factor: 0.40,
            direction: BendDirection::Up,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: Some(relief),
        });
        model.bends.push(BendSpec {
            id: "b2_north".to_owned(),
            parent_flange: "base".to_owned(),
            edge_selector: "pos_y".to_owned(),
            angle_deg: 90.0,
            inside_radius_mm: 3.0,
            flange_length_mm: 35.0,
            k_factor: 0.40,
            direction: BendDirection::Up,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: Some(relief),
        });
        // Third opposite-direction Down flange forming a Z-bend on b1_east's outer edge!
        model.bends.push(BendSpec {
            id: "b3_z_return".to_owned(),
            parent_flange: "b1_east".to_owned(),
            edge_selector: "outer".to_owned(),
            angle_deg: 90.0,
            inside_radius_mm: 3.0,
            flange_length_mm: 25.0,
            k_factor: 0.40,
            direction: BendDirection::Down,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: None,
        });

        let eval = evaluate_sheet_metal(&model, Tolerance::default())
            .unwrap_or_else(|e| panic!("relief={relief_kind:?} failed: {e}"));
        validate::validate(&eval.body).expect("3D solid validates");
        let tris = tessellate(&eval.body, Tolerance::default()).expect("tessellate");
        assert!(is_closed(&tris), "mesh watertight for {relief_kind:?}");

        let flat = &eval.flat_pattern;
        assert!(
            !flat.relief_contours.is_empty(),
            "explicit relief contours must be emitted for {relief_kind:?}"
        );
        if relief_kind == CornerReliefKind::Obround {
            let has_arc = flat
                .outer_contour
                .iter()
                .any(|s| matches!(s, FlatSegment::Arc { .. }));
            assert!(
                has_arc,
                "Obround corner relief must emit circular ARC segments"
            );
        }

        // Verify deterministic bend-ID sorting and distinct BEND_UP / BEND_DOWN layers.
        let table = extract_bend_table(&model).expect("extract bend table");
        assert_eq!(table.len(), 3);
        assert_eq!(table[0].bend_id, "b1_east");
        assert_eq!(table[1].bend_id, "b2_north");
        assert_eq!(table[2].bend_id, "b3_z_return");
        assert_eq!(table[0].layer, "BEND_UP");
        assert_eq!(table[1].layer, "BEND_UP");
        assert_eq!(table[2].layer, "BEND_DOWN");
        assert_eq!(table[2].direction, BendDirection::Down);

        // Verify Z-bend total flat X span = 100 + 35 + 25 - 2*BD!
        let bd = bend_deduction(90.0, 3.0, 2.0, 0.40);
        let expected_x_span = 100.0 + 35.0 + 25.0 - 2.0 * bd;
        assert!(
            (flat.width_mm() - expected_x_span).abs() < 1e-4,
            "Z-bend X span mismatch for {relief_kind:?}: {} vs {expected_x_span}",
            flat.width_mm()
        );
    }
}

#[test]
fn base_flange_with_interior_hole_and_partial_width_tab_validates() {
    let mut model = SheetMetalModel::new_rectangle(100.0, 60.0, 2.0);
    // Square 10x10 mounting hole centered at (0, 0).
    model
        .base
        .holes
        .push(vec![[-5.0, -5.0], [-5.0, 5.0], [5.0, 5.0], [5.0, -5.0]]);
    model.bends.push(BendSpec {
        id: "tab".to_owned(),
        parent_flange: "base".to_owned(),
        edge_selector: "pos_x".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 25.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 15.0,
        end_offset_mm: 15.0,
        relief: Some(CornerReliefSpec::new(
            CornerReliefKind::Rectangular,
            2.0,
            4.0,
        )),
    });

    let eval = evaluate_sheet_metal(&model, Tolerance::default()).expect("holed tabbed bracket");
    validate::validate(&eval.body).expect("holed bracket validates");
    let tris = tessellate(&eval.body, Tolerance::default()).expect("tessellate");
    assert!(is_closed(&tris));
    assert_eq!(eval.flat_pattern.holes.len(), 1);
    assert!(eval.flat_pattern.unfolded_area_mm2 > 5000.0);
}

#[test]
fn non_developable_bodies_invalid_params_and_colliding_flanges_refuse_explicitly() {
    // 1. Sphere (doubly curved non-developable)
    let mut sphere = cadio_kernel::extrude(
        &cadio_model::Profile::rectangle(20.0, 20.0),
        cadio_kernel::Limit::offset(5.0),
        cadio_kernel::Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("base box");
    sphere.surfaces[0] = SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), 15.0);
    let err = validate_sheet_metal_body(&sphere).expect_err("sphere must refuse");
    assert!(
        err.to_string().contains("non-developable") && err.to_string().contains("spherical"),
        "unexpected sphere refusal: {err}"
    );

    // 2. Torus (doubly curved non-developable)
    let torus = cadio_kernel::torus(20.0, 5.0, Tolerance::default()).expect("torus");
    let err = validate_sheet_metal_body(&torus).expect_err("torus must refuse");
    assert!(
        err.to_string().contains("non-developable") && err.to_string().contains("toroidal"),
        "unexpected torus refusal: {err}"
    );

    // 3. Doubly curved NURBS saddle surface
    let saddle = NurbsSurface::new(
        2,
        2,
        vec![
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 10.0, 0.0),
                Point3::new(0.0, 20.0, 4.0),
            ],
            vec![
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(10.0, 10.0, 2.0),
                Point3::new(10.0, 20.0, 0.0),
            ],
            vec![
                Point3::new(20.0, 0.0, 4.0),
                Point3::new(20.0, 10.0, 0.0),
                Point3::new(20.0, 20.0, -4.0),
            ],
        ],
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("saddle NURBS");
    let mut saddle_body = cadio_kernel::extrude(
        &cadio_model::Profile::rectangle(20.0, 20.0),
        cadio_kernel::Limit::offset(1.0),
        cadio_kernel::Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("box");
    saddle_body.surfaces[0] = SurfaceDef::nurbs(saddle);
    let err = validate_sheet_metal_body(&saddle_body).expect_err("saddle NURBS must refuse");
    assert!(
        err.to_string().contains("NURBS") || err.to_string().contains("non-developable"),
        "unexpected NURBS refusal: {err}"
    );

    // 4. Invalid parameters: t <= 0, K <= 0, K > 1, angle == 0, angle >= 180, negative radius.
    let bad_t = SheetMetalModel::new_rectangle(50.0, 50.0, -1.0);
    assert!(unfold_flat_pattern(&bad_t).is_err());

    let mut bad_k0 = SheetMetalModel::new_rectangle(50.0, 50.0, 2.0);
    bad_k0.default_k_factor = 0.0;
    assert!(unfold_flat_pattern(&bad_k0).is_err());

    let mut bad_k2 = SheetMetalModel::new_rectangle(50.0, 50.0, 2.0);
    bad_k2.default_k_factor = 1.05;
    assert!(unfold_flat_pattern(&bad_k2).is_err());

    for (angle, radius) in [(0.0, 2.0), (-90.0, 2.0), (180.0, 2.0), (90.0, -1.0)] {
        let mut m = SheetMetalModel::new_rectangle(80.0, 40.0, 2.0);
        m.bends.push(BendSpec {
            id: "b1".to_owned(),
            parent_flange: "base".to_owned(),
            edge_selector: "pos_x".to_owned(),
            angle_deg: angle,
            inside_radius_mm: radius,
            flange_length_mm: 20.0,
            k_factor: 0.40,
            direction: BendDirection::Up,
            start_offset_mm: 0.0,
            end_offset_mm: 0.0,
            relief: None,
        });
        assert!(
            unfold_flat_pattern(&m).is_err(),
            "expected refusal for angle={angle}, radius={radius}"
        );
    }

    // 5. 2D flat-pattern self-intersection naming colliding flange IDs!
    // Base 60x60 -> flange_a on pos_x -> flange_b on flange_a's start_side (-Y) ->
    // flange_c on flange_b's start_side (-X) unfolds directly into flange_d on base's neg_y!
    let mut flat_collide = SheetMetalModel::new_rectangle(60.0, 60.0, 2.0);
    flat_collide.bends.push(BendSpec {
        id: "flange_a".to_owned(),
        parent_flange: "base".to_owned(),
        edge_selector: "pos_x".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 25.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });
    flat_collide.bends.push(BendSpec {
        id: "flange_b".to_owned(),
        parent_flange: "flange_a".to_owned(),
        edge_selector: "start_side".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 25.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });
    flat_collide.bends.push(BendSpec {
        id: "flange_c".to_owned(),
        parent_flange: "flange_b".to_owned(),
        edge_selector: "start_side".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 25.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });
    flat_collide.bends.push(BendSpec {
        id: "flange_d".to_owned(),
        parent_flange: "base".to_owned(),
        edge_selector: "neg_y".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 30.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: Some(CornerReliefSpec::new(
            CornerReliefKind::Rectangular,
            2.0,
            2.0,
        )),
    });
    let err = unfold_flat_pattern(&flat_collide)
        .expect_err("overlapping unfolded flanges must refuse explicitly");
    let msg = err.to_string();
    assert!(
        msg.contains("self-intersection")
            && msg.contains("flange_c")
            && (msg.contains("base") || msg.contains("flange_d")),
        "refusal must name colliding flange IDs, got: {msg}"
    );

    // 6. 3D folded collision: narrow U-channel (base width 30) with two opposing Up walls (len 25)
    //    and two opposing inward Up return flanges (len 20 each => 20 + 20 > 30!).
    let mut collide_3d = SheetMetalModel::new_rectangle(30.0, 40.0, 2.0);
    collide_3d.bends.push(BendSpec {
        id: "left_wall".to_owned(),
        parent_flange: "base".to_owned(),
        edge_selector: "neg_x".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 25.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });
    collide_3d.bends.push(BendSpec {
        id: "right_wall".to_owned(),
        parent_flange: "base".to_owned(),
        edge_selector: "pos_x".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 25.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });
    collide_3d.bends.push(BendSpec {
        id: "left_lip".to_owned(),
        parent_flange: "left_wall".to_owned(),
        edge_selector: "outer".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 20.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });
    collide_3d.bends.push(BendSpec {
        id: "right_lip".to_owned(),
        parent_flange: "right_wall".to_owned(),
        edge_selector: "outer".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 2.0,
        flange_length_mm: 20.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });
    let err_3d = build_sheet_metal_body(&collide_3d, Tolerance::default())
        .expect_err("colliding 3D return lips must refuse");
    let msg_3d = err_3d.to_string();
    assert!(
        msg_3d.contains("self-intersection")
            && msg_3d.contains("left_lip")
            && msg_3d.contains("right_lip"),
        "3D refusal must name colliding flange IDs, got: {msg_3d}"
    );
}
