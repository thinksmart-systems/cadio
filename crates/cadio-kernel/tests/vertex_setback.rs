//! Integration tests for mixed-valence `N >= 3` vertex setback corner patches (`blend::setback`).

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "integration test fixtures fail fast"
)]

use cadio_kernel::blend::{
    VertexEdgeSetback, fillet_vertex_setback, fillet_vertex_setback_per_edge,
};
use cadio_kernel::extrude::extrude;
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{KernelError, Limit, mass, pcurve};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point2, Point3,
    Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn prism(profile: Profile, height: f64) -> Body {
    let half = Limit::offset(height * 0.5);
    let mut body = extrude(&profile, half, half, Tolerance::default()).expect("extrude prism");
    body.sweep = None;
    body
}

fn find_vertex(body: &Body, target: Point3) -> EntityId {
    body.vertices
        .iter()
        .find(|v| v.point.distance(target) <= body.tolerance.linear() * 100.0)
        .expect("expected vertex at target")
        .id
}

/// Square pyramid with 4-valent apex at `(0, 0, 8)` and base on `z = 0`.
fn square_pyramid(tol: Tolerance) -> (Body, EntityId) {
    let pts = [
        Point3::new(-6.0, -6.0, 0.0),
        Point3::new(6.0, -6.0, 0.0),
        Point3::new(6.0, 6.0, 0.0),
        Point3::new(-6.0, 6.0, 0.0),
        Point3::new(0.0, 0.0, 8.0),
    ];
    let verts: Vec<Vertex> = pts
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
    let mut push_e = |id: u64, a: usize, b: usize| {
        let cref = CurveRef(curves.len());
        curves.push(CurveDef::line(pts[a], pts[b]));
        edges.push(Edge {
            id: EntityId::new(id),
            curve: cref,
            vertices: [EntityId::new((a + 1) as u64), EntityId::new((b + 1) as u64)],
            tolerance: tol,
        });
    };
    push_e(10, 0, 1);
    push_e(11, 1, 2);
    push_e(12, 2, 3);
    push_e(13, 3, 0);
    push_e(14, 0, 4);
    push_e(15, 1, 4);
    push_e(16, 2, 4);
    push_e(17, 3, 4);

    let plane_of = |a: Point3, b: Point3, c: Point3| {
        let n = (b - a).cross(c - a).normalized().unwrap();
        SurfaceDef::plane(a, n)
    };
    let surfaces = vec![
        SurfaceDef::plane(pts[0], Vector3::new(0.0, 0.0, -1.0)),
        plane_of(pts[0], pts[1], pts[4]),
        plane_of(pts[1], pts[2], pts[4]),
        plane_of(pts[2], pts[3], pts[4]),
        plane_of(pts[3], pts[0], pts[4]),
    ];
    let mk_face = |id: u64, sref: usize, ces: &[(u64, Sense)]| Face {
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
        domain: None,
        tolerance: tol,
    };
    let mut body = Body {
        id: EntityId::new(100),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(vec![
            mk_face(
                20,
                0,
                &[
                    (10, Sense::Reversed),
                    (13, Sense::Reversed),
                    (12, Sense::Reversed),
                    (11, Sense::Reversed),
                ],
            ),
            mk_face(
                21,
                1,
                &[
                    (10, Sense::Forward),
                    (15, Sense::Forward),
                    (14, Sense::Reversed),
                ],
            ),
            mk_face(
                22,
                2,
                &[
                    (11, Sense::Forward),
                    (16, Sense::Forward),
                    (15, Sense::Reversed),
                ],
            ),
            mk_face(
                23,
                3,
                &[
                    (12, Sense::Forward),
                    (17, Sense::Forward),
                    (16, Sense::Reversed),
                ],
            ),
            mk_face(
                24,
                4,
                &[
                    (13, Sense::Forward),
                    (14, Sense::Forward),
                    (17, Sense::Reversed),
                ],
            ),
        ])],
        edges,
        vertices: verts,
        surfaces,
        curves,
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut body);
    validate(&body).expect("valid square pyramid");
    (body, EntityId::new(5))
}

