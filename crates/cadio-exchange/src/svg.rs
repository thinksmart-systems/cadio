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

use std::f64::consts::TAU;
use std::fmt;
use std::path::Path;

use cadio_kernel::hlr::{
    DrawingAnnotations, DrawingDimension, DrawingProjection, EngineeringDrawing, OrthographicSheet,
    ProjectedCurve2D, ProjectedEdgeKind, TitleBlock,
};
use cadio_model::{Point2, Profile, Segment, Turn, Unit};

use crate::contour2d::ContourCollector;
pub use crate::dxf::{
    DatumSymbol, DimensionalTolerance, DrawingGdtOverlay, FeatureControlFrame, GdtCharacteristic,
    TolerancedDimension, ViewGdtAnnotations,
};
use cadio_kernel::hlr::{ResolvedAnnotation, ResolvedSheet};
use cadio_model::drawing::{AnnotationGeometry, DrawingError, LinetypeSemantic};

use crate::dxf::{is_full_circle, mm_per};
use crate::threemf::{escape_xml, tokenize_xml};

const MM_PER_INCH: f64 = 25.4;
const PX_PER_INCH: f64 = 96.0;
const MM_PER_PX: f64 = MM_PER_INCH / PX_PER_INCH;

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
    let text = svg_projection(proj, unit);
    std::fs::write(path, text).map_err(|error| SvgError::Io(format!("{}: {error}", path.display())))
}

/// Render a `DrawingProjection` to an SVG 1.1 string with exact physical mm `viewBox`.
pub fn svg_projection(proj: &DrawingProjection, unit: Unit) -> String {
    let scale = mm_per(unit);
    let size = proj.bounds_size();
    let w_mm = (size[0] * scale).max(1.0);
    let h_mm = (size[1] * scale).max(1.0);
    let pad = (w_mm.max(h_mm) * 0.1).max(5.0);
    let canvas_w = w_mm + 2.0 * pad;
    let canvas_h = h_mm + 2.0 * pad;

    let min_x = proj.bounds_min[0] * scale;
    let max_y = proj.bounds_max[1] * scale;
    let map_pt =
        |x_u: f64, y_u: f64| -> [f64; 2] { [pad + x_u * scale - min_x, pad + max_y - y_u * scale] };

    let mut buckets = SvgLayerBuckets::default();
    for seg in &proj.segments {
        let elem = render_curve_svg(seg.curve, scale, &map_pt);
        buckets.push_kind(seg.kind, elem);
    }

    let mut out = svg_header(canvas_w, canvas_h);
    buckets.write_layers(&mut out);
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
    let text = svg_sheet(sheet, title, unit);
    std::fs::write(path, text).map_err(|error| SvgError::Io(format!("{}: {error}", path.display())))
}

