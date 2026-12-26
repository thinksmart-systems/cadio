//! Session operations for Semantic MBD/PMI (`doc.add_datum_feature`, `doc.add_fcf`,
//! read-only `observe.pmi_validate`), 2D sheet PMI projection, and 2D DXF/SVG Drawing
//! Import (`doc.import_drawing`).

use std::path::Path;

use cadio_kernel::hlr::ResolvedSheet;
use cadio_kernel::pmi::{
    PmiDatumEvaluation, PmiFrameEvaluation, PmiFrameStatus, PmiValidationReport, PmiViolation,
    PmiViolationKind, ProjectedViewPmi, project_pmi_to_view, validate_pmi,
};
use cadio_model::commands::{
    AddDatumFeatureParams, AddFcfParams, ImportDrawingParams, ObservePmiValidateParams,
};
use cadio_model::{
    Body, DatumFeature, DatumGeometryKind, DatumRefEntry, DrawingImportReport,
    ImportedDrawingFormat, ImportedTitleBlock, PmiAnchor, PmiModel, PmiStandard,
    SemanticFeatureControlFrame, SemanticGdtKind,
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
    Invalid,
}

impl From<PmiFrameStatus> for PmiFrameStatusInfo {
    fn from(s: PmiFrameStatus) -> Self {
        match s {
            PmiFrameStatus::Valid => Self::Valid,
            PmiFrameStatus::OutOfTolerance => Self::OutOfTolerance,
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
        let id = params
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("datum_{label}"));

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
        let id = params
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("fcf_{}", self.document.pmi.frames.len() + 1));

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

        self.checkpoint();
        self.document.pmi.frames.push(frame.clone());
        self.revision += 1;
        self.dirty = true;
        Ok(frame)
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

        let owned_bodies: Vec<(String, std::sync::Arc<Body>)> = self
            .computed_features()
            .iter()
            .filter(|f| !f.suppressed)
            .filter_map(|f| f.body.as_ref().map(|b| (f.id.clone(), b.clone())))
            .collect();
        let body_refs: Vec<(&str, &Body)> = owned_bodies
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

        Ok(validate_pmi(&body_refs, &filtered_datums, &frames).into())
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
        let owned_bodies: Vec<(String, std::sync::Arc<Body>)> = self
            .computed_features()
            .iter()
            .filter(|f| !f.suppressed)
            .filter_map(|f| f.body.as_ref().map(|b| (f.id.clone(), b.clone())))
            .collect();
        if owned_bodies.is_empty() {
            return Vec::new();
        }
        let body_refs: Vec<(&str, &Body)> = owned_bodies
            .iter()
            .map(|(id, body)| (id.as_str(), body.as_ref()))
            .collect();

        let mut projected_views = Vec::new();
        for view in &resolved.views {
            let Some(view_spec) = sheet_spec.views.get(&view.name) else {
                continue;
            };
            let proj_view = super::drawing::view_projection(view_spec);
            let scale = view_spec.placement().scale;
            let raw = project_pmi_to_view(
                &view.name,
                proj_view,
                &body_refs,
                &self.document.pmi.datums,
                &self.document.pmi.frames,
            );
            if raw.is_empty() {
                continue;
            }
            let c_lo = view.bounds_mm.0;
            let v_lo = pmi_scene_view_min(&body_refs, proj_view).unwrap_or([0.0, 0.0]);
            let offset = [c_lo[0] - v_lo[0] * scale, c_lo[1] - v_lo[1] * scale];
            projected_views.push(raw.transformed(scale, offset));
        }
        projected_views
    }

    /// Import an existing 2D DXF (`AC1009` / `AC1024`) or SVG 1.1 engineering drawing into a
    /// neutral Cadio [`cadio_model::DrawingSheet`] with explicit entity provenance reporting.
    pub fn import_drawing(
        &mut self,
        params: &ImportDrawingParams,
    ) -> Result<ImportDrawingResult, String> {
        params.validate()?;
        let path = Path::new(params.path.trim());
        let target_unit = self.document.units;
        let (sheet, report) =
            cadio_exchange::import_drawing(path, target_unit, params.chord_tolerance_mm)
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
