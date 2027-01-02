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
pub(crate) use projection::IsoVSlice;
pub use projection::TrimProjection;
pub(crate) use region::{
    PolarDisk, PolarRim, Region, collapsed, collapsed_side, is_full_collapsed_patch, polar_axis,
    region,
};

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

/// Zero-allocation rational B-spline curve position and first derivative with respect to
/// normalized parameter `u_norm ∈ [0, 1]`.
pub(crate) fn evaluate_curve_d1(curve: &cadio_model::NurbsCurve, u_norm: f64) -> (Point3, Vector3) {
    let n = curve.control.len();
    if n == 0 || curve.weights.len() != n || curve.knots.len() != n + curve.degree + 1 {
        return (Point3::default(), Vector3::ZERO);
    }
    let [low, high] = curve.domain();
    let span_len = high - low;
    let t = (low + span_len * u_norm).clamp(low, high);
    let span = find_span(&curve.knots, curve.degree, n, t);
    let (values, derivatives) = basis_with_derivatives(&curve.knots, curve.degree, span, t);
    let mut pt = [0.0; 4];
    let mut d1 = [0.0; 4];
    for (local, (&b, &db)) in values
        .as_slice()
        .iter()
        .zip(derivatives.as_slice().iter())
        .enumerate()
    {
        let idx = span - curve.degree + local;
        let w = curve.weights[idx];
        let c = curve.control[idx];
        let h = [c.x * w, c.y * w, c.z * w, w];
        for axis in 0..4 {
            pt[axis] += h[axis] * b;
            d1[axis] += h[axis] * db;
        }
    }
    let w = pt[3];
    if w == 0.0 || !w.is_finite() {
        return (Point3::default(), Vector3::ZERO);
    }
    let place = Point3::new(pt[0] / w, pt[1] / w, pt[2] / w);
    let deriv = Vector3::new(
        (d1[0] - place.x * d1[3]) / w,
        (d1[1] - place.y * d1[3]) / w,
        (d1[2] - place.z * d1[3]) / w,
    ) * span_len;
    (place, deriv)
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

pub(crate) fn projection_stations(low: f64, high: f64) -> [f64; 9] {
    std::array::from_fn(|i| {
        if i == 8 {
            high
        } else {
            low + (high - low) * (i as f64 / 8.)
        }
    })
}

/// Each collapsed boundary represents one point. Keep it available
/// for exact hits, without spending the whole Newton budget on copies
/// of the same singular station. Preserve distinct sheets elsewhere.
pub(crate) fn projection_grid<'a>(
    surface: &NurbsSurface,
    us: &'a [f64],
    vs: &'a [f64],
) -> impl Iterator<Item = (f64, f64)> + 'a {
    let (u_bounds, v_bounds) = surface.domain();
    let poles = |along_u, bounds: [f64; 2]| {
        [0, 1].map(|side| region::collapsed(surface, along_u, side).then_some(bounds[side]))
    };
    let u_poles = poles(false, u_bounds);
    let v_poles = poles(true, v_bounds);
    us.iter().enumerate().flat_map(move |(i, &u)| {
        vs.iter().enumerate().filter_map(move |(j, &v)| {
            let repeated =
                j > 0 && u_poles.contains(&Some(u)) || i > 0 && v_poles.contains(&Some(v));
            (!repeated).then_some((u, v))
        })
    })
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
    let tol_sq = tolerance * tolerance;
    let exact_tol = (1e-12 * (1.0 + target.length())).min(tolerance);

    // Tier 1: fast 9x9 uniform grid (`81` position evaluations) resolves almost all ordinary
    // NURBS queries in microseconds; Tier 2 adds knot-span stations only when Tier 1 misses
    // (e.g. multi-turn helices or high-span sharp leading edges).
    let mut best: Option<(f64, f64, f64)> = None;
    let try_grid = |us: &[f64],
                    vs: &[f64],
                    max_seeds: usize,
                    best: &mut Option<(f64, f64, f64)>|
     -> Option<(f64, f64)> {
        let mut seeds: Vec<(f64, f64, f64)> = Vec::with_capacity(us.len() * vs.len());
        for (u, v) in projection_grid(surface, us, vs) {
            let d = evaluate_point(surface, u, v) - point;
            seeds.push((d.dot(d), u, v));
        }
        seeds.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (dist_sq, u, v) in seeds.into_iter().take(max_seeds) {
            if dist_sq <= tol_sq {
                let distance = dist_sq.sqrt();
                if best.is_none_or(|(closest, _, _)| distance < closest) {
                    *best = Some((distance, u, v));
                }
                if distance <= exact_tol {
                    return Some((u, v));
                }
            }
            if let Some((distance, ru, rv)) = crate::surface_eval::refine_spline(
                surface,
                target,
                (u, v),
                (u_low, u_high),
                (v_low, v_high),
            ) && best.is_none_or(|(closest, _, _)| distance < closest)
            {
                *best = Some((distance, ru, rv));
                if distance <= exact_tol {
                    return Some((ru, rv));
                }
            }
        }
        best.filter(|(distance, _, _)| *distance <= tolerance)
            .map(|(_, u, v)| (u, v))
    };

    let fast_u = projection_stations(u_low, u_high);
    let fast_v = projection_stations(v_low, v_high);
    if let Some(found) = try_grid(&fast_u, &fast_v, 4, &mut best) {
        return Some(found);
    }

    let spans_u = spans(&surface.knots_u, u_low, u_high);
    let spans_v = spans(&surface.knots_v, v_low, v_high);
    if spans_u.len() <= 8 && spans_v.len() <= 8 {
        return None;
    }
    let stations = |[lo, hi]: [f64; 2], span_list: Vec<(f64, f64)>| -> Vec<f64> {
        let mut pts = Vec::with_capacity(span_list.len().min(64) + 10);
        pts.extend(projection_stations(lo, hi));
        if span_list.len() <= 32 {
            for (a, b) in span_list {
                pts.push(a);
                pts.push(0.5 * (a + b));
            }
        } else {
            let stride = (span_list.len() / 48).max(1);
            for (a, b) in span_list.into_iter().step_by(stride) {
                pts.push(0.5 * (a + b));
            }
        }
        pts.sort_by(f64::total_cmp);
        let eps = 1e-12 * (hi - lo).abs().max(1.0);
        pts.dedup_by(|a, b| (*a - *b).abs() <= eps);
        pts
    };
    let us = stations([u_low, u_high], spans_u);
    let vs = stations([v_low, v_high], spans_v);
    try_grid(&us, &vs, 6, &mut best)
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

