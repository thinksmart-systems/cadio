//! Neutral Catmull-Clark Sub-D control cage and Class-A surfacing contracts.
//!
//! This module owns the format-independent data contracts shared across `cadio-kernel`,
//! `cadio-design`, and `cadio-app`:
//! - [`SubdCage`] with indexed vertices, quad faces, normalized crease weights, and upfront
//!   manifold/orientation/degeneracy validation ([`SubdError`]).
//! - [`FairingBoundaryConstraint`], [`SurfaceContinuityOrder`], and [`SurfaceBoundarySide`]
//!   for variational NURBS fairing and G1/G2/G3 continuity matching.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::geometry::{Point3, Vector3};

/// Boundary continuity lock applied to curve endpoints or surface perimeter rings during
/// variational fairing.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum FairingBoundaryConstraint {
    /// Leave all control points free (anchored only by fidelity damping and `delta_max`).
    Free,
    /// Fix boundary positions (first and last control points / outer perimeter ring).
    #[default]
    C0,
    /// Fix boundary positions and first interior ring so boundary tangents remain invariant.
    G1,
    /// Fix boundary positions and first two interior rings so tangents and curvatures remain invariant.
    G2,
}

impl FairingBoundaryConstraint {
    /// Number of locked control points on each side of a curve or surface direction.
    pub const fn locked_rings(self) -> usize {
        match self {
            Self::Free => 0,
            Self::C0 => 1,
            Self::G1 => 2,
            Self::G2 => 3,
        }
    }

    /// Minimum number of control points required along a faired direction so at least one
    /// interior control point remains free.
    pub const fn min_control_points(self) -> usize {
        match self {
            Self::Free => 3,
            Self::C0 => 3,
            Self::G1 => 5,
            Self::G2 => 7,
        }
    }

    /// Canonical lowercase identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::C0 => "c0",
            Self::G1 => "g1",
            Self::G2 => "g2",
        }
    }
}

/// Target geometric continuity order for surface boundary matching (`match_surface_continuity`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceContinuityOrder {
    /// Tangent-plane continuity (`<= 0.5 deg` normal angle deviation).
    #[default]
    G1,
    /// Curvature continuity (`G1` plus normal-curvature error `<= 1%`).
    G2,
    /// Curvature-derivative continuity (`G1` + `G2` plus rate-of-curvature error `<= 2%`).
    G3,
}

impl SurfaceContinuityOrder {
    /// Minimum cross-boundary polynomial degree required to satisfy this continuity order.
    pub const fn min_degree(self) -> usize {
        match self {
            Self::G1 => 2,
            Self::G2 => 3,
            Self::G3 => 4,
        }
    }

    /// Number of cross-boundary derivative rows beyond row 0 (`C0`) governed by this order.
    pub const fn order_index(self) -> usize {
        match self {
            Self::G1 => 1,
            Self::G2 => 2,
            Self::G3 => 3,
        }
    }

    /// Canonical lowercase identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::G1 => "g1",
            Self::G2 => "g2",
            Self::G3 => "g3",
        }
    }
}

/// One parameter boundary edge of a tensor-product NURBS surface.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceBoundarySide {
    #[default]
    LowU,
    HighU,
    LowV,
    HighV,
}

impl SurfaceBoundarySide {
    /// Canonical lowercase identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LowU => "low_u",
            Self::HighU => "high_u",
            Self::LowV => "low_v",
            Self::HighV => "high_v",
        }
    }
}

/// Deterministic serde encoding for `BTreeMap<(usize, usize), f64>` as a sorted list of
/// `([a, b], weight)` pairs so JSON serialization works cleanly with non-string keys.
mod crease_map_serde {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct CreaseEntry {
        edge: [usize; 2],
        weight: f64,
    }

    pub fn serialize<S>(
        creases: &BTreeMap<(usize, usize), f64>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let entries: Vec<CreaseEntry> = creases
            .iter()
            .map(|(&(a, b), &weight)| CreaseEntry {
                edge: [a, b],
                weight,
            })
            .collect();
        entries.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<BTreeMap<(usize, usize), f64>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let entries = Vec::<CreaseEntry>::deserialize(deserializer)?;
        let mut map = BTreeMap::new();
        for entry in entries {
            let key = SubdCage::canonical_edge(entry.edge[0], entry.edge[1]);
            map.insert(key, entry.weight);
        }
        Ok(map)
    }
}

