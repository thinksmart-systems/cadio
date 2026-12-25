//! 3D linear tetrahedral (TET4) finite element stiffness assembly, load integration,
//! rigid-body DOF verification, and Cauchy / von Mises stress recovery.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{FaceId, Point3, Vector3};

use super::mesh::TetMesh;
use super::solver::CsrMatrix;
use super::types::{
    FaceLoad, FaceLoadKind, FeaError, FeaMaterial, FeaNodeResult, FeaSurfaceVertex,
};

/// Reduced SPD linear system `K * u_free = f_free` after exact homogeneous Dirichlet elimination.
pub(crate) struct AssembledSystem {
    pub k_free: CsrMatrix,
    pub f_free: Vec<f64>,
    /// Map from full nodal DOF `0..3*N` to reduced free DOF `0..n_free`, or `None` if fixed.
    pub dof_map: Vec<Option<usize>>,
    pub fixed_node_count: usize,
    pub loaded_node_count: usize,
}

/// Recovered nodal and surface stress/displacement fields from a solved FEA system.
pub(crate) struct RecoveredFields {
    pub nodes: Vec<FeaNodeResult>,
    pub surface_vertices: Vec<FeaSurfaceVertex>,
    pub surface_triangles: Vec<[usize; 3]>,
    pub peak_von_mises_mpa: f64,
    pub peak_element_von_mises_mpa: f64,
    pub max_displacement_mm: f64,
}

/// Element gradient / strain-displacement data reused for stiffness assembly and stress recovery.
#[derive(Clone, Copy)]
struct TetGeometry {
    volume: f64,
    grads: [Vector3; 4],
}

/// Assemble the reduced linear-elastic stiffness matrix and consistent nodal load vector.
pub(crate) fn assemble_system(
    mesh: &TetMesh,
    material: &FeaMaterial,
    fixed_faces: &[FaceId],
    loads: &[FaceLoad],
) -> Result<AssembledSystem, FeaError> {
    let fixed_face_set: BTreeSet<FaceId> = fixed_faces.iter().copied().collect();
    let mut fixed_nodes: BTreeSet<usize> = BTreeSet::new();
    for tri in &mesh.boundary_triangles {
        if tri.face_id.is_some_and(|fid| fixed_face_set.contains(&fid)) {
            for &n in &tri.nodes {
                fixed_nodes.insert(n);
            }
        }
    }

    verify_rigid_body_constraints(mesh, &fixed_nodes)?;

    let n_nodes = mesh.nodes.len();
    let mut dof_map = vec![None; n_nodes * 3];
    let mut n_free = 0usize;
    for node_idx in 0..n_nodes {
        if !fixed_nodes.contains(&node_idx) {
            for comp in 0..3 {
                dof_map[node_idx * 3 + comp] = Some(n_free);
                n_free += 1;
            }
        }
    }
    if n_free == 0 {
        return Err(FeaError::UnderConstrained {
            reason: "all mesh nodes are fixed; no free degrees of freedom remain".to_owned(),
        });
    }

    let (f_full, loaded_nodes) = assemble_nodal_loads(mesh, loads)?;
    let mut f_free = vec![0.0_f64; n_free];
    let mut free_load_norm_sq = 0.0_f64;
    for (dof, &val) in f_full.iter().enumerate() {
        if let Some(r) = dof_map[dof] {
            f_free[r] = val;
            free_load_norm_sq += val * val;
        }
    }
    if !free_load_norm_sq.is_finite() || free_load_norm_sq <= 1e-24 {
        return Err(FeaError::InvalidLoad {
            reason: "applied loads produce zero effective force on free degrees of freedom"
                .to_owned(),
        });
    }

    let d_mat = isotropic_constitutive_matrix(material);
    let mut rows: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); n_free];

    for &tet in &mesh.tets {
        let geom = tet_geometry(mesh, tet)?;
        let ke = element_stiffness(&geom, &d_mat);

        let mut local_to_free = [None; 12];
        for (a, &node_idx) in tet.iter().enumerate() {
            for comp in 0..3 {
                local_to_free[a * 3 + comp] = dof_map[node_idx * 3 + comp];
            }
        }

        for r_loc in 0..12 {
            let Some(r_glob) = local_to_free[r_loc] else {
                continue;
            };
            let row_map = &mut rows[r_glob];
            for c_loc in 0..12 {
                let Some(c_glob) = local_to_free[c_loc] else {
                    continue;
                };
                let val = ke[r_loc][c_loc];
                if val != 0.0 {
                    *row_map.entry(c_glob).or_insert(0.0) += val;
                }
            }
        }
    }

    let k_free = CsrMatrix::from_row_maps(rows)?;
    // Verify strictly positive finite diagonal entries (detects disconnected/free-floating components).
    for (row, &diag) in k_free.diag.iter().enumerate() {
        if !diag.is_finite() || diag <= 1e-18 {
            return Err(FeaError::UnderConstrained {
                reason: format!(
                    "stiffness matrix is singular at free DOF {row} (diagonal {diag:.3e})"
                ),
            });
        }
    }

    Ok(AssembledSystem {
        k_free,
        f_free,
        dof_map,
        fixed_node_count: fixed_nodes.len(),
        loaded_node_count: loaded_nodes.len(),
    })
}

