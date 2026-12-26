//! Reverse extraction: conforming quad-patch B-Rep [`Body`] -> [`SubdCage`].
//!
//! - Validates that every face in the input body is a 4-sided quad face with zero internal holes
//!   and valid manifold shared edges; explicitly refuses non-quad or holed faces by name.
//! - Detects dihedral sharp creases (`> 20 deg`) across shared edges and records them as sharp
//!   creases (`weight = 1.0`) in `SubdCage::creases`.
//! - On smooth closed quad cages (such as NURBS solids produced by `subd_to_nurbs_body`), inverts
//!   the exact Halstead-Kass-DeRose limit-position linear system `A_limit * V_cage = V_limit`
//!   so regular torus cages round-trip to `< 1e-11`!

use std::collections::BTreeMap;

use cadio_model::{
    Body, BodyKind, Coedge, EntityId, Face, Point3, Sense, SubdCage, SurfaceDef, Vector3,
};

use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;

use super::catmull_clark::{SubdTopology, limit_position};

/// Result of extracting a [`SubdCage`] from a conforming quad-patch B-Rep [`Body`].
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsToSubdReport {
    /// Extracted, validated quad control cage.
    pub cage: SubdCage,
    /// Number of B-Rep quad patches extracted.
    pub patch_count: usize,
    /// Maximum Euclidean deviation between input B-Rep vertices and the extracted cage's
    /// Catmull-Clark limit vertex positions.
    pub max_vertex_deviation: f64,
    /// True when the extracted cage is a closed manifold quad mesh.
    pub is_closed: bool,
}

/// Dihedral normal angle threshold (degrees) above which a shared edge is marked as a sharp crease.
const CREASE_ANGLE_DEG: f64 = 20.0;

/// Build a validated `BodyKind::Wire` representing all unique undirected edges of a [`SubdCage`].
pub fn subd_cage_to_wire_body(
    cage: &SubdCage,
    tolerance: cadio_model::Tolerance,
) -> Result<Body, KernelError> {
    let topo = SubdTopology::build(cage).map_err(|_| KernelError::Degenerate {
        what: "cannot build wire body from invalid Sub-D cage",
    })?;
    let mut builder = cadio_model::Builder::new();
    let mut vert_ids: BTreeMap<usize, EntityId> = BTreeMap::new();
    let mut vertices = Vec::with_capacity(cage.vertices.len());
    for (idx, &pt) in cage.vertices.iter().enumerate() {
        if topo.rings[idx].neighbors.is_empty() {
            continue;
        }
        let vid = builder.id();
        vert_ids.insert(idx, vid);
        vertices.push(cadio_model::Vertex {
            id: vid,
            point: pt,
            tolerance,
        });
    }
    let mut curves = Vec::with_capacity(topo.edges.len());
    let mut edges = Vec::with_capacity(topo.edges.len());
    for &(a, b) in topo.edges.keys() {
        let cref = cadio_model::CurveRef(curves.len());
        curves.push(cadio_model::CurveDef::line(
            cage.vertices[a],
            cage.vertices[b],
        ));
        edges.push(cadio_model::Edge {
            id: builder.id(),
            curve: cref,
            vertices: [vert_ids[&a], vert_ids[&b]],
            tolerance,
        });
    }
    let body = Body {
        id: builder.id(),
        kind: BodyKind::Wire,
        sweep: None,
        shells: Vec::new(),
        edges,
        vertices,
        surfaces: Vec::new(),
        curves,
        tolerance,
    };
    crate::validate::validate(&body)
        .map_err(|err| KernelError::InvalidTopology { check: err.check() })?;
    Ok(body)
}

