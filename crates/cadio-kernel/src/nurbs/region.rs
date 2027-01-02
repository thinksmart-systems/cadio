//! A disk has one physical rim even though its parameter rectangle has four sides.

use super::{NurbsSurface, Point3, evaluate, invert};
use cadio_model::Face;

pub(crate) enum Region {
    Full,
    Polar(PolarRim),
    Trimmed,
}

pub(crate) struct PolarRim {
    pub along_u: bool,
    pub angles: Vec<f64>,
    pub rim: f64,
    pub pole: f64,
    pub forward: bool,
}

impl PolarRim {
    pub fn uv(&self, angle: f64, radial: f64) -> (f64, f64) {
        if self.along_u {
            (angle, radial)
        } else {
            (radial, angle)
        }
    }
}

/// Only a clamped end interpolates its boundary control row.
pub(crate) fn collapsed(surface: &NurbsSurface, along_u: bool, side: usize) -> bool {
    let (knots, degree) = if along_u {
        (&surface.knots_v, surface.degree_v)
    } else {
        (&surface.knots_u, surface.degree_u)
    };
    let clamped = if degree <= 1 {
        true
    } else if side == 0 {
        knots[1] == knots[degree]
    } else {
        knots[knots.len() - 2] == knots[knots.len() - 1 - degree]
    };
    if !clamped {
        return false;
    }
    let net = &surface.control;
    let (rows, cols) = (net.len(), net[0].len());
    let at = |i: usize| {
        if along_u {
            net[i][side * (cols - 1)]
        } else {
            net[side * (rows - 1)][i]
        }
    };
    let count = if along_u { rows } else { cols };
    (1..count).all(|i| at(i).distance(at(0)) <= 1e-9)
}

/// Return `(along_u, side)` when the patch has a single collapsed boundary side:
/// - `along_u == true`: `v = domain_v[side]` collapses to one point across all `u`.
/// - `along_u == false`: `u = domain_u[side]` collapses to one point across all `v`.
pub(crate) fn collapsed_side(surface: &NurbsSurface) -> Option<(bool, usize)> {
    let mut found = None;
    for along_u in [true, false] {
        for side in [0, 1] {
            if collapsed(surface, along_u, side) {
                if found.is_some() {
                    return None;
                }
                found = Some((along_u, side));
            }
        }
    }
    found
}

/// Project one 3D point onto a single iso-curve of `surface` (`along_u == true` holds `v = fixed`,
/// `along_u == false` holds `u = fixed`), returning `(parameter, distance)`.
fn project_onto_iso_curve(
    surface: &NurbsSurface,
    along_u: bool,
    fixed: f64,
    point: Point3,
) -> (f64, f64) {
    let ([u0, u1], [v0, v1]) = surface.domain();
    let ([lo, hi], knots) = if along_u {
        ([u0, u1], &surface.knots_u)
    } else {
        ([v0, v1], &surface.knots_v)
    };
    let mut samples = Vec::with_capacity(24);
    for i in 0..=8 {
        samples.push(lo + (hi - lo) * (i as f64 / 8.0));
    }
    for (a, b) in super::spans(knots, lo, hi) {
        samples.push(a);
        samples.push(0.5 * (a + b));
    }
    samples.sort_by(f64::total_cmp);
    let span = (hi - lo).abs().max(1.0);
    samples.dedup_by(|a, b| (*a - *b).abs() <= 1e-12 * span);

    let eval_pt = |t: f64| {
        if along_u {
            super::evaluate_point(surface, t, fixed)
        } else {
            super::evaluate_point(surface, fixed, t)
        }
    };
    let mut best_t = lo;
    let mut best_d2 = f64::INFINITY;
    let mut prev_t = samples[0];
    let mut prev_p = eval_pt(prev_t);
    for &curr_t in &samples[1..] {
        let curr_p = eval_pt(curr_t);
        let ab = curr_p - prev_p;
        let len_sq = ab.dot(ab);
        let f = if len_sq <= 1e-24 {
            0.0
        } else {
            ((point - prev_p).dot(ab) / len_sq).clamp(0.0, 1.0)
        };
        let proj = prev_p + ab * f;
        let diff = point - proj;
        let d2 = diff.dot(diff);
        if d2 < best_d2 {
            best_d2 = d2;
            best_t = prev_t + f * (curr_t - prev_t);
        }
        prev_t = curr_t;
        prev_p = curr_p;
    }

    let mut t = best_t;
    for _ in 0..8 {
        let (q, deriv) = if along_u {
            let (q, du, _) = evaluate(surface, t, fixed);
            (q, du)
        } else {
            let (q, _, dv) = evaluate(surface, fixed, t);
            (q, dv)
        };
        let denom = deriv.dot(deriv);
        if denom <= 1e-24 {
            break;
        }
        let step = (point - q).dot(deriv) / denom;
        let next = (t + step).clamp(lo, hi);
        let moved = (next - t).abs();
        t = next;
        if moved <= 1e-12 * span {
            break;
        }
    }
    let dist = eval_pt(t).distance(point);
    (t, dist)
}

