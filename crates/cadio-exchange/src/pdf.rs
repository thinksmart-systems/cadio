//! Pure-Rust zero-dependency Vector PDF 1.4 engineering drawing exporter.
//!
//! Emits byte-deterministic `%PDF-1.4` documents on ISO A4 (`841.89 × 595.28 pt`) or
//! ISO A3 (`1190.55 × 841.89 pt`) landscape pages using built-in Type1 `/Helvetica` and
//! `/Helvetica-Bold` fonts (`/WinAnsiEncoding`, mapping `Ø` to `\330`), exact 4-segment
//! cubic Bezier (`c`) approximations for circles and circular arcs, dashed hidden and
//! dash-dot centerline patterns, 45-degree section hatching, linear/diameter dimensions,
//! a bordered engineering title block, and exact 20-byte `xref` offsets.

use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::{self, Write as _};
use std::path::Path;

use cadio_kernel::hlr::{
    DrawingAnnotations, DrawingDimension, DrawingProjection, EngineeringDrawing, OrthographicSheet,
    ProjectedCurve2D, ProjectedEdgeKind, TitleBlock,
};
use cadio_model::Unit;

use cadio_kernel::hlr::{ResolvedAnnotation, ResolvedSheet};
use cadio_model::drawing::{AnnotationGeometry, DrawingError, LinetypeSemantic};

use crate::dxf::mm_per;
pub use crate::dxf::{
    DatumSymbol, DimensionalTolerance, DrawingGdtOverlay, FeatureControlFrame, GdtCharacteristic,
    TolerancedDimension, ViewGdtAnnotations,
};

const PT_PER_MM: f64 = 72.0 / 25.4;
const A4_LANDSCAPE_PT: [f64; 2] = [841.89, 595.28];
const A3_LANDSCAPE_PT: [f64; 2] = [1190.55, 841.89];
const PAGE_MARGIN_PT: f64 = 24.0;
const TITLE_BLOCK_H_PT: f64 = 86.0;
const TITLE_BLOCK_W_PT: f64 = 285.0;

/// Why a vector PDF 1.4 drawing could not be generated or written to disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfError {
    /// File system or destination write error.
    Io(String),
    /// Invalid or non-finite drawing data or destination path.
    InvalidInput(String),
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what) | Self::InvalidInput(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for PdfError {}

/// Write a complete [`EngineeringDrawing`] as a vector `%PDF-1.4` document to `path`.
pub fn write_pdf_drawing(
    drawing: &EngineeringDrawing,
    unit: Unit,
    path: &Path,
) -> Result<(), PdfError> {
    write_pdf_drawing_annotated(drawing, &DrawingGdtOverlay::default(), unit, path)
}

/// Write a complete [`EngineeringDrawing`] with dimensional tolerances and GD&T feature control
/// frames as a vector `%PDF-1.4` document to `path`.
pub fn write_pdf_drawing_annotated(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
    path: &Path,
) -> Result<(), PdfError> {
    if path.as_os_str().is_empty() {
        return Err(PdfError::InvalidInput(
            "PDF output path cannot be empty".to_owned(),
        ));
    }
    let bytes = pdf_drawing_annotated_bytes(drawing, overlay, unit)?;
    std::fs::write(path, bytes)
        .map_err(|error| PdfError::Io(format!("{}: {error}", path.display())))
}

/// Render a 4-view third-angle [`OrthographicSheet`] as byte-deterministic `%PDF-1.4` bytes.
pub fn pdf_sheet_bytes(
    sheet: &OrthographicSheet,
    title: &str,
    unit: Unit,
) -> Result<Vec<u8>, PdfError> {
    let title_block = TitleBlock {
        title: if title.trim().is_empty() {
            "Engineering Drawing".to_owned()
        } else {
            title.to_owned()
        },
        unit_label: unit.as_str().to_owned(),
        ..TitleBlock::default()
    };
    let drawing = EngineeringDrawing {
        title_block,
        sheet: sheet.clone(),
        front_annotations: DrawingAnnotations::default(),
        top_annotations: DrawingAnnotations::default(),
        right_annotations: DrawingAnnotations::default(),
        section: None,
        section_annotations: None,
    };
    pdf_drawing_bytes(&drawing, unit)
}

/// Render a complete [`EngineeringDrawing`] as byte-deterministic `%PDF-1.4` bytes.
pub fn pdf_drawing_bytes(drawing: &EngineeringDrawing, unit: Unit) -> Result<Vec<u8>, PdfError> {
    pdf_drawing_annotated_bytes(drawing, &DrawingGdtOverlay::default(), unit)
}

/// Render a complete [`EngineeringDrawing`] with symmetric/bilateral tolerances and GD&T feature
/// control frames as byte-deterministic `%PDF-1.4` bytes.
pub fn pdf_drawing_annotated_bytes(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
) -> Result<Vec<u8>, PdfError> {
    validate_drawing(drawing, overlay)?;

    let unit_to_pt = mm_per(unit) * PT_PER_MM;
    let views_natural = NaturalLayout::measure(drawing, overlay, unit_to_pt);
    let [page_w, page_h] = choose_media_box(drawing, &views_natural);

    let stream = render_content_stream(
        drawing,
        overlay,
        unit,
        unit_to_pt,
        &views_natural,
        page_w,
        page_h,
    );
    Ok(assemble_pdf_14(page_w, page_h, stream.as_bytes()))
}

struct NaturalLayout {
    top: ViewExtent,
    front: ViewExtent,
    right: ViewExtent,
    iso: ViewExtent,
    section: Option<ViewExtent>,
}

#[derive(Clone, Copy)]
struct ViewExtent {
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

impl ViewExtent {
    fn width(self) -> f64 {
        (self.max_x - self.min_x).max(12.0)
    }

    fn height(self) -> f64 {
        (self.max_y - self.min_y).max(12.0)
    }

    fn scaled(self, factor: f64) -> Self {
        Self {
            min_x: self.min_x * factor,
            max_x: self.max_x * factor,
            min_y: self.min_y * factor,
            max_y: self.max_y * factor,
        }
    }
}

impl NaturalLayout {
    fn measure(drawing: &EngineeringDrawing, overlay: &DrawingGdtOverlay, unit_to_pt: f64) -> Self {
        Self {
            top: measure_view(
                &drawing.sheet.top,
                Some(&drawing.top_annotations),
                Some(&overlay.top),
                unit_to_pt,
            ),
            front: measure_view(
                &drawing.sheet.front,
                Some(&drawing.front_annotations),
                Some(&overlay.front),
                unit_to_pt,
            ),
            right: measure_view(
                &drawing.sheet.right,
                Some(&drawing.right_annotations),
                Some(&overlay.right),
                unit_to_pt,
            ),
            iso: measure_view(&drawing.sheet.iso, None, None, unit_to_pt),
            section: drawing.section.as_ref().map(|sec| {
                measure_view(
                    sec,
                    drawing.section_annotations.as_ref(),
                    Some(&overlay.section),
                    unit_to_pt,
                )
            }),
        }
    }
}

fn measure_view(
    proj: &DrawingProjection,
    annotations: Option<&DrawingAnnotations>,
    gdt: Option<&ViewGdtAnnotations>,
    unit_to_pt: f64,
) -> ViewExtent {
    let mut min_x = if proj.is_empty() {
        0.0
    } else {
        proj.bounds_min[0] * unit_to_pt
    };
    let mut max_x = if proj.is_empty() {
        20.0
    } else {
        proj.bounds_max[0] * unit_to_pt
    };
    let mut min_y = if proj.is_empty() {
        0.0
    } else {
        proj.bounds_min[1] * unit_to_pt
    };
    let mut max_y = if proj.is_empty() {
        20.0
    } else {
        proj.bounds_max[1] * unit_to_pt
    };

    let mut include = |x: f64, y: f64| {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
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
                let s = [start[0] * unit_to_pt, start[1] * unit_to_pt];
                let e = [end[0] * unit_to_pt, end[1] * unit_to_pt];
                let o = [offset_pos[0] * unit_to_pt, offset_pos[1] * unit_to_pt];
                include(s[0], s[1]);
                include(e[0], e[1]);
                include(o[0], o[1]);
                if let Some((p1, p2, _)) = linear_dim_points(s, e, o) {
                    let pad_x = (label.chars().count() as f64 * 2.8).max(10.0);
                    include(p1[0] - pad_x, p1[1] - 10.0);
                    include(p1[0] + pad_x, p1[1] + 10.0);
                    include(p2[0] - pad_x, p2[1] - 10.0);
                    include(p2[0] + pad_x, p2[1] + 10.0);
                }
            }
            DrawingDimension::Diameter {
                center,
                radius,
                leader_angle,
                ..
            } => {
                let cx = center[0] * unit_to_pt;
                let cy = center[1] * unit_to_pt;
                let r = radius * unit_to_pt;
                let knee_r = r + 14.0;
                let dir_x = leader_angle.cos();
                let dir_y = leader_angle.sin();
                let kx = cx + knee_r * dir_x;
                let ky = cy + knee_r * dir_y;
                let shelf_w = (label.chars().count() as f64 * 5.2).max(26.0);
                let sx = if dir_x >= 0.0 {
                    kx + shelf_w
                } else {
                    kx - shelf_w
                };
                include(cx - r, cy - r);
                include(cx + r, cy + r);
                include(kx, ky);
                include(sx, ky + 10.0);
                include(sx, ky - 4.0);
            }
            DrawingDimension::Centerline { start, end } => {
                include(start[0] * unit_to_pt, start[1] * unit_to_pt);
                include(end[0] * unit_to_pt, end[1] * unit_to_pt);
            }
        }
    }

    for fcf in &gdt_ref.feature_control_frames {
        let fx = fcf.frame_pos[0] * unit_to_pt;
        let fy = fcf.frame_pos[1] * unit_to_pt;
        let w = pdf_fcf_width_pt(fcf);
        include(fcf.anchor[0] * unit_to_pt, fcf.anchor[1] * unit_to_pt);
        include(fx - 4.0, fy - 12.0);
        include(fx + w + 4.0, fy + 12.0);
    }
    for datum in &gdt_ref.datums {
        include(datum.anchor[0] * unit_to_pt, datum.anchor[1] * unit_to_pt);
        include(
            datum.tag_pos[0] * unit_to_pt - 10.0,
            datum.tag_pos[1] * unit_to_pt - 10.0,
        );
        include(
            datum.tag_pos[0] * unit_to_pt + 10.0,
            datum.tag_pos[1] * unit_to_pt + 10.0,
        );
    }

    ViewExtent {
        min_x: min_x - 8.0,
        max_x: max_x + 8.0,
        min_y: min_y - 8.0,
        max_y: max_y + 8.0,
    }
}