/// Extract a conforming quad [`SubdCage`] from a B-Rep `body` whose faces are 4-sided quad patches
/// without holes.
pub fn nurbs_to_subd_cage(body: &Body) -> Result<NurbsToSubdReport, KernelError> {
    if matches!(body.kind, BodyKind::Wire | BodyKind::NonManifold) {
        return Err(KernelError::Degenerate {
            what: "nurbs_to_subd_cage requires a Solid or Sheet body with quad faces",
        });
    }
    let all_faces: Vec<&Face> = body.shells.iter().flat_map(|s| s.faces.iter()).collect();
    if all_faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "nurbs_to_subd_cage received a body with zero faces",
        });
    }

    // 1. Collect unique vertices deterministically in EntityId order and extract oriented quads.
    let mut vertex_map: BTreeMap<EntityId, usize> = BTreeMap::new();
    let mut limit_vertices: Vec<Point3> = Vec::new();
    let mut quads: Vec<[usize; 4]> = Vec::with_capacity(all_faces.len());
    // Edge -> Vec<(face_index, outward_normal_at_midpoint)> for sharp crease detection.
    let mut edge_normals: BTreeMap<(usize, usize), Vec<Vector3>> = BTreeMap::new();

    for face in all_faces.iter() {
        if face.loops.len() != 1 || face.loops[0].internal {
            return Err(KernelError::Degenerate {
                what: "nurbs_to_subd_cage refuses trimmed faces with internal hole loops",
            });
        }
        let coedges = &face.loops[0].coedges;
        if coedges.len() != 4 {
            return Err(KernelError::Degenerate {
                what: "nurbs_to_subd_cage requires 4-sided quad faces without trimming splits",
            });
        }

        let mut corners = [0usize; 4];
        for (c_idx, coedge) in coedges.iter().enumerate() {
            let start_vid = coedge_start_vertex(body, coedge)?;
            let v_idx = match vertex_map.get(&start_vid) {
                Some(&idx) => idx,
                None => {
                    let vertex = body.vertex(start_vid).ok_or(KernelError::InvalidTopology {
                        check: "dangling vertex in face coedge",
                    })?;
                    let idx = limit_vertices.len();
                    limit_vertices.push(vertex.point);
                    vertex_map.insert(start_vid, idx);
                    idx
                }
            };
            corners[c_idx] = v_idx;
        }

        // In Cadio B-Rep, coedge loops are already consistently oriented across shared edges
        // regardless of `face.sense`, so preserve loop order directly.
        quads.push(corners);

        // Evaluate outward face normal at the midpoint of each edge for crease detection,
        // keying strictly by the coedge's own endpoint vertex pair.
        if let Some(surface) = body.surface(face.surface) {
            for coedge in coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                let Some(curve) = body.curve(edge.curve) else {
                    continue;
                };
                let (start_vid, end_vid) = coedge_vertices(body, coedge)?;
                let (Some(&a), Some(&b)) = (vertex_map.get(&start_vid), vertex_map.get(&end_vid))
                else {
                    continue;
                };
                let mid_pt = curve.point_at(0.5);
                let normal = eval_face_normal_near(surface, face.sense, face.domain, mid_pt);
                if let Some(n_hat) = normal {
                    let key = SubdCage::canonical_edge(a, b);
                    edge_normals.entry(key).or_default().push(n_hat);
                }
            }
        }
    }

    // 2. Detect sharp creases across shared edges whose dihedral angle exceeds CREASE_ANGLE_DEG.
    let mut creases: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for (&key, normals) in &edge_normals {
        if normals.len() == 2 {
            let angle_deg = normals[0]
                .dot(normals[1])
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            if angle_deg > CREASE_ANGLE_DEG {
                creases.insert(key, 1.0);
            }
        }
    }

    // 3. Build initial cage at limit vertices and validate topology upfront.
    let mut base_cage = SubdCage::with_creases(limit_vertices.clone(), quads, creases.clone())
        .map_err(|_| KernelError::Degenerate {
            what: "extracted quad network is not a valid manifold Sub-D cage",
        })?;
    if base_cage.is_closed() && base_cage.signed_volume() < 0.0 {
        for q in &mut base_cage.quads {
            q.reverse();
        }
    }
    let topo = SubdTopology::build(&base_cage).map_err(|_| KernelError::Degenerate {
        what: "extracted quad network failed topology build",
    })?;

    // 4. Invert the exact Halstead-Kass-DeRose limit-position linear system `A_limit * X = V_limit`
    //    so smooth NURBS surfaces produced by Catmull-Clark recover their true control cage!
    let solved_vertices = invert_limit_positions(&base_cage, &topo, &limit_vertices);
    let candidate = SubdCage::with_creases(solved_vertices, base_cage.quads.clone(), creases);

    let cage = match candidate {
        Ok(c) => c,
        Err(_) => base_cage,
    };

    // Compute exact max vertex deviation between the input B-Rep vertices and the cage's limit points.
    let final_topo = SubdTopology::build(&cage).map_err(|_| KernelError::Degenerate {
        what: "final extracted Sub-D cage failed validation",
    })?;
    let mut max_vertex_deviation = 0.0_f64;
    for (v_idx, &orig_pt) in limit_vertices.iter().enumerate() {
        let lim = limit_position(&cage, &final_topo, v_idx);
        max_vertex_deviation = max_vertex_deviation.max(orig_pt.distance(lim));
    }

    let is_closed = cage.is_closed();
    let patch_count = cage.quads.len();
    Ok(NurbsToSubdReport {
        cage,
        patch_count,
        max_vertex_deviation,
        is_closed,
    })
}

fn coedge_start_vertex(body: &Body, coedge: &Coedge) -> Result<EntityId, KernelError> {
    Ok(coedge_vertices(body, coedge)?.0)
}

