//! Builtin commands for sheet metal base flanges, edge bend flanges, corner reliefs,
//! read-only bend-table inspection, and layered 7-bit ASCII DXF R12 flat-pattern export.

use cadio_model::commands::{
    EXPORT_FLAT_PATTERN_DXF, ExportFlatPatternDxfParams, OBSERVE_SHEET_METAL,
    ObserveSheetMetalParams, SHEET_BASE_FLANGE, SHEET_CORNER_RELIEF, SHEET_EDGE_FLANGE,
    SheetBaseFlangeParams, SheetCornerReliefParams, SheetEdgeFlangeParams,
};

use super::super::sheet_metal::{ExportFlatPatternDxfResult, SheetMetalReport};
use super::*;

pub(super) fn commands(out: &mut Vec<Command>) {
    out.extend([
        command::<SheetBaseFlangeParams, FeatureInfo>(
            SHEET_BASE_FLANGE,
            "Create a constant-thickness planar sheet metal base flange",
            "Base Flange",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .create_sheet_base_flange(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<SheetEdgeFlangeParams, FeatureInfo>(
            SHEET_EDGE_FLANGE,
            "Add a cylindrical edge bend flange with K-factor allowance onto a sheet metal part",
            "Edge Flange",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .add_sheet_edge_flange(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<SheetCornerReliefParams, FeatureInfo>(
            SHEET_CORNER_RELIEF,
            "Apply rectangular, obround, or tear corner bend relief cutouts to a sheet metal part",
            "Corner Relief",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .apply_sheet_corner_relief(&params)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .off_tile(),
        command::<ObserveSheetMetalParams, SheetMetalReport>(
            OBSERVE_SHEET_METAL,
            "Inspect a sheet metal part's bend table (OSSB, BA, BD) and unfolded flat-pattern bounds",
            "Sheet Metal",
            Group::Observe,
            None,
            |ctx, params| {
                ctx.session
                    .observe_sheet_metal(params.id.as_deref())
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
        command::<ExportFlatPatternDxfParams, ExportFlatPatternDxfResult>(
            EXPORT_FLAT_PATTERN_DXF,
            "Unfold a sheet metal part and write a layered 7-bit ASCII DXF R12 flat pattern",
            "Flat DXF",
            Group::Document,
            None,
            |ctx, params| {
                // Validate and render DXF R12 completely in memory before resolving or writing
                // any destination path so refusals leave zero partial files on disk.
                let prepared = ctx
                    .session
                    .prepare_flat_pattern_dxf(params.id.as_deref())
                    .map_err(CommandError::Refused)?;
                let path = exchange::resolve_export_path(ctx, params.path, "dxf")?;
                let bytes = prepared.dxf_text.len();
                std::fs::write(&path, prepared.dxf_text.as_bytes()).map_err(|error| {
                    CommandError::Refused(format!("could not write `{path}`: {error}"))
                })?;
                Ok(ExportFlatPatternDxfResult {
                    id: prepared.id,
                    path,
                    flat_width_mm: prepared.flat_width_mm,
                    flat_height_mm: prepared.flat_height_mm,
                    bend_count: prepared.bend_count,
                    relief_count: prepared.relief_count,
                    layers: prepared.layers,
                    bytes,
                })
            },
        )
        .off_tile(),
    ]);
}
