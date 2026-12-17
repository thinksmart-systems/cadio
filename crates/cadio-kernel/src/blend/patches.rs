use super::*;

#[derive(Clone, Copy)]
pub(super) struct Loose {
    pub(super) key: Piece,
    pub(super) edge: EntityId,
    pub(super) ends: [EntityId; 2],
    /// The direction a face that already carries this piece leaves for the next one.
    pub(super) forced: Option<[EntityId; 2]>,
}

/// The pieces as one closed run, each with the sense that runs it.
pub(super) fn cyclic(loose: &[Loose]) -> Option<Vec<(Piece, EntityId, Sense)>> {
    if loose.is_empty() {
        return None;
    }
    let attempt = |start: usize, flipped: bool| -> Option<Vec<(Piece, EntityId, Sense)>> {
        let mut used = vec![false; loose.len()];
        let origin = if flipped {
            loose[start].ends[1]
        } else {
            loose[start].ends[0]
        };
        if let Some([from, _]) = loose[start].forced
            && from != origin
        {
            return None;
        }
        used[start] = true;
        let mut at = if flipped {
            loose[start].ends[0]
        } else {
            loose[start].ends[1]
        };
        let mut out = vec![(
            loose[start].key,
            loose[start].edge,
            if flipped {
                Sense::Reversed
            } else {
                Sense::Forward
            },
        )];
        while out.len() < loose.len() {
            let mut step: Option<(usize, Sense, EntityId)> = None;
            for (index, piece) in loose.iter().enumerate() {
                if used[index] {
                    continue;
                }
                let (sense, next) = if piece.ends[0] == at {
                    (Sense::Forward, piece.ends[1])
                } else if piece.ends[1] == at {
                    (Sense::Reversed, piece.ends[0])
                } else {
                    continue;
                };
                if let Some([from, _]) = piece.forced
                    && from != at
                {
                    continue;
                }
                step = Some((index, sense, next));
                break;
            }
            let (index, sense, next) = step?;
            used[index] = true;
            out.push((loose[index].key, loose[index].edge, sense));
            at = next;
        }
        (at == origin).then_some(out)
    };
    for start in 0..loose.len() {
        for flipped in [false, true] {
            if let Some(found) = attempt(start, flipped) {
                return Some(found);
            }
        }
    }
    None
}

pub(super) fn line_between(from: Point3, to: Point3) -> CurveDef {
    CurveDef::line(from, to)
}

/// The short arc from `from` to `to` about `centre`, in the plane square to `normal`.
pub(super) fn arc_between(
    centre: Point3,
    normal: Vector3,
    radius: f64,
    from: Point3,
    to: Point3,
) -> Option<CurveDef> {
    let normal = normal.normalized()?;
    let (right, up) = CurveDef::basis(normal);
    let angle = |point: Point3| {
        let offset = point - centre;
        offset.dot(up).atan2(offset.dot(right))
    };
    let start = angle(from);
    let mut span = angle(to) - start;
    while span > std::f64::consts::PI {
        span -= TAU;
    }
    while span < -std::f64::consts::PI {
        span += TAU;
    }
    if span.abs() <= 1e-9 {
        return None;
    }
    Some(CurveDef::Circle {
        centre,
        normal,
        radius,
        start,
        span,
    })
}

