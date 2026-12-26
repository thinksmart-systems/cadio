//! Pure-Rust conceptual modal CAE (`K * phi = omega^2 * M * phi`).
//!
//! Solves natural vibration frequencies (Hz) and mass-normalized mode shapes for a single closed,
//! manifold solid [`Body`] using quadratic TET10 midpoint promotion (preventing slender-beam shear
//! locking) and a zero-BLAS, zero-`unsafe`, `wasm32`-clean shift-invert subspace + Jacobi solver.
//!
//! Every [`ModalResult`] unconditionally carries `early_warning_only: true` and
//! [`EARLY_WARNING_DISCLAIMER`].

pub mod eigensolver;
pub mod mass;

use std::collections::BTreeSet;

use cadio_model::{Body, FaceId, Point3, Vector3};
use serde::{Deserialize, Serialize};

use super::mesh;
use super::types::{EARLY_WARNING_DISCLAIMER, FeaError, FeaMeshConfig};

/// Isotropic linear-elastic material constants including mass density for modal analysis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModalMaterial {
    /// Young's modulus `E` in MPa (`N / mm^2`). Must be finite and `> 0`.
    pub youngs_modulus_mpa: f64,
    /// Poisson's ratio `nu` in `[0.0, 0.5)`.
    pub poisson_ratio: f64,
    /// Mass density `rho` in `kg / m^3`. Must be finite and `> 0`.
    pub density_kg_m3: f64,
}

impl ModalMaterial {
    pub const fn new(youngs_modulus_mpa: f64, poisson_ratio: f64, density_kg_m3: f64) -> Self {
        Self {
            youngs_modulus_mpa,
            poisson_ratio,
            density_kg_m3,
        }
    }

    /// 6061-T6 aluminum preset (`E = 68,900 MPa`, `nu = 0.33`, `rho = 2,700 kg/m^3`).
    pub const fn aluminum_6061() -> Self {
        Self {
            youngs_modulus_mpa: 68_900.0,
            poisson_ratio: 0.33,
            density_kg_m3: 2_700.0,
        }
    }

    /// Structural carbon steel preset (`E = 200,000 MPa`, `nu = 0.30`, `rho = 7,850 kg/m^3`).
    pub const fn structural_steel() -> Self {
        Self {
            youngs_modulus_mpa: 200_000.0,
            poisson_ratio: 0.30,
            density_kg_m3: 7_850.0,
        }
    }

    /// Validate material elasticity and density constants upfront.
    pub fn validate(&self) -> Result<(), FeaError> {
        if !self.youngs_modulus_mpa.is_finite() || self.youngs_modulus_mpa <= 0.0 {
            return Err(FeaError::InvalidMaterial {
                reason: format!(
                    "Young's modulus E must be finite and > 0 MPa (got {})",
                    self.youngs_modulus_mpa
                ),
            });
        }
        if !self.poisson_ratio.is_finite() || self.poisson_ratio < 0.0 || self.poisson_ratio >= 0.5
        {
            return Err(FeaError::InvalidMaterial {
                reason: format!(
                    "Poisson's ratio nu must be finite and in [0.0, 0.5) (got {})",
                    self.poisson_ratio
                ),
            });
        }
        if !self.density_kg_m3.is_finite() || self.density_kg_m3 <= 0.0 {
            return Err(FeaError::InvalidMaterial {
                reason: format!(
                    "material density_kg_m3 must be finite and > 0 (got {})",
                    self.density_kg_m3
                ),
            });
        }
        Ok(())
    }
}

/// Input specification for [`solve_modal_analysis`].
#[derive(Clone, Debug, PartialEq)]
pub struct ModalRequest {
    pub material: ModalMaterial,
    pub fixed_faces: Vec<FaceId>,
    /// Number of lowest vibration modes to compute (`>= 1`).
    pub num_modes: usize,
    /// Mesh configuration for the base tetrahedral mesh prior to TET10 midpoint promotion.
    pub mesh: FeaMeshConfig,
    /// Relative eigen-residual stopping tolerance (default `1e-5`).
    pub eigen_tolerance: f64,
    /// Maximum subspace iteration count (default `60`).
    pub max_subspace_iterations: usize,
}

