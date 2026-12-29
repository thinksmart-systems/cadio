//! Session operations for Semantic MBD/PMI (`doc.add_datum_feature`, `doc.add_fcf`,
//! read-only `observe.pmi_validate`), 2D sheet PMI projection, and 2D DXF/SVG Drawing
//! Import (`doc.import_drawing`).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cadio_kernel::hlr::{
    ProjectedCurve2D, ResolvedAnnotation, ResolvedCallout, ResolvedCurve, ResolvedDatum,
    ResolvedSheet, ResolvedView, TitleBlock,
};
use cadio_kernel::pmi::{
    PmiDatumEvaluation, PmiFrameEvaluation, PmiFrameStatus, PmiValidationReport, PmiViolation,
    PmiViolationKind, ProjectedViewPmi, SheetViewPmiInput, ViewSheetTransform,
    project_pmi_to_sheet, project_pmi_to_view, resolve_pmi_anchor, validate_pmi_with_unit_scale,
};
use cadio_model::commands::{
    AddDatumFeatureParams, AddFcfParams, ImportDrawingParams, ObservePmiValidateParams,
};
use cadio_model::drawing::{
    AnnotationGeometry, DetailCrop, DrawingSheet, DrawingViewSpec, LinetypeSemantic, ToleranceSpec,
};
use cadio_model::{
    Body, DatumFeature, DatumGeometryKind, DatumRefEntry, DrawingImportReport, ImportedCurve2D,
    ImportedDrawingContent, ImportedDrawingFormat, ImportedTitleBlock, PmiAnchor, PmiModel,
    PmiStandard, SemanticFeatureControlFrame, SemanticGdtKind, Tolerance,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Session;

/// Schema-bearing violation kind mirror for `observe.pmi_validate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PmiViolationKindInfo {
    ForbiddenDatumOnFormTolerance,
    InvalidMaterialModifier,
    ModifierRequiresFeatureOfSize,
    UnknownDatumReference,
    MissingRequiredDatum,
    IncompatibleTargetGeometry,
    DanglingAnchor,
    DuplicateDatumLabel,
    InvalidDatumGeometry,
    ToleranceExceeded,
    UnsupportedEvaluation,
    InvalidDefinition,
}

impl From<PmiViolationKind> for PmiViolationKindInfo {
    fn from(kind: PmiViolationKind) -> Self {
        match kind {
            PmiViolationKind::ForbiddenDatumOnFormTolerance => Self::ForbiddenDatumOnFormTolerance,
            PmiViolationKind::InvalidMaterialModifier => Self::InvalidMaterialModifier,
            PmiViolationKind::ModifierRequiresFeatureOfSize => Self::ModifierRequiresFeatureOfSize,
            PmiViolationKind::UnknownDatumReference => Self::UnknownDatumReference,
            PmiViolationKind::MissingRequiredDatum => Self::MissingRequiredDatum,
            PmiViolationKind::IncompatibleTargetGeometry => Self::IncompatibleTargetGeometry,
            PmiViolationKind::DanglingAnchor => Self::DanglingAnchor,
            PmiViolationKind::DuplicateDatumLabel => Self::DuplicateDatumLabel,
            PmiViolationKind::InvalidDatumGeometry => Self::InvalidDatumGeometry,
            PmiViolationKind::ToleranceExceeded => Self::ToleranceExceeded,
            PmiViolationKind::UnsupportedEvaluation => Self::UnsupportedEvaluation,
            PmiViolationKind::InvalidDefinition => Self::InvalidDefinition,
        }
    }
}

/// One typed PMI validation diagnostic returned by `observe.pmi_validate`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PmiViolationInfo {
    pub entity_id: String,
    pub kind: PmiViolationKindInfo,
    pub message: String,
}

impl From<PmiViolation> for PmiViolationInfo {
    fn from(v: PmiViolation) -> Self {
        Self {
            entity_id: v.entity_id,
            kind: v.kind.into(),
            message: v.message,
        }
    }
}

/// Evaluation status mirror for one feature control frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PmiFrameStatusInfo {
    Valid,
    OutOfTolerance,
    Unsupported,
    Invalid,
}

impl From<PmiFrameStatus> for PmiFrameStatusInfo {
    fn from(s: PmiFrameStatus) -> Self {
        match s {
            PmiFrameStatus::Valid => Self::Valid,
            PmiFrameStatus::OutOfTolerance => Self::OutOfTolerance,
            PmiFrameStatus::Unsupported => Self::Unsupported,
            PmiFrameStatus::Invalid => Self::Invalid,
        }
    }
}

/// Live evaluation result for one datum feature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PmiDatumEvaluationInfo {
    pub datum_id: String,
    pub label: char,
    pub datum_kind: DatumGeometryKind,
    pub resolved_face_id: Option<u64>,
    pub valid: bool,
    pub violations: Vec<PmiViolationInfo>,
}

impl From<PmiDatumEvaluation> for PmiDatumEvaluationInfo {
    fn from(d: PmiDatumEvaluation) -> Self {
        Self {
            datum_id: d.datum_id,
            label: d.label,
            datum_kind: d.datum_kind,
            resolved_face_id: d.resolved_face_id,
            valid: d.valid,
            violations: d.violations.into_iter().map(Into::into).collect(),
        }
    }
}

/// Live evaluation result for one semantic feature control frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PmiFrameEvaluationInfo {
    pub frame_id: String,
    pub standard: PmiStandard,
    pub characteristic: SemanticGdtKind,
    pub status: PmiFrameStatusInfo,
    pub tolerance_mm: f64,
    pub measured_deviation_mm: Option<f64>,
    pub target_face_id: Option<u64>,
    pub violations: Vec<PmiViolationInfo>,
}

impl From<PmiFrameEvaluation> for PmiFrameEvaluationInfo {
    fn from(f: PmiFrameEvaluation) -> Self {
        Self {
            frame_id: f.frame_id,
            standard: f.standard,
            characteristic: f.characteristic,
            status: f.status.into(),
            tolerance_mm: f.tolerance_mm,
            measured_deviation_mm: f.measured_deviation_mm,
            target_face_id: f.target_face_id,
            violations: f.violations.into_iter().map(Into::into).collect(),
        }
    }
}

