//! Pure-Rust AWS A2.4 and ISO 2553 2D weld callout symbol layout and SVG/PDF rendering.
//!
//! Translates semantic [`cadio_model::WeldCallout`] specifications into standard 2D vector
//! drafting symbols:
//! - Leader line with filled arrowhead pointing to the 2D joint anchor
//! - Horizontal reference line (solid for AWS A2.4; solid + dashed identification line for ISO 2553)
//! - Weld symbol glyphs for [`WeldKind::Fillet`], [`WeldKind::Groove`], [`WeldKind::Butt`],
//!   [`WeldKind::Plug`], and [`WeldKind::Seam`]
//! - Bend-vertex modifiers: `all_around` circle and `field_weld` filled flag
//! - Dimension text: `size_mm` (left of glyph) and optional `length_mm - pitch_mm` (right of glyph)
//! - Optional `<` tail fork with standard / anchor note label

use std::fmt::Write as _;

use cadio_model::{WeldCallout, WeldKind, WeldStandard};

use crate::pdf::{encode_pdf_winansi, fmt_pt};
use crate::svg::fmt_num;
use crate::threemf::escape_xml;

/// A 2D placed weld callout symbol ready for SVG or PDF drawing rendering.
///
/// Coordinates are stated in the view's 2D Y-up coordinate system (view units for
/// `EngineeringDrawing` / `DrawingProjection`, or sheet millimetres for `ResolvedSheet`).
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedWeldSymbol {
    /// Semantic weld callout specification (standard, kind, size, pitch, length, flags).
    pub callout: WeldCallout,
    /// Projected 2D anchor point where the leader arrowhead terminates.
    pub anchor: [f64; 2],
    /// 2D bend vertex where the leader line meets the horizontal reference line.
    pub ref_origin: [f64; 2],
    /// When `true`, the reference line extends in `+X` from `ref_origin`; otherwise `-X`.
    pub extend_right: bool,
}

impl PlacedWeldSymbol {
    /// Validate the underlying [`WeldCallout`] and ensure all 2D coordinates are finite.
    pub fn validate(&self) -> Result<(), String> {
        self.callout.validate()?;
        if !self.anchor.iter().all(|v| v.is_finite()) {
            return Err("weld symbol anchor contains non-finite coordinate".to_owned());
        }
        if !self.ref_origin.iter().all(|v| v.is_finite()) {
            return Err("weld symbol ref_origin contains non-finite coordinate".to_owned());
        }
        Ok(())
    }
}

