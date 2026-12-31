//! Mirror, pattern, configuration, datum, chamfer, variable fillet, draft, sweep, and loft command parameters.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::sweep_law::SweepLaw;
use super::validation::{validate_finite_vec3, validate_nonzero_vec3};
use super::{
    BlendContinuityMode, ProfileArc, default_end_scale, default_full_turn, is_false, is_one_f64,
    is_zero_f64,
};
use crate::nurbs::NurbsCurve;
use crate::selector::{EdgeSelector, FaceSelector};
use crate::{CurveDef, Point3};

/// Full-circle sweep in degrees when `angle_degrees` is omitted in a circular pattern.
pub fn default_pattern_angle() -> f64 {
    360.0
}

/// Default spring wire diameter when omitted in `doc.create_coil_spring`.
pub fn default_spring_wire_diameter() -> f64 {
    4.0
}

/// Default spring mean coil diameter when omitted in `doc.create_coil_spring`.
pub fn default_spring_mean_diameter() -> f64 {
    28.0
}

/// Default spring active coil count when omitted in `doc.create_coil_spring`.
pub fn default_spring_active_coils() -> f64 {
    6.0
}

/// Default spring free length when omitted in `doc.create_coil_spring`.
pub fn default_spring_free_length() -> f64 {
    72.0
}

fn default_spring_right_handed() -> bool {
    true
}

/// End-conditioning style for an analytic helical coil spring (`doc.create_coil_spring`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CoilSpringEndStyle {
    /// Plain open helical ends capped orthogonal to the helix tangents.
    Open,
    /// Closed end coils ground flat onto horizontal planes at `z = 0` and `z = working_length`.
    #[default]
    ClosedAndGround,
}

/// Parameters for creating an exact analytic helical coil spring (`doc.create_coil_spring`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CoilSpringParams {
    /// Wire cross-section diameter `d` (`> 0`).
    #[serde(default = "default_spring_wire_diameter")]
    #[schemars(title = "Wire diameter", range(min = 0.2, max = 50.0))]
    pub wire_diameter: f64,
    /// Mean coil diameter `D` (`D > wire_diameter`).
    #[serde(default = "default_spring_mean_diameter")]
    #[schemars(title = "Mean diameter", range(min = 1.0, max = 500.0))]
    pub mean_diameter: f64,
    /// Number of active working coils `N_a` (`>= 0.5`).
    #[serde(default = "default_spring_active_coils")]
    #[schemars(title = "Active coils", range(min = 0.5, max = 60.0))]
    pub active_coils: f64,
    /// Unloaded free length `L_free` along `+Z`.
    #[serde(default = "default_spring_free_length")]
    #[schemars(title = "Free length", range(min = 2.0, max = 2000.0))]
    pub free_length: f64,
    /// Optional explicit compressed/installed length (`<= free_length`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(title = "Compressed length", range(min = 1.0, max = 2000.0))]
    pub compressed_length: Option<f64>,
    /// Axial compression travel (`>= 0.0`), subtracted from `compressed_length` or `free_length`.
    #[serde(default)]
    #[schemars(title = "Travel", range(min = 0.0, max = 1000.0))]
    pub travel: f64,
    /// Right-handed (`true`, default) or left-handed (`false`) helical winding.
    #[serde(default = "default_spring_right_handed")]
    pub right_handed: bool,
    /// End-conditioning style (`open` or `closed_and_ground`).
    #[serde(default)]
    pub end_style: CoilSpringEndStyle,
    /// Optional human-readable feature name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Default for CoilSpringParams {
    fn default() -> Self {
        Self {
            wire_diameter: default_spring_wire_diameter(),
            mean_diameter: default_spring_mean_diameter(),
            active_coils: default_spring_active_coils(),
            free_length: default_spring_free_length(),
            compressed_length: None,
            travel: 0.0,
            right_handed: true,
            end_style: CoilSpringEndStyle::ClosedAndGround,
            name: None,
        }
    }
}

