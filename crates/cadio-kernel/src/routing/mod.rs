//! `Sketch3D`-based Piping & Wire Routing engineering workbench:
//! - Direct reuse of [`crate::sketch3d_wire`] for 3D centerlines (`Line3D`, `Arc3D`, `Spline3D`)
//! - Orthogonal/3D corner auto-filleting with strict tangent-overlap refusal
//! - Exact minimum bend-radius enforcement across arcs and B-splines
//! - Closed validated standard pipe fittings (`Elbow`, `Tee`, `Flange`)
//! - Optimal/greedy 2D circle-packing wire-harness bundle sizing + solid envelope generation
//! - Exact pipe-spool & wire cut-list BOMs with pairwise interference clash & bend verification.

use std::fmt;

use cadio_model::{Point3, Sketch3D, Tolerance, Vector3};

use crate::error::KernelError;
use crate::sketch3d_wire::entity_to_curve_def;

pub mod fittings;
pub mod harness;
pub mod pipe;
pub mod verify;

pub use fittings::build_fitting_body;
pub use harness::{
    WireHarnessResult, WirePackingLayout, build_wire_harness, compute_bundle_diameter,
};
pub use pipe::{
    PipeRouteResult, PreparedRoutingSpine, build_pipe_route, check_sketch3d_bend_radii,
    prepare_routing_spine,
};
pub use verify::{FittingEntry, HarnessEntry, ObstacleEntry, PipeRouteEntry, verify_routing_bom};

/// Structured refusal diagnostics emitted by `cadio-kernel::routing`.
#[derive(Clone, Debug, PartialEq)]
pub enum RoutingError {
    /// An arc, spline, or corner bend has curvature radius strictly below `min_bend_radius_mm`.
    BendRadiusViolation {
        route_id: String,
        segment_id: usize,
        measured_radius_mm: f64,
        min_bend_radius_mm: f64,
    },
    /// Adjacent auto-fillet bends along a straight leg require more tangent length than available.
    OverlappingBendTangents {
        route_id: String,
        corner_index: usize,
        required_leg_mm: f64,
        available_leg_mm: f64,
    },
    /// Invalid pipe dimensions or wall thickness (`2 * wall_thickness >= outer_diameter`).
    InvalidPipeSpec { reason: String },
    /// Invalid wire harness wire diameters, jacket wall thickness, or bend radius.
    InvalidHarnessSpec { reason: String },
    /// Invalid fitting geometry or junction frame alignment.
    InvalidFittingSpec { reason: String },
    /// Empty, disconnected, branching, or degenerate `Sketch3D` centerline.
    InvalidCenterline { route_id: String, reason: String },
    /// Underlying geometric kernel failure.
    Kernel(KernelError),
}

impl From<KernelError> for RoutingError {
    fn from(value: KernelError) -> Self {
        Self::Kernel(value)
    }
}

impl fmt::Display for RoutingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BendRadiusViolation {
                route_id,
                segment_id,
                measured_radius_mm,
                min_bend_radius_mm,
            } => write!(
                f,
                "route `{route_id}` segment {segment_id} violates min_bend_radius: measured {measured_radius_mm:.4} mm < minimum {min_bend_radius_mm:.4} mm"
            ),
            Self::OverlappingBendTangents {
                route_id,
                corner_index,
                required_leg_mm,
                available_leg_mm,
            } => write!(
                f,
                "route `{route_id}` corner {corner_index} auto-fillet tangents overlap: requires {required_leg_mm:.4} mm along leg of length {available_leg_mm:.4} mm"
            ),
            Self::InvalidPipeSpec { reason } => write!(f, "invalid pipe spec: {reason}"),
            Self::InvalidHarnessSpec { reason } => write!(f, "invalid harness spec: {reason}"),
            Self::InvalidFittingSpec { reason } => write!(f, "invalid fitting spec: {reason}"),
            Self::InvalidCenterline { route_id, reason } => {
                write!(f, "invalid 3D centerline for route `{route_id}`: {reason}")
            }
            Self::Kernel(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for RoutingError {}

/// Deterministic 3D junction frame aligning a piping fitting (`Elbow`, `Tee`, `Flange`) to a
/// `Sketch3D` vertex or explicit coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JunctionFrame {
    /// 3D junction origin point.
    pub origin: Point3,
    /// Unit incoming flow / primary run axis direction.
    pub tangent_in: Vector3,
    /// Optional unit outgoing / branch direction (used by `Elbow` and `Tee`).
    pub tangent_out: Option<Vector3>,
}