/// Format a positive weld dimension value cleanly without trailing zeros (e.g. `4`, `3.5`).
pub(crate) fn format_weld_metric(value: f64) -> String {
    let clean = if value.abs() < 1e-9 { 0.0 } else { value };
    let formatted = format!("{clean:.2}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Format the left-of-symbol size label (e.g. `"4"` or `"3.5"`).
pub(crate) fn size_label(callout: &WeldCallout) -> String {
    format_weld_metric(callout.size_mm)
}

/// Format the optional right-of-symbol length/pitch label (e.g. `"25-50"`, `"25"`, or `"@50"`).
pub(crate) fn length_pitch_label(callout: &WeldCallout) -> Option<String> {
    match (callout.length_mm, callout.pitch_mm) {
        (Some(len), Some(pitch)) => Some(format!(
            "{}-{}",
            format_weld_metric(len),
            format_weld_metric(pitch)
        )),
        (Some(len), None) => Some(format_weld_metric(len)),
        (None, Some(pitch)) => Some(format!("@{}", format_weld_metric(pitch))),
        (None, None) => None,
    }
}

/// Format the optional tail label carrying the standard name and optional `anchor_edge` note.
pub(crate) fn tail_label(callout: &WeldCallout) -> String {
    let std_label = match callout.standard {
        WeldStandard::AwsA24 => "AWS A2.4",
        WeldStandard::Iso2553 => "ISO 2553",
    };
    match &callout.anchor_edge {
        Some(edge) if !edge.trim().is_empty() => format!("{std_label} ({})", edge.trim()),
        _ => std_label.to_owned(),
    }
}

/// Precomputed layout metrics (in the caller's target drawing units: mm for SVG, pt for PDF).
struct WeldMetrics {
    /// Horizontal direction multiplier (`+1.0` for right, `-1.0` for left).
    dir: f64,
    /// Sign for "above reference line" in the target coordinate system (`-1.0` for SVG Y-down, `+1.0` for PDF Y-up).
    up_sign: f64,
    /// Glyph height (nominal symbol size).
    glyph_h: f64,
    /// Arrowhead length.
    arrow_len: f64,
    /// Arrowhead half-width.
    arrow_half_w: f64,
    /// Text height.
    text_h: f64,
    /// Radius of the `all_around` circle at the bend vertex.
    all_around_r: f64,
    /// Tail fork horizontal run and vertical half-spread.
    tail_dx: f64,
    tail_dy: f64,
    /// Vertical offset of the ISO 2553 dashed identification line below the solid reference line.
    iso_dash_offset: f64,
    /// X coordinate of the weld glyph center.
    sym_cx: f64,
    /// End of the horizontal reference line.
    ref_end: [f64; 2],
    size_text: String,
    lp_text: Option<String>,
    tail_text: String,
}

impl WeldMetrics {
    fn compute(
        symbol: &PlacedWeldSymbol,
        ref_origin: [f64; 2],
        unit_scale: f64,
        y_down: bool,
    ) -> Self {
        let dir = if symbol.extend_right { 1.0 } else { -1.0 };
        let up_sign = if y_down { -1.0 } else { 1.0 };
        let glyph_h = 3.8 * unit_scale;
        let text_h = 2.6 * unit_scale;
        let size_text = size_label(&symbol.callout);
        let lp_text = length_pitch_label(&symbol.callout);
        let tail_text = tail_label(&symbol.callout);

        let left_w = (size_text.chars().count() as f64 * text_h * 0.65).max(3.5 * unit_scale);
        let right_w = lp_text.as_ref().map_or(3.0 * unit_scale, |t| {
            (t.chars().count() as f64 * text_h * 0.65).max(4.0 * unit_scale)
        });
        let ref_len = (left_w + glyph_h * 1.8 + right_w + 4.0 * unit_scale).max(16.0 * unit_scale);

        let ref_end = [ref_origin[0] + dir * ref_len, ref_origin[1]];
        // Place symbol near the middle of the reference line, leaving room for size on the left
        // and length-pitch on the right.
        let sym_cx = if symbol.extend_right {
            ref_origin[0] + left_w + glyph_h * 0.9 + 1.5 * unit_scale
        } else {
            ref_origin[0] - right_w - glyph_h * 0.9 - 1.5 * unit_scale
        };

        Self {
            dir,
            up_sign,
            glyph_h,
            arrow_len: 2.8 * unit_scale,
            arrow_half_w: 0.9 * unit_scale,
            text_h,
            all_around_r: 1.5 * unit_scale,
            tail_dx: 3.0 * unit_scale,
            tail_dy: 2.4 * unit_scale,
            iso_dash_offset: 1.3 * unit_scale,
            sym_cx,
            ref_end,
            size_text,
            lp_text,
            tail_text,
        }
    }

    /// Vertical side multiplier for the arrow-side weld symbol relative to the solid reference line.
    ///
    /// - AWS A2.4: arrow-side sits **below** the reference line (`-up_sign`).
    /// - ISO 2553: arrow-side sits **above** the solid reference line (`+up_sign`), while the
    ///   dashed identification line sits below (`-up_sign`).
    fn symbol_side(&self, standard: WeldStandard) -> f64 {
        match standard {
            WeldStandard::AwsA24 => -self.up_sign,
            WeldStandard::Iso2553 => self.up_sign,
        }
    }
}

/// Compute conservative 2D bounding box `(min, max)` of a [`PlacedWeldSymbol`] in Y-up units
/// scaled by `scale` (mm for SVG, pt for PDF), for automatic view-bounds measurement.
pub fn weld_symbol_bounds(
    symbol: &PlacedWeldSymbol,
    scale: f64,
    unit_scale: f64,
) -> ([f64; 2], [f64; 2]) {
    let a = [symbol.anchor[0] * scale, symbol.anchor[1] * scale];
    let r = [symbol.ref_origin[0] * scale, symbol.ref_origin[1] * scale];
    let m = WeldMetrics::compute(symbol, r, unit_scale, false);
    let tail_text_w = m.tail_text.chars().count() as f64 * m.text_h * 0.62;
    let far_x = m.ref_end[0] + m.dir * (m.tail_dx + tail_text_w + 2.0 * unit_scale);
    let pad_y = m.glyph_h * 1.8 + m.text_h;

    let min_x = a[0].min(r[0]).min(m.ref_end[0]).min(far_x) - 2.0 * unit_scale;
    let max_x = a[0].max(r[0]).max(m.ref_end[0]).max(far_x) + 2.0 * unit_scale;
    let min_y = a[1].min(r[1] - pad_y);
    let max_y = a[1].max(r[1] + pad_y);
    ([min_x, min_y], [max_x, max_y])
}

/// Compute the 3 vertices of a filled arrowhead at `tip` pointing from `tail` toward `tip`.
fn arrowhead_triangle(tip: [f64; 2], tail: [f64; 2], len: f64, half_w: f64) -> [[f64; 2]; 3] {
    let dx = tip[0] - tail[0];
    let dy = tip[1] - tail[1];
    let norm = dx.hypot(dy);
    let (ux, uy) = if norm > 1e-9 {
        (dx / norm, dy / norm)
    } else {
        (-1.0, 0.0)
    };
    let px = -uy;
    let py = ux;
    let base = [tip[0] - ux * len, tip[1] - uy * len];
    [
        tip,
        [base[0] + px * half_w, base[1] + py * half_w],
        [base[0] - px * half_w, base[1] - py * half_w],
    ]
}

/// Render a [`PlacedWeldSymbol`] as SVG 1.1 vector elements into `out`.
///
/// `anchor_svg` and `ref_origin_svg` must already be mapped to SVG Y-down millimetre coordinates.
/// `unit_scale` is `1.0` for standard 1:1 mm sheets.
pub fn render_weld_symbol_svg(
    symbol: &PlacedWeldSymbol,
    anchor_svg: [f64; 2],
    ref_origin_svg: [f64; 2],
    unit_scale: f64,
    out: &mut Vec<String>,
) {
    let m = WeldMetrics::compute(symbol, ref_origin_svg, unit_scale, true);
    let color = "#0F172A";
    let side = m.symbol_side(symbol.callout.standard);

    // 1. Leader line from anchor to reference-line bend vertex + filled arrowhead
    out.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(anchor_svg[0]),
        fmt_num(anchor_svg[1]),
        fmt_num(ref_origin_svg[0]),
        fmt_num(ref_origin_svg[1])
    ));
    let [t0, t1, t2] = arrowhead_triangle(anchor_svg, ref_origin_svg, m.arrow_len, m.arrow_half_w);
    out.push(format!(
        "<polygon points=\"{},{} {},{} {},{}\" fill=\"{color}\" stroke=\"none\"/>",
        fmt_num(t0[0]),
        fmt_num(t0[1]),
        fmt_num(t1[0]),
        fmt_num(t1[1]),
        fmt_num(t2[0]),
        fmt_num(t2[1])
    ));

    // 2. Solid horizontal reference line
    out.push(format!(
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
        fmt_num(ref_origin_svg[0]),
        fmt_num(ref_origin_svg[1]),
        fmt_num(m.ref_end[0]),
        fmt_num(m.ref_end[1])
    ));

    // 3. ISO 2553 dashed identification line parallel to and below the solid reference line
    if symbol.callout.standard == WeldStandard::Iso2553 {
        let dash_y = ref_origin_svg[1] - m.up_sign * m.iso_dash_offset;
        out.push(format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke-dasharray=\"{},{}\"/>",
            fmt_num(ref_origin_svg[0]),
            fmt_num(dash_y),
            fmt_num(m.ref_end[0]),
            fmt_num(dash_y),
            fmt_num(1.8 * unit_scale),
            fmt_num(1.2 * unit_scale)
        ));
    }

    // 4. All-around circle at leader/reference bend vertex
    if symbol.callout.all_around {
        out.push(format!(
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\"/>",
            fmt_num(ref_origin_svg[0]),
            fmt_num(ref_origin_svg[1]),
            fmt_num(m.all_around_r)
        ));
    }

    // 5. Field-weld filled flag at leader/reference bend vertex
    if symbol.callout.field_weld {
        let mast_h = m.glyph_h * 1.45;
        let flag_w = m.glyph_h * 0.95;
        let flag_h = m.glyph_h * 0.6;
        let top_y = ref_origin_svg[1] + m.up_sign * mast_h;
        let mid_y = top_y - m.up_sign * flag_h * 0.5;
        let base_y = top_y - m.up_sign * flag_h;
        out.push(format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
            fmt_num(ref_origin_svg[0]),
            fmt_num(ref_origin_svg[1]),
            fmt_num(ref_origin_svg[0]),
            fmt_num(top_y)
        ));
        out.push(format!(
            "<polygon points=\"{},{} {},{} {},{}\" fill=\"{color}\" stroke=\"none\"/>",
            fmt_num(ref_origin_svg[0]),
            fmt_num(top_y),
            fmt_num(ref_origin_svg[0] + m.dir * flag_w),
            fmt_num(mid_y),
            fmt_num(ref_origin_svg[0]),
            fmt_num(base_y)
        ));
    }

    // 6. Weld symbol glyph on the arrow side of the reference line
    render_weld_glyph_svg(
        symbol.callout.kind,
        m.sym_cx,
        ref_origin_svg[1],
        m.glyph_h,
        side,
        out,
    );

    // 7. Dimension text: size_mm (left of symbol) and optional length_mm - pitch_mm (right of symbol)
    let text_y = if side > 0.0 {
        // Below reference line in SVG Y-down
        ref_origin_svg[1] + m.glyph_h * 0.78
    } else {
        // Above reference line in SVG Y-down
        ref_origin_svg[1] - m.glyph_h * 0.28
    };
    let size_x = m.sym_cx - m.glyph_h * 0.85;
    out.push(format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"end\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"{color}\" stroke=\"none\">{}</text>",
        fmt_num(size_x),
        fmt_num(text_y),
        fmt_num(m.text_h),
        escape_xml(&m.size_text)
    ));
    if let Some(lp) = &m.lp_text {
        let lp_x = m.sym_cx + m.glyph_h * 0.85;
        out.push(format!(
            "<text x=\"{}\" y=\"{}\" text-anchor=\"start\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"{color}\" stroke=\"none\">{}</text>",
            fmt_num(lp_x),
            fmt_num(text_y),
            fmt_num(m.text_h),
            escape_xml(lp)
        ));
    }

    // 8. Tail `<` fork + standard/note text
    let tail_x = m.ref_end[0] + m.dir * m.tail_dx;
    let tail_y1 = m.ref_end[1] - m.tail_dy;
    let tail_y2 = m.ref_end[1] + m.tail_dy;
    out.push(format!(
        "<polyline points=\"{},{} {},{} {},{}\"/>",
        fmt_num(tail_x),
        fmt_num(tail_y1),
        fmt_num(m.ref_end[0]),
        fmt_num(m.ref_end[1]),
        fmt_num(tail_x),
        fmt_num(tail_y2)
    ));
    let tail_anchor = if symbol.extend_right { "start" } else { "end" };
    let tail_text_x = tail_x + m.dir * 0.8 * unit_scale;
    out.push(format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"{tail_anchor}\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"{color}\" stroke=\"none\">{}</text>",
        fmt_num(tail_text_x),
        fmt_num(m.ref_end[1] + m.text_h * 0.35),
        fmt_num(m.text_h * 0.9),
        escape_xml(&m.tail_text)
    ));
}

