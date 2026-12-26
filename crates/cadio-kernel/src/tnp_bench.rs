//! Quantified Topological Naming Persistence (TNP) survival benchmark suite.
//!
//! Exercises [`TopologyJournal`], [`CellTracker`], [`CellSignature`], and semantic selectors
//! across 30 deterministic B-Rep mutation scenarios spanning five positive mutation families
//! (25 positive cases) and five negative-control ambiguity/deletion cases:
//!
//! 1. **Upstream face splits** (`FaceSplit`)
//! 2. **Coplanar face merges** (`CoplanarMerge`)
//! 3. **Hole insertions** (`HoleInsertion`)
//! 4. **Parameter resizes** (`ParameterResize`)
//! 5. **Boolean cuts & chained edits** (`BooleanCutChained`)
//! 6. **Negative-control symmetry & deletion refusals** (`NegativeControl`)
//!
//! Every resolved entity is cross-checked against an independent geometric ground-truth oracle
//! on the mutated `Body`. Binding to any unintended entity counts as a `SilentWrongJump`, and
//! the suite enforces hard gates (`silent_wrong_jumps == 0`, positive survival `>= 90%`,
//! `100%` on `ParameterResize` and `HoleInsertion`, `100%` explicit refusal on negative controls).

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::selector::{FaceSelector, SurfaceKindFilter};
use cadio_model::{
    Body, CurveDef, EntityId, Face, PCurve, Plane, Point2, Point3, Profile, Sense, SurfaceDef,
    Tolerance, TopologyJournal, Vector3,
};

use crate::blend::{chamfer_edges, fillet_edges};
use crate::boolean::{Hole, cut_journalled, cut_through_hole_journalled, union_rod_with_reach};
use crate::capability::{BooleanOperation, Limit};
use crate::cell_tracker::{CellKind, CellSignature, CellTracker, SurfaceKind, signatures_of};
use crate::direct::{delete_faces_journalled, offset_faces_journalled};
use crate::extrude::{extrude, extrude_on};
use crate::face_split::{SplitCurve, split_face};
use crate::fuse::{FuseOptions, general_fuse, general_fuse_with_options};
use crate::selector::select_faces;
use crate::solid_boolean::merge_faces_journalled;

/// Upstream B-Rep mutation family exercised by a TNP benchmark scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TnpMutationFamily {
    FaceSplit,
    CoplanarMerge,
    HoleInsertion,
    ParameterResize,
    BooleanCutChained,
    NegativeControl,
}

impl TnpMutationFamily {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FaceSplit => "face_split",
            Self::CoplanarMerge => "coplanar_merge",
            Self::HoleInsertion => "hole_insertion",
            Self::ParameterResize => "parameter_resize",
            Self::BooleanCutChained => "boolean_cut_chained",
            Self::NegativeControl => "negative_control",
        }
    }
}

/// Resolution classification for a single TNP benchmark scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TnpOutcome {
    SurvivedExact,
    SurvivedLineage,
    SurvivedSignature,
    RefusedAmbiguous,
    RefusedDeleted,
    SilentWrongJump,
    UnresolvedPositive,
}

/// Per-case TNP evaluation record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TnpCaseResult {
    pub name: String,
    pub family: TnpMutationFamily,
    pub is_negative_control: bool,
    pub origin_entity: EntityId,
    pub resolved_entities: Vec<EntityId>,
    pub outcome: TnpOutcome,
    pub diagnostic: String,
}

/// Per-family survival and refusal breakdown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TnpFamilyStats {
    pub total: usize,
    pub survived_exact: usize,
    pub survived_lineage: usize,
    pub survived_signature: usize,
    pub refused_ambiguous: usize,
    pub refused_deleted: usize,
    pub unresolved_positive: usize,
    pub silent_wrong_jumps: usize,
}

impl TnpFamilyStats {
    pub fn survived(&self) -> usize {
        self.survived_exact + self.survived_lineage + self.survived_signature
    }

    pub fn survival_rate(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.survived() as f64 / self.total as f64
        }
    }
}

/// Aggregated quantified TNP survival report across all benchmark scenarios.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TnpSurvivalReport {
    pub total_cases: usize,
    pub positive_cases: usize,
    pub negative_control_cases: usize,
    pub survived_exact: usize,
    pub survived_lineage: usize,
    pub survived_signature: usize,
    pub refused_ambiguous: usize,
    pub refused_deleted: usize,
    pub unresolved_positive: usize,
    pub silent_wrong_jumps: usize,
    pub by_family: BTreeMap<TnpMutationFamily, TnpFamilyStats>,
    pub cases: Vec<TnpCaseResult>,
}

impl TnpSurvivalReport {
    pub fn positive_survived(&self) -> usize {
        self.survived_exact + self.survived_lineage + self.survived_signature
    }

    pub fn positive_survival_rate(&self) -> f64 {
        if self.positive_cases == 0 {
            0.0
        } else {
            self.positive_survived() as f64 / self.positive_cases as f64
        }
    }

    pub fn family_survival_rate(&self, family: TnpMutationFamily) -> f64 {
        self.by_family
            .get(&family)
            .map_or(0.0, TnpFamilyStats::survival_rate)
    }

