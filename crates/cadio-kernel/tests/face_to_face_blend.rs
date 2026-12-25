//! Integration tests for general rolling-ball face-to-face blends (`blend::face_pair`).

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "integration test fixtures fail fast"
)]

use std::f64::consts::{FRAC_PI_4, PI};

use cadio_kernel::blend::{
    chamfer_edges, fillet_edges, fillet_face_to_face, fillet_face_to_face_with_report,
};
use cadio_kernel::extrude::extrude;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{KernelError, Limit, mass, pcurve};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsCurve,
    NurbsSurface, Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
    Vector3, Vertex,
};

fn prism(profile: Profile, height: f64) -> Body {
    let half = Limit::offset(height * 0.5);
    let mut body = extrude(&profile, half, half, Tolerance::default()).expect("extrude prism");
    body.sweep = None;
    body
}

fn find_edge_between_pts(body: &Body, p0: Point3, p1: Point3) -> EntityId {
    let tol = body.tolerance.linear() * 100.0;
    body.edges
        .iter()
        .find(|e| {
            let a = body.vertex(e.vertices[0]).unwrap().point;
            let b = body.vertex(e.vertices[1]).unwrap().point;
            (a.distance(p0) <= tol && b.distance(p1) <= tol)
                || (a.distance(p1) <= tol && b.distance(p0) <= tol)
        })
        .expect("expected edge between points")
        .id
}

fn find_plane_face(body: &Body, normal_dir: Vector3, offset: f64) -> EntityId {
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                body.surface(f.surface),
                Some(SurfaceDef::Plane { normal, origin })
                    if {
                        let out = match f.sense {
                            Sense::Forward => *normal,
                            Sense::Reversed => *normal * -1.0,
                        };
                        out.dot(normal_dir) > 0.95
                            && (Vector3::from(*origin).dot(normal_dir) - offset).abs() < 0.05
                    }
            )
        })
        .expect("expected plane face")
        .id
}

fn find_cylinder_face(body: &Body) -> EntityId {
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .expect("expected cylinder face")
        .id
}

/// Build a closed solid with a bowed bicubic `SurfaceDef::Nurbs` front wall separated from the
/// planar top face by an intervening planar chamfer bridge.
fn chamfered_nurbs_plane_block(tol: Tolerance) -> (Body, EntityId, EntityId) {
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
            lin_knots,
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
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(-1.0, 0.0, 0.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, -1.0, 0.0)),
        SurfaceDef::plane(Point3::new(0.0, 10.0, 0.0), Vector3::new(0.0, 1.0, 0.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, 6.0), Vector3::new(0.0, 0.0, 1.0)),
        SurfaceDef::plane(Point3::new(7.1, 0.0, 6.0), chamfer_n),
        s_front,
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
    let mut body = Body {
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
    pcurve::fill_pcurves(&mut body);
    validate(&body).expect("valid chamfered NURBS-Plane solid");
    (body, EntityId::new(34), EntityId::new(36))
}

