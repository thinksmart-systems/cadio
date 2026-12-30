//! Exact ISO 10303-42 `HYPERBOLA` conic curve translation to rational degree-2 NURBS.
//!
//! In local frame `(O, X, Y)` (`Y = N × X` in 3D, `Y = (-X.y, X.x)` in 2D) with semi-axes
//! `a > 0, b > 0`, a hyperbola branch is parameterized by:
//! `P(t) = O + a * cosh(t) * X + b * sinh(t) * Y`.
//!
//! Any finite arc `[t0, t1]` (`t0 != t1`) is mathematically exact as a rational quadratic Bezier
//! curve with control points `(P(t0), O + (P(t_m) - O) / cosh(alpha), P(t1))` and weights
//! `(1, cosh(alpha), 1)`, where `t_m = (t0 + t1) / 2` and `alpha = (t1 - t0) / 2`. Large spans
//! are subdivided uniformly (`|dt| <= 1.0`) into a single clamped degree-2 rational B-spline so
//! middle weights stay bounded by `cosh(0.5) ~= 1.12763`.

use super::basis_curves::PcurveDecode;
use super::basis_curves::PcurveTrim;
use super::*;

/// Maximum hyperbolic parameter span per rational quadratic Bezier segment so each middle weight
/// stays well-conditioned (`1.0 <= w = cosh(dt/2) <= cosh(0.5) ~= 1.12763`).
const MAX_HYPERBOLA_SPAN_DT: f64 = 1.0;
/// Hard cap on rational quadratic segments for one bounded hyperbolic arc.
const MAX_HYPERBOLA_SEGMENTS: usize = 128;

fn eval_hyperbola_3d(
    origin: Point3,
    x_axis: Vector3,
    y_axis: Vector3,
    a: f64,
    b: f64,
    t: f64,
) -> Point3 {
    origin + x_axis * (a * t.cosh()) + y_axis * (b * t.sinh())
}

/// Analytically invert a 3D point onto the positive branch of `HYPERBOLA(O, X, Y, a, b)`,
/// polishing with damped Newton steps so extreme `a/b` aspect ratios return exact orthogonal
/// distance. Returns `(t, residual_distance)`.
pub(super) fn invert_hyperbola_3d(
    origin: Point3,
    x_axis: Vector3,
    y_axis: Vector3,
    a: f64,
    b: f64,
    pt: Point3,
) -> (f64, f64) {
    let rel = pt - origin;
    let mut t = (rel.dot(y_axis) / b).asinh();
    let mut best_dist = eval_hyperbola_3d(origin, x_axis, y_axis, a, b, t).distance(pt);
    for _ in 0..4 {
        let (sh, ch) = (t.sinh(), t.cosh());
        let p = origin + x_axis * (a * ch) + y_axis * (b * sh);
        let r = p - pt;
        let dp = x_axis * (a * sh) + y_axis * (b * ch);
        let ddp = x_axis * (a * ch) + y_axis * (b * sh);
        let grad = r.dot(dp);
        let hess = dp.dot(dp) + r.dot(ddp);
        if !(grad.is_finite() && hess.is_finite() && hess > 1e-15) {
            break;
        }
        let step = grad / hess;
        if !step.is_finite() || step.abs() <= 1e-14 || step.abs() > 1.0 {
            break;
        }
        let cand = t - step;
        let d = eval_hyperbola_3d(origin, x_axis, y_axis, a, b, cand).distance(pt);
        if d.is_finite() && d < best_dist {
            t = cand;
            best_dist = d;
        } else {
            break;
        }
    }
    (t, best_dist)
}

/// Build an exact clamped rational degree-2 `CurveDef::Nurbs` representing the hyperbolic arc
/// `P(t) = origin + a*cosh(t)*x_axis + b*sinh(t)*y_axis` from `t0` to `t1`.
#[allow(clippy::too_many_arguments)]
pub(super) fn hyperbola_nurbs_3d(
    number: u64,
    origin: Point3,
    x_axis: Vector3,
    y_axis: Vector3,
    a: f64,
    b: f64,
    t0: f64,
    t1: f64,
) -> Result<CurveDef, StepError> {
    if !(t0.is_finite() && t1.is_finite()) {
        return Err(StepError::Unsupported(format!(
            "HYPERBOLA #{number} has non-finite trim parameters ({t0}, {t1})"
        )));
    }
    let span = (t1 - t0).abs();
    if span <= 1e-12 {
        return Err(StepError::Unsupported(format!(
            "HYPERBOLA #{number} has a degenerate zero-length trim"
        )));
    }
    let seg_f = (span / MAX_HYPERBOLA_SPAN_DT).ceil();
    if !seg_f.is_finite() || seg_f > MAX_HYPERBOLA_SEGMENTS as f64 {
        return Err(StepError::Unsupported(format!(
            "HYPERBOLA #{number} trim span {span} exceeds supported bounded arc limit"
        )));
    }
    let segs = (seg_f as usize).max(1);
    let mut control = Vec::with_capacity(2 * segs + 1);
    let mut weights = Vec::with_capacity(2 * segs + 1);
    let mut knots = Vec::with_capacity(2 * segs + 4);
    knots.extend([0.0, 0.0, 0.0]);

    for k in 0..segs {
        let ta = t0 + (t1 - t0) * (k as f64 / segs as f64);
        let tb = if k + 1 == segs {
            t1
        } else {
            t0 + (t1 - t0) * ((k + 1) as f64 / segs as f64)
        };
        let tm = 0.5 * (ta + tb);
        let alpha = 0.5 * (tb - ta);
        let w = alpha.cosh();
        let pa = eval_hyperbola_3d(origin, x_axis, y_axis, a, b, ta);
        let pb = eval_hyperbola_3d(origin, x_axis, y_axis, a, b, tb);
        let u_vec = x_axis * (a * tm.cosh()) + y_axis * (b * tm.sinh());
        let c1 = origin + u_vec * (1.0 / w);
        let finite_pt = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
        if !(w.is_finite() && w > 0.0 && finite_pt(pa) && finite_pt(c1) && finite_pt(pb)) {
            return Err(StepError::Unsupported(format!(
                "HYPERBOLA #{number} trim range [{t0}, {t1}] exceeds finite hyperbolic coordinates"
            )));
        }
        if k == 0 {
            control.push(pa);
            weights.push(1.0);
        }
        control.push(c1);
        weights.push(w);
        control.push(pb);
        weights.push(1.0);
        if k + 1 < segs {
            let u_knot = (k + 1) as f64 / segs as f64;
            knots.push(u_knot);
            knots.push(u_knot);
        }
    }
    knots.extend([1.0, 1.0, 1.0]);
    cadio_model::NurbsCurve::new(2, control, weights, knots)
        .map(CurveDef::Nurbs)
        .map_err(|error| StepError::Unsupported(format!("HYPERBOLA #{number}: {error}")))
}

