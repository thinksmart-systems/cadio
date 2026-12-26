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

use cadio_kernel::{
    flatten_cubic_bezier_2d, flatten_quadratic_bezier_2d, sample_ellipse_arc_2d,
    svg_arc_to_center_param,
};
use cadio_model::drawing::{
    AnnotationGeometry, DrawingAnnotation, DrawingSheet, DrawingViewSpec, LinetypeSemantic,
    Placement, StandardView,
};
use cadio_model::{
    DrawingImportError, DrawingImportReport, ImportedCallout, ImportedCurve2D, ImportedDimension,
    ImportedDrawingContent, ImportedDrawingEntity, ImportedDrawingFormat, ImportedLayer,
    ImportedTextNote, Point2, Unit,
};

use super::svg_transform::{
    Affine2D, PreserveAspectRatio, SvgViewport, inline_css_prop, parse_preserve_aspect_ratio,
    parse_svg_transform, resolve_svg_visibility_attrs, rounded_rect_path_d,
    svg_text_scale_and_rotation,
};
use super::{classify_linetype, sheet_size_from_extents, validate_chord_tol};

const MM_PER_INCH: f64 = 25.4;
const MM_PER_PX: f64 = MM_PER_INCH / 96.0;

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
}

#[derive(Clone, Debug)]
struct GroupContext {
    layer: String,
    dash: Option<String>,
    semantic: LinetypeSemantic,
    display_none: bool,
    visible: bool,
    in_title_block: bool,
    in_metadata: bool,
    transform: Affine2D,
}