#[test]
fn bridged_plane_plane_and_chamfered_cylinder_plane_match_closed_form_volume_and_g1() {
    let tol = Tolerance::default();

    // 1. Chamfered 10x10x10 box: Plane-Plane rolling ball R = 2.0 consumes chamfer bridge
    let box1 = prism(Profile::rectangle(10.0, 10.0), 10.0);
    let edge = find_edge_between_pts(
        &box1,
        Point3::new(5.0, -5.0, 5.0),
        Point3::new(5.0, 5.0, 5.0),
    );
    let chamfered = chamfer_edges(&box1, &[edge], 1.0, tol).expect("chamfer edge");
    let top_plane = find_plane_face(&chamfered.body, Vector3::new(0.0, 0.0, 1.0), 5.0);
    let right_plane = find_plane_face(&chamfered.body, Vector3::new(1.0, 0.0, 0.0), 5.0);

    let (res, report) =
        fillet_face_to_face_with_report(&chamfered.body, top_plane, right_plane, 2.0, tol)
            .expect("face-to-face across chamfer bridge");
    validate(&res.body).expect("valid plane-plane bridged solid");
    let mesh = tessellate(&res.body, res.body.tolerance).expect("mesh");
    assert!(is_closed(&mesh), "bridged plane-plane mesh must be closed");
    assert!(report.strict_radius_met, "strict radius must be met");
    assert!(report.contacts_ordered, "contacts must be ordered");
    assert!(report.max_g1_angle_deg_a <= 1.0 && report.max_g1_angle_deg_b <= 1.0);
    assert_eq!(report.consumed_bridge_faces.len(), 1);
    assert!(
        report
            .signed_contact_separation_mm
            .is_some_and(|d| (d - 8.0).abs() < 1e-3),
        "expected 8.0 mm remaining land on 10 mm box at R=2, got {:?}",
        report.signed_contact_separation_mm
    );

    // Exact closed-form volume: 10^3 - 10 * R^2 * (1 - pi/4)
    let expected_vol = 1000.0 - 10.0 * 4.0 * (1.0 - FRAC_PI_4);
    let actual_vol = mass::volume(&res.body);
    let rel_err = (actual_vol - expected_vol).abs() / expected_vol;
    assert!(
        rel_err < 1e-4,
        "plane-plane bridge volume {actual_vol} vs {expected_vol} (rel={rel_err:.2e})"
    );

    // 2. Chamfered cylinder (R=10, H=12, top chamfer c=1): coaxial Plane-Cylinder bridge at R=2.5
    let cyl = prism(Profile::circle(10.0), 12.0);
    let top_rim = cyl
        .edges
        .iter()
        .find(|e| {
            matches!(
                cyl.curve(e.curve),
                Some(CurveDef::Circle { centre, .. }) if centre.z > 5.5
            )
        })
        .expect("top circular rim")
        .id;
    let chamfered_cyl = chamfer_edges(&cyl, &[top_rim], 1.0, tol).expect("chamfer cylinder rim");
    let cyl_top = find_plane_face(&chamfered_cyl.body, Vector3::new(0.0, 0.0, 1.0), 6.0);
    let cyl_wall = find_cylinder_face(&chamfered_cyl.body);

    let (cyl_f2f, cyl_report) =
        fillet_face_to_face_with_report(&chamfered_cyl.body, cyl_top, cyl_wall, 2.5, tol)
            .expect("face-to-face across coaxial cone chamfer bridge");
    validate(&cyl_f2f.body).expect("valid chamfered cylinder f2f solid");
    let cyl_mesh = tessellate(&cyl_f2f.body, cyl_f2f.body.tolerance).expect("cyl f2f mesh");
    assert!(is_closed(&cyl_mesh), "cyl f2f mesh must be closed");
    assert!(cyl_report.strict_radius_met);
    assert!(cyl_report.max_g1_angle_deg_a <= 1.0 && cyl_report.max_g1_angle_deg_b <= 1.0);
    assert_eq!(cyl_report.consumed_bridge_faces.len(), 1);

    // Exact volume of cylinder (R=10, H=12) with quarter-torus top fillet (r=2.5):
    // V = pi * R^2 * H - 2 * pi * r^2 * ((1 - pi/4) * R - (1/3 - pi/12) * ...):
    // Compare against direct sharp-rim fillet_edges reference (exact closed form)!
    let ref_fillet = fillet_edges(&cyl, &[top_rim], 2.5, tol).expect("ref cylinder rim fillet");
    let expected_cyl_vol = mass::volume(&ref_fillet.body);
    let actual_cyl_vol = mass::volume(&cyl_f2f.body);
    let cyl_rel = (actual_cyl_vol - expected_cyl_vol).abs() / expected_cyl_vol;
    assert!(
        cyl_rel < 1e-4,
        "chamfered cylinder f2f volume {actual_cyl_vol} vs {expected_cyl_vol} (rel={cyl_rel:.2e})"
    );
}