fn pdf_fcf_width_pt(fcf: &FeatureControlFrame) -> f64 {
    let cell_h = 15.0;
    let sym_w = cell_h;
    let zone_text = fcf.zone_label_utf8();
    let zone_w = (zone_text.chars().count() as f64 * 5.0 + 8.0).max(24.0);
    sym_w + zone_w + (fcf.datums.len() as f64) * cell_h
}

fn choose_media_box(drawing: &EngineeringDrawing, natural: &NaturalLayout) -> [f64; 2] {
    if drawing.section.is_some() {
        return A3_LANDSCAPE_PT;
    }
    let left_w = natural.top.width().max(natural.front.width());
    let right_w = natural.iso.width().max(natural.right.width());
    let top_h = natural.top.height().max(natural.iso.height());
    let bot_h = natural.front.height().max(natural.right.height());
    let avail_w = A4_LANDSCAPE_PT[0] - 2.0 * PAGE_MARGIN_PT - 48.0;
    let avail_h = A4_LANDSCAPE_PT[1] - 2.0 * PAGE_MARGIN_PT - TITLE_BLOCK_H_PT - 52.0;
    if left_w + right_w > avail_w || top_h + bot_h > avail_h {
        A3_LANDSCAPE_PT
    } else {
        A4_LANDSCAPE_PT
    }
}

#[derive(Default)]
struct PdfLayerOps {
    visible: String,
    silhouette: String,
    hidden: String,
    centerline: String,
    hatch: String,
    dimensions: String,
    labels: String,
}

