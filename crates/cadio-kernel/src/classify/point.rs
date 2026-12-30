//! One immutable set of trim charts and ray patches per body and tolerance.
use std::collections::BTreeMap;

use super::{
    Aabb3, Body, Bvh, EntityId, Face, GRAZE, KernelError, PROBE_DIRECTIONS, Point3, PointLocation,
    PreparedRayFace, RayFaceHit, Tolerance, face_bounds, face_extrema, linear,
};

pub(crate) struct PointClassifier<'a> {
    faces: Vec<PreparedRayFace<'a>>,
    surfaces: BTreeMap<EntityId, usize>,
    tree: Bvh,
    tolerance: Tolerance,
}

impl<'a> PointClassifier<'a> {
    pub(crate) fn new(body: &'a Body, tolerance: Tolerance) -> Self {
        Self::from_faces(body, body.shells.iter().flat_map(|s| &s.faces), tolerance)
    }

    pub(super) fn from_faces<'f>(
        body: &'a Body,
        faces: impl Iterator<Item = &'f Face>,
        tolerance: Tolerance,
    ) -> Self {
        let mut surfaces = BTreeMap::new();
        let faces: Vec<_> = faces
            .filter_map(|face| {
                let prepared = PreparedRayFace::new(body, face, tolerance)?;
                surfaces.insert(face.id, face.surface.0);
                Some(prepared)
            })
            .collect();
        let boxes: Vec<_> = faces
            .iter()
            .enumerate()
            .map(|(i, f)| (i, face_bounds(f.trim.surface, &f.trim.chart, tolerance)))
            .collect();
        Self {
            faces,
            surfaces,
            tree: Bvh::build(&boxes),
            tolerance,
        }
    }

    pub(crate) fn classify(&self, point: Point3) -> Result<PointLocation, KernelError> {
        let tolerance = self.tolerance;
        let probe = Aabb3::new(point, point).expanded(linear(tolerance) * 4.0);
        for index in self.tree.query_aabb(probe) {
            let face = &self.faces[index];
            if let Some(extrema) =
                face_extrema(face.trim.surface, &face.trim.chart, point, tolerance)
                && extrema.distance <= linear(tolerance)
            {
                return Ok(PointLocation::OnBoundary {
                    face: face.face,
                    distance: extrema.distance,
                });
            }
        }
        // Then the parity count, one vote per ray that met nothing on an edge, a vertex or a silhouette.
        let mut votes: Vec<bool> = Vec::new();
        for direction in PROBE_DIRECTIONS {
            let Some(direction) =
                cadio_model::Vector3::new(direction[0], direction[1], direction[2]).normalized()
            else {
                continue;
            };
            let mut found: Vec<RayFaceHit> = Vec::new();
            for index in self.tree.query_ray(point, direction, f64::INFINITY) {
                found.extend(self.faces[index].hits(point, direction));
            }
            found.sort_by(|a, b| a.t.total_cmp(&b.t));
            if found.iter().any(|hit| hit.grazing) {
                continue;
            }
            let mut crossings: Vec<RayFaceHit> = Vec::new();
            let mut trustworthy = true;
            for hit in found {
                if let Some(last) = crossings.last()
                    && (hit.t - last.t).abs() <= linear(tolerance).max(GRAZE * hit.t.abs())
                {
                    // One point, reached by two faces: one smooth surface drawn as two patches is one
                    // crossing, and two surfaces is an edge the ray threaded rather than crossed.
                    if self.surfaces.get(&last.face) == self.surfaces.get(&hit.face) {
                        continue;
                    }
                    trustworthy = false;
                    break;
                }
                crossings.push(hit);
            }
            if !trustworthy {
                continue;
            }
            votes.push(crossings.len() % 2 == 1);
        }
        match (votes.iter().filter(|vote| **vote).count(), votes.len()) {
            (_, 0) => Err(KernelError::Ambiguous {
                predicate: "point in solid",
            }),
            (inside, total) if inside * 2 > total => Ok(PointLocation::Inside),
            (inside, total) if inside * 2 < total => Ok(PointLocation::Outside),
            // A tie is not a majority, so the first ray that could be trusted answers: the votes are
            // generated in a fixed order, and this keeps the answer a function of the input.
            _ => Ok(if votes[0] {
                PointLocation::Inside
            } else {
                PointLocation::Outside
            }),
        }
    }
}

/// Exact closed-form closest point on analytic rim curves (`Line` and `Circle`), returning
/// `(distance, point, own_t)` where `own_t` is in `[0.0, 1.0]` along the curve's own direction.
pub(super) fn analytic_curve_closest(
    curve: &cadio_model::CurveDef,
    point: Point3,
) -> Option<(f64, Point3, f64)> {
    use cadio_model::CurveDef;
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let own_t = if *length <= 0.0 {
                0.0
            } else {
                ((point - *origin).dot(*direction) / *length).clamp(0.0, 1.0)
            };
            let at = *origin + *direction * (own_t * *length);
            Some((at.distance(point), at, own_t))
        }
        CurveDef::Circle {
            centre,
            normal,
            radius: _,
            start,
            span,
        } => {
            if span.abs() < 1e-15 {
                let at = curve.point_at(0.0);
                return Some((at.distance(point), at, 0.0));
            }
            let (u, v) = CurveDef::basis(*normal);
            let rel = point - *centre;
            let px = rel.dot(u);
            let py = rel.dot(v);
            if px * px + py * py <= 1e-24 {
                let at = curve.point_at(0.0);
                return Some((at.distance(point), at, 0.0));
            }
            let angle = py.atan2(px);
            let tau = std::f64::consts::TAU;
            let interior_t = if *span > 0.0 {
                let delta = (angle - *start).rem_euclid(tau);
                (delta <= *span).then_some((delta / *span).clamp(0.0, 1.0))
            } else {
                let delta = (*start - angle).rem_euclid(tau);
                (delta <= -*span).then_some((delta / -*span).clamp(0.0, 1.0))
            };
            if let Some(own_t) = interior_t {
                let at = curve.point_at(own_t);
                return Some((at.distance(point), at, own_t));
            }
            let p0 = curve.point_at(0.0);
            let p1 = curve.point_at(1.0);
            let d0 = p0.distance(point);
            let d1 = p1.distance(point);
            if d0 <= d1 {
                Some((d0, p0, 0.0))
            } else {
                Some((d1, p1, 1.0))
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Limit, extrude};
    use cadio_model::Profile;

    #[test]
    fn repeated_probes_keep_their_boundary_and_tolerance() {
        let tol = Tolerance::default();
        let body = extrude(
            &Profile::rectangle(20., 10.),
            Limit::offset(2.),
            Limit::offset(2.),
            tol,
        )
        .expect("plate");
        let probes = PointClassifier::new(&body, tol);
        let loose = PointClassifier::new(&body, tol.with_linear(tol.linear() * 10.).unwrap_or(tol));
        for sign in [1., -1., 1.] {
            let at = |delta| Point3::new(0., 0., sign * (2. + delta));
            assert_eq!(
                probes.classify(at(-1.)).expect("interior"),
                PointLocation::Inside
            );
            let near = at(tol.linear() * 3.);
            assert_eq!(
                probes.classify(near).expect("outside"),
                PointLocation::Outside
            );
            let PointLocation::OnBoundary { face, .. } = loose.classify(near).expect("near cap")
            else {
                panic!("expected cap")
            };
            assert!(
                matches!(probes.classify(at(0.)),Ok(PointLocation::OnBoundary{face:id,..}) if id==face)
            );
        }
    }
}
