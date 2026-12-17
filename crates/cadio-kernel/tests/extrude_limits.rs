//! Tests for thin-wall extrusion (`ExtrudeThinWall`), limit extrusion (`extrude_to_limit`),
//! and zero-unsupported capability matrix closure.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use cadio_kernel::capability::{Limit, LimitKind, Support, matrix};
use cadio_kernel::extrude::{JoinMode, extrude_to_limit, offset_loop_2d};
use cadio_kernel::{KernelError, extrude, extrude_on, is_closed, mass, tessellate, validate};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Plane, Point2, Point3,
    Profile, Segment, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn thin_limit(offset: f64, thickness: f64) -> Limit {
    Limit {
        kind: LimitKind::OffsetFromProfile,
        offset,
        reversed: false,
        thickness,
    }
}

fn limit_of(kind: LimitKind) -> Limit {
    Limit {
        kind,
        offset: 0.0,
        reversed: false,
        thickness: 0.0,
    }
}

fn make_planar_sheet(
    origin: Point3,
    u_axis: Vector3,
    v_axis: Vector3,
    half_u: f64,
    half_v: f64,
) -> Body {
    let tol = Tolerance::default();
    let mut b = Builder::new();
    let p = [
        origin + u_axis * -half_u + v_axis * -half_v,
        origin + u_axis * half_u + v_axis * -half_v,
        origin + u_axis * half_u + v_axis * half_v,
        origin + u_axis * -half_u + v_axis * half_v,
    ];
    let normal = u_axis.cross(v_axis).normalized().unwrap();
    let verts: Vec<_> = p
        .iter()
        .map(|&pt| Vertex {
            id: b.id(),
            point: pt,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        let cref = CurveRef(curves.len());
        curves.push(CurveDef::line(p[i], p[j]));
        edges.push(Edge {
            id: b.id(),
            curve: cref,
            vertices: [verts[i].id, verts[j].id],
            tolerance: tol,
        });
    }
    let surfaces = vec![SurfaceDef::plane(origin, normal)];
    let coedges = edges
        .iter()
        .map(|e| Coedge {
            pcurve: None,
            edge: e.id,
            sense: Sense::Forward,
        })
        .collect();
    let face = Face {
        id: b.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges,
        }],
        domain: None,
        tolerance: tol,
    };
    let mut body = Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell::new(vec![face])],
        edges,
        vertices: verts,
        surfaces,
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    body
}

#[test]
fn thin_wall_rectangle_exact_volume_and_watertight_mesh() {
    let tol = Tolerance::default();
    let body = extrude(
        &Profile::rectangle(10.0, 6.0),
        thin_limit(2.0, 1.0),
        thin_limit(2.0, 1.0),
        tol,
    )
    .expect("thin-wall rectangle");
    validate::validate(&body).expect("valid topology/geometry");
    let mesh = tessellate(&body, tol).expect("tessellates");
    assert!(is_closed(&mesh), "thin-wall rectangle mesh is closed");

    let expected_vol = (10.0 * 6.0 - 8.0 * 4.0) * 4.0;
    let vol = mass::volume(&body);
    assert!(
        (vol - expected_vol).abs() < 1e-8,
        "expected {expected_vol}, got {vol}"
    );
}

#[test]
fn thin_wall_circle_exact_annulus_volume() {
    let tol = Tolerance::default();
    let r_out = 5.0;
    let t = 1.25;
    let h = 3.0;
    let body = extrude_on(
        &Profile::circle(r_out),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        thin_limit(1.5, t),
        Limit::offset(1.5),
        tol,
    )
    .expect("thin-wall circle");
    validate::validate(&body).expect("valid cylinder tube");
    let mesh = tessellate(&body, tol).expect("tessellates");
    assert!(is_closed(&mesh), "thin-wall tube mesh is closed");

    let r_in = r_out - t;
    let expected = std::f64::consts::PI * (r_out * r_out - r_in * r_in) * h;
    let vol = mass::volume(&body);
    assert!(
        (vol - expected).abs() < 1e-7,
        "expected {expected}, got {vol}"
    );
}