fn render_content_stream(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
    unit_to_pt: f64,
    natural: &NaturalLayout,
    page_w: f64,
    page_h: f64,
) -> String {
    let mut ops = PdfLayerOps::default();
    let inner_x = PAGE_MARGIN_PT;
    let inner_y = PAGE_MARGIN_PT;
    let inner_w = page_w - 2.0 * PAGE_MARGIN_PT;
    let inner_h = page_h - 2.0 * PAGE_MARGIN_PT;
    let pad = 24.0;
    let gap = 28.0;

    if let Some(sec_proj) = &drawing.section {
        let sec_nat = natural.section.expect("section extent");
        let left_w_nat = natural.top.width().max(natural.front.width());
        let mid_w_nat = natural.iso.width().max(natural.right.width());
        let sec_w_nat = sec_nat.width();
        let top_h_nat = natural
            .top
            .height()
            .max(natural.iso.height())
            .max(sec_nat.height());
        let bot_h_nat = natural.front.height().max(natural.right.height());

        let avail_w = (inner_w - 2.0 * pad - 2.0 * gap).max(60.0);
        let avail_h = (inner_h - 2.0 * pad - gap - 22.0).max(60.0);
        let fit_w = avail_w / (left_w_nat + mid_w_nat + sec_w_nat).max(1.0);
        let fit_h = avail_h / (top_h_nat + bot_h_nat).max(1.0);
        let fit = fit_w.min(fit_h).min(1.0);

        let top_e = natural.top.scaled(fit);
        let front_e = natural.front.scaled(fit);
        let right_e = natural.right.scaled(fit);
        let iso_e = natural.iso.scaled(fit);
        let sec_e = sec_nat.scaled(fit);

        let left_w = top_e.width().max(front_e.width());
        let mid_w = iso_e.width().max(right_e.width());
        let col2_w = sec_e.width().max(TITLE_BLOCK_W_PT);
        let total_cols_w = left_w + mid_w + col2_w + 2.0 * gap;
        // Re-clamp col2_w if title block pushes total width past inner area.
        let (scale_adj, left_w, mid_w, right_col_w) = if total_cols_w > inner_w - 2.0 * pad {
            let max_views_w = (inner_w - 2.0 * pad - 2.0 * gap - TITLE_BLOCK_W_PT).max(60.0);
            let s2 = (max_views_w / (left_w + mid_w).max(1.0)).min(1.0);
            (s2, left_w * s2, mid_w * s2, TITLE_BLOCK_W_PT)
        } else {
            (1.0, left_w, mid_w, col2_w)
        };
        let eff_fit = fit * scale_adj;
        let top_e = natural.top.scaled(eff_fit);
        let front_e = natural.front.scaled(eff_fit);
        let right_e = natural.right.scaled(eff_fit);
        let iso_e = natural.iso.scaled(eff_fit);
        let sec_e = natural.section.expect("sec").scaled(eff_fit);

        let top_h = top_e.height().max(iso_e.height()).max(sec_e.height());
        let bot_h = front_e
            .height()
            .max(right_e.height())
            .max(TITLE_BLOCK_H_PT + 10.0);

        let col0_x = inner_x + pad;
        let col1_x = col0_x + left_w + gap;
        let col2_x = inner_x + inner_w - pad - right_col_w;
        let row_bot_y = inner_y + pad;
        let row_top_y = (inner_y + inner_h - pad - top_h).max(row_bot_y + bot_h + gap);

        let cells = [
            (
                "TOP",
                &drawing.sheet.top,
                Some(&drawing.top_annotations),
                Some(&overlay.top),
                top_e,
                col0_x,
                row_top_y,
                left_w,
                top_h,
            ),
            (
                "ISO",
                &drawing.sheet.iso,
                None,
                None,
                iso_e,
                col1_x,
                row_top_y,
                mid_w,
                top_h,
            ),
            (
                "SECTION",
                sec_proj,
                drawing.section_annotations.as_ref(),
                Some(&overlay.section),
                sec_e,
                col2_x,
                row_top_y,
                right_col_w,
                top_h,
            ),
            (
                "FRONT",
                &drawing.sheet.front,
                Some(&drawing.front_annotations),
                Some(&overlay.front),
                front_e,
                col0_x,
                row_bot_y,
                left_w,
                bot_h,
            ),
            (
                "RIGHT",
                &drawing.sheet.right,
                Some(&drawing.right_annotations),
                Some(&overlay.right),
                right_e,
                col1_x,
                row_bot_y,
                mid_w,
                bot_h,
            ),
        ];
        for (label, proj, ann, gdt, ext, cx, cy, cw, ch) in cells {
            place_pdf_view(
                label,
                proj,
                ann,
                gdt,
                ext,
                [cx, cy, cw, ch],
                unit_to_pt * eff_fit,
                &mut ops,
            );
        }
    } else {
        let left_w_nat = natural.top.width().max(natural.front.width());
        let right_w_nat = natural.iso.width().max(natural.right.width());
        let top_h_nat = natural.top.height().max(natural.iso.height());
        let bot_h_nat = natural.front.height().max(natural.right.height());

        let avail_w = (inner_w - 2.0 * pad - gap).max(60.0);
        let avail_h = (inner_h - pad - TITLE_BLOCK_H_PT - gap - 36.0).max(60.0);
        let fit_w = avail_w / (left_w_nat + right_w_nat).max(1.0);
        let fit_h = avail_h / (top_h_nat + bot_h_nat).max(1.0);
        let fit = fit_w.min(fit_h).min(1.0);

        let top_e = natural.top.scaled(fit);
        let front_e = natural.front.scaled(fit);
        let right_e = natural.right.scaled(fit);
        let iso_e = natural.iso.scaled(fit);

        let left_w = top_e.width().max(front_e.width());
        let right_w = iso_e.width().max(right_e.width());
        let top_h = top_e.height().max(iso_e.height());
        let bot_h = front_e.height().max(right_e.height());

        let col0_x = inner_x + pad;
        let col1_x = col0_x + left_w + gap;
        let row_bot_y = inner_y + TITLE_BLOCK_H_PT + 24.0;
        let row_top_y = row_bot_y + bot_h + gap;

        let cells = [
            (
                "TOP",
                &drawing.sheet.top,
                Some(&drawing.top_annotations),
                Some(&overlay.top),
                top_e,
                col0_x,
                row_top_y,
                left_w,
                top_h,
            ),
            (
                "ISO",
                &drawing.sheet.iso,
                None,
                None,
                iso_e,
                col1_x,
                row_top_y,
                right_w,
                top_h,
            ),
            (
                "FRONT",
                &drawing.sheet.front,
                Some(&drawing.front_annotations),
                Some(&overlay.front),
                front_e,
                col0_x,
                row_bot_y,
                left_w,
                bot_h,
            ),
            (
                "RIGHT",
                &drawing.sheet.right,
                Some(&drawing.right_annotations),
                Some(&overlay.right),
                right_e,
                col1_x,
                row_bot_y,
                right_w,
                bot_h,
            ),
        ];
        for (label, proj, ann, gdt, ext, cx, cy, cw, ch) in cells {
            place_pdf_view(
                label,
                proj,
                ann,
                gdt,
                ext,
                [cx, cy, cw, ch],
                unit_to_pt * fit,
                &mut ops,
            );
        }
    }

    let mut out = String::with_capacity(4096);
    // Outer sheet border
    let _ = writeln!(
        out,
        "q\n0 0 0 RG 1 w\n{} {} {} {} re S\nQ",
        fmt_pt(inner_x),
        fmt_pt(inner_y),
        fmt_pt(inner_w),
        fmt_pt(inner_h)
    );

    if !ops.hatch.is_empty() {
        let _ = write!(out, "q\n0.48 0.48 0.48 RG 0.35 w [] 0 d\n{}Q\n", ops.hatch);
    }
    if !ops.hidden.is_empty() {
        let _ = write!(
            out,
            "q\n0.38 0.38 0.38 RG 0.45 w [4 2] 0 d\n{}Q\n",
            ops.hidden
        );
    }
    if !ops.centerline.is_empty() {
        let _ = write!(
            out,
            "q\n0.72 0.12 0.12 RG 0.35 w [8 2 2 2] 0 d\n{}Q\n",
            ops.centerline
        );
    }
    if !ops.visible.is_empty() {
        let _ = write!(out, "q\n0 0 0 RG 0.75 w 1 J 1 j [] 0 d\n{}Q\n", ops.visible);
    }
    if !ops.silhouette.is_empty() {
        let _ = write!(
            out,
            "q\n0 0 0 RG 0.75 w 1 J 1 j [] 0 d\n{}Q\n",
            ops.silhouette
        );
    }
    if !ops.dimensions.is_empty() {
        let _ = write!(
            out,
            "q\n0.12 0.23 0.54 RG 0.12 0.23 0.54 rg 0.4 w [] 0 d\n{}Q\n",
            ops.dimensions
        );
    }
    if !ops.labels.is_empty() {
        let _ = write!(out, "q\n0.2 0.2 0.2 rg\n{}Q\n", ops.labels);
    }

    let tb_x = inner_x + inner_w - TITLE_BLOCK_W_PT;
    let tb_y = inner_y;
    render_pdf_title_block(
        &mut out,
        &drawing.title_block,
        unit,
        tb_x,
        tb_y,
        TITLE_BLOCK_W_PT,
        TITLE_BLOCK_H_PT,
    );
    out
}

#[allow(clippy::too_many_arguments)]
fn place_pdf_view(
    label: &str,
    proj: &DrawingProjection,
    annotations: Option<&DrawingAnnotations>,
    gdt: Option<&ViewGdtAnnotations>,
    ext: ViewExtent,
    cell: [f64; 4],
    pt_scale: f64,
    ops: &mut PdfLayerOps,
) {
    let [cx, cy, cw, ch] = cell;
    // PDF Y increases upward: map model (x_u, y_u) -> sheet (x_pt, y_pt) preserving handedness.
    let ox = cx + (cw - ext.width()) * 0.5 - ext.min_x;
    let oy = cy + (ch - ext.height()) * 0.5 - ext.min_y;
    let map_pt = |x_u: f64, y_u: f64| -> [f64; 2] { [ox + x_u * pt_scale, oy + y_u * pt_scale] };

    for seg in &proj.segments {
        let target = match seg.kind {
            ProjectedEdgeKind::Visible => &mut ops.visible,
            ProjectedEdgeKind::Silhouette => &mut ops.silhouette,
            ProjectedEdgeKind::Hidden => &mut ops.hidden,
            ProjectedEdgeKind::Centerline => &mut ops.centerline,
            ProjectedEdgeKind::Hatch => &mut ops.hatch,
        };
        emit_curve_pdf(target, seg.curve, pt_scale, &map_pt);
    }

    let default_gdt = ViewGdtAnnotations::default();
    let gdt_ref = gdt.unwrap_or(&default_gdt);
    for tdim in gdt_ref.effective_dimensions(annotations) {
        let dim_label = tdim.display_label().unwrap_or_default();
        match &tdim.dimension {
            DrawingDimension::Centerline { start, end } => {
                let p0 = map_pt(start[0], start[1]);
                let p1 = map_pt(end[0], end[1]);
                let _ = writeln!(
                    ops.centerline,
                    "{} {} m {} {} l S",
                    fmt_pt(p0[0]),
                    fmt_pt(p0[1]),
                    fmt_pt(p1[0]),
                    fmt_pt(p1[1])
                );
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
                emit_linear_dim_pdf(&mut ops.dimensions, s, e, o, &dim_label);
            }
            DrawingDimension::Diameter {
                center,
                radius,
                leader_angle,
                ..
            } => {
                let c = map_pt(center[0], center[1]);
                let r_pt = *radius * pt_scale;
                emit_diameter_dim_pdf(&mut ops.dimensions, c, r_pt, *leader_angle, &dim_label);
            }
        }
    }

    for fcf in &gdt_ref.feature_control_frames {
        let anchor = map_pt(fcf.anchor[0], fcf.anchor[1]);
        let frame_pt = map_pt(fcf.frame_pos[0], fcf.frame_pos[1]);
        emit_fcf_pdf(&mut ops.dimensions, fcf, anchor, frame_pt);
    }
    for datum in &gdt_ref.datums {
        let anchor = map_pt(datum.anchor[0], datum.anchor[1]);
        let tag_pt = map_pt(datum.tag_pos[0], datum.tag_pos[1]);
        emit_datum_pdf(&mut ops.dimensions, datum, anchor, tag_pt);
    }

    let _ = writeln!(
        ops.labels,
        "BT /F2 8 Tf {} {} Td ({}) Tj ET",
        fmt_pt(cx),
        fmt_pt(cy - 11.0),
        encode_pdf_winansi(label)
    );
}

