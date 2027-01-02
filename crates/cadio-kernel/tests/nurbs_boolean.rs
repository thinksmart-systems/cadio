//! General NURBS–NURBS SSI and watertight UV-trimming Boolean tests (Wave 2B Track 2B-2).

#![allow(clippy::expect_used, reason = "integration test fixtures")]

use std::f64::consts::{FRAC_PI_2, PI, SQRT_2};

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::mass;
use cadio_kernel::pcurve;
use cadio_kernel::ssi::{SsiError, SsiOutcome, intersect_surfaces};
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, NurbsSurface, PCurve, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, Vector3, Vertex,
};

fn hemisphere_at(r: f64, up: bool, centre: Point3) -> NurbsSurface {
    let mut azimuth = Vec::new();
    let mut azimuth_weights = Vec::new();
    for quarter in 0..4 {
        let turn = FRAC_PI_2 * quarter as f64;
        for (step, (c, s)) in [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].into_iter().enumerate() {
            if quarter > 0 && step == 0 {
                continue;
            }
            let (c, s) = (
                c * turn.cos() - s * turn.sin(),
                c * turn.sin() + s * turn.cos(),
            );
            azimuth.push((c, s));
            azimuth_weights.push(if step == 1 { SQRT_2 / 2.0 } else { 1.0 });
        }
    }
    let meridian = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let meridian_weights = [1.0, SQRT_2 / 2.0, 1.0];
    let control: Vec<Vec<Point3>> = azimuth
        .iter()
        .map(|(c, s)| {
            meridian
                .iter()
                .map(|(radial, height)| {
                    Point3::new(
                        centre.x + r * c * radial,
                        centre.y + r * s * radial,
                        centre.z + if up { r * height } else { -r * height },
                    )
                })
                .collect()
        })
        .collect();
    let weights: Vec<Vec<f64>> = azimuth_weights
        .iter()
        .map(|w| meridian_weights.iter().map(|m| w * m).collect())
        .collect();
    NurbsSurface::new(
        2,
        2,
        control,
        weights,
        vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("rational hemisphere NURBS patch")
}

fn nurbs_ball(centre: Point3, r: f64) -> Body {
    let face = |id, surface, sense| Face {
        id: EntityId::new(id),
        surface: SurfaceRef(surface),
        sense,
        loops: vec![Loop {
            internal: false,
            coedges: Vec::new(),
            split: None,
        }],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: Tolerance::default(),
    };
    Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![face(2, 0, Sense::Forward), face(3, 1, Sense::Reversed)],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![
            SurfaceDef::Nurbs(Box::new(hemisphere_at(r, true, centre))),
            SurfaceDef::Nurbs(Box::new(hemisphere_at(r, false, centre))),
        ],
        curves: Vec::new(),
    }
}