#[test]
fn thin_wall_slot_with_arcs_exact_volume() {
    let tol = Tolerance::default();
    let length = 12.0;
    let width = 6.0; // r_out = 3.0
    let t = 0.75; // r_in = 2.25
    let h = 4.0;
    let body = extrude(
        &Profile::slot(length, width),
        thin_limit(2.0, t),
        thin_limit(2.0, t),
        tol,
    )
    .expect("thin-wall slot");
    validate::validate(&body).expect("valid thin-wall slot");

    let r_out = width * 0.5;
    let r_in = r_out - t;
    let straight = length - width;
    let a_out = straight * width + std::f64::consts::PI * r_out * r_out;
    let a_in = straight * (2.0 * r_in) + std::f64::consts::PI * r_in * r_in;
    let expected = (a_out - a_in) * h;
    let vol = mass::volume(&body);
    assert!(
        (vol - expected).abs() < 1e-6,
        "expected {expected}, got {vol}"
    );
}

#[test]
fn offset_loop_2d_handles_concave_l_shape_with_arc_and_miter_joins() {
    let l_shape = vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(6.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(6.0, 0.0),
            to: Point2::new(6.0, 2.0),
        },
        Segment::Line {
            from: Point2::new(6.0, 2.0),
            to: Point2::new(2.0, 2.0),
        },
        Segment::Line {
            from: Point2::new(2.0, 2.0),
            to: Point2::new(2.0, 6.0),
        },
        Segment::Line {
            from: Point2::new(2.0, 6.0),
            to: Point2::new(0.0, 6.0),
        },
        Segment::Line {
            from: Point2::new(0.0, 6.0),
            to: Point2::new(0.0, 0.0),
        },
    ];
    let arc_offset = offset_loop_2d(&l_shape, 0.5, JoinMode::Arc).expect("arc offset");
    assert!(
        arc_offset.iter().any(|s| matches!(s, Segment::Arc { .. })),
        "concave corner gets an arc join"
    );
    let miter_offset =
        offset_loop_2d(&l_shape, 0.5, JoinMode::Miter { limit: 4.0 }).expect("miter offset");
    assert!(
        miter_offset
            .iter()
            .all(|s| matches!(s, Segment::Line { .. })),
        "miter join keeps all lines"
    );
}

#[test]
fn thin_wall_refuses_invalid_and_collapsing_thicknesses() {
    let tol = Tolerance::default();
    let rect = Profile::rectangle(4.0, 4.0);
    assert!(matches!(
        extrude(&rect, thin_limit(1.0, -0.5), Limit::offset(1.0), tol),
        Err(KernelError::Degenerate { .. })
    ));
    assert!(matches!(
        extrude(&rect, thin_limit(1.0, f64::NAN), Limit::offset(1.0), tol),
        Err(KernelError::Degenerate { .. })
    ));
    assert!(matches!(
        extrude(&rect, thin_limit(1.0, 0.5), thin_limit(1.0, 0.8), tol),
        Err(KernelError::Degenerate { .. })
    ));
    assert!(matches!(
        extrude(
            &Profile::circle(2.0),
            thin_limit(1.0, 2.0),
            Limit::offset(1.0),
            tol
        ),
        Err(KernelError::Degenerate { .. })
    ));
}

#[test]
fn extrude_to_limit_until_tilted_plane_sheet() {
    let tol = Tolerance::default();
    // Plane z = 5.0 + 0.2 * x (tilted)
    let normal = Vector3::new(-0.2, 0.0, 1.0).normalized().unwrap();
    let u = Vector3::new(1.0, 0.0, 0.2).normalized().unwrap();
    let v = normal.cross(u).normalized().unwrap();
    let sheet = make_planar_sheet(Point3::new(0.0, 0.0, 5.0), u, v, 20.0, 20.0);

    let body = extrude_to_limit(
        &Profile::rectangle(4.0, 4.0),
        Plane::xy(),
        Limit::offset(0.0),
        limit_of(LimitKind::UntilGeometry),
        Some(&sheet),
        tol,
    )
    .expect("extrude until tilted sheet");
    validate::validate(&body).expect("tilted-cap solid validates");

    // Symmetric tilt about x=0: average height is 5.0, area = 16.0 => volume = 80.0.
    let vol = mass::volume(&body);
    assert!((vol - 80.0).abs() < 1e-5, "expected 80.0, got {vol}");
}