/// Complete typed validation report returned by read-only `observe.pmi_validate`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PmiValidationReportInfo {
    pub valid: bool,
    pub datums: Vec<PmiDatumEvaluationInfo>,
    pub frames: Vec<PmiFrameEvaluationInfo>,
    pub violations: Vec<PmiViolationInfo>,
}

impl From<PmiValidationReport> for PmiValidationReportInfo {
    fn from(r: PmiValidationReport) -> Self {
        Self {
            valid: r.valid,
            datums: r.datums.into_iter().map(Into::into).collect(),
            frames: r.frames.into_iter().map(Into::into).collect(),
            violations: r.violations.into_iter().map(Into::into).collect(),
        }
    }
}

/// Typed result returned by `doc.import_drawing`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportDrawingResult {
    /// Name of the created or updated [`cadio_model::DrawingSheet`] in the document.
    pub sheet: String,
    /// Source file path imported.
    pub path: String,
    /// Detected 2D drawing format (`dxf_r12`, `dxf_r2010`, or `svg11`).
    pub format: ImportedDrawingFormat,
    /// Sheet trim width and height in millimetres.
    pub size_mm: [f64; 2],
    /// Number of preserved layers in the imported sheet.
    pub layer_count: usize,
    /// Number of preserved 2D geometric entities.
    pub entity_count: usize,
    /// Number of preserved 2D dimensions.
    pub dimension_count: usize,
    /// Number of preserved 2D callouts / leaders.
    pub callout_count: usize,
    /// Extracted title-block metadata.
    pub title_block: ImportedTitleBlock,
    /// Explicit per-entity preservation, approximation, and unmapped-entity provenance report.
    pub report: DrawingImportReport,
}

impl Session {
    /// Active document's semantic MBD/PMI model (datums + feature control frames).
    pub fn pmi_model(&self) -> &PmiModel {
        &self.document.pmi
    }

    /// Prepare semantic MBD/PMI recovered from an imported STEP AP242 part before mutating
    /// document state:
    /// - disambiguates colliding datum/frame IDs (keeping `external_*` provenance sets in sync),
    /// - remaps colliding incoming datum letters to unused `A..=Z` letters together with every
    ///   incoming frame's datum reference frame (`datum_frame`), and
    /// - refuses cleanly before `checkpoint()`/`push_feature()` if all 26 datum letters are
    ///   already in use so an import never partially mutates the document.
    pub(super) fn prepare_imported_step_pmi(
        &self,
        mut imported: cadio_exchange::ImportedStepPmi,
    ) -> Result<cadio_exchange::ImportedStepPmi, String> {
        let existing_datum_ids: BTreeSet<String> = self
            .document
            .pmi
            .datums
            .iter()
            .map(|d| d.id.clone())
            .collect();
        let existing_frame_ids: BTreeSet<String> = self
            .document
            .pmi
            .frames
            .iter()
            .map(|f| f.id.clone())
            .collect();
        let mut reserved_datum_ids = existing_datum_ids.clone();
        reserved_datum_ids.extend(imported.pmi.datums.iter().map(|d| d.id.clone()));
        let mut reserved_frame_ids = existing_frame_ids.clone();
        reserved_frame_ids.extend(imported.pmi.frames.iter().map(|f| f.id.clone()));
        let existing_labels: BTreeSet<char> =
            self.document.pmi.datums.iter().map(|d| d.label).collect();

        // Validate that the incoming STEP file does not itself contain duplicate datum labels,
        // and reserve non-colliding incoming labels first so remapping is minimal and deterministic.
        let mut incoming_seen = BTreeSet::new();
        let mut reserved_labels = existing_labels.clone();
        for datum in &imported.pmi.datums {
            if !incoming_seen.insert(datum.label) {
                return Err(format!(
                    "cannot import STEP semantic PMI: duplicate datum label `{}` in source STEP",
                    datum.label
                ));
            }
            if !existing_labels.contains(&datum.label) {
                reserved_labels.insert(datum.label);
            }
        }

        // Prefer standard ISO/ASME letters (skipping I, O, Q), then fall back to I/O/Q if needed.
        let candidate_letters = ('A'..='Z')
            .filter(|c| !matches!(c, 'I' | 'O' | 'Q'))
            .chain(['I', 'O', 'Q']);

        let mut label_remap: BTreeMap<char, char> = BTreeMap::new();
        let mut seen_datum_ids = existing_datum_ids;
        let mut new_external_datum_ids = BTreeSet::new();
        for datum in &mut imported.pmi.datums {
            if existing_labels.contains(&datum.label) {
                let Some(next_label) = candidate_letters
                    .clone()
                    .find(|c| !reserved_labels.contains(c))
                else {
                    return Err(
                        "cannot import STEP semantic PMI: all 26 datum letters (A-Z) are already \
                         in use in this document"
                            .to_owned(),
                    );
                };
                reserved_labels.insert(next_label);
                label_remap.insert(datum.label, next_label);
                datum.label = next_label;
            }
            let old_id = datum.id.clone();
            let was_external = imported.external_datum_ids.contains(&old_id);
            if !seen_datum_ids.insert(old_id.clone()) {
                let mut n = 2usize;
                loop {
                    let candidate = format!("{old_id}_{n}");
                    if reserved_datum_ids.insert(candidate.clone()) {
                        seen_datum_ids.insert(candidate.clone());
                        datum.id = candidate;
                        break;
                    }
                    n += 1;
                }
            }
            if was_external {
                new_external_datum_ids.insert(datum.id.clone());
            }
        }
        imported.external_datum_ids = new_external_datum_ids;

        let mut seen_frame_ids = existing_frame_ids;
        let mut new_external_frame_ids = BTreeSet::new();
        for frame in &mut imported.pmi.frames {
            for entry in &mut frame.datum_frame {
                if let Some(&mapped) = label_remap.get(&entry.label) {
                    entry.label = mapped;
                }
            }
            let old_id = frame.id.clone();
            let was_external = imported.external_frame_ids.contains(&old_id);
            if !seen_frame_ids.insert(old_id.clone()) {
                let mut n = 2usize;
                loop {
                    let candidate = format!("{old_id}_{n}");
                    if reserved_frame_ids.insert(candidate.clone()) {
                        seen_frame_ids.insert(candidate.clone());
                        frame.id = candidate;
                        break;
                    }
                    n += 1;
                }
            }
            if was_external {
                new_external_frame_ids.insert(frame.id.clone());
            }
        }
        imported.external_frame_ids = new_external_frame_ids;

        Ok(imported)
    }