/// Build a smooth bicubic Bezier/NURBS wave surface over `[x0, x1] × [y0, y1]`:
/// control heights are defined by `height_fn(i, j)` for `i, j in 0..4`.
fn bicubic_height_patch(
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    height_fn: impl Fn(usize, usize) -> f64,
) -> NurbsSurface {
    let mut control = Vec::with_capacity(4);
    for i in 0..4 {
        let u = i as f64 / 3.0;
        let x = x0 + (x1 - x0) * u;
        let mut row = Vec::with_capacity(4);
        for j in 0..4 {
            let v = j as f64 / 3.0;
            let y = y0 + (y1 - y0) * v;
            row.push(Point3::new(x, y, height_fn(i, j)));
        }
        control.push(row);
    }
    NurbsSurface::new(
        3,
        3,
        control,
        vec![vec![1.0; 4]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("bicubic NURBS height patch")
}

/// Build a closed, validated solid prism `[x0, x1] × [y0, y1]` from flat bottom `z = z_bot` up to
/// a sculpted bicubic NURBS top surface `top_patch` whose 4 boundary curves lie on the 4 vertical
/// planar side walls (`x = x0`, `x = x1`, `y = y0`, `y = y1`).
fn sculpted_nurbs_block(
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    z_bot: f64,
    top_patch: NurbsSurface,
    tol: Tolerance,
) -> Body {
    let mut b = Builder::new();

    // 4 bottom vertices, 4 top corner vertices directly from the NURBS patch corners.
    let p_b = [
        Point3::new(x0, y0, z_bot),
        Point3::new(x1, y0, z_bot),
        Point3::new(x1, y1, z_bot),
        Point3::new(x0, y1, z_bot),
    ];
    let p_t = [
        top_patch.control[0][0],
        top_patch.control[3][0],
        top_patch.control[3][3],
        top_patch.control[0][3],
    ];
    let vb: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let vt: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let mut vertices = Vec::with_capacity(8);
    for i in 0..4 {
        vertices.push(Vertex {
            id: vb[i],
            point: p_b[i],
            tolerance: tol,
        });
    }
    for i in 0..4 {
        vertices.push(Vertex {
            id: vt[i],
            point: p_t[i],
            tolerance: tol,
        });
    }

    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut add_edge = |curve: CurveDef, v0: EntityId, v1: EntityId| -> EntityId {
        let cref = CurveRef(curves.len());
        curves.push(curve);
        let id = b.id();
        edges.push(Edge {
            id,
            curve: cref,
            vertices: [v0, v1],
            tolerance: tol,
        });
        id
    };

    // Bottom ring (CCW from +Z: 0->1->2->3->0)
    let eb: Vec<EntityId> = (0..4)
        .map(|i| {
            add_edge(
                CurveDef::line(p_b[i], p_b[(i + 1) % 4]),
                vb[i],
                vb[(i + 1) % 4],
            )
        })
        .collect();
    // Vertical pillars (bottom -> top)
    let ev: Vec<EntityId> = (0..4)
        .map(|i| add_edge(CurveDef::line(p_b[i], p_t[i]), vb[i], vt[i]))
        .collect();

    // Top ring: exact cubic Bezier boundary curves extracted directly from `top_patch`!
    // 0: v=0, u: 0->1 (vt[0] -> vt[1])
    let top_c0 = NurbsCurve::new(
        3,
        (0..4).map(|i| top_patch.control[i][0]).collect(),
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("top boundary curve 0");
    // 1: u=1, v: 0->1 (vt[1] -> vt[2])
    let top_c1 = NurbsCurve::new(
        3,
        (0..4).map(|j| top_patch.control[3][j]).collect(),
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("top boundary curve 1");
    // 2: v=1, u: 1->0 (vt[2] -> vt[3])
    let top_c2 = NurbsCurve::new(
        3,
        (0..4).rev().map(|i| top_patch.control[i][3]).collect(),
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("top boundary curve 2");
    // 3: u=0, v: 1->0 (vt[3] -> vt[0])
    let top_c3 = NurbsCurve::new(
        3,
        (0..4).rev().map(|j| top_patch.control[0][j]).collect(),
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("top boundary curve 3");

    let et = [
        add_edge(CurveDef::Nurbs(top_c0), vt[0], vt[1]),
        add_edge(CurveDef::Nurbs(top_c1), vt[1], vt[2]),
        add_edge(CurveDef::Nurbs(top_c2), vt[2], vt[3]),
        add_edge(CurveDef::Nurbs(top_c3), vt[3], vt[0]),
    ];

    let surfaces = vec![
        // 0: bottom plane (outward normal -Z)
        SurfaceDef::Plane {
            origin: Point3::new(x0, y0, z_bot),
            normal: Vector3::new(0.0, 0.0, -1.0),
        },
        // 1: top sculpted NURBS (du = +X, dv = +Y => outward normal +Z)
        SurfaceDef::Nurbs(Box::new(top_patch)),
        // 2: south wall y = y0 (outward -Y)
        SurfaceDef::Plane {
            origin: Point3::new(x0, y0, z_bot),
            normal: Vector3::new(0.0, -1.0, 0.0),
        },
        // 3: east wall x = x1 (outward +X)
        SurfaceDef::Plane {
            origin: Point3::new(x1, y0, z_bot),
            normal: Vector3::new(1.0, 0.0, 0.0),
        },
        // 4: north wall y = y1 (outward +Y)
        SurfaceDef::Plane {
            origin: Point3::new(x1, y1, z_bot),
            normal: Vector3::new(0.0, 1.0, 0.0),
        },
        // 5: west wall x = x0 (outward -X)
        SurfaceDef::Plane {
            origin: Point3::new(x0, y1, z_bot),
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
        // Bottom face (normal -Z, loop CW from +Z: 0<-3<-2<-1<-0)
        Face {
            id: b.id(),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (eb[3], Sense::Reversed),
                (eb[2], Sense::Reversed),
                (eb[1], Sense::Reversed),
                (eb[0], Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        // Top NURBS face (normal +Z, loop CCW from +Z: et[0], et[1], et[2], et[3])
        Face {
            id: b.id(),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (et[0], Sense::Forward),
                (et[1], Sense::Forward),
                (et[2], Sense::Forward),
                (et[3], Sense::Forward),
            ])],
            domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
            tolerance: tol,
        },
        // South wall (y = y0, outward -Y): eb[0] fwd, ev[1] fwd, et[0] rev, ev[0] rev
        Face {
            id: b.id(),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (eb[0], Sense::Forward),
                (ev[1], Sense::Forward),
                (et[0], Sense::Reversed),
                (ev[0], Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        // East wall (x = x1, outward +X): eb[1] fwd, ev[2] fwd, et[1] rev, ev[1] rev
        Face {
            id: b.id(),
            surface: SurfaceRef(3),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (eb[1], Sense::Forward),
                (ev[2], Sense::Forward),
                (et[1], Sense::Reversed),
                (ev[1], Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        // North wall (y = y1, outward +Y): eb[2] fwd, ev[3] fwd, et[2] rev, ev[2] rev
        Face {
            id: b.id(),
            surface: SurfaceRef(4),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (eb[2], Sense::Forward),
                (ev[3], Sense::Forward),
                (et[2], Sense::Reversed),
                (ev[2], Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        // West wall (x = x0, outward -X): eb[3] fwd, ev[0] fwd, et[3] rev, ev[3] rev
        Face {
            id: b.id(),
            surface: SurfaceRef(5),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (eb[3], Sense::Forward),
                (ev[0], Sense::Forward),
                (et[3], Sense::Reversed),
                (ev[3], Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
    ];

    let mut body = Body {
        id: b.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(faces)],
        surfaces,
        curves,
        edges,
        vertices,
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut body);
    assert_eq!(
        validate(&body),
        Ok(()),
        "sculpted NURBS block fixture must validate"
    );
    body
}

fn assert_valid_watertight_nurbs_solid(body: &Body, tol: Tolerance, label: &str) -> f64 {
    assert_eq!(body.kind, BodyKind::Solid, "{label}: expected Solid");
    assert_eq!(validate(body), Ok(()), "{label}: validation failed");
    let mesh = tessellate(body, tol).expect("tessellate NURBS solid");
    assert!(is_closed(&mesh), "{label}: mesh must be watertight");
    // Verify every coedge on every NURBS face agrees with its 3D edge curve.
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if let Some(surf @ SurfaceDef::Nurbs(_)) = body.surface(face.surface) {
            for lp in &face.loops {
                for ce in &lp.coedges {
                    let edge = body.edge(ce.edge).expect("edge");
                    let curve = body.curve(edge.curve).expect("curve");
                    let pc = ce
                        .pcurve
                        .as_ref()
                        .expect("coedge on NURBS face must carry a pcurve");
                    assert!(
                        pcurve::agrees(
                            surf,
                            curve,
                            pc,
                            edge.tolerance.linear().max(body.tolerance.linear())
                        ),
                        "{label}: PCurve disagrees with 3D edge on NURBS face {:?}",
                        face.id
                    );
                }
            }
        }
    }
    mass::volume(body)
}

#[test]
fn nurbs_nurbs_ssi_scale_invariance_and_boundary_accuracy() {
    for scale in [1e-3, 1.0, 1e2, 1e4] {
        let tol = Tolerance::for_scale(scale);
        let dom = Domain::new(0.0, 1.0, 0.0, 1.0);
        // Smooth bicubic dome-wave patch A curving in X and Y.
        let patch_a = bicubic_height_patch(-scale, scale, -scale, scale, |i, j| {
            if (1..=2).contains(&i) && (1..=2).contains(&j) {
                0.6 * scale
            } else {
                0.0
            }
        });
        // Tilted curved bicubic NURBS patch B slicing transversely across patch A.
        let patch_b = bicubic_height_patch(-scale, scale, -scale, scale, |i, j| {
            let u = i as f64 / 3.0;
            let v = j as f64 / 3.0;
            0.25 * scale + 0.35 * scale * (u - 0.5) - 0.15 * scale * (v - 0.5) * (v - 0.5)
        });
        let surf_a = SurfaceDef::nurbs(patch_a);
        let surf_b = SurfaceDef::nurbs(patch_b);

        let outcome = intersect_surfaces(&surf_a, dom, &surf_b, dom, tol)
            .unwrap_or_else(|e| panic!("scale {scale}: NURBS-NURBS SSI failed: {e}"));
        let SsiOutcome::Transverse { branches } = outcome else {
            panic!("scale {scale}: expected Transverse intersection, got {outcome:?}");
        };
        assert!(
            !branches.is_empty(),
            "scale {scale}: expected at least one branch"
        );
        for branch in &branches {
            assert!(
                branch.max_error <= tol.linear(),
                "scale {scale}: max_error {:.3e} exceeds tol {:.3e}",
                branch.max_error,
                tol.linear()
            );
            assert!(
                matches!(branch.pcurve_a, PCurve::Nurbs2(_))
                    && matches!(branch.pcurve_b, PCurve::Nurbs2(_)),
                "scale {scale}: expected synchronized PCurve::Nurbs2"
            );
            assert!(
                pcurve::agrees(
                    &surf_a,
                    &CurveDef::Nurbs(branch.curve_3d.clone()),
                    &branch.pcurve_a,
                    tol.linear()
                ),
                "scale {scale}: pcurve_a must agree with curve_3d"
            );
            assert!(
                pcurve::agrees(
                    &surf_b,
                    &CurveDef::Nurbs(branch.curve_3d.clone()),
                    &branch.pcurve_b,
                    tol.linear()
                ),
                "scale {scale}: pcurve_b must agree with curve_3d"
            );
            if !branch.closed {
                for t in [0.0, 1.0] {
                    let pa = branch.pcurve_a.point_at(t);
                    let pb = branch.pcurve_b.point_at(t);
                    let on_bdry = |p: cadio_model::Point2| {
                        p.x.abs() <= 1e-4
                            || (p.x - 1.0).abs() <= 1e-4
                            || p.y.abs() <= 1e-4
                            || (p.y - 1.0).abs() <= 1e-4
                    };
                    assert!(
                        on_bdry(pa) || on_bdry(pb),
                        "scale {scale}: open branch endpoint at t={t} must land on a patch boundary"
                    );
                }
            }
        }
    }
}

#[test]
fn nurbs_nurbs_ssi_finds_closed_interior_loop_and_multi_branch() {
    let tol = Tolerance::default();
    let dom = Domain::new(0.0, 1.0, 0.0, 1.0);

    // 1. Closed interior loop: central dome cut horizontally by a gently curved saddle patch.
    let dome = bicubic_height_patch(-10.0, 10.0, -10.0, 10.0, |i, j| {
        if (1..=2).contains(&i) && (1..=2).contains(&j) {
            8.0
        } else {
            0.0
        }
    });
    let sheet = bicubic_height_patch(-10.0, 10.0, -10.0, 10.0, |i, j| {
        let u = i as f64 / 3.0 - 0.5;
        let v = j as f64 / 3.0 - 0.5;
        2.5 + 0.4 * (u * u - v * v)
    });
    let surf_dome = SurfaceDef::nurbs(dome);
    let surf_sheet = SurfaceDef::nurbs(sheet);
    let closed_out = intersect_surfaces(&surf_dome, dom, &surf_sheet, dom, tol)
        .expect("closed interior loop SSI");
    let SsiOutcome::Transverse { branches } = closed_out else {
        panic!("expected closed Transverse loop, got {closed_out:?}");
    };
    assert!(
        branches.iter().any(|b| b.closed),
        "dual-tree seeding must discover closed interior NURBS-NURBS loop"
    );
    for b in &branches {
        let c3d = CurveDef::Nurbs(b.curve_3d.clone());
        assert!(b.max_error <= tol.linear());
        assert!(pcurve::agrees(&surf_dome, &c3d, &b.pcurve_a, tol.linear()));
        assert!(pcurve::agrees(&surf_sheet, &c3d, &b.pcurve_b, tol.linear()));
    }

    // 2. Two disconnected branches: twin-ridge cubic B-spline intersected by a tilted curved sheet.
    let mut ctrl = Vec::with_capacity(6);
    for i in 0..6 {
        let x = -10.0 + 4.0 * i as f64;
        let z = match i {
            1 | 4 => 6.0,
            2 | 3 => -2.0,
            _ => 0.0,
        };
        let mut row = Vec::with_capacity(4);
        for j in 0..4 {
            let y = -6.0 + 4.0 * j as f64;
            row.push(Point3::new(x, y, z));
        }
        ctrl.push(row);
    }
    let twin_ridge = NurbsSurface::new(
        3,
        3,
        ctrl,
        vec![vec![1.0; 4]; 6],
        vec![0.0, 0.0, 0.0, 0.0, 0.35, 0.65, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("twin-ridge NURBS");
    let cap = bicubic_height_patch(-10.0, 10.0, -6.0, 6.0, |i, j| {
        let u = i as f64 / 3.0 - 0.5;
        let v = j as f64 / 3.0 - 0.5;
        1.8 + 0.2 * u + 0.3 * v * v
    });
    let multi = intersect_surfaces(
        &SurfaceDef::nurbs(twin_ridge),
        dom,
        &SurfaceDef::nurbs(cap),
        dom,
        tol,
    )
    .expect("multi-branch NURBS SSI");
    let SsiOutcome::Transverse { branches } = multi else {
        panic!("expected multi-branch Transverse outcome, got {multi:?}");
    };
    assert!(
        branches.len() >= 2,
        "dual-tree subdivision must find both disconnected intersection branches, got {}",
        branches.len()
    );
}

#[test]
fn rational_nurbs_two_sphere_lens_union_intersection_and_removal() {
    let tol = Tolerance::default();
    let ball_a = nurbs_ball(Point3::new(0.0, 0.0, 0.0), 1.0);
    let ball_b = nurbs_ball(Point3::new(1.0, 0.0, 0.0), 1.0);

    let exact_lens = 5.0 * PI / 12.0;
    let exact_union = 2.0 * (4.0 * PI / 3.0) - exact_lens;
    let exact_removal = (4.0 * PI / 3.0) - exact_lens;

    let inter = general_fuse(&ball_a, &ball_b, BooleanOperation::Intersection, tol)
        .expect("NURBS two-sphere intersection");
    let v_inter = assert_valid_watertight_nurbs_solid(&inter.body, tol, "NURBS lens intersection");
    let inter_rel = (v_inter - exact_lens).abs() / exact_lens;
    assert!(
        inter_rel <= 1e-4,
        "NURBS lens volume {v_inter:.6} vs {exact_lens:.6} (rel err {inter_rel:.2e})"
    );

    let uni = general_fuse(&ball_a, &ball_b, BooleanOperation::Union, tol)
        .expect("NURBS two-sphere union");
    let v_uni = assert_valid_watertight_nurbs_solid(&uni.body, tol, "NURBS spheres union");
    let uni_rel = (v_uni - exact_union).abs() / exact_union;
    assert!(
        uni_rel <= 1e-4,
        "NURBS spheres union volume {v_uni:.6} vs {exact_union:.6} (rel err {uni_rel:.2e})"
    );

    let rem = general_fuse(&ball_a, &ball_b, BooleanOperation::Removal, tol)
        .expect("NURBS two-sphere removal");
    let v_rem = assert_valid_watertight_nurbs_solid(&rem.body, tol, "NURBS spheres removal");
    let rem_rel = (v_rem - exact_removal).abs() / exact_removal;
    assert!(
        rem_rel <= 1e-4,
        "NURBS spheres removal volume {v_rem:.6} vs {exact_removal:.6} (rel err {rem_rel:.2e})"
    );
}

fn cut_parabolic_cap(height: f64, tol: Tolerance) -> Body {
    // z = height - ((x - 50)^2 + (y - 50)^2) / 100 in cubic Bernstein form.
    let q = [0.25, -1. / 12., -1. / 12., 0.25];
    let dome = bicubic_height_patch(0., 100., 0., 100., |i, j| height - 100. * (q[i] + q[j]));
    let plane = bicubic_height_patch(-10., 110., -10., 110., |_, _| 0.);
    let stock = sculpted_nurbs_block(0., 100., 0., 100., -100., dome, tol);
    let tool = sculpted_nurbs_block(-10., 110., -10., 110., -110., plane, tol);
    general_fuse(&stock, &tool, BooleanOperation::Removal, tol)
        .expect("cut the cap at its circular base")
        .body
}

#[test]
fn a_shallow_section_leaves_one_closed_cap() {
    let tol = Tolerance::for_scale(100.);
    let height = 0.001;
    let cap = cut_parabolic_cap(height, tol);
    let volume = assert_valid_watertight_nurbs_solid(&cap, tol, "shallow cap");
    assert_eq!(cap.shells.len(), 1);
    assert_eq!(cap.face_count(), 2);
    // The base disk has radius squared 100h and the mean height is h/2.
    let expected = 50. * PI * height.powi(2);
    assert!((volume / expected - 1.).abs() < 1e-4, "{volume}");
}

#[test]
fn a_parabolic_cap_cut_measures_the_spatial_circle() {
    let tol = Tolerance::for_scale(100.);
    let cap = cut_parabolic_cap(1., tol);
    validate(&cap).expect("valid parabolic cap");
    // Radius 10 and mean height 1/2. Include both the disk and the curved roof.
    let volume = mass::try_volume(&cap).expect("volume");
    let area = mass::try_area(&cap).expect("area");
    let curved = PI * 10000. / 6. * (1.04_f64.powf(1.5) - 1.);
    assert!((volume - 50. * PI).abs() < tol.linear(), "{volume}");
    assert!((area - (100. * PI + curved)).abs() < 1e-4, "{area}");
}

#[test]
fn sculpted_nurbs_wave_blocks_union_intersection_and_removal() {
    let tol = Tolerance::default();

    // Sculpted NURBS wave solid A: domed/wavy top over [0, 20] × [0, 20], z_bot = 0.
    let patch_a = bicubic_height_patch(0.0, 20.0, 0.0, 20.0, |i, j| {
        let u = i as f64 / 3.0;
        let v = j as f64 / 3.0;
        10.0 + 3.0 * (u * PI).sin() - 1.5 * (v * PI).sin() + 1.0 * (u - 0.5) * (v - 0.5)
    });
    let solid_a = sculpted_nurbs_block(0.0, 20.0, 0.0, 20.0, 0.0, patch_a, tol);

    // Sculpted NURBS wave solid B: cross-wavy top over [6, 26] × [4, 24], z_bot = 2.
    let patch_b = bicubic_height_patch(6.0, 26.0, 4.0, 24.0, |i, j| {
        let u = i as f64 / 3.0;
        let v = j as f64 / 3.0;
        9.5 - 2.0 * (u * PI).sin() + 3.5 * (v * PI).sin()
    });
    let solid_b = sculpted_nurbs_block(6.0, 26.0, 4.0, 24.0, 2.0, patch_b, tol);

    let va = mass::volume(&solid_a);
    let vb = mass::volume(&solid_b);

    let uni = general_fuse(&solid_a, &solid_b, BooleanOperation::Union, tol)
        .expect("sculpted NURBS-NURBS union");
    let v_uni = assert_valid_watertight_nurbs_solid(&uni.body, tol, "sculpted NURBS union");

    let inter = general_fuse(&solid_a, &solid_b, BooleanOperation::Intersection, tol)
        .expect("sculpted NURBS-NURBS intersection");
    let v_inter =
        assert_valid_watertight_nurbs_solid(&inter.body, tol, "sculpted NURBS intersection");

    let rem = general_fuse(&solid_a, &solid_b, BooleanOperation::Removal, tol)
        .expect("sculpted NURBS-NURBS removal");
    let v_rem = assert_valid_watertight_nurbs_solid(&rem.body, tol, "sculpted NURBS removal");

    // Inclusion-exclusion volume conservation across all three NURBS-NURBS Booleans!
    let ie_err = ((v_uni + v_inter) - (va + vb)).abs() / (va + vb);
    assert!(
        ie_err <= 1e-4,
        "V(A∪B)+V(A∩B) = {:.6} vs V(A)+V(B) = {:.6} (rel err {:.2e})",
        v_uni + v_inter,
        va + vb,
        ie_err
    );
    let diff_err = ((v_rem + v_inter) - va).abs() / va;
    assert!(
        diff_err <= 1e-4,
        "V(A\\B)+V(A∩B) = {:.6} vs V(A) = {:.6} (rel err {:.2e})",
        v_rem + v_inter,
        va,
        diff_err
    );

    // Check mesh volume agrees with quadrature volume on the NURBS-NURBS removal solid.
    let mesh =
        tessellate(&rem.body, Tolerance::for_scale(26.0)).expect("tessellate sculpted removal");
    assert!(
        is_closed(&mesh),
        "sculpted removal mesh at scale 26 must be watertight"
    );
    let m_rem = mesh_volume(&mesh);
    assert!(
        (m_rem - v_rem).abs() / v_rem <= 2e-2,
        "sculpted removal mesh volume {m_rem:.4} vs mass volume {v_rem:.4}"
    );
}

#[test]
fn closed_internal_hole_loop_cut_into_sculpted_nurbs_face() {
    let tol = Tolerance::for_scale(20.0);

    // Sculpted NURBS slab over [0, 20] × [0, 20] with curved dome-wave top surface.
    let top_patch = bicubic_height_patch(0.0, 20.0, 0.0, 20.0, |i, j| {
        let bx = if (1..=2).contains(&i) { 1.5 } else { 0.0 };
        let by = if (1..=2).contains(&j) { 1.5 } else { 0.0 };
        8.0 + bx + by
    });
    let slab = sculpted_nurbs_block(0.0, 20.0, 0.0, 20.0, 0.0, top_patch, tol);

    // Curved periodic rational NURBS barrel solid punching completely through the interior of the
    // sculpted bicubic NURBS top face without touching its outer boundary (true NURBS–NURBS cut).
    let bore = periodic_nurbs_barrel_solid(10.0, 10.0, 2.8, 0.5, -2.0, 15.0, tol);

    let rem = general_fuse(&slab, &bore, BooleanOperation::Removal, tol)
        .expect("closed internal NURBS-NURBS hole cut into sculpted NURBS slab");
    let v_rem =
        assert_valid_watertight_nurbs_solid(&rem.body, tol, "NURBS slab with NURBS internal hole");

    let inter = general_fuse(&slab, &bore, BooleanOperation::Intersection, tol)
        .expect("NURBS barrel plug intersection from sculpted NURBS slab");
    let v_inter =
        assert_valid_watertight_nurbs_solid(&inter.body, tol, "NURBS barrel plug intersection");

    let v_slab = mass::volume(&slab);
    let conservation = ((v_rem + v_inter) - v_slab).abs() / v_slab;
    assert!(
        conservation <= 1e-4,
        "NURBS-NURBS hole conservation: {:.6} + {:.6} vs {:.6} (rel err {:.2e})",
        v_rem,
        v_inter,
        v_slab,
        conservation
    );

    // Confirm the trimmed sculpted NURBS face explicitly carries an internal hole loop
    // (`Loop::internal == true`) with synchronized `PCurve::Nurbs2` spline coedges, AND that the
    // trimmed periodic NURBS barrel bore wall is present on the output solid.
    let nurbs_faces: Vec<&Face> = rem
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| matches!(rem.body.surface(f.surface), Some(SurfaceDef::Nurbs(_))))
        .collect();
    assert!(
        nurbs_faces.len() >= 2,
        "output solid must carry both the sculpted NURBS top face and the trimmed NURBS barrel bore wall, got {}",
        nurbs_faces.len()
    );
    let has_internal_nurbs_hole_pcurve = nurbs_faces.iter().any(|f| {
        f.loops.iter().any(|lp| {
            lp.internal
                && !lp.coedges.is_empty()
                && lp
                    .coedges
                    .iter()
                    .all(|ce| matches!(ce.pcurve, Some(PCurve::Nurbs2(_))))
        })
    });
    assert!(
        has_internal_nurbs_hole_pcurve,
        "trimmed sculpted NURBS top face must carry an explicit Loop::internal = true hole loop with PCurve::Nurbs2"
    );
}

#[test]
fn nurbs_boolean_k0_determinism_is_byte_identical() {
    let tol = Tolerance::for_scale(20.0);
    let patch_a = bicubic_height_patch(0.0, 16.0, 0.0, 16.0, |i, j| {
        8.0 + if (1..=2).contains(&i) && (1..=2).contains(&j) {
            2.5
        } else {
            0.0
        }
    });
    let patch_b = bicubic_height_patch(4.0, 20.0, 4.0, 20.0, |i, j| {
        7.5 + 1.2 * (i as f64 / 3.0) + if (1..=2).contains(&j) { 1.5 } else { 0.0 }
    });
    let solid_a = sculpted_nurbs_block(0.0, 16.0, 0.0, 16.0, 0.0, patch_a, tol);
    let solid_b = sculpted_nurbs_block(4.0, 20.0, 4.0, 20.0, 1.0, patch_b, tol);

    let r1 = general_fuse(&solid_a, &solid_b, BooleanOperation::Removal, tol)
        .expect("first NURBS removal");
    let r2 = general_fuse(&solid_a, &solid_b, BooleanOperation::Removal, tol)
        .expect("second NURBS removal");
    assert_eq!(
        r1.body, r2.body,
        "K0: NURBS Boolean Body must be byte-identical"
    );
    assert_eq!(
        r1.journal, r2.journal,
        "K0: NURBS Boolean TopologyJournal must be identical"
    );
}

#[test]
fn nurbs_negative_controls_folded_patch_singular_overlap_and_invalid_domain() {
    let tol = Tolerance::default();
    let dom = Domain::new(0.0, 1.0, 0.0, 1.0);

    // 1. Folded / self-intersecting NURBS patch (x reverses with vanishing Jacobian along u = 0.5).
    let folded_ctrl = vec![
        vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 10.0, 0.0)],
        vec![Point3::new(15.0, 0.0, 0.0), Point3::new(15.0, 10.0, 0.0)],
        vec![Point3::new(-5.0, 0.0, 0.0), Point3::new(-5.0, 10.0, 0.0)],
        vec![Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 10.0, 0.0)],
    ];
    let folded = NurbsSurface::new(
        3,
        1,
        folded_ctrl,
        vec![vec![1.0; 2]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("folded NURBS patch");
    let clean = bicubic_height_patch(0.0, 10.0, 0.0, 10.0, |i, j| {
        0.5 + 0.2 * (i as f64 - j as f64)
    });
    let folded_res = intersect_surfaces(
        &SurfaceDef::nurbs(folded),
        dom,
        &SurfaceDef::nurbs(clean.clone()),
        dom,
        tol,
    );
    assert!(
        matches!(folded_res, Err(SsiError::DegenerateSurface(_))),
        "folded NURBS patch must return SsiError::DegenerateSurface, got {folded_res:?}"
    );

    // 2. Singular 2D curved NURBS surface-patch tangent overlap (two identical curved domes).
    let curved = bicubic_height_patch(-5.0, 5.0, -5.0, 5.0, |i, j| {
        if (1..=2).contains(&i) && (1..=2).contains(&j) {
            4.0
        } else {
            0.0
        }
    });
    let overlap_res = intersect_surfaces(
        &SurfaceDef::nurbs(curved.clone()),
        dom,
        &SurfaceDef::nurbs(curved.clone()),
        dom,
        tol,
    );
    assert!(
        matches!(overlap_res, Err(SsiError::DegenerateSurface(_))),
        "identical curved NURBS surface overlap must return SsiError::DegenerateSurface, got {overlap_res:?}"
    );

    // 3. Invalid / empty parameter domain must return SsiError::InvalidDomain.
    let bad_dom = Domain::new(2.0, 3.0, 0.0, 1.0);
    let bad_dom_res = intersect_surfaces(
        &SurfaceDef::nurbs(curved),
        bad_dom,
        &SurfaceDef::nurbs(clean),
        dom,
        tol,
    );
    assert!(
        matches!(bad_dom_res, Err(SsiError::InvalidDomain)),
        "out-of-range domain must return SsiError::InvalidDomain, got {bad_dom_res:?}"
    );
}

fn periodic_nurbs_barrel_patch_at(
    cx: f64,
    cy: f64,
    radius: f64,
    bulge: f64,
    z0: f64,
    z1: f64,
) -> NurbsSurface {
    let w_mid = SQRT_2 / 2.0;
    let azimuth: [(f64, f64, f64); 9] = [
        (1.0, 0.0, 1.0),
        (1.0, 1.0, w_mid),
        (0.0, 1.0, 1.0),
        (-1.0, 1.0, w_mid),
        (-1.0, 0.0, 1.0),
        (-1.0, -1.0, w_mid),
        (0.0, -1.0, 1.0),
        (1.0, -1.0, w_mid),
        (1.0, 0.0, 1.0),
    ];
    let z_mid = 0.5 * (z0 + z1);
    let r_mid = radius + bulge;
    let profile = [(radius, z0), (r_mid, z_mid), (radius, z1)];
    let control: Vec<Vec<Point3>> = azimuth
        .iter()
        .map(|&(c, s, _)| {
            profile
                .iter()
                .map(|&(r, z)| Point3::new(cx + r * c, cy + r * s, z))
                .collect()
        })
        .collect();
    let weights: Vec<Vec<f64>> = azimuth.iter().map(|&(_, _, w)| vec![w, w, w]).collect();
    NurbsSurface::new(
        2,
        2,
        control,
        weights,
        vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("periodic NURBS barrel patch")
}

fn periodic_nurbs_barrel_patch(radius: f64, bulge: f64, z0: f64, z1: f64) -> NurbsSurface {
    periodic_nurbs_barrel_patch_at(0.0, 0.0, radius, bulge, z0, z1)
}

/// Build a closed, validated solid bounded by a periodic rational NURBS bulging barrel wall
/// (`SurfaceEval::period().0 == Some(1.0)`) and planar caps at `z = z0` and `z = z1`.
fn periodic_nurbs_barrel_solid(
    cx: f64,
    cy: f64,
    radius: f64,
    bulge: f64,
    z0: f64,
    z1: f64,
    tol: Tolerance,
) -> Body {
    let patch = periodic_nurbs_barrel_patch_at(cx, cy, radius, bulge, z0, z1);
    let rim_curve = |v_idx: usize| -> CurveDef {
        let ctrl: Vec<Point3> = patch.control.iter().map(|row| row[v_idx]).collect();
        let wts: Vec<f64> = patch.weights.iter().map(|row| row[v_idx]).collect();
        CurveDef::Nurbs(
            NurbsCurve::new(2, ctrl, wts, patch.knots_u.clone())
                .expect("rational NURBS rim circle"),
        )
    };
    let bot_curve = rim_curve(0);
    let top_curve = rim_curve(2);

    let mut b = Builder::new();
    let v_bot = b.id();
    let v_top = b.id();
    let e_bot = b.id();
    let e_top = b.id();

    let vertices = vec![
        Vertex {
            id: v_bot,
            point: bot_curve.point_at(0.0),
            tolerance: tol,
        },
        Vertex {
            id: v_top,
            point: top_curve.point_at(0.0),
            tolerance: tol,
        },
    ];
    let curves = vec![bot_curve, top_curve];
    let edges = vec![
        Edge {
            id: e_bot,
            curve: CurveRef(0),
            vertices: [v_bot, v_bot],
            tolerance: tol,
        },
        Edge {
            id: e_top,
            curve: CurveRef(1),
            vertices: [v_top, v_top],
            tolerance: tol,
        },
    ];
    let surfaces = vec![
        SurfaceDef::Plane {
            origin: Point3::new(cx, cy, z0),
            normal: Vector3::new(0.0, 0.0, -1.0),
        },
        SurfaceDef::Plane {
            origin: Point3::new(cx, cy, z1),
            normal: Vector3::new(0.0, 0.0, 1.0),
        },
        SurfaceDef::Nurbs(Box::new(patch)),
    ];
    let faces = vec![
        Face {
            id: b.id(),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    edge: e_bot,
                    sense: Sense::Reversed,
                    pcurve: None,
                }],
            }],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: b.id(),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    edge: e_top,
                    sense: Sense::Forward,
                    pcurve: None,
                }],
            }],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: b.id(),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            loops: vec![
                Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        edge: e_bot,
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(0.0, 0.0),
                            to: Point2::new(1.0, 0.0),
                        }),
                    }],
                },
                Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        edge: e_top,
                        sense: Sense::Reversed,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(0.0, 1.0),
                            to: Point2::new(1.0, 1.0),
                        }),
                    }],
                },
            ],
            domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
            tolerance: tol,
        },
    ];
    let mut body = Body {
        id: b.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(faces)],
        surfaces,
        curves,
        edges,
        vertices,
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut body);
    assert_eq!(
        validate(&body),
        Ok(()),
        "periodic NURBS barrel solid fixture must validate"
    );
    body
}