#[test]
fn extrude_to_limit_until_solid_and_multi_wall_next_through_last() {
    let tol = Tolerance::default();
    // Wall 1: z in [4, 6], Wall 2: z in [10, 13]
    let wall1 = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::new(
            Point3::new(0.0, 0.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(1.0),
        Limit::offset(1.0),
        tol,
    )
    .unwrap();
    let wall2 = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::new(
            Point3::new(0.0, 0.0, 11.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(1.5),
        Limit::offset(1.5),
        tol,
    )
    .unwrap();
    let target = cadio_kernel::fuse::general_fuse(
        &wall1,
        &wall2,
        cadio_kernel::BooleanOperation::Union,
        tol,
    )
    .unwrap()
    .body;

    let prof = Profile::rectangle(2.0, 2.0); // area = 4.0
    let next = extrude_to_limit(
        &prof,
        Plane::xy(),
        Limit::offset(0.0),
        limit_of(LimitKind::NextAlongAxis),
        Some(&target),
        tol,
    )
    .expect("NextAlongAxis");
    assert!((mass::volume(&next) - 4.0 * 4.0).abs() < 1e-6);

    let through = extrude_to_limit(
        &prof,
        Plane::xy(),
        Limit::offset(0.0),
        limit_of(LimitKind::ThroughNextAlongAxis),
        Some(&target),
        tol,
    )
    .expect("ThroughNextAlongAxis");
    assert!((mass::volume(&through) - 4.0 * 6.0).abs() < 1e-6);

    let last = extrude_to_limit(
        &prof,
        Plane::xy(),
        Limit::offset(0.0),
        limit_of(LimitKind::LastAlongAxis),
        Some(&target),
        tol,
    )
    .expect("LastAlongAxis");
    assert!((mass::volume(&last) - 4.0 * 13.0).abs() < 1e-6);

    let until = extrude_to_limit(
        &prof,
        Plane::xy(),
        Limit::offset(0.0),
        limit_of(LimitKind::UntilGeometry),
        Some(&wall1),
        tol,
    )
    .expect("UntilGeometry solid");
    assert!((mass::volume(&until) - 4.0 * 4.0).abs() < 1e-6);
}

#[test]
fn extrude_to_limit_refuses_missing_or_missed_target() {
    let tol = Tolerance::default();
    let prof = Profile::rectangle(2.0, 2.0);
    assert!(matches!(
        extrude_to_limit(
            &prof,
            Plane::xy(),
            Limit::offset(0.0),
            limit_of(LimitKind::UntilGeometry),
            None,
            tol
        ),
        Err(KernelError::Degenerate { .. })
    ));

    // Target is at z = -5..-3, while extrusion goes +z from z=0.
    let behind = extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            Point3::new(0.0, 0.0, -4.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(1.0),
        Limit::offset(1.0),
        tol,
    )
    .unwrap();
    assert!(matches!(
        extrude_to_limit(
            &prof,
            Plane::xy(),
            Limit::offset(0.0),
            limit_of(LimitKind::NextAlongAxis),
            Some(&behind),
            tol
        ),
        Err(KernelError::Degenerate { .. })
    ));
}

#[test]
fn extrude_to_limit_until_tilted_solid_block() {
    let tol = Tolerance::default();
    // Tilted solid slab: plane at z = 6.0, normal tilted in XZ.
    let normal = Vector3::new(-0.2, 0.0, 1.0).normalized().unwrap();
    let x_axis = Vector3::new(1.0, 0.0, 0.2).normalized().unwrap();
    let tilted_slab = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::new(Point3::new(0.0, 0.0, 6.0), normal, x_axis),
        Limit::offset(1.0),
        Limit::offset(1.0),
        tol,
    )
    .unwrap();
    let body = extrude_to_limit(
        &Profile::rectangle(4.0, 4.0),
        Plane::xy(),
        Limit::offset(0.0),
        limit_of(LimitKind::UntilGeometry),
        Some(&tilted_slab),
        tol,
    )
    .expect("extrude until tilted solid slab");
    validate::validate(&body).expect("tilted-solid-cap validates");
    // Slab bottom face has (p - (0,0,6)).normal = -1.0 => z(0,0) = 6.0 - sqrt(1.04).
    let expected_h = 6.0 - (1.0f64 + 0.04).sqrt();
    let expected_vol = 16.0 * expected_h;
    let vol = mass::volume(&body);
    assert!(
        (vol - expected_vol).abs() < 1e-4,
        "expected {expected_vol}, got {vol}"
    );
}

#[test]
fn extrude_to_limit_next_along_axis_tilted_solid_prunes_orphans() {
    let tol = Tolerance::default();
    // Thin tilted solid slab: thickness 0.2, centered at z = 5.0, tilted in XZ.
    let normal = Vector3::new(-0.2, 0.0, 1.0).normalized().unwrap();
    let x_axis = Vector3::new(1.0, 0.0, 0.2).normalized().unwrap();
    let thin_slab = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::new(Point3::new(0.0, 0.0, 5.0), normal, x_axis),
        Limit::offset(0.1),
        Limit::offset(0.1),
        tol,
    )
    .unwrap();
    let body = extrude_to_limit(
        &Profile::rectangle(4.0, 4.0),
        Plane::xy(),
        Limit::offset(0.0),
        limit_of(LimitKind::NextAlongAxis),
        Some(&thin_slab),
        tol,
    )
    .expect("NextAlongAxis to thin tilted slab");
    assert_eq!(body.shells.len(), 1);
    validate::validate(&body).expect("pruned single-shell body validates without orphan edges");
    let expected_h = 5.0 - 0.1 * (1.0f64 + 0.04).sqrt();
    let expected_vol = 16.0 * expected_h;
    let vol = mass::volume(&body);
    assert!(
        (vol - expected_vol).abs() < 1e-4,
        "expected {expected_vol}, got {vol}"
    );
}

