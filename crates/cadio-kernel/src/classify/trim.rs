//! Reuses a face's sampled trim chart for containment queries.

use cadio_model::{Body, Face, SurfaceDef, Tolerance};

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
