//! What a face knows about its own boundary: a rim's curve in the face's parameter plane.
//!
//! `cadio_model::PCurve` states the datum; this module reads it. Three questions, one place:
//! where a surface stands at a pair of parameters, where a point stands on a surface, and what
//! pcurve describes a 3D curve that already lies on it.
//!
//! The mapping from a 3D curve to a pcurve is **checked, not assumed**: a candidate that does not
//! reproduce the 3D curve on its own surface is refused rather than stored, so a pcurve that exists
//! and disagrees with its edge is a defect rather than a possibility (docs/adr/0037).

use cadio_model::{
    Body, CurveDef, EntityId, NurbsCurve2, PCurve, Point2, Point3, SurfaceDef, SurfaceRef, Vector2,
    Vector3,
};

use crate::nurbs;
use crate::surface_eval::SurfaceEval;

/// The point a surface states at a parameter pair, or `None` where this build has no evaluator.
///
/// The pairs are the surfaces' own: `(u, v)` for a plane and a patch, `(θ, h)` about a cylinder,
/// `(θ, along-apex)` for a cone, `(θ, φ)` for a sphere, `(u along the path, v along the direction)` for
/// a swept surface — the same pairs `Face::domain` states and `Coedge::pcurve` is written in.
pub fn point_at(surface: &SurfaceDef, uv: (f64, f64)) -> Option<Point3> {
    let (u, v) = uv;
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let (right, up) = CurveDef::basis(normal.normalized()?);
            Some(*origin + right * u + up * v)
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = axis.normalized()?;
            let (right, up) = CurveDef::basis(axis);
            Some(*origin + (right * u.cos() + up * u.sin()) * *radius + axis * v)
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = axis.normalized()?;
            let (right, up) = CurveDef::basis(axis);
            Some(*apex + axis * v + (right * u.cos() + up * u.sin()) * (*slope * v))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let radial = Vector3::new(v.cos() * u.cos(), v.cos() * u.sin(), v.sin());
            Some(*centre + radial * *radius)
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => Some(generator.point_at(u) + direction.normalized()? * v),
        // `(u, v)` is the torus's own `(azimuth, tube angle)` and the revolution's
        // `(turning angle, generator parameter)` (ADR 0039).
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let axis = axis.normalized()?;
            let (right, up) = CurveDef::basis(axis);
            let radial = right * u.cos() + up * u.sin();
            let ring = *major_radius + *minor_radius * v.cos();
            Some(*centre + radial * ring + axis * (*minor_radius * v.sin()))
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            let axis = axis_dir.normalized()?;
            let offset = generator.point_at(v) - *axis_origin;
            let (sin, cos) = u.sin_cos();
            let turned =
                offset * cos + axis.cross(offset) * sin + axis * (axis.dot(offset) * (1.0 - cos));
            Some(*axis_origin + turned)
        }
        SurfaceDef::Nurbs(patch) => Some(nurbs::evaluate_point(patch, u, v)),
        SurfaceDef::Offset { .. } => Some(SurfaceEval::eval(surface, u, v).point),
    }
}

