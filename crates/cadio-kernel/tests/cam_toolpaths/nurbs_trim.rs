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

    // 4. Flat 24 x 24 x 10 mm block (`x,y in [0, 24]`) with narrow R = 1.0 mm hole at `(10.0, 12.0)`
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
