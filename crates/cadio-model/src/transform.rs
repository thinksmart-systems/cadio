//! Moving a body without changing it.
//!
//! A part's geometry is written in the design's coordinates; where the part sits and which way it
//! faces are facts about the design, not about the shape. A rigid move — a translation, a turn
//! about z, or both — moves every point the body is described by: vertices, surface origins and
//! apexes, curve origins and centres, control points, and the plane a sweep was made on. Identity,
//! face count and volume stay what they were, so a body moved after it was built is the same body
//! somewhere else.
//!
//! A partial arc needs more than its centre rotated: a circle's parametrisation is read off its
//! normal's basis, and that basis is chosen from the normal rather than carried, so the arc's
//! start is recomputed from where its start point lands. A whole curve is one thing, but half a
//! circle rotated the wrong way is a different shape.

use crate::curve::CurveDef;
use crate::geometry::{Axis, Point3, Vector3};
use crate::nurbs;
use crate::nurbs::NurbsSurface;
use crate::plane::Plane;
use crate::surface::SurfaceDef;
use crate::topology::{Body, Coedge, Domain, Face, Loop, Shell, Sweep};

fn moved(point: Point3, offset: Vector3) -> Point3 {
    point + offset
}

impl Plane {
    /// The same plane, moved.
    pub fn translated(self, offset: Vector3) -> Plane {
        Plane {
            origin: moved(self.origin, offset),
            ..self
        }
    }
}

impl Sweep {
    /// The same sweep, moved: the plane its profile was drawn on moves with the body, so the
    /// fact stays true of the body rather than of where it used to be.
    pub fn translated(self, offset: Vector3) -> Sweep {
        Sweep {
            plane: self.plane.translated(offset),
            ..self
        }
    }
}

impl SurfaceDef {
    /// The same surface, moved. A direction is not a place, so axes and normals stay as they
    /// are and only the point the surface passes through moves.
    pub fn translated(&self, offset: Vector3) -> SurfaceDef {
        match self {
            SurfaceDef::Plane { origin, normal } => SurfaceDef::Plane {
                origin: moved(*origin, offset),
                normal: *normal,
            },
            SurfaceDef::Extrusion {
                generator,
                direction,
            } => SurfaceDef::Extrusion {
                // A direction is not a place: the generator moves, the sweep does not.
                generator: Box::new(generator.translated(offset)),
                direction: *direction,
            },
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => SurfaceDef::Cylinder {
                origin: moved(*origin, offset),
                axis: *axis,
                radius: *radius,
            },
            SurfaceDef::Cone { apex, axis, slope } => SurfaceDef::Cone {
                apex: moved(*apex, offset),
                axis: *axis,
                slope: *slope,
            },
            SurfaceDef::Sphere { centre, radius } => SurfaceDef::Sphere {
                centre: moved(*centre, offset),
                radius: *radius,
            },
            SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            } => SurfaceDef::Torus {
                centre: moved(*centre, offset),
                axis: *axis,
                major_radius: *major_radius,
                minor_radius: *minor_radius,
            },
            SurfaceDef::Revolution {
                axis_origin,
                axis_dir,
                generator,
            } => SurfaceDef::Revolution {
                // The axis is a place and a direction, so its point moves and its direction does not.
                axis_origin: moved(*axis_origin, offset),
                axis_dir: *axis_dir,
                generator: Box::new(generator.translated(offset)),
            },
            SurfaceDef::Nurbs(surface) => SurfaceDef::Nurbs(Box::new(surface.translated(offset))),
            SurfaceDef::Offset { base, distance } => SurfaceDef::Offset {
                base: Box::new(base.translated(offset)),
                distance: *distance,
            },
        }
    }
}

impl NurbsSurface {
    /// The same surface, moved: every control point moves, and the weights and knots that
    /// shape the surface are untouched.
    pub fn translated(&self, offset: Vector3) -> NurbsSurface {
        NurbsSurface {
            control: self
                .control
                .iter()
                .map(|row| row.iter().map(|point| moved(*point, offset)).collect())
                .collect(),
            ..self.clone()
        }
    }
}

