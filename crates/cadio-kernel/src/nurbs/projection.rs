//! Reuse one set of surface samples across all spatial trims on a face, and pre-collapse
//! fixed-`v` slices for fast repeated iso-`v` quadrature along `u`.
use super::{
    NurbsSurface, Point3, Vector3, basis_with_derivatives, evaluate, evaluate_point, find_span,
};

type Parameters = (f64, f64);

pub struct TrimProjection<'a> {
    surface: &'a NurbsSurface,
    samples: Vec<(f64, f64, Point3)>,
}

impl<'a> TrimProjection<'a> {
    pub fn new(surface: &'a NurbsSurface) -> Self {
        let (us, vs) = surface.domain();
        // A long spline may wind several times through the same small box.
        // One seed per turn can put both boundaries on the same turn.
        let stations = |[a, b]: [f64; 2], knots: &[f64]| {
            let mut points: Vec<_> = (0..=12).map(|i| a + (b - a) * (i as f64 / 12.)).collect();
            for (lo, hi) in super::spans(knots, a, b) {
                points.extend([lo, 0.5 * (lo + hi)]);
            }
            points.sort_by(f64::total_cmp);
            points.dedup();
            points
        };
        let us = stations(us, &surface.knots_u);
        let vs = stations(vs, &surface.knots_v);
        let samples = super::projection_grid(surface, &us, &vs)
            .map(|(u, v)| (u, v, evaluate_point(surface, u, v)))
            .collect();
        Self { surface, samples }
    }

    /// Distance to the patch and the nearest parameters, in that order.
    fn closest(&self, point: Point3) -> Option<(f64, f64, f64)> {
        // Keep the 8 nearest grid seeds so a narrow or thin-walled patch (e.g. an airfoil trailing
        // edge) cannot trap Newton on the opposite skin when another nearby seed converges to
        // machine precision.
        let mut top = [(f64::INFINITY, 0.0_f64, 0.0_f64); 8];
        for &(u, v, sample) in &self.samples {
            let delta = sample - point;
            let squared = delta.dot(delta);
            if squared < top[7].0 {
                top[7] = (squared, u, v);
                let mut k = 7;
                while k > 0 && top[k].0 < top[k - 1].0 {
                    top.swap(k, k - 1);
                    k -= 1;
                }
            }
        }
        if !top[0].0.is_finite() {
            return None;
        }
        let ([u0, u1], [v0, v1]) = self.surface.domain();
        let target: cadio_model::Vector3 = point.into();
        let hit_tol = 1e-12 * (1.0 + target.length());
        let mut best: Option<(f64, f64, f64)> = None;
        for &(sq, u, v) in &top {
            if !sq.is_finite() {
                break;
            }
            if let Some((gap, ru, rv)) =
                crate::surface_eval::refine_spline(self.surface, target, (u, v), (u0, u1), (v0, v1))
                && best.is_none_or(|(b, _, _)| gap < b)
            {
                best = Some((gap, ru, rv));
                if gap <= hit_tol {
                    return best;
                }
            }
        }
        // If coarse station seeds missed the right branch on a high-aspect thin patch (e.g.
        // opposite airfoil skin ~0.8 mm away), fall back to the full surface inverter.
        let loose_tol = 1e-4 * (1.0 + target.length()).min(10.0);
        if best.is_none_or(|(gap, _, _)| gap > loose_tol)
            && let Some((iu, iv)) = super::invert(self.surface, point, 1.0)
        {
            let gap = evaluate(self.surface, iu, iv).0.distance(point);
            if best.is_none_or(|(b, _, _)| gap < b) {
                best = Some((gap, iu, iv));
            }
        }
        best
    }

    pub(crate) fn parameters(&self, point: Point3, tolerance: f64) -> Option<(f64, f64)> {
        let (gap, u, v) = self.closest(point)?;
        (gap <= tolerance).then_some((u, v))
    }

    pub(crate) fn closest_within(&self, point: Point3, tolerance: f64) -> Option<(f64, f64, f64)> {
        let (gap, u, v) = self.closest(point)?;
        (gap <= tolerance).then_some((gap, u, v))
    }

