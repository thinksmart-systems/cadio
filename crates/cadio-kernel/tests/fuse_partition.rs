//! Cellular partition and seam-splitting tests for `face_split` and `fuse`:
//! 1. Periodic seam-crossing face splitting (cylinder & torus)
//! 2. Partial-overlap coincident face partitioning (boxes & coaxial cylinders)
//! 3. Post-split micro-edge cleaner & `FuseOptions` toggles
//! 4. `BodyKind::Sheet` x `Solid` cellular splitting

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::f64::consts::{PI, TAU};

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::face_split::{SplitCurve, split_face};
use cadio_kernel::fuse::{
    FuseOptions, general_fuse, general_fuse_with_options, split_solid_by_sheet,
};
use cadio_kernel::mass;
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, PCurve, Plane,
    Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn box_body(x0: f64, y0: f64, z0: f64, dx: f64, dy: f64, dz: f64) -> Body {
    let plane = Plane::new(
        Point3::new(x0 + dx * 0.5, y0 + dy * 0.5, z0 + dz * 0.5),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let profile = Profile::rectangle(dx, dy);
    extrude_on(
        &profile,
        plane,
        Limit::offset(dz * 0.5),
        Limit::offset(dz * 0.5),
        Tolerance::default(),
    )
    .unwrap()
}

fn cylinder_body(z0: f64, radius: f64, height: f64) -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, z0 + height * 0.5),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let profile = Profile::circle(radius);
    extrude_on(
        &profile,
        plane,
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .unwrap()
}

fn planar_sheet(z: f64, x0: f64, x1: f64, y0: f64, y1: f64) -> Body {
    let tol = Tolerance::default();
    let surface = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, z),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let pts = [
        Point3::new(x0, y0, z),
        Point3::new(x1, y0, z),
        Point3::new(x1, y1, z),
        Point3::new(x0, y1, z),
    ];
    let vertices: Vec<Vertex> = (0..4)
        .map(|i| Vertex {
            id: EntityId::new((i + 1) as u64),
            point: pts[i],
            tolerance: tol,
        })
        .collect();
    let curves: Vec<CurveDef> = (0..4)
        .map(|i| CurveDef::line(pts[i], pts[(i + 1) % 4]))
        .collect();
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge {
            id: EntityId::new((10 + i) as u64),
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[(i + 1) % 4].id],
            tolerance: tol,
        })
        .collect();
    let coedges = (0..4)
        .map(|i| Coedge {
            edge: edges[i].id,
            sense: Sense::Forward,
            pcurve: None,
        })
        .collect();
    Body {
        id: EntityId::new(100),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges,
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        edges,
        vertices,
        surfaces: vec![surface],
        curves,
        tolerance: tol,
    }
}

fn cylindrical_sheet(radius: f64, z0: f64, z1: f64) -> Body {
    let tol = Tolerance::default();
    let surface = SurfaceDef::Cylinder {
        origin: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::new(0.0, 0.0, 1.0),
        radius,
    };
    let p_bot = Point3::new(radius, 0.0, z0);
    let p_top = Point3::new(radius, 0.0, z1);
    let v_bot = Vertex {
        id: EntityId::new(1),
        point: p_bot,
        tolerance: tol,
    };
    let v_top = Vertex {
        id: EntityId::new(2),
        point: p_top,
        tolerance: tol,
    };
    let c_bot = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, z0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    };
    let c_top = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, z1),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    };
    let e_bot = Edge {
        id: EntityId::new(10),
        curve: CurveRef(0),
        vertices: [v_bot.id, v_bot.id],
        tolerance: tol,
    };
    let e_top = Edge {
        id: EntityId::new(11),
        curve: CurveRef(1),
        vertices: [v_top.id, v_top.id],
        tolerance: tol,
    };
    let loops = vec![
        Loop {
            internal: false,
            split: None,
            coedges: vec![Coedge {
                edge: e_bot.id,
                sense: Sense::Forward,
                pcurve: Some(PCurve::Line2 {
                    from: Point2::new(0.0, z0),
                    to: Point2::new(TAU, z0),
                }),
            }],
        },
        Loop {
            internal: false,
            split: None,
            coedges: vec![Coedge {
                edge: e_top.id,
                sense: Sense::Reversed,
                pcurve: Some(PCurve::Line2 {
                    from: Point2::new(0.0, z1),
                    to: Point2::new(TAU, z1),
                }),
            }],
        },
    ];
    Body {
        id: EntityId::new(100),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops,
                domain: Some(Domain::new(0.0, TAU, z0, z1)),
                tolerance: tol,
            }],
        }],
        edges: vec![e_bot, e_top],
        vertices: vec![v_bot, v_top],
        surfaces: vec![surface],
        curves: vec![c_bot, c_top],
        tolerance: tol,
    }
}