/// Exact ellipse intersection arc of `Cylinder(centre, plan.direction, radius)` with the
/// transverse end plane `far` at `vertex`, running from `from` to `to`.
pub(super) fn ellipse_cross_between(
    body: &Body,
    plan: &Plan,
    vertex: EntityId,
    centre: Point3,
    radius: f64,
    from: Point3,
    to: Point3,
) -> Option<CurveDef> {
    let mut far_plane: Option<(Point3, Vector3)> = None;
    for shell in &body.shells {
        for face in &shell.faces {
            if plan.side_of(face.id).is_some() {
                continue;
            }
            let touches = face.loops.iter().any(|l| {
                l.coedges.iter().any(|c| {
                    body.edge(c.edge)
                        .is_some_and(|e| e.vertices.contains(&vertex))
                })
            });
            if touches
                && let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface)
                && let Some(n) = normal.normalized()
            {
                far_plane = Some((*origin, n));
                break;
            }
        }
    }
    let (origin, far_n) = far_plane?;
    let d = plan.direction.normalized()?;
    let denom = d.dot(far_n);
    if denom.abs() <= 1e-9 {
        return None;
    }
    let c_e = centre + d * ((origin - centre).dot(far_n) / denom);
    let minor_dir = d.cross(far_n).normalized()?;
    let v_perp = d.cross(minor_dir).normalized()?;
    let major_vec = v_perp - d * (v_perp.dot(far_n) / denom);
    let major = radius * major_vec.length();
    let x_axis = major_vec.normalized()?;
    let ell_normal = x_axis.cross(minor_dir).normalized()?;
    let angle = |p: Point3| {
        let off = p - c_e;
        (off.dot(minor_dir) / radius).atan2(off.dot(x_axis) / major)
    };
    let start = angle(from);
    let mut span = angle(to) - start;
    while span > std::f64::consts::PI {
        span -= TAU;
    }
    while span < -std::f64::consts::PI {
        span += TAU;
    }
    if span.abs() <= 1e-9 {
        return None;
    }
    Some(CurveDef::Ellipse {
        centre: c_e,
        normal: ell_normal,
        x_axis,
        major,
        minor: radius,
        start,
        span,
    })
}

/// Geodesic curve on a cylinder `(centre, direction, radius)` from `from` to `to`.
/// Returns an exact `Circle` arc when `from` and `to` lie in a common cross-section plane,
/// or a cubic `NurbsCurve` along the cylinder's `(u, theta)` geodesic otherwise.
pub(super) fn cylinder_curve_between(
    centre: Point3,
    direction: Vector3,
    radius: f64,
    from: Point3,
    to: Point3,
    tolerance: Tolerance,
) -> Result<CurveDef, KernelError> {
    let axis = direction.normalized().ok_or(KernelError::Degenerate {
        what: "cylinder direction is zero",
    })?;
    let u0 = (from - centre).dot(axis);
    let u1 = (to - centre).dot(axis);
    if (u1 - u0).abs() <= tolerance.linear() * 16.0 {
        let mid_centre = centre + axis * (0.5 * (u0 + u1));
        if let Some(arc) = arc_between(mid_centre, axis, radius, from, to) {
            return Ok(arc);
        }
    }
    let (right, up) = CurveDef::basis(axis);
    let angle_of = |p: Point3| {
        let d = p - centre;
        d.dot(up).atan2(d.dot(right))
    };
    let th0 = angle_of(from);
    let mut dth = angle_of(to) - th0;
    while dth > std::f64::consts::PI {
        dth -= TAU;
    }
    while dth < -std::f64::consts::PI {
        dth += TAU;
    }
    let eval = |t: f64| {
        let u = u0 + (u1 - u0) * t;
        let th = th0 + dth * t;
        let (s, c) = th.sin_cos();
        centre + axis * u + (right * c + up * s) * radius
    };
    let fit_tol = (tolerance.linear() * 0.01).clamp(1e-11, 1e-8);
    let nurbs = crate::nurbs_ops::fit_cubic_curve(eval, fit_tol, 128)?;
    Ok(CurveDef::Nurbs(nurbs))
}

/// Evaluate an oriented curve at `t in [0, 1]`.
pub(super) fn eval_oriented_curve(curve: &CurveDef, sense: Sense, t: f64) -> Point3 {
    let u = match sense {
        Sense::Forward => t,
        Sense::Reversed => 1.0 - t,
    };
    curve.point_at(u)
}

/// Cubic B-spline basis values `N_{i,3}(t)` on a clamped knot vector.
fn cubic_bspline_basis(knots: &[f64], n_ctrl: usize, t: f64) -> Vec<f64> {
    let mut basis = vec![0.0; n_ctrl];
    let t = t.clamp(knots[0], knots[knots.len() - 1]);
    // Degree 0
    for i in 0..n_ctrl {
        let in_span = if t >= knots[knots.len() - 1] {
            i == n_ctrl - 1
        } else {
            t >= knots[i] && t < knots[i + 1]
        };
        if in_span {
            basis[i] = 1.0;
        }
    }
    // Elevate to degree 3
    for deg in 1..=3 {
        let mut next = vec![0.0; n_ctrl];
        for i in 0..n_ctrl {
            let d1 = knots[i + deg] - knots[i];
            let d2 = knots[i + deg + 1] - knots[i + 1];
            let a = if d1.abs() > 1e-15 {
                (t - knots[i]) / d1 * basis[i]
            } else {
                0.0
            };
            let b = if d2.abs() > 1e-15 && i + 1 < n_ctrl {
                (knots[i + deg + 1] - t) / d2 * basis[i + 1]
            } else {
                0.0
            };
            next[i] = a + b;
        }
        basis = next;
    }
    basis
}