fn emit_curve_pdf(
    out: &mut String,
    curve: ProjectedCurve2D,
    pt_scale: f64,
    map_pt: &dyn Fn(f64, f64) -> [f64; 2],
) {
    match curve {
        ProjectedCurve2D::Line { start, end } => {
            let p0 = map_pt(start[0], start[1]);
            let p1 = map_pt(end[0], end[1]);
            let _ = writeln!(
                out,
                "{} {} m {} {} l S",
                fmt_pt(p0[0]),
                fmt_pt(p0[1]),
                fmt_pt(p1[0]),
                fmt_pt(p1[1])
            );
        }
        ProjectedCurve2D::Circle { center, radius } => {
            let c = map_pt(center[0], center[1]);
            emit_arc_beziers(out, c, radius * pt_scale, 0.0, TAU, true);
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
                -(start_angle - end_angle).rem_euclid(TAU)
            };
            let c = map_pt(center[0], center[1]);
            if sweep.abs() <= 1e-12 || (sweep.abs() - TAU).abs() <= 1e-9 {
                emit_arc_beziers(out, c, radius * pt_scale, 0.0, TAU, true);
            } else {
                emit_arc_beziers(out, c, radius * pt_scale, start_angle, sweep, false);
            }
        }
    }
}

/// Emit 1 to 4 exact cubic Bezier (`c`) segments approximating a circular arc of radius `r_pt`.
///
/// Uses `kappa = (4/3) * tan(delta / 4)` per sub-arc of at most 90 degrees (`PI / 2`).
fn emit_arc_beziers(
    out: &mut String,
    center: [f64; 2],
    r_pt: f64,
    start_angle: f64,
    signed_sweep: f64,
    close_path: bool,
) {
    if r_pt <= 1e-9 {
        return;
    }
    let segments = ((signed_sweep.abs() / FRAC_PI_2).ceil() as usize).clamp(1, 4);
    let delta = signed_sweep / (segments as f64);
    let kappa = (4.0 / 3.0) * (delta * 0.25).tan();

    let p_start = [
        center[0] + r_pt * start_angle.cos(),
        center[1] + r_pt * start_angle.sin(),
    ];
    let _ = writeln!(out, "{} {} m", fmt_pt(p_start[0]), fmt_pt(p_start[1]));

    for i in 0..segments {
        let a0 = start_angle + (i as f64) * delta;
        let a1 = a0 + delta;
        let p0 = [center[0] + r_pt * a0.cos(), center[1] + r_pt * a0.sin()];
        let p3 = [center[0] + r_pt * a1.cos(), center[1] + r_pt * a1.sin()];
        let c1 = [
            p0[0] - r_pt * kappa * a0.sin(),
            p0[1] + r_pt * kappa * a0.cos(),
        ];
        let c2 = [
            p3[0] + r_pt * kappa * a1.sin(),
            p3[1] - r_pt * kappa * a1.cos(),
        ];
        let _ = writeln!(
            out,
            "{} {} {} {} {} {} c",
            fmt_pt(c1[0]),
            fmt_pt(c1[1]),
            fmt_pt(c2[0]),
            fmt_pt(c2[1]),
            fmt_pt(p3[0]),
            fmt_pt(p3[1])
        );
    }

    if close_path {
        let _ = writeln!(out, "h S");
    } else {
        let _ = writeln!(out, "S");
    }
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

fn emit_pdf_arrowhead(out: &mut String, tip: [f64; 2], dir_into_line: [f64; 2], len: f64, w: f64) {
    let perp = [-dir_into_line[1], dir_into_line[0]];
    let b1 = [
        tip[0] + dir_into_line[0] * len + perp[0] * w,
        tip[1] + dir_into_line[1] * len + perp[1] * w,
    ];
    let b2 = [
        tip[0] + dir_into_line[0] * len - perp[0] * w,
        tip[1] + dir_into_line[1] * len - perp[1] * w,
    ];
    let _ = writeln!(
        out,
        "{} {} m {} {} l {} {} l h f",
        fmt_pt(tip[0]),
        fmt_pt(tip[1]),
        fmt_pt(b1[0]),
        fmt_pt(b1[1]),
        fmt_pt(b2[0]),
        fmt_pt(b2[1])
    );
}

fn emit_linear_dim_pdf(
    out: &mut String,
    start: [f64; 2],
    end: [f64; 2],
    offset_pos: [f64; 2],
    label: &str,
) {
    let Some((p1, p2, ext_dir)) = linear_dim_points(start, end, offset_pos) else {
        return;
    };
    let ext_gap = 2.5;
    let ext_over = 4.0;
    let _ = writeln!(
        out,
        "{} {} m {} {} l S\n{} {} m {} {} l S\n{} {} m {} {} l S",
        fmt_pt(start[0] + ext_dir[0] * ext_gap),
        fmt_pt(start[1] + ext_dir[1] * ext_gap),
        fmt_pt(p1[0] + ext_dir[0] * ext_over),
        fmt_pt(p1[1] + ext_dir[1] * ext_over),
        fmt_pt(end[0] + ext_dir[0] * ext_gap),
        fmt_pt(end[1] + ext_dir[1] * ext_gap),
        fmt_pt(p2[0] + ext_dir[0] * ext_over),
        fmt_pt(p2[1] + ext_dir[1] * ext_over),
        fmt_pt(p1[0]),
        fmt_pt(p1[1]),
        fmt_pt(p2[0]),
        fmt_pt(p2[1])
    );

    let span = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
    if span > 1e-6 {
        let tx = (p2[0] - p1[0]) / span;
        let ty = (p2[1] - p1[1]) / span;
        let arrow_len = (span * 0.25).min(5.5);
        let arrow_w = arrow_len * 0.35;
        emit_pdf_arrowhead(out, p1, [tx, ty], arrow_len, arrow_w);
        emit_pdf_arrowhead(out, p2, [-tx, -ty], arrow_len, arrow_w);
    }

    let font_size = 7.5;
    let approx_w = (label.chars().count() as f64) * font_size * 0.52;
    let mid = [0.5 * (p1[0] + p2[0]), 0.5 * (p1[1] + p2[1])];
    let text_x = mid[0] + ext_dir[0] * 6.0 - approx_w * 0.5;
    let text_y = mid[1] + ext_dir[1] * 6.0 - font_size * 0.3;
    let _ = writeln!(
        out,
        "BT /F1 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(font_size),
        fmt_pt(text_x),
        fmt_pt(text_y),
        encode_pdf_winansi(label)
    );
}

fn emit_diameter_dim_pdf(
    out: &mut String,
    center: [f64; 2],
    radius_pt: f64,
    leader_angle: f64,
    label: &str,
) {
    if radius_pt <= 1e-6 {
        return;
    }
    let dir_x = leader_angle.cos();
    let dir_y = leader_angle.sin();
    let rim = [center[0] + radius_pt * dir_x, center[1] + radius_pt * dir_y];
    let knee_r = radius_pt + 14.0;
    let knee = [center[0] + knee_r * dir_x, center[1] + knee_r * dir_y];
    let shelf_w = (label.chars().count() as f64 * 4.8).max(26.0);
    let sign = if dir_x >= 0.0 { 1.0 } else { -1.0 };
    let shelf_end = [knee[0] + sign * shelf_w, knee[1]];

    let _ = writeln!(
        out,
        "{} {} m {} {} l {} {} l S",
        fmt_pt(rim[0]),
        fmt_pt(rim[1]),
        fmt_pt(knee[0]),
        fmt_pt(knee[1]),
        fmt_pt(shelf_end[0]),
        fmt_pt(shelf_end[1])
    );
    emit_pdf_arrowhead(out, rim, [dir_x, dir_y], 5.0, 1.75);

    let font_size = 7.5;
    let approx_w = (label.chars().count() as f64) * font_size * 0.52;
    let text_x = 0.5 * (knee[0] + shelf_end[0]) - approx_w * 0.5;
    let text_y = knee[1] + 2.5;
    let _ = writeln!(
        out,
        "BT /F1 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(font_size),
        fmt_pt(text_x),
        fmt_pt(text_y),
        encode_pdf_winansi(label)
    );
}

fn emit_gdt_symbol_pdf(
    out: &mut String,
    characteristic: GdtCharacteristic,
    cx: f64,
    cy: f64,
    cell: f64,
) {
    let r = cell * 0.28;
    match characteristic {
        GdtCharacteristic::Flatness => {
            let slant = r * 0.45;
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} l {} {} l h S",
                fmt_pt(cx - r - slant * 0.5),
                fmt_pt(cy - r * 0.6),
                fmt_pt(cx + r - slant * 0.5),
                fmt_pt(cy - r * 0.6),
                fmt_pt(cx + r + slant * 0.5),
                fmt_pt(cy + r * 0.6),
                fmt_pt(cx - r + slant * 0.5),
                fmt_pt(cy + r * 0.6),
            );
        }
        GdtCharacteristic::Perpendicularity => {
            let _ = writeln!(
                out,
                "{} {} m {} {} l S\n{} {} m {} {} l S",
                fmt_pt(cx - r),
                fmt_pt(cy - r * 0.8),
                fmt_pt(cx + r),
                fmt_pt(cy - r * 0.8),
                fmt_pt(cx),
                fmt_pt(cy - r * 0.8),
                fmt_pt(cx),
                fmt_pt(cy + r * 0.9),
            );
        }
        GdtCharacteristic::Concentricity => {
            emit_arc_beziers(out, [cx, cy], r, 0.0, TAU, true);
            emit_arc_beziers(out, [cx, cy], r * 0.5, 0.0, TAU, true);
        }
        GdtCharacteristic::Position => {
            emit_arc_beziers(out, [cx, cy], r * 0.72, 0.0, TAU, true);
            let _ = writeln!(
                out,
                "{} {} m {} {} l S\n{} {} m {} {} l S",
                fmt_pt(cx - r),
                fmt_pt(cy),
                fmt_pt(cx + r),
                fmt_pt(cy),
                fmt_pt(cx),
                fmt_pt(cy - r),
                fmt_pt(cx),
                fmt_pt(cy + r),
            );
        }
        GdtCharacteristic::Parallelism => {
            let _ = writeln!(
                out,
                "{} {} m {} {} l S\n{} {} m {} {} l S",
                fmt_pt(cx - r * 0.65),
                fmt_pt(cy - r * 0.8),
                fmt_pt(cx - r * 0.15),
                fmt_pt(cy + r * 0.8),
                fmt_pt(cx + r * 0.15),
                fmt_pt(cy - r * 0.8),
                fmt_pt(cx + r * 0.65),
                fmt_pt(cy + r * 0.8),
            );
        }
    }
}

