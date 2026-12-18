use super::*;

// -------------------------------------------------------------------------------------------------
// M4.2 thicken_sheet (Planar, Cylindrical, Spherical, NURBS)
// -------------------------------------------------------------------------------------------------

#[test]
fn thicken_planar_sheet_produces_exact_watertight_solid() {
    let tol = Tolerance::default();
    let corners = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
        Point3::new(20.0, 10.0, 0.0),
        Point3::new(0.0, 10.0, 0.0),
    ];
    let vertices: Vec<Vertex> = corners
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: EntityId::new(i as u64 + 1),
            point: p,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut coedges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        curves.push(CurveDef::line(corners[i], corners[j]));
        let eid = EntityId::new(10 + i as u64);
        edges.push(Edge {
            id: eid,
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[j].id],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }
    let mut sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(100),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(200),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::plane(
            Point3::default(),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut sheet);

    let solid_pos = thicken_sheet(&sheet, 3.0, tol).expect("thicken +3");
    validate(&solid_pos).expect("solid +3 validates");
    let mesh_pos = tessellate(&solid_pos, tol).expect("mesh +3");
    assert!(is_closed(&mesh_pos));
    assert!((mass::volume(&solid_pos) - 600.0).abs() < 1e-6);

    let solid_neg = thicken_sheet(&sheet, -3.0, tol).expect("thicken -3");
    validate(&solid_neg).expect("solid -3 validates");
    assert!((mass::volume(&solid_neg) - 600.0).abs() < 1e-6);
}

#[test]
fn thicken_cylindrical_sheet_produces_exact_watertight_solid() {
    let tol = Tolerance::default();
    let r = 10.0;
    let h = 15.0;
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let surf = SurfaceDef::cylinder(Point3::default(), axis, r);
    let p00 = surf.eval(0.0, 0.0).point;
    let p10 = surf.eval(FRAC_PI_2, 0.0).point;
    let p11 = surf.eval(FRAC_PI_2, h).point;
    let p01 = surf.eval(0.0, h).point;

    let pts = [p00, p10, p11, p01];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: EntityId::new(i as u64 + 1),
            point: p,
            tolerance: tol,
        })
        .collect();
    let curves = vec![
        CurveDef::arc_between(Point3::default(), axis, r, p00, p10, true),
        CurveDef::line(p10, p11),
        CurveDef::arc_between(Point3::new(0.0, 0.0, h), axis, r, p01, p11, true),
        CurveDef::line(p00, p01),
    ];
    let edges = vec![
        Edge {
            id: EntityId::new(10),
            curve: CurveRef(0),
            vertices: [vertices[0].id, vertices[1].id],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(11),
            curve: CurveRef(1),
            vertices: [vertices[1].id, vertices[2].id],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(12),
            curve: CurveRef(2),
            vertices: [vertices[3].id, vertices[2].id],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(13),
            curve: CurveRef(3),
            vertices: [vertices[0].id, vertices[3].id],
            tolerance: tol,
        },
    ];
    let coedges = vec![
        Coedge {
            edge: EntityId::new(10),
            sense: Sense::Forward,
            pcurve: None,
        },
        Coedge {
            edge: EntityId::new(11),
            sense: Sense::Forward,
            pcurve: None,
        },
        Coedge {
            edge: EntityId::new(12),
            sense: Sense::Reversed,
            pcurve: None,
        },
        Coedge {
            edge: EntityId::new(13),
            sense: Sense::Reversed,
            pcurve: None,
        },
    ];
    let mut sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(100),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(200),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                domain: Some(Domain::new(0.0, FRAC_PI_2, 0.0, h)),
                tolerance: tol,
            }],
        }],
        edges,
        vertices,
        surfaces: vec![surf],
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut sheet);

    let solid = thicken_sheet(&sheet, 2.0, tol).expect("thickened cylinder sheet");
    validate(&solid).expect("thickened cylinder sheet validates");
    let mesh = tessellate(&solid, tol).expect("mesh");
    assert!(is_closed(&mesh));
    let expected = (PI / 4.0) * (12.0 * 12.0 - 10.0 * 10.0) * h;
    let vol = mass::volume(&solid);
    assert!((vol - expected).abs() < 1e-4, "vol {vol} vs {expected}");
}

