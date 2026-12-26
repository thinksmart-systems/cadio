//! Curved imported-body secondary edge fillet closure (`R3`) and Check -> Clean healing
//! diagnostics verification (`K6`).
//!
//! Exercises the exact B-Rep topologies of `fixtures/exchange/bored-bspline-cap.step` (holed
//! degree-1x1 B-spline top cap with internal Ø6 bore loop) and `fixtures/exchange/single_solid.step`
//! (D-shaped curved cylindrical-end lug with rotated circle start parameters and reversed face/edge
//! senses), plus structured pre/post `HealDefectCounts`.
#![allow(clippy::expect_used, reason = "integration tests fail fast")]

use std::f64::consts::{PI, TAU};

use cadio_kernel::blend::fillet_edges;
use cadio_kernel::error::KernelError;
use cadio_kernel::heal::{HealOptions, diagnose_defects, heal_body};
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsSurface,
    PCurve, Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3,
    Vertex,
};

/// Build the exact topology of `fixtures/exchange/bored-bspline-cap.step`:
/// 20 x 10 x 10 plate (`x in [-10,10], y in [-5,5], z in [-5,5]`), Ø6 central bore (`r = 3`),
/// and a degree-1x1 `B_SPLINE_SURFACE_WITH_KNOTS` top cap (`z = +5`) carrying both an outer
/// rectangular loop (`internal = false`) and an internal circular bore loop (`internal = true`).
fn build_bored_bspline_cap_body() -> Body {
    let tol = Tolerance::default();
    let plate = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("base plate");
    let mut body = cadio_kernel::cut_through_hole(
        &plate,
        cadio_kernel::Hole {
            centre_x: 0.0,
            centre_y: 0.0,
            radius: 3.0,
        },
    )
    .expect("bored plate");

    // Replace the top planar cap (`z = +5`, outward normal `+Z`) with an exact degree-1x1
    // `NurbsSurface` matching `fixtures/exchange/bored-bspline-cap.step`, keeping both outer and
    // internal bore loops intact.
    let top_nurbs = NurbsSurface::new(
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
    .expect("bilinear top cap NURBS");
    let nurbs_ref = SurfaceRef(body.surfaces.len());
    body.surfaces.push(SurfaceDef::Nurbs(Box::new(top_nurbs)));

    let mut replaced = false;
    let surfaces = &body.surfaces;
    for face in body.shells.iter_mut().flat_map(|s| &mut s.faces) {
        let is_top_plane = matches!(
            surfaces.get(face.surface.0),
            Some(SurfaceDef::Plane { origin, normal })
                if (origin.z - 5.0).abs() < 1e-6 && normal.z.abs() > 0.99
        );
        if is_top_plane && face.loops.len() == 2 {
            face.surface = nurbs_ref;
            face.sense = Sense::Forward;
            face.domain = Some(Domain::new(0.0, 1.0, 0.0, 1.0));
            for l in &mut face.loops {
                for c in &mut l.coedges {
                    c.pcurve = None;
                }
            }
            replaced = true;
            break;
        }
    }
    assert!(replaced, "top holed face replaced with B-spline surface");
    let (healed, _) = heal_body(&body, HealOptions::default()).expect("resync top cap pcurves");
    validate(&healed).expect("bored-bspline-cap topology valid");
    healed
}

/// Build the exact topology of `fixtures/exchange/single_solid.step`:
/// 20 x 12 x 10 D-shaped lug with semicircular cylinder (`R = 6` at `(10, 0, 0)`), rotated
/// circle start parameters, reversed `Face.sense`, and reversed edge parameterizations.
fn build_imported_single_solid_body() -> Body {
    let tol = Tolerance::default();
    let pts = [
        Point3::new(-10.0, -6.0, 0.0),  // v0 (id 1)
        Point3::new(10.0, -6.0, 0.0),   // v1 (id 2)
        Point3::new(10.0, 6.0, 0.0),    // v2 (id 3)
        Point3::new(-10.0, 6.0, 0.0),   // v3 (id 4)
        Point3::new(-10.0, -6.0, 10.0), // v4 (id 5)
        Point3::new(10.0, -6.0, 10.0),  // v5 (id 6)
        Point3::new(10.0, 6.0, 10.0),   // v6 (id 7)
        Point3::new(-10.0, 6.0, 10.0),  // v7 (id 8)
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
    let v = |i: usize| EntityId::new((i + 1) as u64);

    // Intentionally use wrapped non-zero start angles (> TAU) and a reversed edge curve to
    // exercise `normalize_imported_for_blend`.
    let line = |a: Point3, b: Point3| CurveDef::Line {
        origin: a,
        direction: (b - a).normalized().expect("non-zero line"),
        length: a.distance(b),
    };
    let wrapped_arc = |centre: Point3, from: Point3, to: Point3, wrap: f64| {
        let CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } = CurveDef::arc_between(centre, Vector3::new(0.0, 0.0, 1.0), 6.0, from, to, true)
        else {
            unreachable!()
        };
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start: start + wrap,
            span,
        }
    };
    let curves = vec![
        line(pts[0], pts[1]), // e0: v0->v1
        wrapped_arc(Point3::new(10.0, 0.0, 0.0), pts[1], pts[2], 2.0 * TAU), // e1: v1->v2
        line(pts[2], pts[3]), // e2: v2->v3
        line(pts[3], pts[0]), // e3: v3->v0
        line(pts[5], pts[4]), // e4: v4->v5 (intentionally reversed curve!)
        wrapped_arc(Point3::new(10.0, 0.0, 10.0), pts[5], pts[6], -2.0 * TAU), // e5: v5->v6
        line(pts[6], pts[7]), // e6: v6->v7
        line(pts[7], pts[4]), // e7: v7->v4
        line(pts[0], pts[4]), // e8: v0->v4
        line(pts[1], pts[5]), // e9: v1->v5
        line(pts[2], pts[6]), // e10: v2->v6
        line(pts[3], pts[7]), // e11: v3->v7
    ];
    let edge_pairs = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    let edges: Vec<Edge> = edge_pairs
        .iter()
        .enumerate()
        .map(|(i, &(a, b))| Edge {
            id: EntityId::new(10 + i as u64),
            curve: CurveRef(i),
            vertices: [v(a), v(b)],
            tolerance: tol,
        })
        .collect();
    let e = |i: usize| EntityId::new(10 + i as u64);

    let surfaces = vec![
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0), // flipped via Sense::Reversed on face 0
        },
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 10.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
        },
        SurfaceDef::Plane {
            origin: Point3::new(0.0, -6.0, 0.0),
            normal: Vector3::new(0.0, -1.0, 0.0),
        },
        SurfaceDef::Cylinder {
            origin: Point3::new(10.0, 0.0, 0.0),
            axis: Vector3::new(0.0, 0.0, 1.0),
            radius: 6.0,
        },
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 6.0, 0.0),
            normal: Vector3::new(0.0, -1.0, 0.0), // flipped via Sense::Reversed on face 4
        },
        SurfaceDef::Plane {
            origin: Point3::new(-10.0, 0.0, 0.0),
            normal: Vector3::new(-1.0, 0.0, 0.0),
        },
    ];

    let mk_loop = |pairs: &[(usize, bool)]| Loop {
        coedges: pairs
            .iter()
            .map(|&(idx, fwd)| Coedge {
                edge: e(idx),
                sense: if fwd { Sense::Forward } else { Sense::Reversed },
                pcurve: None,
            })
            .collect(),
        split: None,
        internal: false,
    };
    let faces = vec![
        Face {
            id: EntityId::new(30),
            surface: SurfaceRef(0),
            sense: Sense::Reversed,
            loops: vec![mk_loop(&[(3, false), (2, false), (1, false), (0, false)])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(31),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[(4, true), (5, true), (6, true), (7, true)])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(32),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[(0, true), (9, true), (4, false), (8, false)])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(33),
            surface: SurfaceRef(3),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[(1, true), (10, true), (5, false), (9, false)])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(34),
            surface: SurfaceRef(4),
            sense: Sense::Reversed,
            loops: vec![mk_loop(&[(2, true), (11, true), (6, false), (10, false)])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(35),
            surface: SurfaceRef(5),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[(3, true), (8, true), (7, false), (11, false)])],
            domain: None,
            tolerance: tol,
        },
    ];

    Body {
        id: EntityId::new(100),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            faces,
            boundary: None,
        }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    }
}

