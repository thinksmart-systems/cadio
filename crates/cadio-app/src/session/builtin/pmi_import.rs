//! Builtin commands for Semantic MBD/PMI (`doc.add_datum_feature`, `doc.add_fcf`,
//! read-only `observe.pmi_validate`) and 2D DXF/SVG Drawing Import (`doc.import_drawing`).

use cadio_model::commands::{
    ADD_DATUM_FEATURE, ADD_FCF, AddDatumFeatureParams, AddFcfParams, IMPORT_DRAWING,
    ImportDrawingParams, OBSERVE_PMI_VALIDATE, ObservePmiValidateParams,
};
use cadio_model::{DatumFeature, SemanticFeatureControlFrame};

use super::super::pmi_import::{ImportDrawingResult, PmiValidationReportInfo};
use super::*;

pub fn commands(out: &mut Vec<Command>) {
    out.extend([
        command::<AddDatumFeatureParams, DatumFeature>(
            ADD_DATUM_FEATURE,
            "Attach a semantic MBD/PMI datum feature (plane, axis, or center plane) to a B-Rep anchor",
            "Datum Feature",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .add_datum_feature(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<AddFcfParams, SemanticFeatureControlFrame>(
            ADD_FCF,
            "Attach a semantic GD&T Feature Control Frame (ISO 1101 / ASME Y14.5 / GB/T 1182) to a B-Rep anchor",
            "Feature Control Frame",
            Group::Modify,
            None,
            |ctx, params| ctx.session.add_fcf(&params).map_err(CommandError::Refused),
        )
        .recorded()
        .off_tile(),
        command::<ObservePmiValidateParams, PmiValidationReportInfo>(
            OBSERVE_PMI_VALIDATE,
            "Validate semantic MBD/PMI datums and feature control frames against live B-Rep geometry (read-only)",
            "Validate PMI",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .observe_pmi_validate(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
        command::<ImportDrawingParams, ImportDrawingResult>(
            IMPORT_DRAWING,
            "Import a 2D engineering drawing (DXF R12/R2010 or SVG 1.1) into a DrawingSheet with entity provenance diagnostics",
            "Import Drawing",
            Group::Document,
            None,
            |ctx, params| {
                ctx.session
                    .import_drawing(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
    ]);
}