fn render_weld_glyph_svg(
    kind: WeldKind,
    cx: f64,
    ref_y: f64,
    h: f64,
    side: f64,
    out: &mut Vec<String>,
) {
    let half = h * 0.5;
    let tip_y = ref_y + side * h;
    match kind {
        WeldKind::Fillet => {
            // Right triangle: vertical leg on left, hypotenuse sloping to right on reference line
            out.push(format!(
                "<polygon points=\"{},{} {},{} {},{}\" fill=\"none\"/>",
                fmt_num(cx - half),
                fmt_num(ref_y),
                fmt_num(cx - half),
                fmt_num(tip_y),
                fmt_num(cx + half),
                fmt_num(ref_y)
            ));
        }
        WeldKind::Groove => {
            // V-groove: apex on reference line, arms opening away from reference line
            out.push(format!(
                "<polyline points=\"{},{} {},{} {},{}\"/>",
                fmt_num(cx - half),
                fmt_num(tip_y),
                fmt_num(cx),
                fmt_num(ref_y),
                fmt_num(cx + half),
                fmt_num(tip_y)
            ));
        }
        WeldKind::Butt => {
            // Square butt: two parallel vertical lines perpendicular to the reference line
            let gap = h * 0.22;
            out.push(format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(cx - gap),
                fmt_num(ref_y),
                fmt_num(cx - gap),
                fmt_num(tip_y)
            ));
            out.push(format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(cx + gap),
                fmt_num(ref_y),
                fmt_num(cx + gap),
                fmt_num(tip_y)
            ));
        }
        WeldKind::Plug => {
            // Plug/slot weld: rectangle sitting on reference line
            let rect_w = h * 1.1;
            let rect_h = h * 0.65;
            let y_top = ref_y.min(ref_y + side * rect_h);
            out.push(format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\"/>",
                fmt_num(cx - rect_w * 0.5),
                fmt_num(y_top),
                fmt_num(rect_w),
                fmt_num(rect_h)
            ));
        }
        WeldKind::Seam => {
            // Seam weld: circle with two horizontal parallel lines across it
            let r = h * 0.45;
            let cy = ref_y + side * r;
            let line_dx = r * 1.35;
            out.push(format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\"/>",
                fmt_num(cx),
                fmt_num(cy),
                fmt_num(r)
            ));
            for offset in [-r * 0.35, r * 0.35] {
                out.push(format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                    fmt_num(cx - line_dx),
                    fmt_num(cy + offset),
                    fmt_num(cx + line_dx),
                    fmt_num(cy + offset)
                ));
            }
        }
    }
}

