//! Production sheet creation, view insertion, auto-dimensioning, and popover menus
//! for the Focus 2D Drawing toolbar.

use super::controls::{Window, named, pane};
use crate::session::Session;
use cadio_kernel::hlr::{
    DrawingProjection, ProjectedCurve2D, ProjectedEdgeKind, ProjectionView, apply_break_view,
    detail_view, project_scene,
};
use cadio_model::Tolerance;
use cadio_model::drawing::{
    AnnotationGeometry, BreakInterval, DetailCrop, DimensionBox2D, DrawingViewSpec, StandardView,
    resolve_diameter_leader_angle, resolve_linear_dimension_offset,
    select_non_overlapping_view_origin,
};
use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, PopoverParts, use_button_parts};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const A3_SIZE_MM: [f64; 2] = [420.0, 297.0];
const SHEET_MARGIN_X: f64 = 18.0;
const SHEET_MARGIN_BOTTOM: f64 = 36.0;
const SHEET_MARGIN_TOP: f64 = 18.0;
const SHEET_VIEW_GAP: f64 = 22.0;
const STANDARD_SCALES: &[f64] = &[5.0, 2.0, 1.0, 0.5, 0.25, 0.2, 0.1, 0.05, 0.02, 0.01];

fn next_sheet_name(session: &Session) -> String {
    let mut idx = session.drawing_sheets().len() + 1;
    loop {
        let candidate = format!("sheet_{idx}");
        if !session.drawing_sheets().contains_key(&candidate) {
            return candidate;
        }
        idx += 1;
    }
}

fn scene_extents_and_center(session: &Session) -> Option<([f64; 3], [f64; 3])> {
    let scene = session.drawing_scene();
    if scene.is_empty() {
        return None;
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for (_, body) in &scene {
        for v in &body.vertices {
            min[0] = min[0].min(v.point.x);
            min[1] = min[1].min(v.point.y);
            min[2] = min[2].min(v.point.z);
            max[0] = max[0].max(v.point.x);
            max[1] = max[1].max(v.point.y);
            max[2] = max[2].max(v.point.z);
        }
        for edge in &body.edges {
            if let Some(cadio_model::CurveDef::Circle { centre, radius, .. }) =
                body.curve(edge.curve)
            {
                let r = radius.abs();
                min[0] = min[0].min(centre.x - r);
                min[1] = min[1].min(centre.y - r);
                min[2] = min[2].min(centre.z - r);
                max[0] = max[0].max(centre.x + r);
                max[1] = max[1].max(centre.y + r);
                max[2] = max[2].max(centre.z + r);
            }
        }
    }
    if !min.iter().chain(max.iter()).all(|v| v.is_finite()) {
        return None;
    }
    let extents = [
        (max[0] - min[0]).max(1.0),
        (max[1] - min[1]).max(1.0),
        (max[2] - min[2]).max(1.0),
    ];
    let center = [
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    ];
    Some((extents, center))
}

fn pick_standard_scale(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return 1.0;
    }
    STANDARD_SCALES
        .iter()
        .copied()
        .find(|&s| s <= raw)
        .unwrap_or_else(|| raw.clamp(0.01, 100.0))
}

fn preset_projected_size(extents: [f64; 3], preset: &str) -> [f64; 2] {
    let [dx, dy, dz] = extents;
    match preset {
        "top" | "bottom" => [dx, dy],
        "right" | "left" => [dy, dz],
        "iso" => [0.867 * (dx + dy), 0.41 * (dx + dy) + 0.82 * dz],
        _ => [dx, dz], // front, back, section (Y-normal cuts X-Z plane)
    }
}

struct SeededView {
    view: &'static str,
    kind: &'static str,
    direction: Option<&'static str>,
    origin_mm: [f64; 2],
}

fn seeded_a3_layout(extents: [f64; 3]) -> (f64, [SeededView; 4]) {
    let [dx, dy, dz] = extents;
    let [iso_w, iso_h] = preset_projected_size(extents, "iso");
    let usable_w = A3_SIZE_MM[0] - 2.0 * SHEET_MARGIN_X;
    let usable_h = A3_SIZE_MM[1] - SHEET_MARGIN_BOTTOM - SHEET_MARGIN_TOP;
    let col0_w = dx;
    let col1_w = dy.max(iso_w);
    let row0_h = dz;
    let row1_h = dy.max(iso_h);
    let raw_scale = ((usable_w - SHEET_VIEW_GAP) / (col0_w + col1_w))
        .min((usable_h - SHEET_VIEW_GAP) / (row0_h + row1_h))
        * 0.90;
    let scale = pick_standard_scale(raw_scale);
    let total_w = (col0_w + col1_w) * scale + SHEET_VIEW_GAP;
    let total_h = (row0_h + row1_h) * scale + SHEET_VIEW_GAP;
    let x0 = SHEET_MARGIN_X + ((usable_w - total_w) * 0.5).max(0.0);
    let y0 = SHEET_MARGIN_BOTTOM + ((usable_h - total_h) * 0.5).max(0.0);
    let x1 = x0 + col0_w * scale + SHEET_VIEW_GAP;
    let y1 = y0 + row0_h * scale + SHEET_VIEW_GAP;
    (
        scale,
        [
            SeededView {
                view: "front",
                kind: "orthographic",
                direction: Some("front"),
                origin_mm: [x0, y0],
            },
            SeededView {
                view: "top",
                kind: "orthographic",
                direction: Some("top"),
                origin_mm: [x0, y1],
            },
            SeededView {
                view: "right",
                kind: "orthographic",
                direction: Some("right"),
                origin_mm: [x1, y0],
            },
            SeededView {
                view: "iso",
                kind: "isometric",
                direction: None,
                origin_mm: [x1, y1],
            },
        ],
    )
}

