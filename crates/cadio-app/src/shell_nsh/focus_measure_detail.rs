//! Compact upward-anchored Swiss Physical Properties & Provenance micro-card toggled by
//! clicking the Bottom-Center `Live Measurement Strip` (`cadio.focus:measurement_detail_trigger`).
//!
//! Replaces the bulky Pro `metrics::body_card` Inspector section in Focus Mode with on-demand
//! Volume, Surface Area, Faces/Edges/Vertices, Centroid, Inertia (Ixx, Iyy, Izz), and Source File:Line
//! provenance right above the live measurement readout.

use cadio_viewer::PickKind;
use nsh_core::{
    PointerEvents,
    element::{KeyOptions, on_key_with},
    keymap::When,
    prelude::*,
};
use nsh_ui_sdk::{
    ButtonPartsConfig, PopoverParts, PopoverPartsConfig, use_button_parts, use_popover_parts,
};
use serde_json::json;

use super::{
    controls::{Window, named, pane},
    state::Workbench,
};

const CARD_WIDTH: f32 = 380.0;

#[derive(Clone, PartialEq)]
struct SourceProvenanceInfo {
    label: String,
    jump_target: Option<(String, u32)>,
}

#[derive(Clone, PartialEq)]
pub(super) struct MeasureDetailSnapshot {
    selection_key: String,
    title: String,
    scope_badge: String,
    unit: &'static str,
    faces: usize,
    edges: usize,
    vertices: usize,
    volume: Option<f64>,
    area: Option<f64>,
    centroid: Option<[f64; 3]>,
    inertia: Option<[f64; 3]>,
    material: Option<String>,
    provenance: SourceProvenanceInfo,
    vp_w: f32,
    vp_h: f32,
    dark: bool,
}

fn format_grouped(value: f64) -> String {
    let mut s = format!("{value:.2}");
    let sign = s.starts_with('-');
    let body = if sign { &s[1..] } else { &s[..] };
    if let Some(dot) = body.find('.') {
        let mut idx = dot;
        let mut out = body.to_owned();
        while idx > 3 {
            idx -= 3;
            out.insert(idx, ',');
        }
        s = if sign { format!("-{out}") } else { out };
    }
    s
}

fn format_vec3(values: [f64; 3]) -> String {
    let clean = |v: f64| if v.abs() < 5e-3 { 0.0 } else { v };
    values.map(|v| format!("{:.2}", clean(v))).join(", ")
}

fn conflicting_overlay_open(wb: &Workbench) -> bool {
    !wb.focus_mode()
        || wb.start
        || wb.sketch_open()
        || wb.drawing().is_open()
        || wb.previewed_task().is_some()
        || wb.gizmo().direct.drag.is_some()
        || wb.palette
        || wb.switcher
        || wb.picker
        || wb.share_open
        || wb.ribbon_menu.is_some()
        || wb.quit_dialog
        || wb.closing_tab().is_some()
        || wb.menu.is_some()
        || wb.agent_bar_expanded()
        || wb.focus_parts_open()
        || wb.focus_history_open()
        || wb.focus_parameters_open()
}

/// Whether the current Focus selection supports expanding the Physical Properties micro-card.
pub(super) fn detail_available(wb: &Workbench) -> bool {
    collect_detail_snapshot(wb).is_some()
}