/// Where a point stands in a surface's parameters, or `None` when it does not stand on it.
///
/// The inverse of [`point_at`], unbounded: a face trims the surface, the surface does not trim itself.
pub fn parameters(surface: &SurfaceDef, point: Point3) -> Option<(f64, f64)> {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let (right, up) = CurveDef::basis(normal.normalized()?);
            let offset = point - *origin;
            Some((offset.dot(right), offset.dot(up)))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius: _,
        } => {
            let axis = axis.normalized()?;
            let (right, up) = CurveDef::basis(axis);
            let offset = point - *origin;
            Some((offset.dot(up).atan2(offset.dot(right)), offset.dot(axis)))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = axis.normalized()?;
            let (right, up) = CurveDef::basis(axis);
            let offset = point - *apex;
            let along = offset.dot(axis);
            let (sin, cos) = (offset.dot(up), offset.dot(right));
            // The radius's sign says which nappe the point is on, and it mirrors the angle with it.
            let mirror = if *slope * along < 0.0 { -1.0 } else { 1.0 };
            Some(((sin * mirror).atan2(cos * mirror), along))
        }
        SurfaceDef::Sphere { centre, radius: _ } => {
            let offset = point - *centre;
            let length = offset.length();
            if length <= 0.0 || !length.is_finite() {
                return None;
            }
            Some((
                offset.y.atan2(offset.x),
                (offset.z / length).clamp(-1.0, 1.0).asin(),
            ))
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let direction = direction.normalized()?;
            let u = generator_parameter(generator, point)?;
            let along = (point - generator.point_at(u)).dot(direction);
            Some((u, along))
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            ..
        } => {
            let axis = axis.normalized()?;
            let (right, up) = CurveDef::basis(axis);
            let offset = point - *centre;
            let along = offset.dot(axis);
            let across = offset - axis * along;
            let radial = across.length();
            // On the axis the azimuth is arbitrary; a point there is not on a ring torus anyway,
            // and the tube angle still says where the meridian half-plane falls.
            Some((
                if radial <= f64::MIN_POSITIVE {
                    0.0
                } else {
                    across.dot(up).atan2(across.dot(right))
                },
                along.atan2(radial - *major_radius),
            ))
        }
        // The evaluator's own inverse: it solves the generator's parameter in the cylindrical
        // `(radial, along)` coordinates, which is where the distance to a parallel circle lives, and
        // it does so for every generator the model states — a spline included, which a closed-form
        // inversion of a line, an arc or an ellipse cannot name. Two definitions of "where a point
        // stands" would be two answers, so there is one.
        SurfaceDef::Revolution { .. } => {
            SurfaceEval::closest_point(surface, point, None, 1.0).map(|p| (p.u, p.v))
        }
        SurfaceDef::Nurbs(_) => None,
        SurfaceDef::Offset { .. } => {
            SurfaceEval::closest_point(surface, point, None, 1.0).map(|p| (p.u, p.v))
        }
    }
}

/// The pcurve that describes `curve` on `surface`, or `None` where this build cannot state one.
///
/// Every candidate is verified by [`agrees`] before it is returned: a rim whose image in the parameter
/// plane is not one of the stated curves is refused, not approximated.
pub fn curve_on(surface: &SurfaceDef, curve: &CurveDef) -> Option<PCurve> {
    // The bound is the geometry's own precision, not the body's tolerance: a pcurve this build states
    // must be right to floating point, and the body's tolerance is the room an *approximation* is
    // allowed, which is a different claim.
    let scale = curve
        .point_at(0.0)
        .distance(Point3::new(0.0, 0.0, 0.0))
        .max(curve.point_at(1.0).distance(Point3::new(0.0, 0.0, 0.0)));
    project_within(surface, curve, 1e-9 * (1.0 + scale))
}

/// A temporary parameter path whose lift agrees with the curve to the
/// requested distance. Contact witnesses can be off either support by the
/// intersection tolerance. Stored rims still require [`curve_on`].
pub(crate) fn project_within(
    surface: &SurfaceDef,
    curve: &CurveDef,
    tolerance: f64,
) -> Option<PCurve> {
    candidates(surface, curve, tolerance)
        .into_iter()
        .find(|candidate| agrees(surface, curve, candidate, tolerance))
}

/// The pcurve a coedge states, read from its edge's curve and its face's surface.
///
/// `None` is the honest answer where this build cannot describe the rim, and it is the answer a
/// construction gives: a chord of a curved rim is not on the surface at all.
pub fn for_coedge(body: &Body, surface: SurfaceRef, edge: EntityId) -> Option<PCurve> {
    let curve = body.curve(body.edge(edge)?.curve)?;
    curve_on(body.surfaces.get(surface.0)?, curve)
}

/// State the pcurve of every coedge whose rim this build can describe.
///
/// A construction states the topology and then asks this once, instead of each site repeating the
/// question with a different amount of context in hand. A coedge whose rim has no stated pcurve keeps
/// `None`: the datum is absent, not guessed.
pub fn fill_pcurves(body: &mut Body) {
    // Read first, write second: a pcurve is computed from the body's curves and surfaces, and the
    // coedge it belongs to is a different field of the same body.
    let mut stated: std::collections::BTreeMap<(usize, u64), Option<PCurve>> =
        std::collections::BTreeMap::new();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            // A coedge that already states its rim keeps it: a sampled crossing states the run it was
            // built from, which is not the curve this pass would read off the surface.
            if coedge.pcurve.is_none() {
                stated
                    .entry((face.surface.0, coedge.edge.value()))
                    .or_insert_with(|| for_coedge(body, face.surface, coedge.edge));
            }
        }
    }
    for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        let surface = face.surface.0;
        for coedge in face.loops.iter_mut().flat_map(|loop_| &mut loop_.coedges) {
            if coedge.pcurve.is_none() {
                coedge.pcurve = stated
                    .get(&(surface, coedge.edge.value()))
                    .cloned()
                    .flatten();
            }
        }
    }
}

