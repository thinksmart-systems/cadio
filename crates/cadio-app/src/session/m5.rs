//! Wave 24 M5 direct face modeling, feature recognition/defeaturing, and explicit B-Rep healing.

use std::collections::BTreeMap;

use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::recognition::{
    CircularHoleKind, FilletKind, defeature_chamfers, defeature_holes, defeature_pockets,
    recognize_features,
};
use cadio_model::commands::{
    DEFEATURE, DELETE_FACES, DefeatureMode, DefeatureParams, DeleteFacesParams, HEAL, HealParams,
    MOVE_FACES, MoveFacesParams, OFFSET_FACES, OffsetFacesParams, REPLACE_FACE, ReplaceFaceParams,
    validate_record,
};
use cadio_model::{Body, BodyKind, EntityId, Sense, Tolerance, Vector3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Feature, Session};

mod chamfer;
pub(super) use chamfer::Chamfer;
mod boundary;
mod replay;
use cadio_kernel::direct::FaceChange;
pub(super) use replay::{Cut, DirectEdit};

/// Summary entry for one recognized manufacturing feature returned by `observe.recognize_features`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecognizedFeatureEntry {
    /// Deterministic 0-based index matching `FeatureReport::features()` order.
    pub index: usize,
    /// Machine-readable feature kind (`hole_through`, `hole_blind`, `hole_counterbore`,
    /// `hole_stepped`, `circular_boss`, `fillet_concave`, `fillet_convex`, `chamfer`,
    /// `pocket`, `boss`).
    pub kind: String,
    /// Human-readable display label for the Inspector list.
    pub label: String,
    /// Persistent kernel face entity IDs belonging to this feature.
    pub faces: Vec<u64>,
    /// Persistent kernel support face entity IDs (for fillets and chamfers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub support_faces: Vec<u64>,
    /// Distinct cylindrical radii in ascending order (for circular holes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radii: Vec<f64>,
    /// Primary radius (for circular bosses and fillets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// Axial depth or pocket depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// Protrusion height (for bosses).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Chamfer strip width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Chamfer bevel angle in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle_rad: Option<f64>,
    /// Concise dimension summary for Inspector rows.
    pub summary: String,
}

/// Structured feature inventory returned by read-only `observe.recognize_features`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecognizedFeaturesInfo {
    /// Target feature identifier inspected.
    pub id: String,
    /// Total number of recognized features.
    pub total: usize,
    pub holes: usize,
    pub circular_bosses: usize,
    pub fillets: usize,
    pub chamfers: usize,
    pub pockets: usize,
    pub bosses: usize,
    /// Deterministic ordered feature entries matching `FeatureReport::features()`.
    pub features: Vec<RecognizedFeatureEntry>,
}

/// Per-rule Check -> Clean counts, surfaced so an operator can read what a heal pass found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HealRuleStatsSummary {
    /// Candidate entities the rule inspected.
    pub checked: usize,
    /// Defects the rule repaired.
    pub fixed: usize,
    /// Defects the rule could not repair within tolerance.
    pub remaining: usize,
}

/// Explicit B-Rep healing metrics and closure outcome returned by `doc.heal`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HealResult {
    /// Target feature identifier that was healed.
    pub id: String,
    pub sewn_edges: usize,
    pub collapsed_micro_edges: usize,
    pub resynced_pcurves: usize,
    pub flipped_faces: usize,
    pub max_tolerance_inflation: f64,
    pub notes: Vec<String>,
    /// Which rules ran, and what each of them checked, fixed and left behind.
    #[serde(default)]
    pub rule_stats: BTreeMap<String, HealRuleStatsSummary>,
    pub closed_after: bool,
}

