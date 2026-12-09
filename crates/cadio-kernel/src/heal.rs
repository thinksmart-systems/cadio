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

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, NurbsCurve2,
    PCurve, Point2, Point3, Sense, Shell, SurfaceDef, TopologyChange, TopologyJournal, Vector3,
    Vertex,
};

use crate::error::KernelError;
use crate::nurbs_ops::split_curve;
use crate::pcurve;
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::SurfaceEval;
use crate::tessellate::{mesh_volume, tessellate};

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
    };
    Ok((healed, report))
}

/// The state one healing run carries between its passes.
struct Repair {
    options: HealOptions,
    /// Vertex identities that have become one: `old -> surviving`.
    rep: BTreeMap<u64, u64>,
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

    fn run_small_geometry_absorb(&mut self, body: &mut Body) {
        let edge_checked = body.edges.len();
        let face_checked = if self.options.collapse_sliver_faces {
            body.face_count()
        } else {
            0
        };
        let before_micro = self.collapsed_micro_edges;
        let before_sliver = self.sliver_faces_removed;
        self.collapse_micro_edges(body);
        if self.options.collapse_sliver_faces {
            self.collapse_sliver_faces(body);
        }
        let fixed = (self.collapsed_micro_edges - before_micro)
            + (self.sliver_faces_removed - before_sliver);
        let remaining = body
            .edges
            .iter()
            .filter(|e| {
                body.curve(e.curve)
                    .is_some_and(|c| arc_length(c) < self.options.min_edge_length)
            })
            .count();
        self.record_rule_stats(
            "small_geometry_absorb",
            edge_checked + face_checked,
            fixed,
            remaining,
        );
    }

    /// Check -> Clean: normalize any open-endpoint edge whose curve parameterization runs opposite
    /// to `edge.vertices[0] -> edge.vertices[1]`.
    fn run_align_edge_curves(&mut self, body: &mut Body) {
        let mut checked = 0usize;
        let mut fixed = 0usize;
        let mut reversed_edge_ids: BTreeSet<u64> = BTreeSet::new();

        for idx in 0..body.edges.len() {
            let edge = body.edges[idx].clone();
            if edge.vertices[0] == edge.vertices[1] {
                continue;
            }
            let (Some(v0), Some(v1), Some(curve)) = (
                body.vertex(edge.vertices[0]),
                body.vertex(edge.vertices[1]),
                body.curve(edge.curve),
            ) else {
                continue;
            };
            checked += 1;
            let c0 = curve.point_at(0.0);
            let c1 = curve.point_at(1.0);
            let d_fwd = v0.point.distance(c0) + v1.point.distance(c1);
            let d_rev = v0.point.distance(c1) + v1.point.distance(c0);
            if d_rev + 1e-12 < d_fwd
                && (d_rev < d_fwd * 0.5
                    || d_rev <= edge.tolerance.linear.max(self.options.sew_tolerance))
                && let Some(reversed) = reverse_curve_def(curve)
            {
                let cref = CurveRef(body.curves.len());
                body.curves.push(reversed);
                body.edges[idx].curve = cref;
                reversed_edge_ids.insert(edge.id.value());
                fixed += 1;
                self.modified = true;
            }
        }

        if !reversed_edge_ids.is_empty() {
            for shell in &mut body.shells {
                for face in &mut shell.faces {
                    for loop_ in &mut face.loops {
                        for coedge in &mut loop_.coedges {
                            if reversed_edge_ids.contains(&coedge.edge.value()) {
                                coedge.pcurve = None;
                            }
                        }
                    }
                }
            }
            self.notes.push(format!(
                "align_edge_curves: normalized {fixed} reversed edge curve(s)"
            ));
        }
        self.record_rule_stats("align_edge_curves", checked, fixed, 0);
    }

    fn run_split_self_intersecting_loops(&mut self, body: &mut Body) {
        let checked = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .map(|f| f.loops.len())
            .sum();
        let before_faces = body.face_count();
        let before_loops: usize = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .map(|f| f.loops.len())
            .sum();
        self.split_self_intersecting_loops(body);
        let after_loops: usize = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .map(|f| f.loops.len())
            .sum();
        let fixed = (body.face_count().saturating_sub(before_faces))
            + (after_loops.saturating_sub(before_loops));
        self.record_rule_stats("split_self_intersecting_loops", checked, fixed, 0);
    }

    fn run_sew_edges(&mut self, body: &mut Body) {
        let uses = edge_uses(body);
        let checked = body
            .edges
            .iter()
            .filter(|e| {
                let (f, r) = uses.get(&e.id.value()).copied().unwrap_or((0, 0));
                f + r == 1
            })
            .count();
        let before = self.sewn_edges;
        self.sew_edges(body);
        let fixed = self.sewn_edges - before;
        let uses_after = edge_uses(body);
        let remaining = if body.kind == BodyKind::Wire {
            0
        } else {
            body.edges
                .iter()
                .filter(|e| {
                    let (f, r) = uses_after.get(&e.id.value()).copied().unwrap_or((0, 0));
                    f + r == 1
                })
                .count()
        };
        self.record_rule_stats("sew_edges", checked, fixed, remaining);
    }

    fn run_fix_orientation(&mut self, body: &mut Body) {
        let checked = body.face_count();
        let before = self.flipped_faces;
        self.repair_orientation(body);
        let fixed = self.flipped_faces - before;
        let uses = edge_uses(body);
        let remaining = body
            .edges
            .iter()
            .filter(|e| {
                let (f, r) = uses.get(&e.id.value()).copied().unwrap_or((0, 0));
                (f + r == 2) && !(f == 1 && r == 1)
            })
            .count();
        self.record_rule_stats("fix_orientation", checked, fixed, remaining);
    }

    fn run_canonicalize_surfaces(&mut self, body: &mut Body) {
        let checked = body.surfaces.len();
        let before_notes = self.notes.len();
        self.canonicalize_surfaces(body);
        let fixed = usize::from(self.notes.len() > before_notes);
        self.record_rule_stats("canonicalize_surfaces", checked, fixed, 0);
    }

