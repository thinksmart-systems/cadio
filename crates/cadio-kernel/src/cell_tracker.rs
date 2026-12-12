//! Which cell of one body is which cell of the next.
//!
//! A modelling step rebuilds a body: a boolean mints an identity for every face it produces, a blend
//! replaces the faces beside the edge it rounds. A [`TopologyJournal`] says what one operator did to
//! identities; this module carries those statements across many steps, so a caller can ask what became
//! of a face it once held (forward lineage), where a face it holds now came from (backward lineage),
//! and which edge two of those faces share after their identities moved.
//!
//! Each journal is one **step**, applied in the numbering of the two bodies it was taken between, and
//! steps are composed in order. That is what keeps a step honest: two bodies of one step need not share
//! their numbers with the bodies of the step before — an operator may restart its numbering — so a
//! cell of the step before is never confused with a cell of the step after that happens to carry its
//! number.
//!
//! The journal is the only source of lineage. A cell nothing has said anything about answers with
//! itself, and a cell the journal deleted answers with nothing. An operator that rebuilds a cell under a
//! new identity states that the cell became the one cell that replaced it — `Split { from, into }` with
//! one child — and the tracker records it as such rather than guessing from geometry.
//!
//! What the bodies add is the evidence a lineage answer is *about*: a [`CellSignature`] states what a
//! cell is (a face on a plane, an edge on a circle, a vertex), which way it faces, where its centroid
//! stands, how large it is, and which cells bound it. [`CellTracker::push_journal_with_bodies`] keeps
//! those, so a split's children are named in the same order twice and a rebuilt body's candidates can
//! be told apart by geometry. Lengths are quantised, so two signatures compare and sort without two
//! floats ever being compared for equality.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, CurveDef, EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, TopologyChange,
    TopologyJournal,
};

use crate::tessellate::{Triangle, tessellate_faces};

/// How finely a signature states a length: a millionth of a model unit, so two cells that stand in the
/// same place state the same numbers.
const QUANTUM: f64 = 1.0e6;

/// The analytic or free-form surface a face lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SurfaceKind {
    Plane,
    Cylinder,
    Cone,
    Sphere,
    Extrusion,
    Torus,
    Revolution,
    FreeForm,
    Offset,
}

/// The curve an edge lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CurveKind {
    Line,
    Circle,
    Ellipse,
    Seam,
    FreeForm,
}

/// What a cell is: a face on a named surface, an edge on a named curve, or a vertex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CellKind {
    Face(SurfaceKind),
    Edge(CurveKind),
    Vertex,
}

/// What a cell is, where it stands and how large it is, stated so two cells can be compared.
///
/// Every length is quantised: two signatures of one cell compare equal, and the ordering is stable
/// enough to name a split's children in the same order twice. `adjacent` names the cells of the body
/// the signature was taken from and is therefore only comparable inside one body.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellSignature {
    /// What kind of cell this is, and the surface or curve it lies on.
    pub kind: CellKind,
    /// A plane face's outward normal; zero for every other kind.
    pub normal: [i64; 3],
    /// A face's centroid, an edge's middle, a vertex's point.
    pub at: [i64; 3],
    /// A face's area, an edge's length, zero for a vertex.
    pub size: i64,
    /// The cells that bound it: a face's edges, an edge's faces and vertices, a vertex's edges.
    pub adjacent: Vec<EntityId>,
}

impl CellSignature {
    /// How unlike another signature this one is, in the order a comparison reads: a different kind
    /// counts most, then a different facing, then the centroid, then the size.
    ///
    /// Zero on all four is the same cell seen twice. The two gaps are in quantised units, so the whole
    /// tuple orders and sorts without a float comparison.
    pub fn apart_from(&self, other: &Self) -> (u8, u8, u64, u64) {
        (
            u8::from(self.kind != other.kind),
            u8::from(self.normal != other.normal),
            self.at
                .iter()
                .zip(&other.at)
                .map(|(one, two)| one.abs_diff(*two))
                .fold(0, u64::saturating_add),
            self.size.abs_diff(other.size),
        )
    }
}

