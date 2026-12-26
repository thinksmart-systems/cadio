//! Neutral multi-axis CAM data contracts (`ToolSpec`, `CamOperation`, `Toolpath`, `ToolpathMove`).
//!
//! Covers 2.5D milling (`Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`), 3-axis scallop-bounded
//! surface finishing (`BallEnd3Axis`), and 3+2 indexed 5-axis positioning (`Indexed5Axis`).
//! Pure neutral engineering model — zero vendor prefixes, zero post-processor lock-in, K0 deterministic.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Plane, Point3, Unit, Vector3};

/// Default maximum permitted gouge penetration depth in millimetres (`<= 0.005 mm`).
pub const DEFAULT_GOUGE_TOLERANCE_MM: f64 = 0.005;

/// Default safe retract clearance height above stock/body top in millimetres.
pub const DEFAULT_SAFE_Z_MM: f64 = 10.0;

/// Supported cutting tool geometries.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    FlatEndMill,
    BallEndMill,
    Drill,
}

/// Neutral cutting tool definition with spindle and feed cutting parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolSpec {
    /// Machine tool carousel slot (`>= 1`).
    pub tool_number: u16,
    pub kind: ToolKind,
    /// Cutter cutting diameter in millimetres (`> 0.0`).
    pub diameter_mm: f64,
    /// Effective flute cutting length in millimetres (`> 0.0`).
    pub flute_length_mm: f64,
    /// Corner radius in millimetres (`0.0` for flat/drill, `diameter_mm / 2.0` for ball-end).
    #[serde(default)]
    pub corner_radius_mm: f64,
    /// Spindle speed in revolutions per minute (`> 0.0`).
    pub spindle_rpm: f64,
    /// Horizontal/contouring cutting feed rate in mm/min (`> 0.0`).
    pub feed_mm_min: f64,
    /// Axial plunge / drilling feed rate in mm/min (`> 0.0`).
    pub plunge_mm_min: f64,
}

impl ToolSpec {
    /// Construct a flat end mill with `corner_radius_mm = 0.0`.
    pub fn flat_end_mill(
        tool_number: u16,
        diameter_mm: f64,
        flute_length_mm: f64,
        spindle_rpm: f64,
        feed_mm_min: f64,
        plunge_mm_min: f64,
    ) -> Self {
        Self {
            tool_number,
            kind: ToolKind::FlatEndMill,
            diameter_mm,
            flute_length_mm,
            corner_radius_mm: 0.0,
            spindle_rpm,
            feed_mm_min,
            plunge_mm_min,
        }
    }

    /// Construct a spherical ball-end mill with `corner_radius_mm = diameter_mm / 2.0`.
    pub fn ball_end_mill(
        tool_number: u16,
        diameter_mm: f64,
        flute_length_mm: f64,
        spindle_rpm: f64,
        feed_mm_min: f64,
        plunge_mm_min: f64,
    ) -> Self {
        Self {
            tool_number,
            kind: ToolKind::BallEndMill,
            diameter_mm,
            flute_length_mm,
            corner_radius_mm: diameter_mm * 0.5,
            spindle_rpm,
            feed_mm_min,
            plunge_mm_min,
        }
    }

    /// Construct a twist/spot drill tool with `corner_radius_mm = 0.0`.
    pub fn drill(
        tool_number: u16,
        diameter_mm: f64,
        flute_length_mm: f64,
        spindle_rpm: f64,
        plunge_mm_min: f64,
    ) -> Self {
        Self {
            tool_number,
            kind: ToolKind::Drill,
            diameter_mm,
            flute_length_mm,
            corner_radius_mm: 0.0,
            spindle_rpm,
            feed_mm_min: plunge_mm_min,
            plunge_mm_min,
        }
    }

    /// Tool cutting radius in millimetres.
    pub fn radius_mm(&self) -> f64 {
        self.diameter_mm * 0.5
    }

    /// Override corner radius in millimetres (for bull-nose flat end mills).
    pub fn with_corner_radius_mm(mut self, corner_radius_mm: f64) -> Self {
        self.corner_radius_mm = corner_radius_mm;
        self
    }

    /// Override horizontal cutting feed rate in mm/min.
    pub fn with_feed_mm_min(mut self, feed_mm_min: f64) -> Self {
        self.feed_mm_min = feed_mm_min;
        self
    }

