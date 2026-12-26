//! Session operations and read-only observations for Track 4D multi-axis CAM
//! (`doc.generate_toolpath`, `doc.export_gcode`, `observe.cam_verify`) and conceptual modal CAE
//! (`observe.modal_estimate`).

use cadio_exchange::gcode::{
    GcodeOptions, GcodeUnits, angle_decimals, coord_decimals, quantize_toolpath, rs274_text,
};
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
        let source_fingerprint = body_geometry_fingerprint(placed_body.as_ref());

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
        self.document
            .cam_toolpath_sources
            .insert(id.clone(), source_fingerprint);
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
        let decimals = coord_decimals(&selected, units);
        let ang_decimals = angle_decimals(&selected);

        // Re-verify every selected toolpath (both exact and quantized RS-274 coordinates & indexed
        // work-plane / rotary angles) against its live mm-normalized body and reject stale or
        // gouging programs BEFORE serializing.
        for tp in &selected {
            let (_, placed_body) = self
                .resolve_single_solid_body_mm(Some(&tp.body_id))
                .map_err(|err| format!("cannot export CAM toolpath `{}`: {err}", tp.id))?;
            verify_toolpath(placed_body.as_ref(), tp, tp.gouge_tolerance_mm).map_err(|err| {
                format!(
                    "refusing G-code export for CAM toolpath `{}`: live B-Rep verification failed: {err}",
                    tp.id
                )
            })?;
            let quantized = quantize_toolpath(tp, units, decimals, ang_decimals);
            verify_toolpath(placed_body.as_ref(), &quantized, tp.gouge_tolerance_mm).map_err(
                |err| {
                    format!(
                        "refusing G-code export for CAM toolpath `{}`: quantized RS-274 coordinates failed B-Rep verification: {err}",
                        tp.id
                    )
                },
            )?;
            if let Some(&recorded_fp) = self.document.cam_toolpath_sources.get(&tp.id) {
                let live_fp = body_geometry_fingerprint(placed_body.as_ref());
                if live_fp != recorded_fp {
                    return Err(format!(
                        "refusing G-code export for stale CAM toolpath `{}`: source body `{}` changed after toolpath generation; regenerate the toolpath before exporting",
                        tp.id, tp.body_id
                    ));
                }
            }
        }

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
            let is_stale =
                self.document
                    .cam_toolpath_sources
                    .get(&tp.id)
                    .is_some_and(|&recorded| {
                        recorded != body_geometry_fingerprint(placed_body.as_ref())
                    });
            match verify_toolpath(placed_body.as_ref(), tp, tol) {
                Ok(summary) => {
                    let failure_reason = if is_stale {
                        all_passed = false;
                        Some(format!(
                            "stale CAM toolpath `{}`: source body `{}` changed after toolpath generation; regenerate before export",
                            tp.id, tp.body_id
                        ))
                    } else {
                        None
                    };
                    entries.push(CamVerifyEntry {
                        id: tp.id.clone(),
                        name: tp.name.clone(),
                        body_id: tp.body_id.clone(),
                        operation: tp.operation.kind_label().to_owned(),
                        passed: !is_stale,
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
                        failure_reason,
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
            mesh.element_size_mm = Some(size_mm);
        }
        if let Some(n) = params.target_elements_per_axis {
            mesh.target_elements_per_axis = n;
        }

        let mut req = ModalRequest::new(material, fixed_faces, params.num_modes);
        req.mesh = mesh;

        // `placed_body` is already normalized into millimetres by `resolve_single_solid_body_mm`.
        let modal = solve_modal_analysis(placed_body.as_ref(), &req).map_err(|e| e.to_string())?;
        let include_shapes = params.include_mode_shapes.unwrap_or(false);

        let modes = modal
            .modes
            .into_iter()
            .map(|m| ModalModeInfo {
                mode_index: m.mode_index,
                frequency_hz: m.frequency_hz,
                angular_frequency_rad_s: m.angular_frequency_rad_s,
                eigenvalue: m.eigenvalue,
                max_modal_amplitude: m.max_modal_amplitude,
                nodal_displacements: if include_shapes {
                    m.nodal_displacements
                        .into_iter()
                        .map(|v| [v.x, v.y, v.z])
                        .collect()
                } else {
                    Vec::new()
                },
            })
            .collect();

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
                mesh_volume_mm3: modal.mesh_stats.mesh_volume_mm3,
                total_mass_kg: modal.mesh_stats.total_mass_kg,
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

/// Deterministic FNV-1a 64-bit fingerprint of a mm-normalized placed solid [`cadio_model::Body`].
///
/// Captures every vertex, curve, surface, and face sense so any body move (`doc.place`), edit,
/// boolean modification, or unit change invalidates stale CAM toolpaths cleanly.
fn body_geometry_fingerprint(body: &cadio_model::Body) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    hash_bytes(&mut h, &[body.kind as u8]);
    hash_u64(&mut h, body.vertices.len() as u64);
    for v in &body.vertices {
        hash_u64(&mut h, v.id.value());
        hash_pt(&mut h, v.point);
    }
    hash_u64(&mut h, body.surfaces.len() as u64);
    for s in &body.surfaces {
        hash_surface(&mut h, s);
    }
    hash_u64(&mut h, body.curves.len() as u64);
    for c in &body.curves {
        hash_curve(&mut h, c);
    }
    hash_u64(&mut h, body.shells.len() as u64);
    for shell in &body.shells {
        hash_u64(&mut h, shell.faces.len() as u64);
        for face in &shell.faces {
            hash_u64(&mut h, face.face_id().value());
            hash_u64(&mut h, face.surface.0 as u64);
            hash_bytes(
                &mut h,
                &[u8::from(matches!(face.sense, cadio_model::Sense::Reversed))],
            );
        }
    }
    h
}

#[inline]
fn hash_bytes(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

#[inline]
fn hash_u64(h: &mut u64, v: u64) {
    hash_bytes(h, &v.to_le_bytes());
}

#[inline]
fn hash_f64(h: &mut u64, v: f64) {
    let bits = if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    };
    hash_u64(h, bits);
}

#[inline]
fn hash_pt(h: &mut u64, p: cadio_model::Point3) {
    hash_f64(h, p.x);
    hash_f64(h, p.y);
    hash_f64(h, p.z);
}

#[inline]
fn hash_vec(h: &mut u64, v: cadio_model::Vector3) {
    hash_f64(h, v.x);
    hash_f64(h, v.y);
    hash_f64(h, v.z);
}

fn hash_curve(h: &mut u64, curve: &cadio_model::CurveDef) {
    use cadio_model::CurveDef;
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            hash_bytes(h, &[1]);
            hash_pt(h, *origin);
            hash_vec(h, *direction);
            hash_f64(h, *length);
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            hash_bytes(h, &[2]);
            hash_pt(h, *centre);
            hash_vec(h, *normal);
            hash_f64(h, *radius);
            hash_f64(h, *start);
            hash_f64(h, *span);
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            hash_bytes(h, &[3]);
            hash_pt(h, *centre);
            hash_vec(h, *normal);
            hash_vec(h, *x_axis);
            hash_f64(h, *major);
            hash_f64(h, *minor);
            hash_f64(h, *start);
            hash_f64(h, *span);
        }
        CurveDef::CylinderSeam {
            first_origin,
            first_axis,
            second_origin,
            second_axis,
            radius,
            branch,
            start,
            span,
        } => {
            hash_bytes(h, &[4]);
            hash_pt(h, *first_origin);
            hash_vec(h, *first_axis);
            hash_pt(h, *second_origin);
            hash_vec(h, *second_axis);
            hash_f64(h, *radius);
            hash_bytes(h, &[u8::from(*branch)]);
            hash_f64(h, *start);
            hash_f64(h, *span);
        }
        CurveDef::Nurbs(c) => {
            hash_bytes(h, &[5]);
            hash_u64(h, c.degree as u64);
            hash_u64(h, c.control.len() as u64);
            for &p in &c.control {
                hash_pt(h, p);
            }
            hash_u64(h, c.weights.len() as u64);
            for &w in &c.weights {
                hash_f64(h, w);
            }
            hash_u64(h, c.knots.len() as u64);
            for &k in &c.knots {
                hash_f64(h, k);
            }
        }
    }
}