#[test]
fn periodic_nurbs_barrel_ssi_and_face_trimming() {
    let tol = Tolerance::default();
    let barrel_patch = periodic_nurbs_barrel_patch(5.0, 1.0, 0.0, 10.0);
    let barrel_surf = SurfaceDef::nurbs(barrel_patch.clone());
    assert!(
        barrel_surf.period().0.is_some(),
        "periodic NURBS barrel must report a u-period via SurfaceEval::period()"
    );

    // Intersect the periodic NURBS barrel across its u=0 seam with a curved bicubic NURBS sheet.
    let cutter_patch = bicubic_height_patch(-8.0, 8.0, -8.0, 8.0, |i, j| {
        let u = i as f64 / 3.0 - 0.5;
        let v = j as f64 / 3.0 - 0.5;
        5.0 + 1.5 * u + 0.5 * v * v
    });
    let cutter_surf = SurfaceDef::nurbs(cutter_patch);
    let dom = Domain::new(0.0, 1.0, 0.0, 1.0);
    let outcome = intersect_surfaces(&barrel_surf, dom, &cutter_surf, dom, tol)
        .expect("periodic NURBS barrel SSI");
    let SsiOutcome::Transverse { branches } = outcome else {
        panic!("expected Transverse branches on periodic NURBS barrel, got {outcome:?}");
    };
    assert!(!branches.is_empty());
    for branch in &branches {
        assert!(
            branch.max_error <= tol.linear(),
            "periodic barrel SSI max_error {:.3e} > tol {:.3e}",
            branch.max_error,
            tol.linear()
        );
        let c3d = CurveDef::Nurbs(branch.curve_3d.clone());
        assert!(
            pcurve::agrees(&barrel_surf, &c3d, &branch.pcurve_a, tol.linear()),
            "periodic barrel pcurve_a must agree with 3D curve inside clamped domain"
        );
        assert!(
            pcurve::agrees(&cutter_surf, &c3d, &branch.pcurve_b, tol.linear()),
            "cutter pcurve_b must agree with 3D curve"
        );
    }
}

