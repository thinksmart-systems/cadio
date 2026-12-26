//! Deterministic Catmull-Clark quad-mesh topology, subdivision step, exact Halstead-Kass-DeRose
//! limit positions, and exact discrete-Fourier limit tangent eigenbasis.

use std::collections::BTreeMap;

use cadio_model::{Point3, SubdCage, SubdError, Vector3};

/// Incident edge topology record for an undirected edge `(min, max)`.
#[derive(Clone, Debug)]
pub struct EdgeInfo {
    /// Incident quad indices (1 for boundary, 2 for interior).
    pub faces: Vec<usize>,
    /// Crease sharpness in `[0.0, 1.0]`.
    pub crease: f64,
}

/// Ordered counter-clockwise 1-ring around a single cage vertex.
#[derive(Clone, Debug)]
pub struct VertexRing {
    /// True when the vertex is strictly interior (incident quads form a closed fan).
    pub closed: bool,
    /// Adjacent vertex indices ordered CCW around the vertex.
    /// For closed rings `neighbors.len() == quads.len()`.
    /// For boundary rings `neighbors.len() == quads.len() + 1`.
    pub neighbors: Vec<usize>,
    /// Opposite diagonal corner of each incident quad `j` (`quad[j] = [v, neighbors[j], diagonals[j], neighbors[j+1]]`).
    pub diagonals: Vec<usize>,
    /// Incident quad indices ordered CCW around the vertex.
    pub quads: Vec<usize>,
    /// Incident crease edges as `(neighbor_vertex, weight)` for edges with `weight > 0.0`.
    pub sharp_neighbors: Vec<(usize, f64)>,
}

impl VertexRing {
    /// Number of incident edges (`neighbors.len()`).
    pub fn valence(&self) -> usize {
        self.neighbors.len()
    }

    /// True if this vertex is a smooth interior regular vertex (valence 4, zero incident creases).
    pub fn is_smooth_regular(&self) -> bool {
        self.closed && self.neighbors.len() == 4 && self.sharp_neighbors.is_empty()
    }
}

/// Deterministic indexed incidence topology for a validated [`SubdCage`].
#[derive(Clone, Debug)]
pub struct SubdTopology {
    pub edges: BTreeMap<(usize, usize), EdgeInfo>,
    pub rings: Vec<VertexRing>,
}

