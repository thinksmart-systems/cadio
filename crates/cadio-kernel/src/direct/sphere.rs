//! Rebuild the common trim on edited spherical supports.
use super::*;
use crate::intersect::SectionCircle;
use cadio_model::{CurveDef, Point3};

pub(super) fn section(
    a: &SurfaceDef,
    b: &SurfaceDef,
    tol: f64,
) -> Result<Option<SectionCircle>, KernelError> {
    crate::intersect::sphere_section(a, b, tol).map_err(|_| KernelError::Degenerate {
        what: "invalid surface for a spherical section",
    })
}

pub(super) fn rebuild(
    [a, b]: [&SurfaceDef; 2],
    before: Option<(&Body, [EntityId; 2])>,
    old: &CurveDef,
    [from, to]: [Point3; 2],
    closed: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    // A move can rotate the circle through more than a right angle. The
    // ordered pair of centres, not the nearest normal, fixes its winding.
    let prior_axis =
        if let (SurfaceDef::Sphere { .. }, SurfaceDef::Sphere { .. }, Some((body, ids))) =
            (a, b, before)
        {
            let [first, second] = ids.map(|id| {
                find_face(body, id)
                    .ok()
                    .and_then(|face| body.surface(face.surface))
            });
            match (first, second) {
                (Some(first), Some(second)) => section(first, second, tol)?.map(|s| s.normal),
                _ => None,
            }
        } else {
            None
        };

    let circle = match section(a, b, tol)? {
        Some(circle) => circle,
        None => {
            // A seam between two halves on the same sphere has no unique
            // intersection. Keep its plane only if it was already a seam.
            if closed
                && prior_axis.is_none()
                && let (
                    SurfaceDef::Sphere { centre, radius },
                    SurfaceDef::Sphere {
                        centre: other,
                        radius: r,
                    },
                    CurveDef::Circle { normal, .. },
                ) = (a, b, old)
                && centre.distance(*other) <= tol
                && (radius - r).abs() <= tol
            {
                SectionCircle {
                    centre: *centre,
                    normal: *normal,
                    radius: *radius,
                }
            } else {
                return Err(KernelError::Degenerate {
                    what: "the edited supports no longer share a circle",
                });
            }
        }
    };
    let SectionCircle {
        centre,
        mut normal,
        radius,
    } = circle;
    let span = if let CurveDef::Circle {
        normal: previous,
        span,
        ..
    } = old
    {
        if previous.dot(prior_axis.unwrap_or(normal)) < 0. {
            normal = normal * -1.;
        }
        *span
    } else {
        std::f64::consts::TAU
    };
    if closed {
        Ok(CurveDef::Circle {
            centre,
            normal,
            radius,
            start: CurveDef::angle_of(centre, normal, from),
            span,
        })
    } else {
        Ok(CurveDef::arc_between(
            centre,
            normal,
            radius,
            from,
            to,
            span >= 0.,
        ))
    }
}