impl CurveDef {
    /// The same curve, moved.
    pub fn translated(&self, offset: Vector3) -> CurveDef {
        match self {
            CurveDef::Nurbs(curve) => CurveDef::Nurbs(nurbs::NurbsCurve {
                control: curve
                    .control
                    .iter()
                    .map(|point| moved(*point, offset))
                    .collect(),
                ..curve.clone()
            }),
            CurveDef::Line {
                origin,
                direction,
                length,
            } => CurveDef::Line {
                origin: moved(*origin, offset),
                direction: *direction,
                length: *length,
            },
            CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => CurveDef::Circle {
                centre: moved(*centre, offset),
                normal: *normal,
                radius: *radius,
                start: *start,
                span: *span,
            },
            CurveDef::CylinderSeam {
                first_origin,
                first_axis,
                second_origin,
                second_axis,
                radius,
                branch,
                start,
                span,
            } => CurveDef::CylinderSeam {
                first_origin: moved(*first_origin, offset),
                first_axis: *first_axis,
                second_origin: moved(*second_origin, offset),
                second_axis: *second_axis,
                radius: *radius,
                branch: *branch,
                start: *start,
                span: *span,
            },
            CurveDef::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => CurveDef::Ellipse {
                centre: moved(*centre, offset),
                normal: *normal,
                x_axis: *x_axis,
                major: *major,
                minor: *minor,
                start: *start,
                span: *span,
            },
        }
    }
}

impl Body {
    /// The same body, moved by `offset`.
    ///
    /// Identity is touched nowhere: what moves is where the geometry sits, so a face the check
    /// named before it was placed is the same face after.
    pub fn translated(&self, offset: [f64; 3]) -> Body {
        let offset = Vector3::new(offset[0], offset[1], offset[2]);
        Body {
            kind: self.kind,
            vertices: self
                .vertices
                .iter()
                .map(|vertex| crate::topology::Vertex {
                    point: moved(vertex.point, offset),
                    ..vertex.clone()
                })
                .collect(),
            surfaces: self
                .surfaces
                .iter()
                .map(|surface| surface.translated(offset))
                .collect(),
            curves: self
                .curves
                .iter()
                .map(|curve| curve.translated(offset))
                .collect(),
            sweep: self.sweep.map(|sweep| sweep.translated(offset)),
            id: self.id,
            tolerance: self.tolerance,
            shells: self.shells.clone(),
            edges: self.edges.clone(),
        }
    }
}

/// A rigid turn about one world axis through the origin, as a matrix so a rotation is applied to
/// many points without a trigonometry call each.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turn {
    matrix: [[f64; 3]; 3],
}

impl Turn {
    pub(crate) fn about(axis: Axis, degrees: f64) -> Turn {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let matrix = match axis {
            Axis::X => [[1.0, 0.0, 0.0], [0.0, cos, -sin], [0.0, sin, cos]],
            Axis::Y => [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]],
            Axis::Z => [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]],
        };
        Turn { matrix }
    }

    fn apply(self, x: f64, y: f64, z: f64) -> (f64, f64, f64) {
        let m = self.matrix;
        (
            m[0][0] * x + m[0][1] * y + m[0][2] * z,
            m[1][0] * x + m[1][1] * y + m[1][2] * z,
            m[2][0] * x + m[2][1] * y + m[2][2] * z,
        )
    }

    pub(crate) fn point(self, point: Point3) -> Point3 {
        let (x, y, z) = self.apply(point.x, point.y, point.z);
        Point3::new(x, y, z)
    }

    pub(crate) fn vector(self, vector: Vector3) -> Vector3 {
        let (x, y, z) = self.apply(vector.x, vector.y, vector.z);
        Vector3::new(x, y, z)
    }
}

/// The angle about z at which a point sits relative to a curve's own basis, so a partial arc can
/// be moved without moving its start along the arc.
fn start_after(turn: Turn, centre: Point3, normal: Vector3, point: Point3) -> f64 {
    let centre = turn.point(centre);
    let normal = turn.vector(normal);
    let landed = turn.point(point);
    let (u, v) = CurveDef::basis(normal);
    let offset = landed - centre;
    offset.dot(v).atan2(offset.dot(u))
}

