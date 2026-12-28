//! Resolved engineering sheet exporter for SVG 1.1.

use std::fmt;
use std::path::Path;

use cadio_kernel::hlr::{ResolvedAnnotation, ResolvedSheet};
use cadio_model::drawing::{AnnotationGeometry, DrawingError, LinetypeSemantic};

use crate::threemf::escape_xml;
use crate::weld_symbol::{PlacedWeldSymbol, render_weld_symbol_svg};

use super::drawing_polish::render_bom_balloon_svg;
use super::render::{
    fmt_num, push_layer, render_curve_svg, render_diameter_dim_svg, render_linear_dim_svg,
    svg_header,
};

/// Why a resolved sheet could not be written as SVG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvgSheetError {
    Io(String),
    Invalid(String),
}

impl fmt::Display for SvgSheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what) | Self::Invalid(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for SvgSheetError {}

impl From<DrawingError> for SvgSheetError {
    fn from(err: DrawingError) -> Self {
        Self::Invalid(err.to_string())
    }
}

/// Write a resolved drawing sheet as SVG 1.1 in exact physical millimetres to `path`.
pub fn write_svg_resolved_sheet(sheet: &ResolvedSheet, path: &Path) -> Result<(), SvgSheetError> {
    write_svg_resolved_sheet_with_welds(sheet, &[], path)
}

/// Write a resolved drawing sheet with placed weld symbols as SVG 1.1 to `path`.
pub fn write_svg_resolved_sheet_with_welds(
    sheet: &ResolvedSheet,
    weld_symbols: &[PlacedWeldSymbol],
    path: &Path,
) -> Result<(), SvgSheetError> {
    let text = svg_resolved_sheet_with_welds(sheet, weld_symbols)?;
    std::fs::write(path, text)
        .map_err(|error| SvgSheetError::Io(format!("{}: {error}", path.display())))
}

/// Render a resolved drawing sheet to an SVG 1.1 string in exact physical millimetres.
///
/// Each [`LinetypeSemantic`] becomes its own `<g>` layer, so a reader can tell a hidden edge
/// from a callout without guessing from the stroke. Sheet coordinates are Y-up; SVG is Y-down,
/// so every point is flipped once, at placement.
pub fn svg_resolved_sheet(sheet: &ResolvedSheet) -> Result<String, SvgSheetError> {
    svg_resolved_sheet_with_welds(sheet, &[])
}

/// Render a resolved drawing sheet with placed AWS A2.4 / ISO 2553 weld symbols to SVG 1.1.
pub fn svg_resolved_sheet_with_welds(
    sheet: &ResolvedSheet,
    weld_symbols: &[PlacedWeldSymbol],
) -> Result<String, SvgSheetError> {
    for ws in weld_symbols {
        ws.validate().map_err(SvgSheetError::Invalid)?;
    }
    if !sheet.size_mm.iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err(SvgSheetError::Invalid(
            "resolved sheet size must be finite and positive".to_owned(),
        ));
    }
    for view in &sheet.views {
        let (lo, hi) = view.bounds_mm;
        if !lo.iter().chain(hi.iter()).all(|v| v.is_finite()) {
            return Err(SvgSheetError::Invalid(format!(
                "view `{}` states non-finite bounds",
                view.name
            )));
        }
    }
    // A resolved sheet is stated in millimetres and drawn in millimetres.
    let scale = 1.0;
    let [width_mm, height_mm] = sheet.size_mm;
    let flip = |p: [f64; 2]| [p[0] * scale, (height_mm - p[1]) * scale];
    let map_pt = |x: f64, y: f64| flip([x, y]);
    let radius = |r: f64| r * scale;
    let text_h = (height_mm * 0.008).clamp(2.2, 3.6);

    let mut visible = Vec::new();
    let mut hidden = Vec::new();
    let mut centerline = Vec::new();
    let mut hatch = Vec::new();
    let mut callout = Vec::new();
    let mut dimensions = Vec::new();
    let mut gdt = Vec::new();
    let mut balloons = Vec::new();

    for view in &sheet.views {
        for curve in &view.curves {
            let elem = render_curve_svg(curve.curve, scale, &map_pt);
            match curve.linetype {
                LinetypeSemantic::VisibleThick => visible.push(elem),
                LinetypeSemantic::HiddenDashed => hidden.push(elem),
                LinetypeSemantic::Centerline => centerline.push(elem),
                LinetypeSemantic::Hatch => hatch.push(elem),
                LinetypeSemantic::Dimension => dimensions.push(elem),
                LinetypeSemantic::Callout => callout.push(elem),
            }
        }
        for item in &view.callouts {
            for curve in &item.boundary {
                callout.push(render_curve_svg(*curve, scale, &map_pt));
            }
            let attach = flip(item.attach);
            let label = flip(item.label_anchor);
            callout.push(format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(attach[0]),
                fmt_num(attach[1]),
                fmt_num(label[0]),
                fmt_num(label[1])
            ));
            if !item.label.trim().is_empty() {
                callout.push(format!(
                    "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#333333\" stroke=\"none\">{}</text>",
                    fmt_num(label[0] + 1.5),
                    fmt_num(label[1] - 1.0),
                    fmt_num(text_h),
                    escape_xml(&item.label)
                ));
            }
        }
        let label_at = flip([view.bounds_mm.0[0], view.bounds_mm.0[1] - text_h * 2.0]);
        callout.push(format!(
            "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#333333\" stroke=\"none\">{}</text>",
            fmt_num(label_at[0]),
            fmt_num(label_at[1]),
            fmt_num(text_h * 1.15),
            escape_xml(&view.label)
        ));
        for annotation in &view.annotations {
            render_resolved_annotation_svg(
                annotation,
                &flip,
                radius,
                scale,
                text_h,
                &mut dimensions,
                &mut centerline,
                &mut gdt,
                &mut balloons,
            );
        }
    }

    let mut out = svg_header(width_mm * scale, height_mm * scale);
    let border = flip([0.5, 0.5]);
    let far = flip([width_mm - 0.5, height_mm - 0.5]);
    out.push_str(&format!(
        "  <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"0.5\"/>\n",
        fmt_num(border[0]),
        fmt_num(far[1]),
        fmt_num(far[0] - border[0]),
        fmt_num(border[1] - far[1])
    ));
    push_layer(&mut out, "visible", None, "#000000", "0.5", &visible);
    push_layer(&mut out, "hidden", Some("3,2"), "#555555", "0.25", &hidden);
    push_layer(
        &mut out,
        "centerline",
        Some("6,1.5,1.5,1.5"),
        "#B91C1C",
        "0.18",
        &centerline,
    );
    push_layer(&mut out, "hatch", None, "#777777", "0.18", &hatch);
    push_layer(
        &mut out,
        "callout",
        Some("2,1"),
        "#333333",
        "0.22",
        &callout,
    );
    push_layer(&mut out, "dimensions", None, "#1E3A8A", "0.22", &dimensions);
    push_layer(&mut out, "gdt", None, "#1E3A8A", "0.24", &gdt);
    if !balloons.is_empty() {
        push_layer(&mut out, "bom-balloons", None, "#1E3A8A", "0.24", &balloons);
    }
    if !weld_symbols.is_empty() {
        let mut weld_elems = Vec::new();
        for ws in weld_symbols {
            let anchor = flip(ws.anchor);
            let ref_origin = flip(ws.ref_origin);
            render_weld_symbol_svg(ws, anchor, ref_origin, scale, &mut weld_elems);
        }
        push_layer(
            &mut out,
            "weld-symbols",
            None,
            "#0F172A",
            "0.24",
            &weld_elems,
        );
    }
    render_resolved_title_block_svg(&mut out, sheet, &flip, text_h, width_mm, height_mm);
    out.push_str("</svg>\n");
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn render_resolved_annotation_svg(
    annotation: &ResolvedAnnotation,
    flip: &impl Fn([f64; 2]) -> [f64; 2],
    radius: impl Fn(f64) -> f64,
    scale: f64,
    text_h: f64,
    dimensions: &mut Vec<String>,
    centerline: &mut Vec<String>,
    gdt: &mut Vec<String>,
    balloons: &mut Vec<String>,
) {
    let label = cadio_kernel::hlr::resolved_annotation_label(annotation, true);
    match &annotation.geometry {
        AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            ..
        } => {
            let s = flip(*start_mm);
            let e = flip(*end_mm);
            let o = flip(*offset_mm);
            render_linear_dim_svg(s, e, o, &label, dimensions);
        }
        AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            let c = flip(*center_mm);
            // SVG flips Y, so the leader's vertical direction reverses with it.
            render_diameter_dim_svg(c, radius(*radius_mm), -*leader_angle, &label, dimensions);
        }
        AnnotationGeometry::Radius {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            let c = flip(*center_mm);
            let r = radius(*radius_mm);
            let dir = [leader_angle.cos(), -leader_angle.sin()];
            let rim = [c[0] + r * dir[0], c[1] + r * dir[1]];
            let knee = [
                c[0] + (r + text_h * 2.4) * dir[0],
                c[1] + (r + text_h * 2.4) * dir[1],
            ];
            dimensions.push(format!(
                "<polyline points=\"{},{} {},{}\"/>",
                fmt_num(rim[0]),
                fmt_num(rim[1]),
                fmt_num(knee[0]),
                fmt_num(knee[1])
            ));
            dimensions.push(format!(
                "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
                fmt_num(knee[0] + 0.8),
                fmt_num(knee[1] - 0.8),
                fmt_num(text_h),
                escape_xml(&label)
            ));
        }
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            ..
        } => {
            let v = flip(*vertex_mm);
            let a = flip(*start_mm);
            let b = flip(*end_mm);
            let arm = (a[0] - v[0]).hypot(a[1] - v[1]) * 0.6;
            let arm = if arm > 1e-6 { arm } else { radius(3.0) };
            let normalise = |p: [f64; 2]| {
                let len = (p[0] - v[0]).hypot(p[1] - v[1]).max(1e-9);
                [
                    v[0] + (p[0] - v[0]) / len * arm,
                    v[1] + (p[1] - v[1]) / len * arm,
                ]
            };
            let a = normalise(a);
            let b = normalise(b);
            dimensions.push(format!(
                "<polyline points=\"{},{} {},{}\"/>",
                fmt_num(a[0]),
                fmt_num(a[1]),
                fmt_num(v[0]),
                fmt_num(v[1])
            ));
            dimensions.push(format!(
                "<polyline points=\"{},{} {},{}\"/>",
                fmt_num(v[0]),
                fmt_num(v[1]),
                fmt_num(b[0]),
                fmt_num(b[1])
            ));
            dimensions.push(format!(
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
                fmt_num(0.5 * (a[0] + b[0])),
                fmt_num(0.5 * (a[1] + b[1])),
                fmt_num(text_h),
                escape_xml(&label)
            ));
        }
        AnnotationGeometry::Chamfer {
            start_mm, end_mm, ..
        } => {
            let a = flip(*start_mm);
            let b = flip(*end_mm);
            dimensions.push(format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                fmt_num(a[0]),
                fmt_num(a[1]),
                fmt_num(b[0]),
                fmt_num(b[1])
            ));
            dimensions.push(format!(
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
                fmt_num(0.5 * (a[0] + b[0])),
                fmt_num(0.5 * (a[1] + b[1]) - 1.0),
                fmt_num(text_h),
                escape_xml(&label)
            ));
        }
        AnnotationGeometry::CenterMark {
            center_mm,
            radius_mm,
        } => {
            let c = flip(*center_mm);
            let r = radius(*radius_mm);
            for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
                centerline.push(format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                    fmt_num(c[0] - dx * r),
                    fmt_num(c[1] - dy * r),
                    fmt_num(c[0] + dx * r),
                    fmt_num(c[1] + dy * r)
                ));
            }
        }
        AnnotationGeometry::LeaderNote {
            anchor_mm,
            knee_mm,
            text,
        } => {
            let a = flip(*anchor_mm);
            let k = flip(*knee_mm);
            let has_stem = (knee_mm[0] - anchor_mm[0]).hypot(knee_mm[1] - anchor_mm[1]) > 1e-9;
            if has_stem {
                dimensions.push(format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                    fmt_num(a[0]),
                    fmt_num(a[1]),
                    fmt_num(k[0]),
                    fmt_num(k[1])
                ));
            }
            let note_h = annotation
                .text_height_mm
                .filter(|h| h.is_finite() && *h > 0.0)
                .map(&radius)
                .unwrap_or(text_h);
            let (tx, ty) = if has_stem {
                (k[0] + 1.0, k[1] - 1.0)
            } else {
                (k[0], k[1])
            };
            let rot_attr = annotation
                .text_rotation_deg
                .filter(|r| r.is_finite() && r.abs() > 1e-6)
                .map(|r| {
                    format!(
                        " transform=\"rotate({} {} {})\"",
                        fmt_num(-r),
                        fmt_num(tx),
                        fmt_num(ty)
                    )
                })
                .unwrap_or_default();
            let anchor_attr = match annotation.text_anchor.as_deref() {
                Some("middle") => " text-anchor=\"middle\"",
                Some("end") => " text-anchor=\"end\"",
                _ => "",
            };
            dimensions.push(format!(
                "<text x=\"{}\" y=\"{}\"{rot_attr}{anchor_attr} font-family=\"sans-serif\" font-size=\"{}\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
                fmt_num(tx),
                fmt_num(ty),
                fmt_num(note_h),
                escape_xml(text)
            ));
        }
        AnnotationGeometry::BomBalloon {
            anchor_mm,
            center_mm,
            radius_mm,
            item_number,
            ..
        } => {
            render_bom_balloon_svg(
                *anchor_mm,
                *center_mm,
                *radius_mm,
                *item_number,
                flip,
                &radius,
                balloons,
            );
        }
    }
    let _ = scale;

    for datum in &annotation.datums {
        let anchor = flip(datum.anchor_mm);
        let tag = flip(datum.tag_mm);
        let box_s = text_h * 1.6;
        gdt.push(format!(
            "<polygon points=\"{},{} {},{} {},{}\" fill=\"#1E3A8A\" stroke=\"none\"/>",
            fmt_num(anchor[0]),
            fmt_num(anchor[1]),
            fmt_num(anchor[0] + box_s * 0.4),
            fmt_num(anchor[1] - box_s * 0.35),
            fmt_num(anchor[0] - box_s * 0.4),
            fmt_num(anchor[1] - box_s * 0.35)
        ));
        gdt.push(format!(
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
            fmt_num(anchor[0]),
            fmt_num(anchor[1]),
            fmt_num(tag[0]),
            fmt_num(tag[1])
        ));
        gdt.push(format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\"/>",
            fmt_num(tag[0] - box_s * 0.5),
            fmt_num(tag[1] - box_s * 0.5),
            fmt_num(box_s),
            fmt_num(box_s)
        ));
        gdt.push(format!(
            "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#1E3A8A\" stroke=\"none\">{}</text>",
            fmt_num(tag[0]),
            fmt_num(tag[1] + text_h * 0.4),
            fmt_num(text_h),
            escape_xml(&datum.label.to_string())
        ));
    }
}

