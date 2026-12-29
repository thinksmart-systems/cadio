//! Evaluating a rational B-spline surface, and its two partial derivatives.
//!
//! The evaluator works in homogeneous coordinates and divides once: a rational surface is a
//! polynomial surface in `(w·x, w·y, w·z, w)`, so the point is `A/W` and a partial is
//! `(A' − S·W')/W`. A finite difference would give a normal that is only as good as its step,
//! and the tests hold the analytic cases to 1e-9.

pub(crate) mod fit;
mod projection;
mod region;
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{Point3, Vector3};
pub use projection::TrimProjection;
pub(crate) use region::{PolarRim, Region, polar_axis, region};

/// The knot spans a patch is smooth over.
///
/// Gauss-Legendre is exact for polynomials, and a spline is a *different* polynomial on each span: a rule
/// applied across a knot is a rule applied across a kink, and its answer is silently off by however much
/// the kink contributes. A patch with interior knots is therefore integrated span by span.
pub(crate) fn spans(knots: &[f64], low: f64, high: f64) -> Vec<(f64, f64)> {
    let mut interior: Vec<f64> = knots
        .iter()
        .copied()
        .filter(|knot| *knot > low && *knot < high)
        .collect();
    interior.sort_by(f64::total_cmp);
    interior.dedup();
    let mut spans = Vec::new();
    let mut start = low;
    for edge in interior {
        if edge > start {
            spans.push((start, edge));
            start = edge;
        }
    }
    if high > start {
        spans.push((start, high));
    }
    spans
}

/// Position-only evaluation at `(u, v)`, skipping derivative basis computation for coarse
/// projection grids and backtracking line-search checks.
pub(crate) fn evaluate_point(surface: &NurbsSurface, u: f64, v: f64) -> Point3 {
    let (u, v) = clamp_to_domain(surface, u, v);
    let span_u = find_span(&surface.knots_u, surface.degree_u, surface.control.len(), u);
    let span_v = find_span(
        &surface.knots_v,
        surface.degree_v,
        surface.control[0].len(),
        v,
    );
    let values_u = degree_basis(&surface.knots_u, surface.degree_u, span_u, u);
    let values_v = degree_basis(&surface.knots_v, surface.degree_v, span_v, v);
    let mut point = [0.0; 4];
    for (row, value_u) in values_u.as_slice().iter().enumerate() {
        let first = span_u - surface.degree_u + row;
        for (column, value_v) in values_v.as_slice().iter().enumerate() {
            let second = span_v - surface.degree_v + column;
            let weight = surface.weights[first][second];
            let control = surface.control[first][second];
            let product = value_u * value_v * weight;
            point[0] += control.x * product;
            point[1] += control.y * product;
            point[2] += control.z * product;
            point[3] += product;
        }
    }
    let w = point[3];
    Point3::new(point[0] / w, point[1] / w, point[2] / w)
}

/// The point at `(u, v)` and its two partial derivatives.
pub fn evaluate(surface: &NurbsSurface, u: f64, v: f64) -> (Point3, Vector3, Vector3) {
    let (u, v) = clamp_to_domain(surface, u, v);
    // The basis values are the non-zero functions of the **span**, not of the whole net: control
    // point `k` of the net belongs to basis function `k`, and the basis's own numbering starts at
    // `span - degree`. Reading `control[row]` with the local index was reading the first points of
    // the net whatever the parameter, which a single-span patch (the only kind with no interior
    // knot) never shows.
    let span_u = find_span(&surface.knots_u, surface.degree_u, surface.control.len(), u);
    let span_v = find_span(
        &surface.knots_v,
        surface.degree_v,
        surface.control[0].len(),
        v,
    );
    let (values_u, derivatives_u) =
        basis_with_derivatives(&surface.knots_u, surface.degree_u, span_u, u);
    let (values_v, derivatives_v) =
        basis_with_derivatives(&surface.knots_v, surface.degree_v, span_v, v);
    let values_u = values_u.as_slice();
    let derivatives_u = derivatives_u.as_slice();
    let values_v = values_v.as_slice();
    let derivatives_v = derivatives_v.as_slice();
    let mut point = [0.0; 4];
    let mut along_u = [0.0; 4];
    let mut along_v = [0.0; 4];
    for (row, value_u) in values_u.iter().enumerate() {
        let first = span_u - surface.degree_u + row;
        for (column, value_v) in values_v.iter().enumerate() {
            let second = span_v - surface.degree_v + column;
            let weight = surface.weights[first][second];
            let control = surface.control[first][second];
            let homogeneous = [
                control.x * weight,
                control.y * weight,
                control.z * weight,
                weight,
            ];
            let product = value_u * value_v;
            let du = derivatives_u[row] * value_v;
            let dv = value_u * derivatives_v[column];
            for axis in 0..4 {
                point[axis] += homogeneous[axis] * product;
                along_u[axis] += homogeneous[axis] * du;
                along_v[axis] += homogeneous[axis] * dv;
            }
        }
    }

    let w = point[3];
    let place = Point3::new(point[0] / w, point[1] / w, point[2] / w);
    let partial = |d: [f64; 4]| {
        Vector3::new(
            (d[0] - place.x * d[3]) / w,
            (d[1] - place.y * d[3]) / w,
            (d[2] - place.z * d[3]) / w,
        )
    };
    (place, partial(along_u), partial(along_v))
}