pub(super) fn create_production_sheet(w: Window) -> Result<(), String> {
    let (name, extents) = w.read(|s| {
        let doc = s.session();
        (
            next_sheet_name(doc),
            scene_extents_and_center(doc).map(|(ext, _)| ext),
        )
    });
    let (scale, views) = match extents {
        Some(ext) => {
            let (s, v) = seeded_a3_layout(ext);
            (s, Some(v))
        }
        None => (1.0, None),
    };
    w.run(
        "doc.create_drawing_sheet",
        json!({"name": name, "size": "a3", "scale": scale}),
    )?;
    if let Some(views) = views {
        for sv in views {
            let mut params = json!({
                "sheet": name,
                "view": sv.view,
                "kind": sv.kind,
                "origin_mm": sv.origin_mm,
                "scale": scale,
            });
            if let Some(direction) = sv.direction {
                params["direction"] = json!(direction);
            }
            let _ = w.run("doc.add_drawing_view", params);
        }
    }
    w.run(
        "ui.drawing_view",
        json!({"open": true, "sheet": name, "reset": true}),
    )
}

/// Compute the default export path beside the saved `.cadio` document for `sheet_name`.
///
/// Single-sheet documents keep `<stem>_sheet.pdf` for backward compatibility; multi-sheet
/// documents append the sanitized sheet name (`<stem>_<sheet>.pdf`) so exporting Sheet 1 and
/// Sheet 2 never overwrites the other sheet's artifacts on disk.
pub(super) fn export_path_for_sheet(
    session: &Session,
    sheet_name: &str,
    multi_sheet: bool,
) -> Option<String> {
    let source = std::path::Path::new(session.path()?);
    let stem = source.file_stem()?.to_string_lossy();
    let name = if multi_sheet {
        let slug: String = sheet_name
            .trim()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let slug = slug.trim_matches('_');
        let suffix = if slug.is_empty() { "sheet" } else { slug };
        format!("{stem}_{suffix}.pdf")
    } else {
        format!("{stem}_sheet.pdf")
    };
    Some(source.with_file_name(name).display().to_string())
}

fn existing_view_boxes_on_sheet(
    doc: &Session,
    sheet_name: &str,
    extents: [f64; 3],
) -> Vec<DimensionBox2D> {
    if let Ok(resolved) = doc.resolve_drawing_sheet(sheet_name, false) {
        return resolved
            .sheet
            .views
            .iter()
            .map(|v| DimensionBox2D::from_corners(v.bounds_mm.0, v.bounds_mm.1))
            .collect();
    }
    let Some(sheet) = doc.drawing_sheet(sheet_name) else {
        return Vec::new();
    };
    sheet
        .views
        .values()
        .map(|spec| {
            let placement = spec.placement();
            let [vw, vh] = match spec {
                DrawingViewSpec::Orthographic { view, .. } => match view {
                    StandardView::Top | StandardView::Bottom => {
                        preset_projected_size(extents, "top")
                    }
                    StandardView::Left | StandardView::Right => {
                        preset_projected_size(extents, "right")
                    }
                    StandardView::Front | StandardView::Back => {
                        preset_projected_size(extents, "front")
                    }
                },
                DrawingViewSpec::Isometric { .. } => preset_projected_size(extents, "iso"),
                DrawingViewSpec::Detail { crop, .. } => crop.extent_mm(),
                DrawingViewSpec::Section { .. } | DrawingViewSpec::Auxiliary { .. } => {
                    preset_projected_size(extents, "section")
                }
            };
            DimensionBox2D::from_corners(
                placement.origin_mm,
                [
                    placement.origin_mm[0] + vw * placement.scale,
                    placement.origin_mm[1] + vh * placement.scale,
                ],
            )
        })
        .collect()
}

fn next_callout_letter(existing_count: usize) -> char {
    let idx = (existing_count % 26) as u8;
    (b'A' + idx) as char
}