    /// Append already-prepared and body-rebound STEP AP242 semantic PMI into the active document.
    ///
    /// Callers must call [`Self::checkpoint`] beforehand so `doc.undo` removes both the imported
    /// body and its restored PMI atomically.
    pub(super) fn apply_imported_step_pmi(&mut self, pmi: PmiModel) {
        self.document.pmi.datums.extend(pmi.datums);
        self.document.pmi.frames.extend(pmi.frames);
    }

    /// Subset of the active document's semantic MBD/PMI scoped to a single body `body_id`
    /// (frames targeting `body_id`, plus datums anchored on `body_id` or referenced by those frames).
    pub fn pmi_model_for_body(&self, body_id: &str) -> PmiModel {
        let resolved = self.resolve_feature_alias(body_id);
        let frames: Vec<SemanticFeatureControlFrame> = self
            .document
            .pmi
            .frames
            .iter()
            .filter(|f| f.target.body_id == body_id || f.target.body_id == resolved)
            .cloned()
            .collect();
        let datums: Vec<DatumFeature> = self
            .document
            .pmi
            .datums
            .iter()
            .filter(|d| {
                d.anchor.body_id == body_id
                    || d.anchor.body_id == resolved
                    || frames
                        .iter()
                        .any(|f| f.datum_frame.iter().any(|r| r.label == d.label))
            })
            .cloned()
            .collect();
        PmiModel { datums, frames }
    }

    /// Live active bodies with their feature/occurrence placements applied.
    fn placed_pmi_bodies(&self) -> Vec<(String, Cow<'_, Body>)> {
        self.computed_features()
            .iter()
            .filter(|f| !f.suppressed)
            .filter_map(|f| {
                let placed = super::links::placed_body(self, f, |feat| feat.placement)?;
                Some((
                    f.id.clone(),
                    placed.placement.apply_body(placed.body.as_ref()),
                ))
            })
            .collect()
    }

