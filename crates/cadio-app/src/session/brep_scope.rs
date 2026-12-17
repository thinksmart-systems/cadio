//! Persistent topological naming scope (`BRepScope`) backed by [`CellTracker`].
//!
//! Tracks per-feature topology lineage (`Split`, `Merged`, `Created`, `Deleted`) plus geometric
//! cell signatures across feature edits so downstream references survive upstream topology changes
//! deterministically, with typed geometric fallback via [`CellTracker::disambiguate_cell`].

use std::collections::{BTreeMap, BTreeSet};

use cadio_kernel::{CellKind, CellSignature, CellTracker, CurveKind, SurfaceKind, signatures_of};
use cadio_model::{
    AnchorCurveKind, AnchorKind, AnchorSurfaceKind, Body, EntityId, SignatureAnchor,
    TopologyChange, TopologyJournal,
};

/// Topological cell dimension enforced during typed entity resolution and re-attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntityCategory {
    Face,
    Edge,
    Vertex,
}

impl EntityCategory {
    /// Classify a [`CellKind`] into its topological [`EntityCategory`].
    pub fn from_cell_kind(kind: CellKind) -> Self {
        match kind {
            CellKind::Face(_) => Self::Face,
            CellKind::Edge(_) => Self::Edge,
            CellKind::Vertex => Self::Vertex,
        }
    }

    /// Return `true` when `kind` belongs to this topological category.
    pub fn matches_cell_kind(self, kind: CellKind) -> bool {
        Self::from_cell_kind(kind) == self
    }
}

/// Strategy by which a prior entity identifier was rebound onto a live body cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RebindMethod {
    DirectIdentity,
    Lineage,
    SignatureFallback,
    Unresolved,
}

impl RebindMethod {
    /// Canonical snake_case identifier for command responses and audit records.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DirectIdentity => "direct_identity",
            Self::Lineage => "lineage",
            Self::SignatureFallback => "signature_fallback",
            Self::Unresolved => "unresolved",
        }
    }
}

/// Audit record capturing one parametric entity re-attachment attempt between features.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebindRecord {
    pub consumer_feature: String,
    pub target_feature: String,
    pub origin_id: u64,
    pub resolved_ids: Vec<u64>,
    pub method: RebindMethod,
    pub category: EntityCategory,
}

#[derive(Clone, Debug, Default)]
struct FeatureScope {
    tracker: CellTracker,
    journal: TopologyJournal,
    signatures: BTreeMap<u64, CellSignature>,
    prior_signatures: BTreeMap<u64, CellSignature>,
    deleted_cells: BTreeSet<u64>,
    step_count: usize,
}

impl PartialEq for FeatureScope {
    fn eq(&self, other: &Self) -> bool {
        if self.step_count != other.step_count
            || self.journal != other.journal
            || self.signatures != other.signatures
            || self.prior_signatures != other.prior_signatures
            || self.deleted_cells != other.deleted_cells
        {
            return false;
        }
        // Compare observable CellTracker lineage without requiring CellTracker: PartialEq.
        let mut tracked_ids = BTreeSet::new();
        tracked_ids.extend(self.signatures.keys().copied());
        tracked_ids.extend(self.prior_signatures.keys().copied());
        tracked_ids.extend(self.deleted_cells.iter().copied());
        for raw_id in tracked_ids {
            let eid = EntityId::new(raw_id);
            if self.tracker.equivalent_cells(eid) != other.tracker.equivalent_cells(eid)
                || self.tracker.origin_cells(eid) != other.tracker.origin_cells(eid)
                || self.tracker.absorbed_by(eid) != other.tracker.absorbed_by(eid)
            {
                return false;
            }
        }
        true
    }
}

impl Eq for FeatureScope {}

/// Summary of one tracked feature inside [`BRepScope`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureScopeSummary {
    pub feature: String,
    pub steps: usize,
    pub tracked_cells: usize,
}

/// Persistent document-level topological lineage registry across modeling features.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BRepScope {
    features: BTreeMap<String, FeatureScope>,
    rebinds: Vec<RebindRecord>,
}

fn all_cell_ids(body: &Body) -> Vec<EntityId> {
    let face_count: usize = body.shells.iter().map(|s| s.faces.len()).sum();
    let mut ids = Vec::with_capacity(body.edges.len() + face_count + body.vertices.len());
    for edge in &body.edges {
        ids.push(edge.id);
    }
    for shell in &body.shells {
        for face in &shell.faces {
            ids.push(face.id);
        }
    }
    for vertex in &body.vertices {
        ids.push(vertex.id);
    }
    ids
}

fn cell_ids_for_category(body: &Body, category: EntityCategory) -> Vec<EntityId> {
    match category {
        EntityCategory::Face => {
            let mut ids = Vec::new();
            for shell in &body.shells {
                for face in &shell.faces {
                    ids.push(face.id);
                }
            }
            ids
        }
        EntityCategory::Edge => body.edges.iter().map(|edge| edge.id).collect(),
        EntityCategory::Vertex => body.vertices.iter().map(|vertex| vertex.id).collect(),
    }
}