/// The parameter a point sits at on the surface, when one lands within `tolerance` of it.
///
/// Point inversion uses Newton iteration on the surface's own partial
/// derivatives, seeded by a coarse scan of the parameter domain, with
/// `tolerance` governing convergence and the surface's limits bounding the
/// search. `None` when no parameter lands within `tolerance`: a parameter that is not within the
/// stated distance is not an inversion, and reporting one would put a point off its own surface.
pub fn invert(surface: &NurbsSurface, point: Point3, tolerance: f64) -> Option<(f64, f64)> {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return None;
    }
    let ([u_low, u_high], [v_low, v_high]) = surface.domain();
    if u_high <= u_low || v_high <= v_low {
        return None;
    }
    let target = Vector3::from(point);
    // The coarse scan seeds Newton; a surface with a fold or a nearly parallel Jacobian can walk
    // away from the right patch, so the best few seeds are tried in order.
    const STEPS: usize = 8;
    let mut seeds: Vec<(f64, f64, f64)> = Vec::new();
    for i in 0..=STEPS {
        for j in 0..=STEPS {
            let u = u_low + (u_high - u_low) * i as f64 / STEPS as f64;
            let v = v_low + (v_high - v_low) * j as f64 / STEPS as f64;
            let (at, _, _) = evaluate(surface, u, v);
            seeds.push(((Vector3::from(at) - target).length(), u, v));
        }
    }
    seeds.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best: Option<(f64, f64, f64)> = None;
    for (distance, u, v) in seeds.into_iter().take(4) {
        if distance <= tolerance {
            return Some((u, v));
        }
        if let Some((distance, u, v)) = refine(surface, target, (u, v), tolerance)
            && best.is_none_or(|(closest, _, _)| distance < closest)
        {
            best = Some((distance, u, v));
        }
    }
    best.filter(|(distance, _, _)| *distance <= tolerance)
        .map(|(_, u, v)| (u, v))
}

/// Newton on the two partials, from one seed, bounded by the surface's own limits.
fn refine(
    surface: &NurbsSurface,
    target: Vector3,
    seed: (f64, f64),
    tolerance: f64,
) -> Option<(f64, f64, f64)> {
    let ([u_low, u_high], [v_low, v_high]) = surface.domain();
    let (mut u, mut v) = seed;
    for _ in 0..32 {
        let (at, along_u, along_v) = evaluate(surface, u, v);
        let residual = Vector3::from(at) - target;
        let distance = residual.length();
        if distance <= tolerance {
            return Some((distance, u, v));
        }
        let (a, b, c) = (
            along_u.dot(along_u),
            along_u.dot(along_v),
            along_v.dot(along_v),
        );
        let (p, q) = (-along_u.dot(residual), -along_v.dot(residual));
        let determinant = a * c - b * b;
        // A degenerate Jacobian is a point where the surface's parameterisation collapses; Newton
        // has nothing to solve there, so the seed is abandoned rather than nudged.
        if determinant.abs() <= 1e-18 {
            return None;
        }
        let step_u = (p * c - q * b) / determinant;
        let step_v = (a * q - b * p) / determinant;
        if !step_u.is_finite() || !step_v.is_finite() {
            return None;
        }
        // Clamp the Newton iterate to the surface's parameter domain.
        let next_u = (u + step_u).clamp(u_low, u_high);
        let next_v = (v + step_v).clamp(v_low, v_high);
        let moved = (next_u - u).abs().max((next_v - v).abs());
        (u, v) = (next_u, next_v);
        if moved <= 1e-15 {
            // Converged to a parameter whose point is still too far: not an inversion.
            return None;
        }
    }
    None
}

