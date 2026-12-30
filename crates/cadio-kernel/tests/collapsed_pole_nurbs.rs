//! Integration tests for non-periodic 3-sided collapsed-pole NURBS patches in closed B-Rep solids.
//!
//! Verifies all four collapsed boundary orientations (`u0`, `u1`, `v0`, `v1`):
//! - structural `validate` passes,
//! - `mass::try_volume` and `mass::try_area` succeed without panicking and match mesh integration,
//! - conforming `tessellate` produces a watertight (`is_closed == true`) triangle mesh against
//!   neighboring planar faces.

#![allow(clippy::expect_used, reason = "integration test assertions")]

use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mass, mesh_volume, tessellate};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, NurbsSurface, Point3,
    Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

/// Build a closed 4-face tetrahedron-like solid whose top face is a smooth curved 3-sided
/// bicubic NURBS patch collapsed to a single pole along `(along_u, side)`, bounded by 3 planar
/// faces that share its 3 boundary curves.
fn build_collapsed_pole_solid(along_u: bool, side: usize) -> Body {
    let o = Point3::new(0.0, 0.0, 0.0);
    let a = Point3::new(10.0, 0.0, 0.0);
    let b = Point3::new(0.0, 10.0, 0.0);
    let c = Point3::new(0.0, 0.0, 10.0);

    // Build bicubic net where r=0 is base A..B and interior bows outward along (1,1,1),
    // collapsing to pole C at r=1.
    let mut net = vec![vec![Point3::new(0.0, 0.0, 0.0); 4]; 4];
    for r in 0..4 {
        let fr = r as f64 / 3.0;
        for col in 0..4 {
            let fc = col as f64 / 3.0;
            let bx = a.x + (b.x - a.x) * fc;
            let by = a.y + (b.y - a.y) * fc;
            let bz = a.z + (b.z - a.z) * fc;
            let bulge = if r == 0 || r == 3 || col == 0 || col == 3 {
                0.0
            } else {
                1.2
            };
            let pt = Point3::new(
                bx + (c.x - bx) * fr + bulge,
                by + (c.y - by) * fr + bulge,
                bz + (c.z - bz) * fr + bulge,
            );
            let trans = if side == 1 { r } else { 3 - r };
            let (iu, iv) = if along_u { (col, trans) } else { (trans, col) };
            net[iu][iv] = pt;
        }
    }
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let patch = NurbsSurface::new(3, 3, net, vec![vec![1.0; 4]; 4], knots.clone(), knots)
        .expect("valid collapsed NURBS patch");

    // Determine `f_top` sense so its outward normal points toward (+1, +1, +1).
    let n_mid = cadio_kernel::nurbs::normal(&patch, 0.5, 0.5).expect("interior normal");
    let top_sense = if n_mid.dot(Vector3::new(1.0, 1.0, 1.0)) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    let tol = Tolerance::default();
    let vertices = vec![
        Vertex {
            id: EntityId::new(1),
            point: o,
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(2),
            point: a,
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(3),
            point: b,
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(4),
            point: c,
            tolerance: tol,
        },
    ];
    let line_curve = |p: Point3, q: Point3| {
        let d = q - p;
        let len = d.length();
        CurveDef::Line {
            origin: p,
            direction: d * (1.0 / len),
            length: len,
        }
    };
    let curves = vec![
        line_curve(o, a), // 0: O->A
        line_curve(o, b), // 1: O->B
        line_curve(o, c), // 2: O->C
        line_curve(a, b), // 3: A->B
        line_curve(b, c), // 4: B->C
        line_curve(c, a), // 5: C->A
    ];
    let edges = vec![
        Edge {
            id: EntityId::new(20),
            vertices: [EntityId::new(1), EntityId::new(2)],
            curve: CurveRef(0),
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(21),
            vertices: [EntityId::new(1), EntityId::new(3)],
            curve: CurveRef(1),
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(22),
            vertices: [EntityId::new(1), EntityId::new(4)],
            curve: CurveRef(2),
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(23),
            vertices: [EntityId::new(2), EntityId::new(3)],
            curve: CurveRef(3),
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(24),
            vertices: [EntityId::new(3), EntityId::new(4)],
            curve: CurveRef(4),
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(25),
            vertices: [EntityId::new(4), EntityId::new(2)],
            curve: CurveRef(5),
            tolerance: tol,
        },
    ];
    let surfaces = vec![
        SurfaceDef::Plane {
            origin: o,
            normal: Vector3::new(0.0, 0.0, -1.0),
        },
        SurfaceDef::Plane {
            origin: o,
            normal: Vector3::new(0.0, -1.0, 0.0),
        },
        SurfaceDef::Plane {
            origin: o,
            normal: Vector3::new(-1.0, 0.0, 0.0),
        },
        SurfaceDef::Nurbs(Box::new(patch)),
    ];
    let ce = |id: u64, sense: Sense| Coedge {
        edge: EntityId::new(id),
        sense,
        pcurve: None,
    };
    let faces = vec![
        // f_xy: O->B->A->O (normal -Z)
        Face {
            id: EntityId::new(40),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![
                ce(21, Sense::Forward),
                ce(23, Sense::Reversed),
                ce(20, Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        // f_xz: O->A->C->O (normal -Y)
        Face {
            id: EntityId::new(41),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![
                ce(20, Sense::Forward),
                ce(25, Sense::Reversed),
                ce(22, Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        // f_yz: O->C->B->O (normal -X)
        Face {
            id: EntityId::new(42),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![
                ce(22, Sense::Forward),
                ce(24, Sense::Reversed),
                ce(21, Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        // f_top: A->B->C->A (outward (+1,+1,+1))
        Face {
            id: EntityId::new(43),
            surface: SurfaceRef(3),
            sense: top_sense,
            loops: vec![Loop::outer(vec![
                ce(23, Sense::Forward),
                ce(24, Sense::Forward),
                ce(25, Sense::Forward),
            ])],
            domain: None,
            tolerance: tol,
        },
    ];
    Body {
        id: EntityId::new(100),
        kind: BodyKind::Solid,
        shells: vec![Shell::new(faces)],
        vertices,
        edges,
        curves,
        surfaces,
        sweep: None,
        tolerance: tol,
    }
}

#[test]
fn collapsed_pole_solid_validates_measures_and_tessellates_watertight_on_all_four_sides() {
    let mut volumes = Vec::new();
    let mut areas = Vec::new();
    for (along_u, side) in [(true, 0), (true, 1), (false, 0), (false, 1)] {
        let body = build_collapsed_pole_solid(along_u, side);
        validate(&body).expect("collapsed-pole solid must pass structural validation");

        let vol = mass::try_volume(&body).expect("try_volume must succeed without panicking");
        let area = mass::try_area(&body).expect("try_area must succeed without panicking");
        assert!(
            vol > 166.6 && vol < 230.0,
            "({along_u},{side}) expected bulged tetrahedron volume > 166.6, got {vol}"
        );

        let tris = tessellate(&body, body.tolerance).expect("tessellate succeeds");
        assert!(
            is_closed(&tris),
            "({along_u},{side}) collapsed-pole solid mesh must be watertight"
        );
        let mvol = mesh_volume(&tris);
        assert!(
            (mvol - vol).abs() / vol < 1e-2,
            "({along_u},{side}) mesh volume {mvol} diverged from exact mass::try_volume {vol}"
        );
        volumes.push(vol);
        areas.push(area);
    }
    // All four re-parameterizations describe the exact same physical solid.
    for v in &volumes[1..] {
        assert!(
            (v - volumes[0]).abs() < 1e-9,
            "volume must be invariant to collapsed side orientation: {volumes:?}"
        );
    }
    for a in &areas[1..] {
        assert!(
            (a - areas[0]).abs() < 1e-9,
            "area must be invariant to collapsed side orientation: {areas:?}"
        );
    }
}
