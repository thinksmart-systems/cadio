//! Typed command payloads for Wave 4B Vertical Manufacturing Workbenches:
//! - Mold & Castings (`doc.mold_shrinkage`, `doc.mold_split`, `observe.draft_analysis`)
//! - `Sketch3D`-based Piping & Wire Routing (`doc.create_pipe_route`, `doc.create_wire_harness`,
//!   `doc.add_routing_fitting`, `observe.routing_bom`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::mold::{
    MoldBlockSpec, MoldSplitSpec, ShrinkageSpec, default_min_draft_angle_deg,
    default_pull_direction, validate_min_draft_angle, validate_pull_direction,
};
use crate::routing::{FittingSpec, HarnessSpec, PipeSpec};

/// Parameters for `doc.mold_shrinkage` (isotropic or anisotropic thermal shrinkage scaling).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoldShrinkageParams {
    /// Target solid feature ID to scale.
    pub id: String,
    /// Isotropic or anisotropic thermal shrinkage percentages.
    pub shrinkage: ShrinkageSpec,
    /// Optional scaling origin `[x, y, z]` in millimetres (defaults to body centroid).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f64; 3]>,
    /// Optional display name for the scaled solid feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl MoldShrinkageParams {
    /// Validate shrinkage command parameters upfront.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("mold_shrinkage `id` must not be empty".to_owned());
        }
        self.shrinkage.validate()?;
        if let Some(origin) = self.origin
            && origin.iter().any(|v| !v.is_finite())
        {
            return Err("mold_shrinkage `origin` coordinates must be finite".to_owned());
        }
        if let Some(name) = &self.name
            && name.trim().is_empty()
        {
            return Err("mold_shrinkage `name` must not be blank".to_owned());
        }
        Ok(())
    }
}

/// Parameters for `doc.mold_split` (watertight core/cavity mold-block split via `general_fuse`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoldSplitParams {
    /// Target solid part feature ID to split out of the mold block.
    pub id: String,
    /// Straight-pull mold opening direction (default `[0, 0, 1]`).
    #[serde(default = "default_pull_direction")]
    pub pull_direction: [f64; 3],
    /// Minimum draft angle threshold in degrees, strictly in `(0, 89)` (default `1.0`).
    #[serde(default = "default_min_draft_angle_deg")]
    pub min_draft_angle_deg: f64,
    /// Optional thermal shrinkage applied prior to splitting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shrinkage: Option<ShrinkageSpec>,
    /// Optional scaling origin for shrinkage compensation (defaults to body centroid).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shrinkage_origin: Option<[f64; 3]>,
    /// Enclosing mold-block padding or explicit world-space bounds.
    pub block: MoldBlockSpec,
    /// Optional explicit parting plane offset along `pull_direction`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parting_plane_z: Option<f64>,
    /// Optional explicit feature ID for the created core solid (used by Rust DSL replay).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core_id: Option<String>,
    /// Optional explicit feature ID for the created cavity solid (used by Rust DSL replay).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cavity_id: Option<String>,
    /// Optional display name for the created core half.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core_name: Option<String>,
    /// Optional display name for the created cavity half.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cavity_name: Option<String>,
}

impl MoldSplitParams {
    /// Convert validated command parameters into a kernel [`MoldSplitSpec`].
    pub fn to_spec(&self) -> Result<MoldSplitSpec, String> {
        self.validate()?;
        Ok(MoldSplitSpec {
            pull_direction: self.pull_direction,
            min_draft_angle_deg: self.min_draft_angle_deg,
            shrinkage: self.shrinkage,
            shrinkage_origin: self.shrinkage_origin,
            block: self.block,
            parting_plane_z: self.parting_plane_z,
        })
    }

    /// Validate mold-split command parameters upfront.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("mold_split `id` must not be empty".to_owned());
        }
        validate_pull_direction(self.pull_direction)?;
        validate_min_draft_angle(self.min_draft_angle_deg)?;
        if let Some(s) = &self.shrinkage {
            s.validate()?;
        }
        if let Some(origin) = self.shrinkage_origin
            && origin.iter().any(|v| !v.is_finite())
        {
            return Err("mold_split `shrinkage_origin` coordinates must be finite".to_owned());
        }
        self.block.validate()?;
        if let Some(z) = self.parting_plane_z
            && !z.is_finite()
        {
            return Err(format!(
                "mold_split `parting_plane_z` must be finite, got {z}"
            ));
        }
        if let Some(cid) = &self.core_id
            && cid.trim().is_empty()
        {
            return Err("mold_split `core_id` must not be blank".to_owned());
        }
        if let Some(cid) = &self.cavity_id
            && cid.trim().is_empty()
        {
            return Err("mold_split `cavity_id` must not be blank".to_owned());
        }
        if let (Some(a), Some(b)) = (&self.core_id, &self.cavity_id)
            && a == b
        {
            return Err(format!(
                "mold_split `core_id` and `cavity_id` must be distinct, got `{a}`"
            ));
        }
        Ok(())
    }
}

/// Parameters for read-only `observe.draft_analysis` inspection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveDraftAnalysisParams {
    /// Target solid feature ID; omit to inspect the selected or latest active solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Straight-pull mold opening direction (default `[0, 0, 1]`).
    #[serde(default = "default_pull_direction")]
    pub pull_direction: [f64; 3],
    /// Minimum required draft angle threshold in degrees, strictly in `(0, 89)` (default `1.0`).
    #[serde(default = "default_min_draft_angle_deg")]
    pub min_draft_angle_deg: f64,
}

impl Default for ObserveDraftAnalysisParams {
    fn default() -> Self {
        Self {
            id: None,
            pull_direction: default_pull_direction(),
            min_draft_angle_deg: default_min_draft_angle_deg(),
        }
    }
}