/// Resolve a single face selector (matching live entity ID first, then persistent `BRepScope`
/// re-attachment, then 0-based face index) deterministically in body shell/face order.
pub(super) fn resolve_face_selector(
    body: &Body,
    selector: u64,
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<EntityId, String> {
    let all_faces: Vec<&cadio_model::Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect();
    if let Some(face) = brep_scope.edit_target(
        feature_id,
        EntityId::new(selector),
        super::brep_scope::EntityCategory::Face,
        body,
        consumer_feature,
        rebinds,
    )? {
        return Ok(face);
    }
    if let Ok(idx) = usize::try_from(selector)
        && let Some(face) = all_faces.get(idx)
    {
        return Ok(face.id);
    }
    Err(format!(
        "face selector {selector} does not match a face id or index ({} faces)",
        all_faces.len()
    ))
}

/// Resolve a single vertex selector (matching live entity ID first, then persistent `BRepScope`
/// re-attachment, then 0-based vertex index) deterministically in body vertex order.
pub(super) fn resolve_vertex_selector(
    body: &Body,
    selector: u64,
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<EntityId, String> {
    if let Some(vertex) = brep_scope.edit_target(
        feature_id,
        EntityId::new(selector),
        super::brep_scope::EntityCategory::Vertex,
        body,
        consumer_feature,
        rebinds,
    )? {
        return Ok(vertex);
    }
    if let Ok(idx) = usize::try_from(selector)
        && let Some(vertex) = body.vertices.get(idx)
    {
        return Ok(vertex.id);
    }
    Err(format!(
        "vertex selector {selector} does not match a vertex id or index ({} vertices)",
        body.vertices.len()
    ))
}

/// Resolve a single edge selector (matching live entity ID first, then persistent `BRepScope`
/// re-attachment, then 0-based edge index) deterministically in body edge order.
pub(super) fn resolve_edge_selector(
    body: &Body,
    selector: u64,
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<EntityId, String> {
    if let Some(edge) = brep_scope.edit_target(
        feature_id,
        EntityId::new(selector),
        super::brep_scope::EntityCategory::Edge,
        body,
        consumer_feature,
        rebinds,
    )? {
        return Ok(edge);
    }
    if let Ok(idx) = usize::try_from(selector)
        && let Some(edge) = body.edges.get(idx)
    {
        return Ok(edge.id);
    }
    Err(format!(
        "edge selector {selector} does not match an edge id or index ({} edges)",
        body.edges.len()
    ))
}

/// Resolve a non-empty list of face selectors deterministically, deduplicating in order.
pub(super) fn resolve_face_selectors(
    body: &Body,
    selectors: &[u64],
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<Vec<EntityId>, String> {
    if selectors.is_empty() {
        return Err("no faces selected".to_owned());
    }
    let mut resolved = Vec::with_capacity(selectors.len());
    for &selector in selectors {
        let fid = resolve_face_selector(
            body,
            selector,
            brep_scope,
            feature_id,
            consumer_feature,
            rebinds,
        )?;
        if !resolved.contains(&fid) {
            resolved.push(fid);
        }
    }
    Ok(resolved)
}

fn edge_use_counts(body: &Body) -> (usize, usize) {
    let mut forward: BTreeMap<u64, usize> = BTreeMap::new();
    let mut reversed: BTreeMap<u64, usize> = BTreeMap::new();
    for face in body.shells.iter().flat_map(|shell| shell.faces.iter()) {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                match coedge.sense {
                    Sense::Forward => *forward.entry(coedge.edge.value()).or_default() += 1,
                    Sense::Reversed => *reversed.entry(coedge.edge.value()).or_default() += 1,
                }
            }
        }
    }
    let mut open_edges = 0usize;
    let mut non_manifold = 0usize;
    for edge in &body.edges {
        let f = forward.get(&edge.id.value()).copied().unwrap_or(0);
        let r = reversed.get(&edge.id.value()).copied().unwrap_or(0);
        let total = f + r;
        if total <= 1 {
            open_edges += 1;
        } else if !(total == 2 && f == 1 && r == 1) {
            non_manifold += 1;
        }
    }
    (open_edges, non_manifold)
}

/// Count unpaired or unused boundary edges on a B-Rep body without modifying geometry.
pub fn body_open_edges(body: &Body) -> usize {
    if body.kind == BodyKind::Wire {
        return 0;
    }
    edge_use_counts(body).0
}

/// Check whether `body` has closed manifold edge pairing and passes structural validation.
pub fn body_is_closed(body: &Body) -> bool {
    if body.kind == BodyKind::Wire || body.edges.is_empty() || body.shells.is_empty() {
        return false;
    }
    let (open_edges, non_manifold) = edge_use_counts(body);
    open_edges == 0 && non_manifold == 0 && cadio_kernel::validate::validate(body).is_ok()
}

fn ids_to_u64(ids: &[EntityId]) -> Vec<u64> {
    ids.iter().map(|id| id.value()).collect()
}

fn format_radii_summary(radii: &[f64]) -> String {
    match radii {
        [] => String::new(),
        [r] => format!("R={r:.2}"),
        many => many
            .iter()
            .map(|r| format!("{r:.2}"))
            .collect::<Vec<_>>()
            .join("/"),
    }
}

impl Feature {
    fn has_round(&self) -> bool {
        self.fillet.is_some() || self.top_fillet.is_some() || self.four_edge.is_some()
    }

    fn update_after_edit(&mut self, size: f32, name: Option<&str>) {
        self.size = size;
        if let Some(name) = name.map(str::trim).filter(|s| !s.is_empty()) {
            self.name = name.to_owned();
        }
    }
}

impl Session {
    fn resolve_target_body_id(&self, id: Option<&str>, verb: &str) -> Result<String, String> {
        if let Some(explicit) = id.map(str::trim).filter(|s| !s.is_empty()) {
            return Ok(self.resolve_feature_alias(explicit).to_owned());
        }
        if let Some(selected) = self.selected_feature_id()
            && self
                .document
                .features
                .iter()
                .any(|f| f.id == selected && !f.suppressed && f.body.is_some())
        {
            return Ok(selected.to_owned());
        }
        self.computed_features()
            .iter()
            .rev()
            .find(|f| !f.suppressed && f.body.is_some())
            .map(|f| f.id.clone())
            .ok_or_else(|| format!("no solid body available to {verb}"))
    }

    pub(super) fn apply_body_edit(
        &mut self,
        index: usize,
        body: Body,
        name: Option<&str>,
        journal: Option<&cadio_model::TopologyJournal>,
    ) -> Result<Feature, String> {
        self.commit_direct_edit(index, body, name, journal, None)
    }

    fn commit_direct_edit(
        &mut self,
        index: usize,
        body: Body,
        name: Option<&str>,
        journal: Option<&cadio_model::TopologyJournal>,
        change: Option<(&[EntityId], FaceChange)>,
    ) -> Result<Feature, String> {
        let feature = &self.document.features[index];
        let decorated = feature.has_round();
        let edit = if let Some(recipe) = feature.recipe.as_ref().filter(|r| r.is_boolean())
            && (change.is_some() || decorated || feature.body.as_deref() != Some(&body))
        {
            let params = super::boolean_params(recipe)?;
            let tracked = if !decorated
                && matches!(params.operation.as_str(), "difference" | "removal")
                && let Some((faces, change)) = change
                && let Some(cut) = Cut::new(self, &params)
                && let Some(current) = feature.body.as_deref()
            {
                DirectEdit::capture(&cut, current, &recipe.direct_edits, faces, change)
            } else {
                None
            };
            Some(tracked.unwrap_or(DirectEdit::Untracked))
        } else if feature.recipe.as_ref().is_some_and(|r| {
            !r.direct_edits.contains(&DirectEdit::Untracked)
                && Self::known_params(&r.command).is_some()
        }) && (decorated || feature.body.as_deref() != Some(&body))
        {
            Some(DirectEdit::Untracked)
        } else {
            None
        };
        let next_size = Self::body_extent(&body) as f32;
        self.commit_body_edit(index, body, journal, |feature| {
            if let (Some(edit), Some(recipe)) = (edit, &mut feature.recipe) {
                recipe.direct_edits.push(edit);
            }
            feature.update_after_edit(next_size, name);
            feature.fillet = None;
            feature.top_fillet = None;
            feature.four_edge = None;
        })
    }

    /// Push or pull selected faces along their outward surface normals in one undoable step.
    pub fn offset_faces_feature(&mut self, params: &OffsetFacesParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(OFFSET_FACES, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "offset faces")?;
        let mut rebinds = Vec::new();
        let face_ids = resolve_face_selectors(
            &body,
            &params.faces,
            &self.brep_scope,
            &params.id,
            OFFSET_FACES,
            &mut rebinds,
        )?;
        let updated = self.edit_faces(
            index,
            &body,
            &face_ids,
            FaceChange::Offset(params.distance),
            params.name.as_deref(),
        )?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Rigidly translate selected faces in 3D in one undoable step.
    pub fn move_faces_feature(&mut self, params: &MoveFacesParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(MOVE_FACES, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "move faces")?;
        let mut rebinds = Vec::new();
        let face_ids = resolve_face_selectors(
            &body,
            &params.faces,
            &self.brep_scope,
            &params.id,
            MOVE_FACES,
            &mut rebinds,
        )?;
        let translation = Vector3::new(
            params.translation[0],
            params.translation[1],
            params.translation[2],
        );
        let updated = self.edit_faces(
            index,
            &body,
            &face_ids,
            FaceChange::Move(translation),
            params.name.as_deref(),
        )?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Replace a single face's carrier surface and orientation in one undoable step.
    pub fn replace_face_feature(&mut self, params: &ReplaceFaceParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(REPLACE_FACE, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "replace face")?;
        let mut rebinds = Vec::new();
        let face_id = resolve_face_selector(
            &body,
            params.face,
            &self.brep_scope,
            &params.id,
            REPLACE_FACE,
            &mut rebinds,
        )?;
        let surface = params.surface.to_surface_def()?;
        let name = params.name.as_deref();
        let updated = if let Some(change) =
            FaceChange::parallel_replacement(&body, face_id, &surface, params.sense)
        {
            self.edit_faces(index, &body, &[face_id], change, name)?
        } else {
            let (next_body, journal) = cadio_kernel::direct::replace_face_journalled(
                &body,
                face_id,
                surface,
                params.sense,
            )
            .map_err(|error| error.to_string())?;
            self.apply_body_edit(index, next_body, name, Some(&journal))?
        };
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Delete selected faces and close the resulting boundary gap in one undoable step.
    pub fn delete_faces_feature(&mut self, params: &DeleteFacesParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(DELETE_FACES, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "delete faces")?;
        let mut rebinds = Vec::new();
        let face_ids = resolve_face_selectors(
            &body,
            &params.faces,
            &self.brep_scope,
            &params.id,
            DELETE_FACES,
            &mut rebinds,
        )?;
        let (next_body, journal) = cadio_kernel::direct::delete_faces_journalled(&body, &face_ids)
            .map_err(|error| error.to_string())?;
        let updated =
            self.apply_body_edit(index, next_body, params.name.as_deref(), Some(&journal))?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Read-only boundary feature recognition returning deterministic `FeatureReport` inventory.
    pub fn recognize_features_report(
        &self,
        id: Option<&str>,
        linear_tolerance: Option<f64>,
        angular_tolerance: Option<f64>,
    ) -> Result<RecognizedFeaturesInfo, String> {
        let target_id = self.resolve_target_body_id(id, "recognize features")?;
        let (_, body) = self.feature_body_index(&target_id, "recognize features")?;
        let mut tolerance: Tolerance = body.tolerance;
        if let Some(linear) = linear_tolerance
            && !tolerance.set_linear(linear)
        {
            return Err(format!(
                "`linear_tolerance` is {linear}; recognition tolerance must be finite and positive"
            ));
        }
        if let Some(angular) = angular_tolerance
            && !tolerance.set_angular(angular)
        {
            return Err(format!(
                "`angular_tolerance` is {angular}; recognition angular tolerance must be finite and positive"
            ));
        }

        let report = recognize_features(&body, tolerance).map_err(|error| error.to_string())?;
        let mut entries = Vec::with_capacity(report.feature_count());

        for hole in &report.holes {
            let (kind, label) = match hole.kind {
                CircularHoleKind::Through => ("hole_through", "Through Hole"),
                CircularHoleKind::Blind => ("hole_blind", "Blind Hole"),
                CircularHoleKind::Counterbore => ("hole_counterbore", "Counterbore Hole"),
                CircularHoleKind::Stepped => ("hole_stepped", "Stepped Hole"),
            };
            let idx = entries.len();
            let radii_text = format_radii_summary(&hole.radii);
            let summary = if radii_text.is_empty() {
                format!("D={:.2}", hole.depth)
            } else {
                format!("{radii_text} · D={:.2}", hole.depth)
            };
            entries.push(RecognizedFeatureEntry {
                index: idx,
                kind: kind.to_owned(),
                label: label.to_owned(),
                faces: ids_to_u64(&hole.all_faces),
                support_faces: Vec::new(),
                radii: hole.radii.clone(),
                radius: hole.radius(),
                depth: Some(hole.depth),
                height: None,
                width: None,
                angle_rad: None,
                summary,
            });
        }

        for boss in &report.circular_bosses {
            let idx = entries.len();
            entries.push(RecognizedFeatureEntry {
                index: idx,
                kind: "circular_boss".to_owned(),
                label: "Circular Boss".to_owned(),
                faces: ids_to_u64(&boss.all_faces),
                support_faces: Vec::new(),
                radii: Vec::new(),
                radius: Some(boss.radius),
                depth: None,
                height: Some(boss.height),
                width: None,
                angle_rad: None,
                summary: format!("R={:.2} · H={:.2}", boss.radius, boss.height),
            });
        }

        for fillet in &report.fillets {
            let (kind, label) = match fillet.kind {
                FilletKind::Concave => ("fillet_concave", "Concave Fillet"),
                FilletKind::Convex => ("fillet_convex", "Convex Fillet"),
            };
            let idx = entries.len();
            entries.push(RecognizedFeatureEntry {
                index: idx,
                kind: kind.to_owned(),
                label: label.to_owned(),
                faces: ids_to_u64(&fillet.faces),
                support_faces: ids_to_u64(&fillet.support_faces),
                radii: Vec::new(),
                radius: Some(fillet.radius),
                depth: None,
                height: None,
                width: None,
                angle_rad: None,
                summary: format!("R={:.2}", fillet.radius),
            });
        }

        for chamfer in &report.chamfers {
            let idx = entries.len();
            entries.push(RecognizedFeatureEntry {
                index: idx,
                kind: "chamfer".to_owned(),
                label: "Chamfer".to_owned(),
                faces: ids_to_u64(&chamfer.faces),
                support_faces: ids_to_u64(&chamfer.support_faces),
                radii: Vec::new(),
                radius: None,
                depth: None,
                height: None,
                width: Some(chamfer.width),
                angle_rad: Some(chamfer.angle_rad),
                summary: format!(
                    "W={:.2} · {:.1}°",
                    chamfer.width,
                    chamfer.angle_rad.to_degrees()
                ),
            });
        }

        for pocket in &report.pockets {
            let idx = entries.len();
            entries.push(RecognizedFeatureEntry {
                index: idx,
                kind: "pocket".to_owned(),
                label: "Pocket".to_owned(),
                faces: ids_to_u64(&pocket.all_faces),
                support_faces: Vec::new(),
                radii: Vec::new(),
                radius: None,
                depth: Some(pocket.depth),
                height: None,
                width: None,
                angle_rad: None,
                summary: format!("D={:.2}", pocket.depth),
            });
        }

        for boss in &report.bosses {
            let idx = entries.len();
            entries.push(RecognizedFeatureEntry {
                index: idx,
                kind: "boss".to_owned(),
                label: "Boss".to_owned(),
                faces: ids_to_u64(&boss.all_faces),
                support_faces: Vec::new(),
                radii: Vec::new(),
                radius: None,
                depth: None,
                height: Some(boss.height),
                width: None,
                angle_rad: None,
                summary: format!("H={:.2}", boss.height),
            });
        }

        Ok(RecognizedFeaturesInfo {
            id: target_id,
            total: report.feature_count(),
            holes: report.holes.len(),
            circular_bosses: report.circular_bosses.len(),
            fillets: report.fillets.len(),
            chamfers: report.chamfers.len(),
            pockets: report.pockets.len(),
            bosses: report.bosses.len(),
            features: entries,
        })
    }

    /// Remove recognized features or explicit faces from a solid in one undoable step.
    pub fn defeature_feature(&mut self, params: &DefeatureParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(DEFEATURE, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "defeature")?;
        let mut tolerance = body.tolerance;
        if let Some(linear) = params.linear_tolerance
            && !tolerance.set_linear(linear)
        {
            return Err(format!(
                "`linear_tolerance` is {linear}; defeature tolerance must be finite and positive"
            ));
        }
        if let Some(angular) = params.angular_tolerance
            && !tolerance.set_angular(angular)
        {
            return Err(format!(
                "`angular_tolerance` is {angular}; defeature angular tolerance must be finite and positive"
            ));
        }
        let mut rebinds = Vec::new();
        let (next_body, journal) = match params.mode {
            DefeatureMode::Holes => {
                let next = defeature_holes(&body, tolerance).map_err(|error| error.to_string())?;
                (next, None)
            }
            DefeatureMode::Chamfers => {
                let next =
                    defeature_chamfers(&body, tolerance).map_err(|error| error.to_string())?;
                (next, None)
            }
            DefeatureMode::Pockets => {
                let next =
                    defeature_pockets(&body, tolerance).map_err(|error| error.to_string())?;
                (next, None)
            }
            DefeatureMode::Faces => {
                let face_ids = resolve_face_selectors(
                    &body,
                    &params.faces,
                    &self.brep_scope,
                    &params.id,
                    DEFEATURE,
                    &mut rebinds,
                )?;
                let (next, journal) =
                    cadio_kernel::direct::delete_faces_journalled(&body, &face_ids)
                        .map_err(|error| error.to_string())?;
                (next, Some(journal))
            }
        };
        let updated =
            self.apply_body_edit(index, next_body, params.name.as_deref(), journal.as_ref())?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Explicitly repair B-Rep topology on a feature under tolerance bounds in one undoable step.
    pub fn heal_feature(&mut self, params: &HealParams) -> Result<HealResult, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(HEAL, &params_value)?;
        let resolved_id = self.resolve_feature_alias(&params.id).to_owned();
        let (index, body) = self.feature_body_index(&resolved_id, "heal")?;
        // A preset states the whole repair; a parameter the record states itself overrides it.
        // The record's own defaults state nothing, so they are compared against to tell the two
        // apart — a value equal to the default is the default, not a decision.
        let defaults = HealParams::default();
        let mut options = match params.preset.as_deref() {
            Some("industrial") => HealOptions::industrial(),
            _ => HealOptions::default(),
        };
        if params.sew_tolerance != defaults.sew_tolerance {
            options.sew_tolerance = params.sew_tolerance;
        }
        if params.min_edge_length != defaults.min_edge_length {
            options.min_edge_length = params.min_edge_length;
        }
        if !params.resync_pcurves {
            options.resync_pcurves = false;
        }
        if !params.fix_orientation {
            options.fix_orientation = false;
        }
        let (healed, report) = heal_body(&body, options).map_err(|error| error.to_string())?;
        let closed_after = body_is_closed(&healed);
        self.apply_body_edit(index, healed, params.name.as_deref(), Some(&report.journal))?;
        Ok(HealResult {
            id: resolved_id,
            sewn_edges: report.sewn_edges,
            collapsed_micro_edges: report.collapsed_micro_edges,
            resynced_pcurves: report.resynced_pcurves,
            flipped_faces: report.flipped_faces,
            max_tolerance_inflation: report.max_tolerance_inflation,
            notes: report.notes,
            rule_stats: report
                .rule_stats
                .into_iter()
                .map(|(rule, stats)| {
                    (
                        rule,
                        HealRuleStatsSummary {
                            checked: stats.checked,
                            fixed: stats.fixed,
                            remaining: stats.remaining,
                        },
                    )
                })
                .collect(),
            closed_after,
        })
    }
}
