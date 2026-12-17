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
    let estimate = |t: f64| derivative_estimate(&eval, t);
    let mut bounds = vec![0.0, 1.0];
    let segments = loop {
        let segments: Vec<[Point3; 4]> = bounds
            .windows(2)
            .map(|pair| hermite_segment(&eval, &estimate, pair[0], pair[1]))
            .collect();
        let mut worst = (0, 0.0);
        for (index, segment) in segments.iter().enumerate() {
            let error = segment_error(segment, bounds[index], bounds[index + 1], &eval);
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
            break segments;
        }
        if bounds.len() > max_spans {
            return Err(refused(
                "a tolerance the cubic fit cannot reach within its span budget",
            ));
        }
        let middle = 0.5 * (bounds[worst.0] + bounds[worst.0 + 1]);
        if !(middle > bounds[worst.0] && middle < bounds[worst.0 + 1]) {
            return Err(refused("a span too narrow to split any further"));
        }
        bounds.insert(worst.0 + 1, middle);
    };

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

/// One Hermite segment over `[low, high]`, as the four Bézier control points of a cubic.
fn hermite_segment(
    eval: &impl Fn(f64) -> Point3,
    estimate: &impl Fn(f64) -> Vector3,
    low: f64,
    high: f64,
) -> [Point3; 4] {
    let width = high - low;
    let start = eval(low);
    let end = eval(high);
    [
        start,
        start + estimate(low) * (width / 3.0),
        end + estimate(high) * (-width / 3.0),
        end,
    ]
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

// ---------------------------------------------------------------------------------------------
// Multi-patch concatenation and N-sided patch fill
// ---------------------------------------------------------------------------------------------

/// Concatenate `patches` along `u` into a single `NurbsSurface` with `continuity` (`G1` or `G2`).
///
/// All patches are elevated to `(p_max, q_max)` (with `p_max >= k + 1`), their `v`-knots are
/// normalized to `[0, 1]` and merged via `insert_surface_knot_v`, and their `u`-domains are
/// shifted contiguously with interior knot multiplicity `p_max - k` after verifying control-column
/// alignment at every join.
pub fn concatenate_surfaces_u(
    patches: &[NurbsSurface],
    continuity: Continuity,
    tol: f64,
) -> Result<NurbsSurface, KernelError> {
    if !tol.is_finite() || tol <= 0.0 {
        return Err(refused("a concatenation tolerance that is not positive"));
    }
    if patches.is_empty() {
        return Err(refused("no patches provided for concatenation"));
    }
    for patch in patches {
        checked_surface(patch)?;
    }
    if patches.len() == 1 {
        return Ok(patches[0].clone());
    }

    let order = match continuity {
        Continuity::G1 => 1usize,
        Continuity::G2 => 2usize,
    };
    let p_max = patches
        .iter()
        .map(|s| s.degree_u)
        .max()
        .unwrap_or(0)
        .max(order + 1);
    let q_max = patches.iter().map(|s| s.degree_v).max().unwrap_or(0);

    // 1. Elevate all patches to (p_max, q_max) and normalize v-knots to [0, 1].
    let mut elevated = Vec::with_capacity(patches.len());
    for patch in patches {
        let s = elevate_surface_degree_u(patch, p_max - patch.degree_u)?;
        let mut s = elevate_surface_degree_v(&s, q_max - s.degree_v)?;
        s.knots_u = normalize_knots(&s.knots_u);
        s.knots_v = normalize_knots(&s.knots_v);
        elevated.push(s);
    }

    // 2. Collect merged interior v-knots (with max multiplicity) and insert into every patch.
    let mut merged_v: Vec<(f64, usize)> = Vec::new();
    for patch in &elevated {
        let mut idx = 0;
        while idx < patch.knots_v.len() {
            let k = patch.knots_v[idx];
            let mut end = idx + 1;
            while end < patch.knots_v.len() && (patch.knots_v[end] - k).abs() <= 1e-12 {
                end += 1;
            }
            let mult = end - idx;
            if k > 1e-12 && k < 1.0 - 1e-12 {
                if let Some(entry) = merged_v.iter_mut().find(|(v, _)| (*v - k).abs() <= 1e-12) {
                    entry.1 = entry.1.max(mult);
                } else {
                    merged_v.push((k, mult));
                }
            }
            idx = end;
        }
    }
    merged_v.sort_by(|a, b| a.0.total_cmp(&b.0));

    for patch in &mut elevated {
        for &(v_knot, target_mult) in &merged_v {
            // Canonicalize existing near-equal v-knots so multiplicity() matches bit-for-bit.
            for slot in &mut patch.knots_v {
                if (*slot - v_knot).abs() <= 1e-12 {
                    *slot = v_knot;
                }
            }
            let cur_mult = multiplicity(&patch.knots_v, v_knot);
            if cur_mult < target_mult {
                *patch = insert_surface_knot_v(patch, v_knot, target_mult - cur_mult)?;
            }
        }
    }

    // 3. Verify C0 / G1 / G2 continuity at each join, align seam weights, and compute u-scales.
    let mut u_scales = vec![1.0_f64; elevated.len()];
    for pair_idx in 0..elevated.len() - 1 {
        let (left_slice, right_slice) = elevated.split_at_mut(pair_idx + 1);
        let left = &left_slice[pair_idx];
        let right = &mut right_slice[0];
        let rows_l = left.control.len();
        let cols = left.control[0].len();
        if right.control[0].len() != cols {
            return Err(refused("patches have mismatched v-column counts"));
        }

        // C0 check + uniform weight scaling on right patch so seam weights match identically.
        for col in 0..cols {
            let p_l = left.control[rows_l - 1][col];
            let p_r = right.control[0][col];
            if p_l.distance(p_r) > tol {
                return Err(refused("patches do not meet within tolerance at u-join"));
            }
        }
        let w_scale = left.weights[rows_l - 1][0] / right.weights[0][0];
        if !w_scale.is_finite() || w_scale <= 0.0 {
            return Err(refused("invalid rational weight at u-join"));
        }
        for row in &mut right.weights {
            for w in row {
                *w *= w_scale;
            }
        }
        for col in 0..cols {
            if (left.weights[rows_l - 1][col] - right.weights[0][col]).abs() > tol * 10.0 {
                return Err(refused(
                    "rational weights along v do not match across u-join",
                ));
            }
        }

        // Compute G1 ratio alpha from true rational surface derivatives at Greville v-samples.
        let v_samples = greville(&left.knots_v, q_max);
        let (_, [v_low, v_high]) = left.domain();
        let mut alpha_sum = 0.0;
        let mut alpha_count = 0usize;
        let mut deriv_pairs = Vec::with_capacity(v_samples.len());
        for &v in &v_samples {
            let v = v.clamp(v_low, v_high);
            let d_l = evaluate_surface_d2(left, 1.0, v);
            let d_r = evaluate_surface_d2(right, 0.0, v);
            deriv_pairs.push((d_l, d_r));
            let len_l2 = d_l.du.dot(d_l.du);
            if len_l2 > tol * tol {
                let ratio = d_r.du.dot(d_l.du) / len_l2;
                if ratio <= 0.0 {
                    return Err(refused("patches reverse direction across u-join (not G1)"));
                }
                alpha_sum += ratio;
                alpha_count += 1;
            }
        }
        let alpha = if alpha_count > 0 {
            alpha_sum / alpha_count as f64
        } else {
            1.0
        };
        for (d_l, d_r) in &deriv_pairs {
            let residual = (d_r.du - d_l.du * alpha).length();
            let scale_ref = 1.0 + d_l.du.length() + d_r.du.length();
            if residual > tol * scale_ref * 10.0 {
                return Err(refused("patches are not G1-continuous across u-join"));
            }
        }

        // Scale right patch u-domain so S_u matches C1 across the join.
        let scale_right = alpha * u_scales[pair_idx];
        u_scales[pair_idx + 1] = scale_right;

        // G2 check: verify second-difference / normal-curvature matching at the join.
        if continuity == Continuity::G2 {
            for (d_left, d_right) in &deriv_pairs {
                let su_l = d_left.du * (1.0 / u_scales[pair_idx]);
                let su_r = d_right.du * (1.0 / scale_right);
                if (su_r - su_l).length() > tol * (1.0 + su_l.length()) * 10.0 {
                    return Err(refused("patches are not G1-compatible for G2 join"));
                }
                let suu_l = d_left.duu * (1.0 / (u_scales[pair_idx] * u_scales[pair_idx]));
                let suu_r = d_right.duu * (1.0 / (scale_right * scale_right));
                let normal = d_left.normal;
                let curv_jump = (suu_r - suu_l).dot(normal).abs();
                let ref_mag = 1.0 + suu_l.length() + suu_r.length();
                if curv_jump > tol * ref_mag * 50.0 {
                    return Err(refused("patches are not G2-continuous across u-join"));
                }
            }
        }
    }

    // 4. Shift u-domains contiguously and build combined u-knot vector with multiplicity p_max - order.
    let mut u_starts = Vec::with_capacity(elevated.len());
    let mut u_ends = Vec::with_capacity(elevated.len());
    let mut cursor = 0.0;
    for &scale in &u_scales {
        u_starts.push(cursor);
        cursor += scale;
        u_ends.push(cursor);
    }

    let join_mult = p_max - order;
    let mut combined_knots_u = vec![0.0; p_max + 1];
    for (idx, patch) in elevated.iter().enumerate() {
        let u0 = u_starts[idx];
        let scale = u_scales[idx];
        let inner = &patch.knots_u[(p_max + 1)..(patch.knots_u.len() - p_max - 1)];
        for &k in inner {
            combined_knots_u.push(u0 + k * scale);
        }
        if idx + 1 < elevated.len() {
            combined_knots_u.extend(std::iter::repeat_n(u_ends[idx], join_mult));
        }
    }
    combined_knots_u.extend(std::iter::repeat_n(cursor, p_max + 1));

    // 5. Recover combined homogeneous control net via Greville collocation along u.
    let n_u = combined_knots_u.len() - p_max - 1;
    let samples = greville(&combined_knots_u, p_max);
    let matrix: Vec<Vec<f64>> = samples
        .iter()
        .map(|&u| basis_row(&combined_knots_u, p_max, n_u, u))
        .collect();

    let cols = elevated[0].control[0].len();
    let patch_homog: Vec<Vec<Vec<Homogeneous>>> =
        elevated.iter().map(surface_homogeneous).collect();

    let mut combined_homog = vec![vec![[0.0; 4]; cols]; n_u];
    for col in 0..cols {
        let mut rhs = Vec::with_capacity(n_u);
        for &u_g in &samples {
            let patch_idx = u_ends
                .iter()
                .position(|&end| u_g <= end + 1e-12)
                .unwrap_or(elevated.len() - 1);
            let local_u = ((u_g - u_starts[patch_idx]) / u_scales[patch_idx]).clamp(0.0, 1.0);
            let polygon: Vec<Homogeneous> =
                patch_homog[patch_idx].iter().map(|row| row[col]).collect();
            rhs.push(de_boor(
                &elevated[patch_idx].knots_u,
                p_max,
                &polygon,
                local_u,
            ));
        }
        let solved = solve(matrix.clone(), rhs, 4)
            .ok_or_else(|| refused("concatenated u-net could not be recovered"))?;
        for (row, val) in solved.into_iter().enumerate() {
            combined_homog[row][col] = val;
        }
    }

    let joined = surface_from_homogeneous(
        p_max,
        q_max,
        combined_knots_u,
        elevated[0].knots_v.clone(),
        combined_homog,
    )?;

    // 6. Verify max point error between joined and each input patch is within tolerance.
    for (patch_idx, patch) in elevated.iter().enumerate() {
        let u0 = u_starts[patch_idx];
        let scale = u_scales[patch_idx];
        for iu in 0..=4 {
            let local_u = iu as f64 / 4.0;
            let u_j = u0 + local_u * scale;
            for iv in 0..=4 {
                let v = iv as f64 / 4.0;
                let p_in = evaluate_surface_d2(patch, local_u, v).point;
                let p_out = evaluate_surface_d2(&joined, u_j, v).point;
                if p_in.distance(p_out) > tol * 10.0 {
                    return Err(refused(
                        "concatenated surface deviates from input patch beyond tolerance",
                    ));
                }
            }
        }
    }

    Ok(joined)
}

/// Fill an N-sided hole (`N >= 3`) bounded by `curves` with inward cross-boundary `tangents`.
///
/// Splits each boundary curve at its midpoint, computes a shared center `P_c` and normal `N_c`,
/// and builds `N` bicubic `NurbsSurface` Coons/Gregory patches meeting at `P_c` with `G1` outer
/// boundary tangents and `G1`-compatible radial spokes.
pub fn fill_n_sided_patch(
    curves: &[NurbsCurve],
    tangents: &[Vector3],
    tol: f64,
) -> Result<Vec<NurbsSurface>, KernelError> {
    if !tol.is_finite() || tol <= 0.0 {
        return Err(refused("a patch-fill tolerance that is not positive"));
    }
    let n = curves.len();
    if n < 3 || tangents.len() != n {
        return Err(refused(
            "n-sided patch fill requires at least 3 curves and matching tangents",
        ));
    }
    for curve in curves {
        checked_curve(curve)?;
    }

    // Verify closed boundary loop and collect vertices + midpoints.
    let mut vertices = Vec::with_capacity(n);
    let mut midpoints = Vec::with_capacity(n);
    let mut left_halves = Vec::with_capacity(n);
    let mut right_halves = Vec::with_capacity(n);

    for i in 0..n {
        let [low, high] = curves[i].domain();
        let start = evaluate_curve_d2(&curves[i], low).point;
        let end = evaluate_curve_d2(&curves[i], high).point;
        let next_low = curves[(i + 1) % n].domain()[0];
        let next_start = evaluate_curve_d2(&curves[(i + 1) % n], next_low).point;
        if end.distance(next_start) > tol {
            return Err(refused("boundary curves do not form a closed loop"));
        }
        vertices.push(start);

        let mid_u = 0.5 * (low + high);
        let (left, right) = split_curve(&curves[i], mid_u)?;
        let mid_pt = evaluate_curve_d2(&curves[i], mid_u).point;
        midpoints.push(mid_pt);
        left_halves.push(curve_to_cubic_bezier(&left)?);
        right_halves.push(curve_to_cubic_bezier(&right)?);
    }

    // Compute center P_c and Newell normal N_c from the 2N-gon [V_0, M_0, V_1, M_1, ...].
    let mut center_sum = Vector3::ZERO;
    let mut ring = Vec::with_capacity(2 * n);
    for i in 0..n {
        center_sum = center_sum + Vector3::from(midpoints[i]);
        ring.push(vertices[i]);
        ring.push(midpoints[i]);
    }
    let center_vec = center_sum * (1.0 / n as f64);
    let center = Point3::new(center_vec.x, center_vec.y, center_vec.z);
    let normal = newell_normal(&ring)
        .ok_or_else(|| refused("degenerate boundary loop with no well-defined normal"))?;

    // Build N radial spokes S_i from P_c (t=0) to M_i (t=1) with equal center-plane radial
    // steps r_0 at equal angles 2*pi*i/N in the plane perp N_c, and elevate to quartic [Point3; 5].
    let (basis_u, basis_v) = cadio_model::CurveDef::basis(normal);
    let chord0 = Vector3::from(midpoints[0]) - Vector3::from(center);
    let ref_dir = (chord0 - normal * chord0.dot(normal))
        .normalized()
        .unwrap_or(basis_u);
    let ref_perp = normal.cross(ref_dir).normalized().unwrap_or(basis_v);

    let mut mean_len = 0.0;
    for mid in &midpoints {
        let len = mid.distance(center);
        if len <= tol {
            return Err(refused("boundary midpoint coincides with patch center"));
        }
        mean_len += len;
    }
    mean_len /= n as f64;
    let r0 = mean_len / 3.0;

    let mut spokes_cubic = Vec::with_capacity(n);
    let mut spokes_quartic = Vec::with_capacity(n);
    for i in 0..n {
        let len = midpoints[i].distance(center);
        let angle = (i as f64) * std::f64::consts::TAU / (n as f64);
        let (sin_a, cos_a) = angle.sin_cos();
        let radial_dir = ref_dir * cos_a + ref_perp * sin_a;
        let tan_in = tangents[i]
            .normalized()
            .unwrap_or_else(|| radial_dir * -1.0);
        let q0 = center;
        let q1 = center + radial_dir * r0;
        let q2 = midpoints[i] + tan_in * (len / 3.0);
        let q3 = midpoints[i];
        let cubic = [q0, q1, q2, q3];
        spokes_cubic.push(cubic);
        spokes_quartic.push(elevate_cubic_bezier_to_quartic(cubic));
    }

    // Solve G1 spoke compatibility A(t) + B(t) = 2*cos(2*pi/N)*(1-t)*S'_i(t) at j = 0..4.
    let c_n = 2.0 * (std::f64::consts::TAU / (n as f64)).cos();
    let mut f_coeff = Vec::with_capacity(n);
    for cubic in &spokes_cubic {
        let [q0, q1, q2, q3] = *cubic;
        let d0 = Vector3::from(q1) - Vector3::from(q0);
        let d1 = Vector3::from(q2) - Vector3::from(q1);
        let d2 = Vector3::from(q3) - Vector3::from(q2);
        let f0 = d0 * (3.0 * c_n);
        let f1 = (d1 * 2.0 - d0) * (0.75 * c_n);
        let f2 = (d1 * 2.0 + d2) * (0.5 * c_n);
        let f3 = d2 * (0.75 * c_n);
        let f4 = Vector3::ZERO;
        f_coeff.push([f0, f1, f2, f3, f4]);
    }

    // Solve delta_i + delta_{(i+1)%N} = (F_1 - F_0) / 4 for P_i[1][1] = S_i[1] + S_{prev}[1] - P_c + delta_i.
    let r_vec: Vec<Vector3> = f_coeff.iter().map(|f| (f[1] - f[0]) * 0.25).collect();
    let deltas = solve_cyclic_pair_sum(&r_vec);

    // Build N biquartic (4x4 degree, 5x5 control) Coons/Gregory quad patches meeting at P_c.
    let quartic_knots = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let ones = vec![vec![1.0; 5]; 5];
    let mut patches = Vec::with_capacity(n);
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let spoke_prev = spokes_quartic[prev];
        let spoke_curr = spokes_quartic[i];
        let edge_prev_right = elevate_cubic_bezier_to_quartic(right_halves[prev]);
        let mut edge_curr_left = elevate_cubic_bezier_to_quartic(left_halves[i]);
        edge_curr_left.reverse();

        let mut net = [[Point3::default(); 5]; 5];
        for a in 0..5 {
            net[a][0] = spoke_prev[a];
            net[a][4] = edge_curr_left[a];
        }
        net[0].copy_from_slice(&spoke_curr);
        net[4].copy_from_slice(&edge_prev_right);

        // Snap shared corners.
        net[0][0] = center;
        net[4][0] = midpoints[prev];
        net[0][4] = midpoints[i];
        net[4][4] = vertices[i];

        // j = 1 corner twist (compatible with both S_{prev} and S_i).
        let p11 = Vector3::from(net[1][0]) + Vector3::from(net[0][1]) - Vector3::from(net[0][0])
            + deltas[i];
        net[1][1] = Point3::new(p11.x, p11.y, p11.z);

        // j = 2, 3 along u = 0 (spoke S_i): B_j = F_{j,i}/8 - 0.5 * W_j,
        // and along v = 0 (spoke S_{prev}): A_j = F_{j,prev}/8 + 0.5 * W_j.
        for j in 2..4 {
            let w_curr = Vector3::from(spokes_quartic[next][j]) - Vector3::from(spoke_prev[j]);
            let b_j = f_coeff[i][j] * 0.125 - w_curr * 0.25;
            net[1][j] = spoke_curr[j] + b_j;

            let prev2 = (prev + n - 1) % n;
            let w_prev = Vector3::from(spoke_curr[j]) - Vector3::from(spokes_quartic[prev2][j]);
            let a_j = f_coeff[prev][j] * 0.125 + w_prev * 0.25;
            net[j][1] = spoke_prev[j] + a_j;
        }

        // Outer boundary cross-derivatives near M_{prev} (net[3][1..4]) and M_i (net[1..4][3]).
        let d_prev = Vector3::from(net[3][0]) - Vector3::from(net[4][0]);
        let d_curr = Vector3::from(net[0][3]) - Vector3::from(net[0][4]);
        let p31 = Vector3::from(net[4][1]) + d_prev;
        net[3][1] = Point3::new(p31.x, p31.y, p31.z);
        let p13 = Vector3::from(net[1][4]) + d_curr;
        net[1][3] = Point3::new(p13.x, p13.y, p13.z);

        // Smooth interior points net[2][2], net[3][2], net[2][3], net[3][3].
        let p32 = Vector3::from(net[4][2]) + d_prev * 0.75 + d_curr * 0.25;
        net[3][2] = Point3::new(p32.x, p32.y, p32.z);
        let p23 = Vector3::from(net[2][4]) + d_curr * 0.75 + d_prev * 0.25;
        net[2][3] = Point3::new(p23.x, p23.y, p23.z);
        let p33 = (Vector3::from(net[4][3]) + d_prev + Vector3::from(net[3][4]) + d_curr) * 0.5;
        net[3][3] = Point3::new(p33.x, p33.y, p33.z);
        let p22 = (Vector3::from(net[1][2])
            + Vector3::from(net[2][1])
            + Vector3::from(net[3][2])
            + Vector3::from(net[2][3]))
            * 0.25;
        net[2][2] = Point3::new(p22.x, p22.y, p22.z);

        let control: Vec<Vec<Point3>> = net.iter().map(|row| row.to_vec()).collect();
        let surf = NurbsSurface::new(
            4,
            4,
            control,
            ones.clone(),
            quartic_knots.clone(),
            quartic_knots.clone(),
        )
        .map_err(|_| refused("n-sided patch quad is not a well-formed NURBS surface"))?;
        patches.push(surf);
    }

    Ok(patches)
}

