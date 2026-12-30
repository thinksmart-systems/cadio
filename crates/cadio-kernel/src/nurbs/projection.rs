//! Reuse one set of surface samples across all spatial trims on a face.
use super::{NurbsSurface, Point3, evaluate};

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
        let mut samples = Vec::new();
        let vs = stations(vs, &surface.knots_v);
        for u in stations(us, &surface.knots_u) {
            for &v in &vs {
                samples.push((u, v, evaluate(surface, u, v).0));
            }
        }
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
        let loose_tol = 1e-7 * (1.0 + target.length());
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
        let mut points = Vec::new();
        let mut residual = 0f64;
        let mut prev_uv: Option<Parameters> = None;
        let mut add = |t| {
            let p = curve.point_at(t);
            let target: cadio_model::Vector3 = p.into();
            let hit_tol = 1e-9 * (1.0 + target.length());
            // Warm-start Newton from the previous sample along the curve so closely spaced
            // opposite skins (e.g. a thin airfoil trailing edge) stay on the continuous branch.
            let warm = prev_uv.and_then(|seed| {
                crate::surface_eval::refine_spline(self.surface, target, seed, (u0, u1), (v0, v1))
            });
            let (distance, u, v) = match warm {
                Some((gap, ru, rv)) if gap <= hit_tol => (gap, ru, rv),
                Some((w_gap, wu, wv)) => match self.closest(p) {
                    Some((c_gap, cu, cv)) if c_gap < w_gap => (c_gap, cu, cv),
                    _ => (w_gap, wu, wv),
                },
                None => self.closest(p)?,
            };
            residual = residual.max(distance);
            prev_uv = Some((u, v));
            points.push((u, v));
            Some(())
        };
        add(0.)?;
        let mut span = |a: f64, b: f64| {
            for i in 1..=subdivisions {
                add(a + (b - a) * (f64::from(i) / f64::from(subdivisions)))?;
            }
            Some(())
        };
        if let cadio_model::CurveDef::Nurbs(spline) = curve {
            let [lo, hi] = spline.domain();
            for (a, b) in super::spans(&spline.knots, lo, hi) {
                span((a - lo) / (hi - lo), (b - lo) / (hi - lo))?;
            }
        } else {
            span(0., 1.)?;
        }
        Some((residual, points))
    }
}