    fn allocate_datum_id(&self, explicit: Option<&str>, label: char) -> String {
        if let Some(id) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            return id.to_owned();
        }
        if let Some(expected) = self
            .expected_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return expected.to_owned();
        }
        let base = format!("datum_{}", label.to_ascii_lowercase());
        if !self.document.pmi.datums.iter().any(|d| d.id == base) {
            return base;
        }
        let mut n = 2usize;
        loop {
            let candidate = format!("datum_{}_{n}", label.to_ascii_lowercase());
            if !self.document.pmi.datums.iter().any(|d| d.id == candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    fn allocate_fcf_id(&self, explicit: Option<&str>) -> String {
        if let Some(id) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            return id.to_owned();
        }
        if let Some(expected) = self
            .expected_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return expected.to_owned();
        }
        let mut n = 1usize;
        loop {
            let candidate = format!("fcf_{n}");
            if !self.document.pmi.frames.iter().any(|f| f.id == candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Attach a semantic [`DatumFeature`] to a live B-Rep body in the session.
    pub fn add_datum_feature(
        &mut self,
        params: &AddDatumFeatureParams,
    ) -> Result<DatumFeature, String> {
        params.validate()?;
        let body_id = self.resolve_pmi_body_id(&params.body_id)?;
        let label = params.label.trim().chars().next().ok_or_else(|| {
            "datum label must be a single uppercase ASCII letter A..=Z".to_owned()
        })?;
        let id = self.allocate_datum_id(params.id.as_deref(), label);

        if self.document.pmi.datums.iter().any(|d| d.id == id) {
            return Err(format!("datum feature `{id}` already exists"));
        }
        if self.document.pmi.datums.iter().any(|d| d.label == label) {
            return Err(format!("datum label `{label}` is already declared"));
        }

        let datum = DatumFeature {
            id,
            label,
            anchor: PmiAnchor {
                body_id,
                face_id: params.face_id,
                anchor_id: params.anchor_id.clone(),
                selector: params.selector.clone(),
            },
            datum_kind: params.datum_kind,
        };
        datum.validate().map_err(|err| err.to_string())?;
        self.verify_live_pmi_anchor(&datum.anchor)?;

        self.expected_id = None;
        self.checkpoint();
        self.document.pmi.datums.push(datum.clone());
        self.revision += 1;
        self.dirty = true;
        Ok(datum)
    }

    /// Attach a semantic [`SemanticFeatureControlFrame`] to a live B-Rep body in the session.
    pub fn add_fcf(
        &mut self,
        params: &AddFcfParams,
    ) -> Result<SemanticFeatureControlFrame, String> {
        params.validate()?;
        let body_id = self.resolve_pmi_body_id(&params.body_id)?;
        let id = self.allocate_fcf_id(params.id.as_deref());

        if self.document.pmi.frames.iter().any(|f| f.id == id) {
            return Err(format!("feature control frame `{id}` already exists"));
        }

        let mut datum_frame = Vec::with_capacity(params.datum_frame.len());
        for entry in &params.datum_frame {
            let lbl = entry
                .label
                .trim()
                .chars()
                .next()
                .ok_or_else(|| "datum reference label must be A..=Z".to_owned())?;
            datum_frame.push(DatumRefEntry::with_modifier(lbl, entry.modifier));
        }

        let frame = SemanticFeatureControlFrame {
            id,
            standard: params.standard,
            characteristic: params.characteristic,
            diameter_zone: params.diameter_zone,
            tolerance_mm: params.tolerance_mm,
            material_condition: params.material_condition,
            datum_frame,
            target: PmiAnchor {
                body_id,
                face_id: params.face_id,
                anchor_id: params.anchor_id.clone(),
                selector: params.selector.clone(),
            },
        };
        frame.validate().map_err(|err| err.to_string())?;
        self.verify_live_pmi_anchor(&frame.target)?;

        self.expected_id = None;
        self.checkpoint();
        self.document.pmi.frames.push(frame.clone());
        self.revision += 1;
        self.dirty = true;
        Ok(frame)
    }

    fn verify_live_pmi_anchor(&self, anchor: &PmiAnchor) -> Result<(), String> {
        let placed = self.placed_pmi_bodies();
        let body_map: BTreeMap<String, &Body> = placed
            .iter()
            .map(|(id, body)| (id.clone(), body.as_ref()))
            .collect();
        if resolve_pmi_anchor(anchor, &body_map).is_none() {
            return Err(format!(
                "unknown or unresolvable PMI anchor on body `{}`",
                anchor.body_id
            ));
        }
        Ok(())
    }

    /// Read-only semantic MBD/PMI validation against live B-Rep bodies.
    ///
    /// Never mutates document state, revision counters, or undo/redo stacks.
    pub fn observe_pmi_validate(
        &self,
        params: &ObservePmiValidateParams,
    ) -> Result<PmiValidationReportInfo, String> {
        params.validate()?;
        let filter_body = match params.body_id.as_deref() {
            Some(raw) => Some(self.resolve_pmi_body_id(raw)?),
            None => None,
        };

        let placed_bodies = self.placed_pmi_bodies();
        let body_refs: Vec<(&str, &Body)> = placed_bodies
            .iter()
            .map(|(id, body)| (id.as_str(), body.as_ref()))
            .collect();

        let datums = &self.document.pmi.datums;
        let frames: Vec<SemanticFeatureControlFrame> = match filter_body.as_deref() {
            Some(target_body) => self
                .document
                .pmi
                .frames
                .iter()
                .filter(|f| f.target.body_id == target_body)
                .cloned()
                .collect(),
            None => self.document.pmi.frames.clone(),
        };
        let filtered_datums: Vec<DatumFeature> = match filter_body.as_deref() {
            Some(target_body) => datums
                .iter()
                .filter(|d| {
                    d.anchor.body_id == target_body
                        || frames
                            .iter()
                            .any(|f| f.datum_frame.iter().any(|r| r.label == d.label))
                })
                .cloned()
                .collect(),
            None => datums.clone(),
        };

        let mm_per_unit = self.unit().millimetres_per_unit();
        Ok(validate_pmi_with_unit_scale(&body_refs, &filtered_datums, &frames, mm_per_unit).into())
    }

    /// Project the session's semantic MBD/PMI annotations onto a resolved production sheet
    /// in exact sheet millimetres.
    pub fn projected_pmi_for_resolved_sheet(
        &self,
        sheet_name: &str,
        resolved: &ResolvedSheet,
    ) -> Vec<ProjectedViewPmi> {
        if self.document.pmi.is_empty() {
            return Vec::new();
        }
        let Some(sheet_spec) = self.document.drawing_sheets.get(sheet_name) else {
            return Vec::new();
        };
        if sheet_spec.imported.is_some() {
            return Vec::new();
        }
        // Match `resolve_drawing_sheet` visibility exactly so hidden bodies neither skew
        // sheet view offsets nor emit PMI annotations onto exported sheets.
        let placed_bodies = self.drawing_scene();
        if placed_bodies.is_empty() {
            return Vec::new();
        }
        let body_refs: Vec<(&str, &Body)> = placed_bodies
            .iter()
            .map(|(id, body)| (id.as_str(), body.as_ref()))
            .collect();

        let tol = Tolerance::default();
        struct PreparedView<'a> {
            view_name: &'a str,
            proj_view: cadio_kernel::hlr::ProjectionView,
            is_detail: bool,
            eligible_datum_ids: Option<BTreeSet<String>>,
            eligible_frame_ids: Option<BTreeSet<String>>,
            sheet_view_bounds: ([f64; 2], [f64; 2]),
            transform: ViewSheetTransform,
            break_map: Option<cadio_kernel::hlr::BreakCoordinateMap>,
            section_plane: Option<cadio_kernel::hlr::SectionPlane>,
        }
        let mut prepared = Vec::with_capacity(resolved.views.len());
        for view in &resolved.views {
            let Some(view_spec) = sheet_spec.views.get(&view.name) else {
                continue;
            };
            let scale = view_spec.placement().scale;
            if let DrawingViewSpec::Detail {
                parent,
                crop,
                label,
                ..
            } = view_spec
            {
                let (parent_proj, parent_break_map) = sheet_spec
                    .views
                    .get(parent.as_str())
                    .and_then(|parent_spec| {
                        project_view_for_pmi(sheet_spec, parent, parent_spec, &body_refs, tol, 1)
                    })
                    .map_or((None, None), |(p, m)| (Some(p), m));
                let proj_view = parent_proj
                    .as_ref()
                    .map(|p| p.view)
                    .unwrap_or_else(|| resolve_pmi_view_projection(sheet_spec, view_spec));
                let raw = project_pmi_to_view(
                    &view.name,
                    proj_view,
                    &body_refs,
                    &self.document.pmi.datums,
                    &self.document.pmi.frames,
                );
                let map_parent =
                    |pt: [f64; 2]| parent_break_map.as_ref().map_or(pt, |m| m.map_point(pt));
                let kept_datum_ids: BTreeSet<String> = raw
                    .datums
                    .iter()
                    .filter(|d| point_in_detail_crop(map_parent(d.anchor_2d), *crop))
                    .map(|d| d.datum_id.clone())
                    .collect();
                let kept_frame_ids: BTreeSet<String> = raw
                    .frames
                    .iter()
                    .filter(|f| point_in_detail_crop(map_parent(f.anchor_2d), *crop))
                    .map(|f| f.frame_id.clone())
                    .collect();
                let center = crop.center_mm();
                let parent_proj = parent_proj.unwrap_or_else(|| {
                    cadio_kernel::hlr::project_scene(&body_refs, proj_view, tol)
                });
                let v_lo = cadio_kernel::hlr::detail_view(&parent_proj, *crop, 1.0, label, tol)
                    .ok()
                    .filter(|d| !d.segments.is_empty())
                    .map(|d| [center[0] + d.bounds_min[0], center[1] + d.bounds_min[1]])
                    .unwrap_or_else(|| detail_crop_min_mm(*crop));
                let parent_section_plane =
                    sheet_spec
                        .views
                        .get(parent.as_str())
                        .and_then(|parent_spec| {
                            if let DrawingViewSpec::Section {
                                plane_origin_mm,
                                plane_normal,
                                ..
                            } = parent_spec
                            {
                                cadio_kernel::hlr::SectionPlane::new(
                                    *plane_origin_mm,
                                    *plane_normal,
                                )
                                .ok()
                            } else {
                                None
                            }
                        });
                prepared.push(PreparedView {
                    view_name: &view.name,
                    proj_view,
                    is_detail: true,
                    eligible_datum_ids: Some(kept_datum_ids),
                    eligible_frame_ids: Some(kept_frame_ids),
                    sheet_view_bounds: view.bounds_mm,
                    transform: ViewSheetTransform {
                        sheet_origin_mm: view.bounds_mm.0,
                        view_bounds_min: v_lo,
                        scale,
                    },
                    break_map: parent_break_map,
                    section_plane: parent_section_plane,
                });
            } else {
                let (proj, break_map) =
                    project_view_for_pmi(sheet_spec, &view.name, view_spec, &body_refs, tol, 0)
                        .map_or((None, None), |(p, m)| (Some(p), m));
                let proj_view = proj
                    .as_ref()
                    .map(|p| p.view)
                    .unwrap_or_else(|| resolve_pmi_view_projection(sheet_spec, view_spec));
                let v_lo = proj
                    .as_ref()
                    .filter(|p| !p.segments.is_empty())
                    .map(|p| p.bounds_min)
                    .or_else(|| pmi_scene_view_min(&body_refs, proj_view))
                    .unwrap_or([0.0, 0.0]);
                let section_plane = if let DrawingViewSpec::Section {
                    plane_origin_mm,
                    plane_normal,
                    ..
                } = view_spec
                {
                    cadio_kernel::hlr::SectionPlane::new(*plane_origin_mm, *plane_normal).ok()
                } else {
                    None
                };
                prepared.push(PreparedView {
                    view_name: &view.name,
                    proj_view,
                    is_detail: false,
                    eligible_datum_ids: None,
                    eligible_frame_ids: None,
                    sheet_view_bounds: view.bounds_mm,
                    transform: ViewSheetTransform {
                        sheet_origin_mm: view.bounds_mm.0,
                        view_bounds_min: v_lo,
                        scale,
                    },
                    break_map,
                    section_plane,
                });
            }
        }
        let inputs: Vec<SheetViewPmiInput<'_>> = prepared
            .iter()
            .map(|p| SheetViewPmiInput {
                view_name: p.view_name,
                view: p.proj_view,
                is_detail: p.is_detail,
                eligible_datum_ids: p.eligible_datum_ids.clone(),
                eligible_frame_ids: p.eligible_frame_ids.clone(),
                sheet_view_bounds: p.sheet_view_bounds,
                transform: p.transform,
                break_map: p.break_map.as_ref(),
                section_plane: p.section_plane,
            })
            .collect();
        project_pmi_to_sheet(
            resolved.size_mm,
            &inputs,
            &body_refs,
            &self.document.pmi.datums,
            &self.document.pmi.frames,
        )
    }

    /// Import an existing 2D DXF (`AC1009` / `AC1024`) or SVG 1.1 engineering drawing into a
    /// neutral Cadio [`cadio_model::DrawingSheet`] with explicit entity provenance reporting.
    pub fn import_drawing(
        &mut self,
        params: &ImportDrawingParams,
    ) -> Result<ImportDrawingResult, String> {
        params.validate()?;
        let path = Path::new(params.path.trim());
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "dwg" {
            return Err(
                cadio_model::DrawingImportError::UnsupportedFormat("DWG".to_owned()).to_string(),
            );
        }
        if !ext.is_empty() && ext != "dxf" && ext != "svg" {
            return Err(cadio_model::DrawingImportError::UnsupportedFormat(
                ext.to_ascii_uppercase(),
            )
            .to_string());
        }
        let (input, bytes) = super::imports::Input::read(path)
            .map_err(|err| cadio_model::DrawingImportError::Io(err).to_string())?;
        let target_unit = self.document.units;
        let (sheet, report) = cadio_exchange::import_drawing_bytes(
            &bytes,
            Some(&ext),
            target_unit,
            params.chord_tolerance_mm,
        )
        .map_err(|err| err.to_string())?;

        let sheet_name = params
            .sheet_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                path.file_stem()
                    .map(|s| s.to_string_lossy().trim().to_owned())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "imported_sheet".to_owned());

        let size_mm = sheet.size.dimensions_mm();
        let (layer_count, entity_count, dimension_count, callout_count, title_block) =
            if let Some(content) = &sheet.imported {
                (
                    content.layers.len(),
                    content.entities.len(),
                    content.dimensions.len(),
                    content.callouts.len(),
                    content.title_block.clone(),
                )
            } else {
                (0, 0, 0, 0, ImportedTitleBlock::default())
            };

        self.checkpoint();
        self.document
            .drawing_sheets
            .insert(sheet_name.clone(), sheet);
        self.document
            .drawing_inputs
            .insert(sheet_name.clone(), input);
        self.revision += 1;
        self.dirty = true;

        Ok(ImportDrawingResult {
            sheet: sheet_name,
            path: params.path.clone(),
            format: report.format,
            size_mm,
            layer_count,
            entity_count,
            dimension_count,
            callout_count,
            title_block,
            report,
        })
    }

    fn resolve_pmi_body_id(&self, raw: &str) -> Result<String, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("PMI target body id must not be empty".to_owned());
        }
        let resolved = self.resolve_feature_alias(trimmed);
        if self
            .computed_features()
            .iter()
            .any(|f| !f.suppressed && f.body.is_some() && f.id == resolved)
        {
            return Ok(resolved.to_owned());
        }
        if self
            .computed_features()
            .iter()
            .any(|f| !f.suppressed && f.body.is_some() && f.id == trimmed)
        {
            return Ok(trimmed.to_owned());
        }
        Err(format!(
            "unknown or non-body PMI target `{trimmed}` in active document"
        ))
    }
}

