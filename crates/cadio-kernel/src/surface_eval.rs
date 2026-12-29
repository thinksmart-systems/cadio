//! One evaluator every surface answers through.
//!
//! A face, an intersection loop and a mass property all need the same five answers from a
//! surface: the point and its two partials at a parameter, the curvature there, whether a
//! direction wraps, and which parameter a point sits at. This trait states those answers once,
//! so a caller does not match on the surface kind and each kind keeps its own closed form.
//!
//! The analytic parameter frames are the ones `nurbs_intersect::Analytic` already publishes,
//! so an inversion here and an intersection there put a point at the same `(u, v)`. A spline
//! and a swept surface have no closed form: their parameters are found by a coarse scan and a
//! damped Gauss–Newton walk, and a point is only reported when the residual that walk reached
//! is within the caller's tolerance.

use cadio_model::{CurveDef, Domain, NurbsSurface, Point3, SurfaceDef, Vector3};
use std::f64::consts::TAU;

mod domain;
pub use domain::infer_revolution_face_domain;

/// A point on a surface, framed by the two partial derivatives there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceSample {
    pub point: Point3,
    pub du: Vector3,
    pub dv: Vector3,
    /// The unit normal along `du × dv`, or zero where the parameterisation collapses: a sphere's
    /// pole, a cone's apex, a distinguished corner of a patch.
    pub normal: Vector3,
}

/// The curvature of a surface at a parameter: Gaussian and mean, and the pair they come from.
///
/// The principal curvatures are ordered larger first and are signed against `du × dv`, so a
/// cylinder's outward side has `mean = -1/(2R)` and a sphere's `-1/R`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceCurvature {
    pub gaussian: f64,
    pub mean: f64,
    pub principal: [f64; 2],
}

/// A point put back on a surface, with the distance it had to travel and the parameters it landed at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceProjection {
    pub u: f64,
    pub v: f64,
    pub point: Point3,
    pub distance: f64,
}

/// The five questions a caller asks of a surface.
pub trait SurfaceEval {
    /// The point at `(u, v)` and the partials that frame it, in the surface's own parameters.
    fn eval(&self, u: f64, v: f64) -> SurfaceSample;

    /// The curvature at `(u, v)`, signed against [`SurfaceSample::normal`].
    fn curvature(&self, u: f64, v: f64) -> SurfaceCurvature;

    /// The periods of `u` and `v` in parameter units, where the surface closes on itself.
    ///
    /// A cylinder, cone or sphere closes along its longitude; a swept surface closes along `u`
    /// when its generator does; a spline closes along a direction when its first and last control
    /// rows coincide. `None` means the parameter does not wrap.
    fn period(&self) -> (Option<f64>, Option<f64>);

    /// The parameters a point sits at, if it is on the surface within `tolerance`.
    ///
    /// `None` when the projection is further than `tolerance` from the point or falls outside
    /// `domain`, because a parameter that is not within the stated distance is not an inversion.
    fn invert(&self, point: Point3, domain: Option<Domain>, tolerance: f64) -> Option<(f64, f64)>;

    /// The closest point of the surface to `point`, whether or not the point is on it.
    ///
    /// Bounded by `domain` when one is given: the projection is clamped into it, which for these
    /// parameterisations is the closest point of the bounded patch because the two partials are
    /// perpendicular. `None` for a degenerate tolerance or domain.
    fn closest_point(
        &self,
        point: Point3,
        domain: Option<Domain>,
        tolerance: f64,
    ) -> Option<SurfaceProjection>;
}

impl SurfaceEval for SurfaceDef {
    fn eval(&self, u: f64, v: f64) -> SurfaceSample {
        sample(self, u, v)
    }

    fn curvature(&self, u: f64, v: f64) -> SurfaceCurvature {
        curvature_at(self, u, v)
    }

    fn period(&self) -> (Option<f64>, Option<f64>) {
        period_of(self)
    }

    fn invert(&self, point: Point3, domain: Option<Domain>, tolerance: f64) -> Option<(f64, f64)> {
        project(self, point, domain, tolerance)
            .filter(|projection| projection.distance <= tolerance)
            .map(|projection| (projection.u, projection.v))
    }

    fn closest_point(
        &self,
        point: Point3,
        domain: Option<Domain>,
        tolerance: f64,
    ) -> Option<SurfaceProjection> {
        project(self, point, domain, tolerance)
    }
}

/// The unit vector, or zero when there is no direction.
fn unit(vector: Vector3) -> Vector3 {
    vector.normalized().unwrap_or(Vector3::ZERO)
}

fn frame(point: Point3, du: Vector3, dv: Vector3) -> SurfaceSample {
    SurfaceSample {
        point,
        du,
        dv,
        normal: unit(du.cross(dv)),
    }
}

fn flat() -> SurfaceCurvature {
    SurfaceCurvature {
        gaussian: 0.0,
        mean: 0.0,
        principal: [0.0, 0.0],
    }
}