fn standard_projection_view(dir: StandardView) -> ProjectionView {
    match dir {
        StandardView::Front => ProjectionView::Front,
        StandardView::Back => ProjectionView::Back,
        StandardView::Top => ProjectionView::Top,
        StandardView::Bottom => ProjectionView::Bottom,
        StandardView::Right => ProjectionView::Right,
        StandardView::Left => ProjectionView::Left,
    }
}

fn detail_crop_retains_geometry(
    parent: &DrawingProjection,
    center_mm: [f64; 2],
    radius_mm: f64,
    tol: Tolerance,
) -> Option<bool> {
    let crop = DetailCrop::Circular {
        center_mm,
        radius_mm,
    };
    let detail = detail_view(parent, crop, 1.0, "DETAIL", tol).ok()?;
    if detail.segments.is_empty() {
        return None;
    }
    let has_solid_curve = detail.segments.iter().any(|seg| {
        matches!(
            seg.kind,
            ProjectedEdgeKind::Visible | ProjectedEdgeKind::Silhouette | ProjectedEdgeKind::Hidden
        )
    });
    Some(has_solid_curve)
}

/// Choose a circular detail crop anchored on actual projected parent geometry and verified to
/// retain non-empty curves through [`detail_view`].
fn select_detail_crop_on_parent(
    doc: &Session,
    parent_name: &str,
    parent_dir: StandardView,
    parent_breaks: &[BreakInterval],
    existing_detail_centers: &[[f64; 2]],
) -> Result<([f64; 2], f64), String> {
    let scene = doc.drawing_scene();
    if scene.is_empty() {
        return Err("no solid geometry to detail".to_owned());
    }
    let scene_refs: Vec<(&str, &cadio_model::Body)> = scene
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();
    let tol = Tolerance::default();
    let mut parent_proj = project_scene(&scene_refs, standard_projection_view(parent_dir), tol);
    if !parent_breaks.is_empty()
        && let Ok(broken) = apply_break_view(parent_name, &parent_proj, parent_breaks)
    {
        parent_proj = broken.projection;
    }
    if parent_proj.segments.is_empty() {
        return Err("parent orthographic view has no projected geometry to detail".to_owned());
    }

    let lo = parent_proj.bounds_min;
    let hi = parent_proj.bounds_max;
    let span_x = (hi[0] - lo[0]).max(1.0);
    let span_y = (hi[1] - lo[1]).max(1.0);
    let base_radius = (span_x.min(span_y) * 0.30).clamp(4.0, 28.0);

    let mut curved_candidates: Vec<([f64; 2], f64)> = Vec::new();
    let mut visible_vertices: Vec<[f64; 2]> = Vec::new();
    let mut visible_midpoints: Vec<[f64; 2]> = Vec::new();
    let mut other_points: Vec<[f64; 2]> = Vec::new();
    let mut seen_vertices: BTreeSet<(i64, i64)> = BTreeSet::new();

    for seg in &parent_proj.segments {
        let is_primary = matches!(
            seg.kind,
            ProjectedEdgeKind::Visible | ProjectedEdgeKind::Silhouette
        );
        match seg.curve {
            ProjectedCurve2D::Circle { center, radius } => {
                let r = radius.abs();
                if r <= base_radius * 0.85 {
                    let tight_r = (r * 1.45).clamp(4.0, base_radius);
                    if is_primary {
                        curved_candidates.push((center, tight_r));
                        curved_candidates.push((center, base_radius));
                    } else {
                        other_points.push(center);
                    }
                } else {
                    let rim = [center[0] + r, center[1]];
                    if is_primary {
                        curved_candidates.push((rim, base_radius));
                    } else {
                        other_points.push(rim);
                    }
                }
            }
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                ..
            } => {
                let r = radius.abs();
                let on_arc = [
                    center[0] + r * start_angle.cos(),
                    center[1] + r * start_angle.sin(),
                ];
                if is_primary {
                    if r <= base_radius * 0.85 {
                        curved_candidates.push((center, (r * 1.45).clamp(4.0, base_radius)));
                    }
                    curved_candidates.push((on_arc, base_radius));
                } else {
                    other_points.push(on_arc);
                }
            }
            ProjectedCurve2D::Line { start, end } => {
                if is_primary {
                    for pt in [start, end] {
                        let key = (
                            (pt[0] * 100.0).round() as i64,
                            (pt[1] * 100.0).round() as i64,
                        );
                        if seen_vertices.insert(key) {
                            visible_vertices.push(pt);
                        }
                    }
                    visible_midpoints.push([0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])]);
                } else {
                    other_points.push(start);
                    other_points.push([0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])]);
                }
            }
        }
    }

    // Order visible corners deterministically so upper-right corners come first on plain blocks.
    visible_vertices.sort_by(|a, b| {
        let sa = a[0] + a[1];
        let sb = b[0] + b[1];
        sb.total_cmp(&sa)
            .then_with(|| b[0].total_cmp(&a[0]))
            .then_with(|| b[1].total_cmp(&a[1]))
    });

    let mut candidates: Vec<([f64; 2], f64)> = curved_candidates;
    candidates.extend(visible_vertices.into_iter().map(|pt| (pt, base_radius)));
    candidates.extend(visible_midpoints.into_iter().map(|pt| (pt, base_radius)));
    candidates.extend(other_points.into_iter().map(|pt| (pt, base_radius)));
    let cover_radius = (0.5 * span_x.hypot(span_y) + 1.0).max(4.0);
    candidates.push(([0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])], cover_radius));

    let far_from_existing = |center: [f64; 2], radius: f64| -> bool {
        existing_detail_centers
            .iter()
            .all(|prev| (prev[0] - center[0]).hypot(prev[1] - center[1]) >= radius * 0.5)
    };

    // Pass 1: distinct anchor retaining solid (visible/silhouette/hidden) projected geometry.
    for &(center, radius) in &candidates {
        if !far_from_existing(center, radius) {
            continue;
        }
        if detail_crop_retains_geometry(&parent_proj, center, radius, tol) == Some(true) {
            return Ok((center, radius));
        }
    }
    // Pass 2: allow reusing an anchor region if all distinct anchors already have details.
    for &(center, radius) in &candidates {
        if detail_crop_retains_geometry(&parent_proj, center, radius, tol) == Some(true) {
            return Ok((center, radius));
        }
    }
    // Pass 3: accept any non-empty crop (e.g. centerline-only parent projection).
    for &(center, radius) in &candidates {
        if detail_crop_retains_geometry(&parent_proj, center, radius, tol).is_some() {
            return Ok((center, radius));
        }
    }
    Err("parent orthographic view has no projected geometry to detail".to_owned())
}

