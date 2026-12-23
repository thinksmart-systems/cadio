//! Ribbon, inspector and contextual controls share the active document and the command registry.
pub(super) mod advanced;
mod rebinds;
use super::controls::{Window, button, pane, ribbon::glyph};
use crate::icons::{CadioIcon, ribbon_tile_icon};
use nsh_core::prelude::*;
use serde_json::json;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Menu {
    Tree(String),
    Viewport { x: f32, y: f32 },
}

pub(super) fn context(w: Window) -> View {
    let showing = computed(move || {
        w.changed.get();
        w.read(|s| s.menu.clone())
    });
    let ctx_menu = nsh_ui_sdk::use_context_menu_parts(
        nsh_ui_sdk::ContextMenuPartsConfig::new(
            "cadio.context:menu",
            "Context menu",
            move || w.read(|s| s.menu.is_some()),
            move |open| {
                if !open {
                    w.workbench_event(|s| {
                        s.menu = None;
                        Ok(())
                    });
                }
            },
        )
        .close_on_escape(true)
        .close_on_outside_click(true),
    );
    view()
        .child(dynamic(move || {
            let Some(menu) = showing.get() else {
                return view();
            };
            let (target, x, y, name) = match &menu {
                Menu::Tree(id) => (Some(id.clone()), 4., 4., "tree:menu"),
                Menu::Viewport { x, y } => (
                    w.read(|s| s.session().selected_feature_id().map(str::to_owned)),
                    *x,
                    *y,
                    "viewport:menu",
                ),
            };
            let (vw, vh) = w.read(|s| {
                let v = s.session().view().viewport();
                (v.width, v.height)
            });
            let pos = nsh_ui_sdk::clamp_context_menu_position(
                f64::from(x),
                f64::from(y),
                145.0,
                150.0,
                f64::from(vw),
                f64::from(vh),
                0.0,
            );
            let mut items = view()
                .flex()
                .flex_col()
                .w(px(145.))
                .bg(crate::theme::nsh::card)
                .p(px(5.));
            if let Some(id) = target {
                if w.read(|s| s.session().sketch_edit_data(&id).is_ok()) {
                    items = items.child(button(
                        w,
                        "menu:edit_sketch",
                        "Edit sketch",
                        "sketch.edit",
                        json!({"id":id}),
                    ));
                }
                items = items
                    .child(button(
                        w,
                        "menu:select",
                        "Select",
                        "select.entity",
                        json!({"entity":id}),
                    ))
                    .child(button(
                        w,
                        "menu:fit_feature",
                        "Fit feature",
                        "view.zoom_feature",
                        json!({"id":id}),
                    ))
                    .child(button(
                        w,
                        "menu:isolate",
                        "Isolate",
                        "ui.isolate",
                        json!({"id":id}),
                    ));
            }
            items = items
                .child(button(
                    w,
                    "menu:show_all",
                    "Show all",
                    "ui.unisolate",
                    json!({}),
                ))
                .child(button(w, "menu:fit", "Fit all", "view.fit", json!({})));
            pane(w, name, ctx_menu.bind_menu(items))
                .absolute()
                .left(px(pos.x as f32))
                .top(px(pos.y as f32))
        }))
        .absolute()
        .left(px(0.))
        .top(px(0.))
}

