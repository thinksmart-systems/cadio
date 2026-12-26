//! Pure-Rust quadratic TET10 (and TET4) mass and stiffness matrix assembly for conceptual modal CAE.
//!
//! Promotes a conforming linear `TetMesh` deterministically into 10-node quadratic tetrahedra
//! (TET10) by inserting exact mid-edge nodes, preventing shear locking on slender beams while
//! keeping DOF counts compact for fast pure-Rust solving (`wasm32`-clean, zero `unsafe`).

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{FaceId, Point3, Vector3};

use super::super::mesh::TetMesh;
use super::super::solver::CsrMatrix;
use super::super::types::FeaError;
use super::ModalMaterial;

/// Consistent engineering unit conversion from `kg / m^3` to `tonne / mm^3` (`N * s^2 / mm^4`).
///
/// With lengths in `mm`, forces in `N`, moduli in `MPa = N/mm^2`, and mass in `tonne = 10^3 kg`,
/// `1 N = 1 tonne * mm / s^2`, so `K * phi = omega^2 * M * phi` yields exact `omega` in `rad/s`.
pub const KG_PER_M3_TO_TONNE_PER_MM3: f64 = 1.0e-12;

/// Canonical 6 edges of a 4-node tetrahedron, defining TET10 mid-edge nodes `4..10`.
const TET10_EDGES: [(usize, usize); 6] = [(0, 1), (1, 2), (0, 2), (0, 3), (1, 3), (2, 3)];

/// Promoted 10-node quadratic tetrahedral mesh.
#[derive(Clone, Debug)]
pub(crate) struct Tet10Mesh {
    pub nodes: Vec<Point3>,
    pub tets: Vec<[usize; 10]>,
    pub fixed_nodes: BTreeSet<usize>,
    pub corner_node_count: usize,
    pub boundary_triangle_count: usize,
    pub volume: f64,
}

/// Reduced SPD stiffness `K` and consistent mass `M` matrices on free DOFs.
pub(crate) struct ModalSystem {
    pub k_free: CsrMatrix,
    pub m_free: CsrMatrix,
    pub dof_map: Vec<Option<usize>>,
    pub n_nodes: usize,
    pub n_free: usize,
    pub fixed_node_count: usize,
    pub element_count: usize,
    pub boundary_triangle_count: usize,
    pub mesh_volume_mm3: f64,
}

/// Promote a conforming linear [`TetMesh`] into a quadratic [`Tet10Mesh`], fixing both corner and
/// mid-edge nodes lying on any boundary triangle belonging to `fixed_faces`.
pub(crate) fn promote_to_tet10(
    mesh: &TetMesh,
    fixed_faces: &[FaceId],
) -> Result<Tet10Mesh, FeaError> {
    let mut nodes = mesh.nodes.clone();
    let corner_node_count = nodes.len();
    let mut midpoint_map: BTreeMap<(usize, usize), usize> = BTreeMap::new();

    let mut get_or_insert_mid = |a: usize, b: usize, nodes: &mut Vec<Point3>| -> usize {
        let key = if a < b { (a, b) } else { (b, a) };
        *midpoint_map.entry(key).or_insert_with(|| {
            let pa = nodes[a];
            let pb = nodes[b];
            let idx = nodes.len();
            nodes.push(Point3::new(
                0.5 * (pa.x + pb.x),
                0.5 * (pa.y + pb.y),
                0.5 * (pa.z + pb.z),
            ));
            idx
        })
    };

    let mut tets = Vec::with_capacity(mesh.tets.len());
    for &tet in &mesh.tets {
        let mut q = [0usize; 10];
        q[0] = tet[0];
        q[1] = tet[1];
        q[2] = tet[2];
        q[3] = tet[3];
        for (slot, &(a, b)) in TET10_EDGES.iter().enumerate() {
            q[4 + slot] = get_or_insert_mid(tet[a], tet[b], &mut nodes);
        }
        tets.push(q);
    }

    let fixed_face_set: BTreeSet<FaceId> = fixed_faces.iter().copied().collect();
    let mut fixed_nodes = BTreeSet::new();
    for tri in &mesh.boundary_triangles {
        if tri.face_id.is_some_and(|fid| fixed_face_set.contains(&fid)) {
            let [n0, n1, n2] = tri.nodes;
            fixed_nodes.insert(n0);
            fixed_nodes.insert(n1);
            fixed_nodes.insert(n2);
            for (a, b) in [(n0, n1), (n1, n2), (n2, n0)] {
                let key = if a < b { (a, b) } else { (b, a) };
                if let Some(&mid) = midpoint_map.get(&key) {
                    fixed_nodes.insert(mid);
                }
            }
        }
    }

    verify_rigid_body_constraints_tet10(&nodes, mesh.body_diag, &fixed_nodes)?;

    Ok(Tet10Mesh {
        nodes,
        tets,
        fixed_nodes,
        corner_node_count,
        boundary_triangle_count: mesh.boundary_triangles.len(),
        volume: mesh.volume,
    })
}