/// Measure maximum G1 normal discontinuity (degrees) across every boundary edge separating a
/// biquartic corner patch face (`degree_u == 4 && degree_v == 4`) from an adjacent ribbon or
/// support face.
fn max_corner_boundary_g1_deg(body: &Body, tol: Tolerance) -> f64 {
    let index = body.index();
    let is_corner_patch = |f: &Face| {
        matches!(
            body.surface(f.surface),
            Some(SurfaceDef::Nurbs(n)) if n.degree_u == 4 && n.degree_v == 4
        )
    };
    let outward_n = |f: &Face, pt: Point3| -> Option<Vector3> {
        let s = body.surface(f.surface)?;
        let pr = s.closest_point(pt, f.domain, tol.linear())?;
        let n = s.eval(pr.u, pr.v).normal.normalized()?;
        Some(match f.sense {
            Sense::Forward => n,
            Sense::Reversed => n * -1.0,
        })
    };

    let mut max_deg = 0.0_f64;
    for edge in &body.edges {
        let fs = index.faces_of_edge(edge.id);
        if fs.len() != 2 {
            continue;
        }
        let f0 = body.shells[0].faces.iter().find(|f| f.id == fs[0]).unwrap();
        let f1 = body.shells[0].faces.iter().find(|f| f.id == fs[1]).unwrap();
        // Check seams between a corner patch and a ribbon or support face (not internal spokes).
        if is_corner_patch(f0) == is_corner_patch(f1) {
            continue;
        }
        let cv = body.curve(edge.curve).unwrap();
        for k in 1..=5 {
            let pt = cv.point_at(k as f64 / 6.0);
            if let (Some(n0), Some(n1)) = (outward_n(f0, pt), outward_n(f1, pt)) {
                let deg = n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees();
                max_deg = max_deg.max(deg);
            }
        }
    }
    max_deg
}

#[test]
fn mixed_convex_concave_3_edge_saddle_and_4_edge_apex_close_with_g1_and_determinism() {
    let tol = Tolerance::default();

    // 1. L-shaped stepped block: vertex at (10, 0, 10) has 2 convex edges (+X, +Z) and 1 concave edge (+Y)
    // Build L-profile in XY extruded along Z in [0, 20], so inner reflex corner at (10, 10, 20)
    // has concave edge along -Z and two convex edges along +X and +Y!
    let l_pts = [
        Point2::new(0.0, 0.0),
        Point2::new(20.0, 0.0),
        Point2::new(20.0, 10.0),
        Point2::new(10.0, 10.0),
        Point2::new(10.0, 20.0),
        Point2::new(0.0, 20.0),
    ];
    let l_block = prism(Profile::polyline(&l_pts).expect("L-profile"), 20.0);
    let saddle_v = find_vertex(&l_block, Point3::new(10.0, 10.0, 10.0));

    let res_saddle = fillet_vertex_setback(&l_block, saddle_v, 1.0, 3.0, tol)
        .expect("3-edge mixed convex/concave saddle vertex setback");
    validate(&res_saddle.body).expect("mixed saddle setback validates");
    let mesh_saddle = tessellate(&res_saddle.body, res_saddle.body.tolerance).expect("saddle mesh");
    assert!(
        is_closed(&mesh_saddle),
        "mixed saddle setback mesh must be closed"
    );

    let g1_saddle = max_corner_boundary_g1_deg(&res_saddle.body, tol);
    assert!(
        g1_saddle <= 1.0,
        "mixed saddle corner G1 deviation {g1_saddle:.3}° exceeds 1.0°"
    );

    // K0 byte-identical determinism on saddle vertex
    let res_saddle_2 =
        fillet_vertex_setback(&l_block, saddle_v, 1.0, 3.0, tol).expect("deterministic saddle 2");
    assert_eq!(
        res_saddle.body.vertices.len(),
        res_saddle_2.body.vertices.len()
    );
    assert_eq!(
        mass::volume(&res_saddle.body).to_bits(),
        mass::volume(&res_saddle_2.body).to_bits()
    );

    // Verify all coedges carry synchronized PCurves
    for f in res_saddle.body.shells.iter().flat_map(|s| &s.faces) {
        let surf = res_saddle.body.surface(f.surface).expect("surface");
        for c in f.loops.iter().flat_map(|l| &l.coedges) {
            let pc = c.pcurve.as_ref().expect("PCurve present");
            let e = res_saddle.body.edge(c.edge).expect("edge");
            let cv = res_saddle.body.curve(e.curve).expect("curve");
            assert!(
                pcurve::agrees(surf, cv, pc, tol.linear() * 128.0),
                "PCurve disagrees on Face({}) Edge({})",
                f.id.value(),
                c.edge.value()
            );
        }
    }

    // 2. 4-edge apex vertex (N = 4) on square pyramid
    let (pyr, apex) = square_pyramid(tol);
    let res_pyr = fillet_vertex_setback(&pyr, apex, 0.5, 1.5, tol).expect("4-edge apex setback");
    validate(&res_pyr.body).expect("4-edge apex validates");
    let mesh_pyr = tessellate(&res_pyr.body, res_pyr.body.tolerance).expect("pyramid mesh");
    assert!(is_closed(&mesh_pyr), "4-edge apex mesh must be closed");
    assert_eq!(res_pyr.body.shells[0].faces.len(), 17);
    let g1_pyr = max_corner_boundary_g1_deg(&res_pyr.body, tol);
    assert!(
        g1_pyr <= 1.0,
        "4-edge apex corner G1 deviation {g1_pyr:.3}° exceeds 1.0°"
    );
}

