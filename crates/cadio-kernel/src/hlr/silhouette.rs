//! Curved-surface silhouette marching (`Torus`, `Revolution`, `Extrusion`, `Offset`, `Nurbs`)
//! with exact planar bilinear shortcut, conservative interval B-spline hodograph normal-cone
//! culling, exact separable analytic `Torus`/`Revolution` grids, `IsoVSlice` NURBS fine-grid
//! evaluation, and 1D extrusion extraction.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SilhouetteGridEdge {
    H(usize, usize),
    V(usize, usize),
}

pub(super) fn curved_face_domain(body: &Body, face: &Face, surface: &SurfaceDef) -> Option<Domain> {
    if let Some(d) = face.domain
        && d.u0.is_finite()
        && d.u1.is_finite()
        && d.v0.is_finite()
        && d.v1.is_finite()
        && d.u1 > d.u0
        && d.v1 > d.v0
    {
        return Some(d);
    }
    match surface {
        SurfaceDef::Torus { .. } => Some(Domain::new(0.0, TAU, 0.0, TAU)),
        SurfaceDef::Revolution { .. } => Some(Domain::new(0.0, TAU, 0.0, 1.0)),
        SurfaceDef::Nurbs(nurbs) => {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            (u0.is_finite()
                && u1.is_finite()
                && v0.is_finite()
                && v1.is_finite()
                && u1 > u0
                && v1 > v0)
                .then_some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let unit_dir = direction.normalized()?;
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(edge) = body.edge(coedge.edge) {
                        for vertex in edge.vertices {
                            if let Some(pt) = body.vertex(vertex).map(|v| v.point) {
                                let along = unit_dir.dot(Vector3::from(pt));
                                low = low.min(along);
                                high = high.max(along);
                            }
                        }
                    }
                }
            }
            if !low.is_finite() || !high.is_finite() || (high - low).abs() <= 1e-12 {
                return Some(Domain::new(0.0, 1.0, 0.0, 1.0));
            }
            let mut g_min = f64::INFINITY;
            let mut g_max = f64::NEG_INFINITY;
            for k in 0..=4 {
                let u = (k as f64) * 0.25;
                let along = unit_dir.dot(Vector3::from(generator.point_at(u)));
                g_min = g_min.min(along);
                g_max = g_max.max(along);
            }
            let v0 = low - g_max;
            let v1 = high - g_min;
            if v1 > v0 + 1e-12 {
                Some(Domain::new(0.0, 1.0, v0, v1))
            } else {
                Some(Domain::new(0.0, 1.0, 0.0, 1.0))
            }
        }
        SurfaceDef::Offset { base, .. } => curved_face_domain(body, face, base),
        _ => None,
    }
}

pub(super) fn refine_silhouette_crossing(
    surface: &SurfaceDef,
    view_forward: Vector3,
    a: (f64, f64),
    b: (f64, f64),
    fa: f64,
    fb: f64,
) -> (f64, f64) {
    if fa == 0.0 {
        return a;
    }
    if fb == 0.0 {
        return b;
    }
    let at = |t: f64| -> (f64, f64) { (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t) };
    let eval = |t: f64| -> f64 {
        let (u, v) = at(t);
        surface.eval(u, v).normal.dot(view_forward)
    };
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut flo = fa;
    let mut fhi = fb;
    let mut best_t = (fa.abs() / (fa.abs() + fb.abs())).clamp(0.0, 1.0);
    let mut best_f = eval(best_t);
    for _ in 0..24 {
        if best_f.abs() <= 1e-12 || hi - lo <= 1e-12 {
            break;
        }
        // Safeguarded Newton on f(t) = n(u(t), v(t)) · view_forward along the grid segment.
        const STEP: f64 = 1e-5;
        let t_lo = (best_t - STEP).max(0.0);
        let t_hi = (best_t + STEP).min(1.0);
        let deriv = if t_hi > t_lo {
            (eval(t_hi) - eval(t_lo)) / (t_hi - t_lo)
        } else {
            0.0
        };
        let newton = if deriv.is_finite() && deriv.abs() > 1e-12 {
            best_t - best_f / deriv
        } else {
            f64::NAN
        };
        let mut cand = newton;
        let mut fm = if cand > lo && cand < hi {
            eval(cand)
        } else {
            f64::NAN
        };
        if !fm.is_finite() || fm.abs() >= best_f.abs() {
            // Damped Newton did not improve: fall back to secant or bisection inside the bracket.
            let secant = if (fhi - flo).abs() > 1e-18 {
                lo - flo * (hi - lo) / (fhi - flo)
            } else {
                f64::NAN
            };
            let margin = 0.05 * (hi - lo);
            cand = if secant.is_finite() && secant > lo + margin && secant < hi - margin {
                secant
            } else {
                0.5 * (lo + hi)
            };
            fm = eval(cand);
        }
        if fm.abs() < best_f.abs() {
            best_t = cand;
            best_f = fm;
        }
        if fm.abs() <= 1e-12 {
            break;
        }
        if (fm >= 0.0) == (flo >= 0.0) {
            lo = cand;
            flo = fm;
        } else {
            hi = cand;
            fhi = fm;
        }
    }
    let (u, v) = at(best_t);
    (u, v)
}