fn collect_detail_snapshot(wb: &Workbench) -> Option<MeasureDetailSnapshot> {
    if conflicting_overlay_open(wb) {
        return None;
    }
    let session = wb.session();
    let picks = session.view().selection().picks();
    if picks.is_empty() {
        return None;
    }
    let all_faces = picks.iter().all(|p| p.kind == PickKind::Face);
    let all_bodies = picks.iter().all(|p| p.kind == PickKind::Entity);
    if !all_faces && !all_bodies {
        return None;
    }
    let ids = session.selected_feature_ids();
    if ids.is_empty() {
        return None;
    }
    let unit = session.unit().as_str();
    let vp = session.view().viewport();

    if let [id] = ids.as_slice() {
        let feature = session.document_feature(id)?;
        feature.body.as_ref()?;
        let title = super::adaptive_rail::short_body_name(&feature.name, id);
        let scope_badge = if all_faces {
            if picks.len() == 1 {
                format!("Face #{}", picks[0].index)
            } else {
                format!("{} faces", picks.len())
            }
        } else {
            "Body".to_owned()
        };
        let moments = session.feature_moments(feature);
        let centroid = moments.map(|(c, _)| c);
        let inertia = moments.map(|(_, i)| [i[0][0], i[1][1], i[2][2]]);
        let material = session
            .entity_materials()
            .get(id)
            .cloned()
            .or_else(|| Some(session.view().material_name().to_owned()));
        let provenance =
            if let Some(loc) = super::state::pin::resolve_source_location_for_entity(session, id) {
                let label = format!("{}:{}", loc.file, loc.line);
                SourceProvenanceInfo {
                    label,
                    jump_target: Some((loc.file, loc.line)),
                }
            } else if let Some(recipe) = feature.recipe.as_ref() {
                SourceProvenanceInfo {
                    label: format!("kernel · {}", recipe.command),
                    jump_target: None,
                }
            } else {
                SourceProvenanceInfo {
                    label: "kernel".to_owned(),
                    jump_target: None,
                }
            };
        return Some(MeasureDetailSnapshot {
            selection_key: format!("{}:{id}", if all_faces { "f" } else { "b" }),
            title,
            scope_badge,
            unit,
            faces: feature.face_count().unwrap_or_default(),
            edges: feature.edge_count().unwrap_or_default(),
            vertices: feature.vertex_count().unwrap_or_default(),
            volume: session.feature_volume(feature).or_else(|| feature.volume()),
            area: session.feature_area(feature).or_else(|| feature.area()),
            centroid,
            inertia,
            material,
            provenance,
            vp_w: vp.width.round(),
            vp_h: vp.height.round(),
            dark: wb.dark,
        });
    }

    // Multi-body aggregate summary.
    let valid_features: Vec<_> = ids
        .iter()
        .filter_map(|id| {
            session
                .document_feature(id)
                .filter(|f| !f.suppressed && f.body.is_some())
        })
        .collect();
    if valid_features.is_empty() {
        return None;
    }
    let count = valid_features.len();
    let faces = valid_features
        .iter()
        .map(|f| f.face_count().unwrap_or_default())
        .sum();
    let edges = valid_features
        .iter()
        .map(|f| f.edge_count().unwrap_or_default())
        .sum();
    let vertices = valid_features
        .iter()
        .map(|f| f.vertex_count().unwrap_or_default())
        .sum();
    let volume = aggregate_optional_sum(
        valid_features
            .iter()
            .map(|f| session.feature_volume(f).or_else(|| f.volume())),
    );
    let area = aggregate_optional_sum(
        valid_features
            .iter()
            .map(|f| session.feature_area(f).or_else(|| f.area())),
    );
    let doc_name = super::controls::display_document_name(session);
    Some(MeasureDetailSnapshot {
        selection_key: format!("multi:{}", ids.join(",")),
        title: format!("{count} bodies"),
        scope_badge: "Selection".to_owned(),
        unit,
        faces,
        edges,
        vertices,
        volume,
        area,
        centroid: None,
        inertia: None,
        material: None,
        provenance: SourceProvenanceInfo {
            label: format!("{doc_name} · {count} features"),
            jump_target: None,
        },
        vp_w: vp.width.round(),
        vp_h: vp.height.round(),
        dark: wb.dark,
    })
}

/// Register the `cadio.focus:measurement_detail` controller and lifecycle auto-close effect.
pub(super) fn use_detail_popover(w: Window, open: Signal<bool>) -> PopoverParts {
    let target_key: Signal<Option<String>> = signal(None);

    effect(move || {
        w.changed.get();
        if open.get_untracked() {
            let expected = target_key.get_untracked();
            let should_close = w.read(|s| {
                let current = collect_detail_snapshot(s).map(|d| d.selection_key);
                current.is_none() || current != expected || s.status == "ui.escape"
            });
            if should_close {
                let _ = open.try_set(false);
                let _ = target_key.try_set(None);
            }
        }
    });

    use_popover_parts(
        PopoverPartsConfig::new(
            "cadio.focus:measurement_detail",
            "Physical properties",
            move || open.try_get().unwrap_or(false),
            move |next| {
                if next {
                    let current = w.read(|s| collect_detail_snapshot(s).map(|d| d.selection_key));
                    let Some(key) = current else {
                        let _ = open.try_set(false);
                        let _ = target_key.try_set(None);
                        return Err("measurement detail unavailable".to_owned());
                    };
                    let _ = target_key.try_set(Some(key));
                    w.workbench_event(|s| {
                        if s.status == "ui.escape" {
                            s.status.clear();
                        }
                        Ok(())
                    });
                } else {
                    let _ = target_key.try_set(None);
                }
                if open.try_set(next) {
                    Ok(())
                } else {
                    Err("measurement detail signal disposed".to_owned())
                }
            },
        )
        .close_on_escape(true)
        .close_on_outside_click(true)
        .disabled_fn(move || !w.read(detail_available)),
    )
}

