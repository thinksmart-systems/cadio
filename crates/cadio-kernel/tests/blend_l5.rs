use cadio_kernel::{Hole, cut_through_hole};
use cadio_kernel::{
    KernelError,
    blend::{
        BlendContinuity, OverflowMode, RadiusLaw, chamfer_edges, fillet_edges,
        fillet_edges_chordal, fillet_edges_g2, fillet_edges_variable,
        fillet_edges_variable_with_continuity, fillet_edges_with_overflow, fillet_face_to_face,
        fillet_vertex_setback,
    },
    capability::{BooleanOperation, Capability, Limit},
    extrude::extrude,
    fuse::general_fuse,
    loft::{LoftSection, loft_sections},
    mass, nurbs_ops, pcurve, tessellate, validate,
};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsCurve,
    NurbsSurface, Plane, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3,
    Vertex,
};

fn box_body(dx: f64, dy: f64, dz: f64) -> Body {
    let mut b = extrude(
        &Profile::rectangle(dx, dy),
        Limit::offset(dz * 0.5),
        Limit::offset(dz * 0.5),
        Tolerance::default(),
    )
    .expect("box");
    b.sweep = None;
    b
}

fn corner(body: &Body, x: f64, y: f64, z: f64) -> EntityId {
    let target = Point3::new(x, y, z);
    body.vertices
        .iter()
        .min_by(|a, b| {
            a.point
                .distance(target)
                .total_cmp(&b.point.distance(target))
        })
        .expect("vertex")
        .id
}

fn edge_between(body: &Body, v0: EntityId, v1: EntityId) -> EntityId {
    body.edges
        .iter()
        .find(|e| {
            (e.vertices[0] == v0 && e.vertices[1] == v1)
                || (e.vertices[0] == v1 && e.vertices[1] == v0)
        })
        .expect("edge")
        .id
}

fn pyramid_body() -> (Body, EntityId) {
    let tol = Tolerance::default();
    let pts = [
        Point3::new(-5.0, -5.0, 0.0),
        Point3::new(5.0, -5.0, 0.0),
        Point3::new(5.0, 5.0, 0.0),
        Point3::new(-5.0, 5.0, 0.0),
        Point3::new(0.0, 0.0, 10.0),
    ];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &point)| Vertex {
            id: EntityId::new((i + 1) as u64),
            point,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut add_edge = |id: u64, a: usize, b: usize| {
        let p0 = pts[a];
        let p1 = pts[b];
        let cref = CurveRef(curves.len());
        curves.push(CurveDef::Line {
            origin: p0,
            direction: (p1 - p0).normalized().unwrap(),
            length: p0.distance(p1),
        });
        edges.push(Edge {
            id: EntityId::new(id),
            curve: cref,
            vertices: [EntityId::new((a + 1) as u64), EntityId::new((b + 1) as u64)],
            tolerance: tol,
        });
    };
    add_edge(10, 0, 1);
    add_edge(11, 1, 2);
    add_edge(12, 2, 3);
    add_edge(13, 3, 0);
    add_edge(14, 0, 4);
    add_edge(15, 1, 4);
    add_edge(16, 2, 4);
    add_edge(17, 3, 4);

    let mut surfaces = Vec::new();
    let mut faces = Vec::new();
    let mut add_face =
        |id: u64, p0: Point3, p1: Point3, p2: Point3, loop_edges: &[(u64, Sense)]| {
            let n = (p1 - p0).cross(p2 - p0).normalized().unwrap();
            let sref = SurfaceRef(surfaces.len());
            surfaces.push(SurfaceDef::plane(p0, n));
            faces.push(Face {
                id: EntityId::new(id),
                surface: sref,
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: loop_edges
                        .iter()
                        .map(|&(eid, sense)| Coedge {
                            edge: EntityId::new(eid),
                            sense,
                            pcurve: None,
                        })
                        .collect(),
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            });
        };
    add_face(
        20,
        pts[0],
        pts[3],
        pts[2],
        &[
            (13, Sense::Reversed),
            (12, Sense::Reversed),
            (11, Sense::Reversed),
            (10, Sense::Reversed),
        ],
    );
    add_face(
        21,
        pts[0],
        pts[1],
        pts[4],
        &[
            (10, Sense::Forward),
            (15, Sense::Forward),
            (14, Sense::Reversed),
        ],
    );
    add_face(
        22,
        pts[1],
        pts[2],
        pts[4],
        &[
            (11, Sense::Forward),
            (16, Sense::Forward),
            (15, Sense::Reversed),
        ],
    );
    add_face(
        23,
        pts[2],
        pts[3],
        pts[4],
        &[
            (12, Sense::Forward),
            (17, Sense::Forward),
            (16, Sense::Reversed),
        ],
    );
    add_face(
        24,
        pts[3],
        pts[0],
        pts[4],
        &[
            (13, Sense::Forward),
            (14, Sense::Forward),
            (17, Sense::Reversed),
        ],
    );

    let mut body = Body {
        id: EntityId::new(100),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell { faces }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut body);
    validate::validate(&body).expect("valid pyramid");
    (body, EntityId::new(5))
}