impl CoilSpringParams {
    /// Validate geometric bounds and coil-bind clearance without building B-Rep geometry.
    pub fn validate(&self) -> Result<(), String> {
        let pos = |name: &str, v: f64| -> Result<f64, String> {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!(
                    "`{name}` is {v}; a coil spring parameter must be finite and positive"
                ));
            }
            Ok(v)
        };
        let d = pos("wire_diameter", self.wire_diameter)?;
        let mean_d = pos("mean_diameter", self.mean_diameter)?;
        let coils = pos("active_coils", self.active_coils)?;
        let free_l = pos("free_length", self.free_length)?;
        if coils < 0.5 {
            return Err(format!(
                "`active_coils` is {coils}; a coil spring needs at least 0.5 active coils"
            ));
        }
        if !self.travel.is_finite() || self.travel < 0.0 {
            return Err(format!(
                "`travel` is {}; compression travel must be finite and non-negative",
                self.travel
            ));
        }
        if let Some(comp) = self.compressed_length {
            let comp = pos("compressed_length", comp)?;
            if comp > free_l + 1e-9 {
                return Err(format!(
                    "`compressed_length` ({comp}) cannot exceed `free_length` ({free_l})"
                ));
            }
        }
        if mean_d <= d + 1e-3 * d {
            return Err(format!(
                "`mean_diameter` ({mean_d}) must strictly exceed `wire_diameter` ({d})"
            ));
        }
        let working_len = self.compressed_length.unwrap_or(free_l) - self.travel;
        let solid_h = match self.end_style {
            CoilSpringEndStyle::Open => (coils + 1.0) * d,
            CoilSpringEndStyle::ClosedAndGround => (coils + 2.0) * d,
        };
        let guarded_d = d * 1.03;
        let ratio = (guarded_d / (std::f64::consts::PI * mean_d)).min(0.95);
        let min_pitch = guarded_d / (1.0 - ratio * ratio).sqrt();
        let min_working = match self.end_style {
            CoilSpringEndStyle::Open => coils * min_pitch + d,
            CoilSpringEndStyle::ClosedAndGround => (coils + 2.0) * min_pitch,
        }
        .max(solid_h + 0.05_f64.max(0.01 * d));
        if !working_len.is_finite() || working_len <= min_working {
            return Err(format!(
                "coil bind refused: compressed length {working_len:.3} mm is at or below solid \
                 height {solid_h:.3} mm (minimum working length {min_working:.3} mm)"
            ));
        }
        if free_l <= min_working {
            return Err(format!(
                "coil bind refused: free length {free_l:.3} mm is at or below solid height \
                 {solid_h:.3} mm (minimum working length {min_working:.3} mm)"
            ));
        }
        Ok(())
    }
}

/// A body mirrored across a named or explicit plane.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MirrorParams {
    /// Identity of the body feature to mirror.
    pub id: String,
    /// Optional name for the mirrored feature.
    #[serde(default)]
    pub name: Option<String>,
    /// Named plane (`xy`, `xz`, or `yz`), used when `origin`/`normal` are omitted.
    #[serde(default)]
    pub plane: Option<String>,
    /// Optional point on the mirror plane, in the document's unit (or `unit` when given).
    #[serde(default)]
    pub origin: Option<[f64; 3]>,
    /// Optional normal vector of the mirror plane.
    #[serde(default)]
    pub normal: Option<[f64; 3]>,
    /// The unit `origin` is in, when it is not the document's.
    #[serde(default)]
    pub unit: Option<String>,
}

/// A linear pattern of occurrences of a definition along a direction.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatternLinearParams {
    /// The definition this pattern places.
    pub definition: String,
    /// Direction vector along which instances step.
    pub direction: [f64; 3],
    /// Number of instances to place along the direction.
    pub count: i64,
    /// Distance between consecutive instances.
    pub spacing: f64,
    /// Optional starting offset `[x, y, z]`.
    #[serde(default)]
    pub offset: Option<[f64; 3]>,
    /// The unit `spacing` and `offset` are in, when it is not the document's.
    #[serde(default)]
    pub unit: Option<String>,
}

