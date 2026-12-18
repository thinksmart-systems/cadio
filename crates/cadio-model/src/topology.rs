//! Oriented topology over parametric geometry.
//!
//! A body is shells of faces bounded by ordered, oriented loops of coedges over
//! shared edges and vertices. Display geometry is derived from this; it is never
//! stored here. See `openspec/changes/deliver-precise-kernel/design.md`.

use crate::curve::CurveDef;
use crate::geometry::{Point2, Point3};
use crate::pcurve::PCurve;
use crate::plane::Plane;
use crate::surface::SurfaceDef;
use crate::tolerance::Tolerance;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An opaque identity, never reused and never derived from storage position.
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct EntityId(u64);

impl EntityId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for EntityId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "e{}", self.0)
    }
}

macro_rules! define_typed_id {
    ($(#[$meta:meta])* $name:ident, $prefix:literal) => {
        $(#[$meta])*
        #[repr(transparent)]
        #[derive(
            Serialize,
            Deserialize,
            JsonSchema,
            Clone,
            Copy,
            Debug,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
        )]
        #[serde(transparent)]
        pub struct $name(EntityId);

        impl $name {
            /// Construct a typed topology identity from a raw numeric value.
            pub const fn new(value: u64) -> Self {
                Self(EntityId::new(value))
            }

            /// Wrap an untyped [`EntityId`] as this topology kind.
            pub const fn from_entity(id: EntityId) -> Self {
                Self(id)
            }

            /// Unwrap into the underlying untyped [`EntityId`].
            pub const fn as_entity(self) -> EntityId {
                self.0
            }

            /// Raw numeric identity value.
            pub const fn value(self) -> u64 {
                self.0.value()
            }
        }

        impl From<EntityId> for $name {
            fn from(id: EntityId) -> Self {
                Self(id)
            }
        }

        impl From<$name> for EntityId {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}{}", $prefix, self.0.value())
            }
        }
    };
}

define_typed_id!(
    /// Zero-cost typed identity for a [`Vertex`].
    ///
    /// Prevents accidentally passing an [`EdgeId`], [`FaceId`], or [`BodyId`] where a vertex is expected:
    ///
    /// ```compile_fail
    /// use cadio_model::{EdgeId, VertexId};
    ///
    /// fn takes_vertex(_: VertexId) {}
    /// takes_vertex(EdgeId::new(1));
    /// ```
    VertexId,
    "v"
);

define_typed_id!(
    /// Zero-cost typed identity for an [`Edge`].
    EdgeId,
    "ed"
);

define_typed_id!(
    /// Zero-cost typed identity for a [`Face`].
    FaceId,
    "f"
);

define_typed_id!(
    /// Zero-cost typed identity for a [`Body`].
    BodyId,
    "b"
);

/// Which way a face or coedge runs relative to its underlying definition.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sense {
    #[default]
    Forward,
    Reversed,
}

impl Sense {
    /// Multiplier for an oriented integral.
    pub fn sign(self) -> f64 {
        match self {
            Self::Forward => 1.,
            Self::Reversed => -1.,
        }
    }