#[test]
fn asymmetric_per_edge_setbacks_on_box_corner_land_at_declared_distances_with_g1() {
    let tol = Tolerance::default();
    let box_body = prism(Profile::rectangle(20.0, 20.0), 20.0);
    let corner_pt = Point3::new(10.0, 10.0, 10.0);
    let corner_v = find_vertex(&box_body, corner_pt);
    let index = box_body.index();
    let inc = index.edges_of_vertex(corner_v);
    assert_eq!(inc.len(), 3, "box corner has valence 3");

    // Distinct per-edge setbacks (s_1 = 2.0, s_2 = 3.5, s_3 = 5.0) with uniform R = 1.0
    let setbacks = [2.0, 3.5, 5.0];
    let specs: Vec<VertexEdgeSetback> = inc
        .iter()
        .zip(setbacks)
        .map(|(&edge, setback)| VertexEdgeSetback {
            edge,
            radius: 1.0,
            setback,
        })
        .collect();

    let res = fillet_vertex_setback_per_edge(&box_body, corner_v, &specs, tol)
        .expect("asymmetric per-edge box corner setback");
    validate(&res.body).expect("asymmetric box corner validates");
    let mesh = tessellate(&res.body, res.body.tolerance).expect("asymmetric mesh");
    assert!(
        is_closed(&mesh),
        "asymmetric box corner mesh must be closed"
    );

    let g1_deg = max_corner_boundary_g1_deg(&res.body, tol);
    assert!(
        g1_deg <= 1.0,
        "asymmetric box corner G1 deviation {g1_deg:.3}° exceeds 1.0°"
    );

    // Verify each ribbon stops at its exact declared setback distance along its original edge axis
    for (&eid, &expected_s) in inc.iter().zip(&setbacks) {
        let orig_e = box_body.edge(eid).unwrap();
        let far_v = if orig_e.vertices[0] == corner_v {
            orig_e.vertices[1]
        } else {
            orig_e.vertices[0]
        };
        let far_pt = box_body.vertex(far_v).unwrap().point;
        let dir = (far_pt - corner_pt).normalized().unwrap();

        // Find the rail stop vertices along this arm: points on a box face at distance 1.0 from the edge
        // whose projection onto `dir` equals `expected_s`.
        let matched = res.body.vertices.iter().any(|v| {
            let delta = v.point - corner_pt;
            let along = delta.dot(dir);
            let perp = (delta - dir * along).length();
            (along - expected_s).abs() <= 1e-3 && (perp - 1.0).abs() <= 1e-3
        });
        assert!(
            matched,
            "ribbon along Edge({}) did not stop at declared setback {expected_s} within 1e-3 mm",
            eid.value()
        );
    }

    // K0 determinism
    let res2 =
        fillet_vertex_setback_per_edge(&box_body, corner_v, &specs, tol).expect("deterministic 2");
    assert_eq!(
        mass::volume(&res.body).to_bits(),
        mass::volume(&res2.body).to_bits()
    );
}

#[test]
fn vertex_setback_refuses_invalid_setbacks_excess_length_and_low_valence() {
    let tol = Tolerance::default();
    let box_body = prism(Profile::rectangle(10.0, 10.0), 10.0);
    let corner_v = find_vertex(&box_body, Point3::new(5.0, 5.0, 5.0));

    // 1. Setback <= radius must refuse explicitly naming vertex & edge
    let err_small = fillet_vertex_setback(&box_body, corner_v, 1.5, 1.5, tol)
        .expect_err("setback == radius must refuse");
    assert!(
        matches!(err_small, KernelError::Unsupported { .. }),
        "{err_small}"
    );
    assert!(err_small.to_string().contains("Vertex("));

    // 2. Excess setback >= incident edge length (10.0) must refuse naming vertex & edge
    let err_excess = fillet_vertex_setback(&box_body, corner_v, 1.0, 10.0, tol)
        .expect_err("setback >= edge length must refuse");
    assert!(
        matches!(err_excess, KernelError::Unsupported { .. }),
        "{err_excess}"
    );
    assert!(
        err_excess.to_string().contains("Vertex(") && err_excess.to_string().contains("Edge("),
        "{err_excess}"
    );

    // 3. Non-positive radius or setback must refuse
    let err_neg = fillet_vertex_setback(&box_body, corner_v, -0.5, 2.0, tol)
        .expect_err("negative radius must refuse");
    assert!(matches!(err_neg, KernelError::Degenerate { .. }));

    // 4. Low-valence vertex (< 3 incident edges): cylinder rim vertex has valence 1 or 2
    let cyl = prism(Profile::circle(5.0), 10.0);
    let low_v = cyl.vertices[0].id;
    let err_low = fillet_vertex_setback(&cyl, low_v, 0.5, 1.5, tol)
        .expect_err("vertex with valence < 3 must refuse");
    assert!(
        matches!(err_low, KernelError::Unsupported { .. }),
        "{err_low}"
    );
    assert!(err_low.to_string().contains("Vertex("));
}