fn live_entity_ids_for_category(body: &Body, category: EntityCategory) -> BTreeMap<u64, EntityId> {
    let mut live = BTreeMap::new();
    for id in cell_ids_for_category(body, category) {
        live.insert(id.value(), id);
    }
    live
}

fn live_entity_category(body: &Body, target: EntityId) -> Option<EntityCategory> {
    if body
        .shells
        .iter()
        .any(|shell| shell.faces.iter().any(|face| face.id == target))
    {
        return Some(EntityCategory::Face);
    }
    if body.edges.iter().any(|edge| edge.id == target) {
        return Some(EntityCategory::Edge);
    }
    if body.vertices.iter().any(|vertex| vertex.id == target) {
        return Some(EntityCategory::Vertex);
    }
    None
}

fn record_signatures(target: &mut BTreeMap<u64, CellSignature>, body: &Body) {
    let ids = all_cell_ids(body);
    for (eid, sig) in signatures_of(body, &ids) {
        target.insert(eid.value(), sig);
    }
}

fn apply_journal_deletions(scope: &mut FeatureScope, journal: &TopologyJournal) {
    for change in journal.changes() {
        match change {
            TopologyChange::Created { id } => {
                scope.deleted_cells.remove(&id.value());
            }
            TopologyChange::Split { from, into } => {
                let has_replacement = into.iter().any(|child| child != from);
                if has_replacement {
                    scope.deleted_cells.remove(&from.value());
                    for child in into {
                        scope.deleted_cells.remove(&child.value());
                    }
                }
            }
            TopologyChange::Merged { from, into } => {
                for cell in from {
                    scope.deleted_cells.remove(&cell.value());
                }
                scope.deleted_cells.remove(&into.value());
            }
            TopologyChange::Deleted { id } => {
                scope.deleted_cells.insert(id.value());
            }
        }
    }
}

impl BRepScope {
    /// Seed initial baseline cell signatures for a newly created or baseline feature body.
    pub fn seed_body(&mut self, feature_id: &str, body: &Body) {
        let entry = self.features.entry(feature_id.to_owned()).or_default();
        if entry.signatures.is_empty() {
            record_signatures(&mut entry.signatures, body);
        }
        let face_ids = cell_ids_for_category(body, EntityCategory::Face);
        if !entry.journal.has_feature(feature_id) {
            entry
                .journal
                .tag_feature(feature_id, face_ids.iter().copied());
            if let Some((_, leaf)) = feature_id.rsplit_once('/')
                && !leaf.is_empty()
                && !entry.journal.has_feature(leaf)
            {
                entry.journal.tag_feature(leaf, face_ids);
            }
        }
    }

    /// Replace the origin face set for `source_feature` on `owner_feature`'s lineage journal.
    pub fn set_feature_faces(
        &mut self,
        owner_feature: &str,
        source_feature: &str,
        face_ids: impl IntoIterator<Item = EntityId>,
    ) {
        let ids: Vec<EntityId> = face_ids.into_iter().collect();
        let entry = self.features.entry(owner_feature.to_owned()).or_default();
        entry
            .journal
            .set_feature_origins(source_feature, ids.iter().copied());
        if let Some((_, leaf)) = source_feature.rsplit_once('/')
            && !leaf.is_empty()
        {
            entry.journal.set_feature_origins(leaf, ids);
        }
    }

    /// Detect faces newly introduced (or geometrically altered) by an in-place edit on
    /// `owner_feature` and register them under `edit_feature` (and its leaf-name alias).
    pub fn record_edit_introduced_faces(
        &mut self,
        owner_feature: &str,
        edit_feature: &str,
        before: &Body,
        after: &Body,
    ) {
        let introduced = detect_introduced_faces(before, after);
        self.set_feature_faces(owner_feature, edit_feature, introduced);
    }

