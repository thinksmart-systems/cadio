//! Content-stream vector geometry, dimension, GD&T, and title-block renderers for PDF 1.4.

use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::Write as _;

use cadio_kernel::hlr::{
    DrawingAnnotations, DrawingDimension, DrawingProjection, EngineeringDrawing, ProjectedCurve2D,
    ProjectedEdgeKind, TitleBlock,
};
use cadio_model::Unit;

use super::{
    DatumSymbol, DrawingGdtOverlay, FeatureControlFrame, GdtCharacteristic, NaturalLayout,
    PAGE_MARGIN_PT, PT_PER_MM, TITLE_BLOCK_H_PT, TITLE_BLOCK_W_PT, ViewExtent, ViewGdtAnnotations,
    encode_pdf_winansi, fmt_pt,
};
use crate::weld_symbol::emit_weld_symbol_pdf;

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

pub(super) fn render_content_stream(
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

    if let (Some(sec_proj), Some(sec_nat)) = (&drawing.section, natural.section) {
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
        // Re-clamp if title block pushes total width past inner area.
        let scale_adj = if total_cols_w > inner_w - 2.0 * pad {
            let max_views_w = (inner_w - 2.0 * pad - 2.0 * gap - TITLE_BLOCK_W_PT).max(60.0);
            (max_views_w / (left_w + mid_w).max(1.0)).min(1.0)
        } else {
            1.0
        };
        let mut eff_fit = fit * scale_adj;
        // Keep weld symbols at readable paper-space drafting scale (~5.3-7.4 pt text) while
        // re-measuring fitted view extents so symbols stay strictly inside the page bounds.
        let weld_scale = PT_PER_MM * eff_fit.clamp(0.72, 1.0);
        let mut fitted = NaturalLayout::measure_with_weld_scale(
            drawing,
            overlay,
            unit_to_pt * eff_fit,
            weld_scale,
        );
        for _ in 0..2 {
            let lw = fitted.top.width().max(fitted.front.width());
            let mw = fitted.iso.width().max(fitted.right.width());
            let sw = fitted
                .section
                .map_or(0.0, ViewExtent::width)
                .max(TITLE_BLOCK_W_PT);
            let th = fitted
                .top
                .height()
                .max(fitted.iso.height())
                .max(fitted.section.map_or(0.0, ViewExtent::height));
            let bh = fitted
                .front
                .height()
                .max(fitted.right.height())
                .max(TITLE_BLOCK_H_PT + 10.0);
            let total_w = lw + mw + sw;
            let total_h = th + bh;
            let max_w = (inner_w - 2.0 * pad - 2.0 * gap).max(60.0);
            let max_h = (inner_h - 2.0 * pad - gap - 22.0).max(60.0);
            if total_w <= max_w + 1e-3 && total_h <= max_h + 1e-3 {
                break;
            }
            let shrink = (max_w / total_w.max(1.0))
                .min(max_h / total_h.max(1.0))
                .min(1.0)
                * 0.98;
            eff_fit *= shrink;
            fitted = NaturalLayout::measure_with_weld_scale(
                drawing,
                overlay,
                unit_to_pt * eff_fit,
                weld_scale,
            );
        }
        let top_e = fitted.top;
        let front_e = fitted.front;
        let right_e = fitted.right;
        let iso_e = fitted.iso;
        let sec_e = fitted.section.unwrap_or(sec_nat.scaled(eff_fit));

        let left_w = top_e.width().max(front_e.width());
        let mid_w = iso_e.width().max(right_e.width());
        let right_col_w = sec_e.width().max(TITLE_BLOCK_W_PT);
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
                weld_scale,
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
        let mut fit = fit_w.min(fit_h).min(1.0);

        // Keep weld symbols at readable paper-space drafting scale (~5.3-7.4 pt text) while
        // re-measuring fitted view extents so symbols stay strictly inside the page bounds.
        let weld_scale = PT_PER_MM * fit.clamp(0.72, 1.0);
        let mut fitted =
            NaturalLayout::measure_with_weld_scale(drawing, overlay, unit_to_pt * fit, weld_scale);
        for _ in 0..2 {
            let lw = fitted.top.width().max(fitted.front.width());
            let rw = fitted.iso.width().max(fitted.right.width());
            let th = fitted.top.height().max(fitted.iso.height());
            let bh = fitted.front.height().max(fitted.right.height());
            if lw + rw <= avail_w + 1e-3 && th + bh <= avail_h + 1e-3 {
                break;
            }
            let shrink = (avail_w / (lw + rw).max(1.0))
                .min(avail_h / (th + bh).max(1.0))
                .min(1.0)
                * 0.98;
            fit *= shrink;
            fitted = NaturalLayout::measure_with_weld_scale(
                drawing,
                overlay,
                unit_to_pt * fit,
                weld_scale,
            );
        }

        let top_e = fitted.top;
        let front_e = fitted.front;
        let right_e = fitted.right;
        let iso_e = fitted.iso;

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
                weld_scale,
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
    weld_unit_scale: f64,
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
    for ws in &gdt_ref.weld_symbols {
        let anchor = map_pt(ws.anchor[0], ws.anchor[1]);
        let ref_origin = map_pt(ws.ref_origin[0], ws.ref_origin[1]);
        emit_weld_symbol_pdf(&mut ops.dimensions, ws, anchor, ref_origin, weld_unit_scale);
    }

    let _ = writeln!(
        ops.labels,
        "BT /F2 8 Tf {} {} Td ({}) Tj ET",
        fmt_pt(cx),
        fmt_pt(cy - 11.0),
        encode_pdf_winansi(label)
    );
}

pub(super) fn emit_curve_pdf(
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

pub(super) fn linear_dim_points(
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

pub(super) fn emit_pdf_arrowhead(
    out: &mut String,
    tip: [f64; 2],
    dir_into_line: [f64; 2],
    len: f64,
    w: f64,
) {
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

pub(super) fn emit_linear_dim_pdf(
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

pub(super) fn emit_diameter_dim_pdf(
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

pub(super) fn emit_gdt_symbol_pdf(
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