/// Extract the cyclic vertex chain along `ring` from index `from` to index `to` (inclusive) without
/// passing through `avoid`.
fn cyclic_arc(ring: &[Point3], from: usize, to: usize, avoid: usize) -> Vec<Point3> {
    let n = ring.len();
    let step_fwd = (to + n - from) % n;
    let avoid_fwd = (avoid + n - from) % n;
    let mut out = Vec::new();
    if avoid_fwd > step_fwd {
        for k in 0..=step_fwd {
            out.push(ring[(from + k) % n]);
        }
    } else {
        let step_bwd = (from + n - to) % n;
        for k in 0..=step_bwd {
            out.push(ring[(from + n - k) % n]);
        }
    }
    out
}

/// Check whether a non-periodic single-collapsed-side NURBS patch's outer boundary ring covers
/// the entire 3-sided boundary of its `[u0, u1] x [v0, v1]` domain (i.e. all 3 non-collapsed
/// boundary iso-curves plus the collapsed pole, with no interior trim cuts).
pub(crate) fn is_full_collapsed_patch(
    surface: &NurbsSurface,
    points: &[Point3],
    tolerance: f64,
) -> Option<(bool, usize)> {
    if points.len() < 3 || !tolerance.is_finite() || tolerance <= 0.0 {
        return None;
    }
    if crate::nurbs_intersect::closes_along(surface, true)
        || crate::nurbs_intersect::closes_along(surface, false)
    {
        return None;
    }
    let (along_u, side) = collapsed_side(surface)?;
    let (us, vs) = surface.domain();
    let (col_dom, row_dom) = if along_u { (us, vs) } else { (vs, us) };
    let r_base = row_dom[1 - side];
    let r_pole = row_dom[side];
    let eval_cr = |col: f64, row: f64| {
        if along_u {
            super::evaluate_point(surface, col, row)
        } else {
            super::evaluate_point(surface, row, col)
        }
    };
    let c0_pt = eval_cr(col_dom[0], r_base);
    let c1_pt = eval_cr(col_dom[1], r_base);
    let pole_pt = eval_cr(col_dom[0], r_pole);
    let corner_sep = (2.0 * tolerance).max(1e-9);
    if c0_pt.distance(c1_pt) <= corner_sep
        || c0_pt.distance(pole_pt) <= corner_sep
        || c1_pt.distance(pole_pt) <= corner_sep
    {
        return None;
    }

    // Match the 3 distinct corner vertices in `points` within `tolerance`.
    let mut assigned = [usize::MAX; 3];
    for (slot, target) in [c0_pt, c1_pt, pole_pt].into_iter().enumerate() {
        let (idx, dist) = points
            .iter()
            .enumerate()
            .filter(|(i, _)| !assigned[..slot].contains(i))
            .map(|(i, p)| (i, p.distance(target)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        if dist > tolerance {
            return None;
        }
        assigned[slot] = idx;
    }
    let [idx_c0, idx_c1, idx_pole] = assigned;

    // Verify each of the 3 cyclic boundary arcs stays on its corresponding iso-curve and moves
    // monotonically across the full parameter range.
    let verify_arc =
        |arc: &[Point3], iso_along_u: bool, fixed: f64, t_start: f64, t_end: f64| -> bool {
            if arc.len() < 2 {
                return false;
            }
            let dir = (t_end - t_start).signum();
            let span = (t_end - t_start).abs();
            let slack = (1e-4 * span).max(1e-9);
            let mut prev_t = t_start;
            for &p in arc {
                let (t, dist) = project_onto_iso_curve(surface, iso_along_u, fixed, p);
                if dist > tolerance {
                    return false;
                }
                if (t - prev_t) * dir < -slack {
                    return false;
                }
                prev_t = t;
            }
            if (prev_t - t_end).abs() > (1e-2 * span).max(1e-6) {
                return false;
            }
            // Guard against a 2-point straight chord cutting across a curved boundary iso-curve.
            if arc.len() == 2 {
                let mid = Point3::new(
                    0.5 * (arc[0].x + arc[1].x),
                    0.5 * (arc[0].y + arc[1].y),
                    0.5 * (arc[0].z + arc[1].z),
                );
                let (_, mid_dist) = project_onto_iso_curve(surface, iso_along_u, fixed, mid);
                if mid_dist > tolerance {
                    return false;
                }
            }
            true
        };

    let arc_base = cyclic_arc(points, idx_c0, idx_c1, idx_pole);
    let arc_0 = cyclic_arc(points, idx_c0, idx_pole, idx_c1);
    let arc_1 = cyclic_arc(points, idx_c1, idx_pole, idx_c0);

    if verify_arc(&arc_base, along_u, r_base, col_dom[0], col_dom[1])
        && verify_arc(&arc_0, !along_u, col_dom[0], r_base, r_pole)
        && verify_arc(&arc_1, !along_u, col_dom[1], r_base, r_pole)
    {
        Some((along_u, side))
    } else {
        None
    }
}

/// Return the periodic coordinate and the unique collapsed end of its
/// transverse coordinate. A patch with two poles needs an explicit side.
pub(crate) fn polar_axis(surface: &NurbsSurface) -> Option<(bool, usize)> {
    [true, false].into_iter().find_map(|along_u| {
        let side = match (
            collapsed(surface, along_u, 0),
            collapsed(surface, along_u, 1),
        ) {
            (true, false) => 0,
            (false, true) => 1,
            _ => return None,
        };
        crate::nurbs_intersect::closes_along(surface, along_u).then_some((along_u, side))
    })
}

/// A singly collapsed patch has a disk chart. All longitudes at the
/// pole coincide, even if a boundary starts or ends there. Positive
/// winding in the disk follows the oriented face.
pub(crate) struct PolarDisk {
    // Native knot and cumulative fraction of the outer rim.
    rim: Vec<(f64, f64)>,
    along_u: bool,
    period: f64,
    start: f64,
    apex: f64,
    span: f64,
    turn: f64,
}

impl PolarDisk {
    pub fn new(surface: &NurbsSurface, sense: cadio_model::Sense) -> Option<Self> {
        use std::f64::consts::TAU;
        let (along_u, pole) = polar_axis(surface)?;
        let (u, v) = surface.domain();
        let ([start, end], radial, sense) = if along_u {
            (u, v, sense)
        } else {
            (v, u, sense.flipped())
        };
        let apex = radial[pole];
        let span = radial[1 - pole] - apex;
        let turn = if (pole == 1) == (sense == cadio_model::Sense::Forward) {
            TAU
        } else {
            -TAU
        };
        // A short knot span can sweep an entire quadrant. Estimate its
        // share of the disk with two chords of the uncollapsed rim. Use
        // the same monotone map to place the boundary and lift the mesh.
        let knots = if along_u {
            &surface.knots_u
        } else {
            &surface.knots_v
        };
        let at = |t| {
            let r = radial[1 - pole];
            if along_u {
                evaluate(surface, t, r).0
            } else {
                evaluate(surface, r, t).0
            }
        };
        let mut rim = vec![(start, 0.)];
        let mut distance = 0.;
        let mut point = at(start);
        for (a, b) in super::spans(knots, start, end) {
            let mid = at(a.midpoint(b));
            let next = at(b);
            distance += point.distance(mid) + mid.distance(next);
            rim.push((b, distance));
            point = next;
        }
        if !distance.is_finite() || distance <= 0. {
            return None;
        }
        let mut previous = 0.;
        for (_, s) in rim.iter_mut().skip(1) {
            *s /= distance;
            if *s <= previous {
                return None;
            }
            previous = *s;
        }
        Some(Self {
            rim,
            along_u,
            start,
            period: end - start,
            apex,
            span,
            turn,
        })
    }

    /// A smooth pole can still terminate a crease. Preserve radial lines
    /// at physical tips and wherever angular spans meet at a corner.
    pub fn needs_radial_fan(&self, surface: &NurbsSurface, tolerance: f64) -> bool {
        let net = &surface.control;
        let (nu, nv) = (net.len(), net[0].len());
        let (count, depth, knots, degree) = if self.along_u {
            (nu, nv, &surface.knots_u, surface.degree_u)
        } else {
            (nv, nu, &surface.knots_v, surface.degree_v)
        };
        let at = |i: usize, j: usize| {
            let j = if self.span.is_sign_positive() {
                j
            } else {
                depth - 1 - j
            };
            if self.along_u { net[i][j] } else { net[j][i] }
        };
        // The row beside the apex gives the radial tangents.
        let ray = |i| at(i, 1) - at(i, 0);
        let first = ray(0);
        let normal = (1..count)
            .map(|i| first.cross(ray(i)))
            .max_by(|a, b| a.dot(*a).total_cmp(&b.dot(*b)))
            .and_then(|n| n.normalized());
        if !normal.is_some_and(|n| (0..count).all(|i| n.dot(ray(i)).abs() <= tolerance)) {
            return true;
        }
        // Only the seam and full-multiplicity knots can break tangency.
        // Smooth circular arcs also have repeated knots, but their two
        // control legs are collinear on each row.
        (0..count - 1).any(|i| {
            if i != 0 && knots[i + 1] != knots[i + degree] {
                return false;
            }
            let previous = if i == 0 { count - 2 } else { i - 1 };
            (1..depth).any(|j| {
                let a = at(i, j) - at(previous, j);
                let b = at(i + 1, j) - at(i, j);
                a.cross(b).length() > tolerance * a.length().max(b.length())
            })
        })
    }

    fn interpolate(&self, at: f64, reverse: bool) -> f64 {
        let axes = |(u, s)| if reverse { (s, u) } else { (u, s) };
        // At a station use the stored value exactly, including at the
        // seam. Only interpolate between distinct neighbouring stations.
        let (left, right) = match self.rim.binary_search_by(|&p| axes(p).0.total_cmp(&at)) {
            Ok(i) => return axes(self.rim[i]).1,
            Err(i) => self.rim.split_at(i),
        };
        let Some(&lo) = left.last() else {
            return axes(right[0]).1;
        };
        let Some(&hi) = right.first() else {
            return axes(lo).1;
        };
        let (a, x) = axes(lo);
        let (b, y) = axes(hi);
        x + (y - x) * ((at - a) / (b - a))
    }

    fn rim_position(&self, radians: f64) -> f64 {
        (radians / self.turn).rem_euclid(1.)
    }

    /// Knot spans can meet at a meridian crease even at a smooth pole.
    pub fn angular_span(&self, radians: f64) -> usize {
        let position = self.rim_position(radians);
        self.rim.partition_point(|&(_, s)| s <= position)
    }

    pub fn project(&self, (u, v): (f64, f64)) -> (f64, f64) {
        let (angle, r) = if self.along_u { (u, v) } else { (v, u) };
        let radius = (r - self.apex) / self.span;
        let angle = self.start + (angle - self.start).rem_euclid(self.period);
        let (s, c) = (self.turn * self.interpolate(angle, false)).sin_cos();
        (radius * c, radius * s)
    }

    pub fn uv(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let position = self.rim_position(y.atan2(x));
        let angle = self.interpolate(position, true);
        let r = self.apex + self.span * x.hypot(y);
        if self.along_u { (angle, r) } else { (r, angle) }
    }
}

/// A full rim is a line in UV. Require both a collapsed opposite side and one
/// complete traversal of the boundary. An interior latitude is still a trim.
pub(super) fn polar_rim(
    surface: &NurbsSurface,
    points: &[Point3],
    tolerance: f64,
) -> Option<PolarRim> {
    if points.len() < 3 {
        return None;
    }
    let (us, vs) = surface.domain();
    for along_u in [true, false] {
        let (angular, radial) = if along_u { (us, vs) } else { (vs, us) };
        let period = angular[1] - angular[0];
        for side in [0, 1] {
            if !collapsed(surface, along_u, side)
                || !crate::nurbs_intersect::closes_along(surface, along_u)
            {
                continue;
            }
            let mut polar = PolarRim {
                along_u,
                angles: Vec::with_capacity(points.len()),
                rim: radial[1 - side],
                pole: radial[side],
                forward: false,
            };
            for &point in points {
                let (u, v) = invert(surface, point, tolerance)?;
                let angle = if along_u { u } else { v };
                let (u, v) = polar.uv(angle, polar.rim);
                if evaluate(surface, u, v).0.distance(point) > tolerance {
                    break;
                }
                polar.angles.push(angle);
            }
            if polar.angles.len() != points.len() {
                continue;
            }
            let mut last = polar.angles[points.len() - 1];
            let mut turns = 0.0;
            let mut length = 0.0;
            for &angle in &polar.angles {
                let step = (angle - last) / period;
                let step = step - step.round();
                if step == 0. || step.abs() == 0.5 {
                    return None;
                }
                turns += step;
                length += step.abs();
                last = angle;
            }
            if (turns.abs() - 1.).abs() < 1e-9 && (length - 1.).abs() < 1e-9 {
                polar.forward = (turns * (polar.pole - polar.rim) > 0.) == along_u;
                return Some(polar);
            }
        }
    }
    None
}

pub(crate) fn region(
    face: &Face,
    surface: &NurbsSurface,
    rings: &[Vec<Point3>],
    tolerance: f64,
) -> Region {
    if face.is_pure_seam_loop() {
        return Region::Full;
    }
    if face.loops.len() > 1 {
        return Region::Trimmed;
    }
    let Some(outer) = rings.first() else {
        return Region::Full;
    };
    if outer.is_empty() {
        return Region::Full;
    }
    if let Some(polar) = polar_rim(surface, outer, tolerance) {
        return Region::Polar(polar);
    }
    if is_full_collapsed_patch(surface, outer, tolerance).is_some() {
        return Region::Full;
    }
    let share = super::stated_coverage(face, surface)
        .or_else(|| super::parameter_coverage(surface, outer, tolerance));
    if share.is_some_and(|s| s >= 1. - 1e-6) {
        Region::Full
    } else {
        Region::Trimmed
    }
}
