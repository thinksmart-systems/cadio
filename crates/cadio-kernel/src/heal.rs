//! Tolerance-driven repair of an imperfect body (K6).
//!
//! Healing is a sequence of passes over one topology: micro edges collapse, free rims sew within a
//! stated tolerance, faces orient against their neighbours, pcurves resynchronise, and the body is
//! rebuilt with fresh identities. Geometry moves only as far as the options allow, and every widening
//! is reported rather than hidden: a gap wider than the sew tolerance is left unsewn and named.
//!
//! The passes build on the primitives that already state these facts — [`crate::spatial::Bvh`] finds
//! the rims worth comparing, [`crate::pcurve`] states and judges a rim in a face's own parameters,
//! [`crate::validate`] is the contract the result is meant to satisfy, and
//! [`cadio_model::TopologyJournal`] records which identities became which.

mod closure;
mod loops;
pub mod pcurve_repair;
mod pcurve_surface;
mod small_geometry;
mod topology;

pub use loops::{heal_inverted_band_rims, heal_inverted_inner_loops};
pub use pcurve_repair::{HealDefectCounts, diagnose_defects};

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Builder, CurveDef, Edge, EdgeId, EntityId, Loop, Point3, Sense, SolidBoundary,
    SurfaceDef, TopologyChange, TopologyJournal, Vector3, Vertex, VertexId,
};

use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;

/// How many chords a rim is sampled into when two rims are compared.
const SAMPLES: usize = 8;

/// What a healing run may move, and how far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HealOptions {
    /// The widest gap between two rims that may be sewn into one edge.
    pub sew_tolerance: f64,
    /// An edge whose curve is shorter than this is a micro edge and collapses.
    pub min_edge_length: f64,
    /// Whether rims whose pcurve is missing or wrong are restated from the 3D curve.
    pub resync_pcurves: bool,
    /// Whether faces are turned to agree with their neighbours, and a closed solid with negative
    /// enclosed volume is turned inside out.
    pub fix_orientation: bool,
    /// Whether NURBS and offset surfaces are converted to canonical analytic surfaces when
    /// within tolerance.
    pub canonicalize_surfaces: bool,
    /// Whether thin sliver faces (2/3/4 edges) are detected and collapsed.
    pub collapse_sliver_faces: bool,
    /// Maximum allowed bounding aspect ratio before a tiny-area face is treated as a sliver.
    pub sliver_aspect_ratio: f64,
    /// Whether figure-8 / crossing loops are split into simple outer/inner loops.
    pub split_self_intersecting_loops: bool,
    /// Whether coedge pcurves that escape bounded surface domain limits are clamped/rebuilt.
    pub pcurve_domain_clamp: bool,
    /// Whether periodic seam splits, collapsed apex/pole rims, and redundant seam split vertices
    /// are aligned and simplified.
    pub surface_closure_align: bool,
    /// Whether non-manifold edges are split/re-oriented into consistent orientable shells.
    pub manifoldise: bool,
}

impl Default for HealOptions {
    fn default() -> Self {
        Self {
            sew_tolerance: 1e-3,
            min_edge_length: 1e-6,
            resync_pcurves: true,
            fix_orientation: true,
            canonicalize_surfaces: false,
            collapse_sliver_faces: false,
            sliver_aspect_ratio: 50.0,
            split_self_intersecting_loops: false,
            pcurve_domain_clamp: false,
            surface_closure_align: false,
            manifoldise: false,
        }
    }
}

impl HealOptions {
    /// Full industrial repair preset.
    pub fn industrial() -> Self {
        Self {
            sew_tolerance: 5e-2,
            min_edge_length: 1e-6,
            resync_pcurves: true,
            fix_orientation: true,
            canonicalize_surfaces: true,
            collapse_sliver_faces: true,
            sliver_aspect_ratio: 50.0,
            split_self_intersecting_loops: true,
            pcurve_domain_clamp: true,
            surface_closure_align: true,
            manifoldise: true,
        }
    }
}

