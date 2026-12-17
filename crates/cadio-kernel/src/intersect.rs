//! Analytic surface-surface intersection.
//!
//! The closure is the set of pairs whose intersection this module can state from a closed
//! form: plane against plane, plane against cylinder or cone; cylinder against cylinder with
//! parallel axes (lines), equal radii with perpendicular axes that meet (the closed quartic),
//! or perpendicular axes with unequal radii or skew placement (branches sampled from both
//! implicit equations, with an empty or tangential reach decided before any point is made); a
//! cone against a coaxial cylinder, and two coaxial cones (circles). A pair outside it — and
//! a tangency or a miss, which are decided rather than sampled — is refused or answered empty
//! by name, never searched for numerically.
//!
//! The points are samples of the exact parametrisation, not a polyline fit: every
//! one of them lies on both surfaces by construction and a caller may check it
//! against each surface's own implicit equation.

use std::f64::consts::TAU;

use cadio_model::{CurveDef, Point3, SurfaceDef, Vector3};

/// Why a pair produced no intersection curve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntersectError {
    /// The planes are parallel and distinct.
    PlaneParallel,
    /// The surfaces are the same surface, so their intersection is not a curve.
    Coincident,
    /// The surfaces touch at a point or along one line, which is a degenerate curve.
    Tangent,
    /// The pair (or the conic section) is outside this closure. The text names it.
    UnsupportedPair(&'static str),
    /// The input describes no surface to intersect.
    Degenerate(&'static str),
}

impl IntersectError {
    /// The refusal text, for a capability closure that quotes the same words.
    pub fn words(&self) -> &'static str {
        match self {
            IntersectError::PlaneParallel => "the planes are parallel and distinct",
            IntersectError::Coincident => {
                "the surfaces coincide, so their intersection is not a curve"
            }
            IntersectError::Tangent => {
                "the surfaces touch tangentially, so the intersection is a point or one line"
            }
            IntersectError::UnsupportedPair(reason) => reason,
            IntersectError::Degenerate(what) => what,
        }
    }
}

impl std::fmt::Display for IntersectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IntersectError::UnsupportedPair(reason) => {
                write!(f, "unsupported surface pair: {reason}")
            }
            IntersectError::Degenerate(what) => write!(f, "degenerate input: {what}"),
            other => write!(f, "{}", other.words()),
        }
    }
}

impl std::error::Error for IntersectError {}

/// One connected intersection curve, sampled from its exact parametrisation.
///
/// A closed curve does not repeat its first point: the last sample joins the
/// first, which is what `closed` means.
#[derive(Clone, Debug, PartialEq)]
pub struct IntersectionCurve {
    pub points: Vec<Point3>,
    pub closed: bool,
}

/// How many samples a circle, ellipse or quartic branch carries.
const SAMPLES: usize = 64;

/// How close two directions must be before they count as the same.
const ANGULAR: f64 = 1e-12;

/// The curve two surfaces meet along, where a face states the box an analytic surface was cut to.
///
/// A single surface has no parameter domain — a plane is unbounded and a cylinder is endless — so the
/// march cannot seed from it. The face that carries it can say: this is the box I was built over, and
/// this function seeds the march from that box and the analytic surface's own parameters. That is what
/// makes a free-form face against an analytic one answerable at all.
pub fn bounded_surface_intersection(
    a: &SurfaceDef,
    box_a: Option<cadio_model::Domain>,
    b: &SurfaceDef,
    box_b: Option<cadio_model::Domain>,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    match (a, b) {
        // Two patches are the march's own pair: no box is needed, because each patch already states the
        // range of its own parameters in its knots.
        (SurfaceDef::Nurbs(one), SurfaceDef::Nurbs(two)) => surface_intersection(
            &SurfaceDef::Nurbs(one.clone()),
            &SurfaceDef::Nurbs(two.clone()),
            tolerance,
        ),
        (SurfaceDef::Nurbs(patch), surface) => {
            closed_parameter_against_a_patch(surface)?;
            let Some(surface) = surface_boxed(surface, box_b) else {
                return Err(missing_box());
            };
            crate::nurbs_intersect::bounded_intersection(&surface, patch.as_ref(), tolerance)
        }
        (surface, SurfaceDef::Nurbs(patch)) => {
            closed_parameter_against_a_patch(surface)?;
            let Some(surface) = surface_boxed(surface, box_a) else {
                return Err(missing_box());
            };
            crate::nurbs_intersect::bounded_intersection(&surface, patch.as_ref(), tolerance)
        }
        (one, two) => surface_intersection(one, two, tolerance),
    }
}