/// The unit normal, when the partials are not parallel.
pub fn normal(surface: &NurbsSurface, u: f64, v: f64) -> Option<Vector3> {
    // A pole has no azimuth tangent. Normalising round-off there can turn
    // an ordinary rigid placement into a false fold.
    let (us, vs) = surface.domain();
    for side in [0, 1] {
        if (u == us[side] && region::collapsed(surface, false, side))
            || (v == vs[side] && region::collapsed(surface, true, side))
        {
            return None;
        }
    }
    let (_, du, dv) = evaluate(surface, u, v);
    du.cross(dv).normalized()
}

/// If every control point of `ns` lies within `tol` of a single plane, return `(origin, normal)`
/// oriented to match the surface evaluation normal at `(u_mid, v_mid)`.
pub(crate) fn support_plane(ns: &NurbsSurface, tol: f64) -> Option<(Point3, Vector3)> {
    let ([u0, u1], [v0, v1]) = ns.domain();
    let u_mid = 0.5 * (u0 + u1);
    let v_mid = 0.5 * (v0 + v1);
    let mut sample_pts: Vec<Point3> = Vec::with_capacity(12);
    for iu in 0..4 {
        let u = u0 + (u1 - u0) * (iu as f64 / 4.0);
        for &v in &[v0, v_mid, v1] {
            sample_pts.push(evaluate(ns, u, v).0);
        }
    }
    let mut best_plane: Option<(f64, Point3, Vector3)> = None;
    for i in 0..sample_pts.len() {
        for j in (i + 1)..sample_pts.len() {
            for k in (j + 1)..sample_pts.len() {
                let cross = (sample_pts[j] - sample_pts[i]).cross(sample_pts[k] - sample_pts[i]);
                let area = cross.length();
                if area > 1e-12
                    && best_plane.is_none_or(|(ba, _, _)| area > ba)
                    && let Some(n) = cross.normalized()
                {
                    best_plane = Some((area, sample_pts[i], n));
                }
            }
        }
    }
    let (_, p0, mut plane_n) = best_plane?;
    let max_dev = ns
        .control
        .iter()
        .flatten()
        .map(|&cp| (cp - p0).dot(plane_n).abs())
        .fold(0.0_f64, f64::max);
    if max_dev > tol {
        return None;
    }
    let n_eval = normal(ns, u_mid, v_mid)?;
    if plane_n.dot(n_eval) < 0.0 {
        plane_n = plane_n * -1.0;
    }
    Some((p0, plane_n))
}

/// Keep a parameter inside the surface's own domain, so a caller at the seam gets the seam.
fn clamp_to_domain(surface: &NurbsSurface, u: f64, v: f64) -> (f64, f64) {
    let (domain_u, domain_v) = surface.domain();
    (
        u.clamp(domain_u[0], domain_u[1]),
        v.clamp(domain_v[0], domain_v[1]),
    )
}

/// (Span, start, half-width) for Gauss integration in native knot space.
/// A large ratio of active weights can squeeze most of the motion into a
/// fraction min/max of a span at either end. Halve towards both ends down
/// to that scale, bounded by the precision of the parameter. Ordinary spans
/// (including polynomial ones) still need just one panel.
pub(crate) fn integration_intervals(
    curve: &cadio_model::NurbsCurve,
) -> impl DoubleEndedIterator<Item = (usize, f64, f64)> + '_ {
    (curve.degree..curve.control.len()).flat_map(move |span| {
        let start = curve.knots[span];
        let end = curve.knots[span + 1];
        let weights = &curve.weights[span - curve.degree..=span];
        integration_panels(start, end, weight_ratio(weights.iter().copied()))
            .map(move |(a, half)| (span, a, half))
    })
}

pub(crate) fn weight_ratio(weights: impl Iterator<Item = f64>) -> f64 {
    let (min, max) = weights.fold((f64::INFINITY, 0_f64), |(min, max), w| {
        (min.min(w), max.max(w))
    });
    max / min
}

