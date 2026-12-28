//! DXF R12 (`AC1009`) projection, profile, sheet, and engineering drawing writers.

use std::path::Path;

use cadio_kernel::hlr::{
    DrawingAnnotations, DrawingProjection, EngineeringDrawing, OrthographicSheet, ProjectedCurve2D,
    ProjectedEdgeKind,
};
use cadio_model::{Profile, Segment, Turn, Unit};

use super::annotations::{emit_dxf_datum, emit_dxf_fcf, emit_dxf_toleranced_dim, emit_title_block};
use super::gdt::{DrawingGdtOverlay, ViewGdtAnnotations};
use super::{
    DxfEntity, DxfError, LAYER_CALLOUT, LAYER_CENTER, LAYER_DIMENSIONS, LAYER_GDT, LAYER_HATCH,
    LAYER_HIDDEN, LAYER_PROFILE, LAYER_SHEET, LAYER_SILHOUETTE, LAYER_VISIBLE, dxf_ascii_sanitize,
    is_full_circle,
};

/// Write a `DrawingProjection` as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_projection(
    proj: &DrawingProjection,
    unit: Unit,
    path: &Path,
) -> Result<(), DxfError> {
    let text = dxf_projection_text(proj, unit);
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a `DrawingProjection` to an ASCII DXF R12 (`AC1009`) string.
pub fn dxf_projection_text(proj: &DrawingProjection, unit: Unit) -> String {
    let mut entities = Vec::with_capacity(proj.segments.len());
    for seg in &proj.segments {
        let layer = layer_for_kind(seg.kind);
        entities.push(curve_to_dxf_entity(seg.curve, layer, [0.0, 0.0]));
    }
    render_dxf(unit, &entities)
}

/// Write a 2D `Profile` (outer boundary and holes) as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_profile(profile: &Profile, unit: Unit, path: &Path) -> Result<(), DxfError> {
    let text = dxf_profile_text(profile, unit);
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a 2D `Profile` (outer boundary and holes) to an ASCII DXF R12 (`AC1009`) string.
pub fn dxf_profile_text(profile: &Profile, unit: Unit) -> String {
    let mut entities = Vec::new();
    for loop_ in profile.loops() {
        for &seg in loop_ {
            entities.push(profile_segment_to_dxf(seg, LAYER_PROFILE));
        }
    }
    render_dxf(unit, &entities)
}

/// Write a 4-view third-angle `OrthographicSheet` as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_sheet(sheet: &OrthographicSheet, unit: Unit, path: &Path) -> Result<(), DxfError> {
    let text = dxf_sheet_text(sheet, unit);
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a 4-view third-angle `OrthographicSheet` to an ASCII DXF R12 (`AC1009`) string.
///
/// Places `front` at bottom-left, `top` above `front`, `right` to the right of `front`,
/// and `iso` at top-right so third-angle alignment holds without overlapping.
pub fn dxf_sheet_text(sheet: &OrthographicSheet, unit: Unit) -> String {
    let views = [&sheet.front, &sheet.top, &sheet.right, &sheet.iso];
    let left_col_w = sheet.front.bounds_size()[0].max(sheet.top.bounds_size()[0]);
    let right_col_w = sheet.right.bounds_size()[0].max(sheet.iso.bounds_size()[0]);
    let bottom_row_h = sheet.front.bounds_size()[1].max(sheet.right.bounds_size()[1]);
    let top_row_h = sheet.top.bounds_size()[1].max(sheet.iso.bounds_size()[1]);
    let max_span = left_col_w.max(right_col_w).max(bottom_row_h).max(top_row_h);
    let gap = (max_span * 0.35).max(10.0);

    // Bottom row Y-range: [0, bottom_row_h]; top row Y-range: [bottom_row_h + gap, ...].
    // Left col X-range: [0, left_col_w]; right col X-range: [left_col_w + gap, ...].
    let offsets = [
        view_offset(&sheet.front, 0.0, 0.0, left_col_w, bottom_row_h),
        view_offset(&sheet.top, 0.0, bottom_row_h + gap, left_col_w, top_row_h),
        view_offset(
            &sheet.right,
            left_col_w + gap,
            0.0,
            right_col_w,
            bottom_row_h,
        ),
        view_offset(
            &sheet.iso,
            left_col_w + gap,
            bottom_row_h + gap,
            right_col_w,
            top_row_h,
        ),
    ];

    let mut entities = Vec::new();
    for (view, offset) in views.iter().zip(offsets) {
        for seg in &view.segments {
            entities.push(curve_to_dxf_entity(
                seg.curve,
                layer_for_kind(seg.kind),
                offset,
            ));
        }
    }
    render_dxf(unit, &entities)
}

/// Write a complete `EngineeringDrawing` with tolerance and GD&T annotations as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_engineering_drawing_annotated(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
    path: &Path,
) -> Result<(), DxfError> {
    let text = dxf_engineering_drawing_annotated_text(drawing, overlay, unit);
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a complete `EngineeringDrawing` to an ASCII DXF R12 (`AC1009`) string.
pub fn dxf_engineering_drawing_text(drawing: &EngineeringDrawing, unit: Unit) -> String {
    dxf_engineering_drawing_annotated_text(drawing, &DrawingGdtOverlay::default(), unit)
}

/// Render a complete `EngineeringDrawing` with dimensional tolerances and GD&T feature control
/// frames to a 7-bit ASCII DXF R12 (`AC1009`) string.
pub fn dxf_engineering_drawing_annotated_text(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
) -> String {
    let sheet = &drawing.sheet;
    let left_col_w = sheet.front.bounds_size()[0].max(sheet.top.bounds_size()[0]);
    let right_col_w = sheet.right.bounds_size()[0].max(sheet.iso.bounds_size()[0]);
    let bottom_row_h = sheet.front.bounds_size()[1].max(sheet.right.bounds_size()[1]);
    let top_row_h = sheet.top.bounds_size()[1].max(sheet.iso.bounds_size()[1]);
    let sec_w = drawing
        .section
        .as_ref()
        .map_or(0.0, |sec| sec.bounds_size()[0]);
    let sec_h = drawing
        .section
        .as_ref()
        .map_or(0.0, |sec| sec.bounds_size()[1]);
    let max_span = left_col_w
        .max(right_col_w)
        .max(bottom_row_h)
        .max(top_row_h)
        .max(sec_w)
        .max(sec_h);
    let gap = (max_span * 0.45).max(16.0);

    let front_off = view_offset(&sheet.front, 0.0, 0.0, left_col_w, bottom_row_h);
    let top_off = view_offset(&sheet.top, 0.0, bottom_row_h + gap, left_col_w, top_row_h);
    let right_off = view_offset(
        &sheet.right,
        left_col_w + gap,
        0.0,
        right_col_w,
        bottom_row_h,
    );
    let iso_off = view_offset(
        &sheet.iso,
        left_col_w + gap,
        bottom_row_h + gap,
        right_col_w,
        top_row_h,
    );

    let mut entities = Vec::new();
    let mut emit_view = |proj: &DrawingProjection,
                         base_ann: Option<&DrawingAnnotations>,
                         gdt_ann: Option<&ViewGdtAnnotations>,
                         offset: [f64; 2]| {
        for seg in &proj.segments {
            entities.push(curve_to_dxf_entity(
                seg.curve,
                layer_for_kind(seg.kind),
                offset,
            ));
        }
        let text_h = (max_span * 0.045).clamp(1.8, 4.5);
        let default_gdt = ViewGdtAnnotations::default();
        let gdt = gdt_ann.unwrap_or(&default_gdt);
        for tdim in gdt.effective_dimensions(base_ann) {
            emit_dxf_toleranced_dim(&tdim, offset, text_h, &mut entities);
        }
        for fcf in &gdt.feature_control_frames {
            emit_dxf_fcf(fcf, offset, text_h, &mut entities);
        }
        for datum in &gdt.datums {
            emit_dxf_datum(datum, offset, text_h, &mut entities);
        }
    };

    emit_view(
        &sheet.front,
        Some(&drawing.front_annotations),
        Some(&overlay.front),
        front_off,
    );
    emit_view(
        &sheet.top,
        Some(&drawing.top_annotations),
        Some(&overlay.top),
        top_off,
    );
    emit_view(
        &sheet.right,
        Some(&drawing.right_annotations),
        Some(&overlay.right),
        right_off,
    );
    emit_view(&sheet.iso, None, None, iso_off);
    if let Some(sec) = &drawing.section {
        let sec_off = view_offset(
            sec,
            left_col_w + right_col_w + 2.0 * gap,
            bottom_row_h + gap,
            sec_w.max(10.0),
            top_row_h.max(sec_h),
        );
        emit_view(
            sec,
            drawing.section_annotations.as_ref(),
            Some(&overlay.section),
            sec_off,
        );
    }

    // Keep the title below the lower row and its dimension leaders.
    let width = (left_col_w + right_col_w + gap).max(120.0);
    emit_title_block(
        &mut entities,
        &drawing.title_block,
        (0.0, -gap - 24.0, width, 24.0),
        2.5,
    );
    render_dxf(unit, &entities)
}

fn view_offset(
    proj: &DrawingProjection,
    cell_x: f64,
    cell_y: f64,
    cell_w: f64,
    cell_h: f64,
) -> [f64; 2] {
    if proj.is_empty() {
        return [cell_x, cell_y];
    }
    let size = proj.bounds_size();
    let pad_x = (cell_w - size[0]) * 0.5;
    let pad_y = (cell_h - size[1]) * 0.5;
    [
        cell_x + pad_x - proj.bounds_min[0],
        cell_y + pad_y - proj.bounds_min[1],
    ]
}

fn layer_for_kind(kind: ProjectedEdgeKind) -> &'static str {
    match kind {
        ProjectedEdgeKind::Visible => LAYER_VISIBLE,
        ProjectedEdgeKind::Hidden => LAYER_HIDDEN,
        ProjectedEdgeKind::Silhouette => LAYER_SILHOUETTE,
        ProjectedEdgeKind::Centerline => LAYER_CENTER,
        ProjectedEdgeKind::Hatch => LAYER_HATCH,
    }
}