impl SubdTopology {
    /// Build deterministic CCW vertex rings and edge adjacency for a validated `cage`.
    pub fn build(cage: &SubdCage) -> Result<Self, SubdError> {
        cage.validate()?;

        let mut edges: BTreeMap<(usize, usize), EdgeInfo> = BTreeMap::new();
        // Directed half-edge `(from, to)` -> `(quad_idx, opposite_diag, next_ccw_nbr)`.
        let mut outgoing: BTreeMap<(usize, usize), (usize, usize, usize)> = BTreeMap::new();
        let mut vertex_out_nbrs: Vec<Vec<usize>> = vec![Vec::new(); cage.vertices.len()];
        let mut vertex_in_nbrs: Vec<Vec<usize>> = vec![Vec::new(); cage.vertices.len()];

        for (q_idx, quad) in cage.quads.iter().enumerate() {
            for k in 0..4 {
                let a = quad[k];
                let b = quad[(k + 1) % 4];
                let diag = quad[(k + 2) % 4];
                let prev = quad[(k + 3) % 4];
                let key = SubdCage::canonical_edge(a, b);
                let crease = cage.crease_weight(a, b);
                edges
                    .entry(key)
                    .or_insert_with(|| EdgeInfo {
                        faces: Vec::new(),
                        crease,
                    })
                    .faces
                    .push(q_idx);
                // Inside quad `q_idx`, at vertex `a`: outgoing spoke `a -> b` advances CCW to `a -> prev`
                // with diagonal `diag`.
                outgoing.insert((a, b), (q_idx, diag, prev));
                vertex_out_nbrs[a].push(b);
                vertex_in_nbrs[a].push(prev);
            }
        }

        let mut rings = Vec::with_capacity(cage.vertices.len());
        for v in 0..cage.vertices.len() {
            let outs = &vertex_out_nbrs[v];
            if outs.is_empty() {
                rings.push(VertexRing {
                    closed: false,
                    neighbors: Vec::new(),
                    diagonals: Vec::new(),
                    quads: Vec::new(),
                    sharp_neighbors: Vec::new(),
                });
                continue;
            }

            // A boundary starting spoke `u` is one where `(v -> u)` is an outgoing spoke of a quad
            // but `u` is NOT an incoming `prev` spoke of another quad at `v`.
            let boundary_start = outs
                .iter()
                .copied()
                .filter(|u| !vertex_in_nbrs[v].contains(u))
                .min();

            let closed = boundary_start.is_none();
            let start_nbr = boundary_start
                .or_else(|| outs.iter().copied().min())
                .unwrap_or(outs[0]);

            let mut neighbors = Vec::new();
            let mut diagonals = Vec::new();
            let mut quads = Vec::new();
            let mut cur = start_nbr;
            let limit = outs.len() + 1;
            for _ in 0..limit {
                neighbors.push(cur);
                if let Some(&(q_idx, diag, next_ccw)) = outgoing.get(&(v, cur)) {
                    quads.push(q_idx);
                    diagonals.push(diag);
                    cur = next_ccw;
                    if closed && cur == start_nbr {
                        break;
                    }
                } else {
                    break;
                }
            }

            let mut sharp_neighbors = Vec::new();
            for &nbr in &neighbors {
                let w = cage.crease_weight(v, nbr);
                if w > 0.0 {
                    sharp_neighbors.push((nbr, w));
                }
            }

            rings.push(VertexRing {
                closed,
                neighbors,
                diagonals,
                quads,
                sharp_neighbors,
            });
        }

        Ok(Self { edges, rings })
    }

    /// True if quad `q_idx` has 4 smooth regular interior corners and zero creases in its 1-ring.
    pub fn is_regular_quad(&self, cage: &SubdCage, q_idx: usize) -> bool {
        let quad = cage.quads[q_idx];
        for &v in &quad {
            if !self.rings[v].is_smooth_regular() {
                return false;
            }
        }
        true
    }

    /// True if every quad in the cage is regular and closed (e.g. a regular torus).
    pub fn is_all_regular(&self, cage: &SubdCage) -> bool {
        cage.is_closed() && (0..cage.quads.len()).all(|q| self.is_regular_quad(cage, q))
    }

    /// True if any vertex has `valence != 4` or is non-smooth/boundary.
    pub fn has_extraordinary_or_boundary(&self, cage: &SubdCage) -> bool {
        !self.is_all_regular(cage)
    }

    /// Indices of extraordinary (non-regular smooth interior) corners inside `quad`.
    pub fn extraordinary_corners(&self, cage: &SubdCage, q_idx: usize) -> Vec<usize> {
        let quad = cage.quads[q_idx];
        (0..4)
            .filter(|&c| !self.rings[quad[c]].is_smooth_regular())
            .collect()
    }
}

