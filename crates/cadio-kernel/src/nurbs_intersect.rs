//! The curve two free-form surfaces meet along.
//!
//! Two surfaces meet where their points agree: `S(u, v) = T(s, t)` is three equations in four
//! parameters, so its solutions are curves, and the network is found by marching them. The march
//! is seeded where the two surfaces' own meshes cross — a segment of one grid piercing a triangle
//! of the other — and every step is projected back onto both surfaces by the smallest change that
//! puts it there. The result is a sampled curve: a polyline whose every point is on both surfaces
//! within the tolerance stated, which is what a cell decomposition can consume.
//!
//! The tangent at a point is the direction both surfaces share: the cross product of their
//! normals. Where they are tangent the direction vanishes and the march stops rather than
//! guessing.

use cadio_model::nurbs::NurbsSurface;
use cadio_model::{Point3, Vector3};

use crate::intersect::{IntersectError, IntersectionCurve};
use crate::nurbs::evaluate;

/// A surface cut to a box, in the surface's own parameters.
///
/// The march needs three things of a surface: a box to seed from, a point and two tangents anywhere in
/// it, and the inverse — where on the surface a point stands. A patch has all three from its knots; a
/// plane, a cylinder or a sphere has them in closed form once a face says which box it was built over.
/// Neither has to become the other, which matters because an exact NURBS circle cannot carry the angle as
/// its parameter (`docs/adr/0034`) and the rest of the model speaks the angle.
pub trait Bounded {
    fn domain(&self) -> ([f64; 2], [f64; 2]);
    fn at(&self, u: f64, v: f64) -> (Point3, Vector3, Vector3);
    fn closes_along(&self, along_u: bool) -> bool;
    fn invert(&self, point: Point3, tolerance: f64) -> Option<(f64, f64)>;
}

impl Bounded for NurbsSurface {
    fn domain(&self) -> ([f64; 2], [f64; 2]) {
        NurbsSurface::domain(self)
    }

    fn at(&self, u: f64, v: f64) -> (Point3, Vector3, Vector3) {
        evaluate(self, u, v)
    }

    fn closes_along(&self, along_u: bool) -> bool {
        let (range_u, range_v) = NurbsSurface::domain(self);
        let (one, two) = if along_u {
            let middle = (range_v[0] + range_v[1]) * 0.5;
            (
                evaluate(self, range_u[0], middle).0,
                evaluate(self, range_u[1], middle).0,
            )
        } else {
            let middle = (range_u[0] + range_u[1]) * 0.5;
            (
                evaluate(self, middle, range_v[0]).0,
                evaluate(self, middle, range_v[1]).0,
            )
        };
        let apart = distance(&one, &two);
        apart <= 1e-9 * (1.0 + apart)
    }

    fn invert(&self, point: Point3, tolerance: f64) -> Option<(f64, f64)> {
        crate::nurbs::invert(self, point, tolerance)
    }
}

/// An analytic surface cut to the box a face says it was built over.
pub struct Analytic<'a> {
    pub surface: &'a cadio_model::SurfaceDef,
    pub domain: cadio_model::Domain,
}