/// The analytic surface cut to its face's box, or `None` when the face states none.
fn surface_boxed<'a>(
    surface: &'a SurfaceDef,
    box_: Option<cadio_model::Domain>,
) -> Option<crate::nurbs_intersect::Analytic<'a>> {
    let domain = box_?;
    (!matches!(surface, SurfaceDef::Nurbs(_)))
        .then_some(crate::nurbs_intersect::Analytic { surface, domain })
}

/// Refuse the two surfaces whose evaluator is `surface_eval`'s rather than
/// `nurbs_intersect::Analytic`'s: marching them there would read their parameters as a plane's.
fn closed_parameter_against_a_patch(surface: &SurfaceDef) -> Result<(), IntersectError> {
    match surface {
        SurfaceDef::Torus { .. } | SurfaceDef::Revolution { .. } => {
            Err(IntersectError::UnsupportedPair(
                "a torus or a surface of revolution against a free-form patch is \
                 `ssi::intersect_surfaces`'s pair: this march reads an analytic surface's \
                 parameters through its own evaluator, which those two answer elsewhere",
            ))
        }
        _ => Ok(()),
    }
}

fn missing_box() -> IntersectError {
    IntersectError::UnsupportedPair(
        "the analytic face states no box, so there is nothing to seed the march from: a plane, a \
         cylinder, a sphere and a cone are unbounded, and a face that does not say which part of it \
         it is cannot meet a patch",
    )
}