/// Render a 4-view third-angle `OrthographicSheet` (`Top` top-left, `Front` bottom-left,
/// `Right` bottom-right, `Iso` top-right) plus a structured title block in physical mm.
pub fn svg_sheet(sheet: &OrthographicSheet, title: &str, unit: Unit) -> String {
    let scale = mm_per(unit);
    let left_w = (sheet.front.bounds_size()[0].max(sheet.top.bounds_size()[0]) * scale).max(20.0);
    let right_w = (sheet.right.bounds_size()[0].max(sheet.iso.bounds_size()[0]) * scale).max(20.0);
    let top_h = (sheet.top.bounds_size()[1].max(sheet.iso.bounds_size()[1]) * scale).max(20.0);
    let bot_h = (sheet.front.bounds_size()[1].max(sheet.right.bounds_size()[1]) * scale).max(20.0);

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
    for (label, proj, cx, cy, cw, ch) in views {
        let size_mm = [proj.bounds_size()[0] * scale, proj.bounds_size()[1] * scale];
        let ox = cx + (cw - size_mm[0]) * 0.5 - proj.bounds_min[0] * scale;
        let oy = cy + (ch - size_mm[1]) * 0.5 + proj.bounds_max[1] * scale;
        let map_pt = |x_u: f64, y_u: f64| -> [f64; 2] { [ox + x_u * scale, oy - y_u * scale] };
        for seg in &proj.segments {
            let elem = render_curve_svg(seg.curve, scale, &map_pt);
            buckets.push_kind(seg.kind, elem);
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

#[derive(Default)]
struct SvgLayerBuckets {
    visible: Vec<String>,
    hidden: Vec<String>,
    silhouette: Vec<String>,
    centerline: Vec<String>,
    hatch: Vec<String>,
}

impl SvgLayerBuckets {
    fn push_kind(&mut self, kind: ProjectedEdgeKind, elem: String) {
        match kind {
            ProjectedEdgeKind::Visible => self.visible.push(elem),
            ProjectedEdgeKind::Hidden => self.hidden.push(elem),
            ProjectedEdgeKind::Silhouette => self.silhouette.push(elem),
            ProjectedEdgeKind::Centerline => self.centerline.push(elem),
            ProjectedEdgeKind::Hatch => self.hatch.push(elem),
        }
    }

    fn write_layers(&self, out: &mut String) {
        push_layer(out, "visible", None, "#000000", "0.35", &self.visible);
        push_layer(out, "hidden", Some("3,2"), "#666666", "0.25", &self.hidden);
        push_layer(out, "silhouette", None, "#000000", "0.35", &self.silhouette);
        push_layer(
            out,
            "centerline",
            Some("6,1.5,1.5,1.5"),
            "#B91C1C",
            "0.18",
            &self.centerline,
        );
        push_layer(out, "hatch", None, "#777777", "0.18", &self.hatch);
    }
}

#[derive(Clone, Copy)]
struct BoxMm {
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

impl BoxMm {
    fn width(self) -> f64 {
        (self.max_x - self.min_x).max(1.0)
    }

    fn height(self) -> f64 {
        (self.max_y - self.min_y).max(1.0)
    }
}

fn view_content_bounds_mm(
    proj: &DrawingProjection,
    annotations: Option<&DrawingAnnotations>,
    gdt: Option<&ViewGdtAnnotations>,
    scale: f64,
) -> BoxMm {
    let mut min_x = if proj.is_empty() {
        0.0
    } else {
        proj.bounds_min[0] * scale
    };
    let mut max_x = if proj.is_empty() {
        10.0
    } else {
        proj.bounds_max[0] * scale
    };
    let mut min_y = if proj.is_empty() {
        0.0
    } else {
        proj.bounds_min[1] * scale
    };
    let mut max_y = if proj.is_empty() {
        10.0
    } else {
        proj.bounds_max[1] * scale
    };

    let mut include = |x_mm: f64, y_mm: f64| {
        min_x = min_x.min(x_mm);
        max_x = max_x.max(x_mm);
        min_y = min_y.min(y_mm);
        max_y = max_y.max(y_mm);
    };

    let default_gdt = ViewGdtAnnotations::default();
    let gdt_ref = gdt.unwrap_or(&default_gdt);
    for tdim in gdt_ref.effective_dimensions(annotations) {
        let label = tdim.display_label().unwrap_or_default();
        match &tdim.dimension {
            DrawingDimension::Linear {
                start,
                end,
                offset_pos,
                ..
            } => {
                include(start[0] * scale, start[1] * scale);
                include(end[0] * scale, end[1] * scale);
                include(offset_pos[0] * scale, offset_pos[1] * scale);
                if let Some((p1, p2, _)) = linear_dim_points(
                    [start[0] * scale, start[1] * scale],
                    [end[0] * scale, end[1] * scale],
                    [offset_pos[0] * scale, offset_pos[1] * scale],
                ) {
                    let half_w = (label.chars().count() as f64 * 1.1).max(4.0);
                    include(p1[0] - half_w, p1[1] - 4.0);
                    include(p1[0] + half_w, p1[1] + 4.0);
                    include(p2[0] - half_w, p2[1] - 4.0);
                    include(p2[0] + half_w, p2[1] + 4.0);
                }
            }
            DrawingDimension::Diameter {
                center,
                radius,
                leader_angle,
                ..
            } => {
                let cx = center[0] * scale;
                let cy = center[1] * scale;
                let r = radius * scale;
                let knee_r = r + 5.5;
                let dir_x = leader_angle.cos();
                let dir_y = leader_angle.sin();
                let kx = cx + knee_r * dir_x;
                let ky = cy + knee_r * dir_y;
                let shelf_w = (label.chars().count() as f64 * 2.1).max(10.0);
                let sx = if dir_x >= 0.0 {
                    kx + shelf_w
                } else {
                    kx - shelf_w
                };
                include(cx - r, cy - r);
                include(cx + r, cy + r);
                include(kx, ky);
                include(sx, ky + 4.0);
                include(sx, ky - 2.0);
            }
            DrawingDimension::Centerline { start, end } => {
                include(start[0] * scale, start[1] * scale);
                include(end[0] * scale, end[1] * scale);
            }
        }
    }

    for fcf in &gdt_ref.feature_control_frames {
        let fx = fcf.frame_pos[0] * scale;
        let fy = fcf.frame_pos[1] * scale;
        let frame_w = fcf_width_mm(fcf);
        include(fcf.anchor[0] * scale, fcf.anchor[1] * scale);
        include(fx - 2.0, fy - 6.0);
        include(fx + frame_w + 2.0, fy + 6.0);
    }
    for datum in &gdt_ref.datums {
        include(datum.anchor[0] * scale, datum.anchor[1] * scale);
        include(
            datum.tag_pos[0] * scale - 4.0,
            datum.tag_pos[1] * scale - 4.0,
        );
        include(
            datum.tag_pos[0] * scale + 4.0,
            datum.tag_pos[1] * scale + 4.0,
        );
    }

    // Reserve breathing room around annotated view content.
    BoxMm {
        min_x: min_x - 3.0,
        max_x: max_x + 3.0,
        min_y: min_y - 3.0,
        max_y: max_y + 3.0,
    }
}

fn fcf_width_mm(fcf: &FeatureControlFrame) -> f64 {
    let cell_h = 5.4;
    let sym_w = cell_h;
    let zone_text = fcf.zone_label_utf8();
    let zone_w = (zone_text.chars().count() as f64 * 2.1 + 3.0).max(9.0);
    let datum_w = cell_h;
    sym_w + zone_w + (fcf.datums.len() as f64) * datum_w
}

#[allow(clippy::too_many_arguments)]
fn place_svg_view(
    label: &str,
    proj: &DrawingProjection,
    annotations: Option<&DrawingAnnotations>,
    gdt: Option<&ViewGdtAnnotations>,
    vbox: BoxMm,
    cell: [f64; 4],
    scale: f64,
    buckets: &mut SvgLayerBuckets,
    dim_elems: &mut Vec<String>,
    gdt_elems: &mut Vec<String>,
    view_labels: &mut Vec<String>,
) {
    let [cx, cy, cw, ch] = cell;
    let ox = cx + (cw - vbox.width()) * 0.5 - vbox.min_x;
    let oy = cy + (ch - vbox.height()) * 0.5 + vbox.max_y;
    let map_pt = |x_u: f64, y_u: f64| -> [f64; 2] { [ox + x_u * scale, oy - y_u * scale] };

    for seg in &proj.segments {
        let elem = render_curve_svg(seg.curve, scale, &map_pt);
        buckets.push_kind(seg.kind, elem);
    }

    let default_gdt = ViewGdtAnnotations::default();
    let gdt_ref = gdt.unwrap_or(&default_gdt);
    for tdim in gdt_ref.effective_dimensions(annotations) {
        let dim_label = tdim.display_label().unwrap_or_default();
        match &tdim.dimension {
            DrawingDimension::Centerline { start, end } => {
                let p0 = map_pt(start[0], start[1]);
                let p1 = map_pt(end[0], end[1]);
                buckets.centerline.push(format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                    fmt_num(p0[0]),
                    fmt_num(p0[1]),
                    fmt_num(p1[0]),
                    fmt_num(p1[1])
                ));
            }
            DrawingDimension::Linear {
                start,
                end,
                offset_pos,
                ..
            } => {
                let s = map_pt(start[0], start[1]);
                let e = map_pt(end[0], end[1]);
                let o = map_pt(offset_pos[0], offset_pos[1]);
                render_linear_dim_svg(s, e, o, &dim_label, dim_elems);
            }
            DrawingDimension::Diameter {
                center,
                radius,
                leader_angle,
                ..
            } => {
                let c = map_pt(center[0], center[1]);
                let r_mm = *radius * scale;
                render_diameter_dim_svg(c, r_mm, *leader_angle, &dim_label, dim_elems);
            }
        }
    }

    for fcf in &gdt_ref.feature_control_frames {
        let anchor = map_pt(fcf.anchor[0], fcf.anchor[1]);
        let frame_pt = map_pt(fcf.frame_pos[0], fcf.frame_pos[1]);
        render_fcf_svg(fcf, anchor, frame_pt, gdt_elems);
    }
    for datum in &gdt_ref.datums {
        let anchor = map_pt(datum.anchor[0], datum.anchor[1]);
        let tag_pt = map_pt(datum.tag_pos[0], datum.tag_pos[1]);
        render_datum_svg(datum, anchor, tag_pt, gdt_elems);
    }

    view_labels.push(format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3.5\" font-weight=\"bold\" fill=\"#333333\">{label}</text>",
        fmt_num(cx),
        fmt_num(cy + ch + 5.0)
    ));
}

fn render_fcf_svg(
    fcf: &FeatureControlFrame,
    anchor: [f64; 2],
    frame_pos: [f64; 2],
    out: &mut Vec<String>,
) {
    let box_h = 5.4;
    let sym_w = box_h;
    let zone_text = fcf.zone_label_utf8();
    let zone_w = (zone_text.chars().count() as f64 * 2.1 + 3.0).max(9.0);
    let datum_w = box_h;
    let total_w = sym_w + zone_w + (fcf.datums.len() as f64) * datum_w;
    let bx = frame_pos[0];
    let by = frame_pos[1] - box_h * 0.5;

    let attach_x = if anchor[0] < bx { bx } else { bx + total_w };
    let attach_y = by + box_h * 0.5;
    let dx = attach_x - anchor[0];
    let dy = attach_y - anchor[1];
    let len = dx.hypot(dy);
    out.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(anchor[0]),
        fmt_num(anchor[1]),
        fmt_num(attach_x),
        fmt_num(attach_y)
    ));
    if len > 1e-6 {
        out.push(svg_arrowhead(anchor, [dx / len, dy / len], 2.0, 0.7));
    }

    out.push(format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\"/>",
        fmt_num(bx),
        fmt_num(by),
        fmt_num(total_w),
        fmt_num(box_h)
    ));
    out.push(format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"3.1\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(bx + sym_w * 0.5),
        fmt_num(by + box_h * 0.72),
        escape_xml(fcf.characteristic.symbol_utf8())
    ));

    let mut cur_x = bx + sym_w;
    out.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(cur_x),
        fmt_num(by),
        fmt_num(cur_x),
        fmt_num(by + box_h)
    ));
    out.push(format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"2.9\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(cur_x + zone_w * 0.5),
        fmt_num(by + box_h * 0.70),
        escape_xml(&zone_text)
    ));
    cur_x += zone_w;

    for datum in &fcf.datums {
        out.push(format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
            fmt_num(cur_x),
            fmt_num(by),
            fmt_num(cur_x),
            fmt_num(by + box_h)
        ));
        out.push(format!(
            "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"3.0\" font-weight=\"bold\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
            fmt_num(cur_x + datum_w * 0.5),
            fmt_num(by + box_h * 0.71),
            escape_xml(datum.trim())
        ));
        cur_x += datum_w;
    }
}

fn render_datum_svg(
    datum: &DatumSymbol,
    anchor: [f64; 2],
    tag_pos: [f64; 2],
    out: &mut Vec<String>,
) {
    let box_s = 5.0;
    let dx = tag_pos[0] - anchor[0];
    let dy = tag_pos[1] - anchor[1];
    let len = dx.hypot(dy);
    let (ux, uy) = if len > 1e-6 {
        (dx / len, dy / len)
    } else {
        (0.0, -1.0)
    };
    let perp = [-uy, ux];
    let tri_h = 2.4;
    let tri_half = 1.4;
    let b1 = [
        anchor[0] + ux * tri_h + perp[0] * tri_half,
        anchor[1] + uy * tri_h + perp[1] * tri_half,
    ];
    let b2 = [
        anchor[0] + ux * tri_h - perp[0] * tri_half,
        anchor[1] + uy * tri_h - perp[1] * tri_half,
    ];
    out.push(format!(
        "<polygon points=\"{},{} {},{} {},{}\" fill=\"#1E3A8A\" stroke=\"none\"/>",
        fmt_num(anchor[0]),
        fmt_num(anchor[1]),
        fmt_num(b1[0]),
        fmt_num(b1[1]),
        fmt_num(b2[0]),
        fmt_num(b2[1])
    ));
    out.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(anchor[0]),
        fmt_num(anchor[1]),
        fmt_num(tag_pos[0]),
        fmt_num(tag_pos[1])
    ));
    out.push(format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\"/>",
        fmt_num(tag_pos[0] - box_s * 0.5),
        fmt_num(tag_pos[1] - box_s * 0.5),
        fmt_num(box_s),
        fmt_num(box_s)
    ));
    out.push(format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"3.1\" font-weight=\"bold\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(tag_pos[0]),
        fmt_num(tag_pos[1] + 1.1),
        escape_xml(datum.label.trim())
    ));
}

fn linear_dim_points(
    start: [f64; 2],
    end: [f64; 2],
    offset_pos: [f64; 2],
) -> Option<([f64; 2], [f64; 2], [f64; 2])> {
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let len = dx.hypot(dy);
    if len <= 1e-9 {
        return None;
    }
    let tx = dx / len;
    let ty = dy / len;
    let nx = -ty;
    let ny = tx;
    let signed_dist = (offset_pos[0] - start[0]) * nx + (offset_pos[1] - start[1]) * ny;
    let p1 = [start[0] + nx * signed_dist, start[1] + ny * signed_dist];
    let p2 = [end[0] + nx * signed_dist, end[1] + ny * signed_dist];
    let sign = if signed_dist >= 0.0 { 1.0 } else { -1.0 };
    Some((p1, p2, [nx * sign, ny * sign]))
}