/// Perform one deterministic Catmull-Clark subdivision step on a validated [`SubdCage`].
///
/// Every input quad splits into 4 quads, isolating every extraordinary vertex (`valence != 4`)
/// so that in any closed mesh every refined quad has at most one extraordinary corner.
pub fn catmull_clark_step(cage: &SubdCage) -> Result<SubdCage, SubdError> {
    let topo = SubdTopology::build(cage)?;
    let n_verts = cage.vertices.len();
    let n_quads = cage.quads.len();

    // 1. Face points: centroid of each quad.
    let mut face_points = Vec::with_capacity(n_quads);
    for quad in &cage.quads {
        let sum = quad.iter().fold(Vector3::ZERO, |acc, &v| {
            acc + Vector3::from(cage.vertices[v])
        });
        let c = sum * 0.25;
        face_points.push(Point3::new(c.x, c.y, c.z));
    }

    // 2. Edge points in deterministic BTreeMap order.
    let mut edge_point_idx: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut edge_points: Vec<Point3> = Vec::with_capacity(topo.edges.len());
    let mut next_creases: BTreeMap<(usize, usize), f64> = BTreeMap::new();

    for (&key, info) in &topo.edges {
        let pa = Vector3::from(cage.vertices[key.0]);
        let pb = Vector3::from(cage.vertices[key.1]);
        let sharp_mid = (pa + pb) * 0.5;
        let pt_vec = if info.faces.len() == 1 || info.crease >= 1.0 {
            sharp_mid
        } else {
            let f0 = Vector3::from(face_points[info.faces[0]]);
            let f1 = Vector3::from(face_points[info.faces[1]]);
            let smooth = (pa + pb + f0 + f1) * 0.25;
            if info.crease > 0.0 {
                smooth * (1.0 - info.crease) + sharp_mid * info.crease
            } else {
                smooth
            }
        };
        let new_vid = n_verts + n_quads + edge_points.len();
        edge_point_idx.insert(key, new_vid);
        edge_points.push(Point3::new(pt_vec.x, pt_vec.y, pt_vec.z));

        // Propagate crease sharpness onto both child half-edges.
        if info.crease > 0.0 {
            let child_w = if info.crease >= 1.0 {
                1.0
            } else {
                (info.crease - 0.25).max(0.0)
            };
            if child_w > 0.0 {
                next_creases.insert(SubdCage::canonical_edge(key.0, new_vid), child_w);
                next_creases.insert(SubdCage::canonical_edge(key.1, new_vid), child_w);
            }
        }
    }

    // 3. Updated original vertex points.
    let mut new_vertices = Vec::with_capacity(n_verts + n_quads + edge_points.len());
    for v in 0..n_verts {
        let ring = &topo.rings[v];
        let pv = Vector3::from(cage.vertices[v]);
        let updated = if ring.neighbors.is_empty() {
            pv
        } else if !ring.closed {
            // Boundary vertex: valence 2 corner stays pinned; smooth boundary uses 1/8, 6/8, 1/8.
            if ring.neighbors.len() <= 2 {
                pv
            } else {
                let first = Vector3::from(cage.vertices[ring.neighbors[0]]);
                let last = Vector3::from(cage.vertices[ring.neighbors[ring.neighbors.len() - 1]]);
                pv * 0.75 + (first + last) * 0.125
            }
        } else if ring.sharp_neighbors.len() >= 3 {
            // Dart/corner with >= 3 sharp creases: pin to corner.
            pv
        } else {
            let n = ring.valence() as f64;
            let sum_nbr = ring.neighbors.iter().fold(Vector3::ZERO, |acc, &u| {
                acc + Vector3::from(cage.vertices[u])
            });
            let sum_face = ring
                .quads
                .iter()
                .fold(Vector3::ZERO, |acc, &q| acc + Vector3::from(face_points[q]));
            let smooth =
                pv * ((n - 2.0) / n) + sum_nbr * (1.0 / (n * n)) + sum_face * (1.0 / (n * n));
            if ring.sharp_neighbors.len() == 2 {
                let (u0, w0) = ring.sharp_neighbors[0];
                let (u1, w1) = ring.sharp_neighbors[1];
                let avg_w = 0.5 * (w0 + w1);
                let crease_pt = pv * 0.75
                    + (Vector3::from(cage.vertices[u0]) + Vector3::from(cage.vertices[u1])) * 0.125;
                smooth * (1.0 - avg_w) + crease_pt * avg_w
            } else {
                smooth
            }
        };
        new_vertices.push(Point3::new(updated.x, updated.y, updated.z));
    }

    // Append face points then edge points in deterministic order.
    new_vertices.extend(face_points);
    new_vertices.extend(edge_points);

    // 4. Emit 4 child quads per input quad preserving CCW orientation.
    let mut new_quads = Vec::with_capacity(n_quads * 4);
    for (q_idx, quad) in cage.quads.iter().enumerate() {
        let f_vid = n_verts + q_idx;
        let e01 = edge_point_idx[&SubdCage::canonical_edge(quad[0], quad[1])];
        let e12 = edge_point_idx[&SubdCage::canonical_edge(quad[1], quad[2])];
        let e23 = edge_point_idx[&SubdCage::canonical_edge(quad[2], quad[3])];
        let e30 = edge_point_idx[&SubdCage::canonical_edge(quad[3], quad[0])];
        new_quads.push([quad[0], e01, f_vid, e30]);
        new_quads.push([quad[1], e12, f_vid, e01]);
        new_quads.push([quad[2], e23, f_vid, e12]);
        new_quads.push([quad[3], e30, f_vid, e23]);
    }

    SubdCage::with_creases(new_vertices, new_quads, next_creases)
}

