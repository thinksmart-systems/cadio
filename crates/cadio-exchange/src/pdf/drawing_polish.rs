//! Vector PDF 1.4 rendering helpers for associative BOM callout balloons.

use std::fmt::Write as _;

use super::{encode_pdf_winansi, fmt_pt};

/// Emit a 4-segment cubic Bezier circle path (`k = 0.5522847498`) ready for `f` or `S`.
fn emit_bezier_circle_path(out: &mut String, cx: f64, cy: f64, r: f64) {
    let k = r * 0.552_284_749_8;
    let _ = writeln!(
        out,
        "{} {} m\n\
         {} {} {} {} {} {} c\n\
         {} {} {} {} {} {} c\n\
         {} {} {} {} {} {} c\n\
         {} {} {} {} {} {} c\n\
         h",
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

/// Emit one associative BOM callout balloon (leader line, filled anchor dot, white-filled circle,
/// and centered bold Helvetica item number) into a PDF content stream in PostScript points.
pub(super) fn emit_bom_balloon_pdf(
    out: &mut String,
    anchor_pt: [f64; 2],
    center_pt: [f64; 2],
    radius_pt: f64,
    item_number: u32,
) {
    let r = radius_pt.max(2.5);
    let dx = anchor_pt[0] - center_pt[0];
    let dy = anchor_pt[1] - center_pt[1];
    let dist = dx.hypot(dy);

    let _ = writeln!(out, "q\n0.12 0.23 0.54 RG 0.55 w [] 0 d");
    if dist > r + 1e-6 {
        let rim = [center_pt[0] + dx / dist * r, center_pt[1] + dy / dist * r];
        let _ = writeln!(
            out,
            "{} {} m {} {} l S",
            fmt_pt(anchor_pt[0]),
            fmt_pt(anchor_pt[1]),
            fmt_pt(rim[0]),
            fmt_pt(rim[1])
        );
    }

    // Filled anchor dot at the leader attachment point.
    let dot_r = (r * 0.18).clamp(1.2, 2.6);
    let _ = writeln!(out, "0.12 0.23 0.54 rg");
    emit_bezier_circle_path(out, anchor_pt[0], anchor_pt[1], dot_r);
    let _ = writeln!(out, "f");

    // White-filled, dark-blue stroked balloon circle.
    let _ = writeln!(out, "1 1 1 rg");
    emit_bezier_circle_path(out, center_pt[0], center_pt[1], r);
    let _ = writeln!(out, "f");
    let _ = writeln!(out, "0.12 0.23 0.54 RG 0.65 w");
    emit_bezier_circle_path(out, center_pt[0], center_pt[1], r);
    let _ = writeln!(out, "S");

    // Centered bold item number.
    let label = item_number.to_string();
    let font_pt = (r * 0.95).clamp(6.0, 12.0);
    let approx_w = (label.len() as f64) * font_pt * 0.56;
    let tx = center_pt[0] - 0.5 * approx_w;
    let ty = center_pt[1] - font_pt * 0.35;
    let _ = writeln!(
        out,
        "0.12 0.23 0.54 rg BT /F2 {} Tf {} {} Td ({}) Tj ET\nQ",
        fmt_pt(font_pt),
        fmt_pt(tx),
        fmt_pt(ty),
        encode_pdf_winansi(&label)
    );
}