fn emit_fcf_pdf(
    out: &mut String,
    fcf: &FeatureControlFrame,
    anchor: [f64; 2],
    frame_pos: [f64; 2],
) {
    let box_h = 15.0;
    let sym_w = box_h;
    let zone_text = fcf.zone_label_utf8();
    let zone_w = (zone_text.chars().count() as f64 * 5.0 + 8.0).max(24.0);
    let datum_w = box_h;
    let total_w = sym_w + zone_w + (fcf.datums.len() as f64) * datum_w;
    let bx = frame_pos[0];
    let by = frame_pos[1] - box_h * 0.5;

    let attach_x = if anchor[0] < bx { bx } else { bx + total_w };
    let attach_y = by + box_h * 0.5;
    let dx = attach_x - anchor[0];
    let dy = attach_y - anchor[1];
    let len = dx.hypot(dy);
    let _ = writeln!(
        out,
        "{} {} m {} {} l S",
        fmt_pt(anchor[0]),
        fmt_pt(anchor[1]),
        fmt_pt(attach_x),
        fmt_pt(attach_y),
    );
    if len > 1e-6 {
        emit_pdf_arrowhead(out, anchor, [dx / len, dy / len], 5.0, 1.75);
    }

    // White background box + border + compartment dividers.
    let _ = writeln!(
        out,
        "q 1 1 1 rg {} {} {} {} re f Q\n{} {} {} {} re S",
        fmt_pt(bx),
        fmt_pt(by),
        fmt_pt(total_w),
        fmt_pt(box_h),
        fmt_pt(bx),
        fmt_pt(by),
        fmt_pt(total_w),
        fmt_pt(box_h),
    );
    emit_gdt_symbol_pdf(
        out,
        fcf.characteristic,
        bx + sym_w * 0.5,
        by + box_h * 0.5,
        box_h,
    );

    let mut cur_x = bx + sym_w;
    let _ = writeln!(
        out,
        "{} {} m {} {} l S",
        fmt_pt(cur_x),
        fmt_pt(by),
        fmt_pt(cur_x),
        fmt_pt(by + box_h),
    );
    let font_size = 7.0;
    let zone_approx_w = (zone_text.chars().count() as f64) * font_size * 0.50;
    let _ = writeln!(
        out,
        "BT /F1 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(font_size),
        fmt_pt(cur_x + (zone_w - zone_approx_w) * 0.5),
        fmt_pt(by + (box_h - font_size) * 0.5 + 1.0),
        encode_pdf_winansi(&zone_text)
    );
    cur_x += zone_w;

    for datum in &fcf.datums {
        let trimmed = datum.trim();
        let d_approx_w = (trimmed.chars().count() as f64) * font_size * 0.55;
        let _ = writeln!(
            out,
            "{} {} m {} {} l S\nBT /F2 {} Tf {} {} Td ({}) Tj ET",
            fmt_pt(cur_x),
            fmt_pt(by),
            fmt_pt(cur_x),
            fmt_pt(by + box_h),
            fmt_pt(font_size),
            fmt_pt(cur_x + (datum_w - d_approx_w) * 0.5),
            fmt_pt(by + (box_h - font_size) * 0.5 + 1.0),
            encode_pdf_winansi(trimmed)
        );
        cur_x += datum_w;
    }
}

fn emit_datum_pdf(out: &mut String, datum: &DatumSymbol, anchor: [f64; 2], tag_pos: [f64; 2]) {
    let box_s = 13.0;
    let dx = tag_pos[0] - anchor[0];
    let dy = tag_pos[1] - anchor[1];
    let len = dx.hypot(dy);
    let (ux, uy) = if len > 1e-6 {
        (dx / len, dy / len)
    } else {
        (0.0, 1.0)
    };
    let perp = [-uy, ux];
    let tri_h = 5.5;
    let tri_half = 3.2;
    let b1 = [
        anchor[0] + ux * tri_h + perp[0] * tri_half,
        anchor[1] + uy * tri_h + perp[1] * tri_half,
    ];
    let b2 = [
        anchor[0] + ux * tri_h - perp[0] * tri_half,
        anchor[1] + uy * tri_h - perp[1] * tri_half,
    ];
    let _ = writeln!(
        out,
        "{} {} m {} {} l {} {} l h f\n{} {} m {} {} l S",
        fmt_pt(anchor[0]),
        fmt_pt(anchor[1]),
        fmt_pt(b1[0]),
        fmt_pt(b1[1]),
        fmt_pt(b2[0]),
        fmt_pt(b2[1]),
        fmt_pt(anchor[0]),
        fmt_pt(anchor[1]),
        fmt_pt(tag_pos[0]),
        fmt_pt(tag_pos[1]),
    );
    let bx = tag_pos[0] - box_s * 0.5;
    let by = tag_pos[1] - box_s * 0.5;
    let trimmed = datum.label.trim();
    let font_size = 7.5;
    let approx_w = (trimmed.chars().count() as f64) * font_size * 0.55;
    let _ = writeln!(
        out,
        "q 1 1 1 rg {} {} {} {} re f Q\n{} {} {} {} re S\nBT /F2 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(bx),
        fmt_pt(by),
        fmt_pt(box_s),
        fmt_pt(box_s),
        fmt_pt(bx),
        fmt_pt(by),
        fmt_pt(box_s),
        fmt_pt(box_s),
        fmt_pt(font_size),
        fmt_pt(tag_pos[0] - approx_w * 0.5),
        fmt_pt(tag_pos[1] - font_size * 0.35),
        encode_pdf_winansi(trimmed)
    );
}