/// Choose an adaptive spine sample count bounded by chordal sagitta and `RadiusLaw` variation.
pub(super) fn adaptive_spine_samples(
    eval: impl Fn(f64) -> Point3,
    law: Option<&RadiusLaw>,
    closed: bool,
    tolerance: Tolerance,
) -> usize {
    const PROBE_SEGMENTS: usize = 16;
    let mut total_len = 0.0;
    let mut max_sagitta = 0.0_f64;
    let mut prev = eval(0.0);
    for i in 0..PROBE_SEGMENTS {
        let t0 = i as f64 / PROBE_SEGMENTS as f64;
        let t1 = (i + 1) as f64 / PROBE_SEGMENTS as f64;
        let tm = 0.5 * (t0 + t1);
        let next = eval(t1);
        let mid = eval(tm);
        total_len += prev.distance(next);
        let chord_mid = Point3::new(
            0.5 * (prev.x + next.x),
            0.5 * (prev.y + next.y),
            0.5 * (prev.z + next.z),
        );
        max_sagitta = max_sagitta.max(mid.distance(chord_mid));
        prev = next;
    }

    let chord_tol = (tolerance.linear() * 1.0e4)
        .max(total_len * 1.0e-3)
        .max(1.0e-3);
    let n_geom = if max_sagitta <= 1.0e-9 {
        0usize
    } else {
        (PROBE_SEGMENTS as f64 * (max_sagitta / chord_tol).sqrt()).ceil() as usize
    };

    let law_tol = (tolerance.linear() * 1.0e3).max(1.0e-3);
    let n_law = match law {
        None | Some(RadiusLaw::Constant(_)) | Some(RadiusLaw::Linear { .. }) => 0usize,
        Some(RadiusLaw::Smooth { start, end }) => {
            let dr = (end - start).abs();
            if dr <= law_tol {
                0usize
            } else {
                (0.75 * dr / law_tol).sqrt().ceil() as usize
            }
        }
        Some(RadiusLaw::Table(pts)) => pts.len().saturating_mul(16).max(48),
    };

    let raw = n_geom.max(n_law);
    if closed {
        raw.clamp(24, 64)
    } else {
        raw.clamp(12, 48)
    }
}

/// Extrapolate `surface` along `side` only when that parameter direction is polynomial or low-span
/// (at most 2 spans), avoiding knot/control-point explosion on multi-span fitted surfaces.
pub(super) fn extrapolate_surface_if_low_span(
    surface: &mut NurbsSurface,
    side: crate::nurbs_ops::SurfaceSide,
    distance: f64,
) {
    let (knots, degree) = match side {
        crate::nurbs_ops::SurfaceSide::LowU | crate::nurbs_ops::SurfaceSide::HighU => {
            (&surface.knots_u, surface.degree_u)
        }
        crate::nurbs_ops::SurfaceSide::LowV | crate::nurbs_ops::SurfaceSide::HighV => {
            (&surface.knots_v, surface.degree_v)
        }
    };
    let clamped_pad = degree + 1;
    let interior_len = knots.len().saturating_sub(2 * clamped_pad);
    if interior_len > degree {
        return;
    }
    if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(surface, side, distance) {
        *surface = ext;
    }
}

/// Build a uniform clamped cubic B-spline knot vector with `spans` spans.
pub(super) fn uniform_cubic_knots(spans: usize) -> Vec<f64> {
    let n = spans + 3;
    let mut knots = Vec::with_capacity(n + 4);
    knots.extend(std::iter::repeat_n(0.0, 4));
    for i in 1..spans {
        knots.push(i as f64 / spans as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, 4));
    knots
}