fn project_view_for_pmi(
    sheet: &DrawingSheet,
    view_name: &str,
    spec: &DrawingViewSpec,
    scene: &[(&str, &Body)],
    tol: Tolerance,
    depth: usize,
) -> Option<(
    cadio_kernel::hlr::DrawingProjection,
    Option<cadio_kernel::hlr::BreakCoordinateMap>,
)> {
    if depth >= 8 {
        return None;
    }
    match spec {
        DrawingViewSpec::Orthographic { breaks, .. } => {
            let proj =
                cadio_kernel::hlr::project_scene(scene, super::drawing::view_projection(spec), tol);
            if breaks.is_empty() {
                Some((proj, None))
            } else {
                cadio_kernel::hlr::apply_break_view(view_name, &proj, breaks)
                    .ok()
                    .map(|b| (b.projection, Some(b.mapper)))
                    .or(Some((proj, None)))
            }
        }
        DrawingViewSpec::Isometric { .. } => Some((
            cadio_kernel::hlr::project_scene(scene, cadio_kernel::hlr::ProjectionView::Iso, tol),
            None,
        )),
        DrawingViewSpec::Section {
            plane_origin_mm,
            plane_normal,
            direction,
            up,
            ..
        } => {
            let plane =
                cadio_kernel::hlr::SectionPlane::new(*plane_origin_mm, *plane_normal).ok()?;
            Some((
                cadio_kernel::hlr::project_section_view(
                    scene,
                    plane,
                    cadio_kernel::hlr::ProjectionView::Custom {
                        direction: *direction,
                        up: *up,
                    },
                    tol,
                ),
                None,
            ))
        }
        DrawingViewSpec::Auxiliary { direction, up, .. } => {
            cadio_kernel::hlr::auxiliary_view(scene, *direction, *up, tol)
                .ok()
                .map(|p| (p, None))
        }
        DrawingViewSpec::Detail {
            parent,
            crop,
            label,
            ..
        } => {
            let parent_spec = sheet.views.get(parent.as_str())?;
            let (parent_proj, parent_mapper) =
                project_view_for_pmi(sheet, parent, parent_spec, scene, tol, depth + 1)?;
            let detail =
                cadio_kernel::hlr::detail_view(&parent_proj, *crop, 1.0, label, tol).ok()?;
            Some((detail.to_projection(parent_proj.view), parent_mapper))
        }
    }
}