/// Exact linear stencil `(diag_weight, Vec<(neighbor_idx, weight)>)` giving the subdivision-
/// invariant Catmull-Clark limit surface position of a vertex from its 1-ring.
///
/// Accounts for finite semi-sharp crease decay (`w -> max(0, w - 0.25)` per step until every
/// remaining crease is `0.0` or `>= 1.0`) as well as smooth, infinitely-sharp (`>= 1.0`), dart,
/// corner, and boundary stencils so `limit_position(cage, v) == limit_position(catmull_clark_step(cage), v)`
/// holds identically across all refinement levels.
pub(crate) fn limit_position_stencil(ring: &VertexRing) -> (f64, Vec<(usize, f64)>) {
    if ring.neighbors.is_empty() {
        return (1.0, Vec::new());
    }
    if !ring.closed {
        if ring.neighbors.len() <= 2 {
            return (1.0, Vec::new());
        }
        let first = ring.neighbors[0];
        let last = ring.neighbors[ring.neighbors.len() - 1];
        return (4.0 / 6.0, vec![(first, 1.0 / 6.0), (last, 1.0 / 6.0)]);
    }

    let n = ring.valence();
    let nf = n as f64;
    let mut w = vec![0.0_f64; n];
    for &(nbr, cw) in &ring.sharp_neighbors {
        if let Some(pos) = ring.neighbors.iter().position(|&u| u == nbr) {
            w[pos] = cw;
        }
    }

    let has_fractional = w.iter().any(|&cw| cw > 0.0 && cw < 1.0);
    let sharp_count = w.iter().filter(|&&cw| cw >= 1.0).count();

    if !has_fractional && sharp_count != 1 {
        if sharp_count >= 3 {
            return (1.0, Vec::new());
        }
        if sharp_count == 2 {
            let sharp_nbrs: Vec<usize> = (0..n)
                .filter(|&j| w[j] >= 1.0)
                .map(|j| ring.neighbors[j])
                .collect();
            return (
                4.0 / 6.0,
                vec![(sharp_nbrs[0], 1.0 / 6.0), (sharp_nbrs[1], 1.0 / 6.0)],
            );
        }
        let denom = nf * (nf + 5.0);
        let diag = (nf * nf) / denom;
        let mut off: BTreeMap<usize, f64> = BTreeMap::new();
        for &u in &ring.neighbors {
            *off.entry(u).or_default() += 4.0 / denom;
        }
        for &c in &ring.diagonals {
            *off.entry(c).or_default() += 1.0 / denom;
        }
        return (diag, off.into_iter().collect());
    }

    // General exact 1-ring linear propagation for fractional creases (0 < w < 1) and darts
    // (exactly 1 infinitely-sharp incident crease). Because every Catmull-Clark refinement step
    // of a vertex and its 1-ring depends solely on its current 1-ring (v, u[0..n], c[0..n]) and
    // incident crease weights, advancing local basis rows until all fractional creases decay
    // (<= 4 steps) yields the exact subdivision-invariant linear stencil.
    let k_slots = 1 + 2 * n;
    let mut v_row = vec![0.0_f64; k_slots];
    v_row[0] = 1.0;
    let mut u_rows = vec![vec![0.0_f64; k_slots]; n];
    let mut c_rows = vec![vec![0.0_f64; k_slots]; n];
    for j in 0..n {
        u_rows[j][1 + j] = 1.0;
        c_rows[j][1 + n + j] = 1.0;
    }

    let step_one_ring = |v_r: &mut Vec<f64>,
                         u_r: &mut Vec<Vec<f64>>,
                         c_r: &mut Vec<Vec<f64>>,
                         weights: &mut Vec<f64>| {
        let mut f_r = vec![vec![0.0_f64; k_slots]; n];
        for j in 0..n {
            let next_j = (j + 1) % n;
            for k in 0..k_slots {
                f_r[j][k] = 0.25 * (v_r[k] + u_r[j][k] + c_r[j][k] + u_r[next_j][k]);
            }
        }

        let mut e_r = vec![vec![0.0_f64; k_slots]; n];
        let mut next_w = vec![0.0_f64; n];
        for j in 0..n {
            let prev_j = (j + n - 1) % n;
            let cw = weights[j];
            for k in 0..k_slots {
                let sharp = 0.5 * (v_r[k] + u_r[j][k]);
                if cw >= 1.0 {
                    e_r[j][k] = sharp;
                } else {
                    let smooth = 0.25 * (v_r[k] + u_r[j][k] + f_r[prev_j][k] + f_r[j][k]);
                    e_r[j][k] = if cw > 0.0 {
                        smooth * (1.0 - cw) + sharp * cw
                    } else {
                        smooth
                    };
                }
            }
            next_w[j] = if cw >= 1.0 {
                1.0
            } else if cw > 0.0 {
                (cw - 0.25).max(0.0)
            } else {
                0.0
            };
        }

        let active_sharp: Vec<(usize, f64)> = weights
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, cw)| cw > 0.0)
            .collect();
        let mut next_v = vec![0.0_f64; k_slots];
        if active_sharp.len() >= 3 {
            next_v.copy_from_slice(v_r);
        } else {
            let inv_n2 = 1.0 / (nf * nf);
            let self_coeff = (nf - 2.0) / nf;
            for k in 0..k_slots {
                let sum_u: f64 = (0..n).map(|j| u_r[j][k]).sum();
                let sum_f: f64 = (0..n).map(|j| f_r[j][k]).sum();
                let smooth_v = v_r[k] * self_coeff + sum_u * inv_n2 + sum_f * inv_n2;
                next_v[k] = if active_sharp.len() == 2 {
                    let (s0, w0) = active_sharp[0];
                    let (s1, w1) = active_sharp[1];
                    let avg_w = 0.5 * (w0 + w1);
                    let crease_v = 0.75 * v_r[k] + 0.125 * (u_r[s0][k] + u_r[s1][k]);
                    smooth_v * (1.0 - avg_w) + crease_v * avg_w
                } else {
                    smooth_v
                };
            }
        }

        *v_r = next_v;
        *u_r = e_r;
        *c_r = f_r;
        *weights = next_w;
    };

    // 1. Decay all fractional creases (at most 4 steps because each step subtracts 0.25).
    for _ in 0..4 {
        if !w.iter().any(|&cw| cw > 0.0 && cw < 1.0) {
            break;
        }
        step_one_ring(&mut v_row, &mut u_rows, &mut c_rows, &mut w);
    }

    // 2. Apply exact terminal limit stencil once all remaining creases are 0.0 or 1.0.
    let final_sharp: Vec<usize> = (0..n).filter(|&j| w[j] >= 1.0).collect();
    let lim_row = match final_sharp.len() {
        0 => {
            let denom = nf * (nf + 5.0);
            let mut out = vec![0.0_f64; k_slots];
            for k in 0..k_slots {
                let sum_u: f64 = (0..n).map(|j| u_rows[j][k]).sum();
                let sum_c: f64 = (0..n).map(|j| c_rows[j][k]).sum();
                out[k] = (nf * nf * v_row[k] + 4.0 * sum_u + sum_c) / denom;
            }
            out
        }
        1 => {
            for _ in 0..96 {
                let mut spread = 0.0_f64;
                for u_row in &u_rows {
                    for (&u_val, &v_val) in u_row.iter().zip(&v_row) {
                        spread = spread.max((u_val - v_val).abs());
                    }
                }
                if spread <= 1e-15 {
                    break;
                }
                step_one_ring(&mut v_row, &mut u_rows, &mut c_rows, &mut w);
            }
            v_row
        }
        2 => {
            let s0 = final_sharp[0];
            let s1 = final_sharp[1];
            (0..k_slots)
                .map(|k| (4.0 * v_row[k] + u_rows[s0][k] + u_rows[s1][k]) / 6.0)
                .collect()
        }
        _ => v_row,
    };

    let diag = lim_row[0];
    let mut off: BTreeMap<usize, f64> = BTreeMap::new();
    for j in 0..n {
        let wu = lim_row[1 + j];
        if wu.abs() > 1e-15 {
            *off.entry(ring.neighbors[j]).or_default() += wu;
        }
        let wc = lim_row[1 + n + j];
        if wc.abs() > 1e-15 {
            *off.entry(ring.diagonals[j]).or_default() += wc;
        }
    }
    (diag, off.into_iter().collect())
}