    fn run_resync_pcurves(&mut self, body: &mut Body) -> f64 {
        let checked = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .flat_map(|f| &f.loops)
            .map(|l| l.coedges.len())
            .sum();
        let before = self.resynced_pcurves;
        let inflation = self.resync_pcurves(body);
        let fixed = self.resynced_pcurves - before;
        let mut remaining = 0usize;
        for shell in &body.shells {
            for face in &shell.faces {
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let Some(edge) = body.edge(coedge.edge) else {
                            continue;
                        };
                        let Some(curve) = body.curve(edge.curve) else {
                            continue;
                        };
                        if coedge.pcurve.as_ref().is_some_and(|pc| {
                            !pcurve::agrees(surface, curve, pc, edge.tolerance.linear)
                        }) {
                            remaining += 1;
                        }
                    }
                }
            }
        }
        self.record_rule_stats("resync_pcurves", checked, fixed, remaining);
        inflation
    }

    /// Check -> Clean: clamp or rebuild coedge pcurves whose `(u, v)` samples escape bounded
    /// non-periodic surface or face domain limits.
    fn run_pcurve_domain_clamp(&mut self, body: &mut Body) -> f64 {
        let sew_tol = self.options.sew_tolerance;
        let body_reach = body.extent().max(1.0);
        let mut checked = 0usize;
        let mut candidates: Vec<(usize, usize, usize)> = Vec::new();

        for (s_idx, shell) in body.shells.iter().enumerate() {
            for (f_idx, face) in shell.faces.iter().enumerate() {
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                let (u_bounds, v_bounds) = non_periodic_bounds(surface, face.domain);
                if u_bounds.is_none() && v_bounds.is_none() {
                    continue;
                }
                for (l_idx, loop_) in face.loops.iter().enumerate() {
                    for (c_idx, coedge) in loop_.coedges.iter().enumerate() {
                        let Some(pc) = &coedge.pcurve else {
                            continue;
                        };
                        checked += 1;
                        if pcurve_escapes_bounds(pc, u_bounds, v_bounds) {
                            candidates.push((s_idx, f_idx, l_idx * 10_000 + c_idx));
                        }
                    }
                }
            }
        }

        let mut fixed = 0usize;
        let mut remaining = 0usize;
        let mut max_inflation = 0.0_f64;
        let mut edge_upgrades: BTreeMap<u64, f64> = BTreeMap::new();

        for (s_idx, f_idx, lc) in candidates {
            let l_idx = lc / 10_000;
            let c_idx = lc % 10_000;
            let face = &body.shells[s_idx].faces[f_idx];
            let Some(surface) = body.surface(face.surface).cloned() else {
                continue;
            };
            let coedge_edge = face.loops[l_idx].coedges[c_idx].edge;
            let Some(edge) = body.edge(coedge_edge).cloned() else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve).cloned() else {
                continue;
            };
            let (u_bounds, v_bounds) = non_periodic_bounds(&surface, face.domain);
            let effective_dom = effective_clamp_domain(face.domain, u_bounds, v_bounds);

            let mut replacement: Option<(PCurve, f64)> = None;
            if let Some(exact) = pcurve::for_coedge(body, face.surface, coedge_edge) {
                if !pcurve_escapes_bounds(&exact, u_bounds, v_bounds) {
                    replacement = Some((exact, 0.0));
                } else if let Some(clamped) = clamp_pcurve_to_bounds(&exact, u_bounds, v_bounds)
                    && pcurve::agrees(&surface, &curve, &clamped, edge.tolerance.linear)
                {
                    replacement = Some((clamped, 0.0));
                }
            }
            if replacement.is_none()
                && let Some((proj, req_tol)) = project_pcurve_on_surface(
                    &surface,
                    &curve,
                    effective_dom,
                    edge.tolerance.linear,
                    sew_tol,
                    body_reach,
                )
            {
                if !pcurve_escapes_bounds(&proj, u_bounds, v_bounds) {
                    replacement = Some((proj, req_tol));
                } else if let Some(clamped) = clamp_pcurve_to_bounds(&proj, u_bounds, v_bounds)
                    && pcurve::agrees(
                        &surface,
                        &curve,
                        &clamped,
                        req_tol.max(edge.tolerance.linear),
                    )
                {
                    replacement = Some((clamped, req_tol));
                }
            }
            if replacement.is_none()
                && let Some(existing) =
                    &body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].pcurve
                && let Some(clamped) = clamp_pcurve_to_bounds(existing, u_bounds, v_bounds)
            {
                if pcurve::agrees(&surface, &curve, &clamped, edge.tolerance.linear) {
                    replacement = Some((clamped, 0.0));
                } else if sew_tol > edge.tolerance.linear
                    && pcurve::agrees(&surface, &curve, &clamped, sew_tol)
                {
                    replacement = Some((clamped, sew_tol));
                }
            }

            if let Some((new_pc, req_tol)) = replacement {
                body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].pcurve = Some(new_pc);
                self.resynced_pcurves += 1;
                self.modified = true;
                fixed += 1;
                if req_tol > edge.tolerance.linear {
                    edge_upgrades
                        .entry(edge.id.value())
                        .and_modify(|t| *t = t.max(req_tol))
                        .or_insert(req_tol);
                }
            } else {
                // Clear an out-of-domain pcurve rather than keeping invalid parameter coordinates.
                body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].pcurve = None;
                remaining += 1;
            }
        }

        for (eid, req_tol) in edge_upgrades {
            if let Some(edge) = body.edges.iter_mut().find(|e| e.id.value() == eid)
                && req_tol > edge.tolerance.linear
            {
                max_inflation = max_inflation.max(req_tol - edge.tolerance.linear);
                edge.tolerance.linear = req_tol;
            }
        }
        if fixed > 0 {
            self.notes.push(format!(
                "pcurve_domain_clamp: clamped/rebuilt {fixed} out-of-domain pcurve(s)"
            ));
        }
        self.record_rule_stats("pcurve_domain_clamp", checked, fixed, remaining);
        max_inflation
    }

    /// Check -> Clean: align periodic seam splits, repair collapsed pole/apex rim loops,
    /// and simplify redundant collinear/tangent seam split vertices (`edge_sharpness_simplify`).
    fn run_surface_closure_align(&mut self, body: &mut Body, split_seams: bool) {
        let mut checked = 0usize;
        let mut fixed = 0usize;

        if split_seams {
            let (c1, f1) = self.align_closed_periodic_vertices(body);
            checked += c1;
            fixed += f1;

            let (c2, f2) = self.repair_collapsed_pole_apex_loops(body);
            checked += c2;
            fixed += f2;

            let (c3, f3) = self.align_seam_split_mismatches(body);
            checked += c3;
            fixed += f3;
        }

        let (c4, f4) = self.edge_sharpness_simplify(body);
        checked += c4;
        fixed += f4;

        self.record_rule_stats("surface_closure_align", checked, fixed, 0);
    }

    /// Unify distinct endpoints on closed periodic edges whose curve endpoints meet within
    /// `sew_tolerance`.
    fn align_closed_periodic_vertices(&mut self, body: &mut Body) -> (usize, usize) {
        let tol = self.options.sew_tolerance;
        let mut checked = 0usize;
        let mut fixed = 0usize;
        for edge in body.edges.clone() {
            if edge.vertices[0] == edge.vertices[1] {
                continue;
            }
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            checked += 1;
            if arc_length(curve) < self.options.min_edge_length {
                continue;
            }
            let curve_gap = curve.point_at(0.0).distance(curve.point_at(1.0));
            if curve_gap > edge.tolerance.linear.max(tol) {
                continue;
            }
            let (Some(v0), Some(v1)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                continue;
            };
            let sep = v0.point.distance(v1.point);
            if sep <= edge.tolerance.linear.max(tol) {
                let (keep, drop) = higher_degree(body, edge.vertices[0], edge.vertices[1]);
                self.unify(keep, drop);
                let keep = self.resolve(keep);
                let drop = self.resolve(drop);
                if keep != drop {
                    if let Some(v) = body.vertices.iter_mut().find(|v| v.id == keep) {
                        v.tolerance.linear = inflated(v.tolerance.linear, sep);
                    }
                    self.journal.merged(vec![keep, drop], keep);
                    self.modified = true;
                    fixed += 1;
                }
            }
        }
        (checked, fixed)
    }

    /// Drop redundant collapsed pole/apex `VERTEX_LOOP`s on multi-loop `Cone` / `Sphere` faces
    /// so `cone_apex_fan` / `sphere_cap` tessellates watertightly.
    fn repair_collapsed_pole_apex_loops(&mut self, body: &mut Body) -> (usize, usize) {
        let min_len = self.options.min_edge_length.max(1e-6);
        let tol = self.options.sew_tolerance.max(1e-4);
        let mut checked = 0usize;
        let mut fixed = 0usize;
        let mut deleted_edges: BTreeSet<u64> = BTreeSet::new();

        for shell in &body.shells {
            for face in &shell.faces {
                if face.loops.len() < 2 {
                    continue;
                }
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                if !matches!(
                    surface,
                    SurfaceDef::Cone { .. } | SurfaceDef::Sphere { .. } | SurfaceDef::Nurbs(_)
                ) {
                    continue;
                }
                checked += face.loops.len();
                for loop_ in &face.loops {
                    let mut total_arc = 0.0;
                    let mut all_near_singularity = true;
                    for coedge in &loop_.coedges {
                        let Some(edge) = body.edge(coedge.edge) else {
                            all_near_singularity = false;
                            break;
                        };
                        let Some(curve) = body.curve(edge.curve) else {
                            all_near_singularity = false;
                            break;
                        };
                        total_arc += arc_length(curve);
                        for vid in edge.vertices {
                            let Some(v) = body.vertex(vid) else {
                                all_near_singularity = false;
                                break;
                            };
                            let near = match surface {
                                SurfaceDef::Cone { apex, .. } => v.point.distance(*apex) <= tol,
                                SurfaceDef::Sphere { centre, radius } => {
                                    let north = Point3::new(centre.x, centre.y, centre.z + *radius);
                                    let south = Point3::new(centre.x, centre.y, centre.z - *radius);
                                    v.point.distance(north) <= tol || v.point.distance(south) <= tol
                                }
                                SurfaceDef::Nurbs(_) => total_arc <= min_len,
                                _ => false,
                            };
                            if !near {
                                all_near_singularity = false;
                            }
                        }
                    }
                    if all_near_singularity && total_arc <= min_len {
                        for coedge in &loop_.coedges {
                            if deleted_edges.insert(coedge.edge.value()) {
                                self.journal.deleted(coedge.edge);
                                fixed += 1;
                                self.modified = true;
                            }
                        }
                    }
                }
            }
        }

        if !deleted_edges.is_empty() {
            for shell in &mut body.shells {
                for face in &mut shell.faces {
                    for loop_ in &mut face.loops {
                        drop_coedges(loop_, &deleted_edges);
                    }
                    face.loops.retain(|l| !l.coedges.is_empty());
                }
            }
            body.edges
                .retain(|e| !deleted_edges.contains(&e.id.value()));
        }
        (checked, fixed)
    }

    /// Split free-rim edges at intermediate free-rim vertices that lie on their curve within
    /// `sew_tolerance` so `sew_edges` can weld seam-split mismatches.
    fn align_seam_split_mismatches(&mut self, body: &mut Body) -> (usize, usize) {
        if body.kind == BodyKind::Wire {
            return (0, 0);
        }
        let tol = self.options.sew_tolerance;
        let uses = edge_uses(body);
        let free_edges: Vec<Edge> = body
            .edges
            .iter()
            .filter(|e| {
                let (f, r) = uses.get(&e.id.value()).copied().unwrap_or((0, 0));
                f + r == 1
            })
            .cloned()
            .collect();
        if free_edges.len() < 2 {
            return (free_edges.len(), 0);
        }

        let mut free_vertex_ids: BTreeSet<u64> = BTreeSet::new();
        for e in &free_edges {
            free_vertex_ids.insert(e.vertices[0].value());
            free_vertex_ids.insert(e.vertices[1].value());
        }
        let free_vertices: Vec<Vertex> = body
            .vertices
            .iter()
            .filter(|v| free_vertex_ids.contains(&v.id.value()))
            .cloned()
            .collect();

        let checked = free_edges.len();
        let mut fixed = 0usize;
        let mut next_id = max_entity_id(body) + 1;

        for edge in free_edges {
            let Some(curve) = body.curve(edge.curve).cloned() else {
                continue;
            };
            if arc_length(&curve) < self.options.min_edge_length * 4.0 {
                continue;
            }
            let mut best: Option<(EntityId, f64, f64)> = None;
            for v in &free_vertices {
                if v.id == edge.vertices[0] || v.id == edge.vertices[1] {
                    continue;
                }
                if let Some((t, dist)) = closest_param_on_curve(&curve, v.point)
                    && dist <= tol
                    && (0.02..=0.98).contains(&t)
                    && best.is_none_or(|(_, _, bd)| dist < bd)
                {
                    best = Some((v.id, t, dist));
                }
            }
            let Some((split_v, t, _)) = best else {
                continue;
            };
            let Some((left_curve, right_curve)) = split_curve_def(&curve, t) else {
                continue;
            };
            let left_cref = CurveRef(body.curves.len());
            body.curves.push(left_curve);
            let right_cref = CurveRef(body.curves.len());
            body.curves.push(right_curve);

            let e_left_id = EntityId::new(next_id);
            next_id += 1;
            let e_right_id = EntityId::new(next_id);
            next_id += 1;

            body.edges.push(Edge {
                id: e_left_id,
                curve: left_cref,
                vertices: [edge.vertices[0], split_v],
                tolerance: edge.tolerance,
            });
            body.edges.push(Edge {
                id: e_right_id,
                curve: right_cref,
                vertices: [split_v, edge.vertices[1]],
                tolerance: edge.tolerance,
            });
            body.edges.retain(|e| e.id != edge.id);

            for shell in &mut body.shells {
                for face in &mut shell.faces {
                    for loop_ in &mut face.loops {
                        let mut new_coedges = Vec::with_capacity(loop_.coedges.len() + 1);
                        for c in &loop_.coedges {
                            if c.edge == edge.id {
                                match c.sense {
                                    Sense::Forward => {
                                        new_coedges.push(Coedge {
                                            edge: e_left_id,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                        new_coedges.push(Coedge {
                                            edge: e_right_id,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                    }
                                    Sense::Reversed => {
                                        new_coedges.push(Coedge {
                                            edge: e_right_id,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                        new_coedges.push(Coedge {
                                            edge: e_left_id,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                    }
                                }
                            } else {
                                new_coedges.push(c.clone());
                            }
                        }
                        loop_.coedges = new_coedges;
                        loop_.split = None;
                    }
                }
            }

            self.journal.split(edge.id, vec![e_left_id, e_right_id]);
            self.modified = true;
            fixed += 1;
        }
        (checked, fixed)
    }

    /// Remove redundant collinear/tangent degree-2 split vertices (`edge_sharpness_simplify`).
    fn edge_sharpness_simplify(&mut self, body: &mut Body) -> (usize, usize) {
        let tol = self.options.sew_tolerance.clamp(1e-6, 1e-3);
        let mut checked = 0usize;
        let mut fixed = 0usize;

        loop {
            let mut vertex_edges: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
            for (idx, edge) in body.edges.iter().enumerate() {
                if edge.vertices[0] == edge.vertices[1] {
                    continue;
                }
                vertex_edges
                    .entry(edge.vertices[0].value())
                    .or_default()
                    .push(idx);
                vertex_edges
                    .entry(edge.vertices[1].value())
                    .or_default()
                    .push(idx);
            }

            let mut merged_one = false;
            for (v_val, e_indices) in vertex_edges {
                if e_indices.len() != 2 || e_indices[0] == e_indices[1] {
                    continue;
                }
                checked += 1;
                let e1 = body.edges[e_indices[0]].clone();
                let e2 = body.edges[e_indices[1]].clone();
                let v_id = EntityId::new(v_val);

                // Orient both edges so e1 ends at v_id and e2 starts at v_id.
                let (e1_start, e1_rev) = if e1.vertices[1] == v_id {
                    (e1.vertices[0], false)
                } else {
                    (e1.vertices[1], true)
                };
                let (e2_end, e2_rev) = if e2.vertices[0] == v_id {
                    (e2.vertices[1], false)
                } else {
                    (e2.vertices[0], true)
                };
                if e1_start == e2_end {
                    // Merging would create a closed periodic edge; only do so if curves merge cleanly,
                    // otherwise keep distinct to avoid collapsing a 2-edge loop into 1 edge.
                    continue;
                }

                // Check that every loop using e1 or e2 uses them consecutively across v_id.
                if !edges_consecutive_in_all_loops(body, e1.id, e2.id) {
                    continue;
                }

                let (Some(c1), Some(c2)) = (body.curve(e1.curve), body.curve(e2.curve)) else {
                    continue;
                };
                let Some(merged_curve) = merge_tangent_curves(c1, e1_rev, c2, e2_rev, tol) else {
                    continue;
                };

                let new_cref = CurveRef(body.curves.len());
                body.curves.push(merged_curve);
                body.edges[e_indices[0]].curve = new_cref;
                body.edges[e_indices[0]].vertices = [e1_start, e2_end];
                body.edges[e_indices[0]].tolerance.linear =
                    e1.tolerance.linear.max(e2.tolerance.linear);

                for shell in &mut body.shells {
                    for face in &mut shell.faces {
                        for loop_ in &mut face.loops {
                            for coedge in &mut loop_.coedges {
                                if coedge.edge == e1.id {
                                    if e1_rev {
                                        coedge.sense = coedge.sense.flipped();
                                    }
                                    coedge.pcurve = None;
                                }
                            }
                            drop_coedges(loop_, &BTreeSet::from([e2.id.value()]));
                        }
                    }
                }
                body.edges.retain(|e| e.id != e2.id);
                self.journal.merged(vec![e1.id, e2.id], e1.id);
                self.journal.deleted(v_id);
                self.modified = true;
                fixed += 1;
                merged_one = true;
                break;
            }
            if !merged_one {
                break;
            }
        }
        (checked, fixed)
    }

    /// Check -> Clean: detect non-manifold edges (`use_count > 2` or inconsistent same-sense
    /// sharing), split disconnected fins into consistent orientable shells (or clean sheet
    /// components), and record honest diagnostics in `HealReport.notes` & `rule_stats`.
    fn run_manifoldise(&mut self, body: &mut Body) {
        if body.kind == BodyKind::Wire || body.shells.is_empty() {
            self.record_rule_stats("manifoldise", 0, 0, 0);
            return;
        }
        let checked = body.edges.len();
        type CoedgeLocation = (usize, usize, usize, usize, Sense);
        let mut edge_uses_map: BTreeMap<u64, Vec<CoedgeLocation>> = BTreeMap::new();
        for (s_idx, shell) in body.shells.iter().enumerate() {
            for (f_idx, face) in shell.faces.iter().enumerate() {
                for (l_idx, loop_) in face.loops.iter().enumerate() {
                    for (c_idx, coedge) in loop_.coedges.iter().enumerate() {
                        edge_uses_map.entry(coedge.edge.value()).or_default().push((
                            s_idx,
                            f_idx,
                            l_idx,
                            c_idx,
                            coedge.sense,
                        ));
                    }
                }
            }
        }

        let mut next_id = max_entity_id(body) + 1;
        let mut split_count = 0usize;
        let mut remaining = 0usize;

        for (eid_val, uses) in edge_uses_map {
            if uses.len() <= 2 {
                if uses.len() == 2 && uses[0].4 == uses[1].4 {
                    if uses[0].0 == uses[1].0 && uses[0].1 == uses[1].1 {
                        // Same-face same-sense self-slit cannot be split into two shells.
                        remaining += 1;
                        continue;
                    }
                    let Some(orig_edge) =
                        body.edges.iter().find(|e| e.id.value() == eid_val).cloned()
                    else {
                        continue;
                    };
                    let new_id = EntityId::new(next_id);
                    next_id += 1;
                    body.edges.push(Edge {
                        id: new_id,
                        curve: orig_edge.curve,
                        vertices: orig_edge.vertices,
                        tolerance: orig_edge.tolerance,
                    });
                    let (s_idx, f_idx, l_idx, c_idx, _) = uses[1];
                    body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].edge = new_id;
                    self.journal.split(orig_edge.id, vec![orig_edge.id, new_id]);
                    self.modified = true;
                    split_count += 1;
                }
                continue;
            }

            let Some(orig_edge) = body.edges.iter().find(|e| e.id.value() == eid_val).cloned()
            else {
                continue;
            };
            let fwd_idx = uses.iter().position(|u| u.4 == Sense::Forward);
            let rev_idx = uses.iter().position(|u| u.4 == Sense::Reversed);
            let mut keep_set = BTreeSet::new();
            if let (Some(fi), Some(ri)) = (fwd_idx, rev_idx) {
                keep_set.insert(fi);
                keep_set.insert(ri);
            } else {
                keep_set.insert(0);
            }

            let mut split_ids = vec![orig_edge.id];
            for (u_idx, &(s_idx, f_idx, l_idx, c_idx, _)) in uses.iter().enumerate() {
                if keep_set.contains(&u_idx) {
                    continue;
                }
                let new_id = EntityId::new(next_id);
                next_id += 1;
                body.edges.push(Edge {
                    id: new_id,
                    curve: orig_edge.curve,
                    vertices: orig_edge.vertices,
                    tolerance: orig_edge.tolerance,
                });
                body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].edge = new_id;
                split_ids.push(new_id);
            }
            if split_ids.len() > 1 {
                self.journal.split(orig_edge.id, split_ids);
                self.modified = true;
                split_count += 1;
            }
        }

        if split_count > 0 {
            // Partition faces into connected manifold shells.
            let all_faces: Vec<Face> = body
                .shells
                .iter()
                .flat_map(|s| s.faces.iter().cloned())
                .collect();
            let mut edge_to_faces: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
            for (f_idx, face) in all_faces.iter().enumerate() {
                for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                    edge_to_faces
                        .entry(coedge.edge.value())
                        .or_default()
                        .push(f_idx);
                }
            }
            let mut visited = vec![false; all_faces.len()];
            let mut new_shells = Vec::new();
            for start in 0..all_faces.len() {
                if visited[start] {
                    continue;
                }
                visited[start] = true;
                let mut comp = Vec::new();
                let mut queue = std::collections::VecDeque::from([start]);
                while let Some(curr) = queue.pop_front() {
                    comp.push(all_faces[curr].clone());
                    for coedge in all_faces[curr].loops.iter().flat_map(|l| &l.coedges) {
                        if let Some(neighbors) = edge_to_faces.get(&coedge.edge.value()) {
                            for &nb in neighbors {
                                if !visited[nb] {
                                    visited[nb] = true;
                                    queue.push_back(nb);
                                }
                            }
                        }
                    }
                }
                new_shells.push(Shell { faces: comp });
            }
            body.shells = new_shells;
            if !topologically_closed(body) {
                body.kind = BodyKind::Sheet;
            }
            self.notes.push(format!(
                "manifoldise: split {split_count} non-manifold edge(s) into {} orientable shell(s)",
                body.shells.len()
            ));
        }

        self.record_rule_stats("manifoldise", checked, split_count, remaining);
    }

    fn canonicalize_surfaces(&mut self, body: &mut Body) {
        use crate::surface_eval::SurfaceEval;
        let tol = body
            .tolerance
            .linear
            .max(self.options.sew_tolerance)
            .max(1e-7);
        let mut changed_surfaces: BTreeMap<usize, bool> = BTreeMap::new();
        for (idx, surface) in body.surfaces.iter_mut().enumerate() {
            let (replacement, mid_uv) = match surface {
                cadio_model::SurfaceDef::Nurbs(nurbs) => {
                    let ([u0, u1], [v0, v1]) = nurbs.domain();
                    (
                        crate::nurbs_ops::surface_to_canonic(nurbs, tol),
                        (0.5 * (u0 + u1), 0.5 * (v0 + v1)),
                    )
                }
                cadio_model::SurfaceDef::Offset { base, distance } => {
                    let simplified = crate::shell::simplify_offset(base, *distance);
                    let rep = if &simplified != surface {
                        Some(simplified)
                    } else {
                        None
                    };
                    (rep, (0.5, 0.5))
                }
                _ => (None, (0.0, 0.0)),
            };
            if let Some(canonic) = replacement {
                let old_sample = surface.eval(mid_uv.0, mid_uv.1);
                let flip = if old_sample.normal != cadio_model::Vector3::ZERO
                    && let Some(proj) = canonic.closest_point(old_sample.point, None, tol.max(1e-6))
                {
                    let new_normal = canonic.eval(proj.u, proj.v).normal;
                    new_normal != cadio_model::Vector3::ZERO
                        && old_sample.normal.dot(new_normal) < 0.0
                } else {
                    false
                };
                *surface = canonic;
                changed_surfaces.insert(idx, flip);
            }
        }
        if changed_surfaces.is_empty() {
            return;
        }
        self.modified = true;
        let mut count = 0usize;
        for face in body
            .shells
            .iter_mut()
            .flat_map(|shell| shell.faces.iter_mut())
        {
            if let Some(&flip) = changed_surfaces.get(&face.surface.0) {
                if flip {
                    face.sense = face.sense.flipped();
                    self.flipped_faces += 1;
                }
                face.domain = None;
                for loop_ in &mut face.loops {
                    for coedge in &mut loop_.coedges {
                        coedge.pcurve = None;
                    }
                }
                count += 1;
            }
        }
        self.notes.push(format!(
            "canonicalized {} surface(s) across {} face(s)",
            changed_surfaces.len(),
            count
        ));
    }

    fn resolve(&self, id: EntityId) -> EntityId {
        resolve(&self.rep, id)
    }

    /// Make `drop` the same vertex as `keep`, keeping `keep`'s position.
    fn unify(&mut self, keep: EntityId, drop: EntityId) {
        let keep = self.resolve(keep);
        let drop = self.resolve(drop);
        if keep != drop {
            self.rep.insert(drop.value(), keep.value());
        }
    }

    /// Drop edges whose curve is shorter than `min_edge_length`, unifying their endpoints.
    ///
    /// A closed periodic edge — a circle whose two vertices are one — has zero endpoint separation
    /// by design and a real arc length, so it is never a micro edge unless its arc length itself is
    /// below `min_edge_length` (a zero-length / degenerate pole edge).
    fn collapse_micro_edges(&mut self, body: &mut Body) {
        let mut deleted: BTreeSet<u64> = BTreeSet::new();
        for edge in body.edges.clone() {
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let arc = arc_length(curve);
            if edge.vertices[0] == edge.vertices[1] {
                if arc < self.options.min_edge_length {
                    deleted.insert(edge.id.value());
                    self.journal.deleted(edge.id);
                    self.collapsed_micro_edges += 1;
                    self.modified = true;
                }
                continue;
            }
            let (Some(one), Some(two)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                continue;
            };
            let separation = one.point.distance(two.point);
            // Two distinct vertices at the same point on a non-micro closed curve are unified
            // into a periodic edge rather than left as a DegenerateEdge.
            if arc >= self.options.min_edge_length && separation <= edge.tolerance.linear {
                let (keep, drop) = higher_degree(body, edge.vertices[0], edge.vertices[1]);
                self.unify(keep, drop);
                let keep = self.resolve(keep);
                let drop = self.resolve(drop);
                if keep != drop {
                    if let Some(vertex) = body.vertices.iter_mut().find(|vertex| vertex.id == keep)
                    {
                        vertex.tolerance.linear = inflated(vertex.tolerance.linear, separation);
                    }
                    self.journal.merged(vec![keep, drop], keep);
                    self.modified = true;
                }
                continue;
            }
            if arc >= self.options.min_edge_length || separation >= self.options.min_edge_length {
                continue;
            }
            let (keep, drop) = higher_degree(body, edge.vertices[0], edge.vertices[1]);
            self.unify(keep, drop);
            let keep = self.resolve(keep);
            let drop = self.resolve(drop);
            // The corner that survives stands for a run of `separation`, so it must say it may.
            if let Some(vertex) = body.vertices.iter_mut().find(|vertex| vertex.id == keep) {
                vertex.tolerance.linear = inflated(vertex.tolerance.linear, separation);
            }
            deleted.insert(edge.id.value());
            self.journal.merged(vec![keep, drop], keep);
            self.journal.deleted(edge.id);
            self.collapsed_micro_edges += 1;
            self.modified = true;
        }
        // Also drop degenerate pole loops whose remaining coedges have total perimeter < min_edge_length.
        for shell in &body.shells {
            for face in &shell.faces {
                for loop_ in &face.loops {
                    let mut total_arc = 0.0;
                    let mut active_count = 0usize;
                    for coedge in &loop_.coedges {
                        if deleted.contains(&coedge.edge.value()) {
                            continue;
                        }
                        if let Some(edge) = body.edge(coedge.edge)
                            && let Some(curve) = body.curve(edge.curve)
                        {
                            total_arc += arc_length(curve);
                            active_count += 1;
                        }
                    }
                    if active_count > 0 && total_arc < self.options.min_edge_length {
                        for coedge in &loop_.coedges {
                            if deleted.insert(coedge.edge.value()) {
                                self.journal.deleted(coedge.edge);
                                self.collapsed_micro_edges += 1;
                                self.modified = true;
                            }
                        }
                    }
                }
            }
        }
        if deleted.is_empty() {
            return;
        }
        body.edges
            .retain(|edge| !deleted.contains(&edge.id.value()));
        let mut dropped_faces: Vec<EntityId> = Vec::new();
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                for loop_ in &mut face.loops {
                    drop_coedges(loop_, &deleted);
                }
                face.loops.retain(|loop_| !loop_.coedges.is_empty());
                if face.loops.is_empty() {
                    dropped_faces.push(face.id);
                }
            }
            shell.faces.retain(|face| !face.loops.is_empty());
        }
        body.shells.retain(|shell| !shell.faces.is_empty());
        for id in dropped_faces {
            self.journal.deleted(id);
        }
    }

    /// Detect and collapse 2-edge, 3-edge, and 4-edge sliver faces.
    fn collapse_sliver_faces(&mut self, body: &mut Body) {
        let body_extent = body.extent().max(1e-6);
        let mut deleted_faces: BTreeSet<u64> = BTreeSet::new();
        let mut deleted_edges: BTreeSet<u64> = BTreeSet::new();
        let face_snapshot: Vec<Face> = body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter().cloned())
            .collect();

        for face in &face_snapshot {
            if deleted_faces.contains(&face.id.value()) {
                continue;
            }
            if face.loops.len() != 1 {
                continue;
            }
            let coedges = &face.loops[0].coedges;
            let n = coedges.len();
            if !(2..=4).contains(&n) {
                continue;
            }
            if coedges
                .iter()
                .any(|c| deleted_edges.contains(&c.edge.value()))
            {
                continue;
            }
            let mut lengths = Vec::with_capacity(n);
            let mut boundary_pts = Vec::with_capacity(n * SAMPLES);
            let mut valid = true;
            for coedge in coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    valid = false;
                    break;
                };
                let Some(curve) = body.curve(edge.curve) else {
                    valid = false;
                    break;
                };
                lengths.push(arc_length(curve));
                for step in 0..SAMPLES {
                    let u = step as f64 / SAMPLES as f64;
                    let t = match coedge.sense {
                        Sense::Forward => u,
                        Sense::Reversed => 1.0 - u,
                    };
                    boundary_pts.push(curve.point_at(t));
                }
            }
            if !valid || boundary_pts.len() < 3 {
                continue;
            }
            let Some((length, max_width, area)) = sliver_metrics(&boundary_pts) else {
                continue;
            };
            let aspect_ratio = length / max_width.max(1e-15);
            let tiny_area = area < (body_extent * body_extent * 0.02).max(1e-6);
            let is_sliver = max_width < self.options.min_edge_length * 10.0
                || (aspect_ratio > self.options.sliver_aspect_ratio && tiny_area);
            if !is_sliver {
                continue;
            }

            // Pick opposite long edges (keep, drop) and any short edges to collapse.
            let (keep_idx, drop_idx, short_indices): (usize, usize, Vec<usize>) = match n {
                2 => {
                    if lengths[0] >= lengths[1] {
                        (0, 1, Vec::new())
                    } else {
                        (1, 0, Vec::new())
                    }
                }
                3 => {
                    let short = (0..3)
                        .min_by(|&a, &b| lengths[a].total_cmp(&lengths[b]))
                        .unwrap_or(0);
                    let a = (short + 1) % 3;
                    let b = (short + 2) % 3;
                    if lengths[a] >= lengths[b] {
                        (a, b, vec![short])
                    } else {
                        (b, a, vec![short])
                    }
                }
                4 => {
                    let (long_a, long_b, short_a, short_b) =
                        if lengths[0] + lengths[2] >= lengths[1] + lengths[3] {
                            (0, 2, 1, 3)
                        } else {
                            (1, 3, 0, 2)
                        };
                    if lengths[long_a] >= lengths[long_b] {
                        (long_a, long_b, vec![short_a, short_b])
                    } else {
                        (long_b, long_a, vec![short_a, short_b])
                    }
                }
                _ => continue,
            };

            let keep_coedge = &coedges[keep_idx];
            let drop_coedge = &coedges[drop_idx];
            if keep_coedge.edge == drop_coedge.edge {
                continue;
            }
            let (Some(keep_edge), Some(drop_edge)) = (
                body.edge(keep_coedge.edge).cloned(),
                body.edge(drop_coedge.edge).cloned(),
            ) else {
                continue;
            };

            // Collapse short edges by unifying their endpoints.
            for &s_idx in &short_indices {
                let s_id = coedges[s_idx].edge;
                if let Some(s_edge) = body.edge(s_id).cloned() {
                    let v0 = self.resolve(s_edge.vertices[0]);
                    let v1 = self.resolve(s_edge.vertices[1]);
                    if v0 != v1 {
                        let sep = body
                            .vertex(v0)
                            .zip(body.vertex(v1))
                            .map(|(a, b)| a.point.distance(b.point))
                            .unwrap_or(max_width);
                        let base_v_tol = body
                            .vertex(v0)
                            .map(|v| v.tolerance.linear)
                            .unwrap_or(0.0)
                            .max(body.vertex(v1).map(|v| v.tolerance.linear).unwrap_or(0.0));
                        let (kv, dv) = higher_degree(body, v0, v1);
                        self.unify(kv, dv);
                        let kv = self.resolve(kv);
                        if let Some(v) = body.vertices.iter_mut().find(|v| v.id == kv) {
                            v.tolerance.linear =
                                inflated(v.tolerance.linear.max(base_v_tol), sep * 0.5);
                        }
                        self.journal.merged(vec![kv, dv], kv);
                    }
                    if deleted_edges.insert(s_id.value()) {
                        self.journal.deleted(s_id);
                    }
                }
            }

            // Merge drop_edge into keep_edge.
            let reverse = keep_coedge.sense == drop_coedge.sense;
            let (dv0, dv1) = if reverse {
                (drop_edge.vertices[1], drop_edge.vertices[0])
            } else {
                (drop_edge.vertices[0], drop_edge.vertices[1])
            };
            let kv0 = self.resolve(keep_edge.vertices[0]);
            let dv0 = self.resolve(dv0);
            let mut merged_v0_tol = body
                .vertex(kv0)
                .map(|v| v.tolerance.linear)
                .unwrap_or(0.0)
                .max(body.vertex(dv0).map(|v| v.tolerance.linear).unwrap_or(0.0));
            if kv0 != dv0 {
                let (kv, dv) = higher_degree(body, kv0, dv0);
                self.unify(kv, dv);
                self.journal.merged(vec![kv, dv], kv);
            }
            let kv1 = self.resolve(keep_edge.vertices[1]);
            let dv1 = self.resolve(dv1);
            let mut merged_v1_tol = body
                .vertex(kv1)
                .map(|v| v.tolerance.linear)
                .unwrap_or(0.0)
                .max(body.vertex(dv1).map(|v| v.tolerance.linear).unwrap_or(0.0));
            if kv1 != dv1 {
                let (kv, dv) = higher_degree(body, kv1, dv1);
                self.unify(kv, dv);
                self.journal.merged(vec![kv, dv], kv);
            }

            let margin = max_width * 0.5;
            let stated_edge_tol = keep_edge.tolerance.linear.max(drop_edge.tolerance.linear);
            let new_edge_tol = inflated(stated_edge_tol, margin);
            if let Some(e) = body.edges.iter_mut().find(|e| e.id == keep_edge.id) {
                e.tolerance.linear = e.tolerance.linear.max(new_edge_tol);
            }
            merged_v0_tol = inflated(merged_v0_tol, margin).max(new_edge_tol);
            merged_v1_tol = inflated(merged_v1_tol, margin).max(new_edge_tol);
            for (vid, req_tol) in [
                (self.resolve(kv0), merged_v0_tol),
                (self.resolve(kv1), merged_v1_tol),
            ] {
                if let Some(v) = body.vertices.iter_mut().find(|v| v.id == vid) {
                    v.tolerance.linear = v.tolerance.linear.max(req_tol);
                }
            }

            deleted_edges.insert(drop_edge.id.value());
            self.journal
                .merged(vec![keep_edge.id, drop_edge.id], keep_edge.id);
            deleted_faces.insert(face.id.value());
            self.journal.deleted(face.id);
            self.sliver_faces_removed += 1;
            self.modified = true;

            // Re-point adjacent faces' coedges from drop_edge to keep_edge and drop short edges.
            let keep_curve = body.curve(keep_edge.curve).cloned();
            let surfaces = body.surfaces.clone();
            for shell in &mut body.shells {
                for other_face in &mut shell.faces {
                    if deleted_faces.contains(&other_face.id.value()) {
                        continue;
                    }
                    let mut touched = false;
                    for loop_ in &mut other_face.loops {
                        for coedge in &mut loop_.coedges {
                            if coedge.edge == drop_edge.id {
                                coedge.edge = keep_edge.id;
                                if reverse {
                                    coedge.sense = coedge.sense.flipped();
                                }
                                coedge.pcurve = None;
                                touched = true;
                            }
                        }
                        drop_coedges(loop_, &deleted_edges);
                    }
                    if touched
                        && let (Some(surface), Some(curve)) =
                            (surfaces.get(other_face.surface.0), keep_curve.as_ref())
                    {
                        let dev = max_curve_surface_distance(surface, curve);
                        if dev > other_face.tolerance.linear {
                            other_face.tolerance.linear = dev * 1.01;
                        }
                    }
                }
            }
        }

        if deleted_faces.is_empty() {
            return;
        }
        body.edges
            .retain(|edge| !deleted_edges.contains(&edge.id.value()));
        for shell in &mut body.shells {
            shell
                .faces
                .retain(|face| !deleted_faces.contains(&face.id.value()));
            for face in &mut shell.faces {
                face.loops.retain(|loop_| !loop_.coedges.is_empty());
            }
            shell.faces.retain(|face| !face.loops.is_empty());
        }
        body.shells.retain(|shell| !shell.faces.is_empty());
        self.notes.push(format!(
            "{} sliver face(s) collapsed",
            self.sliver_faces_removed
        ));
    }

    /// Detect figure-8 / crossing 2D/3D loops and split them into simple outer/inner loops.
    fn split_self_intersecting_loops(&mut self, body: &mut Body) {
        let mut next_id = max_entity_id(body) + 1;
        let tol = self.options.sew_tolerance.max(1e-3);

        // Pass 1: split geometrically crossing edges inside any loop.
        let mut guard = 0usize;
        while guard < 16 {
            guard += 1;
            let mut crossing: Option<(EntityId, usize, usize, f64, f64, Point3)> = None;
            'outer: for shell in &body.shells {
                for face in &shell.faces {
                    let Some(surface) = body.surface(face.surface) else {
                        continue;
                    };
                    for loop_ in &face.loops {
                        let n = loop_.coedges.len();
                        if n < 4 {
                            continue;
                        }
                        let poly2d: Vec<Vec<(f64, Point2)>> = loop_
                            .coedges
                            .iter()
                            .map(|c| sample_coedge_2d(body, surface, c))
                            .collect();
                        for i in 0..n {
                            for j in (i + 2)..n {
                                if i == 0 && j == n - 1 {
                                    continue;
                                }
                                if let Some((s_co, t_co, pt3)) = find_coedge_crossing(
                                    body,
                                    &loop_.coedges[i],
                                    &loop_.coedges[j],
                                    &poly2d[i],
                                    &poly2d[j],
                                    tol,
                                ) {
                                    let edge_i = loop_.coedges[i].edge;
                                    let edge_j = loop_.coedges[j].edge;
                                    if edge_i != edge_j {
                                        crossing = Some((edge_i, i, j, s_co, t_co, pt3));
                                        self.apply_edge_crossing_split(
                                            body,
                                            edge_i,
                                            loop_.coedges[i].sense,
                                            s_co,
                                            edge_j,
                                            loop_.coedges[j].sense,
                                            t_co,
                                            pt3,
                                            &mut next_id,
                                        );
                                        break 'outer;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if crossing.is_none() {
                break;
            }
        }

        // Pass 2: split topological figure-8 loops at repeated vertices into simple loops.
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                let surface = body.surfaces.get(face.surface.0).cloned();
                let mut new_loops = Vec::new();
                let mut face_changed = false;
                for loop_ in &face.loops {
                    // A periodic seam-slit loop traverses the same seam edge in both senses;
                    // splitting it at its repeated seam vertex would destroy the seam slit
                    // needed by `cone_apex_fan` / `seam_split_belt_rings` / periodic trimmers.
                    if loop_has_seam_slit(loop_) {
                        new_loops.push(loop_.clone());
                        continue;
                    }
                    let parts = split_loop_at_repeated_vertices(&body.edges, loop_);
                    if parts.len() <= 1 {
                        new_loops.push(loop_.clone());
                        continue;
                    }
                    face_changed = true;
                    let mut areas: Vec<f64> = Vec::with_capacity(parts.len());
                    let mut polys: Vec<Vec<Point2>> = Vec::with_capacity(parts.len());
                    for part in &parts {
                        let pts = loop_2d_polygon(
                            &body.edges,
                            &body.curves,
                            &body.vertices,
                            surface.as_ref(),
                            part,
                        );
                        areas.push(polygon_signed_area(&pts));
                        polys.push(pts);
                    }
                    let largest_idx = (0..parts.len())
                        .max_by(|&a, &b| areas[a].abs().total_cmp(&areas[b].abs()))
                        .unwrap_or(0);
                    let largest_sign = areas[largest_idx].signum();
                    for (idx, mut part) in parts.into_iter().enumerate() {
                        part.split = None;
                        if idx == largest_idx {
                            part.internal = loop_.internal;
                        } else {
                            let inside = polygon_interior_sample(&polys[idx])
                                .is_some_and(|p| point_in_polygon(p, &polys[largest_idx]));
                            let opposite_sign = areas[idx].signum() * largest_sign < 0.0;
                            part.internal = if loop_.internal { true } else { inside };
                            // Disjoint exterior lobes wind consistently with the largest lobe.
                            if !loop_.internal && !inside && opposite_sign {
                                part.coedges.reverse();
                                for coedge in &mut part.coedges {
                                    coedge.sense = coedge.sense.flipped();
                                }
                            }
                        }
                        new_loops.push(part);
                    }
                }
                if face_changed {
                    face.loops = new_loops;
                    self.modified = true;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_edge_crossing_split(
        &mut self,
        body: &mut Body,
        edge_i_id: EntityId,
        sense_i: Sense,
        s_co: f64,
        edge_j_id: EntityId,
        sense_j: Sense,
        t_co: f64,
        cross_pt: Point3,
        next_id: &mut u64,
    ) {
        let Some(edge_i) = body.edge(edge_i_id).cloned() else {
            return;
        };
        let Some(edge_j) = body.edge(edge_j_id).cloned() else {
            return;
        };
        let Some(curve_i) = body.curve(edge_i.curve).cloned() else {
            return;
        };
        let Some(curve_j) = body.curve(edge_j.curve).cloned() else {
            return;
        };
        let u_i = match sense_i {
            Sense::Forward => s_co,
            Sense::Reversed => 1.0 - s_co,
        };
        let u_j = match sense_j {
            Sense::Forward => t_co,
            Sense::Reversed => 1.0 - t_co,
        };
        let Some((ci_a, ci_b)) = split_curve_def(&curve_i, u_i) else {
            return;
        };
        let Some((cj_a, cj_b)) = split_curve_def(&curve_j, u_j) else {
            return;
        };

        let crossing_gap = curve_i.point_at(u_i).distance(curve_j.point_at(u_j));
        let v_cross_id = EntityId::new(*next_id);
        *next_id += 1;
        let v_tol = inflated(
            edge_i
                .tolerance
                .linear
                .max(edge_j.tolerance.linear)
                .max(body.tolerance.linear),
            0.5 * crossing_gap,
        );
        body.vertices.push(Vertex {
            id: v_cross_id,
            point: cross_pt,
            tolerance: cadio_model::Tolerance {
                linear: v_tol,
                ..body.tolerance
            },
        });
        self.journal.created(v_cross_id);

        let ci_a_ref = CurveRef(body.curves.len());
        body.curves.push(ci_a);
        let ci_b_ref = CurveRef(body.curves.len());
        body.curves.push(ci_b);
        let cj_a_ref = CurveRef(body.curves.len());
        body.curves.push(cj_a);
        let cj_b_ref = CurveRef(body.curves.len());
        body.curves.push(cj_b);

        let ei_a = EntityId::new(*next_id);
        *next_id += 1;
        let ei_b = EntityId::new(*next_id);
        *next_id += 1;
        let ej_a = EntityId::new(*next_id);
        *next_id += 1;
        let ej_b = EntityId::new(*next_id);
        *next_id += 1;

        body.edges
            .retain(|e| e.id != edge_i_id && e.id != edge_j_id);
        body.edges.push(Edge {
            id: ei_a,
            curve: ci_a_ref,
            vertices: [edge_i.vertices[0], v_cross_id],
            tolerance: edge_i.tolerance,
        });
        body.edges.push(Edge {
            id: ei_b,
            curve: ci_b_ref,
            vertices: [v_cross_id, edge_i.vertices[1]],
            tolerance: edge_i.tolerance,
        });
        body.edges.push(Edge {
            id: ej_a,
            curve: cj_a_ref,
            vertices: [edge_j.vertices[0], v_cross_id],
            tolerance: edge_j.tolerance,
        });
        body.edges.push(Edge {
            id: ej_b,
            curve: cj_b_ref,
            vertices: [v_cross_id, edge_j.vertices[1]],
            tolerance: edge_j.tolerance,
        });

        self.journal.split(edge_i_id, vec![ei_a, ei_b]);
        self.journal.split(edge_j_id, vec![ej_a, ej_b]);

        for shell in &mut body.shells {
            for face in &mut shell.faces {
                for loop_ in &mut face.loops {
                    let mut expanded = Vec::with_capacity(loop_.coedges.len() + 2);
                    for coedge in &loop_.coedges {
                        if coedge.edge == edge_i_id {
                            let (first, second) = match coedge.sense {
                                Sense::Forward => (ei_a, ei_b),
                                Sense::Reversed => (ei_b, ei_a),
                            };
                            expanded.push(Coedge {
                                edge: first,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                            expanded.push(Coedge {
                                edge: second,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                        } else if coedge.edge == edge_j_id {
                            let (first, second) = match coedge.sense {
                                Sense::Forward => (ej_a, ej_b),
                                Sense::Reversed => (ej_b, ej_a),
                            };
                            expanded.push(Coedge {
                                edge: first,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                            expanded.push(Coedge {
                                edge: second,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                        } else {
                            expanded.push(coedge.clone());
                        }
                    }
                    loop_.coedges = expanded;
                    loop_.split = None;
                }
            }
        }
        self.modified = true;
    }

    /// Sew free rims whose sampled curves agree within `sew_tolerance`, in either direction.
    fn sew_edges(&mut self, body: &mut Body) {
        if body.kind == BodyKind::Wire {
            return;
        }
        let uses = edge_uses(body);
        let limit = self.options.sew_tolerance;
        let mut samples: BTreeMap<usize, Vec<Point3>> = BTreeMap::new();
        let mut boxes: Vec<(usize, Aabb3)> = Vec::new();
        for (position, edge) in body.edges.iter().enumerate() {
            let (forward, reversed) = uses.get(&edge.id.value()).copied().unwrap_or((0, 0));
            // Only a free rim is a sewing candidate: one use. An edge two faces already share has
            // nothing to weld, and one used twice the same way is orientation's question, not
            // sewing's.
            if forward + reversed != 1 {
                continue;
            }
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let points = sample_points(curve);
            if let Some(bounds) = Aabb3::from_points(points.iter().copied()) {
                boxes.push((position, bounds.expanded(limit)));
                samples.insert(position, points);
            }
        }
        if boxes.len() < 2 {
            return;
        }
        let tree = Bvh::build(&boxes);
        let mut candidates: Vec<(f64, usize, usize, bool)> = Vec::new();
        for (first, second) in tree.self_overlap_pairs() {
            let (Some(left), Some(right)) = (samples.get(&first), samples.get(&second)) else {
                continue;
            };
            if let Some((gap, reversed)) = agreement(left, right, limit) {
                candidates.push((gap, first, second, reversed));
            }
        }
        candidates.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut consumed: BTreeSet<usize> = BTreeSet::new();
        for (gap, first, second, reversed) in candidates {
            if consumed.contains(&first) || consumed.contains(&second) {
                continue;
            }
            let (first_forward, first_reversed) = uses
                .get(&body.edges[first].id.value())
                .copied()
                .unwrap_or((0, 0));
            let (second_forward, second_reversed) = uses
                .get(&body.edges[second].id.value())
                .copied()
                .unwrap_or((0, 0));
            // A weld reads the second rim the way the curves agreed, so that is the sense it brings
            // to the shared edge. With no orientation pass to follow, the weld must leave one use
            // each way on its own; with one, two uses on the same side are the defect it will turn.
            if !self.options.fix_orientation {
                let (second_forward, second_reversed) = if reversed {
                    (second_reversed, second_forward)
                } else {
                    (second_forward, second_reversed)
                };
                if first_forward + second_forward != 1 || first_reversed + second_reversed != 1 {
                    continue;
                }
            }
            self.merge_edges(body, first, second, reversed, gap);
            consumed.insert(first);
            consumed.insert(second);
        }
    }

    /// Point every use of the dropped edge at the kept one, turning the uses that ran the other way.
    fn merge_edges(&mut self, body: &mut Body, keep: usize, drop: usize, reversed: bool, gap: f64) {
        let keep_edge = body.edges[keep].clone();
        let drop_edge = body.edges[drop].clone();
        let (keep_vertices, drop_vertices) = if reversed {
            (
                keep_edge.vertices,
                [drop_edge.vertices[1], drop_edge.vertices[0]],
            )
        } else {
            (keep_edge.vertices, drop_edge.vertices)
        };
        self.unify(keep_vertices[0], drop_vertices[0]);
        self.unify(keep_vertices[1], drop_vertices[1]);
        // The survivor states the mismatch it now stands for; grade ONLY the touched edge and its
        // two endpoint vertices locally without inflating unrelated faces/edges across the body.
        let stated = keep_edge.tolerance.linear.max(drop_edge.tolerance.linear);
        let new_edge_tol = inflated(stated, gap);
        body.edges[keep].tolerance.linear = new_edge_tol;
        for vid in [
            self.resolve(keep_vertices[0]),
            self.resolve(keep_vertices[1]),
        ] {
            if let Some(vertex) = body.vertices.iter_mut().find(|v| v.id == vid) {
                vertex.tolerance.linear = vertex.tolerance.linear.max(new_edge_tol);
            }
        }
        let keep_curve = body.curve(keep_edge.curve).cloned();
        let surfaces = body.surfaces.clone();
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                let mut touched = false;
                for loop_ in &mut face.loops {
                    for coedge in &mut loop_.coedges {
                        if coedge.edge == keep_edge.id {
                            touched = true;
                        } else if coedge.edge == drop_edge.id {
                            coedge.edge = keep_edge.id;
                            if reversed {
                                coedge.sense = coedge.sense.flipped();
                            }
                            // The stored pcurve was stated for the dropped rim's own run; a reversed
                            // merge or a widened seam leaves it describing a curve this coedge no
                            // longer has, so it is unstated rather than left stale.
                            if reversed || gap > 0.0 {
                                coedge.pcurve = None;
                            }
                            touched = true;
                        }
                    }
                }
                if touched
                    && let (Some(surface), Some(curve)) =
                        (surfaces.get(face.surface.0), keep_curve.as_ref())
                {
                    let dev = max_curve_surface_distance(surface, curve);
                    if dev > face.tolerance.linear {
                        face.tolerance.linear = dev * 1.01;
                    }
                }
            }
        }
        self.journal
            .merged(vec![keep_edge.id, drop_edge.id], keep_edge.id);
        self.sewn_edges += 1;
        self.modified = true;
    }

    /// Turn faces so neighbours walk a shared edge opposite ways, then turn a closed solid the right
    /// way out.
    fn repair_orientation(&mut self, body: &mut Body) {
        let mut places: Vec<(usize, usize)> = Vec::new();
        for (shell, structure) in body.shells.iter().enumerate() {
            for (face, _) in structure.faces.iter().enumerate() {
                places.push((shell, face));
            }
        }
        let count = places.len();
        if count == 0 {
            return;
        }
        let mut edge_uses: BTreeMap<u64, Vec<(usize, Sense)>> = BTreeMap::new();
        let mut face_edges: Vec<Vec<(u64, Sense)>> = vec![Vec::new(); count];
        for (index, (shell, face)) in places.iter().enumerate() {
            for loop_ in &body.shells[*shell].faces[*face].loops {
                for coedge in &loop_.coedges {
                    edge_uses
                        .entry(coedge.edge.value())
                        .or_default()
                        .push((index, coedge.sense));
                    face_edges[index].push((coedge.edge.value(), coedge.sense));
                }
            }
        }
        let mut flipped = vec![false; count];
        let mut seen = vec![false; count];
        for start in 0..count {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut queue = std::collections::VecDeque::from([start]);
            while let Some(current) = queue.pop_front() {
                for (edge, sense) in &face_edges[current] {
                    let Some(uses) = edge_uses.get(edge) else {
                        continue;
                    };
                    if uses.len() != 2 {
                        continue;
                    }
                    let other = if uses[0].0 == current {
                        uses[1]
                    } else if uses[1].0 == current {
                        uses[0]
                    } else {
                        continue;
                    };
                    // A rim used twice by one face is that face's own seam, and turning the face turns
                    // both of its uses together; that pair constrains nothing here.
                    if other.0 == current {
                        continue;
                    }
                    let wanted = flipped[current] ^ (*sense == other.1);
                    if !seen[other.0] {
                        seen[other.0] = true;
                        flipped[other.0] = wanted;
                        queue.push_back(other.0);
                    }
                }
            }
        }
        for (index, (shell, face)) in places.iter().enumerate() {
            if flipped[index] {
                flip_face(&mut body.shells[*shell].faces[*face]);
            }
        }
        // A closed solid whose faces all agree can still be inside out. Closure is a fact the
        // topology states — every edge used once each way — because a weld this pass made may leave
        // the mesh ajar by less than the tolerance it just widened; the signed mesh volume then says
        // which way the material lies.
        let mut invert = false;
        if matches!(body.kind, BodyKind::Solid | BodyKind::Sheet)
            && topologically_closed(body)
            && let Ok(triangles) = tessellate(body, body.tolerance)
        {
            let floor = body.extent().powi(3) * 1e-12;
            if mesh_volume(&triangles) < -floor {
                for shell in &mut body.shells {
                    for face in &mut shell.faces {
                        flip_face(face);
                    }
                }
                invert = true;
            }
        }
        // The report states the faces whose orientation changed, not the flips performed: a face the
        // neighbour pass turned and the volume pass turned back is where it started.
        let turned = flipped.iter().filter(|flipped| **flipped != invert).count();
        if turned > 0 {
            self.flipped_faces += turned;
            self.modified = true;
        }
    }

    /// State every coedge's pcurve, where the one it holds is missing or disagrees with its edge.
    ///
    /// Returns the maximum local edge/vertex tolerance inflation needed when a 3D curve lies within
    /// `sew_tolerance` of the surface but outside the edge's prior tolerance.
    fn resync_pcurves(&mut self, body: &mut Body) -> f64 {
        let mut stated: BTreeMap<(usize, u64), Option<(PCurve, f64)>> = BTreeMap::new();
        let sew_tol = self.options.sew_tolerance;
        let body_reach = body.extent().max(1.0);
        for face in body.shells.iter().flat_map(|shell| &shell.faces) {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                let Some(curve) = body.curve(edge.curve) else {
                    continue;
                };
                let held = coedge.pcurve.as_ref().is_some_and(|pcurve| {
                    pcurve::agrees(surface, curve, pcurve, edge.tolerance.linear)
                });
                if !held {
                    stated
                        .entry((face.surface.0, coedge.edge.value()))
                        .or_insert_with(|| {
                            if let Some(exact) = pcurve::for_coedge(body, face.surface, coedge.edge)
                            {
                                return Some((exact, 0.0));
                            }
                            project_pcurve_on_surface(
                                surface,
                                curve,
                                face.domain,
                                edge.tolerance.linear,
                                sew_tol,
                                body_reach,
                            )
                        });
                }
            }
        }
        if stated.is_empty() {
            return 0.0;
        }
        let mut cleared = 0;
        let mut max_inflation = 0.0_f64;
        let mut edge_upgrades: BTreeMap<u64, f64> = BTreeMap::new();
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                let surface = face.surface.0;
                for coedge in face.loops.iter_mut().flat_map(|loop_| &mut loop_.coedges) {
                    let Some(found) = stated.get(&(surface, coedge.edge.value())) else {
                        continue;
                    };
                    match found {
                        Some((found, required_tol)) => {
                            if coedge.pcurve.as_ref() != Some(found) {
                                coedge.pcurve = Some(found.clone());
                                self.resynced_pcurves += 1;
                            }
                            if *required_tol > 0.0 {
                                edge_upgrades
                                    .entry(coedge.edge.value())
                                    .and_modify(|t| *t = t.max(*required_tol))
                                    .or_insert(*required_tol);
                            }
                        }
                        // A rim this build cannot describe is stated as unstated: a known-wrong pcurve
                        // is worse than none, because it claims a run that does not exist.
                        None => {
                            if coedge.pcurve.is_some() {
                                coedge.pcurve = None;
                                cleared += 1;
                            }
                        }
                    }
                }
            }
        }
        for (eid, req_tol) in edge_upgrades {
            if let Some(edge) = body.edges.iter_mut().find(|e| e.id.value() == eid)
                && req_tol > edge.tolerance.linear
            {
                max_inflation = max_inflation.max(req_tol - edge.tolerance.linear);
                edge.tolerance.linear = req_tol;
            }
        }
        if cleared > 0 {
            self.notes.push(format!(
                "{cleared} rims state no pcurve: this build cannot describe them"
            ));
        }
        max_inflation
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
                let (forward, reversed) = uses.get(&edge.id.value()).copied().unwrap_or((0, 0));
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
        let mut vertex_ids: BTreeMap<u64, EntityId> = BTreeMap::new();
        for vertex in &work.vertices {
            let id = builder.id();
            created.push(id);
            final_ids.insert(vertex.id.value(), id);
            vertex_ids.insert(vertex.id.value(), id);
            vertices.push(Vertex {
                id,
                point: vertex.point,
                tolerance: vertex.tolerance,
            });
        }

        let mut edges = Vec::with_capacity(work.edges.len());
        let mut edge_ids: BTreeMap<u64, EntityId> = BTreeMap::new();
        for edge in &work.edges {
            let id = builder.id();
            created.push(id);
            final_ids.insert(edge.id.value(), id);
            edge_ids.insert(edge.id.value(), id);
            edges.push(Edge {
                id,
                curve: edge.curve,
                vertices: [
                    vertex_ids[&edge.vertices[0].value()],
                    vertex_ids[&edge.vertices[1].value()],
                ],
                tolerance: edge.tolerance,
            });
        }

        let mut shells = Vec::with_capacity(work.shells.len());
        for shell in &work.shells {
            let mut faces = Vec::with_capacity(shell.faces.len());
            for face in &shell.faces {
                let id = builder.id();
                created.push(id);
                final_ids.insert(face.id.value(), id);
                faces.push(Face {
                    id,
                    surface: face.surface,
                    sense: face.sense,
                    loops: face
                        .loops
                        .iter()
                        .map(|loop_| Loop {
                            coedges: loop_
                                .coedges
                                .iter()
                                .map(|coedge| Coedge {
                                    edge: edge_ids[&coedge.edge.value()],
                                    sense: coedge.sense,
                                    pcurve: coedge.pcurve.clone(),
                                })
                                .collect(),
                            split: loop_.split,
                            internal: loop_.internal,
                        })
                        .collect(),
                    domain: face.domain,
                    tolerance: face.tolerance,
                });
            }
            shells.push(Shell { faces });
        }

        // The journal's merge records were stated in the input's identities; they are the same story
        // only once they name the identities the returned body actually holds.
        let written = remap_journal(&self.journal, &self.rep, &final_ids);
        self.journal = written;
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
fn drop_coedges(loop_: &mut Loop, deleted: &BTreeSet<u64>) {
    let old_split = loop_.split;
    let mut split = None;
    let mut kept = Vec::with_capacity(loop_.coedges.len());
    for (index, coedge) in loop_.coedges.iter().enumerate() {
        if deleted.contains(&coedge.edge.value()) {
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
            .all(|edge| uses.get(&edge.id.value()).copied() == Some((1, 1)))
}

/// Restate a journal's changes in the identities a rebuilt body actually holds.
///
/// A merge's survivor may itself have been unified into an earlier vertex, so the identity is
/// followed to the root before the rebuilt id is looked up; a `from` that is gone stays named as
/// the input identity it was.
fn remap_journal(
    journal: &TopologyJournal,
    rep: &BTreeMap<u64, u64>,
    final_ids: &BTreeMap<u64, EntityId>,
) -> TopologyJournal {
    let final_id = |id: EntityId| {
        final_ids
            .get(&id.value())
            .copied()
            .or_else(|| final_ids.get(&resolve(rep, id).value()).copied())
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
fn resolve(rep: &BTreeMap<u64, u64>, id: EntityId) -> EntityId {
    let mut current = id.value();
    for _ in 0..=rep.len() {
        match rep.get(&current) {
            Some(next) if *next != current => current = *next,
            _ => break,
        }
    }
    EntityId::new(current)
}

/// The endpoint with more edges through it, so a corner does not move onto a split point.
fn higher_degree(body: &Body, one: EntityId, two: EntityId) -> (EntityId, EntityId) {
    let degree = |id: EntityId| {
        body.edges
            .iter()
            .filter(|edge| edge.vertices.contains(&id))
            .count()
    };
    let (first, second) = (degree(one), degree(two));
    if first > second || (first == second && one.value() < two.value()) {
        (one, two)
    } else {
        (two, one)
    }
}

/// How many uses each edge has, forward and reversed.
fn edge_uses(body: &Body) -> BTreeMap<u64, (usize, usize)> {
    let mut uses: BTreeMap<u64, (usize, usize)> = BTreeMap::new();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            let entry = uses.entry(coedge.edge.value()).or_default();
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

/// How far apart two sampled rims stand, and whether they agree when one is read backwards.
///
/// `None` when they stand further apart than `tolerance` either way: a rim that far away is a
/// different rim, and welding it would move material the options did not allow.
fn agreement(left: &[Point3], right: &[Point3], tolerance: f64) -> Option<(f64, bool)> {
    if left.len() != right.len() || left.len() < 2 {
        return None;
    }
    let steps = left.len() - 1;
    let mut forward: f64 = 0.0;
    let mut reversed: f64 = 0.0;
    for step in 0..=steps {
        forward = forward.max(left[step].distance(right[step]));
        reversed = reversed.max(left[step].distance(right[steps - step]));
    }
    let (gap, reversed) = if forward <= reversed {
        (forward, false)
    } else {
        (reversed, true)
    };
    if gap <= tolerance {
        Some((gap, reversed))
    } else {
        None
    }
}

/// A tolerance that states a measured mismatch with the same margin on either side of it.
fn inflated(stated: f64, measured: f64) -> f64 {
    stated + 2.0 * measured
}

/// Turn a face over: its material side, the order of every loop, and the sense of every coedge.
fn flip_face(face: &mut Face) {
    face.sense = face.sense.flipped();
    for loop_ in &mut face.loops {
        loop_.coedges.reverse();
        for coedge in &mut loop_.coedges {
            coedge.sense = coedge.sense.flipped();
        }
        let count = loop_.coedges.len();
        if let Some(split) = loop_.split
            && count > 0
        {
            loop_.split = Some((count - split) % count);
        }
    }
}

/// Apply the vertex merges, then drop entities no loop or edge still names.
fn normalize(body: &mut Body, rep: &BTreeMap<u64, u64>) {
    for edge in &mut body.edges {
        edge.vertices = [
            resolve(rep, edge.vertices[0]),
            resolve(rep, edge.vertices[1]),
        ];
    }
    let mut referenced: BTreeSet<u64> = BTreeSet::new();
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                for coedge in &loop_.coedges {
                    referenced.insert(coedge.edge.value());
                }
            }
            face.loops.retain(|loop_| !loop_.coedges.is_empty());
        }
        shell.faces.retain(|face| !face.loops.is_empty());
    }
    body.shells.retain(|shell| !shell.faces.is_empty());
    body.edges
        .retain(|edge| referenced.contains(&edge.id.value()));
    let mut used: BTreeSet<u64> = BTreeSet::new();
    for edge in &body.edges {
        for vertex in edge.vertices {
            used.insert(vertex.value());
        }
    }
    body.vertices
        .retain(|vertex| used.contains(&vertex.id.value()));
}

/// Restate the containment order `tol(vertex) ≥ tol(edge) ≥ tol(face)` and `tol(body) ≥ tol(face)`,
/// raising what is too tight and never lowering what an entity already asked for.
fn enforce_tolerance_order(body: &mut Body) {
    let mut stated_by_faces: BTreeMap<u64, f64> = BTreeMap::new();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                stated_by_faces
                    .entry(coedge.edge.value())
                    .and_modify(|stated| *stated = stated.max(face.tolerance.linear))
                    .or_insert(face.tolerance.linear);
            }
        }
    }
    for edge in &mut body.edges {
        if let Some(stated) = stated_by_faces.get(&edge.id.value()) {
            edge.tolerance.linear = edge.tolerance.linear.max(*stated);
        }
    }
    let mut stated_by_edges: BTreeMap<u64, f64> = BTreeMap::new();
    for edge in &body.edges {
        for vertex in edge.vertices {
            stated_by_edges
                .entry(vertex.value())
                .and_modify(|stated| *stated = stated.max(edge.tolerance.linear))
                .or_insert(edge.tolerance.linear);
        }
    }
    for vertex in &mut body.vertices {
        if let Some(stated) = stated_by_edges.get(&vertex.id.value()) {
            vertex.tolerance.linear = vertex.tolerance.linear.max(*stated);
        }
    }
    let mut widest = body.tolerance.linear;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        widest = widest.max(face.tolerance.linear);
    }
    for edge in &body.edges {
        widest = widest.max(edge.tolerance.linear);
    }
    for vertex in &body.vertices {
        widest = widest.max(vertex.tolerance.linear);
    }
    body.tolerance.linear = widest;
}

/// The widest tolerance this repair had to state, measured against the input's own numbers.
fn tolerance_inflation(original: &Body, healed: &Body) -> f64 {
    let mut widest = healed.tolerance.linear - original.tolerance.linear;
    for vertex in &healed.vertices {
        widest = widest.max(vertex.tolerance.linear - original.tolerance_of(vertex.id).linear);
    }
    for edge in &healed.edges {
        widest = widest.max(edge.tolerance.linear - original.tolerance_of(edge.id).linear);
    }
    for face in healed.shells.iter().flat_map(|shell| &shell.faces) {
        widest = widest.max(face.tolerance.linear - original.tolerance_of(face.id).linear);
    }
    widest.max(0.0)
}

/// Measure `(length, max_width, area)` of a sampled closed boundary polygon.
fn sliver_metrics(points: &[Point3]) -> Option<(f64, f64, f64)> {
    if points.len() < 3 {
        return None;
    }
    let mut max_dist_sq = 0.0_f64;
    let mut p_min = points[0];
    let mut p_max = points[0];
    for (i, &a) in points.iter().enumerate() {
        for &b in &points[(i + 1)..] {
            let diff = b - a;
            let d2 = diff.dot(diff);
            if d2 > max_dist_sq {
                max_dist_sq = d2;
                p_min = a;
                p_max = b;
            }
        }
    }
    let length = max_dist_sq.sqrt();
    if length <= 0.0 {
        return Some((0.0, 0.0, 0.0));
    }
    let dir = (p_max - p_min) * (1.0 / length);
    let perp: Vec<Vector3> = points
        .iter()
        .map(|&p| {
            let rel = p - p_min;
            rel - dir * rel.dot(dir)
        })
        .collect();
    let mut max_width_sq = 0.0_f64;
    for (i, &a) in perp.iter().enumerate() {
        for &b in &perp[(i + 1)..] {
            let diff = b - a;
            max_width_sq = max_width_sq.max(diff.dot(diff));
        }
    }
    let max_width = max_width_sq.sqrt();

    let origin = points[0];
    let mut cross_sum = Vector3::ZERO;
    for i in 1..(points.len() - 1) {
        let a = points[i] - origin;
        let b = points[i + 1] - origin;
        cross_sum = cross_sum + a.cross(b);
    }
    let area = 0.5 * cross_sum.length();
    Some((length, max_width, area))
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

/// Reconstruct a 2D pcurve by projecting sampled 3D curve points onto `surface` via
/// `SurfaceEval::closest_point`, unwrapping periodic coordinates smoothly.
fn project_pcurve_on_surface(
    surface: &SurfaceDef,
    curve: &CurveDef,
    domain: Option<cadio_model::Domain>,
    edge_tol: f64,
    sew_tol: f64,
    body_reach: f64,
) -> Option<(PCurve, f64)> {
    const N: usize = 17;
    let reach = body_reach.max(edge_tol * 10.0).max(1.0);
    let (period_u, period_v) = surface.period();
    let mut control: Vec<Point2> = Vec::with_capacity(N);
    let mut max_proj_dist = 0.0_f64;

    for step in 0..N {
        let t = step as f64 / (N - 1) as f64;
        let pt = curve.point_at(t);
        let proj = domain
            .and_then(|dom| SurfaceEval::closest_point(surface, pt, Some(dom), reach))
            .or_else(|| SurfaceEval::closest_point(surface, pt, None, reach))?;
        max_proj_dist = max_proj_dist.max(proj.distance);
        let (mut u, mut v) = (proj.u, proj.v);
        if let Some(prev) = control.last() {
            u = unwrap_near(prev.x, u, period_u);
            v = unwrap_near(prev.y, v, period_v);
        } else if let Some(dom) = domain {
            if let Some(pu) = period_u {
                let mid_u = 0.5 * (dom.u0 + dom.u1);
                u = unwrap_near(mid_u, u, Some(pu));
            }
            if let Some(pv) = period_v {
                let mid_v = 0.5 * (dom.v0 + dom.v1);
                v = unwrap_near(mid_v, v, Some(pv));
            }
        }
        control.push(Point2::new(u, v));
    }

    let mut knots = Vec::with_capacity(N + 2);
    knots.push(0.0);
    for step in 0..N {
        knots.push(step as f64 / (N - 1) as f64);
    }
    knots.push(1.0);

    let spline = NurbsCurve2::new(1, control, vec![1.0; N], knots).ok()?;
    let candidate = PCurve::Nurbs2(spline);
    if pcurve::agrees(surface, curve, &candidate, edge_tol) {
        return Some((candidate, 0.0));
    }
    let graded_tol = (max_proj_dist * 1.01).max(edge_tol);
    if graded_tol <= sew_tol && pcurve::agrees(surface, curve, &candidate, graded_tol) {
        return Some((candidate, graded_tol));
    }
    None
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
    for f in body.shells.iter().flat_map(|s| &s.faces) {
        max_id = max_id.max(f.id.value());
    }
    max_id
}

fn split_curve_def(curve: &CurveDef, u: f64) -> Option<(CurveDef, CurveDef)> {
    if !(0.0 < u && u < 1.0) {
        return None;
    }
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let l1 = *length * u;
            let l2 = *length * (1.0 - u);
            let mid = *origin + *direction * l1;
            Some((
                CurveDef::Line {
                    origin: *origin,
                    direction: *direction,
                    length: l1,
                },
                CurveDef::Line {
                    origin: mid,
                    direction: *direction,
                    length: l2,
                },
            ))
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            let s1 = *span * u;
            let s2 = *span * (1.0 - u);
            Some((
                CurveDef::Circle {
                    centre: *centre,
                    normal: *normal,
                    radius: *radius,
                    start: *start,
                    span: s1,
                },
                CurveDef::Circle {
                    centre: *centre,
                    normal: *normal,
                    radius: *radius,
                    start: *start + s1,
                    span: s2,
                },
            ))
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            let s1 = *span * u;
            let s2 = *span * (1.0 - u);
            Some((
                CurveDef::Ellipse {
                    centre: *centre,
                    normal: *normal,
                    x_axis: *x_axis,
                    major: *major,
                    minor: *minor,
                    start: *start,
                    span: s1,
                },
                CurveDef::Ellipse {
                    centre: *centre,
                    normal: *normal,
                    x_axis: *x_axis,
                    major: *major,
                    minor: *minor,
                    start: *start + s1,
                    span: s2,
                },
            ))
        }
        CurveDef::Nurbs(nurbs) => {
            let [k0, k1] = nurbs.domain();
            let k = k0 + (k1 - k0) * u;
            let (left, right) = split_curve(nurbs, k).ok()?;
            Some((CurveDef::Nurbs(left), CurveDef::Nurbs(right)))
        }
        CurveDef::CylinderSeam { .. } => None,
    }
}

fn sample_coedge_2d(body: &Body, surface: &SurfaceDef, coedge: &Coedge) -> Vec<(f64, Point2)> {
    let steps = 8usize;
    if let Some(pcurve) = &coedge.pcurve {
        return (0..=steps)
            .map(|k| {
                let s = k as f64 / steps as f64;
                let t = match coedge.sense {
                    Sense::Forward => s,
                    Sense::Reversed => 1.0 - s,
                };
                (s, pcurve.point_at(t))
            })
            .collect();
    }
    let Some(edge) = body.edge(coedge.edge) else {
        return Vec::new();
    };
    let Some(curve) = body.curve(edge.curve) else {
        return Vec::new();
    };
    let (period_u, period_v) = surface.period();
    let mut out: Vec<(f64, Point2)> = Vec::with_capacity(steps + 1);
    for k in 0..=steps {
        let s = k as f64 / steps as f64;
        let t = match coedge.sense {
            Sense::Forward => s,
            Sense::Reversed => 1.0 - s,
        };
        let pt = curve.point_at(t);
        let uv = pcurve::parameters(surface, pt)
            .or_else(|| SurfaceEval::closest_point(surface, pt, None, 1.0).map(|p| (p.u, p.v)));
        if let Some((mut u, mut v)) = uv {
            if let Some((_, prev)) = out.last() {
                u = unwrap_near(prev.x, u, period_u);
                v = unwrap_near(prev.y, v, period_v);
            }
            out.push((s, Point2::new(u, v)));
        }
    }
    out
}

fn find_coedge_crossing(
    body: &Body,
    ci: &Coedge,
    cj: &Coedge,
    pi: &[(f64, Point2)],
    pj: &[(f64, Point2)],
    tol3d: f64,
) -> Option<(f64, f64, Point3)> {
    if pi.len() < 2 || pj.len() < 2 {
        return None;
    }
    let curve_i = body.curve(body.edge(ci.edge)?.curve)?;
    let curve_j = body.curve(body.edge(cj.edge)?.curve)?;
    for a in 0..(pi.len() - 1) {
        let (sa0, pa0) = pi[a];
        let (sa1, pa1) = pi[a + 1];
        for b in 0..(pj.len() - 1) {
            let (tb0, pb0) = pj[b];
            let (tb1, pb1) = pj[b + 1];
            let Some((alpha, beta)) = segment_intersection_2d(pa0, pa1, pb0, pb1) else {
                continue;
            };
            let s_co = sa0 + (sa1 - sa0) * alpha;
            let t_co = tb0 + (tb1 - tb0) * beta;
            if s_co <= 1e-4 || s_co >= 1.0 - 1e-4 || t_co <= 1e-4 || t_co >= 1.0 - 1e-4 {
                continue;
            }
            let u_i = match ci.sense {
                Sense::Forward => s_co,
                Sense::Reversed => 1.0 - s_co,
            };
            let u_j = match cj.sense {
                Sense::Forward => t_co,
                Sense::Reversed => 1.0 - t_co,
            };
            let pt_i = curve_i.point_at(u_i);
            let pt_j = curve_j.point_at(u_j);
            if pt_i.distance(pt_j) <= tol3d {
                return Some((
                    s_co,
                    t_co,
                    Point3::new(
                        0.5 * (pt_i.x + pt_j.x),
                        0.5 * (pt_i.y + pt_j.y),
                        0.5 * (pt_i.z + pt_j.z),
                    ),
                ));
            }
        }
    }
    None
}

fn segment_intersection_2d(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> Option<(f64, f64)> {
    let dax = a1.x - a0.x;
    let day = a1.y - a0.y;
    let dbx = b1.x - b0.x;
    let dby = b1.y - b0.y;
    let denom = dax * dby - day * dbx;
    if denom.abs() <= 1e-12 {
        return None;
    }
    let dx = b0.x - a0.x;
    let dy = b0.y - a0.y;
    let alpha = (dx * dby - dy * dbx) / denom;
    let beta = (dx * day - dy * dax) / denom;
    if (-1e-9..=1.0 + 1e-9).contains(&alpha) && (-1e-9..=1.0 + 1e-9).contains(&beta) {
        Some((alpha.clamp(0.0, 1.0), beta.clamp(0.0, 1.0)))
    } else {
        None
    }
}

fn loop_has_seam_slit(loop_: &Loop) -> bool {
    let mut dirs: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
    for c in &loop_.coedges {
        let entry = dirs.entry(c.edge.value()).or_default();
        match c.sense {
            Sense::Forward => entry.0 = true,
            Sense::Reversed => entry.1 = true,
        }
    }
    dirs.values().any(|&(f, r)| f && r)
}

fn split_loop_at_repeated_vertices(edges: &[Edge], loop_: &Loop) -> Vec<Loop> {
    let coedges = &loop_.coedges;
    let n = coedges.len();
    if n < 2 {
        return vec![loop_.clone()];
    }
    let start_vertex = |coedge: &Coedge| -> Option<u64> {
        let edge = edges.iter().find(|e| e.id == coedge.edge)?;
        Some(match coedge.sense {
            Sense::Forward => edge.vertices[0].value(),
            Sense::Reversed => edge.vertices[1].value(),
        })
    };
    let mut seen: BTreeMap<u64, usize> = BTreeMap::new();
    for (idx, coedge) in coedges.iter().enumerate() {
        let Some(v) = start_vertex(coedge) else {
            return vec![loop_.clone()];
        };
        if let Some(&prev_idx) = seen.get(&v) {
            let inner = Loop {
                coedges: coedges[prev_idx..idx].to_vec(),
                split: None,
                internal: loop_.internal,
            };
            let mut outer_coedges = coedges[idx..].to_vec();
            outer_coedges.extend_from_slice(&coedges[..prev_idx]);
            let outer = Loop {
                coedges: outer_coedges,
                split: None,
                internal: loop_.internal,
            };
            let mut result = split_loop_at_repeated_vertices(edges, &inner);
            result.extend(split_loop_at_repeated_vertices(edges, &outer));
            return result;
        }
        seen.insert(v, idx);
    }
    vec![loop_.clone()]
}

fn loop_2d_polygon(
    edges: &[Edge],
    curves: &[CurveDef],
    vertices: &[Vertex],
    surface: Option<&SurfaceDef>,
    loop_: &Loop,
) -> Vec<Point2> {
    let mut pts = Vec::new();
    for coedge in &loop_.coedges {
        if let Some(pcurve) = &coedge.pcurve {
            let t = match coedge.sense {
                Sense::Forward => 0.0,
                Sense::Reversed => 1.0,
            };
            pts.push(pcurve.point_at(t));
            let t_mid = 0.5;
            pts.push(pcurve.point_at(t_mid));
            continue;
        }
        let Some(edge) = edges.iter().find(|e| e.id == coedge.edge) else {
            continue;
        };
        let p3 = if let Some(curve) = curves.get(edge.curve.0) {
            let t = match coedge.sense {
                Sense::Forward => 0.0,
                Sense::Reversed => 1.0,
            };
            curve.point_at(t)
        } else if let Some(v) = vertices.iter().find(|v| {
            v.id == match coedge.sense {
                Sense::Forward => edge.vertices[0],
                Sense::Reversed => edge.vertices[1],
            }
        }) {
            v.point
        } else {
            continue;
        };
        if let Some(surf) = surface
            && let Some((u, v)) = pcurve::parameters(surf, p3)
                .or_else(|| SurfaceEval::closest_point(surf, p3, None, 1.0).map(|p| (p.u, p.v)))
        {
            pts.push(Point2::new(u, v));
        } else {
            pts.push(Point2::new(p3.x, p3.y));
        }
    }
    pts
}

fn polygon_signed_area(pts: &[Point2]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut area2 = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    0.5 * area2
}

fn polygon_interior_sample(poly: &[Point2]) -> Option<Point2> {
    if poly.is_empty() {
        return None;
    }
    let inv = 1.0 / poly.len() as f64;
    let centroid = Point2::new(
        poly.iter().map(|p| p.x).sum::<f64>() * inv,
        poly.iter().map(|p| p.y).sum::<f64>() * inv,
    );
    if poly.len() < 3 || point_in_polygon(centroid, poly) {
        return Some(centroid);
    }
    let sign = polygon_signed_area(poly).signum();
    let a = poly[0];
    let b = poly[1];
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len > 1e-12 {
        let nx = -dy / len * sign;
        let ny = dx / len * sign;
        let cand = Point2::new(
            0.5 * (a.x + b.x) + nx * 1e-4 * len,
            0.5 * (a.y + b.y) + ny * 1e-4 * len,
        );
        if point_in_polygon(cand, poly) {
            return Some(cand);
        }
    }
    Some(centroid)
}

fn point_in_polygon(pt: Point2, poly: &[Point2]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if ((a.y > pt.y) != (b.y > pt.y)) && (pt.x < (b.x - a.x) * (pt.y - a.y) / (b.y - a.y) + a.x)
        {
            inside = !inside;
        }
    }
    inside
}

type AxisBounds = Option<(f64, f64)>;

fn non_periodic_bounds(
    surface: &SurfaceDef,
    face_domain: Option<cadio_model::Domain>,
) -> (AxisBounds, AxisBounds) {
    let (period_u, period_v) = surface.period();
    let mut u_bounds: Option<(f64, f64)> = None;
    let mut v_bounds: Option<(f64, f64)> = None;
    match surface {
        SurfaceDef::Nurbs(nurbs) => {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            if period_u.is_none() {
                u_bounds = Some((u0.min(u1), u0.max(u1)));
            }
            if period_v.is_none() {
                v_bounds = Some((v0.min(v1), v0.max(v1)));
            }
        }
        SurfaceDef::Sphere { .. } => {
            v_bounds = Some((-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2));
        }
        _ => {}
    }
    if let Some(dom) = face_domain {
        if period_u.is_none() {
            let (du0, du1) = (dom.u0.min(dom.u1), dom.u0.max(dom.u1));
            u_bounds = Some(match u_bounds {
                Some((su0, su1)) => (su0.max(du0), su1.min(du1)),
                None => (du0, du1),
            });
        }
        if period_v.is_none() {
            let (dv0, dv1) = (dom.v0.min(dom.v1), dom.v0.max(dom.v1));
            v_bounds = Some(match v_bounds {
                Some((sv0, sv1)) => (sv0.max(dv0), sv1.min(dv1)),
                None => (dv0, dv1),
            });
        }
    }
    (u_bounds, v_bounds)
}

fn effective_clamp_domain(
    face_domain: Option<cadio_model::Domain>,
    u_bounds: Option<(f64, f64)>,
    v_bounds: Option<(f64, f64)>,
) -> Option<cadio_model::Domain> {
    if let Some(mut dom) = face_domain {
        if let Some((u0, u1)) = u_bounds {
            dom.u0 = dom.u0.clamp(u0, u1);
            dom.u1 = dom.u1.clamp(u0, u1);
        }
        if let Some((v0, v1)) = v_bounds {
            dom.v0 = dom.v0.clamp(v0, v1);
            dom.v1 = dom.v1.clamp(v0, v1);
        }
        return Some(dom);
    }
    if let (Some((u0, u1)), Some((v0, v1))) = (u_bounds, v_bounds) {
        return Some(cadio_model::Domain::new(u0, u1, v0, v1));
    }
    None
}

fn pcurve_escapes_bounds(
    pcurve: &PCurve,
    u_bounds: Option<(f64, f64)>,
    v_bounds: Option<(f64, f64)>,
) -> bool {
    const N: usize = 8;
    let eps_u = u_bounds
        .map(|(u0, u1)| ((u1 - u0).abs() * 1e-4).max(1e-6))
        .unwrap_or(0.0);
    let eps_v = v_bounds
        .map(|(v0, v1)| ((v1 - v0).abs() * 1e-4).max(1e-6))
        .unwrap_or(0.0);
    let mut prev: Option<Point2> = None;
    for k in 0..=N {
        let pt = pcurve.point_at(k as f64 / N as f64);
        if !pt.x.is_finite() || !pt.y.is_finite() {
            return true;
        }
        if let Some((u0, u1)) = u_bounds
            && (pt.x < u0 - eps_u || pt.x > u1 + eps_u)
        {
            return true;
        }
        if let Some((v0, v1)) = v_bounds
            && (pt.y < v0 - eps_v || pt.y > v1 + eps_v)
        {
            return true;
        }
        if let Some(p) = prev {
            if let Some((u0, u1)) = u_bounds
                && (pt.x - p.x).abs() > (u1 - u0).abs().max(1.0) * 0.65
            {
                return true;
            }
            if let Some((v0, v1)) = v_bounds
                && (pt.y - p.y).abs() > (v1 - v0).abs().max(1.0) * 0.65
            {
                return true;
            }
        }
        prev = Some(pt);
    }
    false
}

fn clamp_pcurve_to_bounds(
    pcurve: &PCurve,
    u_bounds: Option<(f64, f64)>,
    v_bounds: Option<(f64, f64)>,
) -> Option<PCurve> {
    let clamp_pt = |pt: Point2| {
        let x = match u_bounds {
            Some((u0, u1)) if u0 <= u1 => pt.x.clamp(u0, u1),
            _ => pt.x,
        };
        let y = match v_bounds {
            Some((v0, v1)) if v0 <= v1 => pt.y.clamp(v0, v1),
            _ => pt.y,
        };
        Point2::new(x, y)
    };
    match pcurve {
        PCurve::Line2 { from, to } => Some(PCurve::Line2 {
            from: clamp_pt(*from),
            to: clamp_pt(*to),
        }),
        PCurve::Nurbs2(spline) => {
            let control: Vec<Point2> = spline.control.iter().map(|&p| clamp_pt(p)).collect();
            NurbsCurve2::new(
                spline.degree,
                control,
                spline.weights.clone(),
                spline.knots.clone(),
            )
            .ok()
            .map(PCurve::Nurbs2)
        }
        PCurve::Circle2 { .. } | PCurve::Ellipse2 { .. } => {
            const N: usize = 17;
            let control: Vec<Point2> = (0..N)
                .map(|k| clamp_pt(pcurve.point_at(k as f64 / (N - 1) as f64)))
                .collect();
            let mut knots = Vec::with_capacity(N + 2);
            knots.push(0.0);
            for k in 0..N {
                knots.push(k as f64 / (N - 1) as f64);
            }
            knots.push(1.0);
            NurbsCurve2::new(1, control, vec![1.0; N], knots)
                .ok()
                .map(PCurve::Nurbs2)
        }
    }
}

fn closest_param_on_curve(curve: &CurveDef, point: Point3) -> Option<(f64, f64)> {
    const N: usize = 32;
    let mut best_t = 0.0_f64;
    let mut best_d = f64::INFINITY;
    for k in 0..=N {
        let t = k as f64 / N as f64;
        let d = curve.point_at(t).distance(point);
        if d < best_d {
            best_d = d;
            best_t = t;
        }
    }
    let mut lo = (best_t - 1.0 / N as f64).max(0.0);
    let mut hi = (best_t + 1.0 / N as f64).min(1.0);
    for _ in 0..16 {
        let m1 = lo + (hi - lo) / 3.0;
        let m2 = hi - (hi - lo) / 3.0;
        let d1 = curve.point_at(m1).distance(point);
        let d2 = curve.point_at(m2).distance(point);
        if d1 < d2 {
            hi = m2;
            if d1 < best_d {
                best_d = d1;
                best_t = m1;
            }
        } else {
            lo = m1;
            if d2 < best_d {
                best_d = d2;
                best_t = m2;
            }
        }
    }
    best_d.is_finite().then_some((best_t, best_d))
}

fn edges_consecutive_in_all_loops(body: &Body, e1: EntityId, e2: EntityId) -> bool {
    let mut saw_pair = false;
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                let n = loop_.coedges.len();
                let has1 = loop_.coedges.iter().any(|c| c.edge == e1);
                let has2 = loop_.coedges.iter().any(|c| c.edge == e2);
                if !has1 && !has2 {
                    continue;
                }
                if has1 != has2 || n < 3 {
                    return false;
                }
                let mut consecutive = false;
                for i in 0..n {
                    let a = loop_.coedges[i].edge;
                    let b = loop_.coedges[(i + 1) % n].edge;
                    if (a == e1 && b == e2) || (a == e2 && b == e1) {
                        consecutive = true;
                        break;
                    }
                }
                if !consecutive {
                    return false;
                }
                saw_pair = true;
            }
        }
    }
    saw_pair
}

fn merge_tangent_curves(
    c1: &CurveDef,
    e1_rev: bool,
    c2: &CurveDef,
    e2_rev: bool,
    tol: f64,
) -> Option<CurveDef> {
    match (c1, c2) {
        (
            CurveDef::Line {
                origin: o1,
                direction: d1,
                length: l1,
            },
            CurveDef::Line {
                direction: d2,
                length: l2,
                ..
            },
        ) => {
            let dir1 = if e1_rev {
                (*d1).normalized()? * -1.0
            } else {
                (*d1).normalized()?
            };
            let dir2 = if e2_rev {
                (*d2).normalized()? * -1.0
            } else {
                (*d2).normalized()?
            };
            if dir1.dot(dir2) < 1.0 - 1e-6 {
                return None;
            }
            let start = if e1_rev { *o1 + *d1 * *l1 } else { *o1 };
            Some(CurveDef::Line {
                origin: start,
                direction: dir1,
                length: *l1 + *l2,
            })
        }
        (
            CurveDef::Circle {
                centre: c1_pt,
                normal: n1,
                radius: r1,
                start: s1,
                span: sp1,
            },
            CurveDef::Circle {
                centre: c2_pt,
                normal: n2,
                radius: r2,
                span: sp2,
                ..
            },
        ) => {
            if c1_pt.distance(*c2_pt) > tol || (*r1 - *r2).abs() > tol {
                return None;
            }
            let u1 = (*n1).normalized()?;
            let u2 = (*n2).normalized()?;
            let eff_n1 = if e1_rev { u1 * -1.0 } else { u1 };
            let eff_n2 = if e2_rev { u2 * -1.0 } else { u2 };
            if eff_n1.dot(eff_n2) < 1.0 - 1e-6 {
                return None;
            }
            let total_span = if e1_rev { -*sp1 } else { *sp1 }
                + if e2_rev {
                    if u1.dot(u2) > 0.0 { -*sp2 } else { *sp2 }
                } else if u1.dot(u2) > 0.0 {
                    *sp2
                } else {
                    -*sp2
                };
            if total_span.abs() >= std::f64::consts::TAU - 1e-6 {
                return None;
            }
            let start = if e1_rev { *s1 + *sp1 } else { *s1 };
            Some(CurveDef::Circle {
                centre: *c1_pt,
                normal: u1,
                radius: *r1,
                start,
                span: if e1_rev { -total_span } else { total_span },
            })
        }
        _ => None,
    }
}

/// Reverse a `CurveDef`'s parameterization so `rev.point_at(t) == curve.point_at(1 - t)`.
fn reverse_curve_def(curve: &CurveDef) -> Option<CurveDef> {
    match curve {
        CurveDef::Line {
            direction, length, ..
        } => Some(CurveDef::Line {
            origin: curve.point_at(1.0),
            direction: *direction * -1.0,
            length: *length,
        }),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Some(CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span,
            span: -span,
        }),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Some(CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        }),
        CurveDef::Nurbs(nurbs) => {
            let u_min = nurbs.knots.first().copied().unwrap_or(0.0);
            let u_max = nurbs.knots.last().copied().unwrap_or(1.0);
            let mut control = nurbs.control.clone();
            control.reverse();
            let mut weights = nurbs.weights.clone();
            weights.reverse();
            let knots = nurbs
                .knots
                .iter()
                .rev()
                .map(|&k| u_min + u_max - k)
                .collect();
            cadio_model::NurbsCurve::new(nurbs.degree, control, weights, knots)
                .ok()
                .map(CurveDef::Nurbs)
        }
        CurveDef::CylinderSeam { .. } => None,
    }
}
