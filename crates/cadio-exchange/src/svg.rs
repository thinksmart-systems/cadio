//! Pure-Rust zero-dependency SVG 1.1 writer and reader for 2D projections,
//! profiles, third-angle orthographic sheets, and annotated engineering drawings.
//!
//! Writer outputs emit dimensions and `viewBox` coordinates in exact physical
//! millimetres (`width="...mm" height="...mm"`), with layered `<g>` elements
//! (`visible`, `hidden`, `silhouette`, `centerline`, `hatch`, `profile`, `dimensions`).
//!
//! Reader imports `<line>`, `<rect>` (including `rx`/`ry` rounded corners),
//! `<circle>`, `<polyline>`, `<polygon>`, and `<path d="M/m L/l H/h V/v A/a Z/z">`
//! with CSS physical unit scaling (`mm`/`cm`/`m`/`in`/`pt`/`pc`/`px` & `viewBox`)
//! and Y-down to Y-up coordinate conversion into closed `Profile`s.

mod drawing_polish;
pub mod pmi_render;
mod reader;
mod render;
mod resolved_sheet;

use std::fmt;
use std::path::Path;

use cadio_kernel::hlr::{DrawingProjection, EngineeringDrawing, OrthographicSheet};
use cadio_model::{Profile, Unit};

pub use crate::contour2d::{DEFAULT_PROFILE_CHORD_TOLERANCE_MM, ProfileImportReport};
use crate::dxf::mm_per;
pub use crate::dxf::{
    DatumSymbol, DimensionalTolerance, DrawingGdtOverlay, FeatureControlFrame, GdtCharacteristic,
    TolerancedDimension, ViewGdtAnnotations,
};
use crate::threemf::escape_xml;
pub use pmi_render::{
    render_projected_pmi_svg, svg_resolved_sheet_with_pmi, write_svg_resolved_sheet_with_pmi,
};
pub use reader::{
    read_svg, read_svg_profiles, read_svg_profiles_with_report, read_svg_str, svg_to_profiles,
    svg_to_profiles_with_report,
};
pub use resolved_sheet::{
    SvgSheetError, svg_resolved_sheet, svg_resolved_sheet_with_welds, write_svg_resolved_sheet,
    write_svg_resolved_sheet_with_welds,
};

use crate::weld_symbol::{PlacedWeldSymbol, render_weld_symbol_svg, weld_symbol_bounds};
pub(crate) use render::fmt_num;
use render::{
    SvgLayerBuckets, place_svg_view, push_layer, render_curve_svg, render_profile_segment_svg,
    render_svg_title_block, svg_header, view_content_bounds_mm,
};

pub(super) const MM_PER_INCH: f64 = 25.4;
const PX_PER_INCH: f64 = 96.0;
pub(super) const MM_PER_PX: f64 = MM_PER_INCH / PX_PER_INCH;

/// One 2D geometry element parsed from an SVG 1.1 document (coordinates in SVG user units).
#[derive(Clone, Debug, PartialEq)]
pub enum SvgEntity {
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        rx: f64,
        ry: f64,
    },
    Circle {
        cx: f64,
        cy: f64,
        r: f64,
    },
    Polyline {
        points: Vec<[f64; 2]>,
    },
    Polygon {
        points: Vec<[f64; 2]>,
    },
    Path {
        d: String,
    },
}

/// A parsed SVG 1.1 drawing with document scale and `viewBox` metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgDrawing {
    pub width_mm: Option<f64>,
    pub height_mm: Option<f64>,
    pub view_box: Option<[f64; 4]>,
    pub user_to_mm: f64,
    pub entities: Vec<SvgEntity>,
}

/// Why an SVG file could not be written, parsed, or converted into 2D profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvgError {
    Io(String),
    MalformedXml(String),
    Unsupported(String),
    InvalidProfile(String),
}