    /// Validate all tool geometric and cutting parameters upfront.
    pub fn validate(&self) -> Result<(), String> {
        if self.tool_number == 0 {
            return Err("ToolSpec `tool_number` must be >= 1".to_owned());
        }
        if !self.diameter_mm.is_finite() || self.diameter_mm <= 0.0 {
            return Err(format!(
                "ToolSpec `diameter_mm` must be finite and > 0 (got {})",
                self.diameter_mm
            ));
        }
        if !self.flute_length_mm.is_finite() || self.flute_length_mm <= 0.0 {
            return Err(format!(
                "ToolSpec `flute_length_mm` must be finite and > 0 (got {})",
                self.flute_length_mm
            ));
        }
        let max_corner = self.diameter_mm * 0.5 + 1e-9;
        if !self.corner_radius_mm.is_finite()
            || self.corner_radius_mm < 0.0
            || self.corner_radius_mm > max_corner
        {
            return Err(format!(
                "ToolSpec `corner_radius_mm` must be finite and in [0, diameter/2] (got {})",
                self.corner_radius_mm
            ));
        }
        if self.kind == ToolKind::BallEndMill
            && (self.corner_radius_mm - self.diameter_mm * 0.5).abs() > 1e-6
        {
            return Err(format!(
                "BallEndMill `corner_radius_mm` ({}) must equal `diameter_mm / 2` ({})",
                self.corner_radius_mm,
                self.diameter_mm * 0.5
            ));
        }
        if !self.spindle_rpm.is_finite() || self.spindle_rpm <= 0.0 {
            return Err(format!(
                "ToolSpec `spindle_rpm` must be finite and > 0 (got {})",
                self.spindle_rpm
            ));
        }
        if !self.feed_mm_min.is_finite() || self.feed_mm_min <= 0.0 {
            return Err(format!(
                "ToolSpec `feed_mm_min` must be finite and > 0 (got {})",
                self.feed_mm_min
            ));
        }
        if !self.plunge_mm_min.is_finite() || self.plunge_mm_min <= 0.0 {
            return Err(format!(
                "ToolSpec `plunge_mm_min` must be finite and > 0 (got {})",
                self.plunge_mm_min
            ));
        }
        Ok(())
    }
}

/// Rotary axis pairing convention for `Indexed5Axis` (`3+2`) work-plane positioning.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RotaryConvention {
    /// Trunnion / tilt-table `A` (about X) + `B` (about Y) rotary axes.
    #[default]
    #[serde(alias = "AB")]
    Ab,
    /// Head/table `B` (about Y) + `C` (about Z) rotary axes.
    #[serde(alias = "BC")]
    Bc,
}

/// Explicit local machining work-plane frame for `Indexed5Axis` operations.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CamWorkPlane {
    pub origin: [f64; 3],
    pub normal: [f64; 3],
    pub x_axis: [f64; 3],
}

impl CamWorkPlane {
    /// Construct a [`CamWorkPlane`] directly from origin, normal, and local X-axis arrays.
    pub fn new(origin: [f64; 3], normal: [f64; 3], x_axis: [f64; 3]) -> Self {
        Self {
            origin,
            normal,
            x_axis,
        }
    }

    /// Convert a [`Plane`] into a serializable [`CamWorkPlane`].
    pub fn from_plane(plane: Plane) -> Self {
        Self {
            origin: [plane.origin.x, plane.origin.y, plane.origin.z],
            normal: [plane.normal.x, plane.normal.y, plane.normal.z],
            x_axis: [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z],
        }
    }

    /// Validate that origin/axes are finite and non-degenerate, returning an orthonormal [`Plane`].
    pub fn to_plane(&self) -> Result<Plane, String> {
        for (label, v) in [
            ("origin", self.origin),
            ("normal", self.normal),
            ("x_axis", self.x_axis),
        ] {
            if !v.iter().all(|c| c.is_finite()) {
                return Err(format!("CamWorkPlane `{label}` contains non-finite values"));
            }
        }
        let normal = Vector3::new(self.normal[0], self.normal[1], self.normal[2]);
        if normal.length() <= 1e-12 {
            return Err("CamWorkPlane `normal` must be non-zero".to_owned());
        }
        let x_axis = Vector3::new(self.x_axis[0], self.x_axis[1], self.x_axis[2]);
        if x_axis.length() <= 1e-12 {
            return Err("CamWorkPlane `x_axis` must be non-zero".to_owned());
        }
        let n_unit = normal
            .normalized()
            .ok_or_else(|| "CamWorkPlane `normal` cannot be normalized".to_owned())?;
        let x_proj = x_axis - n_unit * x_axis.dot(n_unit);
        if x_proj.length() <= 1e-12 {
            return Err("CamWorkPlane `x_axis` must not be parallel to `normal`".to_owned());
        }
        Ok(Plane::new(
            Point3::new(self.origin[0], self.origin[1], self.origin[2]),
            normal,
            x_axis,
        ))
    }
}