fn curve_to_dxf_entity(curve: ProjectedCurve2D, layer: &str, offset: [f64; 2]) -> DxfEntity {
    match curve {
        ProjectedCurve2D::Line { start, end } => DxfEntity::Line {
            layer: layer.to_owned(),
            start: [start[0] + offset[0], start[1] + offset[1]],
            end: [end[0] + offset[0], end[1] + offset[1]],
        },
        ProjectedCurve2D::Circle { center, radius } => DxfEntity::Circle {
            layer: layer.to_owned(),
            center: [center[0] + offset[0], center[1] + offset[1]],
            radius,
        },
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            // DXF ARC always sweeps CCW from start_angle_deg to end_angle_deg.
            let (s_rad, e_rad) = if ccw {
                (start_angle, end_angle)
            } else {
                (end_angle, start_angle)
            };
            DxfEntity::Arc {
                layer: layer.to_owned(),
                center: [center[0] + offset[0], center[1] + offset[1]],
                radius,
                start_angle_deg: normalize_deg(s_rad.to_degrees()),
                end_angle_deg: normalize_deg(e_rad.to_degrees()),
            }
        }
    }
}

fn profile_segment_to_dxf(seg: Segment, layer: &str) -> DxfEntity {
    match seg {
        Segment::Line { from, to } => DxfEntity::Line {
            layer: layer.to_owned(),
            start: [from.x, from.y],
            end: [to.x, to.y],
        },
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            if is_full_circle(from, to, radius) {
                DxfEntity::Circle {
                    layer: layer.to_owned(),
                    center: [centre.x, centre.y],
                    radius,
                }
            } else {
                let a_from = (from.y - centre.y).atan2(from.x - centre.x);
                let a_to = (to.y - centre.y).atan2(to.x - centre.x);
                let (s_rad, e_rad) = match turn {
                    Turn::Ccw => (a_from, a_to),
                    Turn::Cw => (a_to, a_from),
                };
                DxfEntity::Arc {
                    layer: layer.to_owned(),
                    center: [centre.x, centre.y],
                    radius,
                    start_angle_deg: normalize_deg(s_rad.to_degrees()),
                    end_angle_deg: normalize_deg(e_rad.to_degrees()),
                }
            }
        }
    }
}