#[test]
fn thicken_nurbs_sheet_produces_watertight_solid() {
    let tol = Tolerance::default();
    let make_nurbs_sheet = |bump: f64| {
        let mut control = Vec::new();
        for i in 0..4 {
            let mut row = Vec::new();
            for j in 0..4 {
                let x = i as f64 * 4.0;
                let y = j as f64 * 4.0;
                let z = if (i == 1 || i == 2) && (j == 1 || j == 2) {
                    bump
                } else {
                    0.0
                };
                row.push(Point3::new(x, y, z));
            }
            control.push(row);
        }
        let patch = NurbsSurface::new(
            3,
            3,
            control,
            vec![vec![1.0; 4]; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("nurbs patch");
        let surf = SurfaceDef::nurbs(patch.clone());

        let pts = [
            surf.eval(0.0, 0.0).point,
            surf.eval(1.0, 0.0).point,
            surf.eval(1.0, 1.0).point,
            surf.eval(0.0, 1.0).point,
        ];
        let vertices: Vec<Vertex> = pts
            .iter()
            .enumerate()
            .map(|(i, &p)| Vertex {
                id: EntityId::new(i as u64 + 1),
                point: p,
                tolerance: tol,
            })
            .collect();
        let boundary_curve = |pts: Vec<Point3>| {
            cadio_model::nurbs::NurbsCurve::new(
                3,
                pts,
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .expect("boundary curve")
        };
        let c0 = boundary_curve((0..4).map(|i| patch.control[i][0]).collect());
        let c1 = boundary_curve((0..4).map(|j| patch.control[3][j]).collect());
        let c2 = boundary_curve((0..4).map(|i| patch.control[i][3]).collect());
        let c3 = boundary_curve((0..4).map(|j| patch.control[0][j]).collect());
        let curves = vec![
            CurveDef::Nurbs(c0),
            CurveDef::Nurbs(c1),
            CurveDef::Nurbs(c2),
            CurveDef::Nurbs(c3),
        ];
        let edges = vec![
            Edge {
                id: EntityId::new(10),
                curve: CurveRef(0),
                vertices: [vertices[0].id, vertices[1].id],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(11),
                curve: CurveRef(1),
                vertices: [vertices[1].id, vertices[2].id],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(12),
                curve: CurveRef(2),
                vertices: [vertices[3].id, vertices[2].id],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(13),
                curve: CurveRef(3),
                vertices: [vertices[0].id, vertices[3].id],
                tolerance: tol,
            },
        ];
        let coedges = vec![
            Coedge {
                edge: EntityId::new(10),
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: EntityId::new(11),
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: EntityId::new(12),
                sense: Sense::Reversed,
                pcurve: None,
            },
            Coedge {
                edge: EntityId::new(13),
                sense: Sense::Reversed,
                pcurve: None,
            },
        ];
        let mut sheet = Body {
            kind: BodyKind::Sheet,
            id: EntityId::new(100),
            sweep: None,
            shells: vec![Shell {
                boundary: None,
                faces: vec![Face {
                    id: EntityId::new(200),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges,
                    }],
                    domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                    tolerance: tol,
                }],
            }],
            edges,
            vertices,
            surfaces: vec![surf],
            curves,
            tolerance: tol,
        };
        cadio_kernel::pcurve::fill_pcurves(&mut sheet);
        sheet
    };

    // 1. Curved NURBS dome sheet: validates & volume matches mesh_volume.
    let curved_solid = thicken_sheet(&make_nurbs_sheet(2.0), 1.5, tol).expect("curved nurbs solid");
    validate(&curved_solid).expect("curved nurbs solid validates");
    let curved_mesh = tessellate(&curved_solid, tol).expect("curved mesh");
    assert!(is_closed(&curved_mesh));
    let curved_vol = mass::volume(&curved_solid);
    let curved_mvol = mesh_volume(&curved_mesh);
    assert!(
        curved_vol > 0.0 && (curved_vol - curved_mvol).abs() < curved_vol * 0.05,
        "curved nurbs vol {curved_vol} vs mesh {curved_mvol}"
    );

    // 2. Flat NURBS sheet: validates, closes watertightly, and matches exact volume 12 * 12 * 1.5 = 216.
    let flat_solid = thicken_sheet(&make_nurbs_sheet(0.0), 1.5, tol).expect("flat nurbs solid");
    validate(&flat_solid).expect("flat nurbs solid validates");
    let flat_mesh = tessellate(&flat_solid, tol).expect("flat mesh");
    assert!(is_closed(&flat_mesh));
    let flat_vol = mass::volume(&flat_solid);
    assert!(
        (flat_vol - 216.0).abs() < 1e-3,
        "flat nurbs vol {flat_vol} vs 216.0"
    );

    // 3. Curvature-collapse refusal on NURBS dome when negative thickness exceeds min radius of curvature.
    let collapse = thicken_sheet(&make_nurbs_sheet(2.0), -10.0, tol);
    assert!(
        matches!(collapse, Err(cadio_kernel::KernelError::Degenerate { .. })),
        "expected Degenerate curvature collapse, got {collapse:?}"
    );
}

#[test]
fn thicken_concave_l_sheet_produces_exact_watertight_solid() {
    let tol = Tolerance::default();
    let pts = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
        Point3::new(20.0, 6.0, 0.0),
        Point3::new(6.0, 6.0, 0.0),
        Point3::new(6.0, 20.0, 0.0),
        Point3::new(0.0, 20.0, 0.0),
    ];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: EntityId::new(i as u64 + 1),
            point: p,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut coedges = Vec::new();
    for i in 0..pts.len() {
        let j = (i + 1) % pts.len();
        curves.push(CurveDef::line(pts[i], pts[j]));
        let eid = EntityId::new(10 + i as u64);
        edges.push(Edge {
            id: eid,
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[j].id],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }
    let mut sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(100),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(200),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::plane(
            Point3::default(),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut sheet);

    let solid = thicken_sheet(&sheet, 2.0, tol).expect("thickened L sheet");
    validate(&solid).expect("thickened L sheet validates");
    let mesh = tessellate(&solid, tol).expect("L sheet mesh");
    assert!(is_closed(&mesh));
    let expected = 204.0 * 2.0;
    assert!((mass::volume(&solid) - expected).abs() < 1e-6);
}

#[test]
fn thicken_spherical_sheet_produces_exact_watertight_solid() {
    let tol = Tolerance::default();
    let r: f64 = 10.0;
    let h: f64 = 5.0;
    let r_ring = (r * r - h * h).sqrt();
    let centre = Point3::default();
    let mut sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(100),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(200),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop::outer(vec![Coedge {
                    edge: EntityId::new(10),
                    sense: Sense::Forward,
                    pcurve: None,
                }])],
                domain: None,
                tolerance: tol,
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(10),
            curve: CurveRef(0),
            vertices: [EntityId::new(1), EntityId::new(1)],
            tolerance: tol,
        }],
        vertices: vec![Vertex {
            id: EntityId::new(1),
            point: Point3::new(r_ring, 0.0, h),
            tolerance: tol,
        }],
        surfaces: vec![SurfaceDef::Sphere { centre, radius: r }],
        curves: vec![CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, h),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: r_ring,
            start: 0.0,
            span: TAU,
        }],
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut sheet);

    let solid = thicken_sheet(&sheet, 2.0, tol).expect("thickened spherical cap");
    validate(&solid).expect("thickened spherical cap validates");
    let mesh = tessellate(&solid, tol).expect("spherical cap mesh");
    assert!(is_closed(&mesh));
    assert!(mass::volume(&solid) > 0.0);
}