/// A circular pattern of occurrences of a definition around an axis.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatternCircularParams {
    /// The definition this pattern places.
    pub definition: String,
    /// Point on the rotation axis.
    pub origin: [f64; 3],
    /// Direction vector of the rotation axis.
    pub axis: [f64; 3],
    /// Number of instances to place around the axis.
    pub count: i64,
    /// Total angular sweep in degrees (defaults to `360.0`).
    #[serde(default = "default_pattern_angle")]
    pub angle_degrees: f64,
    /// The unit `origin` is in, when it is not the document's.
    #[serde(default)]
    pub unit: Option<String>,
}

/// Creation or update of a named parameter configuration.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetConfigurationParams {
    /// Name of the configuration.
    pub name: String,
    /// Parameter overrides associated with this configuration.
    #[serde(default)]
    pub parameters: BTreeMap<String, f64>,
    /// Optional human-readable description.
    #[serde(default)]
    pub description: Option<String>,
}

/// Removal of a named parameter configuration.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RemoveConfigurationParams {
    /// Name of the configuration to remove.
    pub name: String,
}

/// Activation of a named parameter configuration.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActivateConfigurationParams {
    /// Name of the configuration to activate.
    pub name: String,
}

/// Explicit plane geometry for command parameters.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExplicitPlane {
    /// Point on the plane `[x, y, z]`.
    pub origin: [f64; 3],
    /// Non-zero normal vector `[nx, ny, nz]`.
    pub normal: [f64; 3],
    /// Optional in-plane x-axis `[xx, xy, xz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<[f64; 3]>,
}

/// Reference to a plane: either a named plane (`xy`, `xz`, `yz`, or a datum plane name)
/// or an explicit plane frame.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum PlaneRef {
    /// Named plane (`xy`, `xz`, `yz`, or a construction datum plane name).
    Named(String),
    /// Explicit plane geometry.
    Explicit(ExplicitPlane),
}

/// Reference to a 3D direction: either a named axis (`x`, `y`, `z`, or a datum name)
/// or an explicit `[dx, dy, dz]` vector.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum DirectionRef {
    /// Named axis (`x`, `y`, `z`, or a construction datum axis/plane name).
    Named(String),
    /// Explicit 3D direction vector `[dx, dy, dz]`.
    Vector([f64; 3]),
}

/// A named construction datum plane (`doc.create_datum_plane`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DatumPlaneParams {
    /// Optional name for referencing this datum plane in downstream commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Reference plane (`xy`, `xz`, `yz`, or an existing datum plane name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<String>,
    /// Signed offset along the reference plane's normal.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Offset", range(min = -500.0, max = 500.0))]
    pub offset: f64,
    /// Optional explicit origin `[x, y, z]`, in the document's unit (or `unit` when given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f64; 3]>,
    /// Optional explicit normal vector `[nx, ny, nz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f64; 3]>,
    /// Optional explicit in-plane x-axis `[xx, xy, xz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<[f64; 3]>,
    /// The unit `offset` and `origin` are in, when it is not the document's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A named construction datum axis (`doc.create_datum_axis`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DatumAxisParams {
    /// Optional name for referencing this datum axis in downstream commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional named axis (`x`, `y`, `z`, or a datum plane name using its normal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    /// Optional point on the axis `[x, y, z]`, in the document's unit (or `unit` when given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f64; 3]>,
    /// Optional direction vector `[dx, dy, dz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<[f64; 3]>,
    /// The unit `origin` is in, when it is not the document's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A bevelled transition replacing sharp edges between two faces (`doc.chamfer`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChamferParams {
    /// The feature to chamfer.
    pub id: String,
    /// Target edge indices on the body (`body.edges()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<Vec<usize>>,
    /// Explicit topology entity IDs (`EntityId::value()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_ids: Option<Vec<u64>>,
    /// Optional seed edge index for tangent-chain propagation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_edge: Option<usize>,
    /// Whether to expand `seed_edge` (or `edges`) along smooth tangent chains.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tangent_chain: bool,
    /// Optional tangent-chain angle tolerance in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle_tolerance: Option<f64>,
    /// Setback distance along adjacent faces (symmetric) or along `face_a` (with `angle`).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "Distance", range(min = 0.0, max = 100.0))]
    pub distance: f64,
    /// First asymmetric setback distance along `face_a` (`> 0.0`, paired with `distance_b`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_a: Option<f64>,
    /// Second asymmetric setback distance along the adjacent face (`> 0.0`, paired with `distance_a`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_b: Option<f64>,
    /// Bevel angle in degrees (`0 < angle < 180`), paired with `distance` along `face_a`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    /// Reference adjacent face entity ID or 0-based face index for asymmetric or distance-angle chamfer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_a: Option<u64>,
    /// Optional semantic edge selector, mutually exclusive with `edges`/`edge_ids`/`seed_edge`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<EdgeSelector>,
}

