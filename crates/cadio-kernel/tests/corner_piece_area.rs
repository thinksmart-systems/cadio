//! The area of one corner piece, by two instruments that share nothing: sampling the cylinder's
//! own `(θ, x)` coordinates against the solid's distance rules, and the body's own mass.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::fillet_four_body::body;
use cadio_kernel::mass;

/// Is the point `(θ, x)` on the corner piece of the blend running along `x` at `y = r`? A point
/// of that cylinder is in the piece when it is inside the *other* blend as well.
fn member(theta: f64, x: f64, r: f64, wall: f64) -> bool {
    if !(0.0..=r).contains(&x) {
        return false;
    }
    let point = cadio_model::Point3::new(x, r - r * theta.cos(), wall + r * theta.sin());
    let offset = point - cadio_model::Point3::new(r, 0.0, wall);
    let axis = cadio_model::Vector3::new(0.0, 1.0, 0.0);
    let radial = offset - axis * offset.dot(axis);
    radial.length() <= r
}

fn area_by_membership(r: f64, wall: f64, steps: usize) -> f64 {
    let theta_max = std::f64::consts::FRAC_PI_2;
    let mut inside = 0u64;
    for row in 0..steps {
        let theta = (row as f64 + 0.5) * theta_max / steps as f64;
        for column in 0..steps {
            let x = (column as f64 + 0.5) * r / steps as f64;
            if member(theta, x, r, wall) {
                inside += 1;
            }
        }
    }
    // `dA = r dθ dx`, over the quarter turn by `r` box.
    r * inside as f64 * (theta_max * r) / (steps as f64).powi(2)
}

#[test]
fn the_sampling_converges_on_the_radius_squared() {
    // The area a trimmed corner piece carries is computed over a sampled loop; this is the
    // convergence that says how far the sample is from the number, in the same way the seam's
    // chord sum is stated: halving the step quarters the error.
    let (r, wall) = (2.0f64, 8.0);
    let mut previous = f64::MAX;
    for steps in [150usize, 300, 600, 1200, 2400] {
        let error = (area_by_membership(r, wall, steps) - r * r).abs();
        println!("CONVERGENCE {steps} steps: error {error:.6}");
        assert!(
            error <= previous + 1e-9,
            "the error does not grow: {error} after {previous}"
        );
        previous = error;
    }
    assert!(
        previous < 1e-3,
        "and it is small at the finest step: {previous}"
    );
}

#[test]
fn a_corner_piece_is_the_radius_squared() {
    // `r²`, and the road here was not straight: the claim was published as `r²` (`e82804a`),
    // "corrected" to `r²(π/2 - 1)` (`2915e4c`), and is `r²` again — now measured by sampling the
    // cylinder against the solid's own distance rules, which involves no boundary, no polygon
    // and no branch, and agrees with the body's mass for the pieces whose seams are right.
    for (r, wall) in [(1.0f64, 3.0), (2.0, 8.0), (3.0, 12.0)] {
        let sampled = area_by_membership(r, wall, 1200);
        let closed = r * r;
        println!("PIECE r {r}: membership {sampled:.6}, r² {closed:.6}");
        assert!(
            (sampled - closed).abs() / closed < 2e-3,
            "the piece is r²: {sampled} against {closed}"
        );
    }
}

#[test]
fn all_eight_corner_pieces_have_their_analytic_area() {
    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let body = body(w, d, h, r).expect("a body");
    for index in 10..18 {
        let mut one = body.clone();
        one.shells[0].faces = vec![body.shells[0].faces[index].clone()];
        let area = mass::area(&one);
        assert!((area - r * r).abs() < 1e-6, "corner face {index}: {area}");
    }
}