pub(super) fn add_standard_view(w: Window, sheet_name: &str, preset: &str) -> Result<(), String> {
    let params = w.read(|s| -> Result<Value, String> {
        let doc = s.session();
        let sheet = doc
            .drawing_sheet(sheet_name)
            .ok_or_else(|| format!("drawing sheet `{sheet_name}` not found"))?;
        let mut idx = 1usize;
        let view_name = loop {
            let candidate = if idx == 1 {
                preset.to_owned()
            } else {
                format!("{preset}_{idx}")
            };
            if !sheet.views.contains_key(&candidate) {
                break candidate;
            }
            idx += 1;
        };
        let sheet_size = sheet.size_mm();
        let sheet_scale = sheet.placement.scale;
        let (extents, center) = scene_extents_and_center(doc).unwrap_or(([40.0; 3], [0.0; 3]));
        let existing_boxes = existing_view_boxes_on_sheet(doc, sheet_name, extents);

        if preset == "detail" {
            let (parent_name, parent_dir, parent_breaks) = sheet
                .views
                .get("front")
                .and_then(|spec| match spec {
                    DrawingViewSpec::Orthographic { view, breaks, .. } => {
                        Some(("front".to_owned(), *view, breaks.clone()))
                    }
                    _ => None,
                })
                .or_else(|| {
                    sheet.views.iter().find_map(|(name, spec)| match spec {
                        DrawingViewSpec::Orthographic { view, breaks, .. } => {
                            Some((name.clone(), *view, breaks.clone()))
                        }
                        _ => None,
                    })
                })
                .ok_or_else(|| "add an orthographic view before adding a detail view".to_owned())?;
            let existing_detail_centers: Vec<[f64; 2]> = sheet
                .views
                .values()
                .filter_map(|v| match v {
                    DrawingViewSpec::Detail { parent, crop, .. } if parent == &parent_name => {
                        Some(crop.center_mm())
                    }
                    _ => None,
                })
                .collect();
            let (crop_center, crop_radius) = select_detail_crop_on_parent(
                doc,
                &parent_name,
                parent_dir,
                &parent_breaks,
                &existing_detail_centers,
            )?;
            let usable_w = (sheet_size[0] - 2.0 * SHEET_MARGIN_X).max(20.0);
            let usable_h = (sheet_size[1] - SHEET_MARGIN_BOTTOM - SHEET_MARGIN_TOP).max(20.0);
            let max_fit_scale =
                (usable_w / (2.0 * crop_radius)).min(usable_h / (2.0 * crop_radius)) * 0.50;
            let scale = (sheet_scale * 2.0).min(max_fit_scale).clamp(0.05, 10.0);
            let placed_d = 2.0 * crop_radius * scale;
            let origin = select_non_overlapping_view_origin(
                sheet_size,
                [placed_d, placed_d],
                &existing_boxes,
                SHEET_MARGIN_X,
                SHEET_MARGIN_BOTTOM,
                SHEET_MARGIN_TOP,
                SHEET_VIEW_GAP,
            );
            let detail_count = sheet
                .views
                .values()
                .filter(|v| matches!(v, DrawingViewSpec::Detail { .. }))
                .count();
            let letter = next_callout_letter(detail_count);
            return Ok(json!({
                "sheet": sheet_name,
                "view": view_name,
                "kind": "detail",
                "parent": parent_name,
                "crop_center_mm": crop_center,
                "crop_radius_mm": crop_radius,
                "origin_mm": origin,
                "scale": scale,
                "label": format!("DETAIL {letter}"),
            }));
        }

        let [vw, vh] = preset_projected_size(extents, preset);
        let usable_w = (sheet_size[0] - 2.0 * SHEET_MARGIN_X).max(20.0);
        let usable_h = (sheet_size[1] - SHEET_MARGIN_BOTTOM - SHEET_MARGIN_TOP).max(20.0);
        let max_fit_scale = (usable_w / vw).min(usable_h / vh) * 0.90;
        let scale = if sheet_scale <= max_fit_scale {
            sheet_scale.clamp(0.01, 100.0)
        } else {
            pick_standard_scale(max_fit_scale)
        };
        let placed_w = vw * scale;
        let placed_h = vh * scale;
        let origin = select_non_overlapping_view_origin(
            sheet_size,
            [placed_w, placed_h],
            &existing_boxes,
            SHEET_MARGIN_X,
            SHEET_MARGIN_BOTTOM,
            SHEET_MARGIN_TOP,
            SHEET_VIEW_GAP,
        );
        let params = match preset {
            "iso" => json!({
                "sheet": sheet_name,
                "view": view_name,
                "kind": "isometric",
                "origin_mm": origin,
                "scale": scale,
            }),
            "section" => {
                let section_count = sheet
                    .views
                    .values()
                    .filter(|v| matches!(v, DrawingViewSpec::Section { .. }))
                    .count();
                let letter = next_callout_letter(section_count);
                json!({
                    "sheet": sheet_name,
                    "view": view_name,
                    "kind": "section",
                    "plane_origin_mm": center,
                    "plane_normal_mm": [0.0, 1.0, 0.0],
                    "view_direction_mm": [0.0, -1.0, 0.0],
                    "up_mm": [0.0, 0.0, 1.0],
                    "origin_mm": origin,
                    "scale": scale,
                    "label": format!("SECTION {letter}-{letter}"),
                })
            }
            dir => json!({
                "sheet": sheet_name,
                "view": view_name,
                "kind": "orthographic",
                "direction": dir,
                "origin_mm": origin,
                "scale": scale,
            }),
        };
        Ok(params)
    })?;
    w.run("doc.add_drawing_view", params)
}

