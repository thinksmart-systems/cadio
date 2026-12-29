//! The NURBS operator toolkit: exact derivatives and curvatures, knot insertion and splitting,
//! degree elevation, tolerance-bounded cubic fitting, and surface extrapolation.
//!
//! A rational spline is a polynomial in homogeneous coordinates `(w·x, w·y, w·z, w)`, so every
//! derivative here is an exact polynomial derivative followed by the quotient rule and one
//! division. A difference quotient would give a curvature only as good as its step — and the
//! analytic surfaces are held to 1e-12.
//!
//! The three operations that rebuild a control net each pick the representation the geometry
//! forces: elevation and fitting recover the net of the space the elevated or joined spline
//! provably lies in; extrapolation continues the boundary span's own polynomial, which needs no
//! solve at all.

use cadio_model::nurbs::{NurbsCurve, NurbsSurface};
use cadio_model::{Point3, Vector3};

use crate::error::KernelError;

mod basis;
mod canonic;
mod curve_ops;
mod surface_ops;

use basis::*;
pub use canonic::surface_to_canonic;
pub use curve_ops::{
    clamp_nurbs_curve, concatenate_nurbs_curves, insert_knot_curve_2d, offset_curve_3d,
    project_point_on_nurbs_curve, project_point_on_nurbs_curve_2d, reparameterize_nurbs_curve,
    reverse_nurbs_curve, reverse_nurbs_curve_2d, split_curve_2d, trim_nurbs_curve,
    trim_nurbs_curve_2d,
};
pub use surface_ops::{
    concatenate_surfaces_u, concatenate_surfaces_v, extrapolate_surface, fill_n_sided_patch,
    fit_nurbs_surface,
};

/// A point in homogeneous coordinates: `(w·x, w·y, w·z, w)`.
type Homogeneous = [f64; 4];

/// The point, first and second derivatives, curvature and unit tangent of a rational curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveDerivatives2 {
    pub point: Point3,
    pub d1: Vector3,
    pub d2: Vector3,
    pub curvature: f64,
    pub tangent: Vector3,
}

/// The point, the two first and three second partials, and the curvatures of a rational surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceDerivatives2 {
    pub point: Point3,
    pub du: Vector3,
    pub dv: Vector3,
    pub duu: Vector3,
    pub duv: Vector3,
    pub dvv: Vector3,
    pub normal: Vector3,
    pub gaussian_curvature: f64,
    pub mean_curvature: f64,
    pub principal_curvatures: [f64; 2],
}

/// One side of a surface's parameter rectangle: the side an extrapolation extends from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceSide {
    LowU,
    HighU,
    LowV,
    HighV,
}

/// Continuity order at a multi-patch surface join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Continuity {
    /// Tangent-plane continuity (`k = 1`, interior knot multiplicity `p_max - 1`).
    G1,
    /// Curvature continuity (`k = 2`, interior knot multiplicity `p_max - 2`).
    G2,
}

/// Why an operator refused the request.
fn refused(what: &'static str) -> KernelError {
    KernelError::Degenerate { what }
}

fn checked_curve(curve: &NurbsCurve) -> Result<(), KernelError> {
    curve
        .validate()
        .map_err(|_| refused("a curve that is not a well-formed rational B-spline curve"))
}

fn checked_surface(surface: &NurbsSurface) -> Result<(), KernelError> {
    surface
        .validate()
        .map_err(|_| refused("a surface that is not a well-formed rational B-spline surface"))
}

// ---------------------------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------------------------

/// The point at `t`, its first two derivatives, and the curvature and unit tangent there.
///
/// `t` outside the curve's domain is clamped to the curve's end, as the model's own evaluator
/// does: asking past the stated interval asks for its end, not for a continuation.
pub fn evaluate_curve_d2(curve: &NurbsCurve, t: f64) -> CurveDerivatives2 {
    // A spline the model would refuse has no point to report: indexing into a net that is not
    // there would panic, and a caller holding a half-read spline needs an answer, not a crash.
    if curve.validate().is_err() {
        return CurveDerivatives2 {
            point: Point3::default(),
            d1: Vector3::ZERO,
            d2: Vector3::ZERO,
            curvature: 0.0,
            tangent: Vector3::ZERO,
        };
    }
    let [low, high] = curve.domain();
    let t = t.clamp(low, high);
    let control = curve_homogeneous(curve);
    let [value, first, second] = curve_homogeneous_derivatives(curve, &control, t);

    let weight = value[3];
    let point = Point3::new(value[0] / weight, value[1] / weight, value[2] / weight);
    let radius = Vector3::from(point);
    let d1 = (xyz(first) - radius * first[3]) * (1.0 / weight);
    let d2 = (xyz(second) - d1 * (2.0 * first[3]) - radius * second[3]) * (1.0 / weight);

    let speed = d1.length();
    let curvature = if speed > f64::MIN_POSITIVE {
        d1.cross(d2).length() / (speed * speed * speed)
    } else {
        0.0
    };
    CurveDerivatives2 {
        point,
        d1,
        d2,
        curvature,
        tangent: d1.normalized().unwrap_or(Vector3::ZERO),
    }
}