pub(super) fn backdrop_overlay(
    w: Window,
    open: Signal<bool>,
    popover: PopoverParts,
) -> impl IntoElement {
    dynamic(move || {
        w.changed.get();
        if !open.get() || !w.read(detail_available) {
            return view().pointer_events(PointerEvents::None);
        }
        pane(
            w,
            "focus:measure_detail:backdrop",
            popover.bind_backdrop(
                view()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w_full()
                    .h_full()
                    .z_index(27)
                    .pointer_events(PointerEvents::Auto),
            ),
        )
    })
}

fn topo_cell(t: &crate::theme::Tokens, label: &'static str, value: usize, first: bool) -> View {
    let mut cell = view()
        .flex()
        .flex_col()
        .justify_center()
        .flex_1()
        .min_w_0()
        .h(px(34.))
        .px(px(10.))
        .border_color(crate::theme::nsh::border);
    if !first {
        cell = cell.border_l(px(1.));
    }
    cell.child(
        text(label)
            .text_size(px(t.text_micro))
            .text_color(crate::theme::nsh::muted_foreground),
    )
    .child(
        text(value.to_string())
            .font_family("monospace")
            .tabular_nums()
            .text_size(px(t.text_ui))
            .font_weight(FontWeight::MEDIUM)
            .text_color(crate::theme::nsh::foreground),
    )
}

fn kv_row(t: &crate::theme::Tokens, key: &'static str, value: String) -> View {
    view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .w_full()
        .h(px(22.))
        .px(px(10.))
        .child(
            text(key)
                .flex_shrink_0()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        )
        .child(
            text(value)
                .truncate()
                .min_w_0()
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
        )
}