pub(super) fn add_auto_balloons(w: Window, sheet_name: &str) -> Result<(), String> {
    let payload = w.read(|s| -> Result<Value, String> {
        let doc = s.session();
        let sheet = doc
            .drawing_sheet(sheet_name)
            .ok_or_else(|| format!("drawing sheet `{sheet_name}` not found"))?;
        let view_name = ["iso", "front", "top", "right"]
            .into_iter()
            .find(|candidate| sheet.views.contains_key(*candidate))
            .map(str::to_owned)
            .or_else(|| sheet.views.keys().next().cloned())
            .ok_or_else(|| "add a drawing view before adding BOM balloons".to_owned())?;
        Ok(json!({
            "sheet": sheet_name,
            "view": view_name,
        }))
    })?;
    w.run("doc.add_drawing_balloons", payload)
}

fn project_pt_2d(dir: StandardView, p: cadio_model::Point3) -> [f64; 2] {
    use StandardView::*;
    match dir {
        Front => [p.x, p.z],
        Back => [-p.x, p.z],
        Top => [p.x, p.y],
        Bottom => [p.x, -p.y],
        Right => [p.y, p.z],
        Left => [-p.y, p.z],
    }
}

fn view_normal_3d(dir: StandardView) -> [f64; 3] {
    match dir {
        StandardView::Front => [0.0, -1.0, 0.0],
        StandardView::Back => [0.0, 1.0, 0.0],
        StandardView::Top => [0.0, 0.0, 1.0],
        StandardView::Bottom => [0.0, 0.0, -1.0],
        StandardView::Right => [1.0, 0.0, 0.0],
        StandardView::Left => [-1.0, 0.0, 0.0],
    }
}