fn svg_arrowhead(tip: [f64; 2], dir_into_line: [f64; 2], arrow_len: f64, arrow_w: f64) -> String {
    let perp = [-dir_into_line[1], dir_into_line[0]];
    let b1 = [
        tip[0] + dir_into_line[0] * arrow_len + perp[0] * arrow_w,
        tip[1] + dir_into_line[1] * arrow_len + perp[1] * arrow_w,
    ];
    let b2 = [
        tip[0] + dir_into_line[0] * arrow_len - perp[0] * arrow_w,
        tip[1] + dir_into_line[1] * arrow_len - perp[1] * arrow_w,
    ];
    format!(
        "<polygon points=\"{},{} {},{} {},{}\" fill=\"#1E3A8A\" stroke=\"none\"/>",
        fmt_num(tip[0]),
        fmt_num(tip[1]),
        fmt_num(b1[0]),
        fmt_num(b1[1]),
        fmt_num(b2[0]),
        fmt_num(b2[1])
    )
}

fn render_linear_dim_svg(
    start: [f64; 2],
    end: [f64; 2],
    offset_pos: [f64; 2],
    label: &str,
    out: &mut Vec<String>,
) {
    let Some((p1, p2, ext_dir)) = linear_dim_points(start, end, offset_pos) else {
        return;
    };
    let ext_gap = 1.0;
    let ext_over = 1.5;
    out.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(start[0] + ext_dir[0] * ext_gap),
        fmt_num(start[1] + ext_dir[1] * ext_gap),
        fmt_num(p1[0] + ext_dir[0] * ext_over),
        fmt_num(p1[1] + ext_dir[1] * ext_over)
    ));
    out.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(end[0] + ext_dir[0] * ext_gap),
        fmt_num(end[1] + ext_dir[1] * ext_gap),
        fmt_num(p2[0] + ext_dir[0] * ext_over),
        fmt_num(p2[1] + ext_dir[1] * ext_over)
    ));
    out.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(p1[0]),
        fmt_num(p1[1]),
        fmt_num(p2[0]),
        fmt_num(p2[1])
    ));

    let span = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
    if span > 1e-6 {
        let tx = (p2[0] - p1[0]) / span;
        let ty = (p2[1] - p1[1]) / span;
        let arrow_len = (span * 0.25).min(2.2);
        let arrow_w = arrow_len * 0.35;
        out.push(svg_arrowhead(p1, [tx, ty], arrow_len, arrow_w));
        out.push(svg_arrowhead(p2, [-tx, -ty], arrow_len, arrow_w));
    }

    let mid = [0.5 * (p1[0] + p2[0]), 0.5 * (p1[1] + p2[1])];
    let text_x = mid[0] + ext_dir[0] * 2.2;
    let text_y = mid[1] + ext_dir[1] * 2.2 + 1.1;
    out.push(format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"3.0\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(text_x),
        fmt_num(text_y),
        escape_xml(label)
    ));
}

fn render_diameter_dim_svg(
    center: [f64; 2],
    radius_mm: f64,
    leader_angle: f64,
    label: &str,
    out: &mut Vec<String>,
) {
    if radius_mm <= 1e-6 {
        return;
    }
    // SVG Y is inverted relative to CAD Y-up, so negate sin(leader_angle).
    let dir_x = leader_angle.cos();
    let dir_y = -leader_angle.sin();
    let rim = [center[0] + radius_mm * dir_x, center[1] + radius_mm * dir_y];
    let knee_r = radius_mm + 5.5;
    let knee = [center[0] + knee_r * dir_x, center[1] + knee_r * dir_y];
    let shelf_w = (label.len() as f64 * 2.0).max(10.0);
    let sign = if dir_x >= 0.0 { 1.0 } else { -1.0 };
    let shelf_end = [knee[0] + sign * shelf_w, knee[1]];

    out.push(format!(
        "<polyline points=\"{},{} {},{} {},{}\"/>",
        fmt_num(rim[0]),
        fmt_num(rim[1]),
        fmt_num(knee[0]),
        fmt_num(knee[1]),
        fmt_num(shelf_end[0]),
        fmt_num(shelf_end[1])
    ));
    out.push(svg_arrowhead(rim, [dir_x, dir_y], 2.0, 0.7));

    let text_x = 0.5 * (knee[0] + shelf_end[0]);
    let text_y = knee[1] - 1.0;
    out.push(format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"3.0\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(text_x),
        fmt_num(text_y),
        escape_xml(label)
    ));
}

#[allow(clippy::too_many_arguments)]
fn render_svg_title_block(
    out: &mut String,
    tb: &TitleBlock,
    unit: Unit,
    tb_x: f64,
    tb_y: f64,
    tb_w: f64,
    tb_h: f64,
    view_labels: &[String],
) {
    let title = if tb.title.trim().is_empty() {
        "Untitled"
    } else {
        tb.title.as_str()
    };
    let part_no = if tb.part_number.trim().is_empty() {
        "-"
    } else {
        tb.part_number.as_str()
    };
    let author = if tb.author.trim().is_empty() {
        "-"
    } else {
        tb.author.as_str()
    };
    let rev = if tb.revision.trim().is_empty() {
        "-"
    } else {
        tb.revision.as_str()
    };
    let units = if tb.unit_label.trim().is_empty() {
        unit.as_str()
    } else {
        tb.unit_label.as_str()
    };
    let scale = if tb.scale_label.trim().is_empty() {
        "1:1"
    } else {
        tb.scale_label.as_str()
    };

    let row1_y = tb_y + tb_h * 0.36;
    let row2_y = tb_y + tb_h * 0.68;
    let col_part_x = tb_x + tb_w * 0.68;
    let col_unit_x = tb_x + tb_w * 0.50;
    let col_scale_x = tb_x + tb_w * 0.74;

    out.push_str("  <g id=\"title-block\">\n");
    for label_line in view_labels {
        out.push_str(label_line);
        out.push('\n');
    }
    out.push_str(&format!(
        "    <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\" stroke=\"#000000\" stroke-width=\"0.4\"/>\n",
        fmt_num(tb_x),
        fmt_num(tb_y),
        fmt_num(tb_w),
        fmt_num(tb_h)
    ));
    for (x1, y1, x2, y2) in [
        (tb_x, row1_y, tb_x + tb_w, row1_y),
        (tb_x, row2_y, tb_x + tb_w, row2_y),
        (col_part_x, row1_y, col_part_x, row2_y),
        (col_unit_x, row2_y, col_unit_x, tb_y + tb_h),
        (col_scale_x, row2_y, col_scale_x, tb_y + tb_h),
    ] {
        out.push_str(&format!(
            "    <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#000000\" stroke-width=\"0.28\"/>\n",
            fmt_num(x1),
            fmt_num(y1),
            fmt_num(x2),
            fmt_num(y2)
        ));
    }
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"2.2\" fill=\"#555555\">TITLE</text>\n",
        fmt_num(tb_x + 3.0),
        fmt_num(tb_y + 3.8)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"4.2\" font-weight=\"bold\" fill=\"#000000\">{}</text>\n",
        fmt_num(tb_x + 3.0),
        fmt_num(row1_y - 2.4),
        escape_xml(title)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"2.2\" fill=\"#555555\">PART NO.</text>\n",
        fmt_num(tb_x + 3.0),
        fmt_num(row1_y + 3.6)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3.2\" fill=\"#111111\">{}</text>\n",
        fmt_num(tb_x + 3.0),
        fmt_num(row2_y - 2.0),
        escape_xml(part_no)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"2.2\" fill=\"#555555\">REV</text>\n",
        fmt_num(col_part_x + 3.0),
        fmt_num(row1_y + 3.6)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3.2\" fill=\"#111111\">{}</text>\n",
        fmt_num(col_part_x + 3.0),
        fmt_num(row2_y - 2.0),
        escape_xml(rev)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"2.2\" fill=\"#555555\">AUTHOR</text>\n",
        fmt_num(tb_x + 3.0),
        fmt_num(row2_y + 3.6)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3.0\" fill=\"#111111\">{}</text>\n",
        fmt_num(tb_x + 3.0),
        fmt_num(tb_y + tb_h - 2.0),
        escape_xml(author)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"2.2\" fill=\"#555555\">UNITS</text>\n",
        fmt_num(col_unit_x + 3.0),
        fmt_num(row2_y + 3.6)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3.0\" fill=\"#111111\">{}</text>\n",
        fmt_num(col_unit_x + 3.0),
        fmt_num(tb_y + tb_h - 2.0),
        escape_xml(units)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"2.2\" fill=\"#555555\">SCALE (THIRD-ANGLE)</text>\n",
        fmt_num(col_scale_x + 3.0),
        fmt_num(row2_y + 3.6)
    ));
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"3.0\" fill=\"#111111\">{}</text>\n",
        fmt_num(col_scale_x + 3.0),
        fmt_num(tb_y + tb_h - 2.0),
        escape_xml(scale)
    ));
    out.push_str("  </g>\n");
}