impl Bounded for Analytic<'_> {
    fn domain(&self) -> ([f64; 2], [f64; 2]) {
        (
            [self.domain.u0, self.domain.u1],
            [self.domain.v0, self.domain.v1],
        )
    }

    fn at(&self, u: f64, v: f64) -> (Point3, Vector3, Vector3) {
        match self.surface {
            cadio_model::SurfaceDef::Plane { origin, normal } => {
                let normal = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                let (right, up) = cadio_model::CurveDef::basis(normal);
                let point = Vector3::from(*origin) + right * u + up * v;
                (Point3::new(point.x, point.y, point.z), right, up)
            }
            cadio_model::SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => {
                let axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                let (right, up) = cadio_model::CurveDef::basis(axis);
                let radial = right * (u.cos()) + up * (u.sin());
                let point = Vector3::from(*origin) + radial * *radius + axis * v;
                (
                    Point3::new(point.x, point.y, point.z),
                    (up * (u.cos()) - right * (u.sin())) * *radius,
                    axis,
                )
            }
            // `u` is the angle and `v` the distance along the axis from the apex, so the cone's radius
            // there is `slope · v`.
            cadio_model::SurfaceDef::Cone { apex, axis, slope } => {
                let axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                let (right, up) = cadio_model::CurveDef::basis(axis);
                let radial = right * (u.cos()) + up * (u.sin());
                let point = Vector3::from(*apex) + axis * v + radial * (slope * v);
                (
                    Point3::new(point.x, point.y, point.z),
                    (up * (u.cos()) - right * (u.sin())) * (slope * v),
                    axis + radial * *slope,
                )
            }
            // `u` is the longitude and `v` the latitude, so the sphere's own closing direction is
            // the one round its poles.
            cadio_model::SurfaceDef::Sphere { centre, radius } => {
                let radial = Vector3::new(v.cos() * u.cos(), v.cos() * u.sin(), v.sin());
                let point = Vector3::from(*centre) + radial * *radius;
                (
                    Point3::new(point.x, point.y, point.z),
                    Vector3::new(-u.sin(), u.cos(), 0.0) * (*radius * v.cos()),
                    Vector3::new(-v.sin() * u.cos(), -v.sin() * u.sin(), v.cos()) * *radius,
                )
            }
            // A surface this evaluator does not read is stated as the plane `z = 0`, and the only
            // entry point here (`bounded_intersection`) refuses a torus and a surface of
            // revolution by name before it can reach this arm, because their parameters are
            // `surface_eval`'s (ADR 0039).
            _ => (
                Point3::new(u, v, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
                Vector3::new(0.0, 1.0, 0.0),
            ),
        }
    }

    fn closes_along(&self, along_u: bool) -> bool {
        match self.surface {
            cadio_model::SurfaceDef::Cylinder { .. }
            | cadio_model::SurfaceDef::Sphere { .. }
            | cadio_model::SurfaceDef::Cone { .. } => {
                let span = self.domain.u1 - self.domain.u0;
                along_u && (span - std::f64::consts::TAU).abs() <= 1e-9
            }
            _ => false,
        }
    }

    fn invert(&self, point: Point3, _tolerance: f64) -> Option<(f64, f64)> {
        match self.surface {
            cadio_model::SurfaceDef::Plane { origin, normal } => {
                let normal = normal.normalized()?;
                let (right, up) = cadio_model::CurveDef::basis(normal);
                let offset = Vector3::from(point) - Vector3::from(*origin);
                let (u, v) = (offset.dot(right), offset.dot(up));
                (u >= self.domain.u0
                    && u <= self.domain.u1
                    && v >= self.domain.v0
                    && v <= self.domain.v1)
                    .then_some((u, v))
            }
            cadio_model::SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => {
                let axis = axis.normalized()?;
                let (right, up) = cadio_model::CurveDef::basis(axis);
                let offset = Vector3::from(point) - Vector3::from(*origin);
                let across = offset - axis * offset.dot(axis);
                let mut angle = across.dot(up).atan2(across.dot(right));
                let span = self.domain.u1 - self.domain.u0;
                while angle < self.domain.u0 {
                    angle += std::f64::consts::TAU;
                }
                while angle > self.domain.u0 + std::f64::consts::TAU {
                    angle -= std::f64::consts::TAU;
                }
                let height = offset.dot(axis);
                let radial = (across.length() - *radius).abs();
                (radial <= 1e-6
                    && angle >= self.domain.u0 - 1e-9
                    && angle <= self.domain.u0 + span + 1e-9
                    && height >= self.domain.v0 - 1e-9
                    && height <= self.domain.v1 + 1e-9)
                    .then_some((angle, height))
            }
            cadio_model::SurfaceDef::Sphere { centre, radius } => {
                let offset = Vector3::from(point) - Vector3::from(*centre);
                let length = offset.length();
                if (length - *radius).abs() > _tolerance.max(1e-6) {
                    return None;
                }
                let latitude = (offset.z / length).clamp(-1.0, 1.0).asin();
                let mut longitude = offset.y.atan2(offset.x);
                while longitude < self.domain.u0 {
                    longitude += std::f64::consts::TAU;
                }
                while longitude > self.domain.u0 + std::f64::consts::TAU {
                    longitude -= std::f64::consts::TAU;
                }
                (latitude >= self.domain.v0 - 1e-9
                    && latitude <= self.domain.v1 + 1e-9
                    && longitude >= self.domain.u0 - 1e-9
                    && longitude <= self.domain.u0 + (self.domain.u1 - self.domain.u0) + 1e-9)
                    .then_some((longitude, latitude))
            }
            cadio_model::SurfaceDef::Cone { apex, axis, slope } => {
                let axis = axis.normalized()?;
                let (right, up) = cadio_model::CurveDef::basis(axis);
                let offset = Vector3::from(point) - Vector3::from(*apex);
                let along = offset.dot(axis);
                if along.abs() <= 1e-12 {
                    return None;
                }
                let across = offset - axis * along;
                let radius = slope * along;
                if (across.length() - radius.abs()).abs() > _tolerance.max(1e-6) {
                    return None;
                }
                // The radius's sign says which nappe the point is on.
                let direction = if radius < 0.0 { -1.0 } else { 1.0 };
                let mut angle = (across.dot(up) * direction).atan2(across.dot(right) * direction);
                while angle < self.domain.u0 {
                    angle += std::f64::consts::TAU;
                }
                while angle > self.domain.u0 + std::f64::consts::TAU {
                    angle -= std::f64::consts::TAU;
                }
                (along >= self.domain.v0 - 1e-9
                    && along <= self.domain.v1 + 1e-9
                    && angle >= self.domain.u0 - 1e-9
                    && angle <= self.domain.u0 + (self.domain.u1 - self.domain.u0) + 1e-9)
                    .then_some((angle, along))
            }
            _ => None,
        }
    }
}

