//! The ring torus primitive: closed manifold geometry and its closed-form mass properties.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::PI;

use cadio_kernel::KernelError;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{SurfaceDef, Tolerance};

#[test]
fn a_ring_torus_validates_and_matches_its_closed_form() {
    let (major, minor) = (7.0, 2.5);
    let body = cadio_kernel::torus(major, minor, Tolerance::default()).expect("a ring torus");
    validate(&body).expect("the torus is a valid closed manifold");
    assert_eq!(body.face_count(), 1, "one analytic torus face");
    assert_eq!(body.edges.len(), 2, "equator and meridian");
    let face = &body.shells[0].faces[0];
    let surface = body.surface(face.surface).expect("torus surface");
    for edge in &body.edges {
        let sides: Vec<_> = face.loops[0]
            .coedges
            .iter()
            .filter(|coedge| coedge.edge == edge.id)
            .map(|coedge| coedge.pcurve.as_ref().expect("seam pcurve"))
            .collect();
        assert_eq!(sides.len(), 2);
        assert_ne!(
            sides[0], sides[1],
            "each seam spans opposite sides of the chart"
        );
        for side in sides {
            assert!(cadio_kernel::pcurve::agrees(
                surface,
                body.curve(edge.curve).expect("seam circle"),
                side,
                body.tolerance.linear()
            ));
        }
    }
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, SurfaceDef::Torus { .. })),
        "the face carries the analytic Torus surface"
    );

    let volume = 2.0 * PI * PI * major * minor * minor;
    let area = 4.0 * PI * PI * major * minor;
    assert!(
        (cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9,
        "volume {} vs {volume}",
        cadio_kernel::mass::volume(&body)
    );
    assert!(
        (cadio_kernel::mass::area(&body) - area).abs() < 1e-9,
        "area {} vs {area}",
        cadio_kernel::mass::area(&body)
    );

    let mesh = tessellate(&body, Tolerance::default()).expect("torus mesh");
    assert!(is_closed(&mesh), "the torus mesh is watertight");
    let meshed = mesh_volume(&mesh);
    assert!(
        (meshed - volume).abs() / volume < 5e-3,
        "mesh volume {meshed} vs exact {volume}"
    );
}

#[test]
fn a_degenerate_or_spindle_torus_is_refused_with_a_typed_error() {
    let tolerance = Tolerance::default();
    for (major, minor) in [
        (0.0, 1.0),
        (-5.0, 1.0),
        (5.0, 0.0),
        (5.0, -1.0),
        (2.0, 2.0),
        (2.0, 5.0),
        (f64::NAN, 1.0),
    ] {
        let error =
            cadio_kernel::torus(major, minor, tolerance).expect_err("an invalid torus is refused");
        assert!(
            matches!(error, KernelError::Degenerate { .. }),
            "({major}, {minor}): {error:?}"
        );
    }
}

#[test]
fn a_hollow_torus_tube_validates_and_matches_closed_form_volume_area_and_inertia() {
    let (major, outer, inner) = (25.0, 6.0, 4.5);
    let body = cadio_kernel::torus_tube(major, outer, inner, Tolerance::default())
        .expect("a hollow torus tube");
    validate(&body).expect("the hollow torus is a valid closed manifold");
    assert_eq!(body.shells.len(), 2, "outer shell + inner cavity shell");
    assert_eq!(body.face_count(), 2, "one outer and one inner torus face");
    assert_eq!(body.shells[0].faces[0].sense, cadio_model::Sense::Forward);
    assert_eq!(body.shells[1].faces[0].sense, cadio_model::Sense::Reversed);

    let expected_volume = 2.0 * PI * PI * major * (outer * outer - inner * inner);
    let expected_area = 4.0 * PI * PI * major * (outer + inner);
    let vol = cadio_kernel::mass::volume(&body);
    let area = cadio_kernel::mass::area(&body);
    assert!(
        (vol - expected_volume).abs() < 1e-8,
        "hollow torus volume {vol} vs {expected_volume}"
    );
    assert!(
        (area - expected_area).abs() < 1e-8,
        "hollow torus area {area} vs {expected_area}"
    );

    let moments = cadio_kernel::mass::moments(&body).expect("exact hollow torus moments");
    assert!(moments.centroid.distance(cadio_model::Point3::default()) < 1e-12);
    let m_out = 2.0 * PI * PI * major * outer * outer;
    let m_in = 2.0 * PI * PI * major * inner * inner;
    let expected_axial = m_out * (major * major + 0.75 * outer * outer)
        - m_in * (major * major + 0.75 * inner * inner);
    assert!(
        (moments.inertia[2][2] - expected_axial).abs() / expected_axial < 1e-12,
        "axial inertia {} vs {expected_axial}",
        moments.inertia[2][2]
    );

    let mesh = tessellate(&body, Tolerance::default()).expect("hollow torus mesh");
    assert!(is_closed(&mesh), "the hollow torus mesh is watertight");
    let meshed = mesh_volume(&mesh);
    assert!(
        (meshed - expected_volume).abs() / expected_volume < 1e-2,
        "mesh volume {meshed} vs exact {expected_volume}"
    );
}

#[test]
fn invalid_hollow_torus_radii_are_refused() {
    let tolerance = Tolerance::default();
    for (major, outer, inner) in [
        (10.0, 4.0, 4.0),
        (10.0, 4.0, 5.0),
        (10.0, 4.0, 0.0),
        (10.0, 4.0, -1.0),
        (4.0, 4.0, 2.0),
        (3.0, 4.0, 2.0),
        (10.0, f64::NAN, 2.0),
    ] {
        let error = cadio_kernel::torus_tube(major, outer, inner, tolerance)
            .expect_err("invalid hollow torus must be refused");
        assert!(
            matches!(error, KernelError::Degenerate { .. }),
            "({major}, {outer}, {inner}): {error:?}"
        );
    }
}