impl fmt::Display for SvgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what)
            | Self::MalformedXml(what)
            | Self::Unsupported(what)
            | Self::InvalidProfile(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for SvgError {}

/// Write a `DrawingProjection` as SVG 1.1 to `path`.
pub fn write_svg_projection(
    proj: &DrawingProjection,
    unit: Unit,
    path: &Path,
) -> Result<(), SvgError> {
    write_svg_projection_with_welds(proj, &[], unit, path)
}

/// Write a `DrawingProjection` with placed weld symbols as SVG 1.1 to `path`.
pub fn write_svg_projection_with_welds(
    proj: &DrawingProjection,
    weld_symbols: &[PlacedWeldSymbol],
    unit: Unit,
    path: &Path,
) -> Result<(), SvgError> {
    let text = svg_projection_with_welds(proj, weld_symbols, unit);
    std::fs::write(path, text).map_err(|error| SvgError::Io(format!("{}: {error}", path.display())))
}

/// Render a `DrawingProjection` to an SVG 1.1 string with exact physical mm `viewBox`.
pub fn svg_projection(proj: &DrawingProjection, unit: Unit) -> String {
    svg_projection_with_welds(proj, &[], unit)
}

/// Render a `DrawingProjection` with placed AWS A2.4 / ISO 2553 weld symbols to an SVG 1.1 string.
pub fn svg_projection_with_welds(
    proj: &DrawingProjection,
    weld_symbols: &[PlacedWeldSymbol],
    unit: Unit,
) -> String {
    let scale = mm_per(unit);
    let proj_span_mm = (proj.bounds_size()[0].max(proj.bounds_size()[1]) * scale).max(20.0);
    let weld_scale = (proj_span_mm / 180.0).clamp(1.0, 2.8);
    let mut min_x = proj.bounds_min[0] * scale;
    let mut max_x = proj.bounds_max[0] * scale;
    let mut min_y = proj.bounds_min[1] * scale;
    let mut max_y = proj.bounds_max[1] * scale;
    for ws in weld_symbols {
        let (lo, hi) = weld_symbol_bounds(ws, scale, weld_scale);
        min_x = min_x.min(lo[0]);
        max_x = max_x.max(hi[0]);
        min_y = min_y.min(lo[1]);
        max_y = max_y.max(hi[1]);
    }
    let w_mm = (max_x - min_x).max(1.0);
    let h_mm = (max_y - min_y).max(1.0);
    let pad = (w_mm.max(h_mm) * 0.1).max(5.0);
    let canvas_w = w_mm + 2.0 * pad;
    let canvas_h = h_mm + 2.0 * pad;

    let map_pt =
        |x_u: f64, y_u: f64| -> [f64; 2] { [pad + x_u * scale - min_x, pad + max_y - y_u * scale] };

    let mut buckets = SvgLayerBuckets::default();
    for seg in &proj.segments {
        let elem = render_curve_svg(seg.curve, scale, &map_pt);
        buckets.push_kind(seg.kind, elem);
    }

    let mut weld_elems = Vec::new();
    for ws in weld_symbols {
        let anchor = map_pt(ws.anchor[0], ws.anchor[1]);
        let ref_origin = map_pt(ws.ref_origin[0], ws.ref_origin[1]);
        render_weld_symbol_svg(ws, anchor, ref_origin, weld_scale, &mut weld_elems);
    }

    let mut out = svg_header(canvas_w, canvas_h);
    buckets.write_layers(&mut out);
    if !weld_elems.is_empty() {
        let weld_stroke = format!("{:.2}", 0.24 * weld_scale);
        push_layer(
            &mut out,
            "weld-symbols",
            None,
            "#0F172A",
            &weld_stroke,
            &weld_elems,
        );
    }
    out.push_str("</svg>\n");
    out
}

/// Write a 2D `Profile` (outer boundary and holes) as SVG 1.1 to `path`.
pub fn write_svg_profile(profile: &Profile, unit: Unit, path: &Path) -> Result<(), SvgError> {
    let text = svg_profile(profile, unit);
    std::fs::write(path, text).map_err(|error| SvgError::Io(format!("{}: {error}", path.display())))
}

/// Render a 2D `Profile` to an SVG 1.1 string with exact physical mm `viewBox`.
pub fn svg_profile(profile: &Profile, unit: Unit) -> String {
    let scale = mm_per(unit);
    let (low, high) = profile.bounds();
    let w_mm = ((high[0] - low[0]) * scale).max(1.0);
    let h_mm = ((high[1] - low[1]) * scale).max(1.0);
    let pad = (w_mm.max(h_mm) * 0.1).max(5.0);
    let canvas_w = w_mm + 2.0 * pad;
    let canvas_h = h_mm + 2.0 * pad;

    let min_x = low[0] * scale;
    let max_y = high[1] * scale;
    let map_pt =
        |x_u: f64, y_u: f64| -> [f64; 2] { [pad + x_u * scale - min_x, pad + max_y - y_u * scale] };

    let mut elems = Vec::new();
    for loop_ in profile.loops() {
        for &seg in loop_ {
            elems.push(render_profile_segment_svg(seg, scale, &map_pt));
        }
    }

    let mut out = svg_header(canvas_w, canvas_h);
    push_layer(&mut out, "profile", None, "#000000", "0.35", &elems);
    out.push_str("</svg>\n");
    out
}

/// Write a 4-view third-angle `OrthographicSheet` with a title block to `path`.
pub fn write_svg_sheet(
    sheet: &OrthographicSheet,
    title: &str,
    unit: Unit,
    path: &Path,
) -> Result<(), SvgError> {
    write_svg_sheet_with_welds(sheet, title, &[], unit, path)
}

/// Write a 4-view third-angle `OrthographicSheet` with placed weld symbols (attached to the
/// `FRONT` view) and a title block to `path`.
pub fn write_svg_sheet_with_welds(
    sheet: &OrthographicSheet,
    title: &str,
    front_weld_symbols: &[PlacedWeldSymbol],
    unit: Unit,
    path: &Path,
) -> Result<(), SvgError> {
    let text = svg_sheet_with_welds(sheet, title, front_weld_symbols, unit);
    std::fs::write(path, text).map_err(|error| SvgError::Io(format!("{}: {error}", path.display())))
}

/// Render a 4-view third-angle `OrthographicSheet` (`Top` top-left, `Front` bottom-left,
/// `Right` bottom-right, `Iso` top-right) plus a structured title block in physical mm.
pub fn svg_sheet(sheet: &OrthographicSheet, title: &str, unit: Unit) -> String {
    svg_sheet_with_welds(sheet, title, &[], unit)
}

/// Render a 4-view third-angle `OrthographicSheet` with placed AWS A2.4 / ISO 2553 weld symbols
/// on the `FRONT` view plus a structured title block in physical mm.
pub fn svg_sheet_with_welds(
    sheet: &OrthographicSheet,
    title: &str,
    front_weld_symbols: &[PlacedWeldSymbol],
    unit: Unit,
) -> String {
    let scale = mm_per(unit);
    let raw_span_mm = (sheet.front.bounds_size()[0]
        .max(sheet.front.bounds_size()[1])
        .max(sheet.top.bounds_size()[0])
        .max(sheet.top.bounds_size()[1])
        .max(sheet.right.bounds_size()[0])
        .max(sheet.right.bounds_size()[1])
        * scale)
        .max(20.0);
    let weld_scale = (raw_span_mm / 180.0).clamp(1.0, 2.8);
    let mut front_min_x = sheet.front.bounds_min[0] * scale;
    let mut front_max_x = sheet.front.bounds_max[0] * scale;
    let mut front_min_y = sheet.front.bounds_min[1] * scale;
    let mut front_max_y = sheet.front.bounds_max[1] * scale;
    for ws in front_weld_symbols {
        let (lo, hi) = weld_symbol_bounds(ws, scale, weld_scale);
        front_min_x = front_min_x.min(lo[0]);
        front_max_x = front_max_x.max(hi[0]);
        front_min_y = front_min_y.min(lo[1]);
        front_max_y = front_max_y.max(hi[1]);
    }
    let front_w = (front_max_x - front_min_x).max(0.0);
    let front_h = (front_max_y - front_min_y).max(0.0);

    let left_w = front_w.max(sheet.top.bounds_size()[0] * scale).max(20.0);
    let right_w = (sheet.right.bounds_size()[0].max(sheet.iso.bounds_size()[0]) * scale).max(20.0);
    let top_h = (sheet.top.bounds_size()[1].max(sheet.iso.bounds_size()[1]) * scale).max(20.0);
    let bot_h = front_h.max(sheet.right.bounds_size()[1] * scale).max(20.0);

    let max_dim = left_w.max(right_w).max(top_h).max(bot_h);
    let margin = (max_dim * 0.15).max(12.0);
    let gap = (max_dim * 0.25).max(14.0);
    let title_block_h = 28.0_f64.max(max_dim * 0.18);

    let content_w = left_w + gap + right_w;
    let sheet_w = (2.0 * margin + content_w).max(160.0);
    let sheet_h = 2.0 * margin + top_h + gap + bot_h + gap + title_block_h;

    // SVG Y increases downward:
    // - Top row (Top, Iso) spans y in [margin, margin + top_h]
    // - Bottom row (Front, Right) spans y in [margin + top_h + gap, margin + top_h + gap + bot_h]
    // - Title block sits below at bottom-right.
    let col_left_x = margin;
    let col_right_x = margin + left_w + gap;
    let row_top_y = margin;
    let row_bot_y = margin + top_h + gap;

    let mut buckets = SvgLayerBuckets::default();

    let views = [
        ("TOP", &sheet.top, col_left_x, row_top_y, left_w, top_h),
        ("ISO", &sheet.iso, col_right_x, row_top_y, right_w, top_h),
        ("FRONT", &sheet.front, col_left_x, row_bot_y, left_w, bot_h),
        (
            "RIGHT",
            &sheet.right,
            col_right_x,
            row_bot_y,
            right_w,
            bot_h,
        ),
    ];

    let mut view_labels = Vec::new();
    let mut weld_elems = Vec::new();
    for (label, proj, cx, cy, cw, ch) in views {
        let (view_w, view_h, view_min_x, view_max_y) = if label == "FRONT" {
            (front_w, front_h, front_min_x, front_max_y)
        } else {
            (
                proj.bounds_size()[0] * scale,
                proj.bounds_size()[1] * scale,
                proj.bounds_min[0] * scale,
                proj.bounds_max[1] * scale,
            )
        };
        let ox = cx + (cw - view_w) * 0.5 - view_min_x;
        let oy = cy + (ch - view_h) * 0.5 + view_max_y;
        let map_pt = |x_u: f64, y_u: f64| -> [f64; 2] { [ox + x_u * scale, oy - y_u * scale] };
        for seg in &proj.segments {
            let elem = render_curve_svg(seg.curve, scale, &map_pt);
            buckets.push_kind(seg.kind, elem);
        }
        if label == "FRONT" {
            for ws in front_weld_symbols {
                let anchor = map_pt(ws.anchor[0], ws.anchor[1]);
                let ref_origin = map_pt(ws.ref_origin[0], ws.ref_origin[1]);
                render_weld_symbol_svg(ws, anchor, ref_origin, weld_scale, &mut weld_elems);
            }
        }
        view_labels.push(format!(
            "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3.5\" fill=\"#444444\">{label}</text>",
            fmt_num(cx),
            fmt_num(cy + ch + 5.0)
        ));
    }

    let mut out = svg_header(sheet_w, sheet_h);
    // Outer drawing border
    out.push_str(&format!(
        "  <rect x=\"4\" y=\"4\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"0.5\"/>\n",
        fmt_num(sheet_w - 8.0),
        fmt_num(sheet_h - 8.0)
    ));

    buckets.write_layers(&mut out);
    if !weld_elems.is_empty() {
        let weld_stroke = format!("{:.2}", 0.24 * weld_scale);
        push_layer(
            &mut out,
            "weld-symbols",
            None,
            "#0F172A",
            &weld_stroke,
            &weld_elems,
        );
    }

    // Title block and view labels
    let tb_w = (sheet_w * 0.48).max(110.0).min(sheet_w - 8.0);
    let tb_x = sheet_w - 4.0 - tb_w;
    let tb_y = sheet_h - 4.0 - title_block_h;
    let escaped_title = escape_xml(if title.trim().is_empty() {
        "Untitled"
    } else {
        title
    });
    out.push_str("  <g id=\"title-block\">\n");
    for label_line in view_labels {
        out.push_str(&label_line);
        out.push('\n');
    }
    out.push_str(&format!(
        "    <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\" stroke=\"#000000\" stroke-width=\"0.4\"/>\n",
        fmt_num(tb_x),
        fmt_num(tb_y),
        fmt_num(tb_w),
        fmt_num(title_block_h)
    ));
    out.push_str(&format!(
        "    <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#000000\" stroke-width=\"0.3\"/>\n",
        fmt_num(tb_x),
        fmt_num(tb_y + title_block_h * 0.5),
        fmt_num(tb_x + tb_w),
        fmt_num(tb_y + title_block_h * 0.5)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"4.5\" font-weight=\"bold\" fill=\"#000000\">{escaped_title}</text>\n",
        fmt_num(tb_x + 4.0),
        fmt_num(tb_y + title_block_h * 0.34)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3.2\" fill=\"#222222\">UNIT: {}  |  SCALE: 1:1  |  THIRD-ANGLE</text>\n",
        fmt_num(tb_x + 4.0),
        fmt_num(tb_y + title_block_h * 0.82),
        unit.as_str()
    ));
    out.push_str("  </g>\n");
    out.push_str("</svg>\n");
    out
}

/// Write a complete [`EngineeringDrawing`] (orthographic views, optional section view,
/// automatic dimensions, centerlines, hatching, and title block) as SVG 1.1 to `path`.
pub fn write_svg_engineering_drawing(
    drawing: &EngineeringDrawing,
    unit: Unit,
    path: &Path,
) -> Result<(), SvgError> {
    write_svg_engineering_drawing_annotated(drawing, &DrawingGdtOverlay::default(), unit, path)
}

/// Write a complete [`EngineeringDrawing`] with dimensional tolerances and GD&T feature control
/// frames as SVG 1.1 to `path`.
pub fn write_svg_engineering_drawing_annotated(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
    path: &Path,
) -> Result<(), SvgError> {
    let text = svg_engineering_drawing_annotated(drawing, overlay, unit);
    std::fs::write(path, text).map_err(|error| SvgError::Io(format!("{}: {error}", path.display())))
}

/// Render a complete [`EngineeringDrawing`] to an SVG 1.1 string in physical millimetres.
///
/// Includes orthographic views (`TOP`, `FRONT`, `RIGHT`, `ISO`), optional `SECTION` view with
/// 45-degree `hatch` lines, `centerline` crosshairs, `Linear`/`Diameter` dimensions with `Ø`
/// callouts, and a bordered engineering title block.
pub fn svg_engineering_drawing(drawing: &EngineeringDrawing, unit: Unit) -> String {
    svg_engineering_drawing_annotated(drawing, &DrawingGdtOverlay::default(), unit)
}

/// Render a complete [`EngineeringDrawing`] with symmetric/bilateral dimensional tolerances and
/// GD&T feature control frames (`▱`, `⊥`, `◎`, `Ø`, datum `[A]`/`[A|B]`) to an SVG 1.1 string in
/// physical millimetres.
pub fn svg_engineering_drawing_annotated(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
) -> String {
    let scale = mm_per(unit);
    let top_box = view_content_bounds_mm(
        &drawing.sheet.top,
        Some(&drawing.top_annotations),
        Some(&overlay.top),
        scale,
    );
    let front_box = view_content_bounds_mm(
        &drawing.sheet.front,
        Some(&drawing.front_annotations),
        Some(&overlay.front),
        scale,
    );
    let right_box = view_content_bounds_mm(
        &drawing.sheet.right,
        Some(&drawing.right_annotations),
        Some(&overlay.right),
        scale,
    );
    let iso_box = view_content_bounds_mm(&drawing.sheet.iso, None, None, scale);
    let sec_box = drawing.section.as_ref().map(|sec| {
        view_content_bounds_mm(
            sec,
            drawing.section_annotations.as_ref(),
            Some(&overlay.section),
            scale,
        )
    });

    let left_w = top_box.width().max(front_box.width()).max(32.0);
    let mid_w = iso_box.width().max(right_box.width()).max(32.0);
    let top_h = top_box.height().max(iso_box.height()).max(26.0);
    let bot_h = front_box.height().max(right_box.height()).max(26.0);

    let max_span = left_w
        .max(mid_w)
        .max(top_h)
        .max(bot_h)
        .max(sec_box.map_or(0.0, |b| b.width().max(b.height())));
    let margin = (max_span * 0.14).max(12.0);
    let gap = (max_span * 0.20).max(14.0);
    let title_block_h = 34.0_f64.max(max_span * 0.22);

    let mut buckets = SvgLayerBuckets::default();
    let mut dim_elems = Vec::new();
    let mut gdt_elems = Vec::new();
    let mut weld_elems = Vec::new();
    let mut view_labels = Vec::new();

    let (sheet_w, sheet_h, tb_x, tb_y, tb_w) =
        if let (Some(sec_proj), Some(sec_b)) = (&drawing.section, sec_box) {
            let right_col_w = sec_b.width().max(110.0);
            let eff_top_h = top_h.max(sec_b.height());
            let eff_bot_h = bot_h.max(title_block_h + 10.0);

            let col0_x = margin;
            let col1_x = margin + left_w + gap;
            let col2_x = col1_x + mid_w + gap;
            let row0_y = margin;
            let row1_y = margin + eff_top_h + gap;

            let cells = [
                (
                    "TOP",
                    &drawing.sheet.top,
                    Some(&drawing.top_annotations),
                    Some(&overlay.top),
                    top_box,
                    col0_x,
                    row0_y,
                    left_w,
                    eff_top_h,
                ),
                (
                    "ISO",
                    &drawing.sheet.iso,
                    None,
                    None,
                    iso_box,
                    col1_x,
                    row0_y,
                    mid_w,
                    eff_top_h,
                ),
                (
                    "SECTION",
                    sec_proj,
                    drawing.section_annotations.as_ref(),
                    Some(&overlay.section),
                    sec_b,
                    col2_x,
                    row0_y,
                    right_col_w,
                    eff_top_h,
                ),
                (
                    "FRONT",
                    &drawing.sheet.front,
                    Some(&drawing.front_annotations),
                    Some(&overlay.front),
                    front_box,
                    col0_x,
                    row1_y,
                    left_w,
                    eff_bot_h,
                ),
                (
                    "RIGHT",
                    &drawing.sheet.right,
                    Some(&drawing.right_annotations),
                    Some(&overlay.right),
                    right_box,
                    col1_x,
                    row1_y,
                    mid_w,
                    eff_bot_h,
                ),
            ];

            for (label, proj, ann, gdt, vbox, cx, cy, cw, ch) in cells {
                place_svg_view(
                    label,
                    proj,
                    ann,
                    gdt,
                    vbox,
                    [cx, cy, cw, ch],
                    scale,
                    &mut buckets,
                    &mut dim_elems,
                    &mut gdt_elems,
                    &mut weld_elems,
                    &mut view_labels,
                );
            }

            let total_w = (col2_x + right_col_w + margin).max(210.0);
            let total_h = row1_y + eff_bot_h + margin;
            let tb_w = right_col_w.min(total_w - 8.0);
            let tb_x = total_w - 4.0 - tb_w;
            let tb_y = total_h - 4.0 - title_block_h;
            (total_w, total_h, tb_x, tb_y, tb_w)
        } else {
            let col0_x = margin;
            let col1_x = margin + left_w + gap;
            let row0_y = margin;
            let row1_y = margin + top_h + gap;

            let cells = [
                (
                    "TOP",
                    &drawing.sheet.top,
                    Some(&drawing.top_annotations),
                    Some(&overlay.top),
                    top_box,
                    col0_x,
                    row0_y,
                    left_w,
                    top_h,
                ),
                (
                    "ISO",
                    &drawing.sheet.iso,
                    None,
                    None,
                    iso_box,
                    col1_x,
                    row0_y,
                    mid_w,
                    top_h,
                ),
                (
                    "FRONT",
                    &drawing.sheet.front,
                    Some(&drawing.front_annotations),
                    Some(&overlay.front),
                    front_box,
                    col0_x,
                    row1_y,
                    left_w,
                    bot_h,
                ),
                (
                    "RIGHT",
                    &drawing.sheet.right,
                    Some(&drawing.right_annotations),
                    Some(&overlay.right),
                    right_box,
                    col1_x,
                    row1_y,
                    mid_w,
                    bot_h,
                ),
            ];

            for (label, proj, ann, gdt, vbox, cx, cy, cw, ch) in cells {
                place_svg_view(
                    label,
                    proj,
                    ann,
                    gdt,
                    vbox,
                    [cx, cy, cw, ch],
                    scale,
                    &mut buckets,
                    &mut dim_elems,
                    &mut gdt_elems,
                    &mut weld_elems,
                    &mut view_labels,
                );
            }

            let total_w = (2.0 * margin + left_w + gap + mid_w).max(175.0);
            let total_h = row1_y + bot_h + gap + title_block_h + 6.0;
            let tb_w = (total_w * 0.56).max(120.0).min(total_w - 8.0);
            let tb_x = total_w - 4.0 - tb_w;
            let tb_y = total_h - 4.0 - title_block_h;
            (total_w, total_h, tb_x, tb_y, tb_w)
        };

    let mut out = svg_header(sheet_w, sheet_h);
    out.push_str(&format!(
        "  <rect x=\"4\" y=\"4\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"0.5\"/>\n",
        fmt_num(sheet_w - 8.0),
        fmt_num(sheet_h - 8.0)
    ));

    buckets.write_layers(&mut out);

    out.push_str("  <g id=\"dimensions\" fill=\"none\" stroke=\"#1E3A8A\" stroke-width=\"0.22\" stroke-linecap=\"round\" stroke-linejoin=\"round\">\n");
    for elem in &dim_elems {
        out.push_str("    ");
        out.push_str(elem);
        out.push('\n');
    }
    out.push_str("  </g>\n");

    if !gdt_elems.is_empty() {
        out.push_str("  <g id=\"gdt\" fill=\"none\" stroke=\"#1E3A8A\" stroke-width=\"0.24\" stroke-linecap=\"round\" stroke-linejoin=\"round\">\n");
        for elem in &gdt_elems {
            out.push_str("    ");
            out.push_str(elem);
            out.push('\n');
        }
        out.push_str("  </g>\n");
    }

    if !weld_elems.is_empty() {
        push_layer(
            &mut out,
            "weld-symbols",
            None,
            "#0F172A",
            "0.24",
            &weld_elems,
        );
    }

    render_svg_title_block(
        &mut out,
        &drawing.title_block,
        unit,
        tb_x,
        tb_y,
        tb_w,
        title_block_h,
        &view_labels,
    );
    out.push_str("</svg>\n");
    out
}
