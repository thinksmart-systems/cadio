//! Semantic MBD/PMI rendering for Vector PDF 1.4 drawing sheets.

use std::fmt::Write as _;
use std::path::Path;

use cadio_kernel::hlr::ResolvedSheet;
use cadio_kernel::pmi::{ProjectedDatumFlag, ProjectedFcfBox, ProjectedViewPmi};
use cadio_model::SemanticGdtKind;

use crate::weld_symbol::PlacedWeldSymbol;

use super::resolved_sheet::{PdfSheetError, pdf_resolved_sheet_bytes_with_welds};
use super::{PT_PER_MM, assemble_pdf_14, encode_pdf_winansi, fmt_pt};

/// Write a resolved drawing sheet with projected semantic PMI as Vector PDF 1.4 to `path`.
pub fn write_pdf_resolved_sheet_with_pmi(
    sheet: &ResolvedSheet,
    weld_symbols: &[PlacedWeldSymbol],
    pmi: &[ProjectedViewPmi],
    path: &Path,
) -> Result<(), PdfSheetError> {
    if path.as_os_str().is_empty() {
        return Err(PdfSheetError::Invalid(
            "PDF output path cannot be empty".to_owned(),
        ));
    }
    let bytes = pdf_resolved_sheet_bytes_with_pmi(sheet, weld_symbols, pmi)?;
    std::fs::write(path, bytes)
        .map_err(|error| PdfSheetError::Io(format!("{}: {error}", path.display())))
}

/// Render a resolved drawing sheet with projected semantic PMI as `%PDF-1.4` bytes.
pub fn pdf_resolved_sheet_bytes_with_pmi(
    sheet: &ResolvedSheet,
    weld_symbols: &[PlacedWeldSymbol],
    pmi: &[ProjectedViewPmi],
) -> Result<Vec<u8>, PdfSheetError> {
    let base_bytes = pdf_resolved_sheet_bytes_with_welds(sheet, weld_symbols)?;
    if pmi.iter().all(ProjectedViewPmi::is_empty) {
        return Ok(base_bytes);
    }

    let base_str = String::from_utf8_lossy(&base_bytes);
    let stream_start = base_str
        .find("stream\n")
        .map(|i| i + "stream\n".len())
        .ok_or_else(|| PdfSheetError::Invalid("base PDF missing content stream".to_owned()))?;
    let stream_end = base_str
        .find("\nendstream")
        .ok_or_else(|| PdfSheetError::Invalid("base PDF missing endstream".to_owned()))?;
    let mut content = base_str[stream_start..stream_end].to_owned();
    content.push('\n');

    emit_projected_pmi_pdf(pmi, PT_PER_MM, &mut content);
    let page_w = sheet.size_mm[0] * PT_PER_MM;
    let page_h = sheet.size_mm[1] * PT_PER_MM;
    Ok(assemble_pdf_14(page_w, page_h, content.as_bytes()))
}

/// Append Vector PDF 1.4 drawing operators for all projected semantic PMI datum flags and FCFs.
pub fn emit_projected_pmi_pdf(views: &[ProjectedViewPmi], scale: f64, out: &mut String) {
    if views.iter().all(ProjectedViewPmi::is_empty) {
        return;
    }
    out.push_str("q\n0.12 0.23 0.54 RG 0.12 0.23 0.54 rg 0.45 w [] 0 d\n");
    for view in views {
        for datum in &view.datums {
            emit_datum_flag_pdf(datum, scale, out);
        }
        for fcf in &view.frames {
            emit_fcf_box_pdf(fcf, scale, out);
        }
    }
    out.push_str("Q\n");
}

fn emit_datum_flag_pdf(datum: &ProjectedDatumFlag, scale: f64, out: &mut String) {
    let a = [datum.anchor_2d[0] * scale, datum.anchor_2d[1] * scale];
    let c = [datum.flag_pos_2d[0] * scale, datum.flag_pos_2d[1] * scale];
    let half = (datum.box_half_mm * scale).max(5.5);
    let dx = c[0] - a[0];
    let dy = c[1] - a[1];
    let len = dx.hypot(dy).max(1e-6);
    let ux = dx / len;
    let uy = dy / len;
    let px = -uy;
    let py = ux;
    let tri_h = half * 0.7;
    let tri_w = half * 0.55;
    let tip = [a[0] + ux * tri_h, a[1] + uy * tri_h];
    let bl = [a[0] + px * tri_w, a[1] + py * tri_w];
    let br = [a[0] - px * tri_w, a[1] - py * tri_w];
    let edge = [c[0] - ux * half, c[1] - uy * half];

    let _ = writeln!(
        out,
        "{} {} m {} {} l {} {} l f",
        fmt_pt(bl[0]),
        fmt_pt(bl[1]),
        fmt_pt(br[0]),
        fmt_pt(br[1]),
        fmt_pt(tip[0]),
        fmt_pt(tip[1])
    );
    let _ = writeln!(
        out,
        "{} {} m {} {} l S",
        fmt_pt(tip[0]),
        fmt_pt(tip[1]),
        fmt_pt(edge[0]),
        fmt_pt(edge[1])
    );
    let _ = writeln!(
        out,
        "1 1 1 rg {} {} {} {} re B 0.12 0.23 0.54 rg",
        fmt_pt(c[0] - half),
        fmt_pt(c[1] - half),
        fmt_pt(half * 2.0),
        fmt_pt(half * 2.0)
    );
    let font = half * 1.15;
    let _ = writeln!(
        out,
        "BT /F2 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(font),
        fmt_pt(c[0] - font * 0.34),
        fmt_pt(c[1] - font * 0.34),
        datum.label
    );
}

