//! Convert surface parameters between Cadio and STEP.
use super::{Body, CurveDef, Loop, Point2, Sense, StepError, SurfaceDef, SurfaceRef};

/// The numbers a STEP pcurve states for a point of a surface's parameter plane.
///
/// A plane's parameters and a swept surface's `v` carry length, so the file's unit applies; an angle
/// does not; and a generator's own parameter is remapped through the generator's domain, which the
/// reader and the writer compute the same way from the curve they both hold. Doing it through one
/// pair of functions is what keeps an angle from being divided by a length scale.
pub(super) fn to_file(
    surface: &SurfaceDef,
    point: Point2,
    scale: f64,
) -> Result<Point2, StepError> {
    Ok(match surface {
        SurfaceDef::Plane { .. } => Point2::new(point.x * scale, point.y * scale),
        // The cone axis and its first basis vector both reverse for a negative slope.
        // Reflecting both parameters preserves the surface point and its normal.
        SurfaceDef::Cone { slope, .. } if *slope < 0.0 => {
            Point2::new(std::f64::consts::PI - point.x, -point.y * scale)
        }
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => {
            Point2::new(point.x, point.y * scale)
        }
        SurfaceDef::Sphere { .. } | SurfaceDef::Torus { .. } | SurfaceDef::Nurbs(_) => point,
        SurfaceDef::Extrusion { generator, .. } => {
            let [low, high] = generator_domain(generator, scale)?;
            Point2::new(low + point.x * (high - low), point.y * scale)
        }
        SurfaceDef::Revolution { generator, .. } => {
            let [low, high] = generator_domain(generator, scale)?;
            Point2::new(point.x, low + point.y * (high - low))
        }
        SurfaceDef::Offset { base, .. } => return to_file(base, point, scale),
    })
}

/// Read a pcurve point in the decoded surface's frame.
pub(super) fn from_file(
    surface: &SurfaceDef,
    point: Point2,
    scale: f64,
) -> Result<Point2, StepError> {
    Ok(match surface {
        SurfaceDef::Plane { .. } => Point2::new(point.x / scale, point.y / scale),
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => {
            Point2::new(point.x, point.y / scale)
        }
        SurfaceDef::Sphere { .. } | SurfaceDef::Torus { .. } | SurfaceDef::Nurbs(_) => point,
        SurfaceDef::Extrusion { generator, .. } => {
            let [low, high] = generator_domain(generator, scale)?;
            Point2::new((point.x - low) / (high - low), point.y / scale)
        }
        SurfaceDef::Revolution { generator, .. } => {
            let [low, high] = generator_domain(generator, scale)?;
            Point2::new(point.x, (point.y - low) / (high - low))
        }
        SurfaceDef::Offset { base, .. } => return from_file(base, point, scale),
    })
}

/// The domain a generator's own parameter runs over, in the numbers the file states.
fn generator_domain(generator: &CurveDef, scale: f64) -> Result<[f64; 2], StepError> {
    match generator {
        CurveDef::Line { length, .. } => Ok([0.0, length * scale]),
        // A written circle and ellipse are whole curves, whose parameter is one turn of arc.
        CurveDef::Circle { .. } | CurveDef::Ellipse { .. } => Ok([0.0, std::f64::consts::TAU]),
        CurveDef::Nurbs(spline) => Ok(spline.domain()),
        CurveDef::CylinderSeam { .. } => Err(StepError::Unsupported(
            "a pcurve on a surface swept along a quartic seam is not written: the file states the \
             seam as a fitted spline, whose parameter is not the seam's"
                .to_owned(),
        )),
    }
}

/// The one factor that turns a surface's parameter plane into a plane of equal units, which a
/// circle or an ellipse needs: a plane's two axes are both length, a sphere's and a torus's both
/// angle, and a cylinder's are one of each.
pub(super) fn isotropic_factor(surface: &SurfaceDef, scale: f64) -> Result<f64, StepError> {
    match surface {
        SurfaceDef::Plane { .. } => Ok(scale),
        SurfaceDef::Sphere { .. } | SurfaceDef::Torus { .. } => Ok(1.0),
        _ => Err(StepError::Unsupported(
            "a circular pcurve on a surface whose two parameters are an angle and a length is not \
             written: STEP's parameter plane is not a plane of equal units there, so a circle in it \
             states no shape this model names"
                .to_owned(),
        )),
    }
}