fn svg_header(width_mm: f64, height_mm: f64) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" \
         width=\"{}mm\" height=\"{}mm\" viewBox=\"0 0 {} {}\">\n",
        fmt_num(width_mm),
        fmt_num(height_mm),
        fmt_num(width_mm),
        fmt_num(height_mm)
    )
}

fn push_layer(
    out: &mut String,
    id: &str,
    dasharray: Option<&str>,
    stroke: &str,
    stroke_width: &str,
    elements: &[String],
) {
    if let Some(dash) = dasharray {
        out.push_str(&format!(
            "  <g id=\"{id}\" stroke-dasharray=\"{dash}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{stroke_width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\">\n"
        ));
    } else {
        out.push_str(&format!(
            "  <g id=\"{id}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{stroke_width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\">\n"
        ));
    }
    for elem in elements {
        out.push_str("    ");
        out.push_str(elem);
        out.push('\n');
    }
    out.push_str("  </g>\n");
}

fn render_curve_svg(
    curve: ProjectedCurve2D,
    scale: f64,
    map_pt: &dyn Fn(f64, f64) -> [f64; 2],
) -> String {
    match curve {
        ProjectedCurve2D::Line { start, end } => {
            let p0 = map_pt(start[0], start[1]);
            let p1 = map_pt(end[0], end[1]);
            format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(p0[0]),
                fmt_num(p0[1]),
                fmt_num(p1[0]),
                fmt_num(p1[1])
            )
        }
        ProjectedCurve2D::Circle { center, radius } => {
            let c = map_pt(center[0], center[1]);
            format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\"/>",
                fmt_num(c[0]),
                fmt_num(c[1]),
                fmt_num(radius * scale)
            )
        }
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let sweep = if ccw {
                (end_angle - start_angle).rem_euclid(TAU)
            } else {
                (start_angle - end_angle).rem_euclid(TAU)
            };
            if sweep <= 1e-12 || (sweep - TAU).abs() <= 1e-9 {
                let c = map_pt(center[0], center[1]);
                return format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\"/>",
                    fmt_num(c[0]),
                    fmt_num(c[1]),
                    fmt_num(radius * scale)
                );
            }
            let p0 = map_pt(
                center[0] + radius * start_angle.cos(),
                center[1] + radius * start_angle.sin(),
            );
            let p1 = map_pt(
                center[0] + radius * end_angle.cos(),
                center[1] + radius * end_angle.sin(),
            );
            let r_mm = radius * scale;
            let large_arc = if sweep > std::f64::consts::PI { 1 } else { 0 };
            // Y-up -> Y-down flips handedness: CCW in CAD becomes sweep-flag=0 in SVG.
            let sweep_flag = if ccw { 0 } else { 1 };
            format!(
                "<path d=\"M {} {} A {} {} 0 {large_arc} {sweep_flag} {} {}\"/>",
                fmt_num(p0[0]),
                fmt_num(p0[1]),
                fmt_num(r_mm),
                fmt_num(r_mm),
                fmt_num(p1[0]),
                fmt_num(p1[1])
            )
        }
    }
}

fn render_profile_segment_svg(
    seg: Segment,
    scale: f64,
    map_pt: &dyn Fn(f64, f64) -> [f64; 2],
) -> String {
    match seg {
        Segment::Line { from, to } => {
            let p0 = map_pt(from.x, from.y);
            let p1 = map_pt(to.x, to.y);
            format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(p0[0]),
                fmt_num(p0[1]),
                fmt_num(p1[0]),
                fmt_num(p1[1])
            )
        }
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            if is_full_circle(from, to, radius) {
                let c = map_pt(centre.x, centre.y);
                return format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\"/>",
                    fmt_num(c[0]),
                    fmt_num(c[1]),
                    fmt_num(radius * scale)
                );
            }
            let p0 = map_pt(from.x, from.y);
            let p1 = map_pt(to.x, to.y);
            let r_mm = radius * scale;
            let sweep = seg.sweep().abs();
            let large_arc = if sweep > std::f64::consts::PI { 1 } else { 0 };
            let sweep_flag = match turn {
                Turn::Ccw => 0,
                Turn::Cw => 1,
            };
            format!(
                "<path d=\"M {} {} A {} {} 0 {large_arc} {sweep_flag} {} {}\"/>",
                fmt_num(p0[0]),
                fmt_num(p0[1]),
                fmt_num(r_mm),
                fmt_num(r_mm),
                fmt_num(p1[0]),
                fmt_num(p1[1])
            )
        }
    }
}