    /// Measure the fit of the same spatial curve that bounds the integral.
    /// Partition rational splines at every distinct knot, including short spans.
    pub fn curve(&self, curve: &cadio_model::CurveDef) -> Option<(f64, Vec<Parameters>)> {
        self.sample_curve(curve, 64)
    }

    pub(crate) fn sample_curve(
        &self,
        curve: &cadio_model::CurveDef,
        subdivisions: u32,
    ) -> Option<(f64, Vec<Parameters>)> {
        let ([u0, u1], [v0, v1]) = self.surface.domain();
        let max_du = 0.1 * (u1 - u0);
        let max_dv = 0.1 * (v1 - v0);
        let mut points = Vec::new();
        let mut residual = 0f64;
        let mut prev_uv: Option<Parameters> = None;
        let mut verified_gap = 0.0_f64;
        let mut add = |t| {
            let p = curve.point_at(t);
            let target: cadio_model::Vector3 = p.into();
            let hit_tol = 1e-10 * (1.0 + target.length()).min(10.0);
            // Warm-start Newton from the previous sample along the curve so closely spaced
            // opposite skins stay on the continuous branch. Bound warm admission by the last
            // globally verified gap (`verified_gap`, capped at `5e-3`) rather than feeding back
            // warm-branch residuals, preventing multiplicative drift across consecutive samples.
            let warm_tol = hit_tol.max((verified_gap * 1.15).min(5e-3));
            let (distance, u, v) = match prev_uv {
                Some((pu, pv)) => match crate::surface_eval::refine_spline(
                    self.surface,
                    target,
                    (pu, pv),
                    (u0, u1),
                    (v0, v1),
                ) {
                    Some((gap, ru, rv))
                        if gap <= hit_tol
                            || (gap <= warm_tol
                                && (ru - pu).abs() <= max_du
                                && (rv - pv).abs() <= max_dv) =>
                    {
                        if gap <= hit_tol {
                            verified_gap = verified_gap.min(gap);
                        }
                        (gap, ru, rv)
                    }
                    Some((w_gap, wu, wv)) => {
                        let best = match self.closest(p) {
                            Some((c_gap, cu, cv)) if c_gap < w_gap => (c_gap, cu, cv),
                            _ => (w_gap, wu, wv),
                        };
                        verified_gap = best.0;
                        best
                    }
                    None => {
                        let best = self.closest(p)?;
                        verified_gap = best.0;
                        best
                    }
                },
                None => {
                    let best = self.closest(p)?;
                    verified_gap = best.0;
                    best
                }
            };
            residual = residual.max(distance);
            prev_uv = Some((u, v));
            points.push((u, v));
            Some(())
        };
        add(0.)?;
        let mut span = |a: f64, b: f64, steps: u32| {
            for i in 1..=steps {
                add(a + (b - a) * (f64::from(i) / f64::from(steps)))?;
            }
            Some(())
        };
        if let cadio_model::CurveDef::Nurbs(spline) = curve {
            let [lo, hi] = spline.domain();
            let knot_spans = super::spans(&spline.knots, lo, hi);
            let span_count = knot_spans.len().max(1) as u32;
            // Distribute `subdivisions` across knot spans while keeping every knot break on a
            // multiple of 4 (preserving stride-4 Richardson extrapolation without multiplying
            // `subdivisions` by 100+ spans on dense STEP airfoil splines).
            let per_span = if subdivisions >= 64 {
                let base = ((64 / span_count).max(4) + 3) & !3;
                base * (subdivisions / 64)
            } else {
                subdivisions.max(1)
            };
            for (a, b) in knot_spans {
                span((a - lo) / (hi - lo), (b - lo) / (hi - lo), per_span)?;
            }
        } else {
            span(0., 1., subdivisions)?;
        }
        Some((residual, points))
    }
}

/// Reusable 1D slice of a `NurbsSurface` collapsed along a fixed `v` parameter.
///
/// By tensor-product distributivity, collapsing the `degree_v + 1` active `v`-basis weights once
/// per `v` reduces every subsequent `(point, du, dv)` evaluation along `u` to a 1D B-spline pass.
pub(crate) struct IsoVSlice {
    h_pos: Vec<[f64; 4]>,
    h_dv: Vec<[f64; 4]>,
    u_low: f64,
    u_high: f64,
}

