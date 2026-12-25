//! Constrained 3D Sketch neutral engineering model contracts.
//!
//! A [`Sketch3D`] holds a deterministic set of 3D control/endpoint vertices (`BTreeMap`),
//! spatial curve entities (`Line3D`, `Arc3D`, `Spline3D`), geometric constraints, and
//! last-solved diagnostic metadata. Geometric solving lives in `cadio-kernel::constraint::sketch3`;
//! lowering connected chains to `CurveDef` spines lives in `cadio-kernel::sketch3d_wire`.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::geometry::{Point3, Vector3};
use crate::plane::Plane;

/// Deterministic handle to a 3D point inside a [`Sketch3D`].
pub type Sketch3DPointId = usize;

/// Deterministic handle to a 3D curve entity inside a [`Sketch3D`].
pub type Sketch3DEntityId = usize;

/// Reference direction for [`Sketch3DConstraint::AlongAxis`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Axis3D {
    /// World `+X` axis `[1, 0, 0]`.
    X,
    /// World `+Y` axis `[0, 1, 0]`.
    Y,
    /// World `+Z` axis `[0, 0, 1]`.
    Z,
    /// Arbitrary non-zero 3D direction vector.
    Direction { dir: [f64; 3] },
}

impl Axis3D {
    /// Construct an arbitrary direction axis.
    pub const fn direction(dir: [f64; 3]) -> Self {
        Self::Direction { dir }
    }

    /// Return the normalized unit direction vector, refusing zero or non-finite directions.
    pub fn unit_vector(self) -> Result<Vector3, Sketch3DError> {
        let raw = match self {
            Axis3D::X => Vector3::new(1.0, 0.0, 0.0),
            Axis3D::Y => Vector3::new(0.0, 1.0, 0.0),
            Axis3D::Z => Vector3::new(0.0, 0.0, 1.0),
            Axis3D::Direction { dir } => {
                if dir.iter().any(|c| !c.is_finite()) {
                    return Err(Sketch3DError::NonFinite {
                        what: "axis direction",
                    });
                }
                Vector3::new(dir[0], dir[1], dir[2])
            }
        };
        raw.normalized().ok_or(Sketch3DError::ZeroAxisDirection)
    }
}

/// One spatial curve entity inside a [`Sketch3D`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sketch3DEntity {
    /// Straight 3D line segment from `start` to `end`.
    Line3D {
        start: Sketch3DPointId,
        end: Sketch3DPointId,
    },
    /// Three-point circular 3D arc passing from `start` through `mid` to `end`.
    Arc3D {
        start: Sketch3DPointId,
        mid: Sketch3DPointId,
        end: Sketch3DPointId,
    },
    /// 3D B-spline space curve defined by ordered control point IDs and polynomial degree.
    Spline3D {
        control_points: Vec<Sketch3DPointId>,
        degree: usize,
        #[serde(default)]
        closed: bool,
    },
}

impl Sketch3DEntity {
    /// Ordered endpoint point IDs `(start, end)` for open curves (`(first, first)` when closed).
    pub fn endpoints(&self) -> Option<(Sketch3DPointId, Sketch3DPointId)> {
        match self {
            Sketch3DEntity::Line3D { start, end } => Some((*start, *end)),
            Sketch3DEntity::Arc3D { start, end, .. } => Some((*start, *end)),
            Sketch3DEntity::Spline3D {
                control_points,
                closed,
                ..
            } => {
                let first = *control_points.first()?;
                let last = if *closed {
                    first
                } else {
                    *control_points.last()?
                };
                Some((first, last))
            }
        }
    }

    /// All point IDs referenced by this entity in deterministic order.
    pub fn referenced_points(&self) -> Vec<Sketch3DPointId> {
        match self {
            Sketch3DEntity::Line3D { start, end } => vec![*start, *end],
            Sketch3DEntity::Arc3D { start, mid, end } => vec![*start, *mid, *end],
            Sketch3DEntity::Spline3D { control_points, .. } => control_points.clone(),
        }
    }

    /// Canonical snake_case entity kind name.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Sketch3DEntity::Line3D { .. } => "line3d",
            Sketch3DEntity::Arc3D { .. } => "arc3d",
            Sketch3DEntity::Spline3D { .. } => "spline3d",
        }
    }
}

