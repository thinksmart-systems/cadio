//! SVG 1.1 rendering helpers for associative BOM callout balloons.

use crate::threemf::escape_xml;

use super::render::fmt_num;

/// Render one associative BOM callout balloon (leader line, filled anchor dot, white-filled
/// circle, and centered bold item number) into SVG elements in physical millimetres.
pub(super) fn render_bom_balloon_svg(
    anchor_mm: [f64; 2],
    center_mm: [f64; 2],
    radius_mm: f64,
    item_number: u32,
    flip: &impl Fn([f64; 2]) -> [f64; 2],
    radius: &impl Fn(f64) -> f64,
    out: &mut Vec<String>,
) {
    let a = flip(anchor_mm);
    let c = flip(center_mm);
    let r = radius(radius_mm).max(1.0);

    let dx = a[0] - c[0];
    let dy = a[1] - c[1];
    let dist = dx.hypot(dy);
    if dist > r + 1e-6 {
        let rim = [c[0] + dx / dist * r, c[1] + dy / dist * r];
        out.push(format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
            fmt_num(a[0]),
            fmt_num(a[1]),
            fmt_num(rim[0]),
            fmt_num(rim[1])
        ));
    }

    let dot_r = (r * 0.18).clamp(0.45, 0.9);
    out.push(format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"#1E3A8A\" stroke=\"none\"/>",
        fmt_num(a[0]),
        fmt_num(a[1]),
        fmt_num(dot_r)
    ));
    out.push(format!(
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"#FFFFFF\" stroke=\"#1E3A8A\" stroke-width=\"0.28\"/>",
        fmt_num(c[0]),
        fmt_num(c[1]),
        fmt_num(r)
    ));

    let font_size = (r * 0.95).clamp(2.2, 4.2);
    let label = item_number.to_string();
    out.push(format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
        fmt_num(c[0]),
        fmt_num(c[1] + font_size * 0.35),
        fmt_num(font_size),
        escape_xml(&label)
    ));
}
