//! Typed fluent Rust DSL builders for multi-axis CAM toolpath setups (`CamSetup`, `CamDesignError`).
//!
//! Covers all 6 neutral CAM operations (`Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`,
//! `BallEnd3Axis`, `Indexed5Axis`), validates tool and operation parameters upfront before lowering,
//! and lowers directly into portable `.cadio` `doc.generate_toolpath` records.

use std::fmt;

use cadio_model::commands::{GENERATE_TOOLPATH, GenerateToolpathParams};
use cadio_model::{
    CamOperation, CamWorkPlane, DEFAULT_GOUGE_TOLERANCE_MM, DEFAULT_SAFE_Z_MM, RotaryConvention,
    ToolSpec,
};

use crate::part::Part;

/// Typed error returned when a CAM DSL setup fails upfront validation before lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CamDesignError {
    pub feature: String,
    pub parameter: String,
    pub message: String,
}

impl CamDesignError {
    pub fn new(
        feature: impl Into<String>,
        parameter: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            feature: feature.into(),
            parameter: parameter.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for CamDesignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "CAM feature `{}` parameter `{}`: {}",
            self.feature, self.parameter, self.message
        )
    }
}

impl std::error::Error for CamDesignError {}

/// Fluent typed CAM toolpath setup builder that lowers to `doc.generate_toolpath`.
#[derive(Clone, Debug, PartialEq)]
pub struct CamSetup {
    pub body_id: Option<String>,
    pub name: Option<String>,
    pub tool: ToolSpec,
    pub operation: CamOperation,
    pub safe_z_mm: f64,
    pub gouge_tolerance_mm: f64,
}

impl CamSetup {
    /// Planar top-face clearing from `stock_z_top_mm` down to `target_z_mm`.
    pub fn facing(
        tool: ToolSpec,
        stock_z_top_mm: f64,
        target_z_mm: f64,
        stepover_mm: f64,
        axial_depth_mm: f64,
    ) -> Self {
        Self {
            body_id: None,
            name: None,
            tool,
            operation: CamOperation::Facing {
                stock_z_top_mm,
                target_z_mm,
                stepover_mm,
                axial_depth_mm,
            },
            safe_z_mm: DEFAULT_SAFE_Z_MM,
            gouge_tolerance_mm: DEFAULT_GOUGE_TOLERANCE_MM,
        }
    }

    /// 2.5D closed pocket clearing targeting planar B-Rep `floor_face_id`.
    pub fn pocket_25d(
        tool: ToolSpec,
        floor_face_id: u64,
        stepover_mm: f64,
        axial_depth_mm: f64,
        finish_allowance_mm: f64,
    ) -> Self {
        Self {
            body_id: None,
            name: None,
            tool,
            operation: CamOperation::Pocket25D {
                floor_face_id,
                stepover_mm,
                axial_depth_mm,
                finish_allowance_mm,
            },
            safe_z_mm: DEFAULT_SAFE_Z_MM,
            gouge_tolerance_mm: DEFAULT_GOUGE_TOLERANCE_MM,
        }
    }

    /// 2.5D perimeter contouring around a face's outer B-Rep boundary loop.
    pub fn contour_25d(
        tool: ToolSpec,
        profile_face_id: u64,
        depth_mm: f64,
        axial_depth_mm: f64,
        climb: bool,
    ) -> Self {
        Self {
            body_id: None,
            name: None,
            tool,
            operation: CamOperation::Contour25D {
                profile_face_id: Some(profile_face_id),
                edge_ids: Vec::new(),
                depth_mm,
                axial_depth_mm,
                climb,
            },
            safe_z_mm: DEFAULT_SAFE_Z_MM,
            gouge_tolerance_mm: DEFAULT_GOUGE_TOLERANCE_MM,
        }
    }

    /// 2.5D perimeter contouring along an explicit closed chain of B-Rep edge IDs.
    pub fn contour_edges_25d(
        tool: ToolSpec,
        edge_ids: Vec<u64>,
        depth_mm: f64,
        axial_depth_mm: f64,
        climb: bool,
    ) -> Self {
        Self {
            body_id: None,
            name: None,
            tool,
            operation: CamOperation::Contour25D {
                profile_face_id: None,
                edge_ids,
                depth_mm,
                axial_depth_mm,
                climb,
            },
            safe_z_mm: DEFAULT_SAFE_Z_MM,
            gouge_tolerance_mm: DEFAULT_GOUGE_TOLERANCE_MM,
        }
    }