fn fmt_num(v: f64) -> String {
    let clean = if v.abs() < 1e-12 { 0.0 } else { v };
    format!("{clean:.9}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

/// Why a resolved sheet could not be written as SVG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvgSheetError {
    Io(String),
    Invalid(String),
}

impl fmt::Display for SvgSheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what) | Self::Invalid(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for SvgSheetError {}

impl From<DrawingError> for SvgSheetError {
    fn from(err: DrawingError) -> Self {
        Self::Invalid(err.to_string())
    }
}

/// Write a resolved drawing sheet as SVG 1.1 in exact physical millimetres to `path`.
pub fn write_svg_resolved_sheet(sheet: &ResolvedSheet, path: &Path) -> Result<(), SvgSheetError> {
    let text = svg_resolved_sheet(sheet)?;
    std::fs::write(path, text)
        .map_err(|error| SvgSheetError::Io(format!("{}: {error}", path.display())))
}

/// Render a resolved drawing sheet to an SVG 1.1 string in exact physical millimetres.
///
/// Each [`LinetypeSemantic`] becomes its own `<g>` layer, so a reader can tell a hidden edge
/// from a callout without guessing from the stroke. Sheet coordinates are Y-up; SVG is Y-down,
/// so every point is flipped once, at placement.
pub fn svg_resolved_sheet(sheet: &ResolvedSheet) -> Result<String, SvgSheetError> {
    if !sheet.size_mm.iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err(SvgSheetError::Invalid(
            "resolved sheet size must be finite and positive".to_owned(),
        ));
    }
    for view in &sheet.views {
        let (lo, hi) = view.bounds_mm;
        if !lo.iter().chain(hi.iter()).all(|v| v.is_finite()) {
            return Err(SvgSheetError::Invalid(format!(
                "view `{}` states non-finite bounds",
                view.name
            )));
        }
    }
    // A resolved sheet is stated in millimetres and drawn in millimetres.
    let scale = 1.0;
    let [width_mm, height_mm] = sheet.size_mm;
    let flip = |p: [f64; 2]| [p[0] * scale, (height_mm - p[1]) * scale];
    let map_pt = |x: f64, y: f64| flip([x, y]);
    let radius = |r: f64| r * scale;
    let text_h = (height_mm * 0.008).clamp(2.2, 3.6);

    let mut visible = Vec::new();
    let mut hidden = Vec::new();
    let mut centerline = Vec::new();
    let mut hatch = Vec::new();
    let mut callout = Vec::new();
    let mut dimensions = Vec::new();
    let mut gdt = Vec::new();

    for view in &sheet.views {
        for curve in &view.curves {
            let elem = render_curve_svg(curve.curve, scale, &map_pt);
            match curve.linetype {
                LinetypeSemantic::VisibleThick => visible.push(elem),
                LinetypeSemantic::HiddenDashed => hidden.push(elem),
                LinetypeSemantic::Centerline => centerline.push(elem),
                LinetypeSemantic::Hatch => hatch.push(elem),
                LinetypeSemantic::Dimension => dimensions.push(elem),
                LinetypeSemantic::Callout => callout.push(elem),
            }
        }
        for item in &view.callouts {
            for curve in &item.boundary {
                callout.push(render_curve_svg(*curve, scale, &map_pt));
            }
            let attach = flip(item.attach);
            let label = flip(item.label_anchor);
            callout.push(format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(attach[0]),
                fmt_num(attach[1]),
                fmt_num(label[0]),
                fmt_num(label[1])
            ));
            callout.push(format!(
                "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#333333\" stroke=\"none\">{}</text>",
                fmt_num(label[0] + 1.5),
                fmt_num(label[1] - 1.0),
                fmt_num(text_h),
                escape_xml(&item.label)
            ));
        }
        let label_at = flip([view.bounds_mm.0[0], view.bounds_mm.0[1] - text_h * 2.0]);
        callout.push(format!(
            "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#333333\" stroke=\"none\">{}</text>",
            fmt_num(label_at[0]),
            fmt_num(label_at[1]),
            fmt_num(text_h * 1.15),
            escape_xml(&view.label)
        ));
        for annotation in &view.annotations {
            render_resolved_annotation_svg(
                annotation,
                &flip,
                radius,
                scale,
                text_h,
                &mut dimensions,
                &mut centerline,
                &mut gdt,
            );
        }
    }

    let mut out = svg_header(width_mm * scale, height_mm * scale);
    let border = flip([0.5, 0.5]);
    let far = flip([width_mm - 0.5, height_mm - 0.5]);
    out.push_str(&format!(
        "  <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"0.5\"/>\n",
        fmt_num(border[0]),
        fmt_num(far[1]),
        fmt_num(far[0] - border[0]),
        fmt_num(border[1] - far[1])
    ));
    push_layer(&mut out, "visible", None, "#000000", "0.5", &visible);
    push_layer(&mut out, "hidden", Some("3,2"), "#555555", "0.25", &hidden);
    push_layer(
        &mut out,
        "centerline",
        Some("6,1.5,1.5,1.5"),
        "#B91C1C",
        "0.18",
        &centerline,
    );
    push_layer(&mut out, "hatch", None, "#777777", "0.18", &hatch);
    push_layer(
        &mut out,
        "callout",
        Some("2,1"),
        "#333333",
        "0.22",
        &callout,
    );
    push_layer(&mut out, "dimensions", None, "#1E3A8A", "0.22", &dimensions);
    push_layer(&mut out, "gdt", None, "#1E3A8A", "0.24", &gdt);
    render_resolved_title_block_svg(&mut out, sheet, &flip, text_h, width_mm, height_mm);
    out.push_str("</svg>\n");
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn render_resolved_annotation_svg(
    annotation: &ResolvedAnnotation,
    flip: &impl Fn([f64; 2]) -> [f64; 2],
    radius: impl Fn(f64) -> f64,
    scale: f64,
    text_h: f64,
    dimensions: &mut Vec<String>,
    centerline: &mut Vec<String>,
    gdt: &mut Vec<String>,
) {
    let label =
        cadio_kernel::hlr::annotation_label(&annotation.geometry, annotation.tolerance, true);
    match &annotation.geometry {
        AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            ..
        } => {
            let s = flip(*start_mm);
            let e = flip(*end_mm);
            let o = flip(*offset_mm);
            render_linear_dim_svg(s, e, o, &label, dimensions);
        }
        AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            let c = flip(*center_mm);
            // SVG flips Y, so the leader's vertical direction reverses with it.
            render_diameter_dim_svg(c, radius(*radius_mm), -*leader_angle, &label, dimensions);
        }
        AnnotationGeometry::Radius {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            let c = flip(*center_mm);
            let r = radius(*radius_mm);
            let dir = [leader_angle.cos(), -leader_angle.sin()];
            let rim = [c[0] + r * dir[0], c[1] + r * dir[1]];
            let knee = [
                c[0] + (r + text_h * 2.4) * dir[0],
                c[1] + (r + text_h * 2.4) * dir[1],
            ];
            dimensions.push(format!(
                "<polyline points=\"{},{} {},{}\"/>",
                fmt_num(rim[0]),
                fmt_num(rim[1]),
                fmt_num(knee[0]),
                fmt_num(knee[1])
            ));
            dimensions.push(format!(
                "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
                fmt_num(knee[0] + 0.8),
                fmt_num(knee[1] - 0.8),
                fmt_num(text_h),
                escape_xml(&label)
            ));
        }
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            ..
        } => {
            let v = flip(*vertex_mm);
            let a = flip(*start_mm);
            let b = flip(*end_mm);
            let arm = (a[0] - v[0]).hypot(a[1] - v[1]) * 0.6;
            let arm = if arm > 1e-6 { arm } else { radius(3.0) };
            let normalise = |p: [f64; 2]| {
                let len = (p[0] - v[0]).hypot(p[1] - v[1]).max(1e-9);
                [
                    v[0] + (p[0] - v[0]) / len * arm,
                    v[1] + (p[1] - v[1]) / len * arm,
                ]
            };
            let a = normalise(a);
            let b = normalise(b);
            dimensions.push(format!(
                "<polyline points=\"{},{} {},{}\"/>",
                fmt_num(a[0]),
                fmt_num(a[1]),
                fmt_num(v[0]),
                fmt_num(v[1])
            ));
            dimensions.push(format!(
                "<polyline points=\"{},{} {},{}\"/>",
                fmt_num(v[0]),
                fmt_num(v[1]),
                fmt_num(b[0]),
                fmt_num(b[1])
            ));
            dimensions.push(format!(
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
                fmt_num(0.5 * (a[0] + b[0])),
                fmt_num(0.5 * (a[1] + b[1])),
                fmt_num(text_h),
                escape_xml(&label)
            ));
        }
        AnnotationGeometry::Chamfer {
            start_mm, end_mm, ..
        } => {
            let a = flip(*start_mm);
            let b = flip(*end_mm);
            dimensions.push(format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(a[0]),
                fmt_num(a[1]),
                fmt_num(b[0]),
                fmt_num(b[1])
            ));
            dimensions.push(format!(
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
                fmt_num(0.5 * (a[0] + b[0])),
                fmt_num(0.5 * (a[1] + b[1]) - 1.0),
                fmt_num(text_h),
                escape_xml(&label)
            ));
        }
        AnnotationGeometry::CenterMark {
            center_mm,
            radius_mm,
        } => {
            let c = flip(*center_mm);
            let r = radius(*radius_mm);
            for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
                centerline.push(format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                    fmt_num(c[0] - dx * r),
                    fmt_num(c[1] - dy * r),
                    fmt_num(c[0] + dx * r),
                    fmt_num(c[1] + dy * r)
                ));
            }
        }
        AnnotationGeometry::LeaderNote {
            anchor_mm,
            knee_mm,
            text,
        } => {
            let a = flip(*anchor_mm);
            let k = flip(*knee_mm);
            dimensions.push(format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(a[0]),
                fmt_num(a[1]),
                fmt_num(k[0]),
                fmt_num(k[1])
            ));
            dimensions.push(format!(
                "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
                fmt_num(k[0] + 1.0),
                fmt_num(k[1] - 1.0),
                fmt_num(text_h),
                escape_xml(text)
            ));
        }
    }
    let _ = scale;

    for datum in &annotation.datums {
        let anchor = flip(datum.anchor_mm);
        let tag = flip(datum.tag_mm);
        let box_s = text_h * 1.6;
        gdt.push(format!(
            "<polygon points=\"{},{} {},{} {},{}\" fill=\"#1E3A8A\" stroke=\"none\"/>",
            fmt_num(anchor[0]),
            fmt_num(anchor[1]),
            fmt_num(anchor[0] + box_s * 0.4),
            fmt_num(anchor[1] - box_s * 0.35),
            fmt_num(anchor[0] - box_s * 0.4),
            fmt_num(anchor[1] - box_s * 0.35)
        ));
        gdt.push(format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
            fmt_num(anchor[0]),
            fmt_num(anchor[1]),
            fmt_num(tag[0]),
            fmt_num(tag[1])
        ));
        gdt.push(format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\"/>",
            fmt_num(tag[0] - box_s * 0.5),
            fmt_num(tag[1] - box_s * 0.5),
            fmt_num(box_s),
            fmt_num(box_s)
        ));
        gdt.push(format!(
            "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
            fmt_num(tag[0]),
            fmt_num(tag[1] + text_h * 0.4),
            fmt_num(text_h),
            escape_xml(&datum.label.to_string())
        ));
    }
}

fn render_resolved_title_block_svg(
    out: &mut String,
    sheet: &ResolvedSheet,
    flip: &impl Fn([f64; 2]) -> [f64; 2],
    text_h: f64,
    width_mm: f64,
    height_mm: f64,
) {
    let w = (width_mm * 0.42).clamp(60.0, 180.0);
    let h = (height_mm * 0.14).clamp(20.0, 46.0);
    let x = width_mm - w - 4.0;
    let y = 4.0;
    let origin = flip([x, y + h]);
    let bottom = flip([x + w, y]);
    out.push_str("  <g id=\"title-block\">\n");
    out.push_str(&format!(
        "    <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\" stroke=\"#000000\" stroke-width=\"0.4\"/>\n",
        fmt_num(origin[0]),
        fmt_num(origin[1]),
        fmt_num(bottom[0] - origin[0]),
        fmt_num(bottom[1] - origin[1])
    ));
    let rule = flip([x, y + h * 0.5]);
    out.push_str(&format!(
        "    <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#000000\" stroke-width=\"0.28\"/>\n",
        fmt_num(rule[0]),
        fmt_num(rule[1]),
        fmt_num(bottom[0]),
        fmt_num(rule[1])
    ));
    let title_at = flip([x + 3.0, y + h * 0.72]);
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#000000\">{}</text>\n",
        fmt_num(title_at[0]),
        fmt_num(title_at[1]),
        fmt_num(text_h * 1.4),
        escape_xml(&sheet.title_block.title)
    ));
    let part_at = flip([x + 3.0, y + h * 0.24]);
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#111111\">{}</text>\n",
        fmt_num(part_at[0]),
        fmt_num(part_at[1]),
        fmt_num(text_h),
        escape_xml(&sheet.title_block.part_number)
    ));
    let meta_at = flip([x + w * 0.55, y + h * 0.24]);
    let meta = format!(
        "REV {} | {} | {}",
        sheet.title_block.revision, sheet.title_block.unit_label, sheet.title_block.scale_label
    );
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#111111\">{}</text>\n",
        fmt_num(meta_at[0]),
        fmt_num(meta_at[1]),
        fmt_num(text_h * 0.9),
        escape_xml(&meta)
    ));
    out.push_str("  </g>\n");
}

// ---------------------------------------------------------------------------
// Pure-Rust SVG 1.1 reader & 2D Profile extractor
// ---------------------------------------------------------------------------

