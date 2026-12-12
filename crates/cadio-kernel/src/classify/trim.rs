//! Reuses a face's sampled trim chart for containment queries.

use cadio_model::{Body, CurveDef, Face, Point3, SurfaceDef, Tolerance};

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

// A circle may have been split into arcs at its seam.
fn circle(rim: &super::Rim, tolerance: f64) -> Option<(Point3, f64)> {
    let CurveDef::Circle { centre, radius, .. } = rim.arcs.first()?.curve else {
        return None;
    };
    rim.arcs
        .iter()
        .all(|arc| {
            matches!(arc.curve, CurveDef::Circle{centre:c,radius:r,..}
            if c.distance(centre)<=tolerance && (r-radius).abs()<=tolerance)
        })
        .then_some((centre, radius))
}

/// Re-intersection can leave every edge on both carriers while an opening
/// crosses another trim. A circular boundary's sampled chords can also cut
/// through a valid web, so compare the actual disks wherever possible.
fn circular_openings_fit(body: &Body, face: &Face) -> bool {
    if face.loops.len() < 2 || !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }))
    {
        return true;
    }
    let Some(trim) = PreparedFaceTrim::new(body, face, body.tolerance) else {
        return false;
    };
    let tolerance = trim.bound.max(face.tolerance.linear);
    let rims = &trim.chart.rims;
    for (i, opening) in rims.iter().enumerate().filter(|(_, r)| r.internal) {
        let Some((centre, radius)) = circle(opening, tolerance) else {
            continue;
        };
        let Some(uv) = trim.surface.invert(centre, None, tolerance) else {
            return false;
        };
        let clearance = radius + tolerance;
        for (j, rim) in rims.iter().enumerate() {
            if i == j {
                continue;
            }
            if let Some((other, r)) = circle(rim, tolerance) {
                let d = centre.distance(other);
                let gap = if rim.internal { d - r } else { r - d };
                if gap <= clearance {
                    return false;
                }
                continue;
            }
            let inside = rim
                .uv
                .iter()
                .zip(rim.uv.iter().cycle().skip(1))
                .fold(false, |odd, (&a, &b)| odd ^ super::crosses_ray(a, b, uv));
            if inside == rim.internal
                || rim
                    .arcs
                    .iter()
                    .any(|arc| super::arc_closest(arc, centre).0 <= clearance)
            {
                return false;
            }
        }
    }
    true
}

/// A changed planar outline must still contain each circular opening.
pub(crate) fn validate_openings(
    body: &Body,
    affected: impl Fn(cadio_model::EntityId) -> bool,
) -> Result<(), crate::error::KernelError> {
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        if affected(face.id) && !circular_openings_fit(body, face) {
            return Err(crate::error::KernelError::InvalidTopology {
                check: "edit leaves no clearance around a circular opening",
            });
        }
    }
    Ok(())
}