// -------------------------------------------------------------------------------------------------
// K0 Determinism
// -------------------------------------------------------------------------------------------------

#[test]
fn shell_offset_and_thicken_are_k0_deterministic() {
    let cyl = cylinder_body(10.0, 20.0);
    let s1 = shell(&cyl, &params(2.0, Some("top")), Tolerance::default()).expect("s1");
    let s2 = shell(&cyl, &params(2.0, Some("top")), Tolerance::default()).expect("s2");
    assert_eq!(s1, s2);
    assert_eq!(mass::volume(&s1).to_bits(), mass::volume(&s2).to_bits());

    let o1 = offset_solid(&cyl, -2.0, Tolerance::default()).expect("o1");
    let o2 = offset_solid(&cyl, -2.0, Tolerance::default()).expect("o2");
    assert_eq!(o1, o2);
}

#[test]
fn offset_solid_and_shell_evolve_disappearing_chamfer_face() {
    // 1. 20x20x20 box with a 2.0 chamfer on one top edge (7 faces); inward offset by -4.0
    //    collapses the chamfer face and restores a 6-face 12x12x12 box.
    let bx = boxy(20.0, 20.0, 10.0, 10.0);
    let top_edge = bx
        .edges
        .iter()
        .find(|e| {
            let p0 = bx.vertex(e.vertices[0]).unwrap().point;
            let p1 = bx.vertex(e.vertices[1]).unwrap().point;
            (p0.z - 10.0).abs() < 1e-6
                && (p1.z - 10.0).abs() < 1e-6
                && (p0.x - 10.0).abs() < 1e-6
                && (p1.x - 10.0).abs() < 1e-6
        })
        .expect("top-right edge")
        .id;
    let chamfered = cadio_kernel::blend::chamfer_edges(&bx, &[top_edge], 2.0, Tolerance::default())
        .expect("chamfer box edge")
        .body;
    assert_eq!(chamfered.face_count(), 7);
    validate(&chamfered).expect("chamfered box validates");

    let shrunk = offset_solid(&chamfered, -4.0, Tolerance::default())
        .expect("inward offset evolves chamfer");
    validate(&shrunk).expect("shrunk box validates");
    assert_eq!(shrunk.face_count(), 6);
    assert!((mass::volume(&shrunk) - 12.0 * 12.0 * 12.0).abs() < 1e-6);

    // 2. Curved body (0.5-chamfered box with a 5.0 fillet on a vertical edge) routed through
    //    `offset_solid_mapped_with_open` and `curved_shell_faces` with open bottom face:
    //    wall = 1.5 collapses the 0.5 top-right chamfer while preserving the 5.0 fillet.
    let chamfered_small =
        cadio_kernel::blend::chamfer_edges(&bx, &[top_edge], 0.5, Tolerance::default())
            .expect("chamfer box edge 0.5")
            .body;
    let vertical_edge = chamfered_small
        .edges
        .iter()
        .find(|e| {
            let p0 = chamfered_small.vertex(e.vertices[0]).unwrap().point;
            let p1 = chamfered_small.vertex(e.vertices[1]).unwrap().point;
            (p0.x + 10.0).abs() < 1e-6
                && (p1.x + 10.0).abs() < 1e-6
                && (p0.y + 10.0).abs() < 1e-6
                && (p1.y + 10.0).abs() < 1e-6
        })
        .expect("vertical edge")
        .id;
    let filleted = cadio_kernel::blend::fillet_edges(
        &chamfered_small,
        &[vertical_edge],
        5.0,
        Tolerance::default(),
    )
    .expect("fillet vertical edge")
    .body;
    let open_shell = shell(
        &filleted,
        &params(1.5, Some("bottom")),
        Tolerance::default(),
    )
    .expect("open shell evolves collapsed chamfer");
    validate(&open_shell).expect("open shell with collapsed chamfer validates");
}