fn resolve_pmi_view_projection(
    sheet: &DrawingSheet,
    spec: &DrawingViewSpec,
) -> cadio_kernel::hlr::ProjectionView {
    let mut current = spec;
    for _ in 0..8 {
        if let DrawingViewSpec::Detail { parent, .. } = current
            && let Some(parent_spec) = sheet.views.get(parent.as_str())
        {
            current = parent_spec;
            continue;
        }
        break;
    }
    super::drawing::view_projection(current)
}

fn point_in_detail_crop(pt: [f64; 2], crop: DetailCrop) -> bool {
    match crop {
        DetailCrop::Circular {
            center_mm,
            radius_mm,
        } => (pt[0] - center_mm[0]).hypot(pt[1] - center_mm[1]) <= radius_mm + 1e-6,
        DetailCrop::Rectangular { min_mm, max_mm } => {
            pt[0] >= min_mm[0] - 1e-6
                && pt[0] <= max_mm[0] + 1e-6
                && pt[1] >= min_mm[1] - 1e-6
                && pt[1] <= max_mm[1] + 1e-6
        }
    }
}

fn detail_crop_min_mm(crop: DetailCrop) -> [f64; 2] {
    match crop {
        DetailCrop::Circular {
            center_mm,
            radius_mm,
        } => [center_mm[0] - radius_mm, center_mm[1] - radius_mm],
        DetailCrop::Rectangular { min_mm, .. } => min_mm,
    }
}

fn pmi_scene_view_min(
    bodies: &[(&str, &Body)],
    proj_view: cadio_kernel::hlr::ProjectionView,
) -> Option<[f64; 2]> {
    let mut min = [f64::INFINITY; 2];
    let mut any = false;
    for &(_, body) in bodies {
        for v in &body.vertices {
            let p = cadio_kernel::hlr::project_point_to_view(
                [v.point.x, v.point.y, v.point.z],
                proj_view,
            );
            min[0] = min[0].min(p[0]);
            min[1] = min[1].min(p[1]);
            any = true;
        }
    }
    if any && min.iter().all(|v| v.is_finite()) {
        Some(min)
    } else {
        None
    }
}