/// The point at `(u, v)`, its partials to second order, and the Gaussian, mean and principal
/// curvatures there.
pub fn evaluate_surface_d2(surface: &NurbsSurface, u: f64, v: f64) -> SurfaceDerivatives2 {
    if surface.validate().is_err() {
        return SurfaceDerivatives2 {
            point: Point3::default(),
            du: Vector3::ZERO,
            dv: Vector3::ZERO,
            duu: Vector3::ZERO,
            duv: Vector3::ZERO,
            dvv: Vector3::ZERO,
            normal: Vector3::ZERO,
            gaussian_curvature: 0.0,
            mean_curvature: 0.0,
            principal_curvatures: [0.0, 0.0],
        };
    }
    let ([u_low, u_high], [v_low, v_high]) = surface.domain();
    let u = u.clamp(u_low, u_high);
    let v = v.clamp(v_low, v_high);
    let (degree_u, degree_v) = (surface.degree_u, surface.degree_v);
    let control = surface_homogeneous(surface);
    let (rows, columns) = (control.len(), control[0].len());

    let (knots_u1, along_u) = differentiate_u(&surface.knots_u, degree_u, &control);
    let (knots_v1, along_v) = differentiate_v(&surface.knots_v, degree_v, &control);
    let (knots_u2, along_uu) = if degree_u >= 2 {
        differentiate_u(&knots_u1, degree_u - 1, &along_u)
    } else {
        (knots_u1.clone(), zeros(along_u.len(), columns))
    };
    let (knots_v2, along_vv) = if degree_v >= 2 {
        differentiate_v(&knots_v1, degree_v - 1, &along_v)
    } else {
        (knots_v1.clone(), zeros(rows, columns - 1))
    };
    // The mixed partial takes the u derivative first, so the v direction only has to be
    // differentiable once: `A_uv` exists for any positive v degree.
    let along_uv = differentiate_v(&surface.knots_v, degree_v, &along_u).1;

    let value = TensorNet::new(
        &surface.knots_u,
        degree_u,
        &surface.knots_v,
        degree_v,
        &control,
    )
    .eval(u, v);
    let first_u = TensorNet::new(
        &knots_u1,
        degree_u - 1,
        &surface.knots_v,
        degree_v,
        &along_u,
    )
    .eval(u, v);
    let first_v = TensorNet::new(
        &surface.knots_u,
        degree_u,
        &knots_v1,
        degree_v - 1,
        &along_v,
    )
    .eval(u, v);
    let second_uu = TensorNet::new(
        &knots_u2,
        degree_u.saturating_sub(2),
        &surface.knots_v,
        degree_v,
        &along_uu,
    )
    .eval(u, v);
    let second_vv = TensorNet::new(
        &surface.knots_u,
        degree_u,
        &knots_v2,
        degree_v.saturating_sub(2),
        &along_vv,
    )
    .eval(u, v);
    let second_uv =
        TensorNet::new(&knots_u1, degree_u - 1, &knots_v1, degree_v - 1, &along_uv).eval(u, v);

    let weight = value[3];
    let point = Point3::new(value[0] / weight, value[1] / weight, value[2] / weight);
    let radius = Vector3::from(point);
    let du = (xyz(first_u) - radius * first_u[3]) * (1.0 / weight);
    let dv = (xyz(first_v) - radius * first_v[3]) * (1.0 / weight);
    let duu = (xyz(second_uu) - du * (2.0 * first_u[3]) - radius * second_uu[3]) * (1.0 / weight);
    let dvv = (xyz(second_vv) - dv * (2.0 * first_v[3]) - radius * second_vv[3]) * (1.0 / weight);
    let duv = (xyz(second_uv) - dv * first_u[3] - du * first_v[3] - radius * second_uv[3])
        * (1.0 / weight);

    let normal = du.cross(dv).normalized().unwrap_or(Vector3::ZERO);
    let (gaussian_curvature, mean_curvature, principal_curvatures) =
        curvatures(du, dv, duu, duv, dvv, normal);
    SurfaceDerivatives2 {
        point,
        du,
        dv,
        duu,
        duv,
        dvv,
        normal,
        gaussian_curvature,
        mean_curvature,
        principal_curvatures,
    }
}