/// Read an SVG 1.1 file from `path` into `SvgDrawing`.
pub fn read_svg(path: &Path) -> Result<SvgDrawing, SvgError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| SvgError::Io(format!("{}: {error}", path.display())))?;
    read_svg_str(&text)
}

/// Read an SVG 1.1 file from `path` and extract validated closed `Profile`s in `target_unit`.
pub fn read_svg_profiles(path: &Path, target_unit: Unit) -> Result<Vec<Profile>, SvgError> {
    let drawing = read_svg(path)?;
    svg_to_profiles(&drawing, target_unit)
}

/// Parse an SVG 1.1 XML string into `SvgDrawing`.
pub fn read_svg_str(text: &str) -> Result<SvgDrawing, SvgError> {
    let tags = tokenize_xml(text).map_err(|e| SvgError::MalformedXml(e.to_string()))?;
    let mut stack: Vec<String> = Vec::new();
    let mut seen_svg = false;
    let mut skip_depth = 0usize;

    let mut width_mm: Option<f64> = None;
    let mut height_mm: Option<f64> = None;
    let mut view_box: Option<[f64; 4]> = None;
    let mut user_to_mm = MM_PER_PX;
    let mut entities = Vec::new();

    for tag in &tags {
        if tag.is_open {
            let skipped_container = matches!(
                tag.name.as_str(),
                "defs" | "clipPath" | "mask" | "pattern" | "symbol"
            );
            if skip_depth > 0 || skipped_container {
                if !tag.is_close {
                    skip_depth += 1;
                    stack.push(tag.name.clone());
                }
                continue;
            }

            match tag.name.as_str() {
                "svg" => {
                    seen_svg = true;
                    width_mm = tag
                        .attrs
                        .get("width")
                        .map(|s| parse_css_length_mm(s))
                        .transpose()?;
                    height_mm = tag
                        .attrs
                        .get("height")
                        .map(|s| parse_css_length_mm(s))
                        .transpose()?;
                    view_box = tag
                        .attrs
                        .get("viewBox")
                        .map(|s| parse_view_box(s))
                        .transpose()?;

                    user_to_mm = resolve_user_to_mm(width_mm, height_mm, view_box)?;
                }
                "line" => {
                    let x1 = parse_user_coord(tag.attrs.get("x1"), user_to_mm, 0.0)?;
                    let y1 = parse_user_coord(tag.attrs.get("y1"), user_to_mm, 0.0)?;
                    let x2 = parse_user_coord(tag.attrs.get("x2"), user_to_mm, 0.0)?;
                    let y2 = parse_user_coord(tag.attrs.get("y2"), user_to_mm, 0.0)?;
                    entities.push(SvgEntity::Line { x1, y1, x2, y2 });
                }
                "rect" => {
                    let x = parse_user_coord(tag.attrs.get("x"), user_to_mm, 0.0)?;
                    let y = parse_user_coord(tag.attrs.get("y"), user_to_mm, 0.0)?;
                    let width = parse_user_coord(tag.attrs.get("width"), user_to_mm, 0.0)?;
                    let height = parse_user_coord(tag.attrs.get("height"), user_to_mm, 0.0)?;
                    let mut rx = parse_user_coord(tag.attrs.get("rx"), user_to_mm, 0.0)?;
                    let mut ry = parse_user_coord(tag.attrs.get("ry"), user_to_mm, 0.0)?;
                    if tag.attrs.contains_key("rx") && !tag.attrs.contains_key("ry") {
                        ry = rx;
                    } else if tag.attrs.contains_key("ry") && !tag.attrs.contains_key("rx") {
                        rx = ry;
                    }
                    entities.push(SvgEntity::Rect {
                        x,
                        y,
                        width,
                        height,
                        rx,
                        ry,
                    });
                }
                "circle" => {
                    let cx = parse_user_coord(tag.attrs.get("cx"), user_to_mm, 0.0)?;
                    let cy = parse_user_coord(tag.attrs.get("cy"), user_to_mm, 0.0)?;
                    let r = parse_user_coord(tag.attrs.get("r"), user_to_mm, 0.0)?;
                    entities.push(SvgEntity::Circle { cx, cy, r });
                }
                "polyline" => {
                    let raw = tag.attrs.get("points").ok_or_else(|| {
                        SvgError::MalformedXml("<polyline> missing `points`".to_owned())
                    })?;
                    entities.push(SvgEntity::Polyline {
                        points: parse_points_list(raw)?,
                    });
                }
                "polygon" => {
                    let raw = tag.attrs.get("points").ok_or_else(|| {
                        SvgError::MalformedXml("<polygon> missing `points`".to_owned())
                    })?;
                    entities.push(SvgEntity::Polygon {
                        points: parse_points_list(raw)?,
                    });
                }
                "path" => {
                    let d = tag
                        .attrs
                        .get("d")
                        .ok_or_else(|| SvgError::MalformedXml("<path> missing `d`".to_owned()))?
                        .clone();
                    entities.push(SvgEntity::Path { d });
                }
                _ => {}
            }

            if !tag.is_close {
                stack.push(tag.name.clone());
            }
        } else if tag.is_close {
            let expected = stack.pop().ok_or_else(|| {
                SvgError::MalformedXml(format!("unexpected closing tag </{}>", tag.name))
            })?;
            if expected != tag.name {
                return Err(SvgError::MalformedXml(format!(
                    "mismatched closing tag </{}> (expected </{expected}>)",
                    tag.name
                )));
            }
            skip_depth = skip_depth.saturating_sub(1);
        }
    }

    if !seen_svg {
        return Err(SvgError::MalformedXml(
            "missing <svg> root element".to_owned(),
        ));
    }
    if let Some(unclosed) = stack.last() {
        return Err(SvgError::MalformedXml(format!(
            "unclosed SVG element <{unclosed}>"
        )));
    }

    Ok(SvgDrawing {
        width_mm,
        height_mm,
        view_box,
        user_to_mm,
        entities,
    })
}

/// Convert a parsed `SvgDrawing` into closed 2D `Profile`s scaled into `target_unit`.
///
/// Flips SVG Y-down coordinates to engineering Y-up coordinates, scales by the document's
/// physical unit / `viewBox` ratio into `target_unit`, orients outer contours CCW and nested
/// holes CW, and validates every `Profile`.
pub fn svg_to_profiles(drawing: &SvgDrawing, target_unit: Unit) -> Result<Vec<Profile>, SvgError> {
    let scale = drawing.user_to_mm / mm_per(target_unit);
    let y_ref = drawing.view_box.map_or(0.0, |vb| vb[1] + vb[3]);
    let map_pt =
        |x: f64, y_down: f64| -> Point2 { Point2::new(x * scale, (y_ref - y_down) * scale) };

    let mut collector = ContourCollector::default();

    for entity in &drawing.entities {
        match entity {
            SvgEntity::Line { x1, y1, x2, y2 } => {
                let seg = Segment::Line {
                    from: map_pt(*x1, *y1),
                    to: map_pt(*x2, *y2),
                };
                collector
                    .push_open_segment(seg)
                    .map_err(SvgError::InvalidProfile)?;
            }
            SvgEntity::Circle { cx, cy, r } => {
                collector
                    .push_circle(map_pt(*cx, *cy), *r * scale)
                    .map_err(SvgError::InvalidProfile)?;
            }
            SvgEntity::Rect {
                x,
                y,
                width,
                height,
                rx,
                ry,
            } => {
                push_svg_rect(
                    &mut collector,
                    *x,
                    *y,
                    *width,
                    *height,
                    *rx,
                    *ry,
                    &map_pt,
                    scale,
                )?;
            }
            SvgEntity::Polygon { points } => {
                if points.len() < 3 {
                    return Err(SvgError::InvalidProfile(
                        "<polygon> needs at least 3 points".to_owned(),
                    ));
                }
                let mut segs = Vec::with_capacity(points.len());
                for i in 0..points.len() {
                    let from = map_pt(points[i][0], points[i][1]);
                    let to = map_pt(
                        points[(i + 1) % points.len()][0],
                        points[(i + 1) % points.len()][1],
                    );
                    if from.distance(to) > 1e-9 * (1.0 + scale) {
                        segs.push(Segment::Line { from, to });
                    }
                }
                if segs.len() < 3 {
                    return Err(SvgError::InvalidProfile(
                        "<polygon> degenerates to fewer than 3 edges".to_owned(),
                    ));
                }
                collector
                    .push_closed_loop(segs)
                    .map_err(SvgError::InvalidProfile)?;
            }
            SvgEntity::Polyline { points } => {
                if points.len() < 2 {
                    return Err(SvgError::InvalidProfile(
                        "<polyline> needs at least 2 points".to_owned(),
                    ));
                }
                let mapped: Vec<Point2> = points.iter().map(|p| map_pt(p[0], p[1])).collect();
                let max_coord = mapped
                    .iter()
                    .flat_map(|p| [p.x.abs(), p.y.abs()])
                    .fold(0.0f64, f64::max);
                let tol = 1e-6 * (1.0 + max_coord);
                let closes = mapped
                    .first()
                    .zip(mapped.last())
                    .is_some_and(|(a, b)| a.distance(*b) <= tol);
                let mut segs = Vec::new();
                for i in 0..mapped.len() - 1 {
                    if mapped[i].distance(mapped[i + 1]) > 1e-9 * (1.0 + max_coord) {
                        segs.push(Segment::Line {
                            from: mapped[i],
                            to: mapped[i + 1],
                        });
                    }
                }
                if closes && segs.len() >= 3 {
                    collector
                        .push_closed_loop(segs)
                        .map_err(SvgError::InvalidProfile)?;
                } else {
                    for seg in segs {
                        collector
                            .push_open_segment(seg)
                            .map_err(SvgError::InvalidProfile)?;
                    }
                }
            }
            SvgEntity::Path { d } => {
                push_svg_path(&mut collector, d, &map_pt, scale)?;
            }
        }
    }

    collector.build_profiles().map_err(SvgError::InvalidProfile)
}