/// Interpolate `eval(t)` at Greville abscissae on a uniform clamped cubic B-spline with `spans` spans.
pub(super) fn fit_uniform_cubic(
    eval: impl Fn(f64) -> Point3,
    spans: usize,
) -> Result<Vec<Point3>, KernelError> {
    let n = spans + 3;
    let knots = uniform_cubic_knots(spans);
    let greville: Vec<f64> = (0..n)
        .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
        .collect();
    let mut mat = vec![vec![0.0; n + 3]; n];
    for (row, &g) in greville.iter().enumerate() {
        let b = cubic_bspline_basis(&knots, n, g);
        mat[row][..n].copy_from_slice(&b[..n]);
        let pt = eval(g);
        mat[row][n] = pt.x;
        mat[row][n + 1] = pt.y;
        mat[row][n + 2] = pt.z;
    }
    // Gaussian elimination with partial pivoting
    for col in 0..n {
        let pivot = (col..n)
            .max_by(|a, b| mat[*a][col].abs().total_cmp(&mat[*b][col].abs()))
            .ok_or(KernelError::Degenerate {
                what: "singular cubic spline interpolation matrix",
            })?;
        if mat[pivot][col].abs() <= 1e-14 {
            return Err(KernelError::Degenerate {
                what: "singular cubic spline interpolation matrix",
            });
        }
        mat.swap(col, pivot);
        let diag = mat[col][col];
        for val in &mut mat[col][col..(n + 3)] {
            *val /= diag;
        }
        for r in 0..n {
            if r == col {
                continue;
            }
            let factor = mat[r][col];
            let (row_r, row_col) = if r < col {
                let (lo, hi) = mat.split_at_mut(col);
                (&mut lo[r], &hi[0])
            } else {
                let (lo, hi) = mat.split_at_mut(r);
                (&mut hi[0], &lo[col])
            };
            for (dst, &src) in row_r[col..(n + 3)].iter_mut().zip(&row_col[col..(n + 3)]) {
                *dst -= factor * src;
            }
        }
    }
    Ok((0..n)
        .map(|i| Point3::new(mat[i][n], mat[i][n + 1], mat[i][n + 2]))
        .collect())
}

/// Build a bicubic `NurbsSurface` bilinear Coons patch from 4 oriented boundary curves
/// `(c0: P0->P1, c1: P1->P2, c2: P2->P3, c3: P3->P0)`.
pub(super) fn coons_patch_surface_4(
    curves: &[(CurveDef, Sense)],
    _tolerance: Tolerance,
) -> Result<NurbsSurface, KernelError> {
    if curves.len() != 4 {
        return Err(KernelError::Degenerate {
            what: "Coons patch requires four boundary curves",
        });
    }
    let spans = 4usize;
    let n = spans + 3;
    let knots = uniform_cubic_knots(spans);
    let greville: Vec<f64> = (0..n)
        .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
        .collect();

    let c_u0 = fit_uniform_cubic(|u| eval_oriented_curve(&curves[0].0, curves[0].1, u), spans)?;
    let c_v1 = fit_uniform_cubic(|v| eval_oriented_curve(&curves[1].0, curves[1].1, v), spans)?;
    let c_u1 = fit_uniform_cubic(
        |u| eval_oriented_curve(&curves[2].0, curves[2].1, 1.0 - u),
        spans,
    )?;
    let c_v0 = fit_uniform_cubic(
        |v| eval_oriented_curve(&curves[3].0, curves[3].1, 1.0 - v),
        spans,
    )?;

    let p0 = eval_oriented_curve(&curves[0].0, curves[0].1, 0.0);
    let p1 = eval_oriented_curve(&curves[0].0, curves[0].1, 1.0);
    let p2 = eval_oriented_curve(&curves[1].0, curves[1].1, 1.0);
    let p3 = eval_oriented_curve(&curves[3].0, curves[3].1, 0.0);

    let mut control = Vec::with_capacity(n);
    for i in 0..n {
        let gu = greville[i];
        let mut row = Vec::with_capacity(n);
        for j in 0..n {
            let gv = greville[j];
            let bilinear = Vector3::from(p0) * ((1.0 - gu) * (1.0 - gv))
                + Vector3::from(p1) * (gu * (1.0 - gv))
                + Vector3::from(p3) * ((1.0 - gu) * gv)
                + Vector3::from(p2) * (gu * gv);
            let pt = Vector3::from(c_u0[i]) * (1.0 - gv)
                + Vector3::from(c_u1[i]) * gv
                + Vector3::from(c_v0[j]) * (1.0 - gu)
                + Vector3::from(c_v1[j]) * gu
                - bilinear;
            row.push(Point3::new(pt.x, pt.y, pt.z));
        }
        control.push(row);
    }
    let weights = vec![vec![1.0; n]; n];
    NurbsSurface::new(3, 3, control, weights, knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "Coons patch NURBS surface construction failed",
        }
    })
}