/// The signatures of the named cells of `body`, keyed by id. Ids the body does not hold are absent.
///
/// A face states its area and its centroid from the triangles that bound it; a face the tessellator
/// refuses states no measure, which is the honest answer rather than a guess.
pub fn signatures_of(body: &Body, ids: &[EntityId]) -> BTreeMap<EntityId, CellSignature> {
    let wanted: BTreeSet<EntityId> = ids.iter().copied().collect();
    let mut signatures = BTreeMap::new();
    if wanted.is_empty() {
        return signatures;
    }
    let faces: BTreeMap<EntityId, &Face> = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| wanted.contains(&face.id))
        .map(|face| (face.id, face))
        .collect();

    let mut measured: BTreeMap<EntityId, ([f64; 3], f64)> = BTreeMap::new();
    if !faces.is_empty()
        && let Ok(meshes) = tessellate_faces(body, Tolerance::for_scale(body.extent()))
    {
        for (id, triangles) in meshes {
            if faces.contains_key(&id) {
                measured.insert(id, centroid_and_area(&triangles));
            }
        }
    }

    for (id, face) in &faces {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let mut adjacent: BTreeSet<EntityId> = BTreeSet::new();
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                adjacent.insert(coedge.edge);
            }
        }
        let (at, area) = measured.get(id).copied().unwrap_or(([0.0; 3], 0.0));
        signatures.insert(
            *id,
            CellSignature {
                kind: CellKind::Face(surface_kind(surface)),
                normal: facing(surface, face.sense),
                at: quantise_at(at),
                size: quantise(area),
                adjacent: adjacent.into_iter().collect(),
            },
        );
    }

    for id in &wanted {
        if faces.contains_key(id) {
            continue;
        }
        if let Some(edge) = body.edge(*id) {
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let mut adjacent: BTreeSet<EntityId> =
                body.faces_of_edge(edge.id).into_iter().collect();
            adjacent.extend(edge.vertices);
            signatures.insert(
                *id,
                CellSignature {
                    kind: CellKind::Edge(curve_kind(curve)),
                    normal: [0; 3],
                    at: quantise_point(curve.point_at(0.5)),
                    size: quantise(curve_length(curve)),
                    adjacent: adjacent.into_iter().collect(),
                },
            );
            continue;
        }
        if let Some(vertex) = body.vertex(*id) {
            signatures.insert(
                *id,
                CellSignature {
                    kind: CellKind::Vertex,
                    normal: [0; 3],
                    at: quantise_point(vertex.point),
                    size: 0,
                    adjacent: body.edges_of_vertex(vertex.id),
                },
            );
        }
    }

    signatures
}

/// What one step did to identities, in the numbering of the bodies it was taken between.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Step {
    /// What each cell became: absent when nothing happened to it, empty when it left the result.
    became: BTreeMap<EntityId, BTreeSet<EntityId>>,
    /// Where each cell came from: a split's parent, or the cells a merge joined into it.
    came_from: BTreeMap<EntityId, BTreeSet<EntityId>>,
}

/// The lineage of a body's cells over the journals of every step it went through.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellTracker {
    /// The steps, in the order they happened.
    steps: Vec<Step>,
    /// The signatures the tracker has seen, keyed by id: what each cell is and where it stands.
    signatures: BTreeMap<EntityId, CellSignature>,
}