pub(super) fn header(w: Window) -> View {
    let t = w.colors();
    let title = computed(move || {
        w.changed.get();
        w.read(|s| {
            if s.provenance_collapsed {
                return String::new();
            }
            if let Some(f) = s
                .session()
                .selected_feature_id()
                .and_then(|id| s.session().document_feature(id))
            {
                f.recipe.as_ref().map_or_else(
                    || "Fixture geometry".to_owned(),
                    |r| format!("{}  ·  {}", f.id, r.command),
                )
            } else {
                format!(
                    "Document source  ·  {}",
                    s.session().path().unwrap_or("unsaved document")
                )
            }
        })
    });
    view()
        .flex()
        .flex_col()
        .gap(px(3.))
        .pt(px(4.))
        .border_t(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(button(
            w,
            "properties:provenance",
            "Provenance",
            "ui.provenance_toggle",
            json!({}),
        ))
        .child(
            text(move || title.get())
                .text_color(crate::theme::nsh::dim)
                .text_size(px(t.text_caption)),
        )
        .child(rebinds::panel(w))
}

pub(super) fn refusal_card(w: Window) -> impl IntoElement {
    let card = computed(move || {
        w.changed.get();
        w.read(|s| s.refusal_card().cloned())
    });
    dynamic(move || {
        let Some(card) = card.get() else {
            return view();
        };
        let t = w.colors();
        let message = format!(
            "{}  ·  {} — {}",
            card.command,
            card.reason,
            card.recovery_hint()
        );
        let mut row = view()
            .flex()
            .flex_row()
            .w_full()
            .h(px(32.))
            .flex_shrink_0()
            .overflow_hidden()
            .gap(px(8.))
            .px(px(12.))
            .items_center()
            .bg(crate::theme::nsh::card)
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(super::controls::ui::status_badge(
                w,
                "Refused",
                super::controls::ui::BadgeVariant::Accent,
            ))
            .child(
                view()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .items_center()
                    .tooltip(super::controls::tooltip_text(t, message.clone()))
                    .child(
                        text(message)
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .tabular_nums()
                            .text_size(px(t.text_body))
                            .text_color(crate::theme::nsh::warning),
                    ),
            );
        if w.read(|s| card.locate_target(s.session()).is_some()) {
            row = row.child(super::controls::ui::command_button(
                w,
                "outcome:refusal:locate",
                "Locate",
                "ui.refusal_recover",
                json!({"action":"locate"}),
                super::controls::ui::ButtonVariant::Outline,
            ));
        }
        if card.can_reduce_50() {
            row = row.child(super::controls::ui::command_button(
                w,
                "outcome:refusal:reduce_50",
                "Halve dimension",
                "ui.refusal_recover",
                json!({"action":"reduce_50"}),
                super::controls::ui::ButtonVariant::Outline,
            ));
        }
        let has_task_params = (card.command.starts_with("doc.")
            || card.command.starts_with("sketch."))
            && w.read(|s| {
                !crate::session::params::task_fields(&s.registry, &card.command, &card.params)
                    .is_empty()
            });
        if has_task_params {
            row = row.child(super::controls::ui::command_button(
                w,
                "outcome:refusal:open_task",
                "Edit parameters",
                "ui.task",
                json!({"command":card.command,"params":card.params}),
                super::controls::ui::ButtonVariant::Outline,
            ));
        }
        row = row.child(super::controls::ui::command_button(
            w,
            "outcome:refusal:dismiss",
            "Dismiss",
            "ui.dismiss_refusal",
            json!({}),
            super::controls::ui::ButtonVariant::Quiet,
        ));
        pane(w, "outcome:refusal_card", row)
    })
}

pub(super) fn history(w: Window) -> impl IntoElement {
    let state = computed(move || {
        w.command_context.get();
        w.read(|s| {
            let doc = s.session();
            let instances = doc.custom_features();
            let mut items = Vec::new();
            for (raw_idx, f) in doc.features().iter().enumerate() {
                let entity = cadio_viewer::EntityId::new(&f.id);
                let picked = doc
                    .view()
                    .selection()
                    .picks()
                    .iter()
                    .any(|pick| pick.entity == entity);
                if let Some(owner) = instances
                    .iter()
                    .find(|inst| inst.member_records.iter().any(|m| m == &f.id))
                {
                    let last_member_idx = doc
                        .features()
                        .iter()
                        .rposition(|cand| owner.member_records.iter().any(|m| m == &cand.id));
                    if last_member_idx != Some(raw_idx) {
                        continue;
                    }
                    let any_picked = doc.view().selection().picks().iter().any(|pick| {
                        owner
                            .member_records
                            .iter()
                            .any(|m| cadio_viewer::EntityId::new(m) == pick.entity)
                    });
                    items.push((
                        raw_idx,
                        f.id.clone(),
                        owner.display_name.clone(),
                        owner.id.clone(),
                        CadioIcon::DisplayLayers,
                        any_picked,
                        None,
                        false,
                    ));
                } else {
                    let icon = f.recipe.as_ref().map_or(CadioIcon::ExtrudeBody, |r| {
                        ribbon_tile_icon(&r.command, &r.params)
                    });
                    items.push((
                        raw_idx,
                        f.id.clone(),
                        f.name.clone(),
                        f.id.clone(),
                        icon,
                        picked,
                        super::state::studio::bore_face(f),
                        picked && s.bore_selected(),
                    ));
                }
            }
            (doc.rollback(), doc.features().len(), items)
        })
    });
    let dark = computed(move || {
        w.changed.get();
        w.read(|s| s.dark)
    });
    let window_offset = signal(None::<usize>);
    dynamic(move || {
        let t = crate::theme::tokens(dark.get());
        let (at, total_raw, features) = state.get();
        let logical_at = features.iter().filter(|item| item.0 < at).count();
        let item = |id: &str, label: &str, command: &str, params| {
            button(w, format!("history:{id}"), label, command, params)
        };
        let rollback_marker = || {
            view()
                .flex()
                .flex_col()
                .items_center()
                .h(px(t.history_chip_height))
                .w(px(6.))
                .flex_shrink_0()
                .child(
                    view()
                        .w(px(6.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(crate::theme::nsh::accent),
                )
                .child(
                    view()
                        .w(px(2.))
                        .flex_1()
                        .rounded_full()
                        .bg(crate::theme::nsh::accent),
                )
        };
        let mut chips = view().flex().flex_row().items_center().gap(px(4.));
        if features.is_empty() {
            chips = chips.child(
                text("No features yet — Add body builds the first one")
                    .text_size(px(t.text_body))
                    .text_color(crate::theme::nsh::muted_foreground),
            );
        }
        if at == 0 {
            chips = chips.child(rollback_marker());
        }
        let chip_label_for = |name: &str| -> String {
            name.rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(name)
                .to_owned()
        };
        // For large assemblies (>40 features), coalesce consecutive identical chip labels
        // on the same side of the rollback marker and window around the active focus so
        // the timeline stays legible and responsive without repeating hundreds of chips.
        struct HistoryChip<'a> {
            raw_idx: usize,
            id: &'a str,
            name: &'a str,
            label: String,
            count: usize,
            icon: CadioIcon,
            selected: bool,
            bore: Option<usize>,
            bore_active: bool,
            rolled_back: bool,
            ends_at_rollback: bool,
        }
        let coalesce = features.len() > 40;
        let mut entries: Vec<HistoryChip<'_>> = Vec::with_capacity(features.len().min(64));
        for (raw_idx, id, name, _badge, icon, selected, bore, bore_active) in features.iter() {
            let i = *raw_idx;
            let rolled_back = i >= at;
            let label = chip_label_for(name);
            let ends_at_rollback = i + 1 == at;
            let can_merge = coalesce
                && !*selected
                && bore.is_none()
                && !*bore_active
                && entries.last().is_some_and(|prev| {
                    !prev.selected
                        && prev.bore.is_none()
                        && !prev.bore_active
                        && prev.rolled_back == rolled_back
                        && !prev.ends_at_rollback
                        && prev.label == label
                });
            if can_merge {
                if let Some(prev) = entries.last_mut() {
                    prev.raw_idx = i;
                    prev.id = id.as_str();
                    prev.name = name.as_str();
                    prev.count += 1;
                    prev.ends_at_rollback = ends_at_rollback;
                }
            } else {
                entries.push(HistoryChip {
                    raw_idx: i,
                    id: id.as_str(),
                    name: name.as_str(),
                    label,
                    count: 1,
                    icon: *icon,
                    selected: *selected,
                    bore: *bore,
                    bore_active: *bore_active,
                    rolled_back,
                    ends_at_rollback,
                });
            }
        }
        const MAX_VISIBLE_CHIPS: usize = 60;
        let max_start = entries.len().saturating_sub(MAX_VISIBLE_CHIPS);
        let (window_start, window_end) = if entries.len() > MAX_VISIBLE_CHIPS {
            let focus = entries
                .iter()
                .position(|e| e.selected)
                .or_else(|| entries.iter().position(|e| e.ends_at_rollback))
                .unwrap_or_else(|| entries.len().saturating_sub(1));
            let half = MAX_VISIBLE_CHIPS / 2;
            let default_start = focus.saturating_sub(half).min(max_start);
            let start = window_offset
                .get()
                .map(|s| s.min(max_start))
                .unwrap_or(default_start);
            (start, start + MAX_VISIBLE_CHIPS)
        } else {
            (0, entries.len())
        };
        let overflow_pill = |id: &str, count: usize, title: &str, target_start: usize| {
            super::controls::local_button(
                w,
                &format!("history:window:{id}"),
                &format!("+{count} {title}"),
                move || {
                    window_offset.set(Some(target_start));
                },
            )
            .flex_shrink_0()
            .h(px(t.history_chip_height))
        };
        if window_start > 0 {
            let omitted: usize = entries[..window_start].iter().map(|e| e.count).sum();
            let prev_start = window_start.saturating_sub(MAX_VISIBLE_CHIPS / 2);
            chips = chips.child(overflow_pill("earlier", omitted, "earlier", prev_start));
        }
        for entry in &entries[window_start..window_end] {
            let i = entry.raw_idx;
            let picked = entry.selected && !entry.bore_active;
            let rolled_back = entry.rolled_back;
            let chip_label = if entry.count > 1 {
                format!("{} ×{}", entry.label, entry.count)
            } else {
                entry.label.clone()
            };
            type TokenColor = fn() -> AdaptiveColor;
            let (background, ink): (TokenColor, TokenColor) = if rolled_back {
                (
                    crate::theme::nsh::muted,
                    crate::theme::nsh::muted_foreground,
                )
            } else if picked {
                (
                    crate::theme::nsh::accent_soft,
                    crate::theme::nsh::accent_ink,
                )
            } else {
                (
                    crate::theme::nsh::secondary,
                    crate::theme::nsh::secondary_foreground,
                )
            };
            let body = view()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .gap(px(4.))
                .h(px(t.history_chip_height))
                .min_w(px(t.history_chip_min))
                .max_w(px(t.history_chip_max))
                .overflow_hidden()
                .px(px(8.))
                .rounded(px(t.radius_control))
                .bg(background)
                .hover(move |v| v.bg(crate::theme::nsh::pressed))
                .child(glyph(&t, entry.icon, picked, 13.))
                .child(
                    text(chip_label)
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_color(ink)
                        .text_size(px(t.text_caption)),
                );
            chips = chips.child(super::parameters::feature_button(
                w,
                entry.id,
                Some(i + 1),
                entry.name.to_owned(),
                body,
            ));
            if let Some(face) = entry.bore.filter(|_| !rolled_back) {
                let bore_active = entry.bore_active;
                chips = chips
                    .child(view().w(px(12.)).h(px(1.)).bg(crate::theme::nsh::border))
                    .child(
                        button(
                            w,
                            format!("operation:bore:{}", entry.id),
                            "Bore",
                            "select.face",
                            json!({"entity":entry.id,"index":face}),
                        )
                        .h(px(t.history_chip_height))
                        .border_b(px(2.))
                        .border_color(move || {
                            if bore_active {
                                crate::theme::nsh::accent()
                            } else {
                                crate::theme::nsh::card()
                            }
                        }),
                    );
            }
            if entry.ends_at_rollback {
                chips = chips.child(rollback_marker());
            }
        }
        if window_end < entries.len() {
            let omitted: usize = entries[window_end..].iter().map(|e| e.count).sum();
            let next_start = (window_start + MAX_VISIBLE_CHIPS / 2).min(max_start);
            chips = chips.child(overflow_pill("more", omitted, "more", next_start));
        }
        let transport = view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .p(px(1.))
            .rounded(px(t.radius_control))
            .bg(crate::theme::nsh::card)
            .child(item(
                "start",
                "Go to start",
                "doc.rollback",
                json!({"index":0}),
            ))
            .child(item("back", "Undo", "edit.undo", json!({})))
            .child(
                view()
                    .w(px(1.))
                    .h(px(12.))
                    .mx(px(1.))
                    .bg(crate::theme::nsh::border),
            )
            .child(item("forward", "Redo", "doc.redo", json!({})))
            .child(item(
                "finish",
                "Go to end",
                "doc.rollback",
                json!({"index":total_raw}),
            ));
        pane(
            w,
            "history",
            view()
                .flex()
                .flex_row()
                .items_center()
                .w_full()
                .flex_shrink_0()
                .h(px(t.history_height))
                .px(px(8.))
                .gap(px(8.))
                .border_t(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::card)
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .h_full()
                        .overflow_hidden()
                        .pr(px(4.))
                        .child(scroll().horizontal().w_full().h_full().child(chips)),
                )
                .child(
                    text(if features.is_empty() {
                        "0".into()
                    } else {
                        format!("{logical_at}/{}", features.len())
                    })
                    .flex_shrink_0()
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::secondary_foreground)
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(t.radius_chip))
                    .bg(crate::theme::nsh::secondary),
                )
                .child(transport.flex_shrink_0()),
        )
    })
}