/// Assemble reduced SPD TET10 stiffness `K_free` and consistent mass `M_free`.
pub(crate) fn assemble_tet10_modal_system(
    mesh: &Tet10Mesh,
    material: &ModalMaterial,
) -> Result<ModalSystem, FeaError> {
    let n_nodes = mesh.nodes.len();
    let mut dof_map = vec![None; n_nodes * 3];
    let mut n_free = 0usize;
    for node_idx in 0..n_nodes {
        if !mesh.fixed_nodes.contains(&node_idx) {
            for comp in 0..3 {
                dof_map[node_idx * 3 + comp] = Some(n_free);
                n_free += 1;
            }
        }
    }
    if n_free == 0 {
        return Err(FeaError::UnderConstrained {
            reason: "all modal mesh nodes are fixed; no free degrees of freedom remain".to_owned(),
        });
    }

    let d_mat = isotropic_d_matrix(material.youngs_modulus_mpa, material.poisson_ratio);
    let rho_tonne_mm3 = material.density_kg_m3 * KG_PER_M3_TO_TONNE_PER_MM3;
    let m_scalar_ref = tet10_scalar_mass_fractions();

    let mut k_rows: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); n_free];
    let mut m_rows: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); n_free];

    for &tet in &mesh.tets {
        let (volume, grads) = tet4_volume_and_grads(&mesh.nodes, [tet[0], tet[1], tet[2], tet[3]])?;
        let ke = tet10_element_stiffness(volume, &grads, &d_mat);

        let mut local_to_free = [None; 30];
        for (a, &node_idx) in tet.iter().enumerate() {
            for comp in 0..3 {
                local_to_free[a * 3 + comp] = dof_map[node_idx * 3 + comp];
            }
        }

        // Scatter 30x30 element stiffness matrix into global CSR row maps.
        for r_loc in 0..30 {
            let Some(r_glob) = local_to_free[r_loc] else {
                continue;
            };
            let row_map = &mut k_rows[r_glob];
            for c_loc in 0..30 {
                let Some(c_glob) = local_to_free[c_loc] else {
                    continue;
                };
                let val = ke[r_loc][c_loc];
                if val != 0.0 {
                    *row_map.entry(c_glob).or_insert(0.0) += val;
                }
            }
        }

        // Scatter exact closed-form TET10 consistent mass `M_e = (rho * V_e) * M_scalar (x) I_3`.
        let elem_mass = rho_tonne_mm3 * volume;
        for a in 0..10 {
            for b in 0..10 {
                let m_ab = elem_mass * m_scalar_ref[a][b];
                if m_ab == 0.0 {
                    continue;
                }
                for comp in 0..3 {
                    let Some(r_glob) = local_to_free[a * 3 + comp] else {
                        continue;
                    };
                    let Some(c_glob) = local_to_free[b * 3 + comp] else {
                        continue;
                    };
                    *m_rows[r_glob].entry(c_glob).or_insert(0.0) += m_ab;
                }
            }
        }
    }

    let k_free = CsrMatrix::from_row_maps(k_rows)?;
    let m_free = CsrMatrix::from_row_maps(m_rows)?;

    for (row, &diag) in k_free.diag.iter().enumerate() {
        if !diag.is_finite() || diag <= 1e-18 {
            return Err(FeaError::UnderConstrained {
                reason: format!(
                    "modal stiffness matrix is singular at free DOF {row} (diagonal {diag:.3e})"
                ),
            });
        }
    }
    for (row, &diag) in m_free.diag.iter().enumerate() {
        if !diag.is_finite() || diag <= 1e-30 {
            return Err(FeaError::DegenerateMesh {
                reason: format!(
                    "modal mass matrix has non-positive diagonal at free DOF {row} ({diag:.3e})"
                ),
            });
        }
    }

    Ok(ModalSystem {
        k_free,
        m_free,
        dof_map,
        n_nodes,
        n_free,
        fixed_node_count: mesh.fixed_nodes.len(),
        element_count: mesh.tets.len(),
        boundary_triangle_count: mesh.boundary_triangle_count,
        mesh_volume_mm3: mesh.volume,
    })
}