/// Neutral CAM operation variants covering 2.5D, 3-axis scallop-bounded finishing, and 3+2 indexed 5-axis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CamOperation {
    /// Planar top-face clearing from `stock_z_top_mm` down to `target_z_mm`.
    Facing {
        stock_z_top_mm: f64,
        target_z_mm: f64,
        stepover_mm: f64,
        axial_depth_mm: f64,
    },
    /// 2.5D constant-Z closed pocket clearing targeting an exact B-Rep planar floor face.
    #[serde(rename = "pocket_25d")]
    Pocket25D {
        floor_face_id: u64,
        stepover_mm: f64,
        axial_depth_mm: f64,
        #[serde(default)]
        finish_allowance_mm: f64,
    },
    /// 2.5D perimeter contouring around a face outer loop or explicit edge chain.
    #[serde(rename = "contour_25d")]
    Contour25D {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile_face_id: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        edge_ids: Vec<u64>,
        depth_mm: f64,
        axial_depth_mm: f64,
        #[serde(default = "default_climb")]
        climb: bool,
    },
    /// Point-to-point drilling / peck-drilling cycle (`G81`/`G83`) targeting cylindrical hole faces.
    DrillCycle {
        hole_face_ids: Vec<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        peck_depth_mm: Option<f64>,
        retract_z_mm: f64,
    },
    /// 3-axis ball-end finishing with analytical curvature-compensated scallop height bound.
    #[serde(rename = "ball_end_3axis")]
    BallEnd3Axis {
        target_face_ids: Vec<u64>,
        target_scallop_mm: f64,
        step_along_mm: f64,
    },
    /// 3+2 indexed 5-axis positioning tilting the local work plane before executing `sub_operation`.
    #[serde(rename = "indexed_5axis")]
    Indexed5Axis {
        work_plane: CamWorkPlane,
        #[serde(default)]
        rotary_axes: RotaryConvention,
        sub_operation: Box<CamOperation>,
    },
}

fn default_climb() -> bool {
    true
}