/// Radius variation law along an edge (`doc.fillet_variable`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FilletRadiusLaw {
    /// Linearly varying radius from `r0` at start (`s = 0`) to `r1` at end (`s = 1`).
    Linear { r0: f64, r1: f64 },
    /// Smooth cubic Hermite (`3s^2 - 2s^3`) transition from `r0` at start (`s = 0`) to `r1` at end (`s = 1`).
    Smooth { r0: f64, r1: f64 },
    /// Piecewise-linear table of `(s, r)` samples along normalized edge parameter `s in [0, 1]`.
    Table { samples: Vec<(f64, f64)> },
}

/// A rounded transition along an edge whose radius varies from start to end (`doc.fillet_variable`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FilletVariableParams {
    /// The feature to fillet.
    pub id: String,
    /// Target edge index on the body (`body.edges()`), when addressed by index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<usize>,
    /// Target topology entity ID (`EntityId::value()`), when addressed by persistent ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_id: Option<u64>,
    /// Target edge indices on the body (`body.edges()`), for multi-edge / chain / corner variable fillets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<Vec<usize>>,
    /// Target topology entity IDs (`EntityId::value()`), for multi-edge variable fillets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_ids: Option<Vec<u64>>,
    /// Fillet radius at the start of the edge (`> 0.0`).
    #[serde(default)]
    #[schemars(title = "Start radius", range(min = 0.05, max = 100.0))]
    pub r0: f64,
    /// Fillet radius at the end of the edge (`> 0.0`).
    #[serde(default)]
    #[schemars(title = "End radius", range(min = 0.05, max = 100.0))]
    pub r1: f64,
    /// Optional explicit radius law (`linear`, `smooth`, or `table`); overrides `r0`/`r1` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub law: Option<FilletRadiusLaw>,
    /// Optional constant chordal width (`> 0.0`), driving chordal rolling-ball blending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chordal_width: Option<f64>,
    /// Optional cross-section continuity mode (`g1` default or `g2` curvature-continuous).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuity: Option<BlendContinuityMode>,
}

/// Selected faces tilted about a neutral plane along a pull direction (`doc.draft`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DraftParams {
    /// The feature whose faces are drafted.
    pub id: String,
    /// Face indices on the body (`body.faces()`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<usize>,
    /// Optional explicit topology entity IDs (`EntityId::value()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_ids: Option<Vec<u64>>,
    /// Neutral plane where drafted faces stay stationary.
    pub neutral_plane: PlaneRef,
    /// Pull direction along which faces taper.
    pub pull_direction: DirectionRef,
    /// Draft angle in degrees (`0.0 < |angle_degrees| < 90.0`).
    #[schemars(title = "Angle (deg)", range(min = -89.0, max = 89.0))]
    pub angle_degrees: f64,
    /// Optional unit for explicit `neutral_plane.origin` coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Optional semantic face selector, mutually exclusive with `faces`/`face_ids`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<FaceSelector>,
}