/// Subdivide at the same weight scale for a curve or a surface section.
pub(crate) fn integration_panels(
    start: f64,
    end: f64,
    ratio: f64,
) -> impl DoubleEndedIterator<Item = (f64, f64)> {
    let layers = ratio.log2().min(52.) as i32;
    let panels = 2 * layers + 1;
    let boundary = move |i: i32| {
        let distance = i.min(panels - i);
        let offset = if distance == 0 {
            0.
        } else {
            (end - start) * 2f64.powi(distance - layers - 2)
        };
        if i <= layers {
            start + offset
        } else {
            end - offset
        }
    };
    (0..panels).filter_map(move |i| {
        let a = boundary(i);
        let half = (boundary(i + 1) - a) * 0.5;
        (half > 0.).then_some((a, half))
    })
}

/// Position and tangent in the native knot parameter for a known nonempty span.
/// Evaluate just the active controls, even on a long composite spline.
pub(crate) fn position_and_derivative(
    curve: &cadio_model::NurbsCurve,
    span: usize,
    t: f64,
) -> (Vector3, Vector3) {
    let (values, derivatives) = basis_with_derivatives(&curve.knots, curve.degree, span, t);
    let (mut a, mut da, mut w, mut dw) = (Vector3::ZERO, Vector3::ZERO, 0., 0.);
    for (j, (&value, &derivative)) in values
        .as_slice()
        .iter()
        .zip(derivatives.as_slice())
        .enumerate()
    {
        let i = span - curve.degree + j;
        let weighted = Vector3::from(curve.control[i]) * curve.weights[i];
        a = a + weighted * value;
        da = da + weighted * derivative;
        w += curve.weights[i] * value;
        dw += curve.weights[i] * derivative;
    }
    let point = a * (1. / w);
    (point, (da - point * dw) * (1. / w))
}

const MAX_INLINE_DEGREE: usize = 16;

enum BasisBuf {
    Inline {
        data: [f64; MAX_INLINE_DEGREE + 1],
        len: usize,
    },
    Heap(Vec<f64>),
}

impl BasisBuf {
    fn zeros(len: usize) -> Self {
        if len <= MAX_INLINE_DEGREE + 1 {
            Self::Inline {
                data: [0.0; MAX_INLINE_DEGREE + 1],
                len,
            }
        } else {
            Self::Heap(vec![0.0; len])
        }
    }

    fn as_slice(&self) -> &[f64] {
        match self {
            Self::Inline { data, len } => &data[..*len],
            Self::Heap(values) => values,
        }
    }

    fn as_mut_slice(&mut self) -> &mut [f64] {
        match self {
            Self::Inline { data, len } => &mut data[..*len],
            Self::Heap(values) => values,
        }
    }
}

/// Basis values and first derivatives at `t`: `[value][j]` and `[derivative][j]`, one entry
/// per non-zero basis function on the span.
///
/// This is the standard triangular recurrence for the derivatives of a B-spline basis: the
/// derivative of degree `p` is a difference of two degree `p−1` functions over knot spans.
fn basis_with_derivatives(
    knots: &[f64],
    degree: usize,
    span: usize,
    t: f64,
) -> (BasisBuf, BasisBuf) {
    let values = degree_basis(knots, degree, span, t);
    let mut derivatives = BasisBuf::zeros(degree + 1);
    if degree > 0 {
        let lower = degree_basis(knots, degree - 1, span, t);
        let lower = lower.as_slice();
        let deriv = derivatives.as_mut_slice();
        for index in 0..=degree {
            let i = span - degree + index;
            // dN_{i,p} = p/(u_{i+p} - u_i) N_{i,p-1} - p/(u_{i+p+1} - u_{i+1}) N_{i+1,p-1},
            // and the lower-basis entry for N_{i,p-1} is `index - 1`, for N_{i+1,p-1} it is
            // `index` — the two indices are easy to swap, so they are named here.
            if index >= 1 {
                let denominator = knots[i + degree] - knots[i];
                if denominator > 0.0 {
                    deriv[index] += degree as f64 / denominator * lower[index - 1];
                }
            }
            if index < degree {
                let denominator = knots[i + degree + 1] - knots[i + 1];
                if denominator > 0.0 {
                    deriv[index] -= degree as f64 / denominator * lower[index];
                }
            }
        }
    }
    (values, derivatives)
}