impl Plane {
    /// The same plane, turned about z.
    pub fn rotated(self, degrees: f64) -> Plane {
        self.rotated_about(Axis::Z, degrees)
    }

    /// The same plane, turned about `axis`.
    pub fn rotated_about(self, axis: Axis, degrees: f64) -> Plane {
        let turn = Turn::about(axis, degrees);
        Plane {
            origin: turn.point(self.origin),
            normal: turn.vector(self.normal),
            x_axis: turn.vector(self.x_axis),
        }
    }
}

impl Sweep {
    /// The same sweep, turned about z: the plane its profile was drawn on turns with the body.
    pub fn rotated(self, degrees: f64) -> Sweep {
        self.rotated_about(Axis::Z, degrees)
    }

    /// The same sweep, turned about `axis`.
    pub fn rotated_about(self, axis: Axis, degrees: f64) -> Sweep {
        Sweep {
            plane: self.plane.rotated_about(axis, degrees),
            ..self
        }
    }
}

impl SurfaceDef {
    /// The same surface, turned about z.
    pub fn rotated(&self, degrees: f64) -> SurfaceDef {
        self.rotated_about(Axis::Z, degrees)
    }

    /// The same surface, turned about `axis`.
    pub fn rotated_about(&self, axis: Axis, degrees: f64) -> SurfaceDef {
        let turn = Turn::about(axis, degrees);
        match self {
            SurfaceDef::Plane { origin, normal } => SurfaceDef::Plane {
                origin: turn.point(*origin),
                normal: turn.vector(*normal),
            },
            SurfaceDef::Extrusion {
                generator,
                direction,
            } => SurfaceDef::Extrusion {
                generator: Box::new(generator.rotated_about(axis, degrees)),
                direction: turn.vector(*direction),
            },
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => SurfaceDef::Cylinder {
                origin: turn.point(*origin),
                axis: turn.vector(*axis),
                radius: *radius,
            },
            SurfaceDef::Cone { apex, axis, slope } => SurfaceDef::Cone {
                apex: turn.point(*apex),
                axis: turn.vector(*axis),
                slope: *slope,
            },
            SurfaceDef::Sphere { centre, radius } => SurfaceDef::Sphere {
                centre: turn.point(*centre),
                radius: *radius,
            },
            SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            } => SurfaceDef::Torus {
                centre: turn.point(*centre),
                axis: turn.vector(*axis),
                major_radius: *major_radius,
                minor_radius: *minor_radius,
            },
            SurfaceDef::Revolution {
                axis_origin,
                axis_dir,
                generator,
            } => SurfaceDef::Revolution {
                axis_origin: turn.point(*axis_origin),
                axis_dir: turn.vector(*axis_dir),
                generator: Box::new(generator.rotated_about(axis, degrees)),
            },
            SurfaceDef::Nurbs(surface) => {
                SurfaceDef::Nurbs(Box::new(surface.rotated_about(axis, degrees)))
            }
            SurfaceDef::Offset { base, distance } => SurfaceDef::Offset {
                base: Box::new(base.rotated_about(axis, degrees)),
                distance: *distance,
            },
        }
    }
}

impl NurbsSurface {
    /// The same free-form patch, turned about z.
    pub fn rotated(&self, degrees: f64) -> NurbsSurface {
        self.rotated_about(Axis::Z, degrees)
    }

    /// The same free-form patch, turned about `axis`: every control point turns, and the weights
    /// and knots that shape the patch are untouched.
    pub fn rotated_about(&self, axis: Axis, degrees: f64) -> NurbsSurface {
        let turn = Turn::about(axis, degrees);
        NurbsSurface {
            control: self
                .control
                .iter()
                .map(|row| row.iter().map(|point| turn.point(*point)).collect())
                .collect(),
            ..self.clone()
        }
    }
}

impl CurveDef {
    /// The same curve, turned about z.
    pub fn rotated(&self, degrees: f64) -> CurveDef {
        self.rotated_about(Axis::Z, degrees)
    }

