//! A body's entities by identity, and their neighbours, answered without a scan.
//!
//! `Body::edge` and `Body::vertex` binary-search a sorted list, which is `O(log n)` and falls back to a scan when
//! the list has been reordered. That is the right default — it needs nothing but the body — but an operator that
//! asks thousands of times (`faces_of_edge` in a merge loop, `edges_of_vertex` in a blend walk) should not pay a
//! scan per question. This index is the one-time cost that makes every later question a single array read.
//!
//! It is a **value**: built from a body, invalid after that body changes, holding no reference to it. There is no
//! cache to invalidate and no interior mutability to reason about.

use std::collections::{BTreeMap, BTreeSet};

use crate::topology::{Body, Edge, EdgeId, EntityId, FaceId, Vertex, VertexId};

/// Where each entity of one kind stands, by id, plus its neighbours.
///
/// The dense form is an array read; the sparse form exists because a body is not obliged to have small ids. An id of
/// `u64::MAX` — a malformed body, or a document that once numbered from a counter far away — must not make this
/// index allocate a petabyte, and it must not panic. Both forms answer the same questions; only the cost differs.
#[derive(Clone, Debug, Default, PartialEq)]
enum Table {
    #[default]
    Empty,
    Dense {
        /// `slots[id]` is the position in the body's own vector, or `ABSENT`.
        slots: Vec<u32>,
        /// `start[id]` and `start[id + 1]` bound `id`'s slice of `links`.
        start: Vec<u32>,
        links: Vec<EntityId>,
    },
    Sparse {
        slots: BTreeMap<u64, u32>,
        links: BTreeMap<u64, Vec<EntityId>>,
    },
}

const ABSENT: u32 = u32::MAX;

/// A dense table is worth its width when the ids are close together; past that the sparse form is both smaller and
/// safe. The rule is the ids' **width against the number of them**, not the ids themselves.
fn dense_enough(widest: u64, count: usize) -> bool {
    widest
        .checked_add(1)
        .is_some_and(|width| width <= 4 * count.max(64) as u64)
}

impl Table {
    /// A table of positions: `(id, position)` pairs.
    fn positions(pairs: &[(u64, u32)]) -> Self {
        let Some(widest) = pairs.iter().map(|(id, _)| *id).max() else {
            return Table::Empty;
        };
        if !dense_enough(widest, pairs.len()) {
            return Table::Sparse {
                slots: pairs.iter().copied().collect(),
                links: BTreeMap::new(),
            };
        }
        let mut slots = vec![ABSENT; widest as usize + 1];
        for (id, position) in pairs {
            slots[*id as usize] = *position;
        }
        Table::Dense {
            slots,
            start: Vec::new(),
            links: Vec::new(),
        }
    }

    /// A table of neighbour lists: `(owner, link)` pairs, grouped in the order they are given.
    fn neighbours(pairs: &[(u64, EntityId)]) -> Self {
        let Some(widest) = pairs.iter().map(|(owner, _)| *owner).max() else {
            return Table::Empty;
        };
        let mut grouped: BTreeMap<u64, Vec<EntityId>> = BTreeMap::new();
        for (owner, link) in pairs {
            grouped.entry(*owner).or_default().push(*link);
        }
        if !dense_enough(widest, pairs.len()) {
            return Table::Sparse {
                slots: BTreeMap::new(),
                links: grouped,
            };
        }
        let mut start = vec![0u32; widest as usize + 2];
        for (owner, links) in &grouped {
            start[*owner as usize + 1] += links.len() as u32;
        }
        for index in 1..start.len() {
            start[index] += start[index - 1];
        }
        let mut links = vec![EntityId::new(0); pairs.len()];
        let mut cursor = start.clone();
        for (owner, group) in &grouped {
            for link in group {
                let at = cursor[*owner as usize] as usize;
                links[at] = *link;
                cursor[*owner as usize] += 1;
            }
        }
        Table::Dense {
            slots: Vec::new(),
            start,
            links,
        }
    }

    fn position(&self, id: EntityId) -> Option<usize> {
        match self {
            Table::Empty => None,
            Table::Dense { slots, .. } => {
                let slot = *slots.get(id.value() as usize)?;
                (slot != ABSENT).then_some(slot as usize)
            }
            Table::Sparse { slots, .. } => slots.get(&id.value()).map(|slot| *slot as usize),
        }
    }