impl IsoVSlice {
    pub(crate) fn new() -> Self {
        Self {
            h_pos: Vec::new(),
            h_dv: Vec::new(),
            u_low: 0.0,
            u_high: 0.0,
        }
    }

    pub(crate) fn reset(&mut self, surface: &NurbsSurface, v: f64) {
        let ([u_low, u_high], [v_low, v_high]) = surface.domain();
        self.u_low = u_low;
        self.u_high = u_high;
        let v = v.clamp(v_low, v_high);
        let nu = surface.control.len();
        let nv = surface.control[0].len();
        let span_v = find_span(&surface.knots_v, surface.degree_v, nv, v);
        let (values_v, derivatives_v) =
            basis_with_derivatives(&surface.knots_v, surface.degree_v, span_v, v);
        let vals_v = values_v.as_slice();
        let derivs_v = derivatives_v.as_slice();
        self.h_pos.clear();
        self.h_dv.clear();
        self.h_pos.reserve(nu);
        self.h_dv.reserve(nu);
        for row in 0..nu {
            let mut hp = [0.0; 4];
            let mut hdv = [0.0; 4];
            for (col, (&bv, &dbv)) in vals_v.iter().zip(derivs_v.iter()).enumerate() {
                let second = span_v - surface.degree_v + col;
                let w = surface.weights[row][second];
                let c = surface.control[row][second];
                let h = [c.x * w, c.y * w, c.z * w, w];
                for axis in 0..4 {
                    hp[axis] += h[axis] * bv;
                    hdv[axis] += h[axis] * dbv;
                }
            }
            self.h_pos.push(hp);
            self.h_dv.push(hdv);
        }
    }

    #[inline]
    pub(crate) fn eval(&self, surface: &NurbsSurface, u: f64) -> (Point3, Vector3, Vector3) {
        let u = u.clamp(self.u_low, self.u_high);
        let span_u = find_span(&surface.knots_u, surface.degree_u, self.h_pos.len(), u);
        let (values_u, derivatives_u) =
            basis_with_derivatives(&surface.knots_u, surface.degree_u, span_u, u);
        let vals_u = values_u.as_slice();
        let derivs_u = derivatives_u.as_slice();
        let mut point = [0.0; 4];
        let mut along_u = [0.0; 4];
        let mut along_v = [0.0; 4];
        for (row, (&bu, &dbu)) in vals_u.iter().zip(derivs_u.iter()).enumerate() {
            let first = span_u - surface.degree_u + row;
            let hp = self.h_pos[first];
            let hdv = self.h_dv[first];
            for axis in 0..4 {
                point[axis] += hp[axis] * bu;
                along_u[axis] += hp[axis] * dbu;
                along_v[axis] += hdv[axis] * bu;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_model::{CurveDef, NurbsCurve};

    #[test]
    fn sample_curve_scales_subdivisions_across_many_knot_spans() {
        // Flat unit square NURBS surface on [0, 1] x [0, 1].
        let surface = NurbsSurface::new(
            1,
            1,
            vec![
                vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0)],
                vec![Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)],
            ],
            vec![vec![1.0, 1.0], vec![1.0, 1.0]],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("valid unit square NURBS");
        // Degree-1 NURBS diagonal with 100 distinct knot spans (101 control points).
        let span_count = 100usize;
        let control: Vec<Point3> = (0..=span_count)
            .map(|i| {
                let t = i as f64 / span_count as f64;
                Point3::new(t, t, 0.0)
            })
            .collect();
        let weights = vec![1.0; span_count + 1];
        let mut knots = vec![0.0];
        for i in 0..=span_count {
            knots.push(i as f64 / span_count as f64);
        }
        knots.push(1.0);
        let curve = CurveDef::Nurbs(
            NurbsCurve::new(1, control, weights, knots).expect("valid 100-span NURBS curve"),
        );

        let proj = TrimProjection::new(&surface);
        let (gap0, pts0) = proj.sample_curve(&curve, 64).expect("level 0 projection");
        assert!(gap0 <= 1e-12);
        assert_eq!(pts0.len(), span_count * 4 + 1);
        let (gap1, pts1) = proj.sample_curve(&curve, 128).expect("level 1 projection");
        assert!(gap1 <= 1e-12);
        assert_eq!(pts1.len(), span_count * 8 + 1);
    }
}