pub(super) fn detail_card(
    w: Window,
    open: Signal<bool>,
    popover: PopoverParts,
) -> impl IntoElement {
    let snapshot = computed(move || {
        w.changed.get();
        if !open.get() {
            return None;
        }
        w.read(collect_detail_snapshot)
    });

    dynamic(move || {
        let Some(snap) = snapshot.get() else {
            return view().pointer_events(PointerEvents::None);
        };
        let t = w.colors();

        // Escape dismisses ONLY the physical properties micro-card while preserving selection.
        on_key_with(
            "escape",
            KeyOptions {
                when: When::Always,
                ..Default::default()
            },
            move |_| {
                if open.get_untracked() && w.read(detail_available) {
                    let _ = open.try_set(false);
                }
            },
        );

        let card_w = if snap.vp_w > 64.0 {
            CARD_WIDTH.min((snap.vp_w - 24.0).max(240.0))
        } else {
            CARD_WIDTH
        };
        let max_h = if snap.vp_h > 140.0 {
            (snap.vp_h - 120.0).clamp(140.0, 290.0)
        } else {
            240.0
        };

        let close_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.focus:measure_detail:close",
            "Close physical properties",
            move || {
                let _ = open.try_set(false);
                Ok(())
            },
        ));
        let close_btn = named(
            w,
            "focus:measure_detail:close".to_owned(),
            None,
            None,
            close_parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .w(px(18.))
                    .h(px(18.))
                    .flex_shrink_0()
                    .cursor(Cursor::Pointer)
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(super::focus::focus_icon(
                        crate::icons::FocusIcon::Close,
                        t.dim,
                        11.,
                    )),
            ),
        );

        let header = view()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        text(snap.title.clone())
                            .truncate()
                            .min_w_0()
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(
                        text(snap.scope_badge.clone())
                            .flex_shrink_0()
                            .font_family("monospace")
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::muted_foreground),
                    ),
            )
            .child(close_btn);

        let topo_row = view()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(topo_cell(&t, "Faces", snap.faces, true))
            .child(topo_cell(&t, "Edges", snap.edges, false))
            .child(topo_cell(&t, "Vertices", snap.vertices, false));

        let mut rows = view().flex().flex_col().py(px(4.)).w_full();
        if let Some(vol) = snap.volume {
            rows = rows.child(kv_row(
                &t,
                "Volume",
                format!("{} {}³", format_grouped(vol), snap.unit),
            ));
        }
        if let Some(area) = snap.area {
            rows = rows.child(kv_row(
                &t,
                "Surface area",
                format!("{} {}²", format_grouped(area), snap.unit),
            ));
        }
        if let Some(c) = snap.centroid {
            rows = rows.child(kv_row(
                &t,
                "Centroid",
                format!("({}) {}", format_vec3(c), snap.unit),
            ));
        }
        if let Some(inertia) = snap.inertia {
            rows = rows.child(kv_row(&t, "Inertia (Ixx, Iyy, Izz)", format_vec3(inertia)));
        }
        if let Some(mat) = snap.material.as_ref() {
            rows = rows.child(kv_row(&t, "Material", mat.clone()));
        }

        let provenance_row = if let Some((file, line)) = snap.provenance.jump_target.clone() {
            let jump_params = json!({"line": line});
            let run_params = jump_params.clone();
            let jump_parts = use_button_parts(ButtonPartsConfig::new(
                "cadio.focus:measure_detail:source",
                format!("Jump to {}", snap.provenance.label),
                move || {
                    let _ = open.try_set(false);
                    w.workbench_event(|s| {
                        s.reveal_design_line(&file, line as usize);
                        Ok(())
                    });
                    w.run("ui.jump_source_line", run_params.clone())
                },
            ));
            named(
                w,
                "focus:measure_detail:source".to_owned(),
                Some("ui.jump_source_line".to_owned()),
                Some(jump_params),
                jump_parts.bind_trigger(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .w_full()
                        .h(px(24.))
                        .px(px(10.))
                        .border_t(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .cursor(Cursor::Pointer)
                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                        .child(
                            text("Source")
                                .flex_shrink_0()
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::dim),
                        )
                        .child(
                            text(snap.provenance.label.clone())
                                .truncate()
                                .min_w_0()
                                .font_family("monospace")
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::accent_ink),
                        ),
                ),
            )
        } else {
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .w_full()
                .h(px(24.))
                .px(px(10.))
                .border_t(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    text("Source")
                        .flex_shrink_0()
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::dim),
                )
                .child(
                    text(snap.provenance.label.clone())
                        .truncate()
                        .min_w_0()
                        .font_family("monospace")
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::muted_foreground),
                )
        };

        let card = view()
            .flex()
            .flex_col()
            .w(px(card_w))
            .max_h(px(max_h))
            .overflow_hidden()
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::card)
            .pointer_events(PointerEvents::Auto)
            .child(header)
            .child(
                scroll()
                    .max_h(px((max_h - 32.0).max(96.0)))
                    .min_h(px(0.))
                    .child(
                        view()
                            .flex()
                            .flex_col()
                            .w_full()
                            .child(topo_row)
                            .child(rows)
                            .child(provenance_row),
                    ),
            );

        pane(w, "focus:measure_detail_card", popover.bind_content(card))
    })
}

/// Sums optional per-body measurements, returning `None` if any constituent measurement is
/// unavailable (e.g., sheet bodies in a multi-body selection) or if the aggregate is non-positive.
fn aggregate_optional_sum(values: impl IntoIterator<Item = Option<f64>>) -> Option<f64> {
    let mut has_any = false;
    let mut total = 0.0_f64;
    for value in values {
        let v = value?;
        has_any = true;
        total += v;
    }
    (has_any && total > 0.0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::aggregate_optional_sum;

    #[test]
    fn aggregate_optional_sum_invalidates_when_any_constituent_is_unavailable() {
        assert_eq!(aggregate_optional_sum([Some(12.5), Some(7.5)]), Some(20.0));
        assert_eq!(aggregate_optional_sum([Some(12.5), None]), None);
        assert_eq!(aggregate_optional_sum([None, Some(7.5)]), None);
        assert_eq!(aggregate_optional_sum([Some(0.0), Some(0.0)]), None);
        assert_eq!(aggregate_optional_sum(std::iter::empty()), None);
    }
}
