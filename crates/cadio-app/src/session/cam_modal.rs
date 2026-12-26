//! Session operations and read-only observations for Track 4D multi-axis CAM
//! (`doc.generate_toolpath`, `doc.export_gcode`, `observe.cam_verify`) and conceptual modal CAE
//! (`observe.modal_estimate`).

use cadio_exchange::gcode::{GcodeOptions, GcodeUnits, rs274_text};
use cadio_kernel::cam::{CamRequest, generate_toolpath, scale_body_uniform, verify_toolpath};
use cadio_kernel::fea::{
    ModalMaterial, ModalRequest, default_modal_mesh_config, solve_modal_analysis,
};
use cadio_model::commands::{
    ExportGcodeParams, GENERATE_TOOLPATH, GenerateToolpathParams, ObserveCamVerifyParams,
    ObserveModalEstimateParams, validate_record,
};
use cadio_model::{FaceId, RotaryAngles, Toolpath};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Feature, Placement, Recipe, Session};

/// Typed reply returned by `doc.generate_toolpath`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GenerateToolpathResult {
    pub id: String,
    pub name: String,
    pub body_id: String,
    pub operation: String,
    pub move_count: usize,
    pub cutting_move_count: usize,
    pub gouge_count: usize,
    pub max_gouge_mm: f64,
    pub gouge_tolerance_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_measured_scallop_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_scallop_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computed_stepover_mm: Option<f64>,
    pub total_cutting_length_mm: f64,
    pub estimated_cycle_time_sec: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexed_rotary_deg: Option<RotaryAngles>,
}

/// Prepared pure-ASCII RS-274 G-code payload validated in memory before writing to disk.
#[derive(Clone, Debug)]
pub struct PreparedGcodeExport {
    pub toolpath_ids: Vec<String>,
    pub program_number: u16,
    pub unit: String,
    pub line_count: usize,
    pub gcode_text: String,
}

/// Typed reply returned by `doc.export_gcode`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportGcodeResult {
    pub path: String,
    pub toolpath_ids: Vec<String>,
    pub program_number: u16,
    pub unit: String,
    pub line_count: usize,
    pub bytes: usize,
}

/// Per-toolpath verification entry returned by read-only `observe.cam_verify`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CamVerifyEntry {
    pub id: String,
    pub name: String,
    pub body_id: String,
    pub operation: String,
    pub passed: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
}

/// Typed reply returned by read-only `observe.cam_verify`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveCamVerifyResult {
    pub verified_count: usize,
    pub all_passed: bool,
    pub entries: Vec<CamVerifyEntry>,
}

/// One natural frequency mode reported by read-only `observe.modal_estimate`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModalModeInfo {
    pub mode_index: usize,
    pub frequency_hz: f64,
    pub angular_frequency_rad_s: f64,
    pub eigenvalue: f64,
    pub max_modal_amplitude: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodal_displacements: Vec<[f64; 3]>,
}

/// Modal tetrahedral mesh statistics returned by `observe.modal_estimate`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModalMeshStatsInfo {
    pub corner_node_count: usize,
    pub tet10_node_count: usize,
    pub element_count: usize,
    pub boundary_triangle_count: usize,
    pub free_dof_count: usize,
    pub fixed_node_count: usize,
    pub mesh_volume_mm3: f64,
    pub total_mass_kg: f64,
}

/// Modal eigensolver convergence telemetry returned by `observe.modal_estimate`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModalConvergenceInfo {
    pub converged: bool,
    pub subspace_iterations: usize,
    pub max_relative_residual: f64,
    pub max_orthogonality_error: f64,
    pub tolerance: f64,
}

/// Result of read-only `observe.modal_estimate`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModalEstimateResult {
    /// Always `true`: marks this result as a conceptual early-warning estimate only.
    pub early_warning_only: bool,
    /// Mandatory non-certification scoping disclaimer (`EARLY_WARNING_DISCLAIMER`).
    pub disclaimer: String,
    pub body_id: String,
    pub modes: Vec<ModalModeInfo>,
    pub mesh_stats: ModalMeshStatsInfo,
    pub convergence: ModalConvergenceInfo,
}

impl Session {
    /// Generate, B-Rep gouge-verify, and persist a multi-axis CAM toolpath in one undoable step.
    pub fn generate_cam_toolpath(
        &mut self,
        params: &GenerateToolpathParams,
    ) -> Result<GenerateToolpathResult, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(GENERATE_TOOLPATH, &params_value)?;