/// Emit PDF 1.4 vector commands for a [`PlacedWeldSymbol`] into `out`.
///
/// `anchor_pt` and `ref_origin_pt` must be in PDF Y-up PostScript points.
/// `unit_scale` is in points per logical weld-unit (typically `PT_PER_MM` for 1:1 mm sheets).
pub fn emit_weld_symbol_pdf(
    out: &mut String,
    symbol: &PlacedWeldSymbol,
    anchor_pt: [f64; 2],
    ref_origin_pt: [f64; 2],
    unit_scale: f64,
) {
    let m = WeldMetrics::compute(symbol, ref_origin_pt, unit_scale, false);
    let side = m.symbol_side(symbol.callout.standard);

    let _ = writeln!(out, "q");
    let _ = writeln!(
        out,
        "0.06 0.09 0.16 RG 0.06 0.09 0.16 rg 0.55 w 1 J 1 j [] 0 d"
    );

    // 1. Leader line + filled arrowhead
    let _ = writeln!(
        out,
        "{} {} m {} {} l S",
        fmt_pt(anchor_pt[0]),
        fmt_pt(anchor_pt[1]),
        fmt_pt(ref_origin_pt[0]),
        fmt_pt(ref_origin_pt[1])
    );
    let [t0, t1, t2] = arrowhead_triangle(anchor_pt, ref_origin_pt, m.arrow_len, m.arrow_half_w);
    let _ = writeln!(
        out,
        "{} {} m {} {} l {} {} l h f",
        fmt_pt(t0[0]),
        fmt_pt(t0[1]),
        fmt_pt(t1[0]),
        fmt_pt(t1[1]),
        fmt_pt(t2[0]),
        fmt_pt(t2[1])
    );

    // 2. Solid horizontal reference line
    let _ = writeln!(
        out,
        "{} {} m {} {} l S",
        fmt_pt(ref_origin_pt[0]),
        fmt_pt(ref_origin_pt[1]),
        fmt_pt(m.ref_end[0]),
        fmt_pt(m.ref_end[1])
    );

    // 3. ISO 2553 dashed identification line below solid reference line
    if symbol.callout.standard == WeldStandard::Iso2553 {
        let dash_y = ref_origin_pt[1] - m.up_sign * m.iso_dash_offset;
        let _ = writeln!(
            out,
            "[{} {}] 0 d {} {} m {} {} l S [] 0 d",
            fmt_pt(1.8 * unit_scale),
            fmt_pt(1.2 * unit_scale),
            fmt_pt(ref_origin_pt[0]),
            fmt_pt(dash_y),
            fmt_pt(m.ref_end[0]),
            fmt_pt(dash_y)
        );
    }

    // 4. All-around circle at bend vertex
    if symbol.callout.all_around {
        emit_pdf_circle(out, ref_origin_pt[0], ref_origin_pt[1], m.all_around_r);
    }

    // 5. Field-weld filled flag at bend vertex
    if symbol.callout.field_weld {
        let mast_h = m.glyph_h * 1.45;
        let flag_w = m.glyph_h * 0.95;
        let flag_h = m.glyph_h * 0.6;
        let top_y = ref_origin_pt[1] + m.up_sign * mast_h;
        let mid_y = top_y - m.up_sign * flag_h * 0.5;
        let base_y = top_y - m.up_sign * flag_h;
        let _ = writeln!(
            out,
            "{} {} m {} {} l S",
            fmt_pt(ref_origin_pt[0]),
            fmt_pt(ref_origin_pt[1]),
            fmt_pt(ref_origin_pt[0]),
            fmt_pt(top_y)
        );
        let _ = writeln!(
            out,
            "{} {} m {} {} l {} {} l h f",
            fmt_pt(ref_origin_pt[0]),
            fmt_pt(top_y),
            fmt_pt(ref_origin_pt[0] + m.dir * flag_w),
            fmt_pt(mid_y),
            fmt_pt(ref_origin_pt[0]),
            fmt_pt(base_y)
        );
    }

    // 6. Weld symbol glyph
    emit_weld_glyph_pdf(
        out,
        symbol.callout.kind,
        m.sym_cx,
        ref_origin_pt[1],
        m.glyph_h,
        side,
    );

    // 7. Dimension text: size_mm (left of glyph) & optional length-pitch (right of glyph)
    let text_y = if side < 0.0 {
        // Below reference line in PDF Y-up
        ref_origin_pt[1] - m.glyph_h * 0.78
    } else {
        // Above reference line in PDF Y-up
        ref_origin_pt[1] + m.glyph_h * 0.22
    };
    let size_w_est = m.size_text.chars().count() as f64 * m.text_h * 0.55;
    let size_x = m.sym_cx - m.glyph_h * 0.85 - size_w_est;
    let _ = writeln!(
        out,
        "BT /F1 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(m.text_h),
        fmt_pt(size_x),
        fmt_pt(text_y),
        encode_pdf_winansi(&m.size_text)
    );
    if let Some(lp) = &m.lp_text {
        let lp_x = m.sym_cx + m.glyph_h * 0.85;
        let _ = writeln!(
            out,
            "BT /F1 {} Tf {} {} Td ({}) Tj ET",
            fmt_pt(m.text_h),
            fmt_pt(lp_x),
            fmt_pt(text_y),
            encode_pdf_winansi(lp)
        );
    }

    // 8. Tail `<` fork + standard/note text
    let tail_x = m.ref_end[0] + m.dir * m.tail_dx;
    let tail_y1 = m.ref_end[1] + m.tail_dy;
    let tail_y2 = m.ref_end[1] - m.tail_dy;
    let _ = writeln!(
        out,
        "{} {} m {} {} l {} {} l S",
        fmt_pt(tail_x),
        fmt_pt(tail_y1),
        fmt_pt(m.ref_end[0]),
        fmt_pt(m.ref_end[1]),
        fmt_pt(tail_x),
        fmt_pt(tail_y2)
    );
    let tail_font_h = m.text_h * 0.9;
    let tail_text_w = m.tail_text.chars().count() as f64 * tail_font_h * 0.52;
    let tail_text_x = if symbol.extend_right {
        tail_x + 0.8 * unit_scale
    } else {
        tail_x - 0.8 * unit_scale - tail_text_w
    };
    let _ = writeln!(
        out,
        "BT /F1 {} Tf {} {} Td ({}) Tj ET",
        fmt_pt(tail_font_h),
        fmt_pt(tail_text_x),
        fmt_pt(m.ref_end[1] - tail_font_h * 0.35),
        encode_pdf_winansi(&m.tail_text)
    );

    let _ = writeln!(out, "Q");
}

