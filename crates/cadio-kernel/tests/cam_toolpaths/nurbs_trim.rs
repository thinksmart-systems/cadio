use cadio_kernel::cam::{CamRequest, generate_toolpath};
use cadio_kernel::{BooleanOperation, Limit, extrude_on};
use cadio_model::{
    Body, BodyKind, CamOperation, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, FaceId, Loop,
    NurbsCurve, NurbsSurface, Plane, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, ToolSpec, ToolpathMove, Unit, Vector3, Vertex,
};

#[test]
fn ball_end_3axis_respects_nurbs_outer_and_internal_hole_trims() {
    let tol = Tolerance::default();
    // Build a closed solid prism `[0, 20] x [0, 20]` (`z_bot = 0`) topped by a gently domed
    // bicubic NURBS patch `z(u, v) = 10 + 1.2 * sin(pi*u) * sin(pi*v)`.
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let mut ctrl = Vec::with_capacity(4);
    for i in 0..4 {
        let x = 20.0 * (i as f64 / 3.0);
        let mut row = Vec::with_capacity(4);
        for j in 0..4 {
            let y = 20.0 * (j as f64 / 3.0);
            let bump = if (i == 1 || i == 2) && (j == 1 || j == 2) {
                1.2
            } else {
                0.0
            };
            row.push(Point3::new(x, y, 10.0 + bump));
        }
        ctrl.push(row);
    }
    let top_patch = NurbsSurface::new(3, 3, ctrl, vec![vec![1.0; 4]; 4], knots.clone(), knots)
        .expect("domed NURBS top patch");

    let mut next_id = 1u64;
    let mut alloc_id = || -> EntityId {
        let id = EntityId::new(next_id);
        next_id += 1;
        id
    };
    let p_b = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
        Point3::new(20.0, 20.0, 0.0),
        Point3::new(0.0, 20.0, 0.0),
    ];
    let p_t = [
        top_patch.control[0][0],
        top_patch.control[3][0],
        top_patch.control[3][3],
        top_patch.control[0][3],
    ];
    let vb: Vec<EntityId> = (0..4).map(|_| alloc_id()).collect();
    let vt: Vec<EntityId> = (0..4).map(|_| alloc_id()).collect();
    let vertices: Vec<Vertex> = (0..4)
        .map(|i| Vertex {
            id: vb[i],
            point: p_b[i],
            tolerance: tol,
        })
        .chain((0..4).map(|i| Vertex {
            id: vt[i],
            point: p_t[i],
            tolerance: tol,
        }))
        .collect();

    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut add_edge = |curve: CurveDef, v0: EntityId, v1: EntityId| -> EntityId {
        let cref = CurveRef(curves.len());
        curves.push(curve);
        let id = alloc_id();
        edges.push(Edge {
            id,
            curve: cref,
            vertices: [v0, v1],
            tolerance: tol,
        });
        id
    };
    let eb: Vec<EntityId> = (0..4)
        .map(|i| {
            add_edge(
                CurveDef::line(p_b[i], p_b[(i + 1) % 4]),
                vb[i],
                vb[(i + 1) % 4],
            )
        })
        .collect();
    let ev: Vec<EntityId> = (0..4)
        .map(|i| add_edge(CurveDef::line(p_b[i], p_t[i]), vb[i], vt[i]))
        .collect();
    let mk_edge_nurbs = |pts: Vec<Point3>| {
        CurveDef::Nurbs(
            NurbsCurve::new(
                3,
                pts,
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .expect("boundary NURBS"),
        )
    };
    let et = [
        add_edge(
            mk_edge_nurbs((0..4).map(|i| top_patch.control[i][0]).collect()),
            vt[0],
            vt[1],
        ),
        add_edge(
            mk_edge_nurbs((0..4).map(|j| top_patch.control[3][j]).collect()),
            vt[1],
            vt[2],
        ),
        add_edge(
            mk_edge_nurbs((0..4).rev().map(|i| top_patch.control[i][3]).collect()),
            vt[2],
            vt[3],
        ),
        add_edge(
            mk_edge_nurbs((0..4).rev().map(|j| top_patch.control[0][j]).collect()),
            vt[3],
            vt[0],
        ),
    ];
    let surfaces = vec![
        SurfaceDef::Plane {
            origin: p_b[0],
            normal: Vector3::new(0.0, 0.0, -1.0),
        },
        SurfaceDef::Nurbs(Box::new(top_patch)),
        SurfaceDef::Plane {
            origin: p_b[0],
            normal: Vector3::new(0.0, -1.0, 0.0),
        },
        SurfaceDef::Plane {
            origin: p_b[1],
            normal: Vector3::new(1.0, 0.0, 0.0),
        },
        SurfaceDef::Plane {
            origin: p_b[2],
            normal: Vector3::new(0.0, 1.0, 0.0),
        },
        SurfaceDef::Plane {
            origin: p_b[3],
            normal: Vector3::new(-1.0, 0.0, 0.0),
        },
    ];
    let mk_loop = |items: &[(EntityId, Sense)]| Loop {
        internal: false,
        split: None,
        coedges: items
            .iter()
            .map(|&(edge, sense)| Coedge {
                edge,
                sense,
                pcurve: None,
            })
            .collect(),
    };
    let faces = vec![
        Face {
            id: alloc_id(),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            domain: None,
            tolerance: tol,
            loops: vec![mk_loop(&[
                (eb[3], Sense::Reversed),
                (eb[2], Sense::Reversed),
                (eb[1], Sense::Reversed),
                (eb[0], Sense::Reversed),
            ])],
        },
        Face {
            id: alloc_id(),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            domain: None,
            tolerance: tol,
            loops: vec![mk_loop(&[
                (et[0], Sense::Forward),
                (et[1], Sense::Forward),
                (et[2], Sense::Forward),
                (et[3], Sense::Forward),
            ])],
        },
        Face {
            id: alloc_id(),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            domain: None,
            tolerance: tol,
            loops: vec![mk_loop(&[
                (eb[0], Sense::Forward),
                (ev[1], Sense::Forward),
                (et[0], Sense::Reversed),
                (ev[0], Sense::Reversed),
            ])],
        },
        Face {
            id: alloc_id(),
            surface: SurfaceRef(3),
            sense: Sense::Forward,
            domain: None,
            tolerance: tol,
            loops: vec![mk_loop(&[
                (eb[1], Sense::Forward),
                (ev[2], Sense::Forward),
                (et[1], Sense::Reversed),
                (ev[1], Sense::Reversed),
            ])],
        },
        Face {
            id: alloc_id(),
            surface: SurfaceRef(4),
            sense: Sense::Forward,
            domain: None,
            tolerance: tol,
            loops: vec![mk_loop(&[
                (eb[2], Sense::Forward),
                (ev[3], Sense::Forward),
                (et[2], Sense::Reversed),
                (ev[2], Sense::Reversed),
            ])],
        },
        Face {
            id: alloc_id(),
            surface: SurfaceRef(5),
            sense: Sense::Forward,
            domain: None,
            tolerance: tol,
            loops: vec![mk_loop(&[
                (eb[3], Sense::Forward),
                (ev[0], Sense::Forward),
                (et[3], Sense::Reversed),
                (ev[3], Sense::Reversed),
            ])],
        },
    ];
    let mut slab = Body {
        id: alloc_id(),
        kind: BodyKind::Solid,
        tolerance: tol,
        vertices,
        surfaces,
        curves,
        edges,
        shells: vec![Shell {
            boundary: None,
            faces,
        }],
        sweep: None,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut slab);

    let find_nurbs_face = |b: &Body| -> FaceId {
        b.shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| matches!(b.surfaces.get(f.surface.0), Some(SurfaceDef::Nurbs(_))))
            .expect("NURBS face")
            .face_id()
    };

    // 1. Cut an internal `R = 3.0 mm` through-hole centered at `(10, 10)` through the NURBS top!
    let bore_plug = extrude_on(
        &Profile::circle(3.0),
        Plane::new(
            Point3::new(10.0, 10.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("hole plug");
    let holed_nurbs = cadio_kernel::solid_boolean::combine_bodies(
        &slab,
        &bore_plug,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut internal hole into sculpted NURBS slab");
    let holed_face = find_nurbs_face(&holed_nurbs);

    let ball4 = ToolSpec::ball_end_mill(2, 4.0, 20.0, 16_000.0, 1_000.0, 250.0);
    let tp_holed = generate_toolpath(
        &holed_nurbs,
        &CamRequest {
            id: "nurbs_hole_ball".to_owned(),
            name: "Holed NURBS Finish".to_owned(),
            body_id: "b_nh".to_owned(),
            tool: ball4.clone(),
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![holed_face.value()],
                target_scallop_mm: 0.02,
                step_along_mm: 1.5,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("BallEnd3Axis on holed NURBS face must succeed");
    assert_eq!(tp_holed.verification.gouge_count, 0);
    assert!(
        tp_holed.verification.max_measured_scallop_mm.unwrap() <= 0.02,
        "holed NURBS measured scallop must stay <= 0.02 mm"
    );
    // Every cutting move endpoint MUST stay outside the removed internal hole `(10, 10), R = 3.0`!
    for mv in &tp_holed.moves {
        if let ToolpathMove::Linear { to, .. } = mv {
            let r_from_hole = (to[0] - 10.0).hypot(to[1] - 10.0);
            assert!(
                r_from_hole >= 2.85,
                "BallEnd3Axis emitted cutting move inside NURBS internal hole at ({:.3}, {:.3}), r={r_from_hole:.3} < 3.0",
                to[0],
                to[1]
            );
        }
    }

    // 2. Trim away the right half `x in [12, 22]` via boolean Removal -> outer loop now ends at
    //    `x = 12` while the underlying NURBS carrier still spans `[0, 20]`!
    let trim_cutter = extrude_on(
        &Profile::rectangle(10.0, 24.0),
        Plane::new(
            Point3::new(17.0, 10.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("outer trim cutter");
    let trimmed_nurbs = cadio_kernel::solid_boolean::combine_bodies(
        &slab,
        &trim_cutter,
        BooleanOperation::Removal,
        tol,
    )
    .expect("trim right half of sculpted NURBS slab");
    let trimmed_face = find_nurbs_face(&trimmed_nurbs);
    let tp_trimmed = generate_toolpath(
        &trimmed_nurbs,
        &CamRequest {
            id: "nurbs_outer_trim".to_owned(),
            name: "Outer Trimmed NURBS Finish".to_owned(),
            body_id: "b_nt".to_owned(),
            tool: ball4,
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![trimmed_face.value()],
                target_scallop_mm: 0.02,
                step_along_mm: 1.5,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("BallEnd3Axis on outer-trimmed NURBS face must succeed");
    assert_eq!(tp_trimmed.verification.gouge_count, 0);
    for mv in &tp_trimmed.moves {
        if let ToolpathMove::Linear { to, .. } = mv {
            assert!(
                to[0] <= 12.15,
                "BallEnd3Axis leaked onto discarded NURBS carrier past x=12 trim at x={:.3}",
                to[0]
            );
        }
    }

    // 3. Narrow internal hole (`R = 1.0 mm`, diameter `2.0 mm`) with coarse `step_along_mm = 6.0 mm`
    //    (3x wider than the hole!): stations straddle the hole without landing inside it, yet
    //    `BallEnd3Axis` MUST split each straddling pass and retract to `clear_z` so ZERO cutting
    //    linear segments bridge across the excluded hole interior!
    let narrow_plug = extrude_on(
        &Profile::circle(1.0),
        Plane::new(
            Point3::new(10.0, 10.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("narrow hole plug");
    let narrow_holed_nurbs = cadio_kernel::solid_boolean::combine_bodies(
        &slab,
        &narrow_plug,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut narrow 2 mm hole into sculpted NURBS slab");
    let narrow_face = find_nurbs_face(&narrow_holed_nurbs);
    let tp_narrow = generate_toolpath(
        &narrow_holed_nurbs,
        &CamRequest {
            id: "nurbs_narrow_hole".to_owned(),
            name: "Narrow Hole NURBS Finish".to_owned(),
            body_id: "b_nn".to_owned(),
            tool: ToolSpec::ball_end_mill(2, 4.0, 20.0, 16_000.0, 1_000.0, 250.0),
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![narrow_face.value()],
                target_scallop_mm: 0.02,
                step_along_mm: 6.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("BallEnd3Axis on narrow-holed NURBS face must succeed");
    assert_eq!(tp_narrow.verification.gouge_count, 0);

    let mut retract_count_near_hole = 0usize;
    let mut prev_pos: Option<[f64; 3]> = None;
    for mv in &tp_narrow.moves {
        match *mv {
            ToolpathMove::Rapid { to } => {
                if let Some(p) = prev_pos
                    && to[2] > 18.0
                    && (p[1] - 10.0).abs() <= 1.2
                {
                    retract_count_near_hole += 1;
                }
                prev_pos = Some(to);
            }
            ToolpathMove::Linear { to, .. } => {
                if let Some(p) = prev_pos {
                    // Ignore vertical plunge moves coming down from clear_z.
                    if p[2] < 18.0 && to[2] < 18.0 {
                        let dx = to[0] - p[0];
                        let dy = to[1] - p[1];
                        let len_sq = dx * dx + dy * dy;
                        let t = if len_sq <= 1e-18 {
                            0.0
                        } else {
                            (((10.0 - p[0]) * dx + (10.0 - p[1]) * dy) / len_sq).clamp(0.0, 1.0)
                        };
                        let cx = p[0] + t * dx;
                        let cy = p[1] + t * dy;
                        let dist_to_hole_center = (cx - 10.0).hypot(cy - 10.0);
                        assert!(
                            dist_to_hole_center >= 0.85,
                            "cutting segment ({:.3},{:.3})->({:.3},{:.3}) bridged across narrow R=1.0 mm hole (min dist {dist_to_hole_center:.3} mm)",
                            p[0],
                            p[1],
                            to[0],
                            to[1]
                        );
                    }
                }
                prev_pos = Some(to);
            }
            _ => prev_pos = None,
        }
    }
    assert!(
        retract_count_near_hole >= 1,
        "passes straddling the narrow R=1.0 mm hole must retract safely to clear_z"
    );

    // 4. Tight `safe_z_mm = 0.1 mm` clearance on the holed domed NURBS slab (boundary Z = 10.0,
    //    dome interior apex Z = 10.675) MUST compute `clear_z` above the dome apex (`>= 10.775`),
    //    not `10.1`, AND a colliding rapid move at `Z = 10.1` across the dome MUST be refused!
    let tp_tight_clear = generate_toolpath(
        &holed_nurbs,
        &CamRequest {
            id: "nurbs_tight_clear".to_owned(),
            name: "Domed NURBS 0.1mm Clearance".to_owned(),
            body_id: "b_ntc".to_owned(),
            tool: ToolSpec::ball_end_mill(2, 4.0, 20.0, 16_000.0, 1_000.0, 250.0),
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![holed_face.value()],
                target_scallop_mm: 0.02,
                step_along_mm: 2.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 0.1,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("BallEnd3Axis on domed NURBS with safe_z_mm = 0.1 must clear dome apex cleanly");
    assert_eq!(tp_tight_clear.verification.gouge_count, 0);
    let mut rapid_count = 0usize;
    for mv in &tp_tight_clear.moves {
        if let ToolpathMove::Rapid { to } = mv {
            rapid_count += 1;
            assert!(
                to[2] >= 10.77,
                "rapid retract/traverse z={:.4} must sit >= 0.1 mm above domed NURBS apex (10.675 mm)",
                to[2]
            );
        }
    }
    assert!(rapid_count >= 2, "expected safe rapid retracts above dome");

    // Verify a synthetic rapid traverse slicing across the Z=10.675 dome at Z=10.1 is refused!
    let mut colliding_rapid = tp_tight_clear.clone();
    colliding_rapid.moves = vec![
        ToolpathMove::Rapid {
            to: [2.0, 10.0, 10.1],
        },
        ToolpathMove::Rapid {
            to: [18.0, 10.0, 10.1],
        },
    ];
    let rapid_err = cadio_kernel::cam::verify_toolpath(&slab, &colliding_rapid, 0.005)
        .expect_err("rapid traverse slicing across domed NURBS interior at Z=10.1 must refuse");
    assert!(
        matches!(rapid_err, cadio_kernel::cam::CamError::GougeDetected { .. }),
        "expected GougeDetected for colliding rapid across dome, got {rapid_err:?}"
    );

    // 5. Flat 24 x 24 x 10 mm block (`x,y in [0, 24]`) with narrow R = 1.0 mm hole at `(10.0, 12.0)`
    //    (hole X-span `[9, 11]`) and `step_along_mm = 6.0` -> stations land at `x = 0, 6, 12, 18, 24`,
    //    so BOTH endpoints AND the exact midpoint (`x = 9.0`) miss the hole interior! Only exact
    //    UV rim-crossing detection splits the pass and retracts safely over `clear_z`.
    let flat_stock = extrude_on(
        &Profile::rectangle(24.0, 24.0),
        Plane::new(
            Point3::new(12.0, 12.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("flat 24x24 stock");
    let flat_plug = extrude_on(
        &Profile::circle(1.0),
        Plane::new(
            Point3::new(10.0, 12.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("flat narrow hole plug");
    let flat_holed = cadio_kernel::solid_boolean::combine_bodies(
        &flat_stock,
        &flat_plug,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut narrow hole in flat stock");
    let flat_top = flat_holed
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                flat_holed.surfaces.get(f.surface.0),
                Some(SurfaceDef::Plane { origin, normal })
                    if (origin.z - 10.0).abs() < 0.25
                        && (match f.sense { Sense::Forward => normal.z, Sense::Reversed => -normal.z }) > 0.999
            )
        })
        .expect("flat top face")
        .face_id();

    let tp_flat_narrow = generate_toolpath(
        &flat_holed,
        &CamRequest {
            id: "flat_narrow_hole".to_owned(),
            name: "Flat Narrow Hole Finish".to_owned(),
            body_id: "b_fn".to_owned(),
            tool: ToolSpec::ball_end_mill(2, 4.0, 20.0, 16_000.0, 1_000.0, 250.0),
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![flat_top.value()],
                target_scallop_mm: 0.02,
                step_along_mm: 6.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("BallEnd3Axis on flat narrow-holed face must succeed");
    assert_eq!(tp_flat_narrow.verification.gouge_count, 0);

    let mut flat_retract_near_hole = 0usize;
    let mut prev_flat: Option<[f64; 3]> = None;
    for mv in &tp_flat_narrow.moves {
        match *mv {
            ToolpathMove::Rapid { to } => {
                if let Some(p) = prev_flat
                    && to[2] > 18.0
                    && ((p[0] - 10.0).abs() <= 4.5 || (p[1] - 12.0).abs() <= 1.2)
                {
                    flat_retract_near_hole += 1;
                }
                prev_flat = Some(to);
            }
            ToolpathMove::Linear { to, .. } => {
                if let Some(p) = prev_flat
                    && p[2] < 18.0
                    && to[2] < 18.0
                {
                    let dx = to[0] - p[0];
                    let dy = to[1] - p[1];
                    let len_sq = dx * dx + dy * dy;
                    let t = if len_sq <= 1e-18 {
                        0.0
                    } else {
                        (((10.0 - p[0]) * dx + (12.0 - p[1]) * dy) / len_sq).clamp(0.0, 1.0)
                    };
                    let cx = p[0] + t * dx;
                    let cy = p[1] + t * dy;
                    let dist = (cx - 10.0).hypot(cy - 12.0);
                    assert!(
                        dist >= 0.85,
                        "flat cutting segment ({:.3},{:.3})->({:.3},{:.3}) bridged across narrow off-midpoint R=1.0 mm hole (min dist {dist:.3} mm)",
                        p[0],
                        p[1],
                        to[0],
                        to[1]
                    );
                }
                prev_flat = Some(to);
            }
            _ => prev_flat = None,
        }
    }
    assert!(
        flat_retract_near_hole >= 1,
        "flat passes straddling the off-midpoint R=1.0 mm hole must split and retract to clear_z"
    );
}

#[test]
fn convex_large_radius_cylinder_ball_end_and_flat_gouge_caught_despite_chord_sagitta() {
    use cadio_kernel::cam::{BRepGougeChecker, CamError};
    use cadio_model::Axis;

    let tol = Tolerance::default();
    // Horizontal cylinder of radius R = 1,000 mm along world X (`x in [-25, +25]`).
    // Rotate by half of a 512-segment chord (`360 / 1024 deg`) so a tessellated chord straddles
    // the top pole `(x, 0, +1000)` with ~0.0188 mm sagitta (`mesh max_z ≈ 999.9812 < 1000.0`),
    // exceeding the default 0.005 mm gouge tolerance!
    let cyl = extrude_on(
        &Profile::circle(1_000.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
        ),
        Limit::offset(25.0),
        Limit::offset(25.0),
        tol,
    )
    .expect("horizontal R=1000 mm cylinder")
    .rotated_about(Axis::X, 360.0 / 1024.0);

    // Confirm the tessellated mesh really sits below z = 999.99 mm at the top pole due to sagitta.
    let face_meshes = cadio_kernel::tessellate::tessellate_faces(&cyl, tol).expect("tessellate");
    let mesh_max_z = face_meshes
        .iter()
        .flat_map(|(_, tris)| tris.iter().flat_map(|t| [t.a.z, t.b.z, t.c.z]))
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        mesh_max_z < 999.995,
        "expected 512-segment R=1000 mm cylinder mesh chord to sit below 999.995 mm (got {mesh_max_z:.6})"
    );

    let checker = BRepGougeChecker::build(&cyl).expect("build gouge checker on R=1000 cylinder");
    let ball8 = ToolSpec::ball_end_mill(2, 8.0, 25.0, 16_000.0, 1_000.0, 250.0);
    let flat8 = ToolSpec::flat_end_mill(1, 8.0, 25.0, 12_000.0, 800.0, 250.0);

    // 1. Ball-end mill (`r = 4.0 mm`) passing at `cl.z = 999.990` penetrates the true R=1,000 mm
    //    cylinder by 0.010 mm (> 0.005 mm tol) even though it stays > 4.008 mm from the mesh chord!
    let gouging_ball_moves = vec![
        ToolpathMove::Rapid {
            to: [-10.0, 0.0, 1_010.0],
        },
        ToolpathMove::Linear {
            to: [-10.0, 0.0, 999.990],
            feed_mm_min: 250.0,
        },
        ToolpathMove::Linear {
            to: [10.0, 0.0, 999.990],
            feed_mm_min: 1_000.0,
        },
    ];
    let ball_err = checker
        .check_moves("ball_end_3axis", &ball8, &gouging_ball_moves, 0.005)
        .expect_err("ball gouging true R=1,000 mm cylinder by 0.010 mm must be rejected");
    match ball_err {
        CamError::GougeDetected { penetration_mm, .. } => {
            assert!(
                (0.009..=0.011).contains(&penetration_mm),
                "expected exact ~0.010 mm ball penetration against R=1,000 mm cylinder, got {penetration_mm:.6}"
            );
        }
        other => panic!("expected GougeDetected, got {other:?}"),
    }

    // 2. Ball-end mill tangent at `cl.z = 1000.000` clears the true cylinder cleanly (0 gouges).
    let clear_ball_moves = vec![
        ToolpathMove::Rapid {
            to: [-10.0, 0.0, 1_010.0],
        },
        ToolpathMove::Linear {
            to: [-10.0, 0.0, 1_000.0],
            feed_mm_min: 250.0,
        },
        ToolpathMove::Linear {
            to: [10.0, 0.0, 1_000.0],
            feed_mm_min: 1_000.0,
        },
    ];
    let clear_rep = checker
        .check_moves("ball_end_3axis", &ball8, &clear_ball_moves, 0.005)
        .expect("ball tangent to R=1,000 mm cylinder must pass");
    assert_eq!(clear_rep.gouge_count, 0);
    assert!(
        clear_rep.max_gouge_mm <= 1e-4,
        "tangent ball pass must report ~0 gouge (got {:.6})",
        clear_rep.max_gouge_mm
    );

    // 3. Flat-end mill passing at `cl.z = 999.990` (inside true cylinder bulge, above mesh chord)
    //    must also be caught as a real 0.010 mm gouge, while `cl.z = 1000.000` passes cleanly!
    let flat_err = checker
        .check_moves("facing", &flat8, &gouging_ball_moves, 0.005)
        .expect_err("flat end mill gouging true R=1,000 mm cylinder by 0.010 mm must be rejected");
    assert!(
        matches!(flat_err, CamError::GougeDetected { penetration_mm, .. } if penetration_mm >= 0.009),
        "expected >= 0.009 mm flat gouge, got {flat_err:?}"
    );
    checker
        .check_moves("facing", &flat8, &clear_ball_moves, 0.005)
        .expect("flat end mill tangent to R=1,000 mm cylinder must pass");
}

#[test]
fn indexed_5axis_verify_toolpath_checks_emitted_euler_and_rotary_angles_at_1000mm() {
    use cadio_kernel::cam::{CamError, verify_toolpath};
    use cadio_model::{CamWorkPlane, RotaryConvention};

    let tol = Tolerance::default();
    // 40 x 40 x 20 mm block (`z in [-10, +10]`) centered at x = 1,000 mm (`x in [980, 1020]`).
    let block = extrude_on(
        &Profile::rectangle(40.0, 40.0),
        Plane::new(
            Point3::new(1_000.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("offset 1000 mm block");

    // Work plane at origin tilted by -0.00049 deg about Y: in this tilted frame, the block's top
    // face (`x in [980, 1020], z = +10`) sits at `z_local <= 9.99162 mm`.
    let tilt_rad = (-0.00049_f64).to_radians();
    let (s, c) = tilt_rad.sin_cos();
    let work_plane = CamWorkPlane::new([0.0, 0.0, 0.0], [s, 0.0, c], [c, 0.0, -s]);
    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);

    let tp = generate_toolpath(
        &block,
        &CamRequest {
            id: "idx_1000".to_owned(),
            name: "Indexed 1000mm Tilt".to_owned(),
            body_id: "b1000".to_owned(),
            tool: flat,
            operation: CamOperation::Indexed5Axis {
                work_plane,
                rotary_axes: RotaryConvention::Ab,
                sub_operation: Box::new(CamOperation::Facing {
                    stock_z_top_mm: 10.992,
                    target_z_mm: 9.992,
                    stepover_mm: 4.0,
                    axial_depth_mm: 1.0,
                }),
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("exact tilted indexed toolpath at 1,000 mm must succeed");
    verify_toolpath(&block, &tp, 0.005).expect("exact indexed toolpath must verify");

    // 1. Rounding `G68.2` Euler J (0.00049 deg) down to 0.000 deg while leaving `operation.work_plane`
    //    unchanged tilts the block up to z_local = 10.000 mm -> 0.008 mm gouge MUST be caught!
    let mut rounded_euler = tp.clone();
    if let ToolpathMove::IndexWorkPlane {
        rotary, euler_deg, ..
    } = &mut rounded_euler.moves[0]
    {
        euler_deg[1] = 0.0;
        rotary.b_deg = Some(0.0);
    }
    let euler_err = verify_toolpath(&block, &rounded_euler, 0.005)
        .expect_err("rounding 0.00049 deg G68.2 angle to 0 at 1,000 mm must fail verification");
    assert!(
        matches!(euler_err, CamError::GougeDetected { penetration_mm, .. } if penetration_mm >= 0.0075),
        "expected >= 0.0075 mm gouge from rounded G68.2 angle, got {euler_err:?}"
    );

    // 2. Keeping `G68.2` exact (0.00049 deg) while rounding ONLY `G00 A/B` rotary angle `B` to 0.0
    //    must also be rejected because the emitted rotary axis diverges by ~0.00855 mm at 1,000 mm!
    let mut rounded_rotary = tp.clone();
    if let ToolpathMove::IndexWorkPlane { rotary, .. } = &mut rounded_rotary.moves[0] {
        rotary.b_deg = Some(0.0);
    }
    verify_toolpath(&block, &rounded_rotary, 0.005)
        .expect_err("rounding emitted rotary B angle to 0 at 1,000 mm must fail verification");
}

#[test]
fn contour_25d_explicit_edge_ids_orients_reversed_top_loop_and_refuses_disconnected_chains() {
    use cadio_kernel::cam::CamError;

    let tol = Tolerance::default();
    // 60 x 40 x 20 mm extruded rectangular block (`extrude.rs` builds top_loops with `Sense::Reversed`).
    let block = extrude_on(
        &Profile::rectangle(60.0, 40.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("60x40x20 extruded block");

    let top_face = block
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                block.surfaces.get(f.surface.0),
                Some(SurfaceDef::Plane { origin, normal })
                    if (origin.z - 10.0).abs() < 0.1
                        && (match f.sense { Sense::Forward => normal.z, Sense::Reversed => -normal.z }) > 0.999
            )
        })
        .expect("top face");
    let outer = top_face.outer_loop().expect("top outer loop");
    assert!(
        outer.coedges.iter().any(|c| c.sense == Sense::Reversed),
        "extruded top face should have reversed coedges"
    );
    let top_edge_ids: Vec<u64> = outer.coedges.iter().map(|c| c.edge_id().value()).collect();
    assert_eq!(top_edge_ids.len(), 4);

    let flat6 = ToolSpec::flat_end_mill(1, 6.0, 25.0, 12_000.0, 800.0, 250.0);

    // 1. Explicit `edge_ids` in top-face loop order (with reversed edge orientations) must orient
    //    cleanly around the 60x40 perimeter with zero gouges and exact outward offset (`+/-33, +/-23`)!
    let tp_ordered = generate_toolpath(
        &block,
        &CamRequest {
            id: "contour_edges_loop".to_owned(),
            name: "Contour Top Edges".to_owned(),
            body_id: "b_rect".to_owned(),
            tool: flat6.clone(),
            operation: CamOperation::Contour25D {
                profile_face_id: None,
                edge_ids: top_edge_ids.clone(),
                depth_mm: 10.0,
                axial_depth_mm: 5.0,
                climb: true,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("Contour25D from extruded top-face reversed edge_ids must succeed with 0 gouges");
    assert_eq!(tp_ordered.verification.gouge_count, 0);
    for mv in &tp_ordered.moves {
        if let ToolpathMove::Linear { to, .. } = mv {
            let outside_x = to[0].abs() >= 32.99;
            let outside_y = to[1].abs() >= 22.99;
            assert!(
                outside_x || outside_y,
                "contour edge-chain move ({:.3}, {:.3}) crossed into protected 60x40 interior",
                to[0],
                to[1]
            );
        }
    }

    // 2. Unordered permutation of the same 4 top edges also chains cleanly with 0 gouges.
    let permuted = vec![
        top_edge_ids[0],
        top_edge_ids[2],
        top_edge_ids[1],
        top_edge_ids[3],
    ];
    let tp_perm = generate_toolpath(
        &block,
        &CamRequest {
            id: "contour_edges_perm".to_owned(),
            name: "Contour Permuted Edges".to_owned(),
            body_id: "b_rect".to_owned(),
            tool: flat6.clone(),
            operation: CamOperation::Contour25D {
                profile_face_id: None,
                edge_ids: permuted,
                depth_mm: 10.0,
                axial_depth_mm: 5.0,
                climb: false,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("Contour25D from unordered closed edge set must chain cleanly");
    assert_eq!(tp_perm.verification.gouge_count, 0);

    // 3. Disconnected / open edge chains must refuse explicitly as InvalidParameters.
    let disconnected = vec![top_edge_ids[0], top_edge_ids[2]];
    let disc_err = generate_toolpath(
        &block,
        &CamRequest {
            id: "contour_edges_disc".to_owned(),
            name: "Disconnected".to_owned(),
            body_id: "b_rect".to_owned(),
            tool: flat6.clone(),
            operation: CamOperation::Contour25D {
                profile_face_id: None,
                edge_ids: disconnected,
                depth_mm: 5.0,
                axial_depth_mm: 5.0,
                climb: true,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect_err("disconnected Contour25D edge_ids must refuse");
    assert!(
        matches!(disc_err, CamError::InvalidParameters { .. }),
        "expected InvalidParameters for disconnected edge chain, got {disc_err:?}"
    );

    let open_chain = vec![top_edge_ids[0], top_edge_ids[1], top_edge_ids[2]];
    let open_err = generate_toolpath(
        &block,
        &CamRequest {
            id: "contour_edges_open".to_owned(),
            name: "Open Chain".to_owned(),
            body_id: "b_rect".to_owned(),
            tool: flat6,
            operation: CamOperation::Contour25D {
                profile_face_id: None,
                edge_ids: open_chain,
                depth_mm: 5.0,
                axial_depth_mm: 5.0,
                climb: true,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect_err("open Contour25D edge_ids must refuse");
    assert!(
        matches!(open_err, CamError::InvalidParameters { .. }),
        "expected InvalidParameters for open edge chain, got {open_err:?}"
    );
}

#[test]
fn drill_cycle_two_holes_separated_by_tall_boss_verifies_g98_inter_hole_clearance() {
    use cadio_kernel::cam::{CamError, verify_toolpath};

    let tol = Tolerance::default();
    // 60 x 30 x 20 mm base (`z in [0, 20]`) with a 10 x 30 x 10 mm central boss (`z in [20, 30]`)
    // separating two R = 3.0 mm through-holes at (-20, 0) and (+20, 0).
    let base = extrude_on(
        &Profile::rectangle(60.0, 30.0),
        Plane::new(
            Point3::new(0.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("base plate");
    let boss = extrude_on(
        &Profile::rectangle(10.0, 20.0),
        Plane::new(
            Point3::new(0.0, 0.0, 24.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.5),
        Limit::offset(5.5),
        tol,
    )
    .expect("central 30 mm tall boss");
    let bossed =
        cadio_kernel::solid_boolean::combine_bodies(&base, &boss, BooleanOperation::Union, tol)
            .expect("union central boss");

    let plug_l = extrude_on(
        &Profile::circle(3.0),
        Plane::new(
            Point3::new(-20.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(12.0),
        Limit::offset(12.0),
        tol,
    )
    .expect("left hole plug");
    let plug_r = extrude_on(
        &Profile::circle(3.0),
        Plane::new(
            Point3::new(20.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(12.0),
        Limit::offset(12.0),
        tol,
    )
    .expect("right hole plug");
    let one_hole = cadio_kernel::solid_boolean::combine_bodies(
        &bossed,
        &plug_l,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut left hole");
    let two_holes = cadio_kernel::solid_boolean::combine_bodies(
        &one_hole,
        &plug_r,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut right hole");

    let hole_ids: Vec<u64> = two_holes
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            f.sense == Sense::Reversed
                && matches!(
                    two_holes.surfaces.get(f.surface.0),
                    Some(SurfaceDef::Cylinder { .. })
                )
        })
        .map(|f| f.face_id().value())
        .collect();
    assert_eq!(hole_ids.len(), 2, "expected 2 concave bore faces");

    let drill5 = ToolSpec::drill(3, 5.0, 30.0, 3_500.0, 200.0);

    // `retract_z_mm = 21.0` sits below the 30 mm central boss, while `safe_z_mm = 5.0` puts the
    // initial G98 clearance Z at `35.0 mm` (above the boss): generation & verification must pass!
    let tp = generate_toolpath(
        &two_holes,
        &CamRequest {
            id: "drill_boss".to_owned(),
            name: "Two Holes Over Boss".to_owned(),
            body_id: "b_boss".to_owned(),
            tool: drill5,
            operation: CamOperation::DrillCycle {
                hole_face_ids: hole_ids,
                peck_depth_mm: Some(5.0),
                retract_z_mm: 21.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 5.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("two-hole DrillCycle over 30 mm central boss must succeed under G98");
    assert_eq!(tp.verification.gouge_count, 0);
    if let ToolpathMove::Rapid { to } = tp.moves[0] {
        assert!(
            to[2] >= 34.99,
            "initial G98 clearance Z must clear 30 mm boss (got {:.3})",
            to[2]
        );
    } else {
        panic!("expected initial safe-Z rapid before DrillCycle");
    }

    // Tamper the initial clearance Z down to `21.0 mm` (simulating a low R-plane/G99 inter-hole
    // traverse between (-20, 0) and (+20, 0)): `verify_toolpath` MUST catch the boss collision!
    let mut low_traverse = tp.clone();
    if let ToolpathMove::Rapid { to } = &mut low_traverse.moves[0] {
        to[2] = 21.0;
    }
    let err = verify_toolpath(&two_holes, &low_traverse, 0.005)
        .expect_err("inter-hole drill traverse at Z=21 mm through 30 mm central boss must refuse");
    assert!(
        matches!(err, CamError::GougeDetected { .. }),
        "expected GougeDetected for inter-hole boss collision, got {err:?}"
    );
}

#[test]
fn ball_end_3axis_clips_finishing_passes_to_narrow_slot_trim_rims_before_retracting() {
    let tol = Tolerance::default();
    // 20 x 20 x 10 mm block (`x, y in [0, 20], z in [0, 10]`) with a narrow 0.2 mm-wide slot
    // (`x in [4.0, 16.0], y in [9.9, 10.1]`) perpendicular to the along-pass walk direction (`u` = Y,
    // stations at `y = 0, 4, 8, 12, 16, 20` with `step_along_mm = 4.0 mm`): finishing passes MUST
    // clip right up to BOTH slot rims (`y ≈ 9.9` and `y ≈ 10.1`) before retracting rather than
    // terminating at `y = 8` and `y = 12`!
    let block = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::new(
            Point3::new(10.0, 10.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("20x20x10 block");
    let slot_cutter = extrude_on(
        &Profile::rectangle(12.0, 0.2),
        Plane::new(
            Point3::new(10.0, 10.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("0.2 mm slot cutter");
    let slotted = cadio_kernel::solid_boolean::combine_bodies(
        &block,
        &slot_cutter,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut narrow 0.2 mm slot");

    let top_face = slotted
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                slotted.surfaces.get(f.surface.0),
                Some(SurfaceDef::Plane { origin, normal })
                    if (origin.z - 10.0).abs() < 0.25
                        && (match f.sense { Sense::Forward => normal.z, Sense::Reversed => -normal.z }) > 0.999
            )
        })
        .expect("slotted top face")
        .face_id();

    let ball8 = ToolSpec::ball_end_mill(2, 8.0, 20.0, 16_000.0, 1_000.0, 250.0);
    let tp = generate_toolpath(
        &slotted,
        &CamRequest {
            id: "slot_clip".to_owned(),
            name: "Slotted Top Finish".to_owned(),
            body_id: "b_slot".to_owned(),
            tool: ball8,
            operation: CamOperation::BallEnd3Axis {
                target_face_ids: vec![top_face.value()],
                target_scallop_mm: 0.02,
                step_along_mm: 4.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("BallEnd3Axis on narrow-slotted face must succeed with 0 gouges");
    assert_eq!(tp.verification.gouge_count, 0);

    // Collect every horizontal cutting move within `x in [5, 15]` (the slot's X span):
    // 1. ZERO cutting segments may bridge across `y = 10.0` (`[9.9, 10.1]`).
    // 2. Cutting endpoints MUST reach within `<= 0.05 mm` of BOTH slot rims (`y = 9.9` and `y = 10.1`).
    let mut lower_rim_max_y = f64::NEG_INFINITY;
    let mut upper_rim_min_y = f64::INFINITY;
    let mut prev: Option<[f64; 3]> = None;
    for mv in &tp.moves {
        match *mv {
            ToolpathMove::Rapid { to } => prev = Some(to),
            ToolpathMove::Linear { to, .. } => {
                if let Some(p) = prev
                    && p[2] < 15.0
                    && to[2] < 15.0
                    && p[0] >= 5.0
                    && p[0] <= 15.0
                    && to[0] >= 5.0
                    && to[0] <= 15.0
                {
                    let y_lo = p[1].min(to[1]);
                    let y_hi = p[1].max(to[1]);
                    assert!(
                        !(y_lo < 9.92 && y_hi > 10.08),
                        "cutting segment ({:.4},{:.4})->({:.4},{:.4}) bridged across 0.2 mm slot",
                        p[0],
                        p[1],
                        to[0],
                        to[1]
                    );
                    for y in [p[1], to[1]] {
                        if y <= 10.0 {
                            lower_rim_max_y = lower_rim_max_y.max(y);
                        } else {
                            upper_rim_min_y = upper_rim_min_y.min(y);
                        }
                    }
                }
                prev = Some(to);
            }
            _ => prev = None,
        }
    }
    assert!(
        (lower_rim_max_y - 9.9).abs() <= 0.05,
        "passes below 0.2 mm slot must finish up to lower rim y=9.9 (reached {lower_rim_max_y:.4})"
    );
    assert!(
        (upper_rim_min_y - 10.1).abs() <= 0.05,
        "passes above 0.2 mm slot must finish up to upper rim y=10.1 (reached {upper_rim_min_y:.4})"
    );
}

#[test]
fn pocket_25d_bull_nose_flat_end_mill_clears_center_within_flat_bottom_radius() {
    let tol = Tolerance::default();
    // 50 x 50 x 20 mm block (`z in [0, 20]`) with a centered 30 x 30 x 6 mm pocket (`x, y in [-15, 15], floor z = 14`).
    let block = extrude_on(
        &Profile::rectangle(50.0, 50.0),
        Plane::new(
            Point3::new(0.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("50x50x20 block");
    let pocket_cut = extrude_on(
        &Profile::rectangle(30.0, 30.0),
        Plane::new(
            Point3::new(0.0, 0.0, 18.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("30x30 pocket cutter");
    let pocketed = cadio_kernel::solid_boolean::combine_bodies(
        &block,
        &pocket_cut,
        BooleanOperation::Removal,
        tol,
    )
    .expect("cut 30x30 pocket");

    let floor_face = pocketed
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                pocketed.surfaces.get(f.surface.0),
                Some(SurfaceDef::Plane { origin, normal })
                    if (origin.z - 14.0).abs() < 0.25
                        && (match f.sense { Sense::Forward => normal.z, Sense::Reversed => -normal.z }) > 0.999
            )
        })
        .expect("pocket floor face")
        .face_id();

    // Bull-nose flat end mill: D = 6.0 mm (r = 3.0 mm), corner_radius = 2.0 mm -> flat_r = 1.0 mm!
    // At stepover = 2.0 mm, primary rings stop at 4 x 4 mm (2.0 mm from center > flat_r = 1.0 mm);
    // residual/raster cleanup MUST bring cutter centers within `<= flat_r = 1.0 mm` of `(0, 0)`!
    let bull6 =
        ToolSpec::flat_end_mill(1, 6.0, 25.0, 12_000.0, 800.0, 250.0).with_corner_radius_mm(2.0);
    let tp = generate_toolpath(
        &pocketed,
        &CamRequest {
            id: "bull_pocket".to_owned(),
            name: "Bull-Nose 30x30 Pocket".to_owned(),
            body_id: "b_bull".to_owned(),
            tool: bull6,
            operation: CamOperation::Pocket25D {
                floor_face_id: floor_face.value(),
                stepover_mm: 2.0,
                axial_depth_mm: 6.0,
                finish_allowance_mm: 0.0,
            },
            unit: Unit::Millimetre,
            safe_z_mm: 10.0,
            gouge_tolerance_mm: 0.005,
        },
    )
    .expect("bull-nose Pocket25D must succeed with 0 gouges");
    assert_eq!(tp.verification.gouge_count, 0);

    let mut min_dist_to_center = f64::INFINITY;
    let mut prev: Option<[f64; 3]> = None;
    for mv in &tp.moves {
        match *mv {
            ToolpathMove::Rapid { to } => prev = Some(to),
            ToolpathMove::Linear { to, .. } => {
                if let Some(p) = prev
                    && (p[2] - 14.0).abs() < 0.1
                    && (to[2] - 14.0).abs() < 0.1
                {
                    let dx = to[0] - p[0];
                    let dy = to[1] - p[1];
                    let len_sq = dx * dx + dy * dy;
                    let t = if len_sq <= 1e-18 {
                        0.0
                    } else {
                        ((-p[0] * dx - p[1] * dy) / len_sq).clamp(0.0, 1.0)
                    };
                    let cx = p[0] + t * dx;
                    let cy = p[1] + t * dy;
                    min_dist_to_center = min_dist_to_center.min(cx.hypot(cy));
                }
                prev = Some(to);
            }
            _ => prev = None,
        }
    }
    assert!(
        min_dist_to_center <= 1.0 + 1e-4,
        "bull-nose Pocket25D must sweep within flat-bottom radius 1.0 mm of pocket center (min dist {min_dist_to_center:.4} mm)"
    );
}