fn resolve_svg_visibility(ctx: &GroupContext, attrs: &BTreeMap<String, String>) -> (bool, bool) {
    resolve_svg_visibility_attrs(ctx.display_none, ctx.visible, attrs)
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
    let mut group_stack: Vec<GroupContext> = vec![GroupContext {
        layer: "0".to_owned(),
        dash: None,
        semantic: LinetypeSemantic::VisibleThick,
        display_none: false,
        visible: true,
        in_title_block: false,
        in_metadata: false,
        transform: Affine2D::identity(),
    }];
    let mut skip_unmapped_depth = 0usize;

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
    let mut annotations: Vec<DrawingAnnotation> = Vec::new();

    type ActiveTextState = (
        String,
        [f64; 2],
        f64,
        f64,
        Option<String>,
        bool,
        bool,
        String,
    );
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
                    if !self_closing {
                        skip_unmapped_depth += 1;
                        tag_stack.push(local.to_owned());
                    }
                    continue;
                }

                let cur_ctx = group_stack.last().cloned().unwrap_or(GroupContext {
                    layer: "0".to_owned(),
                    dash: None,
                    semantic: LinetypeSemantic::VisibleThick,
                    display_none: false,
                    visible: true,
                    in_title_block: false,
                    in_metadata: false,
                    transform: Affine2D::identity(),
                });
                let (elem_display_none, elem_vis) = resolve_svg_visibility(&cur_ctx, &attrs);
                let elem_effective_visible = !elem_display_none && elem_vis;
                let elem_xform = match attrs.get("transform") {
                    Some(raw) => cur_ctx.transform.then(parse_svg_transform(raw, line)?),
                    None => cur_ctx.transform,
                };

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
                            root.display_none = elem_display_none;
                            root.visible = elem_vis;
                            root.transform = elem_xform;
                            if let Some(dash) = attrs
                                .get("stroke-dasharray")
                                .filter(|d| !d.eq_ignore_ascii_case("none"))
                            {
                                root.dash = Some(dash.clone());
                                root.semantic = classify_linetype(&root.layer, "", Some(dash));
                            }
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
                        let dash = attrs
                            .get("stroke-dasharray")
                            .filter(|d| !d.eq_ignore_ascii_case("none"))
                            .cloned()
                            .or_else(|| cur_ctx.dash.clone());
                        let semantic = classify_linetype(&layer, "", dash.as_deref());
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
                                    .clone()
                                    .unwrap_or_else(|| "CONTINUOUS".to_owned()),
                                semantic,
                                visible: elem_effective_visible,
                                frozen: false,
                            });

                        if !self_closing {
                            group_stack.push(GroupContext {
                                layer,
                                dash,
                                semantic,
                                display_none: elem_display_none,
                                visible: elem_vis,
                                in_title_block: in_tb,
                                in_metadata: cur_ctx.in_metadata,
                                transform: elem_xform,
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
                        report.record_preserved("line");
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
                            if let Some(err_mm) = approx_err {
                                report.record_approximated("rect", err_mm.max(chord_tol));
                                if err_mm > chord_tol + 1e-6 {
                                    report.record_unmapped(
                                        "<rect>",
                                        cur_ctx.layer.clone(),
                                        format!("line:{line}"),
                                        format!(
                                            "achieved chord deviation {err_mm:.4} mm exceeded requested {chord_tol:.4} mm"
                                        ),
                                    );
                                }
                            } else {
                                report.record_preserved("rect");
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
                            report.record_preserved("rect");
                        }
                    }
                    "circle" => {
                        let cx = parse_coord(attrs.get("cx"), viewport.sx, 0.0, line)?;
                        let cy = parse_coord(attrs.get("cy"), viewport.sy, 0.0, line)?;
                        let r = parse_coord(attrs.get("r"), viewport.avg_user_to_mm(), 0.0, line)?;
                        if r <= 0.0 {
                            return Err(DrawingImportError::Malformed {
                                line,
                                what: format!("<circle> radius must be positive, got {r}"),
                            });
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
                            report.record_preserved("circle");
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
                            report.record_approximated("circle", achieved_mm.max(chord_tol));
                            if achieved_mm > chord_tol + 1e-6 {
                                report.record_unmapped(
                                    "<circle>",
                                    cur_ctx.layer.clone(),
                                    format!("line:{line}"),
                                    format!(
                                        "achieved chord deviation {achieved_mm:.4} mm exceeded requested {chord_tol:.4} mm at subdivision cap"
                                    ),
                                );
                            }
                        }
                    }
                    "ellipse" => {
                        let cx = parse_coord(attrs.get("cx"), viewport.sx, 0.0, line)?;
                        let cy = parse_coord(attrs.get("cy"), viewport.sy, 0.0, line)?;
                        let rx = parse_coord(attrs.get("rx"), viewport.sx, 0.0, line)?;
                        let ry = parse_coord(attrs.get("ry"), viewport.sy, 0.0, line)?;
                        if rx <= 0.0 || ry <= 0.0 {
                            return Err(DrawingImportError::Malformed {
                                line,
                                what: format!("<ellipse> radii must be positive, got ({rx}, {ry})"),
                            });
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
                        report.record_approximated("ellipse", achieved_mm.max(chord_tol));
                        if achieved_mm > chord_tol + 1e-6 {
                            report.record_unmapped(
                                "<ellipse>",
                                cur_ctx.layer.clone(),
                                format!("line:{line}"),
                                format!(
                                    "achieved chord deviation {achieved_mm:.4} mm exceeded requested {chord_tol:.4} mm at subdivision cap"
                                ),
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
                                    closed: local == "polygon",
                                },
                                visible: elem_effective_visible,
                            });
                            report.record_preserved(local);
                        }
                    }
                    "path" => {
                        let d = attrs
                            .get("d")
                            .ok_or_else(|| DrawingImportError::Malformed {
                                line,
                                what: "<path> missing `d` attribute".to_owned(),
                            })?;
                        let sem = entity_semantic(&cur_ctx, &attrs);
                        ensure_svg_layer(
                            &mut content.layers,
                            &cur_ctx.layer,
                            sem,
                            elem_effective_visible,
                        );
                        let (curves, achieved_mm) =
                            parse_svg_path_curves(d, elem_xform, viewport, chord_tol, line)?;
                        for curve in curves {
                            content.entities.push(ImportedDrawingEntity {
                                layer: cur_ctx.layer.clone(),
                                linetype: sem,
                                curve,
                                visible: elem_effective_visible,
                            });
                        }
                        if let Some(err_mm) = achieved_mm {
                            report.record_approximated("path_curve", err_mm.max(chord_tol));
                            if err_mm > chord_tol + 1e-6 {
                                report.record_unmapped(
                                    "<path>",
                                    cur_ctx.layer.clone(),
                                    format!("line:{line}"),
                                    format!(
                                        "achieved chord deviation {err_mm:.4} mm exceeded requested {chord_tol:.4} mm at subdivision cap"
                                    ),
                                );
                            }
                        } else {
                            report.record_preserved("path");
                        }
                    }
                    "text" => {
                        let x = parse_coord(attrs.get("x"), viewport.sx, 0.0, line)?;
                        let y = parse_coord(attrs.get("y"), viewport.sy, 0.0, line)?;
                        let pos = viewport.map_user_point(elem_xform, [x, y]);
                        let (text_scale, rot_deg) =
                            svg_text_scale_and_rotation(viewport.to_mm_affine().then(elem_xform));
                        let raw_font = attrs
                            .get("style")
                            .and_then(|s| inline_css_prop(s, "font-size"))
                            .map(str::to_owned)
                            .or_else(|| attrs.get("font-size").cloned());
                        let font_mm = raw_font
                            .as_ref()
                            .and_then(|s| parse_coord(Some(s), viewport.sy, 3.0, line).ok())
                            .map(|u| (u * text_scale).max(0.5))
                            .unwrap_or(3.0);
                        let field_tag = attrs.get("data-field").cloned();
                        if !self_closing {
                            active_text = Some((
                                cur_ctx.layer.clone(),
                                pos,
                                font_mm,
                                rot_deg,
                                field_tag,
                                cur_ctx.in_title_block,
                                elem_effective_visible,
                                String::new(),
                            ));
                        }
                    }
                    "tspan" => {}
                    "defs" | "style" | "symbol" | "clipPath" | "mask" | "marker" | "pattern" => {
                        // Non-rendered SVG definition container: skip its entire subtree so
                        // uninstantiated primitives do not leak onto the imported sheet.
                        if !self_closing {
                            skip_unmapped_depth = 1;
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
            XmlNode::Text(chunk) => {
                if skip_unmapped_depth > 0 {
                    continue;
                }
                if let Some((_, _, _, _, _, _, _, ref mut buf)) = active_text {
                    buf.push_str(&chunk);
                } else if let Some((_, ref mut buf)) = active_meta_field {
                    buf.push_str(&chunk);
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
                    continue;
                }
                if local == "g" || local == "metadata" {
                    if group_stack.len() > 1 {
                        group_stack.pop();
                    }
                } else if local == "text"
                    && let Some((layer, pos, font_mm, rot_deg, field_tag, in_tb, text_visible, buf)) =
                        active_text.take()
                {
                    let trimmed = unescape_xml(buf.trim());
                    if !trimmed.is_empty() {
                        ensure_svg_layer(
                            &mut content.layers,
                            &layer,
                            classify_linetype(&layer, "", None),
                            text_visible,
                        );
                        if let Some(tag) = field_tag {
                            content.title_block.insert_tag(&tag, trimmed.clone());
                        } else if in_tb {
                            if let Some((k, v)) = trimmed.split_once(':') {
                                content.title_block.insert_tag(k, v.to_owned());
                            } else if content.title_block.title.is_none() {
                                content.title_block.title = Some(trimmed.clone());
                            }
                        }
                        let ly_up = layer.to_ascii_uppercase();
                        if ly_up.contains("DIM") {
                            let parsed_val = extract_numeric_mm(&trimmed);
                            let kind = if trimmed.contains('\u{00D8}') || trimmed.starts_with('Ø')
                            {
                                "diameter"
                            } else if trimmed.starts_with('R') {
                                "radius"
                            } else {
                                "linear"
                            }
                            .to_owned();
                            content.dimensions.push(ImportedDimension {
                                layer: layer.clone(),
                                kind,
                                text: trimmed.clone(),
                                measurement_mm: parsed_val,
                                def_points_mm: vec![pos],
                            });
                            if text_visible {
                                annotations.push(DrawingAnnotation::new(
                                    AnnotationGeometry::LeaderNote {
                                        anchor_mm: pos,
                                        knee_mm: [pos[0] + 6.0, pos[1] + 4.0],
                                        text: trimmed.clone(),
                                    },
                                ));
                            }
                            report.record_preserved("dimension_text");
                        } else if ly_up.contains("CALLOUT") || ly_up.contains("BALLOON") {
                            content.callouts.push(ImportedCallout {
                                layer: layer.clone(),
                                vertices_mm: vec![pos],
                                text: Some(trimmed.clone()),
                                visible: text_visible,
                            });
                            if text_visible {
                                annotations.push(DrawingAnnotation::new(
                                    AnnotationGeometry::LeaderNote {
                                        anchor_mm: pos,
                                        knee_mm: [pos[0] + 6.0, pos[1] + 4.0],
                                        text: trimmed.clone(),
                                    },
                                ));
                            }
                            report.record_preserved("callout_text");
                        } else {
                            content.texts.push(ImportedTextNote {
                                layer,
                                position_mm: pos,
                                height_mm: font_mm,
                                rotation_deg: rot_deg,
                                text: trimmed,
                                visible: text_visible,
                            });
                            report.record_preserved("text");
                        }
                    }
                } else if let Some((key, val)) = active_meta_field.take() {
                    content
                        .title_block
                        .insert_tag(&key, unescape_xml(val.trim()));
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
    if !annotations.is_empty() {
        sheet = sheet.with_annotations("imported", annotations);
    }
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

fn find_tag_end(slice: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, b) in slice.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(idx),
            None => {}
        }
    }
    None
}

fn parse_tag_header(
    body: &str,
    line: usize,
) -> Result<(String, BTreeMap<String, String>), DrawingImportError> {
    let bytes = body.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let name = body[..pos].trim().to_owned();
    if name.is_empty() {
        return Err(DrawingImportError::Malformed {
            line,
            what: "empty XML tag name".to_owned(),
        });
    }
    let mut attrs = BTreeMap::new();
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let k_start = pos;
        while pos < bytes.len() && bytes[pos] != b'=' && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let key = body[k_start..pos].to_owned();
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'=' {
            attrs.insert(key, String::new());
            continue;
        }
        pos += 1;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || (bytes[pos] != b'"' && bytes[pos] != b'\'') {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("expected quoted value for attribute `{key}`"),
            });
        }
        let q = bytes[pos];
        pos += 1;
        let v_start = pos;
        while pos < bytes.len() && bytes[pos] != q {
            pos += 1;
        }
        if pos >= bytes.len() {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("unterminated attribute `{key}`"),
            });
        }
        attrs.insert(key, unescape_xml(&body[v_start..pos]));
        pos += 1;
    }
    Ok((name, attrs))
}