fn sample(surface: &SurfaceDef, u: f64, v: f64) -> SurfaceSample {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let (right, up) = CurveDef::basis(*normal);
            frame(*origin + right * u + up * v, right, up)
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin, cos) = u.sin_cos();
            let radial = right * cos + up * sin;
            frame(
                *origin + radial * *radius + axis * v,
                (up * cos - right * sin) * *radius,
                axis,
            )
        }
        // `u` is the angle and `v` the distance along the axis from the apex, so the cone's radius
        // there is `slope · v` — the frame `nurbs_intersect` reads.
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin, cos) = u.sin_cos();
            let radial = right * cos + up * sin;
            frame(
                *apex + axis * v + radial * (*slope * v),
                (up * cos - right * sin) * (*slope * v),
                axis + radial * *slope,
            )
        }
        // `u` is the longitude about world z and `v` the latitude, as the sphere's own closing
        // direction is the one round its poles.
        SurfaceDef::Sphere { centre, radius } => {
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = Vector3::new(cos_v * cos_u, cos_v * sin_u, sin_v);
            frame(
                *centre + radial * *radius,
                Vector3::new(-sin_u, cos_u, 0.0) * (*radius * cos_v),
                Vector3::new(-sin_v * cos_u, -sin_v * sin_u, cos_v) * *radius,
            )
        }
        // `u` is the generator's own normalized parameter, as `CurveDef::point_at` reads it, and `v`
        // the distance along the unit direction from the generator point.
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let along = unit(*direction);
            frame(
                generator.point_at(u) + along * v,
                generator_tangent(generator, u),
                along,
            )
        }
        // `u` is the angle round `axis` and `v` the angle round the tube, so `v = 0` is the
        // outermost equator: the tube's centre circle is at `major_radius` and the tube is
        // `minor_radius` round it (ADR 0039).
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = right * cos_u + up * sin_u;
            let tangent = up * cos_u - right * sin_u;
            let ring = *major_radius + *minor_radius * cos_v;
            frame(
                *centre + radial * ring + axis * (*minor_radius * sin_v),
                tangent * ring,
                (axis * cos_v - radial * sin_v) * *minor_radius,
            )
        }
        // `u` is the turning angle about `axis_dir` and `v` the generator's own parameter: the
        // generator point turned by Rodrigues' formula about the axis (ADR 0039).
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            let axis = unit(*axis_dir);
            let offset = generator.point_at(v) - *axis_origin;
            let (tangent, _) = generator_derivatives(generator, v);
            let turned = rodrigues(offset, axis, u);
            frame(
                *axis_origin + turned,
                axis.cross(turned),
                rodrigues(tangent, axis, u),
            )
        }
        SurfaceDef::Nurbs(surface) => {
            let (point, du, dv) = crate::nurbs::evaluate(surface, u, v);
            frame(point, du, dv)
        }
        SurfaceDef::Offset { base, distance } => sample_offset(base, *distance, u, v),
    }
}

struct SampleD2 {
    point: Point3,
    du: Vector3,
    dv: Vector3,
    duu: Vector3,
    duv: Vector3,
    dvv: Vector3,
}

fn sample_d2(surface: &SurfaceDef, u: f64, v: f64) -> SampleD2 {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let (right, up) = CurveDef::basis(*normal);
            SampleD2 {
                point: *origin + right * u + up * v,
                du: right,
                dv: up,
                duu: Vector3::ZERO,
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
            }
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin, cos) = u.sin_cos();
            let radial = right * cos + up * sin;
            SampleD2 {
                point: *origin + radial * *radius + axis * v,
                du: (up * cos - right * sin) * *radius,
                dv: axis,
                duu: radial * (-*radius),
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin, cos) = u.sin_cos();
            let radial = right * cos + up * sin;
            let tangent = up * cos - right * sin;
            SampleD2 {
                point: *apex + axis * v + radial * (*slope * v),
                du: tangent * (*slope * v),
                dv: axis + radial * *slope,
                duu: radial * (-*slope * v),
                duv: tangent * *slope,
                dvv: Vector3::ZERO,
            }
        }
        SurfaceDef::Sphere { centre, radius } => {
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = Vector3::new(cos_v * cos_u, cos_v * sin_u, sin_v);
            SampleD2 {
                point: *centre + radial * *radius,
                du: Vector3::new(-sin_u, cos_u, 0.0) * (*radius * cos_v),
                dv: Vector3::new(-sin_v * cos_u, -sin_v * sin_u, cos_v) * *radius,
                duu: Vector3::new(-cos_u, -sin_u, 0.0) * (*radius * cos_v),
                duv: Vector3::new(sin_u * sin_v, -cos_u * sin_v, 0.0) * *radius,
                dvv: radial * (-*radius),
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = right * cos_u + up * sin_u;
            let tangent = up * cos_u - right * sin_u;
            let ring = *major_radius + *minor_radius * cos_v;
            SampleD2 {
                point: *centre + radial * ring + axis * (*minor_radius * sin_v),
                du: tangent * ring,
                dv: (axis * cos_v - radial * sin_v) * *minor_radius,
                duu: radial * (-ring),
                duv: tangent * (-*minor_radius * sin_v),
                dvv: (axis * sin_v + radial * cos_v) * (-*minor_radius),
            }
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            let axis = unit(*axis_dir);
            let offset = generator.point_at(v) - *axis_origin;
            let (first, second) = generator_derivatives(generator, v);
            let turned = rodrigues(offset, axis, u);
            let du = axis.cross(turned);
            let dv = rodrigues(first, axis, u);
            SampleD2 {
                point: *axis_origin + turned,
                du,
                dv,
                duu: axis.cross(du),
                duv: axis.cross(dv),
                dvv: rodrigues(second, axis, u),
            }
        }
        SurfaceDef::Nurbs(surface) => {
            let d2 = crate::nurbs_ops::evaluate_surface_d2(surface, u, v);
            SampleD2 {
                point: d2.point,
                du: d2.du,
                dv: d2.dv,
                duu: d2.duu,
                duv: d2.duv,
                dvv: d2.dvv,
            }
        }
        SurfaceDef::Extrusion { .. } | SurfaceDef::Offset { .. } => {
            let ((u_low, u_high), (v_low, v_high)) = parameter_spans(surface);
            let hu = ((u_high - u_low).abs() * 1e-4)
                .max(u.abs() * 1e-4)
                .max(1e-7);
            let hv = ((v_high - v_low).abs() * 1e-4)
                .max(v.abs() * 1e-4)
                .max(1e-7);
            let c = sample(surface, u, v);
            let du_p = sample(surface, u + hu, v);
            let du_m = sample(surface, u - hu, v);
            let dv_p = sample(surface, u, v + hv);
            let dv_m = sample(surface, u, v - hv);
            SampleD2 {
                point: c.point,
                du: c.du,
                dv: c.dv,
                duu: (du_p.du - du_m.du) * (0.5 / hu),
                duv: (du_p.dv - du_m.dv) * (0.5 / hu),
                dvv: (dv_p.dv - dv_m.dv) * (0.5 / hv),
            }
        }
    }
}