/// Build an exact clamped rational degree-2 `NurbsCurve2` representing a 2D `HYPERBOLA` PCurve
/// on `[t0, t1]`, transforming each control point through the affine `map_pt` surface-parameter
/// conversion.
#[allow(clippy::too_many_arguments)]
pub(super) fn hyperbola_nurbs_2d(
    number: u64,
    centre: Point2,
    x_axis: Vector2,
    a: f64,
    b: f64,
    t0: f64,
    t1: f64,
    map_pt: impl Fn(Point2) -> Result<Point2, StepError>,
) -> Result<cadio_model::NurbsCurve2, StepError> {
    if !(t0.is_finite() && t1.is_finite()) {
        return Err(StepError::Unsupported(format!(
            "2D HYPERBOLA #{number} has non-finite trim parameters"
        )));
    }
    let span = (t1 - t0).abs();
    if span <= 1e-12 {
        return Err(StepError::Unsupported(format!(
            "2D HYPERBOLA #{number} has a degenerate zero-length trim"
        )));
    }
    let seg_f = (span / MAX_HYPERBOLA_SPAN_DT).ceil();
    if !seg_f.is_finite() || seg_f > MAX_HYPERBOLA_SEGMENTS as f64 {
        return Err(StepError::Unsupported(format!(
            "2D HYPERBOLA #{number} trim span exceeds bounded arc limit"
        )));
    }
    let y_axis = Vector2::new(-x_axis.y, x_axis.x);
    let eval2 = |t: f64| {
        let cx = a * t.cosh();
        let sy = b * t.sinh();
        Point2::new(
            centre.x + x_axis.x * cx + y_axis.x * sy,
            centre.y + x_axis.y * cx + y_axis.y * sy,
        )
    };
    let segs = (seg_f as usize).max(1);
    let mut control = Vec::with_capacity(2 * segs + 1);
    let mut weights = Vec::with_capacity(2 * segs + 1);
    let mut knots = Vec::with_capacity(2 * segs + 4);
    knots.extend([0.0, 0.0, 0.0]);

    for k in 0..segs {
        let ta = t0 + (t1 - t0) * (k as f64 / segs as f64);
        let tb = if k + 1 == segs {
            t1
        } else {
            t0 + (t1 - t0) * ((k + 1) as f64 / segs as f64)
        };
        let tm = 0.5 * (ta + tb);
        let alpha = 0.5 * (tb - ta);
        let w = alpha.cosh();
        let pa = eval2(ta);
        let pb = eval2(tb);
        let ux = a * tm.cosh() * x_axis.x + b * tm.sinh() * y_axis.x;
        let uy = a * tm.cosh() * x_axis.y + b * tm.sinh() * y_axis.y;
        let c1 = Point2::new(centre.x + ux / w, centre.y + uy / w);
        let finite2 = |p: Point2| p.x.is_finite() && p.y.is_finite();
        if !(w.is_finite() && w > 0.0 && finite2(pa) && finite2(c1) && finite2(pb)) {
            return Err(StepError::Unsupported(format!(
                "2D HYPERBOLA #{number} exceeds finite coordinates"
            )));
        }
        if k == 0 {
            control.push(map_pt(pa)?);
            weights.push(1.0);
        }
        control.push(map_pt(c1)?);
        weights.push(w);
        control.push(map_pt(pb)?);
        weights.push(1.0);
        if k + 1 < segs {
            let u_knot = (k + 1) as f64 / segs as f64;
            knots.push(u_knot);
            knots.push(u_knot);
        }
    }
    knots.extend([1.0, 1.0, 1.0]);
    cadio_model::NurbsCurve2::new(2, control, weights, knots)
        .map_err(|error| StepError::Unsupported(format!("2D HYPERBOLA #{number}: {error}")))
}