fn is_planar_bilinear_nurbs(surface: &SurfaceDef) -> bool {
    let SurfaceDef::Nurbs(ns) = surface else {
        return false;
    };
    if ns.control.len() != 2 || ns.control[0].len() != 2 || ns.control[1].len() != 2 {
        return false;
    }
    let p00 = ns.control[0][0];
    let p10 = ns.control[1][0];
    let p01 = ns.control[0][1];
    let p11 = ns.control[1][1];
    let e1 = p10 - p00;
    let e2 = p01 - p00;
    let n = e1.cross(e2);
    let n_len = n.length();
    if n_len <= 1e-18 {
        return false;
    }
    let diag = e1.length().max(e2.length()).max(p11.distance(p00)).max(1.0);
    ((p11 - p00).dot(n) / n_len).abs() <= 1e-12 * diag
}

/// Closed interval `[lo, hi]` for mathematically conservative enclosure arithmetic.
#[derive(Clone, Copy)]
struct Interval(f64, f64);

impl Interval {
    const EMPTY: Self = Self(f64::INFINITY, f64::NEG_INFINITY);

    #[inline]
    fn include(&mut self, x: f64) {
        self.0 = self.0.min(x);
        self.1 = self.1.max(x);
    }

    #[inline]
    fn is_finite(self) -> bool {
        self.0.is_finite() && self.1.is_finite() && self.0 <= self.1
    }

    #[inline]
    fn max_abs(self) -> f64 {
        self.0.abs().max(self.1.abs())
    }

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0, self.1 + rhs.1)
    }

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.1, self.1 - rhs.0)
    }

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        let p0 = self.0 * rhs.0;
        let p1 = self.0 * rhs.1;
        let p2 = self.1 * rhs.0;
        let p3 = self.1 * rhs.1;
        Self(p0.min(p1).min(p2).min(p3), p0.max(p1).max(p2).max(p3))
    }

    #[inline]
    fn scale(self, s: f64) -> Self {
        if s >= 0.0 {
            Self(self.0 * s, self.1 * s)
        } else {
            Self(self.1 * s, self.0 * s)
        }
    }
}

#[derive(Clone, Copy)]
struct IntervalVec3 {
    x: Interval,
    y: Interval,
    z: Interval,
}

impl IntervalVec3 {
    const EMPTY: Self = Self {
        x: Interval::EMPTY,
        y: Interval::EMPTY,
        z: Interval::EMPTY,
    };

    #[inline]
    fn include(&mut self, v: Vector3) {
        self.x.include(v.x);
        self.y.include(v.y);
        self.z.include(v.z);
    }

    #[inline]
    fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    #[inline]
    fn max_abs(self) -> f64 {
        self.x.max_abs().max(self.y.max_abs()).max(self.z.max_abs())
    }

    #[inline]
    fn mul_interval(self, s: Interval) -> Self {
        Self {
            x: self.x.mul(s),
            y: self.y.mul(s),
            z: self.z.mul(s),
        }
    }

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self {
            x: self.x.sub(rhs.x),
            y: self.y.sub(rhs.y),
            z: self.z.sub(rhs.z),
        }
    }

    #[inline]
    fn cross(self, rhs: Self) -> Self {
        Self {
            x: self.y.mul(rhs.z).sub(self.z.mul(rhs.y)),
            y: self.z.mul(rhs.x).sub(self.x.mul(rhs.z)),
            z: self.x.mul(rhs.y).sub(self.y.mul(rhs.x)),
        }
    }

    #[inline]
    fn dot_vec(self, v: Vector3) -> Interval {
        self.x
            .scale(v.x)
            .add(self.y.scale(v.y))
            .add(self.z.scale(v.z))
    }
}

