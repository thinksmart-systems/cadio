//! Read-only early-warning linear-elastic static FEA command (`observe.stress_estimate`).
//!
//! Evaluates a single closed, manifold solid body with declared fixed faces and force/pressure
//! loads via `cadio_kernel::solve_static_stress`, updates the display-only viewport stress
//! heatmap overlay without mutating document revision or undo history, and always emits
//! `early_warning_only: true` with an explicit non-certification disclaimer.

use std::sync::Arc;

use cadio_kernel::{
    FaceLoad, FaceLoadKind, FeaMaterial, FeaMeshConfig, FeaRequest, solve_static_stress,
};
use cadio_model::{FaceId, Vector3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::session::{CommandError, Session, StressHeatmapOverlay};

/// Isotropic linear-elastic material parameters in `(mm, N, MPa)` units.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StressMaterialParam {
    /// Young's modulus `E` in MPa (`N / mm^2`).
    pub youngs_modulus_mpa: f64,
    /// Poisson's ratio `nu` in `[0.0, 0.5)`.
    pub poisson_ratio: f64,
    /// Material yield strength in MPa used for safety-factor estimation.
    pub yield_strength_mpa: f64,
}

/// One static boundary load applied uniformly over a B-Rep face (`force_n` XOR `pressure_mpa`).
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StressLoadParam {
    /// B-Rep face ID (`EntityId::value()` as reported by `observe.topology`).
    pub face_id: u64,
    /// Total force vector `[fx, fy, fz]` in Newtons distributed uniformly over the face.
    #[serde(default)]
    pub force_n: Option<[f64; 3]>,
    /// Uniform normal pressure in MPa (`N / mm^2`); positive pressure acts inward (`-normal`).
    #[serde(default)]
    pub pressure_mpa: Option<f64>,
}

/// Parameters for `observe.stress_estimate`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StressEstimateParams {
    /// Target single solid body/feature ID (optional when exactly one visible body exists).
    #[serde(default, alias = "id")]
    pub body_id: Option<String>,
    /// B-Rep `FaceId` values whose nodes are fixed (`u_x = u_y = u_z = 0`).
    #[serde(default)]
    pub fixed_faces: Vec<u64>,
    /// One or more static force or normal-pressure loads on B-Rep faces.
    #[serde(default)]
    pub loads: Vec<StressLoadParam>,
    /// Optional isotropic linear-elastic material (defaults to 6061-T6 aluminum).
    #[serde(default)]
    pub material: Option<StressMaterialParam>,
    /// Optional target tetrahedral edge length in mm.
    #[serde(default)]
    pub element_size_mm: Option<f64>,
    /// Optional target element count across the body's shortest axis (default 4).
    #[serde(default)]
    pub target_elements_per_axis: Option<usize>,
    /// Update the display-only viewport stress heatmap overlay on success (default `true`).
    #[serde(default)]
    pub show_heatmap: Option<bool>,
    /// Include per-surface-vertex stress and displacement samples in the response (default `false`).
    #[serde(default)]
    pub include_field: Option<bool>,
}

/// PCG solver convergence telemetry returned by `observe.stress_estimate`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct StressConvergenceInfo {
    pub converged: bool,
    pub iterations: usize,
    pub max_iterations: usize,
    pub relative_residual: f64,
    pub tolerance: f64,
}

/// Tetrahedral mesh statistics returned by `observe.stress_estimate`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct StressMeshStatsInfo {
    pub node_count: usize,
    pub element_count: usize,
    pub boundary_triangle_count: usize,
    pub free_dof_count: usize,
    pub fixed_node_count: usize,
    pub loaded_node_count: usize,
    pub mesh_volume_mm3: f64,
}

/// One exterior surface vertex stress/displacement sample (returned when `include_field: true`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct StressSurfaceVertexInfo {
    pub node_index: usize,
    pub position_mm: [f64; 3],
    pub displacement_mm: [f64; 3],
    pub von_mises_mpa: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_id: Option<u64>,
}

/// Result of `observe.stress_estimate`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StressEstimateResult {
    /// Always `true`: marks this result as an early-warning estimate only.
    pub early_warning_only: bool,
    /// Mandatory non-certification scoping disclaimer.
    pub disclaimer: String,
    pub body_id: String,
    pub peak_von_mises_mpa: f64,
    pub peak_element_von_mises_mpa: f64,
    pub max_displacement_mm: f64,
    pub safety_factor: f64,
    pub convergence: StressConvergenceInfo,
    pub mesh_stats: StressMeshStatsInfo,
    pub heatmap_applied: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surface_vertices: Vec<StressSurfaceVertexInfo>,
}