/// Solve `a_coef * cosh(t) + b_coef * sinh(t) = rhs` for all real roots `t` via the exact
/// quadratic `(a_coef + b_coef) * u^2 - 2 * rhs * u + (a_coef - b_coef) = 0` in `u = exp(t) > 0`.
fn solve_hyperbolic_linear(a_coef: f64, b_coef: f64, rhs: f64) -> Vec<f64> {
    let mut roots = Vec::with_capacity(2);
    let q_a = a_coef + b_coef;
    let q_b = -2.0 * rhs;
    let q_c = a_coef - b_coef;
    let scale = a_coef.abs().max(b_coef.abs()).max(rhs.abs()).max(1.0);
    if q_a.abs() <= 1e-14 * scale {
        if q_b.abs() > 1e-14 * scale {
            let u = -q_c / q_b;
            if u.is_finite() && u > 0.0 {
                roots.push(u.ln());
            }
        }
        return roots;
    }
    let mut disc = q_b * q_b - 4.0 * q_a * q_c;
    if disc < 0.0 && disc > -1e-7 * scale * scale {
        disc = 0.0;
    }
    if disc < 0.0 || !disc.is_finite() {
        return roots;
    }
    let sqrt_d = disc.sqrt();
    for u in [(-q_b - sqrt_d) / (2.0 * q_a), (-q_b + sqrt_d) / (2.0 * q_a)] {
        if u.is_finite() && u > 0.0 {
            let t = u.ln();
            if t.is_finite() && !roots.iter().any(|&prev: &f64| (prev - t).abs() <= 1e-12) {
                roots.push(t);
            }
        }
    }
    roots
}

/// Recover generator parameter `t` of a `HYPERBOLA` revolved around `(axis_origin, axis_dir)` from
/// a face vertex `pt`, using the revolution invariants `(z_v, r_v)`.
#[allow(clippy::too_many_arguments)]
fn invert_revolved_hyperbola(
    origin: Point3,
    x_axis: Vector3,
    y_axis: Vector3,
    a: f64,
    b: f64,
    axis_origin: Point3,
    axis_dir: Vector3,
    pt: Point3,
) -> Option<f64> {
    let rel_v = pt - axis_origin;
    let z_v = rel_v.dot(axis_dir);
    let r_v = (rel_v - axis_dir * z_v).length();
    let rad_at = |t: f64| {
        let p = eval_hyperbola_3d(origin, x_axis, y_axis, a, b, t);
        let off = p - axis_origin;
        let z = off.dot(axis_dir);
        (off - axis_dir * z).length()
    };
    let pick_best = |candidates: &[f64]| -> Option<f64> {
        let tol = 1e-7 * r_v.max(a).max(b).max(1.0);
        let mut best: Option<(f64, f64, f64)> = None;
        for &t in candidates {
            if !t.is_finite() {
                continue;
            }
            let r_err = (rad_at(t) - r_v).abs();
            let d_pt = eval_hyperbola_3d(origin, x_axis, y_axis, a, b, t).distance(pt);
            if !(r_err.is_finite() && d_pt.is_finite()) {
                continue;
            }
            let replace = match best {
                None => true,
                Some((b_r, b_d, b_t)) => {
                    if (r_err - b_r).abs() > tol {
                        r_err < b_r
                    } else if (d_pt - b_d).abs() > tol {
                        d_pt < b_d
                    } else {
                        t >= 0.0 && b_t < 0.0
                    }
                }
            };
            if replace {
                best = Some((r_err, d_pt, t));
            }
        }
        best.map(|(_, _, t)| t)
    };

    let c_a = a * x_axis.dot(axis_dir);
    let c_b = b * y_axis.dot(axis_dir);
    let c_rhs = z_v - (origin - axis_origin).dot(axis_dir);
    if c_a * c_a + c_b * c_b > 1e-18 {
        let roots = solve_hyperbolic_linear(c_a, c_b, c_rhs);
        if let Some(best) = pick_best(&roots) {
            return Some(best);
        }
    }

    // Fallback when the hyperbola plane is perpendicular to the revolution axis (constant z):
    // minimize `(rad(t) - r_v)^2` from analytic radial seeds.
    let off0 = (origin - axis_origin).length();
    let seed_y = ((r_v + off0) / b).asinh();
    let seed_x = ((r_v + off0) / a).max(1.0).acosh();
    let (t_direct, _) = invert_hyperbola_3d(origin, x_axis, y_axis, a, b, pt);
    let mut refined = Vec::new();
    for seed in [0.0, seed_y, -seed_y, seed_x, -seed_x, t_direct] {
        if !seed.is_finite() {
            continue;
        }
        let mut t = seed;
        let mut err = (rad_at(t) - r_v).abs();
        for _ in 0..16 {
            let h = 1e-6;
            let f0 = rad_at(t) - r_v;
            let df = (rad_at(t + h) - rad_at(t - h)) / (2.0 * h);
            if !(f0.is_finite() && df.is_finite() && df.abs() > 1e-12) {
                break;
            }
            let step = (f0 / df).clamp(-1.0, 1.0);
            let cand = t - step;
            let cand_err = (rad_at(cand) - r_v).abs();
            if cand_err.is_finite() && cand_err < err {
                t = cand;
                err = cand_err;
                if err <= 1e-12 {
                    break;
                }
            } else {
                break;
            }
        }
        refined.push(t);
    }
    pick_best(&refined)
}

/// Evaluate the ISO 10303-42 `OFFSET_CURVE_3D` of `HYPERBOLA(O, X, Y, a, b)` at parameter `t`:
/// `P_off(t) = P(t) + d * (ref_dir × T(t)).normalized()`.
#[allow(clippy::too_many_arguments)]
fn eval_offset_hyperbola_3d(
    origin: Point3,
    x_axis: Vector3,
    y_axis: Vector3,
    a: f64,
    b: f64,
    d: f64,
    ref_dir: Vector3,
    t: f64,
) -> Option<Point3> {
    let (sh, ch) = (t.sinh(), t.cosh());
    let p = origin + x_axis * (a * ch) + y_axis * (b * sh);
    let dp = x_axis * (a * sh) + y_axis * (b * ch);
    let tan = dp.normalized()?;
    let off = if d.abs() <= 1e-12 {
        Vector3::new(0.0, 0.0, 0.0)
    } else {
        ref_dir.cross(tan).normalized()? * d
    };
    let res = p + off;
    (res.x.is_finite() && res.y.is_finite() && res.z.is_finite()).then_some(res)
}