/// A 3D curve definition carried in `doc.sweep` parameters.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SweepCurve {
    /// Straight line segment from `start` to `end`.
    Line { start: [f64; 3], end: [f64; 3] },
    /// Circular arc (or full circle when `span` = ±2π).
    ///
    /// When `x_axis` is `Some(dir)`, `start = 0` aligns with `dir` projected onto
    /// the circle plane (so `normal: [0, 0, 1], x_axis: Some([1, 0, 0])` measures
    /// `start` CCW from `+X`, matching `Placement::polar`). When `None`, `start`
    /// is measured from `CurveDef::basis(normal).0`.
    Circle {
        centre: [f64; 3],
        normal: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x_axis: Option<[f64; 3]>,
        radius: f64,
        #[serde(default)]
        start: f64,
        #[serde(default = "default_full_turn")]
        span: f64,
    },
    /// Elliptical arc (or full ellipse when `span` = ±2π).
    Ellipse {
        centre: [f64; 3],
        normal: [f64; 3],
        x_axis: [f64; 3],
        major: f64,
        minor: f64,
        #[serde(default)]
        start: f64,
        #[serde(default = "default_full_turn")]
        span: f64,
    },
    /// Rational B-spline 3D curve.
    Nurbs {
        degree: usize,
        control: Vec<[f64; 3]>,
        weights: Vec<f64>,
        knots: Vec<f64>,
    },
}

impl SweepCurve {
    /// Validate and convert this command curve specification into a [`CurveDef`].
    pub fn to_curve_def(&self) -> Result<CurveDef, String> {
        match self {
            SweepCurve::Line { start, end } => {
                validate_finite_vec3("sweep line start", *start)?;
                validate_finite_vec3("sweep line end", *end)?;
                let p0 = Point3::new(start[0], start[1], start[2]);
                let p1 = Point3::new(end[0], end[1], end[2]);
                if p0.distance(p1) <= 0.0 {
                    return Err("sweep line start and end points must not coincide".to_owned());
                }
                Ok(CurveDef::line(p0, p1))
            }
            SweepCurve::Circle {
                centre,
                normal,
                x_axis,
                radius,
                start,
                span,
            } => {
                validate_finite_vec3("sweep circle centre", *centre)?;
                let normal_vec = validate_nonzero_vec3("sweep circle normal", *normal)?;
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(format!(
                        "`radius` is {radius}; sweep circle radius must be finite and positive"
                    ));
                }
                if !start.is_finite() || !span.is_finite() || *span == 0.0 {
                    return Err(
                        "sweep circle `start` and `span` must be finite and `span` must be non-zero"
                            .to_owned(),
                    );
                }
                let effective_start = if let Some(raw_x) = x_axis {
                    let x_vec = validate_nonzero_vec3("sweep circle x_axis", *raw_x)?;
                    let projected = (x_vec - normal_vec * x_vec.dot(normal_vec))
                        .normalized()
                        .ok_or_else(|| {
                            "sweep circle `x_axis` must not be parallel to `normal`".to_owned()
                        })?;
                    let (u, v) = CurveDef::basis(normal_vec);
                    *start + projected.dot(v).atan2(projected.dot(u))
                } else {
                    *start
                };
                Ok(CurveDef::arc(
                    Point3::new(centre[0], centre[1], centre[2]),
                    normal_vec,
                    *radius,
                    effective_start,
                    *span,
                ))
            }
            SweepCurve::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => {
                validate_finite_vec3("sweep ellipse centre", *centre)?;
                let normal_vec = validate_nonzero_vec3("sweep ellipse normal", *normal)?;
                let x_vec = validate_nonzero_vec3("sweep ellipse x_axis", *x_axis)?;
                let projected = (x_vec - normal_vec * x_vec.dot(normal_vec))
                    .normalized()
                    .ok_or_else(|| {
                        "sweep ellipse `x_axis` must not be parallel to `normal`".to_owned()
                    })?;
                if !major.is_finite() || *major <= 0.0 || !minor.is_finite() || *minor <= 0.0 {
                    return Err(
                        "sweep ellipse `major` and `minor` radii must be finite and positive"
                            .to_owned(),
                    );
                }
                if !start.is_finite() || !span.is_finite() || *span == 0.0 {
                    return Err(
                        "sweep ellipse `start` and `span` must be finite and `span` must be non-zero"
                            .to_owned(),
                    );
                }
                Ok(CurveDef::Ellipse {
                    centre: Point3::new(centre[0], centre[1], centre[2]),
                    normal: normal_vec,
                    x_axis: projected,
                    major: *major,
                    minor: *minor,
                    start: *start,
                    span: *span,
                })
            }
            SweepCurve::Nurbs {
                degree,
                control,
                weights,
                knots,
            } => {
                let curve = NurbsCurve {
                    degree: *degree,
                    control: control
                        .iter()
                        .map(|[x, y, z]| Point3::new(*x, *y, *z))
                        .collect(),
                    weights: weights.clone(),
                    knots: knots.clone(),
                };
                curve.validate().map_err(|error| error.to_string())?;
                Ok(CurveDef::Nurbs(curve))
            }
        }
    }

    /// Convert a [`CurveDef`] into its command-schema representation.
    pub fn from_curve_def(curve: &CurveDef) -> Result<Self, String> {
        match curve {
            CurveDef::Line {
                origin,
                direction,
                length,
            } => {
                let end = Point3::new(
                    origin.x + direction.x * length,
                    origin.y + direction.y * length,
                    origin.z + direction.z * length,
                );
                Ok(SweepCurve::Line {
                    start: [origin.x, origin.y, origin.z],
                    end: [end.x, end.y, end.z],
                })
            }
            CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => Ok(SweepCurve::Circle {
                centre: [centre.x, centre.y, centre.z],
                normal: [normal.x, normal.y, normal.z],
                x_axis: None,
                radius: *radius,
                start: *start,
                span: *span,
            }),
            CurveDef::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => Ok(SweepCurve::Ellipse {
                centre: [centre.x, centre.y, centre.z],
                normal: [normal.x, normal.y, normal.z],
                x_axis: [x_axis.x, x_axis.y, x_axis.z],
                major: *major,
                minor: *minor,
                start: *start,
                span: *span,
            }),
            CurveDef::Nurbs(nurbs) => Ok(SweepCurve::Nurbs {
                degree: nurbs.degree,
                control: nurbs.control.iter().map(|p| [p.x, p.y, p.z]).collect(),
                weights: nurbs.weights.clone(),
                knots: nurbs.knots.clone(),
            }),
            CurveDef::CylinderSeam { .. } => {
                Err("cylinder seam curves cannot be used directly as a sweep spine".to_owned())
            }
        }
    }
}