fn elevate_cubic_bezier_to_quartic(c: [Point3; 4]) -> [Point3; 5] {
    let p1 = Vector3::from(c[0]) * 0.25 + Vector3::from(c[1]) * 0.75;
    let p2 = Vector3::from(c[1]) * 0.5 + Vector3::from(c[2]) * 0.5;
    let p3 = Vector3::from(c[2]) * 0.75 + Vector3::from(c[3]) * 0.25;
    [
        c[0],
        Point3::new(p1.x, p1.y, p1.z),
        Point3::new(p2.x, p2.y, p2.z),
        Point3::new(p3.x, p3.y, p3.z),
        c[3],
    ]
}

fn solve_cyclic_pair_sum(rhs: &[Vector3]) -> Vec<Vector3> {
    let n = rhs.len();
    if n % 2 == 1 {
        let mut out = vec![Vector3::ZERO; n];
        for (i, slot) in out.iter_mut().enumerate() {
            let mut acc = Vector3::ZERO;
            for k in 0..n {
                let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
                acc = acc + rhs[(i + k) % n] * sign;
            }
            *slot = acc * 0.5;
        }
        out
    } else {
        rhs.iter().map(|&r| r * 0.5).collect()
    }
}

fn normalize_knots(knots: &[f64]) -> Vec<f64> {
    let low = knots[0];
    let high = knots[knots.len() - 1];
    let span = high - low;
    if span <= 0.0 {
        return knots.to_vec();
    }
    knots.iter().map(|&k| (k - low) / span).collect()
}