/// Why a [`SubdCage`] is invalid or outside the manifold quad Catmull-Clark closure.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SubdError {
    /// The cage has no vertices or no quad faces.
    EmptyCage,
    /// A vertex coordinate is NaN or infinite.
    NonFiniteVertex { index: usize },
    /// A quad references a vertex index out of bounds.
    VertexOutOfRange {
        quad: usize,
        corner: usize,
        vertex: usize,
        vertex_count: usize,
    },
    /// A quad repeats the same vertex index.
    DuplicateQuadVertex { quad: usize, vertex: usize },
    /// A quad has zero area or collapsed edges.
    DegenerateQuad { quad: usize },
    /// An undirected edge is shared by more than two quads.
    NonManifoldEdge {
        edge: (usize, usize),
        face_count: usize,
    },
    /// Two quads sharing an edge traverse it in the same direction (inconsistent winding).
    InconsistentWinding {
        edge: (usize, usize),
        quad_a: usize,
        quad_b: usize,
    },
    /// A vertex's incident quads split into disconnected fans (pinched non-manifold vertex).
    NonManifoldVertex { vertex: usize },
    /// A crease key names a vertex index out of range or a self-loop.
    InvalidCreaseVertex {
        edge: (usize, usize),
        vertex_count: usize,
    },
    /// A crease key names an edge not present in the cage topology.
    InvalidCreaseEdge { edge: (usize, usize) },
    /// A crease sharpness weight is non-finite or outside `[0.0, 1.0]`.
    InvalidCreaseWeight { edge: (usize, usize), weight: f64 },
}

impl fmt::Display for SubdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyCage => {
                f.write_str("Sub-D cage is empty: at least 4 vertices and 1 quad are required")
            }
            Self::NonFiniteVertex { index } => {
                write!(f, "Sub-D cage vertex {index} has non-finite coordinates")
            }
            Self::VertexOutOfRange {
                quad,
                corner,
                vertex,
                vertex_count,
            } => write!(
                f,
                "Sub-D quad {quad} corner {corner} references vertex {vertex}, but cage has {vertex_count} vertices"
            ),
            Self::DuplicateQuadVertex { quad, vertex } => write!(
                f,
                "Sub-D quad {quad} repeats vertex {vertex}; every quad must have 4 distinct corners"
            ),
            Self::DegenerateQuad { quad } => write!(
                f,
                "Sub-D quad {quad} is degenerate (collapsed edge or zero area)"
            ),
            Self::NonManifoldEdge { edge, face_count } => write!(
                f,
                "Sub-D edge ({}, {}) is non-manifold: shared by {face_count} quads (maximum 2)",
                edge.0, edge.1
            ),
            Self::InconsistentWinding {
                edge,
                quad_a,
                quad_b,
            } => write!(
                f,
                "Sub-D edge ({}, {}) has inconsistent winding between quads {quad_a} and {quad_b}",
                edge.0, edge.1
            ),
            Self::NonManifoldVertex { vertex } => write!(
                f,
                "Sub-D vertex {vertex} is non-manifold (incident quads do not form a single disk or boundary fan)"
            ),
            Self::InvalidCreaseVertex { edge, vertex_count } => write!(
                f,
                "Sub-D crease edge ({}, {}) references an invalid vertex (vertex count {vertex_count})",
                edge.0, edge.1
            ),
            Self::InvalidCreaseEdge { edge } => write!(
                f,
                "Sub-D crease edge ({}, {}) does not exist in the cage topology",
                edge.0, edge.1
            ),
            Self::InvalidCreaseWeight { edge, weight } => write!(
                f,
                "Sub-D crease edge ({}, {}) has invalid sharpness {weight}; expected finite weight in [0.0, 1.0]",
                edge.0, edge.1
            ),
        }
    }
}

impl std::error::Error for SubdError {}