/// Per-rule Check -> Clean diagnostic counts emitted by a healing pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct HealRuleStats {
    /// Number of candidate entities/items inspected by the rule's Check phase.
    pub checked: usize,
    /// Number of defects repaired by the rule's Clean phase.
    pub fixed: usize,
    /// Number of checked defects that could not be repaired within tolerance.
    pub remaining: usize,
}

/// What a healing run did, including what it could not do.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HealReport {
    /// How many rims were welded into a shared edge.
    pub sewn_edges: usize,
    /// How many micro edges were collapsed and dropped.
    pub collapsed_micro_edges: usize,
    /// How many sliver faces were collapsed and removed.
    pub sliver_faces_removed: usize,
    /// How many coedge pcurves were restated.
    pub resynced_pcurves: usize,
    /// How many faces were turned to agree with their neighbours or with the enclosed volume.
    pub flipped_faces: usize,
    /// The widest tolerance widening this run had to state, measured against the input's own numbers.
    pub max_tolerance_inflation: f64,
    /// The identities the repair created, merged and deleted.
    pub journal: TopologyJournal,
    /// What the repair could not do, in the kernel's own words.
    pub notes: Vec<String>,
    /// Per-rule Check -> Clean statistics keyed by rule name.
    #[serde(default)]
    pub rule_stats: BTreeMap<String, HealRuleStats>,
    /// Defect counts measured before Clean passes run.
    #[serde(default)]
    pub pre_check: HealDefectCounts,
    /// Defect counts measured after all Clean passes finish.
    #[serde(default)]
    pub post_check: HealDefectCounts,
}

/// Repair `body` under `options`, returning the healed body and what the repair did.
///
/// The result is not refused when a defect is wider than the options allow: the pass leaves that
/// rim alone, the note says so, and [`crate::validate::validate`] remains the judge of the result.
/// Only the options themselves are refused — a tolerance that is negative, NaN or infinite states
/// no bound, so nothing could be healed honestly under it.
pub fn heal_body(body: &Body, options: HealOptions) -> Result<(Body, HealReport), KernelError> {
    if !(options.sew_tolerance.is_finite() && options.sew_tolerance >= 0.0) {
        return Err(KernelError::Degenerate {
            what: "the sew tolerance must be a finite, non-negative distance",
        });
    }
    if !(options.min_edge_length.is_finite() && options.min_edge_length >= 0.0) {
        return Err(KernelError::Degenerate {
            what: "the minimum edge length must be a finite, non-negative distance",
        });
    }
    if !(options.sliver_aspect_ratio.is_finite() && options.sliver_aspect_ratio > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the sliver aspect ratio must be a finite, positive number",
        });
    }
    let original = body.clone();
    let mut work = body.clone();
    let pre_check = pcurve_repair::diagnose_defects(&work, options);
    let mut repair = Repair {
        options,
        rep: BTreeMap::new(),
        modified: false,
        sewn_edges: 0,
        collapsed_micro_edges: 0,
        sliver_faces_removed: 0,
        resynced_pcurves: 0,
        flipped_faces: 0,
        journal: TopologyJournal::default(),
        notes: Vec::new(),
        rule_stats: BTreeMap::new(),
    };

    repair.run_small_geometry_absorb(&mut work);
    normalize(&mut work, &repair.rep);
    repair.run_align_edge_curves(&mut work);
    if options.split_self_intersecting_loops {
        repair.run_split_self_intersecting_loops(&mut work);
    }
    if options.surface_closure_align {
        repair.run_surface_closure_align(&mut work, true);
        normalize(&mut work, &repair.rep);
    }
    repair.run_sew_edges(&mut work);
    // The seams are only real once the merged identities have landed: orientation reads the
    // neighbours a weld created, and the volume is measured on the body a caller would receive.
    normalize(&mut work, &repair.rep);
    enforce_tolerance_order(&mut work);
    if options.fix_orientation {
        repair.run_fix_orientation(&mut work);
    }
    if options.manifoldise {
        repair.run_manifoldise(&mut work);
        normalize(&mut work, &repair.rep);
    }
    if options.surface_closure_align {
        repair.run_surface_closure_align(&mut work, false);
        normalize(&mut work, &repair.rep);
    }
    repair.note_remainder(&work);
    let mut inflation = tolerance_inflation(&original, &work);

    let mut healed = repair.rebuild(&work);
    if options.canonicalize_surfaces {
        repair.run_canonicalize_surfaces(&mut healed);
    }
    if options.pcurve_domain_clamp {
        let clamp_inflation = repair.run_pcurve_domain_clamp(&mut healed);
        if clamp_inflation > 0.0 {
            enforce_tolerance_order(&mut healed);
            inflation = inflation.max(clamp_inflation);
        }
    }
    if options.resync_pcurves {
        let pcurve_inflation = repair.run_resync_pcurves(&mut healed);
        if pcurve_inflation > 0.0 {
            enforce_tolerance_order(&mut healed);
            inflation = inflation.max(pcurve_inflation);
        }
    }
    let post_check = pcurve_repair::diagnose_defects(&healed, options);
    let report = HealReport {
        sewn_edges: repair.sewn_edges,
        collapsed_micro_edges: repair.collapsed_micro_edges,
        sliver_faces_removed: repair.sliver_faces_removed,
        resynced_pcurves: repair.resynced_pcurves,
        flipped_faces: repair.flipped_faces,
        max_tolerance_inflation: inflation,
        journal: repair.journal,
        notes: repair.notes,
        rule_stats: repair.rule_stats,
        pre_check,
        post_check,
    };
    Ok((healed, report))
}