impl ModalRequest {
    /// Construct a default modal analysis request with compact TET10-friendly base mesh sizing.
    pub fn new(material: ModalMaterial, fixed_faces: Vec<FaceId>, num_modes: usize) -> Self {
        Self {
            material,
            fixed_faces,
            num_modes,
            mesh: default_modal_mesh_config(),
            eigen_tolerance: 1e-5,
            max_subspace_iterations: 60,
        }
    }
}

/// Default tetrahedral base-mesh configuration tuned for quadratic TET10 modal accuracy and speed.
pub fn default_modal_mesh_config() -> FeaMeshConfig {
    FeaMeshConfig {
        element_size_mm: None,
        target_elements_per_axis: 2,
        max_nodes: 200,
        pcg_tolerance: 1e-10,
        max_iterations: 4_000,
    }
}

/// One extracted natural vibration mode (frequency + mass-normalized mode shape).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModalMode {
    /// 1-based mode index (`1` = fundamental natural frequency).
    pub mode_index: usize,
    /// Natural frequency `f = omega / (2 * pi)` in Hertz (`Hz`).
    pub frequency_hz: f64,
    /// Angular frequency `omega` in `rad/s`.
    pub angular_frequency_rad_s: f64,
    /// Generalized eigenvalue `lambda = omega^2` in `rad^2/s^2`.
    pub eigenvalue: f64,
    /// Peak nodal Euclidean displacement magnitude in the mass-normalized mode shape.
    pub max_modal_amplitude: f64,
    /// Mass-normalized modal displacement vector per TET10 node (`phi^T M phi = 1`).
    pub nodal_displacements: Vec<Vector3>,
}

/// Mesh and solver telemetry for conceptual modal CAE.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModalMeshStats {
    pub corner_node_count: usize,
    pub tet10_node_count: usize,
    pub element_count: usize,
    pub boundary_triangle_count: usize,
    pub free_dof_count: usize,
    pub fixed_node_count: usize,
    pub mesh_volume_mm3: f64,
    pub total_mass_kg: f64,
}

/// Convergence and mass-orthogonality verification telemetry for [`ModalResult`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModalConvergence {
    pub converged: bool,
    pub subspace_iterations: usize,
    pub max_relative_residual: f64,
    pub max_orthogonality_error: f64,
    pub tolerance: f64,
}

/// Deterministic output of [`solve_modal_analysis`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModalResult {
    /// Always `true`: marks this result as an early-warning conceptual estimate only.
    pub early_warning_only: bool,
    /// Mandatory human-readable non-certification disclaimer.
    pub disclaimer: String,
    /// Extracted modes sorted ascending by natural frequency (Hz).
    pub modes: Vec<ModalMode>,
    /// Nodal coordinates corresponding 1-to-1 with each mode's `nodal_displacements`.
    pub node_positions: Vec<Point3>,
    pub mesh_stats: ModalMeshStats,
    pub convergence: ModalConvergence,
}