fn local_tag_name(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

fn unescape_xml(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn extract_titleblock_attrs(
    attrs: &BTreeMap<String, String>,
    tb: &mut cadio_model::ImportedTitleBlock,
) {
    for (k, v) in attrs {
        if let Some(rest) = k.strip_prefix("data-")
            && rest != "layer"
            && rest != "titleblock"
        {
            tb.insert_tag(rest, v.clone());
        }
    }
}

fn entity_semantic(ctx: &GroupContext, attrs: &BTreeMap<String, String>) -> LinetypeSemantic {
    if let Some(dash) = attrs
        .get("stroke-dasharray")
        .filter(|d| !d.eq_ignore_ascii_case("none"))
    {
        return classify_linetype(&ctx.layer, "", Some(dash));
    }
    ctx.semantic
}

fn ensure_svg_layer(
    layers: &mut BTreeMap<String, ImportedLayer>,
    layer: &str,
    semantic: LinetypeSemantic,
    visible: bool,
) {
    layers
        .entry(layer.to_owned())
        .and_modify(|existing| {
            existing.visible = existing.visible || visible;
        })
        .or_insert_with(|| ImportedLayer {
            name: layer.to_owned(),
            color_rgb: Some([0, 0, 0]),
            aci_color: None,
            linetype_name: "CONTINUOUS".to_owned(),
            semantic,
            visible,
            frozen: false,
        });
}

fn parse_css_len_mm(raw: &str, line: usize) -> Result<f64, DrawingImportError> {
    let s = raw.trim();
    let (num_str, factor) = if let Some(n) = s.strip_suffix("mm") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("cm") {
        (n, 10.0)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, MM_PER_INCH)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, MM_PER_INCH / 72.0)
    } else if let Some(n) = s.strip_suffix("pc") {
        (n, MM_PER_INCH / 6.0)
    } else if let Some(n) = s.strip_suffix("px") {
        (n, MM_PER_PX)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 1000.0)
    } else {
        (s, MM_PER_PX)
    };
    let val = num_str
        .trim()
        .parse::<f64>()
        .map_err(|_| DrawingImportError::Malformed {
            line,
            what: format!("invalid SVG length `{raw}`"),
        })?;
    if !val.is_finite() {
        return Err(DrawingImportError::Malformed {
            line,
            what: format!("non-finite SVG length `{raw}`"),
        });
    }
    Ok(val * factor)
}

