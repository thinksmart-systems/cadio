//! Early-warning single-part linear-elastic static FEA solver.
//!
//! Pure Rust, zero `unsafe`, zero host-OS dependencies (`wasm32-unknown-unknown` compatible),
//! and K0 bit-identical deterministic (`BTreeMap`/`BTreeSet` only, fixed traversal order).
//!
//! Scope: a single closed, manifold isotropic solid [`Body`] with declared fixed faces
//! constraining all 6 rigid-body DOFs and at least one uniform force or pressure load face.
//! Results are explicitly flagged as early-warning estimates only and are never certified for
//! safety-critical structural qualification.

mod assemble;
mod mesh;
pub mod modal;
mod solver;
mod types;

use std::collections::BTreeSet;

use cadio_model::{Body, FaceId};

pub use modal::{
    ModalConvergence, ModalMaterial, ModalMeshStats, ModalMode, ModalRequest, ModalResult,
    default_modal_mesh_config, euler_bernoulli_cantilever_first_hz, solve_modal_analysis,
};
pub use types::{
    EARLY_WARNING_DISCLAIMER, FaceLoad, FaceLoadKind, FeaConvergence, FeaError, FeaMaterial,
    FeaMeshConfig, FeaMeshStats, FeaNodeResult, FeaRequest, FeaResult, FeaSurfaceVertex,
};

/// Solve linear-elastic static stress and deflection for a single closed manifold solid [`Body`].
///
/// Coordinates are interpreted in millimetres (`mm`), forces in Newtons (`N`), and moduli,
/// pressures, and stresses in megapascals (`MPa = N / mm^2`).
#[tracing::instrument(level = "debug", skip_all)]
pub fn solve_static_stress(body: &Body, request: &FeaRequest) -> Result<FeaResult, FeaError> {
    // 1. Validate material constants first so bad materials fail fast with a named refusal.
    request.material.validate()?;

    // 2. Validate single-part closed solid contract before referencing topology or meshing.
    mesh::validate_body_contract(body)?;

    // 3. Validate boundary condition and load face references.
    if request.fixed_faces.is_empty() {
        return Err(FeaError::UnderConstrained {
            reason: "at least one fixed boundary face is required to constrain rigid-body motion"
                .to_owned(),
        });
    }
    if request.loads.is_empty() {
        return Err(FeaError::InvalidLoad {
            reason: "at least one force or pressure load face is required".to_owned(),
        });
    }

    let known_faces: BTreeSet<FaceId> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .map(|face| face.face_id())
        .collect();

    for &face_id in &request.fixed_faces {
        if !known_faces.contains(&face_id) {
            return Err(FeaError::UnknownFace { face_id });
        }
    }
    for load in &request.loads {
        if !known_faces.contains(&load.face_id) {
            return Err(FeaError::UnknownFace {
                face_id: load.face_id,
            });
        }
        match load.kind {
            FaceLoadKind::Force(f) => {
                if !f.x.is_finite() || !f.y.is_finite() || !f.z.is_finite() {
                    return Err(FeaError::InvalidLoad {
                        reason: format!(
                            "force vector on face `{}` contains non-finite component",
                            load.face_id
                        ),
                    });
                }
                if f.length() <= 1e-15 {
                    return Err(FeaError::InvalidLoad {
                        reason: format!(
                            "force vector on face `{}` has zero magnitude",
                            load.face_id
                        ),
                    });
                }
            }
            FaceLoadKind::Pressure(p) => {
                if !p.is_finite() {
                    return Err(FeaError::InvalidLoad {
                        reason: format!("pressure on face `{}` is non-finite", load.face_id),
                    });
                }
                if p.abs() <= 1e-15 {
                    return Err(FeaError::InvalidLoad {
                        reason: format!("pressure on face `{}` is zero", load.face_id),
                    });
                }
            }
        }
    }

    // 4. Deterministic conforming tetrahedral volume meshing.
    let tet_mesh = mesh::build_tet_mesh(body, &request.mesh)?;

    // 5. Linear tetrahedral FEM assembly with homogeneous Dirichlet elimination.
    let assembled = assemble::assemble_system(
        &tet_mesh,
        &request.material,
        &request.fixed_faces,
        &request.loads,
    )?;

    // 6. Deterministic SSOR-PCG solve.
    let (u_free, convergence) = solver::solve_pcg(
        &assembled.k_free,
        &assembled.f_free,
        request.mesh.pcg_tolerance,
        request.mesh.max_iterations,
    )?;

    // 7. Stress & displacement field recovery.
    let recovered =
        assemble::recover_fields(&tet_mesh, &request.material, &assembled.dof_map, &u_free)?;

    if !recovered.peak_von_mises_mpa.is_finite() || recovered.peak_von_mises_mpa <= 1e-18 {
        return Err(FeaError::InvalidLoad {
            reason: "solved stress field is zero or non-finite".to_owned(),
        });
    }
    let safety_factor = request.material.yield_strength_mpa / recovered.peak_von_mises_mpa;
    if !safety_factor.is_finite() {
        return Err(FeaError::SolverDidNotConverge {
            iterations: convergence.iterations,
            relative_residual: convergence.relative_residual,
            reason: "computed safety factor is non-finite".to_owned(),
        });
    }

    let mesh_stats = FeaMeshStats {
        node_count: tet_mesh.nodes.len(),
        element_count: tet_mesh.tets.len(),
        boundary_triangle_count: tet_mesh.boundary_triangles.len(),
        free_dof_count: assembled.f_free.len(),
        fixed_node_count: assembled.fixed_node_count,
        loaded_node_count: assembled.loaded_node_count,
        mesh_volume_mm3: tet_mesh.volume,
    };

    Ok(FeaResult {
        early_warning_only: true,
        disclaimer: EARLY_WARNING_DISCLAIMER.to_owned(),
        peak_von_mises_mpa: recovered.peak_von_mises_mpa,
        peak_element_von_mises_mpa: recovered.peak_element_von_mises_mpa,
        max_displacement_mm: recovered.max_displacement_mm,
        safety_factor,
        convergence,
        mesh_stats,
        nodes: recovered.nodes,
        surface_vertices: recovered.surface_vertices,
        surface_triangles: recovered.surface_triangles,
    })
}