    /// Propagate surviving ancestor lineage tags from a boolean tool operand's journal into
    /// `owner_feature`'s journal by matching analytic carrier surfaces against `result_body`.
    pub fn propagate_tool_lineage(
        &mut self,
        owner_feature: &str,
        tool_feature: &str,
        parent_body: &Body,
        tool_body: &Body,
        result_body: &Body,
    ) {
        let Some(tool_journal) = self.features.get(tool_feature).map(|s| s.journal.clone()) else {
            return;
        };
        let tol = result_body.tolerance.linear().max(1e-4);
        let parent_surfaces: Vec<&cadio_model::SurfaceDef> = parent_body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .filter_map(|f| parent_body.surface(f.surface))
            .collect();
        let entry = self.features.entry(owner_feature.to_owned()).or_default();
        let feature_ids: Vec<String> = tool_journal.feature_ids().map(str::to_owned).collect();
        for feature_id in feature_ids {
            let Some(prev_ids) = tool_journal.surviving_descendants(&feature_id) else {
                continue;
            };
            let prev_set: BTreeSet<EntityId> = prev_ids.iter().copied().collect();
            let ancestor_surfaces: Vec<&cadio_model::SurfaceDef> = tool_body
                .shells
                .iter()
                .flat_map(|s| s.faces.iter())
                .filter(|f| prev_set.contains(&f.id))
                .filter_map(|f| tool_body.surface(f.surface))
                .collect();
            let mut merged: Vec<EntityId> = entry
                .journal
                .surviving_descendants(&feature_id)
                .unwrap_or_default();
            for face in result_body.shells.iter().flat_map(|s| s.faces.iter()) {
                let Some(surf) = result_body.surface(face.surface) else {
                    continue;
                };
                let on_ancestor = ancestor_surfaces
                    .iter()
                    .any(|anc| surfaces_coincide(surf, anc, tol));
                let on_parent = parent_surfaces
                    .iter()
                    .any(|p| surfaces_coincide(surf, p, tol));
                if on_ancestor && !on_parent && !merged.contains(&face.id) {
                    merged.push(face.id);
                }
            }
            entry.journal.set_feature_origins(&feature_id, merged);
        }
    }

    /// Return the accumulated [`TopologyJournal`] for `feature_id`, if tracked.
    pub fn feature_journal(&self, feature_id: &str) -> Option<&TopologyJournal> {
        self.features.get(feature_id).map(|scope| &scope.journal)
    }

    /// Record one topology transition `(before -> after, journal)` for `feature_id`.
    pub fn record_transition(
        &mut self,
        feature_id: &str,
        before: &Body,
        after: &Body,
        journal: Option<&TopologyJournal>,
    ) {
        let entry = self.features.entry(feature_id.to_owned()).or_default();
        if entry.signatures.is_empty() {
            record_signatures(&mut entry.signatures, before);
        }
        if let Some(j) = journal {
            entry.tracker.push_journal_with_bodies(j, before, after);
            entry.journal.merge_from(j);
            apply_journal_deletions(entry, j);
        }
        record_signatures(&mut entry.signatures, after);
        entry.step_count += 1;
    }

    /// Retain pre-edit signatures from a prior [`BRepScope`] across parametric rebuilds
    /// (`doc.set_params` / `program::replay`) without clobbering newly recorded transitions.
    pub fn seed_prior_scope(&mut self, prior: &BRepScope) {
        for (feature_id, prior_scope) in &prior.features {
            let entry = self.features.entry(feature_id.clone()).or_default();
            for (&id, sig) in &prior_scope.prior_signatures {
                entry
                    .prior_signatures
                    .entry(id)
                    .or_insert_with(|| sig.clone());
            }
            for (&id, sig) in &prior_scope.signatures {
                let deleted_without_replacement = prior_scope.deleted_cells.contains(&id)
                    && prior_scope
                        .tracker
                        .equivalent_cells(EntityId::new(id))
                        .is_empty();
                if !deleted_without_replacement {
                    entry.prior_signatures.insert(id, sig.clone());
                }
            }
        }
    }

    /// Record a parameter-driven feature rebuild `(before -> after)` without a direct journal,
    /// preserving pre-rebuild signatures for geometric re-attachment.
    pub fn record_rebuild_transition(&mut self, feature_id: &str, before: &Body, after: &Body) {
        let entry = self.features.entry(feature_id.to_owned()).or_default();
        record_signatures(&mut entry.prior_signatures, before);
        if entry.signatures.is_empty() {
            record_signatures(&mut entry.signatures, before);
        }
        entry.deleted_cells.clear();
        record_signatures(&mut entry.signatures, after);
        entry.step_count += 1;
    }

    /// Link a derived `child_feature` body to its `parent_feature` body, seeding baseline
    /// signatures and recording the derivation transition (with optional journal lineage).
    pub fn link_derived_feature(
        &mut self,
        parent_feature: &str,
        child_feature: &str,
        parent_body: &Body,
        child_body: &Body,
        journal: Option<&TopologyJournal>,
    ) {
        self.seed_body(parent_feature, parent_body);
        let parent_priors = self
            .features
            .get(parent_feature)
            .map(|scope| {
                let mut combined = scope.prior_signatures.clone();
                for (&id, sig) in &scope.signatures {
                    combined.insert(id, sig.clone());
                }
                combined
            })
            .unwrap_or_default();

        let parent_journal = self
            .features
            .get(parent_feature)
            .map(|scope| scope.journal.clone());
        {
            let child_entry = self.features.entry(child_feature.to_owned()).or_default();
            if let Some(pj) = parent_journal {
                if journal.is_some() {
                    child_entry.journal.merge_from(&pj);
                } else {
                    propagate_parent_lineage_geometrically(
                        &mut child_entry.journal,
                        &pj,
                        parent_body,
                        child_body,
                    );
                }
            }
            for (id, sig) in parent_priors {
                child_entry.prior_signatures.entry(id).or_insert(sig);
            }
            record_signatures(&mut child_entry.prior_signatures, parent_body);
        }
        self.record_transition(child_feature, parent_body, child_body, journal);
    }