    fn neighbours_of(&self, id: EntityId) -> &[EntityId] {
        match self {
            Table::Empty => &[],
            Table::Dense { start, links, .. } => {
                let index = id.value() as usize;
                if index + 1 >= start.len() {
                    return &[];
                }
                let (low, high) = (start[index] as usize, start[index + 1] as usize);
                links.get(low..high).unwrap_or(&[])
            }
            Table::Sparse { links, .. } => links.get(&id.value()).map(Vec::as_slice).unwrap_or(&[]),
        }
    }
}

/// A body's vertices, edges and faces by id, and the two adjacency questions asked of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyIndex {
    vertices: Table,
    edges: Table,
    /// Faces bounding each edge.
    edge_faces: Table,
    /// Edges ending at each vertex.
    vertex_edges: Table,
}

impl BodyIndex {
    pub fn new(body: &Body) -> Self {
        let positions = |ids: Vec<(u64, u32)>| Table::positions(&ids);
        let vertices = positions(
            body.vertices
                .iter()
                .enumerate()
                .map(|(position, vertex)| (vertex.vertex_id().value(), position as u32))
                .collect(),
        );
        let edges = positions(
            body.edges
                .iter()
                .enumerate()
                .map(|(position, edge)| (edge.edge_id().value(), position as u32))
                .collect(),
        );

        // One edge, one face: a face that uses the same edge twice contributes once, because the question is which
        // faces bound the edge and not how many loops mention it.
        let mut edge_face_pairs: Vec<(u64, EntityId)> = Vec::new();
        let mut seen: BTreeSet<(EdgeId, FaceId)> = BTreeSet::new();
        for shell in &body.shells {
            for face in &shell.faces {
                let face_id = face.face_id();
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let edge_id = coedge.edge_id();
                        if seen.insert((edge_id, face_id)) {
                            edge_face_pairs.push((edge_id.value(), face_id.as_entity()));
                        }
                    }
                }
            }
        }

        // One edge, one vertex: a **closed** edge states its single vertex twice (`vertices == [v, v]`), and the
        // answer to "which edges end here" names each edge once. `Body::edges_of_vertex` filters the edge list, so it
        // already answers once; the index has to agree with it.
        let mut vertex_edge_pairs: Vec<(u64, EntityId)> = Vec::new();
        for edge in &body.edges {
            let edge_id = edge.edge_id();
            let mut named: BTreeSet<VertexId> = BTreeSet::new();
            for vertex_id in edge.vertex_ids() {
                if named.insert(vertex_id) {
                    vertex_edge_pairs.push((vertex_id.value(), edge_id.as_entity()));
                }
            }
        }

        Self {
            vertices,
            edges,
            edge_faces: Table::neighbours(&edge_face_pairs),
            vertex_edges: Table::neighbours(&vertex_edge_pairs),
        }
    }

    pub fn vertex<'a>(&self, body: &'a Body, id: EntityId) -> Option<&'a Vertex> {
        body.vertices.get(self.vertices.position(id)?)
    }

    pub fn edge<'a>(&self, body: &'a Body, id: EntityId) -> Option<&'a Edge> {
        body.edges.get(self.edges.position(id)?)
    }

    /// Typed lookup for a [`Vertex`] by [`VertexId`].
    pub fn vertex_by_id<'a>(&self, body: &'a Body, id: VertexId) -> Option<&'a Vertex> {
        self.vertex(body, id.as_entity())
    }

    /// Typed lookup for an [`Edge`] by [`EdgeId`].
    pub fn edge_by_id<'a>(&self, body: &'a Body, id: EdgeId) -> Option<&'a Edge> {
        self.edge(body, id.as_entity())
    }

    /// The faces bounding an edge, in the body's own face order.
    pub fn faces_of_edge(&self, id: EntityId) -> &[EntityId] {
        self.edge_faces.neighbours_of(id)
    }

    /// The edges ending at a vertex, in the body's own edge order.
    pub fn edges_of_vertex(&self, id: EntityId) -> &[EntityId] {
        self.vertex_edges.neighbours_of(id)
    }
}