/// The state one healing run carries between its passes.
struct Repair {
    options: HealOptions,
    /// Vertex identities that have become one: `old -> surviving`.
    rep: BTreeMap<VertexId, VertexId>,
    /// Whether a pass changed the topology or the geometry, which makes the input's `sweep` a fact
    /// about a body that no longer exists.
    modified: bool,
    sewn_edges: usize,
    collapsed_micro_edges: usize,
    sliver_faces_removed: usize,
    resynced_pcurves: usize,
    flipped_faces: usize,
    journal: TopologyJournal,
    notes: Vec<String>,
    rule_stats: BTreeMap<String, HealRuleStats>,
}

impl Repair {
    fn record_rule_stats(&mut self, rule: &str, checked: usize, fixed: usize, remaining: usize) {
        let entry = self.rule_stats.entry(rule.to_string()).or_default();
        entry.checked += checked;
        entry.fixed += fixed;
        entry.remaining = remaining;
    }

    fn resolve(&self, id: VertexId) -> VertexId {
        resolve(&self.rep, id)
    }

    /// Make `drop` the same vertex as `keep`, keeping `keep`'s position.
    fn unify(&mut self, keep: VertexId, drop: VertexId) {
        let keep = self.resolve(keep);
        let drop = self.resolve(drop);
        if keep != drop {
            self.rep.insert(drop, keep);
        }
    }

    /// Say what the repair could not do, so a reader never has to infer it from a failed check.
    fn note_remainder(&mut self, body: &Body) {
        if self.collapsed_micro_edges > 0 {
            self.notes.push(format!(
                "{} micro edges collapsed",
                self.collapsed_micro_edges
            ));
        }
        if body.kind == BodyKind::Wire {
            return;
        }
        let uses = edge_uses(body);
        let unsewn = body
            .edges
            .iter()
            .filter(|edge| {
                let (forward, reversed) = uses.get(&edge.edge_id()).copied().unwrap_or((0, 0));
                !(forward == 1 && reversed == 1)
            })
            .count();
        if unsewn > 0 {
            self.notes.push(format!(
                "{unsewn} edges remain unsewn: the gap is wider than the sew tolerance"
            ));
        }
    }