/// Conservative B-spline hodograph normal-cone test over the entire NURBS surface domain.
///
/// By the convex-hull property of the B-spline derivative basis (Piegl & Tiller eq. 3.4), the
/// partial derivatives `S_u(u, v)` and `S_v(u, v)` (or, in the rational case, the quotient
/// numerators `A_u W - A W_u` and `A_v W - A W_v`, scaled by `W^4 > 0`) lie strictly inside the
/// axis-aligned interval boxes of their hodograph control nets. If the resulting interval
/// enclosure of `(S_u × S_v) · forward` excludes zero with a generous floating-point safety
/// margin, no silhouette crossing can exist anywhere on the surface.
fn nurbs_hodograph_silhouette_free(ns: &cadio_model::NurbsSurface, forward: Vector3) -> bool {
    let nu = ns.control.len();
    let deg_u = ns.degree_u;
    let deg_v = ns.degree_v;
    if nu < 2 || deg_u == 0 || deg_v == 0 || deg_u >= nu {
        return false;
    }
    let nv = ns.control[0].len();
    if nv < 2 || deg_v >= nv {
        return false;
    }
    if ns.weights.len() != nu
        || ns.control.iter().any(|r| r.len() != nv)
        || ns.weights.iter().any(|r| r.len() != nv)
        || ns.knots_u.len() != nu + deg_u + 1
        || ns.knots_v.len() != nv + deg_v + 1
    {
        return false;
    }
    let forward_len = forward.length();
    if !forward_len.is_finite() || forward_len <= 0.0 {
        return false;
    }
    if ns.knots_u.iter().any(|k| !k.is_finite())
        || ns.knots_v.iter().any(|k| !k.is_finite())
        || ns.knots_u.windows(2).any(|w| w[1] < w[0])
        || ns.knots_v.windows(2).any(|w| w[1] < w[0])
    {
        return false;
    }
    let w0 = ns.weights[0][0];
    if !w0.is_finite() || w0 <= 0.0 {
        return false;
    }
    let mut polynomial = true;
    let mut w_interval = Interval::EMPTY;
    for row in &ns.weights {
        for &w in row {
            if !w.is_finite() || w <= 0.0 {
                return false;
            }
            if w != w0 {
                polynomial = false;
            }
            w_interval.include(w);
        }
    }
    let mut centroid_sum = Vector3::ZERO;
    for row in &ns.control {
        for &p in row {
            if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                return false;
            }
            centroid_sum = centroid_sum + Vector3::from(p);
        }
    }
    let mut du_scales = Vec::with_capacity(nu - 1);
    for i in 0..nu - 1 {
        let span = ns.knots_u[i + deg_u + 1] - ns.knots_u[i + 1];
        if !span.is_finite() || span <= 1e-15 {
            return false;
        }
        du_scales.push((deg_u as f64) / span);
    }
    let mut dv_scales = Vec::with_capacity(nv - 1);
    for j in 0..nv - 1 {
        let span = ns.knots_v[j + deg_v + 1] - ns.knots_v[j + 1];
        if !span.is_finite() || span <= 1e-15 {
            return false;
        }
        dv_scales.push((deg_v as f64) / span);
    }

    let (i_f, scale) = if polynomial {
        let mut i_su = IntervalVec3::EMPTY;
        for (i, &s) in du_scales.iter().enumerate() {
            for j in 0..nv {
                i_su.include((ns.control[i + 1][j] - ns.control[i][j]) * s);
            }
        }
        let mut i_sv = IntervalVec3::EMPTY;
        for i in 0..nu {
            for (j, &s) in dv_scales.iter().enumerate() {
                i_sv.include((ns.control[i][j + 1] - ns.control[i][j]) * s);
            }
        }
        if !i_su.is_finite() || !i_sv.is_finite() {
            return false;
        }
        let i_n = i_su.cross(i_sv);
        let i_f = i_n.dot_vec(forward);
        let scale = i_su.max_abs() * i_sv.max_abs() * forward_len;
        (i_f, scale)
    } else {
        let inv_count = 1.0 / ((nu * nv) as f64);
        let origin = Point3::new(
            centroid_sum.x * inv_count,
            centroid_sum.y * inv_count,
            centroid_sum.z * inv_count,
        );
        let hp = |i: usize, j: usize| (ns.control[i][j] - origin) * ns.weights[i][j];
        let mut i_a = IntervalVec3::EMPTY;
        for i in 0..nu {
            for j in 0..nv {
                i_a.include(hp(i, j));
            }
        }
        let mut i_au = IntervalVec3::EMPTY;
        let mut i_wu = Interval::EMPTY;
        for (i, &s) in du_scales.iter().enumerate() {
            for j in 0..nv {
                i_au.include((hp(i + 1, j) - hp(i, j)) * s);
                i_wu.include((ns.weights[i + 1][j] - ns.weights[i][j]) * s);
            }
        }
        let mut i_av = IntervalVec3::EMPTY;
        let mut i_wv = Interval::EMPTY;
        for i in 0..nu {
            for (j, &s) in dv_scales.iter().enumerate() {
                i_av.include((hp(i, j + 1) - hp(i, j)) * s);
                i_wv.include((ns.weights[i][j + 1] - ns.weights[i][j]) * s);
            }
        }
        if !i_a.is_finite()
            || !i_au.is_finite()
            || !i_av.is_finite()
            || !i_wu.is_finite()
            || !i_wv.is_finite()
        {
            return false;
        }
        let i_su = i_au.mul_interval(w_interval).sub(i_a.mul_interval(i_wu));
        let i_sv = i_av.mul_interval(w_interval).sub(i_a.mul_interval(i_wv));
        let i_n = i_su.cross(i_sv);
        let i_f = i_n.dot_vec(forward);
        let su_scale = (i_au.max_abs() * w_interval.max_abs())
            .max(i_a.max_abs() * i_wu.max_abs())
            .max(i_su.max_abs());
        let sv_scale = (i_av.max_abs() * w_interval.max_abs())
            .max(i_a.max_abs() * i_wv.max_abs())
            .max(i_sv.max_abs());
        let scale = su_scale * sv_scale * forward_len;
        (i_f, scale)
    };

    if !i_f.is_finite() || !scale.is_finite() {
        return false;
    }
    let eps = 1e-9 * scale + 1e-18;
    i_f.0 > eps || i_f.1 < -eps
}