/// Whether `pcurve` reproduces `curve` on `surface` within `tolerance`.
///
/// This is the judge every pcurve has to pass, and the check `validate` repeats on a stored body. The
/// comparison is made in space, so a periodic parameter needs no special case, and at five parameters
/// for a curve stated in closed form: that is enough to catch a wrong branch, a wrong sign and a curve
/// of the wrong shape.
///
/// A **sampled** rim — a degree-1 spline, which is how a marched crossing states the run through its
/// own samples — is judged at its vertices instead, because between two of them its chord is a chord
/// and the arc it stands for is an arc: demanding that a chord equal an arc would refuse every
/// discretisation this build can make, whatever its fineness, and say nothing about whether the two
/// statements are the same rim. At the vertices the two are the same point or they are not.
pub fn agrees(surface: &SurfaceDef, curve: &CurveDef, pcurve: &PCurve, tolerance: f64) -> bool {
    if !(tolerance.is_finite() && tolerance >= 0.0) {
        return false;
    }
    // A spline a reader could not have validated — a malformed knot vector out of a file, say — is a
    // rim this build cannot answer for, so it is refused as a disagreement rather than reached for a
    // point and panicked on.
    if let PCurve::Nurbs2(spline) = pcurve
        && spline.validate().is_err()
    {
        return false;
    }
    sample_parameters(pcurve).into_iter().all(|t| {
        let Some(on_surface) = point_at(surface, pair(pcurve.point_at(t))) else {
            return false;
        };
        on_surface.distance(curve.point_at(t)) <= tolerance
    })
}

/// The parameters a pcurve is judged at: five even steps for a curve stated in closed form, and one per
/// vertex for a sampled rim, where a vertex is the only place the two statements claim the same point.
fn sample_parameters(pcurve: &PCurve) -> Vec<f64> {
    let even = |steps: usize| (0..=steps).map(|step| step as f64 / steps as f64).collect();
    match pcurve {
        PCurve::Nurbs2(spline) if spline.degree == 1 && spline.control.len() >= 2 => {
            let [low, high] = spline.domain();
            let mut found: Vec<f64> = (0..spline.control.len())
                .filter_map(|index| spline.knots.get(index + 1).copied())
                .map(|knot| (knot - low) / (high - low))
                .collect();
            found.retain(|t| t.is_finite());
            found.dedup_by(|one, other| (*one - *other).abs() <= 1e-12);
            if found.len() >= 2 { found } else { even(4) }
        }
        _ => even(4),
    }
}

fn pair(point: Point2) -> (f64, f64) {
    (point.x, point.y)
}