/// Intersect two analytic surfaces within this module's closure.
///
/// `tolerance` is a linear distance: two surfaces closer than it are treated as
/// touching, and a section farther than it from a tangency is an ordinary
/// intersection. Nothing here widens it into an answer.
pub fn surface_intersection(
    a: &SurfaceDef,
    b: &SurfaceDef,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(IntersectError::Degenerate(
            "the tolerance must be a finite, non-negative distance",
        ));
    }

    // A clone here costs a boxed spline only when one is involved, and this call is not in a
    // hot loop; matching by value keeps the arms readable.
    match (a.clone(), b.clone()) {
        (
            SurfaceDef::Plane {
                origin: o1,
                normal: n1,
            },
            SurfaceDef::Plane {
                origin: o2,
                normal: n2,
            },
        ) => {
            let n1 = unit(n1, "a plane needs a non-zero normal")?;
            let n2 = unit(n2, "a plane needs a non-zero normal")?;
            plane_plane(o1, n1, o2, n2, tolerance)
        }
        (
            SurfaceDef::Plane { origin, normal },
            SurfaceDef::Cylinder {
                origin: centre,
                axis,
                radius,
            },
        )
        | (
            SurfaceDef::Cylinder {
                origin: centre,
                axis,
                radius,
            },
            SurfaceDef::Plane { origin, normal },
        ) => {
            let normal = unit(normal, "a plane needs a non-zero normal")?;
            let axis = unit(axis, "a cylinder needs a non-zero axis")?;
            plane_cylinder(origin, normal, centre, axis, radius, tolerance)
        }
        (SurfaceDef::Plane { origin, normal }, SurfaceDef::Cone { apex, axis, slope })
        | (SurfaceDef::Cone { apex, axis, slope }, SurfaceDef::Plane { origin, normal }) => {
            let normal = unit(normal, "a plane needs a non-zero normal")?;
            let axis = unit(axis, "a cone needs a non-zero axis")?;
            plane_cone(origin, normal, apex, axis, slope, tolerance)
        }
        (
            SurfaceDef::Cylinder {
                origin: o1,
                axis: a1,
                radius: r1,
            },
            SurfaceDef::Cylinder {
                origin: o2,
                axis: a2,
                radius: r2,
            },
        ) => {
            let a1 = unit(a1, "a cylinder needs a non-zero axis")?;
            let a2 = unit(a2, "a cylinder needs a non-zero axis")?;
            cylinder_cylinder(o1, a1, r1, o2, a2, r2, tolerance)
        }
        (
            SurfaceDef::Cone {
                apex: p1,
                axis: a1,
                slope: s1,
            },
            SurfaceDef::Cone {
                apex: p2,
                axis: a2,
                slope: s2,
            },
        ) => {
            let a1 = unit(a1, "a cone needs a non-zero axis")?;
            let a2 = unit(a2, "a cone needs a non-zero axis")?;
            cone_cone(p1, a1, s1, p2, a2, s2, tolerance)
        }
        (
            SurfaceDef::Cylinder {
                origin: centre,
                axis,
                radius,
            },
            SurfaceDef::Cone {
                apex,
                axis: cone_axis,
                slope,
            },
        )
        | (
            SurfaceDef::Cone {
                apex,
                axis: cone_axis,
                slope,
            },
            SurfaceDef::Cylinder {
                origin: centre,
                axis,
                radius,
            },
        ) => {
            let axis = unit(axis, "a cylinder needs a non-zero axis")?;
            let cone_axis = unit(cone_axis, "a cone needs a non-zero axis")?;
            cylinder_cone(centre, axis, radius, apex, cone_axis, slope, tolerance)
        }
        (SurfaceDef::Sphere { .. }, SurfaceDef::Plane { .. } | SurfaceDef::Sphere { .. })
        | (SurfaceDef::Plane { .. }, SurfaceDef::Sphere { .. }) => {
            Ok(sphere_section(a, b, tolerance)?
                .into_iter()
                .map(|section| {
                    let (u, v) = frame(section.normal);
                    circle(section.centre, u, v, section.radius)
                })
                .collect())
        }
        // Two free-form surfaces are the march's: the analytic arms above are exact sections, and
        // a spline pair is answered where the shared direction is followed rather than solved.
        (SurfaceDef::Nurbs(one), SurfaceDef::Nurbs(two)) => {
            crate::nurbs_intersect::free_form_intersection(one.as_ref(), two.as_ref(), tolerance)
        }
        // A free-form surface against an analytic one is `bounded_surface_intersection`'s: it needs
        // the box the analytic face was built over, which a bare surface does not carry. Asked here,
        // without that box, the pair is refused by name rather than guessed at.
        (SurfaceDef::Nurbs(_), _) | (_, SurfaceDef::Nurbs(_)) => {
            Err(IntersectError::UnsupportedPair(
                "a free-form surface against an analytic one needs the box the analytic face was \
                 built over: `surface_intersection` sees surfaces, not faces, so it cannot state \
                 one. `bounded_surface_intersection` answers the pair when the face states it",
            ))
        }
        // A cylinder about an axis through the sphere's centre cuts it in **two circles**: the
        // points at `±√(R² − r²)` along the axis whose distance from it is the cylinder's radius.
        // That is the section a bore makes, and it is solved rather than sampled.
        (
            SurfaceDef::Sphere { centre, radius },
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: bore,
            },
        )
        | (
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: bore,
            },
            SurfaceDef::Sphere { centre, radius },
        ) => {
            let axis = unit(axis, "a cylinder needs a non-zero axis")?;
            sphere_cylinder(centre, radius, origin, axis, bore, tolerance)
        }
        // A sphere meets another surface in a conic, and two equal spheres in a circle: the
        // rounded corner needs the *curve* that trims both patches, and it is the next slice.
        // Until then this is refused by name rather than approximated.
        (SurfaceDef::Sphere { .. }, _) | (_, SurfaceDef::Sphere { .. }) => {
            Err(IntersectError::UnsupportedPair(
                "a spherical patch meets its neighbour in a conic, which is the next slice: the \
                 rounded corner needs the curve that trims both patches",
            ))
        }
        (SurfaceDef::Extrusion { .. }, _) | (_, SurfaceDef::Extrusion { .. }) => {
            Err(IntersectError::UnsupportedPair(
                "a swept surface does not intersect analytically in this build",
            ))
        }
        // A torus cut by a plane is a quartic of the plane, and a torus cut by anything else is a
        // space curve of the same degree: `ssi::intersect_surfaces` marches the pair, which is the
        // operator that answers it. Naming that here is the point — a closed form this module does
        // not have must not become a curve it guessed.
        (SurfaceDef::Torus { .. }, _) | (_, SurfaceDef::Torus { .. }) => {
            Err(IntersectError::UnsupportedPair(
                "a torus's sections are quartics, which this closed-form module does not state: \
                 `ssi::intersect_surfaces` marches the pair against a boxed face",
            ))
        }
        (SurfaceDef::Revolution { .. }, _) | (_, SurfaceDef::Revolution { .. }) => {
            Err(IntersectError::UnsupportedPair(
                "a surface of revolution's sections are not conics this module states: \
                 `ssi::intersect_surfaces` marches the pair against a boxed face",
            ))
        }
        (SurfaceDef::Offset { .. }, _) | (_, SurfaceDef::Offset { .. }) => {
            Err(IntersectError::UnsupportedPair(
                "an offset surface does not intersect analytically in this build: \
                 `ssi::intersect_surfaces` marches the pair against a boxed face",
            ))
        }
    }
}

fn unit(vector: Vector3, what: &'static str) -> Result<Vector3, IntersectError> {
    vector.normalized().ok_or(IntersectError::Degenerate(what))
}

fn finite(point: Point3, what: &'static str) -> Result<Point3, IntersectError> {
    if point.x.is_finite() && point.y.is_finite() && point.z.is_finite() {
        Ok(point)
    } else {
        Err(IntersectError::Degenerate(what))
    }
}

