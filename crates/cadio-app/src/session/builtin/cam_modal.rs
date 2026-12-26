//! Builtin commands for Wave 4 Track 4D multi-axis CAM (`doc.generate_toolpath`,
//! path-scoped `doc.export_gcode`, read-only `observe.cam_verify`) and conceptual modal CAE
//! (read-only `observe.modal_estimate`).

use cadio_model::commands::{
    EXPORT_GCODE, ExportGcodeParams, GENERATE_TOOLPATH, GenerateToolpathParams, OBSERVE_CAM_VERIFY,
    OBSERVE_MODAL_ESTIMATE, ObserveCamVerifyParams, ObserveModalEstimateParams,
};

use super::super::cam_modal::{
    ExportGcodeResult, GenerateToolpathResult, ModalEstimateResult, ObserveCamVerifyResult,
};
use super::*;

pub(super) fn commands(out: &mut Vec<Command>) {
    out.extend([
        command::<GenerateToolpathParams, GenerateToolpathResult>(
            GENERATE_TOOLPATH,
            "Generate a B-Rep gouge-checked multi-axis CAM toolpath (Facing, Pocket25D, Contour25D, DrillCycle, BallEnd3Axis, Indexed5Axis)",
            "Generate Toolpath",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .generate_cam_toolpath(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .recorded()
        .off_tile(),
        command::<ExportGcodeParams, ExportGcodeResult>(
            EXPORT_GCODE,
            "Export persisted CAM toolpath(s) to deterministic pure-ASCII ISO 6983 RS-274 G-code",
            "Export G-Code",
            Group::Document,
            None,
            |ctx, params| {
                // Render and validate pure-ASCII RS-274 completely in memory before touching disk.
                let prepared = ctx
                    .session
                    .prepare_gcode_export(&params)
                    .map_err(CommandError::Refused)?;
                let path = exchange::resolve_export_path(ctx, params.path, "nc")?;
                let bytes = prepared.gcode_text.len();
                std::fs::write(&path, prepared.gcode_text.as_bytes()).map_err(|error| {
                    CommandError::Refused(format!("could not write `{path}`: {error}"))
                })?;
                Ok(ExportGcodeResult {
                    path,
                    toolpath_ids: prepared.toolpath_ids,
                    program_number: prepared.program_number,
                    unit: prepared.unit,
                    line_count: prepared.line_count,
                    bytes,
                })
            },
        )
        .off_tile(),
        command::<ObserveCamVerifyParams, ObserveCamVerifyResult>(
            OBSERVE_CAM_VERIFY,
            "Read-only exact B-Rep gouge, scallop height, and cycle-time verification for CAM toolpaths",
            "Verify CAM",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .observe_cam_verify(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
        command::<ObserveModalEstimateParams, ModalEstimateResult>(
            OBSERVE_MODAL_ESTIMATE,
            "Read-only early-warning conceptual modal CAE solving natural vibration frequencies (Hz) and mode shapes",
            "Modal Estimate",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .observe_modal_estimate(&params)
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
    ]);
}
