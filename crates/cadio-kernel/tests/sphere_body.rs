//! A ball as a body of two hemispheres, and what a bore through it shares with it.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::interference::interference;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Body, Plane, Point3, Profile, Tolerance, Vector3};

#[path = "fixtures/segmented_ball.rs"]
mod segmented_ball;
use segmented_ball::ball;

/// A bore of `radius` through the ball, from `z = -height` to `z = +height`.
fn bore(bore_radius: f64, height: f64) -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(bore_radius),
        plane,
        Limit::offset(height),
        Limit::offset(height),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// Two hemispheres that share the seam's edges close on it, their **area** is `4 π r²`, and the ball
/// **weighs** `4/3 π r³` both from its mesh and from the integral over its faces.
///
/// Both halves face out of the ball, so both are `Forward`; the seam's edge is walked one way by each,
/// and that — not the sense — is what closes the shell. A `Reversed` southern cap looked right in the
/// winding and weighed nothing.
#[test]
fn a_ball_of_two_hemispheres_closes_on_its_seam() {
    let radius: f64 = 5.0;
    let body = ball(radius);
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the ball's mesh closes");
    let from_faces = cadio_kernel::mass::volume(&body);
    let sphere = 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3);
    assert!(
        (from_faces - sphere).abs() <= sphere * 1e-6,
        "the ball's faces weigh {from_faces} against {sphere}"
    );
    let meshed = cadio_kernel::tessellate::mesh_volume(&mesh);
    assert!(
        (meshed - sphere).abs() < sphere * 0.02,
        "{meshed} vs {sphere}"
    );
    let area: f64 = mesh
        .iter()
        .map(|t| {
            let ab = Vector3::from(t.b) - Vector3::from(t.a);
            let ac = Vector3::from(t.c) - Vector3::from(t.a);
            ab.cross(ac).length() * 0.5
        })
        .sum();
    let closed = 4.0 * std::f64::consts::PI * radius * radius;
    assert!(
        (area - closed).abs() <= closed * 2e-2,
        "the ball's mesh area is {area} against {closed}"
    );
}

/// A radius-4 bore through a radius-5 ball shares `π r² · 2√(R² − r²) = 96π` with it — the plug a
/// boolean would remove — measured on both meshes at the resolution the measurement states.
#[test]
fn a_bore_through_a_ball_shares_its_plugs_own_volume() {
    let (radius, bore_radius): (f64, f64) = (5.0, 4.0);
    let reach = (radius * radius - bore_radius * bore_radius).sqrt();
    let tool = bore(bore_radius, reach);
    let hit = interference(&ball(radius), &tool, Tolerance::default())
        .expect("the two meshes")
        .expect("they share the plug");
    let closed = std::f64::consts::PI * bore_radius * bore_radius * 2.0 * reach;
    eprintln!(
        "plug: {:.4} against {closed:.4} at resolution {:.4}",
        hit.overlap, hit.resolution
    );
    assert!(
        (hit.overlap - closed).abs() <= closed * 1e-2,
        "the plug reads {:.4} against {closed:.4} at {:.4}",
        hit.overlap,
        hit.resolution
    );
}

/// Two equal cylinders, perpendicular, their axes meeting: the Steinmetz solid, `16 r³ / 3`.
///
/// This is the same measurement the bore's plug gets, on a grid fine enough to earn a per-cent: the
/// default twenty-four a side is what the plug's 0.97 per cent was measured at, and a crossing needs
/// more.
#[test]
fn two_crossing_cylinders_share_the_steinmetz_solid() {
    use cadio_kernel::interference::interference_with;

    let radius: f64 = 5.0;
    let tolerance = Tolerance::default();
    let about_z = bore(radius, 6.0);
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );
    let about_x = extrude_on(
        &Profile::circle(radius),
        plane,
        Limit::offset(6.0),
        Limit::offset(6.0),
        tolerance,
    )
    .expect("a cylinder on its side");
    let hit = interference_with(&about_z, &about_x, tolerance, 96)
        .expect("both meshes")
        .expect("the axes meet");
    let closed = 16.0 / 3.0 * radius.powi(3);
    eprintln!(
        "Steinmetz: {:.4} against {closed:.4} at resolution {:.4}",
        hit.overlap, hit.resolution
    );
    assert!(
        (hit.overlap - closed).abs() <= closed * 1e-2,
        "the shared solid reads {:.4} against {closed:.4} at {:.4}",
        hit.overlap,
        hit.resolution
    );
}
