//! Where a point stands against a face and against a solid, exactly.
//!
//! Three questions, one chart. A face is a piece of a surface trimmed by loops of coedges; asking
//! whether a parameter pair is on the face means asking whether it is inside the trim, and asking
//! whether a point is on a solid means asking whether the trim says so. So the module first turns a
//! face into the **chart** its loops draw in the surface's own parameters — the rims sampled in
//! `(u, v)` and in space at the same parameters — and every question below is answered from that one
//! representation rather than from a mesh: a chord's error is not a fact about the part.
//!
//! Nothing here matches on a surface kind. A surface is asked only the questions [`SurfaceEval`]
//! publishes — evaluate, invert, the closest point, which parameters wrap — so a surface added later
//! answers these queries the day it answers the trait.
//!
//! A solid is decided by parity, not by "behind a face is material": a ray from the point crosses the
//! boundary an odd number of times exactly when the point is inside, and every ray that touches an
//! edge, a vertex or a silhouette is discarded rather than trusted. The rays are irrational in every
//! component so that a box's own faces and its own edges are never parallel to one (docs/adr/0030).

use cadio_model::{
    Body, BodyKind, CurveDef, EntityId, Face, Point3, SurfaceDef, Tolerance, Vector3,
};

use crate::capability::Capability;
use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::SurfaceEval;

mod cap;
pub(crate) use cap::Cap;
mod chart;
use chart::{Chart, Rim, arc_closest, chart_of, covers_uv, crosses_ray, face_bounds, rim_closed};
pub(crate) use chart::{
    band_senses, conservative_surface_bounds, curve_conservative_bounds, periodic_trim, unwrap_rim,
};
mod distance;
use distance::face_extrema;
pub(crate) use distance::{DistanceIndex, OwnedFaceDistance};
pub use distance::{ExtremaResult, point_body_distance};
mod point;
pub(crate) use point::PointClassifier;
mod ray;
pub use ray::{PreparedRayFace, RayFaceHit, ray_face_hits};
mod tangent;
pub use tangent::{TangentCellClass, classify_tangent_junction};
mod trim;
pub(crate) use trim::{PreparedFaceTrim, usable_domain, validate_openings};

/// Where a point stands against a closed solid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointLocation {
    Inside,
    /// On the boundary, within the tolerance that was asked with, and on this face.
    OnBoundary {
        face: EntityId,
        distance: f64,
    },
    Outside,
}

/// How near its own tangent plane a ray may run before its meeting is a graze.
///
/// A ray that meets a smooth surface at an angle `θ` from the tangent plane has an intersection
/// condition quadratic in `θ`: the solver's own resolution `ε` in space is reached at a parameter
/// offset `δ ≈ √(2Rε)`, where the meeting stands `|D·N| ≈ δ/R ≈ √(2ε/R)`. At a body's default
/// tolerance and a radius of a few units that is already `2e-5`, so a threshold any tighter than
/// this one reports a tangency as a crossing — twice, at the two points the solver settles on.
const GRAZE: f64 = 1e-4;

/// The reciprocal of `π`, the irrational every probe ray is built from.
const INV_PI: f64 = std::f64::consts::FRAC_1_PI;

/// The reciprocal of `e`, the second irrational a probe ray is built from.
const INV_E: f64 = 1.0 / std::f64::consts::E;

/// The directions classification votes over.
///
/// Every component is irrational, so no face plane and no edge of an axis-aligned body is parallel to
/// a ray: the rays are `1/π` and `1/e` read directly rather than spells of a rounded decimal.
const PROBE_DIRECTIONS: [[f64; 3]; 5] = [
    [1.0, INV_PI, INV_E],
    [INV_PI, 1.0, INV_E],
    [INV_E, INV_PI, 1.0],
    [-1.0, INV_PI, INV_E],
    [INV_PI, -1.0, INV_E],
];

/// The slope of the ray a containment test crosses the rims with: `1/π`, so it is parallel to no rim
/// segment the kernel builds.
const PARITY_SLOPE: f64 = INV_PI;

/// The rows and columns of the interior-point grid.
const INTERIOR_STEPS: usize = 9;

/// Whether the parameters of a face carry the point: inside the trim, and on the piece of the surface
/// the face was built over.
///
/// A point on the trim's own rim is on the face — a closed region contains its boundary — and the
/// rim is judged in space, so a periodic parameter and a curved chart need no separate rule.
pub fn point_in_face_uv(body: &Body, face: &Face, uv: (f64, f64), tolerance: Tolerance) -> bool {
    PreparedFaceTrim::new(body, face, tolerance).is_some_and(|trim| trim.contains_uv(uv))
}