/// Ensure fixed boundary nodes include at least 3 non-collinear points to lock all 6 rigid-body modes.
fn verify_rigid_body_constraints(
    mesh: &TetMesh,
    fixed_nodes: &BTreeSet<usize>,
) -> Result<(), FeaError> {
    if fixed_nodes.len() < 3 {
        return Err(FeaError::UnderConstrained {
            reason: format!(
                "fixed boundary faces mapped to only {} mesh nodes; at least 3 non-collinear fixed nodes are required to constrain all 6 rigid-body DOFs",
                fixed_nodes.len()
            ),
        });
    }

    let pts: Vec<Point3> = fixed_nodes.iter().map(|&idx| mesh.nodes[idx]).collect();
    let p0 = pts[0];

    let mut best_dist_sq = 0.0_f64;
    let mut p1 = p0;
    for &p in &pts[1..] {
        let d2 = (p - p0).dot(p - p0);
        if d2 > best_dist_sq {
            best_dist_sq = d2;
            p1 = p;
        }
    }
    let min_span = mesh.body_diag * 1e-6;
    if best_dist_sq <= min_span * min_span {
        return Err(FeaError::UnderConstrained {
            reason: "fixed boundary nodes collapse to a single point (rotational rigid-body modes unconstrained)".to_owned(),
        });
    }

    let e01 = p1 - p0;
    let mut max_area2_sq = 0.0_f64;
    for &p in &pts[1..] {
        let cross = e01.cross(p - p0);
        let c2 = cross.dot(cross);
        if c2 > max_area2_sq {
            max_area2_sq = c2;
        }
    }
    let min_area2 = mesh.body_diag * mesh.body_diag * 1e-10;
    if max_area2_sq <= min_area2 * min_area2 {
        return Err(FeaError::UnderConstrained {
            reason: "fixed boundary nodes are collinear (rotational rigid-body mode about the constraint line is unconstrained)".to_owned(),
        });
    }
    Ok(())
}