/// The two fundamental forms, and the curvatures they give.
///
/// A degenerate frame — a pole, where one partial vanishes — has no normal to measure against and
/// no area element to divide by. It reports zero curvatures rather than an infinity that every
/// caller would have to test for.
fn curvatures(
    du: Vector3,
    dv: Vector3,
    duu: Vector3,
    duv: Vector3,
    dvv: Vector3,
    normal: Vector3,
) -> (f64, f64, [f64; 2]) {
    let e = du.dot(du);
    let f = du.dot(dv);
    let g = dv.dot(dv);
    let l = duu.dot(normal);
    let m = duv.dot(normal);
    let n2 = dvv.dot(normal);
    let area = e * g - f * f;
    if normal == Vector3::ZERO || area.abs() <= f64::MIN_POSITIVE {
        return (0.0, 0.0, [0.0, 0.0]);
    }
    let trace = e * n2 + g * l - 2.0 * f * m;
    let gaussian = (l * n2 - m * m) / area;
    let mean = trace / (2.0 * area);
    // `(mean² − gaussian)` is a difference of two equal numbers on a sphere, which would leave
    // only the square root's rounding — 1e-8 — in the principal curvatures. The discriminant
    // `trace² − 4·area·(LN − M²)` factored as a sum of squares states the same value without that
    // cancellation: it is exactly zero when the two forms are proportional.
    let discriminant = (e * n2 - g * l).powi(2) + 4.0 * (e * m - f * l) * (g * m - f * n2);
    let spread = discriminant.max(0.0).sqrt() / (2.0 * area);
    (gaussian, mean, [mean - spread, mean + spread])
}

// ---------------------------------------------------------------------------------------------
// Knot insertion and splitting
// ---------------------------------------------------------------------------------------------

/// Insert `u` into the curve `times` times, exactly: the curve is unchanged and the net gains
/// `times` control points.
pub fn insert_curve_knot(
    curve: &NurbsCurve,
    u: f64,
    times: usize,
) -> Result<NurbsCurve, KernelError> {
    checked_curve(curve)?;
    let [low, high] = curve.domain();
    if !strictly_inside(u, low, high) {
        return Err(refused(
            "a knot that is not strictly inside the curve's domain",
        ));
    }
    if multiplicity(&curve.knots, u) + times > curve.degree {
        return Err(refused(
            "a knot insertion that would exceed the curve's degree at that knot",
        ));
    }
    let control = curve_homogeneous(curve);
    let (knots, net) = insert_knot_homogeneous(&curve.knots, curve.degree, &control, u, times);
    curve_from_homogeneous(curve.degree, knots, net)
}

/// Split the curve at `u` into two clamped curves whose domains meet at `u`.
pub fn split_curve(curve: &NurbsCurve, u: f64) -> Result<(NurbsCurve, NurbsCurve), KernelError> {
    checked_curve(curve)?;
    let [low, high] = curve.domain();
    if !strictly_inside(u, low, high) {
        return Err(refused(
            "a split parameter that is not strictly inside the curve's domain",
        ));
    }
    let degree = curve.degree;
    let control = curve_homogeneous(curve);
    let times = degree.saturating_sub(multiplicity(&curve.knots, u));
    let (knots, net) = insert_knot_homogeneous(&curve.knots, degree, &control, u, times);
    let span = find_span(&knots, degree, net.len(), u);
    let (left_knots, right_knots) = split_knots(&knots, degree, span, u);
    let left = curve_from_homogeneous(degree, left_knots, net[..=(span - degree)].to_vec())?;
    let right = curve_from_homogeneous(degree, right_knots, net[(span - degree)..].to_vec())?;
    Ok((left, right))
}