/// The degree-`p` basis functions that are non-zero on the span containing `t`.
fn degree_basis(knots: &[f64], degree: usize, span: usize, t: f64) -> BasisBuf {
    let mut values = BasisBuf::zeros(degree + 1);
    let mut left = BasisBuf::zeros(degree + 1);
    let mut right = BasisBuf::zeros(degree + 1);
    let vals = values.as_mut_slice();
    let left = left.as_mut_slice();
    let right = right.as_mut_slice();
    vals[0] = 1.0;
    for j in 1..=degree {
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let denominator = right[r + 1] + left[j - r];
            let temp = if denominator == 0.0 {
                0.0
            } else {
                vals[r] / denominator
            };
            vals[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        vals[j] = saved;
    }
    values
}

/// The knot span containing `t`, clamped to the surface's own range.
fn find_span(knots: &[f64], degree: usize, count: usize, t: f64) -> usize {
    let last = count;
    if t >= knots[last] {
        return last - 1;
    }
    if t <= knots[degree] {
        return degree;
    }
    let mut low = degree;
    let mut high = last;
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

/// The share of a patch's parameter domain a loop covers: `1.0` when the loop traces the patch's
/// boundary, less when the face is trimmed, and `None` when a sample cannot be inverted into the
/// surface's parameters.
///
/// A free-form face is bounded by its outer loop, so the loop decides how much of the patch the face
/// is. Without this, a trimmed patch was measured as the whole patch — a silently wrong number.
pub fn loop_coverage(surface: &NurbsSurface, points: &[Point3], tolerance: f64) -> Option<f64> {
    if region::polar_rim(surface, points, tolerance).is_some() {
        return Some(1.);
    }
    parameter_coverage(surface, points, tolerance)
}

fn parameter_coverage(surface: &NurbsSurface, points: &[Point3], tolerance: f64) -> Option<f64> {
    if points.len() < 3 {
        return None;
    }
    let mut parameter = Vec::with_capacity(points.len());
    for point in points {
        parameter.push(invert(surface, *point, tolerance)?);
    }
    // Both visits to a seam invert to the same point. Follow the rim
    // continuously so the outgoing and returning sides bound a strip.
    let (u, v) = crate::surface_eval::spline_periods(surface);
    crate::classify::unwrap_rim(&mut parameter, u, v);
    // Shoelace, in the patch's own parameters.
    let mut area = 0.0;
    for index in 0..parameter.len() {
        let (u0, v0) = parameter[index];
        let (u1, v1) = parameter[(index + 1) % parameter.len()];
        area += u0 * v1 - u1 * v0;
    }
    let (domain_u, domain_v) = surface.domain();
    let patch = (domain_u[1] - domain_u[0]) * (domain_v[1] - domain_v[0]);
    (patch.abs() > 1e-12).then(|| (area / 2.0).abs() / patch)
}

/// Whether a patch folds through itself: sampled normals that turn against each other.
///
/// A sample whose normal does not exist says nothing about folding: at a pole the azimuth's own
/// partials vanish and the surface is still one point, not a fold. Such samples are skipped rather
/// than answered "folds", which refused every hemisphere for a singularity that has no area.
///
/// A control net that crosses itself makes the map non-injective, and a mesh of a folded patch
/// overlaps itself while still closing. Sampling is a statement about the surface, not about the
/// net: the check is where the surface is used, and the words say so.
pub fn folds(surface: &NurbsSurface) -> bool {
    let (domain_u, domain_v) = surface.domain();
    // Two distant normals can be opposite simply because the patch
    // turns. Include the knots so we compare local neighbours on long
    // walls while retaining the interior probes of a single span.
    let samples = |knots: &[f64], [lo, hi]: [f64; 2]| {
        let mut positions: Vec<_> = (0..=8)
            .map(|i| lo + (hi - lo) * f64::from(i) / 8.)
            .collect();
        positions.extend(knots.iter().copied().filter(|&t| t > lo && t < hi));
        positions.sort_by(f64::total_cmp);
        positions.dedup();
        positions
    };
    let vs = samples(&surface.knots_v, domain_v);
    let mut previous_row: Vec<Option<Vector3>> = Vec::new();
    for u in samples(&surface.knots_u, domain_u) {
        let row: Vec<_> = vs.iter().map(|&v| normal(surface, u, v)).collect();
        for pair in row.windows(2) {
            if let [Some(one), Some(other)] = pair
                && one.dot(*other) < 0.0
            {
                return true;
            }
        }
        for (one, other) in previous_row.iter().zip(&row) {
            if let (Some(one), Some(other)) = (one, other)
                && one.dot(*other) < 0.0
            {
                return true;
            }
        }
        previous_row = row;
    }
    false
}

/// The share of the patch's parameter box a loop states, when every coedge of it says its `(u, v)`.
pub(crate) fn stated_coverage(
    face: &cadio_model::Face,
    surface: &cadio_model::NurbsSurface,
) -> Option<f64> {
    let loop_ = face.outer_loop()?;
    // A coedge states the run of its own rim: its two ends are the samples the polygon is made of, and a
    // face built from a cut states exactly one run per segment.
    if loop_.coedges.is_empty() {
        return None;
    }
    let mut points: Vec<(f64, f64)> = Vec::new();
    for coedge in &loop_.coedges {
        // The polygon is the loop **as it is walked**, so a coedge that runs its rim backwards
        // contributes its samples backwards: reading them forwards would close the region with a
        // segment the loop never uses, and the area would be somebody else's.
        let reversed = coedge.sense == cadio_model::Sense::Reversed;
        match coedge.pcurve.as_ref()? {
            // A sampled rim states its samples as a degree-1 spline's control points, and the polygon is
            // those points — not the two ends of them.
            cadio_model::PCurve::Nurbs2(spline) if spline.degree == 1 => {
                let run: Vec<(f64, f64)> = spline
                    .control
                    .iter()
                    .map(|point| (point.x, point.y))
                    .collect();
                if reversed {
                    points.extend(run.into_iter().rev());
                } else {
                    points.extend(run);
                }
            }
            cadio_model::PCurve::Nurbs2(spline) => {
                // Endpoints alone can describe the entire parameter box
                // even though each trim bows into the patch.
                let [lo, hi] = spline.domain();
                let mut run = Vec::new();
                for (a, b) in spans(&spline.knots, lo, hi) {
                    for t in [a, (a + b) * 0.5] {
                        let p = spline.point_at((t - lo) / (hi - lo));
                        run.push((p.x, p.y));
                    }
                }
                let last = spline.point_at(1.);
                run.push((last.x, last.y));
                if reversed {
                    run.reverse();
                }
                points.extend(run);
            }
            _ => {
                for t in [0.0, 1.0] {
                    let point = coedge.pcurve_at(t)?;
                    points.push((point.x, point.y));
                }
            }
        }
    }
    let mut area = 0.0;
    for index in 0..points.len() {
        let (u0, v0) = points[index];
        let (u1, v1) = points[(index + 1) % points.len()];
        area += u0 * v1 - u1 * v0;
    }
    let (us, vs) = surface.domain();
    let box_ = (us[1] - us[0]) * (vs[1] - vs[0]);
    (box_.abs() > 1e-12).then(|| (area / 2.0).abs() / box_)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_point_matches_evaluate_on_high_degree_rational_surface() {
        // Degree-13 in u, degree-2 in v (representative of OCCT ThruSections loft surfaces).
        let deg_u = 13usize;
        let deg_v = 2usize;
        let nu = deg_u + 1;
        let nv = deg_v + 1;
        let mut control = Vec::with_capacity(nu);
        let mut weights = Vec::with_capacity(nu);
        for i in 0..nu {
            let mut row = Vec::with_capacity(nv);
            let mut wrow = Vec::with_capacity(nv);
            let u_frac = i as f64 / deg_u as f64;
            for j in 0..nv {
                let v_frac = j as f64 / deg_v as f64;
                row.push(Point3::new(
                    20.0 * u_frac,
                    10.0 * v_frac + 1.5 * (u_frac * std::f64::consts::PI).sin(),
                    3.0 * (u_frac * v_frac) + (2.0 * u_frac).cos(),
                ));
                wrow.push(1.0 + 0.25 * ((i + j) % 3) as f64);
            }
            control.push(row);
            weights.push(wrow);
        }
        let mut knots_u = vec![0.0; deg_u + 1];
        knots_u.extend(std::iter::repeat_n(1.0, deg_u + 1));
        let mut knots_v = vec![0.0; deg_v + 1];
        knots_v.extend(std::iter::repeat_n(1.0, deg_v + 1));
        let surf = NurbsSurface::new(deg_u, deg_v, control, weights, knots_u, knots_v)
            .expect("valid degree-13 rational surface");

        for iu in 0..=8 {
            for iv in 0..=4 {
                let u = iu as f64 / 8.0;
                let v = iv as f64 / 4.0;
                let (full_pt, _, _) = evaluate(&surf, u, v);
                let fast_pt = evaluate_point(&surf, u, v);
                assert!(
                    full_pt.distance(fast_pt) <= 1e-14,
                    "evaluate_point diverged at ({u}, {v}): {:?} vs {:?}",
                    fast_pt,
                    full_pt
                );
            }
        }
    }
}