    /// One explicit selector must identify exactly one edit target. Keep the
    /// full lineage available to observers, including all children of a split.
    pub(super) fn edit_target(
        &self,
        feature: &str,
        origin: EntityId,
        category: EntityCategory,
        body: &Body,
        consumer: &str,
        rebinds: &mut Vec<RebindRecord>,
    ) -> Result<Option<EntityId>, String> {
        if live_entity_category(body, origin) == Some(category) {
            return Ok(Some(origin));
        }
        let (ids, method) = self.resolve_typed_entity(feature, origin, category, body);
        let id = match ids.as_slice() {
            [] if self.features.get(feature).is_some_and(|scope| {
                scope
                    .signatures
                    .get(&origin.value())
                    .or_else(|| scope.prior_signatures.get(&origin.value()))
                    .is_some_and(|sig| category.matches_cell_kind(sig.kind))
            }) =>
            {
                return Err(format!(
                    "{category:?} {origin} on `{feature}` has no unique successor"
                ));
            }
            [] => return Ok(None),
            [id] => *id,
            _ => {
                return Err(format!(
                    "ambiguous {category:?} {origin} on `{feature}`: {} successors, select a current entity",
                    ids.len()
                ));
            }
        };
        rebinds.push(RebindRecord {
            consumer_feature: consumer.to_owned(),
            target_feature: feature.to_owned(),
            origin_id: origin.value(),
            resolved_ids: vec![id.value()],
            method,
            category,
        });
        Ok(Some(id))
    }

    /// Resolve a prior `origin_id` of known `category` on `feature_id` onto currently live
    /// entity IDs of `current_body` in deterministic order:
    /// `lineage` -> `signature_fallback` -> `direct_identity` -> `unresolved`.
    pub fn resolve_typed_entity(
        &self,
        feature_id: &str,
        origin_id: EntityId,
        category: EntityCategory,
        current_body: &Body,
    ) -> (Vec<EntityId>, RebindMethod) {
        let live = live_entity_ids_for_category(current_body, category);
        let Some(scope) = self.features.get(feature_id) else {
            if let Some(&id) = live.get(&origin_id.value()) {
                return (vec![id], RebindMethod::DirectIdentity);
            }
            return (Vec::new(), RebindMethod::Unresolved);
        };

        let raw_id = origin_id.value();
        let has_prior_seed = scope.prior_signatures.contains_key(&raw_id);
        let tracker_eq = scope.tracker.equivalent_cells(origin_id);
        let explicitly_deleted = (scope.deleted_cells.contains(&raw_id)
            || (scope.step_count > 0 && tracker_eq.is_empty()))
            && !has_prior_seed;

        if explicitly_deleted {
            return (Vec::new(), RebindMethod::Unresolved);
        }

        let has_known_origin = scope.signatures.contains_key(&raw_id) || has_prior_seed;

        let eq: Vec<EntityId> = tracker_eq
            .into_iter()
            .filter(|id| live.contains_key(&id.value()))
            .collect();
        if !eq.is_empty() && (has_known_origin || eq.as_slice() != [origin_id]) {
            return (eq, RebindMethod::Lineage);
        }

        let expected_sig = scope
            .signatures
            .get(&raw_id)
            .or_else(|| scope.prior_signatures.get(&raw_id));
        if let Some(sig) = expected_sig
            && category.matches_cell_kind(sig.kind)
        {
            let candidates = cell_ids_for_category(current_body, category);
            if let Some(best) = scope
                .tracker
                .disambiguate_cell(&candidates, current_body, sig)
                && live.contains_key(&best.value())
            {
                return (vec![best], RebindMethod::SignatureFallback);
            }
        }

        if let Some(&id) = live.get(&raw_id) {
            return (vec![id], RebindMethod::DirectIdentity);
        }
        (Vec::new(), RebindMethod::Unresolved)
    }

    /// Resolve a prior `origin_id` on `feature_id` onto currently live entity IDs of `current_body`.
    pub fn resolve_entity(
        &self,
        feature_id: &str,
        origin_id: EntityId,
        current_body: &Body,
    ) -> (Vec<EntityId>, &'static str) {
        let inferred_category = self
            .features
            .get(feature_id)
            .and_then(|scope| {
                scope
                    .signatures
                    .get(&origin_id.value())
                    .or_else(|| scope.prior_signatures.get(&origin_id.value()))
            })
            .map(|sig| EntityCategory::from_cell_kind(sig.kind))
            .or_else(|| live_entity_category(current_body, origin_id));

        let Some(category) = inferred_category else {
            return (Vec::new(), RebindMethod::Unresolved.as_str());
        };
        let (ids, method) =
            self.resolve_typed_entity(feature_id, origin_id, category, current_body);
        (ids, method.as_str())
    }