fn projected_scene_bounds(doc: &Session, dir: StandardView) -> Option<([f64; 2], [f64; 2])> {
    let scene = doc.drawing_scene();
    if scene.is_empty() {
        return None;
    }
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for (_, body) in &scene {
        for v in &body.vertices {
            let p = project_pt_2d(dir, v.point);
            lo[0] = lo[0].min(p[0]);
            lo[1] = lo[1].min(p[1]);
            hi[0] = hi[0].max(p[0]);
            hi[1] = hi[1].max(p[1]);
        }
        for edge in &body.edges {
            if let Some(cadio_model::CurveDef::Circle { centre, radius, .. }) =
                body.curve(edge.curve)
            {
                let c = project_pt_2d(dir, *centre);
                let r = radius.abs();
                lo[0] = lo[0].min(c[0] - r);
                lo[1] = lo[1].min(c[1] - r);
                hi[0] = hi[0].max(c[0] + r);
                hi[1] = hi[1].max(c[1] + r);
            }
        }
    }
    (lo.iter().chain(hi.iter()).all(|v| v.is_finite())).then_some((lo, hi))
}

fn segment_already_dimensioned(
    annotations: &[cadio_model::drawing::DrawingAnnotation],
    a: [f64; 2],
    b: [f64; 2],
) -> bool {
    annotations.iter().any(|ann| match ann.geometry {
        AnnotationGeometry::Linear {
            start_mm, end_mm, ..
        } => {
            let same_dir = (start_mm[0] - a[0]).hypot(start_mm[1] - a[1]) <= 1e-3
                && (end_mm[0] - b[0]).hypot(end_mm[1] - b[1]) <= 1e-3;
            let rev_dir = (start_mm[0] - b[0]).hypot(start_mm[1] - b[1]) <= 1e-3
                && (end_mm[0] - a[0]).hypot(end_mm[1] - a[1]) <= 1e-3;
            same_dir || rev_dir
        }
        _ => false,
    })
}

fn circle_already_dimensioned(
    annotations: &[cadio_model::drawing::DrawingAnnotation],
    center: [f64; 2],
    radius: f64,
) -> bool {
    annotations.iter().any(|ann| match ann.geometry {
        AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            ..
        } => {
            (center_mm[0] - center[0]).hypot(center_mm[1] - center[1]) <= 1e-3
                && (radius_mm - radius.abs()).abs() <= 1e-2
        }
        _ => false,
    })
}

