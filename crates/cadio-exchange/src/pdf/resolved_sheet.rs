//! Resolved engineering sheet exporter for Vector PDF 1.4.

use std::fmt::{self, Write as _};
use std::path::Path;

use cadio_kernel::hlr::{ResolvedAnnotation, ResolvedSheet};
use cadio_model::drawing::{AnnotationGeometry, DrawingError, LinetypeSemantic};

use super::drawing_polish::emit_bom_balloon_pdf;
use super::render::{emit_curve_pdf, emit_diameter_dim_pdf, emit_linear_dim_pdf};
use super::{PT_PER_MM, assemble_pdf_14, encode_pdf_winansi, fmt_pt};
use crate::weld_symbol::{PlacedWeldSymbol, emit_weld_symbol_pdf};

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
    write_pdf_resolved_sheet_with_welds(sheet, &[], path)
}

/// Write a resolved drawing sheet with placed weld symbols as a vector `%PDF-1.4` document to `path`.
pub fn write_pdf_resolved_sheet_with_welds(
    sheet: &ResolvedSheet,
    weld_symbols: &[PlacedWeldSymbol],
    path: &Path,
) -> Result<(), PdfSheetError> {
    if path.as_os_str().is_empty() {
        return Err(PdfSheetError::Invalid(
            "PDF output path cannot be empty".to_owned(),
        ));
    }
    let bytes = pdf_resolved_sheet_bytes_with_welds(sheet, weld_symbols)?;
    std::fs::write(path, bytes)
        .map_err(|error| PdfSheetError::Io(format!("{}: {error}", path.display())))
}

/// Render a resolved drawing sheet as byte-deterministic `%PDF-1.4` bytes.
///
/// The page is exactly the sheet's trim size, so the content stream is the sheet in
/// millimetres converted once to PostScript points: a dimension drawn at 20 mm prints at 20 mm.
pub fn pdf_resolved_sheet_bytes(sheet: &ResolvedSheet) -> Result<Vec<u8>, PdfSheetError> {
    pdf_resolved_sheet_bytes_with_welds(sheet, &[])
}

/// Render a resolved drawing sheet with placed AWS A2.4 / ISO 2553 weld symbols as `%PDF-1.4` bytes.
pub fn pdf_resolved_sheet_bytes_with_welds(
    sheet: &ResolvedSheet,
    weld_symbols: &[PlacedWeldSymbol],
) -> Result<Vec<u8>, PdfSheetError> {
    for ws in weld_symbols {
        ws.validate().map_err(PdfSheetError::Invalid)?;
    }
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
            if !item.label.trim().is_empty() {
                let _ = writeln!(
                    ops.labels,
                    "BT /F2 {} Tf {} {} Td ({}) Tj ET",
                    fmt_pt(text_h),
                    fmt_pt(label[0] + text_h * 0.4),
                    fmt_pt(label[1] - text_h * 0.4),
                    encode_pdf_winansi(&item.label)
                );
            }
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

    for ws in weld_symbols {
        let anchor = map(ws.anchor);
        let ref_origin = map(ws.ref_origin);
        emit_weld_symbol_pdf(&mut ops.dimensions, ws, anchor, ref_origin, scale);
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
    let label = cadio_kernel::hlr::resolved_annotation_label(annotation, true);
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
            let has_stem = (knee_mm[0] - anchor_mm[0]).hypot(knee_mm[1] - anchor_mm[1]) > 1e-9;
            if has_stem {
                let _ = writeln!(
                    ops.dimensions,
                    "{} {} m {} {} l S",
                    fmt_pt(a[0]),
                    fmt_pt(a[1]),
                    fmt_pt(k[0]),
                    fmt_pt(k[1])
                );
            }
            let note_h = annotation
                .text_height_mm
                .filter(|h| h.is_finite() && *h > 0.0)
                .map(|h| h * scale)
                .unwrap_or(text_h);
            let mut pos = if has_stem {
                [k[0] + note_h * 0.5, k[1] + note_h * 0.4]
            } else {
                k
            };
            let anchor_shift = match annotation.text_anchor.as_deref() {
                Some("middle") => 0.5,
                Some("end") => 1.0,
                _ => 0.0,
            };
            if anchor_shift > 0.0 && !text.trim().is_empty() {
                let est_w = text.chars().count() as f64 * note_h * 0.56;
                let rot_rad = annotation
                    .text_rotation_deg
                    .filter(|r| r.is_finite())
                    .unwrap_or(0.0)
                    .to_radians();
                pos[0] -= anchor_shift * est_w * rot_rad.cos();
                pos[1] -= anchor_shift * est_w * rot_rad.sin();
            }
            if let Some(rot_deg) = annotation
                .text_rotation_deg
                .filter(|r| r.is_finite() && r.abs() > 1e-6)
                && !text.trim().is_empty()
            {
                let (sin_r, cos_r) = rot_deg.to_radians().sin_cos();
                let _ = writeln!(
                    ops.labels,
                    "BT /F1 {} Tf {} {} {} {} {} {} Tm ({}) Tj ET",
                    fmt_pt(note_h),
                    fmt_pt(cos_r),
                    fmt_pt(sin_r),
                    fmt_pt(-sin_r),
                    fmt_pt(cos_r),
                    fmt_pt(pos[0]),
                    fmt_pt(pos[1]),
                    encode_pdf_winansi(text)
                );
            } else {
                emit_resolved_label_pdf(&mut ops.labels, pos, note_h, text);
            }
        }
        AnnotationGeometry::BomBalloon {
            anchor_mm,
            center_mm,
            radius_mm,
            item_number,
            ..
        } => {
            emit_bom_balloon_pdf(
                &mut ops.dimensions,
                map(*anchor_mm),
                map(*center_mm),
                radius_mm * scale,
                *item_number,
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