/// Conservative oriented bounding box aligned with an orthonormal frame `(axes[0], axes[1], axes[2])`.
#[derive(Clone, Copy)]
pub(crate) struct ControlObb {
    pub(crate) origin: Point3,
    pub(crate) axes: [Vector3; 3],
    pub(crate) min: [f64; 3],
    pub(crate) max: [f64; 3],
}

/// Insert knot `t` into a 1D homogeneous B-spline curve until its multiplicity reaches `degree`
/// (Piegl & Tiller A5.1). Preserves the rational curve identically while splitting its control
/// polygon at `t` so sub-intervals have exact, non-overlapping convex hulls.
fn insert_knot_to_degree(
    knots: &mut Vec<f64>,
    rows: &mut Vec<Vec<[f64; 4]>>,
    degree: usize,
    t: f64,
) {
    let n = rows.len();
    if n <= degree || knots.len() != n + degree + 1 {
        return;
    }
    let lo = knots[degree];
    let hi = knots[n];
    let span = (hi - lo).abs();
    if span <= 0.0 || t <= lo + 1e-12 * span || t >= hi - 1e-12 * span {
        return;
    }
    // Snap to an existing knot within 1e-12 * span so we never create a degenerate zero-width span.
    let snap = 1e-12 * span;
    let t = knots
        .iter()
        .copied()
        .find(|&k| (k - t).abs() <= snap)
        .unwrap_or(t);
    let existing = knots.iter().filter(|&&k| k == t).count();
    let needed = degree.saturating_sub(existing);
    if needed == 0 {
        return;
    }
    let cols = rows[0].len();
    for _ in 0..needed {
        let cur_n = rows.len();
        let k = find_span(knots, degree, cur_n, t);
        let mut next_rows = Vec::with_capacity(cur_n + 1);
        for row in &rows[..=k - degree] {
            next_rows.push(row.clone());
        }
        for i in (k - degree + 1)..=k {
            let denom = knots[i + degree] - knots[i];
            let alpha = if denom > 0.0 {
                ((t - knots[i]) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let one_minus = 1.0 - alpha;
            let mut blended = Vec::with_capacity(cols);
            for j in 0..cols {
                let a = rows[i - 1][j];
                let b = rows[i][j];
                blended.push([
                    one_minus * a[0] + alpha * b[0],
                    one_minus * a[1] + alpha * b[1],
                    one_minus * a[2] + alpha * b[2],
                    one_minus * a[3] + alpha * b[3],
                ]);
            }
            next_rows.push(blended);
        }
        for row in &rows[k..] {
            next_rows.push(row.clone());
        }
        *rows = next_rows;
        knots.insert(k + 1, t);
    }
}

/// Produce an equivalent `NurbsSurface` with `u_splits` and `v_splits` inserted up to `C^0`
/// multiplicity (`degree_u` / `degree_v`) via exact homogeneous Boehm knot insertion.
///
/// Subpatch bounding volumes (`active_control_bounds` / `active_control_obb`) evaluated on the
/// refined surface remain 100% mathematically conservative while eliminating span leakage across
/// grid boundaries (e.g. single-span degree-1 ruled wings).
pub(crate) fn refine_for_grid(
    surface: &NurbsSurface,
    u_splits: &[f64],
    v_splits: &[f64],
) -> Option<NurbsSurface> {
    let n_u = surface.control.len();
    let n_v = surface.control.first().map_or(0, Vec::len);
    if n_u == 0
        || n_v == 0
        || surface.degree_u >= n_u
        || surface.degree_v >= n_v
        || surface.knots_u.len() != n_u + surface.degree_u + 1
        || surface.knots_v.len() != n_v + surface.degree_v + 1
        || surface.weights.len() != n_u
        || !surface
            .knots_u
            .windows(2)
            .all(|w| w[0].is_finite() && w[1].is_finite() && w[0] <= w[1])
        || !surface
            .knots_v
            .windows(2)
            .all(|w| w[0].is_finite() && w[1].is_finite() && w[0] <= w[1])
    {
        return None;
    }
    let mut hom: Vec<Vec<[f64; 4]>> = Vec::with_capacity(n_u);
    for i in 0..n_u {
        if surface.control[i].len() != n_v || surface.weights[i].len() != n_v {
            return None;
        }
        let mut row = Vec::with_capacity(n_v);
        for j in 0..n_v {
            let w = surface.weights[i][j];
            if !w.is_finite() || w <= 0.0 {
                return None;
            }
            let p = surface.control[i][j];
            row.push([p.x * w, p.y * w, p.z * w, w]);
        }
        hom.push(row);
    }

    let mut knots_u = surface.knots_u.clone();
    for &u in u_splits {
        insert_knot_to_degree(&mut knots_u, &mut hom, surface.degree_u, u);
    }

    // Transpose to refine along v with the same 1D routine, then transpose back.
    let cur_u = hom.len();
    let mut hom_t: Vec<Vec<[f64; 4]>> = (0..n_v)
        .map(|j| (0..cur_u).map(|i| hom[i][j]).collect())
        .collect();
    let mut knots_v = surface.knots_v.clone();
    for &v in v_splits {
        insert_knot_to_degree(&mut knots_v, &mut hom_t, surface.degree_v, v);
    }

    let final_v = hom_t.len();
    let mut control = Vec::with_capacity(cur_u);
    let mut weights = Vec::with_capacity(cur_u);
    for i in 0..cur_u {
        let mut c_row = Vec::with_capacity(final_v);
        let mut w_row = Vec::with_capacity(final_v);
        for row_v in &hom_t {
            let h = row_v[i];
            let w = h[3];
            if !w.is_finite() || w <= 0.0 {
                return None;
            }
            c_row.push(Point3::new(h[0] / w, h[1] / w, h[2] / w));
            w_row.push(w);
        }
        control.push(c_row);
        weights.push(w_row);
    }
    Some(NurbsSurface {
        degree_u: surface.degree_u,
        degree_v: surface.degree_v,
        control,
        weights,
        knots_u,
        knots_v,
    })
}

/// Active control-point index ranges `((i_lo, i_hi), (j_lo, j_hi))` whose basis support overlaps
/// the clamped `u_range × v_range`, verified to have valid knot vectors and strictly positive
/// finite weights so the NURBS convex-hull property holds unconditionally.
fn active_control_range(
    surface: &NurbsSurface,
    u_range: (f64, f64),
    v_range: (f64, f64),
) -> Option<((usize, usize), (usize, usize))> {
    let n_u = surface.control.len();
    let n_v = surface.control.first().map_or(0, Vec::len);
    if n_u == 0
        || n_v == 0
        || surface.degree_u >= n_u
        || surface.degree_v >= n_v
        || surface.knots_u.len() != n_u + surface.degree_u + 1
        || surface.knots_v.len() != n_v + surface.degree_v + 1
        || surface.weights.len() != n_u
        || !surface
            .knots_u
            .windows(2)
            .all(|w| w[0].is_finite() && w[1].is_finite() && w[0] <= w[1])
        || !surface
            .knots_v
            .windows(2)
            .all(|w| w[0].is_finite() && w[1].is_finite() && w[0] <= w[1])
    {
        return None;
    }
    let (dom_u, dom_v) = surface.domain();
    let (u_lo, u_hi) = (
        u_range.0.min(u_range.1).clamp(dom_u[0], dom_u[1]),
        u_range.0.max(u_range.1).clamp(dom_u[0], dom_u[1]),
    );
    let (v_lo, v_hi) = (
        v_range.0.min(v_range.1).clamp(dom_v[0], dom_v[1]),
        v_range.0.max(v_range.1).clamp(dom_v[0], dom_v[1]),
    );
    // When `t_hi > t_lo` lands on a knot of multiplicity <= degree, the last span strictly inside
    // `[t_lo, t_hi]` already bounds the continuous limit at `t_hi` without leaking into the next
    // subpatch. Only if a knot has discontinuous multiplicity > degree do we fall back to `find_span`.
    let span_hi_for = |knots: &[f64], degree: usize, count: usize, lo: f64, hi: f64| -> usize {
        if hi > lo
            && let Some(idx) = knots[degree..count].iter().rposition(|&k| k < hi)
        {
            let span = degree + idx;
            if knots.get(span + 1 + degree).copied() != Some(hi) {
                return span;
            }
        }
        find_span(knots, degree, count, hi)
    };
    let span_u_lo = find_span(&surface.knots_u, surface.degree_u, n_u, u_lo);
    let span_u_hi = span_hi_for(&surface.knots_u, surface.degree_u, n_u, u_lo, u_hi);
    let span_v_lo = find_span(&surface.knots_v, surface.degree_v, n_v, v_lo);
    let span_v_hi = span_hi_for(&surface.knots_v, surface.degree_v, n_v, v_lo, v_hi);
    let i_lo = span_u_lo.saturating_sub(surface.degree_u);
    let i_hi = span_u_hi.min(n_u - 1);
    let j_lo = span_v_lo.saturating_sub(surface.degree_v);
    let j_hi = span_v_hi.min(n_v - 1);
    for i in i_lo..=i_hi {
        if surface.control[i].len() != n_v || surface.weights[i].len() != n_v {
            return None;
        }
        for j in j_lo..=j_hi {
            let w = surface.weights[i][j];
            if !w.is_finite() || w <= 0.0 {
                return None;
            }
        }
    }
    Some(((i_lo, i_hi), (j_lo, j_hi)))
}

/// Conservative axis-aligned bounding box of `surface` over `u_range × v_range`.
///
/// Because `evaluate` clamps parameters into `surface.domain()` and rational B-splines with
/// positive weights satisfy the convex-hull property on every knot span, the box of all control
/// points whose basis support overlaps the clamped parameter rectangle strictly encloses every
/// surface point in that rectangle, including interior bulges between sampling stations.
pub(crate) fn active_control_bounds(
    surface: &NurbsSurface,
    u_range: (f64, f64),
    v_range: (f64, f64),
) -> Option<crate::spatial::Aabb3> {
    let ((i_lo, i_hi), (j_lo, j_hi)) = active_control_range(surface, u_range, v_range)?;
    let mut min = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for row in &surface.control[i_lo..=i_hi] {
        for pt in &row[j_lo..=j_hi] {
            min = Point3::new(min.x.min(pt.x), min.y.min(pt.y), min.z.min(pt.z));
            max = Point3::new(max.x.max(pt.x), max.y.max(pt.y), max.z.max(pt.z));
        }
    }
    min.x
        .is_finite()
        .then(|| crate::spatial::Aabb3::new(min, max))
}

/// Conservative oriented bounding box of `surface` over `u_range × v_range` in `axes`.
///
/// Every surface point is a convex combination of active control points, so projecting the active
/// control points onto any orthonormal frame yields a mathematically conservative tight slab.
pub(crate) fn active_control_obb(
    surface: &NurbsSurface,
    u_range: (f64, f64),
    v_range: (f64, f64),
    origin: Point3,
    axes: [Vector3; 3],
    pad: f64,
) -> Option<ControlObb> {
    let ((i_lo, i_hi), (j_lo, j_hi)) = active_control_range(surface, u_range, v_range)?;
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for row in &surface.control[i_lo..=i_hi] {
        for &pt in &row[j_lo..=j_hi] {
            let d = pt - origin;
            for k in 0..3 {
                let proj = d.dot(axes[k]);
                min[k] = min[k].min(proj);
                max[k] = max[k].max(proj);
            }
        }
    }
    if !min[0].is_finite() {
        return None;
    }
    for k in 0..3 {
        min[k] -= pad;
        max[k] += pad;
    }
    Some(ControlObb {
        origin,
        axes,
        min,
        max,
    })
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
/// Computes both the degree-`p` basis and the degree-`(p - 1)` basis in a single triangular
/// recurrence pass (Piegl & Tiller Algorithm A2.3), avoiding a second basis evaluation.
fn basis_with_derivatives(
    knots: &[f64],
    degree: usize,
    span: usize,
    t: f64,
) -> (BasisBuf, BasisBuf) {
    let mut values = BasisBuf::zeros(degree + 1);
    let mut derivatives = BasisBuf::zeros(degree + 1);
    if degree == 0 {
        values.as_mut_slice()[0] = 1.0;
        return (values, derivatives);
    }
    let mut left = BasisBuf::zeros(degree + 1);
    let mut right = BasisBuf::zeros(degree + 1);
    let mut lower = BasisBuf::zeros(degree);
    {
        let vals = values.as_mut_slice();
        let left = left.as_mut_slice();
        let right = right.as_mut_slice();
        let lower_slice = lower.as_mut_slice();
        vals[0] = 1.0;
        for j in 1..=degree {
            if j == degree {
                lower_slice[..degree].copy_from_slice(&vals[..degree]);
            }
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
    }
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

/// Whether a NURBS surface closes periodically along one parameter direction and collapses to
/// poles at both ends of the transverse direction (such as an ellipsoid or closed dome).
/// Returns `Some(true)` when closed in `u` with collapsed `v` ends, or `Some(false)` when closed
/// in `v` with collapsed `u` ends.
pub fn is_closed_polar_surface(surface: &NurbsSurface) -> Option<bool> {
    [true, false].into_iter().find(|&along_u| {
        crate::nurbs_intersect::closes_along(surface, along_u)
            && region::collapsed(surface, along_u, 0)
            && region::collapsed(surface, along_u, 1)
    })
}

/// Extract an exact rational B-spline iso-parameter curve from `surface`.
///
/// When `along_u` is `true`, fixes `v = fixed` and returns the curve varying in `u`;
/// when `along_u` is `false`, fixes `u = fixed` and returns the curve varying in `v`.
pub fn iso_curve(
    surface: &NurbsSurface,
    along_u: bool,
    fixed: f64,
) -> Option<cadio_model::NurbsCurve> {
    let n_u = surface.control.len();
    let n_v = surface.control.first().map_or(0, Vec::len);
    if n_u == 0 || n_v == 0 || !fixed.is_finite() {
        return None;
    }
    let ([u0, u1], [v0, v1]) = surface.domain();
    if along_u {
        let v = fixed.clamp(v0, v1);
        let span_v = find_span(&surface.knots_v, surface.degree_v, n_v, v);
        let basis_v = degree_basis(&surface.knots_v, surface.degree_v, span_v, v);
        let mut control = Vec::with_capacity(n_u);
        let mut weights = Vec::with_capacity(n_u);
        for i in 0..n_u {
            let mut hom = [0.0_f64; 4];
            for (col, &bv) in basis_v.as_slice().iter().enumerate() {
                let j = span_v - surface.degree_v + col;
                let w = surface.weights[i][j] * bv;
                let p = surface.control[i][j];
                hom[0] += p.x * w;
                hom[1] += p.y * w;
                hom[2] += p.z * w;
                hom[3] += w;
            }
            if !hom[3].is_finite() || hom[3] <= 0.0 {
                return None;
            }
            control.push(Point3::new(
                hom[0] / hom[3],
                hom[1] / hom[3],
                hom[2] / hom[3],
            ));
            weights.push(hom[3]);
        }
        cadio_model::NurbsCurve::new(surface.degree_u, control, weights, surface.knots_u.clone())
            .ok()
    } else {
        let u = fixed.clamp(u0, u1);
        let span_u = find_span(&surface.knots_u, surface.degree_u, n_u, u);
        let basis_u = degree_basis(&surface.knots_u, surface.degree_u, span_u, u);
        let mut control = Vec::with_capacity(n_v);
        let mut weights = Vec::with_capacity(n_v);
        for j in 0..n_v {
            let mut hom = [0.0_f64; 4];
            for (row, &bu) in basis_u.as_slice().iter().enumerate() {
                let i = span_u - surface.degree_u + row;
                let w = surface.weights[i][j] * bu;
                let p = surface.control[i][j];
                hom[0] += p.x * w;
                hom[1] += p.y * w;
                hom[2] += p.z * w;
                hom[3] += w;
            }
            if !hom[3].is_finite() || hom[3] <= 0.0 {
                return None;
            }
            control.push(Point3::new(
                hom[0] / hom[3],
                hom[1] / hom[3],
                hom[2] / hom[3],
            ));
            weights.push(hom[3]);
        }
        cadio_model::NurbsCurve::new(surface.degree_v, control, weights, surface.knots_v.clone())
            .ok()
    }
}

fn parameter_coverage(surface: &NurbsSurface, points: &[Point3], tolerance: f64) -> Option<f64> {
    if points.len() < 3 {
        return None;
    }
    let ([u_low, u_high], [v_low, v_high]) = surface.domain();
    let mut parameter = Vec::with_capacity(points.len());
    let mut prev_uv: Option<(f64, f64)> = None;
    for &point in points {
        let uv = prev_uv
            .and_then(|seed| {
                crate::surface_eval::refine_spline(
                    surface,
                    Vector3::from(point),
                    seed,
                    (u_low, u_high),
                    (v_low, v_high),
                )
                .filter(|(dist, _, _)| *dist <= tolerance)
                .map(|(_, u, v)| (u, v))
            })
            .or_else(|| invert(surface, point, tolerance))?;
        prev_uv = Some(uv);
        parameter.push(uv);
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
    fn polar_fan_distinguishes_smooth_arc_joins_from_ends_of_creases() {
        use std::f64::consts::FRAC_1_SQRT_2 as W;
        // Longitude runs along v, with the pole at u=0. The equator
        // consists of four circular arcs meeting at double knots.
        let ring = |z| {
            [
                (1., 0.),
                (1., 1.),
                (0., 1.),
                (-1., 1.),
                (-1., 0.),
                (-1., -1.),
                (0., -1.),
                (1., -1.),
                (1., 0.),
            ]
            .map(|(x, y)| Point3::new(2. * x, 2. * y, z))
            .to_vec()
        };
        let cap = NurbsSurface::new(
            2,
            2,
            vec![vec![Point3::new(0., 0., 1.); 9], ring(1.), ring(0.)],
            vec![vec![1., W, 1., W, 1., W, 1., W, 1.]; 3],
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4., 4.],
        )
        .unwrap();
        let fan = |surface: &NurbsSurface| {
            PolarDisk::new(surface, cadio_model::Sense::Forward)
                .unwrap()
                .needs_radial_fan(surface, 1e-8)
        };
        assert!(!fan(&cap));
        assert!(!fan(
            &crate::nurbs_ops::insert_surface_knot_v(&cap, 0.4, 1).unwrap()
        ));
        let mut cone = cap.clone();
        for p in &mut cone.control[1] {
            p.z = 0.5;
        }
        assert!(fan(&cone));
        // Keep the row beside the pole smooth. Break just the seam,
        // then just one interior join, on the outermost row.
        for indices in [&[0, 8][..], &[4]] {
            let mut creased = cap.clone();
            // The two 2 mm control legs separate by twice the offset.
            for (offset, sharp) in [(5e-9, false), (0.2, true)] {
                for &i in indices {
                    creased.control[2][i].z = offset;
                }
                assert_eq!(fan(&creased), sharp);
            }
        }
    }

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

    #[test]
    #[allow(clippy::expect_used, reason = "unit test assertions")]
    fn single_pass_basis_with_derivatives_matches_finite_differences() {
        for degree in 1..=5 {
            let n = degree + 3;
            let mut knots = vec![0.0; degree + 1];
            for k in 1..(n - degree) {
                knots.push(k as f64 / (n - degree) as f64);
            }
            knots.extend(std::iter::repeat_n(1.0, degree + 1));
            let mut control = Vec::with_capacity(n);
            let mut weights = Vec::with_capacity(n);
            for i in 0..n {
                let mut row = Vec::with_capacity(3);
                let mut wrow = Vec::with_capacity(3);
                for j in 0..3 {
                    let u = i as f64 / (n - 1) as f64;
                    let v = j as f64 / 2.0;
                    row.push(Point3::new(
                        10.0 * u,
                        6.0 * v + (u * 2.5).sin(),
                        2.0 * u * v + (u * 3.0).cos(),
                    ));
                    wrow.push(1.0 + 0.3 * ((i + j) % 3) as f64);
                }
                control.push(row);
                weights.push(wrow);
            }
            let knots_v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            let surf = NurbsSurface::new(degree, 2, control, weights, knots, knots_v)
                .expect("valid rational surface");
            let h = 1e-6;
            for &u in &[0.13, 0.41, 0.77] {
                for &v in &[0.25, 0.65] {
                    let (_, du, dv) = evaluate(&surf, u, v);
                    let du_fd = (evaluate_point(&surf, u + h, v) - evaluate_point(&surf, u - h, v))
                        * (0.5 / h);
                    let dv_fd = (evaluate_point(&surf, u, v + h) - evaluate_point(&surf, u, v - h))
                        * (0.5 / h);
                    assert!(
                        (du - du_fd).length() < 1e-5,
                        "deg={degree} du mismatch at ({u},{v}): {du:?} vs {du_fd:?}"
                    );
                    assert!(
                        (dv - dv_fd).length() < 1e-5,
                        "deg={degree} dv mismatch at ({u},{v}): {dv:?} vs {dv_fd:?}"
                    );
                }
            }
        }
    }

    #[test]
    #[allow(clippy::expect_used, reason = "unit test assertions")]
    fn collapsed_side_and_full_collapsed_patch_cover_all_four_sides() {
        // Build a smooth non-periodic 3-sided bicubic patch collapsed along `(along_u, side)`.
        let make_patch = |along_u: bool, side: usize| -> NurbsSurface {
            let p0 = Point3::new(0.0, 0.0, 0.0);
            let p1 = Point3::new(10.0, 0.0, 0.0);
            let pole = Point3::new(5.0, 10.0, 2.0);
            let mut net = vec![vec![Point3::new(0.0, 0.0, 0.0); 4]; 4];
            for r in 0..4 {
                let fr = r as f64 / 3.0; // 0 = base, 1 = pole
                for c in 0..4 {
                    let fc = c as f64 / 3.0;
                    let base_x = p0.x + (p1.x - p0.x) * fc;
                    let base_y = p0.y + (p1.y - p0.y) * fc;
                    let base_z = 1.5 * (fc * std::f64::consts::PI).sin();
                    let pt = Point3::new(
                        base_x + (pole.x - base_x) * fr,
                        base_y + (pole.y - base_y) * fr,
                        base_z + (pole.z - base_z) * fr + 1.0 * fr * (1.0 - fr),
                    );
                    let trans = if side == 1 { r } else { 3 - r };
                    let (iu, iv) = if along_u { (c, trans) } else { (trans, c) };
                    net[iu][iv] = pt;
                }
            }
            let weights = vec![vec![1.0; 4]; 4];
            let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
            NurbsSurface::new(3, 3, net, weights, knots.clone(), knots).expect("valid patch")
        };

        for (along_u, side) in [(true, 0), (true, 1), (false, 0), (false, 1)] {
            let surf = make_patch(along_u, side);
            assert_eq!(collapsed_side(&surf), Some((along_u, side)));

            // Sample full 3-sided boundary ring along base -> side1 -> pole -> side0.
            let r_base = if side == 0 { 1.0 } else { 0.0 };
            let r_pole = if side == 0 { 0.0 } else { 1.0 };
            let eval_cr = |col: f64, row: f64| {
                if along_u {
                    evaluate_point(&surf, col, row)
                } else {
                    evaluate_point(&surf, row, col)
                }
            };
            let mut ring = Vec::new();
            for k in 0..8 {
                ring.push(eval_cr(k as f64 / 8.0, r_base));
            }
            for k in 0..8 {
                let row = r_base + (r_pole - r_base) * (k as f64 / 8.0);
                ring.push(eval_cr(1.0, row));
            }
            ring.push(eval_cr(0.0, r_pole));
            for k in 1..8 {
                let row = r_pole + (r_base - r_pole) * (k as f64 / 8.0);
                ring.push(eval_cr(0.0, row));
            }
            assert_eq!(
                is_full_collapsed_patch(&surf, &ring, 1e-6),
                Some((along_u, side)),
                "full collapsed patch must be recognized for ({along_u}, {side})"
            );

            // A trimmed boundary cutting through the patch interior must be rejected.
            let mut trimmed = ring.clone();
            trimmed[4] = eval_cr(0.5, 0.5);
            assert_eq!(
                is_full_collapsed_patch(&surf, &trimmed, 1e-6),
                None,
                "interior trim cut must not classify as full collapsed patch"
            );
        }
    }

    #[test]
    #[allow(clippy::expect_used, reason = "unit test assertions")]
    fn invert_tier2_recovers_high_span_helical_surface() {
        // Multi-turn helical ribbon (degree 1 in u, degree 2 in v, 60 control rows along v):
        // a 9x9 coarse grid jumps across turns, so Tier-2 knot-span stations must converge.
        let nv = 60usize;
        let deg_v = 2usize;
        let mut control = vec![Vec::with_capacity(nv), Vec::with_capacity(nv)];
        let weights = vec![vec![1.0; nv], vec![1.0; nv]];
        for j in 0..nv {
            let t = j as f64 / (nv - 1) as f64;
            let theta = 5.0 * std::f64::consts::TAU * t;
            let z = 10.0 * t;
            control[0].push(Point3::new(4.0 * theta.cos(), 4.0 * theta.sin(), z));
            control[1].push(Point3::new(6.0 * theta.cos(), 6.0 * theta.sin(), z + 0.2));
        }
        let knots_u = vec![0.0, 0.0, 1.0, 1.0];
        let mut knots_v = vec![0.0; deg_v + 1];
        let interior = nv - deg_v - 1;
        for k in 1..=interior {
            knots_v.push(k as f64 / (interior + 1) as f64);
        }
        knots_v.extend(std::iter::repeat_n(1.0, deg_v + 1));
        let helix =
            NurbsSurface::new(1, deg_v, control, weights, knots_u, knots_v).expect("valid helix");
        for &(u, v) in &[(0.35, 0.17), (0.72, 0.53), (0.15, 0.89)] {
            let pt = evaluate_point(&helix, u, v);
            let (iu, iv) = invert(&helix, pt, 1e-6).expect("helix point must invert");
            let back = evaluate_point(&helix, iu, iv);
            assert!(
                back.distance(pt) <= 1e-6,
                "inverted ({iu}, {iv}) missed target by {}",
                back.distance(pt)
            );
        }
    }
}