#[test]
fn a_spatial_rim_keeps_both_sides_of_a_periodic_seam() {
    use cadio_kernel::nurbs::{evaluate, loop_coverage};

    let surface = periodic_nurbs_barrel_patch(5., 1., 0., 8.);
    for (start, width, height) in [(0., 1., 1.), (0., 1., 0.5), (0.875, 0.25, 1.)] {
        let mut rim = Vec::new();
        for (v, reverse) in [(0., false), (height, true)] {
            for i in 0..=16 {
                let fraction = f64::from(if reverse { 16 - i } else { i }) / 16.;
                let u = (start + width * fraction) % 1.;
                rim.push(evaluate(&surface, u, v).0);
            }
        }
        for _ in 0..2 {
            let share = loop_coverage(&surface, &rim, 1e-7).expect("points on the barrel");
            assert!(
                (share - width * height).abs() < 1e-7,
                "{width} by {height} covered {share}"
            );
            rim.reverse();
        }
    }
}

#[test]
fn a_periodic_wall_with_a_seam_shares_its_cap_edges() {
    let tol = Tolerance::for_scale(10.);
    let mut body = periodic_nurbs_barrel_solid(0., 0., 5., 0., 0., 8., tol);
    let seam = EntityId::new(100);
    body.edges.push(Edge {
        id: seam,
        curve: CurveRef(body.curves.len()),
        vertices: [body.vertices[0].id, body.vertices[1].id],
        tolerance: tol,
    });
    body.curves.push(CurveDef::Line {
        origin: body.vertices[0].point,
        direction: Vector3::new(0., 0., 1.),
        length: 8.,
    });
    // The same cylinder, with its two circles joined into one spatial rim.
    let wall = &mut body.shells[0].faces[2];
    let top = wall.loops.remove(1).coedges.remove(0);
    let rim = &mut wall.loops[0].coedges;
    rim[0].pcurve = None;
    rim.push(Coedge {
        edge: seam,
        sense: Sense::Forward,
        pcurve: None,
    });
    rim.push(Coedge {
        pcurve: None,
        ..top
    });
    rim.push(Coedge {
        edge: seam,
        sense: Sense::Reversed,
        pcurve: None,
    });
    let expected = PI * 25. * 8.;
    for transpose in [false, true] {
        if transpose {
            let SurfaceDef::Nurbs(s) = &mut body.surfaces[2] else {
                unreachable!()
            };
            let n = s.control[0].len();
            s.control = (0..n)
                .map(|j| s.control.iter().map(|r| r[j]).collect())
                .collect();
            s.weights = (0..n)
                .map(|j| s.weights.iter().map(|r| r[j]).collect())
                .collect();
            std::mem::swap(&mut s.knots_u, &mut s.knots_v);
            body.shells[0].faces[2].sense = Sense::Reversed;
        }
        for start in 0..4 {
            validate(&body).expect("closed cylinder");
            let mesh = tessellate(&body, tol).expect("cylinder mesh");
            assert!(is_closed(&mesh), "transposed {transpose}, start {start}");
            assert!((mesh_volume(&mesh) - expected).abs() < 0.002 * expected);
            assert!((mass::volume(&body) - expected).abs() < 1e-6);
            body.shells[0].faces[2].loops[0].coedges.rotate_left(1);
        }
    }
}