fn plane_plane(
    o1: Point3,
    n1: Vector3,
    o2: Point3,
    n2: Vector3,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    let cross = n1.cross(n2);
    if cross.length() <= ANGULAR {
        let gap = (Vector3::from(o2) - Vector3::from(o1)).dot(n1).abs();
        return if gap <= tolerance {
            Err(IntersectError::Coincident)
        } else {
            Err(IntersectError::PlaneParallel)
        };
    }

    // The point on both planes closest to the origin: write it in the two normals'
    // span, where the two plane equations are a 2 by 2 system.
    let m = n1.dot(n2);
    let c1 = Vector3::from(o1).dot(n1);
    let c2 = Vector3::from(o2).dot(n2);
    let denominator = 1.0 - m * m;
    let alpha = (c1 - m * c2) / denominator;
    let beta = (c2 - m * c1) / denominator;
    let point = Point3::new(
        n1.x * alpha + n2.x * beta,
        n1.y * alpha + n2.y * beta,
        n1.z * alpha + n2.z * beta,
    );
    let point = finite(point, "the plane pair has no finite line point")?;
    let direction = unit(cross, "the plane pair has no line direction")?;
    Ok(vec![IntersectionCurve {
        points: vec![point + direction * -1.0, point + direction],
        closed: false,
    }])
}

fn plane_cylinder(
    origin: Point3,
    normal: Vector3,
    centre: Point3,
    axis: Vector3,
    radius: f64,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err(IntersectError::Degenerate(
            "a cylinder needs a positive radius",
        ));
    }
    let centre = finite(centre, "the cylinder has no finite origin")?;
    let origin = finite(origin, "the plane has no finite origin")?;

    let along = normal.dot(axis);
    let across = (1.0 - along * along).max(0.0).sqrt();

    if along.abs() <= ANGULAR {
        // The plane runs parallel to the axis: lines, one tangency, or a miss.
        let distance = (centre - origin).dot(normal).abs();
        if distance > radius + tolerance {
            return Ok(Vec::new());
        }
        if (distance - radius).abs() <= tolerance {
            return Err(IntersectError::Tangent);
        }
        let toward_plane = normal * (centre - origin).dot(normal);
        let base = centre + toward_plane * -1.0;
        let across_axis = unit(
            axis.cross(normal),
            "the plane has no usable in-plane direction",
        )?;
        let offset = (radius * radius - distance * distance).max(0.0).sqrt();
        let half = radius.max(1.0);
        let mut curves = Vec::with_capacity(2);
        for side in [1.0, -1.0] {
            let point = base + across_axis * (side * offset);
            curves.push(IntersectionCurve {
                points: vec![point + axis * -half, point + axis * half],
                closed: false,
            });
        }
        return Ok(curves);
    }

    if along.abs() >= 1.0 - ANGULAR {
        // The plane is perpendicular to the axis: a circle.
        let distance_along = (origin - centre).dot(normal) / along;
        let circle_centre = centre + axis * distance_along;
        let circle_centre = finite(circle_centre, "the cylinder section has no finite centre")?;
        let (u, v) = CurveDef::basis(axis);
        return Ok(vec![circle(circle_centre, u, v, radius)]);
    }

    // Oblique: the plane cuts the cylinder in an ellipse, its tangency, or nothing.
    let signed = (centre - origin).dot(normal);
    let amplitude = radius * across;
    if signed.abs() > amplitude + tolerance {
        return Ok(Vec::new());
    }
    if (signed.abs() - amplitude).abs() <= tolerance {
        return Err(IntersectError::Tangent);
    }
    let (u, v) = CurveDef::basis(axis);
    let mut points = Vec::with_capacity(SAMPLES);
    for index in 0..SAMPLES {
        let angle = TAU * index as f64 / SAMPLES as f64;
        let (sin, cos) = angle.sin_cos();
        let radial = u * cos + v * sin;
        let step = -(signed + radius * radial.dot(normal)) / along;
        points.push(centre + axis * step + radial * radius);
    }
    Ok(vec![IntersectionCurve {
        points,
        closed: true,
    }])
}