    /// Append a parametric re-attachment audit record.
    pub fn record_rebind(&mut self, record: RebindRecord) {
        self.rebinds.push(record);
    }

    /// Read recorded parametric re-attachment audit records in chronological order.
    pub fn rebinds(&self) -> &[RebindRecord] {
        &self.rebinds
    }

    /// Clear recorded parametric re-attachment audit records.
    pub fn clear_rebinds(&mut self) {
        self.rebinds.clear();
    }

    /// Deterministic per-feature lineage summary ordered by feature identifier.
    pub fn summarize(&self) -> Vec<FeatureScopeSummary> {
        self.features
            .iter()
            .map(|(feature, scope)| FeatureScopeSummary {
                feature: feature.clone(),
                steps: scope.step_count,
                tracked_cells: scope.signatures.len(),
            })
            .collect()
    }

    /// Export persistent [`SignatureAnchor`] records for the requested `(feature_id, entity_id)`
    /// pairs in deterministic sorted order. Pairs absent from tracked signatures are omitted.
    pub fn export_anchors(&self, targets: &BTreeSet<(String, u64)>) -> Vec<SignatureAnchor> {
        let mut anchors = Vec::new();
        for (feature_id, entity_id) in targets {
            let Some(scope) = self.features.get(feature_id) else {
                continue;
            };
            // Entity `0` is not a cell: it is how a record that names an entity without naming a
            // cell — an assembly mate, which anchors a frame rather than a face — asks for every
            // cell of that feature. A reload needs them all, because the face a mate was derived
            // from is not written in the record.
            let signatures: Vec<(u64, &CellSignature)> = if *entity_id == 0 {
                let mut all: BTreeMap<u64, &CellSignature> = BTreeMap::new();
                for (id, sig) in &scope.prior_signatures {
                    all.insert(*id, sig);
                }
                for (id, sig) in &scope.signatures {
                    all.insert(*id, sig);
                }
                all.into_iter().collect()
            } else {
                scope
                    .signatures
                    .get(entity_id)
                    .or_else(|| scope.prior_signatures.get(entity_id))
                    .map(|sig| vec![(*entity_id, sig)])
                    .unwrap_or_default()
            };
            for (id, sig) in signatures {
                anchors.push(SignatureAnchor {
                    feature_id: feature_id.clone(),
                    entity_id: id,
                    kind: cell_kind_to_anchor(sig.kind),
                    normal: sig.normal,
                    at: sig.at,
                    size: sig.size,
                });
            }
        }
        anchors
    }

    /// Seed persisted [`SignatureAnchor`] records as prior signatures so externally edited
    /// documents can re-attach entity references via `signature_fallback` during replay.
    pub fn seed_anchors(&mut self, anchors: &[SignatureAnchor]) {
        for anchor in anchors {
            let entry = self.features.entry(anchor.feature_id.clone()).or_default();
            entry.prior_signatures.insert(
                anchor.entity_id,
                CellSignature {
                    kind: anchor_kind_to_cell(anchor.kind),
                    normal: anchor.normal,
                    at: anchor.at,
                    size: anchor.size,
                    adjacent: Vec::new(),
                },
            );
        }
    }

    /// Reset all tracked lineage state (e.g., when replacing or clearing the document).
    pub fn clear(&mut self) {
        self.features.clear();
        self.rebinds.clear();
    }
}

fn cell_kind_to_anchor(kind: CellKind) -> AnchorKind {
    match kind {
        CellKind::Face(surface) => AnchorKind::Face(match surface {
            SurfaceKind::Plane => AnchorSurfaceKind::Plane,
            SurfaceKind::Cylinder => AnchorSurfaceKind::Cylinder,
            SurfaceKind::Cone => AnchorSurfaceKind::Cone,
            SurfaceKind::Sphere => AnchorSurfaceKind::Sphere,
            SurfaceKind::Extrusion => AnchorSurfaceKind::Extrusion,
            SurfaceKind::Torus => AnchorSurfaceKind::Torus,
            SurfaceKind::Revolution => AnchorSurfaceKind::Revolution,
            SurfaceKind::FreeForm => AnchorSurfaceKind::FreeForm,
            SurfaceKind::Offset => AnchorSurfaceKind::Offset,
        }),
        CellKind::Edge(curve) => AnchorKind::Edge(match curve {
            CurveKind::Line => AnchorCurveKind::Line,
            CurveKind::Circle => AnchorCurveKind::Circle,
            CurveKind::Ellipse => AnchorCurveKind::Ellipse,
            CurveKind::Seam => AnchorCurveKind::Seam,
            CurveKind::FreeForm => AnchorCurveKind::FreeForm,
        }),
        CellKind::Vertex => AnchorKind::Vertex,
    }
}