/// Deterministic Catmull-Clark quad control cage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SubdCage {
    /// Indexed 3D control vertex positions.
    pub vertices: Vec<Point3>,
    /// Oriented quad faces `[v0, v1, v2, v3]` in counter-clockwise outward order.
    pub quads: Vec<[usize; 4]>,
    /// Optional edge crease weights in `[0.0, 1.0]` keyed by normalized `(min, max)` vertex pair.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "crease_map_serde"
    )]
    pub creases: BTreeMap<(usize, usize), f64>,
}

impl SubdCage {
    /// Normalized undirected edge key `(min(a, b), max(a, b))`.
    pub const fn canonical_edge(a: usize, b: usize) -> (usize, usize) {
        if a <= b { (a, b) } else { (b, a) }
    }

    /// Construct and validate a quad [`SubdCage`] with no creases.
    pub fn new(vertices: Vec<Point3>, quads: Vec<[usize; 4]>) -> Result<Self, SubdError> {
        Self::with_creases(vertices, quads, BTreeMap::new())
    }

    /// Construct and validate a quad [`SubdCage`] with optional crease weights.
    pub fn with_creases(
        vertices: Vec<Point3>,
        quads: Vec<[usize; 4]>,
        creases: BTreeMap<(usize, usize), f64>,
    ) -> Result<Self, SubdError> {
        let mut normalized = BTreeMap::new();
        for ((a, b), weight) in creases {
            if a == b || a >= vertices.len() || b >= vertices.len() {
                return Err(SubdError::InvalidCreaseVertex {
                    edge: (a, b),
                    vertex_count: vertices.len(),
                });
            }
            let key = Self::canonical_edge(a, b);
            normalized.insert(key, weight);
        }
        let cage = Self {
            vertices,
            quads,
            creases: normalized,
        };
        cage.validate()?;
        Ok(cage)
    }

    /// Upfront topological and geometric validation of this quad cage.
    pub fn validate(&self) -> Result<(), SubdError> {
        if self.vertices.len() < 4 || self.quads.is_empty() {
            return Err(SubdError::EmptyCage);
        }
        for (index, p) in self.vertices.iter().enumerate() {
            if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
                return Err(SubdError::NonFiniteVertex { index });
            }
        }

        // Map undirected edge -> Vec<(quad_index, directed_from, directed_to)>.
        type EdgeUses = Vec<(usize, usize, usize)>;
        let mut edge_uses: BTreeMap<(usize, usize), EdgeUses> = BTreeMap::new();
        // Map vertex -> incident quads.
        let mut vertex_quads: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

        for (q_idx, quad) in self.quads.iter().enumerate() {
            let mut seen = [usize::MAX; 4];
            for (c_idx, &v) in quad.iter().enumerate() {
                if v >= self.vertices.len() {
                    return Err(SubdError::VertexOutOfRange {
                        quad: q_idx,
                        corner: c_idx,
                        vertex: v,
                        vertex_count: self.vertices.len(),
                    });
                }
                if seen[..c_idx].contains(&v) {
                    return Err(SubdError::DuplicateQuadVertex {
                        quad: q_idx,
                        vertex: v,
                    });
                }
                seen[c_idx] = v;
                vertex_quads.entry(v).or_default().push(q_idx);
            }

            // Reject collapsed edges or zero-area quads.
            let p = quad.map(|v| self.vertices[v]);
            for k in 0..4 {
                if p[k].distance(p[(k + 1) % 4]) <= 1e-12 {
                    return Err(SubdError::DegenerateQuad { quad: q_idx });
                }
            }
            let a1 = (p[1] - p[0]).cross(p[2] - p[0]).length();
            let a2 = (p[2] - p[0]).cross(p[3] - p[0]).length();
            if 0.5 * (a1 + a2) <= 1e-12 {
                return Err(SubdError::DegenerateQuad { quad: q_idx });
            }

            for k in 0..4 {
                let a = quad[k];
                let b = quad[(k + 1) % 4];
                let key = Self::canonical_edge(a, b);
                edge_uses.entry(key).or_default().push((q_idx, a, b));
            }
        }