/// Insert `u` into the surface along u, exactly.
pub fn insert_surface_knot_u(
    surface: &NurbsSurface,
    u: f64,
    times: usize,
) -> Result<NurbsSurface, KernelError> {
    checked_surface(surface)?;
    let ([low, high], _) = surface.domain();
    if !strictly_inside(u, low, high) {
        return Err(refused(
            "a knot that is not strictly inside the surface's u domain",
        ));
    }
    if multiplicity(&surface.knots_u, u) + times > surface.degree_u {
        return Err(refused(
            "a knot insertion that would exceed the surface's u degree at that knot",
        ));
    }
    let control = surface_homogeneous(surface);
    let (knots, net) = insert_net_rows(&surface.knots_u, surface.degree_u, &control, u, times);
    surface_from_homogeneous(
        surface.degree_u,
        surface.degree_v,
        knots,
        surface.knots_v.clone(),
        net,
    )
}

/// Insert `v` into the surface along v, exactly.
pub fn insert_surface_knot_v(
    surface: &NurbsSurface,
    v: f64,
    times: usize,
) -> Result<NurbsSurface, KernelError> {
    checked_surface(surface)?;
    let (_, [low, high]) = surface.domain();
    if !strictly_inside(v, low, high) {
        return Err(refused(
            "a knot that is not strictly inside the surface's v domain",
        ));
    }
    if multiplicity(&surface.knots_v, v) + times > surface.degree_v {
        return Err(refused(
            "a knot insertion that would exceed the surface's v degree at that knot",
        ));
    }
    let control = surface_homogeneous(surface);
    let (knots, net) = insert_net_columns(&surface.knots_v, surface.degree_v, &control, v, times);
    surface_from_homogeneous(
        surface.degree_u,
        surface.degree_v,
        surface.knots_u.clone(),
        knots,
        net,
    )
}

/// Split the surface at `u` into two clamped surfaces whose u domains meet at `u`.
pub fn split_surface_u(
    surface: &NurbsSurface,
    u: f64,
) -> Result<(NurbsSurface, NurbsSurface), KernelError> {
    checked_surface(surface)?;
    let ([low, high], _) = surface.domain();
    if !strictly_inside(u, low, high) {
        return Err(refused(
            "a split parameter that is not strictly inside the surface's u domain",
        ));
    }
    let degree = surface.degree_u;
    let control = surface_homogeneous(surface);
    let times = degree.saturating_sub(multiplicity(&surface.knots_u, u));
    let (knots, net) = insert_net_rows(&surface.knots_u, degree, &control, u, times);
    let span = find_span(&knots, degree, net.len(), u);
    let (left_knots, right_knots) = split_knots(&knots, degree, span, u);
    let left = surface_from_homogeneous(
        degree,
        surface.degree_v,
        left_knots,
        surface.knots_v.clone(),
        net[..(span - degree + 1)].to_vec(),
    )?;
    let right = surface_from_homogeneous(
        degree,
        surface.degree_v,
        right_knots,
        surface.knots_v.clone(),
        net[(span - degree)..].to_vec(),
    )?;
    Ok((left, right))
}

/// Split the surface at `v` into two clamped surfaces whose v domains meet at `v`.
pub fn split_surface_v(
    surface: &NurbsSurface,
    v: f64,
) -> Result<(NurbsSurface, NurbsSurface), KernelError> {
    checked_surface(surface)?;
    let (_, [low, high]) = surface.domain();
    if !strictly_inside(v, low, high) {
        return Err(refused(
            "a split parameter that is not strictly inside the surface's v domain",
        ));
    }
    let degree = surface.degree_v;
    let control = surface_homogeneous(surface);
    let times = degree.saturating_sub(multiplicity(&surface.knots_v, v));
    let (knots, net) = insert_net_columns(&surface.knots_v, degree, &control, v, times);
    let span = find_span(&knots, degree, net[0].len(), v);
    let (left_knots, right_knots) = split_knots(&knots, degree, span, v);
    let left: Vec<Vec<Homogeneous>> = net
        .iter()
        .map(|row| row[..(span - degree + 1)].to_vec())
        .collect();
    let right: Vec<Vec<Homogeneous>> = net
        .iter()
        .map(|row| row[(span - degree)..].to_vec())
        .collect();
    let left = surface_from_homogeneous(
        surface.degree_u,
        degree,
        surface.knots_u.clone(),
        left_knots,
        left,
    )?;
    let right = surface_from_homogeneous(
        surface.degree_u,
        degree,
        surface.knots_u.clone(),
        right_knots,
        right,
    )?;
    Ok((left, right))
}