/// Build a `G^1`-continuous bicubic Hermite Coons-Gregory `NurbsSurface` from 4 oriented boundary
/// curves `(c_u0: v=0, c_v1: u=1, c_u1: v=1, c_v0: u=0)`, outer ribbon cross-boundary tangents
/// `t_u0` and `t_v1`, and central normal `n_c` at `P_c`.
pub(super) fn g1_hermite_coons_patch(
    curves: &[(CurveDef, Sense); 4],
    t_u0: Vector3,
    t_v1: Vector3,
    _n_c: Vector3,
    _tolerance: Tolerance,
) -> Result<NurbsSurface, KernelError> {
    let spans = 4usize;
    let n = spans + 3;
    let knots = uniform_cubic_knots(spans);
    let greville: Vec<f64> = (0..n)
        .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
        .collect();

    let eval_c = |idx: usize, t: f64| -> Vector3 {
        let (ref c, s) = curves[idx];
        let u = if idx == 3 { 1.0 - t } else { t };
        Vector3::from(eval_oriented_curve(c, s, u))
    };
    let deriv_c = |idx: usize, t: f64| -> Vector3 {
        let h = 1e-4;
        let t0 = (t - h).max(0.0);
        let t1 = (t + h).min(1.0);
        (eval_c(idx, t1) - eval_c(idx, t0)) * (1.0 / (t1 - t0).max(1e-9))
    };

    let p00 = eval_c(0, 0.0);
    let p10 = eval_c(0, 1.0);
    let p11 = eval_c(1, 1.0);
    let p01 = eval_c(3, 1.0);

    let l_v = 0.5 * ((p00 - p01).length() + (p10 - p11).length());
    let l_u = 0.5 * ((p00 - p10).length() + (p01 - p11).length());

    // Cross-boundary derivative functions on the 4 edges:
    // v=0 (u in [0,1]): blends from spoke tangent at u=0 to -c1'(0) at u=1, weighted by t_u0.
    let dv_0 = |u: f64| -> Vector3 {
        let d_start = deriv_c(3, 0.0);
        let d_end = deriv_c(1, 0.0);
        let t_mid = t_u0 * l_v;
        let b0 = (1.0 - u) * (1.0 - u);
        let b1 = 2.0 * u * (1.0 - u);
        let b2 = u * u;
        d_start * b0 + t_mid * b1 + d_end * b2
    };
    // v=1 (u in [0,1]): spoke tangent at P_c (u=0) to -t_v1 at M_{i+1} (u=1).
    let dv_1 = |u: f64| -> Vector3 {
        let d_start = deriv_c(3, 1.0);
        let d_end = deriv_c(1, 1.0);
        d_start * (1.0 - u) + d_end * u
    };
    // u=0 (v in [0,1]): along spoke S_i from M_i to P_c; cross-tangent in plane ⊥ n_c at P_c.
    let du_0 = |v: f64| -> Vector3 {
        let d_start = deriv_c(0, 0.0);
        let d_end = deriv_c(2, 0.0);
        d_start * (1.0 - v) + d_end * v
    };
    // u=1 (v in [0,1]): along C_{i+1,0} from V_{i+1} to M_{i+1}; cross-tangent blends to -t_v1.
    let du_1 = |v: f64| -> Vector3 {
        let d_start = deriv_c(0, 1.0);
        let d_end = deriv_c(2, 1.0);
        let t_mid = t_v1 * (-l_u);
        let b0 = (1.0 - v) * (1.0 - v);
        let b1 = 2.0 * v * (1.0 - v);
        let b2 = v * v;
        d_start * b0 + t_mid * b1 + d_end * b2
    };

    let h0 = |t: f64| -> f64 { 2.0 * t * t * t - 3.0 * t * t + 1.0 };
    let h1 = |t: f64| -> f64 { -2.0 * t * t * t + 3.0 * t * t };
    let m0 = |t: f64| -> f64 { t * t * t - 2.0 * t * t + t };
    let m1 = |t: f64| -> f64 { t * t * t - t * t };

    let eval_hermite = |u: f64, v: f64| -> Point3 {
        let ru = eval_c(0, u) * h0(v) + eval_c(2, u) * h1(v) + dv_0(u) * m0(v) + dv_1(u) * m1(v);
        let rv = eval_c(3, v) * h0(u) + eval_c(1, v) * h1(u) + du_0(v) * m0(u) + du_1(v) * m1(u);
        // Bilinear + Hermite corner correction
        let d00_u = deriv_c(0, 0.0);
        let d10_u = deriv_c(0, 1.0);
        let d01_u = deriv_c(2, 0.0);
        let d11_u = deriv_c(2, 1.0);
        let t_u = (p00 * h0(u) + p10 * h1(u) + d00_u * m0(u) + d10_u * m1(u)) * h0(v)
            + (p01 * h0(u) + p11 * h1(u) + d01_u * m0(u) + d11_u * m1(u)) * h1(v)
            + (deriv_c(3, 0.0) * h0(u) + deriv_c(1, 0.0) * h1(u)) * m0(v)
            + (deriv_c(3, 1.0) * h0(u) + deriv_c(1, 1.0) * h1(u)) * m1(v);
        let pt = ru + rv - t_u;
        Point3::new(pt.x, pt.y, pt.z)
    };

    // Fit u-curves for each Greville v_j, then fit v-columns of control points.
    let mut u_rows = Vec::with_capacity(n);
    for &gv in &greville {
        u_rows.push(fit_uniform_cubic(|u| eval_hermite(u, gv), spans)?);
    }
    let mut control = vec![vec![Point3::new(0.0, 0.0, 0.0); n]; n];
    // Solve v-interpolation directly from `u_rows[j][i]` at `greville[j]` using the same cubic matrix:
    let mut mat = vec![vec![0.0; n + 3 * n]; n];
    for (row, &gv) in greville.iter().enumerate() {
        let b = cubic_bspline_basis(&knots, n, gv);
        mat[row][..n].copy_from_slice(&b[..n]);
        for i in 0..n {
            let pt = u_rows[row][i];
            mat[row][n + 3 * i] = pt.x;
            mat[row][n + 3 * i + 1] = pt.y;
            mat[row][n + 3 * i + 2] = pt.z;
        }
    }
    let total_cols = n + 3 * n;
    for col in 0..n {
        let pivot = (col..n)
            .max_by(|a, b| mat[*a][col].abs().total_cmp(&mat[*b][col].abs()))
            .ok_or(KernelError::Degenerate {
                what: "singular G1 patch interpolation matrix",
            })?;
        if mat[pivot][col].abs() <= 1e-14 {
            return Err(KernelError::Degenerate {
                what: "singular G1 patch interpolation matrix",
            });
        }
        mat.swap(col, pivot);
        let diag = mat[col][col];
        for val in &mut mat[col][col..total_cols] {
            *val /= diag;
        }
        for r in 0..n {
            if r == col {
                continue;
            }
            let factor = mat[r][col];
            let (row_r, row_col) = if r < col {
                let (lo, hi) = mat.split_at_mut(col);
                (&mut lo[r], &hi[0])
            } else {
                let (lo, hi) = mat.split_at_mut(r);
                (&mut hi[0], &lo[col])
            };
            for (dst, &src) in row_r[col..total_cols]
                .iter_mut()
                .zip(&row_col[col..total_cols])
            {
                *dst -= factor * src;
            }
        }
    }
    for i in 0..n {
        for j in 0..n {
            control[i][j] = Point3::new(
                mat[j][n + 3 * i],
                mat[j][n + 3 * i + 1],
                mat[j][n + 3 * i + 2],
            );
        }
    }
    let weights = vec![vec![1.0; n]; n];
    NurbsSurface::new(3, 3, control, weights, knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "G1 Hermite Coons patch NURBS surface construction failed",
        }
    })
}