pub(super) fn normalize_deg(deg: f64) -> f64 {
    let mut r = deg.rem_euclid(360.0);
    if (r - 360.0).abs() <= 1e-12 || r.abs() <= 1e-12 {
        r = 0.0;
    }
    r
}

fn insunits_code(unit: Unit) -> i32 {
    match unit {
        Unit::Inch => 1,
        Unit::Millimetre => 4,
        Unit::Centimetre => 5,
        Unit::Metre => 6,
    }
}

fn fmt_num(v: f64) -> String {
    let clean = if v.abs() < 1e-12 { 0.0 } else { v };
    format!("{clean}")
}

pub(super) fn render_dxf(unit: Unit, entities: &[DxfEntity]) -> String {
    let mut out = String::with_capacity(1024 + entities.len() * 96);
    let mut pair = |code: i32, value: &str| {
        out.push_str(&format!("{code}\n{value}\n"));
    };

    // HEADER
    pair(0, "SECTION");
    pair(2, "HEADER");
    pair(9, "$ACADVER");
    pair(1, "AC1009");
    pair(9, "$INSUNITS");
    pair(70, &insunits_code(unit).to_string());
    pair(0, "ENDSEC");

    // TABLES
    pair(0, "SECTION");
    pair(2, "TABLES");

    // LTYPE table
    pair(0, "TABLE");
    pair(2, "LTYPE");
    pair(70, "3");
    // CONTINUOUS
    pair(0, "LTYPE");
    pair(2, "CONTINUOUS");
    pair(70, "0");
    pair(3, "Solid line");
    pair(72, "65");
    pair(73, "0");
    pair(40, "0.0");
    // DASHED
    pair(0, "LTYPE");
    pair(2, "DASHED");
    pair(70, "0");
    pair(3, "Dashed __ __ __");
    pair(72, "65");
    pair(73, "2");
    pair(40, "5.0");
    pair(49, "3.0");
    pair(49, "-2.0");
    // CENTER
    pair(0, "LTYPE");
    pair(2, "CENTER");
    pair(70, "0");
    pair(3, "Center ____ _ ____ _");
    pair(72, "65");
    pair(73, "4");
    pair(40, "14.0");
    pair(49, "8.0");
    pair(49, "-2.0");
    pair(49, "2.0");
    pair(49, "-2.0");
    pair(0, "ENDTAB");

    // LAYER table: the six core layers always, and every annotation or sheet layer this
    // file draws on — a layer an entity names must exist, or a reader invents its properties.
    let used = |name: &str| entities.iter().any(|entity| entity.layer() == name);
    let mut layer_records: Vec<(&str, &str, &str)> = vec![
        (LAYER_VISIBLE, "7", "CONTINUOUS"),
        (LAYER_HIDDEN, "8", "DASHED"),
        (LAYER_SILHOUETTE, "7", "CONTINUOUS"),
        (LAYER_PROFILE, "3", "CONTINUOUS"),
        (LAYER_CENTER, "1", "CENTER"),
        (LAYER_HATCH, "8", "CONTINUOUS"),
    ];
    for (name, color, ltype) in [
        (LAYER_DIMENSIONS, "5", "CONTINUOUS"),
        (LAYER_GDT, "5", "CONTINUOUS"),
        (LAYER_CALLOUT, "5", "DASHED"),
        (LAYER_SHEET, "7", "CONTINUOUS"),
    ] {
        if used(name) {
            layer_records.push((name, color, ltype));
        }
    }
    pair(0, "TABLE");
    pair(2, "LAYER");
    pair(70, &layer_records.len().to_string());
    for (name, color, ltype) in layer_records {
        pair(0, "LAYER");
        pair(2, name);
        pair(70, "0");
        pair(62, color);
        pair(6, ltype);
    }
    pair(0, "ENDTAB");
    pair(0, "ENDSEC");

    // ENTITIES
    pair(0, "SECTION");
    pair(2, "ENTITIES");
    for entity in entities {
        match entity {
            DxfEntity::Line { layer, start, end } => {
                pair(0, "LINE");
                pair(8, layer);
                pair(10, &fmt_num(start[0]));
                pair(20, &fmt_num(start[1]));
                pair(30, "0.0");
                pair(11, &fmt_num(end[0]));
                pair(21, &fmt_num(end[1]));
                pair(31, "0.0");
            }
            DxfEntity::Arc {
                layer,
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
            } => {
                pair(0, "ARC");
                pair(8, layer);
                pair(10, &fmt_num(center[0]));
                pair(20, &fmt_num(center[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*radius));
                pair(50, &fmt_num(*start_angle_deg));
                pair(51, &fmt_num(*end_angle_deg));
            }
            DxfEntity::Circle {
                layer,
                center,
                radius,
            } => {
                pair(0, "CIRCLE");
                pair(8, layer);
                pair(10, &fmt_num(center[0]));
                pair(20, &fmt_num(center[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*radius));
            }
            DxfEntity::LwPolyline {
                layer,
                closed,
                vertices,
            } => {
                pair(0, "LWPOLYLINE");
                pair(8, layer);
                pair(90, &vertices.len().to_string());
                pair(70, if *closed { "1" } else { "0" });
                for v in vertices {
                    pair(10, &fmt_num(v.x));
                    pair(20, &fmt_num(v.y));
                    if v.bulge.abs() > 1e-12 {
                        pair(42, &fmt_num(v.bulge));
                    }
                }
            }
            DxfEntity::Polyline {
                layer,
                closed,
                vertices,
            } => {
                pair(0, "POLYLINE");
                pair(8, layer);
                pair(66, "1");
                pair(70, if *closed { "1" } else { "0" });
                for v in vertices {
                    pair(0, "VERTEX");
                    pair(8, layer);
                    pair(10, &fmt_num(v.x));
                    pair(20, &fmt_num(v.y));
                    pair(30, "0.0");
                    if v.bulge.abs() > 1e-12 {
                        pair(42, &fmt_num(v.bulge));
                    }
                }
                pair(0, "SEQEND");
                pair(8, layer);
            }
            DxfEntity::Text {
                layer,
                position,
                height,
                rotation_deg,
                halign,
                text,
            } => {
                pair(0, "TEXT");
                pair(8, layer);
                pair(10, &fmt_num(position[0]));
                pair(20, &fmt_num(position[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*height));
                if rotation_deg.is_finite() && rotation_deg.abs() > 1e-6 {
                    pair(50, &fmt_num(*rotation_deg));
                }
                if *halign != 0 {
                    pair(72, &halign.to_string());
                    pair(11, &fmt_num(position[0]));
                    pair(21, &fmt_num(position[1]));
                }
                pair(1, &dxf_ascii_sanitize(text));
            }
        }
    }
    pair(0, "ENDSEC");
    pair(0, "EOF");
    out
}
