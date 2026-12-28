//! Semantic MBD/PMI rendering for SVG 1.1 drawing sheets (`<g id="pmi-gdt">`).

use std::path::Path;

use cadio_kernel::hlr::ResolvedSheet;
use cadio_kernel::pmi::{ProjectedDatumFlag, ProjectedFcfBox, ProjectedViewPmi};

use crate::threemf::escape_xml;
use crate::weld_symbol::PlacedWeldSymbol;

use super::render::{fmt_num, push_layer};
use super::resolved_sheet::{SvgSheetError, svg_resolved_sheet_with_welds};

/// Write a resolved drawing sheet with projected semantic PMI as SVG 1.1 to `path`.
pub fn write_svg_resolved_sheet_with_pmi(
    sheet: &ResolvedSheet,
    weld_symbols: &[PlacedWeldSymbol],
    pmi: &[ProjectedViewPmi],
    path: &Path,
) -> Result<(), SvgSheetError> {
    let text = svg_resolved_sheet_with_pmi(sheet, weld_symbols, pmi)?;
    std::fs::write(path, text)
        .map_err(|error| SvgSheetError::Io(format!("{}: {error}", path.display())))
}

/// Render a resolved drawing sheet with projected semantic PMI datum flags and FCF boxes to SVG 1.1.
pub fn svg_resolved_sheet_with_pmi(
    sheet: &ResolvedSheet,
    weld_symbols: &[PlacedWeldSymbol],
    pmi: &[ProjectedViewPmi],
) -> Result<String, SvgSheetError> {
    let base = svg_resolved_sheet_with_welds(sheet, weld_symbols)?;
    if pmi.iter().all(ProjectedViewPmi::is_empty) {
        return Ok(base);
    }
    let height_mm = sheet.size_mm[1];
    let flip = |p: [f64; 2]| [p[0], height_mm - p[1]];
    let mut elems = Vec::new();
    render_projected_pmi_svg(pmi, &flip, &mut elems);

    let mut layer = String::new();
    push_layer(&mut layer, "pmi-gdt", None, "#1E3A8A", "0.24", &elems);

    if let Some(pos) = base.rfind("</svg>") {
        let mut out = String::with_capacity(base.len() + layer.len());
        out.push_str(&base[..pos]);
        out.push_str(&layer);
        out.push_str(&base[pos..]);
        Ok(out)
    } else {
        Ok(base)
    }
}

/// Emit SVG elements for projected semantic PMI datum flags and compartmentalized FCF boxes.
pub fn render_projected_pmi_svg(
    views: &[ProjectedViewPmi],
    flip: &impl Fn([f64; 2]) -> [f64; 2],
    elems: &mut Vec<String>,
) {
    for view in views {
        for datum in &view.datums {
            render_datum_flag_svg(datum, flip, elems);
        }
        for fcf in &view.frames {
            render_fcf_box_svg(fcf, flip, elems);
        }
    }
}

fn render_datum_flag_svg(
    datum: &ProjectedDatumFlag,
    flip: &impl Fn([f64; 2]) -> [f64; 2],
    elems: &mut Vec<String>,
) {
    let a = flip(datum.anchor_2d);
    let c = flip(datum.flag_pos_2d);
    let half = datum.box_half_mm.max(2.0);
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
    let base_l = [a[0] + px * tri_w, a[1] + py * tri_w];
    let base_r = [a[0] - px * tri_w, a[1] - py * tri_w];

    elems.push(format!(
        "<polygon points=\"{},{} {},{} {},{}\" fill=\"#1E3A8A\" stroke=\"none\"/>",
        fmt_num(base_l[0]),
        fmt_num(base_l[1]),
        fmt_num(base_r[0]),
        fmt_num(base_r[1]),
        fmt_num(tip[0]),
        fmt_num(tip[1])
    ));
    let edge = [c[0] - ux * half, c[1] - uy * half];
    elems.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(tip[0]),
        fmt_num(tip[1]),
        fmt_num(edge[0]),
        fmt_num(edge[1])
    ));
    elems.push(format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\" data-pmi-datum=\"{}\"/>",
        fmt_num(c[0] - half),
        fmt_num(c[1] - half),
        fmt_num(half * 2.0),
        fmt_num(half * 2.0),
        datum.label
    ));
    let font = half * 1.15;
    elems.push(format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" text-anchor=\"middle\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(c[0]),
        fmt_num(c[1] + font * 0.36),
        fmt_num(font),
        datum.label
    ));
}

fn render_fcf_box_svg(
    fcf: &ProjectedFcfBox,
    flip: &impl Fn([f64; 2]) -> [f64; 2],
    elems: &mut Vec<String>,
) {
    let top_left = flip([fcf.box_origin_2d[0], fcf.box_origin_2d[1] + fcf.height_mm]);
    let anchor = flip(fcf.anchor_2d);
    let bx = top_left[0];
    let by = top_left[1];
    let w = fcf.width_mm;
    let h = fcf.height_mm;
    let font = (h * 0.56).clamp(2.0, 4.2);

    let leader_start = if anchor[0] < bx {
        [bx, by + h * 0.5]
    } else {
        [bx + w, by + h * 0.5]
    };
    elems.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(leader_start[0]),
        fmt_num(leader_start[1]),
        fmt_num(anchor[0]),
        fmt_num(anchor[1])
    ));
    elems.push(format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\" data-pmi-fcf=\"{}\" data-pmi-standard=\"{}\"/>",
        fmt_num(bx),
        fmt_num(by),
        fmt_num(w),
        fmt_num(h),
        escape_xml(&fcf.frame_id),
        fcf.standard.as_str()
    ));

    let sym_w = fcf.cell_widths_mm.first().copied().unwrap_or(h);
    let zone_w = fcf.cell_widths_mm.get(1).copied().unwrap_or(h * 2.2);
    let text_y = by + h * 0.68;

    elems.push(format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" text-anchor=\"middle\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(bx + sym_w * 0.5),
        fmt_num(text_y),
        fmt_num(font * 1.05),
        escape_xml(fcf.characteristic.symbol_utf8())
    ));

    let mut cur_x = bx + sym_w;
    elems.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(cur_x),
        fmt_num(by),
        fmt_num(cur_x),
        fmt_num(by + h)
    ));
    elems.push(format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" text-anchor=\"middle\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(cur_x + zone_w * 0.5),
        fmt_num(text_y),
        fmt_num(font),
        escape_xml(&fcf.zone_label_utf8())
    ));
    cur_x += zone_w;

    for (idx, entry) in fcf.datum_frame.iter().enumerate() {
        let cw = fcf.cell_widths_mm.get(2 + idx).copied().unwrap_or(h);
        elems.push(format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
            fmt_num(cur_x),
            fmt_num(by),
            fmt_num(cur_x),
            fmt_num(by + h)
        ));
        elems.push(format!(
            "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" text-anchor=\"middle\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
            fmt_num(cur_x + cw * 0.5),
            fmt_num(text_y),
            fmt_num(font),
            escape_xml(&entry.label_utf8())
        ));
        cur_x += cw;
    }
}