/// Legacy or 3D polyline / curve path for `doc.sweep`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum SweepPath {
    /// Legacy 2D space-separated `"x,y x,y ..."` polyline string.
    Text(String),
    /// 3D polyline waypoints `[[x, y, z], ...]`.
    Points(Vec<[f64; 3]>),
    /// Analytic or NURBS 3D spine curve.
    Curve(Box<SweepCurve>),
}

/// Embedded profile recipe carried in legacy persisted `doc.sweep` records.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SweepSourceRecipe {
    /// Command name that generated the profile (`doc.create_profile`, etc.).
    pub command: String,
    /// Parameters for the profile command.
    pub params: serde_json::Value,
}

/// A profile carried along a path or 3D spine curve (`doc.sweep`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SweepParams {
    /// Feature ID whose profile is swept (legacy / CLI form).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Feature ID of the profile to sweep (general M4 curve sweep).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Embedded profile recipe carried in legacy persisted sweep records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SweepSourceRecipe>,
    /// Legacy 2D polyline string (`"0,0 10,0"`), 3D waypoint list, or spine curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<SweepPath>,
    /// Explicit 3D spine curve (`SweepCurve`), when `path` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spine: Option<Box<SweepCurve>>,
    /// Feature ID of a solved `Sketch3D` providing the 3D sweep spine chain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spine_sketch_3d: Option<String>,
    /// Optional plane or datum plane name for interpreting 2D paths or profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<PlaneRef>,
    /// Total twist along the spine, in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist_degrees: Option<f64>,
    /// Total twist along the spine, in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist_radians: Option<f64>,
    /// Scale factor at the end of the spine (`1.0` keeps constant size; must be `> 0.0`).
    #[serde(default = "default_end_scale", skip_serializing_if = "is_one_f64")]
    #[schemars(title = "End scale", range(min = 0.01, max = 100.0))]
    pub end_scale: f64,
    /// Optional continuous twist law `theta(s)` in radians over normalized spine arc length `s in [0, 1]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist_law: Option<SweepLaw>,
    /// Optional continuous strictly-positive cross-section scale law `sigma(s)` over `s in [0, 1]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_law: Option<SweepLaw>,
    /// Optional inner bore radius for a hollow circular tube sweep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(title = "Inner radius", range(min = 0.01, max = 500.0))]
    pub inner_radius: Option<f64>,
    /// Optional name for the resulting body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional unit for explicit 3D coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