fn parse_view_box(raw: &str, line: usize) -> Result<[f64; 4], DrawingImportError> {
    let nums: Result<Vec<f64>, _> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::parse::<f64>)
        .collect();
    let nums = nums.map_err(|_| DrawingImportError::Malformed {
        line,
        what: format!("invalid SVG viewBox `{raw}`"),
    })?;
    if nums.len() != 4 || nums.iter().any(|v| !v.is_finite()) || nums[2] <= 0.0 || nums[3] <= 0.0 {
        return Err(DrawingImportError::Malformed {
            line,
            what: format!(
                "SVG viewBox must have 4 finite numbers with positive width/height: `{raw}`"
            ),
        });
    }
    Ok([nums[0], nums[1], nums[2], nums[3]])
}

fn parse_coord(
    raw: Option<&String>,
    _user_to_mm: f64,
    default: f64,
    line: usize,
) -> Result<f64, DrawingImportError> {
    let Some(s) = raw else {
        return Ok(default);
    };
    let trimmed = s.trim();
    if let Ok(v) = trimmed.parse::<f64>()
        && v.is_finite()
    {
        return Ok(v);
    }
    // Per W3C SVG 1.1 Section 7.10, CSS length units on coordinate attributes convert directly
    // into local user units (`1px = 1 user unit`, `1mm = 96/25.4 user units`) so the enclosing
    // `viewBox` and `transform` scale them exactly once.
    let mm = parse_css_len_mm(trimmed, line)?;
    Ok(mm / MM_PER_PX)
}

