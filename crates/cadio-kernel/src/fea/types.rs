//! Public data contracts and typed errors for early-warning linear-elastic static FEA.

use std::fmt;

use cadio_model::{BodyKind, FaceId, Point3, Vector3};
use serde::{Deserialize, Serialize};

/// Mandatory disclaimer attached to every [`FeaResult`].
pub const EARLY_WARNING_DISCLAIMER: &str =
    "Early-warning estimate only — not for safety-critical certification";

/// Isotropic linear-elastic material constants in engineering `(mm, N, MPa)` units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeaMaterial {
    /// Young's modulus `E` in MPa (`N / mm^2`). Must be finite and strictly positive.
    pub youngs_modulus_mpa: f64,
    /// Poisson's ratio `nu` (dimensionless). Must be finite and within `[0.0, 0.5)`.
    pub poisson_ratio: f64,
    /// Yield strength in MPa used for the safety-factor estimate (`yield / peak_von_mises`).
    pub yield_strength_mpa: f64,
}

impl FeaMaterial {
    /// Construct a material, validating constants later in [`solve_static_stress`](crate::fea::solve_static_stress).
    pub const fn new(youngs_modulus_mpa: f64, poisson_ratio: f64, yield_strength_mpa: f64) -> Self {
        Self {
            youngs_modulus_mpa,
            poisson_ratio,
            yield_strength_mpa,
        }
    }

    /// Structural carbon steel preset (`E = 200,000 MPa`, `nu = 0.30`, `yield = 250 MPa`).
    pub const fn structural_steel() -> Self {
        Self {
            youngs_modulus_mpa: 200_000.0,
            poisson_ratio: 0.30,
            yield_strength_mpa: 250.0,
        }
    }

    /// 6061-T6 aluminum preset (`E = 68,900 MPa`, `nu = 0.33`, `yield = 276 MPa`).
    pub const fn aluminum_6061() -> Self {
        Self {
            youngs_modulus_mpa: 68_900.0,
            poisson_ratio: 0.33,
            yield_strength_mpa: 276.0,
        }
    }

    /// Validate material constants before meshing or solving.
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
        if !self.yield_strength_mpa.is_finite() || self.yield_strength_mpa <= 0.0 {
            return Err(FeaError::InvalidMaterial {
                reason: format!(
                    "yield strength must be finite and > 0 MPa (got {})",
                    self.yield_strength_mpa
                ),
            });
        }
        Ok(())
    }
}

/// Kind of external static load applied uniformly across a boundary face.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum FaceLoadKind {
    /// Total force vector in Newtons distributed uniformly over the face area.
    Force(Vector3),
    /// Uniform normal pressure in MPa (`N / mm^2`). Positive pressure acts inward (`-normal`).
    Pressure(f64),
}

/// One static boundary load targeting a specific B-Rep face.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaceLoad {
    pub face_id: FaceId,
    pub kind: FaceLoadKind,
}

impl FaceLoad {
    pub const fn force(face_id: FaceId, force_n: Vector3) -> Self {
        Self {
            face_id,
            kind: FaceLoadKind::Force(force_n),
        }
    }

    pub const fn pressure(face_id: FaceId, pressure_mpa: f64) -> Self {
        Self {
            face_id,
            kind: FaceLoadKind::Pressure(pressure_mpa),
        }
    }
}

/// Deterministic meshing and solver controls for [`solve_static_stress`](crate::fea::solve_static_stress).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeaMeshConfig {
    /// Optional target element edge length in mm. When `None`, derived from the body's shortest
    /// bounding-box span divided by `target_elements_per_axis`.
    pub element_size_mm: Option<f64>,
    /// Target number of element divisions across the body's shortest bounding-box axis.
    pub target_elements_per_axis: usize,
    /// Upper bound on background grid nodes to keep solves bounded and responsive.
    pub max_nodes: usize,
    /// Relative residual stopping tolerance (`||r||_2 / ||b||_2 <= pcg_tolerance`) for PCG.
    pub pcg_tolerance: f64,
    /// Maximum PCG iterations before refusing with [`FeaError::SolverDidNotConverge`].
    pub max_iterations: usize,
}

impl Default for FeaMeshConfig {
    fn default() -> Self {
        Self {
            element_size_mm: None,
            target_elements_per_axis: 4,
            max_nodes: 4_500,
            pcg_tolerance: 1e-8,
            max_iterations: 4_000,
        }
    }
}

/// Complete input specification for [`solve_static_stress`](crate::fea::solve_static_stress).
#[derive(Clone, Debug, PartialEq)]
pub struct FeaRequest {
    pub material: FeaMaterial,
    pub fixed_faces: Vec<FaceId>,
    pub loads: Vec<FaceLoad>,
    pub mesh: FeaMeshConfig,
}

/// Convergence telemetry from the deterministic PCG solver.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeaConvergence {
    pub converged: bool,
    pub iterations: usize,
    pub max_iterations: usize,
    pub relative_residual: f64,
    pub tolerance: f64,
}