#[test]
fn periodic_seam_crossing_split_on_cylinder_and_torus() {
    let tol = Tolerance::default();

    // 1. Cylinder lateral face split by a closed rectangular-in-UV cut that crosses u = TAU / 0.
    let cyl = cylinder_body(0.0, 5.0, 10.0);
    let cyl_face = cyl.shells[0]
        .faces
        .iter()
        .find(|f| matches!(cyl.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .expect("cylinder face");
    let cyl_surface = cyl.surface(cyl_face.surface).unwrap();
    let (u_lo, u_hi) = cyl_face.loops[0]
        .coedges
        .iter()
        .filter_map(|c| c.pcurve.as_ref())
        .flat_map(|pc| [pc.point_at(0.0).x, pc.point_at(1.0).x])
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        });

    // Build a closed cut in (u, v) spanning u in [u_hi - 0.4, u_hi + 0.4], v in [2.0, 8.0]
    let u_a = u_hi - 0.4;
    let u_b = u_hi + 0.4;
    let corners_uv = [
        Point2::new(u_a, 2.0),
        Point2::new(u_b, 2.0),
        Point2::new(u_b, 8.0),
        Point2::new(u_a, 8.0),
    ];
    let mut cyl_cuts = Vec::new();
    for i in 0..4 {
        let p0 = corners_uv[i];
        let p1 = corners_uv[(i + 1) % 4];
        let pcurve = PCurve::Line2 { from: p0, to: p1 };
        let curve_3d = if (p0.y - p1.y).abs() < 1e-12 {
            CurveDef::Circle {
                centre: Point3::new(0.0, 0.0, p0.y),
                normal: Vector3::new(0.0, 0.0, 1.0),
                radius: 5.0,
                start: p0.x,
                span: p1.x - p0.x,
            }
        } else {
            CurveDef::line(
                cyl_surface.eval(p0.x, p0.y).point,
                cyl_surface.eval(p1.x, p1.y).point,
            )
        };
        cyl_cuts.push(SplitCurve::new(curve_3d, pcurve, false));
    }
    let split =
        split_face(&cyl, cyl_face.id, &cyl_cuts, tol).expect("cylinder seam-crossing split");
    assert!(
        split.face_ids.len() >= 2,
        "expected at least 2 sub-faces, got {}",
        split.face_ids.len()
    );
    validate(&split.sheet).expect("valid split cylinder sheet");
    for face in split.sheet.shells.iter().flat_map(|s| &s.faces) {
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            let pc = coedge.pcurve.as_ref().expect("split pcurve");
            for step in 0..=8 {
                let pt = pc.point_at(step as f64 / 8.0);
                assert!(
                    pt.x >= u_lo - 1e-6 && pt.x <= u_hi + 1e-6,
                    "cylinder coedge pcurve u={} outside [{}, {}]",
                    pt.x,
                    u_lo,
                    u_hi
                );
            }
        }
    }

    // Asymmetric seam-crossing cut on cylinder: u in [u_hi - 0.3, u_hi + 0.7]
    let asym_corners = [
        Point2::new(u_hi - 0.3, 2.0),
        Point2::new(u_hi + 0.7, 2.0),
        Point2::new(u_hi + 0.7, 8.0),
        Point2::new(u_hi - 0.3, 8.0),
    ];
    let mut asym_cuts = Vec::new();
    for i in 0..4 {
        let p0 = asym_corners[i];
        let p1 = asym_corners[(i + 1) % 4];
        let pcurve = PCurve::Line2 { from: p0, to: p1 };
        let curve_3d = if (p0.y - p1.y).abs() < 1e-12 {
            CurveDef::Circle {
                centre: Point3::new(0.0, 0.0, p0.y),
                normal: Vector3::new(0.0, 0.0, 1.0),
                radius: 5.0,
                start: p0.x,
                span: p1.x - p0.x,
            }
        } else {
            CurveDef::line(
                cyl_surface.eval(p0.x, p0.y).point,
                cyl_surface.eval(p1.x, p1.y).point,
            )
        };
        asym_cuts.push(SplitCurve::new(curve_3d, pcurve, false));
    }
    let asym_split =
        split_face(&cyl, cyl_face.id, &asym_cuts, tol).expect("asymmetric cylinder seam split");
    assert!(asym_split.face_ids.len() >= 2);
    validate(&asym_split.sheet).expect("valid asymmetric split cylinder sheet");
    for face in asym_split.sheet.shells.iter().flat_map(|s| &s.faces) {
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            let pc = coedge.pcurve.as_ref().expect("split pcurve");
            for step in 0..=8 {
                let pt = pc.point_at(step as f64 / 8.0);
                assert!(
                    pt.x >= u_lo - 1e-6 && pt.x <= u_hi + 1e-6,
                    "asymmetric cylinder coedge pcurve u={} outside [{}, {}]",
                    pt.x,
                    u_lo,
                    u_hi
                );
            }
        }
    }

    // 2. Torus patch split by a cut crossing the u = TAU seam.
    let torus = SurfaceDef::Torus {
        centre: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::new(0.0, 0.0, 1.0),
        major_radius: 10.0,
        minor_radius: 2.0,
    };
    let torus_face_id = EntityId::new(20);
    let torus_body = Body {
        id: EntityId::new(1),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: torus_face_id,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![],
                domain: Some(Domain::new(0.0, TAU, -1.0, 1.0)),
                tolerance: tol,
            }],
        }],
        edges: vec![],
        vertices: vec![],
        surfaces: vec![torus.clone()],
        curves: vec![],
        tolerance: tol,
    };
    // Actually give the torus a boundary loop on [0, TAU] x [-1, 1] via two bounding circles at v=-1 and v=1
    let mut torus_with_loops = torus_body;
    let p_v0 = torus.eval(0.0, -1.0).point;
    let p_v1 = torus.eval(0.0, 1.0).point;
    let v0 = Vertex {
        id: EntityId::new(2),
        point: p_v0,
        tolerance: tol,
    };
    let v1 = Vertex {
        id: EntityId::new(3),
        point: p_v1,
        tolerance: tol,
    };
    let r0 = 10.0 + 2.0 * (-1.0_f64).cos();
    let z0 = 2.0 * (-1.0_f64).sin();
    let r1 = 10.0 + 2.0 * (1.0_f64).cos();
    let z1 = 2.0 * (1.0_f64).sin();
    torus_with_loops.vertices = vec![v0, v1];
    torus_with_loops.curves = vec![
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, z0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: r0,
            start: 0.0,
            span: TAU,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, z1),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: r1,
            start: 0.0,
            span: TAU,
        },
    ];
    torus_with_loops.edges = vec![
        Edge {
            id: EntityId::new(10),
            curve: CurveRef(0),
            vertices: [EntityId::new(2), EntityId::new(2)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(11),
            curve: CurveRef(1),
            vertices: [EntityId::new(3), EntityId::new(3)],
            tolerance: tol,
        },
    ];
    torus_with_loops.shells[0].faces[0].loops = vec![
        Loop {
            internal: false,
            split: None,
            coedges: vec![Coedge {
                edge: EntityId::new(10),
                sense: Sense::Forward,
                pcurve: Some(PCurve::Line2 {
                    from: Point2::new(0.0, -1.0),
                    to: Point2::new(TAU, -1.0),
                }),
            }],
        },
        Loop {
            internal: false,
            split: None,
            coedges: vec![Coedge {
                edge: EntityId::new(11),
                sense: Sense::Reversed,
                pcurve: Some(PCurve::Line2 {
                    from: Point2::new(0.0, 1.0),
                    to: Point2::new(TAU, 1.0),
                }),
            }],
        },
    ];
    // Cut the torus band [0, TAU] x [-1, 1] with two meridian-crossing cuts:
    // one crossing the seam u = TAU diagonally, and one at u = 2.0.
    let torus_cuts = vec![
        {
            let p0 = Point2::new(TAU - 0.4, -1.0);
            let p1 = Point2::new(TAU + 0.4, 1.0);
            let curve = cadio_kernel::nurbs_ops::fit_cubic_curve(
                |t| {
                    torus
                        .eval(p0.x + (p1.x - p0.x) * t, p0.y + (p1.y - p0.y) * t)
                        .point
                },
                1e-6,
                64,
            )
            .unwrap();
            SplitCurve::new(
                CurveDef::Nurbs(curve),
                PCurve::Line2 { from: p0, to: p1 },
                false,
            )
        },
        {
            let p0 = Point2::new(2.0, -1.0);
            let p1 = Point2::new(2.0, 1.0);
            let curve = cadio_kernel::nurbs_ops::fit_cubic_curve(
                |t| torus.eval(2.0, p0.y + (p1.y - p0.y) * t).point,
                1e-6,
                64,
            )
            .unwrap();
            SplitCurve::new(
                CurveDef::Nurbs(curve),
                PCurve::Line2 { from: p0, to: p1 },
                false,
            )
        },
    ];
    let torus_split =
        split_face(&torus_with_loops, torus_face_id, &torus_cuts, tol).expect("torus seam split");
    assert_eq!(torus_split.face_ids.len(), 2);
    validate(&torus_split.sheet).expect("valid split torus sheet");
    for face in torus_split.sheet.shells.iter().flat_map(|s| &s.faces) {
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            let pc = coedge.pcurve.as_ref().expect("torus split pcurve");
            for step in 0..=8 {
                let pt = pc.point_at(step as f64 / 8.0);
                assert!(
                    pt.x >= -1e-6 && pt.x <= TAU + 1e-6,
                    "torus coedge pcurve u={} outside [0, TAU]",
                    pt.x
                );
            }
        }
    }
}

