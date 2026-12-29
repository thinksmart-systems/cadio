//! Live B-Rep semantic MBD/PMI validation and 2D orthographic drawing projection.
//!
//! Validates [`cadio_model::DatumFeature`]s and [`cadio_model::SemanticFeatureControlFrame`]s
//! across all 8 core ISO 1101 / ASME Y14.5 / GB/T 1182 geometric characteristics against live
//! B-Rep faces and axes, measuring live geometric deviation, flagging stale/dangling anchors
//! and illegal standard combinations, and projecting semantic PMI flags and feature control
//! frames deterministically into 2D orthographic drawing views.

pub mod project;
mod runout;
pub mod validate;

pub use project::{
    ProjectedDatumFlag, ProjectedFcfBox, ProjectedViewPmi, SheetViewPmiInput, ViewSheetTransform,
    project_pmi_to_sheet, project_pmi_to_sheet_view, project_pmi_to_sheet_view_with_break,
    project_pmi_to_view,
};
pub use validate::{
    PmiDatumEvaluation, PmiFrameEvaluation, PmiFrameStatus, PmiValidationReport, PmiViolation,
    PmiViolationKind, resolve_pmi_anchor, validate_pmi, validate_pmi_with_unit_scale,
};