    /// Rebuild the repaired body with sequential identities, recording every one the builder hands out.
    fn rebuild(&mut self, work: &Body) -> Body {
        let mut builder = Builder::new();
        let mut created: Vec<EntityId> = Vec::new();
        let mut final_ids: BTreeMap<u64, EntityId> = BTreeMap::new();
        let body_id = builder.id();
        created.push(body_id);
        final_ids.insert(work.id.value(), body_id);

        let mut vertices = Vec::with_capacity(work.vertices.len());
        for vertex in &work.vertices {
            let id = builder.id();
            created.push(id);
            final_ids.insert(vertex.id.value(), id);
            vertices.push(Vertex {
                id,
                point: vertex.point,
                tolerance: vertex.tolerance,
            });
        }

        let mut edges = Vec::with_capacity(work.edges.len());
        for edge in &work.edges {
            let id = builder.id();
            created.push(id);
            final_ids.insert(edge.id.value(), id);
            edges.push(Edge {
                id,
                curve: edge.curve,
                vertices: [
                    final_ids[&edge.vertices[0].value()],
                    final_ids[&edge.vertices[1].value()],
                ],
                tolerance: edge.tolerance,
            });
        }

        let mut shells = work.shells.clone();
        for shell in &mut shells {
            if let Some(SolidBoundary::Outer(owner) | SolidBoundary::Void(owner)) =
                &mut shell.boundary
            {
                // Both roles are uses of the same region, even if a void comes first.
                *owner = *final_ids.entry(owner.value()).or_insert_with(|| {
                    let fresh = builder.id();
                    created.push(fresh);
                    fresh
                });
            }
            for face in &mut shell.faces {
                let id = builder.id();
                created.push(id);
                final_ids.insert(face.id.value(), id);
                face.id = id;
                for coedge in face.loops.iter_mut().flat_map(|l| &mut l.coedges) {
                    coedge.edge = final_ids[&coedge.edge.value()];
                }
            }
        }

        // The journal's merge records were stated in the input's identities; they are the same story
        // only once they name the identities the returned body actually holds.
        self.journal = remap_journal(&self.journal, &self.rep, &final_ids);
        for id in created {
            self.journal.created(id);
        }

        let kind = if work.kind == BodyKind::Sheet
            && !work.shells.is_empty()
            && !work.edges.is_empty()
            && topologically_closed(work)
        {
            BodyKind::Solid
        } else {
            work.kind
        };

        Body {
            id: body_id,
            kind,
            // A body whose topology or geometry moved is no longer the sweep the input stated, and
            // saying it is would be provenance for a body that does not exist.
            sweep: if self.modified { None } else { work.sweep },
            shells,
            edges,
            vertices,
            surfaces: work.surfaces.clone(),
            curves: work.curves.clone(),
            tolerance: work.tolerance,
        }
    }
}

/// Drop the coedges of deleted edges, moving the loop's seam index to where its coedge landed.
///
/// A loop's `split` is a position in its own coedge list; dropping something before it would leave
/// it pointing at a different rim, so the index is restated rather than retained.
fn drop_coedges(loop_: &mut Loop, deleted: &BTreeSet<EdgeId>) {
    let old_split = loop_.split;
    let mut split = None;
    let mut kept = Vec::with_capacity(loop_.coedges.len());
    for (index, coedge) in loop_.coedges.iter().enumerate() {
        if deleted.contains(&coedge.edge_id()) {
            continue;
        }
        if old_split == Some(index) {
            split = Some(kept.len());
        }
        kept.push(coedge.clone());
    }
    loop_.coedges = kept;
    loop_.split = split;
}

/// Whether the topology says the body has no boundary: every edge is used once each way.
fn topologically_closed(body: &Body) -> bool {
    let uses = edge_uses(body);
    !uses.is_empty()
        && body
            .edges
            .iter()
            .all(|edge| uses.get(&edge.edge_id()).copied() == Some((1, 1)))
}

/// Restate a journal's changes in the identities a rebuilt body actually holds.
///
/// A merge's survivor may itself have been unified into an earlier vertex, so the identity is
/// followed to the root before the rebuilt id is looked up; a `from` that is gone stays named as
/// the input identity it was.
fn remap_journal(
    journal: &TopologyJournal,
    rep: &BTreeMap<VertexId, VertexId>,
    final_ids: &BTreeMap<u64, EntityId>,
) -> TopologyJournal {
    let final_id = |id: EntityId| {
        final_ids.get(&id.value()).copied().or_else(|| {
            final_ids
                .get(&resolve(rep, VertexId::from_entity(id)).value())
                .copied()
        })
    };
    let mut written = TopologyJournal::default();
    for change in journal.changes() {
        match change {
            TopologyChange::Merged { from, into } => {
                if let Some(into) = final_id(*into) {
                    let from = from.iter().map(|id| final_id(*id).unwrap_or(*id)).collect();
                    written.merged(from, into);
                }
            }
            TopologyChange::Deleted { id } => written.deleted(*id),
            TopologyChange::Created { id } => written.created(*id),
            TopologyChange::Split { from, into } => {
                written.split(
                    *from,
                    into.iter().map(|id| final_id(*id).unwrap_or(*id)).collect(),
                );
            }
        }
    }
    written
}

