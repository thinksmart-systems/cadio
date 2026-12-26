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

/// Exact Catmull-Clark limit surface position of vertex `v` (Halstead-Kass-DeRose 1993).
pub fn limit_position(cage: &SubdCage, topo: &SubdTopology, v: usize) -> Point3 {
    let ring = &topo.rings[v];
    let pv = Vector3::from(cage.vertices[v]);
    if ring.neighbors.is_empty() {
        return cage.vertices[v];
    }
    if !ring.closed {
        if ring.neighbors.len() <= 2 {
            return cage.vertices[v];
        }
        let first = Vector3::from(cage.vertices[ring.neighbors[0]]);
        let last = Vector3::from(cage.vertices[ring.neighbors[ring.neighbors.len() - 1]]);
        let p = (pv * 4.0 + first + last) * (1.0 / 6.0);
        return Point3::new(p.x, p.y, p.z);
    }
    if ring.sharp_neighbors.len() >= 3 {
        return cage.vertices[v];
    }

    let n = ring.valence() as f64;
    let sum_e = ring.neighbors.iter().fold(Vector3::ZERO, |acc, &u| {
        acc + Vector3::from(cage.vertices[u])
    });
    let sum_c = ring.diagonals.iter().fold(Vector3::ZERO, |acc, &c| {
        acc + Vector3::from(cage.vertices[c])
    });
    let smooth = (pv * (n * n) + sum_e * 4.0 + sum_c) * (1.0 / (n * (n + 5.0)));

    let p = if ring.sharp_neighbors.len() == 2 {
        let (u0, w0) = ring.sharp_neighbors[0];
        let (u1, w1) = ring.sharp_neighbors[1];
        let avg_w = 0.5 * (w0 + w1);
        let crease_lim =
            (pv * 4.0 + Vector3::from(cage.vertices[u0]) + Vector3::from(cage.vertices[u1]))
                * (1.0 / 6.0);
        smooth * (1.0 - avg_w) + crease_lim * avg_w
    } else {
        smooth
    };
    Point3::new(p.x, p.y, p.z)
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