#[allow(clippy::too_many_arguments)]
fn push_svg_rect(
    collector: &mut ContourCollector,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rx_raw: f64,
    ry_raw: f64,
    map_pt: &dyn Fn(f64, f64) -> Point2,
    scale: f64,
) -> Result<(), SvgError> {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Err(SvgError::InvalidProfile(format!(
            "<rect> width and height must be positive, got ({w}, {h})"
        )));
    }
    if rx_raw < 0.0 || ry_raw < 0.0 {
        return Err(SvgError::InvalidProfile(
            "<rect> corner radius cannot be negative".to_owned(),
        ));
    }
    let rx = rx_raw.min(w * 0.5);
    let ry = ry_raw.min(h * 0.5);
    if rx == 0.0 && ry == 0.0 {
        // Screen Y-down rect corners; map_pt flips Y into CAD Y-up.
        let p0 = map_pt(x, y);
        let p1 = map_pt(x + w, y);
        let p2 = map_pt(x + w, y + h);
        let p3 = map_pt(x, y + h);
        let segs = vec![
            Segment::Line { from: p0, to: p1 },
            Segment::Line { from: p1, to: p2 },
            Segment::Line { from: p2, to: p3 },
            Segment::Line { from: p3, to: p0 },
        ];
        return collector
            .push_closed_loop(segs)
            .map_err(SvgError::InvalidProfile);
    }

    if (rx - ry).abs() > 1e-6 * rx.max(ry).max(1.0) {
        return Err(SvgError::Unsupported(format!(
            "elliptical <rect> corners (rx={rx}, ry={ry}) are not supported"
        )));
    }

    let r_svg = rx;
    let r = r_svg * scale;
    let x0 = x;
    let x1 = x + w;
    let y0 = y;
    let y1 = y + h;

    // Trace clockwise in SVG screen coordinates -> CCW in CAD Y-up coordinates.
    let mut segs = Vec::new();
    let add_line = |segs: &mut Vec<Segment>, a: (f64, f64), b: (f64, f64)| {
        let pa = map_pt(a.0, a.1);
        let pb = map_pt(b.0, b.1);
        if pa.distance(pb) > 1e-9 * (1.0 + scale) {
            segs.push(Segment::Line { from: pa, to: pb });
        }
    };
    let add_corner = |segs: &mut Vec<Segment>, c: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        segs.push(Segment::Arc {
            centre: map_pt(c.0, c.1),
            radius: r,
            from: map_pt(a.0, a.1),
            to: map_pt(b.0, b.1),
            turn: Turn::Cw,
        });
    };

    // Top edge (left->right), top-right corner, right edge, bottom-right corner,
    // bottom edge, bottom-left corner, left edge, top-left corner.
    add_line(&mut segs, (x0 + r_svg, y0), (x1 - r_svg, y0));
    add_corner(
        &mut segs,
        (x1 - r_svg, y0 + r_svg),
        (x1 - r_svg, y0),
        (x1, y0 + r_svg),
    );
    add_line(&mut segs, (x1, y0 + r_svg), (x1, y1 - r_svg));
    add_corner(
        &mut segs,
        (x1 - r_svg, y1 - r_svg),
        (x1, y1 - r_svg),
        (x1 - r_svg, y1),
    );
    add_line(&mut segs, (x1 - r_svg, y1), (x0 + r_svg, y1));
    add_corner(
        &mut segs,
        (x0 + r_svg, y1 - r_svg),
        (x0 + r_svg, y1),
        (x0, y1 - r_svg),
    );
    add_line(&mut segs, (x0, y1 - r_svg), (x0, y0 + r_svg));
    add_corner(
        &mut segs,
        (x0 + r_svg, y0 + r_svg),
        (x0, y0 + r_svg),
        (x0 + r_svg, y0),
    );

    collector
        .push_closed_loop(segs)
        .map_err(SvgError::InvalidProfile)
}

fn push_svg_path(
    collector: &mut ContourCollector,
    d: &str,
    map_pt: &dyn Fn(f64, f64) -> Point2,
    scale: f64,
) -> Result<(), SvgError> {
    let mut parser = PathDataParser::new(d);
    let mut cur = [0.0f64; 2];
    let mut sub_start = [0.0f64; 2];
    let mut has_subpath = false;
    let mut sub_segs: Vec<Segment> = Vec::new();
    let mut cmd: Option<char> = None;

    let flush_subpath = |collector: &mut ContourCollector,
                         segs: &mut Vec<Segment>,
                         closed_cmd: bool,
                         cur_pt: [f64; 2],
                         start_pt: [f64; 2]|
     -> Result<(), SvgError> {
        if segs.is_empty() && !closed_cmd {
            return Ok(());
        }
        let p_cur = map_pt(cur_pt[0], cur_pt[1]);
        let p_start = map_pt(start_pt[0], start_pt[1]);
        let max_c = p_cur
            .x
            .abs()
            .max(p_cur.y.abs())
            .max(p_start.x.abs())
            .max(p_start.y.abs());
        let tol = 1e-6 * (1.0 + max_c);
        if closed_cmd {
            if p_cur.distance(p_start) > 1e-9 * (1.0 + max_c) {
                segs.push(Segment::Line {
                    from: p_cur,
                    to: p_start,
                });
            }
            if !segs.is_empty() {
                collector
                    .push_closed_loop(std::mem::take(segs))
                    .map_err(SvgError::InvalidProfile)?;
            }
        } else if p_cur.distance(p_start) <= tol && !segs.is_empty() {
            collector
                .push_closed_loop(std::mem::take(segs))
                .map_err(SvgError::InvalidProfile)?;
        } else {
            for seg in segs.drain(..) {
                collector
                    .push_open_segment(seg)
                    .map_err(SvgError::InvalidProfile)?;
            }
        }
        Ok(())
    };

    loop {
        parser.skip_ws_and_commas();
        if parser.is_eof() {
            break;
        }
        if let Some(ch) = parser.peek_command() {
            parser.advance();
            cmd = Some(ch);
            if ch == 'Z' || ch == 'z' {
                if has_subpath {
                    flush_subpath(collector, &mut sub_segs, true, cur, sub_start)?;
                    cur = sub_start;
                    has_subpath = false;
                }
                cmd = None;
                continue;
            }
        }
        let Some(active) = cmd else {
            return Err(SvgError::MalformedXml(format!(
                "SVG path `d` starts without command: `{d}`"
            )));
        };

        match active {
            'M' | 'm' => {
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                if has_subpath {
                    flush_subpath(collector, &mut sub_segs, false, cur, sub_start)?;
                }
                let next = if active == 'm' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                cur = next;
                sub_start = next;
                has_subpath = true;
                // Implicit subsequent coordinate pairs after M/m are L/l.
                cmd = Some(if active == 'm' { 'l' } else { 'L' });
            }
            'L' | 'l' => {
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                let next = if active == 'l' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                let p0 = map_pt(cur[0], cur[1]);
                let p1 = map_pt(next[0], next[1]);
                if p0.distance(p1) > 1e-9 * (1.0 + scale) {
                    sub_segs.push(Segment::Line { from: p0, to: p1 });
                }
                cur = next;
            }
            'H' | 'h' => {
                let x = parser.read_number()?;
                let next = [if active == 'h' { cur[0] + x } else { x }, cur[1]];
                let p0 = map_pt(cur[0], cur[1]);
                let p1 = map_pt(next[0], next[1]);
                if p0.distance(p1) > 1e-9 * (1.0 + scale) {
                    sub_segs.push(Segment::Line { from: p0, to: p1 });
                }
                cur = next;
            }
            'V' | 'v' => {
                let y = parser.read_number()?;
                let next = [cur[0], if active == 'v' { cur[1] + y } else { y }];
                let p0 = map_pt(cur[0], cur[1]);
                let p1 = map_pt(next[0], next[1]);
                if p0.distance(p1) > 1e-9 * (1.0 + scale) {
                    sub_segs.push(Segment::Line { from: p0, to: p1 });
                }
                cur = next;
            }
            'A' | 'a' => {
                let rx = parser.read_number()?.abs();
                let ry = parser.read_number()?.abs();
                let _x_rot = parser.read_number()?;
                let large_arc = parser.read_flag()?;
                let sweep_flag = parser.read_flag()?;
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                let next = if active == 'a' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                let p0 = map_pt(cur[0], cur[1]);
                let p1 = map_pt(next[0], next[1]);
                if p0.distance(p1) > 1e-9 * (1.0 + scale) {
                    if rx == 0.0 || ry == 0.0 {
                        sub_segs.push(Segment::Line { from: p0, to: p1 });
                    } else {
                        if (rx - ry).abs() > 1e-6 * rx.max(ry).max(1.0) {
                            return Err(SvgError::Unsupported(format!(
                                "elliptical SVG path arc (rx={rx}, ry={ry}) is not supported"
                            )));
                        }
                        let arc =
                            svg_arc_to_cad_segment(p0, p1, rx * scale, large_arc, sweep_flag)?;
                        sub_segs.push(arc);
                    }
                }
                cur = next;
            }
            other => {
                return Err(SvgError::Unsupported(format!(
                    "unsupported SVG path command `{other}`"
                )));
            }
        }
    }

    if has_subpath {
        flush_subpath(collector, &mut sub_segs, false, cur, sub_start)?;
    }
    Ok(())
}