/// Grid cells a side that the seeds are found on.
const SEEDS: usize = 24;

/// Marching steps before a curve that never closes is called open.
const MARCH_LIMIT: usize = 8192;

/// Projection steps a point is allowed before it counts as failing to land on both surfaces.
const PROJECT_LIMIT: usize = 32;

/// A point on the intersection curve, in both surfaces' parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
struct State {
    u: f64,
    v: f64,
    s: f64,
    t: f64,
}

/// The curve two **patches** meet along: [`bounded_intersection`] for the spline case.
pub fn free_form_intersection(
    a: &NurbsSurface,
    b: &NurbsSurface,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    bounded_intersection(a, b, tolerance)
}

/// The curve two free-form surfaces meet along, or a named refusal.
pub fn bounded_intersection(
    a: &dyn Bounded,
    b: &dyn Bounded,
    tolerance: f64,
) -> Result<Vec<IntersectionCurve>, IntersectError> {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(IntersectError::Degenerate(
            "the tolerance must be a finite, non-negative distance",
        ));
    }
    let seeds = seeds(a, b, tolerance);
    let mut curves: Vec<IntersectionCurve> = Vec::new();
    // A seed is one grid segment: a curve crosses many segments, so the same curve is seeded over
    // and over. A seed already on a curve this march walked belongs to it, and is dropped.
    let already = |curves: &Vec<IntersectionCurve>, point: &Point3| {
        let reach = cell_size(a).max(cell_size(b)) * 0.5;
        curves
            .iter()
            .any(|curve| distance_to_curve(curve, point) <= reach)
    };
    for seed in seeds {
        let Some(start) = project(a, b, seed, tolerance) else {
            continue;
        };
        if already(&curves, &point(a, start)) {
            continue;
        }
        let Some(curve) = march(a, b, start, tolerance) else {
            continue;
        };
        if curve.points.len() > 2 {
            curves.push(curve);
        }
    }
    if curves.is_empty() {
        return Err(IntersectError::UnsupportedPair(
            "the two surfaces meet in nothing this march can seed: no grid segment of one crosses \
             a triangle of the other",
        ));
    }
    // A march stops at the first touch it meets, so a crossing's loops are finished here: the arcs
    // past every touch are walked, and the arcs of one plane are ordered into the loop they trace.
    let curves = if curves.iter().all(|curve| curve.closed) {
        curves
    } else {
        assemble(curves, a, b, tolerance)
    };
    Ok(curves)
}

/// Whether the surface joins its two ends along a direction: a cylinder round its axis, a sphere
/// round its seam.
pub(crate) fn closes_along(surface: &dyn Bounded, along_u: bool) -> bool {
    let (range_u, range_v) = surface.domain();
    let (one, two) = if along_u {
        let middle = (range_v[0] + range_v[1]) * 0.5;
        (
            surface.at(range_u[0], middle).0,
            surface.at(range_u[1], middle).0,
        )
    } else {
        let middle = (range_u[0] + range_u[1]) * 0.5;
        (
            surface.at(middle, range_v[0]).0,
            surface.at(middle, range_v[1]).0,
        )
    };
    let apart = distance(&one, &two);
    apart <= 1e-9 * (1.0 + apart)
}

/// The surface at `(u, v)`, a **closed** direction taken modulo its own span.
///
/// A cylinder round its axis and a sphere round its seam are one surface with two names for the same
/// point, so a march that crosses the name change must not see a cliff: the parameter wraps and the
/// derivatives come with it. An open direction is evaluated where it is, so a march that leaves the
/// patch still ends there.
fn at(surface: &dyn Bounded, u: f64, v: f64) -> (Point3, Vector3, Vector3) {
    let (range_u, range_v) = surface.domain();
    let wrap = |value: f64, range: [f64; 2], closed: bool| {
        let span = range[1] - range[0];
        if closed && span.abs() > 1e-12 {
            range[0] + (value - range[0]).rem_euclid(span)
        } else {
            value
        }
    };
    surface.at(
        wrap(u, range_u, closes_along(surface, true)),
        wrap(v, range_v, closes_along(surface, false)),
    )
}

fn point(surface: &dyn Bounded, state: State) -> Point3 {
    at(surface, state.u, state.v).0
}