    /// The same curve, turned about `axis`.
    pub fn rotated_about(&self, axis: Axis, degrees: f64) -> CurveDef {
        let turn = Turn::about(axis, degrees);
        match self {
            CurveDef::Nurbs(curve) => CurveDef::Nurbs(nurbs::NurbsCurve {
                control: curve
                    .control
                    .iter()
                    .map(|point| turn.point(*point))
                    .collect(),
                ..curve.clone()
            }),
            CurveDef::Line {
                origin,
                direction,
                length,
            } => CurveDef::Line {
                origin: turn.point(*origin),
                direction: turn.vector(*direction),
                length: *length,
            },
            CurveDef::Circle {
                centre,
                normal,
                radius,
                span,
                ..
            } => CurveDef::Circle {
                centre: turn.point(*centre),
                normal: turn.vector(*normal),
                radius: *radius,
                start: start_after(turn, *centre, *normal, self.point_at(0.0)),
                span: *span,
            },
            CurveDef::CylinderSeam {
                first_origin,
                first_axis,
                second_origin,
                second_axis,
                radius,
                branch,
                start: _,
                span,
            } => CurveDef::CylinderSeam {
                first_origin: turn.point(*first_origin),
                first_axis: turn.vector(*first_axis),
                second_origin: turn.point(*second_origin),
                second_axis: turn.vector(*second_axis),
                radius: *radius,
                branch: *branch,
                start: start_after(turn, *first_origin, *first_axis, self.point_at(0.0)),
                span: *span,
            },
            CurveDef::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => CurveDef::Ellipse {
                centre: turn.point(*centre),
                normal: turn.vector(*normal),
                x_axis: turn.vector(*x_axis),
                major: *major,
                minor: *minor,
                // The ellipse carries its major axis through the turn, so its parameter stays put.
                start: *start,
                span: *span,
            },
        }
    }
}

impl Body {
    /// The same body, turned about the z axis through the origin.
    pub fn rotated(&self, degrees: f64) -> Body {
        self.rotated_about(Axis::Z, degrees)
    }

    /// The same body, turned about `axis` through the origin.
    ///
    /// Identity is touched nowhere: what moves is where the geometry sits and which way it faces,
    /// so a face the check named before it was turned is the same face after.
    pub fn rotated_about(&self, axis: Axis, degrees: f64) -> Body {
        let turn = Turn::about(axis, degrees);
        Body {
            kind: self.kind,
            vertices: self
                .vertices
                .iter()
                .map(|vertex| crate::topology::Vertex {
                    point: turn.point(vertex.point),
                    ..vertex.clone()
                })
                .collect(),
            surfaces: self
                .surfaces
                .iter()
                .map(|surface| surface.rotated_about(axis, degrees))
                .collect(),
            curves: self
                .curves
                .iter()
                .map(|curve| curve.rotated_about(axis, degrees))
                .collect(),
            shells: self
                .shells
                .iter()
                .map(|shell| Shell {
                    boundary: shell.boundary,
                    faces: shell
                        .faces
                        .iter()
                        .map(|face| {
                            // A NURBS patch's parameterisation travels rigidly with its control net,
                            // whereas analytic surfaces derive `(u, v)` from `CurveDef::basis`.
                            let keep_pcurve =
                                matches!(self.surface(face.surface), Some(SurfaceDef::Nurbs(_)));
                            Face {
                                id: face.id,
                                surface: face.surface,
                                sense: face.sense,
                                domain: rotate_domain(
                                    turn,
                                    self.surface(face.surface),
                                    face.domain,
                                ),
                                loops: face
                                    .loops
                                    .iter()
                                    .map(|loop_| Loop {
                                        coedges: loop_
                                            .coedges
                                            .iter()
                                            .map(|coedge| Coedge {
                                                edge: coedge.edge,
                                                sense: coedge.sense,
                                                pcurve: if keep_pcurve {
                                                    coedge.pcurve.clone()
                                                } else {
                                                    None
                                                },
                                            })
                                            .collect(),
                                        split: loop_.split,
                                        internal: loop_.internal,
                                    })
                                    .collect(),
                                tolerance: face.tolerance,
                            }
                        })
                        .collect(),
                })
                .collect(),
            sweep: self.sweep.map(|sweep| sweep.rotated_about(axis, degrees)),
            ..self.clone()
        }
    }
}