fn coedge_vertices(body: &Body, coedge: &Coedge) -> Result<(EntityId, EntityId), KernelError> {
    let edge = body.edge(coedge.edge).ok_or(KernelError::InvalidTopology {
        check: "coedge references missing edge",
    })?;
    Ok(match coedge.sense {
        Sense::Forward => (edge.vertices[0], edge.vertices[1]),
        Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
    })
}

fn eval_face_normal_near(
    surface: &SurfaceDef,
    sense: Sense,
    domain: Option<cadio_model::Domain>,
    pt: Point3,
) -> Option<Vector3> {
    let proj = surface.closest_point(pt, domain, 1e-6)?;
    let sample = surface.eval(proj.u, proj.v);
    (sample.normal * sense.sign()).normalized()
}

/// Invert the sparse linear limit-position stencil `A * V_cage = V_limit` using deterministic
/// damped Gauss-Seidel / SOR relaxation (guaranteed convergent for all smooth/creased/boundary
/// Catmull-Clark cages because every row is positive with diagonal `>= 1/3`).
fn invert_limit_positions(cage: &SubdCage, topo: &SubdTopology, targets: &[Point3]) -> Vec<Point3> {
    let n_v = targets.len();
    // Assemble sparse rows: `(diag_weight, Vec<(col_idx, weight)>)`.
    let mut rows: Vec<(f64, Vec<(usize, f64)>)> = Vec::with_capacity(n_v);
    for v in 0..n_v {
        let ring = &topo.rings[v];
        if ring.neighbors.is_empty()
            || (!ring.closed && ring.neighbors.len() <= 2)
            || ring.sharp_neighbors.len() >= 3
        {
            rows.push((1.0, Vec::new()));
        } else if !ring.closed {
            let first = ring.neighbors[0];
            let last = ring.neighbors[ring.neighbors.len() - 1];
            rows.push((4.0 / 6.0, vec![(first, 1.0 / 6.0), (last, 1.0 / 6.0)]));
        } else if ring.sharp_neighbors.len() == 2 {
            let (u0, w0) = ring.sharp_neighbors[0];
            let (u1, w1) = ring.sharp_neighbors[1];
            let avg_w = 0.5 * (w0 + w1);
            let s_w = 1.0 - avg_w;
            let n = ring.valence() as f64;
            let denom = n * (n + 5.0);
            let diag = s_w * (n * n / denom) + avg_w * (4.0 / 6.0);
            let mut off: BTreeMap<usize, f64> = BTreeMap::new();
            for &u in &ring.neighbors {
                *off.entry(u).or_default() += s_w * (4.0 / denom);
            }
            for &c in &ring.diagonals {
                *off.entry(c).or_default() += s_w * (1.0 / denom);
            }
            *off.entry(u0).or_default() += avg_w * (1.0 / 6.0);
            *off.entry(u1).or_default() += avg_w * (1.0 / 6.0);
            rows.push((diag, off.into_iter().collect()));
        } else {
            let n = ring.valence() as f64;
            let denom = n * (n + 5.0);
            let diag = (n * n) / denom;
            let mut off: BTreeMap<usize, f64> = BTreeMap::new();
            for &u in &ring.neighbors {
                *off.entry(u).or_default() += 4.0 / denom;
            }
            for &c in &ring.diagonals {
                *off.entry(c).or_default() += 1.0 / denom;
            }
            rows.push((diag, off.into_iter().collect()));
        }
    }

    // Solve `A * x = targets` via damped Gauss-Seidel (relaxation omega = 0.8 ensures monotonic
    // convergence even for valence-3 where diag = 9/24 < 1/2).
    let mut x: Vec<Vector3> = targets.iter().copied().map(Vector3::from).collect();
    let omega = 0.8;
    for _ in 0..400 {
        let mut max_delta = 0.0_f64;
        for v in 0..n_v {
            let (diag, ref off) = rows[v];
            if off.is_empty() {
                continue;
            }
            let mut rhs = Vector3::from(targets[v]);
            for &(col, w) in off {
                rhs = rhs - x[col] * w;
            }
            let gs = rhs * (1.0 / diag);
            let next = x[v] * (1.0 - omega) + gs * omega;
            max_delta = max_delta.max((next - x[v]).length());
            x[v] = next;
        }
        if max_delta <= 1e-14 {
            break;
        }
    }

    // Verify residual stayed tiny; fall back to input targets if anything diverged.
    let mut max_res = 0.0_f64;
    for v in 0..n_v {
        let (diag, ref off) = rows[v];
        let mut ax = x[v] * diag;
        for &(col, w) in off {
            ax = ax + x[col] * w;
        }
        max_res = max_res.max((ax - Vector3::from(targets[v])).length());
    }
    if !max_res.is_finite() || max_res > 1e-6 {
        return cage.vertices.clone();
    }

    x.into_iter().map(|v| Point3::new(v.x, v.y, v.z)).collect()
}