/// One of the ten geometric constraints supported on a [`Sketch3D`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sketch3DConstraint {
    /// Pin a 3D point to an exact world coordinate (`3` rows).
    Fixed {
        point: Sketch3DPointId,
        target: Point3,
    },
    /// Make two 3D points coincide (`3` rows).
    Coincident {
        a: Sketch3DPointId,
        b: Sketch3DPointId,
    },
    /// Constrain a line entity's direction along a 3D axis (`2` rows).
    AlongAxis {
        line: Sketch3DEntityId,
        axis: Axis3D,
    },
    /// Enforce Euclidean distance between two 3D points (`1` row, `value > 0`).
    Distance {
        a: Sketch3DPointId,
        b: Sketch3DPointId,
        value: f64,
    },
    /// Enforce collinearity of two entity directions (`2` independent rows).
    Parallel {
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
    },
    /// Enforce orthogonality of two entity directions (`1` row).
    Perpendicular {
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
    },
    /// Enforce smooth tangency between two entities at their shared/coincident join point (`2` rows).
    Tangent {
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
        at: Sketch3DPointId,
    },
    /// Enforce equal curve length between two entities (`1` row).
    EqualLength {
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
    },
    /// Constrain a 3D point to lie on a 3D plane (`1` row).
    OnPlane {
        point: Sketch3DPointId,
        plane: Plane,
    },
    /// Enforce the unsigned angle in degrees `(0, 180)` between two entity directions (`1` row).
    Angle {
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
        degrees: f64,
    },
}

/// Solver classification status stored on a [`Sketch3D`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sketch3DSolveStatus {
    #[default]
    Unsolved,
    WellConstrained,
    UnderConstrained,
    OverConstrained,
    Inconsistent,
}

/// Persisted diagnostic summary of the last `SketchSystem3` solve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DSolveSummary {
    pub status: Sketch3DSolveStatus,
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub iterations: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redundant_constraints: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicting_constraints: Vec<usize>,
}

/// Exact geometric decomposition of a non-collinear 3-point 3D circular arc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arc3DGeometry {
    pub centre: Point3,
    pub normal: Vector3,
    pub radius: f64,
    pub sweep_radians: f64,
    pub length: f64,
    pub start_tangent: Vector3,
    pub end_tangent: Vector3,
}

/// Compute exact 3D circumcenter, unit normal, radius, sweep angle, arc length, and endpoint
/// unit tangents for a circular arc from `start` through `mid` to `end`.
///
/// Refuses collinear or coincident points with [`Sketch3DError::CollinearArc`].
pub fn compute_arc3d_geometry(
    start: Point3,
    mid: Point3,
    end: Point3,
) -> Result<Arc3DGeometry, Sketch3DError> {
    for p in [start, mid, end] {
        if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
            return Err(Sketch3DError::NonFinite { what: "arc point" });
        }
    }
    let a = mid - start;
    let b = end - start;
    let cross = a.cross(b);
    let cross_sq = cross.dot(cross);
    let span = a.length().max(b.length()).max((end - mid).length());
    if !cross_sq.is_finite() || span <= 1e-12 || cross_sq <= 1e-20 * span.powi(4) {
        return Err(Sketch3DError::CollinearArc);
    }
    let normal = cross.normalized().ok_or(Sketch3DError::CollinearArc)?;
    let a_sq = a.dot(a);
    let b_sq = b.dot(b);
    // 3D circumcenter offset from `start`:
    //   c - start = ((|b|^2 (a x b) x a) + (|a|^2 b x (a x b))) / (2 |a x b|^2)
    let offset = (cross.cross(a) * b_sq + b.cross(cross) * a_sq) * (0.5 / cross_sq);
    let centre = Point3::new(start.x + offset.x, start.y + offset.y, start.z + offset.z);
    let radius = centre.distance(start);
    if !radius.is_finite() || radius <= 1e-12 {
        return Err(Sketch3DError::CollinearArc);
    }
    let r_start = (start - centre)
        .normalized()
        .ok_or(Sketch3DError::CollinearArc)?;
    let r_mid = (mid - centre)
        .normalized()
        .ok_or(Sketch3DError::CollinearArc)?;
    let r_end = (end - centre)
        .normalized()
        .ok_or(Sketch3DError::CollinearArc)?;

    // Measure positive CCW angles around `normal` from `r_start`.
    let u = r_start;
    let v = normal.cross(u);
    let angle_of = |r: Vector3| -> f64 {
        let mut theta = r.dot(v).atan2(r.dot(u));
        if theta < 0.0 {
            theta += std::f64::consts::TAU;
        }
        theta
    };
    let ang_mid = angle_of(r_mid);
    let mut ang_end = angle_of(r_end);
    if ang_end <= 1e-12 {
        ang_end = std::f64::consts::TAU;
    }
    // `normal = normalize((mid - start) x (end - start))` ensures `mid` lies on the positive
    // sweep from `start` toward `end` (`0 < ang_mid < ang_end < 2*pi`). Verify defensively.
    let (normal, sweep_radians) = if ang_mid > 0.0 && ang_mid < ang_end {
        (normal, ang_end)
    } else {
        (normal * -1.0, std::f64::consts::TAU - ang_end)
    };
    let start_tangent = normal
        .cross(r_start)
        .normalized()
        .ok_or(Sketch3DError::CollinearArc)?;
    let end_tangent = normal
        .cross(r_end)
        .normalized()
        .ok_or(Sketch3DError::CollinearArc)?;
    Ok(Arc3DGeometry {
        centre,
        normal,
        radius,
        sweep_radians,
        length: radius * sweep_radians,
        start_tangent,
        end_tangent,
    })
}