/// Two circular rims can bound a fillet (full u) or a pipe bend (full v).
/// The oriented bounds select the arc even across a seam or beyond half a turn.
pub(super) fn torus_band(
    body: &Body,
    surface: SurfaceRef,
    loops: &[Loop],
    forward: bool,
) -> Option<cadio_model::Domain> {
    use std::f64::consts::TAU;
    let SurfaceDef::Torus {
        centre,
        axis,
        major_radius,
        minor_radius,
    } = *body.surface(surface)?
    else {
        return None;
    };
    let [a, b] = loops else { return None };
    let axis = axis.normalized()?;
    let rim = |ring: &Loop| {
        let [coedge] = ring.coedges.as_slice() else {
            return None;
        };
        let edge = body.edge(coedge.edge)?;
        let CurveDef::Circle {
            centre: origin,
            normal,
            radius,
            span,
            ..
        } = *body.curve(edge.curve)?
        else {
            return None;
        };
        let tol = edge.tolerance;
        if edge.vertices[0] != edge.vertices[1] || (span.abs() - TAU).abs() > tol.angular() {
            return None;
        }
        let offset = origin - centre;
        let z = offset.dot(axis);
        let r = radius - major_radius;
        let radial = offset - axis * z;
        // At the lower v bound the rim runs along +u. At the lower u
        // bound it runs along -v, around the tangent to the major circle.
        let (full_u, angle, positive) = if radial.length() <= tol.linear()
            && (z.hypot(r) - minor_radius).abs() <= tol.linear()
        {
            (true, z.atan2(r), axis)
        } else if z.abs() <= tol.linear()
            && (radial.length() - major_radius).abs() <= tol.linear()
            && (radius - minor_radius).abs() <= tol.linear()
        {
            let (x, y) = CurveDef::basis(axis);
            (
                false,
                radial.dot(y).atan2(radial.dot(x)),
                axis.cross(radial).normalized()?,
            )
        } else {
            return None;
        };
        if normal.cross(positive).length() > tol.angular() {
            return None;
        }
        let along = (span * normal.dot(positive) > 0.) == (coedge.sense == Sense::Forward);
        Some((full_u, angle, along == forward))
    };
    let (full_u, a, low) = rim(a)?;
    let (other_u, b, other_low) = rim(b)?;
    if full_u != other_u || low == other_low {
        return None;
    }
    let (lo, hi) = if low { (a, b) } else { (b, a) };
    let hi = lo + (hi - lo).rem_euclid(TAU);
    if hi == lo {
        return None;
    }
    Some(if full_u {
        cadio_model::Domain::new(0., TAU, lo, hi)
    } else {
        cadio_model::Domain::new(lo, hi, 0., TAU)
    })
}

/// Infer the parameter domain of a trimmed `Torus` band or partial-turn `Revolution` face from
/// its boundary loops so mass integrals and tessellation cover only the trimmed patch.
pub(super) fn face_domain(
    body: &Body,
    surface: SurfaceRef,
    loops: &[Loop],
    forward: bool,
) -> Option<cadio_model::Domain> {
    if let Some(domain) = torus_band(body, surface, loops, forward) {
        return Some(domain);
    }
    revolution_domain(body, surface, loops)
}

fn revolution_domain(
    body: &Body,
    surface: SurfaceRef,
    loops: &[Loop],
) -> Option<cadio_model::Domain> {
    use cadio_kernel::surface_eval::SurfaceEval;
    use std::f64::consts::{PI, TAU};

    let surf = body.surface(surface)?;
    let SurfaceDef::Revolution {
        axis_origin,
        axis_dir,
        ..
    } = surf
    else {
        return None;
    };
    let [outer] = loops else { return None };
    let axis = axis_dir.normalized()?;

    let mut prev_u: Option<f64> = None;
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;

    for coedge in &outer.coedges {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?;
        for step in 0..=8 {
            let s = step as f64 / 8.0;
            let t = match coedge.sense {
                Sense::Forward => s,
                Sense::Reversed => 1.0 - s,
            };
            let pt = curve.point_at(t);
            let proj = surf.closest_point(pt, None, edge.tolerance.linear().max(1e-6))?;
            let (mut u, v) = (proj.u, proj.v);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
            let rel = pt - *axis_origin;
            let radial = (rel - axis * rel.dot(axis)).length();
            if radial > 1e-9 {
                if let Some(prev) = prev_u {
                    while u - prev > PI {
                        u -= TAU;
                    }
                    while prev - u > PI {
                        u += TAU;
                    }
                }
                prev_u = Some(u);
                u_min = u_min.min(u);
                u_max = u_max.max(u);
            }
        }
    }
    if !(u_min.is_finite() && u_max.is_finite() && v_min.is_finite() && v_max.is_finite()) {
        return None;
    }
    let u_span = u_max - u_min;
    let v_span = v_max - v_min;
    if u_span <= 1e-6 || u_span >= TAU - 1e-4 || v_span <= 1e-6 {
        return None;
    }
    let shift = if u_min < -1e-9 || u_min >= TAU {
        -(u_min / TAU).floor() * TAU
    } else {
        0.0
    };
    Some(cadio_model::Domain::new(
        u_min + shift,
        u_max + shift,
        v_min.clamp(0.0, 1.0),
        v_max.clamp(0.0, 1.0),
    ))
}