#[test]
fn thin_wall_narrow_circle_extrude_to_limit() {
    let tol = Tolerance::default();
    let r_out = 5.0;
    let t = 0.05;
    let r_in = r_out - t;
    let sheet = make_planar_sheet(
        Point3::new(0.0, 0.0, 4.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        20.0,
        20.0,
    );
    let body = extrude_to_limit(
        &Profile::circle(r_out),
        Plane::xy(),
        thin_limit(0.0, 0.0),
        Limit {
            kind: LimitKind::UntilGeometry,
            offset: 0.0,
            reversed: false,
            thickness: t,
        },
        Some(&sheet),
        tol,
    )
    .expect("narrow thin-wall circle extrude_to_limit");
    validate::validate(&body).expect("narrow thin-wall tube validates");
    let expected = std::f64::consts::PI * (r_out * r_out - r_in * r_in) * 4.0;
    let vol = mass::volume(&body);
    assert!(
        (vol - expected).abs() < 1e-4,
        "expected {expected}, got {vol}"
    );
}

#[test]
fn capability_matrix_has_zero_unsupported_items() {
    for (cap, support) in matrix() {
        assert!(
            matches!(support, Support::Supported(_)),
            "{} is still unsupported: {support:?}",
            cap.label()
        );
        assert!(!cap.closure().is_empty());
    }
    for cap in [
        cadio_kernel::Capability::ExtrudeThinWall,
        cadio_kernel::Capability::ExtrudeUntilGeometry,
        cadio_kernel::Capability::Thickness,
    ] {
        assert_ne!(cap.closure(), "nothing yet");
    }
}
