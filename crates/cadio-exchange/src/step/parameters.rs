//! Convert surface parameters between Cadio and STEP.
use super::{CurveDef, Point2, StepError, SurfaceDef};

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