fn sample_offset(base: &SurfaceDef, distance: f64, u: f64, v: f64) -> SurfaceSample {
    let d2 = sample_d2(base, u, v);
    let n = unit(d2.du.cross(d2.dv));
    if n == Vector3::ZERO {
        return frame(d2.point, Vector3::ZERO, Vector3::ZERO);
    }
    let e = d2.du.dot(d2.du);
    let f = d2.du.dot(d2.dv);
    let g = d2.dv.dot(d2.dv);
    let denom = e * g - f * f;
    let (nu, nv) = if !denom.is_finite() || e * g <= 0.0 || denom.abs() <= 1e-24 * (e * g) {
        (Vector3::ZERO, Vector3::ZERO)
    } else {
        let l = d2.duu.dot(n);
        let m = d2.duv.dot(n);
        let nn = d2.dvv.dot(n);
        (
            (d2.du * (f * m - g * l) + d2.dv * (f * l - e * m)) * (1.0 / denom),
            (d2.du * (f * nn - g * m) + d2.dv * (f * m - e * nn)) * (1.0 / denom),
        )
    };
    let point = d2.point + n * distance;
    let du = d2.du + nu * distance;
    let dv = d2.dv + nv * distance;
    frame(point, du, dv)
}

/// `offset` turned about the unit `axis` by `angle`, by Rodrigues' formula.
fn rodrigues(offset: Vector3, axis: Vector3, angle: f64) -> Vector3 {
    let (sin, cos) = angle.sin_cos();
    offset * cos + axis.cross(offset) * sin + axis * (axis.dot(offset) * (1.0 - cos))
}

/// The generator's first and second derivatives in its own normalized parameter.
///
/// Exact for every curve the model states: a line, an arc and an ellipse in closed form, and a
/// rational spline through the same homogeneous de Boor the curve's own point uses. Only a
/// `CylinderSeam` — a solved quartic with no stated derivative — is read by a difference, and it
/// says so where it is read.
pub(crate) fn generator_derivatives(generator: &CurveDef, v: f64) -> (Vector3, Vector3) {
    match generator {
        CurveDef::Line {
            direction, length, ..
        } => (*direction * *length, Vector3::ZERO),
        CurveDef::Circle {
            normal,
            radius,
            start,
            span,
            ..
        } => {
            let (right, up) = CurveDef::basis(*normal);
            let (sin, cos) = (start + span * v).sin_cos();
            (
                (up * cos - right * sin) * (*span * *radius),
                (right * cos + up * sin) * (-*span * *span * *radius),
            )
        }
        CurveDef::Ellipse {
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
            ..
        } => {
            let y_axis = normal.cross(*x_axis);
            let (sin, cos) = (start + span * v).sin_cos();
            (
                (y_axis * (*minor * cos) - *x_axis * (*major * sin)) * *span,
                (*x_axis * (*major * cos) + y_axis * (*minor * sin)) * (-*span * *span),
            )
        }
        // `CurveDef::point_at` reads a spline on its normalized parameter, so the curve's own
        // knot domain is what its derivatives are stated in and the span maps between them.
        CurveDef::Nurbs(spline) => {
            let [low, high] = spline.domain();
            let span = high - low;
            let derivatives = crate::nurbs_ops::evaluate_curve_d2(spline, low + span * v);
            (derivatives.d1 * span, derivatives.d2 * (span * span))
        }
        CurveDef::CylinderSeam { .. } => difference_derivatives(generator, v),
    }
}

/// The first and second derivatives of a curve read from its own points, second-order at the ends
/// of the parameter range where a central difference has no other side to read.
fn difference_derivatives(generator: &CurveDef, v: f64) -> (Vector3, Vector3) {
    const STEP: f64 = 1e-5;
    let at = |t: f64| Vector3::from(generator.point_at(t.clamp(0.0, 1.0)));
    let v = v.clamp(0.0, 1.0);
    if v <= STEP {
        let (p0, p1, p2) = (at(v), at(v + STEP), at(v + 2.0 * STEP));
        return (
            (p1 * 4.0 - p0 * 3.0 - p2) * (1.0 / (2.0 * STEP)),
            (p2 - p1 * 2.0 + p0) * (1.0 / (STEP * STEP)),
        );
    }
    if v >= 1.0 - STEP {
        let (p0, p1, p2) = (at(v), at(v - STEP), at(v - 2.0 * STEP));
        return (
            (p0 * 3.0 - p1 * 4.0 + p2) * (1.0 / (2.0 * STEP)),
            (p2 - p1 * 2.0 + p0) * (1.0 / (STEP * STEP)),
        );
    }
    (
        (at(v + STEP) - at(v - STEP)) * (1.0 / (2.0 * STEP)),
        (at(v + STEP) - at(v) * 2.0 + at(v - STEP)) * (1.0 / (STEP * STEP)),
    )
}

/// The generator's tangent by a central difference: a curve states its point, not its derivative.
fn generator_tangent(generator: &CurveDef, u: f64) -> Vector3 {
    const STEP: f64 = 1e-6;
    let low = (u - STEP).clamp(0.0, 1.0);
    let high = (u + STEP).clamp(0.0, 1.0);
    let span = high - low;
    if span <= 0.0 {
        return Vector3::ZERO;
    }
    (generator.point_at(high) - generator.point_at(low)) * (1.0 / span)
}

fn curvature_at(surface: &SurfaceDef, u: f64, v: f64) -> SurfaceCurvature {
    match surface {
        SurfaceDef::Plane { .. } => flat(),
        SurfaceDef::Cylinder { radius, .. } => {
            let curvature = if *radius == 0.0 { 0.0 } else { -1.0 / radius };
            SurfaceCurvature {
                gaussian: 0.0,
                mean: curvature * 0.5,
                principal: [curvature.max(0.0), curvature.min(0.0)],
            }
        }
        // A cone is developable, so one principal curvature is zero; the other is the circle of
        // radius `|slope · v|` seen through the normal, which is `1/(r · √(1 + slope²))`. The
        // radius is taken unsigned: the normal points outward on both nappes, so the surface curves
        // away from it on both, and the curvature never turns positive below the apex.
        SurfaceDef::Cone { slope, .. } => {
            let radius = (slope * v).abs();
            let curvature = if radius == 0.0 || *slope == 0.0 {
                0.0
            } else {
                -1.0 / (radius * (1.0 + slope * slope).sqrt())
            };
            SurfaceCurvature {
                gaussian: 0.0,
                mean: curvature * 0.5,
                principal: [curvature.max(0.0), curvature.min(0.0)],
            }
        }
        SurfaceDef::Sphere { radius, .. } => {
            let curvature = if *radius == 0.0 { 0.0 } else { -1.0 / radius };
            SurfaceCurvature {
                gaussian: curvature * curvature,
                mean: curvature,
                principal: [curvature, curvature],
            }
        }
        SurfaceDef::Torus {
            axis,
            major_radius,
            minor_radius,
            ..
        } => torus_curvature(*axis, *major_radius, *minor_radius, v),
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => revolution_curvature(*axis_origin, *axis_dir, generator, u, v),
        SurfaceDef::Extrusion { .. } | SurfaceDef::Nurbs(_) => numeric_curvature(surface, u, v),
        SurfaceDef::Offset { base, distance } => offset_curvature(base, *distance, u, v),
    }
}

