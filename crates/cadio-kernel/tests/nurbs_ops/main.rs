//! The NURBS operator toolkit, held to the analytic geometry it has to agree with.
//!
//! Every test states the judge it enforces — the invariant a caller relies on — and is written so
//! that a plausible wrong implementation fails it: a finite-difference derivative drifts from the
//! analytic one, a knot insertion that shifts the curve misses the point-wise comparison, a
//! degree elevation that loses a knot fails `validate()`, an extrapolation that resamples the
//! whole patch moves the original domain, and a fit that guesses its span count refuses the
//! budget it was given.
#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

use cadio_kernel::nurbs::evaluate;
use cadio_kernel::nurbs_ops::{
    Continuity, CurveDerivatives2, SurfaceDerivatives2, SurfaceSide, concatenate_surfaces_u,
    concatenate_surfaces_v, elevate_curve_degree, elevate_surface_degree_u,
    elevate_surface_degree_v, evaluate_curve_d2, evaluate_surface_d2, extrapolate_surface,
    fill_n_sided_patch, fit_cubic_curve, fit_nurbs_surface, insert_curve_knot,
    insert_surface_knot_u, insert_surface_knot_v, split_curve, split_surface_u, split_surface_v,
};
use cadio_model::{NurbsCurve, NurbsSurface, Point3, Vector3};

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn vector(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::new(x, y, z)
}

// ---------------------------------------------------------------------------------------------
// Analytic fixtures
// ---------------------------------------------------------------------------------------------