fn emit_weld_glyph_pdf(out: &mut String, kind: WeldKind, cx: f64, ref_y: f64, h: f64, side: f64) {
    let half = h * 0.5;
    let tip_y = ref_y + side * h;
    match kind {
        WeldKind::Fillet => {
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} l h S",
                fmt_pt(cx - half),
                fmt_pt(ref_y),
                fmt_pt(cx - half),
                fmt_pt(tip_y),
                fmt_pt(cx + half),
                fmt_pt(ref_y)
            );
        }
        WeldKind::Groove => {
            let _ = writeln!(
                out,
                "{} {} m {} {} l {} {} l S",
                fmt_pt(cx - half),
                fmt_pt(tip_y),
                fmt_pt(cx),
                fmt_pt(ref_y),
                fmt_pt(cx + half),
                fmt_pt(tip_y)
            );
        }
        WeldKind::Butt => {
            let gap = h * 0.22;
            let _ = writeln!(
                out,
                "{} {} m {} {} l S\n{} {} m {} {} l S",
                fmt_pt(cx - gap),
                fmt_pt(ref_y),
                fmt_pt(cx - gap),
                fmt_pt(tip_y),
                fmt_pt(cx + gap),
                fmt_pt(ref_y),
                fmt_pt(cx + gap),
                fmt_pt(tip_y)
            );
        }
        WeldKind::Plug => {
            let rect_w = h * 1.1;
            let rect_h = h * 0.65;
            let y_bot = ref_y.min(ref_y + side * rect_h);
            let _ = writeln!(
                out,
                "{} {} {} {} re S",
                fmt_pt(cx - rect_w * 0.5),
                fmt_pt(y_bot),
                fmt_pt(rect_w),
                fmt_pt(rect_h)
            );
        }
        WeldKind::Seam => {
            let r = h * 0.45;
            let cy = ref_y + side * r;
            let line_dx = r * 1.35;
            emit_pdf_circle(out, cx, cy, r);
            for offset in [-r * 0.35, r * 0.35] {
                let _ = writeln!(
                    out,
                    "{} {} m {} {} l S",
                    fmt_pt(cx - line_dx),
                    fmt_pt(cy + offset),
                    fmt_pt(cx + line_dx),
                    fmt_pt(cy + offset)
                );
            }
        }
    }
}