fn anchor_kind_to_cell(kind: AnchorKind) -> CellKind {
    match kind {
        AnchorKind::Face(surface) => CellKind::Face(match surface {
            AnchorSurfaceKind::Plane => SurfaceKind::Plane,
            AnchorSurfaceKind::Cylinder => SurfaceKind::Cylinder,
            AnchorSurfaceKind::Cone => SurfaceKind::Cone,
            AnchorSurfaceKind::Sphere => SurfaceKind::Sphere,
            AnchorSurfaceKind::Extrusion => SurfaceKind::Extrusion,
            AnchorSurfaceKind::Torus => SurfaceKind::Torus,
            AnchorSurfaceKind::Revolution => SurfaceKind::Revolution,
            AnchorSurfaceKind::FreeForm => SurfaceKind::FreeForm,
            AnchorSurfaceKind::Offset => SurfaceKind::Offset,
        }),
        AnchorKind::Edge(curve) => CellKind::Edge(match curve {
            AnchorCurveKind::Line => CurveKind::Line,
            AnchorCurveKind::Circle => CurveKind::Circle,
            AnchorCurveKind::Ellipse => CurveKind::Ellipse,
            AnchorCurveKind::Seam => CurveKind::Seam,
            AnchorCurveKind::FreeForm => CurveKind::FreeForm,
        }),
        AnchorKind::Vertex => CellKind::Vertex,
    }
}

fn propagate_parent_lineage_geometrically(
    dst: &mut TopologyJournal,
    parent_journal: &TopologyJournal,
    parent_body: &Body,
    result_body: &Body,
) {
    let tol = result_body.tolerance.linear().max(1e-4);
    let feature_ids: Vec<String> = parent_journal.feature_ids().map(str::to_owned).collect();
    for feature_id in feature_ids {
        let Some(prev_ids) = parent_journal.surviving_descendants(&feature_id) else {
            continue;
        };
        let prev_set: BTreeSet<EntityId> = prev_ids.iter().copied().collect();
        let ancestor_surfaces: Vec<&cadio_model::SurfaceDef> = parent_body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .filter(|f| prev_set.contains(&f.id))
            .filter_map(|f| parent_body.surface(f.surface))
            .collect();
        let mut next_ids: Vec<EntityId> = Vec::new();
        for face in result_body.shells.iter().flat_map(|s| s.faces.iter()) {
            let matches_ancestor = result_body.surface(face.surface).is_some_and(|surf| {
                ancestor_surfaces
                    .iter()
                    .any(|anc| surfaces_coincide(surf, anc, tol))
            });
            if matches_ancestor && !next_ids.contains(&face.id) {
                next_ids.push(face.id);
            }
        }
        dst.set_feature_origins(&feature_id, next_ids);
    }
}

fn detect_introduced_faces(before: &Body, after: &Body) -> Vec<EntityId> {
    let tol = after.tolerance.linear().max(1e-4);
    let before_ids: BTreeSet<EntityId> = cell_ids_for_category(before, EntityCategory::Face)
        .into_iter()
        .collect();
    let before_surfaces: Vec<&cadio_model::SurfaceDef> = before
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter_map(|f| before.surface(f.surface))
        .collect();
    after
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter(|face| match after.surface(face.surface) {
            Some(cadio_model::SurfaceDef::Nurbs(_)) | None => !before_ids.contains(&face.id),
            Some(surf) => !before_surfaces
                .iter()
                .any(|p| surfaces_coincide(surf, p, tol)),
        })
        .map(|face| face.id)
        .collect()
}