#[test]
fn partial_overlap_coincident_boxes_and_cylinders() {
    let tol = Tolerance::default();

    // Two boxes sharing a partial coplanar interface on z = 0..10 and y = 0..10 (shifted along x and y):
    // Box A: [0, 10] x [0, 10] x [0, 10] (vol = 1000)
    // Box B: [4, 14] x [3, 13] x [0, 10] (vol = 1000)
    // Overlap: [4, 10] x [3, 10] x [0, 10] -> 6 * 7 * 10 = 420
    let a = box_body(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let b = box_body(4.0, 3.0, 0.0, 10.0, 10.0, 10.0);

    let union = general_fuse(&a, &b, BooleanOperation::Union, tol).expect("partial overlap union");
    validate(&union.body).expect("valid union");
    let v_union = mass::volume(&union.body);
    assert!((v_union - 1580.0).abs() < 1e-3, "union vol = {v_union}");

    let inter =
        general_fuse(&a, &b, BooleanOperation::Intersection, tol).expect("partial overlap inter");
    validate(&inter.body).expect("valid inter");
    let v_inter = mass::volume(&inter.body);
    assert!((v_inter - 420.0).abs() < 1e-3, "inter vol = {v_inter}");

    let rem = general_fuse(&a, &b, BooleanOperation::Removal, tol).expect("partial overlap rem");
    validate(&rem.body).expect("valid rem");
    let v_rem = mass::volume(&rem.body);
    assert!((v_rem - 580.0).abs() < 1e-3, "rem vol = {v_rem}");

    // Two coaxial cylinders of radius 5, height 10, shifted along Z (0..10 and 4..14):
    // Overlap: z in [4, 10], height 6 -> pi * 25 * 6 = 150 * pi
    let c1 = cylinder_body(0.0, 5.0, 10.0);
    let c2 = cylinder_body(4.0, 5.0, 10.0);
    let c_union = general_fuse(&c1, &c2, BooleanOperation::Union, tol).expect("coaxial cyl union");
    validate(&c_union.body).expect("valid coaxial cyl union");
    let expected_union = PI * 25.0 * 14.0;
    let actual_union = mass::volume(&c_union.body);
    assert!(
        (actual_union - expected_union).abs() < 1e-1,
        "coaxial cyl union vol = {actual_union}, expected = {expected_union}"
    );
}

#[test]
fn fuse_options_and_micro_edge_cleaner() {
    let tol = Tolerance::default();
    // L-shaped / stepped boss with coplanar side walls: default merges coplanar neighbours,
    // whereas simplify_faces: false and no_volumic_simplif: true retain more faces.
    let a = box_body(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let b = box_body(10.0, 0.0, 0.0, 10.0, 10.0, 10.0);

    let merged =
        general_fuse_with_options(&a, &b, BooleanOperation::Union, FuseOptions::default(), tol)
            .unwrap();
    validate(&merged.body).unwrap();
    let merged_faces: usize = merged.body.shells.iter().map(|s| s.faces.len()).sum();

    let unmerged = general_fuse_with_options(
        &a,
        &b,
        BooleanOperation::Union,
        FuseOptions {
            no_volumic_simplif: true,
            ..FuseOptions::default()
        },
        tol,
    )
    .unwrap();
    validate(&unmerged.body).unwrap();
    let unmerged_faces: usize = unmerged.body.shells.iter().map(|s| s.faces.len()).sum();
    assert!(unmerged_faces >= merged_faces);

    let no_simplif = general_fuse_with_options(
        &a,
        &b,
        BooleanOperation::Union,
        FuseOptions {
            simplify_faces: false,
            simplify_merged_curves: false,
            ..FuseOptions::default()
        },
        tol,
    )
    .unwrap();
    validate(&no_simplif.body).unwrap();
    let no_simplif_faces: usize = no_simplif.body.shells.iter().map(|s| s.faces.len()).sum();
    assert!(no_simplif_faces >= merged_faces);

    // Micro-edge cleaner: two boxes shifted by 0.05 along x, with micro_edge_tol = Some(0.1)
    let c = box_body(10.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let d = box_body(10.05, 3.0, 0.0, 10.0, 10.0, 10.0);
    let uncleaned = general_fuse_with_options(
        &c,
        &d,
        BooleanOperation::Union,
        FuseOptions {
            micro_edge_tol: None,
            ..FuseOptions::default()
        },
        tol,
    )
    .unwrap();
    let cleaned = general_fuse_with_options(
        &c,
        &d,
        BooleanOperation::Union,
        FuseOptions {
            micro_edge_tol: Some(0.1),
            ..FuseOptions::default()
        },
        tol,
    )
    .unwrap();
    validate(&cleaned.body).unwrap();
    assert!(
        cleaned.body.edges.len() < uncleaned.body.edges.len(),
        "expected micro-edge cleaner to collapse edges ({} < {})",
        cleaned.body.edges.len(),
        uncleaned.body.edges.len()
    );
    for edge in &cleaned.body.edges {
        if edge.vertices[0] != edge.vertices[1] {
            let p0 = cleaned.body.vertex(edge.vertices[0]).unwrap().point;
            let p1 = cleaned.body.vertex(edge.vertices[1]).unwrap().point;
            assert!(
                p0.distance(p1) >= 0.1,
                "remaining open edge {:?} has length {} < 0.1",
                edge.id,
                p0.distance(p1)
            );
        }
        for vid in edge.vertices {
            let v = cleaned.body.vertex(vid).unwrap();
            assert!(v.tolerance.linear() >= edge.tolerance.linear());
        }
    }
    for face in cleaned.body.shells.iter().flat_map(|s| &s.faces) {
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            let e = cleaned.body.edge(coedge.edge).unwrap();
            assert!(e.tolerance.linear() >= face.tolerance.linear());
        }
    }
}

#[test]
fn sheet_times_solid_splitting_planar_and_curved() {
    let tol = Tolerance::default();
    let solid = box_body(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let sheet = planar_sheet(4.0, -2.0, 12.0, -2.0, 12.0);

    // Front half (z in [4, 10] -> vol = 600)
    let front = split_solid_by_sheet(&solid, &sheet, true, false, tol).expect("front split");
    validate(&front.body).expect("valid front solid");
    assert_eq!(front.body.kind, BodyKind::Solid);
    let v_front = mass::volume(&front.body);
    assert!((v_front - 600.0).abs() < 1e-3, "front vol = {v_front}");
    let tris_front = tessellate(&front.body, tol).unwrap();
    assert!(is_closed(&tris_front), "front mesh must be closed");

    // Back half (z in [0, 4] -> vol = 400)
    let back = split_solid_by_sheet(&solid, &sheet, false, true, tol).expect("back split");
    validate(&back.body).expect("valid back solid");
    let v_back = mass::volume(&back.body);
    assert!((v_back - 400.0).abs() < 1e-3, "back vol = {v_back}");
    let tris_back = tessellate(&back.body, tol).unwrap();
    assert!(is_closed(&tris_back), "back mesh must be closed");

    // Both halves (2 shells, total vol = 1000)
    let both = split_solid_by_sheet(&solid, &sheet, true, true, tol).expect("both split");
    validate(&both.body).expect("valid both solid");
    assert_eq!(both.body.shells.len(), 2);
    let v_both = mass::volume(&both.body);
    assert!((v_both - 1000.0).abs() < 1e-3, "both vol = {v_both}");

    // Curved sheet: cylindrical sheet of radius 3 centered at (0, 0) cutting a box [-5, 5] x [-5, 5] x [0, 10]
    let big_box = box_body(-5.0, -5.0, 0.0, 10.0, 10.0, 10.0);
    let cyl_sheet = cylindrical_sheet(3.0, -1.0, 11.0);
    let inner = split_solid_by_sheet(&big_box, &cyl_sheet, false, true, tol)
        .expect("curved cylindrical sheet split");
    validate(&inner.body).expect("valid curved split solid");
    let v_inner = mass::volume(&inner.body);
    let expected_inner = PI * 9.0 * 10.0;
    assert!(
        (v_inner - expected_inner).abs() < 1e-1,
        "inner cyl vol = {v_inner}, expected = {expected_inner}"
    );
    let tris_inner = tessellate(&inner.body, tol).unwrap();
    assert!(is_closed(&tris_inner), "inner mesh must be closed");

    let outer = split_solid_by_sheet(&big_box, &cyl_sheet, true, false, tol)
        .expect("curved cylindrical sheet outer split");
    validate(&outer.body).expect("valid outer curved split solid");
    let v_outer = mass::volume(&outer.body);
    let expected_outer = 1000.0 - expected_inner;
    assert!(
        (v_outer - expected_outer).abs() < 1e-1,
        "outer cyl-hole vol = {v_outer}, expected = {expected_outer}"
    );
    let tris_outer = tessellate(&outer.body, tol).unwrap();
    assert!(is_closed(&tris_outer), "outer mesh must be closed");

    // general_fuse wiring for Solid x Sheet and Sheet x Solid, plus Wire / Sheet x Sheet refusals
    let wired =
        general_fuse(&solid, &sheet, BooleanOperation::Removal, tol).expect("wired Solid x Sheet");
    validate(&wired.body).unwrap();
    assert_eq!(wired.body.shells.len(), 2);

    let wired_rev = general_fuse(&sheet, &solid, BooleanOperation::Intersection, tol)
        .expect("wired Sheet x Solid");
    validate(&wired_rev.body).unwrap();

    assert!(general_fuse(&sheet, &sheet, BooleanOperation::Union, tol).is_err());
    let wire = Body {
        kind: BodyKind::Wire,
        ..sheet.clone()
    };
    assert!(general_fuse(&solid, &wire, BooleanOperation::Union, tol).is_err());
}
