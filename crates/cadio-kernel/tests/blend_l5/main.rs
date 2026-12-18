#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::{
    Hole, KernelError,
    blend::{
        BlendContinuity, OverflowMode, RadiusLaw, chamfer_edges, fillet_edges,
        fillet_edges_chordal, fillet_edges_g2, fillet_edges_variable,
        fillet_edges_variable_with_continuity, fillet_edges_with_overflow, fillet_face_to_face,
        fillet_vertex_setback,
    },
    capability::{BooleanOperation, Capability, Limit},
    cut_through_hole,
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
        shells: vec![Shell::new(faces)],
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
    // The solid has bottom plane z=0, back plane x=0, two planar end caps y=0 & y=10,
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
        shells: vec![Shell::new(faces)],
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

mod freeform;
mod post_boolean_and_faces;