#[allow(clippy::too_many_arguments)]
pub(super) fn extract_curved_surface_silhouettes(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol_2d: f64,
    face_prep: &FacePrep<'_>,
    out: &mut Vec<CandidateEdge>,
) {
    if is_planar_bilinear_nurbs(surface) {
        return;
    }
    if let SurfaceDef::Nurbs(ns) = surface
        && nurbs_hodograph_silhouette_free(ns, basis.forward)
    {
        return;
    }
    let Some(domain) = curved_face_domain(body, face, surface) else {
        return;
    };
    let (nu, nv): (usize, usize) = match surface {
        SurfaceDef::Torus { .. } => (64, 64),
        SurfaceDef::Revolution { .. } => (64, 48),
        SurfaceDef::Extrusion { .. } => (64, 24),
        SurfaceDef::Offset { .. } | SurfaceDef::Nurbs(_) => (48, 48),
        _ => return,
    };

    let (period_u, period_v) = surface.period();
    let closes_period = |period: Option<f64>, low: f64, high: f64| -> bool {
        period.is_some_and(|p| p > 0.0 && (high - low - p).abs() <= 1e-6 * p.abs().max(1.0))
    };
    let wrap_u = closes_period(period_u, domain.u0, domain.u1);
    let wrap_v = closes_period(period_v, domain.v0, domain.v1);

    let us: Vec<f64> = (0..=nu)
        .map(|i| domain.u0 + (domain.u1 - domain.u0) * (i as f64) / (nu as f64))
        .collect();
    let vs: Vec<f64> = (0..=nv)
        .map(|j| domain.v0 + (domain.v1 - domain.v0) * (j as f64) / (nv as f64))
        .collect();

    let mut uv_chains: Vec<Vec<(f64, f64)>> = Vec::new();
    if matches!(surface, SurfaceDef::Extrusion { .. }) {
        // Linear extrusion normals depend solely on `u`, so silhouettes are straight generators.
        let mut fu = vec![0.0_f64; nu + 1];
        let mut vu = vec![false; nu + 1];
        for i in 0..=nu {
            if wrap_u && i == nu {
                fu[i] = fu[0];
                vu[i] = vu[0];
            } else {
                let sample = surface.eval(us[i], vs[0]);
                let valid = sample.normal.dot(sample.normal) > 1e-24;
                vu[i] = valid;
                fu[i] = if valid {
                    sample.normal.dot(basis.forward)
                } else {
                    0.0
                };
            }
        }
        for i in 0..nu {
            if !(vu[i] && vu[i + 1]) {
                continue;
            }
            if fu[i].abs().max(fu[i + 1].abs()) <= 1e-9 {
                continue;
            }
            if (fu[i] >= 0.0) == (fu[i + 1] >= 0.0) {
                continue;
            }
            let (u_cross, _) = refine_silhouette_crossing(
                surface,
                basis.forward,
                (us[i], vs[0]),
                (us[i + 1], vs[0]),
                fu[i],
                fu[i + 1],
            );
            uv_chains.push(vs.iter().map(|&v| (u_cross, v)).collect());
        }
        if uv_chains.is_empty() {
            return;
        }
    } else {
        let stride_v = nv + 1;
        let total = (nu + 1) * stride_v;
        struct GridSamples {
            f: Vec<f64>,
            valid: Vec<bool>,
            has_pos: bool,
            has_neg: bool,
            max_abs: f64,
        }
        impl GridSamples {
            fn new(total: usize) -> Self {
                Self {
                    f: vec![0.0; total],
                    valid: vec![false; total],
                    has_pos: false,
                    has_neg: false,
                    max_abs: 0.0,
                }
            }
            #[inline]
            fn set(&mut self, k: usize, val: f64) {
                self.valid[k] = true;
                self.f[k] = val;
                if val >= 0.0 {
                    self.has_pos = true;
                } else {
                    self.has_neg = true;
                }
                self.max_abs = self.max_abs.max(val.abs());
            }
            #[inline]
            fn copy_from(&mut self, dst: usize, src: usize) {
                self.f[dst] = self.f[src];
                self.valid[dst] = self.valid[src];
            }
        }
        let mut grid = GridSamples::new(total);

        match surface {
            SurfaceDef::Torus {
                axis,
                major_radius,
                minor_radius,
                ..
            } if axis.normalized().is_some()
                && major_radius.is_finite()
                && minor_radius.is_finite()
                && minor_radius.abs() > 0.0 =>
            {
                // Exact separable torus normal projection:
                // `n(u, v) · forward = sign((R + r cos v) * r) * (cos v * (f1 cos u + f2 sin u) + sin v * fa)`.
                let Some(a) = axis.normalized() else {
                    return;
                };
                let (right, up) = CurveDef::basis(a);
                let f1 = right.dot(basis.forward);
                let f2 = up.dot(basis.forward);
                let fa = a.dot(basis.forward);
                let u_dot: Vec<f64> = us
                    .iter()
                    .map(|&u| {
                        let (su, cu) = u.sin_cos();
                        f1 * cu + f2 * su
                    })
                    .collect();
                let v_trig: Vec<(f64, f64, f64)> = vs
                    .iter()
                    .map(|&v| {
                        let (sv, cv) = v.sin_cos();
                        let scale = (*major_radius + *minor_radius * cv) * *minor_radius;
                        (sv, cv, scale)
                    })
                    .collect();
                for (i, &ud) in u_dot.iter().enumerate() {
                    if wrap_u && i == nu {
                        for j in 0..=nv {
                            grid.copy_from(i * stride_v + j, j);
                        }
                        continue;
                    }
                    for (j, &(sv, cv, scale)) in v_trig.iter().enumerate() {
                        let k = i * stride_v + j;
                        if wrap_v && j == nv {
                            grid.copy_from(k, i * stride_v);
                            continue;
                        }
                        if scale.abs() > 1e-30 && scale.is_finite() {
                            grid.set(k, scale.signum() * (cv * ud + sv * fa));
                        }
                    }
                }
            }
            SurfaceDef::Revolution {
                axis_origin,
                axis_dir,
                generator,
            } if axis_dir.normalized().is_some() => {
                // Exact separable revolution normal projection:
                // rotating `n0(v)` around `axis` by `u` gives `n(u, v) · forward = A(v) cos u + B(v) sin u + C(v)`.
                let Some(a) = axis_dir.normalized() else {
                    return;
                };
                let (right, up) = CurveDef::basis(a);
                let f1 = right.dot(basis.forward);
                let f2 = up.dot(basis.forward);
                let fa = a.dot(basis.forward);
                let rows: Vec<(bool, f64, f64, f64)> = vs
                    .iter()
                    .map(|&v| {
                        let (pt, tangent) =
                            crate::surface_eval::generator_point_and_tangent(generator, v);
                        let offset = pt - *axis_origin;
                        let du0 = a.cross(offset);
                        let Some(n0) = du0.cross(tangent).normalized() else {
                            return (false, 0.0, 0.0, 0.0);
                        };
                        let n1 = n0.dot(right);
                        let n2 = n0.dot(up);
                        let na = n0.dot(a);
                        (true, n1 * f1 + n2 * f2, n1 * f2 - n2 * f1, na * fa)
                    })
                    .collect();
                let u_trig: Vec<(f64, f64)> = us.iter().map(|&u| u.sin_cos()).collect();
                for (i, &(su, cu)) in u_trig.iter().enumerate() {
                    if wrap_u && i == nu {
                        for j in 0..=nv {
                            grid.copy_from(i * stride_v + j, j);
                        }
                        continue;
                    }
                    for (j, &(valid, c_cos, c_sin, c_const)) in rows.iter().enumerate() {
                        let k = i * stride_v + j;
                        if wrap_v && j == nv {
                            grid.copy_from(k, i * stride_v);
                            continue;
                        }
                        if valid {
                            grid.set(k, c_cos * cu + c_sin * su + c_const);
                        }
                    }
                }
            }
            SurfaceDef::Nurbs(ns) if !ns.control.is_empty() && !ns.control[0].is_empty() => {
                // Full fine grid via 1D `IsoVSlice` collapse (exact evaluation, zero skipped cells).
                let mut iso = crate::nurbs::IsoVSlice::new();
                for (j, &v) in vs.iter().enumerate() {
                    if wrap_v && j == nv {
                        for i in 0..=nu {
                            grid.copy_from(i * stride_v + j, i * stride_v);
                        }
                        continue;
                    }
                    iso.reset(ns, v);
                    for (i, &u) in us.iter().enumerate() {
                        let k = i * stride_v + j;
                        if wrap_u && i == nu {
                            grid.copy_from(k, j);
                            continue;
                        }
                        let (_, du, dv) = iso.eval(ns, u);
                        if let Some(n) = du.cross(dv).normalized() {
                            grid.set(k, n.dot(basis.forward));
                        }
                    }
                }
            }
            _ => {
                for (i, &u) in us.iter().enumerate() {
                    if wrap_u && i == nu {
                        for j in 0..=nv {
                            grid.copy_from(i * stride_v + j, j);
                        }
                        continue;
                    }
                    for (j, &v) in vs.iter().enumerate() {
                        let k = i * stride_v + j;
                        if wrap_v && j == nv {
                            grid.copy_from(k, i * stride_v);
                            continue;
                        }
                        let n = surface.eval(u, v).normal;
                        if n.dot(n) > 1e-24 {
                            grid.set(k, n.dot(basis.forward));
                        }
                    }
                }
            }
        }

        if !(grid.has_pos && grid.has_neg) || grid.max_abs <= 1e-9 {
            return;
        }
        let f_grid = grid.f;
        let valid_grid = grid.valid;

        let canon_h = |i: usize, j: usize| -> SilhouetteGridEdge {
            SilhouetteGridEdge::H(i, if wrap_v && j == nv { 0 } else { j })
        };
        let canon_v = |i: usize, j: usize| -> SilhouetteGridEdge {
            SilhouetteGridEdge::V(if wrap_u && i == nu { 0 } else { i }, j)
        };

        let mut crossings: BTreeMap<SilhouetteGridEdge, (f64, f64)> = BTreeMap::new();
        let mut resolve_edge = |edge: SilhouetteGridEdge| -> (f64, f64) {
            if let Some(&uv) = crossings.get(&edge) {
                return uv;
            }
            let uv = match edge {
                SilhouetteGridEdge::H(i, j) => refine_silhouette_crossing(
                    surface,
                    basis.forward,
                    (us[i], vs[j]),
                    (us[i + 1], vs[j]),
                    f_grid[i * stride_v + j],
                    f_grid[(i + 1) * stride_v + j],
                ),
                SilhouetteGridEdge::V(i, j) => refine_silhouette_crossing(
                    surface,
                    basis.forward,
                    (us[i], vs[j]),
                    (us[i], vs[j + 1]),
                    f_grid[i * stride_v + j],
                    f_grid[i * stride_v + j + 1],
                ),
            };
            crossings.insert(edge, uv);
            uv
        };

        let mut adj: BTreeMap<SilhouetteGridEdge, Vec<SilhouetteGridEdge>> = BTreeMap::new();
        let mut raw_segments: Vec<(SilhouetteGridEdge, SilhouetteGridEdge)> = Vec::new();
        let mut add_seg = |a: SilhouetteGridEdge, b: SilhouetteGridEdge| {
            if a == b {
                return;
            }
            resolve_edge(a);
            resolve_edge(b);
            adj.entry(a).or_default().push(b);
            adj.entry(b).or_default().push(a);
            raw_segments.push((a, b));
        };

        for i in 0..nu {
            for j in 0..nv {
                let k0 = i * stride_v + j;
                let k1 = (i + 1) * stride_v + j;
                let k2 = (i + 1) * stride_v + (j + 1);
                let k3 = i * stride_v + (j + 1);
                if !(valid_grid[k0] && valid_grid[k1] && valid_grid[k2] && valid_grid[k3]) {
                    continue;
                }
                let f0 = f_grid[k0];
                let f1 = f_grid[k1];
                let f2 = f_grid[k2];
                let f3 = f_grid[k3];
                // A flat face perpendicular to the view direction has n·v ≈ 0 across the entire cell;
                // skip floating-point sign noise on planar patches whose edges are already extracted.
                if f0.abs().max(f1.abs()).max(f2.abs()).max(f3.abs()) <= 1e-9 {
                    continue;
                }
                let b0 = f0 >= 0.0;
                let b1 = f1 >= 0.0;
                let b2 = f2 >= 0.0;
                let b3 = f3 >= 0.0;
                let mask = (b0 as u8) | ((b1 as u8) << 1) | ((b2 as u8) << 2) | ((b3 as u8) << 3);
                if mask == 0 || mask == 15 {
                    continue;
                }
                let e0 = canon_h(i, j);
                let e1 = canon_v(i + 1, j);
                let e2 = canon_h(i, j + 1);
                let e3 = canon_v(i, j);
                match mask {
                    1 | 14 => add_seg(e3, e0),
                    2 | 13 => add_seg(e0, e1),
                    3 | 12 => add_seg(e3, e1),
                    4 | 11 => add_seg(e1, e2),
                    6 | 9 => add_seg(e0, e2),
                    7 | 8 => add_seg(e3, e2),
                    5 | 10 => {
                        let u_mid = 0.5 * (us[i] + us[i + 1]);
                        let v_mid = 0.5 * (vs[j] + vs[j + 1]);
                        let f_mid = surface.eval(u_mid, v_mid).normal.dot(basis.forward);
                        let center_pos = f_mid >= 0.0;
                        if (mask == 5 && center_pos) || (mask == 10 && !center_pos) {
                            add_seg(e3, e2);
                            add_seg(e0, e1);
                        } else {
                            add_seg(e3, e0);
                            add_seg(e1, e2);
                        }
                    }
                    _ => {}
                }
            }
        }

        if raw_segments.is_empty() {
            return;
        }

        let seg_key = |a: SilhouetteGridEdge, b: SilhouetteGridEdge| {
            if a <= b { (a, b) } else { (b, a) }
        };
        let mut visited: BTreeSet<(SilhouetteGridEdge, SilhouetteGridEdge)> = BTreeSet::new();

        // Walk open chains (degree != 2) first, then closed loops.
        for pass in 0..2 {
            let keys: Vec<SilhouetteGridEdge> = adj.keys().copied().collect();
            for start in keys {
                let deg = adj.get(&start).map_or(0, Vec::len);
                if pass == 0 && deg == 2 {
                    continue;
                }
                let neighbors = adj.get(&start).cloned().unwrap_or_default();
                for first_next in neighbors {
                    let k = seg_key(start, first_next);
                    if visited.contains(&k) {
                        continue;
                    }
                    visited.insert(k);
                    let mut chain = vec![crossings[&start], crossings[&first_next]];
                    let mut prev = start;
                    let mut curr = first_next;
                    while curr != start {
                        let Some(cands) = adj.get(&curr) else {
                            break;
                        };
                        let mut next_opt = None;
                        for &cand in cands {
                            if cand == prev {
                                continue;
                            }
                            let ck = seg_key(curr, cand);
                            if !visited.contains(&ck) {
                                visited.insert(ck);
                                next_opt = Some(cand);
                                break;
                            }
                        }
                        let Some(next) = next_opt else {
                            break;
                        };
                        chain.push(crossings[&next]);
                        prev = curr;
                        curr = next;
                    }
                    if chain.len() >= 2 {
                        uv_chains.push(chain);
                    }
                }
            }
        }
    }

    let has_trim = !face.loops.is_empty();
    // A trimmed face whose trim chart cannot be prepared must not lose all of its silhouettes:
    // keep the domain-bounded chains rather than silently dropping the face.
    let trim_active = has_trim && !uv_chains.is_empty() && face_prep.has_trim();
    let in_face_uv = |uv| face_prep.contains_uv(uv);
    let mut polylines_3d: Vec<Vec<Point3>> = Vec::new();
    let eval_pt = |uv: (f64, f64)| -> Point3 { surface.eval(uv.0, uv.1).point };
    let unwrap_periodic = |base: f64, target: f64, period: Option<f64>, wrap: bool| -> f64 {
        if wrap
            && let Some(p) = period
            && p > 0.0
        {
            let mut shifted = target;
            while shifted - base > 0.5 * p {
                shifted -= p;
            }
            while shifted - base < -0.5 * p {
                shifted += p;
            }
            shifted
        } else {
            target
        }
    };
    let wrap_into_domain = |val: f64, low: f64, period: Option<f64>, wrap: bool| -> f64 {
        if wrap
            && let Some(p) = period
            && p > 0.0
        {
            low + (val - low).rem_euclid(p)
        } else {
            val
        }
    };

    for chain in uv_chains {
        if !has_trim || !trim_active {
            polylines_3d.push(chain.into_iter().map(eval_pt).collect());
            continue;
        }
        let mut current: Vec<Point3> = Vec::new();
        for pair in chain.windows(2) {
            let uv0 = pair[0];
            let uv1_raw = pair[1];
            let uv1 = (
                unwrap_periodic(uv0.0, uv1_raw.0, period_u, wrap_u),
                unwrap_periodic(uv0.1, uv1_raw.1, period_v, wrap_v),
            );
            let in0 = in_face_uv(uv0);
            let in1 = in_face_uv(uv1_raw);
            if in0 && in1 {
                let uv_mid = (
                    wrap_into_domain(0.5 * (uv0.0 + uv1.0), domain.u0, period_u, wrap_u),
                    wrap_into_domain(0.5 * (uv0.1 + uv1.1), domain.v0, period_v, wrap_v),
                );
                if in_face_uv(uv_mid) {
                    let p0 = eval_pt(uv0);
                    let p1 = eval_pt(uv1_raw);
                    if current.is_empty() {
                        current.push(p0);
                    }
                    current.push(p1);
                } else if current.len() >= 2 {
                    polylines_3d.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            } else if !in0 && !in1 {
                if current.len() >= 2 {
                    polylines_3d.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            } else {
                // Binary search the trim boundary crossing along the unwrapped (uv0, uv1).
                let mut t_in = if in0 { 0.0 } else { 1.0 };
                let mut t_out = if in0 { 1.0 } else { 0.0 };
                for _ in 0..12 {
                    let tm = 0.5 * (t_in + t_out);
                    let uvm = (
                        wrap_into_domain(uv0.0 + (uv1.0 - uv0.0) * tm, domain.u0, period_u, wrap_u),
                        wrap_into_domain(uv0.1 + (uv1.1 - uv0.1) * tm, domain.v0, period_v, wrap_v),
                    );
                    if in_face_uv(uvm) {
                        t_in = tm;
                    } else {
                        t_out = tm;
                    }
                }
                let uv_cross = (
                    wrap_into_domain(uv0.0 + (uv1.0 - uv0.0) * t_in, domain.u0, period_u, wrap_u),
                    wrap_into_domain(uv0.1 + (uv1.1 - uv0.1) * t_in, domain.v0, period_v, wrap_v),
                );
                let p_cross = eval_pt(uv_cross);
                if in0 {
                    if current.is_empty() {
                        current.push(eval_pt(uv0));
                    }
                    current.push(p_cross);
                    if current.len() >= 2 {
                        polylines_3d.push(std::mem::take(&mut current));
                    } else {
                        current.clear();
                    }
                } else {
                    if current.len() >= 2 {
                        polylines_3d.push(std::mem::take(&mut current));
                    } else {
                        current.clear();
                    }
                    current.push(p_cross);
                    current.push(eval_pt(uv1_raw));
                }
            }
        }
        if current.len() >= 2 {
            polylines_3d.push(current);
        }
    }

    for pts in polylines_3d {
        let mut cleaned: Vec<Point3> = Vec::with_capacity(pts.len());
        for p in pts {
            if cleaned.last().is_none_or(|last| last.distance(p) > 1e-9) {
                cleaned.push(p);
            }
        }
        if cleaned.len() < 2 {
            continue;
        }
        for curve in clip_polyline_by_section(cleaned, section) {
            if let CandidateCurve::Polyline(ref seg_pts) = curve {
                let has_visible_len = seg_pts.windows(2).any(|w| {
                    let (q0, _) = basis.project(w[0]);
                    let (q1, _) = basis.project(w[1]);
                    dist_2d(q0, q1) > tol_2d
                });
                if !has_visible_len {
                    continue;
                }
            }
            out.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![face.id],
                base_kind: ProjectedEdgeKind::Silhouette,
                curve,
            });
        }
    }
}