    /// Point-to-point drilling / peck-drilling cycle targeting cylindrical hole face IDs.
    pub fn drill_cycle(
        tool: ToolSpec,
        hole_face_ids: Vec<u64>,
        peck_depth_mm: Option<f64>,
        retract_z_mm: f64,
    ) -> Self {
        Self {
            body_id: None,
            name: None,
            tool,
            operation: CamOperation::DrillCycle {
                hole_face_ids,
                peck_depth_mm,
                retract_z_mm,
            },
            safe_z_mm: DEFAULT_SAFE_Z_MM,
            gouge_tolerance_mm: DEFAULT_GOUGE_TOLERANCE_MM,
        }
    }

    /// 3-axis ball-end finishing with closed-form curvature-compensated scallop bound.
    pub fn ball_end_3axis(
        tool: ToolSpec,
        target_face_ids: Vec<u64>,
        target_scallop_mm: f64,
        step_along_mm: f64,
    ) -> Self {
        Self {
            body_id: None,
            name: None,
            tool,
            operation: CamOperation::BallEnd3Axis {
                target_face_ids,
                target_scallop_mm,
                step_along_mm,
            },
            safe_z_mm: DEFAULT_SAFE_Z_MM,
            gouge_tolerance_mm: DEFAULT_GOUGE_TOLERANCE_MM,
        }
    }

    /// 3+2 indexed 5-axis positioning tilting `work_plane` before executing `sub_setup`.
    pub fn indexed_5axis(
        work_plane: CamWorkPlane,
        rotary_axes: RotaryConvention,
        sub_setup: CamSetup,
    ) -> Self {
        Self {
            body_id: sub_setup.body_id,
            name: sub_setup.name,
            tool: sub_setup.tool,
            operation: CamOperation::Indexed5Axis {
                work_plane,
                rotary_axes,
                sub_operation: Box::new(sub_setup.operation),
            },
            safe_z_mm: sub_setup.safe_z_mm,
            gouge_tolerance_mm: sub_setup.gouge_tolerance_mm,
        }
    }

    /// Attach a human-readable display name to this CAM setup.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Target a specific body feature ID within the part/document.
    pub fn on_body(mut self, body_id: impl Into<String>) -> Self {
        self.body_id = Some(body_id.into());
        self
    }

    /// Override safe Z clearance height in millimetres.
    pub fn safe_z_mm(mut self, z: f64) -> Self {
        self.safe_z_mm = z;
        self
    }

    /// Override B-Rep gouge verification tolerance in millimetres.
    pub fn gouge_tolerance_mm(mut self, tol: f64) -> Self {
        self.gouge_tolerance_mm = tol;
        self
    }

    /// Validate all tool and operation parameters upfront, naming the offending feature and field.
    pub fn validate(&self, feature_id: &str) -> Result<(), CamDesignError> {
        let params = GenerateToolpathParams {
            body_id: self.body_id.clone(),
            name: self.name.clone(),
            tool: self.tool.clone(),
            operation: self.operation.clone(),
            safe_z_mm: self.safe_z_mm,
            gouge_tolerance_mm: self.gouge_tolerance_mm,
        };
        params.validate().map_err(|msg| {
            let param = infer_parameter_name(&msg);
            CamDesignError::new(feature_id, param, msg)
        })
    }

    /// Convert into validated [`GenerateToolpathParams`].
    pub fn to_params(&self, feature_id: &str) -> Result<GenerateToolpathParams, CamDesignError> {
        self.validate(feature_id)?;
        Ok(GenerateToolpathParams {
            body_id: self.body_id.clone(),
            name: self.name.clone(),
            tool: self.tool.clone(),
            operation: self.operation.clone(),
            safe_z_mm: self.safe_z_mm,
            gouge_tolerance_mm: self.gouge_tolerance_mm,
        })
    }
}

fn infer_parameter_name(message: &str) -> String {
    if let Some(start) = message.find('`')
        && let Some(end) = message[start + 1..].find('`')
    {
        return message[start + 1..start + 1 + end].to_owned();
    }
    "operation".to_owned()
}

impl Part {
    /// Attach a validated multi-axis CAM toolpath setup to this part, refusing invalid parameters upfront.
    #[track_caller]
    pub fn try_cam_toolpath(self, id: &str, mut setup: CamSetup) -> Result<Self, CamDesignError> {
        if let Some(body) = setup.body_id.take() {
            setup.body_id = Some(self.resolve_qualified(&body));
        }
        let params = setup.to_params(id)?;
        let value = serde_json::to_value(&params)
            .map_err(|e| CamDesignError::new(id, "params", e.to_string()))?;
        self.push_sketch3d_record(id, GENERATE_TOOLPATH, value, None)
            .map_err(|e| CamDesignError::new(id, "id", e.to_string()))
    }

    /// Attach a multi-axis CAM toolpath setup to this part (panics with typed diagnostic if invalid).
    #[track_caller]
    pub fn cam_toolpath(self, id: &str, setup: CamSetup) -> Self {
        self.try_cam_toolpath(id, setup)
            .unwrap_or_else(|e| panic!("{e}"))
    }
}