pub(super) fn add_auto_dimension(w: Window, sheet_name: &str) -> Result<(), String> {
    let payload = w.read(|s| -> Result<Value, String> {
        let doc = s.session();
        let sheet = doc
            .drawing_sheet(sheet_name)
            .ok_or_else(|| format!("drawing sheet `{sheet_name}` not found"))?;
        let mut ortho_views: Vec<(String, StandardView, f64)> = Vec::new();
        if let Some(DrawingViewSpec::Orthographic {
            view, placement, ..
        }) = sheet.views.get("front")
        {
            ortho_views.push(("front".to_owned(), *view, placement.scale));
        }
        for (name, spec) in &sheet.views {
            if name == "front" {
                continue;
            }
            if let DrawingViewSpec::Orthographic {
                view, placement, ..
            } = spec
            {
                ortho_views.push((name.clone(), *view, placement.scale));
            }
        }
        if ortho_views.is_empty() {
            return Err("add an orthographic view before adding dimensions".to_owned());
        }

        let annotated_targets: BTreeSet<(String, u64)> = sheet
            .annotations
            .values()
            .flatten()
            .filter_map(|ann| {
                let target = ann.associative.as_ref()?;
                Some((target.body.clone(), target.entity_id?.value()))
            })
            .collect();

        let scene = doc.drawing_scene();
        if scene.is_empty() {
            return Err("no solid geometry to dimension".to_owned());
        }

        // 1. Prefer an un-annotated full circular rim (bore / cylinder), placing its diameter
        //    on the orthographic view looking face-on to the circle axis whenever available,
        //    skipping duplicate top/bottom rims at the same projected center & radius, and
        //    resolving a collision-avoiding leader angle against existing dimensions & balloons.
        for (body_id, body) in &scene {
            for edge in &body.edges {
                let eid = edge.id.value();
                if annotated_targets.contains(&(body_id.clone(), eid)) {
                    continue;
                }
                if let Some(cadio_model::CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    span,
                    ..
                }) = body.curve(edge.curve)
                    && (span.abs() - std::f64::consts::TAU).abs() <= body.tolerance.angular()
                {
                    let (target_view, view_dir, view_scale) = ortho_views
                        .iter()
                        .max_by(|a, b| {
                            let na = view_normal_3d(a.1);
                            let nb = view_normal_3d(b.1);
                            let da = (normal.x * na[0] + normal.y * na[1] + normal.z * na[2]).abs();
                            let db = (normal.x * nb[0] + normal.y * nb[1] + normal.z * nb[2]).abs();
                            da.total_cmp(&db)
                        })
                        .cloned()
                        .unwrap_or_else(|| ortho_views[0].clone());
                    let existing_anns = sheet.annotations_of(&target_view);
                    let c2 = project_pt_2d(view_dir, *centre);
                    if circle_already_dimensioned(existing_anns, c2, *radius) {
                        continue;
                    }
                    let view_bounds =
                        projected_scene_bounds(doc, view_dir).unwrap_or(([-20.0; 2], [20.0; 2]));
                    let leader_angle = resolve_diameter_leader_angle(
                        c2,
                        radius.abs(),
                        view_bounds,
                        existing_anns,
                        view_scale,
                    );
                    return Ok(json!({
                        "sheet": sheet_name,
                        "view": target_view,
                        "kind": "diameter",
                        "body": body_id,
                        "entity_id": eid,
                        "center_mm": c2,
                        "leader_angle": leader_angle,
                    }));
                }
            }
        }

        // 2. Otherwise pick the best un-annotated, non-duplicate straight edge across orthographic
        //    views (preferring primary view + orthogonal orientation diversity) and compute a
        //    deterministic collision-avoiding outward dimension offset.
        struct LineCandidate {
            score: f64,
            view_name: String,
            view_dir: StandardView,
            view_scale: f64,
            body_id: String,
            eid: u64,
            a: [f64; 2],
            b: [f64; 2],
        }
        for (view_name, view_dir, view_scale) in &ortho_views {
            let existing_anns = sheet.annotations_of(view_name);
            let existing_view_targets: BTreeSet<(String, u64)> = existing_anns
                .iter()
                .filter_map(|ann| {
                    let target = ann.associative.as_ref()?;
                    Some((target.body.clone(), target.entity_id?.value()))
                })
                .collect();
            let has_horiz = existing_anns.iter().any(|ann| match ann.geometry {
                AnnotationGeometry::Linear {
                    start_mm, end_mm, ..
                } => (end_mm[0] - start_mm[0]).abs() >= (end_mm[1] - start_mm[1]).abs(),
                _ => false,
            });
            let has_vert = existing_anns.iter().any(|ann| match ann.geometry {
                AnnotationGeometry::Linear {
                    start_mm, end_mm, ..
                } => (end_mm[1] - start_mm[1]).abs() > (end_mm[0] - start_mm[0]).abs(),
                _ => false,
            });

            let mut best_line: Option<LineCandidate> = None;
            for (body_id, body) in &scene {
                for edge in &body.edges {
                    let eid = edge.id.value();
                    if existing_view_targets.contains(&(body_id.clone(), eid)) {
                        continue;
                    }
                    if let Some(cadio_model::CurveDef::Line {
                        origin,
                        direction,
                        length,
                    }) = body.curve(edge.curve)
                    {
                        let end = cadio_model::Point3::new(
                            origin.x + direction.x * *length,
                            origin.y + direction.y * *length,
                            origin.z + direction.z * *length,
                        );
                        let a = project_pt_2d(*view_dir, *origin);
                        let b = project_pt_2d(*view_dir, end);
                        let proj_len = (b[0] - a[0]).hypot(b[1] - a[1]);
                        if proj_len <= 0.1 || segment_already_dimensioned(existing_anns, a, b) {
                            continue;
                        }
                        let is_horiz = (b[0] - a[0]).abs() >= (b[1] - a[1]).abs();
                        let diversity_bonus = if (is_horiz && !has_horiz && has_vert)
                            || (!is_horiz && !has_vert && has_horiz)
                        {
                            1.35
                        } else {
                            1.0
                        };
                        let score = proj_len * diversity_bonus;
                        if best_line.as_ref().is_none_or(|best| score > best.score) {
                            best_line = Some(LineCandidate {
                                score,
                                view_name: view_name.clone(),
                                view_dir: *view_dir,
                                view_scale: *view_scale,
                                body_id: body_id.clone(),
                                eid,
                                a,
                                b,
                            });
                        }
                    }
                }
            }
            if let Some(LineCandidate {
                view_name,
                view_dir,
                view_scale,
                body_id,
                eid,
                a,
                b,
                ..
            }) = best_line
            {
                let view_bounds =
                    projected_scene_bounds(doc, view_dir).unwrap_or(([-20.0; 2], [20.0; 2]));
                let offset = resolve_linear_dimension_offset(
                    a,
                    b,
                    view_bounds,
                    sheet.annotations_of(&view_name),
                    view_scale,
                );
                return Ok(json!({
                    "sheet": sheet_name,
                    "view": view_name,
                    "kind": "linear",
                    "body": body_id,
                    "entity_id": eid,
                    "start_mm": a,
                    "end_mm": b,
                    "offset_mm": offset,
                }));
            }
        }
        Err("all visible edges on this view are already dimensioned".to_owned())
    })?;
    w.run("doc.add_drawing_annotation", payload)
}