        for (&edge, uses) in &edge_uses {
            if uses.len() > 2 {
                return Err(SubdError::NonManifoldEdge {
                    edge,
                    face_count: uses.len(),
                });
            }
            if uses.len() == 2 {
                let (qa, a0, a1) = uses[0];
                let (qb, b0, b1) = uses[1];
                if a0 == b0 && a1 == b1 {
                    return Err(SubdError::InconsistentWinding {
                        edge,
                        quad_a: qa,
                        quad_b: qb,
                    });
                }
            }
        }

        // Verify vertex-fan manifoldness: incident quads at each used vertex must form a single
        // edge-connected component around that vertex.
        for (&v, q_list) in &vertex_quads {
            if q_list.len() <= 1 {
                continue;
            }
            let mut visited = BTreeSet::new();
            let mut stack = vec![q_list[0]];
            visited.insert(q_list[0]);
            while let Some(cur_q) = stack.pop() {
                let q = self.quads[cur_q];
                let Some(pos) = q.iter().position(|&id| id == v) else {
                    continue;
                };
                let prev_v = q[(pos + 3) % 4];
                let next_v = q[(pos + 1) % 4];
                for nbr_v in [prev_v, next_v] {
                    let key = Self::canonical_edge(v, nbr_v);
                    if let Some(uses) = edge_uses.get(&key) {
                        for &(other_q, _, _) in uses {
                            if visited.insert(other_q) {
                                stack.push(other_q);
                            }
                        }
                    }
                }
            }
            if visited.len() != q_list.len() {
                return Err(SubdError::NonManifoldVertex { vertex: v });
            }
        }

        for (&edge, &weight) in &self.creases {
            if edge.0 == edge.1 || edge.0 >= self.vertices.len() || edge.1 >= self.vertices.len() {
                return Err(SubdError::InvalidCreaseVertex {
                    edge,
                    vertex_count: self.vertices.len(),
                });
            }
            let key = Self::canonical_edge(edge.0, edge.1);
            if !edge_uses.contains_key(&key) {
                return Err(SubdError::InvalidCreaseEdge { edge: key });
            }
            if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
                return Err(SubdError::InvalidCreaseWeight { edge: key, weight });
            }
        }

        Ok(())
    }

    /// Returns `true` when every edge in the cage is shared by exactly 2 quads (closed manifold).
    pub fn is_closed(&self) -> bool {
        if self.quads.is_empty() {
            return false;
        }
        let mut counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for quad in &self.quads {
            for k in 0..4 {
                let key = Self::canonical_edge(quad[k], quad[(k + 1) % 4]);
                *counts.entry(key).or_default() += 1;
            }
        }
        !counts.is_empty() && counts.values().all(|&count| count == 2)
    }

    /// Number of boundary edges (edges incident to exactly 1 quad).
    pub fn boundary_edge_count(&self) -> usize {
        let mut counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for quad in &self.quads {
            for k in 0..4 {
                let key = Self::canonical_edge(quad[k], quad[(k + 1) % 4]);
                *counts.entry(key).or_default() += 1;
            }
        }
        counts.values().filter(|&&count| count == 1).count()
    }

    /// Number of unique undirected edges incident to `vertex`.
    pub fn vertex_valence(&self, vertex: usize) -> usize {
        let mut neighbors = BTreeSet::new();
        for quad in &self.quads {
            if let Some(pos) = quad.iter().position(|&v| v == vertex) {
                neighbors.insert(quad[(pos + 1) % 4]);
                neighbors.insert(quad[(pos + 3) % 4]);
            }
        }
        neighbors.len()
    }

    /// Crease sharpness in `[0.0, 1.0]` for undirected edge `(a, b)`, defaulting to `0.0`.
    pub fn crease_weight(&self, a: usize, b: usize) -> f64 {
        self.creases
            .get(&Self::canonical_edge(a, b))
            .copied()
            .unwrap_or(0.0)
    }

    /// Signed enclosed volume of the quad cage (computed by splitting each quad into two triangles).
    /// Positive for outward CCW winding on closed cages.
    pub fn signed_volume(&self) -> f64 {
        let mut sum = 0.0;
        for quad in &self.quads {
            let p = quad.map(|v| Vector3::from(self.vertices[v]));
            sum += p[0].dot(p[1].cross(p[2])) + p[0].dot(p[2].cross(p[3]));
        }
        sum / 6.0
    }
}
