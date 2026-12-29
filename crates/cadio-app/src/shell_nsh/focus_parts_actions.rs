//! Focus-mode `Parts` card row presentation and compact `•••` feature-action popover.
//!
//! Keeps each `Parts` row visually quiet (name, suppressed badge if suppressed, eye, isolate,
//! and a subtle `•••` trigger) while exposing full Pro feature management (`Edit Sketch`,
//! `Zoom to Fit`, `Suppress`/`Unsuppress`, `Delete`) in an anchored Swiss popover without
//! clipping inside the parts scroll container.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use nsh_core::{
    PointerEvents,
    element::{KeyOptions, on_key_with},
    keymap::When,
    prelude::*,
};
use nsh_ui_sdk::{ButtonPartsConfig, PopoverParts, use_button_parts};
use serde_json::{Value, json};

use super::controls::{Window, named, pane};
use super::focus::focus_icon;
use super::focus_panels::PANEL_WIDTH;
use super::state::Workbench;

const ACTION_MENU_WIDTH: f32 = 156.0;

pub(super) fn conflicting_parts_overlay_open(wb: &Workbench) -> bool {
    !wb.focus_mode()
        || !wb.focus_parts_open()
        || wb.palette
        || wb.switcher
        || wb.picker
        || wb.share_open
        || wb.ribbon_menu.is_some()
        || wb.quit_dialog
        || wb.closing_tab().is_some()
        || wb.menu.is_some()
        || wb.agent_bar_expanded()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct FocusPartRow {
    pub id: String,
    pub title: String,
    pub group_key: Option<String>,
    pub selected: bool,
    pub hidden: bool,
    pub suppressed: bool,
    pub isolated: bool,
    pub can_edit_sketch: bool,
    pub can_zoom: bool,
    pub can_suppress: bool,
    pub can_delete: bool,
}

pub(super) fn part_row_view(
    w: Window,
    row: FocusPartRow,
    indented: bool,
    active_menu_id: Signal<Option<String>>,
) -> View {
    let t = w.colors();
    let FocusPartRow {
        id,
        title,
        selected,
        hidden,
        suppressed,
        isolated,
        ..
    } = row;
    let select_name = format!("focus:parts:row:{id}");
    let select_params = json!({"entity": id, "additive": false});
    let shift_additive = Arc::new(AtomicBool::new(false));
    let shift_down = Arc::clone(&shift_additive);
    let shift_click = Arc::clone(&shift_additive);
    let select_id = id.clone();
    let select_parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{select_name}"),
        title.clone(),
        move || {
            if active_menu_id.get_untracked().is_some() {
                let _ = active_menu_id.try_set(None);
            }
            let additive = shift_click.swap(false, Ordering::AcqRel);
            w.run(
                "select.entity",
                json!({"entity": select_id, "additive": additive}),
            )
        },
    ));
    let mut title_text = text(title.clone())
        .truncate()
        .min_w_0()
        .text_size(px(t.text_caption))
        .font_weight(if selected && !suppressed {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(move || {
            if suppressed || hidden {
                crate::theme::nsh::muted_foreground()
            } else if selected {
                crate::theme::nsh::accent_ink()
            } else {
                crate::theme::nsh::foreground()
            }
        });
    if suppressed {
        title_text = title_text.italic();
    }
    let mut label_row = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .flex_1()
        .min_w_0()
        .h_full()
        .pl(px(if indented { 16. } else { 8. }))
        .pr(px(4.))
        .cursor(Cursor::Pointer)
        .child(title_text);
    if suppressed {
        label_row = label_row.child(
            view()
                .flex_shrink_0()
                .px(px(4.))
                .py(px(1.))
                .bg(crate::theme::nsh::muted)
                .child(
                    text("Suppressed")
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                ),
        );
    }
    let select_btn = named(
        w,
        select_name,
        Some("select.entity".into()),
        Some(select_params),
        select_parts
            .bind_trigger(label_row)
            .on_press_down(move |e: &PressEvent| {
                shift_down.store(
                    e.modifiers.shift || e.modifiers.ctrl || e.modifiers.cmd,
                    Ordering::Release,
                );
            }),
    );

    let row_hovered = signal(false);
    let more_active_id = id.clone();
    let more_open =
        computed(move || active_menu_id.get().as_deref() == Some(more_active_id.as_str()));

    let vis_name = format!("focus:parts:vis:{id}");
    let vis_params = json!({"id": id, "hidden": !hidden});
    let vis_run_params = vis_params.clone();
    let vis_label = if hidden { "Show part" } else { "Hide part" };
    let vis_parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{vis_name}"),
        vis_label,
        move || {
            if active_menu_id.get_untracked().is_some() {
                let _ = active_menu_id.try_set(None);
            }
            w.run("doc.set_hidden", vis_run_params.clone())
        },
    ));
    let vis_icon = if hidden {
        crate::icons::FocusIcon::EyeOff
    } else {
        crate::icons::FocusIcon::Eye
    };
    let vis_btn = named(
        w,
        vis_name,
        Some("doc.set_hidden".into()),
        Some(vis_params),
        vis_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(22.))
                .h(px(22.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .opacity(move || {
                    if hidden {
                        0.92_f32
                    } else if row_hovered.get() || more_open.get() {
                        0.82_f32
                    } else {
                        0.0_f32
                    }
                })
                .hover(|v| v.opacity(1.0_f32).bg(crate::theme::nsh::secondary))
                .child(focus_icon(
                    vis_icon,
                    if hidden { t.muted } else { t.dim },
                    12.,
                )),
        ),
    );

    let iso_name = format!("focus:parts:iso:{id}");
    let (iso_cmd, iso_params, iso_label) = if isolated {
        ("ui.unisolate", json!({}), "Unisolate part")
    } else {
        ("ui.isolate", json!({"id": id}), "Isolate part")
    };
    let iso_run_params = iso_params.clone();
    let iso_parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{iso_name}"),
        iso_label,
        move || {
            if active_menu_id.get_untracked().is_some() {
                let _ = active_menu_id.try_set(None);
            }
            w.run(iso_cmd, iso_run_params.clone())
        },
    ));
    let iso_btn = named(
        w,
        iso_name,
        Some(iso_cmd.into()),
        Some(iso_params),
        iso_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(22.))
                .h(px(22.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .bg(move || {
                    if isolated {
                        crate::theme::nsh::accent_soft()
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .opacity(move || {
                    if isolated {
                        1.0_f32
                    } else if row_hovered.get() || more_open.get() {
                        0.82_f32
                    } else {
                        0.0_f32
                    }
                })
                .hover(move |v| {
                    if isolated {
                        v.opacity(1.0_f32).bg(crate::theme::nsh::accent_soft)
                    } else {
                        v.opacity(1.0_f32).bg(crate::theme::nsh::secondary)
                    }
                })
                .child(focus_icon(
                    crate::icons::FocusIcon::Isolate,
                    if isolated { t.accent_ink } else { t.dim },
                    12.,
                )),
        ),
    );

    let more_name = format!("focus:parts:more:{id}");
    let more_id = id.clone();
    let more_parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{more_name}"),
        format!("Actions for {title}"),
        move || {
            let next = if active_menu_id.get_untracked().as_deref() == Some(more_id.as_str()) {
                None
            } else {
                Some(more_id.clone())
            };
            active_menu_id.set(next);
            Ok(())
        },
    ));
    let more_btn = named(
        w,
        more_name,
        None,
        None,
        more_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(22.))
                .h(px(22.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .bg(move || {
                    if more_open.get() {
                        crate::theme::nsh::accent_soft()
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .opacity(move || {
                    if more_open.get() {
                        1.0_f32
                    } else if row_hovered.get() || suppressed {
                        0.82_f32
                    } else {
                        0.0_f32
                    }
                })
                .hover(move |v| {
                    v.opacity(1.0_f32).bg(move || {
                        if more_open.get() {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::secondary()
                        }
                    })
                })
                .child(text("•••").text_size(px(t.text_micro)).text_color(move || {
                    if more_open.get() {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::dim()
                    }
                })),
        ),
    );

    view()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(26.))
        .pr(px(4.))
        .border_l(px(2.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .opacity(if suppressed { 0.72_f32 } else { 1.0_f32 })
        .style_when(selected, |v| {
            v.border_l(px(2.))
                .border_color(crate::theme::nsh::accent)
                .bg(crate::theme::nsh::accent_soft)
        })
        .hover(move |v| {
            if selected {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .on_mouse_enter(move |_: &MouseEvent| row_hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| row_hovered.set(false))
        .child(select_btn)
        .child(vis_btn)
        .child(iso_btn)
        .child(more_btn)
}

#[allow(clippy::too_many_arguments)]
fn action_menu_item(
    w: Window,
    name: &'static str,
    label: &'static str,
    command: &'static str,
    params: Value,
    enabled: bool,
    destructive: bool,
    close_parts_card: bool,
    active_menu_id: Signal<Option<String>>,
) -> View {
    let t = w.colors();
    let run_params = params.clone();
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), label, move || {
            if !enabled {
                return Err("part action unavailable".into());
            }
            active_menu_id.set(None);
            if close_parts_card {
                w.workbench_event(|s| {
                    s.workspace.focus_parts = false;
                    Ok(())
                });
            }
            w.run(command, run_params.clone())
        })
        .disabled_fn(move || !enabled),
    );
    let item = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(26.))
        .px(px(10.))
        .bg(AdaptiveColor::TRANSPARENT)
        .opacity(if enabled { 1.0_f32 } else { 0.45_f32 })
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .hover(move |v| {
            if enabled {
                v.bg(crate::theme::nsh::secondary)
            } else {
                v
            }
        })
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::NORMAL)
                .text_color(move || {
                    if !enabled {
                        crate::theme::nsh::dim()
                    } else if destructive {
                        crate::theme::nsh::warning()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    named(
        w,
        name.to_owned(),
        Some(command.to_owned()),
        Some(params),
        parts.bind_trigger(item),
    )
}

pub(super) fn row_actions_backdrop(
    w: Window,
    popover: PopoverParts,
    active_menu_id: Signal<Option<String>>,
) -> impl IntoElement {
    dynamic(move || {
        w.changed.get();
        if active_menu_id.get().is_none() || w.read(conflicting_parts_overlay_open) {
            return view().pointer_events(PointerEvents::None);
        }
        pane(
            w,
            "focus:parts:actions_backdrop",
            popover.bind_backdrop(
                view()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w_full()
                    .h_full()
                    .pointer_events(PointerEvents::Auto),
            ),
        )
    })
}

pub(super) fn row_actions_popover(
    w: Window,
    popover: PopoverParts,
    snapshot: Memo<(Vec<FocusPartRow>, Option<String>, f32, f32)>,
    active_menu_id: Signal<Option<String>>,
) -> impl IntoElement {
    dynamic(move || {
        let Some(target_id) = active_menu_id.get() else {
            return view().pointer_events(PointerEvents::None);
        };
        if w.read(conflicting_parts_overlay_open) {
            return view().pointer_events(PointerEvents::None);
        }
        let (rows, _, max_h, vp_w) = snapshot.get();
        let Some(row) = rows.into_iter().find(|r| r.id == target_id) else {
            return view().pointer_events(PointerEvents::None);
        };
        let t = w.colors();

        // Dismiss only the row actions popover on Escape when no higher overlay is active;
        // the Parts card stays open.
        on_key_with(
            "escape",
            KeyOptions {
                when: When::Always,
                ..Default::default()
            },
            move |_| {
                if !w.read(conflicting_parts_overlay_open) {
                    let _ = active_menu_id.try_set(None);
                }
            },
        );

        let menu_h = if row.can_edit_sketch {
            142.0_f32
        } else {
            116.0_f32
        };
        let top_y = w.read(|s| {
            let trigger_handle = format!("focus:parts:more:{}", row.id);
            let card_top = s
                .handles
                .get("focus:parts_card")
                .map(|h| h.y)
                .unwrap_or(10.0);
            let desired = s
                .handles
                .get(&trigger_handle)
                .map(|h| 10.0 + (h.y - card_top))
                .unwrap_or(44.0);
            desired.clamp(10.0, (10.0 + max_h - menu_h).max(10.0))
        });

        let mut menu = view()
            .flex()
            .flex_col()
            .w(px(ACTION_MENU_WIDTH))
            .py(px(2.))
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .bg(crate::theme::nsh::card)
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .pointer_events(PointerEvents::Auto)
            .child(
                view()
                    .px(px(10.))
                    .py(px(5.))
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(
                        text(row.title.clone())
                            .truncate()
                            .min_w_0()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::muted_foreground),
                    ),
            );

        if row.can_edit_sketch {
            menu = menu.child(action_menu_item(
                w,
                "focus:parts:action:edit_sketch",
                "Edit Sketch",
                "sketch.edit",
                json!({"id": row.id}),
                true,
                false,
                true,
                active_menu_id,
            ));
        }

        menu = menu
            .child(action_menu_item(
                w,
                "focus:parts:action:zoom",
                "Zoom to Fit",
                "view.zoom_feature",
                json!({"id": row.id}),
                row.can_zoom,
                false,
                false,
                active_menu_id,
            ))
            .child(action_menu_item(
                w,
                "focus:parts:action:suppress",
                if row.suppressed {
                    "Unsuppress"
                } else {
                    "Suppress"
                },
                "doc.set_suppressed",
                json!({"id": row.id, "suppressed": !row.suppressed}),
                row.can_suppress,
                false,
                false,
                active_menu_id,
            ))
            .child(
                view()
                    .w_full()
                    .h(px(1.))
                    .my(px(2.))
                    .bg(crate::theme::nsh::border),
            )
            .child(action_menu_item(
                w,
                "focus:parts:action:delete",
                "Delete",
                "doc.delete_features",
                json!({"ids": [row.id]}),
                row.can_delete,
                true,
                false,
                active_menu_id,
            ));

        let desired_right = 12.0 + PANEL_WIDTH + 6.0;
        let max_right = (vp_w - ACTION_MENU_WIDTH - 8.0).max(8.0);
        let right_px = desired_right.min(max_right);

        view()
            .absolute()
            .right(px(right_px))
            .top(px(top_y))
            .pointer_events(PointerEvents::Auto)
            .child(pane(
                w,
                "focus:parts:actions_popover",
                popover.bind_content(menu),
            ))
    })
}