/// A planar reflection across `plane`, represented by a point on the plane and its unit normal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mirror {
    origin: Point3,
    normal: Vector3,
}

impl Mirror {
    pub(crate) fn across(plane: Plane) -> Self {
        let normal = plane
            .normal
            .normalized()
            .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        Self {
            origin: plane.origin,
            normal,
        }
    }

    pub(crate) fn point(self, point: Point3) -> Point3 {
        point + self.normal * (-2.0 * (point - self.origin).dot(self.normal))
    }

    pub(crate) fn vector(self, vector: Vector3) -> Vector3 {
        vector - self.normal * (2.0 * vector.dot(self.normal))
    }
}

/// The angle at which a reflected point sits relative to the reflected curve's own basis.
fn start_after_mirror(mirror: Mirror, centre: Point3, normal: Vector3, point: Point3) -> f64 {
    let centre = mirror.point(centre);
    let normal = mirror.vector(normal);
    let landed = mirror.point(point);
    CurveDef::angle_of(centre, normal, landed)
}

/// Reflect a face's parameter domain onto the reflected surface's basis, or drop it where a
/// single lat/lon box no longer covers a tilted patch.
fn mirror_domain(
    mirror: Mirror,
    surface: Option<&SurfaceDef>,
    domain: Option<Domain>,
) -> Option<Domain> {
    transform_domain(
        |p| mirror.point(p),
        |v| mirror.vector(v),
        true,
        surface,
        domain,
    )
}

/// Rotate a face's parameter domain onto the rotated surface's basis, or drop it where a
/// single lat/lon box no longer covers a tilted patch.
fn rotate_domain(
    turn: Turn,
    surface: Option<&SurfaceDef>,
    domain: Option<Domain>,
) -> Option<Domain> {
    transform_domain(
        |p| turn.point(p),
        |v| turn.vector(v),
        false,
        surface,
        domain,
    )
}

fn transform_domain(
    map_point: impl Fn(Point3) -> Point3 + Copy,
    map_vector: impl Fn(Vector3) -> Vector3 + Copy,
    reverses_u: bool,
    surface: Option<&SurfaceDef>,
    domain: Option<Domain>,
) -> Option<Domain> {
    let domain = domain?;
    let surface = surface?;
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let old_normal = normal.normalized()?;
            let (old_u, old_v) = CurveDef::basis(old_normal);
            let new_normal = map_vector(old_normal).normalized()?;
            let (new_u, new_v) = CurveDef::basis(new_normal);
            let new_origin = map_point(*origin);
            let mut u0 = f64::INFINITY;
            let mut u1 = f64::NEG_INFINITY;
            let mut v0 = f64::INFINITY;
            let mut v1 = f64::NEG_INFINITY;
            for u in [domain.u0, domain.u1] {
                for v in [domain.v0, domain.v1] {
                    let p = *origin + old_u * u + old_v * v;
                    let offset = map_point(p) - new_origin;
                    let nu = offset.dot(new_u);
                    let nv = offset.dot(new_v);
                    u0 = u0.min(nu);
                    u1 = u1.max(nu);
                    v0 = v0.min(nv);
                    v1 = v1.max(nv);
                }
            }
            Some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Cylinder { axis, .. }
        | SurfaceDef::Cone { axis, .. }
        | SurfaceDef::Torus { axis, .. } => {
            let old_axis = axis.normalized()?;
            let (old_u, old_v) = CurveDef::basis(old_axis);
            let new_axis = map_vector(old_axis).normalized()?;
            let (new_u, new_v) = CurveDef::basis(new_axis);
            let span = domain.u1 - domain.u0;
            let (sin0, cos0) = domain.u0.sin_cos();
            let radial0 = old_u * cos0 + old_v * sin0;
            let mapped0 = map_vector(radial0);
            let alpha0 = mapped0.dot(new_v).atan2(mapped0.dot(new_u));
            let (u0, u1) = match (reverses_u, span >= 0.0) {
                (true, true) => (alpha0 - span, alpha0),
                (true, false) => (alpha0, alpha0 - span),
                (false, true) => (alpha0, alpha0 + span),
                (false, false) => (alpha0 + span, alpha0),
            };
            Some(Domain::new(u0, u1, domain.v0, domain.v1))
        }
        SurfaceDef::Revolution { .. } if reverses_u => {
            Some(Domain::new(-domain.u1, -domain.u0, domain.v0, domain.v1))
        }
        SurfaceDef::Revolution { .. } | SurfaceDef::Extrusion { .. } | SurfaceDef::Nurbs(_) => {
            Some(domain)
        }
        SurfaceDef::Offset { base, .. } => transform_domain(
            map_point,
            map_vector,
            reverses_u,
            Some(base.as_ref()),
            Some(domain),
        ),
        SurfaceDef::Sphere { .. } => None,
    }
}

