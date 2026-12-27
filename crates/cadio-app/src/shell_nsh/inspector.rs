//! Ribbon, inspector and contextual controls share the active document and the command registry.
pub(super) mod advanced;
mod rebinds;
use super::controls::{Window, button, pane};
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