impl CellTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take in what one operator said it did to identities.
    ///
    /// The last statement in a journal about an id wins: a split appended after the deletion a boolean
    /// recorded is the caller stating that the deleted face became those cells.
    pub fn push_journal(&mut self, journal: &TopologyJournal) {
        let mut step = Step::default();
        for change in journal.changes() {
            match change {
                TopologyChange::Created { .. } => {}
                TopologyChange::Split { from, into } => {
                    let children: BTreeSet<EntityId> =
                        into.iter().copied().filter(|child| child != from).collect();
                    if children.is_empty() {
                        // A split into itself states that nothing changed.
                        step.became.remove(from);
                        continue;
                    }
                    for child in &children {
                        step.came_from.entry(*child).or_default().insert(*from);
                    }
                    step.became.insert(*from, children);
                }
                TopologyChange::Merged { from, into } => {
                    for cell in from.iter().filter(|cell| *cell != into) {
                        step.became.insert(*cell, BTreeSet::from([*into]));
                    }
                    if step.became.get(into).is_some_and(BTreeSet::is_empty) {
                        step.became.remove(into);
                    }
                    step.came_from
                        .entry(*into)
                        .or_default()
                        .extend(from.iter().copied());
                }
                TopologyChange::Deleted { id } => {
                    step.became.insert(*id, BTreeSet::new());
                }
            }
        }
        self.steps.push(step);
    }

    /// Take in a step together with the body before it and the body after it.
    ///
    /// The lineage is the journal's, unchanged; the bodies are what lets a split's children be named in
    /// a stable order and a cell be recognised by geometry afterwards.
    pub fn push_journal_with_bodies(
        &mut self,
        journal: &TopologyJournal,
        before: &Body,
        after: &Body,
    ) {
        self.push_journal(journal);
        // The body that resulted is what a forward answer is ordered by; the one before it is what the
        // cells a step replaced were, which is what a backward answer is ordered by.
        for (id, signature) in signatures_of(before, &cells_of(before)) {
            self.signatures.entry(id).or_insert(signature);
        }
        for (id, signature) in signatures_of(after, &cells_of(after)) {
            self.signatures.insert(id, signature);
        }
    }

    /// The cells of the last body this cell became: itself when nothing happened to it, several when
    /// it was split, the one cell that replaced it when an operator rebuilt it under a new identity,
    /// its survivor when it was merged away, and none when it left the result.
    ///
    /// A split's children are ordered by their signatures, so the same history answers in the same
    /// order twice.
    pub fn equivalent_cells(&self, id: EntityId) -> Vec<EntityId> {
        let mut current = BTreeSet::from([id]);
        for step in &self.steps {
            let mut next = BTreeSet::new();
            for cell in &current {
                match step.became.get(cell) {
                    None => {
                        next.insert(*cell);
                    }
                    Some(after) => next.extend(after.iter().copied()),
                }
            }
            current = next;
        }
        self.in_signature_order(current)
    }

    /// The cells of the first body this one came from: itself when nothing created it, several when
    /// cells were joined into it or it was split away from one.
    pub fn origin_cells(&self, id: EntityId) -> Vec<EntityId> {
        let mut current = BTreeSet::from([id]);
        for step in self.steps.iter().rev() {
            let mut next = BTreeSet::new();
            for cell in &current {
                match step.came_from.get(cell) {
                    None => {
                        next.insert(*cell);
                    }
                    Some(parents) => next.extend(parents.iter().copied()),
                }
            }
            current = next;
        }
        self.in_signature_order(current)
    }

    /// The single cell this one became, when one cell replaced it rather than several and it did not
    /// survive: a merge's survivor, or the cell an operator rebuilt it into under a new identity. The
    /// last statement about the cell decides.
    ///
    /// `None` says the cell is still there, was split into several, or left the result — which
    /// [`CellTracker::equivalent_cells`] distinguishes by answering with itself or with nothing.
    pub fn absorbed_by(&self, id: EntityId) -> Option<EntityId> {
        let mut answer = None;
        for step in &self.steps {
            if let Some(after) = step.became.get(&id) {
                answer = match after.len() {
                    1 => after.iter().next().copied(),
                    _ => None,
                };
            }
        }
        answer
    }

    /// The candidate that is the cell `expected` describes: the one whose signature in `body` stands
    /// closest to it. Missing candidates and ties between distinct cells have no unique answer.
    ///
    /// The candidates need not come from the tracker's history — a rebuilt body holds the cells, and
    /// the signature says which of them is the one a caller meant.
    pub fn disambiguate_cell(
        &self,
        candidates: &[EntityId],
        body: &Body,
        expected: &CellSignature,
    ) -> Option<EntityId> {
        let known = signatures_of(body, candidates);
        let mut tied = false;
        let mut best: Option<((u8, u8, u64, u64), EntityId)> = None;
        for candidate in candidates {
            let Some(signature) = known.get(candidate) else {
                continue;
            };
            if !same_cell_dimension(signature.kind, expected.kind) {
                continue;
            }
            let rank = signature.apart_from(expected);
            if best.is_none_or(|(standing, _)| rank < standing) {
                best = Some((rank, *candidate));
                tied = false;
            } else if best.is_some_and(|(standing, id)| rank == standing && *candidate != id) {
                tied = true;
            }
        }
        best.filter(|_| !tied).map(|(_, id)| id)
    }

    /// The edges of `body` that bound one equivalent of `face_a` and one equivalent of `face_b`.
    ///
    /// This is how an edge is found again after the faces beside it were split: the ids the faces had
    /// are not trusted, the lineage is, and the answer is the edges the body actually shares.
    pub fn common_edges_of_equivalent_adjacent_faces(
        &self,
        face_a: EntityId,
        face_b: EntityId,
        body: &Body,
    ) -> Vec<EntityId> {
        let faces: BTreeSet<EntityId> = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .map(|face| face.id)
            .collect();
        let one: BTreeSet<EntityId> = self
            .equivalent_cells(face_a)
            .into_iter()
            .filter(|id| faces.contains(id))
            .collect();
        let two: BTreeSet<EntityId> = self
            .equivalent_cells(face_b)
            .into_iter()
            .filter(|id| faces.contains(id))
            .collect();
        if one.is_empty() || two.is_empty() {
            return Vec::new();
        }
        let mut sides: BTreeMap<EntityId, [bool; 2]> = BTreeMap::new();
        for shell in &body.shells {
            for face in &shell.faces {
                let side = if one.contains(&face.id) {
                    0
                } else if two.contains(&face.id) {
                    1
                } else {
                    continue;
                };
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        sides.entry(coedge.edge).or_insert([false; 2])[side] = true;
                    }
                }
            }
        }
        sides
            .into_iter()
            .filter(|(_, bounds)| bounds[0] && bounds[1])
            .map(|(edge, _)| edge)
            .collect()
    }

    fn in_signature_order(&self, cells: BTreeSet<EntityId>) -> Vec<EntityId> {
        let mut cells: Vec<EntityId> = cells.into_iter().collect();
        cells.sort_by(
            |one, two| match (self.signatures.get(one), self.signatures.get(two)) {
                (Some(one_signature), Some(two_signature)) => {
                    one_signature.cmp(two_signature).then_with(|| one.cmp(two))
                }
                _ => one.cmp(two),
            },
        );
        cells
    }
}