impl Plane {
    /// The same plane, reflected across `plane`.
    pub fn mirrored(self, plane: Plane) -> Plane {
        let mirror = Mirror::across(plane);
        Plane {
            origin: mirror.point(self.origin),
            normal: mirror.vector(self.normal),
            x_axis: mirror.vector(self.x_axis),
        }
    }
}

impl Sweep {
    /// The same sweep, reflected across `plane`.
    pub fn mirrored(self, plane: Plane) -> Sweep {
        Sweep {
            plane: self.plane.mirrored(plane),
            ..self
        }
    }
}

impl SurfaceDef {
    /// The same surface, reflected across `plane`.
    pub fn mirrored(&self, plane: Plane) -> SurfaceDef {
        let mirror = Mirror::across(plane);
        match self {
            SurfaceDef::Plane { origin, normal } => SurfaceDef::Plane {
                origin: mirror.point(*origin),
                normal: mirror.vector(*normal),
            },
            SurfaceDef::Extrusion {
                generator,
                direction,
            } => SurfaceDef::Extrusion {
                generator: Box::new(generator.mirrored(plane)),
                direction: mirror.vector(*direction),
            },
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => SurfaceDef::Cylinder {
                origin: mirror.point(*origin),
                axis: mirror.vector(*axis),
                radius: *radius,
            },
            SurfaceDef::Cone { apex, axis, slope } => SurfaceDef::Cone {
                apex: mirror.point(*apex),
                axis: mirror.vector(*axis),
                slope: *slope,
            },
            SurfaceDef::Sphere { centre, radius } => SurfaceDef::Sphere {
                centre: mirror.point(*centre),
                radius: *radius,
            },
            SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            } => SurfaceDef::Torus {
                centre: mirror.point(*centre),
                axis: mirror.vector(*axis),
                major_radius: *major_radius,
                minor_radius: *minor_radius,
            },
            SurfaceDef::Revolution {
                axis_origin,
                axis_dir,
                generator,
            } => SurfaceDef::Revolution {
                axis_origin: mirror.point(*axis_origin),
                axis_dir: mirror.vector(*axis_dir),
                generator: Box::new(generator.mirrored(plane)),
            },
            SurfaceDef::Nurbs(surface) => SurfaceDef::Nurbs(Box::new(surface.mirrored(plane))),
            SurfaceDef::Offset { base, distance } => SurfaceDef::Offset {
                base: Box::new(base.mirrored(plane)),
                distance: if normal_flips_under_mirror(base) {
                    -*distance
                } else {
                    *distance
                },
            },
        }
    }
}

fn normal_flips_under_mirror(surface: &SurfaceDef) -> bool {
    match surface {
        SurfaceDef::Extrusion { .. } | SurfaceDef::Nurbs(_) => true,
        SurfaceDef::Offset { base, .. } => normal_flips_under_mirror(base),
        _ => false,
    }
}

impl NurbsSurface {
    /// The same free-form patch, reflected across `plane`: every control point reflects, while
    /// weights and knots are untouched.
    pub fn mirrored(&self, plane: Plane) -> NurbsSurface {
        let mirror = Mirror::across(plane);
        NurbsSurface {
            control: self
                .control
                .iter()
                .map(|row| row.iter().map(|point| mirror.point(*point)).collect())
                .collect(),
            ..self.clone()
        }
    }
}

