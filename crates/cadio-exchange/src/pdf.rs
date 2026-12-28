//! Pure-Rust zero-dependency Vector PDF 1.4 engineering drawing exporter.
//!
//! Emits byte-deterministic `%PDF-1.4` documents on ISO A4 (`841.89 × 595.28 pt`) or
//! ISO A3 (`1190.55 × 841.89 pt`) landscape pages using built-in Type1 `/Helvetica` and
//! `/Helvetica-Bold` fonts (`/WinAnsiEncoding`, mapping `Ø` to `\330`), exact 4-segment
//! cubic Bezier (`c`) approximations for circles and circular arcs, dashed hidden and
//! dash-dot centerline patterns, 45-degree section hatching, linear/diameter dimensions,
//! a bordered engineering title block, and exact 20-byte `xref` offsets.

mod drawing_polish;
pub mod pmi_render;
mod render;
mod resolved_sheet;

use std::fmt::{self, Write as _};
use std::path::Path;

use cadio_kernel::hlr::{
    DrawingAnnotations, DrawingDimension, DrawingProjection, EngineeringDrawing, OrthographicSheet,
    ProjectedCurve2D, TitleBlock,
};
use cadio_model::Unit;

use crate::dxf::mm_per;
pub use crate::dxf::{
    DatumSymbol, DimensionalTolerance, DrawingGdtOverlay, FeatureControlFrame, GdtCharacteristic,
    TolerancedDimension, ViewGdtAnnotations,
};
pub use pmi_render::{
    emit_projected_pmi_pdf, pdf_resolved_sheet_bytes_with_pmi, write_pdf_resolved_sheet_with_pmi,
};
pub use resolved_sheet::{
    PdfSheetError, pdf_resolved_sheet_bytes, pdf_resolved_sheet_bytes_with_welds,
    write_pdf_resolved_sheet, write_pdf_resolved_sheet_with_welds,
};

use crate::weld_symbol::weld_symbol_bounds;
use render::{linear_dim_points, render_content_stream};

pub(super) const PT_PER_MM: f64 = 72.0 / 25.4;
const A4_LANDSCAPE_PT: [f64; 2] = [841.89, 595.28];
const A3_LANDSCAPE_PT: [f64; 2] = [1190.55, 841.89];
pub(super) const PAGE_MARGIN_PT: f64 = 24.0;
pub(super) const TITLE_BLOCK_H_PT: f64 = 86.0;
pub(super) const TITLE_BLOCK_W_PT: f64 = 285.0;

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

pub(super) struct NaturalLayout {
    top: ViewExtent,
    front: ViewExtent,
    right: ViewExtent,
    iso: ViewExtent,
    section: Option<ViewExtent>,
}

#[derive(Clone, Copy)]
pub(super) struct ViewExtent {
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
        Self::measure_with_weld_scale(drawing, overlay, unit_to_pt, PT_PER_MM)
    }

    pub(super) fn measure_with_weld_scale(
        drawing: &EngineeringDrawing,
        overlay: &DrawingGdtOverlay,
        unit_to_pt: f64,
        weld_unit_scale: f64,
    ) -> Self {
        Self {
            top: measure_view(
                &drawing.sheet.top,
                Some(&drawing.top_annotations),
                Some(&overlay.top),
                unit_to_pt,
                weld_unit_scale,
            ),
            front: measure_view(
                &drawing.sheet.front,
                Some(&drawing.front_annotations),
                Some(&overlay.front),
                unit_to_pt,
                weld_unit_scale,
            ),
            right: measure_view(
                &drawing.sheet.right,
                Some(&drawing.right_annotations),
                Some(&overlay.right),
                unit_to_pt,
                weld_unit_scale,
            ),
            iso: measure_view(&drawing.sheet.iso, None, None, unit_to_pt, weld_unit_scale),
            section: drawing.section.as_ref().map(|sec| {
                measure_view(
                    sec,
                    drawing.section_annotations.as_ref(),
                    Some(&overlay.section),
                    unit_to_pt,
                    weld_unit_scale,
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
    weld_unit_scale: f64,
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
    for ws in &gdt_ref.weld_symbols {
        let (lo, hi) = weld_symbol_bounds(ws, unit_to_pt, weld_unit_scale);
        include(lo[0], lo[1]);
        include(hi[0], hi[1]);
    }

    ViewExtent {
        min_x: min_x - 8.0,
        max_x: max_x + 8.0,
        min_y: min_y - 8.0,
        max_y: max_y + 8.0,
    }
}

pub(super) fn pdf_fcf_width_pt(fcf: &FeatureControlFrame) -> f64 {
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

pub(super) fn assemble_pdf_14(page_w: f64, page_h: f64, stream_bytes: &[u8]) -> Vec<u8> {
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
pub(crate) fn encode_pdf_winansi(text: &str) -> String {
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

pub(crate) fn fmt_pt(v: f64) -> String {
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
        for ws in &view_gdt.weld_symbols {
            ws.validate().map_err(PdfError::InvalidInput)?;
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