/// The two clamped knot vectors a split leaves, one sharing its end knot with the other.
fn split_knots(knots: &[f64], degree: usize, span: usize, value: f64) -> (Vec<f64>, Vec<f64>) {
    let mut left = knots[..=span].to_vec();
    left.push(value);
    let mut right = vec![value; degree + 1];
    right.extend_from_slice(&knots[span + 1..]);
    (left, right)
}

/// Insert `value` into one control polygon, `times` times: Boehm's algorithm, in homogeneous
/// coordinates so a rational spline is inserted as exactly as a polynomial one.
fn insert_knot_homogeneous(
    knots: &[f64],
    degree: usize,
    control: &[Homogeneous],
    value: f64,
    times: usize,
) -> (Vec<f64>, Vec<Homogeneous>) {
    let mut knots = knots.to_vec();
    let mut control = control.to_vec();
    for _ in 0..times {
        let last = control.len() - 1;
        let span = find_span(&knots, degree, control.len(), value);
        let existing = multiplicity(&knots, value);
        let mut next_knots = knots.clone();
        next_knots.insert(span + 1, value);
        let mut next = vec![[0.0; 4]; control.len() + 1];
        for (index, point) in next.iter_mut().enumerate().take(span - degree + 1) {
            *point = control[index];
        }
        let tail = span.saturating_sub(existing) + 1;
        next[tail..=(last + 1)].copy_from_slice(&control[(tail - 1)..=last]);
        for index in (span - degree + 1)..tail {
            let denominator = knots[index + degree] - knots[index];
            let alpha = if denominator > 0.0 {
                (value - knots[index]) / denominator
            } else {
                0.0
            };
            for axis in 0..4 {
                next[index][axis] =
                    alpha * control[index][axis] + (1.0 - alpha) * control[index - 1][axis];
            }
        }
        knots = next_knots;
        control = next;
    }
    (knots, control)
}

/// Insert `value` along the rows of a net, once per column.
fn insert_net_rows(
    knots: &[f64],
    degree: usize,
    control: &[Vec<Homogeneous>],
    value: f64,
    times: usize,
) -> (Vec<f64>, Vec<Vec<Homogeneous>>) {
    let columns = control[0].len();
    let mut result: Option<(Vec<f64>, Vec<Vec<Homogeneous>>)> = None;
    for column in 0..columns {
        let polygon: Vec<Homogeneous> = control.iter().map(|row| row[column]).collect();
        let (new_knots, inserted) = insert_knot_homogeneous(knots, degree, &polygon, value, times);
        match &mut result {
            None => {
                let mut net = vec![Vec::with_capacity(columns); inserted.len()];
                for (row, point) in net.iter_mut().zip(&inserted) {
                    row.push(*point);
                }
                result = Some((new_knots, net));
            }
            Some((_, net)) => {
                for (row, point) in net.iter_mut().zip(&inserted) {
                    row.push(*point);
                }
            }
        }
    }
    result.unwrap_or_else(|| (knots.to_vec(), control.to_vec()))
}

/// Insert `value` along the columns of a net, once per row.
fn insert_net_columns(
    knots: &[f64],
    degree: usize,
    control: &[Vec<Homogeneous>],
    value: f64,
    times: usize,
) -> (Vec<f64>, Vec<Vec<Homogeneous>>) {
    let mut knots_out = Vec::new();
    let mut net = Vec::with_capacity(control.len());
    for (index, polygon) in control.iter().enumerate() {
        let (new_knots, inserted) = insert_knot_homogeneous(knots, degree, polygon, value, times);
        if index == 0 {
            knots_out = new_knots;
        }
        net.push(inserted);
    }
    (knots_out, net)
}

// ---------------------------------------------------------------------------------------------
// Degree elevation
// ---------------------------------------------------------------------------------------------

/// Raise the curve's degree by `delta`, exactly: the curve is unchanged as a point set.
pub fn elevate_curve_degree(curve: &NurbsCurve, delta: usize) -> Result<NurbsCurve, KernelError> {
    checked_curve(curve)?;
    let control = curve_homogeneous(curve);
    let (knots, net) = elevate_homogeneous(&curve.knots, curve.degree, &control, delta)?;
    curve_from_homogeneous(curve.degree + delta, knots, net)
}