/// Convert SVG endpoint-parameterized arc in Y-up CAD points to a `Segment::Arc`.
///
/// In SVG Y-down coordinates, `sweep_flag == false` (`0`) corresponds to `Turn::Ccw`
/// in Y-up engineering space, and `sweep_flag == true` (`1`) corresponds to `Turn::Cw`.
fn svg_arc_to_cad_segment(
    from: Point2,
    to: Point2,
    radius: f64,
    large_arc: bool,
    sweep_flag: bool,
) -> Result<Segment, SvgError> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err(SvgError::InvalidProfile(format!(
            "SVG arc radius must be positive, got {radius}"
        )));
    }
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let d = dx.hypot(dy);
    if d <= 1e-12 {
        return Err(SvgError::InvalidProfile(
            "degenerate zero-chord SVG arc".to_owned(),
        ));
    }
    let half_d = 0.5 * d;
    if radius + 1e-6 * half_d.max(1.0) < half_d {
        return Err(SvgError::InvalidProfile(format!(
            "SVG arc radius {radius} is too small for chord length {d}"
        )));
    }
    let r = radius.max(half_d);
    let h = (r * r - half_d * half_d).max(0.0).sqrt();
    let mid_x = 0.5 * (from.x + to.x);
    let mid_y = 0.5 * (from.y + to.y);
    let nx = -dy / d;
    let ny = dx / d;

    let turn = if sweep_flag { Turn::Cw } else { Turn::Ccw };
    // For CCW: small arc center is to the left (+n), large arc is to the right (-n).
    // For CW: small arc center is to the right (-n), large arc is to the left (+n).
    let sign = match (turn, large_arc) {
        (Turn::Ccw, false) | (Turn::Cw, true) => 1.0,
        (Turn::Ccw, true) | (Turn::Cw, false) => -1.0,
    };
    let centre = Point2::new(mid_x + sign * h * nx, mid_y + sign * h * ny);
    Ok(Segment::Arc {
        centre,
        radius: r,
        from,
        to,
        turn,
    })
}

fn resolve_user_to_mm(
    width_mm: Option<f64>,
    height_mm: Option<f64>,
    view_box: Option<[f64; 4]>,
) -> Result<f64, SvgError> {
    match (width_mm, height_mm, view_box) {
        (Some(w_mm), Some(h_mm), Some(vb)) => {
            if vb[2] <= 0.0 || vb[3] <= 0.0 {
                return Err(SvgError::MalformedXml(
                    "SVG `viewBox` width and height must be positive".to_owned(),
                ));
            }
            let sx = w_mm / vb[2];
            let sy = h_mm / vb[3];
            if (sx - sy).abs() > 1e-3 * sx.max(sy).max(1.0) {
                return Err(SvgError::Unsupported(
                    "non-uniform SVG viewBox aspect ratio is not supported".to_owned(),
                ));
            }
            Ok(sx)
        }
        (Some(w_mm), None, Some(vb)) => {
            if vb[2] <= 0.0 {
                return Err(SvgError::MalformedXml(
                    "SVG `viewBox` width must be positive".to_owned(),
                ));
            }
            Ok(w_mm / vb[2])
        }
        (None, Some(h_mm), Some(vb)) => {
            if vb[3] <= 0.0 {
                return Err(SvgError::MalformedXml(
                    "SVG `viewBox` height must be positive".to_owned(),
                ));
            }
            Ok(h_mm / vb[3])
        }
        _ => Ok(MM_PER_PX),
    }
}

fn parse_css_length_mm(raw: &str) -> Result<f64, SvgError> {
    let s = raw.trim();
    let (num_str, factor) = if let Some(n) = s.strip_suffix("mm") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("cm") {
        (n, 10.0)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, MM_PER_INCH)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, MM_PER_INCH / 72.0)
    } else if let Some(n) = s.strip_suffix("pc") {
        (n, MM_PER_INCH / 6.0)
    } else if let Some(n) = s.strip_suffix("px") {
        (n, MM_PER_PX)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 1000.0)
    } else {
        (s, MM_PER_PX)
    };
    let v: f64 = num_str
        .trim()
        .parse()
        .map_err(|_| SvgError::MalformedXml(format!("invalid SVG length `{raw}`")))?;
    if !v.is_finite() {
        return Err(SvgError::MalformedXml(format!(
            "non-finite SVG length `{raw}`"
        )));
    }
    Ok(v * factor)
}

fn parse_user_coord(raw: Option<&String>, user_to_mm: f64, default: f64) -> Result<f64, SvgError> {
    let Some(raw) = raw else {
        return Ok(default);
    };
    let s = raw.trim();
    let has_unit = ["mm", "cm", "in", "pt", "pc", "px", "m"]
        .iter()
        .any(|u| s.ends_with(u));
    if has_unit {
        let mm = parse_css_length_mm(s)?;
        return Ok(mm / user_to_mm);
    }
    let v: f64 = s
        .parse()
        .map_err(|_| SvgError::MalformedXml(format!("invalid SVG coordinate `{raw}`")))?;
    if !v.is_finite() {
        return Err(SvgError::MalformedXml(format!(
            "non-finite SVG coordinate `{raw}`"
        )));
    }
    Ok(v)
}

fn parse_view_box(raw: &str) -> Result<[f64; 4], SvgError> {
    let nums: Vec<f64> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<f64>()
                .map_err(|_| SvgError::MalformedXml(format!("invalid viewBox number `{s}`")))
        })
        .collect::<Result<_, _>>()?;
    let [x, y, w, h] = nums.as_slice() else {
        return Err(SvgError::MalformedXml(format!(
            "viewBox must have 4 numbers, got `{raw}`"
        )));
    };
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
        return Err(SvgError::MalformedXml("non-finite viewBox".to_owned()));
    }
    Ok([*x, *y, *w, *h])
}

fn parse_points_list(raw: &str) -> Result<Vec<[f64; 2]>, SvgError> {
    let mut parser = PathDataParser::new(raw);
    let mut pts = Vec::new();
    loop {
        parser.skip_ws_and_commas();
        if parser.is_eof() {
            break;
        }
        let x = parser.read_number()?;
        let y = parser.read_number()?;
        pts.push([x, y]);
    }
    Ok(pts)
}

struct PathDataParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathDataParser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn skip_ws_and_commas(&mut self) {
        while self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_whitespace() || self.bytes[self.pos] == b',')
        {
            self.pos += 1;
        }
    }

    fn peek_command(&self) -> Option<char> {
        let b = *self.bytes.get(self.pos)?;
        if b.is_ascii_alphabetic() {
            Some(b as char)
        } else {
            None
        }
    }

    fn advance(&mut self) {
        self.pos += 1;
    }

    fn read_flag(&mut self) -> Result<bool, SvgError> {
        self.skip_ws_and_commas();
        let Some(&b) = self.bytes.get(self.pos) else {
            return Err(SvgError::MalformedXml(
                "unexpected end of SVG path arc".to_owned(),
            ));
        };
        self.pos += 1;
        match b {
            b'0' => Ok(false),
            b'1' => Ok(true),
            other => Err(SvgError::MalformedXml(format!(
                "expected SVG arc flag `0` or `1`, got `{}`",
                other as char
            ))),
        }
    }

    fn read_number(&mut self) -> Result<f64, SvgError> {
        self.skip_ws_and_commas();
        let start = self.pos;
        if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
            saw_digit = true;
            self.pos += 1;
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                saw_digit = true;
                self.pos += 1;
            }
        }
        if !saw_digit {
            return Err(SvgError::MalformedXml(
                "expected number in SVG coordinate data".to_owned(),
            ));
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(SvgError::MalformedXml(
                    "malformed exponent in SVG number".to_owned(),
                ));
            }
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| SvgError::MalformedXml("non-UTF-8 SVG number".to_owned()))?;
        let val: f64 = slice
            .parse()
            .map_err(|_| SvgError::MalformedXml(format!("invalid SVG number `{slice}`")))?;
        if !val.is_finite() {
            return Err(SvgError::MalformedXml("non-finite SVG number".to_owned()));
        }
        Ok(val)
    }
}