#[test]
fn the_mass_path_converges_on_the_corner_piece() {
    // Not the test-only sampler: the walk `mass` actually takes for a trimmed cylinder face, at
    // 12 to 192 steps, against `r²`. The error quarters on each doubling — 5.7e-3, 1.4e-3,
    // 3.6e-4, 8.9e-5, 2.2e-5 — which is the convergence S3.9 asks to be stated.
    use cadio_kernel::mass::patch_area_with_steps;
    let body = cadio_kernel::fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a body");
    let mut previous = f64::MAX;
    for steps in [12usize, 24, 48, 96, 192] {
        let area = patch_area_with_steps(&body, 10, steps).expect("a corner piece");
        let error = (area - 4.0).abs();
        println!("MASS CONVERGENCE {steps} steps: area {area:.6}, error {error:.6}");
        assert!(error <= previous + 1e-9, "the error does not grow: {error}");
        previous = error;
    }
    assert!(
        previous < 5e-5,
        "and it is small at the finest step: {previous}"
    );
}

#[test]
fn separate_periodic_rims_have_no_connecting_edge() {
    use cadio_kernel::{Limit, extrude};
    use cadio_model::{CurveDef, Profile, Tolerance};
    let half = Limit::offset(3.);
    let mut cylinder = extrude(&Profile::circle(2.), half, half, Tolerance::default())
        .unwrap()
        .translated([7., -5., 37.]);
    // Express the same wall as two full turns without a shared seam.
    let wall = &cylinder.shells[0].faces[0];
    let ring = &wall.loops[0];
    let rims: Vec<_> = ring
        .coedges
        .iter()
        .filter(|c| {
            let edge = cylinder.edge(c.edge).unwrap();
            matches!(cylinder.curve(edge.curve), Some(CurveDef::Circle { .. }))
        })
        .map(|c| cadio_model::Loop {
            coedges: vec![c.clone()],
            ..ring.clone()
        })
        .collect();
    assert_eq!(rims.len(), 2);
    cylinder.shells[0].faces[0].loops = rims;
    let area = mass::patch_area_with_steps(&cylinder, 0, 32).unwrap();
    assert!((area - 24. * std::f64::consts::PI).abs() < 1e-9, "{area}");
}

#[test]
fn the_cylindrical_rim_is_independent_of_knot_spacing_and_weight_ratios() {
    check_rim(1e-5, 1.);
    check_rim(0.25, 100.);
}

fn check_rim(step: f64, ratio: f64) {
    use cadio_kernel::{Limit, extrude};
    use cadio_model::{CurveDef, NurbsCurve, Profile, Tolerance};
    use std::f64::consts::{FRAC_1_SQRT_2, PI};
    let half = Limit::offset(3.);
    let mut cylinder = extrude(&Profile::circle(2.), half, half, Tolerance::default())
        .expect("extrude cylinder")
        .translated([7., -5., 37.]);
    cylinder.sweep = None;
    // The first three quadrants can fit before one uniform sample.
    // Alternatively, concentrate the turn at alternating span ends by
    // multiplying each quadratic weight by a geometric progression.
    let top = cylinder
        .curves
        .iter_mut()
        .find(|c| matches!(c,CurveDef::Circle{centre,..} if centre.z>37.))
        .expect("top rim");
    let CurveDef::Circle { centre, .. } = *top else {
        unreachable!()
    };
    let x = top.point_at(0.) - centre;
    let y = top.point_at(0.25) - centre;
    let control = [
        x,
        x + y,
        y,
        y - x,
        x * -1.,
        (x + y) * -1.,
        y * -1.,
        x - y,
        x,
    ]
    .map(|v| centre + v);
    let w = FRAC_1_SQRT_2 * ratio;
    let r = ratio * ratio;
    *top = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            control.to_vec(),
            vec![1., w, r, w, 1., w, r, w, 1.],
            vec![
                0.,
                0.,
                0.,
                step,
                step,
                2. * step,
                2. * step,
                3. * step,
                3. * step,
                1.,
                1.,
                1.,
            ],
        )
        .expect("rational circle"),
    );
    for coedge in cylinder
        .shells
        .iter_mut()
        .flat_map(|s| &mut s.faces)
        .flat_map(|f| &mut f.loops)
        .flat_map(|r| &mut r.coedges)
    {
        coedge.pcurve = None;
    }
    let area = mass::try_area(&cylinder).expect("cylinder area");
    let volume = mass::try_volume(&cylinder).expect("cylinder volume");
    assert!((area - 32. * PI).abs() < 1e-8, "area {area}");
    assert!((volume - 24. * PI).abs() < 1e-8, "volume {volume}");
}