fn plane_cone(
    origin: Point3,
    normal: Vector3,
    apex: Point3,
    axis: Vector3,
    slope: f64,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    if !slope.is_finite() || slope == 0.0 {
        return Err(IntersectError::Degenerate(
            "a cone needs a finite, non-zero slope",
        ));
    }
    let apex = finite(apex, "the cone has no finite apex")?;
    let origin = finite(origin, "the plane has no finite origin")?;

    let along = normal.dot(axis);
    let offset = (apex - origin).dot(normal);
    if offset.abs() <= tolerance {
        return Err(IntersectError::Degenerate(
            "the plane passes through the cone's apex, where the section is a point or two lines",
        ));
    }

    if along.abs() >= 1.0 - ANGULAR {
        // A plane perpendicular to the axis cuts a circle on one nappe, or misses it.
        let step = -offset / along;
        if slope * step < 0.0 {
            return Ok(Vec::new());
        }
        let radius = slope.abs() * step.abs();
        let circle_centre = apex + axis * step;
        let circle_centre = finite(circle_centre, "the cone section has no finite centre")?;
        let (u, v) = CurveDef::basis(axis);
        return Ok(vec![circle(circle_centre, u, v, radius)]);
    }

    // A right cone has a half-angle whose cosine is 1/sqrt(1 + slope^2); the section
    // is bounded only when the plane is steeper than the cone's own generators.
    let bounded = slope.abs() / (1.0 + slope * slope).sqrt();
    let angle = along.abs();
    if angle + ANGULAR < bounded {
        return Err(IntersectError::UnsupportedPair(
            "the plane cuts the cone in a hyperbola, which this closure does not sample",
        ));
    }
    if (angle - bounded).abs() <= ANGULAR {
        return Err(IntersectError::UnsupportedPair(
            "the plane cuts the cone in a parabola, which this closure does not sample",
        ));
    }

    // Ellipse: one nappe, one plane, and the denominator never changes sign.
    let (u, v) = CurveDef::basis(axis);
    let first_step = -offset / (along + slope * u.dot(normal));
    if slope * first_step < 0.0 {
        return Ok(Vec::new());
    }
    let mut points = Vec::with_capacity(SAMPLES);
    for index in 0..SAMPLES {
        let angle = TAU * index as f64 / SAMPLES as f64;
        let (sin, cos) = angle.sin_cos();
        let radial = u * cos + v * sin;
        let step = -offset / (along + slope * radial.dot(normal));
        points.push(apex + axis * step + radial * (slope * step));
    }
    Ok(vec![IntersectionCurve {
        points,
        closed: true,
    }])
}

fn cylinder_cylinder(
    c1: Point3,
    a1: Vector3,
    r1: f64,
    c2: Point3,
    a2: Vector3,
    r2: f64,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    if !r1.is_finite() || r1 <= 0.0 || !r2.is_finite() || r2 <= 0.0 {
        return Err(IntersectError::Degenerate(
            "a cylinder needs a positive radius",
        ));
    }
    let c1 = finite(c1, "the cylinder has no finite origin")?;
    let c2 = finite(c2, "the cylinder has no finite origin")?;

    let cross = a1.cross(a2);
    let sine = cross.length();
    if sine <= ANGULAR {
        // Parallel axes: a cross-section of two circles gives two parallel lines.
        let between = c2 - c1;
        let perpendicular = between - a1 * between.dot(a1);
        let distance = perpendicular.length();
        if distance <= tolerance {
            if (r1 - r2).abs() <= tolerance {
                return Err(IntersectError::Coincident);
            }
            return Ok(Vec::new());
        }
        let sum = r1 + r2;
        let difference = (r1 - r2).abs();
        if (distance - sum).abs() <= tolerance || (distance - difference).abs() <= tolerance {
            return Err(IntersectError::Tangent);
        }
        if distance > sum || distance < difference {
            return Ok(Vec::new());
        }
        let across = unit(
            perpendicular,
            "the cylinder axes have no separation direction",
        )?;
        let along = (r1 * r1 - r2 * r2 + distance * distance) / (2.0 * distance);
        let half_chord = (r1 * r1 - along * along).max(0.0).sqrt();
        let normal = unit(a1.cross(across), "the cylinder axes have no common normal")?;
        let base = c1 + across * along;
        let half = r1.max(r2).max(1.0);
        let mut curves = Vec::with_capacity(2);
        for side in [1.0, -1.0] {
            let point = base + normal * (side * half_chord);
            curves.push(IntersectionCurve {
                points: vec![point + a1 * -half, point + a1 * half],
                closed: false,
            });
        }
        return Ok(curves);
    }

    if (sine - 1.0).abs() > ANGULAR {
        return Err(IntersectError::UnsupportedPair(
            "non-perpendicular axes: only parallel or perpendicular axes are in this closure",
        ));
    }
    // Unequal radii, or skew axes: the curve is not a closed conic, so it is sampled from
    // the two implicit equations in the plane's own coordinates.
    let meeting = (c2 - c1) - a1 * (c2 - c1).dot(a1);
    let skew = (meeting - a2 * meeting.dot(a2)).length() > tolerance;
    if (r1 - r2).abs() > tolerance || skew {
        return perpendicular_cylinders(c1, a1, r1, c2, a2, r2, tolerance);
    }

    // Equal radii and perpendicular axes meet in a quartic that splits into two ellipses.
    let on_first = c1 + a1 * (c2 - c1).dot(a1);
    let on_second = c2 + a2 * (c1 - c2).dot(a2);
    let gap = on_first.distance(on_second);
    if gap > tolerance {
        return Err(IntersectError::UnsupportedPair(
            "equal radii with perpendicular axes meet in the closed quartic only when the \
             axes meet; these axes are skew",
        ));
    }
    let centre = on_first.midpoint(on_second);
    let normal = unit(cross, "the perpendicular axes have no common normal")?;
    let mut curves = Vec::with_capacity(2);
    for side in [1.0, -1.0] {
        let mut points = Vec::with_capacity(SAMPLES);
        for index in 0..SAMPLES {
            let angle = TAU * index as f64 / SAMPLES as f64;
            let (sin, cos) = angle.sin_cos();
            points.push(centre + (a1 + a2 * side) * (r1 * cos) + normal * (r1 * sin));
        }
        curves.push(IntersectionCurve {
            points,
            closed: true,
        });
    }
    Ok(curves)
}