fn offset_curvature(base: &SurfaceDef, distance: f64, u: f64, v: f64) -> SurfaceCurvature {
    let base_curv = curvature_at(base, u, v);
    let base_n = sample(base, u, v).normal;
    let off_n = sample_offset(base, distance, u, v).normal;
    let flip = if base_n != Vector3::ZERO && off_n != Vector3::ZERO && off_n.dot(base_n) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let map_k = |k: f64| -> f64 {
        let denom = 1.0 - distance * k;
        if !denom.is_finite() || denom.abs() <= 1e-12 {
            0.0
        } else {
            flip * k / denom
        }
    };
    let k0 = map_k(base_curv.principal[0]);
    let k1 = map_k(base_curv.principal[1]);
    SurfaceCurvature {
        gaussian: k0 * k1,
        mean: 0.5 * (k0 + k1),
        principal: [k0.max(k1), k0.min(k1)],
    }
}

/// The torus's principal curvatures in closed form.
///
/// The tube's own circle gives `-1/r` against the outward normal — the same sign a sphere of that
/// radius has — and the ring gives `-cos v / A` with `A = R + r cos v`: positive on the outer
/// equator, zero on the two crowns, negative on the inner equator. `du × dv` is `r·A` times that
/// outward normal, so a spindle or a negative minor radius reverses the frame and negates both.
fn torus_curvature(axis: Vector3, major: f64, minor: f64, v: f64) -> SurfaceCurvature {
    if !major.is_finite() || !minor.is_finite() || minor == 0.0 || unit(axis) == Vector3::ZERO {
        return flat();
    }
    let ring = major + minor * v.cos();
    if !ring.is_finite() {
        return flat();
    }
    // A ring torus has `R > r > 0`, so `ring >= R - r > 0` and neither division is singular. A
    // spindle pinches at `ring = 0`, where the ring's curvature is unbounded: a finite stand-in
    // beside the sign is the honest answer there, because the alternative is a NaN that poisons
    // every later measurement of the body.
    let scale = major.abs() + minor.abs();
    let ring = if ring.abs() <= 1e-12 * scale {
        1e-12 * scale
    } else {
        ring
    };
    let frame = if minor * ring >= 0.0 { 1.0 } else { -1.0 };
    let along_ring = -frame * v.cos() / ring;
    let along_tube = -frame / minor;
    SurfaceCurvature {
        gaussian: along_ring * along_tube,
        mean: 0.5 * (along_ring + along_tube),
        principal: [along_ring.max(along_tube), along_ring.min(along_tube)],
    }
}

/// A surface of revolution's curvatures from its first and second fundamental forms.
///
/// The second derivatives are the axis's own: `∂_uu p = a × ∂_u p`, `∂_uv p = a × ∂_v p`, and
/// `∂_vv p` is the generator's second derivative turned with it. Nothing here is differenced except
/// a generator curve that has no closed-form derivative, which states so where it is read.
fn revolution_curvature(
    axis_origin: Point3,
    axis_dir: Vector3,
    generator: &CurveDef,
    u: f64,
    v: f64,
) -> SurfaceCurvature {
    let axis = unit(axis_dir);
    if axis == Vector3::ZERO {
        return flat();
    }
    let offset = generator.point_at(v) - axis_origin;
    let (first, second) = generator_derivatives(generator, v);
    let turned = rodrigues(offset, axis, u);
    let du = axis.cross(turned);
    let dv = rodrigues(first, axis, u);
    let normal = unit(du.cross(dv));
    if normal == Vector3::ZERO {
        // The point is on the axis: the turning parameter does not move it, so there is no frame.
        return flat();
    }
    let (e, f, g) = (du.dot(du), du.dot(dv), dv.dot(dv));
    let denominator = e * g - f * f;
    // The bound is dimensionless: `EG - F²` is a length to the fourth, so comparing it against an
    // absolute number would call a small revolution's frame degenerate and a large one's not.
    if e * g <= 0.0 || denominator <= 1e-24 * (e * g) {
        return flat();
    }
    let duu = axis.cross(du);
    let duv = axis.cross(dv);
    let dvv = rodrigues(second, axis, u);
    let (l, m, n) = (normal.dot(duu), normal.dot(duv), normal.dot(dvv));
    let gaussian = (l * n - m * m) / denominator;
    let mean = (e * n - 2.0 * f * m + g * l) / (2.0 * denominator);
    if !gaussian.is_finite() || !mean.is_finite() {
        return flat();
    }
    let spread = (mean * mean - gaussian).max(0.0).sqrt();
    SurfaceCurvature {
        gaussian,
        mean,
        principal: [mean + spread, mean - spread],
    }
}