pub(crate) fn evaluate_stress_estimate(
    session: &mut Session,
    params: &StressEstimateParams,
) -> Result<StressEstimateResult, CommandError> {
    let placed = session
        .visible_placements()
        .map_err(CommandError::Refused)?;

    let selected = if let Some(raw_id) = params.body_id.as_deref() {
        let target = raw_id.trim();
        if target.is_empty() {
            return Err(CommandError::InvalidParams(
                "`body_id` must not be empty".to_owned(),
            ));
        }
        placed
            .into_iter()
            .find(|pb| pb.feature.id == target)
            .ok_or_else(|| {
                CommandError::Refused(format!("`{target}` is not an active visible body"))
            })?
    } else if placed.is_empty() {
        return Err(CommandError::Refused(
            "no active visible solid body to analyze".to_owned(),
        ));
    } else if placed.len() > 1 {
        return Err(CommandError::Refused(format!(
            "single-part FEA refuses multi-body assembly inputs ({} active visible bodies); pass a single `body_id` to analyze one part",
            placed.len()
        )));
    } else {
        placed.into_iter().next().ok_or_else(|| {
            CommandError::Refused("no active visible solid body to analyze".to_owned())
        })?
    };

    let body_id = selected.feature.id.clone();
    let placed_body = selected.placement.apply_body(selected.body);
    let mm_per_unit = session.unit().millimetres_per_unit();
    let scale = if mm_per_unit.is_finite() && mm_per_unit > 0.0 {
        mm_per_unit
    } else {
        1.0
    };
    let force_scale = 1.0 / (scale * scale);

    let material = match params.material {
        Some(m) => FeaMaterial::new(m.youngs_modulus_mpa, m.poisson_ratio, m.yield_strength_mpa),
        None => FeaMaterial::aluminum_6061(),
    };

    let fixed_faces: Vec<FaceId> = params
        .fixed_faces
        .iter()
        .copied()
        .map(FaceId::new)
        .collect();
    let mut loads = Vec::with_capacity(params.loads.len());
    for load in &params.loads {
        let kind = match (load.force_n, load.pressure_mpa) {
            (Some([fx, fy, fz]), None) => FaceLoadKind::Force(Vector3::new(
                fx * force_scale,
                fy * force_scale,
                fz * force_scale,
            )),
            (None, Some(p)) => FaceLoadKind::Pressure(p),
            (Some(_), Some(_)) => {
                return Err(CommandError::InvalidParams(format!(
                    "load on face `{}` must specify either `force_n` or `pressure_mpa`, not both",
                    load.face_id
                )));
            }
            (None, None) => {
                return Err(CommandError::InvalidParams(format!(
                    "load on face `{}` must specify `force_n` or `pressure_mpa`",
                    load.face_id
                )));
            }
        };
        loads.push(FaceLoad {
            face_id: FaceId::new(load.face_id),
            kind,
        });
    }

    let mut mesh = FeaMeshConfig::default();
    if let Some(size_mm) = params.element_size_mm {
        mesh.element_size_mm = Some(size_mm / scale);
    }
    if let Some(n) = params.target_elements_per_axis {
        mesh.target_elements_per_axis = n;
    }

    let request = FeaRequest {
        material,
        fixed_faces,
        loads,
        mesh,
    };

    let mut fea = solve_static_stress(placed_body.as_ref(), &request)
        .map_err(|err| CommandError::Refused(err.to_string()))?;

    // Convert solver displacements / positions / volume from document units to mm if document != mm.
    if (scale - 1.0).abs() > 1e-12 {
        fea.max_displacement_mm *= scale;
        fea.mesh_stats.mesh_volume_mm3 *= scale * scale * scale;
        for node in &mut fea.nodes {
            node.position = cadio_model::Point3::new(
                node.position.x * scale,
                node.position.y * scale,
                node.position.z * scale,
            );
            node.displacement = node.displacement * scale;
            node.displacement_magnitude_mm *= scale;
        }
        for sv in &mut fea.surface_vertices {
            sv.position = cadio_model::Point3::new(
                sv.position.x * scale,
                sv.position.y * scale,
                sv.position.z * scale,
            );
            sv.displacement = sv.displacement * scale;
        }
    }

    let show_heatmap = params.show_heatmap.unwrap_or(true);
    let heatmap_applied = if show_heatmap {
        let rev = session.revision();
        let next_gen = session.view().next_stress_heatmap_generation();
        let overlay = Arc::new(StressHeatmapOverlay::from_fea_result(
            next_gen,
            body_id.clone(),
            rev,
            scale,
            &fea,
        ));
        session.view_mut().set_stress_heatmap(Some(overlay));
        true
    } else {
        false
    };

    let surface_vertices = if params.include_field.unwrap_or(false) {
        fea.surface_vertices
            .iter()
            .map(|sv| StressSurfaceVertexInfo {
                node_index: sv.node_index,
                position_mm: [sv.position.x, sv.position.y, sv.position.z],
                displacement_mm: [sv.displacement.x, sv.displacement.y, sv.displacement.z],
                von_mises_mpa: sv.von_mises_mpa,
                face_id: sv.face_id.map(FaceId::value),
            })
            .collect()
    } else {
        Vec::new()
    };

    Ok(StressEstimateResult {
        early_warning_only: fea.early_warning_only,
        disclaimer: fea.disclaimer,
        body_id,
        peak_von_mises_mpa: fea.peak_von_mises_mpa,
        peak_element_von_mises_mpa: fea.peak_element_von_mises_mpa,
        max_displacement_mm: fea.max_displacement_mm,
        safety_factor: fea.safety_factor,
        convergence: StressConvergenceInfo {
            converged: fea.convergence.converged,
            iterations: fea.convergence.iterations,
            max_iterations: fea.convergence.max_iterations,
            relative_residual: fea.convergence.relative_residual,
            tolerance: fea.convergence.tolerance,
        },
        mesh_stats: StressMeshStatsInfo {
            node_count: fea.mesh_stats.node_count,
            element_count: fea.mesh_stats.element_count,
            boundary_triangle_count: fea.mesh_stats.boundary_triangle_count,
            free_dof_count: fea.mesh_stats.free_dof_count,
            fixed_node_count: fea.mesh_stats.fixed_node_count,
            loaded_node_count: fea.mesh_stats.loaded_node_count,
            mesh_volume_mm3: fea.mesh_stats.mesh_volume_mm3,
        },
        heatmap_applied,
        surface_vertices,
    })
}