/// Why a [`Sketch3D`] entity or constraint is invalid.
#[derive(Clone, Debug, PartialEq)]
pub enum Sketch3DError {
    NonFinite {
        what: &'static str,
    },
    UnknownPoint {
        id: Sketch3DPointId,
    },
    UnknownEntity {
        id: Sketch3DEntityId,
    },
    DegenerateLine {
        start: Sketch3DPointId,
        end: Sketch3DPointId,
    },
    CollinearArc,
    InvalidSpline {
        reason: String,
    },
    InvalidDistance {
        value: f64,
    },
    InvalidAngle {
        degrees: f64,
    },
    ZeroAxisDirection,
    InvalidPlane,
    InvalidConstraintTarget {
        constraint: &'static str,
        reason: String,
    },
}

impl fmt::Display for Sketch3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Sketch3DError::NonFinite { what } => write!(f, "3D sketch {what} must be finite"),
            Sketch3DError::UnknownPoint { id } => write!(f, "unknown 3D sketch point id `{id}`"),
            Sketch3DError::UnknownEntity { id } => write!(f, "unknown 3D sketch entity id `{id}`"),
            Sketch3DError::DegenerateLine { start, end } => {
                write!(
                    f,
                    "3D sketch line has identical start and end point `{start}` == `{end}`"
                )
            }
            Sketch3DError::CollinearArc => {
                write!(f, "3D sketch arc points are collinear or coincident")
            }
            Sketch3DError::InvalidSpline { reason } => write!(f, "invalid 3D spline: {reason}"),
            Sketch3DError::InvalidDistance { value } => {
                write!(
                    f,
                    "3D sketch distance must be finite and positive, got {value}"
                )
            }
            Sketch3DError::InvalidAngle { degrees } => {
                write!(
                    f,
                    "3D sketch angle must be strictly inside (0, 180) degrees, got {degrees}"
                )
            }
            Sketch3DError::ZeroAxisDirection => {
                write!(f, "3D sketch axis direction must be non-zero")
            }
            Sketch3DError::InvalidPlane => {
                write!(
                    f,
                    "3D sketch OnPlane constraint requires a valid finite plane normal"
                )
            }
            Sketch3DError::InvalidConstraintTarget { constraint, reason } => {
                write!(f, "invalid 3D sketch `{constraint}` constraint: {reason}")
            }
        }
    }
}

impl std::error::Error for Sketch3DError {}

/// A constrained 3D sketch holding vertices, spatial curves, geometric constraints, and solve state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sketch3D {
    pub points: BTreeMap<Sketch3DPointId, Point3>,
    pub entities: BTreeMap<Sketch3DEntityId, Sketch3DEntity>,
    #[serde(default)]
    pub constraints: Vec<Sketch3DConstraint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_solve: Option<Sketch3DSolveSummary>,
}