/// Exact TET4 consistent mass matrix `M_e = (rho * V_e / 20) * (I_4 + 1*1^T)` scalar fractions.
#[allow(dead_code)]
pub(crate) fn tet4_scalar_mass_fractions() -> [[f64; 4]; 4] {
    let mut m = [[1.0 / 20.0; 4]; 4];
    for (i, row) in m.iter_mut().enumerate() {
        row[i] = 2.0 / 20.0;
    }
    m
}

/// Exact closed-form TET10 consistent scalar mass matrix fractions `(1 / V_e) * int N_i N_j dV`.
///
/// Row sums: `-1/20` on vertex nodes `0..4`, `+1/5` on mid-edge nodes `4..10`; grand sum = `1.0`.
pub(crate) fn tet10_scalar_mass_fractions() -> [[f64; 10]; 10] {
    const INV_420: f64 = 1.0 / 420.0;
    let mut m = [[0.0_f64; 10]; 10];

    // Vertex-vertex block (0..4 x 0..4)
    for i in 0..4 {
        for j in 0..4 {
            m[i][j] = if i == j { 6.0 * INV_420 } else { INV_420 };
        }
    }

    // Vertex-edge and edge-vertex blocks
    for v in 0..4 {
        for (e_idx, &(a, b)) in TET10_EDGES.iter().enumerate() {
            let val = if v == a || v == b {
                -4.0 * INV_420
            } else {
                -6.0 * INV_420
            };
            m[v][4 + e_idx] = val;
            m[4 + e_idx][v] = val;
        }
    }

    // Edge-edge block (4..10 x 4..10)
    for (ei, &(a1, b1)) in TET10_EDGES.iter().enumerate() {
        for (ej, &(a2, b2)) in TET10_EDGES.iter().enumerate() {
            let val = if ei == ej {
                32.0 * INV_420
            } else if a1 == a2 || a1 == b2 || b1 == a2 || b1 == b2 {
                16.0 * INV_420
            } else {
                8.0 * INV_420
            };
            m[4 + ei][4 + ej] = val;
        }
    }

    m
}

