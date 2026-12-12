//! Reuses a face's sampled trim chart for containment queries.

use cadio_model::{Body, CurveDef, Face, SurfaceDef, Tolerance};

use super::{Chart, chart_of, covers_uv, linear};
use crate::surface_eval::SurfaceEval;

/// The trim chart for repeated containment queries against the same face.
pub(crate) struct PreparedFaceTrim<'a> {
    pub(super) surface: &'a SurfaceDef,
    pub(super) chart: Chart,
    pub(super) bound: f64,
}

impl<'a> PreparedFaceTrim<'a> {
    pub(crate) fn new(body: &'a Body, face: &Face, tolerance: Tolerance) -> Option<Self> {
        Some(Self {
            surface: body.surface(face.surface)?,
            chart: chart_of(body, face, tolerance)?,
            bound: linear(tolerance),
        })
    }

    pub(crate) fn contains_uv(&self, uv: (f64, f64)) -> bool {
        if !(uv.0.is_finite() && uv.1.is_finite()) {
            return false;
        }
        if covers_uv(&self.chart, uv) {
            return true;
        }
        let at = self.surface.eval(uv.0, uv.1).point;
        self.chart.rim_within(at, self.bound)
    }
}

/// Re-intersection can leave every edge on both carriers while an opening
/// crosses another trim. Temporarily close just that opening to check both
/// the centre and the clearance to all remaining boundaries in the face.
pub(crate) fn circular_openings_fit(body: &Body, face: &Face) -> bool {
    if face.loops.len() < 2 || !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }))
    {
        return true;
    }
    let Some(mut trim) = PreparedFaceTrim::new(body, face, body.tolerance) else {
        return false;
    };
    let tolerance = trim.bound.max(face.tolerance.linear);
    for i in 0..trim.chart.rims.len() {
        let rim = &trim.chart.rims[i];
        if !rim.internal {
            continue;
        }
        let Some(CurveDef::Circle { centre, radius, .. }) = rim.arcs.first().map(|arc| &arc.curve)
        else {
            continue;
        };
        let (centre, radius) = (*centre, *radius);
        // A STEP writer can split a circle into arcs at its seam.
        if !rim.arcs.iter().all(|arc| {
            matches!(arc.curve, CurveDef::Circle{centre:c,radius:r,..}
            if c.distance(centre)<=tolerance && (r-radius).abs()<=tolerance)
        }) {
            continue;
        }
        let Some(uv) = trim.surface.invert(centre, None, tolerance) else {
            return false;
        };
        let opening = trim.chart.rims.remove(i);
        if !covers_uv(&trim.chart, uv) || trim.chart.rim_within(centre, radius + tolerance) {
            return false;
        }
        trim.chart.rims.insert(i, opening);
    }
    true
}