fn render_pdf_title_block(
    out: &mut String,
    tb: &TitleBlock,
    unit: Unit,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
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

    // PDF Y increases upward: row 3 (bottom) at y..y+h*0.32, row 2 at y+h*0.32..y+h*0.64, row 1 (top) at y+h*0.64..y+h
    let r_bot = y + h * 0.32;
    let r_mid = y + h * 0.64;
    let c_rev = x + w * 0.68;
    let c_unit = x + w * 0.48;
    let c_scale = x + w * 0.72;

    let _ = writeln!(out, "q");
    // White background + black border + grid dividers
    let _ = writeln!(
        out,
        "1 1 1 rg {} {} {} {} re f\n0 0 0 RG 0.8 w {} {} {} {} re S",
        fmt_pt(x),
        fmt_pt(y),
        fmt_pt(w),
        fmt_pt(h),
        fmt_pt(x),
        fmt_pt(y),
        fmt_pt(w),
        fmt_pt(h)
    );
    let _ = writeln!(
        out,
        "0.5 w\n{} {} m {} {} l S\n{} {} m {} {} l S\n{} {} m {} {} l S\n{} {} m {} {} l S\n{} {} m {} {} l S",
        fmt_pt(x),
        fmt_pt(r_bot),
        fmt_pt(x + w),
        fmt_pt(r_bot),
        fmt_pt(x),
        fmt_pt(r_mid),
        fmt_pt(x + w),
        fmt_pt(r_mid),
        fmt_pt(c_rev),
        fmt_pt(r_bot),
        fmt_pt(c_rev),
        fmt_pt(r_mid),
        fmt_pt(c_unit),
        fmt_pt(y),
        fmt_pt(c_unit),
        fmt_pt(r_bot),
        fmt_pt(c_scale),
        fmt_pt(y),
        fmt_pt(c_scale),
        fmt_pt(r_bot)
    );

    let mut draw_text = |font: &str, size: f64, gray: f64, tx: f64, ty: f64, text: &str| {
        let _ = writeln!(
            out,
            "{} {} {} rg BT {} {} Tf {} {} Td ({}) Tj ET",
            fmt_pt(gray),
            fmt_pt(gray),
            fmt_pt(gray),
            font,
            fmt_pt(size),
            fmt_pt(tx),
            fmt_pt(ty),
            encode_pdf_winansi(text)
        );
    };

    // Row 1: Title
    draw_text("/F1", 6.0, 0.35, x + 6.0, y + h - 9.0, "TITLE");
    draw_text("/F2", 10.5, 0.0, x + 6.0, r_mid + 6.5, title);

    // Row 2: Part Number & Revision
    draw_text("/F1", 6.0, 0.35, x + 6.0, r_mid - 8.5, "PART NUMBER");
    draw_text("/F1", 8.5, 0.05, x + 6.0, r_bot + 5.5, part_no);
    draw_text("/F1", 6.0, 0.35, c_rev + 6.0, r_mid - 8.5, "REVISION");
    draw_text("/F2", 8.5, 0.05, c_rev + 6.0, r_bot + 5.5, rev);

    // Row 3: Author, Units, Scale
    draw_text("/F1", 6.0, 0.35, x + 6.0, r_bot - 8.5, "AUTHOR");
    draw_text("/F1", 8.0, 0.05, x + 6.0, y + 5.5, author);
    draw_text("/F1", 6.0, 0.35, c_unit + 6.0, r_bot - 8.5, "UNITS");
    draw_text("/F1", 8.0, 0.05, c_unit + 6.0, y + 5.5, units);
    draw_text("/F1", 6.0, 0.35, c_scale + 6.0, r_bot - 8.5, "SCALE");
    draw_text("/F1", 8.0, 0.05, c_scale + 6.0, y + 5.5, scale);

    let _ = writeln!(out, "Q");
}

/// Why a resolved sheet could not be written as vector PDF.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfSheetError {
    Io(String),
    Invalid(String),
}

impl fmt::Display for PdfSheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what) | Self::Invalid(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for PdfSheetError {}

impl From<DrawingError> for PdfSheetError {
    fn from(err: DrawingError) -> Self {
        Self::Invalid(err.to_string())
    }
}

/// Write a resolved drawing sheet as a vector `%PDF-1.4` document to `path`.
pub fn write_pdf_resolved_sheet(sheet: &ResolvedSheet, path: &Path) -> Result<(), PdfSheetError> {
    if path.as_os_str().is_empty() {
        return Err(PdfSheetError::Invalid(
            "PDF output path cannot be empty".to_owned(),
        ));
    }
    let bytes = pdf_resolved_sheet_bytes(sheet)?;
    std::fs::write(path, bytes)
        .map_err(|error| PdfSheetError::Io(format!("{}: {error}", path.display())))
}

/// Render a resolved drawing sheet as byte-deterministic `%PDF-1.4` bytes.
///
/// The page is exactly the sheet's trim size, so the content stream is the sheet in
/// millimetres converted once to PostScript points: a dimension drawn at 20 mm prints at 20 mm.
pub fn pdf_resolved_sheet_bytes(sheet: &ResolvedSheet) -> Result<Vec<u8>, PdfSheetError> {
    if !sheet.size_mm.iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err(PdfSheetError::Invalid(
            "resolved sheet size must be finite and positive".to_owned(),
        ));
    }
    for view in &sheet.views {
        let (lo, hi) = view.bounds_mm;
        if !lo.iter().chain(hi.iter()).all(|v| v.is_finite()) {
            return Err(PdfSheetError::Invalid(format!(
                "view `{}` states non-finite bounds",
                view.name
            )));
        }
    }
    // A resolved sheet is stated in millimetres; the page converts them once, to points.
    let scale = PT_PER_MM;
    let [width_mm, height_mm] = sheet.size_mm;
    let page_w = width_mm * scale;
    let page_h = height_mm * scale;
    let text_h = (height_mm * 0.008).clamp(2.2, 3.6) * scale;

    let mut ops = PdfResolvedOps::default();
    let map = |p: [f64; 2]| [p[0] * scale, p[1] * scale];
    let map_pt = |x: f64, y: f64| map([x, y]);

    for view in &sheet.views {
        for curve in &view.curves {
            let target = match curve.linetype {
                LinetypeSemantic::VisibleThick => &mut ops.visible,
                LinetypeSemantic::HiddenDashed => &mut ops.hidden,
                LinetypeSemantic::Centerline => &mut ops.centerline,
                LinetypeSemantic::Hatch => &mut ops.hatch,
                LinetypeSemantic::Dimension => &mut ops.dimensions,
                LinetypeSemantic::Callout => &mut ops.callout,
            };
            emit_curve_pdf(target, curve.curve, scale, &map_pt);
        }
        for item in &view.callouts {
            for curve in &item.boundary {
                emit_curve_pdf(&mut ops.callout, *curve, scale, &map_pt);
            }
            let attach = map(item.attach);
            let label = map(item.label_anchor);
            let _ = writeln!(
                ops.callout,
                "{} {} m {} {} l S",
                fmt_pt(attach[0]),
                fmt_pt(attach[1]),
                fmt_pt(label[0]),
                fmt_pt(label[1])
            );
            let _ = writeln!(
                ops.labels,
                "BT /F2 {} Tf {} {} Td ({}) Tj ET",
                fmt_pt(text_h),
                fmt_pt(label[0] + text_h * 0.4),
                fmt_pt(label[1] - text_h * 0.4),
                encode_pdf_winansi(&item.label)
            );
        }
        let label_at = map([
            view.bounds_mm.0[0],
            view.bounds_mm.0[1] - text_h / scale * 2.0,
        ]);
        let _ = writeln!(
            ops.labels,
            "BT /F2 {} Tf {} {} Td ({}) Tj ET",
            fmt_pt(text_h * 1.15),
            fmt_pt(label_at[0]),
            fmt_pt(label_at[1]),
            encode_pdf_winansi(&view.label)
        );
        for annotation in &view.annotations {
            emit_pdf_resolved_annotation(annotation, text_h, scale, &mut ops);
        }
    }

    let mut out = String::with_capacity(4096);
    let _ = writeln!(
        out,
        "q\n0 0 0 RG 0.8 w\n{} {} {} {} re S\nQ",
        fmt_pt(1.0 * scale),
        fmt_pt(1.0 * scale),
        fmt_pt(page_w - 2.0 * scale),
        fmt_pt(page_h - 2.0 * scale)
    );
    write_pdf_resolved_layers(&mut out, &ops);
    render_resolved_title_block_pdf(&mut out, sheet, scale, page_w, page_h, text_h);
    Ok(assemble_pdf_14(page_w, page_h, out.as_bytes()))
}