/// The candidates a rim's image could be, most likely first.
///
/// A plane is the one surface whose parameter map is affine, so a line, an arc, an ellipse and a spline
/// keep their kind there and are stated exactly. Every other surface is tried against the two images its
/// curves actually take — the run between the ends, and, for an arc, the run its sweep states — and the
/// verification decides.
fn candidates(surface: &SurfaceDef, curve: &CurveDef, tolerance: f64) -> Vec<PCurve> {
    if matches!(curve, CurveDef::CylinderSeam { .. }) {
        return cylinder_seam_pcurve(surface, curve, tolerance)
            .into_iter()
            .collect();
    }
    if let SurfaceDef::Plane { .. } = surface {
        return plane_curve(surface, curve, tolerance).into_iter().collect();
    }
    let (period_u, period_v) = periods_of(surface);
    let unwrap = |from: f64, to: f64, period: Option<f64>| match period {
        Some(period) => near(from, to, period),
        None => to,
    };
    let mut out = Vec::new();
    let (Some(from), Some(to)) = (
        parameters(surface, curve.point_at(0.0)),
        parameters(surface, curve.point_at(1.0)),
    ) else {
        return out;
    };
    out.push(PCurve::Line2 {
        from: Point2::new(from.0, from.1),
        to: Point2::new(
            unwrap(from.0, to.0, period_u),
            unwrap(from.1, to.1, period_v),
        ),
    });
    // A rim that closes on itself ends where it started, so the run between its ends cannot say how far
    // round it went — and the half-parameter point is ambiguous at exactly the case that matters: a rim
    // starting at a quarter turn answers "half a turn either way" there. The quarter point is not: a run
    // of at most one whole turn stands at most a quarter turn from its start at `t = 0.25`, which is
    // inside the half-turn a wrap decides without ambiguity, for any start and either sign.
    if let Some(quarter) = parameters(surface, curve.point_at(0.25)) {
        out.push(PCurve::Line2 {
            from: Point2::new(from.0, from.1),
            to: Point2::new(
                from.0 + 4.0 * (unwrap(from.0, quarter.0, period_u) - from.0),
                from.1 + 4.0 * (unwrap(from.1, quarter.1, period_v) - from.1),
            ),
        });
    }
    out
}

/// The periods of a surface's two parameters, where it closes on itself.
///
/// The evaluator states them, so a pcurve wraps exactly the directions a sample does: a cylinder's
/// and a torus's angle is `τ` of arc, and a swept or revolved parameter is one whole turn of its
/// generator's loop rather than `τ` of anything. Wrapping a swept parameter by `τ` would read every
/// closed rim as a fraction of a turn that it never was.
fn periods_of(surface: &SurfaceDef) -> (Option<f64>, Option<f64>) {
    SurfaceEval::period(surface)
}

/// A plane's image of a curve: the same kind of curve, in the plane's own coordinates.
fn plane_curve(surface: &SurfaceDef, curve: &CurveDef, tolerance: f64) -> Option<PCurve> {
    let SurfaceDef::Plane { origin, normal } = surface else {
        return None;
    };
    let normal = normal.normalized()?;
    let (right, up) = CurveDef::basis(normal);
    let project = |point: Point3| {
        let offset = point - *origin;
        Point2::new(offset.dot(right), offset.dot(up))
    };
    Some(match curve {
        CurveDef::Line {
            origin: start,
            direction,
            length,
        } => PCurve::Line2 {
            from: project(*start),
            to: project(*start + *direction * *length),
        },
        CurveDef::Circle {
            centre,
            normal: own,
            radius,
            start: _,
            span,
        } => {
            let centre2 = project(*centre);
            let first = project(curve.point_at(0.0));
            // A circle is read in the circle's own basis, so its image is a circle of the same radius; a
            // plane whose normal faces the other way mirrors the sweep, and the sign says so.
            let mirror = if own.normalized()?.dot(normal) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            PCurve::Circle2 {
                centre: centre2,
                radius: *radius,
                start: (first.y - centre2.y).atan2(first.x - centre2.x),
                span: mirror * span,
            }
        }
        CurveDef::Ellipse {
            centre,
            normal: own,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            let mirror = if own.normalized()?.dot(normal) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            PCurve::Ellipse2 {
                centre: project(*centre),
                x_axis: Vector2::new(x_axis.dot(right), x_axis.dot(up)),
                major: *major,
                minor: *minor,
                start: mirror * start,
                span: mirror * span,
            }
        }
        CurveDef::Nurbs(spline) => PCurve::Nurbs2(NurbsCurve2 {
            degree: spline.degree,
            // The map is affine, so a spline's control points map one by one and its weights and knots
            // do not change: the image is exactly the same spline, read in the plane.
            control: spline.control.iter().map(|point| project(*point)).collect(),
            weights: spline.weights.clone(),
            knots: spline.knots.clone(),
        }),
        CurveDef::CylinderSeam { .. } => return cylinder_seam_pcurve(surface, curve, tolerance),
    })
}