/// Invert a 3D point `pt` onto the offset curve `P_off(t)` of a hyperbola using the exact
/// enclosure `|b * sinh(t) - (pt - O)·Y| <= |d|` followed by multi-seed golden-section search.
#[allow(clippy::too_many_arguments)]
fn invert_offset_hyperbola_3d(
    origin: Point3,
    x_axis: Vector3,
    y_axis: Vector3,
    a: f64,
    b: f64,
    d: f64,
    ref_dir: Vector3,
    pt: Point3,
) -> Option<(f64, f64)> {
    let y_rel = (pt - origin).dot(y_axis);
    let pad = d.abs() + a.max(b) * 1e-2 + 1e-2;
    let t_lo = ((y_rel - pad) / b).asinh();
    let t_hi = ((y_rel + pad) / b).asinh();
    if !(t_lo.is_finite() && t_hi.is_finite() && t_hi > t_lo) {
        return None;
    }
    let dist_at = |t: f64| -> f64 {
        eval_offset_hyperbola_3d(origin, x_axis, y_axis, a, b, d, ref_dir, t)
            .map_or(f64::INFINITY, |p| p.distance(pt))
    };
    const SAMPLES: usize = 64;
    let mut grid = [f64::INFINITY; SAMPLES + 1];
    for (i, slot) in grid.iter_mut().enumerate() {
        let t = t_lo + (t_hi - t_lo) * (i as f64 / SAMPLES as f64);
        *slot = dist_at(t);
    }
    let mut seeds = Vec::new();
    for i in 0..=SAMPLES {
        if !grid[i].is_finite() {
            continue;
        }
        let is_min = (i == 0 || grid[i] <= grid[i - 1]) && (i == SAMPLES || grid[i] <= grid[i + 1]);
        if is_min {
            seeds.push(i);
        }
    }
    if seeds.is_empty() {
        return None;
    }
    let mut best: Option<(f64, f64)> = None;
    for idx in seeds {
        let mut left = t_lo + (t_hi - t_lo) * (idx.saturating_sub(1) as f64 / SAMPLES as f64);
        let mut right = t_lo + (t_hi - t_lo) * ((idx + 1).min(SAMPLES) as f64 / SAMPLES as f64);
        for _ in 0..64 {
            let third = (right - left) / 3.0;
            let m1 = left + third;
            let m2 = right - third;
            if dist_at(m1) <= dist_at(m2) {
                right = m2;
            } else {
                left = m1;
            }
        }
        let t = 0.5 * (left + right);
        let dist = dist_at(t);
        if dist.is_finite() && best.is_none_or(|(_, bd)| dist < bd) {
            best = Some((t, dist));
        }
    }
    best
}