        let (body_id, placed_body) =
            self.resolve_single_solid_body_mm(params.body_id.as_deref())?;
        let preview_id = self
            .expected_id
            .clone()
            .unwrap_or_else(|| format!("f{}", self.document.next_feature));
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("CAM {} {preview_id}", params.operation.kind_label()));

        // Execute exact B-Rep toolpath generation + gouge check BEFORE mutating document state.
        let req = CamRequest {
            id: preview_id,
            name: name.clone(),
            body_id: body_id.clone(),
            tool: params.tool.clone(),
            operation: params.operation.clone(),
            unit: self.unit(),
            safe_z_mm: params.safe_z_mm,
            gouge_tolerance_mm: params.gouge_tolerance_mm,
        };
        let mut toolpath =
            generate_toolpath(placed_body.as_ref(), &req).map_err(|e| e.to_string())?;

        // Persist canonically in one atomic undoable step.
        let mut canonical_params = params.clone();
        canonical_params.body_id = Some(body_id.clone());
        let recipe_val = serde_json::to_value(&canonical_params).map_err(|e| e.to_string())?;
        let recipe = Recipe::new(GENERATE_TOOLPATH, recipe_val);

        self.checkpoint();
        let id = self.take_id();
        toolpath.id = id.clone();
        let result = result_from_toolpath(&toolpath);

        self.document.cam_toolpaths.insert(id.clone(), toolpath);
        self.document.features.push(Feature {
            id,
            name,
            geometry: false,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 0.0,
            body: None,
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        Ok(result)
    }

    /// Validate and render deterministic pure-ASCII ISO 6983 RS-274 G-code completely in memory.
    pub fn prepare_gcode_export(
        &self,
        params: &ExportGcodeParams,
    ) -> Result<PreparedGcodeExport, String> {
        params.validate()?;
        let selected = self.select_active_toolpaths(params.id.as_deref(), &params.toolpath_ids)?;
        if selected.is_empty() {
            return Err("no active CAM toolpaths to export to RS-274 G-code".to_owned());
        }

        let units = match params.unit.as_deref() {
            Some(u) => match u.trim().to_ascii_lowercase().as_str() {
                "in" | "inch" => GcodeUnits::Inches,
                _ => GcodeUnits::Millimetres,
            },
            None => GcodeUnits::from_document_unit(self.unit()),
        };
        let options = GcodeOptions {
            program_number: params.program_number,
            units,
        };
        let gcode_text = rs274_text(&selected, options).map_err(|e| e.to_string())?;
        let line_count = gcode_text.lines().count();
        let toolpath_ids = selected.iter().map(|tp| tp.id.clone()).collect();
        let unit = match units {
            GcodeUnits::Millimetres => "mm".to_owned(),
            GcodeUnits::Inches => "in".to_owned(),
        };

        Ok(PreparedGcodeExport {
            toolpath_ids,
            program_number: params.program_number,
            unit,
            line_count,
            gcode_text,
        })
    }

    /// Read-only verification of active CAM toolpath(s) against live B-Rep body geometry.
    pub fn observe_cam_verify(
        &self,
        params: &ObserveCamVerifyParams,
    ) -> Result<ObserveCamVerifyResult, String> {
        params.validate()?;
        let selected = self.select_active_toolpaths(params.id.as_deref(), &[])?;
        if selected.is_empty() {
            return Err("no active CAM toolpaths found to verify".to_owned());
        }

        let mut entries = Vec::with_capacity(selected.len());
        let mut all_passed = true;

        for tp in selected {
            let tol = params.gouge_tolerance_mm.unwrap_or(tp.gouge_tolerance_mm);
            let (_, placed_body) = self.resolve_single_solid_body_mm(Some(&tp.body_id))?;
            match verify_toolpath(placed_body.as_ref(), tp, tol) {
                Ok(summary) => {
                    entries.push(CamVerifyEntry {
                        id: tp.id.clone(),
                        name: tp.name.clone(),
                        body_id: tp.body_id.clone(),
                        operation: tp.operation.kind_label().to_owned(),
                        passed: true,
                        gouge_count: summary.gouge_count,
                        max_gouge_mm: summary.max_gouge_mm,
                        gouge_tolerance_mm: summary.gouge_tolerance_mm,
                        max_measured_scallop_mm: summary.max_measured_scallop_mm,
                        target_scallop_mm: summary.target_scallop_mm,
                        computed_stepover_mm: summary.computed_stepover_mm,
                        cutting_move_count: summary.cutting_move_count,
                        total_cutting_length_mm: summary.total_cutting_length_mm,
                        estimated_cycle_time_sec: summary.estimated_cycle_time_sec,
                        indexed_rotary_deg: summary.indexed_rotary_deg,
                        failure_reason: None,
                    });
                }
                Err(err) => {
                    all_passed = false;
                    entries.push(CamVerifyEntry {
                        id: tp.id.clone(),
                        name: tp.name.clone(),
                        body_id: tp.body_id.clone(),
                        operation: tp.operation.kind_label().to_owned(),
                        passed: false,
                        gouge_count: usize::from(matches!(
                            err,
                            cadio_kernel::cam::CamError::GougeDetected { .. }
                        )),
                        max_gouge_mm: match &err {
                            cadio_kernel::cam::CamError::GougeDetected {
                                penetration_mm, ..
                            } => *penetration_mm,
                            _ => 0.0,
                        },
                        gouge_tolerance_mm: tol,
                        max_measured_scallop_mm: tp.verification.max_measured_scallop_mm,
                        target_scallop_mm: tp.verification.target_scallop_mm,
                        computed_stepover_mm: tp.verification.computed_stepover_mm,
                        cutting_move_count: tp.verification.cutting_move_count,
                        total_cutting_length_mm: tp.verification.total_cutting_length_mm,
                        estimated_cycle_time_sec: tp.verification.estimated_cycle_time_sec,
                        indexed_rotary_deg: tp.verification.indexed_rotary_deg,
                        failure_reason: Some(err.to_string()),
                    });
                }
            }
        }

        Ok(ObserveCamVerifyResult {
            verified_count: entries.len(),
            all_passed,
            entries,
        })
    }

    /// Read-only conceptual modal CAE (`K * phi = omega^2 * M * phi`) on a single closed solid body.
    ///
    /// Leaves `session.revision()` and undo history completely untouched and unconditionally sets
    /// `early_warning_only: true` with `EARLY_WARNING_DISCLAIMER`.
    pub fn observe_modal_estimate(
        &self,
        params: &ObserveModalEstimateParams,
    ) -> Result<ModalEstimateResult, String> {
        let (body_id, placed_body) =
            self.resolve_single_solid_body_mm(params.body_id.as_deref())?;
        let mm_per_unit = self.unit().millimetres_per_unit();
        let scale = if mm_per_unit.is_finite() && mm_per_unit > 0.0 {
            mm_per_unit
        } else {
            1.0
        };

        let material = match params.material {
            Some(m) => ModalMaterial::new(m.youngs_modulus_mpa, m.poisson_ratio, m.density_kg_m3),
            None => ModalMaterial::aluminum_6061(),
        };
        let fixed_faces: Vec<FaceId> = params
            .fixed_faces
            .iter()
            .copied()
            .map(FaceId::new)
            .collect();

        let mut mesh = default_modal_mesh_config();
        if let Some(size_mm) = params.element_size_mm {
            mesh.element_size_mm = Some(size_mm / scale);
        }
        if let Some(n) = params.target_elements_per_axis {
            mesh.target_elements_per_axis = n;
        }

        let mut req = ModalRequest::new(material, fixed_faces, params.num_modes);
        req.mesh = mesh;

        let modal = solve_modal_analysis(placed_body.as_ref(), &req).map_err(|e| e.to_string())?;
        let include_shapes = params.include_mode_shapes.unwrap_or(false);

        // If document unit != mm, modal frequency scales inversely with length scale `1 / scale`.
        let freq_scale = 1.0 / scale;
        let modes = modal
            .modes
            .into_iter()
            .map(|m| {
                let freq = m.frequency_hz * freq_scale;
                let omega = m.angular_frequency_rad_s * freq_scale;
                ModalModeInfo {
                    mode_index: m.mode_index,
                    frequency_hz: freq,
                    angular_frequency_rad_s: omega,
                    eigenvalue: omega * omega,
                    max_modal_amplitude: m.max_modal_amplitude,
                    nodal_displacements: if include_shapes {
                        m.nodal_displacements
                            .into_iter()
                            .map(|v| [v.x, v.y, v.z])
                            .collect()
                    } else {
                        Vec::new()
                    },
                }
            })
            .collect();

        let vol_mm3 = modal.mesh_stats.mesh_volume_mm3 * scale * scale * scale;
        let mass_kg = vol_mm3 * 1e-9 * material.density_kg_m3;

        Ok(ModalEstimateResult {
            early_warning_only: modal.early_warning_only,
            disclaimer: modal.disclaimer,
            body_id,
            modes,
            mesh_stats: ModalMeshStatsInfo {
                corner_node_count: modal.mesh_stats.corner_node_count,
                tet10_node_count: modal.mesh_stats.tet10_node_count,
                element_count: modal.mesh_stats.element_count,
                boundary_triangle_count: modal.mesh_stats.boundary_triangle_count,
                free_dof_count: modal.mesh_stats.free_dof_count,
                fixed_node_count: modal.mesh_stats.fixed_node_count,
                mesh_volume_mm3: vol_mm3,
                total_mass_kg: mass_kg,
            },
            convergence: ModalConvergenceInfo {
                converged: modal.convergence.converged,
                subspace_iterations: modal.convergence.subspace_iterations,
                max_relative_residual: modal.convergence.max_relative_residual,
                max_orthogonality_error: modal.convergence.max_orthogonality_error,
                tolerance: modal.convergence.tolerance,
            },
        })
    }

    /// Read-only access to persisted CAM toolpaths keyed by feature ID.
    pub fn cam_toolpaths(&self) -> &std::collections::BTreeMap<String, Toolpath> {
        &self.document.cam_toolpaths
    }

    fn resolve_single_solid_body_mm(
        &self,
        body_id: Option<&str>,
    ) -> Result<(String, std::borrow::Cow<'_, cadio_model::Body>), String> {
        let (id, body) = self.resolve_single_solid_body(body_id)?;
        let mm_per_unit = self.unit().millimetres_per_unit();
        if mm_per_unit.is_finite() && mm_per_unit > 0.0 && (mm_per_unit - 1.0).abs() > 1e-12 {
            Ok((
                id,
                std::borrow::Cow::Owned(scale_body_uniform(body.as_ref(), mm_per_unit)),
            ))
        } else {
            Ok((id, body))
        }
    }

    fn resolve_single_solid_body(
        &self,
        body_id: Option<&str>,
    ) -> Result<(String, std::borrow::Cow<'_, cadio_model::Body>), String> {
        let placed = self.visible_placements()?;
        let selected = if let Some(raw_id) = body_id {
            let target = raw_id.trim();
            if target.is_empty() {
                return Err("`body_id` must not be empty".to_owned());
            }
            let canonical = self.resolve_feature_alias(target);
            placed
                .into_iter()
                .find(|pb| pb.feature.id == canonical || pb.feature.id == target)
                .ok_or_else(|| format!("`{target}` is not an active visible solid body"))?
        } else if placed.is_empty() {
            return Err("no active visible solid body to analyze or machine".to_owned());
        } else if placed.len() > 1 {
            return Err(format!(
                "operation refuses multi-body assembly inputs ({} active visible bodies); pass an explicit `body_id`",
                placed.len()
            ));
        } else {
            placed
                .into_iter()
                .next()
                .ok_or_else(|| "no active visible solid body".to_owned())?
        };
        let id = selected.feature.id.clone();
        let body = selected.placement.apply_body(selected.body);
        Ok((id, body))
    }

    fn select_active_toolpaths(
        &self,
        single_id: Option<&str>,
        list_ids: &[String],
    ) -> Result<Vec<&Toolpath>, String> {
        let active_features: Vec<&Feature> = self
            .computed_features()
            .iter()
            .filter(|f| !f.suppressed && self.document.cam_toolpaths.contains_key(&f.id))
            .collect();

        if !list_ids.is_empty() {
            let mut out = Vec::with_capacity(list_ids.len());
            for raw in list_ids {
                let target = raw.trim();
                let canonical = self.resolve_feature_alias(target);
                let tp = active_features
                    .iter()
                    .find(|f| f.id == canonical || f.id == target)
                    .and_then(|f| self.document.cam_toolpaths.get(&f.id))
                    .ok_or_else(|| format!("unknown or suppressed CAM toolpath `{target}`"))?;
                out.push(tp);
            }
            return Ok(out);
        }

        if let Some(raw) = single_id {
            let target = raw.trim();
            let canonical = self.resolve_feature_alias(target);
            let tp = active_features
                .iter()
                .find(|f| f.id == canonical || f.id == target)
                .and_then(|f| self.document.cam_toolpaths.get(&f.id))
                .ok_or_else(|| format!("unknown or suppressed CAM toolpath `{target}`"))?;
            return Ok(vec![tp]);
        }

        Ok(active_features
            .into_iter()
            .filter_map(|f| self.document.cam_toolpaths.get(&f.id))
            .collect())
    }
}

fn result_from_toolpath(tp: &Toolpath) -> GenerateToolpathResult {
    GenerateToolpathResult {
        id: tp.id.clone(),
        name: tp.name.clone(),
        body_id: tp.body_id.clone(),
        operation: tp.operation.kind_label().to_owned(),
        move_count: tp.moves.len(),
        cutting_move_count: tp.verification.cutting_move_count,
        gouge_count: tp.verification.gouge_count,
        max_gouge_mm: tp.verification.max_gouge_mm,
        gouge_tolerance_mm: tp.verification.gouge_tolerance_mm,
        max_measured_scallop_mm: tp.verification.max_measured_scallop_mm,
        target_scallop_mm: tp.verification.target_scallop_mm,
        computed_stepover_mm: tp.verification.computed_stepover_mm,
        total_cutting_length_mm: tp.verification.total_cutting_length_mm,
        estimated_cycle_time_sec: tp.verification.estimated_cycle_time_sec,
        indexed_rotary_deg: tp.verification.indexed_rotary_deg,
    }
}