fn parse_points(raw: &str, line: usize) -> Result<Vec<[f64; 2]>, DrawingImportError> {
    let nums: Result<Vec<f64>, _> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::parse::<f64>)
        .collect();
    let nums = nums.map_err(|_| DrawingImportError::Malformed {
        line,
        what: format!("invalid SVG points list `{raw}`"),
    })?;
    if !nums.len().is_multiple_of(2) || nums.iter().any(|v| !v.is_finite()) {
        return Err(DrawingImportError::Malformed {
            line,
            what: "SVG points list must contain finite coordinate pairs".to_owned(),
        });
    }
    Ok(nums.as_chunks::<2>().0.to_vec())
}

fn parse_hex_color(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some([r, g, b])
    } else {
        None
    }
}

fn extract_numeric_mm(text: &str) -> Option<f64> {
    let cleaned: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit() && *c != '.')
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Parse an SVG `<path d="...">` into exact lines/arcs/polylines plus tolerance-bounded
/// flattened Bézier and elliptical-arc polylines.
fn parse_svg_path_curves(
    d: &str,
    xform: Affine2D,
    viewport: SvgViewport,
    chord_tol_mm: f64,
    line: usize,
) -> Result<(Vec<ImportedCurve2D>, Option<f64>), DrawingImportError> {
    let tokens = tokenize_path_d(d);
    let mut i = 0usize;
    let mut cur = [0.0_f64, 0.0_f64];
    let mut start = [0.0_f64, 0.0_f64];
    let mut cmd: Option<char> = None;
    let mut curves = Vec::new();
    let mut approx_err: Option<f64> = None;
    let mut record_approx = |err_mm: f64| {
        approx_err = Some(match approx_err {
            Some(prev) => prev.max(err_mm),
            None => err_mm,
        });
    };

    let total = viewport.to_mm_affine().then(xform);
    let map = |p: [f64; 2]| viewport.mm_down_to_sheet(total.apply(p));
    let next_num = |idx: &mut usize| -> Result<f64, DrawingImportError> {
        let tok = tokens
            .get(*idx)
            .ok_or_else(|| DrawingImportError::Malformed {
                line,
                what: "unexpected end of SVG path coordinates".to_owned(),
            })?;
        *idx += 1;
        tok.parse::<f64>()
            .map_err(|_| DrawingImportError::Malformed {
                line,
                what: format!("invalid SVG path number `{tok}`"),
            })
    };

    while i < tokens.len() {
        let tok = &tokens[i];
        if tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphabetic() {
            cmd = tok.chars().next();
            i += 1;
        }
        let Some(c) = cmd else {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("SVG path missing command before `{tok}`"),
            });
        };
        match c {
            'M' | 'm' => {
                let x = next_num(&mut i)?;
                let y = next_num(&mut i)?;
                cur = if c == 'm' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                start = cur;
                cmd = Some(if c == 'm' { 'l' } else { 'L' });
            }
            'L' | 'l' => {
                let x = next_num(&mut i)?;
                let y = next_num(&mut i)?;
                let next = if c == 'l' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                curves.push(ImportedCurve2D::Line {
                    start: map(cur),
                    end: map(next),
                });
                cur = next;
            }
            'H' | 'h' => {
                let x = next_num(&mut i)?;
                let next = if c == 'h' {
                    [cur[0] + x, cur[1]]
                } else {
                    [x, cur[1]]
                };
                curves.push(ImportedCurve2D::Line {
                    start: map(cur),
                    end: map(next),
                });
                cur = next;
            }
            'V' | 'v' => {
                let y = next_num(&mut i)?;
                let next = if c == 'v' {
                    [cur[0], cur[1] + y]
                } else {
                    [cur[0], y]
                };
                curves.push(ImportedCurve2D::Line {
                    start: map(cur),
                    end: map(next),
                });
                cur = next;
            }
            'C' | 'c' => {
                let x1 = next_num(&mut i)?;
                let y1 = next_num(&mut i)?;
                let x2 = next_num(&mut i)?;
                let y2 = next_num(&mut i)?;
                let x3 = next_num(&mut i)?;
                let y3 = next_num(&mut i)?;
                let (p1, p2, p3) = if c == 'c' {
                    (
                        [cur[0] + x1, cur[1] + y1],
                        [cur[0] + x2, cur[1] + y2],
                        [cur[0] + x3, cur[1] + y3],
                    )
                } else {
                    ([x1, y1], [x2, y2], [x3, y3])
                };
                let [m0, m1, m2, m3] = [map(cur), map(p1), map(p2), map(p3)];
                let flat = flatten_cubic_bezier_2d(
                    Point2::new(m0[0], m0[1]),
                    Point2::new(m1[0], m1[1]),
                    Point2::new(m2[0], m2[1]),
                    Point2::new(m3[0], m3[1]),
                    chord_tol_mm,
                );
                let pts: Vec<[f64; 2]> = flat.points.into_iter().map(|p| [p.x, p.y]).collect();
                curves.push(ImportedCurve2D::Polyline {
                    points: pts,
                    closed: false,
                });
                cur = p3;
                record_approx(flat.max_achieved_error);
            }
            'Q' | 'q' => {
                let x1 = next_num(&mut i)?;
                let y1 = next_num(&mut i)?;
                let x2 = next_num(&mut i)?;
                let y2 = next_num(&mut i)?;
                let (p1, p2) = if c == 'q' {
                    ([cur[0] + x1, cur[1] + y1], [cur[0] + x2, cur[1] + y2])
                } else {
                    ([x1, y1], [x2, y2])
                };
                let [m0, m1, m2] = [map(cur), map(p1), map(p2)];
                let flat = flatten_quadratic_bezier_2d(
                    Point2::new(m0[0], m0[1]),
                    Point2::new(m1[0], m1[1]),
                    Point2::new(m2[0], m2[1]),
                    chord_tol_mm,
                );
                let pts: Vec<[f64; 2]> = flat.points.into_iter().map(|p| [p.x, p.y]).collect();
                curves.push(ImportedCurve2D::Polyline {
                    points: pts,
                    closed: false,
                });
                cur = p2;
                record_approx(flat.max_achieved_error);
            }
            'A' | 'a' => {
                let rx = next_num(&mut i)?;
                let ry = next_num(&mut i)?;
                let rot_deg = next_num(&mut i)?;
                let large_flag = next_num(&mut i)?;
                let sweep_flag = next_num(&mut i)?;
                let x = next_num(&mut i)?;
                let y = next_num(&mut i)?;
                let next = if c == 'a' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                if let Some(param) = svg_arc_to_center_param(
                    Point2::new(cur[0], cur[1]),
                    Point2::new(next[0], next[1]),
                    rx,
                    ry,
                    rot_deg,
                    large_flag != 0.0,
                    sweep_flag != 0.0,
                ) {
                    let is_circle = (param.rx - param.ry).abs() <= 1e-6 * param.rx.max(1.0);
                    if is_circle && let Some(uni_mm) = total.uniform_scale() {
                        let center = map([param.center.x, param.center.y]);
                        let p_start = map(cur);
                        let mid_u = param.point_at(param.start_rad + 0.5 * param.sweep_rad);
                        let p_mid = map([mid_u.x, mid_u.y]);
                        let p_end = map(next);
                        let a0 = (p_start[1] - center[1]).atan2(p_start[0] - center[0]);
                        let am = (p_mid[1] - center[1]).atan2(p_mid[0] - center[0]);
                        let a1 = (p_end[1] - center[1]).atan2(p_end[0] - center[0]);
                        let ccw = |from: f64, to: f64| (to - from).rem_euclid(TAU);
                        let (start_angle_rad, end_angle_rad) = if ccw(a0, am) <= ccw(a0, a1) + 1e-9
                        {
                            (a0, a0 + ccw(a0, a1))
                        } else {
                            (a1, a1 + ccw(a1, a0))
                        };
                        curves.push(ImportedCurve2D::Arc {
                            center,
                            radius: param.rx * uni_mm,
                            start_angle_rad,
                            end_angle_rad,
                            ccw: true,
                        });
                    } else {
                        let tol_user = (chord_tol_mm / total.max_linear_scale()).max(1e-9);
                        let flat = sample_ellipse_arc_2d(
                            param.center,
                            param.rx,
                            param.ry,
                            param.rot_rad,
                            param.start_rad,
                            param.sweep_rad,
                            tol_user,
                        );
                        let pts: Vec<[f64; 2]> =
                            flat.points.into_iter().map(|p| map([p.x, p.y])).collect();
                        curves.push(ImportedCurve2D::Polyline {
                            points: pts,
                            closed: false,
                        });
                        record_approx(flat.max_achieved_error * total.max_linear_scale());
                    }
                } else {
                    curves.push(ImportedCurve2D::Line {
                        start: map(cur),
                        end: map(next),
                    });
                }
                cur = next;
            }
            'Z' | 'z' => {
                if (cur[0] - start[0]).hypot(cur[1] - start[1]) > 1e-9 {
                    curves.push(ImportedCurve2D::Line {
                        start: map(cur),
                        end: map(start),
                    });
                }
                cur = start;
                cmd = None;
            }
            other => {
                return Err(DrawingImportError::Malformed {
                    line,
                    what: format!("unsupported SVG path command `{other}`"),
                });
            }
        }
    }
    Ok((curves, approx_err))
}

fn tokenize_path_d(d: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() {
            tokens.push((b as char).to_string());
            i += 1;
            continue;
        }
        let start = i;
        if b == b'+' || b == b'-' {
            i += 1;
        }
        let mut saw_dot = false;
        while i < bytes.len() {
            let c = bytes[i];
            if c.is_ascii_digit() {
                i += 1;
            } else if c == b'.' && !saw_dot {
                saw_dot = true;
                i += 1;
            } else if (c == b'e' || c == b'E') && i > start {
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
            } else {
                break;
            }
        }
        if i > start {
            tokens.push(d[start..i].to_owned());
        } else {
            i += 1;
        }
    }
    tokens
}
