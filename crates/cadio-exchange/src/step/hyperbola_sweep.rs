//! Swept-surface (`SURFACE_OF_LINEAR_EXTRUSION`, `SURFACE_OF_REVOLUTION`, chained
//! `OFFSET_SURFACE`) generator-bound inference and `COMPOSITE_CURVE_SEGMENT` native parameter
//! mapping for ISO 10303-42 `HYPERBOLA` curves.

use super::hyperbola::{
    CompositeParamMap, HyperbolaTrimFrame, eval_hyperbola_3d, invert_hyperbola_3d,
    invert_offset_hyperbola_3d,
};
use super::*;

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

/// Invert a face vertex `pt` onto an `OFFSET_SURFACE` (signed distance `d`) over a
/// `SURFACE_OF_LINEAR_EXTRUSION` whose generator is `HYPERBOLA(O, X, Y, a, b)` along unit `dir`.
#[allow(clippy::too_many_arguments)]
fn invert_offset_extruded_hyperbola(
    origin: Point3,
    normal: Vector3,
    x_axis: Vector3,
    y_axis: Vector3,
    a: f64,
    b: f64,
    dir: Vector3,
    d: f64,
    pt: Point3,
) -> Option<f64> {
    let eval_q = |t: f64| -> Option<Point3> {
        let (sh, ch) = (t.sinh(), t.cosh());
        let p = origin + x_axis * (a * ch) + y_axis * (b * sh);
        if d.abs() <= 1e-12 {
            return Some(p);
        }
        let dp = x_axis * (a * sh) + y_axis * (b * ch);
        let n = dp.cross(dir).normalized()?;
        let q = p + n * d;
        (q.x.is_finite() && q.y.is_finite() && q.z.is_finite()).then_some(q)
    };
    let line_dist =
        |t: f64| -> f64 { eval_q(t).map_or(f64::INFINITY, |q| (q - pt).cross(dir).length()) };
    let denom = dir.dot(normal);
    if denom.abs() <= 1e-9 {
        let perp = normal.cross(dir);
        let roots = solve_hyperbolic_linear(
            a * x_axis.dot(perp),
            b * y_axis.dot(perp),
            (pt - origin).dot(perp),
        );
        return roots.into_iter().min_by(|&t1, &t2| {
            let d1 = line_dist(t1);
            let d2 = line_dist(t2);
            d1.partial_cmp(&d2).unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    let s_proj = (pt - origin).dot(normal) / denom;
    let pt_plane = pt + dir * (-s_proj);
    if d.abs() <= 1e-12 {
        let (t, _) = invert_hyperbola_3d(origin, x_axis, y_axis, a, b, pt_plane);
        return t.is_finite().then_some(t);
    }
    let y_rel = (pt_plane - origin).dot(y_axis);
    let pad = d.abs() * (1.0 + 1.0 / denom.abs()) + a.max(b) * 1e-2 + 1e-2;
    let t_lo = ((y_rel - pad) / b).asinh();
    let t_hi = ((y_rel + pad) / b).asinh();
    if !(t_lo.is_finite() && t_hi.is_finite() && t_hi > t_lo) {
        return None;
    }
    let samples = if t_hi - t_lo > 8.0 {
        256usize
    } else {
        128usize
    };
    let mut grid = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let t = t_lo + (t_hi - t_lo) * (i as f64 / samples as f64);
        grid.push(line_dist(t));
    }
    let mut best: Option<(f64, f64)> = None;
    for i in 0..=samples {
        if !grid[i].is_finite() {
            continue;
        }
        let is_min = (i == 0 || grid[i] <= grid[i - 1]) && (i == samples || grid[i] <= grid[i + 1]);
        if !is_min {
            continue;
        }
        let mut left = t_lo + (t_hi - t_lo) * (i.saturating_sub(1) as f64 / samples as f64);
        let mut right = t_lo + (t_hi - t_lo) * ((i + 1).min(samples) as f64 / samples as f64);
        for _ in 0..80 {
            let third = (right - left) / 3.0;
            let m1 = left + third;
            let m2 = right - third;
            if line_dist(m1) <= line_dist(m2) {
                right = m2;
            } else {
                left = m1;
            }
        }
        let t = 0.5 * (left + right);
        let dist = line_dist(t);
        if dist.is_finite() && best.is_none_or(|(_, bd)| dist < bd) {
            best = Some((t, dist));
        }
    }
    best.map(|(t, _)| t)
}

/// Invert a face vertex `pt` onto an `OFFSET_SURFACE` (signed distance `d`) over a
/// `SURFACE_OF_REVOLUTION` whose generator is `HYPERBOLA(O, X, Y, a, b)` about
/// `(axis_origin, axis_dir)`.
#[allow(clippy::too_many_arguments)]
fn invert_offset_revolved_hyperbola(
    origin: Point3,
    x_axis: Vector3,
    y_axis: Vector3,
    a: f64,
    b: f64,
    axis_origin: Point3,
    axis_dir: Vector3,
    d: f64,
    pt: Point3,
) -> Option<f64> {
    if d.abs() <= 1e-12 {
        return invert_revolved_hyperbola(origin, x_axis, y_axis, a, b, axis_origin, axis_dir, pt);
    }
    let rel_v = pt - axis_origin;
    let z_v = rel_v.dot(axis_dir);
    let r_v = (rel_v - axis_dir * z_v).length();
    let r_bound =
        rel_v.length() + d.abs() + (origin - axis_origin).length() + a.max(b) * 1e-2 + 1e-2;
    let t_lim = (r_bound / b).asinh();
    if !(t_lim.is_finite() && t_lim > 0.0) {
        return None;
    }
    let eval_zr = |t: f64| -> Option<(f64, f64, Point3)> {
        let (sh, ch) = (t.sinh(), t.cosh());
        let p = origin + x_axis * (a * ch) + y_axis * (b * sh);
        let dp = x_axis * (a * sh) + y_axis * (b * ch);
        let off = p - axis_origin;
        let du = axis_dir.cross(off);
        let n = du.cross(dp).normalized()?;
        let q = off + n * d;
        let z = q.dot(axis_dir);
        let r = (q - axis_dir * z).length();
        let q_pt = axis_origin + q;
        (z.is_finite() && r.is_finite()).then_some((z, r, q_pt))
    };
    let err_at =
        |t: f64| -> f64 { eval_zr(t).map_or(f64::INFINITY, |(z, r, _)| (z - z_v).hypot(r - r_v)) };
    let (t_lo, t_hi) = (-t_lim, t_lim);
    let samples = if t_hi - t_lo > 8.0 {
        256usize
    } else {
        128usize
    };
    let mut grid = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let t = t_lo + (t_hi - t_lo) * (i as f64 / samples as f64);
        grid.push(err_at(t));
    }
    let tol = 1e-7 * r_v.max(a).max(b).max(d.abs()).max(1.0);
    let mut best: Option<(f64, f64, f64)> = None;
    for i in 0..=samples {
        if !grid[i].is_finite() {
            continue;
        }
        let is_min = (i == 0 || grid[i] <= grid[i - 1]) && (i == samples || grid[i] <= grid[i + 1]);
        if !is_min {
            continue;
        }
        let mut left = t_lo + (t_hi - t_lo) * (i.saturating_sub(1) as f64 / samples as f64);
        let mut right = t_lo + (t_hi - t_lo) * ((i + 1).min(samples) as f64 / samples as f64);
        for _ in 0..80 {
            let third = (right - left) / 3.0;
            let m1 = left + third;
            let m2 = right - third;
            if err_at(m1) <= err_at(m2) {
                right = m2;
            } else {
                left = m1;
            }
        }
        let t = 0.5 * (left + right);
        let Some((z, r, q_pt)) = eval_zr(t) else {
            continue;
        };
        let err = (z - z_v).hypot(r - r_v);
        let d_pt = q_pt.distance(pt);
        if !(err.is_finite() && d_pt.is_finite()) {
            continue;
        }
        let replace = match best {
            None => true,
            Some((b_err, b_d, b_t)) => {
                if (err - b_err).abs() > tol {
                    err < b_err
                } else if (d_pt - b_d).abs() > tol {
                    d_pt < b_d
                } else {
                    t >= 0.0 && b_t < 0.0
                }
            }
        };
        if replace {
            best = Some((err, d_pt, t));
        }
    }
    best.map(|(_, _, t)| t)
}

impl Part21 {
    /// Infer `[t0, t1]` for an untrimmed `HYPERBOLA` used as a surface generator by undoing each
    /// owning `SURFACE_OF_LINEAR_EXTRUSION` / `SURFACE_OF_REVOLUTION` sweep (including through
    /// chained `OFFSET_SURFACE` wrappers) on its face vertices.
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
        let surface_by_id: BTreeMap<u64, &SurfaceEntity> =
            self.surfaces.iter().map(|(sid, s)| (*sid, s)).collect();
        let mut matching_surfaces: BTreeMap<u64, (SurfaceEntity, f64)> = BTreeMap::new();
        for &(sid, _) in &self.surfaces {
            let mut cur_id = sid;
            let mut total_offset = 0.0_f64;
            let mut visited = BTreeSet::new();
            for _ in 0..8 {
                if !visited.insert(cur_id) {
                    break;
                }
                let Some(s) = surface_by_id.get(&cur_id).copied() else {
                    break;
                };
                match s {
                    SurfaceEntity::Offset {
                        basis_surface,
                        distance,
                    } => {
                        if !distance.is_finite() {
                            break;
                        }
                        total_offset += *distance / scale;
                        cur_id = *basis_surface;
                    }
                    SurfaceEntity::Extrusion { generator, .. }
                    | SurfaceEntity::Revolution { generator, .. } => {
                        if self.unwrap_curve_alias(*generator).ok() == Some(curve_ref)
                            && total_offset.is_finite()
                        {
                            matching_surfaces.insert(sid, (s.clone(), total_offset));
                        }
                        break;
                    }
                    _ => break,
                }
            }
        }
        let mut t_min = f64::INFINITY;
        let mut t_max = f64::NEG_INFINITY;
        let mut record_vertex = |surf: &SurfaceEntity, offset_dist: f64, pt: Point3| {
            let t_opt = match surf {
                SurfaceEntity::Extrusion { direction, .. } => {
                    self.vector_direction(*direction).ok().and_then(|dir| {
                        invert_offset_extruded_hyperbola(
                            origin,
                            normal,
                            x_axis,
                            y_axis,
                            a,
                            b,
                            dir,
                            offset_dist,
                            pt,
                        )
                    })
                }
                SurfaceEntity::Revolution { axis, .. } => self
                    .axis1_at(*axis, scale)
                    .ok()
                    .and_then(|(axis_origin, axis_dir)| {
                        invert_offset_revolved_hyperbola(
                            origin,
                            x_axis,
                            y_axis,
                            a,
                            b,
                            axis_origin,
                            axis_dir,
                            offset_dist,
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
            let Some((surf, offset_dist)) = matching_surfaces.get(&face.surface) else {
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
                    record_vertex(surf, *offset_dist, pt);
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
                            record_vertex(surf, *offset_dist, pt);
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

    /// If `curve_ref` wraps a `HYPERBOLA` (directly, through nested `TRIMMED_CURVE`s, or via
    /// `OFFSET_CURVE_3D`), analytically invert `pt` into native hyperbolic parameter `t`.
    pub(super) fn invert_hyperbola_chain_point(
        &self,
        mut curve_ref: u64,
        pt: Point3,
        scale: f64,
    ) -> Result<Option<f64>, StepError> {
        for _ in 0..8 {
            curve_ref = self.unwrap_curve_alias(curve_ref)?;
            match self.curve_entity(curve_ref).cloned() {
                Some(CurveEntity::Hyperbola {
                    placement,
                    semi_axis,
                    semi_imag_axis,
                }) => {
                    let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
                    let y_axis = normal.cross(x_axis);
                    let (a, b) = (semi_axis / scale, semi_imag_axis / scale);
                    let (t, _) = invert_hyperbola_3d(origin, x_axis, y_axis, a, b, pt);
                    return Ok(t.is_finite().then_some(t));
                }
                Some(CurveEntity::Offset3d {
                    basis,
                    distance,
                    ref_direction,
                }) => {
                    let inner = self.unwrap_curve_alias(basis)?;
                    if let Some(CurveEntity::Hyperbola {
                        placement,
                        semi_axis,
                        semi_imag_axis,
                    }) = self.curve_entity(inner).cloned()
                    {
                        let ref_dir = self.axis_at(ref_direction)?;
                        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
                        let y_axis = normal.cross(x_axis);
                        let (a, b, d) =
                            (semi_axis / scale, semi_imag_axis / scale, distance / scale);
                        if let Some((t, _)) =
                            invert_offset_hyperbola_3d(origin, x_axis, y_axis, a, b, d, ref_dir, pt)
                        {
                            return Ok(t.is_finite().then_some(t));
                        }
                    }
                    return Ok(None);
                }
                Some(CurveEntity::Trimmed { basis, .. }) => curve_ref = basis,
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// Recursively extract the frame and ordered bounds when `curve_ref` is a `HYPERBOLA` or
    /// (nested) `TRIMMED_CURVE` on a `HYPERBOLA`.
    fn hyperbola_trimmed_frame_and_range(
        &self,
        curve_ref: u64,
        scale: f64,
        depth: usize,
    ) -> Result<Option<HyperbolaTrimFrame>, StepError> {
        if depth > 8 {
            return Ok(None);
        }
        let id = self.unwrap_curve_alias(curve_ref)?;
        match self.curve_entity(id).cloned() {
            Some(CurveEntity::Hyperbola {
                placement,
                semi_axis,
                semi_imag_axis,
            }) => {
                let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
                let y_axis = normal.cross(x_axis);
                let (a, b) = (semi_axis / scale, semi_imag_axis / scale);
                let (t0, t1) = self.infer_hyperbola_generator_range(
                    id,
                    placement,
                    semi_axis,
                    semi_imag_axis,
                    scale,
                )?;
                Ok(Some(HyperbolaTrimFrame {
                    origin,
                    x_axis,
                    y_axis,
                    a,
                    b,
                    t0,
                    t1,
                }))
            }
            Some(CurveEntity::Trimmed {
                basis,
                trims,
                trim_points,
                sense,
            }) => self.resolve_nested_hyperbola_trim_range(
                id,
                basis,
                trims,
                trim_points,
                sense,
                scale,
                depth + 1,
            ),
            _ => Ok(None),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_nested_hyperbola_trim_range(
        &self,
        item_ref: u64,
        basis: u64,
        trims: [Option<f64>; 2],
        trim_points: [Option<u64>; 2],
        sense: bool,
        scale: f64,
        depth: usize,
    ) -> Result<Option<HyperbolaTrimFrame>, StepError> {
        if depth > 8 {
            return Ok(None);
        }
        let inner = self.unwrap_curve_alias(basis)?;
        match self.curve_entity(inner).cloned() {
            Some(CurveEntity::Hyperbola {
                placement,
                semi_axis,
                semi_imag_axis,
            }) => {
                let p0 = trim_points[0]
                    .map(|id| self.point_at(id, scale))
                    .transpose()?;
                let p1 = trim_points[1]
                    .map(|id| self.point_at(id, scale))
                    .transpose()?;
                Ok(Some(self.resolve_hyperbola_trim_bounds(
                    item_ref,
                    inner,
                    placement,
                    semi_axis,
                    semi_imag_axis,
                    trims,
                    [p0, p1],
                    sense,
                    scale,
                )?))
            }
            Some(CurveEntity::Trimmed {
                basis: inner_basis,
                trims: inner_trims,
                trim_points: inner_trim_points,
                sense: inner_sense,
            }) => {
                let (fallback_start_idx, fallback_end_idx) = if sense { (0, 1) } else { (1, 0) };
                let (t0, p0_ref) = if trims[0].is_some() || trim_points[0].is_some() {
                    (trims[0], trim_points[0])
                } else {
                    (
                        inner_trims[fallback_start_idx],
                        inner_trim_points[fallback_start_idx],
                    )
                };
                let (t1, p1_ref) = if trims[1].is_some() || trim_points[1].is_some() {
                    (trims[1], trim_points[1])
                } else {
                    (
                        inner_trims[fallback_end_idx],
                        inner_trim_points[fallback_end_idx],
                    )
                };
                self.resolve_nested_hyperbola_trim_range(
                    item_ref,
                    inner_basis,
                    [t0, t1],
                    [p0_ref, p1_ref],
                    sense == inner_sense,
                    scale,
                    depth + 1,
                )
            }
            _ => Ok(None),
        }
    }

    /// Determine the native STEP-to-NURBS parameter mapping for one `COMPOSITE_CURVE_SEGMENT`.
    pub(super) fn composite_segment_param_map(
        &self,
        parent_ref: u64,
        native_def: &CurveDef,
        scale: f64,
        depth: usize,
    ) -> Result<CompositeParamMap, StepError> {
        if matches!(
            native_def,
            CurveDef::Circle { .. } | CurveDef::Ellipse { .. }
        ) {
            return Ok(CompositeParamMap::AngularConic);
        }
        if let Some(frame) = self.hyperbola_trimmed_frame_and_range(parent_ref, scale, depth)? {
            return Ok(CompositeParamMap::Hyperbola {
                t_start: frame.t0,
                t_end: frame.t1,
            });
        }
        let id = self.unwrap_curve_alias(parent_ref)?;
        match self.curve_entity(id).cloned() {
            Some(CurveEntity::Offset3d {
                basis,
                distance,
                ref_direction,
            }) => {
                if let Some(frame) =
                    self.hyperbola_trimmed_frame_and_range(basis, scale, depth + 1)?
                {
                    let ref_dir = self.axis_at(ref_direction)?;
                    let signed_d = if frame.t0 <= frame.t1 {
                        distance / scale
                    } else {
                        -(distance / scale)
                    };
                    return Ok(CompositeParamMap::OffsetHyperbola {
                        origin: frame.origin,
                        x_axis: frame.x_axis,
                        y_axis: frame.y_axis,
                        a: frame.a,
                        b: frame.b,
                        d: signed_d,
                        ref_dir,
                        t_start: frame.t0,
                        t_end: frame.t1,
                    });
                }
            }
            Some(CurveEntity::Trimmed {
                basis,
                trims,
                trim_points,
                sense,
            }) => {
                let base_id = self.unwrap_curve_alias(basis)?;
                if let Some(CurveEntity::Offset3d {
                    basis: off_basis,
                    distance,
                    ref_direction,
                }) = self.curve_entity(base_id).cloned()
                {
                    let off_root = self.unwrap_curve_alias(off_basis)?;
                    if let Some(CurveEntity::Hyperbola {
                        placement,
                        semi_axis,
                        semi_imag_axis,
                    }) = self.curve_entity(off_root).cloned()
                    {
                        let ref_dir = self.axis_at(ref_direction)?;
                        let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
                        let y_axis = normal.cross(x_axis);
                        let (a, b, d) =
                            (semi_axis / scale, semi_imag_axis / scale, distance / scale);
                        let p0 = trim_points[0]
                            .map(|pid| self.point_at(pid, scale))
                            .transpose()?;
                        let p1 = trim_points[1]
                            .map(|pid| self.point_at(pid, scale))
                            .transpose()?;
                        let t0 = match (p0, trims[0]) {
                            (Some(pt), _) => invert_offset_hyperbola_3d(
                                origin, x_axis, y_axis, a, b, d, ref_dir, pt,
                            )
                            .map(|(t, _)| t),
                            (None, Some(v)) => Some(v),
                            (None, None) => None,
                        };
                        let t1 = match (p1, trims[1]) {
                            (Some(pt), _) => invert_offset_hyperbola_3d(
                                origin, x_axis, y_axis, a, b, d, ref_dir, pt,
                            )
                            .map(|(t, _)| t),
                            (None, Some(v)) => Some(v),
                            (None, None) => None,
                        };
                        if let (Some(t0), Some(t1)) = (t0, t1) {
                            let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
                            let (t_start, t_end) = if sense { (lo, hi) } else { (hi, lo) };
                            return Ok(CompositeParamMap::OffsetHyperbola {
                                origin,
                                x_axis,
                                y_axis,
                                a,
                                b,
                                d,
                                ref_dir,
                                t_start,
                                t_end,
                            });
                        }
                    } else if trim_points[0].is_none()
                        && trim_points[1].is_none()
                        && let Some(frame) = self.resolve_nested_hyperbola_trim_range(
                            id,
                            off_root,
                            if sense { trims } else { [trims[1], trims[0]] },
                            [None, None],
                            true,
                            scale,
                            depth + 1,
                        )?
                    {
                        let ref_dir = self.axis_at(ref_direction)?;
                        let signed_d = if frame.t0 <= frame.t1 {
                            distance / scale
                        } else {
                            -(distance / scale)
                        };
                        let (t_start, t_end) = if sense {
                            (frame.t0, frame.t1)
                        } else {
                            (frame.t1, frame.t0)
                        };
                        return Ok(CompositeParamMap::OffsetHyperbola {
                            origin: frame.origin,
                            x_axis: frame.x_axis,
                            y_axis: frame.y_axis,
                            a: frame.a,
                            b: frame.b,
                            d: signed_d,
                            ref_dir,
                            t_start,
                            t_end,
                        });
                    }
                }
            }
            _ => {}
        }
        Ok(CompositeParamMap::Linear)
    }
}