/// Curvature from the first and second fundamental forms, with the second derivative read by a
/// central difference of the point. Exact forms are used where the surface has one; this is for
/// the two kinds whose shape is a net or a sweep.
fn numeric_curvature(surface: &SurfaceDef, u: f64, v: f64) -> SurfaceCurvature {
    let ((u_low, u_high), (v_low, v_high)) = parameter_spans(surface);
    // The step keeps up with the parameter's own magnitude: a sweep's `v` is a length, and a step
    // far smaller than the coordinates would divide their own rounding by nothing.
    let hu = ((u_high - u_low).abs() * 1e-3)
        .max(u.abs() * 1e-3)
        .max(1e-9);
    let hv = ((v_high - v_low).abs() * 1e-3)
        .max(v.abs() * 1e-3)
        .max(1e-9);
    let at = |u: f64, v: f64| sample(surface, u, v).point;
    let centre = at(u, v);
    let doubled = |plus: Point3, minus: Point3| (plus - centre) + (minus - centre);
    let along_u = doubled(at(u + hu, v), at(u - hu, v)) * (1.0 / (hu * hu));
    let along_v = doubled(at(u, v + hv), at(u, v - hv)) * (1.0 / (hv * hv));
    let mixed = (doubled(at(u + hu, v + hv), at(u - hu, v - hv))
        - doubled(at(u + hu, v - hv), at(u - hu, v + hv)))
        * (1.0 / (4.0 * hu * hv));

    let sample = sample(surface, u, v);
    let (e, f, g) = (
        sample.du.dot(sample.du),
        sample.du.dot(sample.dv),
        sample.dv.dot(sample.dv),
    );
    let (l, m, n) = (
        sample.normal.dot(along_u),
        sample.normal.dot(mixed),
        sample.normal.dot(along_v),
    );
    let denominator = e * g - f * f;
    if !denominator.is_finite() || denominator.abs() <= 1e-18 * (e * g).max(1.0) {
        return flat();
    }
    let gaussian = (l * n - m * m) / denominator;
    let mean = (e * n - 2.0 * f * m + g * l) / (2.0 * denominator);
    if !gaussian.is_finite() || !mean.is_finite() {
        return flat();
    }
    let spread = (mean * mean - gaussian).max(0.0).sqrt();
    SurfaceCurvature {
        gaussian,
        mean,
        principal: [mean + spread, mean - spread],
    }
}

fn parameter_spans(surface: &SurfaceDef) -> ((f64, f64), (f64, f64)) {
    match surface {
        SurfaceDef::Nurbs(surface) => {
            let ([u0, u1], [v0, v1]) = surface.domain();
            ((u0, u1), (v0, v1))
        }
        SurfaceDef::Offset { base, .. } => parameter_spans(base),
        _ => ((0.0, 1.0), (0.0, 1.0)),
    }
}

/// Angles can be evaluated on any turn. Closed spline and generator parameters
/// still need to stay inside their native knot or curve interval.
pub(crate) fn angular_periods(surface: &SurfaceDef) -> (Option<f64>, Option<f64>) {
    match surface {
        SurfaceDef::Cylinder { .. }
        | SurfaceDef::Cone { .. }
        | SurfaceDef::Sphere { .. }
        | SurfaceDef::Revolution { .. } => (Some(TAU), None),
        SurfaceDef::Torus { .. } => (Some(TAU), Some(TAU)),
        SurfaceDef::Offset { base, .. } => angular_periods(base),
        SurfaceDef::Plane { .. } | SurfaceDef::Extrusion { .. } | SurfaceDef::Nurbs(_) => {
            (None, None)
        }
    }
}

fn period_of(surface: &SurfaceDef) -> (Option<f64>, Option<f64>) {
    match surface {
        SurfaceDef::Extrusion { generator, .. } => (generator.is_closed().then_some(1.0), None),
        SurfaceDef::Revolution { generator, .. } => (
            angular_periods(surface).0,
            generator.is_closed().then_some(1.0),
        ),
        SurfaceDef::Nurbs(surface) => spline_periods(surface),
        SurfaceDef::Offset { base, .. } => period_of(base),
        _ => angular_periods(surface),
    }
}

pub(crate) fn spline_periods(surface: &NurbsSurface) -> (Option<f64>, Option<f64>) {
    (closed_rows(surface, true), closed_rows(surface, false))
}

/// The parameter period of a spline along a direction, when its first and last control rows are the
/// same net with the same weights. The period is then the domain's own span.
fn closed_rows(surface: &NurbsSurface, along_u: bool) -> Option<f64> {
    let rows = surface.control.len();
    let columns = surface.control.first()?.len();
    if rows < 2 || columns < 2 {
        return None;
    }
    let same = if along_u {
        (0..columns).all(|column| {
            surface.control[0][column] == surface.control[rows - 1][column]
                && surface.weights[0][column] == surface.weights[rows - 1][column]
        })
    } else {
        (0..rows).all(|row| {
            surface.control[row][0] == surface.control[row][columns - 1]
                && surface.weights[row][0] == surface.weights[row][columns - 1]
        })
    };
    if !same {
        return None;
    }
    let ([u0, u1], [v0, v1]) = surface.domain();
    if along_u {
        Some(u1 - u0)
    } else {
        Some(v1 - v0)
    }
}

