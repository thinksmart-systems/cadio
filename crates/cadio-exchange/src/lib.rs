//! CAD format recognition, source-state/dependency handling, import, and export.
//!
//! Readers and writers translate through `cadio-model`; geometric computation
//! belongs to `cadio-kernel`. Pure-Rust implementations cover STL (ASCII and binary),
//! STEP AP214/AP242 (including rational NURBS complex instances, assemblies, CAx-IF
//! colors, and post-import diagnostics), 3MF Core 1.2.3 (OPC/ZIP STORE + IEEE CRC-32),
//! glTF 2.0 (`.glb` and self-contained `.gltf`), DXF R12 (`AC1009` + polylines),
//! and SVG 1.1 engineering drawings and 2D profile import, and Vector PDF 1.4
//! engineering drawing sheets.
//! No proprietary CAD runtime is a dependency.

mod contour2d;
pub mod drawing_import;
pub mod dxf;
pub mod gcode;
pub mod gltf;
pub mod pdf;
pub mod step;
pub mod stl;
pub mod svg;
pub mod threemf;
pub mod weld_symbol;

pub use contour2d::{DEFAULT_PROFILE_CHORD_TOLERANCE_MM, ProfileImportReport};
pub use drawing_import::{
    DEFAULT_DRAWING_CHORD_TOLERANCE_MM, import_drawing, import_drawing_bytes,
    import_dxf_drawing_str, import_svg_drawing_str,
};
pub use dxf::{
    DxfDrawing, DxfEntity, DxfError, DxfLayer, DxfPolylineVertex, DxfSheetError,
    FlatPatternDxfOutput, LAYER_BEND_DOWN, LAYER_BEND_UP, LAYER_CALLOUT, LAYER_CENTER,
    LAYER_DIMENSIONS, LAYER_GDT, LAYER_HATCH, LAYER_HIDDEN, LAYER_OUTER_CUT, LAYER_PROFILE,
    LAYER_RELIEF_CUT, LAYER_SHEET, LAYER_SILHOUETTE, LAYER_VISIBLE, dxf_flat_pattern_output,
    dxf_flat_pattern_text, dxf_profile_text, dxf_projection_text, dxf_resolved_sheet_text,
    dxf_resolved_sheet_text_with_pmi, dxf_sheet_text, dxf_to_profiles, dxf_to_profiles_with_report,
    emit_projected_pmi_dxf, layer_for_linetype, read_dxf, read_dxf_profiles,
    read_dxf_profiles_with_report, read_dxf_profiles_with_unit, read_dxf_str,
    write_dxf_flat_pattern, write_dxf_profile, write_dxf_projection, write_dxf_resolved_sheet,
    write_dxf_resolved_sheet_with_pmi, write_dxf_sheet,
};
pub use gcode::{GcodeError, GcodeOptions, GcodeUnits, rs274_text, write_rs274};
pub use gltf::{
    GltfError, GltfMaterial, GltfMeshObject, GltfNode, GltfSummary, read_glb_summary,
    read_glb_summary_bytes, write_glb, write_glb_bytes, write_gltf, write_gltf_json,
};
pub use pdf::{
    PdfError, PdfSheetError, emit_projected_pmi_pdf, pdf_drawing_annotated_bytes,
    pdf_drawing_bytes, pdf_resolved_sheet_bytes, pdf_resolved_sheet_bytes_with_pmi,
    pdf_resolved_sheet_bytes_with_welds, pdf_sheet_bytes, write_pdf_drawing,
    write_pdf_drawing_annotated, write_pdf_resolved_sheet, write_pdf_resolved_sheet_with_pmi,
    write_pdf_resolved_sheet_with_welds,
};
pub use step::{
    Assembly, ImportedStepPmi, Instance, StepError, StepExportAssembly, StepImportReport,
    StepPartSpec, StepSewingDiagnostic, parse_step_with_imported_pmi, parse_step_with_semantic_pmi,
    parse_step_with_semantic_pmi_as, read_assembly, read_assembly_with_report, read_step,
    read_step_with_report, read_step_with_semantic_pmi, read_step_with_semantic_pmi_as,
    read_surface, step_assembly_text, step_text, step_text_with_semantic_pmi,
    step_text_with_semantic_pmi_for_body, write_step, write_step_assembly,
    write_step_with_semantic_pmi, write_step_with_semantic_pmi_for_body, write_surface,
};
pub use stl::{StlError, read_ascii, read_binary, write_ascii, write_binary, write_triangles};
pub use svg::{
    SvgDrawing, SvgEntity, SvgError, SvgSheetError, read_svg, read_svg_profiles,
    read_svg_profiles_with_report, read_svg_str, render_projected_pmi_svg, svg_engineering_drawing,
    svg_engineering_drawing_annotated, svg_profile, svg_projection, svg_projection_with_welds,
    svg_resolved_sheet, svg_resolved_sheet_with_pmi, svg_resolved_sheet_with_welds, svg_sheet,
    svg_sheet_with_welds, svg_to_profiles, svg_to_profiles_with_report,
    write_svg_engineering_drawing, write_svg_engineering_drawing_annotated, write_svg_profile,
    write_svg_projection, write_svg_projection_with_welds, write_svg_resolved_sheet,
    write_svg_resolved_sheet_with_pmi, write_svg_resolved_sheet_with_welds, write_svg_sheet,
    write_svg_sheet_with_welds,
};
pub use threemf::{
    ThreeMfBuildItem, ThreeMfError, ThreeMfItem, ThreeMfMeshObject, ThreeMfModel, ThreeMfObject,
    ThreeMfUnit, ieee_crc32, placement_to_transform, read_3mf, read_3mf_bytes,
    transform_to_placement, write_3mf, write_3mf_bytes,
};
pub use weld_symbol::{PlacedWeldSymbol, emit_weld_symbol_pdf, render_weld_symbol_svg};