/// Resolve an imported 2D DXF/SVG [`DrawingSheet`] directly from its [`ImportedDrawingContent`]
/// so `doc.export_drawing_sheet` reproduces the imported 2D curves, linetypes, callouts,
/// annotations, and title-block metadata instead of projecting unrelated 3D geometry.
pub(super) fn resolve_imported_drawing_sheet(
    sheet: &DrawingSheet,
    imported: &ImportedDrawingContent,
    mut title_block: TitleBlock,
) -> super::drawing::ResolvedSheetOutput {
    if let Some(title) = imported.title_block.title.as_deref() {
        title_block.title = title.to_owned();
    }
    if let Some(num) = imported.title_block.drawing_number.as_deref() {
        title_block.part_number = num.to_owned();
    }
    if let Some(rev) = imported.title_block.revision.as_deref() {
        title_block.revision = rev.to_owned();
    }
    if let Some(scale) = imported.title_block.scale.as_deref() {
        title_block.scale_label = scale.to_owned();
    }
    if let Some(author) = imported.title_block.author.as_deref() {
        title_block.author = author.to_owned();
    }
    if let Some(unit) = imported.title_block.unit.as_deref() {
        title_block.unit_label = unit.to_owned();
    }

    let mut curves = Vec::new();
    let mut min_xy = [f64::INFINITY; 2];
    let mut max_xy = [f64::NEG_INFINITY; 2];
    let mut grow = |p: [f64; 2]| {
        if p[0].is_finite() && p[1].is_finite() {
            min_xy[0] = min_xy[0].min(p[0]);
            min_xy[1] = min_xy[1].min(p[1]);
            max_xy[0] = max_xy[0].max(p[0]);
            max_xy[1] = max_xy[1].max(p[1]);
        }
    };

    let is_layer_visible = |layer_name: &str| -> bool {
        imported
            .layers
            .get(layer_name)
            .map(|l| l.visible && !l.frozen)
            .unwrap_or(true)
    };

    for ent in &imported.entities {
        if !ent.visible || !is_layer_visible(&ent.layer) {
            continue;
        }
        let linetype = ent.linetype;
        match &ent.curve {
            ImportedCurve2D::Line { start, end } => {
                grow(*start);
                grow(*end);
                curves.push(ResolvedCurve {
                    curve: ProjectedCurve2D::Line {
                        start: *start,
                        end: *end,
                    },
                    linetype,
                });
            }
            ImportedCurve2D::Circle { center, radius } => {
                grow([center[0] - radius, center[1] - radius]);
                grow([center[0] + radius, center[1] + radius]);
                curves.push(ResolvedCurve {
                    curve: ProjectedCurve2D::Circle {
                        center: *center,
                        radius: *radius,
                    },
                    linetype,
                });
            }
            ImportedCurve2D::Arc {
                center,
                radius,
                start_angle_rad,
                end_angle_rad,
                ccw,
            } => {
                grow([center[0] - radius, center[1] - radius]);
                grow([center[0] + radius, center[1] + radius]);
                curves.push(ResolvedCurve {
                    curve: ProjectedCurve2D::Arc {
                        center: *center,
                        radius: *radius,
                        start_angle: *start_angle_rad,
                        end_angle: *end_angle_rad,
                        ccw: *ccw,
                    },
                    linetype,
                });
            }
            ImportedCurve2D::Polyline { points, closed } => {
                for pt in points {
                    grow(*pt);
                }
                for pair in points.windows(2) {
                    if (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]) > 1e-9 {
                        curves.push(ResolvedCurve {
                            curve: ProjectedCurve2D::Line {
                                start: pair[0],
                                end: pair[1],
                            },
                            linetype,
                        });
                    }
                }
                if *closed
                    && points.len() >= 3
                    && let (Some(&first), Some(&last)) = (points.first(), points.last())
                    && (first[0] - last[0]).hypot(first[1] - last[1]) > 1e-9
                {
                    curves.push(ResolvedCurve {
                        curve: ProjectedCurve2D::Line {
                            start: last,
                            end: first,
                        },
                        linetype,
                    });
                }
            }
        }
    }

    let mut callouts = Vec::new();
    for c in &imported.callouts {
        if !c.visible || !is_layer_visible(&c.layer) {
            continue;
        }
        if c.vertices_mm.len() >= 2 {
            for pt in &c.vertices_mm {
                grow(*pt);
            }
            // ResolvedCallout draws every curve in `boundary` plus one final segment from
            // `attach` to `label_anchor`; put leading segments `0..len-2` in `boundary` and the
            // final segment `(len-2 -> len-1)` in `(attach, label_anchor)` so no segment duplicates.
            let last_idx = c.vertices_mm.len() - 1;
            let mut boundary = Vec::new();
            for pair in c.vertices_mm[..last_idx].windows(2) {
                boundary.push(ProjectedCurve2D::Line {
                    start: pair[0],
                    end: pair[1],
                });
            }
            let attach = c.vertices_mm[last_idx - 1];
            let label_anchor = c.vertices_mm[last_idx];
            callouts.push(ResolvedCallout {
                boundary,
                attach,
                label_anchor,
                label: c.text.clone().unwrap_or_default(),
            });
        }
    }

    let mut annotations = Vec::new();
    let mut sheet_ann_note_counts: BTreeMap<(String, i64, i64), usize> = BTreeMap::new();
    let quant_pos = |p: [f64; 2]| ((p[0] * 100.0).round() as i64, (p[1] * 100.0).round() as i64);
    for ann in sheet.annotations.values().flatten() {
        match &ann.geometry {
            AnnotationGeometry::LeaderNote {
                anchor_mm, text, ..
            } => {
                grow(*anchor_mm);
                let (qx, qy) = quant_pos(*anchor_mm);
                *sheet_ann_note_counts
                    .entry((text.trim().to_owned(), qx, qy))
                    .or_insert(0) += 1;
            }
            AnnotationGeometry::Linear {
                start_mm,
                end_mm,
                offset_mm,
                ..
            } => {
                grow(*start_mm);
                grow(*end_mm);
                grow(*offset_mm);
            }
            AnnotationGeometry::Angular {
                vertex_mm,
                start_mm,
                end_mm,
                ..
            } => {
                grow(*vertex_mm);
                grow(*start_mm);
                grow(*end_mm);
            }
            AnnotationGeometry::Diameter {
                center_mm,
                radius_mm,
                ..
            }
            | AnnotationGeometry::Radius {
                center_mm,
                radius_mm,
                ..
            } => {
                grow([center_mm[0] - radius_mm, center_mm[1] - radius_mm]);
                grow([center_mm[0] + radius_mm, center_mm[1] + radius_mm]);
            }
            _ => {}
        }
        let datums = ann
            .datums
            .iter()
            .map(|d| ResolvedDatum {
                label: d.label,
                anchor_mm: d.anchor_mm,
                tag_mm: [d.anchor_mm[0], d.anchor_mm[1] + 6.0],
            })
            .collect();
        let linetype = match &ann.geometry {
            AnnotationGeometry::BomBalloon { .. } => LinetypeSemantic::Callout,
            _ => LinetypeSemantic::Dimension,
        };
        annotations.push(ResolvedAnnotation {
            geometry: ann.geometry.clone(),
            tolerance: ann.tolerance,
            datums,
            linetype,
            label_override: ann.label_override.clone(),
            text_height_mm: None,
            text_rotation_deg: None,
            text_anchor: None,
        });
    }
    // Preserve ordinary imported text notes (DXF TEXT/MTEXT and non-callout SVG <text>) so
    // manufacturing notes survive drawing-sheet exports without duplicating dimension callouts.
    for note in &imported.texts {
        if !note.visible || !is_layer_visible(&note.layer) {
            continue;
        }
        let trimmed = note.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (qx, qy) = quant_pos(note.position_mm);
        if let Some(rem) = sheet_ann_note_counts.get_mut(&(trimmed.to_owned(), qx, qy))
            && *rem > 0
        {
            *rem -= 1;
            continue;
        }
        grow(note.position_mm);
        annotations.push(ResolvedAnnotation {
            geometry: AnnotationGeometry::LeaderNote {
                anchor_mm: note.position_mm,
                knee_mm: note.position_mm,
                text: trimmed.to_owned(),
            },
            tolerance: ToleranceSpec::None,
            datums: Vec::new(),
            linetype: LinetypeSemantic::Dimension,
            label_override: None,
            text_height_mm: (note.height_mm.is_finite() && note.height_mm > 0.0)
                .then_some(note.height_mm),
            text_rotation_deg: (note.rotation_deg.is_finite() && note.rotation_deg.abs() > 1e-6)
                .then_some(note.rotation_deg),
            text_anchor: note.text_anchor.clone(),
        });
    }

    let size_mm = sheet.size.dimensions_mm();
    let bounds_mm = if min_xy.iter().chain(max_xy.iter()).all(|v| v.is_finite()) {
        (min_xy, max_xy)
    } else {
        ([0.0, 0.0], size_mm)
    };

    let curve_count = curves.len();
    let annotation_count = annotations.len();
    let callout_count = callouts.len();
    let view_name = sheet
        .views
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| "imported".to_owned());

    let resolved = ResolvedSheet {
        size_mm,
        title_block,
        views: vec![ResolvedView {
            name: view_name.clone(),
            label: view_name.to_uppercase(),
            bounds_mm,
            curves,
            callouts,
            annotations,
        }],
    };
    super::drawing::ResolvedSheetOutput {
        sheet: resolved,
        views: vec![view_name],
        curves: curve_count,
        annotations: annotation_count,
        callouts: callout_count,
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests fail fast"
)]
mod tests {
    use super::{TitleBlock, resolve_imported_drawing_sheet};
    use cadio_model::drawing::{AnnotationGeometry, DrawingAnnotation, DrawingSheet, SheetSize};
    use cadio_model::{ImportedDrawingContent, ImportedDrawingFormat, ImportedTextNote};