impl JunctionFrame {
    /// Construct and normalize an explicit junction frame.
    pub fn new(
        origin: Point3,
        tangent_in: Vector3,
        tangent_out: Option<Vector3>,
    ) -> Result<Self, RoutingError> {
        if !(origin.x.is_finite() && origin.y.is_finite() && origin.z.is_finite()) {
            return Err(RoutingError::InvalidFittingSpec {
                reason: "fitting origin must be finite".to_owned(),
            });
        }
        let tin = tangent_in
            .normalized()
            .ok_or_else(|| RoutingError::InvalidFittingSpec {
                reason: "fitting tangent_in must be finite and non-zero".to_owned(),
            })?;
        let tout = match tangent_out {
            Some(v) => Some(
                v.normalized()
                    .ok_or_else(|| RoutingError::InvalidFittingSpec {
                        reason: "fitting tangent_out must be finite and non-zero".to_owned(),
                    })?,
            ),
            None => None,
        };
        Ok(Self {
            origin,
            tangent_in: tin,
            tangent_out: tout,
        })
    }

    /// Derive a deterministic [`JunctionFrame`] from a solved [`Sketch3D`] and optional vertex ID.
    ///
    /// When `point_id` is omitted, selects the first interior junction vertex (degree >= 2) if one
    /// exists, otherwise the first endpoint vertex in deterministic ascending point ID order.
    pub fn from_sketch3d(
        sketch: &Sketch3D,
        point_id: Option<usize>,
        tolerance: Tolerance,
    ) -> Result<Self, RoutingError> {
        if sketch.entities.is_empty() {
            return Err(RoutingError::InvalidFittingSpec {
                reason: "3D sketch has no entities to derive a fitting junction frame".to_owned(),
            });
        }
        let join_tol = tolerance.linear().max(1e-4);

        // Lower all entities once in deterministic EntityId order.
        let mut lowered = Vec::with_capacity(sketch.entities.len());
        for &eid in sketch.entities.keys() {
            let (curve, _) = entity_to_curve_def(sketch, eid, tolerance)?;
            lowered.push((eid, curve));
        }

        // Choose target junction point.
        let origin = if let Some(pid) = point_id {
            sketch
                .point(pid)
                .map_err(|e| RoutingError::InvalidFittingSpec {
                    reason: format!("unknown point_id {pid} in 3D sketch: {e}"),
                })?
        } else {
            // Prefer first point incident to >= 2 entities, else first point of entity 0.
            let mut chosen = None;
            for &pt in sketch.points.values() {
                let deg = lowered
                    .iter()
                    .filter(|(_, c)| {
                        c.point_at(0.0).distance(pt) <= join_tol
                            || c.point_at(1.0).distance(pt) <= join_tol
                    })
                    .count();
                if deg >= 2 {
                    chosen = Some(pt);
                    break;
                }
            }
            chosen.unwrap_or_else(|| lowered[0].1.point_at(0.0))
        };

        // Collect unit outgoing directions from `origin` along every incident entity.
        let mut incident_in: Vec<Vector3> = Vec::new();
        let mut incident_out: Vec<Vector3> = Vec::new();
        for (_, curve) in &lowered {
            let p0 = curve.point_at(0.0);
            let p1 = curve.point_at(1.0);
            if p1.distance(origin) <= join_tol {
                let (d1, _) = crate::surface_eval::generator_derivatives(curve, 1.0);
                if let Some(dir) = d1.normalized() {
                    incident_in.push(dir);
                }
            }
            if p0.distance(origin) <= join_tol {
                let (d1, _) = crate::surface_eval::generator_derivatives(curve, 0.0);
                if let Some(dir) = d1.normalized() {
                    incident_out.push(dir);
                }
            }
        }

        let (tangent_in, tangent_out) = if !incident_in.is_empty() && !incident_out.is_empty() {
            // Look for an outgoing direction non-collinear with incoming for Elbow/Tee corners.
            let tin = incident_in[0];
            let tout = incident_out
                .iter()
                .copied()
                .find(|d| tin.cross(*d).length() > 1e-4)
                .or_else(|| incident_out.first().copied());
            (tin, tout)
        } else if incident_in.len() >= 2 {
            (incident_in[0], Some(incident_in[1] * -1.0))
        } else if incident_out.len() >= 2 {
            (incident_out[0] * -1.0, Some(incident_out[1]))
        } else if let Some(&tin) = incident_in.first() {
            (tin, None)
        } else if let Some(&tout) = incident_out.first() {
            (tout, None)
        } else {
            return Err(RoutingError::InvalidFittingSpec {
                reason: "selected 3D sketch point is not incident to any curve entity".to_owned(),
            });
        };

        Self::new(origin, tangent_in, tangent_out)
    }
}
