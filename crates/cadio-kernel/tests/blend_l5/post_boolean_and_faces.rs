use super::*;

#[test]
fn post_boolean_cylinder_plane_convex_and_concave_rims_close() {
    let tol = Tolerance::default();
    let mut plate = extrude(
        &Profile::rectangle(24.0, 24.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        tol,
    )
    .expect("plate")
    .translated([0.0, 0.0, -2.0]);
    plate.sweep = None;

    let mut boss = extrude(
        &Profile::circle(5.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("boss")
    .translated([0.0, 0.0, 4.0]);
    boss.sweep = None;

    let fused = general_fuse(&plate, &boss, BooleanOperation::Union, tol).expect("union");
    validate::validate(&fused.body).expect("valid union");

    let index = fused.body.index();
    let rim_edges_at = |z_target: f64| -> Vec<EntityId> {
        fused
            .body
            .edges
            .iter()
            .filter(|e| {
                let faces = index.faces_of_edge(e.id);
                let has_plane = faces.iter().any(|fid| {
                    fused
                        .body
                        .shells
                        .iter()
                        .flat_map(|s| &s.faces)
                        .find(|f| f.id == *fid)
                        .is_some_and(|f| {
                            matches!(
                                fused.body.surface(f.surface),
                                Some(SurfaceDef::Plane { .. })
                            )
                        })
                });
                let has_cyl = faces.iter().any(|fid| {
                    fused
                        .body
                        .shells
                        .iter()
                        .flat_map(|s| &s.faces)
                        .find(|f| f.id == *fid)
                        .is_some_and(|f| {
                            matches!(
                                fused.body.surface(f.surface),
                                Some(SurfaceDef::Cylinder { .. })
                            )
                        })
                });
                has_plane
                    && has_cyl
                    && fused
                        .body
                        .curve(e.curve)
                        .is_some_and(|c| (c.point_at(0.5).z - z_target).abs() < 1e-4)
            })
            .map(|e| e.id)
            .collect()
    };

    // Concave boss-on-plate intersection rim at z = 0.0
    let concave_rim = rim_edges_at(0.0);
    assert!(
        !concave_rim.is_empty(),
        "expected concave cylinder-plane rim"
    );
    let concave_blend = fillet_edges(&fused.body, &concave_rim, 0.8, tol).expect("concave rim");
    validate::validate(&concave_blend.body).expect("valid concave rim blend");
    let mesh_concave =
        tessellate::tessellate(&concave_blend.body, concave_blend.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_concave),
        "concave cylinder-plane rim mesh must be closed"
    );

    // Convex top cylinder-plane rim at z = 8.0
    let convex_rim = rim_edges_at(8.0);
    assert!(!convex_rim.is_empty(), "expected convex cylinder-plane rim");
    let convex_blend = fillet_edges(&fused.body, &convex_rim, 0.8, tol).expect("convex rim");
    validate::validate(&convex_blend.body).expect("valid convex rim blend");
    let mesh_convex =
        tessellate::tessellate(&convex_blend.body, convex_blend.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_convex),
        "convex cylinder-plane rim mesh must be closed"
    );
}

#[test]
fn post_boolean_cylinder_cylinder_boss_and_bore_rims_close() {
    let tol = Tolerance::default();
    // Parallel-offset intersecting cylinders:
    // main cylinder at (0, 0), r = 10; secondary cylinder at (8, 0), r = 5, z in [-10, 10].
    // Intersection points in XY: x_int = (100 - 25 + 64) / 16 = 139/16 = 8.6875,
    // y_int = sqrt(100 - x_int^2) = 4.95254827084.
    let r1 = 10.0_f64;
    let r2 = 5.0_f64;
    let cx2 = 8.0_f64;
    let x_int = (r1 * r1 - r2 * r2 + cx2 * cx2) / (2.0 * cx2);
    let y_int = (r1 * r1 - x_int * x_int).sqrt();
    let z0 = -10.0_f64;
    let z1 = 10.0_f64;
    let z_axis = Vector3::new(0.0, 0.0, 1.0);

    let build_cyl_cyl_solid = |is_union: bool| -> Body {
        let p_bot_p = Point3::new(x_int, y_int, z0);
        let p_bot_m = Point3::new(x_int, -y_int, z0);
        let p_top_p = Point3::new(x_int, y_int, z1);
        let p_top_m = Point3::new(x_int, -y_int, z1);
        let verts = vec![
            Vertex {
                id: EntityId::new(1),
                point: p_bot_m,
                tolerance: tol,
            },
            Vertex {
                id: EntityId::new(2),
                point: p_bot_p,
                tolerance: tol,
            },
            Vertex {
                id: EntityId::new(3),
                point: p_top_m,
                tolerance: tol,
            },
            Vertex {
                id: EntityId::new(4),
                point: p_top_p,
                tolerance: tol,
            },
        ];
        let circle_arc =
            |centre: Point3, r: f64, p_from: Point3, p_to: Point3, ccw: bool| -> CurveDef {
                let n = if ccw { z_axis } else { z_axis * -1.0 };
                let (br, bu) = CurveDef::basis(n);
                let d0 = p_from - centre;
                let d1 = p_to - centre;
                let a0 = d0.dot(bu).atan2(d0.dot(br));
                let a1 = d1.dot(bu).atan2(d1.dot(br));
                let span = (a1 - a0).rem_euclid(std::f64::consts::TAU);
                CurveDef::Circle {
                    centre,
                    normal: n,
                    radius: r,
                    start: a0,
                    span,
                }
            };
        let curves = vec![
            // 0: main bottom arc: p_bot_p -> p_bot_m (CCW around (0,0,z0), long arc through (-10,0))
            circle_arc(Point3::new(0.0, 0.0, z0), r1, p_bot_p, p_bot_m, true),
            // 1: main top arc: p_top_p -> p_top_m (CCW around (0,0,z1))
            circle_arc(Point3::new(0.0, 0.0, z1), r1, p_top_p, p_top_m, true),
            // 2: branch bottom arc: p_bot_m -> p_bot_p (CCW if union through (13,0), CW if bore through (3,0))
            circle_arc(Point3::new(cx2, 0.0, z0), r2, p_bot_m, p_bot_p, is_union),
            // 3: branch top arc: p_top_m -> p_top_p (CCW if union, CW if bore)
            circle_arc(Point3::new(cx2, 0.0, z1), r2, p_top_m, p_top_p, is_union),
            // 4: vertical intersection edge at -y_int: p_bot_m -> p_top_m
            CurveDef::line(p_bot_m, p_top_m),
            // 5: vertical intersection edge at +y_int: p_bot_p -> p_top_p
            CurveDef::line(p_bot_p, p_top_p),
        ];
        let edges = vec![
            Edge {
                id: EntityId::new(10),
                curve: CurveRef(0),
                vertices: [EntityId::new(2), EntityId::new(1)],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(11),
                curve: CurveRef(1),
                vertices: [EntityId::new(4), EntityId::new(3)],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(12),
                curve: CurveRef(2),
                vertices: [EntityId::new(1), EntityId::new(2)],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(13),
                curve: CurveRef(3),
                vertices: [EntityId::new(3), EntityId::new(4)],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(14),
                curve: CurveRef(4),
                vertices: [EntityId::new(1), EntityId::new(3)],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(15),
                curve: CurveRef(5),
                vertices: [EntityId::new(2), EntityId::new(4)],
                tolerance: tol,
            },
        ];
        let surfaces = vec![
            SurfaceDef::Cylinder {
                origin: Point3::new(0.0, 0.0, 0.0),
                axis: z_axis,
                radius: r1,
            },
            SurfaceDef::Cylinder {
                origin: Point3::new(cx2, 0.0, 0.0),
                axis: z_axis,
                radius: r2,
            },
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, z0),
                normal: Vector3::new(0.0, 0.0, -1.0),
            },
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, z1),
                normal: z_axis,
            },
        ];
        let mk = |id: u64, sref: usize, sense: Sense, ces: &[(u64, Sense)]| Face {
            id: EntityId::new(id),
            surface: SurfaceRef(sref),
            sense,
            loops: vec![Loop {
                coedges: ces
                    .iter()
                    .map(|&(e, s)| Coedge {
                        edge: EntityId::new(e),
                        sense: s,
                        pcurve: None,
                    })
                    .collect(),
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: tol,
        };
        let faces = vec![
            // Main cylinder outer wall (theta from +a to 2pi-a, outward): bottom(10 F), vert(14 F), top(11 R), vert(15 R)
            mk(
                20,
                0,
                Sense::Forward,
                &[
                    (10, Sense::Forward),
                    (14, Sense::Forward),
                    (11, Sense::Reversed),
                    (15, Sense::Reversed),
                ],
            ),
            // Secondary cylinder wall (Forward if union, Reversed if bore): bottom(12 F), vert(15 F), top(13 R), vert(14 R)
            mk(
                21,
                1,
                if is_union {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                &[
                    (12, Sense::Forward),
                    (15, Sense::Forward),
                    (13, Sense::Reversed),
                    (14, Sense::Reversed),
                ],
            ),
            // Bottom cap (normal -Z): from outside (-Z), clockwise in XY = (10 R), (12 R)
            mk(
                22,
                2,
                Sense::Forward,
                &[(10, Sense::Reversed), (12, Sense::Reversed)],
            ),
            // Top cap (normal +Z): CCW in XY = (11 F), (13 F)
            mk(
                23,
                3,
                Sense::Forward,
                &[(11, Sense::Forward), (13, Sense::Forward)],
            ),
        ];
        let mut b = Body {
            id: EntityId::new(100),
            kind: BodyKind::Solid,
            sweep: None,
            shells: vec![Shell::new(faces)],
            edges,
            vertices: verts,
            surfaces,
            curves,
            tolerance: tol,
        };
        pcurve::fill_pcurves(&mut b);
        b
    };

    let cyl_cyl_edges = |b: &Body| -> Vec<EntityId> {
        let idx = b.index();
        b.edges
            .iter()
            .filter(|e| {
                let fs = idx.faces_of_edge(e.id);
                fs.len() == 2
                    && fs.iter().all(|fid| {
                        b.shells
                            .iter()
                            .flat_map(|s| &s.faces)
                            .find(|f| f.id == *fid)
                            .is_some_and(|f| {
                                matches!(b.surface(f.surface), Some(SurfaceDef::Cylinder { .. }))
                            })
                    })
            })
            .map(|e| e.id)
            .collect()
    };

    // 1. Concave cylinder-cylinder intersection boss
    let unioned = build_cyl_cyl_solid(true);
    validate::validate(&unioned).expect("valid cylinder-cylinder union");
    let union_rim = cyl_cyl_edges(&unioned);
    assert_eq!(
        union_rim.len(),
        2,
        "expected 2 concave cylinder-cylinder edges"
    );
    let union_blend =
        fillet_edges(&unioned, &union_rim, 0.5, tol).expect("concave cylinder-cylinder fillet");
    validate::validate(&union_blend.body).expect("valid concave cyl-cyl blend");
    let union_mesh =
        tessellate::tessellate(&union_blend.body, union_blend.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&union_mesh),
        "concave cylinder-cylinder mesh must be closed"
    );

    // 2. Convex cylinder-cylinder bore intersection
    let bored = build_cyl_cyl_solid(false);
    validate::validate(&bored).expect("valid cylinder-cylinder bore");
    let bore_rim = cyl_cyl_edges(&bored);
    assert_eq!(
        bore_rim.len(),
        2,
        "expected 2 convex cylinder-cylinder edges"
    );
    let bore_blend =
        fillet_edges(&bored, &bore_rim, 0.5, tol).expect("convex cylinder-cylinder fillet");
    validate::validate(&bore_blend.body).expect("valid convex cyl-cyl blend");
    let bore_mesh =
        tessellate::tessellate(&bore_blend.body, bore_blend.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&bore_mesh),
        "convex cylinder-cylinder bore mesh must be closed"
    );
}