/// Exact rational quadratic-in-v / linear-in-u `NurbsSurface` representing a cylinder strip
/// `(centre, direction, radius)` padded slightly beyond its loop bounds so `tessellate` uses
/// `trimmed_patch_cached` with exact cached edge polylines.
pub(super) fn exact_cylinder_nurbs_patch(
    centre: Point3,
    direction: Vector3,
    radius: f64,
    loop_: &Loop,
    sink: &Sink,
) -> Result<(NurbsSurface, Domain, SurfaceDef), KernelError> {
    let axis = direction.normalized().ok_or(KernelError::Degenerate {
        what: "cylinder strip direction is zero",
    })?;
    let (right, up) = CurveDef::basis(axis);
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut angles: Vec<f64> = Vec::new();
    for coedge in &loop_.coedges {
        let Some(edge) = sink.edges.iter().find(|e| e.id == coedge.edge) else {
            continue;
        };
        let Some(curve) = sink.curves.get(edge.curve.0) else {
            continue;
        };
        for step in 0..=8 {
            let pt = curve.point_at(step as f64 / 8.0);
            let d = pt - centre;
            let u = d.dot(axis);
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            angles.push(d.dot(up).atan2(d.dot(right)));
        }
    }
    if !u_min.is_finite() || angles.is_empty() {
        return Err(KernelError::Degenerate {
            what: "cylinder strip loop has no samples",
        });
    }
    // Unwrap angles continuously around the first sample
    let base_a = angles[0];
    let mut th_min = base_a;
    let mut th_max = base_a;
    for &a in &angles {
        let mut diff = a - base_a;
        while diff > std::f64::consts::PI {
            diff -= TAU;
        }
        while diff < -std::f64::consts::PI {
            diff += TAU;
        }
        let unwrapped = base_a + diff;
        th_min = th_min.min(unwrapped);
        th_max = th_max.max(unwrapped);
    }
    let u_pad = (u_max - u_min).max(radius) * 0.05;
    let th_pad = (th_max - th_min).max(0.1) * 0.05;
    exact_cylinder_nurbs_from_bounds(
        centre,
        axis,
        radius,
        u_min - u_pad,
        u_max + u_pad,
        th_min - th_pad,
        th_max + th_pad,
    )
}