/// A point strictly inside the face, as far from every rim of the trim as this build can place it.
///
/// Deterministic: a coarse grid over the trim's own parameter box is refined three times toward the
/// cell with the largest clearance, so the answer depends only on the face. The point is on the
/// surface by construction, and the search refuses a candidate the trim does not carry, so a hole in
/// a plate never hands back a point inside the hole.
pub fn sample_interior_point(
    body: &Body,
    face: &Face,
    tolerance: Tolerance,
) -> Option<(Point3, (f64, f64))> {
    let surface = body.surface(face.surface)?;
    let chart = chart_of(body, face, tolerance)?;
    if let Some(cap) = chart.cap {
        let point = cap.pole();
        return Some((point, surface.invert(point, None, linear(tolerance))?));
    }
    let ((u0, u1), (v0, v1)) = chart.range;
    if let Some((v_lo, v_hi)) = chart.flat_band_v {
        let band_uv = ((u0 + u1) * 0.5, (v_lo + v_hi) * 0.5);
        if covers_uv(&chart, band_uv) {
            return Some((surface.eval(band_uv.0, band_uv.1).point, band_uv));
        }
    }
    let uv = ((u0 + u1) * 0.5, (v0 + v1) * 0.5);
    // An inscribed disc cannot be wider than the parameter box.
    // If its centre attains this bound there is nothing left to refine.
    let radius = 0.5 * (u1 - u0).min(v1 - v0);
    if chart.rims.is_empty()
        || (chart.period_u.is_none()
            && chart.period_v.is_none()
            && radius > 0.
            && covers_uv(&chart, uv)
            && chart.clearance_above(uv, radius * (1.0 - 1e-12)) >= radius)
    {
        return Some((surface.eval(uv.0, uv.1).point, uv));
    }
    let mut cell = chart.range;
    let mut best: Option<((f64, f64), f64)> = None;
    for _ in 0..3 {
        let mut found: Option<((f64, f64), f64)> = None;
        for i in 0..INTERIOR_STEPS {
            for j in 0..INTERIOR_STEPS {
                let u = cell.0.0 + (cell.0.1 - cell.0.0) * (i as f64 + 0.5) / INTERIOR_STEPS as f64;
                let v = cell.1.0 + (cell.1.1 - cell.1.0) * (j as f64 + 0.5) / INTERIOR_STEPS as f64;
                let uv = (u, v);
                if !covers_uv(&chart, uv) {
                    continue;
                }
                let min_needed = found.map_or(0.0, |(_, best)| best);
                let clearance = chart.clearance_above(uv, min_needed);
                if clearance <= min_needed {
                    continue;
                }
                found = Some((uv, clearance));
            }
        }
        let Some((uv, _)) = found else {
            break;
        };
        best = found;
        // The next stage looks inside the cell that won, so the answer keeps improving around the
        // same region instead of jumping to another one. Each direction keeps its own width: a chart
        // is not a square, and a band a thousand long and one wide would otherwise be refined by the
        // long side in both.
        let width_u = ((cell.0.1 - cell.0.0) / INTERIOR_STEPS as f64).abs();
        let width_v = ((cell.1.1 - cell.1.0) / INTERIOR_STEPS as f64).abs();
        let (u0, u1) = chart.range.0;
        let (v0, v1) = chart.range.1;
        cell = (
            (
                (uv.0 - width_u).max(u0.min(u1)),
                (uv.0 + width_u).min(u0.max(u1)),
            ),
            (
                (uv.1 - width_v).max(v0.min(v1)),
                (uv.1 + width_v).min(v0.max(v1)),
            ),
        );
    }
    let uv = best.map(|(uv, _)| uv).or_else(|| chart.scan_interior())?;
    Some((surface.eval(uv.0, uv.1).point, uv))
}

/// Where a point stands against a closed solid.
///
/// The boundary is decided first and in space — the closest point of every face near the probe,
/// including the rims — because a point on the boundary is neither inside nor outside and a parity
/// count through a surface it stands on has no answer. Beyond that, the irrational probe rays vote.
pub fn classify_point(
    body: &Body,
    point: Point3,
    tolerance: Tolerance,
) -> Result<PointLocation, KernelError> {
    refuse_unless_solid(body)?;
    PointClassifier::new(body, tolerance).classify(point)
}

pub(crate) fn classify_faces(
    body: &Body,
    faces: &[&Face],
    point: Point3,
    tolerance: Tolerance,
) -> Result<PointLocation, KernelError> {
    PointClassifier::from_faces(body, faces.iter().copied(), tolerance).classify(point)
}

fn refuse_unless_solid(body: &Body) -> Result<(), KernelError> {
    match body.kind {
        BodyKind::Solid => Ok(()),
        BodyKind::Sheet => Err(KernelError::unsupported(
            Capability::MassProperties,
            "a point is inside a solid; a sheet encloses nothing, so it has no inside",
        )),
        BodyKind::Wire => Err(KernelError::unsupported(
            Capability::MassProperties,
            "a point is inside a solid; a wire has no faces, so it has no boundary to be inside",
        )),
        BodyKind::NonManifold => Err(KernelError::unsupported(
            Capability::MassProperties,
            "a point is inside a solid; a non-manifold body does not bound a single enclosed region",
        )),
    }
}

/// The body's linear tolerance, or the smallest usable one when the body states none.
pub(super) fn linear(tolerance: Tolerance) -> f64 {
    if tolerance.linear().is_finite() && tolerance.linear() > 0.0 {
        tolerance.linear()
    } else {
        1e-12
    }
}
