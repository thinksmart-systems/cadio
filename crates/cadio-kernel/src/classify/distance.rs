//! Exact point-to-body distance queries over trimmed faces and rim curves.

use cadio_model::{Body, BodyKind, EntityId, Face, Point3, SurfaceDef, Tolerance};

use crate::capability::Capability;
use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::SurfaceEval;

use super::chart::{Chart, arc_closest, chart_of, covers_uv, face_bounds};
use super::linear;

/// The closest point of a body to a query point, and where on the body it stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtremaResult {
    pub face: EntityId,
    pub point: Point3,
    /// The parameters the extremum stands at, when this build can state them: the surface's own
    /// `(u, v)` for a projection onto a face, or the rim's parameter pair for a rim that inverts.
    pub uv: Option<(f64, f64)>,
    pub distance: f64,
}

/// The exact closest point of a body to `point`, over every face of a solid or a sheet.
///
/// The broad phase is a [`Bvh`] over the faces' boxes, grown until a face is in reach and then
/// re-queried with the distance that face reported: a face whose box is further than the best
/// distance cannot hold a closer point, so the set that remains is exactly the one that can win.
/// The answer on each face is the surface's own projection when the trim carries it and the rim's
/// own curve when it does not, both exact rather than a triangle's chord.
/// Precomputed per-face trim charts and BVH for fast repeated exact point-to-body distance queries.
pub(crate) struct DistanceIndex<'a> {
    body: &'a Body,
    tolerance: Tolerance,
    faces: Vec<&'a Face>,
    charts: Vec<Option<Chart>>,
    boxes_len: usize,
    overall: Option<Aabb3>,
    tree: Bvh,
}

impl<'a> DistanceIndex<'a> {
    pub(crate) fn new(body: &'a Body, tolerance: Tolerance) -> Result<Self, KernelError> {
        if body.kind == BodyKind::Wire || body.face_count() == 0 {
            return Err(KernelError::unsupported(
                Capability::MassProperties,
                "a distance to a body needs a surface, and a wire has none",
            ));
        }
        let faces: Vec<&Face> = body.shells.iter().flat_map(|shell| &shell.faces).collect();
        let charts: Vec<Option<Chart>> = faces
            .iter()
            .map(|face| chart_of(body, face, tolerance))
            .collect();
        let boxes: Vec<(usize, Aabb3)> = faces
            .iter()
            .enumerate()
            .filter_map(|(index, face)| {
                let surface = body.surface(face.surface)?;
                let chart = charts[index].as_ref()?;
                Some((index, face_bounds(surface, chart, tolerance)))
            })
            .collect();
        let overall = boxes.iter().map(|(_, bounds)| *bounds).reduce(Aabb3::union);
        let boxes_len = boxes.len();
        let tree = Bvh::build(&boxes);
        Ok(Self {
            body,
            tolerance,
            faces,
            charts,
            boxes_len,
            overall,
            tree,
        })
    }

    pub(crate) fn distance(&self, point: Point3) -> Result<ExtremaResult, KernelError> {
        // The search starts where the body's own box ends: no face is nearer than that, and a query far
        // out in space is then one question rather than a climb from a tolerance.
        let reach = self
            .overall
            .map(|bounds| box_distance(&bounds, point))
            .unwrap_or(0.0)
            .max(linear(self.tolerance) * 4.0);
        let mut radius = reach;
        let mut answer: Option<(usize, Extremum)> = None;
        for _ in 0..64 {
            let candidates = self
                .tree
                .query_aabb(Aabb3::new(point, point).expanded(radius));
            if candidates.is_empty() {
                radius *= 2.0;
                continue;
            }
            let Some(found) = closest_of(
                &self.faces,
                &self.charts,
                self.body,
                point,
                self.tolerance,
                &candidates,
            ) else {
                break;
            };
            let (_, extremum) = found;
            // A face outside this box stands further than the best distance found inside it, so the
            // answer is exact once the best distance is inside the box — or once every face is in it.
            if extremum.distance <= radius || candidates.len() == self.boxes_len {
                answer = Some(found);
                break;
            }
            // The next question is asked at the distance that was found: a face can only win by standing
            // nearer than it, and its own box is at least as near as its surface.
            radius = extremum.distance;
        }
        // Whatever the walk settled on, a body with a face is answered exactly: the whole list is asked
        // when the broad phase did not close in one place.
        let (index, extremum) = match answer {
            Some(found) => found,
            None => {
                let all: Vec<usize> = (0..self.faces.len()).collect();
                closest_of(
                    &self.faces,
                    &self.charts,
                    self.body,
                    point,
                    self.tolerance,
                    &all,
                )
                .ok_or_else(|| {
                    KernelError::unsupported(
                        Capability::MassProperties,
                        "no face of this body has a position to measure against",
                    )
                })?
            }
        };
        Ok(ExtremaResult {
            face: self.faces[index].id,
            point: extremum.point,
            uv: extremum.uv,
            distance: extremum.distance,
        })
    }
}