fn render_resolved_title_block_svg(
    out: &mut String,
    sheet: &ResolvedSheet,
    flip: &impl Fn([f64; 2]) -> [f64; 2],
    text_h: f64,
    width_mm: f64,
    height_mm: f64,
) {
    let w = (width_mm * 0.42).clamp(60.0, 180.0);
    let h = (height_mm * 0.14).clamp(20.0, 46.0);
    let x = width_mm - w - 4.0;
    let y = 4.0;
    let origin = flip([x, y + h]);
    let bottom = flip([x + w, y]);
    out.push_str("  <g id=\"title-block\">\n");
    out.push_str(&format!(
        "    <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#FFFFFF\" stroke=\"#000000\" stroke-width=\"0.4\"/>\n",
        fmt_num(origin[0]),
        fmt_num(origin[1]),
        fmt_num(bottom[0] - origin[0]),
        fmt_num(bottom[1] - origin[1])
    ));
    let rule = flip([x, y + h * 0.5]);
    out.push_str(&format!(
        "    <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#000000\" stroke-width=\"0.28\"/>\n",
        fmt_num(rule[0]),
        fmt_num(rule[1]),
        fmt_num(bottom[0]),
        fmt_num(rule[1])
    ));
    let title_at = flip([x + 3.0, y + h * 0.72]);
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" font-weight=\"bold\" fill=\"#000000\">{}</text>\n",
        fmt_num(title_at[0]),
        fmt_num(title_at[1]),
        fmt_num(text_h * 1.4),
        escape_xml(&sheet.title_block.title)
    ));
    let part_at = flip([x + 3.0, y + h * 0.24]);
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#111111\">{}</text>\n",
        fmt_num(part_at[0]),
        fmt_num(part_at[1]),
        fmt_num(text_h),
        escape_xml(&sheet.title_block.part_number)
    ));
    let meta_at = flip([x + w * 0.55, y + h * 0.24]);
    let meta = format!(
        "REV {} | {} | {}",
        sheet.title_block.revision, sheet.title_block.unit_label, sheet.title_block.scale_label
    );
    out.push_str(&format!(
        "    <text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" fill=\"#111111\">{}</text>\n",
        fmt_num(meta_at[0]),
        fmt_num(meta_at[1]),
        fmt_num(text_h * 0.9),
        escape_xml(&meta)
    ));
    out.push_str("  </g>\n");
}