impl Part21 {
    /// Infer `[t0, t1]` for an untrimmed `HYPERBOLA` used as a surface generator by undoing each
    /// owning `SURFACE_OF_LINEAR_EXTRUSION` / `SURFACE_OF_REVOLUTION` sweep on its face vertices.
    pub(super) fn infer_hyperbola_generator_range(
        &self,
        curve_ref: u64,
        placement: u64,
        semi_axis: f64,
        semi_imag_axis: f64,
        scale: f64,
    ) -> Result<(f64, f64), StepError> {
        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
        let y_axis = normal.cross(x_axis);
        let (a, b) = (semi_axis / scale, semi_imag_axis / scale);
        if !(a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0) {
            return Err(StepError::Unsupported(format!(
                "HYPERBOLA #{curve_ref} has invalid semi-axes ({semi_axis}, {semi_imag_axis})"
            )));
        }
        let mut matching_surfaces: BTreeMap<u64, SurfaceEntity> = BTreeMap::new();
        for (sid, s) in &self.surfaces {
            match s {
                SurfaceEntity::Extrusion { generator, .. }
                | SurfaceEntity::Revolution { generator, .. }
                    if self.unwrap_curve_alias(*generator).ok() == Some(curve_ref) =>
                {
                    matching_surfaces.insert(*sid, s.clone());
                }
                _ => {}
            }
        }
        let mut t_min = f64::INFINITY;
        let mut t_max = f64::NEG_INFINITY;
        let mut record_vertex = |surf: &SurfaceEntity, pt: Point3| {
            let t_opt = match surf {
                SurfaceEntity::Extrusion { direction, .. } => {
                    self.vector_direction(*direction).ok().and_then(|dir| {
                        let denom = dir.dot(normal);
                        if denom.abs() > 1e-9 {
                            let s = (pt - origin).dot(normal) / denom;
                            let gen_pt = pt + dir * (-s);
                            let (t, _) = invert_hyperbola_3d(origin, x_axis, y_axis, a, b, gen_pt);
                            t.is_finite().then_some(t)
                        } else {
                            let perp = normal.cross(dir);
                            let roots = solve_hyperbolic_linear(
                                a * x_axis.dot(perp),
                                b * y_axis.dot(perp),
                                (pt - origin).dot(perp),
                            );
                            roots.into_iter().min_by(|&t1, &t2| {
                                let d1 = (eval_hyperbola_3d(origin, x_axis, y_axis, a, b, t1) - pt)
                                    .cross(dir)
                                    .length();
                                let d2 = (eval_hyperbola_3d(origin, x_axis, y_axis, a, b, t2) - pt)
                                    .cross(dir)
                                    .length();
                                d1.partial_cmp(&d2).unwrap_or(std::cmp::Ordering::Equal)
                            })
                        }
                    })
                }
                SurfaceEntity::Revolution { axis, .. } => self
                    .axis1_at(*axis, scale)
                    .ok()
                    .and_then(|(axis_origin, axis_dir)| {
                        invert_revolved_hyperbola(
                            origin,
                            x_axis,
                            y_axis,
                            a,
                            b,
                            axis_origin,
                            axis_dir,
                            pt,
                        )
                    }),
                _ => None,
            };
            if let Some(t) = t_opt
                && t.is_finite()
            {
                t_min = t_min.min(t);
                t_max = t_max.max(t);
            }
        };
        for face in self.faces.values() {
            let Some(surf) = matching_surfaces.get(&face.surface) else {
                continue;
            };
            for bound_ref in &face.bounds {
                let Some(bound) = self.bounds.get(bound_ref) else {
                    continue;
                };
                if let Some(&v_ref) = self.vertex_loops.get(&bound.loop_of_coedges)
                    && let Some((_, pt_ref)) = self.vertices.iter().find(|(v, _)| *v == v_ref)
                    && let Ok(pt) = self.point_at(*pt_ref, scale)
                {
                    record_vertex(surf, pt);
                    continue;
                }
                let Some(oriented_refs) = self.loops.get(&bound.loop_of_coedges) else {
                    continue;
                };
                for oriented_ref in oriented_refs {
                    let Some((edge_ref, _)) = self.oriented.get(oriented_ref).copied() else {
                        continue;
                    };
                    let Some(edge) = self.edges.iter().find(|e| e.number == edge_ref) else {
                        continue;
                    };
                    for v_ref in edge.vertices {
                        let Some((_, pt_ref)) = self.vertices.iter().find(|(v, _)| *v == v_ref)
                        else {
                            continue;
                        };
                        if let Ok(pt) = self.point_at(*pt_ref, scale) {
                            record_vertex(surf, pt);
                        }
                    }
                }
            }
        }
        if t_min.is_finite() && t_max.is_finite() && (t_max - t_min).abs() > 1e-12 {
            Ok((t_min, t_max))
        } else {
            Ok((-1.0, 1.0))
        }
    }