fn circle(centre: Point3, u: Vector3, v: Vector3, radius: f64) -> IntersectionCurve {
    let points = (0..SAMPLES)
        .map(|index| {
            let angle = TAU * index as f64 / SAMPLES as f64;
            let (sin, cos) = angle.sin_cos();
            centre + u * (radius * cos) + v * (radius * sin)
        })
        .collect();
    IntersectionCurve {
        points,
        closed: true,
    }
}

/// One point of the quartic where two equal-radius cylinders meet, at an angle round the first.
///
/// A point of the first cylinder is `c1 + a1 t + r(u cos θ + v sin θ)`; putting it on the second
/// is a quadratic in `t`, so the point at a given angle is *solved*. `branch` picks which of the
/// two roots, which is what the two pieces of a trimmed corner need.
pub fn seam_point(
    first: Point3,
    first_axis: Vector3,
    second: Point3,
    second_axis: Vector3,
    radius: f64,
    angle: f64,
    branch: bool,
) -> Option<Point3> {
    // One definition of the quartic, in the model: a curve whose parameter is the angle round
    // the first cylinder. This asks it for a single point rather than solving again.
    let curve = CurveDef::CylinderSeam {
        first_origin: first,
        first_axis,
        second_origin: second,
        second_axis,
        radius,
        branch,
        start: angle,
        span: 0.0,
    };
    let point = curve.point_at(0.0);
    point.x.is_finite().then_some(point)
}

/// A circle's own frame: two unit directions across its normal.
fn frame(normal: Vector3) -> (Vector3, Vector3) {
    let helper = if normal.x.abs() < 0.9 {
        Vector3::new(1.0, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 1.0, 0.0)
    };
    let u = normal
        .cross(helper)
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    (
        u,
        normal
            .cross(u)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 1.0, 0.0)),
    )
}

/// Retain the analytic support for consumers that need a trimmed arc.
pub(crate) struct SectionCircle {
    pub centre: Point3,
    pub normal: Vector3,
    pub radius: f64,
}

pub(crate) fn sphere_section(
    a: &SurfaceDef,
    b: &SurfaceDef,
    tolerance: f64,
) -> Result<Option<SectionCircle>, IntersectError> {
    match (a, b) {
        (SurfaceDef::Sphere { centre, radius }, SurfaceDef::Plane { origin, normal })
        | (SurfaceDef::Plane { origin, normal }, SurfaceDef::Sphere { centre, radius }) => {
            sphere_plane(
                *centre,
                *radius,
                *origin,
                unit(*normal, "a plane needs a non-zero normal")?,
                tolerance,
            )
        }
        (
            SurfaceDef::Sphere {
                centre: first,
                radius: r1,
            },
            SurfaceDef::Sphere {
                centre: second,
                radius: r2,
            },
        ) => sphere_sphere(*first, *r1, *second, *r2, tolerance),
        _ => Ok(None),
    }
}

/// Where a plane cuts a sphere: a circle of radius `sqrt(r² - d²)` about the foot of the
/// perpendicular from the centre, or nothing when the plane is clear of it.
fn sphere_plane(
    centre: Point3,
    radius: f64,
    origin: Point3,
    normal: Vector3,
    tolerance: f64,
) -> Result<Option<SectionCircle>, IntersectError> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err(IntersectError::Degenerate(
            "a sphere needs a positive radius",
        ));
    }
    let centre = finite(centre, "the sphere has no finite centre")?;
    let origin = finite(origin, "the plane has no finite origin")?;
    let distance = (centre - origin).dot(normal).abs();
    if distance > radius + tolerance {
        return Ok(None);
    }
    let ring_radius = (radius * radius - distance * distance).max(0.0).sqrt();
    if ring_radius <= tolerance {
        // Tangent: the "circle" is the point of contact, which is not a curve.
        return Ok(None);
    }
    let ring_centre = centre + normal * (-(centre - origin).dot(normal));
    Ok(Some(SectionCircle {
        centre: ring_centre,
        normal,
        radius: ring_radius,
    }))
}