fn emit_fcf_box_pdf(fcf: &ProjectedFcfBox, scale: f64, out: &mut String) {
    let bx = fcf.box_origin_2d[0] * scale;
    let by = fcf.box_origin_2d[1] * scale;
    let w = fcf.width_mm * scale;
    let h = fcf.height_mm * scale;
    let anchor = [fcf.anchor_2d[0] * scale, fcf.anchor_2d[1] * scale];
    let font = (h * 0.54).clamp(5.5, 11.0);

    let leader_start = if anchor[0] < bx {
        [bx, by + h * 0.5]
    } else if anchor[0] > bx + w {
        [bx + w, by + h * 0.5]
    } else if anchor[1] < by {
        [bx + w * 0.5, by]
    } else {
        [bx + w * 0.5, by + h]
    };
    let _ = writeln!(
        out,
        "{} {} m {} {} l S",
        fmt_pt(leader_start[0]),
        fmt_pt(leader_start[1]),
        fmt_pt(anchor[0]),
        fmt_pt(anchor[1])
    );
    let _ = writeln!(
        out,
        "1 1 1 rg {} {} {} {} re B 0.12 0.23 0.54 rg",
        fmt_pt(bx),
        fmt_pt(by),
        fmt_pt(w),
        fmt_pt(h)
    );

    let sym_w = fcf.cell_widths_mm.first().copied().unwrap_or(fcf.height_mm) * scale;
    let zone_w = fcf
        .cell_widths_mm
        .get(1)
        .copied()
        .unwrap_or(fcf.height_mm * 2.2)
        * scale;

    emit_semantic_gdt_symbol_pdf(
        fcf.characteristic,
        bx + sym_w * 0.5,
        by + h * 0.5,
        h * 0.62,
        out,
    );

    let mut cur_x = bx + sym_w;
    let _ = writeln!(
        out,
        "{} {} m {} {} l S",
        fmt_pt(cur_x),
        fmt_pt(by),
        fmt_pt(cur_x),
        fmt_pt(by + h)
    );
    let zone_text = fcf
        .zone_label_utf8()
        .replace('\u{24C2}', "(M)")
        .replace('\u{24C1}', "(L)")
        .replace('\u{24CA}', "(U)");
    let _ = writeln!(
        out,
        "BT /F1 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(font),
        fmt_pt(cur_x + font * 0.28),
        fmt_pt(by + (h - font) * 0.42),
        encode_pdf_winansi(&zone_text)
    );
    cur_x += zone_w;

    for (idx, entry) in fcf.datum_frame.iter().enumerate() {
        let cw = fcf
            .cell_widths_mm
            .get(2 + idx)
            .copied()
            .unwrap_or(fcf.height_mm)
            * scale;
        let _ = writeln!(
            out,
            "{} {} m {} {} l S",
            fmt_pt(cur_x),
            fmt_pt(by),
            fmt_pt(cur_x),
            fmt_pt(by + h)
        );
        let _ = writeln!(
            out,
            "BT /F2 {} Tf {} {} Td ({}) Tj ET",
            fmt_pt(font),
            fmt_pt(cur_x + font * 0.30),
            fmt_pt(by + (h - font) * 0.42),
            encode_pdf_winansi(&entry.label_ascii())
        );
        cur_x += cw;
    }
}

fn emit_pdf_circle(cx: f64, cy: f64, r: f64, out: &mut String) {
    let k = r * 0.552_284_749_8;
    let _ = writeln!(
        out,
        "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c S",
        fmt_pt(cx + r),
        fmt_pt(cy),
        fmt_pt(cx + r),
        fmt_pt(cy + k),
        fmt_pt(cx + k),
        fmt_pt(cy + r),
        fmt_pt(cx),
        fmt_pt(cy + r),
        fmt_pt(cx - k),
        fmt_pt(cy + r),
        fmt_pt(cx - r),
        fmt_pt(cy + k),
        fmt_pt(cx - r),
        fmt_pt(cy),
        fmt_pt(cx - r),
        fmt_pt(cy - k),
        fmt_pt(cx - k),
        fmt_pt(cy - r),
        fmt_pt(cx),
        fmt_pt(cy - r),
        fmt_pt(cx + k),
        fmt_pt(cy - r),
        fmt_pt(cx + r),
        fmt_pt(cy - k),
        fmt_pt(cx + r),
        fmt_pt(cy),
    );
}