fn surfaces_coincide(a: &cadio_model::SurfaceDef, b: &cadio_model::SurfaceDef, tol: f64) -> bool {
    use cadio_model::SurfaceDef;
    match (a, b) {
        (
            SurfaceDef::Cylinder {
                origin: oa,
                axis: aa,
                radius: ra,
            },
            SurfaceDef::Cylinder {
                origin: ob,
                axis: ab,
                radius: rb,
            },
        ) => {
            if (ra - rb).abs() > tol {
                return false;
            }
            let (Some(na), Some(nb)) = (aa.normalized(), ab.normalized()) else {
                return false;
            };
            if na.dot(nb).abs() < 1.0 - 1e-4 {
                return false;
            }
            let delta = *ob - *oa;
            (delta - na * delta.dot(na)).length() <= tol
        }
        (
            SurfaceDef::Plane {
                origin: oa,
                normal: na,
            },
            SurfaceDef::Plane {
                origin: ob,
                normal: nb,
            },
        ) => {
            let (Some(ua), Some(ub)) = (na.normalized(), nb.normalized()) else {
                return false;
            };
            ua.dot(ub).abs() >= 1.0 - 1e-4 && ((*ob - *oa).dot(ua)).abs() <= tol
        }
        (
            SurfaceDef::Sphere {
                centre: ca,
                radius: ra,
            },
            SurfaceDef::Sphere {
                centre: cb,
                radius: rb,
            },
        ) => (ra - rb).abs() <= tol && ca.distance(*cb) <= tol,
        (
            SurfaceDef::Cone {
                apex: aa,
                axis: axa,
                slope: sa,
            },
            SurfaceDef::Cone {
                apex: ab,
                axis: axb,
                slope: sb,
            },
        ) => {
            if (sa - sb).abs() > 1e-4 || aa.distance(*ab) > tol {
                return false;
            }
            let (Some(na), Some(nb)) = (axa.normalized(), axb.normalized()) else {
                return false;
            };
            na.dot(nb).abs() >= 1.0 - 1e-4
        }
        (
            SurfaceDef::Torus {
                centre: ca,
                axis: axa,
                major_radius: ma,
                minor_radius: mia,
            },
            SurfaceDef::Torus {
                centre: cb,
                axis: axb,
                major_radius: mb,
                minor_radius: mib,
            },
        ) => {
            if (ma - mb).abs() > tol || (mia - mib).abs() > tol || ca.distance(*cb) > tol {
                return false;
            }
            let (Some(na), Some(nb)) = (axa.normalized(), axb.normalized()) else {
                return false;
            };
            na.dot(nb).abs() >= 1.0 - 1e-4
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_kernel::{Limit, blend, extrude};
    use cadio_model::{Profile, Tolerance};

    fn make_box(width: f64, height: f64, depth: f64) -> Body {
        let profile = Profile::rectangle(width, height);
        extrude(
            &profile,
            Limit::offset(depth * 0.5),
            Limit::offset(depth * 0.5),
            Tolerance::default(),
        )
        .expect("extrude box")
    }

    #[test]
    fn typed_resolution_enforces_entity_category_between_faces_and_edges() {
        let body = make_box(10.0, 10.0, 10.0);
        let mut scope = BRepScope::default();
        scope.seed_body("box_1", &body);

        let face_id = body.shells[0].faces[0].id;
        let edge_id = body.edges[0].id;
        let vertex_id = body.vertices[0].id;

        // Matching category resolves deterministically.
        let (resolved_face, method_face) =
            scope.resolve_typed_entity("box_1", face_id, EntityCategory::Face, &body);
        assert_eq!(resolved_face, vec![face_id]);
        assert_eq!(method_face, RebindMethod::Lineage);

        let (resolved_edge, method_edge) =
            scope.resolve_typed_entity("box_1", edge_id, EntityCategory::Edge, &body);
        assert_eq!(resolved_edge, vec![edge_id]);
        assert_eq!(method_edge, RebindMethod::Lineage);

        // Cross-category queries must NEVER fall back onto a different cell dimension.
        let (wrong_face_as_edge, m1) =
            scope.resolve_typed_entity("box_1", face_id, EntityCategory::Edge, &body);
        assert!(wrong_face_as_edge.is_empty());
        assert_eq!(m1, RebindMethod::Unresolved);

        let (wrong_edge_as_face, m2) =
            scope.resolve_typed_entity("box_1", edge_id, EntityCategory::Face, &body);
        assert!(wrong_edge_as_face.is_empty());
        assert_eq!(m2, RebindMethod::Unresolved);

        let (wrong_vertex_as_edge, m3) =
            scope.resolve_typed_entity("box_1", vertex_id, EntityCategory::Edge, &body);
        assert!(wrong_vertex_as_edge.is_empty());
        assert_eq!(m3, RebindMethod::Unresolved);
    }

    #[test]
    fn prior_scope_fallback_resolves_across_parametric_rebuild() {
        let mut before = make_box(10.0, 10.0, 10.0);
        // Give one face and edge fresh ids without changing the box topology.
        let orig_face_id = EntityId::new(1001);
        let orig_edge_id = EntityId::new(1002);
        before.shells[0].faces[0].id = orig_face_id;
        let old_edge = before.edges[0].id;
        before.edges[0].id = orig_edge_id;
        for face in &mut before.shells[0].faces {
            for coedge in face.loops.iter_mut().flat_map(|ring| &mut ring.coedges) {
                if coedge.edge == old_edge {
                    coedge.edge = orig_edge_id;
                }
            }
        }
        let mut prior_scope = BRepScope::default();
        prior_scope.seed_body("box_1", &before);
        let after = make_box(12.0, 10.0, 10.0);
        let mut rebuilt_scope = BRepScope::default();
        rebuilt_scope.seed_prior_scope(&prior_scope);
        rebuilt_scope.record_rebuild_transition("box_1", &before, &after);

        let (faces, face_method) =
            rebuilt_scope.resolve_typed_entity("box_1", orig_face_id, EntityCategory::Face, &after);
        assert_eq!(faces, [after.shells[0].faces[0].id]);
        assert_eq!(face_method, RebindMethod::SignatureFallback);

        let (edges, edge_method) =
            rebuilt_scope.resolve_typed_entity("box_1", orig_edge_id, EntityCategory::Edge, &after);
        assert_eq!(edges, [after.edges[0].id]);
        assert_eq!(edge_method, RebindMethod::SignatureFallback);
    }

    #[test]
    fn derived_feature_linking_tracks_journalled_and_unjournalled_children() {
        let parent = make_box(10.0, 10.0, 10.0);
        let target_edge = parent.edges[0].id;
        let untouched_face = parent.shells[0].faces[0].id;
        let blend_res = blend::chamfer_edges(&parent, &[target_edge], 1.0, Tolerance::default())
            .expect("chamfer");

        let mut scope = BRepScope::default();
        scope.link_derived_feature(
            "parent_box",
            "chamfer_child",
            &parent,
            &blend_res.body,
            Some(&blend_res.journal),
        );

        let (faces, method) = scope.resolve_typed_entity(
            "chamfer_child",
            untouched_face,
            EntityCategory::Face,
            &blend_res.body,
        );
        assert!(!faces.is_empty());
        assert_eq!(method, RebindMethod::Lineage);

        // Removing the chamfer leaves two equally close faces. Neither inherits its identity.
        let rebuilt_child = make_box(10.0, 10.0, 10.0);
        let chamfer_only_face = blend_res.body.shells[0]
            .faces
            .iter()
            .find(|f| !rebuilt_child.shells[0].faces.iter().any(|rf| rf.id == f.id))
            .expect("chamfer-only face id")
            .id;
        scope.link_derived_feature(
            "chamfer_child",
            "mirror_child",
            &blend_res.body,
            &rebuilt_child,
            None,
        );
        let (fallback_faces, fallback_method) = scope.resolve_typed_entity(
            "mirror_child",
            chamfer_only_face,
            EntityCategory::Face,
            &rebuilt_child,
        );
        assert!(fallback_faces.is_empty());
        assert_eq!(fallback_method, RebindMethod::Unresolved);
    }

    #[test]
    fn bogus_and_explicitly_deleted_ids_remain_unresolved() {
        let before = make_box(10.0, 10.0, 10.0);
        let after = make_box(10.0, 10.0, 10.0);
        let deleted_face = before.shells[0].faces[0].id;

        let mut journal = TopologyJournal::default();
        journal.deleted(deleted_face);

        let mut scope = BRepScope::default();
        scope.seed_body("box_1", &before);
        scope.record_transition("box_1", &before, &after, Some(&journal));

        // Bogus ID (e.g. 999999) not in scope or live body MUST refuse as unresolved.
        let (bogus_res, bogus_method) = scope.resolve_typed_entity(
            "box_1",
            EntityId::new(999_999),
            EntityCategory::Face,
            &after,
        );
        assert!(bogus_res.is_empty());
        assert_eq!(bogus_method, RebindMethod::Unresolved);

        let (bogus_untyped, bogus_untyped_method) =
            scope.resolve_entity("box_1", EntityId::new(999_999), &after);
        assert!(bogus_untyped.is_empty());
        assert_eq!(bogus_untyped_method, "unresolved");

        // Explicitly deleted cell without replacement MUST NOT silently rebind.
        let (del_res, del_method) =
            scope.resolve_typed_entity("box_1", deleted_face, EntityCategory::Face, &after);
        assert!(del_res.is_empty());
        assert_eq!(del_method, RebindMethod::Unresolved);

        // When a prior-scope/rebuild seed applies, re-attachment is permitted.
        scope.record_rebuild_transition("box_1", &before, &after);
        let (rebuilt_res, rebuilt_method) =
            scope.resolve_typed_entity("box_1", deleted_face, EntityCategory::Face, &after);
        assert_eq!(rebuilt_res.len(), 1);
        assert_eq!(rebuilt_method, RebindMethod::SignatureFallback);
    }

    #[test]
    fn rebind_records_and_manual_equality_are_deterministic() {
        let body = make_box(10.0, 10.0, 10.0);
        let mut scope_a = BRepScope::default();
        let mut scope_b = BRepScope::default();

        scope_a.seed_body("box_1", &body);
        scope_b.seed_body("box_1", &body);
        assert_eq!(scope_a, scope_b);

        let rec = RebindRecord {
            consumer_feature: "fillet_1".to_owned(),
            target_feature: "box_1".to_owned(),
            origin_id: 42,
            resolved_ids: vec![1042],
            method: RebindMethod::SignatureFallback,
            category: EntityCategory::Edge,
        };
        scope_a.record_rebind(rec.clone());
        assert_ne!(scope_a, scope_b);
        assert_eq!(scope_a.rebinds(), std::slice::from_ref(&rec));

        scope_b.record_rebind(rec);
        assert_eq!(scope_a, scope_b);

        scope_a.clear_rebinds();
        assert!(scope_a.rebinds().is_empty());
        assert_ne!(scope_a, scope_b);
    }
}