    #[test]
    fn resolve_imported_sheet_preserves_distinct_notes_at_same_insertion_point() {
        let imported = ImportedDrawingContent {
            format: ImportedDrawingFormat::Svg11,
            source_version: "1.1".to_owned(),
            texts: vec![
                // Two distinct notes with identical text and coordinates but different rotation/height.
                ImportedTextNote {
                    layer: "0".to_owned(),
                    position_mm: [10.0, 20.0],
                    height_mm: 3.5,
                    rotation_deg: 0.0,
                    text: "A".to_owned(),
                    visible: true,
                    text_anchor: None,
                },
                ImportedTextNote {
                    layer: "0".to_owned(),
                    position_mm: [10.0, 20.0],
                    height_mm: 5.0,
                    rotation_deg: 90.0,
                    text: "A".to_owned(),
                    visible: true,
                    text_anchor: Some("middle".to_owned()),
                },
                // Duplicate of an explicit sheet LeaderNote + one extra rotated note at same spot.
                ImportedTextNote {
                    layer: "0".to_owned(),
                    position_mm: [30.0, 40.0],
                    height_mm: 3.0,
                    rotation_deg: 0.0,
                    text: "DUP".to_owned(),
                    visible: true,
                    text_anchor: None,
                },
                ImportedTextNote {
                    layer: "0".to_owned(),
                    position_mm: [30.0, 40.0],
                    height_mm: 3.0,
                    rotation_deg: 90.0,
                    text: "DUP".to_owned(),
                    visible: true,
                    text_anchor: None,
                },
            ],
            ..Default::default()
        };
        let mut sheet = DrawingSheet::new(SheetSize::A4).with_annotations(
            "imported",
            vec![DrawingAnnotation::new(AnnotationGeometry::LeaderNote {
                anchor_mm: [30.0, 40.0],
                knee_mm: [30.0, 40.0],
                text: "DUP".to_owned(),
            })],
        );
        sheet.imported = Some(imported.clone());

        let out = resolve_imported_drawing_sheet(&sheet, &imported, TitleBlock::default());
        let anns = &out.sheet.views[0].annotations;
        // 1 sheet LeaderNote ("DUP") + 2 distinct "A" notes + 1 non-duplicate rotated "DUP" = 4.
        assert_eq!(anns.len(), 4);
        let a_notes: Vec<_> = anns
            .iter()
            .filter(|a| {
                matches!(
                    &a.geometry,
                    AnnotationGeometry::LeaderNote { text, .. } if text == "A"
                )
            })
            .collect();
        assert_eq!(a_notes.len(), 2);
        assert_eq!(a_notes[0].text_rotation_deg, None);
        assert_eq!(a_notes[1].text_rotation_deg, Some(90.0));
        assert_eq!(a_notes[1].text_anchor.as_deref(), Some("middle"));
    }

    #[test]
    fn prepare_imported_step_pmi_reserves_incoming_ids_and_preserves_external_provenance() {
        use std::collections::BTreeSet;

        use cadio_model::{
            DatumFeature, DatumGeometryKind, MaterialCondition, PmiAnchor, PmiModel, PmiStandard,
            SemanticFeatureControlFrame, SemanticGdtKind,
        };

        let mk_datum = |id: &str, label: char, body_id: &str| DatumFeature {
            id: id.to_owned(),
            label,
            anchor: PmiAnchor::face(body_id, 1),
            datum_kind: DatumGeometryKind::Plane,
        };
        let mk_frame = |id: &str, body_id: &str| SemanticFeatureControlFrame {
            id: id.to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            tolerance_mm: 0.05,
            diameter_zone: false,
            material_condition: MaterialCondition::Rfs,
            target: PmiAnchor::face(body_id, 1),
            datum_frame: Vec::new(),
        };

        let mut session = super::Session::new();
        session.document.pmi.datums.push(mk_datum("d", 'A', "base"));
        session.document.pmi.frames.push(mk_frame("f", "base"));

        let imported = cadio_exchange::ImportedStepPmi {
            pmi: PmiModel {
                datums: vec![
                    mk_datum("d", 'A', "ext_body"),
                    mk_datum("d_2", 'B', "src_local"),
                ],
                frames: vec![mk_frame("f", "ext_body"), mk_frame("f_2", "src_local")],
            },
            external_datum_ids: BTreeSet::from(["d".to_owned()]),
            external_frame_ids: BTreeSet::from(["f".to_owned()]),
        };

        let mut prepared = session
            .prepare_imported_step_pmi(imported)
            .expect("prepare imported step pmi");
        prepared.rebind_local_body("new_local");

        assert_eq!(prepared.pmi.datums[0].id, "d_3");
        assert_eq!(prepared.pmi.datums[0].anchor.body_id, "external:ext_body");
        assert_eq!(prepared.pmi.datums[1].id, "d_2");
        assert_eq!(prepared.pmi.datums[1].anchor.body_id, "new_local");
        assert_eq!(
            prepared.external_datum_ids,
            BTreeSet::from(["d_3".to_owned()])
        );

        assert_eq!(prepared.pmi.frames[0].id, "f_3");
        assert_eq!(prepared.pmi.frames[0].target.body_id, "external:ext_body");
        assert_eq!(prepared.pmi.frames[1].id, "f_2");
        assert_eq!(prepared.pmi.frames[1].target.body_id, "new_local");
        assert_eq!(
            prepared.external_frame_ids,
            BTreeSet::from(["f_3".to_owned()])
        );
    }
}