/// Follow a chain of vertex merges to the identity that survived.
fn resolve(rep: &BTreeMap<VertexId, VertexId>, id: VertexId) -> VertexId {
    let mut current = id;
    for _ in 0..=rep.len() {
        match rep.get(&current) {
            Some(next) if *next != current => current = *next,
            _ => break,
        }
    }
    current
}

/// The endpoint with more edges through it, so a corner does not move onto a split point.
fn higher_degree(body: &Body, one: VertexId, two: VertexId) -> (VertexId, VertexId) {
    let degree = |id: VertexId| {
        body.edges
            .iter()
            .filter(|edge| edge.vertex_ids().contains(&id))
            .count()
    };
    let (first, second) = (degree(one), degree(two));
    if first > second || (first == second && one < two) {
        (one, two)
    } else {
        (two, one)
    }
}

/// How many uses each edge has, forward and reversed.
fn edge_uses(body: &Body) -> BTreeMap<EdgeId, (usize, usize)> {
    let mut uses: BTreeMap<EdgeId, (usize, usize)> = BTreeMap::new();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            let entry = uses.entry(coedge.edge_id()).or_default();
            match coedge.sense {
                Sense::Forward => entry.0 += 1,
                Sense::Reversed => entry.1 += 1,
            }
        }
    }
    uses
}

/// The points a curve passes through, at even parameters.
fn sample_points(curve: &CurveDef) -> Vec<Point3> {
    (0..=SAMPLES)
        .map(|step| curve.point_at(step as f64 / SAMPLES as f64))
        .collect()
}

/// How long a curve is, measured along its own chords.
fn arc_length(curve: &CurveDef) -> f64 {
    let mut previous = curve.point_at(0.0);
    let mut total = 0.0;
    for point in sample_points(curve).into_iter().skip(1) {
        total += previous.distance(point);
        previous = point;
    }
    total
}

/// A tolerance that states a measured mismatch with the same margin on either side of it.
fn inflated(stated: f64, measured: f64) -> f64 {
    stated + 2.0 * measured
}

/// Apply the vertex merges, then drop entities no loop or edge still names.
fn normalize(body: &mut Body, rep: &BTreeMap<VertexId, VertexId>) {
    for edge in &mut body.edges {
        let [v0, v1] = edge.vertex_ids();
        edge.vertices = [resolve(rep, v0).as_entity(), resolve(rep, v1).as_entity()];
    }
    let mut referenced: BTreeSet<EdgeId> = BTreeSet::new();
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                for coedge in &loop_.coedges {
                    referenced.insert(coedge.edge_id());
                }
            }
            face.loops.retain(|loop_| !loop_.coedges.is_empty());
        }
        shell.faces.retain(|face| !face.loops.is_empty());
    }
    body.shells.retain(|shell| !shell.faces.is_empty());
    body.edges
        .retain(|edge| referenced.contains(&edge.edge_id()));
    let mut used: BTreeSet<VertexId> = BTreeSet::new();
    for edge in &body.edges {
        for vertex in edge.vertex_ids() {
            used.insert(vertex);
        }
    }
    body.vertices
        .retain(|vertex| used.contains(&vertex.vertex_id()));
}

