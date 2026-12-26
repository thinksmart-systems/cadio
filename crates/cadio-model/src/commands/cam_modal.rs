//! Typed command payloads for Track 4D multi-axis CAM (`doc.generate_toolpath`,
//! `doc.export_gcode`, `observe.cam_verify`) and conceptual modal CAE (`observe.modal_estimate`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cam::{CamOperation, DEFAULT_GOUGE_TOLERANCE_MM, DEFAULT_SAFE_Z_MM, ToolSpec};

/// Command ID for generating and persisting a gouge-checked CAM toolpath.
pub const GENERATE_TOOLPATH: &str = "doc.generate_toolpath";
/// Command ID for exporting a persisted CAM toolpath to pure-ASCII ISO 6983 RS-274 G-code.
pub const EXPORT_GCODE: &str = "doc.export_gcode";
/// Command ID for read-only gouge, scallop, and cycle-time CAM verification.
pub const OBSERVE_CAM_VERIFY: &str = "observe.cam_verify";
/// Command ID for read-only conceptual modal frequency & mode-shape analysis.
pub const OBSERVE_MODAL_ESTIMATE: &str = "observe.modal_estimate";

fn default_safe_z_mm() -> f64 {
    DEFAULT_SAFE_Z_MM
}

fn default_gouge_tolerance_mm() -> f64 {
    DEFAULT_GOUGE_TOLERANCE_MM
}

fn default_program_number() -> u16 {
    1
}

fn default_modal_modes() -> usize {
    6
}

/// Parameters for `doc.generate_toolpath`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GenerateToolpathParams {
    /// Target solid body feature ID; omit when the document has a single visible solid body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_id: Option<String>,
    /// Optional human-readable setup / operation name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Cutting tool specification (tool number, geometry, RPM, feed, plunge).
    pub tool: ToolSpec,
    /// Neutral multi-axis CAM operation.
    pub operation: CamOperation,
    /// Safe Z clearance plane above part/stock top in millimetres (default `10.0`).
    #[serde(default = "default_safe_z_mm")]
    pub safe_z_mm: f64,
    /// Maximum allowed B-Rep gouge penetration in millimetres (default `0.005`).
    #[serde(default = "default_gouge_tolerance_mm")]
    pub gouge_tolerance_mm: f64,
}

impl GenerateToolpathParams {
    /// Validate parameters independently of live body state.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(body) = &self.body_id
            && body.trim().is_empty()
        {
            return Err("generate_toolpath `body_id` must not be empty".to_owned());
        }
        if let Some(name) = &self.name
            && name.trim().is_empty()
        {
            return Err("generate_toolpath `name` must not be empty".to_owned());
        }
        if !self.safe_z_mm.is_finite() || self.safe_z_mm <= 0.0 {
            return Err(format!(
                "generate_toolpath `safe_z_mm` must be finite and > 0 (got {})",
                self.safe_z_mm
            ));
        }
        if !self.gouge_tolerance_mm.is_finite() || self.gouge_tolerance_mm <= 0.0 {
            return Err(format!(
                "generate_toolpath `gouge_tolerance_mm` must be finite and > 0 (got {})",
                self.gouge_tolerance_mm
            ));
        }
        self.operation.validate(&self.tool)
    }
}

/// Parameters for path-scoped `doc.export_gcode`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportGcodeParams {
    /// Optional toolpath feature ID(s) to emit in order; omit to emit all active toolpaths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub toolpath_ids: Vec<String>,
    /// Optional single toolpath feature ID convenience alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// ISO 6983 program number (`O0001`..`O9999`, default `1`).
    #[serde(default = "default_program_number")]
    pub program_number: u16,
    /// Optional output units override (`"mm"` -> `G21`, `"in"` -> `G20`); defaults to document unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Destination `.nc` / `.gcode` file path. Absent defaults beside the saved document with `.nc`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
}

impl ExportGcodeParams {
    pub fn validate(&self) -> Result<(), String> {
        if self.program_number == 0 || self.program_number > 9999 {
            return Err(format!(
                "export_gcode `program_number` must be in 1..=9999 (got {})",
                self.program_number
            ));
        }
        if let Some(id) = &self.id
            && id.trim().is_empty()
        {
            return Err("export_gcode `id` must not be empty".to_owned());
        }
        for tid in &self.toolpath_ids {
            if tid.trim().is_empty() {
                return Err("export_gcode `toolpath_ids` entries must not be empty".to_owned());
            }
        }
        if let Some(u) = &self.unit
            && !matches!(u.trim().to_ascii_lowercase().as_str(), "mm" | "in" | "inch")
        {
            return Err(format!(
                "export_gcode `unit` must be `mm` or `in` (got `{u}`)"
            ));
        }
        Ok(())
    }
}

/// Parameters for read-only `observe.cam_verify`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveCamVerifyParams {
    /// Optional toolpath feature ID; omit to verify all active toolpaths in the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Optional gouge tolerance override in millimetres for re-verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gouge_tolerance_mm: Option<f64>,
}

impl ObserveCamVerifyParams {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(id) = &self.id
            && id.trim().is_empty()
        {
            return Err("observe.cam_verify `id` must not be empty".to_owned());
        }
        if let Some(tol) = self.gouge_tolerance_mm
            && (!tol.is_finite() || tol <= 0.0)
        {
            return Err(format!(
                "observe.cam_verify `gouge_tolerance_mm` must be finite and > 0 (got {tol})"
            ));
        }
        Ok(())
    }
}

/// Isotropic material constants including mass density for conceptual modal CAE.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModalMaterialParam {
    /// Young's modulus `E` in MPa (`N / mm^2`).
    pub youngs_modulus_mpa: f64,
    /// Poisson's ratio `nu` in `[0.0, 0.5)`.
    pub poisson_ratio: f64,
    /// Mass density `rho` in `kg / m^3` (must be finite and strictly positive).
    pub density_kg_m3: f64,
}

/// Parameters for read-only `observe.modal_estimate`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveModalEstimateParams {
    /// Target single solid body feature ID (optional when exactly one visible body exists).
    #[serde(default, alias = "id", skip_serializing_if = "Option::is_none")]
    pub body_id: Option<String>,
    /// B-Rep `FaceId` values whose nodes are fixed (`u_x = u_y = u_z = 0`).
    #[serde(default)]
    pub fixed_faces: Vec<u64>,
    /// Number of lowest natural frequency modes to extract (`>= 1`, default `6`).
    #[serde(default = "default_modal_modes")]
    pub num_modes: usize,
    /// Optional isotropic material (defaults to 6061-T6 aluminum: E=68900 MPa, nu=0.33, rho=2700 kg/m^3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<ModalMaterialParam>,
    /// Optional target tetrahedral edge length in mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_size_mm: Option<f64>,
    /// Optional target element count across the body's shortest bounding-box axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_elements_per_axis: Option<usize>,
    /// Include normalized nodal mode-shape vectors in the response (default `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_mode_shapes: Option<bool>,
}