/// The closest point, and the parameters it lands at.
fn project(
    surface: &SurfaceDef,
    point: Point3,
    domain: Option<Domain>,
    tolerance: f64,
) -> Option<SurfaceProjection> {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return None;
    }
    if let Some(domain) = domain
        && (domain.u1 < domain.u0 || domain.v1 < domain.v0)
    {
        return None;
    }
    let (u, v) = match surface {
        SurfaceDef::Plane { origin, normal } => {
            let normal = unit(*normal);
            if normal == Vector3::ZERO {
                return None;
            }
            let (right, up) = CurveDef::basis(normal);
            let offset = Vector3::from(point) - Vector3::from(*origin);
            (offset.dot(right), offset.dot(up))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius: _,
        } => {
            let axis = unit(*axis);
            if axis == Vector3::ZERO {
                return None;
            }
            let (right, up) = CurveDef::basis(axis);
            let offset = Vector3::from(point) - Vector3::from(*origin);
            let along = offset.dot(axis);
            let across = offset - axis * along;
            (across.dot(up).atan2(across.dot(right)), along)
        }
        // The closest point of the cone: each nappe is one quadratic, and the nearer one wins. The
        // longitude follows the nappe, because a signed slope reads the same radial direction from
        // the other side. A bounded domain decides after clamping, because a single-nappe frustum
        // can put its rim on the side the unconstrained solution did not choose.
        SurfaceDef::Cone { apex, axis, slope } => {
            let slope = *slope;
            let axis = unit(*axis);
            if axis == Vector3::ZERO || !slope.is_finite() || slope == 0.0 {
                return None;
            }
            let (right, up) = CurveDef::basis(axis);
            let offset = Vector3::from(point) - Vector3::from(*apex);
            let along = offset.dot(axis);
            let across = offset - axis * along;
            let radial = across.length();
            let steep = slope.abs();
            let denominator = 1.0 + slope * slope;
            let angle = across.dot(up).atan2(across.dot(right));
            // The nearer axial position on each side of the apex, and the longitude that side
            // reads: which nappe a parameter addresses is the sign of `slope · v`.
            let candidates = [
                (
                    ((along + steep * radial) / denominator).max(0.0),
                    if slope >= 0.0 {
                        angle
                    } else {
                        angle + std::f64::consts::PI
                    },
                ),
                (
                    ((along - steep * radial) / denominator).min(0.0),
                    if slope >= 0.0 {
                        angle + std::f64::consts::PI
                    } else {
                        angle
                    },
                ),
            ];
            let squared = |v: f64| {
                let radius = steep * v.abs();
                (along - v) * (along - v) + (radial - radius) * (radial - radius)
            };
            if let Some(domain) = domain {
                let mut best: Option<SurfaceProjection> = None;
                for (v, u) in candidates {
                    let u = into_range(u, domain.u0, domain.u1, Some(TAU));
                    let v = v.clamp(domain.v0, domain.v1);
                    let at = sample(surface, u, v).point;
                    let candidate = SurfaceProjection {
                        u,
                        v,
                        point: at,
                        distance: at.distance(point),
                    };
                    if best.is_none_or(|best| candidate.distance < best.distance) {
                        best = Some(candidate);
                    }
                }
                return best;
            }
            let (v, u) = if squared(candidates[0].0) <= squared(candidates[1].0) {
                candidates[0]
            } else {
                candidates[1]
            };
            (u, v)
        }
        SurfaceDef::Sphere { centre, .. } => {
            let offset = Vector3::from(point) - Vector3::from(*centre);
            let length = offset.length();
            if length <= f64::MIN_POSITIVE {
                (0.0, 0.0)
            } else {
                (
                    offset.y.atan2(offset.x),
                    (offset.z / length).clamp(-1.0, 1.0).asin(),
                )
            }
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let direction = unit(*direction);
            if direction == Vector3::ZERO {
                return None;
            }
            project_extrusion(generator, direction, point, domain)
        }
        // The torus separates: the azimuth comes from the point's own side of the axis, and the
        // tube angle from the nearest point of the tube's circle in the meridian half-plane.
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let axis = unit(*axis);
            if axis == Vector3::ZERO || !major_radius.is_finite() || !minor_radius.is_finite() {
                return None;
            }
            let (right, up) = CurveDef::basis(axis);
            let offset = point - *centre;
            let along = offset.dot(axis);
            let across = offset - axis * along;
            let radial = across.length();
            // On the axis the azimuth is anybody's; the meridian half-plane still names the tube
            // angle, which is what keeps this close to a point the surface never carries.
            let u = if radial <= f64::MIN_POSITIVE {
                0.0
            } else {
                across.dot(up).atan2(across.dot(right))
            };
            let v = along.atan2(radial - *major_radius);
            // A bounded piece of a torus is not the whole ring: when the azimuth's nearest
            // representative falls outside the stated box, clamping the *angle* would name a
            // meridian the point never stands on. The closest point is then on one of the two
            // boundary meridians, and the tube angle is the nearest point of that meridian's own
            // circle — measured in that meridian's half-plane, which is what `offset · radial(u_b)`
            // is.
            let Some(bounds) = domain else {
                return Some(finish(surface, u, v, point, None));
            };
            let near = wrapped_near(u, bounds.u0, bounds.u1, Some(TAU));
            let slack = (bounds.u1 - bounds.u0).abs() * 1e-12;
            if near >= bounds.u0 - slack && near <= bounds.u1 + slack {
                return Some(finish(surface, u, v, point, Some(bounds)));
            }
            let mut best: Option<(f64, f64, f64)> = None;
            for boundary in [bounds.u0, bounds.u1] {
                let (sin, cos) = boundary.sin_cos();
                let meridian = right * cos + up * sin;
                let tube = into_range(
                    along.atan2(offset.dot(meridian) - *major_radius),
                    bounds.v0,
                    bounds.v1,
                    Some(TAU),
                );
                let at = sample(surface, boundary, tube).point;
                let distance = at.distance(point);
                if best.is_none_or(|(closest, _, _)| distance < closest) {
                    best = Some((distance, boundary, tube));
                }
            }
            let (_, boundary, tube) = best?;
            return Some(finish(surface, boundary, tube, point, Some(bounds)));
        }
        // The same separation: the turning angle is the point's azimuth, and the generator's own
        // parameter is the nearest point of the generator to the point's meridian half-plane.
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            let axis = unit(*axis_dir);
            if axis == Vector3::ZERO {
                return None;
            }
            let (right, up) = CurveDef::basis(axis);
            let offset = point - *axis_origin;
            let along = offset.dot(axis);
            let across = offset - axis * along;
            let radial = across.length();
            let (v_low, v_high) = match domain {
                Some(domain) => (domain.v0, domain.v1),
                None => (0.0, 1.0),
            };
            let v = closest_generator_parameter(
                generator,
                *axis_origin,
                axis,
                radial,
                along,
                v_low,
                v_high,
            );
            // The turning angle is measured **from the generator as stated**: `u = 0` puts the
            // generator where it is, which is what makes `eval` and this inverse one map.
            let at = generator.point_at(v) - *axis_origin;
            let generator_across = at - axis * at.dot(axis);
            let u = if radial <= f64::MIN_POSITIVE || generator_across.length() <= f64::MIN_POSITIVE
            {
                0.0
            } else {
                across.dot(up).atan2(across.dot(right))
                    - generator_across.dot(up).atan2(generator_across.dot(right))
            };
            (u, v)
        }
        SurfaceDef::Nurbs(surface) => project_spline(surface, point, domain)?,
        SurfaceDef::Offset { base, distance } => {
            project_offset(surface, base, *distance, point, domain, tolerance)?
        }
    };
    Some(finish(surface, u, v, point, domain))
}

