//! Pure-Rust SVG 1.1 2D engineering drawing importer.
//!
//! Imports physical-mm SVG 1.1 sheets preserving layered `<g id="..." data-layer="...">`
//! groups, stroke dasharray linetypes, exact primitives (`<line>`, `<rect>`, `<circle>`,
//! `<polyline>`, `<polygon>`, linear/arc `<path>`), Bézier/ellipse approximations, `<text>`
//! dimensions and callouts, and `<g data-titleblock>` / `<metadata>` title-block fields,
//! while explicitly reporting unmapped elements (`<foreignObject>`, `<filter>`, `<script>`,
//! `<image>`, etc.) in [`DrawingImportReport::unmapped_entities`].

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use cadio_kernel::sample_ellipse_arc_2d;
use cadio_model::drawing::{
    DrawingSheet, DrawingViewSpec, LinetypeSemantic, Placement, StandardView,
};
use cadio_model::{
    DrawingImportError, DrawingImportReport, ImportedCallout, ImportedCurve2D, ImportedDimension,
    ImportedDrawingContent, ImportedDrawingEntity, ImportedDrawingFormat, ImportedLayer,
    ImportedTextNote, Point2, Unit,
};

use super::svg_style::{
    SvgDashState, SvgMarkerState, SvgPaintState, SvgTextLayoutState, SvgVisState,
    emit_svg_path_subpaths, normalize_svg_default_ws, record_svg_approx, resolve_svg_linetype,
    svg_unmapped_text_attr,
};
use super::svg_transform::{
    Affine2D, MM_PER_PX, PreserveAspectRatio, SvgViewport, ensure_svg_layer, extract_numeric_mm,
    extract_titleblock_attrs, find_tag_end, local_tag_name, parse_coord, parse_css_len_mm,
    parse_hex_color, parse_points, parse_preserve_aspect_ratio, parse_single_tspan_coord,
    parse_svg_path_curves, parse_svg_path_subpaths, parse_svg_transform, parse_tag_header,
    parse_view_box, resolve_svg_font_size, resolve_svg_text_anchor, resolve_svg_text_placement,
    rounded_rect_path_d, svg_unmapped_clip_or_mask, unescape_xml,
};
use super::{classify_linetype, sheet_size_from_extents, validate_chord_tol};

#[derive(Debug)]
enum XmlNode {
    Open {
        name: String,
        attrs: BTreeMap<String, String>,
        self_closing: bool,
        line: usize,
    },
    Close {
        name: String,
        line: usize,
    },
    Text(String),
    Cdata(String),
}

#[derive(Clone, Debug)]
struct GroupContext {
    layer: String,
    dash: SvgDashState,
    vis: SvgVisState,
    in_title_block: bool,
    in_metadata: bool,
    transform: Affine2D,
    font_size_user: Result<Option<f64>, String>,
    text_anchor: Option<String>,
    paint: SvgPaintState,
    text_layout: SvgTextLayoutState,
    markers: SvgMarkerState,
}

impl GroupContext {
    fn root() -> Self {
        Self {
            layer: "0".to_owned(),
            dash: SvgDashState::Unset,
            vis: SvgVisState::default(),
            in_title_block: false,
            in_metadata: false,
            transform: Affine2D::identity(),
            font_size_user: Ok(None),
            text_anchor: None,
            paint: SvgPaintState::default(),
            text_layout: SvgTextLayoutState::default(),
            markers: SvgMarkerState::default(),
        }
    }
}

#[derive(Clone, Debug)]
struct SvgTextRun {
    layer: String,
    line: usize,
    pos_mm: [f64; 2],
    font_user: f64,
    font_mm: f64,
    rot_deg: f64,
    text_anchor: Option<String>,
    field_tag: Option<String>,
    in_title_block: bool,
    visible: bool,
    has_non_ws_text: bool,
    after_positioned_tspan: bool,
    reported_trailing_after_tspan: bool,
    has_significant_preserved_ws: bool,
    ends_with_preserved_ws: bool,
    buf: String,
}

#[derive(Clone, Debug)]
struct ActiveTextState {
    xform: Affine2D,
    text_scale: f64,
    cursor_user: [f64; 2],
    runs: Vec<SvgTextRun>,
    tspan_is_positioned: Vec<bool>,
    /// Scoped visibility stack across `<text>` and nested `<tspan>` elements.
    visibility_stack: Vec<SvgVisState>,
    paint_stack: Vec<SvgPaintState>,
    text_layout_stack: Vec<SvgTextLayoutState>,
}

fn emit_svg_text_run(
    run: SvgTextRun,
    content: &mut ImportedDrawingContent,
    report: &mut DrawingImportReport,
) {
    if run.buf.trim().is_empty() {
        return;
    }
    if run.has_significant_preserved_ws || run.ends_with_preserved_ws {
        if run.visible {
            report.record_unmapped(
                "<text>",
                run.layer,
                format!("line:{}", run.line),
                "SVG text with `xml:space=\"preserve\"` / `white-space: pre*` contains significant leading, trailing, repeated, or control whitespace that shifts glyph placement; skipped without trimming",
            );
        }
        return;
    }
    let trimmed = normalize_svg_default_ws(&run.buf);
    if trimmed.is_empty() {
        return;
    }
    ensure_svg_layer(
        &mut content.layers,
        &run.layer,
        classify_linetype(&run.layer, "", None),
        run.visible,
    );
    if let Some(tag) = run.field_tag {
        content.title_block.insert_tag(&tag, trimmed.clone());
    } else if run.in_title_block {
        if let Some((k, v)) = trimmed.split_once(':') {
            content.title_block.insert_tag(k, v.to_owned());
        } else if content.title_block.title.is_none() {
            content.title_block.title = Some(trimmed.clone());
        }
    }
    let ly_up = run.layer.to_ascii_uppercase();
    if ly_up.contains("DIM") {
        let parsed_val = extract_numeric_mm(&trimmed);
        let kind = if trimmed.contains('\u{00D8}') || trimmed.starts_with('Ø') {
            "diameter"
        } else if trimmed.starts_with('R') {
            "radius"
        } else {
            "linear"
        }
        .to_owned();
        content.dimensions.push(ImportedDimension {
            layer: run.layer.clone(),
            kind,
            text: trimmed.clone(),
            measurement_mm: parsed_val,
            def_points_mm: vec![run.pos_mm],
        });
        // Retain the exact positioned label without fabricating a synthetic diagonal LeaderNote stem.
        content.texts.push(ImportedTextNote {
            layer: run.layer,
            position_mm: run.pos_mm,
            height_mm: run.font_mm,
            rotation_deg: run.rot_deg,
            text: trimmed,
            visible: run.visible,
            text_anchor: run.text_anchor,
        });
        report.record_preserved("dimension_text");
    } else if ly_up.contains("CALLOUT") || ly_up.contains("BALLOON") {
        content.callouts.push(ImportedCallout {
            layer: run.layer.clone(),
            vertices_mm: vec![run.pos_mm],
            text: Some(trimmed.clone()),
            visible: run.visible,
        });
        // Retain the exact positioned label without fabricating a synthetic diagonal LeaderNote stem.
        content.texts.push(ImportedTextNote {
            layer: run.layer,
            position_mm: run.pos_mm,
            height_mm: run.font_mm,
            rotation_deg: run.rot_deg,
            text: trimmed,
            visible: run.visible,
            text_anchor: run.text_anchor,
        });
        report.record_preserved("callout_text");
    } else {
        content.texts.push(ImportedTextNote {
            layer: run.layer,
            position_mm: run.pos_mm,
            height_mm: run.font_mm,
            rotation_deg: run.rot_deg,
            text: trimmed,
            visible: run.visible,
            text_anchor: run.text_anchor,
        });
        report.record_preserved("text");
    }
}

