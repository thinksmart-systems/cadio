//! Production sheet creation, view insertion, auto-dimensioning, and popover menus
//! for the Focus 2D Drawing toolbar.

use super::controls::{Window, named, pane};
use crate::session::Session;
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

pub(super) fn add_standard_view(w: Window, sheet_name: &str, preset: &str) -> Result<(), String> {
    let (view_name, origin, scale, center) = w.read(|s| {
        let doc = s.session();
        let sheet = doc.drawing_sheet(sheet_name);
        let existing_count = sheet.map_or(0, |sh| sh.views.len());
        let mut idx = 1usize;
        let view_name = loop {
            let candidate = if idx == 1 {
                preset.to_owned()
            } else {
                format!("{preset}_{idx}")
            };
            if sheet.is_none_or(|sh| !sh.views.contains_key(&candidate)) {
                break candidate;
            }
            idx += 1;
        };
        let sheet_size = sheet.map_or(A3_SIZE_MM, cadio_model::drawing::DrawingSheet::size_mm);
        let sheet_scale = sheet.map_or(1.0, |sh| sh.placement.scale);
        let (extents, center) = scene_extents_and_center(doc).unwrap_or(([40.0; 3], [0.0; 3]));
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
        let max_x = (sheet_size[0] - SHEET_MARGIN_X - placed_w).max(SHEET_MARGIN_X);
        let max_y = (sheet_size[1] - SHEET_MARGIN_TOP - placed_h).max(SHEET_MARGIN_BOTTOM);
        let col = (existing_count % 3) as f64;
        let row = ((existing_count / 3) % 2) as f64;
        let cell_x = SHEET_MARGIN_X + col * ((usable_w - placed_w).max(0.0) * 0.5);
        let cell_y = SHEET_MARGIN_BOTTOM + row * ((usable_h - placed_h).max(0.0));
        let origin = [
            cell_x.clamp(SHEET_MARGIN_X, max_x),
            cell_y.clamp(SHEET_MARGIN_BOTTOM, max_y),
        ];
        (view_name, origin, scale, center)
    });
    let params = match preset {
        "iso" => json!({
            "sheet": sheet_name,
            "view": view_name,
            "kind": "isometric",
            "origin_mm": origin,
            "scale": scale,
        }),
        "section" => json!({
            "sheet": sheet_name,
            "view": view_name,
            "kind": "section",
            "plane_origin_mm": center,
            "plane_normal_mm": [0.0, 1.0, 0.0],
            "view_direction_mm": [0.0, -1.0, 0.0],
            "up_mm": [0.0, 0.0, 1.0],
            "origin_mm": origin,
            "scale": scale,
            "label": "SECTION A-A",
        }),
        dir => json!({
            "sheet": sheet_name,
            "view": view_name,
            "kind": "orthographic",
            "direction": dir,
            "origin_mm": origin,
            "scale": scale,
        }),
    };
    w.run("doc.add_drawing_view", params)
}

fn project_pt_2d(dir: cadio_model::drawing::StandardView, p: cadio_model::Point3) -> [f64; 2] {
    use cadio_model::drawing::StandardView::*;
    match dir {
        Front => [p.x, p.z],
        Back => [-p.x, p.z],
        Top => [p.x, p.y],
        Bottom => [p.x, -p.y],
        Right => [p.y, p.z],
        Left => [-p.y, p.z],
    }
}

pub(super) fn add_auto_dimension(w: Window, sheet_name: &str) -> Result<(), String> {
    let payload = w.read(|s| -> Result<Value, String> {
        let doc = s.session();
        let sheet = doc
            .drawing_sheet(sheet_name)
            .ok_or_else(|| format!("drawing sheet `{sheet_name}` not found"))?;
        let (view_name, view_dir) = sheet
            .views
            .get("front")
            .and_then(|spec| match spec {
                cadio_model::drawing::DrawingViewSpec::Orthographic { view, .. } => {
                    Some(("front".to_owned(), *view))
                }
                _ => None,
            })
            .or_else(|| {
                sheet.views.iter().find_map(|(name, spec)| match spec {
                    cadio_model::drawing::DrawingViewSpec::Orthographic { view, .. } => {
                        Some((name.clone(), *view))
                    }
                    _ => None,
                })
            })
            .ok_or_else(|| "add an orthographic view before adding dimensions".to_owned())?;

        let existing: BTreeSet<(String, u64)> = sheet
            .annotations
            .get(&view_name)
            .into_iter()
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

        // Prefer an un-annotated full circular rim (bore / cylinder) first, then the longest
        // un-annotated straight edge visible in this orthographic view.
        for (body_id, body) in &scene {
            for edge in &body.edges {
                let eid = edge.id.value();
                if existing.contains(&(body_id.clone(), eid)) {
                    continue;
                }
                if let Some(cadio_model::CurveDef::Circle { centre, span, .. }) =
                    body.curve(edge.curve)
                    && (span.abs() - std::f64::consts::TAU).abs() <= body.tolerance.angular()
                {
                    let c2 = project_pt_2d(view_dir, *centre);
                    return Ok(json!({
                        "sheet": sheet_name,
                        "view": view_name,
                        "kind": "diameter",
                        "body": body_id,
                        "entity_id": eid,
                        "center_mm": c2,
                    }));
                }
            }
        }

        struct LineCandidate {
            proj_len: f64,
            body_id: String,
            eid: u64,
            a: [f64; 2],
            b: [f64; 2],
        }
        let mut best_line: Option<LineCandidate> = None;
        for (body_id, body) in &scene {
            for edge in &body.edges {
                let eid = edge.id.value();
                if existing.contains(&(body_id.clone(), eid)) {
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
                    let a = project_pt_2d(view_dir, *origin);
                    let b = project_pt_2d(view_dir, end);
                    let proj_len = (b[0] - a[0]).hypot(b[1] - a[1]);
                    if proj_len > 0.1
                        && best_line
                            .as_ref()
                            .is_none_or(|best| proj_len > best.proj_len)
                    {
                        best_line = Some(LineCandidate {
                            proj_len,
                            body_id: body_id.clone(),
                            eid,
                            a,
                            b,
                        });
                    }
                }
            }
        }
        let Some(LineCandidate {
            body_id, eid, a, b, ..
        }) = best_line
        else {
            return Err("all visible edges on this view are already dimensioned".to_owned());
        };
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy).max(1e-6);
        let nx = -dy / len;
        let ny = dx / len;
        let offset = [
            0.5 * (a[0] + b[0]) + nx * 12.0,
            0.5 * (a[1] + b[1]) + ny * 12.0,
        ];
        Ok(json!({
            "sheet": sheet_name,
            "view": view_name,
            "kind": "linear",
            "body": body_id,
            "entity_id": eid,
            "start_mm": a,
            "end_mm": b,
            "offset_mm": offset,
        }))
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
        ("section", "Section A-A"),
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
    pane(
        w,
        "drawing:add_view_popover",
        view_popover.bind_content(menu),
    )
}