fn project_offset(
    offset_surface: &SurfaceDef,
    base: &SurfaceDef,
    distance: f64,
    point: Point3,
    domain: Option<Domain>,
    tolerance: f64,
) -> Option<(f64, f64)> {
    let target = Vector3::from(point);
    let mut seeds: Vec<(f64, f64)> = Vec::new();
    if let Some(p0) = project(base, point, domain, tolerance) {
        seeds.push((p0.u, p0.v));
        let n0 = sample(base, p0.u, p0.v).normal;
        if n0 != Vector3::ZERO
            && let Some(p1) = project(base, point + n0 * (-distance), domain, tolerance)
        {
            seeds.push((p1.u, p1.v));
        }
    }
    if seeds.is_empty() {
        return None;
    }
    let (period_u, period_v) = period_of(offset_surface);
    let mut best: Option<(f64, f64, f64)> = None;
    for seed in seeds {
        let mut u = seed.0;
        let mut v = seed.1;
        let mut local_best: Option<(f64, f64, f64)> = None;
        for _ in 0..48 {
            let s = sample(offset_surface, u, v);
            let residual = Vector3::from(s.point) - target;
            let current = residual.length();
            if local_best.is_none_or(|(d, _, _)| current < d) {
                local_best = Some((current, u, v));
            }
            if current <= 1e-13 * (1.0 + target.length()) {
                break;
            }
            let a = s.du.dot(s.du);
            let b = s.du.dot(s.dv);
            let c = s.dv.dot(s.dv);
            let det = a * c - b * b;
            let scale = a * c;
            if !det.is_finite() || scale.is_nan() || scale <= 0.0 || det.abs() <= 1e-24 * scale {
                break;
            }
            let p = -s.du.dot(residual);
            let q = -s.dv.dot(residual);
            let mut step_u = (p * c - q * b) / det;
            let mut step_v = (a * q - b * p) / det;
            if !step_u.is_finite() || !step_v.is_finite() {
                break;
            }
            let (prev_u, prev_v) = (u, v);
            let mut accepted = false;
            for _ in 0..8 {
                let mut next_u = u + step_u;
                let mut next_v = v + step_v;
                if let Some(d) = domain {
                    next_u = into_range(next_u, d.u0, d.u1, period_u);
                    next_v = into_range(next_v, d.v0, d.v1, period_v);
                }
                let at = sample(offset_surface, next_u, next_v).point;
                if (Vector3::from(at) - target).length() < current {
                    u = next_u;
                    v = next_v;
                    accepted = true;
                    break;
                }
                step_u *= 0.5;
                step_v *= 0.5;
            }
            if !accepted || (u - prev_u).abs().max((v - prev_v).abs()) <= 1e-15 {
                break;
            }
        }
        if let Some(cand) = local_best
            && best.is_none_or(|(d, _, _)| cand.0 < d)
        {
            best = Some(cand);
        }
    }
    best.map(|(_, u, v)| (u, v))
}

fn finish(
    surface: &SurfaceDef,
    u: f64,
    v: f64,
    point: Point3,
    domain: Option<Domain>,
) -> SurfaceProjection {
    let (period_u, period_v) = period_of(surface);
    let (u, v) = match domain {
        Some(domain) => (
            into_range(u, domain.u0, domain.u1, period_u),
            into_range(v, domain.v0, domain.v1, period_v),
        ),
        None => (u, v),
    };
    let at = sample(surface, u, v).point;
    SurfaceProjection {
        u,
        v,
        point: at,
        distance: at.distance(point),
    }
}

/// `t` moved into `[low, high]`, keeping the representative a periodic parameter is closest to.
fn into_range(t: f64, low: f64, high: f64, period: Option<f64>) -> f64 {
    wrapped_near(t, low, high, period).clamp(low, high)
}

/// `t` moved by whole periods to the representative nearest `[low, high]`, **before** any clamping.
///
/// A caller that has to know whether clamping happened — the torus, whose bounded piece puts the
/// closest point on a boundary meridian rather than at a clamped angle — asks this, and a caller
/// that just wants a parameter inside the box asks [`into_range`].
pub(crate) fn wrapped_near(t: f64, low: f64, high: f64, period: Option<f64>) -> f64 {
    let mut t = t;
    if let Some(period) = period
        && period > 0.0
        && high > low
    {
        t = low + (t - low).rem_euclid(period);
        let distance_to_range = |value: f64| {
            if value < low {
                low - value
            } else if value > high {
                value - high
            } else {
                0.0
            }
        };
        if distance_to_range(t - period) < distance_to_range(t) {
            t -= period;
        }
    }
    t
}

/// The closest parameter of a swept surface: one scan of the generator, refined by golden section,
/// with the distance along the direction solved exactly at each generator parameter.
fn project_extrusion(
    generator: &CurveDef,
    direction: Vector3,
    point: Point3,
    domain: Option<Domain>,
) -> (f64, f64) {
    let (u_low, u_high) = match domain {
        Some(domain) => (domain.u0, domain.u1),
        None => (0.0, 1.0),
    };
    let v_bounds = domain.map(|domain| (domain.v0, domain.v1));
    let along_at = |u: f64| -> (Vector3, f64) {
        let offset = point - generator.point_at(u);
        let along = offset.dot(direction);
        (offset, along)
    };
    let v_at = |along: f64| match v_bounds {
        Some((low, high)) => along.clamp(low, high),
        None => along,
    };
    let squared = |u: f64| -> f64 {
        let (offset, along) = along_at(u);
        let residual = offset - direction * v_at(along);
        residual.dot(residual)
    };
    let span = u_high - u_low;
    if span.is_nan() || span <= 0.0 {
        return (u_low, v_at(along_at(u_low).1));
    }
    const STEPS: usize = 32;
    let width = span / STEPS as f64;
    let at = |i: usize| u_low + i as f64 * width;
    let samples: [_; STEPS + 1] = std::array::from_fn(|i| squared(at(i)));
    // A single winning sample can be on the wrong side of a tight turn.
    // Refine each local minimum, including both ends of a closing seam.
    let mut u = u_low;
    let mut distance = samples[0];
    for (i, &value) in samples.iter().enumerate() {
        if value < distance {
            u = at(i);
            distance = value;
        }
        let left = i.saturating_sub(1);
        let right = (i + 1).min(STEPS);
        if value > samples[left]
            || value > samples[right]
            || (value == samples[left] && value == samples[right])
        {
            continue;
        }
        let candidate = golden_section(squared, at(left), at(right));
        let residual = squared(candidate);
        if residual < distance {
            u = candidate;
            distance = residual;
        }
    }
    let (_, along) = along_at(u);
    (u, v_at(along))
}