fn exact_cylinder_nurbs_from_bounds(
    centre: Point3,
    axis: Vector3,
    radius: f64,
    u0: f64,
    u1: f64,
    th0: f64,
    th1: f64,
) -> Result<(NurbsSurface, Domain, SurfaceDef), KernelError> {
    let (right, up) = CurveDef::basis(axis);
    let span = (th1 - th0).abs().max(1e-6);
    let n_segs = ((span / std::f64::consts::FRAC_PI_2).ceil() as usize).clamp(1, 6);
    let dth = (th1 - th0) / n_segs as f64;
    let w_mid = (0.5 * dth.abs()).cos().max(1e-4);
    let r_mid = radius / w_mid;
    let p = |u: f64, th: f64, r: f64| -> Point3 {
        let (s, c) = th.sin_cos();
        centre + axis * u + (right * c + up * s) * r
    };
    let n_v = 2 * n_segs + 1;
    let mut row0 = Vec::with_capacity(n_v);
    let mut row1 = Vec::with_capacity(n_v);
    let mut w_row = Vec::with_capacity(n_v);
    for seg in 0..n_segs {
        let a0 = th0 + dth * seg as f64;
        let a_mid = a0 + 0.5 * dth;
        if seg == 0 {
            row0.push(p(u0, a0, radius));
            row1.push(p(u1, a0, radius));
            w_row.push(1.0);
        }
        row0.push(p(u0, a_mid, r_mid));
        row1.push(p(u1, a_mid, r_mid));
        w_row.push(w_mid);
        let a1 = th0 + dth * (seg + 1) as f64;
        row0.push(p(u0, a1, radius));
        row1.push(p(u1, a1, radius));
        w_row.push(1.0);
    }
    let knots_u = vec![0.0, 0.0, 1.0, 1.0];
    let mut knots_v = Vec::with_capacity(n_v + 3);
    knots_v.extend(std::iter::repeat_n(0.0, 3));
    for seg in 1..n_segs {
        let kv = seg as f64 / n_segs as f64;
        knots_v.push(kv);
        knots_v.push(kv);
    }
    knots_v.extend(std::iter::repeat_n(1.0, 3));
    let nurbs = NurbsSurface::new(
        1,
        2,
        vec![row0, row1],
        vec![w_row.clone(), w_row],
        knots_u,
        knots_v,
    )
    .map_err(|_| KernelError::Degenerate {
        what: "cylinder NURBS strip construction failed",
    })?;
    let dom = Domain::new(0.0, 1.0, 0.0, 1.0);
    let surf = SurfaceDef::Nurbs(Box::new(nurbs.clone()));
    Ok((nurbs, dom, surf))
}