fn emit_semantic_gdt_symbol_pdf(
    kind: SemanticGdtKind,
    cx: f64,
    cy: f64,
    size: f64,
    out: &mut String,
) {
    let r = size * 0.44;
    match kind {
        SemanticGdtKind::Flatness => {
            let s = r * 0.35;
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} l {} {} l h S",
                fmt_pt(cx - r - s * 0.5),
                fmt_pt(cy - r * 0.55),
                fmt_pt(cx + r - s * 0.5),
                fmt_pt(cy - r * 0.55),
                fmt_pt(cx + r + s * 0.5),
                fmt_pt(cy + r * 0.55),
                fmt_pt(cx - r + s * 0.5),
                fmt_pt(cy + r * 0.55),
            );
        }
        SemanticGdtKind::Parallelism => {
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} m {} {} l S",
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
        SemanticGdtKind::Perpendicularity => {
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} m {} {} l S",
                fmt_pt(cx - r),
                fmt_pt(cy - r * 0.75),
                fmt_pt(cx + r),
                fmt_pt(cy - r * 0.75),
                fmt_pt(cx),
                fmt_pt(cy - r * 0.75),
                fmt_pt(cx),
                fmt_pt(cy + r * 0.85),
            );
        }
        SemanticGdtKind::Concentricity => {
            emit_pdf_circle(cx, cy, r, out);
            emit_pdf_circle(cx, cy, r * 0.48, out);
        }
        SemanticGdtKind::Position => {
            emit_pdf_circle(cx, cy, r * 0.7, out);
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} m {} {} l S",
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
        SemanticGdtKind::Cylindricity => {
            emit_pdf_circle(cx, cy, r * 0.52, out);
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} m {} {} l S",
                fmt_pt(cx - r * 0.9),
                fmt_pt(cy - r * 0.8),
                fmt_pt(cx - r * 0.3),
                fmt_pt(cy + r * 0.8),
                fmt_pt(cx + r * 0.3),
                fmt_pt(cy - r * 0.8),
                fmt_pt(cx + r * 0.9),
                fmt_pt(cy + r * 0.8),
            );
        }
        SemanticGdtKind::Runout { total: false } => {
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} m {} {} l {} {} m {} {} l S",
                fmt_pt(cx - r * 0.7),
                fmt_pt(cy - r * 0.7),
                fmt_pt(cx + r * 0.7),
                fmt_pt(cy + r * 0.7),
                fmt_pt(cx + r * 0.7),
                fmt_pt(cy + r * 0.7),
                fmt_pt(cx + r * 0.15),
                fmt_pt(cy + r * 0.65),
                fmt_pt(cx + r * 0.7),
                fmt_pt(cy + r * 0.7),
                fmt_pt(cx + r * 0.65),
                fmt_pt(cy + r * 0.15),
            );
        }
        SemanticGdtKind::Runout { total: true } => {
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} m {} {} l {} {} m {} {} l S",
                fmt_pt(cx - r * 0.8),
                fmt_pt(cy - r * 0.7),
                fmt_pt(cx + r * 0.8),
                fmt_pt(cy - r * 0.7),
                fmt_pt(cx - r * 0.7),
                fmt_pt(cy - r * 0.7),
                fmt_pt(cx),
                fmt_pt(cy + r * 0.7),
                fmt_pt(cx),
                fmt_pt(cy - r * 0.7),
                fmt_pt(cx + r * 0.7),
                fmt_pt(cy + r * 0.7),
            );
        }
        SemanticGdtKind::ProfileOfSurface { .. } => {
            let k = r * 0.9 * 0.552_284_749_8;
            let ry = cy - r * 0.35;
            let rx = r * 0.9;
            let _ = writeln!(
                out,
                "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c h S",
                fmt_pt(cx - rx),
                fmt_pt(ry),
                fmt_pt(cx - rx),
                fmt_pt(ry + k),
                fmt_pt(cx - k),
                fmt_pt(ry + rx),
                fmt_pt(cx),
                fmt_pt(ry + rx),
                fmt_pt(cx + k),
                fmt_pt(ry + rx),
                fmt_pt(cx + rx),
                fmt_pt(ry + k),
                fmt_pt(cx + rx),
                fmt_pt(ry),
            );
        }
    }
}