// -------------------------------------------------------------------------------------------------
// Round 2 Stage-1 Closure: Curved, Concave, Multi-Hole, Multi-Shell, and NURBS Shelling
// -------------------------------------------------------------------------------------------------

#[test]
fn plate_with_multiple_holes_shells_preserving_inner_walls() {
    let tol = Tolerance::default();
    let hole_at = |cx: f64, cy: f64, r: f64| -> Vec<cadio_model::Segment> {
        let start = Point2::new(cx + r, cy);
        vec![cadio_model::Segment::Arc {
            centre: Point2::new(cx, cy),
            radius: r,
            from: start,
            to: start,
            turn: cadio_model::Turn::Cw,
        }]
    };
    let rect_hole = |x0: f64, y0: f64, x1: f64, y1: f64| -> Vec<cadio_model::Segment> {
        vec![
            cadio_model::Segment::Line {
                from: Point2::new(x0, y0),
                to: Point2::new(x0, y1),
            },
            cadio_model::Segment::Line {
                from: Point2::new(x0, y1),
                to: Point2::new(x1, y1),
            },
            cadio_model::Segment::Line {
                from: Point2::new(x1, y1),
                to: Point2::new(x1, y0),
            },
            cadio_model::Segment::Line {
                from: Point2::new(x1, y0),
                to: Point2::new(x0, y0),
            },
        ]
    };

    let profile = Profile::rectangle(40.0, 28.0).with_holes(vec![
        hole_at(-10.0, 0.0, 3.0),
        hole_at(10.0, 0.0, 3.0),
        rect_hole(-3.0, -7.0, 3.0, -3.0),
    ]);
    let plate = extrude(&profile, Limit::offset(4.0), Limit::offset(4.0), tol)
        .expect("multi-hole plate extrudes");

    let shelled = shell(&plate, &params(0.8, Some("top")), tol).expect("multi-hole plate shells");
    validate(&shelled).expect("shelled multi-hole plate validates");
    let mesh = tessellate(&shelled, tol).expect("shelled multi-hole plate tessellates");
    assert!(is_closed(&mesh), "shelled multi-hole plate must close");

    let solid_vol = mass::volume(&plate);
    let shell_vol = mass::volume(&shelled);
    assert!(shell_vol > 0.0 && shell_vol < solid_vol);

    let closed_hollow =
        shell(&plate, &params(0.8, Some("none")), tol).expect("closed multi-hole shell");
    validate(&closed_hollow).expect("closed hollow multi-hole plate validates");
    assert!(mass::volume(&closed_hollow) < solid_vol);
}