pub(super) fn sheet_picker_popover(
    w: Window,
    sheets: &[String],
    active_sheet: Option<&str>,
    sheet_menu_open: Signal<bool>,
    sheet_popover: &PopoverParts,
) -> View {
    let t = w.colors();
    let mut menu = view()
        .flex()
        .flex_col()
        .w(px(164.))
        .py(px(3.))
        .bg(crate::theme::nsh::card)
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .pointer_events(PointerEvents::Auto);
    for name in sheets {
        let is_current = active_sheet == Some(name.as_str());
        let target = name.clone();
        let handle = format!("drawing:sheet:{name}");
        let params = json!({"open": true, "sheet": target, "reset": true});
        let run_params = params.clone();
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.{handle}"),
            name.clone(),
            move || {
                let _ = sheet_menu_open.try_set(false);
                w.run("ui.drawing_view", run_params.clone())
            },
        ));
        menu = menu.child(named(
            w,
            handle,
            Some("ui.drawing_view".to_owned()),
            Some(params),
            parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .h(px(24.))
                    .px(px(10.))
                    .cursor(Cursor::Pointer)
                    .bg(move || {
                        if is_current {
                            crate::theme::nsh::accent_soft()
                        } else {
                            AdaptiveColor::TRANSPARENT
                        }
                    })
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(
                        text(name.clone())
                            .truncate()
                            .text_size(px(t.text_caption))
                            .text_color(move || {
                                if is_current {
                                    crate::theme::nsh::accent_ink()
                                } else {
                                    crate::theme::nsh::foreground()
                                }
                            }),
                    ),
            ),
        ));
    }
    let quick_active = active_sheet.is_none();
    let quick_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.drawing:sheet:quick",
        "Quick 4-View",
        move || {
            let _ = sheet_menu_open.try_set(false);
            w.workbench_event(|s| {
                s.drawing_mut().set_quick_mode();
                Ok(())
            });
            Ok(())
        },
    ));
    let new_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.drawing:new_sheet",
        "New A3 Sheet",
        move || {
            let _ = sheet_menu_open.try_set(false);
            create_production_sheet(w)
        },
    ));
    menu = menu
        .child(
            view()
                .w_full()
                .h(px(1.))
                .my(px(2.))
                .bg(crate::theme::nsh::border),
        )
        .child(named(
            w,
            "drawing:sheet:quick".to_owned(),
            None,
            None,
            quick_parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(24.))
                    .px(px(10.))
                    .cursor(Cursor::Pointer)
                    .bg(move || {
                        if quick_active {
                            crate::theme::nsh::accent_soft()
                        } else {
                            AdaptiveColor::TRANSPARENT
                        }
                    })
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(
                        text("Quick 4-View")
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::dim),
                    ),
            ),
        ))
        .child(named(
            w,
            "drawing:new_sheet".to_owned(),
            None,
            None,
            new_parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(24.))
                    .px(px(10.))
                    .cursor(Cursor::Pointer)
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(
                        text("+ New A3 Sheet")
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::foreground),
                    ),
            ),
        ));
    pane(w, "drawing:sheet_popover", sheet_popover.bind_content(menu))
}

pub(super) fn add_view_popover(
    w: Window,
    sheet_name: &str,
    view_menu_open: Signal<bool>,
    view_popover: &PopoverParts,
) -> View {
    let t = w.colors();
    let mut menu = view()
        .flex()
        .flex_col()
        .w(px(140.))
        .py(px(3.))
        .bg(crate::theme::nsh::card)
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .pointer_events(PointerEvents::Auto);
    for (preset, label) in [
        ("front", "Front"),
        ("top", "Top"),
        ("right", "Right"),
        ("left", "Left"),
        ("iso", "Isometric"),
        ("section", "Section"),
        ("detail", "Detail"),
    ] {
        let target_sheet = sheet_name.to_owned();
        let handle = format!("drawing:add_view:{preset}");
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.{handle}"),
            format!("Add {label} view"),
            move || {
                let _ = view_menu_open.try_set(false);
                add_standard_view(w, &target_sheet, preset)
            },
        ));
        menu = menu.child(named(
            w,
            handle,
            None,
            None,
            parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(24.))
                    .px(px(10.))
                    .cursor(Cursor::Pointer)
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(
                        text(label)
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::foreground),
                    ),
            ),
        ));
    }
    let balloon_sheet = sheet_name.to_owned();
    let balloon_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.drawing:add_balloons",
        "Add BOM balloons",
        move || {
            let _ = view_menu_open.try_set(false);
            add_auto_balloons(w, &balloon_sheet)
        },
    ));
    menu = menu
        .child(
            view()
                .w_full()
                .h(px(1.))
                .my(px(2.))
                .bg(crate::theme::nsh::border),
        )
        .child(named(
            w,
            "drawing:add_balloons".to_owned(),
            None,
            None,
            balloon_parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(24.))
                    .px(px(10.))
                    .cursor(Cursor::Pointer)
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(
                        text("BOM Balloons")
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::foreground),
                    ),
            ),
        ));
    pane(
        w,
        "drawing:add_view_popover",
        view_popover.bind_content(menu),
    )
}