fn curve_to_cubic_bezier(curve: &NurbsCurve) -> Result<[Point3; 4], KernelError> {
    let [low, high] = curve.domain();
    if curve.degree <= 3 && curve.control.len() == curve.degree + 1 && curve.is_polynomial() {
        let elevated = elevate_curve_degree(curve, 3 - curve.degree)?;
        return Ok([
            elevated.control[0],
            elevated.control[1],
            elevated.control[2],
            elevated.control[3],
        ]);
    }
    let span = high - low;
    let d0 = evaluate_curve_d2(curve, low);
    let d1 = evaluate_curve_d2(curve, high);
    Ok([
        d0.point,
        d0.point + d0.d1 * (span / 3.0),
        d1.point + d1.d1 * (-span / 3.0),
        d1.point,
    ])
}

fn newell_normal(points: &[Point3]) -> Option<Vector3> {
    let mut sum = Vector3::ZERO;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        sum.x += (a.y - b.y) * (a.z + b.z);
        sum.y += (a.z - b.z) * (a.x + b.x);
        sum.z += (a.x - b.x) * (a.y + b.y);
    }
    sum.normalized()
}

// ---------------------------------------------------------------------------------------------
// Surface extrapolation
// ---------------------------------------------------------------------------------------------

/// Extend the surface past one side of its parameter rectangle by `distance`, keeping the
/// original domain exactly.
///
/// The extension is the boundary span's own polynomial continued past its end, which is what makes
/// the join seamless: position, tangent plane and every higher derivative already agree, because
/// it is the same polynomial. Only the boundary span is rewritten, so the rest of the net — and
/// the whole original domain — is untouched.
pub fn extrapolate_surface(
    surface: &NurbsSurface,
    side: SurfaceSide,
    distance: f64,
) -> Result<NurbsSurface, KernelError> {
    if !distance.is_finite() || distance <= 0.0 {
        return Err(refused(
            "an extrapolation distance that is not a positive finite length",
        ));
    }
    checked_surface(surface)?;
    let control = surface_homogeneous(surface);
    match side {
        SurfaceSide::LowU | SurfaceSide::HighU => {
            let (knots, net) = extend_rows(
                &surface.knots_u,
                surface.degree_u,
                &control,
                side == SurfaceSide::LowU,
                distance,
            )?;
            surface_from_homogeneous(
                surface.degree_u,
                surface.degree_v,
                knots,
                surface.knots_v.clone(),
                net,
            )
        }
        SurfaceSide::LowV | SurfaceSide::HighV => {
            // The v direction is the same problem on transposed rows.
            let transposed = transpose(&control);
            let (knots, net) = extend_rows(
                &surface.knots_v,
                surface.degree_v,
                &transposed,
                side == SurfaceSide::LowV,
                distance,
            )?;
            surface_from_homogeneous(
                surface.degree_u,
                surface.degree_v,
                surface.knots_u.clone(),
                knots,
                transpose(&net),
            )
        }
    }
}