/// Where two spheres meet: a circle in the plane that separates them, found from the radical
/// axis — the same construction whether the radii are equal or not.
fn sphere_sphere(
    first: Point3,
    first_radius: f64,
    second: Point3,
    second_radius: f64,
    tolerance: f64,
) -> Result<Option<SectionCircle>, IntersectError> {
    if !first_radius.is_finite()
        || first_radius <= 0.0
        || !second_radius.is_finite()
        || second_radius <= 0.0
    {
        return Err(IntersectError::Degenerate(
            "a sphere needs a positive radius",
        ));
    }
    let first = finite(first, "the sphere has no finite centre")?;
    let second = finite(second, "the sphere has no finite centre")?;
    let between = second - first;
    let distance = between.length();
    if distance <= ANGULAR {
        // Concentric: either the same sphere or two that never meet.
        return Ok(None);
    }
    if distance > first_radius + second_radius + tolerance
        || distance < (first_radius - second_radius).abs() - tolerance
    {
        return Ok(None);
    }
    let Some(axis) = between.normalized() else {
        return Ok(None);
    };
    let along = (distance * distance + first_radius * first_radius - second_radius * second_radius)
        / (2.0 * distance);
    let ring_radius = (first_radius * first_radius - along * along)
        .max(0.0)
        .sqrt();
    if ring_radius <= tolerance {
        return Ok(None);
    }
    let ring_centre = first + axis * along;
    Ok(Some(SectionCircle {
        centre: ring_centre,
        normal: axis,
        radius: ring_radius,
    }))
}

/// Two surfaces share an axis line when their directions are parallel and the offset between
/// their reference points runs along that direction.
fn coaxial(
    origin1: Point3,
    axis1: Vector3,
    origin2: Point3,
    axis2: Vector3,
    tolerance: f64,
) -> Option<f64> {
    if axis1.cross(axis2).length() > ANGULAR {
        return None;
    }
    let between = origin2 - origin1;
    let along = between.dot(axis1);
    let across = between - axis1 * along;
    (across.length() <= tolerance).then_some(along)
}

/// A cylinder and a cone about one axis meet in circles: the cone's radius equals the
/// cylinder's radius at one height on each side of the apex.
fn cylinder_cone(
    centre: Point3,
    axis: Vector3,
    radius: f64,
    apex: Point3,
    cone_axis: Vector3,
    slope: f64,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    let centre = finite(centre, "the cylinder has no finite origin")?;
    let apex = finite(apex, "the cone has no finite apex")?;
    if !slope.is_finite() || slope == 0.0 || !radius.is_finite() || radius <= 0.0 {
        return Err(IntersectError::Degenerate(
            "a cone needs a non-zero slope and a cylinder a positive radius",
        ));
    }
    if coaxial(centre, axis, apex, cone_axis, tolerance).is_none() {
        return Err(IntersectError::UnsupportedPair(
            "a cylinder and a cone meet in a closed form here only when they share an axis",
        ));
    }
    let (u, v) = CurveDef::basis(cone_axis);
    let mut curves = Vec::new();
    for sign in [1.0, -1.0] {
        let step = sign * radius / slope;
        // The surface is one nappe: it carries points only where the signed slope times the
        // distance along the axis is positive.
        if slope * step <= tolerance || step.abs() <= tolerance {
            continue;
        }
        curves.push(circle(apex + cone_axis * step, u, v, radius));
    }
    Ok(curves)
}

/// Two cones about one axis meet in circles wherever their radii agree: the equation is
/// linear in the distance along the axis, so each branch gives at most one circle.
fn cone_cone(
    apex1: Point3,
    axis1: Vector3,
    slope1: f64,
    apex2: Point3,
    axis2: Vector3,
    slope2: f64,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    let apex1 = finite(apex1, "the cone has no finite apex")?;
    let apex2 = finite(apex2, "the cone has no finite apex")?;
    if !slope1.is_finite() || slope1 == 0.0 || !slope2.is_finite() || slope2 == 0.0 {
        return Err(IntersectError::Degenerate(
            "a cone needs a finite, non-zero slope",
        ));
    }
    let Some(offset) = coaxial(apex1, axis1, apex2, axis2, tolerance) else {
        return Err(IntersectError::UnsupportedPair(
            "two cones meet in a closed form here only when they share an axis",
        ));
    };
    if (slope1.abs() - slope2.abs()).abs() <= ANGULAR {
        // Parallel generatrices: the same surface when the apexes agree, otherwise neither
        // meets the other at all.
        if offset.abs() <= tolerance {
            return Err(IntersectError::Coincident);
        }
        return Ok(Vec::new());
    }

    let (u, v) = CurveDef::basis(axis1);
    let mut curves = Vec::new();
    for sign in [1.0, -1.0] {
        // slope1 * t == sign * slope2 * (t - offset)
        let denominator = slope1 - sign * slope2;
        if denominator.abs() <= ANGULAR {
            continue;
        }
        let step = (-sign * slope2 * offset) / denominator;
        let radius = slope1 * step;
        let on_second = slope2 * (step - offset);
        // Both surfaces carry a point only where their own signed radius is positive, and the
        // two radii have to agree in sign as well as in size.
        if radius <= tolerance || on_second <= tolerance || (radius - on_second).abs() > tolerance {
            continue;
        }
        curves.push(circle(apex1 + axis1 * step, u, v, radius));
    }
    Ok(curves)
}