impl Sketch3D {
    /// Construct an empty 3D sketch.
    pub fn new() -> Self {
        Self::default()
    }

    fn next_point_id(&self) -> Sketch3DPointId {
        self.points.keys().next_back().map_or(0, |k| k + 1)
    }

    fn next_entity_id(&self) -> Sketch3DEntityId {
        self.entities.keys().next_back().map_or(0, |k| k + 1)
    }

    /// Allocate a new 3D point deterministically and return its ID.
    pub fn add_point(&mut self, point: Point3) -> Result<Sketch3DPointId, Sketch3DError> {
        check_point_finite(point, "point")?;
        let id = self.next_point_id();
        self.points.insert(id, point);
        self.last_solve = None;
        Ok(id)
    }

    /// Insert or overwrite a point at an explicit ID.
    pub fn insert_point(
        &mut self,
        id: Sketch3DPointId,
        point: Point3,
    ) -> Result<(), Sketch3DError> {
        check_point_finite(point, "point")?;
        self.points.insert(id, point);
        self.last_solve = None;
        Ok(())
    }

    /// Look up a point by ID.
    pub fn point(&self, id: Sketch3DPointId) -> Result<Point3, Sketch3DError> {
        self.points
            .get(&id)
            .copied()
            .ok_or(Sketch3DError::UnknownPoint { id })
    }

    /// Add a 3D straight line segment between existing point IDs.
    pub fn add_line(
        &mut self,
        start: Sketch3DPointId,
        end: Sketch3DPointId,
    ) -> Result<Sketch3DEntityId, Sketch3DError> {
        self.point(start)?;
        self.point(end)?;
        if start == end {
            return Err(Sketch3DError::DegenerateLine { start, end });
        }
        let id = self.next_entity_id();
        self.entities
            .insert(id, Sketch3DEntity::Line3D { start, end });
        self.last_solve = None;
        Ok(id)
    }

    /// Add a 3-point 3D circular arc passing from `start` through `mid` to `end`.
    pub fn add_arc(
        &mut self,
        start: Sketch3DPointId,
        mid: Sketch3DPointId,
        end: Sketch3DPointId,
    ) -> Result<Sketch3DEntityId, Sketch3DError> {
        let p0 = self.point(start)?;
        let pm = self.point(mid)?;
        let p1 = self.point(end)?;
        if start == mid || mid == end || start == end {
            return Err(Sketch3DError::CollinearArc);
        }
        compute_arc3d_geometry(p0, pm, p1)?;
        let id = self.next_entity_id();
        self.entities
            .insert(id, Sketch3DEntity::Arc3D { start, mid, end });
        self.last_solve = None;
        Ok(id)
    }

    /// Add a 3D B-spline curve through the specified control point IDs.
    pub fn add_spline(
        &mut self,
        control_points: Vec<Sketch3DPointId>,
        degree: usize,
        closed: bool,
    ) -> Result<Sketch3DEntityId, Sketch3DError> {
        validate_spline_spec(&self.points, &control_points, degree, closed)?;
        let id = self.next_entity_id();
        self.entities.insert(
            id,
            Sketch3DEntity::Spline3D {
                control_points,
                degree,
                closed,
            },
        );
        self.last_solve = None;
        Ok(id)
    }

    /// Add a validated 3D geometric constraint and return its 0-based index.
    pub fn add_constraint(
        &mut self,
        constraint: Sketch3DConstraint,
    ) -> Result<usize, Sketch3DError> {
        self.validate_constraint(&constraint)?;
        let idx = self.constraints.len();
        self.constraints.push(constraint);
        self.last_solve = None;
        Ok(idx)
    }