#[derive(Default)]
struct PdfResolvedOps {
    visible: String,
    hidden: String,
    centerline: String,
    hatch: String,
    callout: String,
    dimensions: String,
    labels: String,
}

fn write_pdf_resolved_layers(out: &mut String, ops: &PdfResolvedOps) {
    for (body, prefix) in [
        (&ops.hatch, "q\n0.48 0.48 0.48 RG 0.35 w [] 0 d\n"),
        (&ops.hidden, "q\n0.35 0.35 0.35 RG 0.45 w [4 2] 0 d\n"),
        (
            &ops.centerline,
            "q\n0.72 0.12 0.12 RG 0.35 w [8 2 2 2] 0 d\n",
        ),
        (&ops.callout, "q\n0.2 0.2 0.2 RG 0.4 w [3 2] 0 d\n"),
        (&ops.visible, "q\n0 0 0 RG 0.9 w 1 J 1 j [] 0 d\n"),
        (&ops.dimensions, "q\n0.12 0.23 0.54 RG 0.4 w [] 0 d\n"),
        (&ops.labels, "q\n0.15 0.15 0.15 rg\n"),
    ] {
        if !body.is_empty() {
            out.push_str(prefix);
            out.push_str(body);
            out.push_str("Q\n");
        }
    }
}

fn emit_pdf_resolved_annotation(
    annotation: &ResolvedAnnotation,
    text_h: f64,
    scale: f64,
    ops: &mut PdfResolvedOps,
) {
    let map = |p: [f64; 2]| [p[0] * scale, p[1] * scale];
    // The label a renderer states is the measured value with its tolerance, never a second guess.
    let label =
        cadio_kernel::hlr::annotation_label(&annotation.geometry, annotation.tolerance, true);
    match &annotation.geometry {
        AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            ..
        } => {
            emit_linear_dim_pdf(
                &mut ops.dimensions,
                map(*start_mm),
                map(*end_mm),
                map(*offset_mm),
                &label,
            );
        }
        AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            emit_diameter_dim_pdf(
                &mut ops.dimensions,
                map(*center_mm),
                radius_mm * scale,
                *leader_angle,
                &label,
            );
        }
        AnnotationGeometry::Radius {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            let c = map(*center_mm);
            let r = radius_mm * scale;
            let dir = [leader_angle.cos(), leader_angle.sin()];
            let rim = [c[0] + r * dir[0], c[1] + r * dir[1]];
            let knee = [
                c[0] + (r + text_h * 2.4) * dir[0],
                c[1] + (r + text_h * 2.4) * dir[1],
            ];
            let _ = writeln!(
                ops.dimensions,
                "{} {} m {} {} l S",
                fmt_pt(rim[0]),
                fmt_pt(rim[1]),
                fmt_pt(knee[0]),
                fmt_pt(knee[1])
            );
            emit_resolved_label_pdf(
                &mut ops.labels,
                [knee[0] + text_h * 0.5, knee[1] + text_h * 0.4],
                text_h,
                &label,
            );
        }
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            ..
        } => {
            let v = map(*vertex_mm);
            let a = map(*start_mm);
            let b = map(*end_mm);
            for arm in [a, b] {
                let _ = writeln!(
                    ops.dimensions,
                    "{} {} m {} {} l S",
                    fmt_pt(v[0]),
                    fmt_pt(v[1]),
                    fmt_pt(arm[0]),
                    fmt_pt(arm[1])
                );
            }
            let mid = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
            emit_resolved_label_pdf(&mut ops.labels, mid, text_h, &label);
        }
        AnnotationGeometry::Chamfer {
            start_mm, end_mm, ..
        } => {
            let a = map(*start_mm);
            let b = map(*end_mm);
            let _ = writeln!(
                ops.dimensions,
                "{} {} m {} {} l S",
                fmt_pt(a[0]),
                fmt_pt(a[1]),
                fmt_pt(b[0]),
                fmt_pt(b[1])
            );
            emit_resolved_label_pdf(
                &mut ops.labels,
                [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1]) + text_h * 0.5],
                text_h,
                &label,
            );
        }
        AnnotationGeometry::CenterMark {
            center_mm,
            radius_mm,
        } => {
            let c = map(*center_mm);
            let r = radius_mm * scale;
            for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
                let _ = writeln!(
                    ops.centerline,
                    "{} {} m {} {} l S",
                    fmt_pt(c[0] - dx * r),
                    fmt_pt(c[1] - dy * r),
                    fmt_pt(c[0] + dx * r),
                    fmt_pt(c[1] + dy * r)
                );
            }
        }
        AnnotationGeometry::LeaderNote {
            anchor_mm,
            knee_mm,
            text,
        } => {
            let a = map(*anchor_mm);
            let k = map(*knee_mm);
            let _ = writeln!(
                ops.dimensions,
                "{} {} m {} {} l S",
                fmt_pt(a[0]),
                fmt_pt(a[1]),
                fmt_pt(k[0]),
                fmt_pt(k[1])
            );
            emit_resolved_label_pdf(
                &mut ops.labels,
                [k[0] + text_h * 0.5, k[1] + text_h * 0.4],
                text_h,
                text,
            );
        }
    }

    for datum in &annotation.datums {
        emit_resolved_datum_pdf(
            &mut ops.dimensions,
            datum.label,
            map(datum.anchor_mm),
            map(datum.tag_mm),
            text_h,
        );
    }
}

fn emit_resolved_label_pdf(out: &mut String, at: [f64; 2], text_h: f64, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "BT /F1 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(text_h),
        fmt_pt(at[0]),
        fmt_pt(at[1]),
        encode_pdf_winansi(text)
    );
}

fn emit_resolved_datum_pdf(
    out: &mut String,
    label: char,
    anchor: [f64; 2],
    tag: [f64; 2],
    text_h: f64,
) {
    let half = text_h;
    let _ = writeln!(
        out,
        "{} {} m {} {} l S\n1 1 1 rg {} {} {} {} re f\n0 0 0 RG {} {} {} {} re S\n0.12 0.23 0.54 rg BT /F1 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(anchor[0]),
        fmt_pt(anchor[1]),
        fmt_pt(tag[0]),
        fmt_pt(tag[1]),
        fmt_pt(tag[0] - half),
        fmt_pt(tag[1] - half),
        fmt_pt(half * 2.0),
        fmt_pt(half * 2.0),
        fmt_pt(tag[0] - half),
        fmt_pt(tag[1] - half),
        fmt_pt(half * 2.0),
        fmt_pt(half * 2.0),
        fmt_pt(text_h),
        fmt_pt(tag[0] - text_h * 0.28),
        fmt_pt(tag[1] - text_h * 0.36),
        encode_pdf_winansi(&label.to_string())
    );
}

fn render_resolved_title_block_pdf(
    out: &mut String,
    sheet: &ResolvedSheet,
    scale: f64,
    page_w: f64,
    page_h: f64,
    text_h: f64,
) {
    let w = ((page_w * 0.42).clamp(60.0 * scale, 180.0 * scale)).min(page_w - 8.0 * scale);
    let h = (page_h * 0.14).clamp(20.0 * scale, 46.0 * scale);
    let x = page_w - w - 4.0 * scale;
    let y = 4.0 * scale;
    let _ = writeln!(out, "q");
    let _ = writeln!(
        out,
        "1 1 1 rg {} {} {} {} re f\n0 0 0 RG 0.8 w {} {} {} {} re S",
        fmt_pt(x),
        fmt_pt(y),
        fmt_pt(w),
        fmt_pt(h),
        fmt_pt(x),
        fmt_pt(y),
        fmt_pt(w),
        fmt_pt(h)
    );
    let _ = writeln!(
        out,
        "0.5 w\n{} {} m {} {} l S",
        fmt_pt(x),
        fmt_pt(y + h * 0.5),
        fmt_pt(x + w),
        fmt_pt(y + h * 0.5)
    );
    let mut text = |font: &str, size: f64, tx: f64, ty: f64, body: &str| {
        let _ = writeln!(
            out,
            "0 0 0 rg BT {} {} Tf {} {} Td ({}) Tj ET",
            font,
            fmt_pt(size),
            fmt_pt(tx),
            fmt_pt(ty),
            encode_pdf_winansi(body)
        );
    };
    text(
        "/F2",
        text_h * 1.4,
        x + 3.0 * scale,
        y + h * 0.68,
        &sheet.title_block.title,
    );
    text(
        "/F1",
        text_h,
        x + 3.0 * scale,
        y + h * 0.18,
        &sheet.title_block.part_number,
    );
    let meta = format!(
        "REV {} | {} | {}",
        sheet.title_block.revision, sheet.title_block.unit_label, sheet.title_block.scale_label
    );
    text("/F1", text_h * 0.9, x + w * 0.55, y + h * 0.18, &meta);
    let _ = writeln!(out, "Q");
}