#[test]
fn analytic_to_nurbs_bridged_blend_and_two_rib_contact_separation() {
    let tol = Tolerance::default();

    // 1. Bridged Plane-to-NURBS rolling-ball blend with G1 tangency and synchronized PCurves
    let (n_solid, top_id, nurbs_id) = chamfered_nurbs_plane_block(tol);
    let (f2f, report) = fillet_face_to_face_with_report(&n_solid, top_id, nurbs_id, 1.6, tol)
        .expect("Plane-NURBS face-to-face blend");
    validate(&f2f.body).expect("valid Plane-NURBS f2f solid");
    let mesh = tessellate(&f2f.body, f2f.body.tolerance).expect("Plane-NURBS mesh");
    assert!(is_closed(&mesh), "Plane-NURBS f2f mesh must be closed");
    assert!(
        report.max_g1_angle_deg_a <= 1.0 && report.max_g1_angle_deg_b <= 1.0,
        "G1 rail tangency violated: {:.3}° / {:.3}°",
        report.max_g1_angle_deg_a,
        report.max_g1_angle_deg_b
    );
    assert!(report.strict_radius_met);
    for f in f2f.body.shells.iter().flat_map(|s| &s.faces) {
        let surf = f2f.body.surface(f.surface).expect("surface");
        for c in f.loops.iter().flat_map(|l| &l.coedges) {
            let pc = c.pcurve.as_ref().expect("synchronized PCurve");
            let e = f2f.body.edge(c.edge).expect("edge");
            let cv = f2f.body.curve(e.curve).expect("curve");
            assert!(
                pcurve::agrees(surf, cv, pc, tol.linear() * 128.0),
                "PCurve disagrees on Face({}) Edge({})",
                f.id.value(),
                c.edge.value()
            );
        }
    }

    // 2. Two-rib gearbox flange section (6 mm gap between rib walls at x=-3 and x=+3)
    let rib_pts = [
        (-12., -4.),
        (12., -4.),
        (12., 0.),
        (7., 0.),
        (7., 8.),
        (3., 8.),
        (3., 0.),
        (-3., 0.),
        (-3., 8.),
        (-7., 8.),
        (-7., 0.),
        (-12., 0.),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let flange = prism(Profile::polyline(&rib_pts).expect("rib profile"), 10.0);
    let left_root = find_edge_between_pts(
        &flange,
        Point3::new(-3.0, 0.0, -5.0),
        Point3::new(-3.0, 0.0, 5.0),
    );
    // Fillet left rib at R = 2.5 -> remaining floor spans x in [-0.5, +3.0]
    let step1 = fillet_edges(&flange, &[left_root], 2.5, tol).expect("left rib fillet");
    let right_root = find_edge_between_pts(
        &step1.body,
        Point3::new(3.0, 0.0, -5.0),
        Point3::new(3.0, 0.0, 5.0),
    );
    let step1_index = step1.body.index();
    let root_faces = step1_index.faces_of_edge(right_root);
    assert_eq!(root_faces.len(), 2, "right root edge must bound 2 faces");
    let (floor_id, right_rib_wall) = {
        let is_floor = |fid: EntityId| {
            let f = step1
                .body
                .shells
                .iter()
                .flat_map(|s| &s.faces)
                .find(|f| f.id == fid)
                .unwrap();
            matches!(
                step1.body.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. })
                    if {
                        let out = match f.sense {
                            Sense::Forward => *normal,
                            Sense::Reversed => *normal * -1.0,
                        };
                        out.y > 0.95
                    }
            )
        };
        if is_floor(root_faces[0]) {
            (root_faces[0], root_faces[1])
        } else {
            (root_faces[1], root_faces[0])
        }
    };

    // Feasible R = 2.5 -> signed contact land = 6 - 2*2.5 = +1.0 mm
    let (step2, rib_report) =
        fillet_face_to_face_with_report(&step1.body, floor_id, right_rib_wall, 2.5, tol)
            .expect("second rib fillet with positive remaining land");
    validate(&step2.body).expect("two-rib solid validates");
    assert!(rib_report.strict_radius_met && rib_report.contacts_ordered);
    assert!(
        rib_report
            .signed_contact_separation_mm
            .is_some_and(|land| (land - 1.0).abs() < 1e-4),
        "expected +1.0 mm signed land separation, got {:?}",
        rib_report.signed_contact_separation_mm
    );
    let expected_rib_vol = 10.0 * (24.0 * 4.0 + 2.0 * 4.0 * 8.0 + 2.0 * 6.25 * (1.0 - PI / 4.0));
    let actual_rib_vol = mass::volume(&step2.body);
    assert!(
        (actual_rib_vol - expected_rib_vol).abs() < 1e-3,
        "two-rib volume {actual_rib_vol} vs {expected_rib_vol}"
    );

    // Crossed contacts in strict mode: R = 3.5 -> signed land = 6 - 2.5 - 3.5? Wait: 6 - 2.5 = 3.5 remaining,
    // so R = 4.0 crosses past the left rib's contact at x = -0.5! Must REFUSE without shrinking R!
    let crossed = fillet_face_to_face(&step1.body, floor_id, right_rib_wall, 4.0, tol)
        .expect_err("crossed rib contacts must refuse in strict mode");
    assert!(
        matches!(crossed, KernelError::Unsupported { .. }),
        "expected Unsupported on crossed contacts, got {crossed}"
    );
}