#[test]
fn post_boolean_sphere_plane_convex_hemisphere_and_concave_dimple_close() {
    let radius = 8.0;
    let tol = Tolerance::for_scale(radius);
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let v_eq = Vertex {
        id: EntityId::new(1),
        point: Point3::new(radius, 0.0, 0.0),
        tolerance: tol,
    };
    let eq_edge = Edge {
        id: EntityId::new(2),
        curve: CurveRef(0),
        vertices: [v_eq.id, v_eq.id],
        tolerance: tol,
    };
    let mut hemisphere = Body {
        id: EntityId::new(3),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(10),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop::outer(vec![Coedge {
                        edge: eq_edge.id,
                        sense: Sense::Forward,
                        pcurve: None,
                    }])],
                    domain: None,
                    tolerance: tol,
                },
                Face {
                    id: EntityId::new(11),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: eq_edge.id,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: tol,
                },
            ],
        }],
        edges: vec![eq_edge],
        vertices: vec![v_eq],
        surfaces: vec![
            SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius),
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, -1.0),
            },
        ],
        curves: vec![CurveDef::circle(Point3::new(0.0, 0.0, 0.0), z_axis, radius)],
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut hemisphere);
    validate::validate(&hemisphere).expect("valid hemisphere");

    // 1. Convex sphere-plane rim
    let hemi_blend =
        fillet_edges(&hemisphere, &[EntityId::new(2)], 0.8, tol).expect("convex sphere-plane rim");
    validate::validate(&hemi_blend.body).expect("valid convex sphere-plane blend");
    let hemi_mesh =
        tessellate::tessellate(&hemi_blend.body, hemi_blend.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&hemi_mesh),
        "convex sphere-plane mesh must be closed"
    );

    // 2. Concave spherical dimple in a box via boolean removal
    let dimple_r = 4.0;
    let dimple_tol = Tolerance::for_scale(dimple_r);
    let s_v_eq = Vertex {
        id: EntityId::new(1),
        point: Point3::new(dimple_r, 0.0, 0.0),
        tolerance: dimple_tol,
    };
    let s_eq_edge = Edge {
        id: EntityId::new(2),
        curve: CurveRef(0),
        vertices: [s_v_eq.id, s_v_eq.id],
        tolerance: dimple_tol,
    };
    let mut sphere_solid = Body {
        id: EntityId::new(3),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(10),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: s_eq_edge.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    }],
                    domain: Some(Domain::new(
                        0.0,
                        std::f64::consts::TAU,
                        0.0,
                        std::f64::consts::FRAC_PI_2,
                    )),
                    tolerance: dimple_tol,
                },
                Face {
                    id: EntityId::new(11),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: s_eq_edge.id,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    }],
                    domain: Some(Domain::new(
                        0.0,
                        std::f64::consts::TAU,
                        -std::f64::consts::FRAC_PI_2,
                        0.0,
                    )),
                    tolerance: dimple_tol,
                },
            ],
        }],
        edges: vec![s_eq_edge],
        vertices: vec![s_v_eq],
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), dimple_r)],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            dimple_r,
        )],
        tolerance: dimple_tol,
    };
    pcurve::fill_pcurves(&mut sphere_solid);
    validate::validate(&sphere_solid).expect("valid sphere solid");

    let mut plate = box_body(20.0, 20.0, 10.0).translated([0.0, 0.0, -5.0]);
    plate.sweep = None;

    let dimpled = general_fuse(
        &plate,
        &sphere_solid,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("Removal(Box, Sphere)");
    validate::validate(&dimpled.body).expect("valid spherical dimple");
    let idx = dimpled.body.index();
    let sph_plane_rims: Vec<EntityId> = dimpled
        .body
        .edges
        .iter()
        .filter(|e| {
            let fs = idx.faces_of_edge(e.id);
            let has_sph = fs.iter().any(|fid| {
                dimpled
                    .body
                    .shells
                    .iter()
                    .flat_map(|s| &s.faces)
                    .find(|f| f.id == *fid)
                    .is_some_and(|f| {
                        matches!(
                            dimpled.body.surface(f.surface),
                            Some(SurfaceDef::Sphere { .. })
                        )
                    })
            });
            let has_plane = fs.iter().any(|fid| {
                dimpled
                    .body
                    .shells
                    .iter()
                    .flat_map(|s| &s.faces)
                    .find(|f| f.id == *fid)
                    .is_some_and(|f| {
                        matches!(
                            dimpled.body.surface(f.surface),
                            Some(SurfaceDef::Plane { .. })
                        )
                    })
            });
            has_sph && has_plane
        })
        .map(|e| e.id)
        .collect();
    assert!(
        !sph_plane_rims.is_empty(),
        "expected sphere-plane dimple rim"
    );
    let dimple_blend = fillet_edges(&dimpled.body, &sph_plane_rims, 0.5, Tolerance::default())
        .expect("concave sphere-plane dimple rim");
    validate::validate(&dimple_blend.body).expect("valid concave sphere-plane blend");
    let dimple_mesh =
        tessellate::tessellate(&dimple_blend.body, dimple_blend.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&dimple_mesh),
        "concave sphere-plane dimple mesh must be closed"
    );
}