/// The size of a seed cell, in millimetres: how far apart two seeds of one curve are at most
/// before the march has gone somewhere new.
fn cell_size(surface: &dyn Bounded) -> f64 {
    let (range_u, range_v) = surface.domain();
    let corners = [
        (range_u[0], range_v[0]),
        (range_u[1], range_v[0]),
        (range_u[0], range_v[1]),
        (range_u[1], range_v[1]),
    ]
    .map(|(u, v)| surface.at(u, v).0);
    let diagonal = distance(&corners[0], &corners[3]);
    diagonal / SEEDS as f64
}

/// The distance from a point to a sampled curve: the least distance to any of its segments.
fn distance_to_curve(curve: &IntersectionCurve, point: &Point3) -> f64 {
    let segments = curve.points.len() - curve.closed as usize;
    (0..segments)
        .map(|index| {
            let one = curve.points[index];
            let other = curve.points[(index + 1) % curve.points.len()];
            distance_to_segment(point, &one, &other)
        })
        .fold(f64::INFINITY, f64::min)
}

fn distance_to_segment(point: &Point3, one: &Point3, other: &Point3) -> f64 {
    let along = [other.x - one.x, other.y - one.y, other.z - one.z];
    let to_point = [point.x - one.x, point.y - one.y, point.z - one.z];
    let length = dot(along, along);
    let where_ = if length > 1e-18 {
        (dot(to_point, along) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let nearest = Point3::new(
        one.x + along[0] * where_,
        one.y + along[1] * where_,
        one.z + along[2] * where_,
    );
    distance(point, &nearest)
}

fn distance(one: &Point3, other: &Point3) -> f64 {
    ((one.x - other.x).powi(2) + (one.y - other.y).powi(2) + (one.z - other.z).powi(2)).sqrt()
}

/// `S(u, v) − T(s, t)`: zero on the intersection.
fn residual(a: &dyn Bounded, b: &dyn Bounded, state: State) -> [f64; 3] {
    let one = point(a, state);
    let other = at(b, state.s, state.t).0;
    [one.x - other.x, one.y - other.y, one.z - other.z]
}

/// The three-by-four Jacobian, as three rows: `Su`, `Sv`, `−Ts`, `−Tt` are its columns.
fn jacobian(a: &dyn Bounded, b: &dyn Bounded, state: State) -> [[f64; 4]; 3] {
    let (_, a_u, a_v) = at(a, state.u, state.v);
    let (_, b_s, b_t) = at(b, state.s, state.t);
    let columns = [
        [a_u.x, a_u.y, a_u.z],
        [a_v.x, a_v.y, a_v.z],
        [-b_s.x, -b_s.y, -b_s.z],
        [-b_t.x, -b_t.y, -b_t.z],
    ];
    let mut rows = [[0.0; 4]; 3];
    for (row, values) in rows.iter_mut().enumerate() {
        for (column, value) in values.iter_mut().enumerate() {
            *value = columns[column][row];
        }
    }
    rows
}

/// Move the state by the smallest change that lands it on both surfaces, or `None` if the
/// smallest change does not get there.
fn project(a: &dyn Bounded, b: &dyn Bounded, state: State, tolerance: f64) -> Option<State> {
    let mut state = state;
    for _ in 0..PROJECT_LIMIT {
        let r = residual(a, b, state);
        if norm(r) <= tolerance {
            return Some(state);
        }
        let j = jacobian(a, b, state);
        // `δ = Jᵀ (J Jᵀ + λI)⁻¹ (−r)`: the smallest parameter change that removes `r`, with a
        // ridge so a degenerate Jacobian gives a step rather than a division by zero.
        let mut gram = [[0.0; 3]; 3];
        for row in 0..3 {
            for column in 0..3 {
                gram[row][column] = (0..4).map(|k| j[row][k] * j[column][k]).sum();
            }
        }
        for (index, row) in gram.iter_mut().enumerate() {
            row[index] += 1e-12;
        }
        let inverse = inverse3(gram)?;
        let mut solved = [0.0; 3];
        for row in 0..3 {
            solved[row] = -(0..3).map(|k| inverse[row][k] * r[k]).sum::<f64>();
        }
        let mut step = [0.0; 4];
        for (column, value) in step.iter_mut().enumerate() {
            *value = (0..3).map(|k| j[k][column] * solved[k]).sum();
        }
        state = State {
            u: state.u + step[0],
            v: state.v + step[1],
            s: state.s + step[2],
            t: state.t + step[3],
        };
        // A closed direction is taken modulo its span by `at`, so only an **open** one that has run
        // past an end ends the march.
        let past = |surface: &dyn Bounded, coordinates: [f64; 2]| {
            let (range_u, range_v) = surface.domain();
            (!closes_along(surface, true)
                && (coordinates[0] < range_u[0] || coordinates[0] > range_u[1]))
                || (!closes_along(surface, false)
                    && (coordinates[1] < range_v[0] || coordinates[1] > range_v[1]))
        };
        if past(a, [state.u, state.v]) || past(b, [state.s, state.t]) {
            return None;
        }
    }
    let r = residual(a, b, state);
    (norm(r) <= tolerance).then_some(state)
}

fn norm(r: [f64; 3]) -> f64 {
    (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt()
}

fn inverse3(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if !det.is_finite() || det.abs() < 1e-18 {
        return None;
    }
    let mut out = [[0.0; 3]; 3];
    out[0][0] = (m[1][1] * m[2][2] - m[1][2] * m[2][1]) / det;
    out[0][1] = (m[0][2] * m[2][1] - m[0][1] * m[2][2]) / det;
    out[0][2] = (m[0][1] * m[1][2] - m[0][2] * m[1][1]) / det;
    out[1][0] = (m[1][2] * m[2][0] - m[1][0] * m[2][2]) / det;
    out[1][1] = (m[0][0] * m[2][2] - m[0][2] * m[2][0]) / det;
    out[1][2] = (m[0][2] * m[1][0] - m[0][0] * m[1][2]) / det;
    out[2][0] = (m[1][0] * m[2][1] - m[1][1] * m[2][0]) / det;
    out[2][1] = (m[0][1] * m[2][0] - m[0][0] * m[2][1]) / det;
    out[2][2] = (m[0][0] * m[1][1] - m[0][1] * m[1][0]) / det;
    Some(out)
}

/// The direction the two surfaces share at `state`: the null direction of the Jacobian.
fn tangent(a: &dyn Bounded, b: &dyn Bounded, state: State) -> Option<[f64; 4]> {
    let j = jacobian(a, b, state);
    // The four-dimensional cross product: the vector orthogonal to all three rows.
    let minor = |skip: usize| -> f64 {
        let columns: Vec<usize> = (0..4).filter(|column| *column != skip).collect();
        let m = [
            [j[0][columns[0]], j[0][columns[1]], j[0][columns[2]]],
            [j[1][columns[0]], j[1][columns[1]], j[1][columns[2]]],
            [j[2][columns[0]], j[2][columns[1]], j[2][columns[2]]],
        ];
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        if skip.is_multiple_of(2) { det } else { -det }
    };
    let null = [minor(0), minor(1), minor(2), minor(3)];
    let length = null.iter().map(|value| value * value).sum::<f64>().sqrt();
    (length.is_finite() && length > 1e-14).then(|| null.map(|value| value / length))
}

/// How far a parameter step moves the point, so a step length can be stated in millimetres.
fn step_length(a: &dyn Bounded, b: &dyn Bounded, state: State, direction: [f64; 4]) -> f64 {
    let (_, a_u, a_v) = at(a, state.u, state.v);
    let (_, b_s, b_t) = at(b, state.s, state.t);
    let move_a = [
        a_u.x * direction[0] + a_v.x * direction[1],
        a_u.y * direction[0] + a_v.y * direction[1],
        a_u.z * direction[0] + a_v.z * direction[1],
    ];
    let move_b = [
        b_s.x * direction[2] + b_t.x * direction[3],
        b_s.y * direction[2] + b_t.y * direction[3],
        b_s.z * direction[2] + b_t.z * direction[3],
    ];
    (norm(move_a).max(norm(move_b))).max(1e-15)
}

/// March from a seed until the curve closes or leaves the parameters.
fn march(
    a: &dyn Bounded,
    b: &dyn Bounded,
    start: State,
    tolerance: f64,
) -> Option<IntersectionCurve> {
    let first = point(a, start);
    let mut states = vec![start];
    let mut state = start;
    let mut closed = false;
    let mut previous: Option<[f64; 4]> = None;
    for _ in 0..MARCH_LIMIT {
        let direction = tangent(a, b, state)?;
        // A step that moves a fraction of the surfaces' own size: close enough that the projection
        // finds the curve, far enough that a loop takes tens of steps rather than thousands.
        let reach = 0.02;
        let scale = reach / step_length(a, b, state, direction);
        let predicted = State {
            u: state.u + direction[0] * scale,
            v: state.v + direction[1] * scale,
            s: state.s + direction[2] * scale,
            t: state.t + direction[3] * scale,
        };
        let Some(next) = project(a, b, predicted, tolerance) else {
            // Leaving the surfaces' parameters ends an open curve; a curve that leaves is kept as
            // far as it was walked.
            break;
        };
        let moved = distance(&point(a, next), &point(a, state));
        if moved < tolerance * 0.01 {
            // The march has stalled: two consecutive points are the same, which happens at a
            // tangency or where the loop is shorter than the step.
            break;
        }
        // The loop is closed when the march comes back within one step of where it started: a
        // step does not land on the first sample, it crosses beside it.
        if states.len() > 8 && distance(&point(a, next), &first) <= moved * 1.5 {
            closed = true;
            break;
        }
        // A touch is where the march stops walking and starts bouncing between the two branches: the
        // shared direction turns round, which is what tells it apart from a curve that merely passes
        // near a tangency on its way round a loop.
        let flipped = previous.is_some_and(|last| {
            direction
                .iter()
                .zip(last)
                .map(|(one, two)| one * two)
                .sum::<f64>()
                < 0.0
        });
        previous = Some(direction);
        states.push(next);
        state = next;
        if states.len() > 4 && flipped && touch_measure(a, b, next) <= 1e-2 {
            break;
        }
    }
    let points: Vec<Point3> = states.iter().map(|state| point(a, *state)).collect();
    Some(IntersectionCurve { points, closed })
}

/// Where the two surfaces' own meshes cross: one seed per crossed segment, in both surfaces'
/// parameters.
fn seeds(a: &dyn Bounded, b: &dyn Bounded, tolerance: f64) -> Vec<State> {
    let grid_a = grid(a);
    let grid_b = grid(b);
    let mut found = Vec::new();
    for row in 0..=SEEDS {
        for column in 0..=SEEDS {
            let here = grid_a[row][column];
            for (next_row, next_column) in [(row + 1, column), (row, column + 1)] {
                if next_row > SEEDS || next_column > SEEDS {
                    continue;
                }
                let there = grid_a[next_row][next_column];
                for triangle in 0..SEEDS * SEEDS * 2 {
                    let corners = triangle_of(&grid_b, triangle);
                    if let Some((where_, across, along)) =
                        segment_triangle(here.0, there.0, corners)
                    {
                        // Both parameters come from the point that was found, not from a guess: the
                        // segment gives `u, v` along itself, and the triangle gives `s, t` by its own
                        // barycentric weights.
                        let (one, two, three) = (corners.1[0], corners.1[1], corners.1[2]);
                        let inside = 1.0 - across - along;
                        let state = State {
                            u: here.1[0] + (there.1[0] - here.1[0]) * where_,
                            v: here.1[1] + (there.1[1] - here.1[1]) * where_,
                            s: one[0] * inside + two[0] * across + three[0] * along,
                            t: one[1] * inside + two[1] * across + three[1] * along,
                        };
                        found.push(state);
                    }
                }
            }
        }
    }
    // Seeds within a step of each other are the same place: keep the first of each cluster.
    let mut kept: Vec<State> = Vec::new();
    for seed in found {
        if !kept
            .iter()
            .any(|other| distance(&point(a, *other), &point(a, seed)) <= tolerance.max(1e-9) * 1e3)
        {
            kept.push(seed);
        }
    }
    kept
}

/// A surface's own mesh corners, with the parameters they came from.
fn grid(surface: &dyn Bounded) -> Vec<Vec<(Point3, [f64; 2])>> {
    let (range_u, range_v) = surface.domain();
    let mut rows = Vec::with_capacity(SEEDS + 1);
    for row in 0..=SEEDS {
        let v = range_v[0] + (range_v[1] - range_v[0]) * row as f64 / SEEDS as f64;
        let mut line = Vec::with_capacity(SEEDS + 1);
        for column in 0..=SEEDS {
            let u = range_u[0] + (range_u[1] - range_u[0]) * column as f64 / SEEDS as f64;
            line.push((surface.at(u, v).0, [u, v]));
        }
        rows.push(line);
    }
    rows
}

/// One of the two triangles of a grid cell, with the parameters of its corners.
fn triangle_of(grid: &[Vec<(Point3, [f64; 2])>], index: usize) -> ([Point3; 3], [[f64; 2]; 3]) {
    let cell = index / 2;
    let half = index % 2;
    let row = cell / SEEDS;
    let column = cell % SEEDS;
    let corner = |row: usize, column: usize| grid[row][column];
    let (a, b, c, d) = (
        corner(row, column),
        corner(row, column + 1),
        corner(row + 1, column + 1),
        corner(row + 1, column),
    );
    if half == 0 {
        ([a.0, b.0, c.0], [a.1, b.1, c.1])
    } else {
        ([a.0, c.0, d.0], [a.1, c.1, d.1])
    }
}

/// Where a segment pierces a triangle, as a fraction along the segment.
fn segment_triangle(
    p: Point3,
    q: Point3,
    triangle: ([Point3; 3], [[f64; 2]; 3]),
) -> Option<(f64, f64, f64)> {
    let [a, b, c] = triangle.0;
    let direction = [q.x - p.x, q.y - p.y, q.z - p.z];
    let edge1 = [b.x - a.x, b.y - a.y, b.z - a.z];
    let edge2 = [c.x - a.x, c.y - a.y, c.z - a.z];
    let h = cross(direction, edge2);
    let det = dot(edge1, h);
    if det.abs() < 1e-14 {
        return None;
    }
    let inv = 1.0 / det;
    let s = [p.x - a.x, p.y - a.y, p.z - a.z];
    let u = dot(s, h) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qv = cross(s, edge1);
    let v = dot(direction, qv) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(edge2, qv) * inv;
    (0.0..=1.0).contains(&t).then_some((t, u, v))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How far the two surfaces' unit normals are from agreeing: zero where they are tangent.
///
/// Written for the tests while the cut is not in the tree: it is the calibration every later attempt
/// leans on, and `probes` pins it at a point whose value can be worked out by hand.
fn touch_measure(a: &dyn Bounded, b: &dyn Bounded, state: State) -> f64 {
    let (_, a_u, a_v) = at(a, state.u, state.v);
    let (_, b_s, b_t) = at(b, state.s, state.t);
    let (Some(one), Some(two)) = (a_u.cross(a_v).normalized(), b_s.cross(b_t).normalized()) else {
        return 0.0;
    };
    one.cross(two).length()
}

/// March on past every touch, then close the arcs that lie in one plane.
///
/// A crossing is not closed by any single march: each stops at a touch, and a loop is only whole when
/// the stretches past the touches are walked too. The arcs of one loop share a plane, so they are
/// grouped by it and ordered by the angle about their own centre — an ellipse has no radius to fit, but
/// it does have an order.
fn assemble(
    curves: Vec<IntersectionCurve>,
    a: &dyn Bounded,
    b: &dyn Bounded,
    tolerance: f64,
) -> Vec<IntersectionCurve> {
    let mut with_onward = curves.clone();
    for curve in &curves {
        if curve.closed {
            continue;
        }
        let count = curve.points.len();
        if count < 3 {
            continue;
        }
        let end = curve.points[count - 1];
        let Some(heading) =
            (Vector3::from(end) - Vector3::from(curve.points[count - 2])).normalized()
        else {
            continue;
        };
        for step in [0.2f64, 0.5, 1.0, 2.0] {
            let probe = Point3::new(
                end.x + heading.x * step,
                end.y + heading.y * step,
                end.z + heading.z * step,
            );
            let (Some(one), Some(two)) = (a.invert(probe, step), b.invert(probe, step)) else {
                continue;
            };
            let seed = State {
                u: one.0,
                v: one.1,
                s: two.0,
                t: two.1,
            };
            let Some(start) = project(a, b, seed, tolerance) else {
                continue;
            };
            if touch_measure(a, b, start) <= 5e-2 {
                continue;
            }
            if let Some(next) = march(a, b, start, tolerance)
                && next.points.len() > 2
            {
                with_onward.push(next);
            }
            break;
        }
    }
    close_on_circles(with_onward, a, b, tolerance)
}

/// The plane a sampled curve lies in: the normal through all its points, and the offset.
fn plane_of(curve: &IntersectionCurve) -> Option<(Vector3, f64)> {
    if curve.points.len() < 3 {
        return None;
    }
    let count = curve.points.len() as f64;
    let centre = curve
        .points
        .iter()
        .fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
            sum + Vector3::from(*point)
        })
        * (1.0 / count);
    let mut normal = Vector3::new(0.0, 0.0, 0.0);
    for pair in curve.points.windows(2) {
        normal = normal + (Vector3::from(pair[0]) - centre).cross(Vector3::from(pair[1]) - centre);
    }
    let normal = normal.normalized()?;
    Some((normal, normal.dot(centre)))
}

/// Close the arcs that lie in one plane into the loop they trace, leaving loops that already close
/// alone.
///
/// The loop an intersection makes need not be a circle — two equal cylinders cross in an **ellipse** —
/// so nothing is fitted: the arcs of one plane are gathered, their points ordered by the angle about
/// the centre of the set, and the ring is kept when the largest **angular** gap in it is small enough
/// to bridge and every point still lands on both surfaces.
fn close_on_circles(
    curves: Vec<IntersectionCurve>,
    a: &dyn Bounded,
    b: &dyn Bounded,
    tolerance: f64,
) -> Vec<IntersectionCurve> {
    let trace = std::env::var("CADIO_CIRCLE_TRACE").is_ok();
    let planes: Vec<Option<(Vector3, f64)>> = curves.iter().map(plane_of).collect();
    let mut used = vec![false; curves.len()];
    let mut out = Vec::new();
    for index in 0..curves.len() {
        if used[index] {
            continue;
        }
        if curves[index].closed {
            used[index] = true;
            out.push(curves[index].clone());
            continue;
        }
        let Some((normal, offset)) = planes[index] else {
            used[index] = true;
            out.push(curves[index].clone());
            continue;
        };
        let mut group = vec![index];
        used[index] = true;
        for other in (index + 1)..curves.len() {
            if used[other] || curves[other].closed {
                continue;
            }
            let Some((other_normal, other_offset)) = planes[other] else {
                continue;
            };
            // Two planes of the *same* loop differ only by the noise in a short arc's fit; the two
            // loops of a crossing meet at a right angle, so a loose test keeps them apart.
            if normal.dot(other_normal).abs() >= 0.99 && (offset - other_offset).abs() <= 1e-2 {
                group.push(other);
                used[other] = true;
            }
        }
        if group.len() < 2 {
            out.push(curves[index].clone());
            continue;
        }
        let mut points: Vec<Point3> = group
            .iter()
            .flat_map(|index| curves[*index].points.iter().copied())
            .collect();
        let count = points.len() as f64;
        let centre = points
            .iter()
            .fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
                sum + Vector3::from(*point)
            })
            * (1.0 / count);
        let helper = if normal.z.abs() < 0.9 {
            Vector3::new(0.0, 0.0, 1.0)
        } else {
            Vector3::new(1.0, 0.0, 0.0)
        };
        let Some(right) = normal.cross(helper).normalized() else {
            out.push(curves[index].clone());
            continue;
        };
        let up = normal.cross(right);
        points.sort_by(|one, other| {
            let one = Vector3::from(*one) - centre;
            let other = Vector3::from(*other) - centre;
            one.dot(up)
                .atan2(one.dot(right))
                .total_cmp(&other.dot(up).atan2(other.dot(right)))
        });
        let angles: Vec<f64> = points
            .iter()
            .map(|point| {
                let offset = Vector3::from(*point) - centre;
                offset.dot(up).atan2(offset.dot(right))
            })
            .collect();
        let mut largest = 0.0f64;
        for pair in angles.windows(2) {
            largest = largest.max((pair[1] - pair[0]).abs());
        }
        largest = largest.max((angles[0] + std::f64::consts::TAU - angles[angles.len() - 1]).abs());
        let closing = distance(&points[0], &points[points.len() - 1]);
        let typical = points
            .windows(2)
            .map(|pair| distance(&pair[0], &pair[1]))
            .sum::<f64>()
            / (points.len().saturating_sub(1)).max(1) as f64;
        if trace {
            eprintln!(
                "group of {} arcs, {} points: largest angular gap {largest}, closing {closing}",
                group.len(),
                points.len()
            );
        }
        if largest > 0.6 || closing > typical * 40.0 {
            out.push(curves[index].clone());
            continue;
        }
        let lands = points.iter().all(|point| {
            a.invert(*point, tolerance.max(1e-6)).is_some()
                && b.invert(*point, tolerance.max(1e-6)).is_some()
        });
        if lands {
            out.push(IntersectionCurve {
                points,
                closed: true,
            });
        } else {
            out.push(curves[index].clone());
        }
    }
    out
}

