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
            let hit_tol = 1e-5 * (1.0 + target.length()).min(10.0);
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