/// Continue the net's parameter direction past the low or high end of its domain.
fn extend_rows(
    knots: &[f64],
    degree: usize,
    control: &[Vec<Homogeneous>],
    low: bool,
    distance: f64,
) -> Result<(Vec<f64>, Vec<Vec<Homogeneous>>), KernelError> {
    let count = control.len();
    let (start, end) = (knots[degree], knots[count]);
    // The inner knot that bounds the boundary span. When it is the other end of the domain the
    // surface is one span wide there and its net already is its Bézier form.
    let inner = if low {
        knots[degree + 1]
    } else {
        knots[count - 1]
    };
    // A boundary end knot carries `degree + 1` repeats: more than `degree` repeats means `inner`
    // is the other end of the domain, so the net already is the boundary span's Bézier form.
    let existing = multiplicity(knots, inner);
    let (inner_knots, inner_control) = if existing > degree {
        (knots.to_vec(), control.to_vec())
    } else {
        insert_net_rows(knots, degree, control, inner, degree - existing)
    };

    let mut span: Vec<Vec<Homogeneous>> = if low {
        inner_control[..=degree].to_vec()
    } else {
        inner_control[inner_control.len() - degree - 1..].to_vec()
    };
    let width = (inner - if low { start } else { end }).abs();
    if width <= f64::MIN_POSITIVE {
        return Err(refused("a surface with no boundary span to continue"));
    }
    // The boundary span's parameter runs 0 at the domain edge and 1 at the inner knot, so the
    // extension's far edge is that far past the edge, signed towards the side being extended.
    let reach = if low { -distance } else { distance } / width;
    let extension = continued_span(&span, reach, low);

    let mut out_knots;
    let mut out_control: Vec<Vec<Homogeneous>>;
    if low {
        out_knots = vec![start - distance; degree + 1];
        out_knots.extend(std::iter::repeat_n(start, degree));
        out_knots.extend_from_slice(&inner_knots[degree + 1..]);
        out_control = extension[..degree].to_vec();
        out_control.append(&mut span);
        out_control.extend_from_slice(&inner_control[degree + 1..]);
    } else {
        let prefix = inner_control.len() - degree - 1;
        out_knots = inner_knots[..=(inner_knots.len() - degree - 2)].to_vec();
        out_knots.extend(std::iter::repeat_n(end, degree));
        out_knots.extend(std::iter::repeat_n(end + distance, degree + 1));
        out_control = inner_control[..prefix].to_vec();
        out_control.append(&mut span);
        out_control.extend_from_slice(&extension[1..]);
    }
    debug_assert_eq!(
        out_knots.len(),
        out_control.len() + degree + 1,
        "the extended knot vector must fit its net"
    );
    Ok((out_knots, out_control))
}

