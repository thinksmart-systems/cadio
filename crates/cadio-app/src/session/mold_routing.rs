//! Session operations and read-only observations for Wave 4B Vertical Manufacturing Workbenches:
//! - Mold & Castings (`doc.mold_shrinkage`, `doc.mold_split`, read-only `observe.draft_analysis`)
//! - `Sketch3D`-based Piping & Wire Routing (`doc.create_pipe_route`, `doc.create_wire_harness`,
//!   `doc.add_routing_fitting`, read-only `observe.routing_bom`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cadio_kernel::mass;
use cadio_kernel::mold::{analyze_draft_undercuts, apply_shrinkage, split_mold_block};
use cadio_kernel::routing::{
    FittingEntry, HarnessEntry, JunctionFrame, ObstacleEntry, PipeRouteEntry, build_fitting_body,
    build_pipe_route, build_wire_harness, verify_routing_bom,
};
use cadio_model::commands::{
    ADD_ROUTING_FITTING, AddRoutingFittingParams, CREATE_PIPE_ROUTE, CREATE_WIRE_HARNESS,
    CreatePipeRouteParams, CreateWireHarnessParams, MOLD_SHRINKAGE, MOLD_SPLIT,
    MoldShrinkageParams, MoldSplitParams, OBSERVE_DRAFT_ANALYSIS, OBSERVE_ROUTING_BOM,
    ObserveDraftAnalysisParams, ObserveRoutingBomParams, validate_record,
};
use cadio_model::{
    Body, BodyKind, FaceDraftEntry, Point3, RoutingBomReport, Tolerance, Vector3,
    validate_pull_direction,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::super::{Feature, Placement, Recipe, Session, Source};

/// Typed reply returned by `doc.mold_shrinkage`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoldShrinkageResult {
    pub id: String,
    pub source_id: String,
    pub scale_factors: [f64; 3],
    pub volume_before: f64,
    pub volume_after: f64,
    pub volume_ratio: f64,
    pub expected_volume_ratio: f64,
}

/// Typed reply returned by `doc.mold_split`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoldSplitResult {
    /// First created feature ID (`core_id`).
    pub id: String,
    pub source_id: String,
    pub core_id: String,
    pub cavity_id: String,
    pub core_volume: f64,
    pub cavity_volume: f64,
    pub part_scaled_volume: f64,
    pub mold_block_volume: f64,
    pub volume_conservation_error: f64,
    pub volume_conservation_relative_error: f64,
    pub parting_loop_segment_count: usize,
    pub undercut_count: usize,
}

/// Read-only pull-direction draft-angle and undercut report returned by `observe.draft_analysis`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftAnalysisObservation {
    pub id: String,
    pub pull_direction: [f64; 3],
    pub min_draft_angle_deg: f64,
    pub faces: BTreeMap<u64, FaceDraftEntry>,
    pub undercut_face_ids: Vec<u64>,
    pub positive_draft_count: usize,
    pub insufficient_draft_count: usize,
    pub zero_draft_count: usize,
    pub undercut_count: usize,
}

/// Typed reply returned by `doc.create_pipe_route`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PipeRouteCreatedResult {
    pub id: String,
    pub sketch_3d_id: String,
    pub straight_length_mm: f64,
    pub bend_length_mm: f64,
    pub spline_length_mm: f64,
    pub total_length_mm: f64,
    pub bend_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_measured_bend_radius_mm: Option<f64>,
    pub volume_mm3: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
}

/// Typed reply returned by `doc.create_wire_harness`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WireHarnessCreatedResult {
    pub id: String,
    pub sketch_3d_id: String,
    pub centerline_length_mm: f64,
    pub bundle_outer_diameter_mm: f64,
    pub jacket_thickness_mm: f64,
    pub wire_count: usize,
    pub volume_mm3: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
}

/// Typed reply returned by `doc.add_routing_fitting`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutingFittingCreatedResult {
    pub id: String,
    pub kind: String,
    pub nominal_size_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_size_mm: Option<f64>,
    pub volume_mm3: f64,
}