#[test]
fn face_to_face_refuses_infeasible_concave_radius_disjoint_offsets_and_invalid_inputs() {
    let tol = Tolerance::default();
    let box1 = prism(Profile::rectangle(10.0, 10.0), 10.0);
    let top_plane = find_plane_face(&box1, Vector3::new(0.0, 0.0, 1.0), 5.0);
    let bot_plane = find_plane_face(&box1, Vector3::new(0.0, 0.0, -1.0), 5.0);

    // 1. Disjoint parallel faces whose offset surfaces never intersect
    let err_disjoint = fillet_face_to_face(&box1, top_plane, bot_plane, 1.0, tol)
        .expect_err("parallel disjoint faces must refuse");
    assert!(
        matches!(err_disjoint, KernelError::Unsupported { .. }),
        "{err_disjoint}"
    );

    // 2. Concave support radius smaller than requested rolling-ball radius (cylinder R=3, chamfered c=0.5, request R=4.0)
    let small_cyl = prism(Profile::circle(3.0), 12.0);
    let top_rim = small_cyl
        .edges
        .iter()
        .find(|e| {
            matches!(
                small_cyl.curve(e.curve),
                Some(CurveDef::Circle { centre, .. }) if centre.z > 5.5
            )
        })
        .expect("top rim")
        .id;
    let cham_cyl = chamfer_edges(&small_cyl, &[top_rim], 0.5, tol).expect("chamfer small cyl");
    let c_top = find_plane_face(&cham_cyl.body, Vector3::new(0.0, 0.0, 1.0), 6.0);
    let c_wall = find_cylinder_face(&cham_cyl.body);
    let err_too_big = fillet_face_to_face(&cham_cyl.body, c_top, c_wall, 4.0, tol)
        .expect_err("radius > cylinder radius must refuse without silently clamping");
    assert!(
        matches!(err_too_big, KernelError::Unsupported { .. }),
        "{err_too_big}"
    );

    // 3. Non-positive radius and identical faces
    let err_neg = fillet_face_to_face(&box1, top_plane, bot_plane, -1.0, tol)
        .expect_err("negative radius must refuse");
    assert!(matches!(err_neg, KernelError::Degenerate { .. }));
    let err_same = fillet_face_to_face(&box1, top_plane, top_plane, 1.0, tol)
        .expect_err("same face must refuse");
    assert!(matches!(err_same, KernelError::Degenerate { .. }));
}