impl CamOperation {
    /// Canonical short name for diagnostics and G-code comments.
    pub fn kind_label(&self) -> &'static str {
        match self {
            CamOperation::Facing { .. } => "facing",
            CamOperation::Pocket25D { .. } => "pocket_25d",
            CamOperation::Contour25D { .. } => "contour_25d",
            CamOperation::DrillCycle { .. } => "drill_cycle",
            CamOperation::BallEnd3Axis { .. } => "ball_end_3axis",
            CamOperation::Indexed5Axis { .. } => "indexed_5axis",
        }
    }

    /// Validate operation parameters (and compatibility with `tool`) upfront.
    pub fn validate(&self, tool: &ToolSpec) -> Result<(), String> {
        self.validate_depth(tool, 0)
    }

    fn validate_depth(&self, tool: &ToolSpec, nesting: usize) -> Result<(), String> {
        tool.validate()?;
        match self {
            CamOperation::Facing {
                stock_z_top_mm,
                target_z_mm,
                stepover_mm,
                axial_depth_mm,
            } => {
                if tool.kind != ToolKind::FlatEndMill {
                    return Err("Facing requires a `flat_end_mill` tool specification".to_owned());
                }
                if !stock_z_top_mm.is_finite() || !target_z_mm.is_finite() {
                    return Err("Facing Z bounds must be finite".to_owned());
                }
                if *stock_z_top_mm < *target_z_mm {
                    return Err(format!(
                        "Facing `stock_z_top_mm` ({stock_z_top_mm}) must be >= `target_z_mm` ({target_z_mm})"
                    ));
                }
                let flat_dia = (tool.diameter_mm - 2.0 * tool.corner_radius_mm).max(0.0);
                if flat_dia <= 1e-9 {
                    return Err(
                        "Facing requires a flat cutting bottom (`corner_radius_mm < diameter_mm / 2`)"
                            .to_owned(),
                    );
                }
                if !stepover_mm.is_finite() || *stepover_mm <= 0.0 || *stepover_mm > flat_dia {
                    return Err(format!(
                        "Facing `stepover_mm` ({stepover_mm}) must be in (0, flat_bottom_diameter={flat_dia}]"
                    ));
                }
                if !axial_depth_mm.is_finite() || *axial_depth_mm <= 0.0 {
                    return Err(format!(
                        "Facing `axial_depth_mm` must be finite and > 0 (got {axial_depth_mm})"
                    ));
                }
                Ok(())
            }
            CamOperation::Pocket25D {
                floor_face_id,
                stepover_mm,
                axial_depth_mm,
                finish_allowance_mm,
            } => {
                if tool.kind != ToolKind::FlatEndMill {
                    return Err(
                        "Pocket25D requires a `flat_end_mill` tool specification".to_owned()
                    );
                }
                if *floor_face_id == 0 {
                    return Err(
                        "Pocket25D `floor_face_id` must be a valid non-zero face ID".to_owned()
                    );
                }
                let flat_dia = (tool.diameter_mm - 2.0 * tool.corner_radius_mm).max(0.0);
                if flat_dia <= 1e-9 {
                    return Err(
                        "Pocket25D requires a flat cutting bottom (`corner_radius_mm < diameter_mm / 2`)"
                            .to_owned(),
                    );
                }
                if !stepover_mm.is_finite() || *stepover_mm <= 0.0 || *stepover_mm > flat_dia {
                    return Err(format!(
                        "Pocket25D `stepover_mm` ({stepover_mm}) must be in (0, flat_bottom_diameter={flat_dia}]"
                    ));
                }
                if !axial_depth_mm.is_finite() || *axial_depth_mm <= 0.0 {
                    return Err(format!(
                        "Pocket25D `axial_depth_mm` must be finite and > 0 (got {axial_depth_mm})"
                    ));
                }
                if !finish_allowance_mm.is_finite() || *finish_allowance_mm < 0.0 {
                    return Err(format!(
                        "Pocket25D `finish_allowance_mm` must be finite and >= 0 (got {finish_allowance_mm})"
                    ));
                }
                Ok(())
            }
            CamOperation::Contour25D {
                profile_face_id,
                edge_ids,
                depth_mm,
                axial_depth_mm,
                ..
            } => {
                if tool.kind != ToolKind::FlatEndMill {
                    return Err(
                        "Contour25D requires a `flat_end_mill` tool specification".to_owned()
                    );
                }
                if profile_face_id.is_none() && edge_ids.is_empty() {
                    return Err(
                        "Contour25D requires either `profile_face_id` or non-empty `edge_ids`"
                            .to_owned(),
                    );
                }
                if !depth_mm.is_finite() || *depth_mm <= 0.0 {
                    return Err(format!(
                        "Contour25D `depth_mm` must be finite and > 0 (got {depth_mm})"
                    ));
                }
                if !axial_depth_mm.is_finite() || *axial_depth_mm <= 0.0 {
                    return Err(format!(
                        "Contour25D `axial_depth_mm` must be finite and > 0 (got {axial_depth_mm})"
                    ));
                }
                Ok(())
            }
            CamOperation::DrillCycle {
                hole_face_ids,
                peck_depth_mm,
                retract_z_mm,
            } => {
                if tool.kind != ToolKind::Drill {
                    return Err("DrillCycle requires a `drill` tool specification".to_owned());
                }
                if hole_face_ids.is_empty() {
                    return Err("DrillCycle requires at least one hole face ID".to_owned());
                }
                if !retract_z_mm.is_finite() {
                    return Err("DrillCycle `retract_z_mm` must be finite".to_owned());
                }
                if let Some(peck) = peck_depth_mm
                    && (!peck.is_finite() || *peck <= 0.0)
                {
                    return Err(format!(
                        "DrillCycle `peck_depth_mm` must be finite and > 0 (got {peck})"
                    ));
                }
                Ok(())
            }
            CamOperation::BallEnd3Axis {
                target_face_ids,
                target_scallop_mm,
                step_along_mm,
            } => {
                if tool.kind != ToolKind::BallEndMill {
                    return Err(
                        "BallEnd3Axis requires a `ball_end_mill` tool specification".to_owned()
                    );
                }
                if target_face_ids.is_empty() {
                    return Err("BallEnd3Axis requires at least one target face ID".to_owned());
                }
                let radius = tool.radius_mm();
                if !target_scallop_mm.is_finite()
                    || *target_scallop_mm <= 0.0
                    || *target_scallop_mm >= radius
                {
                    return Err(format!(
                        "BallEnd3Axis `target_scallop_mm` ({target_scallop_mm}) must be in (0, tool_radius={radius})"
                    ));
                }
                if !step_along_mm.is_finite() || *step_along_mm <= 0.0 {
                    return Err(format!(
                        "BallEnd3Axis `step_along_mm` must be finite and > 0 (got {step_along_mm})"
                    ));
                }
                Ok(())
            }
            CamOperation::Indexed5Axis {
                work_plane,
                sub_operation,
                ..
            } => {
                if nesting > 0 {
                    return Err(
                        "nested `Indexed5Axis` operations are not supported; supply a 2.5D or 3-axis sub-operation"
                            .to_owned(),
                    );
                }
                work_plane.to_plane()?;
                sub_operation.validate_depth(tool, nesting + 1)
            }
        }
    }
}

