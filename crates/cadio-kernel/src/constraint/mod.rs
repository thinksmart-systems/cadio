//! Geometric constraints and the damped least-squares solver that satisfies them.
//!
//! A constraint is a residual that is zero when the geometry obeys it. The solver moves a state
//! along a local increment: a Euclidean state adds the increment to its coordinates, a rigid
//! state turns it into a rotation and a translation. The Jacobian of the residuals, rather than
//! the geometry, decides rank: a system is under-constrained when its Jacobian has fewer
//! independent rows than the state has parameters, over-constrained when two rows say the same
//! thing, and inconsistent when no state makes every residual zero.

use std::fmt;

pub use cadio_model::{Point2, Point3, Vector2, Vector3};

/// How the constraints relate to the state at the solution.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintStatus {
    /// Every constraint is independent and fixes every parameter.
    WellConstrained,
    /// The constraints leave `dof` parameters free.
    UnderConstrained { dof: usize },
    /// The constraints contain rows that repeat information already present.
    OverConstrained { redundant_constraints: Vec<usize> },
    /// No state satisfies the constraints; `conflicting_constraints` names the dependent rows.
    Inconsistent {
        residual: f64,
        conflicting_constraints: Vec<usize>,
    },
}

/// How far the solver may go and when it stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolveOptions {
    pub tolerance: f64,
    pub max_iterations: usize,
}

impl Default for SolveOptions {
    fn default() -> Self {
        Self {
            tolerance: 1e-11,
            max_iterations: 100,
        }
    }
}

/// The result of one solve, with the rank that explains its status.
#[derive(Debug, Clone, PartialEq)]
pub struct SolveReport {
    pub residual: f64,
    pub iterations: usize,
    pub dof: usize,
    pub rank: usize,
    pub status: ConstraintStatus,
}

/// Why a constraint or its input cannot be used.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintError {
    /// The constraint names an entity the input does not hold.
    InvalidEntityId { id: usize },
    /// A length is zero or negative.
    InvalidLength { value: f64 },
    /// A radius is zero or negative.
    InvalidRadius { value: f64 },
    /// A coordinate, length, radius, or value is not finite.
    NonFinite { what: &'static str, value: f64 },
    /// An angle outside the unsigned interval `[0, PI]`.
    InvalidAngle { value: f64 },
}

impl ConstraintError {
    /// Refuse an entity id outside `0..count`.
    pub fn check_entity_id(id: usize, count: usize) -> Result<(), Self> {
        if id < count {
            Ok(())
        } else {
            Err(Self::InvalidEntityId { id })
        }
    }

    /// Refuse a value that is not finite or is not a length.
    pub fn check_length(value: f64) -> Result<f64, Self> {
        let value = Self::check_finite("length", value)?;
        if value <= 0.0 {
            Err(Self::InvalidLength { value })
        } else {
            Ok(value)
        }
    }

    /// Refuse a value that is not finite or is not a radius.
    pub fn check_radius(value: f64) -> Result<f64, Self> {
        let value = Self::check_finite("radius", value)?;
        if value <= 0.0 {
            Err(Self::InvalidRadius { value })
        } else {
            Ok(value)
        }
    }

    /// Refuse a value that is infinite or NaN.
    pub fn check_finite(what: &'static str, value: f64) -> Result<f64, Self> {
        if value.is_finite() {
            Ok(value)
        } else {
            Err(Self::NonFinite { what, value })
        }
    }

    /// Refuse an angle outside the unsigned interval `[0, PI]`.
    pub fn check_angle(value: f64) -> Result<f64, Self> {
        let value = Self::check_finite("angle", value)?;
        if (0.0..=std::f64::consts::PI).contains(&value) {
            Ok(value)
        } else {
            Err(Self::InvalidAngle { value })
        }
    }

    /// Refuse a point with any non-finite coordinate.
    pub fn check_point3(what: &'static str, point: Point3) -> Result<Point3, Self> {
        Self::check_finite(what, point.x)?;
        Self::check_finite(what, point.y)?;
        Self::check_finite(what, point.z)?;
        Ok(point)
    }
}

impl fmt::Display for ConstraintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConstraintError::InvalidEntityId { id } => write!(f, "invalid entity id: {id}"),
            ConstraintError::InvalidLength { value } => {
                write!(f, "length must be positive, got {value}")
            }
            ConstraintError::InvalidRadius { value } => {
                write!(f, "radius must be positive, got {value}")
            }
            ConstraintError::NonFinite { what, value } => {
                write!(f, "{what} must be finite, got {value}")
            }
            ConstraintError::InvalidAngle { value } => {
                write!(f, "angle must be in [0, PI], got {value}")
            }
        }
    }
}

impl std::error::Error for ConstraintError {}

mod assembly3;
pub mod assembly3_advanced;
mod assembly3_rows;
mod decomp;
mod linalg;
mod qr;
mod sketch2;
mod sketch2_rows;
mod sketch3;
mod sketch3_rows;
mod solver;
pub mod svd;
#[cfg(test)]
mod tests;

pub use crate::kinematics::{
    ConflictingConstraint, DofAnalysis, DragResult, KinematicSweepPoint, KinematicSweepResult,
    MotionAxis, MotionKind, PartDof, RedundantConstraint, analyze_dof, drag_part,
    sweep_kinematic_motion,
};
pub use assembly3::{
    AssemblyBodyId3, AssemblyConstraint3, AssemblyConstraint3Kind, AssemblySystem3, BodyId3,
    Constraint3, RigidBody3, RigidBodyId3,
};
pub(crate) use assembly3_rows::AssemblyState;
pub(crate) use linalg::rank_threshold;
pub use linalg::{
    DenseMatrix, QrFactorization, RowIndependence, axpy, dot, matrix_rank, norm, qr_column_pivoted,
};
pub use sketch2::{
    Circle2, Circle2Id, CircleId2, Constraint2, Line2, Line2Id, LineId2, Point2Id, PointId2,
    SketchCircleId, SketchConstraint2, SketchConstraint2Kind, SketchLineId, SketchPointId,
    SketchSystem2,
};
pub use sketch3::{SketchSystem3, summary_from_report};
pub use solver::{
    ConstraintState, apply_euclidean_increment, apply_rotation_increment, drag_solve,
    rotation_increment, solve, solve_constraints,
};
pub use svd::{ThinSvd, default_svd_rel_tol, thin_svd};