/// 4-segment cubic Bezier circle approximation (`k = 0.5522847498`).
fn emit_pdf_circle(out: &mut String, cx: f64, cy: f64, r: f64) {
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
        fmt_pt(cy)
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_kernel::hlr::{
        DrawingAnnotations, DrawingProjection, EngineeringDrawing, OrthographicSheet,
        ProjectedCurve2D, ProjectedEdgeKind, ProjectedSegment, ProjectionView, ResolvedSheet,
        ResolvedView, TitleBlock,
    };
    use cadio_model::Unit;

    use crate::pdf::{
        DrawingGdtOverlay, pdf_drawing_annotated_bytes, pdf_resolved_sheet_bytes_with_welds,
    };
    use crate::svg::{svg_engineering_drawing_annotated, svg_resolved_sheet_with_welds};

    fn sample_callout(standard: WeldStandard, kind: WeldKind) -> WeldCallout {
        WeldCallout {
            standard,
            kind,
            size_mm: 4.5,
            pitch_mm: Some(50.0),
            length_mm: Some(25.0),
            all_around: true,
            field_weld: true,
            target_bodies: vec!["rail_a".to_owned(), "rail_b".to_owned()],
            anchor_edge: Some("corner_fl".to_owned()),
        }
    }

    fn sample_placed(standard: WeldStandard, kind: WeldKind) -> PlacedWeldSymbol {
        PlacedWeldSymbol {
            callout: sample_callout(standard, kind),
            anchor: [10.0, 20.0],
            ref_origin: [28.0, 38.0],
            extend_right: true,
        }
    }

    fn minimal_drawing() -> EngineeringDrawing {
        let seg = ProjectedSegment {
            curve: ProjectedCurve2D::Line {
                start: [0.0, 0.0],
                end: [40.0, 0.0],
            },
            kind: ProjectedEdgeKind::Visible,
            source_body: "rail_a".to_owned(),
            source_edge: None,
        };
        let proj = DrawingProjection {
            view: ProjectionView::Front,
            bounds_min: [0.0, 0.0],
            bounds_max: [40.0, 20.0],
            segments: vec![seg],
        };
        EngineeringDrawing {
            title_block: TitleBlock::default(),
            sheet: OrthographicSheet {
                front: proj.clone(),
                top: proj.clone(),
                right: proj.clone(),
                iso: proj,
            },
            front_annotations: DrawingAnnotations::default(),
            top_annotations: DrawingAnnotations::default(),
            right_annotations: DrawingAnnotations::default(),
            section: None,
            section_annotations: None,
        }
    }

    fn minimal_resolved_sheet() -> ResolvedSheet {
        ResolvedSheet {
            size_mm: [297.0, 210.0],
            title_block: TitleBlock::default(),
            views: vec![ResolvedView {
                name: "front".to_owned(),
                label: "FRONT".to_owned(),
                bounds_mm: ([20.0, 40.0], [120.0, 120.0]),
                curves: Vec::new(),
                callouts: Vec::new(),
                annotations: Vec::new(),
            }],
        }
    }

    #[test]
    fn aws_a24_and_iso_2553_render_valid_svg_elements_for_all_weld_kinds() {
        for standard in [WeldStandard::AwsA24, WeldStandard::Iso2553] {
            for kind in [
                WeldKind::Fillet,
                WeldKind::Groove,
                WeldKind::Butt,
                WeldKind::Plug,
                WeldKind::Seam,
            ] {
                let ws = sample_placed(standard, kind);
                ws.validate().expect("valid placed weld symbol");
                let mut elems = Vec::new();
                render_weld_symbol_svg(&ws, [10.0, 80.0], [28.0, 62.0], 1.0, &mut elems);
                let joined = elems.join("\n");

                // Leader + reference line
                assert!(
                    joined.contains("<line "),
                    "missing leader/reference line for {kind:?}"
                );
                // Arrowhead + field-weld flag polygons
                assert!(
                    joined.matches("<polygon ").count() >= 2,
                    "expected arrowhead + field-weld flag polygons for {kind:?}"
                );
                // All-around circle at bend vertex
                assert!(
                    joined.contains("<circle "),
                    "missing all_around circle for {kind:?}"
                );
                // Tail fork polyline
                assert!(
                    joined.contains("<polyline "),
                    "missing tail fork for {kind:?}"
                );
                // Dimension text: size and length-pitch
                assert!(
                    joined.contains(">4.5</text>"),
                    "missing size_mm text for {kind:?}"
                );
                assert!(
                    joined.contains(">25-50</text>"),
                    "missing length-pitch text for {kind:?}"
                );

                match standard {
                    WeldStandard::AwsA24 => {
                        assert!(joined.contains("AWS A2.4 (corner_fl)"));
                        assert!(
                            !joined.contains("stroke-dasharray"),
                            "AWS A2.4 should not emit ISO dashed identification line"
                        );
                    }
                    WeldStandard::Iso2553 => {
                        assert!(joined.contains("ISO 2553 (corner_fl)"));
                        assert!(
                            joined.contains("stroke-dasharray"),
                            "ISO 2553 must emit dashed identification line"
                        );
                    }
                }

                // Kind-specific glyph sanity check
                match kind {
                    WeldKind::Plug => {
                        assert!(joined.contains("<rect "), "plug weld must emit rect")
                    }
                    WeldKind::Seam => {
                        assert!(
                            joined.matches("<circle ").count() >= 2,
                            "seam weld with all_around must emit at least 2 circles"
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn aws_a24_and_iso_2553_emit_valid_pdf_vector_commands_and_sheets() {
        let drawing = minimal_drawing();
        let mut overlay = DrawingGdtOverlay::default();
        overlay
            .front
            .weld_symbols
            .push(sample_placed(WeldStandard::AwsA24, WeldKind::Fillet));
        overlay
            .front
            .weld_symbols
            .push(sample_placed(WeldStandard::Iso2553, WeldKind::Seam));

        // 1. EngineeringDrawing SVG + PDF
        let svg = svg_engineering_drawing_annotated(&drawing, &overlay, Unit::Millimetre);
        assert!(svg.contains("<g id=\"weld-symbols\""));
        assert!(svg.contains("AWS A2.4 (corner_fl)"));
        assert!(svg.contains("ISO 2553 (corner_fl)"));
        assert!(svg.contains(">4.5</text>"));
        assert!(svg.contains(">25-50</text>"));

        let pdf_bytes =
            pdf_drawing_annotated_bytes(&drawing, &overlay, Unit::Millimetre).expect("pdf bytes");
        assert!(pdf_bytes.starts_with(b"%PDF-1.4"));
        let pdf_text = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_text.contains("%%EOF"));
        assert!(pdf_text.contains("(AWS A2.4 \\(corner_fl\\)) Tj"));
        assert!(pdf_text.contains("(ISO 2553 \\(corner_fl\\)) Tj"));
        assert!(pdf_text.contains("(4.5) Tj"));
        assert!(pdf_text.contains("(25-50) Tj"));
        // ISO dashed line pattern and cubic Bezier circle operator
        assert!(pdf_text.contains("] 0 d "));
        assert!(pdf_text.contains(" c "));

        // 2. ResolvedSheet SVG + PDF
        let sheet = minimal_resolved_sheet();
        let welds = vec![
            sample_placed(WeldStandard::AwsA24, WeldKind::Butt),
            sample_placed(WeldStandard::Iso2553, WeldKind::Plug),
        ];
        let sheet_svg = svg_resolved_sheet_with_welds(&sheet, &welds).expect("resolved svg");
        assert!(sheet_svg.contains("<g id=\"weld-symbols\""));
        assert!(sheet_svg.contains("AWS A2.4"));
        assert!(sheet_svg.contains("ISO 2553"));

        let sheet_pdf = pdf_resolved_sheet_bytes_with_welds(&sheet, &welds).expect("resolved pdf");
        assert!(sheet_pdf.starts_with(b"%PDF-1.4"));
        let sheet_pdf_text = String::from_utf8_lossy(&sheet_pdf);
        assert!(sheet_pdf_text.contains("(AWS A2.4 \\(corner_fl\\)) Tj"));
        assert!(sheet_pdf_text.contains("(ISO 2553 \\(corner_fl\\)) Tj"));
    }

    #[test]
    fn placed_weld_symbol_rejects_non_finite_coordinates() {
        let mut ws = sample_placed(WeldStandard::AwsA24, WeldKind::Fillet);
        ws.anchor = [f64::NAN, 0.0];
        assert!(ws.validate().is_err());

        ws.anchor = [0.0, 0.0];
        ws.ref_origin = [f64::INFINITY, 10.0];
        assert!(ws.validate().is_err());
    }

    #[test]
    fn four_view_svg_sheet_reserves_bounds_for_stacked_weld_symbols_without_overlap() {
        let drawing = minimal_drawing();
        let stacked = vec![
            PlacedWeldSymbol {
                callout: sample_callout(WeldStandard::AwsA24, WeldKind::Fillet),
                anchor: [10.0, 10.0],
                ref_origin: [45.0, 40.0],
                extend_right: true,
            },
            PlacedWeldSymbol {
                callout: sample_callout(WeldStandard::Iso2553, WeldKind::Groove),
                anchor: [20.0, 10.0],
                ref_origin: [45.0, 62.0],
                extend_right: true,
            },
        ];

        let baseline_svg = crate::svg::svg_sheet(&drawing.sheet, "Baseline", Unit::Millimetre);
        let welded_svg =
            crate::svg::svg_sheet_with_welds(&drawing.sheet, "Welded", &stacked, Unit::Millimetre);

        let parse_viewbox = |svg: &str| -> (f64, f64) {
            let marker = "viewBox=\"0 0 ";
            let start = svg.find(marker).expect("viewBox") + marker.len();
            let rest = &svg[start..];
            let end = rest.find('"').expect("closing quote");
            let mut parts = rest[..end].split_whitespace();
            let w: f64 = parts.next().unwrap().parse().unwrap();
            let h: f64 = parts.next().unwrap().parse().unwrap();
            (w, h)
        };

        let (base_w, base_h) = parse_viewbox(&baseline_svg);
        let (weld_w, weld_h) = parse_viewbox(&welded_svg);
        assert!(
            weld_w > base_w && weld_h > base_h,
            "four-view sheet must expand for stacked weld symbols: base=({base_w},{base_h}), weld=({weld_w},{weld_h})"
        );
        assert!(welded_svg.contains("<g id=\"weld-symbols\""));

        // Verify TOP label sits above (smaller SVG Y than) all weld-symbol lines
        let top_label_y: f64 = welded_svg
            .lines()
            .find(|l| l.contains(">TOP</text>"))
            .and_then(|l| {
                let s = l.split("y=\"").nth(1)?;
                s.split('"').next()?.parse().ok()
            })
            .expect("TOP label y");
        let weld_section = welded_svg
            .split("<g id=\"weld-symbols\"")
            .nth(1)
            .and_then(|s| s.split("</g>").next())
            .expect("weld-symbols group");
        for line in weld_section.lines() {
            for attr in ["y1=\"", "y2=\""] {
                if let Some(rest) = line.split(attr).nth(1)
                    && let Ok(y) = rest.split('"').next().unwrap_or("").parse::<f64>()
                {
                    assert!(
                        y > top_label_y && y < weld_h,
                        "weld symbol y={y} must stay below TOP view (y={top_label_y}) and inside canvas (h={weld_h})"
                    );
                }
            }
        }
    }

    #[test]
    fn fitted_pdf_weld_symbol_scales_with_fit_and_stays_within_page_bounds() {
        // Large 1200x800 mm part forces fit < 1.0 even on A3 landscape (1190.55 x 841.89 pt).
        let big_seg = ProjectedSegment {
            curve: ProjectedCurve2D::Line {
                start: [0.0, 0.0],
                end: [1200.0, 800.0],
            },
            kind: ProjectedEdgeKind::Visible,
            source_body: "big_frame".to_owned(),
            source_edge: None,
        };
        let big_proj = DrawingProjection {
            view: ProjectionView::Front,
            bounds_min: [0.0, 0.0],
            bounds_max: [1200.0, 800.0],
            segments: vec![big_seg],
        };
        let big_drawing = EngineeringDrawing {
            title_block: TitleBlock::default(),
            sheet: OrthographicSheet {
                front: big_proj.clone(),
                top: big_proj.clone(),
                right: big_proj.clone(),
                iso: big_proj,
            },
            front_annotations: DrawingAnnotations::default(),
            top_annotations: DrawingAnnotations::default(),
            right_annotations: DrawingAnnotations::default(),
            section: None,
            section_annotations: None,
        };
        let mut overlay = DrawingGdtOverlay::default();
        overlay.front.weld_symbols.push(PlacedWeldSymbol {
            callout: sample_callout(WeldStandard::Iso2553, WeldKind::Fillet),
            anchor: [1100.0, 750.0],
            ref_origin: [1180.0, 790.0],
            extend_right: true,
        });

        let pdf_bytes = pdf_drawing_annotated_bytes(&big_drawing, &overlay, Unit::Millimetre)
            .expect("fitted pdf bytes");
        let pdf_text = String::from_utf8_lossy(&pdf_bytes);

        // Extract MediaBox [0 0 W H]
        let mb_start = pdf_text.find("/MediaBox [0 0 ").expect("MediaBox") + 15;
        let mb_end = pdf_text[mb_start..].find(']').expect("MediaBox end") + mb_start;
        let mut mb_parts = pdf_text[mb_start..mb_end].split_whitespace();
        let page_w: f64 = mb_parts.next().unwrap().parse().unwrap();
        let page_h: f64 = mb_parts.next().unwrap().parse().unwrap();

        // Check the rendered weld symbol text (`Tf`) stays at a readable paper-space drafting
        // font size (~5.0-7.5 pt) rather than shrinking into unreadable sub-2pt text on large
        // assemblies, while fitted extents still keep every segment strictly within page bounds.
        let weld_font_pt: f64 = pdf_text
            .lines()
            .find(|l| l.contains("(ISO 2553 \\(corner_fl\\)) Tj"))
            .and_then(|l| l.split("BT /F1 ").nth(1)?.split(" Tf").next()?.parse().ok())
            .expect("weld tail font size");
        assert!(
            (4.5..=7.6).contains(&weld_font_pt),
            "fitted weld symbol font size must stay readable in paper space (4.5..=7.6 pt), got {weld_font_pt}"
        );

        // Check all `m` / `l` coordinates in the stream stay within [0, page_w] x [0, page_h].
        let stream_start = pdf_text.find("stream\n").expect("stream") + 7;
        let stream_end = pdf_text.find("\nendstream").expect("endstream");
        for line in pdf_text[stream_start..stream_end].lines() {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            if tokens.len() >= 3 && matches!(tokens[tokens.len() - 1], "S" | "f") {
                for pair in tokens.windows(3) {
                    if matches!(pair[2], "m" | "l")
                        && let (Ok(x), Ok(y)) = (pair[0].parse::<f64>(), pair[1].parse::<f64>())
                    {
                        assert!(
                            (0.0..=page_w).contains(&x) && (0.0..=page_h).contains(&y),
                            "fitted PDF coordinate ({x}, {y}) exceeded page bounds ({page_w}, {page_h}) in line: {line}"
                        );
                    }
                }
            }
        }
    }
}