/// Rotary table/head Euler angles in degrees for 3+2 indexed 5-axis positioning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RotaryAngles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c_deg: Option<f64>,
}

/// Individual cutter-location (CL) motion instruction inside a [`Toolpath`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolpathMove {
    /// Non-cutting rapid positioning (`G00`).
    Rapid { to: [f64; 3] },
    /// Linear feed interpolation (`G01`).
    Linear { to: [f64; 3], feed_mm_min: f64 },
    /// Planar XY circular interpolation (`G02` clockwise / `G03` counter-clockwise).
    Arc {
        to: [f64; 3],
        center_offset_ij: [f64; 2],
        clockwise: bool,
        feed_mm_min: f64,
    },
    /// Canned drilling or peck-drilling cycle (`G81` or `G83` + `G80`).
    Drill {
        xy: [f64; 2],
        z_bottom: f64,
        r_plane: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        peck_depth_mm: Option<f64>,
        feed_mm_min: f64,
    },
    /// Indexed 3+2 rotary positioning (`G00 A/B/C` + `G68.2` tilted work-plane definition).
    IndexWorkPlane {
        rotary: RotaryAngles,
        origin: [f64; 3],
        /// ZXZ Euler angles `(I, J, K)` in degrees for ISO 6983 `G68.2` tilted work-plane mode.
        euler_deg: [f64; 3],
    },
}

/// Quantitative gouge, scallop, and cycle-time verification report attached to every [`Toolpath`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CamVerificationSummary {
    pub gouge_count: usize,
    pub max_gouge_mm: f64,
    pub gouge_tolerance_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_measured_scallop_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_scallop_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computed_stepover_mm: Option<f64>,
    pub cutting_move_count: usize,
    pub total_cutting_length_mm: f64,
    pub estimated_cycle_time_sec: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexed_rotary_deg: Option<RotaryAngles>,
}

/// Output length unit carried on a [`Toolpath`] (`mm` or `in`).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CamUnit {
    #[default]
    #[serde(alias = "mm")]
    Millimetre,
    #[serde(alias = "in")]
    Inch,
}

impl From<Unit> for CamUnit {
    fn from(unit: Unit) -> Self {
        match unit {
            Unit::Inch => Self::Inch,
            Unit::Millimetre | Unit::Centimetre | Unit::Metre => Self::Millimetre,
        }
    }
}

/// Complete gouge-checked cutter-location toolpath ready for verification or RS-274 G-code export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Toolpath {
    pub id: String,
    pub name: String,
    pub body_id: String,
    pub tool: ToolSpec,
    pub operation: CamOperation,
    pub unit: CamUnit,
    pub safe_z_mm: f64,
    pub gouge_tolerance_mm: f64,
    pub moves: Vec<ToolpathMove>,
    pub verification: CamVerificationSummary,
}