/// Solve the generalized symmetric modal eigenproblem `K * phi = omega^2 * M * phi` for a single
/// closed, manifold solid [`Body`].
#[tracing::instrument(level = "debug", skip_all)]
pub fn solve_modal_analysis(body: &Body, request: &ModalRequest) -> Result<ModalResult, FeaError> {
    // 1. Validate material (including strictly positive finite density) and mode count.
    request.material.validate()?;
    if request.num_modes == 0 {
        return Err(FeaError::InvalidMaterial {
            reason: "modal analysis requires `num_modes >= 1` (got 0)".to_owned(),
        });
    }

    // 2. Validate closed single-shell manifold solid contract.
    mesh::validate_body_contract(body)?;

    // 3. Validate fixed boundary faces.
    if request.fixed_faces.is_empty() {
        return Err(FeaError::UnderConstrained {
            reason: "at least one fixed boundary face is required for modal analysis".to_owned(),
        });
    }
    let known_faces: BTreeSet<FaceId> = body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .map(|f| f.face_id())
        .collect();
    for &fid in &request.fixed_faces {
        if !known_faces.contains(&fid) {
            return Err(FeaError::UnknownFace { face_id: fid });
        }
    }

    // 4. Build deterministic conforming TET4 base mesh and promote to quadratic TET10.
    let tet4_mesh = mesh::build_tet_mesh(body, &request.mesh)?;
    let tet10_mesh = mass::promote_to_tet10(&tet4_mesh, &request.fixed_faces)?;

    // 5. Assemble quadratic TET10 SPD stiffness `K_free` and exact consistent mass `M_free`.
    let system = mass::assemble_tet10_modal_system(&tet10_mesh, &request.material)?;

    // 6. Solve lowest `num_modes` eigenpairs via pure-Rust shift-invert subspace + Jacobi.
    let solution = eigensolver::solve_generalized_eigen(
        &system.k_free,
        &system.m_free,
        request.num_modes,
        request.eigen_tolerance,
        request.max_subspace_iterations,
        request.mesh.max_iterations,
    )?;

    // 7. Reconstruct full nodal mode-shape vectors and natural frequencies in Hz.
    let mut modes = Vec::with_capacity(solution.eigenvalues.len());
    for (idx, (&lambda, vec_free)) in solution
        .eigenvalues
        .iter()
        .zip(solution.eigenvectors.iter())
        .enumerate()
    {
        let omega = lambda.max(0.0).sqrt();
        let freq_hz = omega / std::f64::consts::TAU;
        let mut nodal_displacements = vec![Vector3::ZERO; system.n_nodes];
        let mut max_amp = 0.0_f64;
        for (node_i, slot) in nodal_displacements.iter_mut().enumerate() {
            let ux = system.dof_map[node_i * 3].map_or(0.0, |d| vec_free[d]);
            let uy = system.dof_map[node_i * 3 + 1].map_or(0.0, |d| vec_free[d]);
            let uz = system.dof_map[node_i * 3 + 2].map_or(0.0, |d| vec_free[d]);
            let disp = Vector3::new(ux, uy, uz);
            let mag = disp.length();
            if mag > max_amp {
                max_amp = mag;
            }
            *slot = disp;
        }
        modes.push(ModalMode {
            mode_index: idx + 1,
            frequency_hz: freq_hz,
            angular_frequency_rad_s: omega,
            eigenvalue: lambda,
            max_modal_amplitude: max_amp,
            nodal_displacements,
        });
    }

    // Total mass in kg: `volume_mm3 * 1e-9 m^3/mm^3 * density_kg_m3`.
    let total_mass_kg = system.mesh_volume_mm3 * 1e-9 * request.material.density_kg_m3;

    Ok(ModalResult {
        early_warning_only: true,
        disclaimer: EARLY_WARNING_DISCLAIMER.to_owned(),
        modes,
        node_positions: tet10_mesh.nodes,
        mesh_stats: ModalMeshStats {
            corner_node_count: tet10_mesh.corner_node_count,
            tet10_node_count: system.n_nodes,
            element_count: system.element_count,
            boundary_triangle_count: system.boundary_triangle_count,
            free_dof_count: system.n_free,
            fixed_node_count: system.fixed_node_count,
            mesh_volume_mm3: system.mesh_volume_mm3,
            total_mass_kg,
        },
        convergence: ModalConvergence {
            converged: true,
            subspace_iterations: solution.iterations,
            max_relative_residual: solution.max_relative_residual,
            max_orthogonality_error: solution.max_orthogonality_error,
            tolerance: request.eigen_tolerance,
        },
    })
}

/// Closed-form Euler-Bernoulli 1st bending frequency (Hz) for a fixed-free rectangular cantilever
/// beam of length `length_mm`, width `width_mm`, thickness `thickness_mm` (bending about thickness),
/// Young's modulus `youngs_modulus_mpa`, and density `density_kg_m3`.
pub fn euler_bernoulli_cantilever_first_hz(
    length_mm: f64,
    width_mm: f64,
    thickness_mm: f64,
    youngs_modulus_mpa: f64,
    density_kg_m3: f64,
) -> f64 {
    const BETA1_L: f64 = 1.875_104_068_711_961;
    let area = width_mm * thickness_mm;
    let inertia = width_mm * thickness_mm.powi(3) / 12.0;
    let rho = density_kg_m3 * mass::KG_PER_M3_TO_TONNE_PER_MM3;
    (BETA1_L * BETA1_L / (std::f64::consts::TAU * length_mm * length_mm))
        * (youngs_modulus_mpa * inertia / (rho * area)).sqrt()
}