/// Parse an SVG 1.1 engineering drawing string into a neutral Cadio [`DrawingSheet`] and
/// deterministic [`DrawingImportReport`].
pub fn import_svg_drawing_str(
    text: &str,
    target_unit: Unit,
    chord_tolerance_mm: Option<f64>,
) -> Result<(DrawingSheet, DrawingImportReport), DrawingImportError> {
    let chord_tol = validate_chord_tol(chord_tolerance_mm)?;
    if text.trim().is_empty() {
        return Err(DrawingImportError::Malformed {
            line: 1,
            what: "SVG drawing is empty".to_owned(),
        });
    }
    let nodes = tokenize_svg_nodes(text)?;

    let mut seen_svg = false;
    let mut tag_stack: Vec<String> = Vec::new();
    let mut group_stack: Vec<GroupContext> = vec![GroupContext::root()];
    let mut skip_unmapped_depth = 0usize;
    let mut skip_is_defs = false;

    let mut viewport = SvgViewport::default_a4(MM_PER_PX);

    let mut content = ImportedDrawingContent {
        format: ImportedDrawingFormat::Svg11,
        source_version: "1.1".to_owned(),
        ..Default::default()
    };
    let mut report = DrawingImportReport {
        format: ImportedDrawingFormat::Svg11,
        source_version: "1.1".to_owned(),
        source_unit: Some("mm".to_owned()),
        target_unit: target_unit.as_str().to_owned(),
        layer_count: 0,
        preserved_counts: BTreeMap::new(),
        approximated_counts: BTreeMap::new(),
        approximation_tolerance_mm: None,
        unmapped_entities: Vec::new(),
    };

    let mut active_text: Option<ActiveTextState> = None;
    // Pending `<metadata>` child key capture.
    let mut active_meta_field: Option<(String, String)> = None;

    for node in nodes {
        match node {
            XmlNode::Open {
                name,
                attrs,
                self_closing,
                line,
            } => {
                let local = local_tag_name(&name);
                if skip_unmapped_depth > 0 {
                    if skip_is_defs && local == "style" {
                        report.record_unmapped(
                            "<style>",
                            group_stack
                                .last()
                                .map_or_else(|| "0".to_owned(), |g| g.layer.clone()),
                            format!("line:{line}"),
                            "SVG <style> stylesheet rules are unsupported on 2D engineering import; selector/class visibility and styling are not applied",
                        );
                    }
                    if !self_closing {
                        skip_unmapped_depth += 1;
                        tag_stack.push(local.to_owned());
                    }
                    continue;
                }

                let cur_ctx = group_stack
                    .last()
                    .cloned()
                    .unwrap_or_else(GroupContext::root);
                let elem_vis_state = cur_ctx.vis.resolve(&attrs);
                let elem_paint = cur_ctx.paint.resolve(&attrs);
                let elem_painted = elem_paint.is_element_painted(local);
                let elem_effective_visible = elem_vis_state.is_visible() && elem_painted;
                let elem_xform = match attrs.get("transform") {
                    Some(raw) => cur_ctx.transform.then(parse_svg_transform(raw, line)?),
                    None => cur_ctx.transform,
                };

                if matches!(
                    local,
                    "g" | "line"
                        | "rect"
                        | "circle"
                        | "ellipse"
                        | "polyline"
                        | "polygon"
                        | "path"
                        | "text"
                        | "tspan"
                ) && let Some((prop, val)) = svg_unmapped_clip_or_mask(&attrs)
                {
                    let report_layer = if local == "g" {
                        attrs
                            .get("data-layer")
                            .or_else(|| attrs.get("inkscape:label"))
                            .or_else(|| attrs.get("id"))
                            .map(|s| s.trim().to_owned())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| cur_ctx.layer.clone())
                    } else {
                        cur_ctx.layer.clone()
                    };
                    report.record_unmapped(
                        format!("<{local}>"),
                        report_layer,
                        format!("line:{line}"),
                        format!(
                            "SVG `{prop}` ({val}) clipping/masking is unsupported on 2D engineering import; skipped without emitting unclipped geometry"
                        ),
                    );
                    if !self_closing {
                        skip_unmapped_depth = 1;
                        tag_stack.push(local.to_owned());
                    }
                    continue;
                }

                if matches!(local, "line" | "polyline" | "polygon" | "path")
                    && let Some((prop, val)) = cur_ctx.markers.resolve(&attrs).active_ref()
                {
                    if elem_vis_state.is_visible() {
                        report.record_unmapped(
                            format!("<{local}>"),
                            cur_ctx.layer.clone(),
                            format!("line:{line}"),
                            format!(
                                "SVG `{prop}` ({val}) marker symbols are unsupported on 2D engineering import; skipped without dropping arrowheads"
                            ),
                        );
                    }
                    if !self_closing {
                        skip_unmapped_depth = 1;
                        tag_stack.push(local.to_owned());
                    }
                    continue;
                }

                match local {
                    "svg" => {
                        if seen_svg {
                            report.record_unmapped(
                                "<svg>",
                                cur_ctx.layer.clone(),
                                format!("line:{line}"),
                                "nested <svg> viewport container is unmapped on 2D engineering import",
                            );
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        }
                        seen_svg = true;
                        let w = attrs
                            .get("width")
                            .map(|s| parse_css_len_mm(s, line))
                            .transpose()?;
                        let h = attrs
                            .get("height")
                            .map(|s| parse_css_len_mm(s, line))
                            .transpose()?;
                        let vb = attrs
                            .get("viewBox")
                            .map(|s| parse_view_box(s, line))
                            .transpose()?;
                        let par = match attrs.get("preserveAspectRatio") {
                            Some(raw) => parse_preserve_aspect_ratio(raw, line)?,
                            None => PreserveAspectRatio::default(),
                        };
                        viewport = SvgViewport::from_svg_attrs(w, h, vb, par, MM_PER_PX, line)?;
                        if let Some(root) = group_stack.first_mut() {
                            root.vis = elem_vis_state;
                            root.transform = elem_xform;
                            root.font_size_user = resolve_svg_font_size(&attrs, &Ok(None), line);
                            root.text_anchor = resolve_svg_text_anchor(&attrs, None);
                            root.paint = elem_paint;
                            root.dash = root.dash.resolve(&attrs);
                            root.text_layout = root.text_layout.resolve(&attrs);
                            root.markers = root.markers.resolve(&attrs);
                        }
                        if let Some((prop, val)) = svg_unmapped_clip_or_mask(&attrs) {
                            report.record_unmapped(
                                "<svg>",
                                cur_ctx.layer.clone(),
                                format!("line:{line}"),
                                format!(
                                    "SVG `{prop}` ({val}) clipping/masking is unsupported on 2D engineering import; skipped without emitting unclipped geometry"
                                ),
                            );
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        }
                    }
                    "g" => {
                        let layer = attrs
                            .get("data-layer")
                            .or_else(|| attrs.get("inkscape:label"))
                            .or_else(|| attrs.get("id"))
                            .map(|s| s.trim().to_owned())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| cur_ctx.layer.clone());
                        let dash = cur_ctx.dash.resolve(&attrs);
                        let semantic = resolve_svg_linetype(&layer, &dash);
                        let in_tb = cur_ctx.in_title_block
                            || attrs.contains_key("data-titleblock")
                            || layer.eq_ignore_ascii_case("title-block")
                            || layer.eq_ignore_ascii_case("titleblock");

                        extract_titleblock_attrs(&attrs, &mut content.title_block);
                        // When visible and hidden `<g>` groups share the same layer name
                        // (including anonymous `<g>` inheriting `"0"`), keep the layer visible
                        // if any group on it is visible; each emitted entity retains its own
                        // exact `visible` flag so hidden groups never leak and visible groups
                        // are never dropped regardless of XML order.
                        content
                            .layers
                            .entry(layer.clone())
                            .and_modify(|existing| {
                                existing.visible = existing.visible || elem_effective_visible;
                            })
                            .or_insert_with(|| ImportedLayer {
                                name: layer.clone(),
                                color_rgb: attrs.get("stroke").and_then(|s| parse_hex_color(s)),
                                aci_color: None,
                                linetype_name: dash
                                    .pattern_str()
                                    .map_or_else(|| "CONTINUOUS".to_owned(), str::to_owned),
                                semantic,
                                visible: elem_effective_visible,
                                frozen: false,
                            });

                        if !self_closing {
                            let font_size_user =
                                resolve_svg_font_size(&attrs, &cur_ctx.font_size_user, line);
                            let text_anchor =
                                resolve_svg_text_anchor(&attrs, cur_ctx.text_anchor.as_deref());
                            group_stack.push(GroupContext {
                                layer,
                                dash,
                                vis: elem_vis_state,
                                in_title_block: in_tb,
                                in_metadata: cur_ctx.in_metadata,
                                transform: elem_xform,
                                font_size_user,
                                text_anchor,
                                paint: elem_paint,
                                text_layout: cur_ctx.text_layout.resolve(&attrs),
                                markers: cur_ctx.markers.resolve(&attrs),
                            });
                        }
                    }
                    "metadata" => {
                        extract_titleblock_attrs(&attrs, &mut content.title_block);
                        if !self_closing {
                            let mut next = cur_ctx.clone();
                            next.in_metadata = true;
                            group_stack.push(next);
                        }
                    }
                    "title" | "desc" => {
                        let key = attrs
                            .get("name")
                            .cloned()
                            .unwrap_or_else(|| local.to_owned());
                        if let Some(v) = attrs.get("value") {
                            content.title_block.insert_tag(&key, v.clone());
                        } else if !self_closing {
                            active_meta_field = Some((key, String::new()));
                        }
                    }
                    "field" if cur_ctx.in_metadata => {
                        let key = attrs
                            .get("name")
                            .cloned()
                            .unwrap_or_else(|| local.to_owned());
                        if let Some(v) = attrs.get("value") {
                            content.title_block.insert_tag(&key, v.clone());
                        } else if !self_closing {
                            active_meta_field = Some((key, String::new()));
                        }
                    }
                    "line" => {
                        let x1 = parse_coord(attrs.get("x1"), viewport.sx, 0.0, line)?;
                        let y1 = parse_coord(attrs.get("y1"), viewport.sy, 0.0, line)?;
                        let x2 = parse_coord(attrs.get("x2"), viewport.sx, 0.0, line)?;
                        let y2 = parse_coord(attrs.get("y2"), viewport.sy, 0.0, line)?;
                        let start = viewport.map_user_point(elem_xform, [x1, y1]);
                        let end = viewport.map_user_point(elem_xform, [x2, y2]);
                        let sem = entity_semantic(&cur_ctx, &attrs);
                        ensure_svg_layer(
                            &mut content.layers,
                            &cur_ctx.layer,
                            sem,
                            elem_effective_visible,
                        );
                        content.entities.push(ImportedDrawingEntity {
                            layer: cur_ctx.layer.clone(),
                            linetype: sem,
                            curve: ImportedCurve2D::Line { start, end },
                            visible: elem_effective_visible,
                        });
                        if elem_painted {
                            report.record_preserved("line");
                        }
                    }
                    "rect" => {
                        let x = parse_coord(attrs.get("x"), viewport.sx, 0.0, line)?;
                        let y = parse_coord(attrs.get("y"), viewport.sy, 0.0, line)?;
                        let w = parse_coord(attrs.get("width"), viewport.sx, 0.0, line)?;
                        let h = parse_coord(attrs.get("height"), viewport.sy, 0.0, line)?;
                        if w < 0.0 || h < 0.0 {
                            return Err(DrawingImportError::Malformed {
                                line,
                                what: "<rect> width and height must be non-negative".to_owned(),
                            });
                        }
                        let raw_rx = attrs
                            .get("rx")
                            .map(|s| parse_coord(Some(s), viewport.sx, 0.0, line))
                            .transpose()?;
                        let raw_ry = attrs
                            .get("ry")
                            .map(|s| parse_coord(Some(s), viewport.sy, 0.0, line))
                            .transpose()?;
                        if raw_rx.is_some_and(|v| v < 0.0) || raw_ry.is_some_and(|v| v < 0.0) {
                            return Err(DrawingImportError::Malformed {
                                line,
                                what: "<rect> rx and ry must be non-negative".to_owned(),
                            });
                        }
                        if w <= 1e-12 || h <= 1e-12 {
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        }
                        let (rx, ry) = match (raw_rx, raw_ry) {
                            (Some(a), Some(b)) => (a, b),
                            (Some(a), None) => (a, a),
                            (None, Some(b)) => (b, b),
                            (None, None) => (0.0, 0.0),
                        };
                        let rx = rx.min(w * 0.5);
                        let ry = ry.min(h * 0.5);
                        let sem = entity_semantic(&cur_ctx, &attrs);
                        ensure_svg_layer(
                            &mut content.layers,
                            &cur_ctx.layer,
                            sem,
                            elem_effective_visible,
                        );
                        if rx > 1e-9 && ry > 1e-9 {
                            let d = rounded_rect_path_d(x, y, w, h, rx, ry);
                            let (curves, approx_err) =
                                parse_svg_path_curves(&d, elem_xform, viewport, chord_tol, line)?;
                            for curve in curves {
                                content.entities.push(ImportedDrawingEntity {
                                    layer: cur_ctx.layer.clone(),
                                    linetype: sem,
                                    curve,
                                    visible: elem_effective_visible,
                                });
                            }
                            if elem_painted {
                                if let Some(err_mm) = approx_err {
                                    record_svg_approx(
                                        &mut report,
                                        "rect",
                                        "<rect>",
                                        &cur_ctx.layer,
                                        line,
                                        err_mm,
                                        chord_tol,
                                    );
                                } else {
                                    report.record_preserved("rect");
                                }
                            }
                        } else {
                            let p0 = viewport.map_user_point(elem_xform, [x, y]);
                            let p1 = viewport.map_user_point(elem_xform, [x + w, y]);
                            let p2 = viewport.map_user_point(elem_xform, [x + w, y + h]);
                            let p3 = viewport.map_user_point(elem_xform, [x, y + h]);
                            content.entities.push(ImportedDrawingEntity {
                                layer: cur_ctx.layer.clone(),
                                linetype: sem,
                                curve: ImportedCurve2D::Polyline {
                                    points: vec![p0, p1, p2, p3],
                                    closed: true,
                                },
                                visible: elem_effective_visible,
                            });
                            if elem_painted {
                                report.record_preserved("rect");
                            }
                        }
                    }
                    "circle" => {
                        let cx = parse_coord(attrs.get("cx"), viewport.sx, 0.0, line)?;
                        let cy = parse_coord(attrs.get("cy"), viewport.sy, 0.0, line)?;
                        let r = parse_coord(attrs.get("r"), viewport.avg_user_to_mm(), 0.0, line)?;
                        if r < 0.0 {
                            return Err(DrawingImportError::Malformed {
                                line,
                                what: format!("<circle> radius must be non-negative, got {r}"),
                            });
                        }
                        if r <= 1e-12 {
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        }
                        let sem = entity_semantic(&cur_ctx, &attrs);
                        ensure_svg_layer(
                            &mut content.layers,
                            &cur_ctx.layer,
                            sem,
                            elem_effective_visible,
                        );
                        let total = viewport.to_mm_affine().then(elem_xform);
                        if let Some(uni_mm) = total.uniform_scale() {
                            let center = viewport.mm_down_to_sheet(total.apply([cx, cy]));
                            content.entities.push(ImportedDrawingEntity {
                                layer: cur_ctx.layer.clone(),
                                linetype: sem,
                                curve: ImportedCurve2D::Circle {
                                    center,
                                    radius: r * uni_mm,
                                },
                                visible: elem_effective_visible,
                            });
                            if elem_painted {
                                report.record_preserved("circle");
                            }
                        } else {
                            let tol_user = (chord_tol / total.max_linear_scale()).max(1e-9);
                            let flat = sample_ellipse_arc_2d(
                                Point2::new(cx, cy),
                                r,
                                r,
                                0.0,
                                0.0,
                                TAU,
                                tol_user,
                            );
                            let mut pts: Vec<[f64; 2]> = flat
                                .points
                                .into_iter()
                                .map(|p| viewport.mm_down_to_sheet(total.apply([p.x, p.y])))
                                .collect();
                            if pts.len() > 2 {
                                pts.pop();
                            }
                            let achieved_mm = flat.max_achieved_error * total.max_linear_scale();
                            content.entities.push(ImportedDrawingEntity {
                                layer: cur_ctx.layer.clone(),
                                linetype: sem,
                                curve: ImportedCurve2D::Polyline {
                                    points: pts,
                                    closed: true,
                                },
                                visible: elem_effective_visible,
                            });
                            if elem_painted {
                                record_svg_approx(
                                    &mut report,
                                    "circle",
                                    "<circle>",
                                    &cur_ctx.layer,
                                    line,
                                    achieved_mm,
                                    chord_tol,
                                );
                            }
                        }
                    }
                    "ellipse" => {
                        let cx = parse_coord(attrs.get("cx"), viewport.sx, 0.0, line)?;
                        let cy = parse_coord(attrs.get("cy"), viewport.sy, 0.0, line)?;
                        let rx = parse_coord(attrs.get("rx"), viewport.sx, 0.0, line)?;
                        let ry = parse_coord(attrs.get("ry"), viewport.sy, 0.0, line)?;
                        if rx < 0.0 || ry < 0.0 {
                            return Err(DrawingImportError::Malformed {
                                line,
                                what: format!(
                                    "<ellipse> radii must be non-negative, got ({rx}, {ry})"
                                ),
                            });
                        }
                        if rx <= 1e-12 || ry <= 1e-12 {
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        }
                        let total = viewport.to_mm_affine().then(elem_xform);
                        let tol_user = (chord_tol / total.max_linear_scale()).max(1e-9);
                        let flat = sample_ellipse_arc_2d(
                            Point2::new(cx, cy),
                            rx,
                            ry,
                            0.0,
                            0.0,
                            TAU,
                            tol_user,
                        );
                        let achieved_mm = flat.max_achieved_error * total.max_linear_scale();
                        let mut pts: Vec<[f64; 2]> = flat
                            .points
                            .into_iter()
                            .map(|p| viewport.mm_down_to_sheet(total.apply([p.x, p.y])))
                            .collect();
                        if pts.len() > 2 {
                            pts.pop();
                        }
                        let sem = entity_semantic(&cur_ctx, &attrs);
                        ensure_svg_layer(
                            &mut content.layers,
                            &cur_ctx.layer,
                            sem,
                            elem_effective_visible,
                        );
                        content.entities.push(ImportedDrawingEntity {
                            layer: cur_ctx.layer.clone(),
                            linetype: sem,
                            curve: ImportedCurve2D::Polyline {
                                points: pts,
                                closed: true,
                            },
                            visible: elem_effective_visible,
                        });
                        if elem_painted {
                            record_svg_approx(
                                &mut report,
                                "ellipse",
                                "<ellipse>",
                                &cur_ctx.layer,
                                line,
                                achieved_mm,
                                chord_tol,
                            );
                        }
                    }
                    "polyline" | "polygon" => {
                        let raw =
                            attrs
                                .get("points")
                                .ok_or_else(|| DrawingImportError::Malformed {
                                    line,
                                    what: format!("<{local}> missing `points` attribute"),
                                })?;
                        let pts: Vec<[f64; 2]> = parse_points(raw, line)?
                            .into_iter()
                            .map(|p| viewport.map_user_point(elem_xform, p))
                            .collect();
                        if pts.len() >= 2 {
                            let mut curve = ImportedCurve2D::Polyline {
                                points: pts,
                                closed: local == "polygon",
                            };
                            let shape_painted =
                                elem_paint.is_geometry_painted(std::slice::from_ref(&curve));
                            if shape_painted
                                && !elem_paint.has_visible_stroke()
                                && let ImportedCurve2D::Polyline { ref mut closed, .. } = curve
                            {
                                *closed = true;
                            }
                            let shape_visible = elem_vis_state.is_visible() && shape_painted;
                            let sem = entity_semantic(&cur_ctx, &attrs);
                            ensure_svg_layer(
                                &mut content.layers,
                                &cur_ctx.layer,
                                sem,
                                shape_visible,
                            );
                            content.entities.push(ImportedDrawingEntity {
                                layer: cur_ctx.layer.clone(),
                                linetype: sem,
                                curve,
                                visible: shape_visible,
                            });
                            if shape_painted {
                                report.record_preserved(local);
                            }
                        }
                    }
                    "path" => {
                        let d = attrs
                            .get("d")
                            .ok_or_else(|| DrawingImportError::Malformed {
                                line,
                                what: "<path> missing `d` attribute".to_owned(),
                            })?;
                        let subpaths =
                            parse_svg_path_subpaths(d, elem_xform, viewport, chord_tol, line)?;
                        let sem = entity_semantic(&cur_ctx, &attrs);
                        emit_svg_path_subpaths(
                            subpaths,
                            &cur_ctx.layer,
                            sem,
                            elem_vis_state,
                            elem_paint,
                            chord_tol,
                            line,
                            &mut content,
                            &mut report,
                        );
                    }
                    "text" => {
                        let elem_text_layout = cur_ctx.text_layout.resolve(&attrs);
                        let placed = match resolve_svg_text_placement(
                            viewport,
                            elem_xform,
                            &attrs,
                            &cur_ctx.font_size_user,
                            cur_ctx.text_anchor.as_deref(),
                            &elem_text_layout,
                            line,
                        ) {
                            Ok(p) => p,
                            Err(reason) => {
                                report.record_unmapped(
                                    "<text>",
                                    cur_ctx.layer.clone(),
                                    format!("line:{line}"),
                                    reason,
                                );
                                if !self_closing {
                                    skip_unmapped_depth = 1;
                                    tag_stack.push(local.to_owned());
                                }
                                continue;
                            }
                        };
                        let field_tag = attrs.get("data-field").cloned();
                        if !self_closing {
                            active_text = Some(ActiveTextState {
                                xform: elem_xform,
                                text_scale: placed.text_scale,
                                cursor_user: placed.cursor_user,
                                runs: vec![SvgTextRun {
                                    layer: cur_ctx.layer.clone(),
                                    line,
                                    pos_mm: placed.pos_mm,
                                    font_user: placed.font_user,
                                    font_mm: placed.font_mm,
                                    rot_deg: placed.rot_deg,
                                    text_anchor: placed.text_anchor,
                                    field_tag,
                                    in_title_block: cur_ctx.in_title_block,
                                    visible: elem_effective_visible,
                                    has_non_ws_text: false,
                                    after_positioned_tspan: false,
                                    reported_trailing_after_tspan: false,
                                    has_significant_preserved_ws: false,
                                    ends_with_preserved_ws: false,
                                    buf: String::new(),
                                }],
                                tspan_is_positioned: Vec::new(),
                                visibility_stack: vec![elem_vis_state],
                                paint_stack: vec![elem_paint],
                                text_layout_stack: vec![elem_text_layout],
                            });
                        }
                    }
                    "tspan" => {
                        let Some(state) = active_text.as_mut() else {
                            report.record_unmapped(
                                "<tspan>",
                                cur_ctx.layer.clone(),
                                format!("line:{line}"),
                                "<tspan> outside <text> container is unmapped",
                            );
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        };
                        let parent_vis = state
                            .visibility_stack
                            .last()
                            .copied()
                            .unwrap_or(cur_ctx.vis);
                        let span_vis_state = parent_vis.resolve(&attrs);
                        if span_vis_state.display_none {
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        }
                        let span_text_layout = state
                            .text_layout_stack
                            .last()
                            .unwrap_or(&cur_ctx.text_layout)
                            .resolve(&attrs);
                        if let Some(reason) =
                            svg_unmapped_text_attr("tspan", &attrs, &span_text_layout)
                        {
                            if let Some(cur) = state.runs.last_mut() {
                                cur.after_positioned_tspan = true;
                            }
                            report.record_unmapped(
                                "<tspan>",
                                cur_ctx.layer.clone(),
                                format!("line:{line}"),
                                reason,
                            );
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        }
                        let has_pos_attr = attrs.contains_key("x")
                            || attrs.contains_key("y")
                            || attrs.contains_key("dx")
                            || attrs.contains_key("dy");
                        let Some(parent_run) = state.runs.last().cloned() else {
                            continue;
                        };
                        let parent_paint =
                            state.paint_stack.last().copied().unwrap_or(cur_ctx.paint);
                        let span_paint = parent_paint.resolve(&attrs);
                        let span_effective_visible =
                            span_vis_state.is_visible() && span_paint.is_element_painted("tspan");
                        let font_user = match resolve_svg_font_size(
                            &attrs,
                            &Ok(Some(parent_run.font_user)),
                            line,
                        ) {
                            Ok(v) => v.unwrap_or(parent_run.font_user),
                            Err(reason) => {
                                if span_effective_visible {
                                    if let Some(cur) = state.runs.last_mut() {
                                        cur.after_positioned_tspan = true;
                                    }
                                    report.record_unmapped(
                                        "<tspan>",
                                        cur_ctx.layer.clone(),
                                        format!("line:{line}"),
                                        reason,
                                    );
                                }
                                if !self_closing {
                                    skip_unmapped_depth = 1;
                                    tag_stack.push(local.to_owned());
                                }
                                continue;
                            }
                        };
                        if !has_pos_attr {
                            let text_anchor =
                                resolve_svg_text_anchor(&attrs, parent_run.text_anchor.as_deref());
                            let font_changed = (font_user - parent_run.font_user).abs() > 1e-9;
                            let anchor_changed = text_anchor != parent_run.text_anchor;
                            let becomes_visible = span_effective_visible && !parent_run.visible;
                            let style_or_vis_differs = span_effective_visible
                                && (font_changed || anchor_changed || becomes_visible);
                            if style_or_vis_differs
                                && (parent_run.has_non_ws_text || parent_run.after_positioned_tspan)
                            {
                                if let Some(cur) = state.runs.last_mut() {
                                    cur.after_positioned_tspan = true;
                                }
                                report.record_unmapped(
                                    "<tspan>",
                                    cur_ctx.layer.clone(),
                                    format!("line:{line}"),
                                    "unpositioned <tspan> changing font-size, text-anchor, or visibility after inline text depends on font glyph advance metrics; skipped without silently altering style or position",
                                );
                                if !self_closing {
                                    skip_unmapped_depth = 1;
                                    tag_stack.push(local.to_owned());
                                }
                                continue;
                            }
                            if !self_closing {
                                let push_styled_run = (style_or_vis_differs
                                    || ((font_changed || anchor_changed)
                                        && !span_vis_state.non_overridably_hidden()))
                                    && !parent_run.has_non_ws_text
                                    && !parent_run.after_positioned_tspan;
                                if push_styled_run {
                                    state.runs.push(SvgTextRun {
                                        layer: parent_run.layer.clone(),
                                        line,
                                        pos_mm: parent_run.pos_mm,
                                        font_user,
                                        font_mm: font_user * state.text_scale,
                                        rot_deg: parent_run.rot_deg,
                                        text_anchor,
                                        field_tag: attrs
                                            .get("data-field")
                                            .cloned()
                                            .or(parent_run.field_tag),
                                        in_title_block: parent_run.in_title_block,
                                        visible: span_effective_visible,
                                        has_non_ws_text: false,
                                        after_positioned_tspan: false,
                                        reported_trailing_after_tspan: false,
                                        has_significant_preserved_ws: false,
                                        ends_with_preserved_ws: false,
                                        buf: String::new(),
                                    });
                                    state.tspan_is_positioned.push(true);
                                } else {
                                    state.tspan_is_positioned.push(false);
                                }
                                state.visibility_stack.push(span_vis_state);
                                state.paint_stack.push(span_paint);
                                state.text_layout_stack.push(span_text_layout);
                            }
                        } else {
                            let parsed_x =
                                parse_single_tspan_coord(attrs.get("x"), font_user, line);
                            let parsed_y =
                                parse_single_tspan_coord(attrs.get("y"), font_user, line);
                            let parsed_dx =
                                parse_single_tspan_coord(attrs.get("dx"), font_user, line);
                            let parsed_dy =
                                parse_single_tspan_coord(attrs.get("dy"), font_user, line);
                            let unresolvable_reason: Option<String> = if let Err(e) = &parsed_x {
                                Some(format!(
                                    "positioned <tspan> x ({e}) cannot be resolved to a single text anchor; skipped"
                                ))
                            } else if let Err(e) = &parsed_y {
                                Some(format!(
                                    "positioned <tspan> y ({e}) cannot be resolved to a single text anchor; skipped"
                                ))
                            } else if let Err(e) = &parsed_dx {
                                Some(format!(
                                    "positioned <tspan> dx ({e}) cannot be resolved to a single text anchor; skipped"
                                ))
                            } else if let Err(e) = &parsed_dy {
                                Some(format!(
                                    "positioned <tspan> dy ({e}) cannot be resolved to a single text anchor; skipped"
                                ))
                            } else if parsed_x.as_ref().ok().copied().flatten().is_none()
                                && (parent_run.has_non_ws_text || parent_run.after_positioned_tspan)
                            {
                                Some(
                                        "positioned <tspan> without explicit x after inline text depends on font glyph advance metrics; skipped without silently merging"
                                            .to_owned(),
                                    )
                            } else {
                                None
                            };
                            if let Some(reason) = unresolvable_reason {
                                if let Some(cur) = state.runs.last_mut() {
                                    cur.after_positioned_tspan = true;
                                }
                                report.record_unmapped(
                                    "<tspan>",
                                    cur_ctx.layer.clone(),
                                    format!("line:{line}"),
                                    reason,
                                );
                                if !self_closing {
                                    skip_unmapped_depth = 1;
                                    tag_stack.push(local.to_owned());
                                }
                                continue;
                            }
                            let opt_x = parsed_x.ok().flatten();
                            let opt_y = parsed_y.ok().flatten();
                            let opt_dx = parsed_dx.ok().flatten();
                            let opt_dy = parsed_dy.ok().flatten();
                            // Flush any buffered prefix text on the enclosing run before switching
                            // to the positioned `<tspan>` coordinates, and mark the enclosing run
                            // so trailing parent text after `</tspan>` is not merged back at the
                            // stale pre-span origin.
                            if let Some(cur) = state.runs.last_mut() {
                                cur.after_positioned_tspan = true;
                                if !cur.buf.trim().is_empty() {
                                    let mut flushed = cur.clone();
                                    flushed.buf = std::mem::take(&mut cur.buf);
                                    cur.has_non_ws_text = false;
                                    cur.has_significant_preserved_ws = false;
                                    cur.ends_with_preserved_ws = false;
                                    emit_svg_text_run(flushed, &mut content, &mut report);
                                }
                            }
                            let new_x =
                                opt_x.unwrap_or(state.cursor_user[0]) + opt_dx.unwrap_or(0.0);
                            let new_y =
                                opt_y.unwrap_or(state.cursor_user[1]) + opt_dy.unwrap_or(0.0);
                            state.cursor_user = [new_x, new_y];
                            let pos_mm = viewport.map_user_point(state.xform, [new_x, new_y]);
                            if !self_closing {
                                let text_anchor = resolve_svg_text_anchor(
                                    &attrs,
                                    parent_run.text_anchor.as_deref(),
                                );
                                state.runs.push(SvgTextRun {
                                    layer: parent_run.layer.clone(),
                                    line,
                                    pos_mm,
                                    font_user,
                                    font_mm: font_user * state.text_scale,
                                    rot_deg: parent_run.rot_deg,
                                    text_anchor,
                                    field_tag: attrs
                                        .get("data-field")
                                        .cloned()
                                        .or(parent_run.field_tag),
                                    in_title_block: parent_run.in_title_block,
                                    visible: span_effective_visible,
                                    has_non_ws_text: false,
                                    after_positioned_tspan: false,
                                    reported_trailing_after_tspan: false,
                                    has_significant_preserved_ws: false,
                                    ends_with_preserved_ws: false,
                                    buf: String::new(),
                                });
                                state.tspan_is_positioned.push(true);
                                state.visibility_stack.push(span_vis_state);
                                state.paint_stack.push(span_paint);
                                state.text_layout_stack.push(span_text_layout);
                            }
                        }
                    }
                    "style" => {
                        report.record_unmapped(
                            "<style>",
                            cur_ctx.layer.clone(),
                            format!("line:{line}"),
                            "SVG <style> stylesheet rules are unsupported on 2D engineering import; selector/class visibility and styling are not applied",
                        );
                        if !self_closing {
                            skip_unmapped_depth = 1;
                            skip_is_defs = false;
                            tag_stack.push(local.to_owned());
                        }
                        continue;
                    }
                    "defs" | "symbol" | "clipPath" | "mask" | "marker" | "pattern" => {
                        // Non-rendered SVG definition container: skip its entire subtree so
                        // uninstantiated primitives do not leak onto the imported sheet.
                        if !self_closing {
                            skip_unmapped_depth = 1;
                            skip_is_defs = local == "defs";
                            tag_stack.push(local.to_owned());
                        }
                        continue;
                    }
                    "foreignObject" | "filter" | "script" | "image" | "animate"
                    | "animateTransform" | "video" | "audio" => {
                        let reason = match local {
                            "foreignObject" => {
                                "embedded HTML/foreignObject is outside 2D CAD vector sheet scope"
                            }
                            "filter" => {
                                "SVG pixel filter effect cannot be represented as exact 2D CAD geometry"
                            }
                            "script" => {
                                "executable SVG <script> is refused/unmapped on engineering import"
                            }
                            "image" => {
                                "embedded raster <image> is not mapped into 2D vector geometry"
                            }
                            _ => "dynamic/non-CAD SVG element is unmapped on 2D engineering import",
                        };
                        report.record_unmapped(
                            format!("<{local}>"),
                            cur_ctx.layer.clone(),
                            format!("line:{line}"),
                            reason,
                        );
                        if !self_closing {
                            skip_unmapped_depth = 1;
                            tag_stack.push(local.to_owned());
                        }
                        continue;
                    }
                    other => {
                        if !cur_ctx.in_metadata {
                            report.record_unmapped(
                                format!("<{other}>"),
                                cur_ctx.layer.clone(),
                                format!("line:{line}"),
                                "unsupported SVG element recorded without silent drop",
                            );
                            if !self_closing {
                                skip_unmapped_depth = 1;
                                tag_stack.push(local.to_owned());
                            }
                            continue;
                        }
                    }
                }

                if !self_closing {
                    tag_stack.push(local.to_owned());
                }
            }
            node @ (XmlNode::Text(_) | XmlNode::Cdata(_)) => {
                if skip_unmapped_depth > 0 {
                    continue;
                }
                let decoded = match node {
                    XmlNode::Text(raw) => unescape_xml(&raw),
                    XmlNode::Cdata(literal) => literal,
                    XmlNode::Open { .. } | XmlNode::Close { .. } => continue,
                };
                if let Some(ref mut state) = active_text {
                    let cur_vis = state.visibility_stack.last().copied().unwrap_or_default();
                    let cur_painted = state
                        .paint_stack
                        .last()
                        .copied()
                        .is_none_or(|p| p.is_element_painted("tspan"));
                    let cur_eff_vis = cur_vis.is_visible() && cur_painted;
                    let in_span = state.visibility_stack.len() > 1;
                    if let Some(cur_run) = state.runs.last_mut() {
                        let suppressed_hidden_span = in_span
                            && (cur_vis.non_overridably_hidden()
                                || (!cur_eff_vis && cur_run.visible));
                        if suppressed_hidden_span {
                            if !cur_vis.display_none && !decoded.is_empty() {
                                cur_run.after_positioned_tspan = true;
                            }
                        } else if cur_run.after_positioned_tspan {
                            if cur_run.visible
                                && !decoded.trim().is_empty()
                                && !cur_run.reported_trailing_after_tspan
                            {
                                cur_run.reported_trailing_after_tspan = true;
                                report.record_unmapped(
                                    "<text>",
                                    cur_run.layer.clone(),
                                    format!("line:{}", cur_run.line),
                                    "trailing text after positioned <tspan> or space-occupying invisible span depends on font glyph advance metrics; skipped without merging into preceding run",
                                );
                            }
                        } else {
                            let cur_preserve = state
                                .text_layout_stack
                                .last()
                                .is_some_and(|l| l.preserve_space);
                            if cur_preserve && !decoded.is_empty() {
                                let starts_ws = decoded.starts_with(char::is_whitespace);
                                let ends_ws = decoded.ends_with(char::is_whitespace);
                                if (!cur_run.has_non_ws_text && starts_ws)
                                    || (cur_run.ends_with_preserved_ws && starts_ws)
                                    || decoded.contains("  ")
                                    || decoded.contains('\t')
                                    || decoded.contains('\n')
                                    || decoded.contains('\r')
                                {
                                    cur_run.has_significant_preserved_ws = true;
                                }
                                cur_run.ends_with_preserved_ws = ends_ws;
                            } else if !decoded.trim().is_empty() {
                                cur_run.ends_with_preserved_ws = false;
                            }
                            cur_run.buf.push_str(&decoded);
                            if !decoded.trim().is_empty() {
                                cur_run.has_non_ws_text = true;
                            }
                        }
                    }
                } else if let Some((_, ref mut buf)) = active_meta_field {
                    buf.push_str(&decoded);
                }
            }
            XmlNode::Close { name, line } => {
                let local = local_tag_name(&name);
                let expected = tag_stack
                    .pop()
                    .ok_or_else(|| DrawingImportError::Malformed {
                        line,
                        what: format!("unexpected closing tag </{name}>"),
                    })?;
                if expected != local {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("mismatched closing tag </{local}> (expected </{expected}>)"),
                    });
                }
                if skip_unmapped_depth > 0 {
                    skip_unmapped_depth -= 1;
                    if skip_unmapped_depth == 0 {
                        skip_is_defs = false;
                    }
                    continue;
                }
                if local == "g" || local == "metadata" {
                    if group_stack.len() > 1 {
                        group_stack.pop();
                    }
                } else if local == "tspan"
                    && let Some(ref mut state) = active_text
                {
                    if state.visibility_stack.len() > 1 {
                        state.visibility_stack.pop();
                    }
                    if state.paint_stack.len() > 1 {
                        state.paint_stack.pop();
                    }
                    if state.text_layout_stack.len() > 1 {
                        state.text_layout_stack.pop();
                    }
                    if state.tspan_is_positioned.pop().unwrap_or(false)
                        && state.runs.len() > 1
                        && let Some(run) = state.runs.pop()
                    {
                        let had_text = run.has_non_ws_text;
                        emit_svg_text_run(run, &mut content, &mut report);
                        if had_text && let Some(parent) = state.runs.last_mut() {
                            parent.after_positioned_tspan = true;
                        }
                    }
                } else if local == "text"
                    && let Some(state) = active_text.take()
                {
                    for run in state.runs {
                        emit_svg_text_run(run, &mut content, &mut report);
                    }
                } else if let Some((key, val)) = active_meta_field.take() {
                    content.title_block.insert_tag(&key, val.trim().to_owned());
                }
            }
        }
    }

    if !seen_svg {
        return Err(DrawingImportError::Malformed {
            line: 1,
            what: "SVG drawing missing <svg> root element".to_owned(),
        });
    }
    if let Some(unclosed) = tag_stack.last() {
        return Err(DrawingImportError::Malformed {
            line: text.lines().count().max(1),
            what: format!("unclosed SVG element <{unclosed}>"),
        });
    }
    if content.entities.is_empty()
        && content.dimensions.is_empty()
        && content.callouts.is_empty()
        && content.texts.is_empty()
    {
        return Err(DrawingImportError::EmptyDrawing(
            "SVG drawing contains no importable 2D entities, dimensions, or callouts".to_owned(),
        ));
    }

    report.layer_count = content.layers.len();
    let mut sheet = DrawingSheet::new(sheet_size_from_extents(
        viewport.width_mm,
        viewport.height_mm,
    ));
    sheet = sheet.with_view(
        "imported",
        DrawingViewSpec::orthographic(StandardView::Front, Placement::default()),
    );
    sheet.imported = Some(content);
    sheet
        .validate()
        .map_err(|err| DrawingImportError::InvalidSheet(err.to_string()))?;
    Ok((sheet, report))
}