impl CurveDef {
    /// The same curve, reflected across `plane`.
    pub fn mirrored(&self, plane: Plane) -> CurveDef {
        let mirror = Mirror::across(plane);
        match self {
            CurveDef::Nurbs(curve) => CurveDef::Nurbs(nurbs::NurbsCurve {
                control: curve
                    .control
                    .iter()
                    .map(|point| mirror.point(*point))
                    .collect(),
                ..curve.clone()
            }),
            CurveDef::Line {
                origin,
                direction,
                length,
            } => CurveDef::Line {
                origin: mirror.point(*origin),
                direction: mirror.vector(*direction),
                length: *length,
            },
            CurveDef::Circle {
                centre,
                normal,
                radius,
                span,
                ..
            } => CurveDef::Circle {
                centre: mirror.point(*centre),
                normal: mirror.vector(*normal),
                radius: *radius,
                start: start_after_mirror(mirror, *centre, *normal, self.point_at(0.0)),
                span: -*span,
            },
            CurveDef::CylinderSeam {
                first_origin,
                first_axis,
                second_origin,
                second_axis,
                radius,
                branch,
                start: _,
                span,
            } => CurveDef::CylinderSeam {
                first_origin: mirror.point(*first_origin),
                first_axis: mirror.vector(*first_axis),
                second_origin: mirror.point(*second_origin),
                second_axis: mirror.vector(*second_axis),
                radius: *radius,
                branch: *branch,
                start: start_after_mirror(mirror, *first_origin, *first_axis, self.point_at(0.0)),
                span: -*span,
            },
            CurveDef::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => CurveDef::Ellipse {
                centre: mirror.point(*centre),
                normal: mirror.vector(*normal),
                x_axis: mirror.vector(*x_axis),
                major: *major,
                minor: *minor,
                // Reflection negates `normal x x_axis` relative to `mirror(y_axis)`, so negating
                // both `start` and `span` lands every parameter `t` at `mirror.point(self.point_at(t))`.
                start: -*start,
                span: -*span,
            },
        }
    }
}

impl Body {
    /// The same body, reflected across `plane`.
    ///
    /// Reflection reverses 3D handedness, so every face loop reverses its coedge order and flips
    /// each coedge sense while keeping `Face::sense` intact and clearing `pcurve` so callers can
    /// recompute 2D rims on the reflected surfaces.
    pub fn mirrored(&self, plane: Plane) -> Body {
        let mirror = Mirror::across(plane);
        Body {
            kind: self.kind,
            vertices: self
                .vertices
                .iter()
                .map(|vertex| crate::topology::Vertex {
                    point: mirror.point(vertex.point),
                    ..vertex.clone()
                })
                .collect(),
            shells: self
                .shells
                .iter()
                .map(|shell| Shell {
                    boundary: shell.boundary,
                    faces: shell
                        .faces
                        .iter()
                        .map(|face| Face {
                            id: face.id,
                            surface: face.surface,
                            sense: face.sense,
                            domain: mirror_domain(mirror, self.surface(face.surface), face.domain),
                            loops: face
                                .loops
                                .iter()
                                .map(|loop_| {
                                    let len = loop_.coedges.len();
                                    Loop {
                                        coedges: loop_
                                            .coedges
                                            .iter()
                                            .rev()
                                            .map(|coedge| Coedge {
                                                edge: coedge.edge,
                                                sense: coedge.sense.flipped(),
                                                pcurve: None,
                                            })
                                            .collect(),
                                        split: loop_.split.and_then(|split| {
                                            (split > 0 && split < len).then_some(len - split)
                                        }),
                                        internal: loop_.internal,
                                    }
                                })
                                .collect(),
                            tolerance: face.tolerance,
                        })
                        .collect(),
                })
                .collect(),
            surfaces: self
                .surfaces
                .iter()
                .map(|surface| surface.mirrored(plane))
                .collect(),
            curves: self
                .curves
                .iter()
                .map(|curve| curve.mirrored(plane))
                .collect(),
            sweep: self.sweep.map(|sweep| sweep.mirrored(plane)),
            ..self.clone()
        }
    }
}