/// Perpendicular cylinders with unequal radii, or skew axes: solved in the plane's own
/// coordinates and sampled, because the curve is not a closed conic.
fn perpendicular_cylinders(
    c1: Point3,
    a1: Vector3,
    r1: f64,
    c2: Point3,
    a2: Vector3,
    r2: f64,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    // Coordinates about c1: `x` along a1, `y` along a2, `z` along the common normal.
    let n = a1.cross(a2);
    let offset = c2 - c1;
    let alpha = offset.dot(a1);
    let gamma = offset.dot(n);
    // Both cylinders have to reach the same place along the common normal, or there is no
    // curve at all: the reach is the intersection of two intervals, and it can be empty.
    let low = (-r1).max(gamma - r2);
    let high = r1.min(gamma + r2);
    if low > high + tolerance {
        return Ok(Vec::new());
    }
    if (high - low) <= tolerance {
        // The intervals meet at one value, so the surfaces touch at a point and no curve
        // exists. Refused by name rather than reported as a curve of coincident points.
        return Err(IntersectError::Tangent);
    }

    let mut curves = Vec::new();
    for y_sign in [1.0, -1.0] {
        for x_sign in [1.0, -1.0] {
            let mut points = Vec::with_capacity(SAMPLES);
            for index in 0..SAMPLES {
                let t = index as f64 / (SAMPLES - 1) as f64;
                let z = low + (high - low) * t;
                let y = y_sign * (r1 * r1 - z * z).max(0.0).sqrt();
                let x = alpha + x_sign * (r2 * r2 - (z - gamma) * (z - gamma)).max(0.0).sqrt();
                points.push(c1 + a1 * x + a2 * y + n * z);
            }
            curves.push(IntersectionCurve {
                points,
                closed: false,
            });
        }
    }
    Ok(curves)
}

/// Where a cylinder about an axis through a sphere's centre cuts it: two circles, each of the
/// cylinder's radius, at `±√(R² − r²)` along the axis.
fn sphere_cylinder(
    centre: Point3,
    radius: f64,
    origin: Point3,
    axis: Vector3,
    bore: f64,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    let offset = Vector3::from(centre) - Vector3::from(origin);
    let across = offset - axis * offset.dot(axis);
    if across.length() > tolerance {
        return Err(IntersectError::UnsupportedPair(
            "a cylinder whose axis does not pass through the sphere's centre meets it in a curve \
             this closure does not solve",
        ));
    }
    if (bore - radius).abs() <= tolerance {
        return Err(IntersectError::UnsupportedPair(
            "the cylinder's radius is the sphere's own, so the two surfaces are tangent along a \
             circle rather than crossing",
        ));
    }
    if bore > radius {
        return Err(IntersectError::UnsupportedPair(
            "the cylinder is wider than the sphere, so it swallows it and they meet in nothing",
        ));
    }
    let reach = (radius * radius - bore * bore).max(0.0).sqrt();
    // Two directions across the axis, to walk each circle round.
    let helper = if axis.z.abs() < 0.9 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let Some(right) = axis.cross(helper).normalized() else {
        return Err(IntersectError::Degenerate(
            "the axis has no direction across it",
        ));
    };
    let up = axis.cross(right);
    let mut curves = Vec::new();
    for sign in [1.0f64, -1.0] {
        let ring = Vector3::from(centre) + axis * (sign * reach);
        let points: Vec<Point3> = (0..SAMPLES)
            .map(|step| {
                let angle = step as f64 / SAMPLES as f64 * std::f64::consts::TAU;
                let place = ring + right * (bore * angle.cos()) + up * (bore * angle.sin());
                Point3::new(place.x, place.y, place.z)
            })
            .collect();
        curves.push(IntersectionCurve {
            points,
            closed: true,
        });
    }
    Ok(curves)
}