/// A smooth cubic parameter-plane spline for a [`CurveDef::CylinderSeam`] on any surface whose
/// analytic evaluator and inverse agree with the 3D seam curve.
///
/// The seam's image on either carrying cylinder (or on a diagonal plane when two equal-radius
/// perpendicular cylinders intersect along a planar ellipse) is smooth and parameterized in lockstep
/// with `t ∈ [0, 1]`. An unwrapped sample table keeps periodic longitudes continuous across `±π`
/// branch cuts so arbitrary parameter queries during adaptive cubic refinement stay on one sheet.
fn cylinder_seam_pcurve(surface: &SurfaceDef, curve: &CurveDef, tolerance: f64) -> Option<PCurve> {
    let (period_u, period_v) = periods_of(surface);
    const TABLE_STEPS: usize = 64;
    let check_tol = tolerance.max(1e-12);
    let mut table: Vec<(f64, f64)> = Vec::with_capacity(TABLE_STEPS + 1);
    let mut prev: Option<(f64, f64)> = None;
    for step in 0..=TABLE_STEPS {
        let t = step as f64 / TABLE_STEPS as f64;
        let pt = curve.point_at(t);
        let (mut u, mut v) = parameters(surface, pt)?;
        if let Some((pu, pv)) = prev {
            if let Some(period) = period_u {
                u = near(pu, u, period);
            }
            if let Some(period) = period_v {
                v = near(pv, v, period);
            }
        }
        let on_surface = point_at(surface, (u, v))?;
        if on_surface.distance(pt) > check_tol {
            return None;
        }
        prev = Some((u, v));
        table.push((u, v));
    }
    let sample = |t: f64| -> Option<[f64; 2]> {
        let t_clamped = t.clamp(0.0, 1.0);
        let scaled = t_clamped * TABLE_STEPS as f64;
        let idx = (scaled.floor() as usize).min(TABLE_STEPS - 1);
        let frac = scaled - idx as f64;
        let (u0, v0) = table[idx];
        let (u1, v1) = table[idx + 1];
        let u_hint = u0 + (u1 - u0) * frac;
        let v_hint = v0 + (v1 - v0) * frac;
        let (mut u, mut v) = parameters(surface, curve.point_at(t_clamped))?;
        if let Some(period) = period_u {
            u = near(u_hint, u, period);
        }
        if let Some(period) = period_v {
            v = near(v_hint, v, period);
        }
        Some([u, v])
    };
    crate::nurbs::fit::cubic(
        8,
        sample,
        |points, knots| {
            let weights = vec![1.0; points.len()];
            let control = points.into_iter().map(|[u, v]| Point2::new(u, v)).collect();
            NurbsCurve2::new(3, control, weights, knots)
                .ok()
                .map(PCurve::Nurbs2)
        },
        |trim, t| {
            let uv = trim.point_at(t);
            point_at(surface, (uv.x, uv.y))
                .is_some_and(|on_surf| on_surf.distance(curve.point_at(t)) <= check_tol)
        },
    )
}

/// The generator's own parameter at a point, for a swept surface's first coordinate.
fn generator_parameter(generator: &CurveDef, point: Point3) -> Option<f64> {
    let along = |angle: f64, start: f64, span: f64| -> Option<f64> {
        if span.abs() <= 0.0 {
            return None;
        }
        let mut turn = angle - start;
        while turn - span * 0.5 > std::f64::consts::PI {
            turn -= std::f64::consts::TAU;
        }
        while turn - span * 0.5 < -std::f64::consts::PI {
            turn += std::f64::consts::TAU;
        }
        Some(turn / span)
    };
    match generator {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            if *length <= 0.0 {
                return None;
            }
            Some((point - *origin).dot(*direction) / *length)
        }
        CurveDef::Circle {
            centre,
            normal,
            start,
            span,
            ..
        } => {
            let (right, up) = CurveDef::basis(normal.normalized()?);
            let offset = point - *centre;
            along(offset.dot(up).atan2(offset.dot(right)), *start, *span)
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            let y_axis = normal.normalized()?.cross(*x_axis);
            let offset = point - *centre;
            let (x, y) = (offset.dot(*x_axis) / *major, offset.dot(y_axis) / *minor);
            along(y.atan2(x), *start, *span)
        }
        _ => None,
    }
}

/// `to` moved by whole periods to stand within half a period of `from`: one run, one turn of the seam.
fn near(from: f64, to: f64, period: f64) -> f64 {
    let mut to = to;
    while to - from > period * 0.5 {
        to -= period;
    }
    while to - from < -period * 0.5 {
        to += period;
    }
    to
}