/// Exact Catmull-Clark limit surface position of vertex `v` (Halstead-Kass-DeRose 1993 +
/// DeRose-Kass-Truong 1998 finite semi-sharp crease decay).
pub fn limit_position(cage: &SubdCage, topo: &SubdTopology, v: usize) -> Point3 {
    let (diag, off) = limit_position_stencil(&topo.rings[v]);
    let mut acc = Vector3::from(cage.vertices[v]) * diag;
    for (u, w) in off {
        acc = acc + Vector3::from(cage.vertices[u]) * w;
    }
    Point3::new(acc.x, acc.y, acc.z)
}

/// Exact Catmull-Clark limit tangent basis `(t1, t2, unit_normal)` at a smooth closed interior
/// vertex `v` of arbitrary valence `n >= 3` via the discrete-Fourier subdivision eigenbasis.
///
/// The `k`-th spoke direction `r_k = cos(2*pi*k/n) * t1 + sin(2*pi*k/n) * t2` lies identically
/// in the limit tangent plane and satisfies `r_{k+1} + r_{k-1} = 2 * cos(2*pi/n) * r_k`.
pub fn limit_tangents(
    cage: &SubdCage,
    topo: &SubdTopology,
    v: usize,
) -> Option<(Vector3, Vector3, Vector3)> {
    let ring = &topo.rings[v];
    let n = ring.valence();
    if !ring.closed || n < 3 {
        return None;
    }
    let nf = n as f64;
    let c = (std::f64::consts::PI / nf).cos();
    let alpha = c + (c * c + 4.0).sqrt();
    let beta = 1.0;

    let mut t1 = Vector3::ZERO;
    let mut t2 = Vector3::ZERO;
    for j in 0..n {
        let theta_e = std::f64::consts::TAU * (j as f64) / nf;
        let theta_c = std::f64::consts::TAU * (j as f64 + 0.5) / nf;
        let pe = Vector3::from(cage.vertices[ring.neighbors[j]]);
        let pc = Vector3::from(cage.vertices[ring.diagonals[j]]);
        t1 = t1 + pe * (alpha * theta_e.cos()) + pc * (beta * theta_c.cos());
        t2 = t2 + pe * (alpha * theta_e.sin()) + pc * (beta * theta_c.sin());
    }
    let normal = t1.cross(t2).normalized()?;
    Some((t1, t2, normal))
}