/// A rational quadratic quarter circle of radius `r` in the xy plane, from (r, 0) to (0, r).
fn quarter_circle(r: f64) -> NurbsCurve {
    NurbsCurve::new(
        2,
        vec![point(r, 0.0, 0.0), point(r, r, 0.0), point(0.0, r, 0.0)],
        vec![1.0, FRAC_1_SQRT_2, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a quarter circle")
}

/// A rational quadratic quarter circle over a shifted, non-unit knot domain: `[2, 9]`.
fn shifted_quarter_circle(r: f64) -> NurbsCurve {
    NurbsCurve::new(
        2,
        vec![point(r, 0.0, 0.0), point(r, r, 0.0), point(0.0, r, 0.0)],
        vec![1.0, FRAC_1_SQRT_2, 1.0],
        vec![2.0, 2.0, 2.0, 9.0, 9.0, 9.0],
    )
    .expect("a quarter circle on a non-unit domain")
}

/// A polynomial quadratic curve over `[2, 9]` with one interior knot, so insertion and elevation
/// have a span structure to preserve rather than one Bézier segment.
fn polynomial_curve() -> NurbsCurve {
    NurbsCurve::new(
        2,
        vec![
            point(0.0, 0.0, 0.0),
            point(1.0, 2.0, 0.5),
            point(2.0, -1.0, 1.0),
            point(3.5, 1.5, 0.0),
        ],
        vec![1.0; 4],
        vec![2.0, 2.0, 2.0, 5.0, 9.0, 9.0, 9.0],
    )
    .expect("a quadratic curve")
}

/// A quadratic curve with an interior knot exactly at one half, so a knot one ulp below it is a
/// different knot to the span lookup while a tolerant comparison would call it the same one.
fn curve_with_half_knot() -> NurbsCurve {
    NurbsCurve::new(
        2,
        vec![
            point(0.0, 0.0, 0.0),
            point(1.0, 1.0, 0.0),
            point(2.0, 0.0, 1.0),
            point(3.0, 1.0, 1.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
    )
    .expect("a curve with an interior knot at one half")
}

/// A rational cylinder patch: quadratic (rational) around the arc, linear along the axis.
fn cylinder(radius: f64, height: f64) -> NurbsSurface {
    let half = FRAC_1_SQRT_2;
    NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(radius, 0.0, 0.0), point(radius, 0.0, height)],
            vec![point(radius, radius, 0.0), point(radius, radius, height)],
            vec![point(0.0, radius, 0.0), point(0.0, radius, height)],
        ],
        vec![vec![1.0, 1.0], vec![half, half], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a cylinder patch")
}

/// A rational biquadratic quarter sphere patch of radius `r`: pole to equator in v, a quarter turn
/// in u. Every point of it is at distance `r` from the origin.
fn sphere_patch(r: f64) -> NurbsSurface {
    let half = FRAC_1_SQRT_2;
    let net = [
        [point(0.0, 0.0, r), point(r, 0.0, r), point(r, 0.0, 0.0)],
        [point(0.0, 0.0, r), point(r, r, r), point(r, r, 0.0)],
        [point(0.0, 0.0, r), point(0.0, r, r), point(0.0, r, 0.0)],
    ];
    let row = [1.0, half, 1.0];
    let weights: Vec<Vec<f64>> = row
        .iter()
        .map(|w| row.iter().map(|v| w * v).collect())
        .collect();
    NurbsSurface::new(
        2,
        2,
        net.iter().map(|row| row.to_vec()).collect(),
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a sphere patch")
}

/// A rational half sphere: two quarter arcs in u (one interior knot), pole to equator in v.
fn hemisphere(r: f64) -> NurbsSurface {
    let half = FRAC_1_SQRT_2;
    // Control radii and heights of the meridian, pole -> corner -> equator.
    let radial = [0.0, r, r];
    let heights = [r, r, 0.0];
    let dirs = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0)];
    let row_weights = [1.0, half, 1.0, half, 1.0];
    let mut net = Vec::new();
    let mut weights = Vec::new();
    for (index, (dx, dy)) in dirs.iter().enumerate() {
        let mut points = Vec::new();
        let mut row = Vec::new();
        for column in 0..3 {
            points.push(point(
                radial[column] * dx,
                radial[column] * dy,
                heights[column],
            ));
            row.push(row_weights[index] * row_weights[column]);
        }
        net.push(points);
        weights.push(row);
    }
    NurbsSurface::new(
        2,
        2,
        net,
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a hemisphere patch")
}

/// A polynomial patch: quadratic over `[0, 2]` with one interior u knot, linear over `[1, 5]`.
fn polynomial_patch() -> NurbsSurface {
    let mut net = Vec::new();
    for i in 0..4 {
        let mut row = Vec::new();
        for j in 0..2 {
            let x = 1.5 * i as f64;
            let y = 1.0 + 4.0 * j as f64;
            row.push(point(x, y, 0.3 * x * x + 0.05 * x * y));
        }
        net.push(row);
    }
    NurbsSurface::new(
        2,
        1,
        net,
        vec![vec![1.0; 2]; 4],
        vec![0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0],
        vec![1.0, 1.0, 5.0, 5.0],
    )
    .expect("a polynomial patch")
}

/// A bilinear plane patch: one span in each direction, over a non-unit domain.
fn plane_patch() -> NurbsSurface {
    NurbsSurface::new(
        1,
        1,
        vec![
            vec![point(2.0, -1.0, 3.0), point(2.0, 3.0, 3.0)],
            vec![point(6.0, -1.0, 4.0), point(6.0, 3.0, 4.0)],
        ],
        vec![vec![1.0; 2]; 2],
        vec![2.0, 2.0, 6.0, 6.0],
        vec![-1.0, -1.0, 3.0, 3.0],
    )
    .expect("a plane patch")
}

// ---------------------------------------------------------------------------------------------
// Difference quotients, the reference a wrong derivative fails against
// ---------------------------------------------------------------------------------------------

/// A five-point first difference: fourth order, so the reference is far more accurate than the
/// 1e-6 the comparison asks for.
fn difference_first(at: impl Fn(f64) -> Point3, t: f64) -> Vector3 {
    let h = 1e-4;
    (Vector3::from(at(t + 2.0 * h)) * -1.0
        + Vector3::from(at(t + h)) * 8.0
        + Vector3::from(at(t - h)) * -8.0
        + Vector3::from(at(t - 2.0 * h)))
        * (1.0 / (12.0 * h))
}

/// A five-point second difference.
fn difference_second(at: impl Fn(f64) -> Point3, t: f64) -> Vector3 {
    let h = 1e-4;
    (Vector3::from(at(t + 2.0 * h)) * -1.0
        + Vector3::from(at(t + h)) * 16.0
        + Vector3::from(at(t)) * -30.0
        + Vector3::from(at(t - h)) * 16.0
        + Vector3::from(at(t - 2.0 * h)) * -1.0)
        * (1.0 / (12.0 * h * h))
}

fn assert_close(what: &str, computed: Vector3, reference: Vector3, tolerance: f64) {
    let gap = (computed - reference).length();
    assert!(
        gap <= tolerance,
        "{what}: {computed:?} and {reference:?} differ by {gap:e}"
    );
}

fn assert_scalar(what: &str, computed: f64, reference: f64, tolerance: f64) {
    let gap = (computed - reference).abs();
    assert!(
        gap <= tolerance,
        "{what}: {computed} and {reference} differ by {gap:e}"
    );
}

mod derivatives_and_knots;
mod fit_extrapolate_patches;