    /// Resolve a `TRIMMED_CURVE` on an `OFFSET_CURVE_3D` whose basis is an untrimmed `HYPERBOLA`
    /// by bounding the hyperbola directly from parameter and/or Cartesian offset trim points
    /// before fitting the 3D offset curve.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_trimmed_offset_hyperbola_3d(
        &self,
        item_ref: u64,
        offset_ref: u64,
        basis_ref: u64,
        placement: u64,
        semi_axis: f64,
        semi_imag_axis: f64,
        distance: f64,
        ref_direction: u64,
        trims: [Option<f64>; 2],
        points: [Option<Point3>; 2],
        sense: bool,
        scale: f64,
    ) -> Result<CurveDef, StepError> {
        if !distance.is_finite() {
            return Err(StepError::Unsupported(format!(
                "OFFSET_CURVE_3D #{offset_ref} has non-finite offset distance"
            )));
        }
        let ref_dir = self.axis_at(ref_direction)?;
        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
        let y_axis = normal.cross(x_axis);
        let (a, b, d) = (semi_axis / scale, semi_imag_axis / scale, distance / scale);
        if !(a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0 && d.is_finite()) {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref} on OFFSET_CURVE_3D #{offset_ref} has invalid \
                 HYPERBOLA #{basis_ref} parameters"
            )));
        }
        let pt_tol = (a.max(b).max(d.abs()) * 1e-3).max(1e-4);
        let resolve_end = |pt_opt: Option<Point3>,
                           param_opt: Option<f64>,
                           label: &str|
         -> Result<f64, StepError> {
            if let Some(pt) = pt_opt {
                let Some((t, residual)) =
                    invert_offset_hyperbola_3d(origin, x_axis, y_axis, a, b, d, ref_dir, pt)
                else {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on OFFSET_CURVE_3D #{offset_ref} {label} \
                         point could not be inverted onto offset HYPERBOLA #{basis_ref}"
                    )));
                };
                if !(t.is_finite() && residual.is_finite() && residual <= pt_tol) {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on OFFSET_CURVE_3D #{offset_ref} {label} \
                         point lies {residual} off offset HYPERBOLA #{basis_ref}"
                    )));
                }
                Ok(t)
            } else if let Some(v) = param_opt {
                if !v.is_finite() {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on OFFSET_CURVE_3D #{offset_ref} has \
                         non-finite {label} trim parameter"
                    )));
                }
                Ok(v)
            } else {
                Err(StepError::Unsupported(format!(
                    "TRIMMED_CURVE #{item_ref} on OFFSET_CURVE_3D #{offset_ref} has no {label} \
                     trim"
                )))
            }
        };
        let t0 = resolve_end(points[0], trims[0], "start")?;
        let t1 = resolve_end(points[1], trims[1], "end")?;
        if (t1 - t0).abs() <= 1e-12 {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref} on OFFSET_CURVE_3D #{offset_ref} has degenerate \
                 zero-length trim"
            )));
        }
        let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        let trimmed_basis = hyperbola_nurbs_3d(basis_ref, origin, x_axis, y_axis, a, b, lo, hi)?;
        let offset_sub = cadio_kernel::nurbs_ops::offset_curve_3d(&trimmed_basis, d, ref_dir)
            .map_err(|e| StepError::Unsupported(format!("OFFSET_CURVE_3D #{offset_ref}: {e}")))?;
        if sense {
            Ok(offset_sub)
        } else {
            reverse_curve_def(&offset_sub, 1e-6)
        }
    }

    /// Resolve a direct `EDGE_CURVE` on an `OFFSET_CURVE_3D` whose basis is an untrimmed
    /// `HYPERBOLA`, bounding the hyperbola directly from the edge endpoints `[from, to]`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_edge_offset_hyperbola_3d(
        &self,
        edge_number: u64,
        offset_ref: u64,
        basis_ref: u64,
        placement: u64,
        semi_axis: f64,
        semi_imag_axis: f64,
        distance: f64,
        ref_direction: u64,
        from: Point3,
        to: Point3,
        scale: f64,
        bounded_tol: f64,
    ) -> Result<CurveDef, StepError> {
        if !distance.is_finite() {
            return Err(StepError::Unsupported(format!(
                "OFFSET_CURVE_3D #{offset_ref} has non-finite offset distance"
            )));
        }
        let ref_dir = self.axis_at(ref_direction)?;
        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
        let y_axis = normal.cross(x_axis);
        let (a, b, d) = (semi_axis / scale, semi_imag_axis / scale, distance / scale);
        if !(a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0 && d.is_finite()) {
            return Err(StepError::Unsupported(format!(
                "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{offset_ref}: invalid HYPERBOLA \
                 #{basis_ref} parameters"
            )));
        }
        let (t0, res0) = invert_offset_hyperbola_3d(origin, x_axis, y_axis, a, b, d, ref_dir, from)
            .ok_or_else(|| {
                StepError::Unsupported(format!(
                    "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{offset_ref}: start vertex could \
                     not be inverted onto offset HYPERBOLA #{basis_ref}"
                ))
            })?;
        let (t1, res1) = invert_offset_hyperbola_3d(origin, x_axis, y_axis, a, b, d, ref_dir, to)
            .ok_or_else(|| {
            StepError::Unsupported(format!(
                "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{offset_ref}: end vertex could \
                     not be inverted onto offset HYPERBOLA #{basis_ref}"
            ))
        })?;
        if res0 > bounded_tol || res1 > bounded_tol {
            return Err(StepError::Unsupported(format!(
                "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{offset_ref}: vertex lies \
                 {:.6} off offset HYPERBOLA #{basis_ref} (tolerance {bounded_tol:.6})",
                res0.max(res1)
            )));
        }
        let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        let trimmed_basis = hyperbola_nurbs_3d(basis_ref, origin, x_axis, y_axis, a, b, lo, hi)?;
        let offset_sub = cadio_kernel::nurbs_ops::offset_curve_3d(&trimmed_basis, d, ref_dir)
            .map_err(|e| StepError::Unsupported(format!("OFFSET_CURVE_3D #{offset_ref}: {e}")))?;
        if t0 <= t1 {
            Ok(offset_sub)
        } else {
            reverse_curve_def(&offset_sub, bounded_tol)
        }
    }

    /// Resolve a 3D `HYPERBOLA` used directly as an `EDGE_CURVE` basis between `[from, to]`,
    /// validating both endpoints lie on the positive branch within `bounded_tol` and returning
    /// the exact rational degree-2 NURBS curve together with any endpoint tolerance widening.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_edge_hyperbola(
        &self,
        number: u64,
        placement: u64,
        semi_axis: f64,
        semi_imag_axis: f64,
        from: Point3,
        to: Point3,
        scale: f64,
        bounded_tol: f64,
    ) -> Result<(CurveDef, f64, [Option<f64>; 2]), StepError> {
        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
        let y_axis = normal.cross(x_axis);
        let (a, b) = (semi_axis / scale, semi_imag_axis / scale);
        if !(a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0) {
            return Err(StepError::Unsupported(format!(
                "HYPERBOLA #{number} has invalid semi-axes ({semi_axis}, {semi_imag_axis})"
            )));
        }
        let strict_limit = a.max(b).max(1.0) * 1e-9;
        let (t0, res0) = invert_hyperbola_3d(origin, x_axis, y_axis, a, b, from);
        let (t1, res1) = invert_hyperbola_3d(origin, x_axis, y_axis, a, b, to);
        let mut max_residual = 0.0_f64;
        let mut end_residuals = [None; 2];
        for (idx, residual) in [res0, res1].into_iter().enumerate() {
            if !residual.is_finite() || residual > bounded_tol {
                return Err(StepError::Unsupported(format!(
                    "HYPERBOLA #{number}: vertex off curve (an edge ends {residual} off the \
                     hyperbola, semi_axis={a}, semi_imag_axis={b})"
                )));
            }
            if residual > strict_limit {
                end_residuals[idx] = Some(residual);
                max_residual = max_residual.max(residual);
            }
        }
        let def = hyperbola_nurbs_3d(number, origin, x_axis, y_axis, a, b, t0, t1)?;
        Ok((def, max_residual, end_residuals))
    }

    /// Resolve a `TRIMMED_CURVE` whose basis is a 3D `HYPERBOLA`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_trimmed_hyperbola_3d(
        &self,
        item_ref: u64,
        inner: u64,
        placement: u64,
        semi_axis: f64,
        semi_imag_axis: f64,
        trims: [Option<f64>; 2],
        points: [Option<Point3>; 2],
        sense: bool,
        scale: f64,
    ) -> Result<CurveDef, StepError> {
        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
        let y_axis = normal.cross(x_axis);
        let (a, b) = (semi_axis / scale, semi_imag_axis / scale);
        if !(a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0) {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref} on HYPERBOLA #{inner} has non-positive semi-axes"
            )));
        }
        let pt_tol = (a.max(b) * 1e-3).max(1e-6);
        let resolve_end = |pt_opt: Option<Point3>,
                           param_opt: Option<f64>,
                           label: &str|
         -> Result<f64, StepError> {
            if let Some(pt) = pt_opt {
                let (t, residual) = invert_hyperbola_3d(origin, x_axis, y_axis, a, b, pt);
                if !(t.is_finite() && residual.is_finite() && residual <= pt_tol) {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on HYPERBOLA #{inner} {label} point lies \
                         {residual} off the hyperbola"
                    )));
                }
                Ok(t)
            } else if let Some(v) = param_opt {
                if !v.is_finite() {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on HYPERBOLA #{inner} has non-finite \
                         {label} trim parameter"
                    )));
                }
                Ok(v)
            } else {
                Err(StepError::Unsupported(format!(
                    "TRIMMED_CURVE #{item_ref} on HYPERBOLA #{inner} has no {label} trim"
                )))
            }
        };
        let t0 = resolve_end(points[0], trims[0], "start")?;
        let t1 = resolve_end(points[1], trims[1], "end")?;
        let (t0, t1) = match (sense, t0 <= t1) {
            (true, true) | (false, false) => (t0, t1),
            (true, false) | (false, true) => (t1, t0),
        };
        hyperbola_nurbs_3d(inner, origin, x_axis, y_axis, a, b, t0, t1)
    }

    /// Decode a 2D `HYPERBOLA` (trimmed or untrimmed) inside a `PCURVE` into `PCurve::Nurbs2`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn decode_hyperbola_pcurve(
        &self,
        basis: u64,
        placement: u64,
        semi_axis: f64,
        semi_imag_axis: f64,
        trim_info: Option<PcurveTrim>,
        surface_number: u64,
        surface: &SurfaceDef,
        curve: &CurveDef,
        same_sense: bool,
        scale: f64,
    ) -> Result<Result<PCurve, PcurveDecode>, StepError> {
        let Ok((centre, x_axis)) = self.frame2_at(placement) else {
            return Ok(Err(PcurveDecode::Fallback(
                "missing 2D HYPERBOLA placement".to_owned(),
            )));
        };
        if !(semi_axis.is_finite()
            && semi_imag_axis.is_finite()
            && semi_axis > 0.0
            && semi_imag_axis > 0.0)
        {
            return Ok(Err(PcurveDecode::Fallback(
                "invalid 2D HYPERBOLA semi-axes".to_owned(),
            )));
        }
        // On a STEP PLANE, 2D PCurve coordinates live in the PLANE's own AXIS2_PLACEMENT_3D
        // `(step_x, step_y)` basis, which may be rotated relative to `CurveDef::basis(normal)`.
        let plane_frame = match surface {
            SurfaceDef::Plane { origin, normal } => self
                .surfaces
                .iter()
                .find_map(|(sid, entity)| match entity {
                    SurfaceEntity::Plane { placement } if *sid == surface_number => {
                        self.frame_at(*placement, scale).ok()
                    }
                    _ => None,
                })
                .and_then(|(step_origin, step_n, step_x)| {
                    let cadio_n = normal.normalized()?;
                    let (cadio_u, cadio_v) = CurveDef::basis(cadio_n);
                    let step_y = step_n.cross(step_x);
                    Some((*origin, cadio_u, cadio_v, step_origin, step_x, step_y))
                }),
            _ => None,
        };
        let to_cadio_uv = |pt: Point2| -> Result<Point2, StepError> {
            if let Some((origin, cadio_u, cadio_v, step_origin, step_x, step_y)) = plane_frame {
                let p3 = step_origin + step_x * (pt.x / scale) + step_y * (pt.y / scale);
                let rel = p3 - origin;
                Ok(Point2::new(rel.dot(cadio_u), rel.dot(cadio_v)))
            } else {
                parameters::from_file(surface, pt, scale)
            }
        };
        let y_axis = Vector2::new(-x_axis.y, x_axis.x);
        let invert2 = |q: Point2| {
            let dx = q.x - centre.x;
            let dy = q.y - centre.y;
            let ly = dx * y_axis.x + dy * y_axis.y;
            (ly / semi_imag_axis).asinh()
        };
        let pt2 = |id: Option<u64>| -> Option<Point2> {
            let p = self.points.get(&id?)?;
            Some(Point2::new(p.x, p.y))
        };
        let (t0, t1) = match trim_info {
            Some((trims, trim_pts, sense)) => {
                let t0_opt = trims[0].or_else(|| pt2(trim_pts[0]).map(invert2));
                let t1_opt = trims[1].or_else(|| pt2(trim_pts[1]).map(invert2));
                let (Some(a0), Some(a1)) = (t0_opt, t1_opt) else {
                    return Ok(Err(PcurveDecode::Fallback(
                        "incomplete 2D HYPERBOLA trim bounds".to_owned(),
                    )));
                };
                match (sense, a0 <= a1) {
                    (true, true) | (false, false) => (a0, a1),
                    (true, false) | (false, true) => (a1, a0),
                }
            }
            None => {
                let (f0, f1) = if let Some((_, _, _, step_origin, step_x, step_y)) = plane_frame {
                    let project_step = |pt3: Point3| {
                        let rel = pt3 - step_origin;
                        Point2::new(rel.dot(step_x) * scale, rel.dot(step_y) * scale)
                    };
                    (
                        project_step(curve.point_at(0.0)),
                        project_step(curve.point_at(1.0)),
                    )
                } else {
                    let (Some(uv0), Some(uv1)) = (
                        cadio_kernel::pcurve::parameters(surface, curve.point_at(0.0)),
                        cadio_kernel::pcurve::parameters(surface, curve.point_at(1.0)),
                    ) else {
                        return Ok(Err(PcurveDecode::Fallback(
                            "untrimmed 2D HYPERBOLA pcurve on surface without UV inversion"
                                .to_owned(),
                        )));
                    };
                    let (Ok(f0), Ok(f1)) = (
                        parameters::to_file(surface, Point2::new(uv0.0, uv0.1), scale),
                        parameters::to_file(surface, Point2::new(uv1.0, uv1.1), scale),
                    ) else {
                        return Ok(Err(PcurveDecode::Fallback(
                            "failed to map 3D edge endpoints to file UV for 2D HYPERBOLA"
                                .to_owned(),
                        )));
                    };
                    (f0, f1)
                };
                let (ta, tb) = (invert2(f0), invert2(f1));
                if same_sense { (ta, tb) } else { (tb, ta) }
            }
        };
        let Ok(spline2) = hyperbola_nurbs_2d(
            basis,
            centre,
            x_axis,
            semi_axis,
            semi_imag_axis,
            t0,
            t1,
            to_cadio_uv,
        ) else {
            return Ok(Err(PcurveDecode::Fallback(
                "degenerate or unbounded 2D HYPERBOLA pcurve".to_owned(),
            )));
        };
        Ok(Ok(PCurve::Nurbs2(spline2)))
    }

    /// Exact rational degree-2 `CurveDef::Nurbs` for a bounded 3D `HYPERBOLA` on `[t0, t1]`.
    pub(super) fn hyperbola_nurbs(
        &self,
        number: u64,
        placement: u64,
        semi_axis: f64,
        semi_imag_axis: f64,
        t_range: (f64, f64),
        scale: f64,
    ) -> Result<CurveDef, StepError> {
        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
        let y_axis = normal.cross(x_axis);
        let (a, b) = (semi_axis / scale, semi_imag_axis / scale);
        if !(a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0) {
            return Err(StepError::Unsupported(format!(
                "HYPERBOLA #{number} has invalid semi-axes ({semi_axis}, {semi_imag_axis})"
            )));
        }
        hyperbola_nurbs_3d(number, origin, x_axis, y_axis, a, b, t_range.0, t_range.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_quadratic_hyperbola_matches_exact_analytic_equation_across_spans_and_reversals() {
        let origin = Point3::new(10.5, 6.062_177_826_491, 22.0);
        let normal = Vector3::new(-0.866_025_403_784_438_6, -0.5, 0.0);
        let x_axis = Vector3::new(0.0, 0.0, -1.0);
        let y_axis = normal.cross(x_axis);
        let (a, b) = (12.124_355_652_982, 7.5);

        for (t0, t1, expected_segs) in [
            (-0.55_f64, 0.55_f64, 2usize),
            (0.65_f64, -0.45_f64, 2usize),
            (-2.4_f64, 2.4_f64, 5usize),
            (1.19_f64, 1.49_f64, 1usize),
        ] {
            let CurveDef::Nurbs(nc) =
                hyperbola_nurbs_3d(1, origin, x_axis, y_axis, a, b, t0, t1).expect("exact nurbs")
            else {
                panic!("expected CurveDef::Nurbs");
            };
            assert_eq!(nc.degree, 2);
            assert_eq!(nc.control.len(), 2 * expected_segs + 1);
            assert!(nc.validate().is_ok());
            assert!(nc.weights.iter().all(|&w| (1.0..=1.2).contains(&w)));

            let p_start = eval_hyperbola_3d(origin, x_axis, y_axis, a, b, t0);
            let p_end = eval_hyperbola_3d(origin, x_axis, y_axis, a, b, t1);
            assert!(nc.point_at(0.0).distance(p_start) < 1e-12);
            assert!(nc.point_at(1.0).distance(p_end) < 1e-12);

            for i in 0..=40 {
                let u = i as f64 / 40.0;
                let pt = nc.point_at(u);
                let (t_inv, residual) = invert_hyperbola_3d(origin, x_axis, y_axis, a, b, pt);
                assert!(
                    residual < 1e-12,
                    "u={u} on [{t0}, {t1}] diverged from exact hyperbola by {residual:.3e}"
                );
                let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
                assert!((lo - 1e-9..=hi + 1e-9).contains(&t_inv));
            }
        }
    }

    #[test]
    fn hyperbola_rejects_degenerate_and_unbounded_trims() {
        let o = Point3::new(0.0, 0.0, 0.0);
        let x = Vector3::new(1.0, 0.0, 0.0);
        let y = Vector3::new(0.0, 1.0, 0.0);
        assert!(hyperbola_nurbs_3d(1, o, x, y, 2.0, 3.0, 0.5, 0.5).is_err());
        assert!(hyperbola_nurbs_3d(1, o, x, y, 2.0, 3.0, f64::NAN, 1.0).is_err());
        assert!(hyperbola_nurbs_3d(1, o, x, y, 2.0, 3.0, 0.0, 1000.0).is_err());
    }
}