#[test]
fn polyline_sweep_l_path_shells_open_and_closed() {
    let tol = Tolerance::default();
    let path = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 18.0),
        Point3::new(16.0, 0.0, 18.0),
    ];
    let swept = cadio_kernel::sweep::sweep_along(
        &Profile::rectangle(8.0, 8.0),
        &path,
        Vector3::new(0.0, 1.0, 0.0),
        tol,
    )
    .expect("L-polyline sweep builds");

    let open_shell = shell(&swept, &params(0.9, Some("top")), tol).expect("open polyline shell");
    validate(&open_shell).expect("open polyline shell validates");
    let mesh = tessellate(&open_shell, tol).expect("open polyline shell mesh");
    assert!(is_closed(&mesh), "open polyline shell must be watertight");
    assert!(mass::volume(&open_shell) > 0.0 && mass::volume(&open_shell) < mass::volume(&swept));

    let closed_shell =
        shell(&swept, &params(0.9, Some("none")), tol).expect("closed polyline shell");
    validate(&closed_shell).expect("closed polyline shell validates");
    let c_mesh = tessellate(&closed_shell, tol).expect("closed polyline shell mesh");
    assert!(is_closed(&c_mesh));
}

#[test]
fn hemisphere_and_bounded_nurbs_loft_frustum_shell_cleanly() {
    let tol = Tolerance::default();
    // Analytic hemisphere: lower spherical cap + planar equator cap at z = 0.
    let r = 10.0;
    let equator_v = Vertex {
        id: EntityId::new(2),
        point: Point3::new(r, 0.0, 0.0),
        tolerance: tol,
    };
    let equator_edge = Edge {
        id: EntityId::new(3),
        curve: CurveRef(0),
        vertices: [equator_v.id, equator_v.id],
        tolerance: tol,
    };
    let mut hemi = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: tol,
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
                            pcurve: None,
                            edge: equator_edge.id,
                            sense: Sense::Reversed,
                        }],
                    }],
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
                            pcurve: None,
                            edge: equator_edge.id,
                            sense: Sense::Forward,
                        }],
                    }],
                    domain: None,
                    tolerance: tol,
                },
            ],
        }],
        edges: vec![equator_edge],
        vertices: vec![equator_v],
        surfaces: vec![
            SurfaceDef::Sphere {
                centre: Point3::new(0.0, 0.0, 0.0),
                radius: r,
            },
            SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
        ],
        curves: vec![CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: r,
            start: 0.0,
            span: TAU,
        }],
    };
    cadio_kernel::pcurve::fill_pcurves(&mut hemi);
    validate(&hemi).expect("analytic hemisphere validates");

    let hemi_bowl = shell(&hemi, &params(1.5, Some("top")), tol).expect("hemisphere open bowl");
    validate(&hemi_bowl).expect("hemisphere open bowl validates");
    let hemi_mesh = tessellate(&hemi_bowl, tol).expect("hemisphere mesh");
    assert!(is_closed(&hemi_mesh));

    // Bounded 3-section NURBS bulge loft frustum (tests NURBS Offset extension & trimming).
    let z_plane = |z: f64| {
        Plane::new(
            Point3::new(0.0, 0.0, z),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
    };
    // Smooth G1 rounded-square NURBS loft (exercises SurfaceDef::Nurbs / Offset & tangent extension).
    let rounded_sq = |size: f64, r: f64| -> Profile {
        let h = size * 0.5;
        let hr = h - r;
        let arc = |cx: f64, cy: f64, p0: (f64, f64), p1: (f64, f64)| cadio_model::Segment::Arc {
            centre: Point2::new(cx, cy),
            radius: r,
            from: Point2::new(p0.0, p0.1),
            to: Point2::new(p1.0, p1.1),
            turn: cadio_model::Turn::Ccw,
        };
        let line = |p0: (f64, f64), p1: (f64, f64)| cadio_model::Segment::Line {
            from: Point2::new(p0.0, p0.1),
            to: Point2::new(p1.0, p1.1),
        };
        Profile::from_segments(vec![
            line((-hr, -h), (hr, -h)),
            arc(hr, -hr, (hr, -h), (h, -hr)),
            line((h, -hr), (h, hr)),
            arc(hr, hr, (h, hr), (hr, h)),
            line((hr, h), (-hr, h)),
            arc(-hr, hr, (-hr, h), (-h, hr)),
            line((-h, hr), (-h, -hr)),
            arc(-hr, -hr, (-h, -hr), (-hr, -h)),
        ])
    };
    let loft_tol = Tolerance::stated(1e-5, 1e-7, 1e-3).expect("valid loft tolerance");
    let smooth_loft = cadio_kernel::loft::loft_sections_with_options(
        &[
            cadio_kernel::loft::LoftSection::new(rounded_sq(12.0, 2.5), z_plane(0.0)),
            cadio_kernel::loft::LoftSection::new(rounded_sq(8.0, 2.0), z_plane(16.0)),
        ],
        cadio_kernel::loft::LoftOptions {
            start_tangent: Some(Vector3::new(0.0, 0.0, 1.0)),
            end_tangent: Some(Vector3::new(0.0, 0.0, 1.0)),
            start_magnitude: 5.0,
            end_magnitude: 5.0,
            guides: Vec::new(),
        },
        loft_tol,
    )
    .expect("rounded tangent loft");
    let smooth_shell =
        shell(&smooth_loft, &params(0.6, Some("top")), loft_tol).expect("rounded loft shells open");
    validate(&smooth_shell).expect("shelled rounded loft validates");
    assert!(
        mass::volume(&smooth_shell) > 0.0
            && mass::volume(&smooth_shell) < mass::volume(&smooth_loft)
    );
}

