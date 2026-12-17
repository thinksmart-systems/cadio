//! What a box with its four top edges rounded actually removes, measured from the solid's own
//! boundary rather than from a formula someone wrote down.
//!
//! The divergence theorem says the volume is `(1/3) ∫ x·n dA` over the boundary, and for a flat
//! triangle that integral is exact. The curved faces are meshed, so the answer converges from
//! below as `1/N²`; the test prints three refinements and extrapolates, which is enough to tell
//! two candidate closed forms apart.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::Vector3;

/// What the four top edges remove, computed from the boundary's own integrals — no mesh.
///
/// Every face of the rounded box has a closed-form term in `(1/3) ∫ x·n dA`:
/// - a plane: `(x·n) * area / 3`, with `x·n` constant;
/// - a quarter cylinder about an axis through `c`: `(c·∫n dA + r * area) / 3`, with
///   `∫n dA` the radial normal integrated over a quarter turn;
/// - a spherical octant: `(c·∫u dA + r * area) / 3`, from `cadio_kernel::sphere`.
///
/// Two candidate closed forms for the same box were in the conversation; this decides between
/// them by computing the boundary rather than by remembering one.
fn rounded_box_volume(width: f64, depth: f64, height: f64, radius: f64) -> f64 {
    use cadio_kernel::sphere::{patch_area, patch_normal_integral};
    use cadio_model::Point3;

    let (w, d, h, r) = (width, depth, height, radius);
    let wall_height = h - r;
    let half_turn = std::f64::consts::FRAC_PI_2;
    let mut volume = 0.0;

    // The bottom passes through the origin with a normal along -z, so `x·n` is zero there; two of
    // the four walls pass through the origin with a normal along a negative axis, likewise zero.
    volume += w * d * wall_height / 3.0; // the wall at x = w, normal +x
    volume += w * d * wall_height / 3.0; // the wall at y = d, normal +y
    volume += (w - 2.0 * r) * (d - 2.0 * r) * h / 3.0; // the inset top

    // A blend along an edge of length `length`: `∫n dA` is the radial normal over a quarter turn,
    // so its components are the two directions the blend faces, each `length * r`.
    let blend = |length: f64, along: f64| -> f64 {
        let area = length * r * half_turn;
        (along * length * r + r * area) / 3.0
    };
    let across_x = w - 2.0 * r;
    let across_y = d - 2.0 * r;
    // The two blends on the walls x = 0 and x = w: their axes are at x = r and x = w - r.
    volume += blend(across_y, r); // at x = r, facing -x: c·∫n picks up -r from the c term
    volume += blend(across_y, w - r);
    volume += blend(across_x, r);
    volume += blend(across_x, d - r);

    // Four spherical octants, each facing one corner's outward directions.
    for (sign_x, sign_y, corner_x, corner_y) in [
        (-1.0, -1.0, r, r),
        (1.0, -1.0, w - r, r),
        (1.0, 1.0, w - r, d - r),
        (-1.0, 1.0, r, d - r),
    ] {
        let centre = Point3::new(corner_x, corner_y, wall_height);
        // The octant's corners: one step along each of its three faces.
        let corners = [
            Point3::new(centre.x + sign_x * r, centre.y, centre.z),
            Point3::new(centre.x, centre.y + sign_y * r, centre.z),
            Point3::new(centre.x, centre.y, centre.z + r),
        ];
        let area = patch_area(centre, r, &corners).expect("an octant");
        let integral = patch_normal_integral(centre, r, &corners).expect("an integral");
        volume += (Vector3::from(centre).dot(integral) + r * area) / 3.0;
    }
    volume
}

/// This boundary decomposition is **wrong**, and the test says by how much rather than skipping.
///
/// Its own arithmetic removes **317.758121** mm³ from the box — not the 62.15 the doc comment used to say,
/// which was the *sampled* boundary estimate in `four_edge_sampled.rs`, a different computation. All three
/// numbers in the conversation (48.436590, 49.994119, 62.153383) are closer to each other than this model is
/// to any of them, which is why it is kept as the record of a wrong answer rather than as a pending result.
/// The settled number is 48.436590, published in `fillet_four` and weighed by the body; this test holds this
/// model to being wrong, which a skipped test could not do.
#[test]
fn this_boundary_decomposition_is_wrong_and_stays_wrong() {
    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let volume = rounded_box_volume(w, d, h, r);
    let removed = w * d * h - volume;
    eprintln!("this boundary model removes {removed:.6}; the settled number is 48.436590");
    assert!(
        (removed - 317.758121).abs() < 1e-3,
        "the model's own answer: {removed}"
    );
    for candidate in [48.436590, 49.994119, 62.153383] {
        assert!(
            (removed - candidate).abs() > 10.0,
            "and it must not agree with {candidate}: {removed}"
        );
    }
}

/// The same boundary method, on a body whose volume the kernel already tests: one top edge of a
/// plate rounded, which `fillet_top` states as losing exactly `length * r² (1 - π/4)`.
///
/// This is what isolates the error in the four-edge case: the method is right when the faces are
/// right, so what is wrong there is *which faces the corner has*, not the arithmetic.
#[test]
fn the_boundary_method_reproduces_the_one_edge_fillet() {
    use std::f64::consts::PI;
    let (length, depth, height, r) = (20.0f64, 10.0, 10.0, 2.0);
    let wall_height = height - r;

    // Bottom and the two walls through the origin contribute nothing (x·n is zero there).
    let mut volume = 0.0;
    // The wall at x = length: a square of side `depth` with the quarter notch taken out.
    volume += length * (depth * depth - (r * r - PI * r * r / 4.0)) / 3.0;
    // The back wall at y = depth, and the top face, both cut back to `wall_height` / `depth - r`.
    volume += depth * (length * wall_height) / 3.0;
    volume += height * (length * (depth - r)) / 3.0;
    // The blend: a quarter turn about the axis at (x, depth - r, wall_height).
    let integral = length * r * (depth + height - 2.0 * r + PI * r / 2.0);
    volume += integral / 3.0;

    let closed_form = length * depth * height - length * r * r * (1.0 - PI / 4.0);
    println!("ONE EDGE boundary {volume:.9}, closed form {closed_form:.9}");
    assert!(
        (volume - closed_form).abs() < 1e-9,
        "the boundary method is right when the faces are: {volume} against {closed_form}"
    );
}