/// Mesh and DOF statistics for the tetrahedral discretization.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeaMeshStats {
    pub node_count: usize,
    pub element_count: usize,
    pub boundary_triangle_count: usize,
    pub free_dof_count: usize,
    pub fixed_node_count: usize,
    pub loaded_node_count: usize,
    pub mesh_volume_mm3: f64,
}

/// Nodal displacement and averaged von Mises stress at one volumetric mesh node.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeaNodeResult {
    pub position: Point3,
    pub displacement: Vector3,
    pub displacement_magnitude_mm: f64,
    pub von_mises_mpa: f64,
}

/// Exterior surface vertex ready for viewport heatmap rendering or surface inspection.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeaSurfaceVertex {
    pub node_index: usize,
    pub position: Point3,
    pub normal: Vector3,
    pub displacement: Vector3,
    pub von_mises_mpa: f64,
    pub face_id: Option<FaceId>,
}

/// Deterministic output of [`solve_static_stress`](crate::fea::solve_static_stress).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeaResult {
    /// Always `true`: marks this result as an early-warning estimate only.
    pub early_warning_only: bool,
    /// Mandatory human-readable scoping disclaimer.
    pub disclaimer: String,
    /// Peak nodal von Mises equivalent stress in MPa.
    pub peak_von_mises_mpa: f64,
    /// Peak element von Mises equivalent stress in MPa.
    pub peak_element_von_mises_mpa: f64,
    /// Maximum Euclidean nodal displacement in mm.
    pub max_displacement_mm: f64,
    /// Estimated static safety factor (`yield_strength_mpa / peak_von_mises_mpa`).
    pub safety_factor: f64,
    pub convergence: FeaConvergence,
    pub mesh_stats: FeaMeshStats,
    /// Deterministic per-node results in canonical node order.
    pub nodes: Vec<FeaNodeResult>,
    /// Exterior boundary vertices with outward normals, displacements, and von Mises stress.
    pub surface_vertices: Vec<FeaSurfaceVertex>,
    /// Outward-wound surface triangles indexing into `surface_vertices`.
    pub surface_triangles: Vec<[usize; 3]>,
}

/// Typed refusals for invalid geometry, boundary conditions, materials, or solver failures.
#[derive(Clone, Debug, PartialEq)]
pub enum FeaError {
    /// Input body is a sheet, wire, or non-manifold complex instead of a closed solid.
    NotASolid { kind: BodyKind },
    /// Input body is open, non-manifold, or failed B-Rep structural validation.
    OpenOrNonManifold { reason: String },
    /// Input body has multiple shells (multi-part / assembly / cavity shell outside single-solid scope).
    MultiShellOrAssembly { shell_count: usize },
    /// Invalid or non-finite isotropic material constant.
    InvalidMaterial { reason: String },
    /// A fixed or loaded `FaceId` does not belong to the input body.
    UnknownFace { face_id: FaceId },
    /// Boundary conditions fail to constrain all 6 rigid-body degrees of freedom.
    UnderConstrained { reason: String },
    /// Load list is empty, non-finite, zero-magnitude, or acts exclusively on fixed nodes.
    InvalidLoad { reason: String },
    /// Volume meshing failed or produced a degenerate / zero-volume discretization.
    DegenerateMesh { reason: String },
    /// PCG failed to converge within `max_iterations` or detected numerical breakdown.
    SolverDidNotConverge {
        iterations: usize,
        relative_residual: f64,
        reason: String,
    },
}

impl fmt::Display for FeaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FeaError::NotASolid { kind } => write!(
                f,
                "single-part solid FEA requires a closed solid body (got {kind:?})"
            ),
            FeaError::OpenOrNonManifold { reason } => {
                write!(f, "body is open or non-manifold: {reason}")
            }
            FeaError::MultiShellOrAssembly { shell_count } => write!(
                f,
                "single-part FEA requires exactly one closed shell (got {shell_count} shells); assemblies and multi-shell bodies are outside early-warning scope"
            ),
            FeaError::InvalidMaterial { reason } => write!(f, "invalid FEA material: {reason}"),
            FeaError::UnknownFace { face_id } => {
                write!(f, "face `{face_id}` does not exist on the target body")
            }
            FeaError::UnderConstrained { reason } => {
                write!(f, "under-constrained boundary conditions: {reason}")
            }
            FeaError::InvalidLoad { reason } => write!(f, "invalid FEA load: {reason}"),
            FeaError::DegenerateMesh { reason } => {
                write!(f, "invalid or degenerate FEA mesh: {reason}")
            }
            FeaError::SolverDidNotConverge {
                iterations,
                relative_residual,
                reason,
            } => write!(
                f,
                "FEA PCG solver did not converge after {iterations} iterations (relative residual {relative_residual:.3e}): {reason}"
            ),
        }
    }
}

impl std::error::Error for FeaError {}