#[test]
fn fillet_face_to_face_across_chamfered_analytic_nurbs_and_refusals() {
    let tol = Tolerance::default();
    // 1. Chamfered box Plane-Plane bridge closure
    let box1 = box_body(10.0, 10.0, 10.0);
    let top_edge = edge_between(
        &box1,
        corner(&box1, 5.0, -5.0, 5.0),
        corner(&box1, 5.0, 5.0, 5.0),
    );
    let chamfered = chamfer_edges(&box1, &[top_edge], 1.0, tol).expect("chamfer box edge");
    let top_plane = chamfered
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                chamfered.body.surface(f.surface),
                Some(SurfaceDef::Plane { normal, origin }) if normal.z > 0.9 && origin.z > 4.9
            )
        })
        .expect("top plane")
        .id;
    let right_plane = chamfered
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                chamfered.body.surface(f.surface),
                Some(SurfaceDef::Plane { normal, origin }) if normal.x > 0.9 && origin.x > 4.9
            )
        })
        .expect("right plane")
        .id;
    let f2f = fillet_face_to_face(&chamfered.body, top_plane, right_plane, 2.0, tol)
        .expect("fillet_face_to_face across chamfer bridge");
    validate::validate(&f2f.body).expect("valid f2f box body");
    let f2f_mesh = tessellate::tessellate(&f2f.body, f2f.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&f2f_mesh), "f2f box mesh is closed");

    // 2. Chamfered NURBS-Plane bridge closure via zero-end-slope bowed NURBS front wall + planar chamfer bridge
    let cub2_knots = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
    let lin_knots = vec![0.0, 0.0, 1.0, 1.0];
    let bow_xs = [8.0, 8.0, 8.8, 8.0, 8.0];
    let bow_ys = [0.0, 10.0 / 6.0, 5.0, 50.0 / 6.0, 10.0];
    let front_bow_pts = |z: f64| -> Vec<Point3> {
        bow_xs
            .iter()
            .zip(bow_ys.iter())
            .map(|(&x, &y)| Point3::new(x, y, z))
            .collect()
    };
    let s_front = SurfaceDef::Nurbs(Box::new(
        NurbsSurface::new(
            1,
            3,
            vec![front_bow_pts(6.0), front_bow_pts(0.0)],
            vec![vec![1.0; 5]; 2],
            lin_knots.clone(),
            cub2_knots.clone(),
        )
        .expect("nurbs front surface"),
    ));
    let front_bot_curve = CurveDef::Nurbs(
        NurbsCurve::new(3, front_bow_pts(0.0), vec![1.0; 5], cub2_knots.clone())
            .expect("front bot curve"),
    );
    let chamfer_seam_curve = CurveDef::Nurbs(
        NurbsCurve::new(
            3,
            bow_xs
                .iter()
                .zip(bow_ys.iter())
                .map(|(&x, &y)| Point3::new(x, y, 13.1 - x))
                .collect(),
            vec![1.0; 5],
            cub2_knots,
        )
        .expect("chamfer seam curve"),
    );
    let n_pts = [
        Point3::new(0.0, 0.0, 0.0),  // 1
        Point3::new(8.0, 0.0, 0.0),  // 2
        Point3::new(8.0, 10.0, 0.0), // 3
        Point3::new(0.0, 10.0, 0.0), // 4
        Point3::new(0.0, 0.0, 6.0),  // 5
        Point3::new(7.1, 0.0, 6.0),  // 6
        Point3::new(7.1, 10.0, 6.0), // 7
        Point3::new(0.0, 10.0, 6.0), // 8
        Point3::new(8.0, 0.0, 5.1),  // 9
        Point3::new(8.0, 10.0, 5.1), // 10
    ];
    let n_verts: Vec<Vertex> = n_pts
        .iter()
        .enumerate()
        .map(|(i, &point)| Vertex {
            id: EntityId::new((i + 1) as u64),
            point,
            tolerance: tol,
        })
        .collect();
    let mut n_curves = Vec::new();
    let mut n_edges = Vec::new();
    let mut push_ne = |id: u64, c: CurveDef, a: u64, b: u64| {
        let cref = CurveRef(n_curves.len());
        n_curves.push(c);
        n_edges.push(Edge {
            id: EntityId::new(id),
            curve: cref,
            vertices: [EntityId::new(a), EntityId::new(b)],
            tolerance: tol,
        });
    };
    let nline = |a: usize, b: usize| CurveDef::line(n_pts[a - 1], n_pts[b - 1]);
    push_ne(11, nline(1, 2), 1, 2);
    push_ne(12, front_bot_curve, 2, 3);
    push_ne(13, nline(3, 4), 3, 4);
    push_ne(14, nline(4, 1), 4, 1);
    push_ne(15, nline(1, 5), 1, 5);
    push_ne(16, nline(2, 9), 2, 9);
    push_ne(17, nline(3, 10), 3, 10);
    push_ne(18, nline(4, 8), 4, 8);
    push_ne(19, nline(5, 6), 5, 6);
    push_ne(20, nline(6, 7), 6, 7);
    push_ne(21, nline(7, 8), 7, 8);
    push_ne(22, nline(8, 5), 8, 5);
    push_ne(23, nline(9, 6), 9, 6);
    push_ne(24, nline(10, 7), 10, 7);
    push_ne(25, chamfer_seam_curve, 9, 10);

    let chamfer_n = Vector3::new(1.0, 0.0, 1.0).normalized().unwrap();
    let n_surfs = vec![
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)), // 0 bottom
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(-1.0, 0.0, 0.0)), // 1 back
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, -1.0, 0.0)), // 2 y=0
        SurfaceDef::plane(Point3::new(0.0, 10.0, 0.0), Vector3::new(0.0, 1.0, 0.0)), // 3 y=10
        SurfaceDef::plane(Point3::new(0.0, 0.0, 6.0), Vector3::new(0.0, 0.0, 1.0)),  // 4 top
        SurfaceDef::plane(Point3::new(7.1, 0.0, 6.0), chamfer_n), // 5 chamfer bridge
        s_front,                                                  // 6 front NURBS
    ];
    let mk_nface = |id: u64, sref: usize, ces: &[(u64, Sense)]| Face {
        id: EntityId::new(id),
        surface: SurfaceRef(sref),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: ces
                .iter()
                .map(|&(e, s)| Coedge {
                    edge: EntityId::new(e),
                    sense: s,
                    pcurve: None,
                })
                .collect(),
            split: None,
            internal: false,
        }],
        domain: if sref == 6 {
            Some(Domain::new(0.0, 1.0, 0.0, 1.0))
        } else {
            None
        },
        tolerance: tol,
    };
    let mut n_solid = Body {
        id: EntityId::new(300),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                mk_nface(
                    30,
                    0,
                    &[
                        (11, Sense::Reversed),
                        (14, Sense::Reversed),
                        (13, Sense::Reversed),
                        (12, Sense::Reversed),
                    ],
                ),
                mk_nface(
                    31,
                    1,
                    &[
                        (14, Sense::Forward),
                        (15, Sense::Forward),
                        (22, Sense::Reversed),
                        (18, Sense::Reversed),
                    ],
                ),
                mk_nface(
                    32,
                    2,
                    &[
                        (11, Sense::Forward),
                        (16, Sense::Forward),
                        (23, Sense::Forward),
                        (19, Sense::Reversed),
                        (15, Sense::Reversed),
                    ],
                ),
                mk_nface(
                    33,
                    3,
                    &[
                        (13, Sense::Forward),
                        (18, Sense::Forward),
                        (21, Sense::Reversed),
                        (24, Sense::Reversed),
                        (17, Sense::Reversed),
                    ],
                ),
                mk_nface(
                    34,
                    4,
                    &[
                        (19, Sense::Forward),
                        (20, Sense::Forward),
                        (21, Sense::Forward),
                        (22, Sense::Forward),
                    ],
                ),
                mk_nface(
                    35,
                    5,
                    &[
                        (25, Sense::Forward),
                        (24, Sense::Forward),
                        (20, Sense::Reversed),
                        (23, Sense::Reversed),
                    ],
                ),
                mk_nface(
                    36,
                    6,
                    &[
                        (12, Sense::Forward),
                        (17, Sense::Forward),
                        (25, Sense::Reversed),
                        (16, Sense::Reversed),
                    ],
                ),
            ],
        }],
        edges: n_edges,
        vertices: n_verts,
        surfaces: n_surfs,
        curves: n_curves,
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut n_solid);
    validate::validate(&n_solid).expect("valid chamfered NURBS-Plane solid");
    let loft_top = EntityId::new(34);
    let loft_nurbs_wall = EntityId::new(36);
    let loft_f2f = fillet_face_to_face(&n_solid, loft_top, loft_nurbs_wall, 1.6, tol)
        .expect("fillet_face_to_face NURBS-Plane");
    validate::validate(&loft_f2f.body).expect("valid f2f nurbs body");
    let loft_f2f_mesh =
        tessellate::tessellate(&loft_f2f.body, loft_f2f.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&loft_f2f_mesh),
        "f2f NURBS-Plane mesh is closed"
    );

    // 3. Explicit KernelError::Unsupported refusal for disjoint parallel box faces
    let bot_plane = chamfered
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                chamfered.body.surface(f.surface),
                Some(SurfaceDef::Plane { normal, origin }) if normal.z < -0.9 && origin.z < -4.9
            )
        })
        .expect("bottom plane")
        .id;
    let err = fillet_face_to_face(&chamfered.body, top_plane, bot_plane, 1.0, tol).unwrap_err();
    assert!(
        matches!(err, KernelError::Unsupported { .. }),
        "disjoint faces must fail with Unsupported, got {err}"
    );
}

#[test]
fn loft_frustum_rim_edge_fillet_closes_watertight() {
    let tol = Tolerance::default();
    let s0 = LoftSection::new(
        Profile::rectangle(20.0, 12.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
    );
    let s1 = LoftSection::new(
        Profile::rectangle(14.0, 8.0),
        Plane::new(
            Point3::new(0.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
    );
    let mut loft = loft_sections(&[s0, s1], tol).expect("loft frustum");
    loft.sweep = None;

    let rim_edge = edge_between(
        &loft,
        corner(&loft, 7.0, -4.0, 10.0),
        corner(&loft, 7.0, 4.0, 10.0),
    );
    let filleted = fillet_edges(&loft, &[rim_edge], 0.8, tol).expect("fillet loft rim edge");
    validate::validate(&filleted.body).expect("valid loft rim fillet");
    let mesh = tessellate::tessellate(&filleted.body, filleted.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "loft frustum rim edge fillet mesh must be closed"
    );
}