pub fn point_body_distance(
    body: &Body,
    point: Point3,
    tolerance: Tolerance,
) -> Result<ExtremaResult, KernelError> {
    DistanceIndex::new(body, tolerance)?.distance(point)
}

/// Owned single-face exact B-Rep distance oracle (surface projection within trim + exact rim arcs).
pub(crate) struct OwnedFaceDistance {
    surface: SurfaceDef,
    chart: Chart,
    bounds: Aabb3,
    tolerance: Tolerance,
}

impl OwnedFaceDistance {
    pub(crate) fn new(body: &Body, face: &Face, tolerance: Tolerance) -> Option<Self> {
        let surface = body.surface(face.surface)?.clone();
        let chart = chart_of(body, face, tolerance)?;
        let bounds = face_bounds(&surface, &chart, tolerance);
        Some(Self {
            surface,
            chart,
            bounds,
            tolerance,
        })
    }

    pub(crate) fn bounds(&self) -> Aabb3 {
        self.bounds
    }

    pub(crate) fn surface(&self) -> &SurfaceDef {
        &self.surface
    }

    pub(crate) fn closest(&self, point: Point3) -> Option<Extremum> {
        face_extrema(&self.surface, &self.chart, point, self.tolerance)
    }

    pub(crate) fn contains_uv(&self, uv: (f64, f64)) -> bool {
        covers_uv(&self.chart, uv)
    }
}

/// One extremity of one face: its distance, the point it stands at, and the parameters if stated.
#[derive(Clone, Copy)]
pub(crate) struct Extremum {
    pub(crate) distance: f64,
    pub(crate) point: Point3,
    pub(crate) uv: Option<(f64, f64)>,
}

fn closest_of(
    faces: &[&Face],
    charts: &[Option<Chart>],
    body: &Body,
    point: Point3,
    tolerance: Tolerance,
    candidates: &[usize],
) -> Option<(usize, Extremum)> {
    let mut best: Option<(usize, Extremum)> = None;
    // The broad phase was built over the faces' own indices, so a slot is a face's index.
    for slot in candidates {
        let Some(face) = faces.get(*slot) else {
            continue;
        };
        let Some(chart) = charts[*slot].as_ref() else {
            continue;
        };
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let Some(extremum) = face_extrema(surface, chart, point, tolerance) else {
            continue;
        };
        if best.is_none_or(|(_, current)| extremum.distance < current.distance) {
            best = Some((*slot, extremum));
        }
    }
    best
}

/// The closest point of one face to `point`: the surface's own projection where the trim carries it,
/// and each rim's own curve where it does not.
pub(super) fn face_extrema(
    surface: &SurfaceDef,
    chart: &Chart,
    point: Point3,
    tolerance: Tolerance,
) -> Option<Extremum> {
    let mut best: Option<Extremum> = None;
    // The surface is asked for the closest point of the piece the face owns, not of the whole surface:
    // a cone's farther nappe and a patch's neighbouring span are nearer in space and are not this
    // face, and the box is what rules them out before the trim has to.
    if let Some(projection) = surface.closest_point(point, chart.domain, linear(tolerance))
        && covers_uv(chart, (projection.u, projection.v))
    {
        best = Some(Extremum {
            distance: projection.distance,
            point: projection.point,
            uv: Some((projection.u, projection.v)),
        });
    }
    for rim in &chart.rims {
        for arc in &rim.arcs {
            if best.is_some_and(|current| box_distance(&arc.bounds, point) >= current.distance) {
                continue;
            }
            let (distance, at, t) = arc_closest(arc, point);
            if best.is_none_or(|current| distance < current.distance) {
                best = Some(Extremum {
                    distance,
                    point: at,
                    uv: arc.uv_at(t, surface, chart.domain, linear(tolerance) * 4.0),
                });
            }
        }
    }
    best
}

/// How far a point stands from a box, which is nothing when it is inside it.
fn box_distance(bounds: &Aabb3, point: Point3) -> f64 {
    let along = |low: f64, high: f64, value: f64| (low - value).max(value - high).max(0.0);
    let (x, y, z) = (
        along(bounds.min.x, bounds.max.x, point.x),
        along(bounds.min.y, bounds.max.y, point.y),
        along(bounds.min.z, bounds.max.z, point.z),
    );
    (x * x + y * y + z * z).sqrt()
}