/// Every cell id one body holds: its faces, its edges, then its vertices.
fn cells_of(body: &Body) -> Vec<EntityId> {
    let mut ids: Vec<EntityId> = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face.id)
        .collect();
    ids.extend(body.edges.iter().map(|edge| edge.id));
    ids.extend(body.vertices.iter().map(|vertex| vertex.id));
    ids
}

fn same_cell_dimension(one: CellKind, two: CellKind) -> bool {
    matches!(
        (one, two),
        (CellKind::Face(_), CellKind::Face(_))
            | (CellKind::Edge(_), CellKind::Edge(_))
            | (CellKind::Vertex, CellKind::Vertex)
    )
}

fn surface_kind(surface: &SurfaceDef) -> SurfaceKind {
    match surface {
        SurfaceDef::Plane { .. } => SurfaceKind::Plane,
        SurfaceDef::Cylinder { .. } => SurfaceKind::Cylinder,
        SurfaceDef::Cone { .. } => SurfaceKind::Cone,
        SurfaceDef::Sphere { .. } => SurfaceKind::Sphere,
        SurfaceDef::Extrusion { .. } => SurfaceKind::Extrusion,
        SurfaceDef::Torus { .. } => SurfaceKind::Torus,
        SurfaceDef::Revolution { .. } => SurfaceKind::Revolution,
        SurfaceDef::Nurbs(_) => SurfaceKind::FreeForm,
        SurfaceDef::Offset { .. } => SurfaceKind::Offset,
    }
}

fn curve_kind(curve: &CurveDef) -> CurveKind {
    match curve {
        CurveDef::Line { .. } => CurveKind::Line,
        CurveDef::Circle { .. } => CurveKind::Circle,
        CurveDef::Ellipse { .. } => CurveKind::Ellipse,
        CurveDef::CylinderSeam { .. } => CurveKind::Seam,
        CurveDef::Nurbs(_) => CurveKind::FreeForm,
    }
}

/// A face's outward normal, quantised: the surface's own normal turned round when the material is on
/// the other side of it. Only a plane states one; every other surface's facing is its kind's business.
fn facing(surface: &SurfaceDef, sense: Sense) -> [i64; 3] {
    let SurfaceDef::Plane { normal, .. } = surface else {
        return [0; 3];
    };
    let outward = match sense {
        Sense::Forward => *normal,
        Sense::Reversed => cadio_model::Vector3::new(-normal.x, -normal.y, -normal.z),
    };
    [
        quantise(outward.x),
        quantise(outward.y),
        quantise(outward.z),
    ]
}

/// An edge's length. A line states its own; every other curve is sampled, which is coarse enough to
/// tell two cells apart and is not a measurement.
fn curve_length(curve: &CurveDef) -> f64 {
    if let CurveDef::Line { length, .. } = curve {
        return *length;
    }
    // shortcut: a sampled length, about a part in a thousand; upgrade to each curve's own arc length
    // if a caller needs the number rather than a comparison.
    const STEPS: usize = 64;
    let mut total = 0.0;
    let mut previous = curve.point_at(0.0);
    for step in 1..=STEPS {
        let point = curve.point_at(step as f64 / STEPS as f64);
        total += previous.distance(point);
        previous = point;
    }
    total
}

/// A face's area, and the centroid of that area, from the triangles that bound it.
fn centroid_and_area(triangles: &[Triangle]) -> ([f64; 3], f64) {
    let mut area = 0.0;
    let mut moment = [0.0; 3];
    for triangle in triangles {
        let weight = (triangle.b - triangle.a)
            .cross(triangle.c - triangle.a)
            .length()
            / 2.0;
        let at = [
            (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
            (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
            (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
        ];
        area += weight;
        for (value, coordinate) in moment.iter_mut().zip(at) {
            *value += weight * coordinate;
        }
    }
    if area <= 0.0 {
        return ([0.0; 3], 0.0);
    }
    ([moment[0] / area, moment[1] / area, moment[2] / area], area)
}

fn quantise(value: f64) -> i64 {
    if !value.is_finite() {
        return 0;
    }
    (value * QUANTUM).round() as i64
}

fn quantise_at(at: [f64; 3]) -> [i64; 3] {
    [quantise(at[0]), quantise(at[1]), quantise(at[2])]
}

fn quantise_point(point: Point3) -> [i64; 3] {
    [quantise(point.x), quantise(point.y), quantise(point.z)]
}