    /// Validate all points, entities, and constraints in this 3D sketch.
    pub fn validate(&self) -> Result<(), Sketch3DError> {
        for &pt in self.points.values() {
            check_point_finite(pt, "point")?;
        }
        for entity in self.entities.values() {
            match entity {
                Sketch3DEntity::Line3D { start, end } => {
                    self.point(*start)?;
                    self.point(*end)?;
                    if start == end {
                        return Err(Sketch3DError::DegenerateLine {
                            start: *start,
                            end: *end,
                        });
                    }
                }
                Sketch3DEntity::Arc3D { start, mid, end } => {
                    let p0 = self.point(*start)?;
                    let pm = self.point(*mid)?;
                    let p1 = self.point(*end)?;
                    if start == mid || mid == end || start == end {
                        return Err(Sketch3DError::CollinearArc);
                    }
                    compute_arc3d_geometry(p0, pm, p1)?;
                }
                Sketch3DEntity::Spline3D {
                    control_points,
                    degree,
                    closed,
                } => {
                    validate_spline_spec(&self.points, control_points, *degree, *closed)?;
                }
            }
        }
        for constraint in &self.constraints {
            self.validate_constraint(constraint)?;
        }
        Ok(())
    }

    /// Validate a single constraint against this sketch's current points and entities.
    pub fn validate_constraint(
        &self,
        constraint: &Sketch3DConstraint,
    ) -> Result<(), Sketch3DError> {
        match constraint {
            Sketch3DConstraint::Fixed { point, target } => {
                self.point(*point)?;
                check_point_finite(*target, "Fixed target")?;
            }
            Sketch3DConstraint::Coincident { a, b } => {
                self.point(*a)?;
                self.point(*b)?;
                if a == b {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "coincident",
                        reason: format!("point `{a}` cannot be constrained coincident with itself"),
                    });
                }
            }
            Sketch3DConstraint::AlongAxis { line, axis } => {
                let entity = self
                    .entities
                    .get(line)
                    .ok_or(Sketch3DError::UnknownEntity { id: *line })?;
                if !matches!(entity, Sketch3DEntity::Line3D { .. }) {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "along_axis",
                        reason: format!("entity `{line}` must be a Line3D"),
                    });
                }
                axis.unit_vector()?;
            }
            Sketch3DConstraint::Distance { a, b, value } => {
                self.point(*a)?;
                self.point(*b)?;
                if a == b {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "distance",
                        reason: format!(
                            "distance requires two distinct points, got `{a}` and `{b}`"
                        ),
                    });
                }
                if !value.is_finite() || *value <= 0.0 {
                    return Err(Sketch3DError::InvalidDistance { value: *value });
                }
            }
            Sketch3DConstraint::Parallel { a, b } => {
                self.require_line_entity(*a, "parallel")?;
                self.require_line_entity(*b, "parallel")?;
                if a == b {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "parallel",
                        reason: format!("entity `{a}` cannot be parallel to itself"),
                    });
                }
            }
            Sketch3DConstraint::Perpendicular { a, b } => {
                self.require_line_entity(*a, "perpendicular")?;
                self.require_line_entity(*b, "perpendicular")?;
                if a == b {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "perpendicular",
                        reason: format!("entity `{a}` cannot be perpendicular to itself"),
                    });
                }
            }
            Sketch3DConstraint::Tangent { a, b, at } => {
                let ent_a = self
                    .entities
                    .get(a)
                    .ok_or(Sketch3DError::UnknownEntity { id: *a })?;
                let ent_b = self
                    .entities
                    .get(b)
                    .ok_or(Sketch3DError::UnknownEntity { id: *b })?;
                if a == b {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "tangent",
                        reason: format!("entity `{a}` cannot be tangent to itself"),
                    });
                }
                self.point(*at)?;
                let (sa, ea) = ent_a
                    .endpoints()
                    .ok_or(Sketch3DError::InvalidConstraintTarget {
                        constraint: "tangent",
                        reason: format!("entity `{a}` has no endpoints"),
                    })?;
                let (sb, eb) = ent_b
                    .endpoints()
                    .ok_or(Sketch3DError::InvalidConstraintTarget {
                        constraint: "tangent",
                        reason: format!("entity `{b}` has no endpoints"),
                    })?;
                let on_a = *at == sa || *at == ea;
                let on_b = *at == sb || *at == eb;
                if !on_a && !on_b {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "tangent",
                        reason: format!(
                            "tangent point `{at}` must be an endpoint of entity `{a}` or `{b}`"
                        ),
                    });
                }
            }
            Sketch3DConstraint::EqualLength { a, b } => {
                let ent_a = self
                    .entities
                    .get(a)
                    .ok_or(Sketch3DError::UnknownEntity { id: *a })?;
                let ent_b = self
                    .entities
                    .get(b)
                    .ok_or(Sketch3DError::UnknownEntity { id: *b })?;
                if a == b {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "equal_length",
                        reason: format!("entity `{a}` cannot be equal_length to itself"),
                    });
                }
                if matches!(ent_a, Sketch3DEntity::Spline3D { .. })
                    || matches!(ent_b, Sketch3DEntity::Spline3D { .. })
                {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "equal_length",
                        reason: "equal_length supports Line3D and Arc3D entities".to_owned(),
                    });
                }
            }
            Sketch3DConstraint::OnPlane { point, plane } => {
                self.point(*point)?;
                check_point_finite(plane.origin, "OnPlane origin")?;
                if !plane.normal.x.is_finite()
                    || !plane.normal.y.is_finite()
                    || !plane.normal.z.is_finite()
                    || plane.normal.normalized().is_none()
                {
                    return Err(Sketch3DError::InvalidPlane);
                }
            }
            Sketch3DConstraint::Angle { a, b, degrees } => {
                self.require_directional_entity(*a, "angle")?;
                self.require_directional_entity(*b, "angle")?;
                if a == b {
                    return Err(Sketch3DError::InvalidConstraintTarget {
                        constraint: "angle",
                        reason: format!("entity `{a}` cannot have an angle constraint with itself"),
                    });
                }
                if !degrees.is_finite() || *degrees <= 0.0 || *degrees >= 180.0 {
                    return Err(Sketch3DError::InvalidAngle { degrees: *degrees });
                }
            }
        }
        Ok(())
    }

    fn require_line_entity(
        &self,
        id: Sketch3DEntityId,
        constraint: &'static str,
    ) -> Result<(), Sketch3DError> {
        let entity = self
            .entities
            .get(&id)
            .ok_or(Sketch3DError::UnknownEntity { id })?;
        if !matches!(entity, Sketch3DEntity::Line3D { .. }) {
            return Err(Sketch3DError::InvalidConstraintTarget {
                constraint,
                reason: format!("entity `{id}` must be a Line3D"),
            });
        }
        Ok(())
    }

    fn require_directional_entity(
        &self,
        id: Sketch3DEntityId,
        constraint: &'static str,
    ) -> Result<(), Sketch3DError> {
        let entity = self
            .entities
            .get(&id)
            .ok_or(Sketch3DError::UnknownEntity { id })?;
        match entity {
            Sketch3DEntity::Line3D { .. } | Sketch3DEntity::Spline3D { .. } => Ok(()),
            Sketch3DEntity::Arc3D { .. } => Err(Sketch3DError::InvalidConstraintTarget {
                constraint,
                reason: format!("entity `{id}` must be a Line3D or Spline3D"),
            }),
        }
    }
}