impl Session {
    /// Apply isotropic or anisotropic thermal shrinkage scaling (`doc.mold_shrinkage`) atomically.
    pub fn mold_shrinkage(
        &mut self,
        params: &MoldShrinkageParams,
    ) -> Result<MoldShrinkageResult, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(MOLD_SHRINKAGE, &params_value)?;

        let (source_id, placed_body) =
            self.resolve_solid_world_body(&params.id, "mold_shrinkage")?;
        let origin = params.origin.map(|o| Point3::new(o[0], o[1], o[2]));
        let res = apply_shrinkage(&placed_body, params.shrinkage, origin, Tolerance::default())
            .map_err(|e| e.to_string())?;

        self.checkpoint();
        let id = self.take_id();
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Shrinkage ({source_id})"));
        self.push_world_solid_feature(
            id.clone(),
            name,
            Recipe::new(MOLD_SHRINKAGE, params_value),
            res.body,
        );
        self.invalidate_caches();

        Ok(MoldShrinkageResult {
            id,
            source_id,
            scale_factors: res.scale_factors,
            volume_before: res.volume_before,
            volume_after: res.volume_after,
            volume_ratio: res.volume_ratio,
            expected_volume_ratio: res.expected_volume_ratio,
        })
    }

    /// Split an enclosing mold block into watertight core and cavity solids (`doc.mold_split`)
    /// atomically in one undoable step.
    pub fn mold_split(&mut self, params: &MoldSplitParams) -> Result<MoldSplitResult, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(MOLD_SPLIT, &params_value)?;
        let spec = params.to_spec()?;

        // Check explicit core/cavity IDs for collisions upfront before running kernel split.
        if let Some(cid) = &params.core_id
            && self.document_feature(cid).is_some()
        {
            return Err(format!("mold_split `core_id` `{cid}` already exists"));
        }
        if let Some(cid) = &params.cavity_id
            && self.document_feature(cid).is_some()
        {
            return Err(format!("mold_split `cavity_id` `{cid}` already exists"));
        }

        let (source_id, placed_body) = self.resolve_solid_world_body(&params.id, "mold_split")?;
        let res = split_mold_block(&placed_body, &spec, Tolerance::default())
            .map_err(|e| e.to_string())?;

        let parting_loop_segment_count: usize =
            res.parting_loops.iter().map(|lp| lp.segments.len()).sum();
        let rel_err = if res.mold_block_volume > 0.0 {
            res.volume_conservation_error / res.mold_block_volume
        } else {
            0.0
        };

        self.checkpoint();
        let mut reserved: BTreeSet<String> = BTreeSet::new();
        if let Some(cid) = &params.core_id {
            reserved.insert(cid.clone());
        }
        if let Some(cid) = &params.cavity_id {
            reserved.insert(cid.clone());
        }
        let mut alloc_unique_id = |sess: &mut Self| -> String {
            loop {
                let candidate = sess.take_id();
                if !reserved.contains(&candidate) && sess.document_feature(&candidate).is_none() {
                    reserved.insert(candidate.clone());
                    return candidate;
                }
            }
        };
        let core_id = match &params.core_id {
            Some(cid) => cid.clone(),
            None => alloc_unique_id(self),
        };
        let cavity_id = match &params.cavity_id {
            Some(cid) => cid.clone(),
            None => alloc_unique_id(self),
        };
        let core_name = params
            .core_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Mold Core ({source_id})"));
        let cavity_name = params
            .cavity_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Mold Cavity ({source_id})"));

        self.push_world_solid_feature(
            core_id.clone(),
            core_name,
            Recipe::new(MOLD_SPLIT, params_value.clone()),
            res.core_body,
        );
        self.push_world_solid_feature(
            cavity_id.clone(),
            cavity_name,
            Recipe::new(MOLD_SPLIT, params_value),
            res.cavity_body,
        );
        self.invalidate_caches();

        Ok(MoldSplitResult {
            id: core_id.clone(),
            source_id,
            core_id,
            cavity_id,
            core_volume: res.core_volume,
            cavity_volume: res.cavity_volume,
            part_scaled_volume: res.part_scaled_volume,
            mold_block_volume: res.mold_block_volume,
            volume_conservation_error: res.volume_conservation_error,
            volume_conservation_relative_error: rel_err,
            parting_loop_segment_count,
            undercut_count: res.draft_report.undercut_count,
        })
    }

    /// Read-only pull-direction draft-angle and undercut analysis (`observe.draft_analysis`).
    ///
    /// Never mutates document state, revision, undo/redo stacks, or dirty flags.
    pub fn observe_draft_analysis(
        &self,
        params: &ObserveDraftAnalysisParams,
    ) -> Result<DraftAnalysisObservation, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(OBSERVE_DRAFT_ANALYSIS, &params_value)?;

        let (target_id, body) = match params.id.as_deref() {
            Some(raw) => self.resolve_solid_world_body(raw, "observe.draft_analysis")?,
            None => self.resolve_default_solid_world_body("observe.draft_analysis")?,
        };
        let pull_arr = validate_pull_direction(params.pull_direction)?;
        let pull = Vector3::new(pull_arr[0], pull_arr[1], pull_arr[2]);
        let report = analyze_draft_undercuts(
            &body,
            pull,
            params.min_draft_angle_deg,
            Tolerance::default(),
        )
        .map_err(|e| e.to_string())?;

        Ok(DraftAnalysisObservation {
            id: target_id,
            pull_direction: report.pull_direction,
            min_draft_angle_deg: report.min_draft_angle_deg,
            faces: report.faces,
            undercut_face_ids: report.undercut_face_ids,
            positive_draft_count: report.positive_draft_count,
            insufficient_draft_count: report.insufficient_draft_count,
            zero_draft_count: report.zero_draft_count,
            undercut_count: report.undercut_count,
        })
    }

    /// Create a `Sketch3D`-driven hollow pipe spool (`doc.create_pipe_route`) atomically.
    pub fn create_pipe_route(
        &mut self,
        params: &CreatePipeRouteParams,
    ) -> Result<PipeRouteCreatedResult, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(CREATE_PIPE_ROUTE, &params_value)?;

        let sketch_id = self.resolve_active_sketch3d_id(&params.sketch_3d)?;
        let sketch = self
            .document
            .sketches_3d
            .get(&sketch_id)
            .ok_or_else(|| format!("unknown 3D sketch `{sketch_id}`"))?
            .clone();
        let preview_id = self
            .expected_id
            .clone()
            .unwrap_or_else(|| format!("f{}", self.document.next_feature));
        let res = build_pipe_route(&preview_id, &sketch, &params.spec, Tolerance::default())
            .map_err(|e| e.to_string())?;

        self.checkpoint();
        let id = self.take_id();
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Pipe Route {id}"));
        self.push_world_solid_feature(
            id.clone(),
            name,
            Recipe::new(CREATE_PIPE_ROUTE, params_value).with_routing_sketch(sketch),
            res.body,
        );
        self.invalidate_caches();

        Ok(PipeRouteCreatedResult {
            id,
            sketch_3d_id: sketch_id,
            straight_length_mm: res.spine.straight_length_mm,
            bend_length_mm: res.spine.bend_length_mm,
            spline_length_mm: res.spine.spline_length_mm,
            total_length_mm: res.spine.total_length_mm,
            bend_count: res.spine.bend_count,
            min_measured_bend_radius_mm: res.spine.min_measured_bend_radius_mm,
            volume_mm3: res.volume_mm3,
            mass_kg: res.mass_kg,
        })
    }

    /// Create a `Sketch3D`-driven multi-conductor wire harness (`doc.create_wire_harness`) atomically.
    pub fn create_wire_harness(
        &mut self,
        params: &CreateWireHarnessParams,
    ) -> Result<WireHarnessCreatedResult, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(CREATE_WIRE_HARNESS, &params_value)?;

        let sketch_id = self.resolve_active_sketch3d_id(&params.sketch_3d)?;
        let sketch = self
            .document
            .sketches_3d
            .get(&sketch_id)
            .ok_or_else(|| format!("unknown 3D sketch `{sketch_id}`"))?
            .clone();
        let preview_id = self
            .expected_id
            .clone()
            .unwrap_or_else(|| format!("f{}", self.document.next_feature));
        let res = build_wire_harness(&preview_id, &sketch, &params.spec, Tolerance::default())
            .map_err(|e| e.to_string())?;

        self.checkpoint();
        let id = self.take_id();
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Wire Harness {id}"));
        self.push_world_solid_feature(
            id.clone(),
            name,
            Recipe::new(CREATE_WIRE_HARNESS, params_value).with_routing_sketch(sketch),
            res.body,
        );
        self.invalidate_caches();

        Ok(WireHarnessCreatedResult {
            id,
            sketch_3d_id: sketch_id,
            centerline_length_mm: res.spine.total_length_mm,
            bundle_outer_diameter_mm: res.packing.bundle_outer_diameter_mm,
            jacket_thickness_mm: res.packing.jacket_thickness_mm,
            wire_count: params.spec.wires.len(),
            volume_mm3: res.volume_mm3,
            mass_kg: res.mass_kg,
        })
    }

    /// Create a closed validated piping fitting (`doc.add_routing_fitting`) aligned to a `Sketch3D`
    /// vertex or explicit 3D junction frame atomically.
    pub fn add_routing_fitting(
        &mut self,
        params: &AddRoutingFittingParams,
    ) -> Result<RoutingFittingCreatedResult, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(ADD_ROUTING_FITTING, &params_value)?;

        let tol = Tolerance::default();
        let frame = if let Some(sk_raw) = params.sketch_3d.as_deref() {
            let sketch_id = self.resolve_active_sketch3d_id(sk_raw)?;
            let sketch = self
                .document
                .sketches_3d
                .get(&sketch_id)
                .ok_or_else(|| format!("unknown 3D sketch `{sketch_id}`"))?;
            let mut f = JunctionFrame::from_sketch3d(sketch, params.point_id, tol)
                .map_err(|e| e.to_string())?;
            if let Some(o) = params.origin {
                f.origin = Point3::new(o[0], o[1], o[2]);
            }
            if params.tangent_in.is_some() || params.tangent_out.is_some() {
                let tin = params
                    .tangent_in
                    .map(|ti| Vector3::new(ti[0], ti[1], ti[2]))
                    .unwrap_or(f.tangent_in);
                let tout = params
                    .tangent_out
                    .map(|to| Vector3::new(to[0], to[1], to[2]))
                    .or(f.tangent_out);
                f = JunctionFrame::new(f.origin, tin, tout).map_err(|e| e.to_string())?;
            }
            f
        } else {
            let o = params
                .origin
                .ok_or_else(|| "add_routing_fitting requires `sketch_3d` or `origin`".to_owned())?;
            let ti = params.tangent_in.unwrap_or([1.0, 0.0, 0.0]);
            JunctionFrame::new(
                Point3::new(o[0], o[1], o[2]),
                Vector3::new(ti[0], ti[1], ti[2]),
                params
                    .tangent_out
                    .map(|to| Vector3::new(to[0], to[1], to[2])),
            )
            .map_err(|e| e.to_string())?
        };

        let body = build_fitting_body(&params.fitting, frame, tol).map_err(|e| e.to_string())?;
        let volume_mm3 = mass::try_volume(&body).map_err(|e| e.to_string())?;

        self.checkpoint();
        let id = self.take_id();
        let kind = params.fitting.kind_name().to_owned();
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Fitting ({kind}) {id}"));
        self.push_world_solid_feature(
            id.clone(),
            name,
            Recipe::new(ADD_ROUTING_FITTING, params_value),
            body,
        );
        self.invalidate_caches();

        Ok(RoutingFittingCreatedResult {
            id,
            kind,
            nominal_size_mm: params.fitting.nominal_size_mm(),
            branch_size_mm: params.fitting.branch_size_mm(),
            volume_mm3,
        })
    }

    /// Read-only pipe-spool BOM, wire cut-list BOM, fitting rollup, and clash/bend verification
    /// (`observe.routing_bom`). Never mutates document revision or undo history.
    pub fn observe_routing_bom(
        &self,
        params: &ObserveRoutingBomParams,
    ) -> Result<RoutingBomReport, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(OBSERVE_ROUTING_BOM, &params_value)?;

        let filter: BTreeSet<String> = params
            .route_ids
            .iter()
            .map(|id| self.resolve_feature_alias(id).to_owned())
            .collect();
        for rid in &filter {
            if self.document_feature(rid).is_none() {
                return Err(format!(
                    "observe.routing_bom: unknown route feature `{rid}`"
                ));
            }
        }

        let mut pipe_storage: Vec<(
            String,
            String,
            CreatePipeRouteParams,
            Body,
            Arc<cadio_model::Sketch3D>,
        )> = Vec::new();
        let mut fitting_storage: Vec<(String, AddRoutingFittingParams, Body)> = Vec::new();
        let mut harness_storage: Vec<(
            String,
            String,
            CreateWireHarnessParams,
            Body,
            Arc<cadio_model::Sketch3D>,
        )> = Vec::new();
        let mut routing_ids: BTreeSet<String> = BTreeSet::new();

        for feat in &self.document.features {
            if feat.suppressed {
                continue;
            }
            let Some(recipe) = &feat.recipe else {
                continue;
            };
            let Some(body) = &feat.body else {
                continue;
            };
            let is_routing = matches!(
                recipe.command.as_str(),
                CREATE_PIPE_ROUTE | CREATE_WIRE_HARNESS | ADD_ROUTING_FITTING
            );
            if !is_routing {
                continue;
            }
            routing_ids.insert(feat.id.clone());
            if !filter.is_empty() && !filter.contains(&feat.id) {
                continue;
            }
            let placed = feat.placement.apply_body(body).into_owned();
            match recipe.command.as_str() {
                CREATE_PIPE_ROUTE => {
                    let p: CreatePipeRouteParams =
                        serde_json::from_value(recipe.params.clone()).map_err(|e| e.to_string())?;
                    let (sk_id, sk) = if let Some(snap) = &recipe.routing_sketch {
                        (
                            self.resolve_feature_alias(&p.sketch_3d).to_owned(),
                            Arc::clone(snap),
                        )
                    } else {
                        let sk_id = self.resolve_active_sketch3d_id(&p.sketch_3d)?;
                        let sk = self
                            .document
                            .sketches_3d
                            .get(&sk_id)
                            .ok_or_else(|| format!("unknown 3D sketch `{sk_id}`"))?;
                        (sk_id, Arc::new(sk.clone()))
                    };
                    pipe_storage.push((feat.id.clone(), sk_id, p, placed, sk));
                }
                CREATE_WIRE_HARNESS => {
                    let p: CreateWireHarnessParams =
                        serde_json::from_value(recipe.params.clone()).map_err(|e| e.to_string())?;
                    let (sk_id, sk) = if let Some(snap) = &recipe.routing_sketch {
                        (
                            self.resolve_feature_alias(&p.sketch_3d).to_owned(),
                            Arc::clone(snap),
                        )
                    } else {
                        let sk_id = self.resolve_active_sketch3d_id(&p.sketch_3d)?;
                        let sk = self
                            .document
                            .sketches_3d
                            .get(&sk_id)
                            .ok_or_else(|| format!("unknown 3D sketch `{sk_id}`"))?;
                        (sk_id, Arc::new(sk.clone()))
                    };
                    harness_storage.push((feat.id.clone(), sk_id, p, placed, sk));
                }
                ADD_ROUTING_FITTING => {
                    let p: AddRoutingFittingParams =
                        serde_json::from_value(recipe.params.clone()).map_err(|e| e.to_string())?;
                    fitting_storage.push((feat.id.clone(), p, placed));
                }
                _ => {}
            }
        }

        let mut obstacle_storage: Vec<(String, Body)> = Vec::new();
        let mut seen_obstacles: BTreeSet<String> = BTreeSet::new();
        for raw in &params.obstacle_ids {
            let (obs_id, body) = self.resolve_solid_world_body(raw, "observe.routing_bom")?;
            if seen_obstacles.insert(obs_id.clone()) {
                obstacle_storage.push((obs_id, body));
            }
        }
        if params.include_scene_obstacles {
            for feat in &self.document.features {
                if feat.suppressed || routing_ids.contains(&feat.id) {
                    continue;
                }
                if let Some(body) = &feat.body
                    && body.kind == BodyKind::Solid
                    && seen_obstacles.insert(feat.id.clone())
                {
                    obstacle_storage.push((
                        feat.id.clone(),
                        feat.placement.apply_body(body).into_owned(),
                    ));
                }
            }
        }

        let pipe_entries: Vec<PipeRouteEntry<'_>> = pipe_storage
            .iter()
            .map(|(route_id, sk_id, p, body, sk)| PipeRouteEntry {
                route_id: route_id.clone(),
                sketch_3d_id: sk_id.clone(),
                sketch: sk.as_ref(),
                spec: &p.spec,
                body,
            })
            .collect();
        let fitting_entries: Vec<FittingEntry<'_>> = fitting_storage
            .iter()
            .map(|(fid, p, body)| FittingEntry {
                feature_id: fid.clone(),
                fitting: &p.fitting,
                body,
            })
            .collect();
        let harness_entries: Vec<HarnessEntry<'_>> = harness_storage
            .iter()
            .map(|(hid, sk_id, p, body, sk)| HarnessEntry {
                harness_id: hid.clone(),
                sketch_3d_id: sk_id.clone(),
                sketch: sk.as_ref(),
                spec: &p.spec,
                body,
            })
            .collect();
        let obstacle_entries: Vec<ObstacleEntry<'_>> = obstacle_storage
            .iter()
            .map(|(fid, body)| ObstacleEntry {
                feature_id: fid.clone(),
                body,
            })
            .collect();

        verify_routing_bom(
            &pipe_entries,
            &fitting_entries,
            &harness_entries,
            &obstacle_entries,
            Tolerance::default(),
        )
        .map_err(|e| e.to_string())
    }

    fn resolve_solid_world_body(&self, id: &str, op: &str) -> Result<(String, Body), String> {
        let resolved = self.resolve_feature_alias(id).to_owned();
        let feat = self
            .document
            .features
            .iter()
            .find(|f| f.id == resolved)
            .ok_or_else(|| format!("{op}: unknown feature `{id}`"))?;
        if feat.suppressed {
            return Err(format!("{op}: feature `{resolved}` is suppressed"));
        }
        let body = feat
            .body
            .as_ref()
            .ok_or_else(|| format!("{op}: feature `{resolved}` has no B-Rep body"))?;
        if body.kind != BodyKind::Solid {
            return Err(format!(
                "{op}: feature `{resolved}` is not a closed solid body"
            ));
        }
        Ok((resolved, feat.placement.apply_body(body).into_owned()))
    }

    fn resolve_default_solid_world_body(&self, op: &str) -> Result<(String, Body), String> {
        let feat = self
            .document
            .features
            .iter()
            .rev()
            .find(|f| !f.suppressed && f.body.as_ref().is_some_and(|b| b.kind == BodyKind::Solid))
            .ok_or_else(|| format!("{op}: no active solid body in document"))?;
        let body = feat
            .body
            .as_ref()
            .ok_or_else(|| format!("{op}: solid body vanished"))?;
        Ok((
            feat.id.clone(),
            feat.placement.apply_body(body).into_owned(),
        ))
    }

    fn resolve_active_sketch3d_id(&self, raw: &str) -> Result<String, String> {
        let resolved = self.resolve_feature_alias(raw).to_owned();
        if self.document.sketches_3d.contains_key(&resolved) {
            if let Some(f) = self.document.features.iter().find(|f| f.id == resolved)
                && f.suppressed
            {
                return Err(format!("3D sketch `{resolved}` is suppressed"));
            }
            return Ok(resolved);
        }
        Err(format!("unknown 3D sketch `{raw}`"))
    }

    fn push_world_solid_feature(&mut self, id: String, name: String, recipe: Recipe, body: Body) {
        let arc_body = Arc::new(body);
        let size = Self::body_extent(&arc_body) as f32;
        self.brep_scope.seed_body(&id, &arc_body);
        self.document.features.push(Feature {
            id,
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body: Some(arc_body),
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        if matches!(self.document.source, Source::Empty | Source::Fixture) {
            self.document.source = Source::Kernel;
        }
        self.rollback = self.document.features.len();
    }
}