    /// Verify all Wave 3A hard gates.
    pub fn passes_gates(&self) -> bool {
        self.total_cases >= 25
            && self.positive_cases >= 25
            && self.negative_control_cases >= 4
            && self.silent_wrong_jumps == 0
            && self.positive_survival_rate() >= 0.90
            && self.family_survival_rate(TnpMutationFamily::ParameterResize) >= 1.0
            && self.family_survival_rate(TnpMutationFamily::HoleInsertion) >= 1.0
            && (self.refused_ambiguous + self.refused_deleted) == self.negative_control_cases
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Face,
    Edge,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SplitPolicy {
    SingleUnique,
    AllSplitChildren,
}

const POS_X: Vector3 = Vector3 {
    x: 1.0,
    y: 0.0,
    z: 0.0,
};
const NEG_X: Vector3 = Vector3 {
    x: -1.0,
    y: 0.0,
    z: 0.0,
};
const POS_Y: Vector3 = Vector3 {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};
const NEG_Y: Vector3 = Vector3 {
    x: 0.0,
    y: -1.0,
    z: 0.0,
};
const POS_Z: Vector3 = Vector3 {
    x: 0.0,
    y: 0.0,
    z: 1.0,
};
const NEG_Z: Vector3 = Vector3 {
    x: 0.0,
    y: 0.0,
    z: -1.0,
};

/// Run the full deterministic 30-case TNP survival benchmark suite.
pub fn run_tnp_survival_benchmark() -> TnpSurvivalReport {
    let cases = vec![
        // Family 1: Upstream face splits (5 positive cases)
        case_01_face_split_asymmetric_imprint(),
        case_02_face_split_offcenter_slot_channel(),
        case_03_face_split_rib_union_top_face(),
        case_04_face_split_all_descendants_imprint(),
        case_05_face_split_edge_via_adjacent_faces(),
        // Family 2: Coplanar face merges (5 positive cases)
        case_06_merge_flush_step_top_face(),
        case_07_merge_flush_side_extension_back_face(),
        case_08_merge_delete_boss_restores_top_face(),
        case_09_merge_two_equal_blocks_top_face(),
        case_10_merge_unsimplified_coplanar_then_simplify(),
        // Family 3: Hole insertions (5 positive cases — 100% gate)
        case_11_hole_through_center_top_face(),
        case_12_hole_through_offset_bottom_face(),
        case_13_hole_blind_pocket_top_face(),
        case_14_hole_through_outer_edge(),
        case_15_hole_chained_two_bolt_holes_side_face(),
        // Family 4: Parameter resizes (5 positive cases — 100% gate)
        case_16_resize_plate_thickness_rebuild(),
        case_17_resize_plate_width_direct_offset(),
        case_18_resize_pocket_depth_cylindrical_wall(),
        case_19_resize_boss_radius_rod_wall(),
        case_20_resize_box_dims_top_right_edge(),
        // Family 5: Boolean cuts & chained edits (5 positive cases)
        case_21_cut_corner_notch_top_face(),
        case_22_cut_notch_then_hole_chained_bottom(),
        case_23_cut_secondary_pocket_preserves_bore_wall(),
        case_24_cut_after_fillet_preserves_opposite_side(),
        case_25_cut_notch_semantic_selector_parity(),
        // Family 6: Negative-control ambiguity & deletion refusals (5 cases)
        case_26_neg_symmetric_face_split_twins(),
        case_27_neg_symmetric_slot_cut_twins(),
        case_28_neg_full_width_cut_deletes_top_face(),
        case_29_neg_full_width_cut_deletes_right_face(),
        case_30_neg_deleted_boss_cylinder_face(),
    ];

    let mut report = TnpSurvivalReport::default();
    for case in cases {
        report.total_cases += 1;
        if case.is_negative_control {
            report.negative_control_cases += 1;
        } else {
            report.positive_cases += 1;
        }
        let fam = report.by_family.entry(case.family).or_default();
        fam.total += 1;
        match case.outcome {
            TnpOutcome::SurvivedExact => {
                report.survived_exact += 1;
                fam.survived_exact += 1;
            }
            TnpOutcome::SurvivedLineage => {
                report.survived_lineage += 1;
                fam.survived_lineage += 1;
            }
            TnpOutcome::SurvivedSignature => {
                report.survived_signature += 1;
                fam.survived_signature += 1;
            }
            TnpOutcome::RefusedAmbiguous => {
                report.refused_ambiguous += 1;
                fam.refused_ambiguous += 1;
            }
            TnpOutcome::RefusedDeleted => {
                report.refused_deleted += 1;
                fam.refused_deleted += 1;
            }
            TnpOutcome::SilentWrongJump => {
                report.silent_wrong_jumps += 1;
                fam.silent_wrong_jumps += 1;
            }
            TnpOutcome::UnresolvedPositive => {
                report.unresolved_positive += 1;
                fam.unresolved_positive += 1;
            }
        }
        report.cases.push(case);
    }
    report
}

fn tol() -> Tolerance {
    Tolerance::default()
}

fn make_box(w: f64, d: f64, z0: f64, z1: f64) -> Option<Body> {
    make_box_at(0.0, 0.0, z0, z1, w, d)
}

fn make_box_at(cx: f64, cy: f64, z0: f64, z1: f64, w: f64, d: f64) -> Option<Body> {
    let half = 0.5 * (z1 - z0);
    let plane = Plane {
        origin: Point3::new(cx, cy, 0.5 * (z0 + z1)),
        ..Plane::xy()
    };
    extrude_on(
        &Profile::rectangle(w, d),
        plane,
        Limit::offset(half),
        Limit::offset(half),
        tol(),
    )
    .ok()
}

fn make_cyl_at(cx: f64, cy: f64, z0: f64, z1: f64, r: f64) -> Option<Body> {
    let half = 0.5 * (z1 - z0);
    let plane = Plane {
        origin: Point3::new(cx, cy, 0.5 * (z0 + z1)),
        ..Plane::xy()
    };
    extrude_on(
        &Profile::circle(r),
        plane,
        Limit::offset(half),
        Limit::offset(half),
        tol(),
    )
    .ok()
}

fn outward_plane(body: &Body, face: &Face) -> Option<(Point3, Vector3)> {
    let SurfaceDef::Plane { origin, normal, .. } = body.surface(face.surface)? else {
        return None;
    };
    let n = match face.sense {
        Sense::Forward => *normal,
        Sense::Reversed => Vector3::new(-normal.x, -normal.y, -normal.z),
    };
    Some((*origin, n))
}

fn find_planar(body: &Body, normal: Vector3, coord: Option<f64>) -> EntityId {
    for face in body.shells.iter().flat_map(|s| s.faces.iter()) {
        if let Some((origin, n)) = outward_plane(body, face)
            && n.dot(normal) > 0.999
            && coord.is_none_or(|c| {
                ((origin.x * normal.x + origin.y * normal.y + origin.z * normal.z) - c).abs() < 1e-3
            })
        {
            return face.id;
        }
    }
    EntityId::new(0)
}

fn find_cyl(body: &Body, cx: f64, cy: f64) -> EntityId {
    for face in body.shells.iter().flat_map(|s| s.faces.iter()) {
        if let Some(SurfaceDef::Cylinder { origin, .. }) = body.surface(face.surface)
            && (origin.x - cx).abs() < 1e-2
            && (origin.y - cy).abs() < 1e-2
        {
            return face.id;
        }
    }
    EntityId::new(0)
}

fn is_planar(body: &Body, id: EntityId, normal: Vector3, coord: Option<f64>) -> bool {
    body.shells.iter().flat_map(|s| s.faces.iter()).any(|face| {
        face.id == id
            && outward_plane(body, face).is_some_and(|(origin, n)| {
                n.dot(normal) > 0.999
                    && coord.is_none_or(|c| {
                        ((origin.x * normal.x + origin.y * normal.y + origin.z * normal.z) - c)
                            .abs()
                            < 1e-2
                    })
            })
    })
}

fn is_cyl(body: &Body, id: EntityId, cx: f64, cy: f64) -> bool {
    body.shells.iter().flat_map(|s| s.faces.iter()).any(|face| {
        face.id == id
            && matches!(
                body.surface(face.surface),
                Some(SurfaceDef::Cylinder { origin, .. })
                    if (origin.x - cx).abs() < 1e-2 && (origin.y - cy).abs() < 1e-2
            )
    })
}

fn shared_edge(body: &Body, a: EntityId, b: EntityId) -> EntityId {
    let mut tracker = CellTracker::new();
    tracker.push_journal_with_bodies(&TopologyJournal::default(), body, body);
    tracker
        .common_edges_of_equivalent_adjacent_faces(a, b, body)
        .into_iter()
        .next()
        .unwrap_or(EntityId::new(0))
}

fn edge_bounds(body: &Body, edge_id: EntityId, n1: Vector3, n2: Vector3) -> bool {
    let adj = body.faces_of_edge(edge_id);
    adj.iter().any(|&f| is_planar(body, f, n1, None))
        && adj.iter().any(|&f| is_planar(body, f, n2, None))
}

fn live_cells(body: &Body, kind: TargetKind) -> Vec<EntityId> {
    match kind {
        TargetKind::Face => body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .map(|f| f.id)
            .collect(),
        TargetKind::Edge => body.edges.iter().map(|e| e.id).collect(),
    }
}

fn sig_compatible(origin: &CellSignature, cand: &CellSignature) -> bool {
    origin.kind == cand.kind
        && match origin.kind {
            CellKind::Face(SurfaceKind::Plane) => origin.normal == cand.normal,
            _ => true,
        }
}

fn tracker_step(journal: &TopologyJournal, before: &Body, after: &Body) -> CellTracker {
    let mut tracker = CellTracker::new();
    tracker.push_journal_with_bodies(journal, before, after);
    tracker
}

fn failed_setup(name: &str, family: TnpMutationFamily) -> TnpCaseResult {
    TnpCaseResult {
        name: name.to_owned(),
        family,
        is_negative_control: family == TnpMutationFamily::NegativeControl,
        origin_entity: EntityId::new(0),
        resolved_entities: Vec::new(),
        outcome: TnpOutcome::UnresolvedPositive,
        diagnostic: format!("benchmark setup failed for `{name}`"),
    }
}

/// Project a world segment `(p0, p1)` lying on `face_id`'s carrier plane into its exact `(u, v)`
/// parameter chart and call [`split_face`].
fn split_planar_face_world_line(
    body: &Body,
    face_id: EntityId,
    p0: Point3,
    p1: Point3,
) -> Option<(Body, TopologyJournal)> {
    let face = body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|f| f.id == face_id)?;
    let SurfaceDef::Plane { origin, normal } = body.surface(face.surface)? else {
        return None;
    };
    let (right, up) = CurveDef::basis(*normal);
    let to_uv = |p: Point3| {
        let d = p - *origin;
        Point2::new(d.dot(right), d.dot(up))
    };
    let delta = p1 - p0;
    let length = delta.length();
    let dir = delta.normalized()?;
    let curve_3d = CurveDef::Line {
        origin: p0,
        direction: dir,
        length,
    };
    let pcurve = PCurve::Line2 {
        from: to_uv(p0),
        to: to_uv(p1),
    };
    let res = split_face(
        body,
        face_id,
        &[SplitCurve::new(curve_3d, pcurve, false)],
        tol(),
    )
    .ok()?;
    Some((res.sheet, res.journal))
}

#[allow(clippy::too_many_arguments)]
fn eval_case(
    name: &str,
    family: TnpMutationFamily,
    neg: bool,
    before: &Body,
    after: &Body,
    tracker: Option<&CellTracker>,
    origin: EntityId,
    kind: TargetKind,
    policy: SplitPolicy,
    oracle: impl Fn(&Body, EntityId) -> bool,
) -> TnpCaseResult {
    let out = |resolved: Vec<EntityId>, outcome: TnpOutcome, diag: String| TnpCaseResult {
        name: name.to_owned(),
        family,
        is_negative_control: neg,
        origin_entity: origin,
        resolved_entities: resolved,
        outcome,
        diagnostic: diag,
    };
    let origin_sigs = signatures_of(before, &[origin]);
    let Some(origin_sig) = origin_sigs.get(&origin) else {
        return out(
            Vec::new(),
            TnpOutcome::UnresolvedPositive,
            format!("missing origin {origin}"),
        );
    };
    let live = live_cells(after, kind);
    let live_set: BTreeSet<EntityId> = live.iter().copied().collect();

    if let Some(tracker) = tracker {
        let eq: Vec<EntityId> = tracker
            .equivalent_cells(origin)
            .into_iter()
            .filter(|id| live_set.contains(id))
            .collect();
        if eq.is_empty() {
            return out(
                Vec::new(),
                if neg {
                    TnpOutcome::RefusedDeleted
                } else {
                    TnpOutcome::UnresolvedPositive
                },
                format!("entity {origin} deleted by upstream topology journal"),
            );
        }
        if eq.len() == 1 {
            let r = eq[0];
            if neg || !oracle(after, r) {
                return out(
                    vec![r],
                    TnpOutcome::SilentWrongJump,
                    format!("wrong lineage {origin}->{r}"),
                );
            }
            let oc = if r == origin {
                TnpOutcome::SurvivedExact
            } else {
                TnpOutcome::SurvivedLineage
            };
            return out(vec![r], oc, format!("lineage {origin}->{r}"));
        }
        return match policy {
            SplitPolicy::AllSplitChildren => {
                let ok = !neg && eq.iter().all(|&id| oracle(after, id));
                out(
                    eq.clone(),
                    if ok {
                        TnpOutcome::SurvivedLineage
                    } else {
                        TnpOutcome::SilentWrongJump
                    },
                    format!("split {origin} into {} children", eq.len()),
                )
            }
            SplitPolicy::SingleUnique => match tracker.disambiguate_cell(&eq, after, origin_sig) {
                None => out(
                    Vec::new(),
                    if neg {
                        TnpOutcome::RefusedAmbiguous
                    } else {
                        TnpOutcome::UnresolvedPositive
                    },
                    format!(
                        "ambiguous split of {origin} ({} equidistant twins); refused",
                        eq.len()
                    ),
                ),
                Some(best) => {
                    let ok = !neg && oracle(after, best);
                    out(
                        vec![best],
                        if ok {
                            TnpOutcome::SurvivedLineage
                        } else {
                            TnpOutcome::SilentWrongJump
                        },
                        format!("disambiguated split {origin}->{best}"),
                    )
                }
            },
        };
    }

    let live_sigs = signatures_of(after, &live);
    let compat: Vec<EntityId> = live
        .into_iter()
        .filter(|id| {
            live_sigs
                .get(id)
                .is_some_and(|c| sig_compatible(origin_sig, c))
        })
        .collect();
    if compat.is_empty() {
        return out(
            Vec::new(),
            if neg {
                TnpOutcome::RefusedDeleted
            } else {
                TnpOutcome::UnresolvedPositive
            },
            format!("no compatible live cell for {origin}"),
        );
    }
    match CellTracker::new().disambiguate_cell(&compat, after, origin_sig) {
        None => out(
            Vec::new(),
            if neg {
                TnpOutcome::RefusedAmbiguous
            } else {
                TnpOutcome::UnresolvedPositive
            },
            format!("ambiguous signature tie for {origin}; refused"),
        ),
        Some(best) => {
            if neg || !oracle(after, best) {
                return out(
                    vec![best],
                    TnpOutcome::SilentWrongJump,
                    format!("wrong sig {origin}->{best}"),
                );
            }
            let oc = if best == origin {
                TnpOutcome::SurvivedExact
            } else {
                TnpOutcome::SurvivedSignature
            };
            out(vec![best], oc, format!("signature {origin}->{best}"))
        }
    }
}

fn run_case(
    name: &str,
    family: TnpMutationFamily,
    build: impl FnOnce() -> Option<TnpCaseResult>,
) -> TnpCaseResult {
    build().unwrap_or_else(|| failed_setup(name, family))
}

#[allow(clippy::too_many_arguments)]
fn eval_fuse_face(
    name: &str,
    family: TnpMutationFamily,
    neg: bool,
    a: Option<Body>,
    b: Option<Body>,
    op: BooleanOperation,
    normal: Vector3,
    coord: f64,
    oracle: impl Fn(&Body, EntityId) -> bool,
) -> TnpCaseResult {
    run_case(name, family, || {
        let (before, tool) = (a?, b?);
        let origin = find_planar(&before, normal, Some(coord));
        let fuse = general_fuse(&before, &tool, op, tol()).ok()?;
        let tracker = tracker_step(&fuse.journal, &before, &fuse.body);
        Some(eval_case(
            name,
            family,
            neg,
            &before,
            &fuse.body,
            Some(&tracker),
            origin,
            TargetKind::Face,
            SplitPolicy::SingleUnique,
            oracle,
        ))
    })
}

#[allow(clippy::too_many_arguments)]
fn eval_split_face(
    name: &str,
    family: TnpMutationFamily,
    neg: bool,
    split_x: f64,
    policy: SplitPolicy,
    oracle: impl Fn(&Body, EntityId) -> bool,
) -> TnpCaseResult {
    run_case(name, family, || {
        let before = make_box(40.0, 20.0, 0.0, 10.0)?;
        let top = find_planar(&before, POS_Z, Some(10.0));
        let (sheet, journal) = split_planar_face_world_line(
            &before,
            top,
            Point3::new(split_x, -10.0, 10.0),
            Point3::new(split_x, 10.0, 10.0),
        )?;
        let tracker = tracker_step(&journal, &before, &sheet);
        Some(eval_case(
            name,
            family,
            neg,
            &before,
            &sheet,
            Some(&tracker),
            top,
            TargetKind::Face,
            policy,
            oracle,
        ))
    })
}

fn eval_through_hole_face(name: &str, hole: Hole, normal: Vector3, coord: f64) -> TnpCaseResult {
    run_case(name, TnpMutationFamily::HoleInsertion, || {
        let before = make_box(40.0, 30.0, 0.0, 10.0)?;
        let face = find_planar(&before, normal, Some(coord));
        let res = cut_through_hole_journalled(&before, hole).ok()?;
        let tracker = tracker_step(&res.journal, &before, &res.body);
        Some(eval_case(
            name,
            TnpMutationFamily::HoleInsertion,
            false,
            &before,
            &res.body,
            Some(&tracker),
            face,
            TargetKind::Face,
            SplitPolicy::SingleUnique,
            |b, id| is_planar(b, id, normal, Some(coord)),
        ))
    })
}

fn eval_delete_boss_face(
    name: &str,
    family: TnpMutationFamily,
    neg: bool,
    track_wall: bool,
) -> TnpCaseResult {
    run_case(name, family, || {
        let plate = make_box(40.0, 30.0, 0.0, 10.0)?;
        let boss = make_cyl_at(0.0, 0.0, 10.0, 18.0, 5.0)?;
        let with_boss = general_fuse(&plate, &boss, BooleanOperation::Union, tol()).ok()?;
        let top = find_planar(&with_boss.body, POS_Z, Some(10.0));
        let wall = find_cyl(&with_boss.body, 0.0, 0.0);
        let cap = find_planar(&with_boss.body, POS_Z, Some(18.0));
        let (after, journal) = delete_faces_journalled(&with_boss.body, &[wall, cap]).ok()?;
        let tracker = tracker_step(&journal, &with_boss.body, &after);
        let origin = if track_wall { wall } else { top };
        Some(eval_case(
            name,
            family,
            neg,
            &with_boss.body,
            &after,
            Some(&tracker),
            origin,
            TargetKind::Face,
            SplitPolicy::SingleUnique,
            |b, id| !track_wall && is_planar(b, id, POS_Z, Some(10.0)),
        ))
    })
}

// --- Family 1: Upstream Face Splits (5 positive) ---

fn case_01_face_split_asymmetric_imprint() -> TnpCaseResult {
    eval_split_face(
        "face_split_asymmetric_imprint",
        TnpMutationFamily::FaceSplit,
        false,
        -8.0,
        SplitPolicy::SingleUnique,
        |b, id| {
            is_planar(b, id, POS_Z, Some(10.0))
                && signatures_of(b, &[id])
                    .get(&id)
                    .is_some_and(|s| s.at[0] > 0)
        },
    )
}

fn case_02_face_split_offcenter_slot_channel() -> TnpCaseResult {
    eval_fuse_face(
        "face_split_offcenter_slot_channel",
        TnpMutationFamily::FaceSplit,
        false,
        make_box(40.0, 20.0, 0.0, 10.0),
        make_box_at(-10.0, 0.0, 6.0, 12.0, 4.0, 26.0),
        BooleanOperation::Removal,
        POS_Z,
        10.0,
        |b, id| {
            is_planar(b, id, POS_Z, Some(10.0))
                && signatures_of(b, &[id])
                    .get(&id)
                    .is_some_and(|s| s.at[0] > 0)
        },
    )
}

fn case_03_face_split_rib_union_top_face() -> TnpCaseResult {
    eval_fuse_face(
        "face_split_rib_union_top_face",
        TnpMutationFamily::FaceSplit,
        false,
        make_box(40.0, 20.0, 0.0, 10.0),
        make_box_at(-8.0, 0.0, 10.0, 18.0, 4.0, 20.0),
        BooleanOperation::Union,
        POS_Z,
        10.0,
        |b, id| {
            is_planar(b, id, POS_Z, Some(10.0))
                && signatures_of(b, &[id])
                    .get(&id)
                    .is_some_and(|s| s.at[0] > 0)
        },
    )
}

fn case_04_face_split_all_descendants_imprint() -> TnpCaseResult {
    eval_split_face(
        "face_split_all_descendants_imprint",
        TnpMutationFamily::FaceSplit,
        false,
        6.0,
        SplitPolicy::AllSplitChildren,
        |b, id| is_planar(b, id, POS_Z, Some(10.0)),
    )
}

fn case_05_face_split_edge_via_adjacent_faces() -> TnpCaseResult {
    run_case(
        "face_split_edge_via_adjacent_faces",
        TnpMutationFamily::FaceSplit,
        || {
            let before = make_box(40.0, 20.0, 0.0, 10.0)?;
            let step = make_box_at(-17.0, 0.0, 5.0, 12.0, 10.0, 24.0)?;
            let top = find_planar(&before, POS_Z, Some(10.0));
            let front = find_planar(&before, NEG_Y, Some(10.0));
            let edge = shared_edge(&before, top, front);
            let fuse = general_fuse(&before, &step, BooleanOperation::Removal, tol()).ok()?;
            let tracker = tracker_step(&fuse.journal, &before, &fuse.body);
            let common = tracker.common_edges_of_equivalent_adjacent_faces(top, front, &fuse.body);
            let ok = common.len() == 1 && edge_bounds(&fuse.body, common[0], POS_Z, NEG_Y);
            Some(TnpCaseResult {
                name: "face_split_edge_via_adjacent_faces".to_owned(),
                family: TnpMutationFamily::FaceSplit,
                is_negative_control: false,
                origin_entity: edge,
                resolved_entities: common,
                outcome: if ok {
                    TnpOutcome::SurvivedLineage
                } else {
                    TnpOutcome::UnresolvedPositive
                },
                diagnostic: "adjacent-face lineage rebound shortened top-front edge".to_owned(),
            })
        },
    )
}

// --- Family 2: Coplanar Face Merges (5 positive) ---

fn case_06_merge_flush_step_top_face() -> TnpCaseResult {
    run_case(
        "merge_flush_step_top_face",
        TnpMutationFamily::CoplanarMerge,
        || {
            let base = make_box(40.0, 20.0, 0.0, 10.0)?;
            let cut = make_box_at(10.0, 0.0, 6.0, 12.0, 22.0, 24.0)?;
            let filler = make_box_at(9.5, 0.0, 6.0, 10.0, 21.0, 20.0)?;
            let stepped = general_fuse(&base, &cut, BooleanOperation::Removal, tol()).ok()?;
            let upper = find_planar(&stepped.body, POS_Z, Some(10.0));
            let united = general_fuse_with_options(
                &stepped.body,
                &filler,
                BooleanOperation::Union,
                FuseOptions {
                    simplify_faces: true,
                    ..Default::default()
                },
                tol(),
            )
            .ok()?;
            let tracker = tracker_step(&united.journal, &stepped.body, &united.body);
            Some(eval_case(
                "merge_flush_step_top_face",
                TnpMutationFamily::CoplanarMerge,
                false,
                &stepped.body,
                &united.body,
                Some(&tracker),
                upper,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_planar(b, id, POS_Z, Some(10.0)),
            ))
        },
    )
}

fn case_07_merge_flush_side_extension_back_face() -> TnpCaseResult {
    eval_fuse_face(
        "merge_flush_side_extension_back_face",
        TnpMutationFamily::CoplanarMerge,
        false,
        make_box(30.0, 20.0, 0.0, 10.0),
        make_box_at(20.0, 0.0, 0.0, 10.0, 12.0, 20.0),
        BooleanOperation::Union,
        POS_Y,
        10.0,
        |b, id| is_planar(b, id, POS_Y, Some(10.0)),
    )
}

fn case_08_merge_delete_boss_restores_top_face() -> TnpCaseResult {
    eval_delete_boss_face(
        "merge_delete_boss_restores_top_face",
        TnpMutationFamily::CoplanarMerge,
        false,
        false,
    )
}

fn case_09_merge_two_equal_blocks_top_face() -> TnpCaseResult {
    eval_fuse_face(
        "merge_two_equal_blocks_top_face",
        TnpMutationFamily::CoplanarMerge,
        false,
        make_box_at(-10.0, 0.0, 0.0, 10.0, 20.0, 20.0),
        make_box_at(10.0, 0.0, 0.0, 10.0, 20.0, 20.0),
        BooleanOperation::Union,
        POS_Z,
        10.0,
        |b, id| is_planar(b, id, POS_Z, Some(10.0)),
    )
}

fn case_10_merge_unsimplified_coplanar_then_simplify() -> TnpCaseResult {
    run_case(
        "merge_unsimplified_coplanar_then_simplify",
        TnpMutationFamily::CoplanarMerge,
        || {
            let left = make_box_at(-10.0, 0.0, 0.0, 10.0, 20.0, 20.0)?;
            let right = make_box_at(10.0, 0.0, 0.0, 10.0, 20.0, 20.0)?;
            let unmerged = general_fuse_with_options(
                &left,
                &right,
                BooleanOperation::Union,
                FuseOptions {
                    simplify_faces: false,
                    ..Default::default()
                },
                tol(),
            )
            .ok()?;
            let one_top = find_planar(&unmerged.body, POS_Z, Some(10.0));
            let (merged, journal) = merge_faces_journalled(&unmerged.body, tol());
            let tracker = tracker_step(&journal, &unmerged.body, &merged);
            Some(eval_case(
                "merge_unsimplified_coplanar_then_simplify",
                TnpMutationFamily::CoplanarMerge,
                false,
                &unmerged.body,
                &merged,
                Some(&tracker),
                one_top,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_planar(b, id, POS_Z, Some(10.0)),
            ))
        },
    )
}

// --- Family 3: Hole Insertions (5 positive — 100% gate) ---

fn case_11_hole_through_center_top_face() -> TnpCaseResult {
    eval_through_hole_face(
        "hole_through_center_top_face",
        Hole::at(0.0, 0.0, 4.0),
        POS_Z,
        10.0,
    )
}

fn case_12_hole_through_offset_bottom_face() -> TnpCaseResult {
    eval_through_hole_face(
        "hole_through_offset_bottom_face",
        Hole::at(8.0, 4.0, 3.0),
        NEG_Z,
        0.0,
    )
}

fn case_13_hole_blind_pocket_top_face() -> TnpCaseResult {
    run_case(
        "hole_blind_pocket_top_face",
        TnpMutationFamily::HoleInsertion,
        || {
            let before = make_box(40.0, 30.0, 0.0, 10.0)?;
            let tool = make_cyl_at(0.0, 0.0, 5.0, 14.0, 4.0)?;
            let top = find_planar(&before, POS_Z, Some(10.0));
            let (after, journal) = cut_journalled(&before, &tool).ok()?;
            let tracker = tracker_step(&journal, &before, &after);
            Some(eval_case(
                "hole_blind_pocket_top_face",
                TnpMutationFamily::HoleInsertion,
                false,
                &before,
                &after,
                Some(&tracker),
                top,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_planar(b, id, POS_Z, Some(10.0)),
            ))
        },
    )
}

fn case_14_hole_through_outer_edge() -> TnpCaseResult {
    run_case(
        "hole_through_outer_edge",
        TnpMutationFamily::HoleInsertion,
        || {
            let before = make_box(40.0, 30.0, 0.0, 10.0)?;
            let top = find_planar(&before, POS_Z, Some(10.0));
            let right = find_planar(&before, POS_X, Some(20.0));
            let edge = shared_edge(&before, top, right);
            let res = cut_through_hole_journalled(&before, Hole::at(0.0, 0.0, 4.0)).ok()?;
            let tracker = tracker_step(&res.journal, &before, &res.body);
            let common = tracker.common_edges_of_equivalent_adjacent_faces(top, right, &res.body);
            if common.len() == 1 && edge_bounds(&res.body, common[0], POS_Z, POS_X) {
                Some(TnpCaseResult {
                    name: "hole_through_outer_edge".to_owned(),
                    family: TnpMutationFamily::HoleInsertion,
                    is_negative_control: false,
                    origin_entity: edge,
                    resolved_entities: common,
                    outcome: TnpOutcome::SurvivedLineage,
                    diagnostic: "outer edge preserved via adjacent-face lineage across hole"
                        .to_owned(),
                })
            } else {
                Some(eval_case(
                    "hole_through_outer_edge",
                    TnpMutationFamily::HoleInsertion,
                    false,
                    &before,
                    &res.body,
                    None,
                    edge,
                    TargetKind::Edge,
                    SplitPolicy::SingleUnique,
                    |b, id| edge_bounds(b, id, POS_Z, POS_X),
                ))
            }
        },
    )
}

fn case_15_hole_chained_two_bolt_holes_side_face() -> TnpCaseResult {
    run_case(
        "hole_chained_two_bolt_holes_side_face",
        TnpMutationFamily::HoleInsertion,
        || {
            let before = make_box(50.0, 40.0, 0.0, 10.0)?;
            let drill2 = make_cyl_at(12.0, 0.0, -2.0, 12.0, 3.5)?;
            let right = find_planar(&before, POS_X, Some(25.0));
            let step1 = cut_through_hole_journalled(&before, Hole::at(-12.0, 0.0, 3.5)).ok()?;
            let step2 =
                general_fuse(&step1.body, &drill2, BooleanOperation::Removal, tol()).ok()?;
            let mut tracker = tracker_step(&step1.journal, &before, &step1.body);
            tracker.push_journal_with_bodies(&step2.journal, &step1.body, &step2.body);
            Some(eval_case(
                "hole_chained_two_bolt_holes_side_face",
                TnpMutationFamily::HoleInsertion,
                false,
                &before,
                &step2.body,
                Some(&tracker),
                right,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_planar(b, id, POS_X, Some(25.0)),
            ))
        },
    )
}

// --- Family 4: Parameter Resizes (5 positive — 100% gate) ---

fn case_16_resize_plate_thickness_rebuild() -> TnpCaseResult {
    run_case(
        "resize_plate_thickness_rebuild",
        TnpMutationFamily::ParameterResize,
        || {
            let before = extrude(
                &Profile::rectangle(40.0, 20.0),
                Limit::offset(5.0),
                Limit::offset(5.0),
                tol(),
            )
            .ok()?;
            let after = extrude(
                &Profile::rectangle(40.0, 20.0),
                Limit::offset(5.0),
                Limit::offset(11.0),
                tol(),
            )
            .ok()?;
            let top = find_planar(&before, POS_Z, Some(5.0));
            Some(eval_case(
                "resize_plate_thickness_rebuild",
                TnpMutationFamily::ParameterResize,
                false,
                &before,
                &after,
                None,
                top,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_planar(b, id, POS_Z, Some(11.0)),
            ))
        },
    )
}

fn case_17_resize_plate_width_direct_offset() -> TnpCaseResult {
    run_case(
        "resize_plate_width_direct_offset",
        TnpMutationFamily::ParameterResize,
        || {
            let before = make_box(40.0, 20.0, 0.0, 10.0)?;
            let right = find_planar(&before, POS_X, Some(20.0));
            let (after, journal) = offset_faces_journalled(&before, &[right], 8.0).ok()?;
            let tracker = tracker_step(&journal, &before, &after);
            Some(eval_case(
                "resize_plate_width_direct_offset",
                TnpMutationFamily::ParameterResize,
                false,
                &before,
                &after,
                Some(&tracker),
                right,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_planar(b, id, POS_X, Some(28.0)),
            ))
        },
    )
}

fn case_18_resize_pocket_depth_cylindrical_wall() -> TnpCaseResult {
    run_case(
        "resize_pocket_depth_cylindrical_wall",
        TnpMutationFamily::ParameterResize,
        || {
            let plate = make_box(40.0, 30.0, 0.0, 12.0)?;
            let ta = make_cyl_at(4.0, -2.0, 7.0, 16.0, 4.0)?;
            let tb = make_cyl_at(4.0, -2.0, 4.0, 16.0, 4.0)?;
            let (before, _) = cut_journalled(&plate, &ta).ok()?;
            let (after, _) = cut_journalled(&plate, &tb).ok()?;
            let cyl = find_cyl(&before, 4.0, -2.0);
            Some(eval_case(
                "resize_pocket_depth_cylindrical_wall",
                TnpMutationFamily::ParameterResize,
                false,
                &before,
                &after,
                None,
                cyl,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_cyl(b, id, 4.0, -2.0),
            ))
        },
    )
}

fn case_19_resize_boss_radius_rod_wall() -> TnpCaseResult {
    run_case(
        "resize_boss_radius_rod_wall",
        TnpMutationFamily::ParameterResize,
        || {
            let plate = make_box(40.0, 30.0, 0.0, 10.0)?;
            let before = union_rod_with_reach(&plate, Hole::at(0.0, 0.0, 4.0), 6.0).ok()?;
            let after = union_rod_with_reach(&plate, Hole::at(0.0, 0.0, 6.0), 6.0).ok()?;
            let wall = find_cyl(&before.body, 0.0, 0.0);
            Some(eval_case(
                "resize_boss_radius_rod_wall",
                TnpMutationFamily::ParameterResize,
                false,
                &before.body,
                &after.body,
                None,
                wall,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_cyl(b, id, 0.0, 0.0),
            ))
        },
    )
}

fn case_20_resize_box_dims_top_right_edge() -> TnpCaseResult {
    run_case(
        "resize_box_dims_top_right_edge",
        TnpMutationFamily::ParameterResize,
        || {
            let before = make_box(20.0, 15.0, 0.0, 10.0)?;
            let after = make_box(28.0, 18.0, 0.0, 12.0)?;
            let top = find_planar(&before, POS_Z, Some(10.0));
            let right = find_planar(&before, POS_X, Some(10.0));
            let edge = shared_edge(&before, top, right);
            Some(eval_case(
                "resize_box_dims_top_right_edge",
                TnpMutationFamily::ParameterResize,
                false,
                &before,
                &after,
                None,
                edge,
                TargetKind::Edge,
                SplitPolicy::SingleUnique,
                |b, id| edge_bounds(b, id, POS_Z, POS_X),
            ))
        },
    )
}

// --- Family 5: Boolean Cuts & Chained Edits (5 positive) ---

fn case_21_cut_corner_notch_top_face() -> TnpCaseResult {
    eval_fuse_face(
        "cut_corner_notch_top_face",
        TnpMutationFamily::BooleanCutChained,
        false,
        make_box(40.0, 30.0, 0.0, 10.0),
        make_box_at(18.0, 12.0, -2.0, 12.0, 14.0, 12.0),
        BooleanOperation::Removal,
        POS_Z,
        10.0,
        |b, id| is_planar(b, id, POS_Z, Some(10.0)),
    )
}

fn case_22_cut_notch_then_hole_chained_bottom() -> TnpCaseResult {
    run_case(
        "cut_notch_then_hole_chained_bottom",
        TnpMutationFamily::BooleanCutChained,
        || {
            let before = make_box(40.0, 30.0, 0.0, 10.0)?;
            let notch = make_box_at(16.0, 11.0, -2.0, 12.0, 12.0, 10.0)?;
            let drill = make_cyl_at(-8.0, -4.0, -2.0, 12.0, 3.0)?;
            let bottom = find_planar(&before, NEG_Z, Some(0.0));
            let s1 = general_fuse(&before, &notch, BooleanOperation::Removal, tol()).ok()?;
            let s2 = general_fuse(&s1.body, &drill, BooleanOperation::Removal, tol()).ok()?;
            let mut tracker = tracker_step(&s1.journal, &before, &s1.body);
            tracker.push_journal_with_bodies(&s2.journal, &s1.body, &s2.body);
            Some(eval_case(
                "cut_notch_then_hole_chained_bottom",
                TnpMutationFamily::BooleanCutChained,
                false,
                &before,
                &s2.body,
                Some(&tracker),
                bottom,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_planar(b, id, NEG_Z, Some(0.0)),
            ))
        },
    )
}

fn case_23_cut_secondary_pocket_preserves_bore_wall() -> TnpCaseResult {
    run_case(
        "cut_secondary_pocket_preserves_bore_wall",
        TnpMutationFamily::BooleanCutChained,
        || {
            let plate = make_box(40.0, 30.0, 0.0, 10.0)?;
            let pocket = make_box_at(-10.0, 0.0, 5.0, 14.0, 10.0, 12.0)?;
            let bored = cut_through_hole_journalled(&plate, Hole::at(8.0, 0.0, 3.5)).ok()?;
            let bore_wall = find_cyl(&bored.body, 8.0, 0.0);
            let cut_res =
                general_fuse(&bored.body, &pocket, BooleanOperation::Removal, tol()).ok()?;
            let tracker = tracker_step(&cut_res.journal, &bored.body, &cut_res.body);
            Some(eval_case(
                "cut_secondary_pocket_preserves_bore_wall",
                TnpMutationFamily::BooleanCutChained,
                false,
                &bored.body,
                &cut_res.body,
                Some(&tracker),
                bore_wall,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_cyl(b, id, 8.0, 0.0),
            ))
        },
    )
}

fn case_24_cut_after_fillet_preserves_opposite_side() -> TnpCaseResult {
    run_case(
        "cut_after_fillet_preserves_opposite_side",
        TnpMutationFamily::BooleanCutChained,
        || {
            let base = make_box(30.0, 20.0, 0.0, 10.0)?;
            let pocket = make_box_at(-4.0, 0.0, 6.0, 14.0, 8.0, 8.0)?;
            let top = find_planar(&base, POS_Z, Some(10.0));
            let right = find_planar(&base, POS_X, Some(15.0));
            let left = find_planar(&base, NEG_X, Some(15.0));
            let edge = shared_edge(&base, top, right);
            let blended = fillet_edges(&base, &[edge], 2.0, tol())
                .or_else(|_| chamfer_edges(&base, &[edge], 2.0, tol()))
                .ok()?;
            let after_cut =
                general_fuse(&blended.body, &pocket, BooleanOperation::Removal, tol()).ok()?;
            let mut tracker = tracker_step(&blended.journal, &base, &blended.body);
            tracker.push_journal_with_bodies(&after_cut.journal, &blended.body, &after_cut.body);
            Some(eval_case(
                "cut_after_fillet_preserves_opposite_side",
                TnpMutationFamily::BooleanCutChained,
                false,
                &base,
                &after_cut.body,
                Some(&tracker),
                left,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| is_planar(b, id, NEG_X, Some(15.0)),
            ))
        },
    )
}

fn case_25_cut_notch_semantic_selector_parity() -> TnpCaseResult {
    run_case(
        "cut_notch_semantic_selector_parity",
        TnpMutationFamily::BooleanCutChained,
        || {
            let before = make_box(40.0, 30.0, 0.0, 10.0)?;
            let notch = make_box_at(15.0, 10.0, 4.0, 14.0, 14.0, 14.0)?;
            let bottom = find_planar(&before, NEG_Z, Some(0.0));
            let fuse = general_fuse(&before, &notch, BooleanOperation::Removal, tol()).ok()?;
            let sel = FaceSelector::And {
                selectors: vec![
                    FaceSelector::Bottom,
                    FaceSelector::SurfaceKind {
                        surface: SurfaceKindFilter::Plane,
                    },
                ],
            };
            let selected = select_faces(&fuse.body, Some(&fuse.journal), &sel).unwrap_or_default();
            let tracker = tracker_step(&fuse.journal, &before, &fuse.body);
            Some(eval_case(
                "cut_notch_semantic_selector_parity",
                TnpMutationFamily::BooleanCutChained,
                false,
                &before,
                &fuse.body,
                Some(&tracker),
                bottom,
                TargetKind::Face,
                SplitPolicy::SingleUnique,
                |b, id| selected.contains(&id) && is_planar(b, id, NEG_Z, Some(0.0)),
            ))
        },
    )
}

// --- Family 6: Negative-Control Ambiguity & Deletion Cases (5 cases) ---

fn case_26_neg_symmetric_face_split_twins() -> TnpCaseResult {
    eval_split_face(
        "neg_symmetric_face_split_twins",
        TnpMutationFamily::NegativeControl,
        true,
        0.0,
        SplitPolicy::SingleUnique,
        |_, _| false,
    )
}

fn case_27_neg_symmetric_slot_cut_twins() -> TnpCaseResult {
    eval_fuse_face(
        "neg_symmetric_slot_cut_twins",
        TnpMutationFamily::NegativeControl,
        true,
        make_box(40.0, 20.0, 0.0, 10.0),
        make_box_at(0.0, 0.0, 5.0, 12.0, 4.0, 26.0),
        BooleanOperation::Removal,
        POS_Z,
        10.0,
        |_, _| false,
    )
}

fn case_28_neg_full_width_cut_deletes_top_face() -> TnpCaseResult {
    eval_fuse_face(
        "neg_full_width_cut_deletes_top_face",
        TnpMutationFamily::NegativeControl,
        true,
        make_box(40.0, 20.0, 0.0, 10.0),
        make_box_at(0.0, 0.0, 5.0, 14.0, 50.0, 30.0),
        BooleanOperation::Removal,
        POS_Z,
        10.0,
        |_, _| false,
    )
}

fn case_29_neg_full_width_cut_deletes_right_face() -> TnpCaseResult {
    eval_fuse_face(
        "neg_full_width_cut_deletes_right_face",
        TnpMutationFamily::NegativeControl,
        true,
        make_box(40.0, 20.0, 0.0, 10.0),
        make_box_at(18.0, 0.0, -2.0, 12.0, 16.0, 30.0),
        BooleanOperation::Removal,
        POS_X,
        20.0,
        |_, _| false,
    )
}

fn case_30_neg_deleted_boss_cylinder_face() -> TnpCaseResult {
    eval_delete_boss_face(
        "neg_deleted_boss_cylinder_face",
        TnpMutationFamily::NegativeControl,
        true,
        true,
    )
}