fn check_point_finite(point: Point3, what: &'static str) -> Result<(), Sketch3DError> {
    if point.x.is_finite() && point.y.is_finite() && point.z.is_finite() {
        Ok(())
    } else {
        Err(Sketch3DError::NonFinite { what })
    }
}

fn validate_spline_spec(
    points: &BTreeMap<Sketch3DPointId, Point3>,
    control_points: &[Sketch3DPointId],
    degree: usize,
    closed: bool,
) -> Result<(), Sketch3DError> {
    if degree == 0 {
        return Err(Sketch3DError::InvalidSpline {
            reason: "degree must be >= 1".to_owned(),
        });
    }
    if control_points.len() <= degree {
        return Err(Sketch3DError::InvalidSpline {
            reason: format!(
                "spline of degree {degree} needs at least {} control points, got {}",
                degree + 1,
                control_points.len()
            ),
        });
    }
    if closed && control_points.len() < 3 {
        return Err(Sketch3DError::InvalidSpline {
            reason: "closed spline requires at least 3 control points".to_owned(),
        });
    }
    for &pid in control_points {
        if !points.contains_key(&pid) {
            return Err(Sketch3DError::UnknownPoint { id: pid });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sketch3d_serde_roundtrip_and_arc_geometry() {
        let mut sk = Sketch3D::new();
        let p0 = sk.add_point(Point3::new(0.0, 0.0, 0.0)).expect("p0");
        let p1 = sk.add_point(Point3::new(10.0, 0.0, 0.0)).expect("p1");
        let pm = sk.add_point(Point3::new(10.0, 5.0, 5.0)).expect("pm");
        let p2 = sk.add_point(Point3::new(10.0, 0.0, 10.0)).expect("p2");
        let p3 = sk.add_point(Point3::new(10.0, 10.0, 15.0)).expect("p3");
        let p4 = sk.add_point(Point3::new(10.0, 20.0, 20.0)).expect("p4");

        let e_line = sk.add_line(p0, p1).expect("line");
        let e_arc = sk.add_arc(p1, pm, p2).expect("arc");
        let e_spline = sk.add_spline(vec![p2, p3, p4], 2, false).expect("spline");

        sk.add_constraint(Sketch3DConstraint::Fixed {
            point: p0,
            target: Point3::new(0.0, 0.0, 0.0),
        })
        .expect("fixed");
        sk.add_constraint(Sketch3DConstraint::AlongAxis {
            line: e_line,
            axis: Axis3D::X,
        })
        .expect("along_axis");
        sk.add_constraint(Sketch3DConstraint::Distance {
            a: p0,
            b: p1,
            value: 10.0,
        })
        .expect("distance");
        sk.add_constraint(Sketch3DConstraint::Tangent {
            a: e_line,
            b: e_arc,
            at: p1,
        })
        .expect("tangent");
        sk.add_constraint(Sketch3DConstraint::OnPlane {
            point: p4,
            plane: Plane::new(
                Point3::new(10.0, 0.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
                Vector3::new(0.0, 1.0, 0.0),
            ),
        })
        .expect("on_plane");
        sk.add_constraint(Sketch3DConstraint::Angle {
            a: e_line,
            b: e_spline,
            degrees: 45.0,
        })
        .expect("angle");
        sk.validate().expect("valid sketch3d");

        let json = serde_json::to_string(&sk).expect("serialize");
        let back: Sketch3D = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(sk, back);

        let arc = compute_arc3d_geometry(
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 5.0, 5.0),
            Point3::new(10.0, 0.0, 10.0),
        )
        .expect("semicircle");
        assert!((arc.radius - 5.0).abs() < 1e-12);
        assert!((arc.sweep_radians - std::f64::consts::PI).abs() < 1e-12);
        assert!((arc.length - 5.0 * std::f64::consts::PI).abs() < 1e-12);
    }

    #[test]
    fn sketch3d_refuses_collinear_arc_and_invalid_constraints() {
        let mut sk = Sketch3D::new();
        let p0 = sk.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let p1 = sk.add_point(Point3::new(5.0, 0.0, 0.0)).unwrap();
        let p2 = sk.add_point(Point3::new(10.0, 0.0, 0.0)).unwrap();
        assert_eq!(sk.add_arc(p0, p1, p2), Err(Sketch3DError::CollinearArc));

        let l0 = sk.add_line(p0, p1).unwrap();
        assert!(matches!(
            sk.add_constraint(Sketch3DConstraint::Distance {
                a: p0,
                b: p1,
                value: 0.0,
            }),
            Err(Sketch3DError::InvalidDistance { .. })
        ));
        assert!(matches!(
            sk.add_constraint(Sketch3DConstraint::Angle {
                a: l0,
                b: 99,
                degrees: 90.0,
            }),
            Err(Sketch3DError::UnknownEntity { id: 99 })
        ));
        assert!(matches!(
            sk.add_constraint(Sketch3DConstraint::AlongAxis {
                line: l0,
                axis: Axis3D::direction([0.0, 0.0, 0.0]),
            }),
            Err(Sketch3DError::ZeroAxisDirection)
        ));
        let l1 = sk.add_line(p1, p2).unwrap();
        assert!(matches!(
            sk.add_constraint(Sketch3DConstraint::Angle {
                a: l0,
                b: l1,
                degrees: 180.0,
            }),
            Err(Sketch3DError::InvalidAngle { .. })
        ));
    }
}