fn find_edge_near(body: &Body, target_mid: Point3) -> EntityId {
    body.edges
        .iter()
        .filter_map(|e| {
            let mid = body.curve(e.curve)?.point_at(0.5);
            Some((mid.distance(target_mid), e.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("edge near target")
        .1
}

#[test]
fn bored_bspline_cap_preserves_internal_bore_loop_and_refuses_invasion() {
    let body = build_bored_bspline_cap_body();
    let v_before = mass::volume(&body);
    let expected_before = 2000.0 - 90.0 * PI;
    assert!(
        (v_before - expected_before).abs() < 0.05,
        "initial volume {v_before} vs {expected_before}"
    );

    // Front top perimeter edge (`y = -5, z = +5`, midpoint `(0, -5, 5)`).
    let front_top = find_edge_near(&body, Point3::new(0.0, -5.0, 5.0));

    // 1. Valid fillet radius `r = 1.0` leaves 1.0 mm clearance to the Ø6 bore (`y = -3`).
    let res1 = fillet_edges(&body, &[front_top], 1.0, body.tolerance)
        .expect("holed B-spline top perimeter fillet succeeds");
    let res2 =
        fillet_edges(&body, &[front_top], 1.0, body.tolerance).expect("K0 repeat fillet succeeds");
    assert_eq!(res1.body, res2.body, "K0 byte-identical repeat fillet");

    validate(&res1.body).expect("filleted holed body validates");
    let mesh = tessellate(&res1.body, res1.body.tolerance).expect("tessellate filleted body");
    assert!(
        is_closed(&mesh),
        "filleted holed B-spline body is watertight"
    );

    // Verify internal Ø6 bore loop was preserved verbatim on the trimmed NURBS top cap.
    let holed_nurbs_faces: usize = res1
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            matches!(res1.body.surface(f.surface), Some(SurfaceDef::Nurbs(_)))
                && f.loops.iter().any(|l| l.internal)
        })
        .count();
    assert_eq!(
        holed_nurbs_faces, 1,
        "trimmed NURBS top cap must preserve its internal Ø6 bore loop"
    );

    let v_after = mass::volume(&res1.body);
    let relief = (1.0 - PI / 4.0) * 1.0 * 1.0 * 20.0;
    let expected_after = v_before - relief;
    assert!(
        (v_after - expected_after).abs() < 0.1,
        "filleted volume {v_after} vs expected {expected_after} (relief {relief})"
    );

    // 2. Bore-invasion refusals: touching (`r = 2.0`), entering (`r = 2.5`), jumping across (`r = 8.5`).
    for bad_r in [2.0, 2.5, 8.5] {
        let err = fillet_edges(&body, &[front_top], bad_r, body.tolerance)
            .expect_err(&format!("radius {bad_r} invades Ø6 bore and must refuse"));
        assert!(
            matches!(err, KernelError::Unsupported { .. }),
            "expected Unsupported refusal for bore invasion r={bad_r}, got {err:?}"
        );
    }

    // 3. Zero and negative radius refusals.
    for deg_r in [0.0, -1.0] {
        let err = fillet_edges(&body, &[front_top], deg_r, body.tolerance)
            .expect_err(&format!("radius {deg_r} must refuse"));
        assert!(
            matches!(err, KernelError::Degenerate { .. }),
            "expected Degenerate refusal for r={deg_r}, got {err:?}"
        );
    }
}

#[test]
fn imported_single_solid_curved_and_straight_edges_fillet_deterministically() {
    let raw = build_imported_single_solid_body();
    let expected_vol = 2400.0 + 180.0 * PI;

    // 1. Fillet curved semicircular top arc (`(16, 0, 10)`) with non-canonical start parameter.
    let curved_arc = find_edge_near(&raw, Point3::new(16.0, 0.0, 10.0));
    let res1 = fillet_edges(&raw, &[curved_arc], 1.0, raw.tolerance)
        .expect("curved semicircular arc fillet on imported single_solid succeeds");
    let res2 = fillet_edges(&raw, &[curved_arc], 1.0, raw.tolerance)
        .expect("K0 repeat curved fillet succeeds");
    assert_eq!(res1.body, res2.body, "K0 repeatable curved fillet");

    validate(&res1.body).expect("filleted single_solid validates");
    let mesh = tessellate(&res1.body, res1.body.tolerance).expect("tessellate single_solid");
    assert!(is_closed(&mesh), "filleted single_solid mesh is watertight");

    let v_after = mass::volume(&res1.body);
    assert!(
        v_after < expected_vol - 1.0 && v_after > expected_vol - 25.0,
        "curved fillet volume {v_after} should relieve material cleanly from {expected_vol}"
    );

    // 2. Fillet straight top edge (`(0, -6, 10)`) whose curve was intentionally reversed.
    let straight_top = find_edge_near(&raw, Point3::new(0.0, -6.0, 10.0));
    let res_straight = fillet_edges(&raw, &[straight_top], 1.0, raw.tolerance)
        .expect("reversed-curve straight edge fillet on imported single_solid succeeds");
    validate(&res_straight.body).expect("straight-filleted single_solid validates");
    let mesh_straight =
        tessellate(&res_straight.body, res_straight.body.tolerance).expect("tessellate straight");
    assert!(
        is_closed(&mesh_straight),
        "straight-filleted mesh watertight"
    );
}

#[test]
fn heal_body_reports_structured_pre_and_post_defect_counts() {
    let tol = Tolerance::default();
    let base = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("box");

    // Strip PCurves and invert 1 face to verify structured pre_check -> post_check transition.
    let mut dirty = base.clone();
    dirty.shells[0].faces[0].sense = dirty.shells[0].faces[0].sense.flipped();
    for l in &mut dirty.shells[0].faces[0].loops {
        l.coedges.reverse();
        for c in &mut l.coedges {
            c.sense = c.sense.flipped();
        }
    }
    for face in &mut dirty.shells[0].faces {
        for coedge in face.loops.iter_mut().flat_map(|l| &mut l.coedges) {
            coedge.pcurve = None;
        }
    }
    // Inject one explicitly divergent PCurve on face 1.
    dirty.shells[0].faces[1].loops[0].coedges[0].pcurve = Some(PCurve::Line2 {
        from: Point2::new(99.0, 99.0),
        to: Point2::new(100.0, 100.0),
    });

    let opts = HealOptions::industrial();
    let pre = diagnose_defects(&dirty, opts);
    assert_eq!(pre.inverted_faces, 1, "expected 1 inverted face: {pre:?}");
    assert!(pre.missing_pcurves > 0, "expected missing pcurves: {pre:?}");
    assert_eq!(
        pre.divergent_pcurves, 1,
        "expected 1 divergent pcurve: {pre:?}"
    );

    let (healed, report) = heal_body(&dirty, opts).expect("heal dirty box");
    assert_eq!(report.pre_check, pre);
    assert_eq!(
        report.post_check.inverted_faces, 0,
        "{:?}",
        report.post_check
    );
    assert_eq!(
        report.post_check.missing_pcurves, 0,
        "{:?}",
        report.post_check
    );
    assert_eq!(
        report.post_check.divergent_pcurves, 0,
        "{:?}",
        report.post_check
    );
    assert_eq!(report.post_check.open_edges, 0, "{:?}", report.post_check);
    assert_eq!(
        healed.face_count(),
        base.face_count(),
        "no valid faces dropped"
    );
    validate(&healed).expect("healed body validates");

    // Unrecoverable negative control: remove one face so macroscopic open boundary remains.
    let mut open_box = base;
    open_box.shells[0].faces.pop();
    let (still_open, open_report) = heal_body(&open_box, opts).expect("never panics on open box");
    assert!(open_report.pre_check.open_edges >= 4);
    assert!(
        open_report.post_check.open_edges >= 4,
        "macroscopic missing-face gap must remain honestly reported: {:?}",
        open_report.post_check
    );
    assert_eq!(
        still_open.face_count(),
        5,
        "remaining valid faces preserved"
    );
}

#[test]
fn open_u_shaped_inward_sheet_is_not_flipped_by_heal() {
    // Build a valid 3-face open U-shaped sheet (bottom z=0, left x=-10, right x=10, y in [-5, 5],
    // z in [0, 10]) whose face normals all face *into* the U (consistent shared-edge traversal,
    // negative divergence flux). Open sheets have no volume-defined outward direction, so neither
    // `diagnose_defects` nor `heal_body` may flag or flip its faces.
    let mut base = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");

    // Keep only the 3 U-channel faces: z=-5 (bottom), x=-10 (left), x=10 (right), and turn all 3
    // consistently inward (flip both sense and loops together so shared-edge traversal stays valid).
    base.kind = BodyKind::Sheet;
    let keep_u = |face: &Face| -> bool {
        match base.surfaces.get(face.surface.0) {
            Some(SurfaceDef::Plane { normal, .. }) => normal.z < -0.9 || normal.x.abs() > 0.9,
            _ => false,
        }
    };
    let mut u_faces: Vec<Face> = base.shells[0]
        .faces
        .iter()
        .filter(|f| keep_u(f))
        .cloned()
        .collect();
    assert_eq!(u_faces.len(), 3, "U-channel must have 3 planar faces");
    for f in &mut u_faces {
        f.sense = f.sense.flipped();
        for l in &mut f.loops {
            l.coedges.reverse();
            for c in &mut l.coedges {
                c.sense = c.sense.flipped();
            }
        }
    }
    base.shells[0].faces = u_faces;
    // Prune unused edges/vertices so only the 10 edges of the 3-face U-sheet remain (2 shared + 8 open).
    let used_edges: std::collections::BTreeSet<EntityId> = base.shells[0]
        .faces
        .iter()
        .flat_map(|f| &f.loops)
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .collect();
    base.edges.retain(|e| used_edges.contains(&e.id));
    let used_verts: std::collections::BTreeSet<EntityId> =
        base.edges.iter().flat_map(|e| e.vertices).collect();
    base.vertices.retain(|v| used_verts.contains(&v.id));

    let original_senses: Vec<Sense> = base.shells[0].faces.iter().map(|f| f.sense).collect();

    for opts in [HealOptions::default(), HealOptions::industrial()] {
        let pre = diagnose_defects(&base, opts);
        assert_eq!(
            pre.inverted_faces, 0,
            "valid inward open U-sheet must not be diagnosed as inverted: {pre:?}"
        );
        assert_eq!(pre.open_edges, 8, "U-sheet has 8 open rim edges: {pre:?}");

        let (healed, report) = heal_body(&base, opts).expect("heal open U-sheet");
        assert_eq!(
            report.flipped_faces, 0,
            "heal_body must not flip valid inward open U-sheet faces: {report:?}"
        );
        assert_eq!(
            report.post_check.inverted_faces, 0,
            "post_check must report 0 inverted faces on open U-sheet: {:?}",
            report.post_check
        );
        let healed_senses: Vec<Sense> = healed.shells[0].faces.iter().map(|f| f.sense).collect();
        assert_eq!(
            healed_senses, original_senses,
            "every face sense on the open U-sheet must remain unchanged"
        );
    }
}