impl Default for SweepParams {
    fn default() -> Self {
        Self {
            on: None,
            profile: None,
            source: None,
            path: None,
            spine: None,
            spine_sketch_3d: None,
            plane: None,
            twist_degrees: None,
            twist_radians: None,
            end_scale: default_end_scale(),
            twist_law: None,
            scale_law: None,
            inner_radius: None,
            name: None,
            unit: None,
        }
    }
}

/// One positioned section of a loft (`doc.loft`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LoftSectionSpec {
    /// Existing profile/sketch feature ID to use as this section's profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Inline 2D closed loop points `[x, y]` in the section plane's coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f64; 2]>>,
    /// Inline circular arcs along the profile loop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcs: Vec<ProfileArc>,
    /// Inline interior hole loops.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Plane reference (`xy`, `xz`, `yz`, a datum plane name, or explicit `{ origin, normal }`).
    /// Defaults to `"xy"` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<PlaneRef>,
    /// Signed offset along the section plane's normal (`0.0` by default).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    #[schemars(title = "At", range(min = -500.0, max = 500.0))]
    pub at: f64,
    /// Optional unit for explicit `plane.origin` and `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A solid interpolated across two or more positioned section profiles (`doc.loft`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LoftParams {
    /// Ordered list of at least two sections to interpolate across.
    pub sections: Vec<LoftSectionSpec>,
    /// Optional tangent direction at the start section (`LoftOptions::start_tangent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_tangent: Option<DirectionRef>,
    /// Optional tangent direction at the end section (`LoftOptions::end_tangent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_tangent: Option<DirectionRef>,
    /// Tangent scale factor at the start section (`1.0` by default; must be `> 0.0`).
    #[serde(default = "default_end_scale", skip_serializing_if = "is_one_f64")]
    pub start_magnitude: f64,
    /// Tangent scale factor at the end section (`1.0` by default; must be `> 0.0`).
    #[serde(default = "default_end_scale", skip_serializing_if = "is_one_f64")]
    pub end_magnitude: f64,
    /// Optional 3D guide curves constraining lateral shape (`sweep_with_guides`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<SweepCurve>,
    /// Optional name for the resulting lofted body feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Default for LoftParams {
    fn default() -> Self {
        Self {
            sections: Vec::new(),
            start_tangent: None,
            end_tangent: None,
            start_magnitude: default_end_scale(),
            end_magnitude: default_end_scale(),
            guides: Vec::new(),
            name: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    #[test]
    fn sweep_circle_with_x_axis_starts_at_positive_x() {
        let curve = SweepCurve::Circle {
            centre: [1.0, 2.0, -44.0],
            normal: [0.0, 0.0, 1.0],
            x_axis: Some([1.0, 0.0, 0.0]),
            radius: 78.0,
            start: 0.0,
            span: FRAC_PI_2,
        }
        .to_curve_def()
        .expect("valid circle with x_axis");

        let p0 = curve.point_at(0.0);
        let p1 = curve.point_at(1.0);
        assert!(
            (p0.x - 79.0).abs() < 1e-9 && (p0.y - 2.0).abs() < 1e-9 && (p0.z + 44.0).abs() < 1e-9,
            "start=0 should lie on +X from centre, got {p0:?}"
        );
        assert!(
            (p1.x - 1.0).abs() < 1e-9 && (p1.y - 80.0).abs() < 1e-9 && (p1.z + 44.0).abs() < 1e-9,
            "span=pi/2 should end on +Y from centre, got {p1:?}"
        );
    }

    #[test]
    fn sweep_circle_rejects_x_axis_parallel_to_normal() {
        let err = SweepCurve::Circle {
            centre: [0.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            x_axis: Some([0.0, 0.0, -2.0]),
            radius: 10.0,
            start: 0.0,
            span: FRAC_PI_2,
        }
        .to_curve_def()
        .expect_err("parallel x_axis must error");
        assert!(err.contains("parallel"));
    }
}