fn tokenize_svg_nodes(text: &str) -> Result<Vec<XmlNode>, DrawingImportError> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut out = Vec::new();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start_line = line;
            if text[i..].starts_with("<!--") {
                let Some(end) = text[i + 4..].find("-->") else {
                    return Err(DrawingImportError::Malformed {
                        line: start_line,
                        what: "unterminated XML comment".to_owned(),
                    });
                };
                line += text[i..i + 4 + end + 3]
                    .bytes()
                    .filter(|&b| b == b'\n')
                    .count();
                i += 4 + end + 3;
                continue;
            }
            if text[i..].starts_with("<![CDATA[") {
                let Some(end) = text[i + 9..].find("]]>") else {
                    return Err(DrawingImportError::Malformed {
                        line: start_line,
                        what: "unterminated XML CDATA section".to_owned(),
                    });
                };
                let body = &text[i + 9..i + 9 + end];
                line += text[i..i + 9 + end + 3]
                    .bytes()
                    .filter(|&b| b == b'\n')
                    .count();
                i += 9 + end + 3;
                out.push(XmlNode::Cdata(body.to_owned()));
                continue;
            }
            if text[i..].starts_with("<?") || text[i..].starts_with("<!") {
                let Some(end) = text[i..].find('>') else {
                    return Err(DrawingImportError::Malformed {
                        line: start_line,
                        what: "unterminated XML declaration".to_owned(),
                    });
                };
                line += text[i..i + end + 1].bytes().filter(|&b| b == b'\n').count();
                i += end + 1;
                continue;
            }
            let Some(rel_end) = find_tag_end(&text[i..]) else {
                return Err(DrawingImportError::Malformed {
                    line: start_line,
                    what: "unterminated XML tag".to_owned(),
                });
            };
            let raw = &text[i + 1..i + rel_end];
            line += text[i..i + rel_end + 1]
                .bytes()
                .filter(|&b| b == b'\n')
                .count();
            i += rel_end + 1;

            let trimmed = raw.trim();
            if let Some(close_name) = trimmed.strip_prefix('/') {
                out.push(XmlNode::Close {
                    name: close_name.trim().to_owned(),
                    line: start_line,
                });
                continue;
            }
            let (body, self_closing) = match trimmed.strip_suffix('/') {
                Some(inner) => (inner.trim(), true),
                None => (trimmed, false),
            };
            let (name, attrs) = parse_tag_header(body, start_line)?;
            out.push(XmlNode::Open {
                name,
                attrs,
                self_closing,
                line: start_line,
            });
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            out.push(XmlNode::Text(text[start..i].to_owned()));
        }
    }
    Ok(out)
}

fn entity_semantic(ctx: &GroupContext, attrs: &BTreeMap<String, String>) -> LinetypeSemantic {
    let dash = ctx.dash.resolve(attrs);
    resolve_svg_linetype(&ctx.layer, &dash)
}