/// Integrate uniform force / normal-pressure boundary loads into a consistent nodal force vector.
fn assemble_nodal_loads(
    mesh: &TetMesh,
    loads: &[FaceLoad],
) -> Result<(Vec<f64>, BTreeSet<usize>), FeaError> {
    let mut f_full = vec![0.0_f64; mesh.nodes.len() * 3];
    let mut loaded_nodes = BTreeSet::new();

    for load in loads {
        match load.kind {
            FaceLoadKind::Force(force) => {
                if !force.x.is_finite() || !force.y.is_finite() || !force.z.is_finite() {
                    return Err(FeaError::InvalidLoad {
                        reason: format!(
                            "force vector on face `{}` contains non-finite component",
                            load.face_id
                        ),
                    });
                }
                if force.length() <= 1e-15 {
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

        let face_tris: Vec<_> = mesh
            .boundary_triangles
            .iter()
            .filter(|tri| tri.face_id == Some(load.face_id))
            .collect();
        let total_area: f64 = face_tris.iter().map(|t| t.area).sum();
        if face_tris.is_empty() || !total_area.is_finite() || total_area <= 1e-15 {
            return Err(FeaError::InvalidLoad {
                reason: format!(
                    "loaded face `{}` mapped to zero boundary mesh area",
                    load.face_id
                ),
            });
        }

        for tri in face_tris {
            let nodal_force = match load.kind {
                FaceLoadKind::Force(total_force) => total_force * (tri.area / (3.0 * total_area)),
                FaceLoadKind::Pressure(pressure_mpa) => {
                    // Positive pressure pushes inward against the outward surface normal.
                    tri.normal * (-pressure_mpa * tri.area / 3.0)
                }
            };
            for &node_idx in &tri.nodes {
                f_full[node_idx * 3] += nodal_force.x;
                f_full[node_idx * 3 + 1] += nodal_force.y;
                f_full[node_idx * 3 + 2] += nodal_force.z;
                loaded_nodes.insert(node_idx);
            }
        }
    }

    Ok((f_full, loaded_nodes))
}

/// Recover full nodal displacements, volume-weighted nodal Cauchy & von Mises stresses,
/// peak stress metrics, and exterior surface vertex field.
pub(crate) fn recover_fields(
    mesh: &TetMesh,
    material: &FeaMaterial,
    dof_map: &[Option<usize>],
    u_free: &[f64],
) -> Result<RecoveredFields, FeaError> {
    let n_nodes = mesh.nodes.len();
    let mut u_full = vec![0.0_f64; n_nodes * 3];
    for (dof, &mapped) in dof_map.iter().enumerate() {
        if let Some(r) = mapped {
            let val = u_free[r];
            if !val.is_finite() {
                return Err(FeaError::SolverDidNotConverge {
                    iterations: 0,
                    relative_residual: f64::NAN,
                    reason: "solver produced non-finite displacement".to_owned(),
                });
            }
            u_full[dof] = val;
        }
    }

    let d_mat = isotropic_constitutive_matrix(material);
    let mut nodal_stress_sum = vec![[0.0_f64; 6]; n_nodes];
    let mut nodal_weight_sum = vec![0.0_f64; n_nodes];
    let mut peak_element_vm = 0.0_f64;

    for &tet in &mesh.tets {
        let geom = tet_geometry(mesh, tet)?;
        let b_mat = strain_displacement_matrix(&geom.grads);
        let mut u_e = [0.0_f64; 12];
        for (a, &node_idx) in tet.iter().enumerate() {
            u_e[a * 3] = u_full[node_idx * 3];
            u_e[a * 3 + 1] = u_full[node_idx * 3 + 1];
            u_e[a * 3 + 2] = u_full[node_idx * 3 + 2];
        }
        let mut strain = [0.0_f64; 6];
        for r in 0..6 {
            let mut s = 0.0;
            for c in 0..12 {
                s += b_mat[r][c] * u_e[c];
            }
            strain[r] = s;
        }
        let mut stress = [0.0_f64; 6];
        for r in 0..6 {
            let mut s = 0.0;
            for c in 0..6 {
                s += d_mat[r][c] * strain[c];
            }
            stress[r] = s;
        }
        let elem_vm = von_mises_from_voigt(stress);
        if elem_vm > peak_element_vm {
            peak_element_vm = elem_vm;
        }
        for &node_idx in &tet {
            nodal_weight_sum[node_idx] += geom.volume;
            for k in 0..6 {
                nodal_stress_sum[node_idx][k] += stress[k] * geom.volume;
            }
        }
    }

    let mut nodes = Vec::with_capacity(n_nodes);
    let mut peak_nodal_vm = 0.0_f64;
    let mut max_disp = 0.0_f64;
    for i in 0..n_nodes {
        let disp = Vector3::new(u_full[i * 3], u_full[i * 3 + 1], u_full[i * 3 + 2]);
        let disp_mag = disp.length();
        if disp_mag > max_disp {
            max_disp = disp_mag;
        }
        let w = nodal_weight_sum[i];
        let avg_stress = if w > 0.0 {
            let inv = 1.0 / w;
            [
                nodal_stress_sum[i][0] * inv,
                nodal_stress_sum[i][1] * inv,
                nodal_stress_sum[i][2] * inv,
                nodal_stress_sum[i][3] * inv,
                nodal_stress_sum[i][4] * inv,
                nodal_stress_sum[i][5] * inv,
            ]
        } else {
            [0.0; 6]
        };
        let vm = von_mises_from_voigt(avg_stress);
        if vm > peak_nodal_vm {
            peak_nodal_vm = vm;
        }
        nodes.push(FeaNodeResult {
            position: mesh.nodes[i],
            displacement: disp,
            displacement_magnitude_mm: disp_mag,
            von_mises_mpa: vm,
        });
    }

    // Build exterior surface vertices with area-weighted smooth normals per (node, face_id)
    // so planar corners retain crisp shading while curved faces shade smoothly.
    let mut surface_map: BTreeMap<(usize, Option<FaceId>), usize> = BTreeMap::new();
    let mut normal_accum: Vec<Vector3> = Vec::new();
    let mut surface_vertices: Vec<FeaSurfaceVertex> = Vec::new();
    let mut surface_triangles: Vec<[usize; 3]> = Vec::with_capacity(mesh.boundary_triangles.len());

    for tri in &mesh.boundary_triangles {
        let mut out_tri = [0usize; 3];
        for (slot, &node_idx) in tri.nodes.iter().enumerate() {
            let key = (node_idx, tri.face_id);
            let sv_idx = *surface_map.entry(key).or_insert_with(|| {
                let idx = surface_vertices.len();
                let nr = nodes[node_idx];
                surface_vertices.push(FeaSurfaceVertex {
                    node_index: node_idx,
                    position: nr.position,
                    normal: tri.normal,
                    displacement: nr.displacement,
                    von_mises_mpa: nr.von_mises_mpa,
                    face_id: tri.face_id,
                });
                normal_accum.push(Vector3::ZERO);
                idx
            });
            normal_accum[sv_idx] = normal_accum[sv_idx] + tri.normal * tri.area;
            out_tri[slot] = sv_idx;
        }
        surface_triangles.push(out_tri);
    }

    for (sv, acc) in surface_vertices.iter_mut().zip(normal_accum) {
        if let Some(n) = acc.normalized() {
            sv.normal = n;
        }
    }

    Ok(RecoveredFields {
        nodes,
        surface_vertices,
        surface_triangles,
        peak_von_mises_mpa: peak_nodal_vm,
        peak_element_von_mises_mpa: peak_element_vm,
        max_displacement_mm: max_disp,
    })
}

fn tet_geometry(mesh: &TetMesh, tet: [usize; 4]) -> Result<TetGeometry, FeaError> {
    let p0 = mesh.nodes[tet[0]];
    let p1 = mesh.nodes[tet[1]];
    let p2 = mesh.nodes[tet[2]];
    let p3 = mesh.nodes[tet[3]];

    let e1 = p1 - p0;
    let e2 = p2 - p0;
    let e3 = p3 - p0;
    let six_v = e1.dot(e2.cross(e3));
    if !six_v.is_finite() || six_v <= 1e-18 {
        return Err(FeaError::DegenerateMesh {
            reason: format!("encountered degenerate or inverted tetrahedron (6V = {six_v:.3e})"),
        });
    }
    let inv = 1.0 / six_v;
    let g1 = e2.cross(e3) * inv;
    let g2 = e3.cross(e1) * inv;
    let g3 = e1.cross(e2) * inv;
    let g0 = Vector3::new(
        -(g1.x + g2.x + g3.x),
        -(g1.y + g2.y + g3.y),
        -(g1.z + g2.z + g3.z),
    );

    Ok(TetGeometry {
        volume: six_v / 6.0,
        grads: [g0, g1, g2, g3],
    })
}

fn isotropic_constitutive_matrix(mat: &FeaMaterial) -> [[f64; 6]; 6] {
    let e = mat.youngs_modulus_mpa;
    let nu = mat.poisson_ratio;
    let mu = e / (2.0 * (1.0 + nu));
    let lambda = e * nu / ((1.0 + nu) * (1.0 - 2.0 * nu));
    let c1 = lambda + 2.0 * mu;
    [
        [c1, lambda, lambda, 0.0, 0.0, 0.0],
        [lambda, c1, lambda, 0.0, 0.0, 0.0],
        [lambda, lambda, c1, 0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, mu, 0.0, 0.0],
        [0.0, 0.0, 0.0, 0.0, mu, 0.0],
        [0.0, 0.0, 0.0, 0.0, 0.0, mu],
    ]
}

fn strain_displacement_matrix(grads: &[Vector3; 4]) -> [[f64; 12]; 6] {
    let mut b = [[0.0_f64; 12]; 6];
    for (a, g) in grads.iter().enumerate() {
        let col = a * 3;
        b[0][col] = g.x;
        b[1][col + 1] = g.y;
        b[2][col + 2] = g.z;
        b[3][col] = g.y;
        b[3][col + 1] = g.x;
        b[4][col + 1] = g.z;
        b[4][col + 2] = g.y;
        b[5][col] = g.z;
        b[5][col + 2] = g.x;
    }
    b
}

fn element_stiffness(geom: &TetGeometry, d_mat: &[[f64; 6]; 6]) -> [[f64; 12]; 12] {
    let b_mat = strain_displacement_matrix(&geom.grads);
    let mut db = [[0.0_f64; 12]; 6];
    for r in 0..6 {
        for c in 0..12 {
            let mut sum = 0.0;
            for k in 0..6 {
                sum += d_mat[r][k] * b_mat[k][c];
            }
            db[r][c] = sum;
        }
    }

    let mut ke = [[0.0_f64; 12]; 12];
    for r in 0..12 {
        for c in r..12 {
            let mut sum = 0.0;
            for k in 0..6 {
                sum += b_mat[k][r] * db[k][c];
            }
            let val = geom.volume * sum;
            ke[r][c] = val;
            ke[c][r] = val;
        }
    }
    ke
}

pub(crate) fn von_mises_from_voigt(s: [f64; 6]) -> f64 {
    let d1 = s[0] - s[1];
    let d2 = s[1] - s[2];
    let d3 = s[2] - s[0];
    let shear = s[3] * s[3] + s[4] * s[4] + s[5] * s[5];
    (0.5 * (d1 * d1 + d2 * d2 + d3 * d3) + 3.0 * shear)
        .max(0.0)
        .sqrt()
}