    pub fn flipped(self) -> Self {
        match self {
            Sense::Forward => Sense::Reversed,
            Sense::Reversed => Sense::Forward,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceRef(pub usize);

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurveRef(pub usize);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Vertex {
    pub id: EntityId,
    pub point: Point3,
    /// This entity's own tolerance: how far off its stated geometry it may stand and still be the same entity.
    ///
    /// The order is `tol(vertex) ≥ tol(edge) ≥ tol(face)`: a corner may stand further from its exact position than
    /// the edge that ends in it, and an edge further than the patch it bounds, because each must be able to contain
    /// the one it is built from. The body's own tolerance is the widest of the three.
    #[serde(default)]
    pub tolerance: Tolerance,
}

impl Vertex {
    /// Typed identity of this vertex.
    pub const fn vertex_id(&self) -> VertexId {
        VertexId::from_entity(self.id)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Edge {
    pub id: EntityId,
    pub curve: CurveRef,
    pub vertices: [EntityId; 2],
    /// This entity's own tolerance: how far off its stated geometry it may stand and still be the same entity.
    ///
    /// The order is `tol(vertex) ≥ tol(edge) ≥ tol(face)`: a corner may stand further from its exact position than
    /// the edge that ends in it, and an edge further than the patch it bounds, because each must be able to contain
    /// the one it is built from. The body's own tolerance is the widest of the three.
    #[serde(default)]
    pub tolerance: Tolerance,
}

impl Edge {
    /// Typed identity of this edge.
    pub const fn edge_id(&self) -> EdgeId {
        EdgeId::from_entity(self.id)
    }

    /// Typed endpoint vertex identities `[start, end]`.
    pub const fn vertex_ids(&self) -> [VertexId; 2] {
        [
            VertexId::from_entity(self.vertices[0]),
            VertexId::from_entity(self.vertices[1]),
        ]
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Coedge {
    pub edge: EntityId,
    pub sense: Sense,
    /// This rim's curve in the **face's own parameter plane**: the rim as geometry rather than as the
    /// samples it used to be stored as.
    ///
    /// It always runs the same way as its edge — `t: 0 -> 1` matches `edge.curve.point_at(t)` — and
    /// `sense` flips both, so a coedge never reads one curve forwards and the other backwards
    /// (docs/adr/0037). `None` when the topology was built from 3D curves alone, which is what every
    /// construction that cannot state the rim says.
    #[serde(default)]
    pub pcurve: Option<PCurve>,
}

impl Coedge {
    /// Typed identity of the edge referenced by this coedge.
    pub const fn edge_id(&self) -> EdgeId {
        EdgeId::from_entity(self.edge)
    }

    /// The point at `t` on this coedge's rim, in the direction the coedge runs.
    ///
    /// A `Reversed` coedge runs its pcurve backwards, the same `1.0 - t` it applies to its edge: one
    /// orientation for both curves, or a face would be trimmed in one plane and built in the other.
    pub fn pcurve_at(&self, t: f64) -> Option<Point2> {
        let pcurve = self.pcurve.as_ref()?;
        Some(match self.sense {
            Sense::Forward => pcurve.point_at(t),
            Sense::Reversed => pcurve.point_at(1.0 - t),
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Loop {
    /// Ordered: the order is the loop's direction, not a hint.
    pub coedges: Vec<Coedge>,
    /// Where the loop turns: the coedge index at which it starts running back along the other rim of a
    /// band. A lens face walks one rim and then the other, so the two are this loop's two halves; without
    /// the index a mesher would have to guess the turn from the points, which is a guess about geometry
    /// where the topology already knows the answer.
    #[serde(default)]
    pub split: Option<usize>,
    /// Whether this loop is a **hole** in the face rather than its outer boundary.
    ///
    /// A face may be a region with holes (a plate's cap, a ball's disc) or a **band** whose two loops are both
    /// its boundary (a bore's wall); which a given loop is belongs on the loop. That is the shape the decision
    /// takes here: the datum lives where it applies, so a reader never infers it from the order the loops were
    /// built in — a convention two modules can disagree about, and one that cannot express a band at all.
    #[serde(default)]
    pub internal: bool,
}

impl Loop {
    /// An unsplit outer boundary.
    pub fn outer(coedges: Vec<Coedge>) -> Self {
        Self {
            coedges,
            split: None,
            internal: false,
        }
    }
}

impl Face {
    /// Typed identity of this face.
    pub const fn face_id(&self) -> FaceId {
        FaceId::from_entity(self.id)
    }

    /// Whether a face has a single loop where every edge is traversed both forward and reversed (a
    /// pure seam slit on a closed periodic surface such as a whole torus).
    pub fn is_pure_seam_loop(&self) -> bool {
        if self.loops.len() != 1 {
            return false;
        }
        let coedges = &self.loops[0].coedges;
        if coedges.is_empty() {
            return false;
        }
        let mut seen: std::collections::BTreeMap<EdgeId, (bool, bool)> =
            std::collections::BTreeMap::new();
        for c in coedges {
            let entry = seen.entry(c.edge_id()).or_insert((false, false));
            match c.sense {
                Sense::Forward => entry.0 = true,
                Sense::Reversed => entry.1 = true,
            }
        }
        seen.values().all(|&(f, r)| f && r)
    }

    /// The loop that bounds the face, as opposed to the ones that are holes in it.
    pub fn outer_loop(&self) -> Option<&Loop> {
        self.loops
            .iter()
            .find(|loop_| !loop_.internal)
            .or_else(|| self.loops.first())
    }

    /// Whether the face states its own holes. A face written before the flag existed states none, and its
    /// readers keep the old convention — "the first loop bounds it, the rest are holes" — until a builder that
    /// made it has been migrated.
    pub fn states_holes(&self) -> bool {
        self.loops.iter().any(|loop_| loop_.internal)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Face {
    pub id: EntityId,
    pub surface: SurfaceRef,
    /// The material side relative to the surface normal.
    pub sense: Sense,
    pub loops: Vec<Loop>,
    /// The bounded parameter box of the piece of the surface this face was built from, in the surface's
    /// own parameters. A surface is unbounded geometry — the plane `z = 0` is every point with `z = 0` —
    /// and a face is the piece a body was built from, so the box belongs to the face. `None` says the
    /// construction did not state one, and an operation that needs a bounded patch refuses rather than
    /// guessing (docs/adr/0034).
    #[serde(default)]
    pub domain: Option<Domain>,
    /// This entity's own tolerance: how far off its stated geometry it may stand and still be the same entity.
    ///
    /// The order is `tol(vertex) ≥ tol(edge) ≥ tol(face)`: a corner may stand further from its exact position than
    /// the edge that ends in it, and an edge further than the patch it bounds, because each must be able to contain
    /// the one it is built from. The body's own tolerance is the widest of the three.
    #[serde(default)]
    pub tolerance: Tolerance,
}

/// A face's extent in its surface's parameters: `(θ, h)` for a cylinder, `(u, v)` for a patch or a plane.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Domain {
    pub u0: f64,
    pub u1: f64,
    pub v0: f64,
    pub v1: f64,
}

impl Domain {
    pub fn new(u0: f64, u1: f64, v0: f64, v1: f64) -> Self {
        Self { u0, u1, v0, v1 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Shell {
    pub faces: Vec<Face>,
    /// Explicit material boundary when the solid and its shells were identified together.
    pub boundary: Option<SolidBoundary>,
}

/// Shells sharing a solid identity bound one region of material.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolidBoundary {
    Outer(EntityId),
    Void(EntityId),
}

impl Shell {
    pub fn new(faces: Vec<Face>) -> Self {
        Self {
            faces,
            boundary: None,
        }
    }
}

/// How a body was swept: the plane its profile was drawn on, and the two offsets
/// along that plane's normal.
///
/// This is a fact about how the body was made, kept on the body so that a caller can
/// ask instead of guessing which direction is its sweep. A body that was not produced
/// by one sweep — a boolean closure that rebuilds topology — carries `None`, which is
/// the honest answer and the reason a fillet refuses it by name.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    pub plane: Plane,
    /// How far the profile was swept against the normal.
    pub below: f64,
    /// How far it was swept along the normal.
    pub above: f64,
}

/// What a body is: a closed solid, an open sheet, a wire, or a non-manifold complex.
///
/// The four are the same topology — shells of faces bounded by loops of coedges over shared edges —
/// read under different rules, and the rules are what a consumer needs before it can judge a body. A
/// sheet has free boundary edges and encloses nothing; a wire has no faces at all; a non-manifold
/// complex permits T-junctions where three or more faces share an edge or internal partitions
/// between adjacent cells. Stating the kind lets [`crate::Body`] be checked by the contract it was
/// built for rather than by the strictest one.
///
/// A body written before this field existed states none, and reads as [`BodyKind::Solid`]: every body
/// the kernel built until now was one, and JSON that omits the field keeps loading (docs/adr/0038).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BodyKind {
    /// Closed: every edge is used once each way, so the shells have no boundary.
    #[default]
    Solid,
    /// Open: faces meet along interior edges, and the rims the body stops at are used once.
    Sheet,
    /// Edges with no faces: the body is its own skeleton.
    Wire,
    /// Non-manifold complex: edges may be shared by one or more faces (including T-junctions with
    /// three or more incident faces) without enclosing a single manifold volume.
    NonManifold,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Body {
    pub id: EntityId,
    /// What this body is, which decides the contract it is validated against.
    #[serde(default)]
    pub kind: BodyKind,
    /// How this body was swept, or `None` if it was not.
    pub sweep: Option<Sweep>,
    pub shells: Vec<Shell>,
    pub edges: Vec<Edge>,
    pub vertices: Vec<Vertex>,
    pub surfaces: Vec<SurfaceDef>,
    pub curves: Vec<CurveDef>,
    pub tolerance: Tolerance,
}

impl Body {
    /// Typed identity of this body.
    pub const fn body_id(&self) -> BodyId {
        BodyId::from_entity(self.id)
    }

    /// X coordinate for a new body laid out beside this one.
    pub fn adjacent_x(&self, x: f64, width: f64) -> f64 {
        x + self.layout_width() * 0.5 + width * 0.5 + 10.0
    }

    /// How wide a body is along x, in model units.
    ///
    /// Vertices alone are not enough: a cylinder's only vertices sit on its seam,
    /// so its width comes from the radius of its circular edges.
    pub fn layout_width(&self) -> f64 {
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for vertex in &self.vertices {
            low = low.min(vertex.point.x);
            high = high.max(vertex.point.x);
        }
        for curve in &self.curves {
            if let CurveDef::Circle { centre, radius, .. } = curve {
                low = low.min(centre.x - radius);
                high = high.max(centre.x + radius);
            }
        }
        if low.is_finite() && high.is_finite() {
            (high - low).max(1.0)
        } else {
            1.0
        }
    }

    /// An edge by id.
    ///
    /// A body the kernel builds appends ids in creation order, so `edges` is sorted by id and a binary search
    /// answers in `log n`. The hit is **verified** before it is believed: a list someone reordered returns the
    /// wrong neighbour or none, and in that case the scan is the answer. On the measured plate (12 288 edges) this
    /// is 1505 ns → tens of nanoseconds per lookup.
    pub fn edge(&self, id: EntityId) -> Option<&Edge> {
        if let Ok(at) = self
            .edges
            .binary_search_by_key(&id.value(), |edge| edge.id.value())
            && let Some(edge) = self.edges.get(at)
            && edge.id == id
        {
            return Some(edge);
        }
        self.edges.iter().find(|edge| edge.id == id)
    }

    /// A vertex by id, on the same terms as [`Body::edge`].
    pub fn vertex(&self, id: EntityId) -> Option<&Vertex> {
        if let Ok(at) = self
            .vertices
            .binary_search_by_key(&id.value(), |vertex| vertex.id.value())
            && let Some(vertex) = self.vertices.get(at)
            && vertex.id == id
        {
            return Some(vertex);
        }
        self.vertices.iter().find(|vertex| vertex.id == id)
    }

    /// Typed lookup for a [`Vertex`] by [`VertexId`].
    ///
    /// ```compile_fail
    /// use cadio_model::{Body, EdgeId};
    ///
    /// fn wrong_id(body: &Body, edge: EdgeId) {
    ///     let _ = body.vertex_by_id(edge);
    /// }
    /// ```
    pub fn vertex_by_id(&self, id: VertexId) -> Option<&Vertex> {
        self.vertex(id.as_entity())
    }

    /// Typed lookup for an [`Edge`] by [`EdgeId`].
    pub fn edge_by_id(&self, id: EdgeId) -> Option<&Edge> {
        self.edge(id.as_entity())
    }

    /// Typed lookup for a [`Face`] by [`FaceId`].
    pub fn face_by_id(&self, id: FaceId) -> Option<&Face> {
        let target = id.as_entity();
        self.shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .find(|face| face.id == target)
    }

    /// Typed equivalent of [`Body::faces_of_edge`].
    pub fn faces_of_edge_id(&self, id: EdgeId) -> Vec<FaceId> {
        let mut faces = Vec::new();
        for shell in &self.shells {
            for face in &shell.faces {
                let uses = face
                    .loops
                    .iter()
                    .any(|loop_| loop_.coedges.iter().any(|coedge| coedge.edge_id() == id));
                let face_id = face.face_id();
                if uses && !faces.contains(&face_id) {
                    faces.push(face_id);
                }
            }
        }
        faces
    }

    /// Typed equivalent of [`Body::edges_of_vertex`].
    pub fn edges_of_vertex_id(&self, id: VertexId) -> Vec<EdgeId> {
        self.edges
            .iter()
            .filter(|edge| edge.vertex_ids().contains(&id))
            .map(Edge::edge_id)
            .collect()
    }

    /// This body's entities by id and their neighbours, built once so later questions are array reads.
    pub fn index(&self) -> crate::BodyIndex {
        crate::BodyIndex::new(self)
    }

    /// The tolerance one entity states for itself, falling back to the body's when it states none. Every kernel
    /// construction initialises an entity from the body it belongs to.
    pub fn tolerance_of(&self, id: EntityId) -> Tolerance {
        if let Some(vertex) = self.vertex_by_id(VertexId::from_entity(id)) {
            return vertex.tolerance;
        }
        if let Some(edge) = self.edge_by_id(EdgeId::from_entity(id)) {
            return edge.tolerance;
        }
        if let Some(face) = self.face_by_id(FaceId::from_entity(id)) {
            return face.tolerance;
        }
        self.tolerance
    }

    /// The faces that use an edge, in the body's own order — shells, then faces, then the order of each face's
    /// loops. An edge used twice by one face appears once: the answer is a set, stated in a stable order.
    pub fn faces_of_edge(&self, id: EntityId) -> Vec<EntityId> {
        self.faces_of_edge_id(EdgeId::from_entity(id))
            .into_iter()
            .map(FaceId::as_entity)
            .collect()
    }

    /// The edges that touch a vertex, in the body's own edge order.
    pub fn edges_of_vertex(&self, id: EntityId) -> Vec<EntityId> {
        self.edges_of_vertex_id(VertexId::from_entity(id))
            .into_iter()
            .map(EdgeId::as_entity)
            .collect()
    }

    pub fn surface(&self, reference: SurfaceRef) -> Option<&SurfaceDef> {
        self.surfaces.get(reference.0)
    }

    pub fn curve(&self, reference: CurveRef) -> Option<&CurveDef> {
        self.curves.get(reference.0)
    }

    /// The stored curve's direction relative to the edge's ordered vertices.
    /// A closed edge keeps its stated turn since its endpoints coincide.
    pub fn edge_curve_sense(&self, edge: &Edge) -> Sense {
        let [start_id, end_id] = edge.vertex_ids();
        if start_id != end_id
            && let (Some(a), Some(b)) = (self.vertex_by_id(start_id), self.vertex_by_id(end_id))
            && let Some(curve) = self.curve(edge.curve)
        {
            let start = curve.point_at(0.);
            if a.point.distance(start) > b.point.distance(start) {
                return Sense::Reversed;
            }
        }
        Sense::Forward
    }

    /// How many faces the body has, over all shells.
    pub fn face_count(&self) -> usize {
        self.shells.iter().map(|shell| shell.faces.len()).sum()
    }

    /// A size measure for tolerance and scale-relative comparisons.
    pub fn extent(&self) -> f64 {
        let points: Vec<Point3> = self.vertices.iter().map(|vertex| vertex.point).collect();
        extent_of(&points)
    }
}

fn extent_of(points: &[Point3]) -> f64 {
    let mut low = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut high = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for point in points {
        low = Point3::new(low.x.min(point.x), low.y.min(point.y), low.z.min(point.z));
        high = Point3::new(
            high.x.max(point.x),
            high.y.max(point.y),
            high.z.max(point.z),
        );
    }
    if !low.x.is_finite() {
        return 1.0;
    }
    let diagonal = high - low;
    diagonal.length().max(1.0)
}

/// Build entities in order, so identities are creation history rather than
/// storage position.
#[derive(Clone, Debug)]
pub struct Builder {
    next: u64,
    journal: Option<TopologyJournal>,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    pub fn new() -> Self {
        Self {
            next: 1,
            journal: None,
        }
    }

    /// A builder that continues from an id already in use: a body being edited must not mint an id it already
    /// holds, and identities are creation history rather than a range reserved somewhere else.
    pub fn starting_at(next: u64) -> Self {
        Self {
            next: next.max(1),
            journal: None,
        }
    }

    /// The same builder, keeping a journal of what it hands out and what its operator does with it.
    ///
    /// The journal is **opt-in** because it is evidence, not overhead: a construction that is not being compared
    /// against another does not pay for recording one.
    pub fn journalled(mut self) -> Self {
        self.journal = Some(TopologyJournal::default());
        self
    }

    pub fn id(&mut self) -> EntityId {
        let id = EntityId::new(self.next);
        self.next += 1;
        if let Some(journal) = &mut self.journal {
            journal.created(id);
        }
        id
    }

    /// Mint a fresh typed [`VertexId`].
    pub fn vertex_id(&mut self) -> VertexId {
        VertexId::from_entity(self.id())
    }

    /// Mint a fresh typed [`EdgeId`].
    pub fn edge_id(&mut self) -> EdgeId {
        EdgeId::from_entity(self.id())
    }

    /// Mint a fresh typed [`FaceId`].
    pub fn face_id(&mut self) -> FaceId {
        FaceId::from_entity(self.id())
    }

    /// Mint a fresh typed [`BodyId`].
    pub fn body_id(&mut self) -> BodyId {
        BodyId::from_entity(self.id())
    }

    /// The journal, if this builder keeps one.
    pub fn journal(&self) -> Option<&TopologyJournal> {
        self.journal.as_ref()
    }

    /// The journal, taken out of the builder: what an operator returns beside the body it built.
    pub fn take_journal(&mut self) -> Option<TopologyJournal> {
        self.journal.take()
    }
}

/// What an operator did to one identity, in the order it did it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TopologyChange {
    /// The builder handed this id out.
    Created { id: EntityId },
    /// One entity became several: a face split by a seam, an edge cut at a crossing.
    Split { from: EntityId, into: Vec<EntityId> },
    /// Several became one: cells joined into one face, edges welded into a shared rim.
    Merged { from: Vec<EntityId>, into: EntityId },
    /// The entity is gone from the result.
    Deleted { id: EntityId },
}

/// The history of a body's identities: what was created, split, merged and deleted, in order.
///
/// Determinism is a contract here (K0), and a journal is how a construction says *how* it got its identities rather
/// than only that it got the same ones twice. It is a value: JSON, `PartialEq`, no interior mutability.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyJournal {
    changes: Vec<TopologyChange>,
    /// Feature-level lineage tags: maps a feature ID (for example `"bore"` or `"plate/bore"`)
    /// to the entity IDs originally created or introduced by that feature.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    feature_origins: std::collections::BTreeMap<String, Vec<EntityId>>,
}

impl TopologyJournal {
    /// The builder created `id`.
    pub fn created(&mut self, id: EntityId) {
        self.changes.push(TopologyChange::Created { id });
    }

    /// `from` became `into`.
    pub fn split(&mut self, from: EntityId, into: Vec<EntityId>) {
        self.changes.push(TopologyChange::Split { from, into });
    }

    /// `from` became `into`.
    pub fn merged(&mut self, from: Vec<EntityId>, into: EntityId) {
        self.changes.push(TopologyChange::Merged { from, into });
    }

    /// The entity left the result.
    pub fn deleted(&mut self, id: EntityId) {
        self.changes.push(TopologyChange::Deleted { id });
    }

    /// Record that `feature_id` created or introduced `ids` in deterministic order.
    pub fn tag_feature(
        &mut self,
        feature_id: impl Into<String>,
        ids: impl IntoIterator<Item = EntityId>,
    ) {
        let entry = self.feature_origins.entry(feature_id.into()).or_default();
        for id in ids {
            if !entry.contains(&id) {
                entry.push(id);
            }
        }
    }

    /// Replace the origin entity list for `feature_id` with `ids` in deterministic order.
    pub fn set_feature_origins(
        &mut self,
        feature_id: impl Into<String>,
        ids: impl IntoIterator<Item = EntityId>,
    ) {
        let mut deduped = Vec::new();
        for id in ids {
            if !deduped.contains(&id) {
                deduped.push(id);
            }
        }
        self.feature_origins.insert(feature_id.into(), deduped);
    }

    /// Whether `feature_id` is recorded in this journal's feature lineage map.
    pub fn has_feature(&self, feature_id: &str) -> bool {
        self.feature_origins.contains_key(feature_id)
    }

    /// The raw entity IDs tagged for `feature_id`, before split/merge/delete propagation.
    pub fn feature_entities(&self, feature_id: &str) -> Option<&[EntityId]> {
        self.feature_origins.get(feature_id).map(Vec::as_slice)
    }

    /// All feature IDs recorded in this journal, in deterministic alphabetical order.
    pub fn feature_ids(&self) -> impl Iterator<Item = &str> {
        self.feature_origins.keys().map(String::as_str)
    }

    /// Resolve all surviving descendant entity IDs of `feature_id` by propagating its
    /// tagged origin entities forward through every `Split`, `Merged`, and `Deleted` entry.
    ///
    /// Returns `None` if `feature_id` is not present in this journal.
    pub fn surviving_descendants(&self, feature_id: &str) -> Option<Vec<EntityId>> {
        let seeds = self.feature_origins.get(feature_id)?;
        Some(self.descendants(seeds).into_iter().collect())
    }

    /// Propagate source entities through this sequence of topology changes.
    pub fn descendants(&self, seeds: &[EntityId]) -> std::collections::BTreeSet<EntityId> {
        let mut active: std::collections::BTreeSet<_> = seeds.iter().copied().collect();
        for change in &self.changes {
            match change {
                TopologyChange::Created { .. } => {}
                TopologyChange::Split { from, into } => {
                    if active.contains(from) {
                        if !into.contains(from) {
                            active.remove(from);
                        }
                        for child in into {
                            active.insert(*child);
                        }
                    }
                }
                TopologyChange::Merged { from, into } => {
                    if from.iter().any(|id| active.contains(id)) {
                        for id in from {
                            if id != into {
                                active.remove(id);
                            }
                        }
                        active.insert(*into);
                    }
                }
                TopologyChange::Deleted { id } => {
                    active.remove(id);
                }
            }
        }
        active
    }

    /// Append all changes and feature origin tags from `other` into `self`.
    pub fn merge_from(&mut self, other: &TopologyJournal) {
        self.changes.extend(other.changes.iter().cloned());
        for (feature_id, ids) in &other.feature_origins {
            self.tag_feature(feature_id.clone(), ids.iter().copied());
        }
    }

    /// The changes, in the order they happened.
    pub fn changes(&self) -> &[TopologyChange] {
        &self.changes
    }

    /// How many entries the journal holds.
    pub fn len(&self) -> usize {
        self.changes.len()
    }

    /// Whether nothing has happened yet.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

#[cfg(test)]
mod typed_id_tests {
    use std::any::TypeId;
    use std::mem::{align_of, size_of};

    use super::*;
    use crate::geometry::Vector3;

    #[test]
    fn typed_ids_are_zero_cost_distinct_types() {
        assert_eq!(size_of::<VertexId>(), size_of::<EntityId>());
        assert_eq!(size_of::<EdgeId>(), size_of::<EntityId>());
        assert_eq!(size_of::<FaceId>(), size_of::<EntityId>());
        assert_eq!(size_of::<BodyId>(), size_of::<EntityId>());
        assert_eq!(align_of::<VertexId>(), align_of::<EntityId>());
        assert_eq!(align_of::<EdgeId>(), align_of::<EntityId>());
        assert_eq!(align_of::<FaceId>(), align_of::<EntityId>());
        assert_eq!(align_of::<BodyId>(), align_of::<EntityId>());

        let types = [
            TypeId::of::<EntityId>(),
            TypeId::of::<VertexId>(),
            TypeId::of::<EdgeId>(),
            TypeId::of::<FaceId>(),
            TypeId::of::<BodyId>(),
        ];
        for i in 0..types.len() {
            for j in (i + 1)..types.len() {
                assert_ne!(types[i], types[j]);
            }
        }
    }

    #[test]
    fn typed_ids_roundtrip_with_entity_id_and_json() {
        let raw = EntityId::new(42);
        let v: VertexId = raw.into();
        let e: EdgeId = raw.into();
        let f: FaceId = raw.into();
        let b: BodyId = raw.into();

        assert_eq!(EntityId::from(v), raw);
        assert_eq!(EntityId::from(e), raw);
        assert_eq!(EntityId::from(f), raw);
        assert_eq!(EntityId::from(b), raw);
        assert_eq!(v.value(), 42);
        assert_eq!(v.to_string(), "v42");
        assert_eq!(e.to_string(), "ed42");
        assert_eq!(f.to_string(), "f42");
        assert_eq!(b.to_string(), "b42");

        // Transparent serde representation matches EntityId on the wire.
        let raw_json = serde_json::to_string(&raw).unwrap();
        assert_eq!(serde_json::to_string(&v).unwrap(), raw_json);
        assert_eq!(serde_json::to_string(&e).unwrap(), raw_json);
        assert_eq!(serde_json::to_string(&f).unwrap(), raw_json);
        assert_eq!(serde_json::to_string(&b).unwrap(), raw_json);
    }

    #[test]
    fn body_and_index_typed_accessors_match_untyped_lookups() {
        let mut builder = Builder::new();
        let body_id = builder.body_id();
        let v0 = builder.vertex_id();
        let v1 = builder.vertex_id();
        let e0 = builder.edge_id();
        let f0 = builder.face_id();

        let body = Body {
            id: body_id.into(),
            kind: BodyKind::Sheet,
            sweep: None,
            shells: vec![Shell::new(vec![Face {
                id: f0.into(),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop::outer(vec![Coedge {
                    edge: e0.into(),
                    sense: Sense::Forward,
                    pcurve: None,
                }])],
                domain: None,
                tolerance: Tolerance::default(),
            }])],
            edges: vec![Edge {
                id: e0.into(),
                curve: CurveRef(0),
                vertices: [v0.into(), v1.into()],
                tolerance: Tolerance::default(),
            }],
            vertices: vec![
                Vertex {
                    id: v0.into(),
                    point: Point3::new(0.0, 0.0, 0.0),
                    tolerance: Tolerance::default(),
                },
                Vertex {
                    id: v1.into(),
                    point: Point3::new(1.0, 0.0, 0.0),
                    tolerance: Tolerance::default(),
                },
            ],
            surfaces: vec![SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, 1.0),
            }],
            curves: vec![CurveDef::Line {
                origin: Point3::new(0.0, 0.0, 0.0),
                direction: Vector3::new(1.0, 0.0, 0.0),
                length: 1.0,
            }],
            tolerance: Tolerance::default(),
        };

        assert_eq!(body.body_id(), body_id);
        assert_eq!(body.vertex_by_id(v0).map(Vertex::vertex_id), Some(v0));
        assert_eq!(body.vertex_by_id(v1).map(Vertex::vertex_id), Some(v1));
        assert!(body.vertex_by_id(VertexId::new(999)).is_none());

        let edge = body.edge_by_id(e0).unwrap();
        assert_eq!(edge.edge_id(), e0);
        assert_eq!(edge.vertex_ids(), [v0, v1]);

        let face = body.face_by_id(f0).unwrap();
        assert_eq!(face.face_id(), f0);
        assert_eq!(face.loops[0].coedges[0].edge_id(), e0);
        assert_eq!(body.faces_of_edge_id(e0), vec![f0]);
        assert_eq!(body.edges_of_vertex_id(v0), vec![e0]);

        let index = body.index();
        assert_eq!(
            index.vertex_by_id(&body, v0).map(Vertex::vertex_id),
            Some(v0)
        );
        assert_eq!(index.edge_by_id(&body, e0).map(Edge::edge_id), Some(e0));
    }
}