/// The Bézier rows of the boundary span continued past its end, one row per Bézier coefficient.
///
/// The de Casteljau triangle at an extrapolated parameter still holds the two sub-curves it
/// divides at; past the span its left edge is the polynomial's Bézier form on `[offset, 0]` and its
/// right edge the form on `[1, 1 + offset]`, reversed where the new span runs the other way.
fn continued_span(span: &[Vec<Homogeneous>], offset: f64, low: bool) -> Vec<Vec<Homogeneous>> {
    let degree = span.len() - 1;
    let columns = span[0].len();
    let t = if low { offset } else { 1.0 + offset };
    let mut out = zeros(degree + 1, columns);
    for column in 0..columns {
        let mut work: Vec<Homogeneous> = span.iter().map(|row| row[column]).collect();
        let mut left = Vec::with_capacity(degree + 1);
        let mut right = Vec::with_capacity(degree + 1);
        left.push(work[0]);
        right.push(work[degree]);
        for level in 1..=degree {
            for index in 0..=(degree - level) {
                let (head, tail) = work.split_at_mut(index + 1);
                for (slot, next_val) in head[index].iter_mut().zip(tail[0].iter()) {
                    *slot = (1.0 - t) * *slot + t * *next_val;
                }
            }
            left.push(work[0]);
            right.push(work[degree - level]);
        }
        for coefficient in 0..=degree {
            out[coefficient][column] = if low {
                left[degree - coefficient]
            } else {
                right[coefficient]
            };
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Spline machinery
// ---------------------------------------------------------------------------------------------

/// A homogeneous tensor-product net and the two knot vectors that index it.
struct TensorNet<'a> {
    knots_u: &'a [f64],
    degree_u: usize,
    knots_v: &'a [f64],
    degree_v: usize,
    control: &'a [Vec<Homogeneous>],
}

impl<'a> TensorNet<'a> {
    fn new(
        knots_u: &'a [f64],
        degree_u: usize,
        knots_v: &'a [f64],
        degree_v: usize,
        control: &'a [Vec<Homogeneous>],
    ) -> TensorNet<'a> {
        TensorNet {
            knots_u,
            degree_u,
            knots_v,
            degree_v,
            control,
        }
    }

    fn eval(&self, u: f64, v: f64) -> Homogeneous {
        let (rows, columns) = (self.control.len(), self.control[0].len());
        let u = u.clamp(self.knots_u[self.degree_u], self.knots_u[rows]);
        let v = v.clamp(self.knots_v[self.degree_v], self.knots_v[columns]);
        let span_u = find_span(self.knots_u, self.degree_u, rows, u);
        let span_v = find_span(self.knots_v, self.degree_v, columns, v);
        let basis_u = basis_values(self.knots_u, self.degree_u, span_u, u);
        let basis_v = basis_values(self.knots_v, self.degree_v, span_v, v);
        let mut sum = [0.0; 4];
        for (index_u, value_u) in basis_u.iter().enumerate() {
            let row = span_u - self.degree_u + index_u;
            for (index_v, value_v) in basis_v.iter().enumerate() {
                let column = span_v - self.degree_v + index_v;
                let weight = value_u * value_v;
                for (axis, slot) in sum.iter_mut().enumerate() {
                    *slot += weight * self.control[row][column][axis];
                }
            }
        }
        sum
    }
}

/// The homogeneous control points of a curve.
fn curve_homogeneous(curve: &NurbsCurve) -> Vec<Homogeneous> {
    curve
        .control
        .iter()
        .zip(&curve.weights)
        .map(|(point, weight)| {
            [
                point.x * weight,
                point.y * weight,
                point.z * weight,
                *weight,
            ]
        })
        .collect()
}

/// The homogeneous control net of a surface.
fn surface_homogeneous(surface: &NurbsSurface) -> Vec<Vec<Homogeneous>> {
    surface
        .control
        .iter()
        .zip(&surface.weights)
        .map(|(points, weights)| {
            points
                .iter()
                .zip(weights)
                .map(|(point, weight)| {
                    [
                        point.x * weight,
                        point.y * weight,
                        point.z * weight,
                        *weight,
                    ]
                })
                .collect()
        })
        .collect()
}

fn curve_from_homogeneous(
    degree: usize,
    knots: Vec<f64>,
    control: Vec<Homogeneous>,
) -> Result<NurbsCurve, KernelError> {
    let mut points = Vec::with_capacity(control.len());
    let mut weights = Vec::with_capacity(control.len());
    for point in &control {
        if !point[3].is_finite() || point[3] <= 0.0 {
            return Err(refused("a control weight that is not a positive number"));
        }
        points.push(Point3::new(
            point[0] / point[3],
            point[1] / point[3],
            point[2] / point[3],
        ));
        weights.push(point[3]);
    }
    NurbsCurve::new(degree, points, weights, knots)
        .map_err(|_| refused("a result that is not a well-formed rational B-spline curve"))
}

fn surface_from_homogeneous(
    degree_u: usize,
    degree_v: usize,
    knots_u: Vec<f64>,
    knots_v: Vec<f64>,
    control: Vec<Vec<Homogeneous>>,
) -> Result<NurbsSurface, KernelError> {
    let mut points = Vec::with_capacity(control.len());
    let mut weights = Vec::with_capacity(control.len());
    for row in &control {
        let mut points_row = Vec::with_capacity(row.len());
        let mut weights_row = Vec::with_capacity(row.len());
        for point in row {
            if !point[3].is_finite() || point[3] <= 0.0 {
                return Err(refused("a control weight that is not a positive number"));
            }
            points_row.push(Point3::new(
                point[0] / point[3],
                point[1] / point[3],
                point[2] / point[3],
            ));
            weights_row.push(point[3]);
        }
        points.push(points_row);
        weights.push(weights_row);
    }
    NurbsSurface::new(degree_u, degree_v, points, weights, knots_u, knots_v)
        .map_err(|_| refused("a result that is not a well-formed rational B-spline surface"))
}

/// The value, first and second derivatives of a curve's homogeneous spline at `t`.
fn curve_homogeneous_derivatives(
    curve: &NurbsCurve,
    control: &[Homogeneous],
    t: f64,
) -> [Homogeneous; 3] {
    let mut knots = curve.knots.clone();
    let mut degree = curve.degree;
    let mut current = control.to_vec();
    let mut out = [de_boor(&knots, degree, &current, t), [0.0; 4], [0.0; 4]];
    for slot in out.iter_mut().skip(1) {
        if degree == 0 {
            break;
        }
        let (next_knots, next) = differentiate_polygon(&knots, degree, &current);
        knots = next_knots;
        degree -= 1;
        current = next;
        *slot = de_boor(&knots, degree, &current, t);
    }
    out
}

/// The control polygon of a spline's derivative, on the derivative knot vector: the classical
/// difference `p·(P[i+1] − P[i]) / (U[i+p+1] − U[i+1])`.
fn differentiate_polygon(
    knots: &[f64],
    degree: usize,
    control: &[Homogeneous],
) -> (Vec<f64>, Vec<Homogeneous>) {
    let mut out = Vec::with_capacity(control.len() - 1);
    for index in 0..control.len() - 1 {
        let denominator = knots[index + degree + 1] - knots[index + 1];
        let factor = if denominator > 0.0 {
            degree as f64 / denominator
        } else {
            0.0
        };
        let mut point = [0.0; 4];
        for (axis, slot) in point.iter_mut().enumerate() {
            *slot = (control[index + 1][axis] - control[index][axis]) * factor;
        }
        out.push(point);
    }
    (knots[1..knots.len() - 1].to_vec(), out)
}

/// The net of the surface's u derivative, on the trimmed u knot vector.
fn differentiate_u(
    knots: &[f64],
    degree: usize,
    control: &[Vec<Homogeneous>],
) -> (Vec<f64>, Vec<Vec<Homogeneous>>) {
    let columns = control[0].len();
    let mut out = zeros(control.len() - 1, columns);
    for (row, polygon) in control.windows(2).enumerate() {
        let denominator = knots[row + degree + 1] - knots[row + 1];
        let factor = if denominator > 0.0 {
            degree as f64 / denominator
        } else {
            0.0
        };
        for column in 0..columns {
            for (axis, slot) in out[row][column].iter_mut().enumerate() {
                *slot = (polygon[1][column][axis] - polygon[0][column][axis]) * factor;
            }
        }
    }
    (knots[1..knots.len() - 1].to_vec(), out)
}

/// The net of the surface's v derivative, on the trimmed v knot vector.
fn differentiate_v(
    knots: &[f64],
    degree: usize,
    control: &[Vec<Homogeneous>],
) -> (Vec<f64>, Vec<Vec<Homogeneous>>) {
    let mut out = Vec::with_capacity(control.len());
    for row in control {
        let (trimmed, polygon) = differentiate_polygon(knots, degree, row);
        debug_assert_eq!(trimmed.len(), knots.len() - 2);
        out.push(polygon);
    }
    (knots[1..knots.len() - 1].to_vec(), out)
}

/// The value of one homogeneous B-spline at `t`, by de Boor's algorithm.
fn de_boor(knots: &[f64], degree: usize, control: &[Homogeneous], t: f64) -> Homogeneous {
    let t = t.clamp(knots[degree], knots[control.len()]);
    let span = find_span(knots, degree, control.len(), t);
    let mut work: Vec<Homogeneous> = (0..=degree)
        .map(|index| control[span - degree + index])
        .collect();
    for level in 1..=degree {
        for index in (level..=degree).rev() {
            let at = span - degree + index;
            let denominator = knots[at + degree + 1 - level] - knots[at];
            let alpha = if denominator > 0.0 {
                (t - knots[at]) / denominator
            } else {
                0.0
            };
            let (head, tail) = work.split_at_mut(index);
            for (slot, prev_val) in tail[0].iter_mut().zip(head[index - 1].iter()) {
                *slot = (1.0 - alpha) * *prev_val + alpha * *slot;
            }
        }
    }
    work[degree]
}

/// The degree-`degree` basis functions that are non-zero on `span`, evaluated at `t`.
fn basis_values(knots: &[f64], degree: usize, span: usize, t: f64) -> Vec<f64> {
    let mut values = vec![0.0; degree + 1];
    let mut left = vec![0.0; degree + 1];
    let mut right = vec![0.0; degree + 1];
    values[0] = 1.0;
    for level in 1..=degree {
        left[level] = t - knots[span + 1 - level];
        right[level] = knots[span + level] - t;
        let mut saved = 0.0;
        for index in 0..level {
            let denominator = right[index + 1] + left[level - index];
            let temp = if denominator == 0.0 {
                0.0
            } else {
                values[index] / denominator
            };
            values[index] = saved + right[index + 1] * temp;
            saved = left[level - index] * temp;
        }
        values[level] = saved;
    }
    values
}

/// One row of the collocation matrix: every basis function at `t`, in index order.
fn basis_row(knots: &[f64], degree: usize, count: usize, t: f64) -> Vec<f64> {
    let span = find_span(knots, degree, count, t);
    let values = basis_values(knots, degree, span, t);
    let mut row = vec![0.0; count];
    row[span - degree..=span].copy_from_slice(&values);
    row
}

/// The knot span containing `t`, as the index `k` with `U[k] <= t < U[k+1]`.
fn find_span(knots: &[f64], degree: usize, count: usize, t: f64) -> usize {
    if t >= knots[count] {
        return count - 1;
    }
    if t <= knots[degree] {
        return degree;
    }
    let (mut low, mut high) = (degree, count);
    let mut middle = (low + high) / 2;
    while t < knots[middle] || t >= knots[middle + 1] {
        if t < knots[middle] {
            high = middle;
        } else {
            low = middle;
        }
        middle = (low + high) / 2;
        if middle == low {
            break;
        }
    }
    middle
}

/// How often `value` appears in the knot vector.
/// How often `value` appears in the knot vector, counted by exact equality.
///
/// The count has to agree with `find_span`, which places a parameter after every knot it equals;
/// a tolerance here would claim repeats the span lookup cannot see and index past the net. Knots
/// are produced from one value, so a repeat is always a bit-for-bit repeat.
fn multiplicity(knots: &[f64], value: f64) -> usize {
    knots.iter().filter(|knot| **knot == value).count()
}

/// Whether a parameter is inside a domain with room on both sides.
///
/// The margin is the model's own knot clustering: two knots within `f64::EPSILON` of each other
/// are one knot to `NurbsSurface::validate`, so an insertion or split that close to an end would
/// produce a spline the model refuses.
fn strictly_inside(value: f64, low: f64, high: f64) -> bool {
    value.is_finite()
        && value > low
        && value < high
        && value - low > f64::EPSILON
        && high - value > f64::EPSILON
}

/// The Greville abscissae of a knot vector: one strictly increasing sample per basis function,
/// the parameter each control point is most closely attached to.
fn greville(knots: &[f64], degree: usize) -> Vec<f64> {
    let count = knots.len() - degree - 1;
    (0..count)
        .map(|index| {
            if degree == 0 {
                knots[index]
            } else {
                knots[index + 1..=index + degree].iter().sum::<f64>() / degree as f64
            }
        })
        .collect()
}

/// Solve `matrix · x = rhs` by Gaussian elimination with partial pivoting, on `columns` of the
/// right-hand side. `None` when the matrix has no pivot: the samples did not determine a net.
fn solve(
    mut matrix: Vec<Vec<f64>>,
    mut rhs: Vec<Homogeneous>,
    columns: usize,
) -> Option<Vec<Homogeneous>> {
    let size = matrix.len();
    if rhs.len() != size || size == 0 {
        return None;
    }
    for column in 0..size {
        let mut pivot = column;
        for row in column + 1..size {
            if matrix[row][column].abs() > matrix[pivot][column].abs() {
                pivot = row;
            }
        }
        if matrix[pivot][column].abs() <= f64::MIN_POSITIVE {
            return None;
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        let divisor = matrix[column][column];
        for row in column + 1..size {
            let factor = matrix[row][column] / divisor;
            if factor == 0.0 {
                continue;
            }
            let (m_head, m_tail) = matrix.split_at_mut(row);
            for (m_row, m_col) in m_tail[0].iter_mut().zip(m_head[column].iter()).skip(column) {
                *m_row -= factor * *m_col;
            }
            let (r_head, r_tail) = rhs.split_at_mut(row);
            for (r_row, r_col) in r_tail[0]
                .iter_mut()
                .zip(r_head[column].iter())
                .take(columns)
            {
                *r_row -= factor * *r_col;
            }
        }
    }
    for column in (0..size).rev() {
        let divisor = matrix[column][column];
        for entry in rhs[column].iter_mut().take(columns) {
            *entry /= divisor;
        }
        for row in 0..column {
            let factor = matrix[row][column];
            if factor == 0.0 {
                continue;
            }
            let (r_head, r_tail) = rhs.split_at_mut(column);
            for (r_row, r_col) in r_head[row].iter_mut().zip(r_tail[0].iter()).take(columns) {
                *r_row -= factor * *r_col;
            }
        }
    }
    Some(rhs)
}

fn zeros(rows: usize, columns: usize) -> Vec<Vec<Homogeneous>> {
    vec![vec![[0.0; 4]; columns]; rows]
}

fn transpose(net: &[Vec<Homogeneous>]) -> Vec<Vec<Homogeneous>> {
    (0..net[0].len())
        .map(|column| net.iter().map(|row| row[column]).collect())
        .collect()
}

fn xyz(point: Homogeneous) -> Vector3 {
    Vector3::new(point[0], point[1], point[2])
}

/// Detect whether a NURBS surface is an exact canonical analytic surface (`Plane`, `Cylinder`,
/// `Cone`, `Sphere`, or `Torus`) within `tol`, returning the fitted [`cadio_model::SurfaceDef`].
pub fn surface_to_canonic(surface: &NurbsSurface, tol: f64) -> Option<cadio_model::SurfaceDef> {
    if !tol.is_finite() || tol <= 0.0 || surface.validate().is_err() {
        return None;
    }
    let ([u0, u1], [v0, v1]) = surface.domain();
    if u1 <= u0 || v1 <= v0 {
        return None;
    }
    const GRID: usize = 9;
    let mut samples: Vec<SurfaceDerivatives2> = Vec::with_capacity(GRID * GRID);
    let mut min_pt = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max_pt = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for i in 0..GRID {
        let u = u0 + (u1 - u0) * i as f64 / (GRID - 1) as f64;
        for j in 0..GRID {
            let v = v0 + (v1 - v0) * j as f64 / (GRID - 1) as f64;
            let d2 = evaluate_surface_d2(surface, u, v);
            let p = d2.point;
            if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                return None;
            }
            min_pt = Point3::new(min_pt.x.min(p.x), min_pt.y.min(p.y), min_pt.z.min(p.z));
            max_pt = Point3::new(max_pt.x.max(p.x), max_pt.y.max(p.y), max_pt.z.max(p.z));
            if d2.normal.length() > 0.5 {
                samples.push(d2);
            }
        }
    }
    let diag = min_pt.distance(max_pt);
    if samples.len() < 9 || !diag.is_finite() || diag <= tol {
        return None;
    }

    // 1. Plane
    if let Some(plane) = try_fit_plane(&samples, tol, diag) {
        return Some(plane);
    }
    // 2. Sphere
    if let Some(sphere) = try_fit_sphere(&samples, tol) {
        return Some(sphere);
    }
    // 3. Cylinder
    if let Some(cylinder) = try_fit_cylinder(&samples, tol) {
        return Some(cylinder);
    }
    // 4. Cone
    if let Some(cone) = try_fit_cone(&samples, tol) {
        return Some(cone);
    }
    // 5. Torus
    try_fit_torus(&samples, tol)
}

fn mean_point(points: impl Iterator<Item = Point3>, count: usize) -> Point3 {
    let mut sum = Vector3::ZERO;
    for p in points {
        sum = sum + Vector3::from(p);
    }
    let s = sum * (1.0 / count as f64);
    Point3::new(s.x, s.y, s.z)
}

fn solve_3x3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let mut pivot = col;
        for row in (col + 1)..3 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() <= 1e-18 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let inv = 1.0 / a[col][col];
        for row in (col + 1)..3 {
            let factor = a[row][col] * inv;
            let (head, tail) = a.split_at_mut(row);
            for (dst, &src) in tail[0].iter_mut().zip(head[col].iter()).skip(col) {
                *dst -= factor * src;
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0; 3];
    for row in (0..3).rev() {
        let mut sum = b[row];
        for col in (row + 1)..3 {
            sum -= a[row][col] * x[col];
        }
        x[row] = sum / a[row][row];
    }
    Some(x)
}

fn try_fit_plane(
    samples: &[SurfaceDerivatives2],
    tol: f64,
    diag: f64,
) -> Option<cadio_model::SurfaceDef> {
    let mut n_sum = Vector3::ZERO;
    for s in samples {
        n_sum = n_sum + s.normal;
    }
    let n_bar = n_sum.normalized()?;
    let p0 = mean_point(samples.iter().map(|s| s.point), samples.len());
    let k_bound = (8.0 * tol / (diag * diag)).max(1e-6 / diag.max(1.0));
    for s in samples {
        if s.normal.dot(n_bar) < 0.99 {
            return None;
        }
        if (Vector3::from(s.point) - Vector3::from(p0))
            .dot(n_bar)
            .abs()
            > tol
        {
            return None;
        }
        if s.principal_curvatures[0].abs() > k_bound || s.principal_curvatures[1].abs() > k_bound {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::plane(p0, n_bar))
}

fn try_fit_sphere(samples: &[SurfaceDerivatives2], tol: f64) -> Option<cadio_model::SurfaceDef> {
    let mut k_sum = 0.0;
    for s in samples {
        let [k0, k1] = s.principal_curvatures;
        let km = 0.5 * (k0 + k1);
        if km.abs() <= 1e-12 || (k0 - k1).abs() > 0.05 * km.abs() {
            return None;
        }
        k_sum += km;
    }
    let k_mean = k_sum / samples.len() as f64;
    if k_mean.abs() <= 1e-12 {
        return None;
    }
    for s in samples {
        if (s.mean_curvature - k_mean).abs() > 0.05 * k_mean.abs() {
            return None;
        }
    }
    let centre = mean_point(
        samples.iter().map(|s| {
            let c = Vector3::from(s.point) + s.normal * (1.0 / k_mean);
            Point3::new(c.x, c.y, c.z)
        }),
        samples.len(),
    );
    let radius: f64 = samples
        .iter()
        .map(|s| s.point.distance(centre))
        .sum::<f64>()
        / samples.len() as f64;
    if !radius.is_finite() || radius <= tol {
        return None;
    }
    for s in samples {
        if (s.point.distance(centre) - radius).abs() > tol {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::sphere(centre, radius))
}

fn try_fit_cylinder(samples: &[SurfaceDerivatives2], tol: f64) -> Option<cadio_model::SurfaceDef> {
    let mut k_sum = 0.0;
    for s in samples {
        let [k0, k1] = s.principal_curvatures;
        let (k_small, k_big) = if k0.abs() <= k1.abs() {
            (k0, k1)
        } else {
            (k1, k0)
        };
        if k_big.abs() <= 1e-12 || k_small.abs() > 0.05 * k_big.abs() {
            return None;
        }
        k_sum += k_big;
    }
    let k_cyl = k_sum / samples.len() as f64;
    if k_cyl.abs() <= 1e-12 {
        return None;
    }
    let axis = smallest_eigenvector_of_vectors(samples.iter().map(|s| s.normal))?;
    let mut c_sum = Vector3::ZERO;
    for s in samples {
        if s.normal.dot(axis).abs() > 0.02 {
            return None;
        }
        let c_i = Vector3::from(s.point) + s.normal * (1.0 / k_cyl);
        let c_proj = c_i - axis * c_i.dot(axis);
        c_sum = c_sum + c_proj;
    }
    let c_perp = c_sum * (1.0 / samples.len() as f64);
    let p_mean = mean_point(samples.iter().map(|s| s.point), samples.len());
    let orig_v = c_perp + axis * Vector3::from(p_mean).dot(axis);
    let origin = Point3::new(orig_v.x, orig_v.y, orig_v.z);
    let radial_dist = |p: Point3| -> f64 {
        let off = Vector3::from(p) - Vector3::from(origin);
        (off - axis * off.dot(axis)).length()
    };
    let radius: f64 =
        samples.iter().map(|s| radial_dist(s.point)).sum::<f64>() / samples.len() as f64;
    if !radius.is_finite() || radius <= tol {
        return None;
    }
    for s in samples {
        if (radial_dist(s.point) - radius).abs() > tol {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::cylinder(origin, axis, radius))
}

fn try_fit_cone(samples: &[SurfaceDerivatives2], tol: f64) -> Option<cadio_model::SurfaceDef> {
    let mut n_mean = Vector3::ZERO;
    let mut h_min = f64::INFINITY;
    let mut h_max = f64::NEG_INFINITY;
    for s in samples {
        let h2 = s.mean_curvature * s.mean_curvature;
        if h2 > 1e-16 && s.gaussian_curvature.abs() > 0.05 * h2 {
            return None;
        }
        n_mean = n_mean + s.normal;
        h_min = h_min.min(s.mean_curvature);
        h_max = h_max.max(s.mean_curvature);
    }
    if (h_max - h_min).abs() <= 1e-9 * h_max.abs().max(1.0) {
        return None;
    }
    n_mean = n_mean * (1.0 / samples.len() as f64);
    let mut axis = smallest_eigenvector_of_vectors(samples.iter().map(|s| s.normal - n_mean))?;
    let cos_avg: f64 =
        samples.iter().map(|s| s.normal.dot(axis)).sum::<f64>() / samples.len() as f64;
    if cos_avg.abs() <= 1e-4 || cos_avg.abs() >= 1.0 - 1e-4 {
        return None;
    }
    for s in samples {
        if (s.normal.dot(axis) - cos_avg).abs() > 0.02 {
            return None;
        }
    }
    // Solve sum(n_i n_i^T) A = sum((n_i . p_i) n_i)
    let mut mat = [[0.0_f64; 3]; 3];
    let mut rhs = [0.0_f64; 3];
    for s in samples {
        let nv = [s.normal.x, s.normal.y, s.normal.z];
        let d = s.normal.dot(Vector3::from(s.point));
        for r in 0..3 {
            rhs[r] += d * nv[r];
            for c in 0..3 {
                mat[r][c] += nv[r] * nv[c];
            }
        }
    }
    let sol = solve_3x3(mat, rhs)?;
    let apex = Point3::new(sol[0], sol[1], sol[2]);
    if !apex.x.is_finite() || !apex.y.is_finite() || !apex.z.is_finite() {
        return None;
    }
    let along_mean: f64 = samples
        .iter()
        .map(|s| (Vector3::from(s.point) - Vector3::from(apex)).dot(axis))
        .sum::<f64>()
        / samples.len() as f64;
    if along_mean < 0.0 {
        axis = axis * -1.0;
    }
    let mut slope_sum = 0.0;
    let mut count = 0usize;
    for s in samples {
        let off = Vector3::from(s.point) - Vector3::from(apex);
        let along = off.dot(axis);
        if along.abs() <= tol {
            continue;
        }
        let radial = (off - axis * along).length();
        slope_sum += radial / along;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let slope = slope_sum / count as f64;
    if !slope.is_finite() || slope.abs() <= 1e-6 {
        return None;
    }
    for s in samples {
        let off = Vector3::from(s.point) - Vector3::from(apex);
        let along = off.dot(axis);
        let radial = (off - axis * along).length();
        if (radial - slope * along).abs() > tol {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::cone(apex, axis, slope))
}

fn try_fit_torus(samples: &[SurfaceDerivatives2], tol: f64) -> Option<cadio_model::SurfaceDef> {
    let mut k0s: Vec<f64> = samples.iter().map(|s| s.principal_curvatures[0]).collect();
    let mut k1s: Vec<f64> = samples.iter().map(|s| s.principal_curvatures[1]).collect();
    k0s.sort_by(f64::total_cmp);
    k1s.sort_by(f64::total_cmp);
    let candidates = [k0s[k0s.len() / 2], k1s[k1s.len() / 2]];
    let mut chosen_kv: Option<f64> = None;
    for cand in candidates {
        if cand.abs() <= 1e-12 {
            continue;
        }
        let ok = samples.iter().all(|s| {
            let [a, b] = s.principal_curvatures;
            (a - cand).abs().min((b - cand).abs()) <= 0.05 * cand.abs()
        });
        if ok {
            chosen_kv = Some(cand);
            break;
        }
    }
    let kv = chosen_kv?;
    let minor_radius = 1.0 / kv.abs();
    if !minor_radius.is_finite() || minor_radius <= tol {
        return None;
    }
    let centers: Vec<Point3> = samples
        .iter()
        .map(|s| {
            let c = Vector3::from(s.point) + s.normal * (1.0 / kv);
            Point3::new(c.x, c.y, c.z)
        })
        .collect();
    let c_mean = mean_point(centers.iter().copied(), centers.len());
    let axis = smallest_eigenvector_of_vectors(
        centers
            .iter()
            .map(|&c| Vector3::from(c) - Vector3::from(c_mean)),
    )?;
    let (e1, e2) = cadio_model::CurveDef::basis(axis);
    let mut mat = [[0.0_f64; 3]; 3];
    let mut rhs = [0.0_f64; 3];
    for &c in &centers {
        let d = Vector3::from(c) - Vector3::from(c_mean);
        let x = d.dot(e1);
        let y = d.dot(e2);
        let row = [2.0 * x, 2.0 * y, 1.0];
        let b = x * x + y * y;
        for r in 0..3 {
            rhs[r] += row[r] * b;
            for col in 0..3 {
                mat[r][col] += row[r] * row[col];
            }
        }
    }
    let sol = solve_3x3(mat, rhs)?;
    let cx = sol[0];
    let cy = sol[1];
    let major_r2 = cx * cx + cy * cy + sol[2];
    if !major_r2.is_finite() || major_r2 <= 0.0 {
        return None;
    }
    let major_radius = major_r2.sqrt();
    if major_radius <= tol {
        return None;
    }
    let centre = c_mean + e1 * cx + e2 * cy;
    for s in samples {
        let off = Vector3::from(s.point) - Vector3::from(centre);
        let along = off.dot(axis);
        let radial = (off - axis * along).length();
        let dist = ((radial - major_radius).powi(2) + along * along).sqrt();
        if (dist - minor_radius).abs() > tol {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::torus(
        centre,
        axis,
        major_radius,
        minor_radius,
    ))
}

/// Unit eigenvector corresponding to the smallest eigenvalue of `sum(v_i v_i^T)` via 3x3 Jacobi.
fn smallest_eigenvector_of_vectors(vectors: impl Iterator<Item = Vector3>) -> Option<Vector3> {
    let mut a = [[0.0_f64; 3]; 3];
    for v in vectors {
        let c = [v.x, v.y, v.z];
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += c[i] * c[j];
            }
        }
    }
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..24 {
        let mut p = 0;
        let mut q = 1;
        let mut max_off = a[0][1].abs();
        for (i, j) in [(0, 2), (1, 2)] {
            if a[i][j].abs() > max_off {
                max_off = a[i][j].abs();
                p = i;
                q = j;
            }
        }
        if max_off <= 1e-18 {
            break;
        }
        let tau = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = if tau >= 0.0 {
            1.0 / (tau + (1.0 + tau * tau).sqrt())
        } else {
            -1.0 / (-tau + (1.0 + tau * tau).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        let mut col_p = [0.0; 3];
        let mut col_q = [0.0; 3];
        for (r, row) in a.iter_mut().enumerate() {
            if r != p && r != q {
                let arp = row[p];
                let arq = row[q];
                row[p] = c * arp - s * arq;
                row[q] = s * arp + c * arq;
                col_p[r] = row[p];
                col_q[r] = row[q];
            }
        }
        a[p][..3].iter_mut().enumerate().for_each(|(r, val)| {
            if r != p && r != q {
                *val = col_p[r];
            }
        });
        a[q][..3].iter_mut().enumerate().for_each(|(r, val)| {
            if r != p && r != q {
                *val = col_q[r];
            }
        });
        for row in &mut v {
            let vrp = row[p];
            let vrq = row[q];
            row[p] = c * vrp - s * vrq;
            row[q] = s * vrp + c * vrq;
        }
    }
    let mut min_col = 0;
    if a[1][1] < a[min_col][min_col] {
        min_col = 1;
    }
    if a[2][2] < a[min_col][min_col] {
        min_col = 2;
    }
    Vector3::new(v[0][min_col], v[1][min_col], v[2][min_col]).normalized()
}