/// Raise the surface's degree along u by `delta`, exactly.
pub fn elevate_surface_degree_u(
    surface: &NurbsSurface,
    delta: usize,
) -> Result<NurbsSurface, KernelError> {
    checked_surface(surface)?;
    let control = surface_homogeneous(surface);
    let columns = control[0].len();
    let mut knots = Vec::new();
    let mut net: Vec<Vec<Homogeneous>> = Vec::new();
    for column in 0..columns {
        let polygon: Vec<Homogeneous> = control.iter().map(|row| row[column]).collect();
        let (new_knots, elevated) =
            elevate_homogeneous(&surface.knots_u, surface.degree_u, &polygon, delta)?;
        if column == 0 {
            knots = new_knots;
            net = vec![Vec::with_capacity(columns); elevated.len()];
        }
        for (row, point) in net.iter_mut().zip(&elevated) {
            row.push(*point);
        }
    }
    surface_from_homogeneous(
        surface.degree_u + delta,
        surface.degree_v,
        knots,
        surface.knots_v.clone(),
        net,
    )
}

/// Raise the surface's degree along v by `delta`, exactly.
pub fn elevate_surface_degree_v(
    surface: &NurbsSurface,
    delta: usize,
) -> Result<NurbsSurface, KernelError> {
    checked_surface(surface)?;
    let control = surface_homogeneous(surface);
    let mut knots = Vec::new();
    let mut net = Vec::with_capacity(control.len());
    for (index, polygon) in control.iter().enumerate() {
        let (new_knots, elevated) =
            elevate_homogeneous(&surface.knots_v, surface.degree_v, polygon, delta)?;
        if index == 0 {
            knots = new_knots;
        }
        net.push(elevated);
    }
    surface_from_homogeneous(
        surface.degree_u,
        surface.degree_v + delta,
        surface.knots_u.clone(),
        knots,
        net,
    )
}

/// The elevated homogeneous spline.
///
/// The elevated curve is the unique spline of the elevated degree and elevated knot vector that
/// agrees with the original: its knot multiplicities each grow by `delta`, which keeps the
/// continuity the original had. Recovering that spline's net from exact samples at the space's
/// Greville abscissae is exact arithmetic, not approximation — the space contains the original
/// spline, so the solve returns the very control points that reproduce it. The classical
/// alternative decomposes into Bézier segments, elevates those and removes the knots again; this
/// is the same statement with the removal solved instead of iterated.
fn elevate_homogeneous(
    knots: &[f64],
    degree: usize,
    control: &[Homogeneous],
    delta: usize,
) -> Result<(Vec<f64>, Vec<Homogeneous>), KernelError> {
    if delta == 0 {
        return Ok((knots.to_vec(), control.to_vec()));
    }
    let elevated_degree = degree + delta;
    let elevated = elevated_knots(knots, degree, delta);
    let count = elevated.len() - elevated_degree - 1;
    let samples = greville(&elevated, elevated_degree);
    let values: Vec<Homogeneous> = samples
        .iter()
        .map(|&t| de_boor(knots, degree, control, t))
        .collect();
    let matrix: Vec<Vec<f64>> = samples
        .iter()
        .map(|&t| basis_row(&elevated, elevated_degree, count, t))
        .collect();
    let net = solve(matrix, values, 4)
        .ok_or_else(|| refused("an elevation whose control net could not be recovered"))?;
    Ok((elevated, net))
}