/// The generator's own parameter nearest a point of the meridian half-plane it sweeps.
///
/// The distance to the *parallel circle* a generator point states depends only on that point's
/// distance from the axis and its position along it, so the search is over two numbers and not over
/// the turning angle. A revolution's `v` has no inverse in closed form for every generator, and a
/// scan over the one parameter is both cheap and branch-free.
fn closest_generator_parameter(
    generator: &CurveDef,
    axis_origin: Point3,
    axis: Vector3,
    radial: f64,
    along: f64,
    v_low: f64,
    v_high: f64,
) -> f64 {
    let span = v_high - v_low;
    if !span.is_finite() || span <= 0.0 {
        return v_low;
    }
    let squared = |v: f64| {
        let offset = generator.point_at(v) - axis_origin;
        let height = offset.dot(axis);
        let reach = (offset - axis * height).length();
        (reach - radial) * (reach - radial) + (height - along) * (height - along)
    };
    const STEPS: usize = 64;
    let mut best = v_low;
    let mut best_value = f64::INFINITY;
    for step in 0..=STEPS {
        let v = v_low + span * step as f64 / STEPS as f64;
        let value = squared(v);
        if value < best_value {
            best_value = value;
            best = v;
        }
    }
    let width = span / STEPS as f64;
    golden_section(
        squared,
        (best - width).max(v_low),
        (best + width).min(v_high),
    )
}

fn golden_section(f: impl Fn(f64) -> f64, mut low: f64, mut high: f64) -> f64 {
    const RATIO: f64 = 0.618_033_988_749_894_8;
    let mut c = high - RATIO * (high - low);
    let mut d = low + RATIO * (high - low);
    let (mut fc, mut fd) = (f(c), f(d));
    for _ in 0..80 {
        if high - low <= 1e-15 * (1.0 + low.abs() + high.abs()) {
            break;
        }
        if fc < fd {
            high = d;
            d = c;
            fd = fc;
            c = high - RATIO * (high - low);
            fc = f(c);
        } else {
            low = c;
            c = d;
            fc = fd;
            d = low + RATIO * (high - low);
            fd = f(d);
        }
    }
    (low + high) * 0.5
}

/// The closest parameter of a spline: a coarse grid seeds a damped Gauss–Newton walk, and the
/// closest of several seeds wins, so a fold does not trap the answer in a wrong patch.
fn project_spline(
    surface: &NurbsSurface,
    point: Point3,
    domain: Option<Domain>,
) -> Option<(f64, f64)> {
    let ([knot_u0, knot_u1], [knot_v0, knot_v1]) = surface.domain();
    let (u_low, u_high, v_low, v_high) = match domain {
        Some(domain) => (domain.u0, domain.u1, domain.v0, domain.v1),
        None => (knot_u0, knot_u1, knot_v0, knot_v1),
    };
    if u_high.is_nan()
        || v_high.is_nan()
        || u_low.is_nan()
        || v_low.is_nan()
        || u_high <= u_low
        || v_high <= v_low
    {
        return None;
    }
    let target = Vector3::from(point);
    const STEPS: usize = 8;
    let mut seeds: Vec<(f64, f64, f64)> = Vec::with_capacity((STEPS + 1) * (STEPS + 1));
    for i in 0..=STEPS {
        for j in 0..=STEPS {
            let u = u_low + (u_high - u_low) * i as f64 / STEPS as f64;
            let v = v_low + (v_high - v_low) * j as f64 / STEPS as f64;
            let at = crate::nurbs::evaluate_point(surface, u, v);
            seeds.push(((Vector3::from(at) - target).length(), u, v));
        }
    }
    seeds.sort_by(|a, b| a.0.total_cmp(&b.0));
    let hit_tol = 1e-12 * (1.0 + target.length());
    let mut best: Option<(f64, f64, f64)> = None;
    for &(_, u, v) in seeds.iter().take(6) {
        if let Some((distance, u, v)) =
            refine_spline(surface, target, (u, v), (u_low, u_high), (v_low, v_high))
            && best.is_none_or(|(closest, _, _)| distance < closest)
        {
            best = Some((distance, u, v));
            if distance <= hit_tol {
                break;
            }
        }
    }
    best.map(|(_, u, v)| (u, v))
}

pub(crate) fn refine_spline(
    surface: &NurbsSurface,
    target: Vector3,
    seed: (f64, f64),
    u_range: (f64, f64),
    v_range: (f64, f64),
) -> Option<(f64, f64, f64)> {
    let (mut u, mut v) = seed;
    let mut best: Option<(f64, f64, f64)> = None;
    for _ in 0..64 {
        let (at, along_u, along_v) = crate::nurbs::evaluate(surface, u, v);
        let residual = Vector3::from(at) - target;
        let current = residual.length();
        if best.is_none_or(|(closest, _, _)| current < closest) {
            best = Some((current, u, v));
        }
        if current <= 1e-13 * (1.0 + target.length()) {
            break;
        }
        let (a, b, c) = (
            along_u.dot(along_u),
            along_u.dot(along_v),
            along_v.dot(along_v),
        );
        let (p, q) = (-along_u.dot(residual), -along_v.dot(residual));
        let determinant = a * c - b * b;
        let scale = a * c;
        // A degenerate Jacobian is a point where the parameterisation collapses; Newton has
        // nothing to solve there, so the seed is abandoned rather than nudged. The bound is
        // relative: the determinant carries the patch's own derivatives, so an absolute one
        // would refuse a small or stretched patch that is perfectly well parameterised.
        if !determinant.is_finite()
            || scale.is_nan()
            || scale <= 0.0
            || determinant.abs() <= 1e-24 * scale
        {
            break;
        }
        let mut step_u = (p * c - q * b) / determinant;
        let mut step_v = (a * q - b * p) / determinant;
        if !step_u.is_finite() || !step_v.is_finite() {
            break;
        }
        // Damping: a step that lengthens the residual is halved, so a nearly parallel Jacobian
        // walks downhill instead of overshooting.
        let (previous_u, previous_v) = (u, v);
        let mut accepted = false;
        for _ in 0..8 {
            let next_u = (u + step_u).clamp(u_range.0, u_range.1);
            let next_v = (v + step_v).clamp(v_range.0, v_range.1);
            let at = crate::nurbs::evaluate_point(surface, next_u, next_v);
            if (Vector3::from(at) - target).length() < current {
                u = next_u;
                v = next_v;
                accepted = true;
                break;
            }
            step_u *= 0.5;
            step_v *= 0.5;
        }
        if !accepted || (u - previous_u).abs().max((v - previous_v).abs()) <= 1e-15 {
            break;
        }
    }
    best
}
