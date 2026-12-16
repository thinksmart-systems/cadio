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
        let mut seed = None;
        let mut best = f64::INFINITY;
        for &(u, v, sample) in &self.samples {
            let delta = sample - point;
            let squared = delta.dot(delta);
            if squared < best {
                best = squared;
                seed = Some((u, v));
            }
        }
        let ([u0, u1], [v0, v1]) = self.surface.domain();
        crate::surface_eval::refine_spline(self.surface, point.into(), seed?, (u0, u1), (v0, v1))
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
        let mut points = Vec::new();
        let mut residual = 0f64;
        let mut add = |t| {
            let (distance, u, v) = self.closest(curve.point_at(t))?;
            residual = residual.max(distance);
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