fn assemble_pdf_14(page_w: f64, page_h: f64, stream_bytes: &[u8]) -> Vec<u8> {
    let mut pdf = Vec::with_capacity(stream_bytes.len() + 1024);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets = Vec::with_capacity(6);

    let mut push_obj = |id: usize, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };

    push_obj(1, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    let page_dict = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 6 0 R >>",
        fmt_pt(page_w),
        fmt_pt(page_h)
    );
    push_obj(3, page_dict.as_bytes());
    push_obj(
        4,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    push_obj(
        5,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
    );

    // Object 6: stream object
    offsets.push(pdf.len());
    pdf.extend_from_slice(
        format!("6 0 obj\n<< /Length {} >>\nstream\n", stream_bytes.len()).as_bytes(),
    );
    pdf.extend_from_slice(stream_bytes);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");

    let xref_offset = pdf.len();
    let obj_count = offsets.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {obj_count}\n").as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {obj_count} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
            .as_bytes(),
    );
    pdf
}

/// Encode a Rust UTF-8 string into a PDF `/WinAnsiEncoding` literal body (without outer parens).
///
/// Escapes `(`, `)`, `\`, and maps Unicode `Ø` (`U+00D8`) to octal `\330` so strict PDF readers
/// decode `Ø` cleanly without non-ASCII stream bytes.
fn encode_pdf_winansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\\' => out.push_str("\\\\"),
            '\n' | '\r' | '\t' => out.push(' '),
            ' '..='~' => out.push(ch),
            '\u{00A0}'..='\u{00FF}' => {
                let code = ch as u32;
                let _ = write!(out, "\\{code:03o}");
            }
            '\u{20AC}' => out.push_str("\\200"), // €
            '\u{201A}' => out.push_str("\\202"), // ‚
            '\u{0192}' => out.push_str("\\203"), // ƒ
            '\u{201E}' => out.push_str("\\204"), // „
            '\u{2026}' => out.push_str("\\205"), // …
            '\u{2020}' => out.push_str("\\206"), // †
            '\u{2021}' => out.push_str("\\207"), // ‡
            '\u{02C6}' => out.push_str("\\210"), // ˆ
            '\u{2030}' => out.push_str("\\211"), // ‰
            '\u{0160}' => out.push_str("\\212"), // Š
            '\u{2039}' => out.push_str("\\213"), // ‹
            '\u{0152}' => out.push_str("\\214"), // Œ
            '\u{017D}' => out.push_str("\\216"), // Ž
            '\u{2018}' => out.push_str("\\221"), // ‘
            '\u{2019}' => out.push_str("\\222"), // ’
            '\u{201C}' => out.push_str("\\223"), // “
            '\u{201D}' => out.push_str("\\224"), // ”
            '\u{2022}' => out.push_str("\\225"), // •
            '\u{2013}' => out.push_str("\\226"), // –
            '\u{2014}' => out.push_str("\\227"), // —
            '\u{02DC}' => out.push_str("\\230"), // ˜
            '\u{2122}' => out.push_str("\\231"), // ™
            '\u{0161}' => out.push_str("\\232"), // š
            '\u{203A}' => out.push_str("\\233"), // ›
            '\u{0153}' => out.push_str("\\234"), // œ
            '\u{017E}' => out.push_str("\\236"), // ž
            '\u{0178}' => out.push_str("\\237"), // Ÿ
            _ => out.push('?'),
        }
    }
    out
}

fn fmt_pt(v: f64) -> String {
    let clean = if v.abs() < 1e-9 { 0.0 } else { v };
    let s = format!("{clean:.3}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn validate_drawing(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
) -> Result<(), PdfError> {
    let mut views = vec![
        (&drawing.sheet.front, Some(&drawing.front_annotations)),
        (&drawing.sheet.top, Some(&drawing.top_annotations)),
        (&drawing.sheet.right, Some(&drawing.right_annotations)),
        (&drawing.sheet.iso, None),
    ];
    if let Some(sec) = &drawing.section {
        views.push((sec, drawing.section_annotations.as_ref()));
    }

    for (proj, ann_opt) in views {
        if !proj.bounds_min.iter().all(|v| v.is_finite())
            || !proj.bounds_max.iter().all(|v| v.is_finite())
        {
            return Err(PdfError::InvalidInput(
                "projection bounds contain non-finite coordinates".to_owned(),
            ));
        }
        for seg in &proj.segments {
            match seg.curve {
                ProjectedCurve2D::Line { start, end } => {
                    check_finite_pair(start, "line start")?;
                    check_finite_pair(end, "line end")?;
                }
                ProjectedCurve2D::Circle { center, radius } => {
                    check_finite_pair(center, "circle center")?;
                    if !radius.is_finite() || radius < 0.0 {
                        return Err(PdfError::InvalidInput(format!(
                            "invalid circle radius {radius}"
                        )));
                    }
                }
                ProjectedCurve2D::Arc {
                    center,
                    radius,
                    start_angle,
                    end_angle,
                    ..
                } => {
                    check_finite_pair(center, "arc center")?;
                    if !radius.is_finite()
                        || radius < 0.0
                        || !start_angle.is_finite()
                        || !end_angle.is_finite()
                    {
                        return Err(PdfError::InvalidInput("invalid arc parameters".to_owned()));
                    }
                }
            }
        }
        if let Some(ann) = ann_opt {
            for dim in &ann.dimensions {
                validate_dimension(dim)?;
            }
        }
    }

    for view_gdt in [
        &overlay.front,
        &overlay.top,
        &overlay.right,
        &overlay.section,
    ] {
        for (_, tol) in &view_gdt.dimension_tolerances {
            tol.validate().map_err(PdfError::InvalidInput)?;
        }
        for tdim in &view_gdt.toleranced_dimensions {
            validate_dimension(&tdim.dimension)?;
            if let Some(tol) = &tdim.tolerance {
                tol.validate().map_err(PdfError::InvalidInput)?;
            }
        }
        for fcf in &view_gdt.feature_control_frames {
            fcf.validate().map_err(PdfError::InvalidInput)?;
        }
        for datum in &view_gdt.datums {
            datum.validate().map_err(PdfError::InvalidInput)?;
        }
    }
    Ok(())
}

fn validate_dimension(dim: &DrawingDimension) -> Result<(), PdfError> {
    match dim {
        DrawingDimension::Linear {
            start,
            end,
            offset_pos,
            value,
            ..
        } => {
            check_finite_pair(*start, "dimension start")?;
            check_finite_pair(*end, "dimension end")?;
            check_finite_pair(*offset_pos, "dimension offset")?;
            if !value.is_finite() {
                return Err(PdfError::InvalidInput(
                    "dimension value is non-finite".to_owned(),
                ));
            }
        }
        DrawingDimension::Diameter {
            center,
            radius,
            leader_angle,
            value,
            ..
        } => {
            check_finite_pair(*center, "diameter center")?;
            if !radius.is_finite() || !leader_angle.is_finite() || !value.is_finite() {
                return Err(PdfError::InvalidInput(
                    "diameter dimension contains non-finite values".to_owned(),
                ));
            }
        }
        DrawingDimension::Centerline { start, end } => {
            check_finite_pair(*start, "centerline start")?;
            check_finite_pair(*end, "centerline end")?;
        }
    }
    Ok(())
}

fn check_finite_pair(p: [f64; 2], what: &str) -> Result<(), PdfError> {
    if p[0].is_finite() && p[1].is_finite() {
        Ok(())
    } else {
        Err(PdfError::InvalidInput(format!(
            "{what} contains non-finite coordinate"
        )))
    }
}