/// Build a closed solid with two curved NURBS side faces meeting along a 2-edge tangent chain.
fn curved_nurbs_chain_solid() -> (Body, Vec<EntityId>) {
    let tol = Tolerance::default();
    // Extrude a rounded-D profile (curved NURBS top/front and flat bottom) or build a NURBS-faced solid:
    // Here we build a solid with bottom plane z=0, back plane x=0, two planar end caps y=0 & y=10,
    // and two curved cubic NURBS faces meeting along a 2-edge tangent spline crest at z=6, x=4.
    let c_left_0 = NurbsCurve::new(
        3,
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 3.3, 0.0),
            Point3::new(0.0, 6.6, 0.0),
            Point3::new(0.0, 10.0, 0.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .unwrap();
    let _ = c_left_0;

    // Use two tangent-continuous curved NURBS edges along a gentle arc-like spline on a cylinder-like NURBS wedge:
    let mut b = extrude(
        &Profile::circle(6.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("cyl");
    b.sweep = None;

    // Convert cylinder face to NURBS surface and split its top rim into a 2-edge NURBS-NURBS chain
    let mut nurbs_body = b.clone();
    for s in &mut nurbs_body.surfaces {
        if let SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } = *s
        {
            // Keep cylinder or replace planar top with a curved NURBS dome? Even simpler:
            // Convert the cylinder surface to a rational NURBS surface and keep top plane, OR
            // convert both top and side to NURBS surfaces!
            let _ = (origin, axis, radius);
        }
    }

    // Build a 2-edge tangent chain on a curved NURBS-NURBS solid:
    // Bottom z=0, x in [0, 8], y in [0, 10], with a gently curved NURBS top surface and curved NURBS front surface.
    let make_nurbs_surf = |grid: Vec<Vec<Point3>>| -> SurfaceDef {
        SurfaceDef::Nurbs(Box::new(
            NurbsSurface::new(
                3,
                3,
                grid,
                vec![vec![1.0; 4]; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        ))
    };

    // Crest edge from (8, 0, 6) to (8, 10, 6) with zero slope at y=0 and y=10 (so it meets the planar end caps perpendicularly)
    // and curved interior, split at v = 0.5 into two tangent-continuous cubic NURBS edges.
    let mut top_grid = Vec::with_capacity(4);
    for iu in 0..4 {
        let u = iu as f64 / 3.0;
        let x_base = 8.0 * u;
        let mut row = Vec::with_capacity(4);
        for iv in 0..4 {
            let bump = if iu == 1 || iu == 2 { 0.4 } else { 0.0 };
            let x = x_base;
            let y = 10.0 * (iv as f64 / 3.0);
            let z = 6.0 + bump;
            row.push(Point3::new(x, y, z));
        }
        top_grid.push(row);
    }
    let mut front_grid = Vec::with_capacity(4);
    for iu in 0..4 {
        let u = iu as f64 / 3.0;
        let z_base = 6.0 * u;
        let mut row = Vec::with_capacity(4);
        for iv in 0..4 {
            let x = 8.0 + if iu == 1 || iu == 2 { 0.3 } else { 0.0 };
            let y = 10.0 * (iv as f64 / 3.0);
            let z = z_base;
            row.push(Point3::new(x, y, z));
        }
        front_grid.push(row);
    }

    let s_top = make_nurbs_surf(top_grid);
    let s_front = make_nurbs_surf(front_grid);
    let SurfaceDef::Nurbs(ref top_n) = s_top else {
        unreachable!()
    };
    let SurfaceDef::Nurbs(ref front_n) = s_front else {
        unreachable!()
    };
    let _ = (top_n, front_n);

    // Extract exact boundary curves at u=1 of top_n (= u=1 of front_n) and split at v=0.5
    let crest_full = NurbsCurve::new(
        3,
        vec![
            Point3::new(8.0, 0.0, 6.0),
            Point3::new(8.0, 10.0 / 3.0, 6.0),
            Point3::new(8.0, 20.0 / 3.0, 6.0),
            Point3::new(8.0, 10.0, 6.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .unwrap();
    let (crest_0, crest_1) = nurbs_ops::split_curve(&crest_full, 0.5).unwrap();
    let mid_crest = crest_0.point_at(crest_0.domain()[1]);

    let top_back_edge = NurbsCurve::new(
        3,
        vec![
            Point3::new(0.0, 0.0, 6.0),
            Point3::new(0.0, 10.0 / 3.0, 6.0),
            Point3::new(0.0, 20.0 / 3.0, 6.0),
            Point3::new(0.0, 10.0, 6.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .unwrap();
    let front_bot_edge = NurbsCurve::new(
        3,
        vec![
            Point3::new(8.0, 0.0, 0.0),
            Point3::new(8.0, 10.0 / 3.0, 0.0),
            Point3::new(8.0, 20.0 / 3.0, 0.0),
            Point3::new(8.0, 10.0, 0.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .unwrap();

    let top_y0 = NurbsCurve::new(
        3,
        vec![
            Point3::new(0.0, 0.0, 6.0),
            Point3::new(8.0 / 3.0, 0.0, 6.4),
            Point3::new(16.0 / 3.0, 0.0, 6.4),
            Point3::new(8.0, 0.0, 6.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .unwrap();
    let top_y1 = NurbsCurve::new(
        3,
        vec![
            Point3::new(0.0, 10.0, 6.0),
            Point3::new(8.0 / 3.0, 10.0, 6.4),
            Point3::new(16.0 / 3.0, 10.0, 6.4),
            Point3::new(8.0, 10.0, 6.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .unwrap();
    let front_y0 = NurbsCurve::new(
        3,
        vec![
            Point3::new(8.0, 0.0, 0.0),
            Point3::new(8.3, 0.0, 2.0),
            Point3::new(8.3, 0.0, 4.0),
            Point3::new(8.0, 0.0, 6.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .unwrap();
    let front_y1 = NurbsCurve::new(
        3,
        vec![
            Point3::new(8.0, 10.0, 0.0),
            Point3::new(8.3, 10.0, 2.0),
            Point3::new(8.3, 10.0, 4.0),
            Point3::new(8.0, 10.0, 6.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .unwrap();

    let v_pts = [
        Point3::new(0.0, 0.0, 0.0),  // 1
        Point3::new(8.0, 0.0, 0.0),  // 2
        Point3::new(8.0, 10.0, 0.0), // 3
        Point3::new(0.0, 10.0, 0.0), // 4
        Point3::new(0.0, 0.0, 6.0),  // 5
        Point3::new(8.0, 0.0, 6.0),  // 6
        mid_crest,                   // 7
        Point3::new(8.0, 10.0, 6.0), // 8
        Point3::new(0.0, 10.0, 6.0), // 9
    ];
    let vertices: Vec<Vertex> = v_pts
        .iter()
        .enumerate()
        .map(|(i, &point)| Vertex {
            id: EntityId::new((i + 1) as u64),
            point,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut push_c = |id: u64, c: CurveDef, a: u64, b: u64| {
        let cref = CurveRef(curves.len());
        curves.push(c);
        edges.push(Edge {
            id: EntityId::new(id),
            curve: cref,
            vertices: [EntityId::new(a), EntityId::new(b)],
            tolerance: tol,
        });
    };
    let line = |a: usize, b: usize| {
        let p0 = v_pts[a - 1];
        let p1 = v_pts[b - 1];
        CurveDef::Line {
            origin: p0,
            direction: (p1 - p0).normalized().unwrap(),
            length: p0.distance(p1),
        }
    };
    push_c(10, line(1, 2), 1, 2);
    push_c(11, CurveDef::Nurbs(front_bot_edge), 2, 3);
    push_c(12, line(3, 4), 3, 4);
    push_c(13, line(4, 1), 4, 1);
    push_c(14, line(1, 5), 1, 5);
    push_c(15, CurveDef::Nurbs(front_y0), 2, 6);
    push_c(16, CurveDef::Nurbs(front_y1), 3, 8);
    push_c(17, line(4, 9), 4, 9);
    push_c(18, CurveDef::Nurbs(top_y0), 5, 6);
    push_c(19, CurveDef::Nurbs(crest_0), 6, 7);
    push_c(20, CurveDef::Nurbs(crest_1), 7, 8);
    push_c(21, CurveDef::Nurbs(top_y1), 9, 8);
    push_c(22, CurveDef::Nurbs(top_back_edge), 5, 9);

    let surfaces = vec![
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)), // 0 bottom
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(-1.0, 0.0, 0.0)), // 1 back
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, -1.0, 0.0)), // 2 y=0
        SurfaceDef::plane(Point3::new(0.0, 10.0, 0.0), Vector3::new(0.0, 1.0, 0.0)), // 3 y=10
        s_top,                                                                       // 4 top NURBS
        s_front, // 5 front NURBS
    ];
    let mk_face = |id: u64, sref: usize, sense: Sense, ces: &[(u64, Sense)]| Face {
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
        domain: if sref >= 4 {
            Some(cadio_model::Domain::new(0.0, 1.0, 0.0, 1.0))
        } else {
            None
        },
        tolerance: tol,
    };
    let faces = vec![
        mk_face(
            30,
            0,
            Sense::Forward,
            &[
                (10, Sense::Reversed),
                (13, Sense::Reversed),
                (12, Sense::Reversed),
                (11, Sense::Reversed),
            ],
        ),
        mk_face(
            31,
            1,
            Sense::Forward,
            &[
                (13, Sense::Forward),
                (14, Sense::Forward),
                (22, Sense::Forward),
                (17, Sense::Reversed),
            ],
        ),
        mk_face(
            32,
            2,
            Sense::Forward,
            &[
                (10, Sense::Forward),
                (15, Sense::Forward),
                (18, Sense::Reversed),
                (14, Sense::Reversed),
            ],
        ),
        mk_face(
            33,
            3,
            Sense::Forward,
            &[
                (12, Sense::Forward),
                (17, Sense::Forward),
                (21, Sense::Forward),
                (16, Sense::Reversed),
            ],
        ),
        mk_face(
            34,
            4,
            Sense::Forward,
            &[
                (18, Sense::Forward),
                (19, Sense::Forward),
                (20, Sense::Forward),
                (21, Sense::Reversed),
                (22, Sense::Reversed),
            ],
        ),
        mk_face(
            35,
            5,
            Sense::Reversed,
            &[
                (11, Sense::Forward),
                (16, Sense::Forward),
                (20, Sense::Reversed),
                (19, Sense::Reversed),
                (15, Sense::Reversed),
            ],
        ),
    ];
    let mut body = Body {
        id: EntityId::new(200),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell { faces }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut body);
    validate::validate(&body).expect("valid curved NURBS chain solid");
    (body, vec![EntityId::new(19), EntityId::new(20)])
}

#[test]
fn g2_curvature_continuous_fillet_matches_normals_curvatures_and_differs_from_g1() {
    let body = box_body(10.0, 10.0, 10.0);
    let e = edge_between(
        &body,
        corner(&body, 5.0, -5.0, 5.0),
        corner(&body, 5.0, 5.0, 5.0),
    );
    let tol = Tolerance::default();
    let res_g1 = fillet_edges_variable_with_continuity(
        &body,
        &[e],
        RadiusLaw::Constant(1.5),
        BlendContinuity::G1Circular,
        tol,
    )
    .expect("G1 blend");
    let res_g2 = fillet_edges_g2(&body, &[e], 1.5, tol).expect("G2 blend");

    validate::validate(&res_g2.body).expect("valid G2 body");
    let mesh_g2 = tessellate::tessellate(&res_g2.body, tol).expect("G2 mesh");
    assert!(tessellate::is_closed(&mesh_g2), "G2 mesh must be closed");

    let vol_g1 = mass::volume(&res_g1.body);
    let vol_g2 = mass::volume(&res_g2.body);
    assert!(
        (vol_g1 - vol_g2).abs() > 1e-2,
        "G2 volume ({vol_g2}) must differ from G1 volume ({vol_g1})"
    );

    // Check degree-5 cross-section and zero normal curvature at rail boundaries (matching flat planes)
    let g2_nurbs = res_g2
        .body
        .surfaces
        .iter()
        .filter_map(|s| match s {
            SurfaceDef::Nurbs(n) if n.degree_v == 5 => Some(n),
            _ => None,
        })
        .next()
        .expect("G2 degree-5 NURBS ribbon surface");

    let d2_v0 = nurbs_ops::evaluate_surface_d2(g2_nurbs, 0.5, 0.0);
    let d2_v1 = nurbs_ops::evaluate_surface_d2(g2_nurbs, 0.5, 1.0);
    let k_v0 = (d2_v0.dvv.dot(d2_v0.normal)).abs() / d2_v0.dv.length().powi(2).max(1e-12);
    let k_v1 = (d2_v1.dvv.dot(d2_v1.normal)).abs() / d2_v1.dv.length().powi(2).max(1e-12);
    assert!(
        k_v0 < 1e-6,
        "G2 rail v=0 normal curvature {k_v0} must match plane (0)"
    );
    assert!(
        k_v1 < 1e-6,
        "G2 rail v=1 normal curvature {k_v1} must match plane (0)"
    );

    // Also verify variable-radius G2 blend
    let res_var_g2 = fillet_edges_variable_with_continuity(
        &body,
        &[e],
        RadiusLaw::Smooth {
            start: 0.8,
            end: 2.0,
        },
        BlendContinuity::G2Curvature,
        tol,
    )
    .expect("variable G2 blend");
    validate::validate(&res_var_g2.body).expect("valid variable G2 body");
    let mesh_var_g2 = tessellate::tessellate(&res_var_g2.body, tol).expect("var G2 mesh");
    assert!(
        tessellate::is_closed(&mesh_var_g2),
        "variable G2 mesh closed"
    );
}

#[test]
fn nurbs_nurbs_multi_edge_variable_and_chordal_blend_closes_with_pcurves() {
    let (body, chain) = curved_nurbs_chain_solid();
    let tol = Tolerance::default();

    let res_var = fillet_edges_variable(
        &body,
        &chain,
        RadiusLaw::Linear {
            start: 0.5,
            end: 1.0,
        },
        tol,
    )
    .expect("NURBS-NURBS variable multi-edge chain");
    validate::validate(&res_var.body).expect("valid NURBS-NURBS variable body");
    let mesh_var = tessellate::tessellate(&res_var.body, tol).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_var),
        "NURBS-NURBS variable mesh closed"
    );

    // Verify every coedge has a valid synchronized PCurve
    for f in res_var.body.shells.iter().flat_map(|s| &s.faces) {
        let surf = res_var.body.surface(f.surface).expect("surface");
        for c in f.loops.iter().flat_map(|l| &l.coedges) {
            let pc = c.pcurve.as_ref().expect("synchronized PCurve present");
            let e = res_var.body.edge(c.edge).expect("edge");
            let cv = res_var.body.curve(e.curve).expect("curve");
            assert!(
                pcurve::agrees(surf, cv, pc, tol.linear * 128.0),
                "PCurve disagrees on Face({}) Edge({})",
                f.id.value(),
                c.edge.value()
            );
        }
    }

    let res_chord = fillet_edges_chordal(&body, &chain, 1.0, tol)
        .expect("NURBS-NURBS chordal multi-edge chain");
    validate::validate(&res_chord.body).expect("valid NURBS-NURBS chordal body");
    let mesh_chord = tessellate::tessellate(&res_chord.body, tol).expect("chord mesh");
    assert!(
        tessellate::is_closed(&mesh_chord),
        "NURBS-NURBS chordal mesh closed"
    );
}

#[test]
fn four_edge_converging_vertex_setback_closes_watertight() {
    let (body, apex) = pyramid_body();
    let tol = Tolerance::default();
    let res = fillet_vertex_setback(&body, apex, 0.5, 1.5, tol)
        .expect("4-edge converging vertex setback");
    validate::validate(&res.body).expect("valid 4-edge setback body");
    let mesh = tessellate::tessellate(&res.body, tol).expect("setback mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "4-edge setback mesh must be closed"
    );
    // 1 base + 4 trimmed sides + 4 ribbons + 8 (2N) corner patches = 17 faces
    assert_eq!(res.body.shells[0].faces.len(), 17);
}

#[test]
fn narrow_face_overflow_rollover_and_absorption_refusal() {
    let tol = Tolerance::default();
    // Narrow box 2.0 x 10.0 x 10.0
    let body = box_body(2.0, 10.0, 10.0);
    let e_blend = edge_between(
        &body,
        corner(&body, 1.0, -5.0, 5.0),
        corner(&body, 1.0, 5.0, 5.0),
    );
    let e_keep = edge_between(
        &body,
        corner(&body, -1.0, -5.0, 5.0),
        corner(&body, -1.0, 5.0, 5.0),
    );

    // 1. Without keep-edge / rollover path, radius 2.5 overflows and absorbs the narrow top face (width 2.0)
    let err_no_keep = fillet_edges_with_overflow(
        &body,
        &[e_blend],
        &[],
        2.5,
        OverflowMode::TrimAtKeepEdge,
        tol,
    )
    .unwrap_err();
    assert!(
        matches!(
            err_no_keep,
            KernelError::Unsupported {
                capability: Capability::FilletFourEdges,
                ..
            }
        ),
        "{err_no_keep}"
    );
    assert!(err_no_keep.to_string().contains("Face("), "{err_no_keep}");

    // 2. With keep-edge and RollOverKeepEdge, rolls over cleanly onto the side face
    let res_roll = fillet_edges_with_overflow(
        &body,
        &[e_blend],
        &[e_keep],
        2.5,
        OverflowMode::RollOverKeepEdge,
        tol,
    )
    .expect("RollOverKeepEdge succeeds");
    validate::validate(&res_roll.body).expect("valid rollover");
    let mesh_roll = tessellate::tessellate(&res_roll.body, tol).expect("roll mesh");
    assert!(tessellate::is_closed(&mesh_roll));

    // 3. Double-narrow box 2.0 x 10.0 x 1.0: RollOverKeepEdge overflows adj_face too and names absorbed Face(id)
    let thin = box_body(2.0, 10.0, 1.0);
    let e_b2 = edge_between(
        &thin,
        corner(&thin, 1.0, -5.0, 0.5),
        corner(&thin, 1.0, 5.0, 0.5),
    );
    let e_k2 = edge_between(
        &thin,
        corner(&thin, -1.0, -5.0, 0.5),
        corner(&thin, -1.0, 5.0, 0.5),
    );
    let err_absorb = fillet_edges_with_overflow(
        &thin,
        &[e_b2],
        &[e_k2],
        2.5,
        OverflowMode::RollOverKeepEdge,
        tol,
    )
    .unwrap_err();
    assert!(
        matches!(
            err_absorb,
            KernelError::Unsupported {
                capability: Capability::FilletFourEdges,
                ..
            }
        ),
        "{err_absorb}"
    );
    assert!(err_absorb.to_string().contains("Face("), "{err_absorb}");
}

#[test]
fn l5_freeform_blends_determinism() {
    let tol = Tolerance::default();
    let body = box_body(10.0, 10.0, 10.0);
    let e = edge_between(
        &body,
        corner(&body, 5.0, -5.0, 5.0),
        corner(&body, 5.0, 5.0, 5.0),
    );
    let a = fillet_edges_g2(&body, &[e], 1.2, tol).expect("g2 a");
    let b = fillet_edges_g2(&body, &[e], 1.2, tol).expect("g2 b");
    assert_eq!(a.body.shells[0].faces.len(), b.body.shells[0].faces.len());
    assert_eq!(a.body.edges.len(), b.body.edges.len());
    assert!((mass::volume(&a.body) - mass::volume(&b.body)).abs() < 1e-12);

    let (pyr, apex) = pyramid_body();
    let s1 = fillet_vertex_setback(&pyr, apex, 0.5, 1.5, tol).expect("setback 1");
    let s2 = fillet_vertex_setback(&pyr, apex, 0.5, 1.5, tol).expect("setback 2");
    assert_eq!(s1.body.shells[0].faces.len(), s2.body.shells[0].faces.len());
    assert_eq!(s1.body.edges.len(), s2.body.edges.len());
    assert!((mass::volume(&s1.body) - mass::volume(&s2.body)).abs() < 1e-12);
}

#[test]
fn fillet_edge_on_holed_cap_preserves_closed_inner_hole_loop() {
    let tol = Tolerance::default();
    let plate = box_body(20.0, 10.0, 10.0);
    let mut bored = cut_through_hole(&plate, Hole::at(0.0, 0.0, 3.0)).expect("bore");
    bored.sweep = None;

    // Replace top +Z planar cap with a bilinear NURBS cap to mirror a holed B-spline cap solid.
    let top_idx = bored.shells[0]
        .faces
        .iter()
        .position(|f| {
            matches!(
                bored.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. }) if normal.z > 0.9
            )
        })
        .expect("top face");
    let nurbs = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(-10.0, -5.0, 5.0), Point3::new(-10.0, 5.0, 5.0)],
            vec![Point3::new(10.0, -5.0, 5.0), Point3::new(10.0, 5.0, 5.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("bilinear nurbs");
    let surf_id = bored.shells[0].faces[top_idx].surface;
    bored.surfaces[surf_id.0] = SurfaceDef::Nurbs(Box::new(nurbs));
    bored.shells[0].faces[top_idx].sense = Sense::Forward;
    bored.shells[0].faces[top_idx].domain = None;
    for l in &mut bored.shells[0].faces[top_idx].loops {
        for c in &mut l.coedges {
            c.pcurve = None;
        }
    }
    validate::validate(&bored).expect("bored bspline cap valid");

    // Fillet a bottom edge on the holed planar cap: inner circular hole loop must be preserved.
    let e_bot = edge_between(
        &bored,
        corner(&bored, -10.0, -5.0, -5.0),
        corner(&bored, 10.0, -5.0, -5.0),
    );
    let res = fillet_edges(&bored, &[e_bot], 1.0, tol).expect("fillet on holed planar cap");
    validate::validate(&res.body).expect("valid topology after fillet");
    let mesh = tessellate::tessellate(&res.body, tol).expect("tessellate");
    assert!(
        tessellate::is_closed(&mesh),
        "filleted holed solid is closed"
    );
    let expected_vol = 2000.0
        - std::f64::consts::PI * 9.0 * 10.0
        - 20.0 * 1.0 * (1.0 - std::f64::consts::PI / 4.0);
    let actual_vol = mass::volume(&res.body);
    assert!(
        (actual_vol - expected_vol).abs() < 5e-3,
        "volume {actual_vol} vs {expected_vol}"
    );
}

#[test]
fn fillet_straight_edge_at_tangent_cylinder_seam_and_refuse_transverse_curved_end() {
    // 1. Independent rounded-corner block: fillet top-left edge (r1 = 3.0) to produce a G1 tangent
    //    cylinder face along x = -10, then fillet the vertical front-left edge (r2 = 0.5) which
    //    terminates against that tangent cylinder face.
    let base = box_body(20.0, 12.0, 16.0);
    let e_top_left = edge_between(
        &base,
        corner(&base, -10.0, -6.0, 8.0),
        corner(&base, -10.0, 6.0, 8.0),
    );
    let mut rounded = fillet_edges(&base, &[e_top_left], 3.0, Tolerance::default())
        .expect("initial corner fillet")
        .body;
    // Mirror STEP-imported bodies where body.tolerance is coarser than vertex/edge tolerances.
    rounded.tolerance = Tolerance::for_scale(20.0);
    validate::validate(&rounded).expect("rounded body valid");

    let e_vert = edge_between(
        &rounded,
        corner(&rounded, -10.0, -6.0, -8.0),
        corner(&rounded, -10.0, -6.0, 5.0),
    );
    let res = fillet_edges(&rounded, &[e_vert], 0.5, rounded.tolerance)
        .expect("fillet edge meeting tangent cylinder");
    validate::validate(&res.body).expect("valid topology after tangent-cap fillet");
    let mesh = tessellate::tessellate(&res.body, res.body.tolerance).expect("tessellate");
    assert!(
        tessellate::is_closed(&mesh),
        "tangent-cap filleted solid must tessellate watertightly"
    );
    let expected_vol = 20.0 * 12.0 * 16.0
        - 12.0 * 9.0 * (1.0 - std::f64::consts::PI / 4.0)
        - 13.0 * 0.25 * (1.0 - std::f64::consts::PI / 4.0);
    let actual_vol = mass::volume(&res.body);
    assert!(
        (actual_vol - expected_vol).abs() < 1e-2,
        "volume {actual_vol} vs {expected_vol}"
    );

    // 2. Genuine refusal contract: a vertical edge ending transversely against a non-tangent
    //    curved cap (e.g. a NURBS cap) must still be refused with "is not a plane".
    let mut capped = box_body(10.0, 10.0, 10.0);
    let top_idx = capped.shells[0]
        .faces
        .iter()
        .position(|f| {
            matches!(
                capped.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. }) if normal.z > 0.9
            )
        })
        .expect("top face");
    let nurbs = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(-5.0, -5.0, 5.0), Point3::new(-5.0, 5.0, 5.0)],
            vec![Point3::new(5.0, -5.0, 5.0), Point3::new(5.0, 5.0, 5.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("nurbs");
    let s_id = capped.shells[0].faces[top_idx].surface;
    capped.surfaces[s_id.0] = SurfaceDef::Nurbs(Box::new(nurbs));
    let e_transverse_end = edge_between(
        &capped,
        corner(&capped, 5.0, -5.0, -5.0),
        corner(&capped, 5.0, -5.0, 5.0),
    );
    let err = fillet_edges(&capped, &[e_transverse_end], 0.5, Tolerance::default()).unwrap_err();
    assert!(
        matches!(
            err,
            KernelError::Unsupported {
                capability: Capability::FilletFourEdges,
                ..
            }
        ),
        "{err}"
    );
    assert!(err.to_string().contains("is not a plane"), "{err}");
}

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
            shells: vec![Shell { faces }],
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
            faces: vec![
                Face {
                    id: EntityId::new(10),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: eq_edge.id,
                            sense: Sense::Forward,
                            pcurve: None,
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