fn hash_surface(h: &mut u64, surface: &cadio_model::SurfaceDef) {
    use cadio_model::SurfaceDef;
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            hash_bytes(h, &[1]);
            hash_pt(h, *origin);
            hash_vec(h, *normal);
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            hash_bytes(h, &[2]);
            hash_pt(h, *origin);
            hash_vec(h, *axis);
            hash_f64(h, *radius);
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            hash_bytes(h, &[3]);
            hash_pt(h, *apex);
            hash_vec(h, *axis);
            hash_f64(h, *slope);
        }
        SurfaceDef::Sphere { centre, radius } => {
            hash_bytes(h, &[4]);
            hash_pt(h, *centre);
            hash_f64(h, *radius);
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            hash_bytes(h, &[5]);
            hash_pt(h, *centre);
            hash_vec(h, *axis);
            hash_f64(h, *major_radius);
            hash_f64(h, *minor_radius);
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            hash_bytes(h, &[6]);
            hash_curve(h, generator);
            hash_vec(h, *direction);
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            hash_bytes(h, &[7]);
            hash_pt(h, *axis_origin);
            hash_vec(h, *axis_dir);
            hash_curve(h, generator);
        }
        SurfaceDef::Nurbs(n) => {
            hash_bytes(h, &[8]);
            hash_u64(h, n.degree_u as u64);
            hash_u64(h, n.degree_v as u64);
            hash_u64(h, n.control.len() as u64);
            for row in &n.control {
                hash_u64(h, row.len() as u64);
                for &p in row {
                    hash_pt(h, p);
                }
            }
            for row in &n.weights {
                for &w in row {
                    hash_f64(h, w);
                }
            }
            for &k in &n.knots_u {
                hash_f64(h, k);
            }
            for &k in &n.knots_v {
                hash_f64(h, k);
            }
        }
        SurfaceDef::Offset { base, distance } => {
            hash_bytes(h, &[9]);
            hash_surface(h, base);
            hash_f64(h, *distance);
        }
    }
}