impl ObserveDraftAnalysisParams {
    /// Validate observation parameters upfront.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(id) = &self.id
            && id.trim().is_empty()
        {
            return Err("observe.draft_analysis `id` must not be blank".to_owned());
        }
        validate_pull_direction(self.pull_direction)?;
        validate_min_draft_angle(self.min_draft_angle_deg)?;
        Ok(())
    }
}

/// Parameters for `doc.create_pipe_route` (`Sketch3D`-driven hollow pipe spool).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePipeRouteParams {
    /// Solved `Sketch3D` feature ID providing the 3D pipe centerline.
    pub sketch_3d: String,
    /// Pipe diameter, wall thickness, and minimum bend-radius specification.
    pub spec: PipeSpec,
    /// Optional display name for the created pipe spool feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl CreatePipeRouteParams {
    /// Validate pipe-route command parameters upfront.
    pub fn validate(&self) -> Result<(), String> {
        if self.sketch_3d.trim().is_empty() {
            return Err("create_pipe_route `sketch_3d` must not be empty".to_owned());
        }
        self.spec.validate()?;
        if let Some(name) = &self.name
            && name.trim().is_empty()
        {
            return Err("create_pipe_route `name` must not be blank".to_owned());
        }
        Ok(())
    }
}

/// Parameters for `doc.create_wire_harness` (`Sketch3D`-driven multi-conductor wire harness).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateWireHarnessParams {
    /// Solved `Sketch3D` feature ID providing the 3D harness centerline.
    pub sketch_3d: String,
    /// Constituent wire list, jacket wall thickness, and minimum bend-radius specification.
    pub spec: HarnessSpec,
    /// Optional display name for the created wire harness feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl CreateWireHarnessParams {
    /// Validate wire-harness command parameters upfront.
    pub fn validate(&self) -> Result<(), String> {
        if self.sketch_3d.trim().is_empty() {
            return Err("create_wire_harness `sketch_3d` must not be empty".to_owned());
        }
        self.spec.validate()?;
        if let Some(name) = &self.name
            && name.trim().is_empty()
        {
            return Err("create_wire_harness `name` must not be blank".to_owned());
        }
        Ok(())
    }
}

/// Parameters for `doc.add_routing_fitting` (closed validated `Elbow`, `Tee`, or `Flange` body).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddRoutingFittingParams {
    /// Optional `Sketch3D` feature ID to derive the fitting's junction origin and tangents from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch_3d: Option<String>,
    /// Optional point ID inside `sketch_3d` identifying the junction vertex (defaults to first junction or end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point_id: Option<usize>,
    /// Explicit junction origin `[x, y, z]` in millimetres (required when `sketch_3d` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f64; 3]>,
    /// Explicit incoming flow/axis tangent direction `[dx, dy, dz]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tangent_in: Option<[f64; 3]>,
    /// Explicit outgoing/branch tangent direction `[dx, dy, dz]` (used by `Elbow` and `Tee`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tangent_out: Option<[f64; 3]>,
    /// Parametric standard fitting geometry (`Elbow`, `Tee`, or `Flange`).
    pub fitting: FittingSpec,
    /// Optional display name for the created fitting feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl AddRoutingFittingParams {
    /// Validate fitting placement and geometry parameters upfront.
    pub fn validate(&self) -> Result<(), String> {
        self.fitting.validate()?;
        if self.sketch_3d.is_none() && self.origin.is_none() {
            return Err(
                "add_routing_fitting requires either `sketch_3d` or explicit `origin`".to_owned(),
            );
        }
        if let Some(sk) = &self.sketch_3d
            && sk.trim().is_empty()
        {
            return Err("add_routing_fitting `sketch_3d` must not be blank".to_owned());
        }
        if let Some(o) = self.origin
            && o.iter().any(|v| !v.is_finite())
        {
            return Err("add_routing_fitting `origin` coordinates must be finite".to_owned());
        }
        for (label, dir) in [
            ("tangent_in", self.tangent_in),
            ("tangent_out", self.tangent_out),
        ] {
            if let Some(d) = dir {
                if d.iter().any(|v| !v.is_finite()) {
                    return Err(format!(
                        "add_routing_fitting `{label}` coordinates must be finite"
                    ));
                }
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if !len.is_finite() || len <= 1e-12 {
                    return Err(format!("add_routing_fitting `{label}` must be non-zero"));
                }
            }
        }
        if let Some(name) = &self.name
            && name.trim().is_empty()
        {
            return Err("add_routing_fitting `name` must not be blank".to_owned());
        }
        Ok(())
    }
}

/// Parameters for read-only `observe.routing_bom` cut-list BOM and clash/bend verification.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveRoutingBomParams {
    /// Optional filter of specific routing feature IDs (empty includes all active pipes, fittings, and harnesses).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub route_ids: Vec<String>,
    /// Optional explicit obstacle solid feature IDs to check for pairwise clashes against routing bodies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstacle_ids: Vec<String>,
    /// When true, automatically include all non-routing active solid features as clash obstacles.
    #[serde(default)]
    pub include_scene_obstacles: bool,
}

impl ObserveRoutingBomParams {
    /// Validate observation filter parameters upfront.
    pub fn validate(&self) -> Result<(), String> {
        for id in &self.route_ids {
            if id.trim().is_empty() {
                return Err("observe.routing_bom `route_ids` entries must not be blank".to_owned());
            }
        }
        for id in &self.obstacle_ids {
            if id.trim().is_empty() {
                return Err(
                    "observe.routing_bom `obstacle_ids` entries must not be blank".to_owned(),
                );
            }
        }
        Ok(())
    }
}