/// Exact 4-point Keast Gauss quadrature for straight-sided TET10 element stiffness matrix (30x30).
fn tet10_element_stiffness(
    volume: f64,
    grads: &[Vector3; 4],
    d_mat: &[[f64; 6]; 6],
) -> [[f64; 30]; 30] {
    let sqrt5 = 5.0_f64.sqrt();
    let alpha = (5.0 + 3.0 * sqrt5) / 20.0;
    let beta = (5.0 - sqrt5) / 20.0;
    let qpts = [
        [alpha, beta, beta, beta],
        [beta, alpha, beta, beta],
        [beta, beta, alpha, beta],
        [beta, beta, beta, alpha],
    ];
    let w = volume * 0.25;

    let mut ke = [[0.0_f64; 30]; 30];
    for l in qpts {
        let mut dn = [Vector3::ZERO; 10];
        for a in 0..4 {
            dn[a] = grads[a] * (4.0 * l[a] - 1.0);
        }
        for (slot, &(a, b)) in TET10_EDGES.iter().enumerate() {
            dn[4 + slot] = (grads[a] * l[b] + grads[b] * l[a]) * 4.0;
        }

        let mut b_mat = [[0.0_f64; 30]; 6];
        for (a, g) in dn.iter().enumerate() {
            let col = a * 3;
            b_mat[0][col] = g.x;
            b_mat[1][col + 1] = g.y;
            b_mat[2][col + 2] = g.z;
            b_mat[3][col] = g.y;
            b_mat[3][col + 1] = g.x;
            b_mat[4][col + 1] = g.z;
            b_mat[4][col + 2] = g.y;
            b_mat[5][col] = g.z;
            b_mat[5][col + 2] = g.x;
        }

        let mut db = [[0.0_f64; 30]; 6];
        for r in 0..6 {
            for c in 0..30 {
                let mut sum = 0.0;
                for k in 0..6 {
                    sum += d_mat[r][k] * b_mat[k][c];
                }
                db[r][c] = sum;
            }
        }

        for r in 0..30 {
            for c in r..30 {
                let mut sum = 0.0;
                for k in 0..6 {
                    sum += b_mat[k][r] * db[k][c];
                }
                ke[r][c] += w * sum;
            }
        }
    }

    for r in 0..30 {
        for c in (r + 1)..30 {
            ke[c][r] = ke[r][c];
        }
    }
    ke
}

fn tet4_volume_and_grads(
    nodes: &[Point3],
    tet: [usize; 4],
) -> Result<(f64, [Vector3; 4]), FeaError> {
    let p0 = nodes[tet[0]];
    let p1 = nodes[tet[1]];
    let p2 = nodes[tet[2]];
    let p3 = nodes[tet[3]];

    let e1 = p1 - p0;
    let e2 = p2 - p0;
    let e3 = p3 - p0;
    let six_v = e1.dot(e2.cross(e3));
    if !six_v.is_finite() || six_v <= 1e-18 {
        return Err(FeaError::DegenerateMesh {
            reason: format!(
                "encountered degenerate or inverted tetrahedron in modal assembly (6V = {six_v:.3e})"
            ),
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
    Ok((six_v / 6.0, [g0, g1, g2, g3]))
}

fn isotropic_d_matrix(youngs_modulus_mpa: f64, poisson_ratio: f64) -> [[f64; 6]; 6] {
    let mu = youngs_modulus_mpa / (2.0 * (1.0 + poisson_ratio));
    let lambda =
        youngs_modulus_mpa * poisson_ratio / ((1.0 + poisson_ratio) * (1.0 - 2.0 * poisson_ratio));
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

fn verify_rigid_body_constraints_tet10(
    nodes: &[Point3],
    body_diag: f64,
    fixed_nodes: &BTreeSet<usize>,
) -> Result<(), FeaError> {
    if fixed_nodes.len() < 3 {
        return Err(FeaError::UnderConstrained {
            reason: format!(
                "fixed boundary faces mapped to only {} nodes; at least 3 non-collinear fixed nodes are required",
                fixed_nodes.len()
            ),
        });
    }
    let pts: Vec<Point3> = fixed_nodes.iter().map(|&idx| nodes[idx]).collect();
    let p0 = pts[0];
    let mut best_d2 = 0.0_f64;
    let mut p1 = p0;
    for &p in &pts[1..] {
        let d2 = (p - p0).dot(p - p0);
        if d2 > best_d2 {
            best_d2 = d2;
            p1 = p;
        }
    }
    let min_span = body_diag * 1e-6;
    if best_d2 <= min_span * min_span {
        return Err(FeaError::UnderConstrained {
            reason: "fixed boundary nodes collapse to a single point".to_owned(),
        });
    }
    let e01 = p1 - p0;
    let mut max_area2_sq = 0.0_f64;
    for &p in &pts[1..] {
        let c = e01.cross(p - p0);
        let c2 = c.dot(c);
        if c2 > max_area2_sq {
            max_area2_sq = c2;
        }
    }
    let min_area2 = body_diag * body_diag * 1e-10;
    if max_area2_sq <= min_area2 * min_area2 {
        return Err(FeaError::UnderConstrained {
            reason: "fixed boundary nodes are collinear (rotational rigid-body mode unconstrained)"
                .to_owned(),
        });
    }
    Ok(())
}