/// Restate the containment order `tol(vertex) ≥ tol(edge) ≥ tol(face)` and `tol(body) ≥ tol(face)`,
/// raising what is too tight and never lowering what an entity already asked for.
fn enforce_tolerance_order(body: &mut Body) {
    let mut stated_by_faces: BTreeMap<EdgeId, f64> = BTreeMap::new();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                stated_by_faces
                    .entry(coedge.edge_id())
                    .and_modify(|stated| *stated = stated.max(face.tolerance.linear()))
                    .or_insert(face.tolerance.linear());
            }
        }
    }
    for edge in &mut body.edges {
        if let Some(stated) = stated_by_faces.get(&edge.edge_id()) {
            edge.tolerance.widen_linear(*stated);
        }
    }
    let mut stated_by_edges: BTreeMap<VertexId, f64> = BTreeMap::new();
    for edge in &body.edges {
        for vertex in edge.vertex_ids() {
            stated_by_edges
                .entry(vertex)
                .and_modify(|stated| *stated = stated.max(edge.tolerance.linear()))
                .or_insert(edge.tolerance.linear());
        }
    }
    for vertex in &mut body.vertices {
        if let Some(stated) = stated_by_edges.get(&vertex.vertex_id()) {
            vertex.tolerance.widen_linear(*stated);
        }
    }
    let mut widest = body.tolerance.linear();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        widest = widest.max(face.tolerance.linear());
    }
    for edge in &body.edges {
        widest = widest.max(edge.tolerance.linear());
    }
    for vertex in &body.vertices {
        widest = widest.max(vertex.tolerance.linear());
    }
    body.tolerance.set_linear(widest);
}

/// The widest tolerance this repair had to state, measured against the input's own numbers.
fn tolerance_inflation(original: &Body, healed: &Body) -> f64 {
    let mut widest = healed.tolerance.linear() - original.tolerance.linear();
    for vertex in &healed.vertices {
        widest = widest.max(vertex.tolerance.linear() - original.tolerance_of(vertex.id).linear());
    }
    for edge in &healed.edges {
        widest = widest.max(edge.tolerance.linear() - original.tolerance_of(edge.id).linear());
    }
    for face in healed.shells.iter().flat_map(|shell| &shell.faces) {
        widest = widest.max(face.tolerance.linear() - original.tolerance_of(face.id).linear());
    }
    widest.max(0.0)
}

/// Maximum sampled distance from a 3D curve to a surface.
fn max_curve_surface_distance(surface: &SurfaceDef, curve: &CurveDef) -> f64 {
    let mut max_d = 0.0_f64;
    for step in 0..=4 {
        let pt = curve.point_at(step as f64 / 4.0);
        let d = match surface {
            SurfaceDef::Plane { origin, normal } => (Vector3::from(pt) - Vector3::from(*origin))
                .dot(*normal)
                .abs(),
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => {
                let dir = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                let out = Vector3::from(pt) - Vector3::from(*origin);
                let radial = (out - dir * out.dot(dir)).length();
                (radial - radius).abs()
            }
            SurfaceDef::Sphere { centre, radius } => (pt.distance(*centre) - radius).abs(),
            SurfaceDef::Torus { .. }
            | SurfaceDef::Revolution { .. }
            | SurfaceDef::Offset { .. } => SurfaceEval::closest_point(surface, pt, None, 1.0)
                .map(|proj| proj.distance)
                .unwrap_or(0.0),
            _ => 0.0,
        };
        max_d = max_d.max(d);
    }
    max_d
}

fn unwrap_near(prev: f64, mut value: f64, period: Option<f64>) -> f64 {
    let Some(p) = period else {
        return value;
    };
    if !p.is_finite() || p <= 0.0 {
        return value;
    }
    while value - prev > p * 0.5 {
        value -= p;
    }
    while value - prev < -p * 0.5 {
        value += p;
    }
    value
}

fn max_entity_id(body: &Body) -> u64 {
    let mut max_id = body.id.value();
    for v in &body.vertices {
        max_id = max_id.max(v.id.value());
    }
    for e in &body.edges {
        max_id = max_id.max(e.id.value());
    }
    for shell in &body.shells {
        if let Some(SolidBoundary::Outer(owner) | SolidBoundary::Void(owner)) = shell.boundary {
            max_id = max_id.max(owner.value());
        }
        for f in &shell.faces {
            max_id = max_id.max(f.id.value());
        }
    }
    max_id
}