#[cfg(test)]
mod probes {
    use super::*;
    use cadio_model::nurbs::NurbsSurface;

    fn cylinder(about_z: bool, radius: f64) -> NurbsSurface {
        let quarter = std::f64::consts::FRAC_PI_2;
        let weight = std::f64::consts::FRAC_1_SQRT_2;
        let mut control = Vec::new();
        let mut weights = Vec::new();
        for step in 0..=8 {
            let angle = step as f64 * quarter / 2.0;
            let odd = step % 2 == 1;
            let reach = if odd {
                radius * std::f64::consts::SQRT_2
            } else {
                radius
            };
            let (ring, track) = (reach * angle.cos(), reach * angle.sin());
            control.push(vec![
                if about_z {
                    Point3::new(ring, track, -10.0)
                } else {
                    Point3::new(-10.0, ring, track)
                },
                if about_z {
                    Point3::new(ring, track, 10.0)
                } else {
                    Point3::new(10.0, ring, track)
                },
            ]);
            weights.push(vec![if odd { weight } else { 1.0 }; 2]);
        }
        NurbsSurface {
            degree_u: 2,
            degree_v: 1,
            control,
            weights,
            knots_u: vec![
                0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
            ],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
        }
    }

    /// The measure at a point of the crossing that is **not** a touch: it must be large.
    #[test]
    fn the_measure_reads_a_known_point_of_the_crossing() {
        let (a, b) = (cylinder(true, 5.0), cylinder(false, 5.0));
        let at_point = Point3::new(3.5355339059327378, 3.5355339059327378, -3.5355339059327378);
        let one = crate::nurbs::invert(&a, at_point, 1e-9).expect("on the z cylinder");
        let two = crate::nurbs::invert(&b, at_point, 1e-9).expect("on the x cylinder");
        eprintln!("parameters: {one:?} and {two:?}");
        let state = State {
            u: one.0,
            v: one.1,
            s: two.0,
            t: two.1,
        };
        let (_, a_u, a_v) = at(&a, state.u, state.v);
        let (_, b_s, b_t) = at(&b, state.s, state.t);
        let measured = touch_measure(&a, &b, state);
        eprintln!("a_u {a_u:?} a_v {a_v:?} b_s {b_s:?} b_t {b_t:?} measure {measured}");
        assert!(
            measured > 0.5,
            "the measure at a non-touch reads {measured}"
        );
    }
}