#[test]
fn boss_cylinder_on_curved_solid_shells_and_records_journal() {
    let tol = Tolerance::default();
    let plate = boxy(20.0, 20.0, 5.0, 5.0);
    let boss = extrude_on(
        &Profile::circle(6.0),
        Plane::new(
            Point3::new(0.0, 0.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(3.0),
        Limit::offset(7.0),
        tol,
    )
    .expect("boss cylinder");
    let fused = cadio_kernel::solid_boolean::combine_bodies(
        &plate,
        &boss,
        cadio_kernel::capability::BooleanOperation::Union,
        tol,
    )
    .expect("fused plate+boss");

    let (shelled, journal) =
        cadio_kernel::shell::shell_journalled(&fused, &params(1.2, Some("bottom")), tol)
            .expect("plate+boss shells");
    validate(&shelled).expect("shelled plate+boss validates");
    let mesh = tessellate(&shelled, tol).expect("shelled plate+boss tessellates");
    assert!(is_closed(&mesh), "shelled plate+boss must be watertight");
    assert!(mass::volume(&shelled) > 0.0 && mass::volume(&shelled) < mass::volume(&fused));
    assert!(
        !journal.is_empty(),
        "topology journal must record offset/rim entities"
    );

    // Wall larger than boss cylinder radius (6.0) must refuse cleanly.
    let err = shell(&fused, &params(6.5, Some("bottom")), tol).expect_err("wall >= r=6 collapses");
    assert!(!err.to_string().is_empty());
}

#[test]
fn multi_shell_and_planar_nurbs_edge_bodies_shell_cleanly() {
    let tol = Tolerance::default();
    // Multi-shell disjoint body built from two boxes translated apart.
    let b1 = boxy(10.0, 10.0, 5.0, 5.0).translated([-15.0, 0.0, 0.0]);
    let mut b2 = boxy(10.0, 10.0, 5.0, 5.0).translated([15.0, 0.0, 0.0]);
    let bump = |id: EntityId| EntityId::new(id.value() + 10_000);
    for v in &mut b2.vertices {
        v.id = bump(v.id);
    }
    for e in &mut b2.edges {
        e.id = bump(e.id);
        e.vertices = [bump(e.vertices[0]), bump(e.vertices[1])];
    }
    for f in &mut b2.shells[0].faces {
        f.id = bump(f.id);
        for l in &mut f.loops {
            for c in &mut l.coedges {
                c.edge = bump(c.edge);
            }
        }
    }
    let b1_surf_n = b1.surfaces.len();
    let b1_curve_n = b1.curves.len();
    for f in &mut b2.shells[0].faces {
        f.surface = SurfaceRef(f.surface.0 + b1_surf_n);
    }
    for e in &mut b2.edges {
        e.curve = CurveRef(e.curve.0 + b1_curve_n);
    }
    let mut surfaces = b1.surfaces.clone();
    surfaces.extend(b2.surfaces.clone());
    let mut curves = b1.curves.clone();
    curves.extend(b2.curves.clone());
    let multi = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(900),
        sweep: None,
        shells: vec![b1.shells[0].clone(), b2.shells[0].clone()],
        edges: [b1.edges, b2.edges].concat(),
        vertices: [b1.vertices, b2.vertices].concat(),
        surfaces,
        curves,
        tolerance: tol,
    };
    let multi_shelled_open = shell(&multi, &params(1.0, None), tol).expect("multi-shell open top");
    validate(&multi_shelled_open).expect("multi-shell open top validates");
    let expected_open_multi = 2.0 * (10.0_f64.powi(3) - 8.0 * 8.0 * 9.0);
    assert!((mass::volume(&multi_shelled_open) - expected_open_multi).abs() < 1e-4);

    let multi_shelled =
        shell(&multi, &params(1.0, Some("none")), tol).expect("multi-shell closed hollow");
    validate(&multi_shelled).expect("multi-shell hollow validates");
    assert_eq!(multi_shelled.shells.len(), 4);
    let expected = 2.0 * (10.0_f64.powi(3) - 8.0_f64.powi(3));
    let multi_vol = mass::volume(&multi_shelled);
    assert!(
        (multi_vol - expected).abs() < 1e-4,
        "multi-shell volume {multi_vol} vs {expected} (shells={})",
        multi_shelled.shells.len()
    );

    // Planar box with linear CurveDef::Nurbs edges shells through direct planar path.
    let mut nurbs_box = boxy(12.0, 12.0, 6.0, 6.0);
    for e in &nurbs_box.edges {
        if let CurveDef::Line {
            origin,
            direction,
            length,
        } = nurbs_box.curves[e.curve.0]
        {
            let start = origin;
            let end = origin + direction * length;
            let mid1 = start + (end - start) * (1.0 / 3.0);
            let mid2 = start + (end - start) * (2.0 / 3.0);
            let nc = cadio_model::nurbs::NurbsCurve::new(
                3,
                vec![start, mid1, mid2, end],
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .expect("linear nurbs");
            nurbs_box.curves[e.curve.0] = CurveDef::Nurbs(nc);
        }
    }
    let nurbs_shelled = shell(&nurbs_box, &params(1.5, Some("top")), tol)
        .expect("planar box with NURBS edges shells");
    validate(&nurbs_shelled).expect("shelled planar NURBS-edge box validates");
    let expected_open = 12.0 * 12.0 * 12.0 - 9.0 * 9.0 * 10.5;
    assert!((mass::volume(&nurbs_shelled) - expected_open).abs() < 1e-4);
}
