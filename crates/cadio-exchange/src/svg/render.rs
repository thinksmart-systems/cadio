//! SVG 1.1 element, dimension, GD&T, and title-block renderers.

use std::f64::consts::TAU;

use cadio_kernel::hlr::{
    DrawingAnnotations, DrawingDimension, DrawingProjection, ProjectedCurve2D, ProjectedEdgeKind,
    TitleBlock,
};
use cadio_model::{Segment, Turn, Unit};

use crate::dxf::is_full_circle;
use crate::threemf::escape_xml;
use crate::weld_symbol::{render_weld_symbol_svg, weld_symbol_bounds};

use super::{DatumSymbol, FeatureControlFrame, ViewGdtAnnotations};

#[derive(Default)]
pub(super) struct SvgLayerBuckets {
    pub(super) visible: Vec<String>,
    pub(super) hidden: Vec<String>,
    pub(super) silhouette: Vec<String>,
    pub(super) centerline: Vec<String>,
    pub(super) hatch: Vec<String>,
}

impl SvgLayerBuckets {
    pub(super) fn push_kind(&mut self, kind: ProjectedEdgeKind, elem: String) {
        match kind {
            ProjectedEdgeKind::Visible => self.visible.push(elem),
            ProjectedEdgeKind::Hidden => self.hidden.push(elem),
            ProjectedEdgeKind::Silhouette => self.silhouette.push(elem),
            ProjectedEdgeKind::Centerline => self.centerline.push(elem),
            ProjectedEdgeKind::Hatch => self.hatch.push(elem),
        }
    }

    pub(super) fn write_layers(&self, out: &mut String) {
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
pub(super) struct BoxMm {
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

impl BoxMm {
    pub(super) fn width(self) -> f64 {
        (self.max_x - self.min_x).max(1.0)
    }

    pub(super) fn height(self) -> f64 {
        (self.max_y - self.min_y).max(1.0)
    }
}

pub(super) fn view_content_bounds_mm(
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
    for ws in &gdt_ref.weld_symbols {
        let (lo, hi) = weld_symbol_bounds(ws, scale, 1.0);
        include(lo[0], lo[1]);
        include(hi[0], hi[1]);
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
pub(super) fn place_svg_view(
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
    weld_elems: &mut Vec<String>,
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
    for ws in &gdt_ref.weld_symbols {
        let anchor = map_pt(ws.anchor[0], ws.anchor[1]);
        let ref_origin = map_pt(ws.ref_origin[0], ws.ref_origin[1]);
        render_weld_symbol_svg(ws, anchor, ref_origin, 1.0, weld_elems);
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

pub(super) fn svg_arrowhead(
    tip: [f64; 2],
    dir_into_line: [f64; 2],
    arrow_len: f64,
    arrow_w: f64,
) -> String {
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

pub(super) fn render_linear_dim_svg(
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

pub(super) fn render_diameter_dim_svg(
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
pub(super) fn render_svg_title_block(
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

pub(super) fn svg_header(width_mm: f64, height_mm: f64) -> String {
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

pub(super) fn push_layer(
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

pub(super) fn render_curve_svg(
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

pub(super) fn render_profile_segment_svg(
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

pub(crate) fn fmt_num(v: f64) -> String {
    let clean = if v.abs() < 1e-12 { 0.0 } else { v };
    format!("{clean:.9}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