/// The knot vector of the elevated spline: every end knot gains `delta` repeats to stay clamped,
/// every interior knot `delta` repeats to keep its continuity.
fn elevated_knots(knots: &[f64], degree: usize, delta: usize) -> Vec<f64> {
    let target = degree + delta;
    let mut out = Vec::with_capacity(knots.len() + delta * knots.len());
    let mut index = 0;
    while index < knots.len() {
        let mut end = index + 1;
        while end < knots.len() && knots[end] == knots[index] {
            end += 1;
        }
        let count = end - index;
        let at_end = index == 0 || end == knots.len();
        let repeats = if at_end { target + 1 } else { count + delta };
        out.extend(std::iter::repeat_n(knots[index], repeats));
        index = end;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Tolerance-bounded cubic fitting
// ---------------------------------------------------------------------------------------------

/// The share of the tolerance a span may use before it is split: the error is measured at eight
/// points, and the share leaves room for the maximum between them.
const FIT_SAFETY: f64 = 0.9;

/// The step of the derivative estimate the Hermite chain is built from.
const FIT_STEP: f64 = 1e-3;

/// Fit a cubic B-spline to `eval` over `[0, 1]` within `tolerance`, using at most `max_spans`
/// spans.
///
/// Each span is a cubic Hermite segment whose end tangents come from the *same* function of the
/// parameter on both sides of a knot, so a shared knot is `C^1` exactly; the segment chain then
/// becomes one `C^1` B-spline by recovering its net from exact samples. The worst span is bisected
/// until every span is within tolerance, so the span count follows the geometry instead of being
/// guessed. A tolerance the budget cannot reach is refused, never rounded down.
pub fn fit_cubic_curve(
    eval: impl Fn(f64) -> Point3,
    tolerance: f64,
    max_spans: usize,
) -> Result<NurbsCurve, KernelError> {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return Err(refused(
            "a fitting tolerance that is not a positive finite distance",
        ));
    }
    if max_spans == 0 {
        return Err(refused("a fitting budget of no spans"));
    }
    // Cache per-knot `(point, tangent)` and per-span `(segment, error)` so each bisection
    // evaluates only the single new midpoint knot and its two child spans — O(M) instead of O(M²).
    let sample_knot = |t: f64| (eval(t), derivative_estimate(&eval, t));
    let build_span = |low: f64,
                      high: f64,
                      (p0, d0): (Point3, Vector3),
                      (p1, d1): (Point3, Vector3)|
     -> ([Point3; 4], f64) {
        let width = high - low;
        let segment = [p0, p0 + d0 * (width / 3.0), p1 + d1 * (-width / 3.0), p1];
        let error = segment_error(&segment, low, high, &eval);
        (segment, error)
    };
    let mut bounds = vec![0.0, 1.0];
    let mut knots_data = vec![sample_knot(0.0), sample_knot(1.0)];
    let mut span_data = vec![build_span(0.0, 1.0, knots_data[0], knots_data[1])];
    loop {
        let mut worst = (0usize, 0.0_f64);
        for (index, &(_, error)) in span_data.iter().enumerate() {
            if !error.is_finite() {
                return Err(refused(
                    "a curve that is not finite over its parameter range",
                ));
            }
            if error > worst.1 {
                worst = (index, error);
            }
        }
        if worst.1 <= tolerance * FIT_SAFETY {
            break;
        }
        if bounds.len() > max_spans {
            return Err(refused(
                "a tolerance the cubic fit cannot reach within its span budget",
            ));
        }
        let idx = worst.0;
        let low = bounds[idx];
        let high = bounds[idx + 1];
        let middle = 0.5 * (low + high);
        if !(middle > low && middle < high) {
            return Err(refused("a span too narrow to split any further"));
        }
        let mid_data = sample_knot(middle);
        let left = build_span(low, middle, knots_data[idx], mid_data);
        let right = build_span(middle, high, mid_data, knots_data[idx + 1]);
        bounds.insert(idx + 1, middle);
        knots_data.insert(idx + 1, mid_data);
        span_data[idx] = left;
        span_data.insert(idx + 1, right);
    }
    let segments: Vec<[Point3; 4]> = span_data.into_iter().map(|(s, _)| s).collect();

    // Two interior knot repeats keep the chain `C^1`; a `C^1` piecewise cubic chain lies exactly in
    // that spline space, so the sample solve returns the chain itself.
    let mut knots = vec![0.0; 4];
    for bound in &bounds[1..bounds.len() - 1] {
        knots.extend([*bound, *bound]);
    }
    knots.extend([1.0; 4]);
    let count = knots.len() - 4;
    let samples = greville(&knots, 3);
    let values: Vec<Homogeneous> = samples
        .iter()
        .map(|&t| {
            let point = chain_point(&segments, &bounds, t);
            [point.x, point.y, point.z, 1.0]
        })
        .collect();
    let matrix: Vec<Vec<f64>> = samples
        .iter()
        .map(|&t| basis_row(&knots, 3, count, t))
        .collect();
    let net = solve(matrix, values, 3)
        .ok_or_else(|| refused("a fitting whose control net could not be recovered"))?;
    let control = net
        .iter()
        .map(|point| Point3::new(point[0], point[1], point[2]))
        .collect();
    NurbsCurve::new(3, control, vec![1.0; net.len()], knots)
        .map_err(|_| refused("a fitted curve that is not a well-formed B-spline curve"))
}

/// The point a cubic Bézier segment states at `t` in its own `[0, 1]`.
fn bezier_point(segment: &[Point3; 4], t: f64) -> Point3 {
    let one = 1.0 - t;
    let weights = [
        one * one * one,
        3.0 * t * one * one,
        3.0 * t * t * one,
        t * t * t,
    ];
    let mut sum = Vector3::ZERO;
    for (point, weight) in segment.iter().zip(weights) {
        sum = sum + Vector3::from(*point) * weight;
    }
    Point3::new(sum.x, sum.y, sum.z)
}

/// The point of the segment chain at `t`.
fn chain_point(segments: &[[Point3; 4]], bounds: &[f64], t: f64) -> Point3 {
    let index = bounds
        .windows(2)
        .position(|pair| t < pair[1])
        .unwrap_or(segments.len() - 1);
    let (low, high) = (bounds[index], bounds[index + 1]);
    bezier_point(&segments[index], (t - low) / (high - low))
}

/// How far the segment sits from the curve, at seven points across it.
fn segment_error(segment: &[Point3; 4], low: f64, high: f64, eval: &impl Fn(f64) -> Point3) -> f64 {
    let mut worst: f64 = 0.0;
    for step in 1..8 {
        let fraction = step as f64 / 8.0;
        let distance =
            bezier_point(segment, fraction).distance(eval(low + (high - low) * fraction));
        if !distance.is_finite() {
            return f64::NAN;
        }
        if distance > worst {
            worst = distance;
        }
    }
    worst
}

/// The tangent of `eval` at `t`, from a five-point stencil: fourth order in the step, so the
/// derivative's own error stays far below a cubic fit's.
///
/// The stencil is one-sided exactly at the ends, so it never reads outside `[0, 1]`; a fitted
/// knot is never within `2·step` of an end, because a bisected knot is at least `1/max_spans`.
fn derivative_estimate(eval: &impl Fn(f64) -> Point3, t: f64) -> Vector3 {
    let step = FIT_STEP;
    // Near either end the symmetric stencil would read outside `[0, 1]`, which the caller's
    // function has no reason to answer for. A one-sided stencil anchored at the knot itself is
    // still fourth order and stays inside: it reads at most `4·step` away, and a knot that close
    // to an end is within `2·step` of it.
    if t < 2.0 * step {
        let weights = [-25.0, 48.0, -36.0, 16.0, -3.0];
        let mut sum = Vector3::ZERO;
        for (index, weight) in weights.iter().enumerate() {
            sum = sum + Vector3::from(eval(t + step * index as f64)) * *weight;
        }
        return sum * (1.0 / (12.0 * step));
    }
    if t > 1.0 - 2.0 * step {
        let weights = [25.0, -48.0, 36.0, -16.0, 3.0];
        let mut sum = Vector3::ZERO;
        for (index, weight) in weights.iter().enumerate() {
            sum = sum + Vector3::from(eval(t - step * index as f64)) * *weight;
        }
        return sum * (1.0 / (12.0 * step));
    }
    (Vector3::from(eval(t - 2.0 * step))
        + Vector3::from(eval(t - step)) * -8.0
        + Vector3::from(eval(t + step)) * 8.0
        + Vector3::from(eval(t + 2.0 * step)) * -1.0)
        * (1.0 / (12.0 * step))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn fit_cubic_curve_uses_linear_evaluations_across_adaptive_splits() {
        let calls = Cell::new(0usize);
        let target = |t: f64| -> Point3 {
            calls.set(calls.get() + 1);
            let angle = 2.0 * std::f64::consts::PI * t;
            Point3::new(10.0 * t, 2.0 * angle.sin(), 1.5 * (2.0 * angle).cos())
        };
        let tol = 1e-4;
        let fitted = fit_cubic_curve(target, tol, 64).expect("cubic fit succeeds");
        let eval_count = calls.get();
        // Quadratic O(M²) fitting previously took tens of thousands of evaluations across
        // repeated full-chain recomputations; cached O(M) bisection stays strictly linear.
        assert!(
            eval_count < 2_500,
            "expected O(M) evaluation count (< 2500), got {eval_count}"
        );
        for step in 0..=200 {
            let t = step as f64 / 200.0;
            let exact = Point3::new(
                10.0 * t,
                2.0 * (2.0 * std::f64::consts::PI * t).sin(),
                1.5 * (4.0 * std::f64::consts::PI * t).cos(),
            );
            let approx = fitted.point_at(t);
            assert!(
                approx.distance(exact) <= tol * 1.5,
                "fitted curve error {} > tol at t={t}",
                approx.distance(exact)
            );
        }
    }
}
