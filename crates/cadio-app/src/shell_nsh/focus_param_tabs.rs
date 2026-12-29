//! Adaptive Focus Mode tabs for the `Parameters` card (`Params | Mates | Configs`).
//!
//! Keeps single-body documents free of unnecessary tab chrome while seamlessly surfacing
//! Mates & Kinematics (sweep, limits, DOF preview) and Configurations (`base` + named variants)
//! in Focus Swiss typography — zero `KINE...` truncation, zero pink pills, zero duplicate
//! `Parameters` sections.

use cadio_model::MateKind;
use nsh_core::{element::input, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, InputPartsConfig, use_button_parts, use_input_parts};
use serde_json::json;

use super::controls::{Window, named, pane, ui};
use super::focus_panels::clean_name;
use super::focus_panels_tabs::{SwissTabItem, swiss_tab_strip};
use super::state::{FocusParamsTab, Workbench};

/// Returns `(has_mates_or_occurrences, has_configurations)` to drive adaptive tab visibility.
pub(super) fn params_tab_visibility(wb: &Workbench) -> (bool, bool) {
    let doc = wb.session();
    let has_mates = !doc.mates().is_empty() || wb.sweep_view().is_some();
    let has_configs = !doc.configurations().is_empty()
        || wb
            .typed
            .active()
            .is_some_and(|(cmd, _)| cmd == "ui.config_draft");
    (has_mates, has_configs)
}

/// Resolve the effective active tab so switching to a simpler document never leaves an
/// unavailable tab selected.
pub(super) fn resolve_params_tab(
    requested: FocusParamsTab,
    has_mates: bool,
    has_configs: bool,
) -> FocusParamsTab {
    match requested {
        FocusParamsTab::Mates if !has_mates => FocusParamsTab::Params,
        FocusParamsTab::Configs if !has_configs => FocusParamsTab::Params,
        other => other,
    }
}

/// Compact quiet `+ Config` action button placed inside the tab strip (or card header when no
/// tab strip is shown on a simple single-body document).
pub(super) fn add_config_button(w: Window, compact: bool) -> View {
    let t = w.colors();
    let label = if compact { "+" } else { "+ Config" };
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:params:add_config",
        "New configuration",
        move || {
            let res = w.run("ui.config_draft", json!({}));
            if res.is_ok() {
                w.workbench_event(|s| {
                    s.workspace_action("focus:params:tab:configs");
                    Ok(())
                });
            }
            res
        },
    ));
    let mut trigger = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .h(px(20.))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .tooltip(super::controls::tooltip_text(t, "New configuration".into()))
        .child(
            text(label)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::dim),
        );
    trigger = if compact {
        trigger.w(px(20.))
    } else {
        trigger.px(px(6.))
    };
    named(
        w,
        "focus:params:add_config".into(),
        Some("ui.config_draft".into()),
        Some(json!({})),
        parts.bind_trigger(trigger),
    )
}

/// Adaptive Swiss segmented tab strip (`Params | Mates | Configs`) shown only when mates,
/// assembly occurrences, or configurations exist.
pub(super) fn params_tab_strip(
    w: Window,
    active: FocusParamsTab,
    has_mates: bool,
    has_configs: bool,
) -> View {
    let mut items = vec![SwissTabItem {
        handle: "focus:params:tab:params",
        label: "Params",
        active: active == FocusParamsTab::Params,
        badge: None,
    }];
    if has_mates {
        items.push(SwissTabItem {
            handle: "focus:params:tab:mates",
            label: "Mates",
            active: active == FocusParamsTab::Mates,
            badge: None,
        });
    }
    if has_configs {
        items.push(SwissTabItem {
            handle: "focus:params:tab:configs",
            label: "Configs",
            active: active == FocusParamsTab::Configs,
            badge: None,
        });
    }
    let trailing = (!has_configs).then(|| add_config_button(w, false));
    swiss_tab_strip(w, items, trailing, move |handle| {
        w.workbench_event(|s| {
            s.workspace_action(handle);
            Ok(())
        });
    })
}

fn mate_kind_label(kind: &MateKind) -> &'static str {
    match kind {
        MateKind::Coincident => "Coincident",
        MateKind::Concentric => "Concentric",
        MateKind::Parallel => "Parallel",
        MateKind::Perpendicular => "Perpendicular",
        MateKind::Distance { .. } => "Distance",
        MateKind::Angle { .. } => "Angle",
        MateKind::Fastened { .. } => "Fastened",
        MateKind::Revolute { .. } => "Revolute",
        MateKind::Slider { .. } => "Slider",
        MateKind::FreeRevolute => "Free revolute",
        MateKind::FreeSlider => "Free slider",
        MateKind::Gear { .. } => "Gear",
        MateKind::RackAndPinion { .. } => "Rack & pinion",
        MateKind::CamFollower { .. } => "Cam follower",
        MateKind::LimitDistance { .. } => "Distance limit",
        MateKind::LimitAngle { .. } => "Angle limit",
    }
}

fn mate_detail_readout(kind: &MateKind, unit: &str) -> Option<String> {
    match kind {
        MateKind::Distance { value } | MateKind::Slider { offset: value } => {
            Some(format!("{} {unit}", ui::format_trimmed_number(*value)))
        }
        MateKind::Angle { degrees } | MateKind::Revolute { angle: degrees } => {
            Some(format!("{}°", ui::format_trimmed_number(*degrees)))
        }
        MateKind::LimitDistance { min, max } => Some(format!(
            "{} .. {} {unit}",
            ui::format_trimmed_number(*min),
            ui::format_trimmed_number(*max)
        )),
        MateKind::LimitAngle { min_deg, max_deg } => Some(format!(
            "{}° .. {}°",
            ui::format_trimmed_number(*min_deg),
            ui::format_trimmed_number(*max_deg)
        )),
        MateKind::Gear { ratio, reverse } => Some(format!(
            "ratio {}{}",
            ui::format_trimmed_number(*ratio),
            if *reverse { " rev" } else { "" }
        )),
        MateKind::RackAndPinion { pitch_radius, .. } => Some(format!(
            "r = {} {unit}",
            ui::format_trimmed_number(*pitch_radius)
        )),
        _ => None,
    }
}

fn swiss_sweep_btn(w: Window, op: &'static str, label: String, emphasize: bool) -> View {
    let t = w.colors();
    let handle = format!("inspector:sweep:{op}");
    let run_handle = handle.clone();
    let params = json!({"name": handle});
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle}"),
        label.clone(),
        move || w.run("system.press", json!({"name": run_handle})),
    ));
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .h(px(22.))
        .px(px(7.))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(move || {
            if emphasize {
                crate::theme::nsh::card()
            } else {
                crate::theme::nsh::muted()
            }
        })
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .active(|v| v.bg(crate::theme::nsh::pressed))
        .child(
            text(label)
                .truncate()
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::foreground),
        );
    named(
        w,
        handle,
        Some("system.press".into()),
        Some(params),
        parts.bind_trigger(body),
    )
}

fn focus_mate_dof_chip(w: Window, id: String, value: f64, unit_suffix: &'static str) -> View {
    let t = w.colors();
    let name = format!("inspector:mate:dof:{id}");
    let target = stored(id);
    let origin = signal(None::<f32>);
    pane(
        w,
        name,
        view()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .h(px(20.))
            .px(px(6.))
            .cursor(Cursor::ColResize)
            .bg(crate::theme::nsh::muted)
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .hover(|v| v.bg(crate::theme::nsh::secondary))
            .tooltip(super::controls::tooltip_text(
                t,
                "Drag horizontally to adjust".into(),
            ))
            .child(
                text(move || {
                    w.changed.get();
                    let live = target.with(|id| {
                        w.read(|s| {
                            s.mate_preview
                                .as_ref()
                                .filter(|(active, _)| active == id)
                                .map(|(_, v)| *v)
                        })
                    });
                    format!(
                        "{}{unit_suffix}",
                        ui::format_trimmed_number(live.unwrap_or(value))
                    )
                })
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::foreground),
            )
            .on_press_down(move |e: &PressEvent| {
                origin.set(Some(e.position.x.0));
                target.with(|id| {
                    let _ = w.run("ui.mate_preview", json!({"id": id, "value": value}));
                });
            })
            .on_mouse_move(move |e: &MouseEvent| {
                if e.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                if let Some(start) = origin.get_untracked() {
                    target.with(|id| {
                        if w.read(|s| {
                            s.mate_preview
                                .as_ref()
                                .is_some_and(|(active, _)| active == id)
                        }) {
                            let _ = w.run(
                                "ui.mate_preview",
                                json!({"id": id, "value": value + f64::from(e.position.x.0 - start)}),
                            );
                        }
                    });
                }
            })
            .on_press_up(move |_: &PressEvent| {
                if origin.get_untracked().is_some() {
                    origin.set(None);
                    target.with(|id| {
                        if let Some((_, last)) = w.read(|s| {
                            s.mate_preview
                                .as_ref()
                                .filter(|(active, _)| active == id)
                                .cloned()
                        }) {
                            let _ = w.run(
                                "ui.mate_preview",
                                json!({"id": id, "value": last, "commit": true}),
                            );
                        }
                    });
                }
            }),
    )
}

#[derive(Clone, PartialEq)]
struct FocusMateRow {
    id: String,
    kind_label: String,
    parent: String,
    child: String,
    child_id: String,
    scalar: Option<f64>,
    readout: Option<String>,
}

/// Clean Swiss Mates & Kinematics body inside the Focus `Parameters` card (`Mates` tab).
/// Zero `KINE...` truncation, zero pink pills, zero ALL-CAPS headers.
pub(super) fn mates_body(w: Window, max_h: Memo<f32>) -> View {
    let t = w.colors();
    let model = computed(move || {
        w.changed.get();
        w.read(|s| {
            let doc = s.session();
            let unit = doc.unit().as_str();
            let mates: Vec<FocusMateRow> = doc
                .mates()
                .iter()
                .map(|m| {
                    let parent = clean_name(&m.parent.entity, &m.parent.entity);
                    let child = clean_name(&m.child.entity, &m.child.entity);
                    FocusMateRow {
                        id: m.id.clone(),
                        kind_label: mate_kind_label(&m.kind).to_owned(),
                        parent,
                        child,
                        child_id: m.child.entity.clone(),
                        scalar: m.kind.scalar_value(),
                        readout: mate_detail_readout(&m.kind, unit),
                    }
                })
                .collect();
            let mate_ids: std::collections::BTreeSet<&str> =
                doc.mates().iter().map(|m| m.id.as_str()).collect();
            let bindings: Vec<(String, String)> = doc
                .bindings()
                .iter()
                .filter_map(|(target, expr)| {
                    let (record, key) = target.split_once('.')?;
                    if mate_ids.contains(record)
                        || key.starts_with("kind.")
                        || key.starts_with("parent.")
                        || key.starts_with("child.")
                    {
                        let short = key.strip_prefix("kind.").unwrap_or(key);
                        Some((format!("{record}.{short}"), expr.clone()))
                    } else {
                        None
                    }
                })
                .collect();
            // Exclude `s.mate_preview` so dragging a scalar mate DOF chip does not rebuild
            // the mates list subtree and wipe the chip's local drag-origin signal mid-drag.
            (mates, s.sweep_view(), bindings, unit)
        })
    });
    let preview_joint = computed(move || {
        w.changed.get();
        w.read(|s| s.mate_preview.as_ref().map(|(id, _)| id.clone()))
    });
    let playing = computed(move || model.get().1.as_ref().is_some_and(|s| s.playing));

    let preview_section = dynamic(move || {
        let Some(active_id) = preview_joint.get() else {
            return view();
        };
        let edit_id = active_id.clone();
        let cancel_id = active_id.clone();
        let input_parts = use_input_parts(InputPartsConfig::new(
            "cadio.mate:preview:value",
            format!("{active_id} value"),
            move || {
                w.read(|s| {
                    s.mate_input
                        .as_ref()
                        .map(|d| d.text.clone())
                        .or_else(|| {
                            s.mate_preview
                                .as_ref()
                                .map(|(_, v)| ui::format_trimmed_number(*v))
                        })
                        .unwrap_or_default()
                })
            },
            move |v| {
                w.workbench_event(|s| {
                    s.edit_joint_input(v);
                    Ok(())
                });
                Ok(())
            },
        ));
        let submit_parts = input_parts.clone();
        let commit_btn = dynamic(move || {
            w.changed.get();
            let val = w.read(|s| {
                s.mate_preview
                    .as_ref()
                    .filter(|(id, _)| id == &active_id)
                    .map(|(_, v)| *v)
                    .unwrap_or(0.0)
            });
            let id_for_run = active_id.clone();
            let commit_parts = use_button_parts(ButtonPartsConfig::new(
                "cadio.mate:commit",
                "Apply",
                move || {
                    w.run(
                        "ui.mate_preview",
                        json!({"id": id_for_run, "value": val, "commit": true}),
                    )
                },
            ));
            named(
                w,
                "mate:commit".into(),
                Some("ui.mate_preview".into()),
                Some(json!({"id": active_id, "value": val, "commit": true})),
                commit_parts.bind_trigger(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .h(px(24.))
                        .px(px(10.))
                        .cursor(Cursor::Pointer)
                        .bg(crate::theme::nsh::accent_soft)
                        .border(px(1.))
                        .border_color(crate::theme::nsh::accent)
                        .child(
                            text("Apply")
                                .text_size(px(t.text_caption))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(crate::theme::nsh::accent_ink),
                        ),
                ),
            )
        });
        let preview_card = view()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(12.))
            .py(px(8.))
            .bg(crate::theme::nsh::muted)
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                text(format!("Adjusting {edit_id}"))
                    .text_size(px(t.text_caption))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(crate::theme::nsh::foreground),
            )
            .child(
                input_parts
                    .bind_text_input(
                        input()
                            .test_id("mate:preview:value")
                            .value(move || {
                                w.changed.get();
                                w.read(|s| {
                                    if let Some(draft) = &s.mate_input {
                                        return draft.text.clone();
                                    }
                                    s.mate_preview
                                        .as_ref()
                                        .map(|(_, v)| ui::format_trimmed_number(*v))
                                        .unwrap_or_default()
                                })
                            })
                            .h(px(24.))
                            .px(px(6.))
                            .font_family("monospace")
                            .tabular_nums()
                            .bg(crate::theme::nsh::card)
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .on_submit(move |v: &str| {
                        let _ = submit_parts.set_value(v);
                    }),
            )
            .child(
                view()
                    .flex()
                    .flex_row()
                    .gap(px(6.))
                    .child(commit_btn)
                    .child(ui::command_button(
                        w,
                        "mate:cancel",
                        "Cancel",
                        "ui.mate_preview",
                        json!({"id": cancel_id, "cancel": true}),
                        ui::ButtonVariant::Outline,
                    )),
            );
        pane(w, "mate:preview", preview_card)
    });

    view()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .child(dynamic(move || {
            if playing.get() {
                nsh_core::element::set_interval(std::time::Duration::from_millis(250), move || {
                    w.workbench_event(|s| {
                        s.sweep_tick();
                        Ok(())
                    })
                });
            }
            view()
        }))
        .child(
            scroll()
                .max_h(move || px((max_h.get() - 68.0).max(160.0)))
                .min_h(px(0.))
                .child(
                    view()
                        .flex()
                        .flex_col()
                        .w_full()
                        .min_w_0()
                        .child(preview_section)
                        .child(dynamic(move || {
                            let (mates, sweep, bindings, unit) = model.get();
                            let empty = mates.is_empty() && sweep.is_none() && bindings.is_empty();
                            let mut root = view().flex().flex_col().w_full().min_w_0();

                            // Mates list.
                            if !mates.is_empty() {
                                let mut mates_col = view().flex().flex_col().w_full().min_w_0();
                                for FocusMateRow {
                                    id,
                                    kind_label,
                                    parent,
                                    child,
                                    child_id,
                                    scalar,
                                    readout,
                                } in mates
                                {
                                    let is_angle =
                                        matches!(kind_label.as_str(), "Revolute" | "Angle");
                                    let is_joint_gizmo =
                                        matches!(kind_label.as_str(), "Revolute" | "Slider");
                                    let unit_suffix = if is_angle { "°" } else { "" };
                                    let mut top = view()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.))
                                        .child(
                                            view()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.))
                                                .flex_1()
                                                .min_w_0()
                                                .child(
                                                    text(id.clone())
                                                        .truncate()
                                                        .min_w_0()
                                                        .text_size(px(t.text_caption))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(crate::theme::nsh::foreground),
                                                )
                                                .child(
                                                    text(kind_label)
                                                        .flex_shrink_0()
                                                        .text_size(px(t.text_micro))
                                                        .text_color(
                                                            crate::theme::nsh::muted_foreground,
                                                        ),
                                                ),
                                        );
                                    if let Some(val) = scalar {
                                        top = top.child(focus_mate_dof_chip(
                                            w,
                                            id.clone(),
                                            val,
                                            unit_suffix,
                                        ));
                                    } else if let Some(ro) = readout {
                                        top = top.child(
                                            text(ro)
                                                .flex_shrink_0()
                                                .font_family("monospace")
                                                .tabular_nums()
                                                .text_size(px(t.text_micro))
                                                .text_color(crate::theme::nsh::dim),
                                        );
                                    }
                                    let pair_line = format!("{parent} → {child}");
                                    let mut row = view()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.))
                                        .px(px(12.))
                                        .py(px(8.))
                                        .border_b(px(1.))
                                        .border_color(crate::theme::nsh::border)
                                        .child(top)
                                        .child(
                                            view()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.))
                                                .child(
                                                    text(pair_line)
                                                        .truncate()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .font_family("monospace")
                                                        .text_size(px(t.text_micro))
                                                        .text_color(
                                                            crate::theme::nsh::muted_foreground,
                                                        ),
                                                )
                                                .child(
                                                    ui::command_button(
                                                        w,
                                                        format!("inspector:mate:remove:{id}"),
                                                        "Remove",
                                                        "doc.remove_mate",
                                                        json!({"id": id}),
                                                        ui::ButtonVariant::Quiet,
                                                    )
                                                    .h(px(18.))
                                                    .px(px(4.)),
                                                ),
                                        );
                                    if let Some(val) = scalar {
                                        let mut action_row =
                                            view().flex().flex_row().gap(px(4.)).child(
                                                ui::command_button(
                                                    w,
                                                    format!("mate:preview:{id}"),
                                                    "Edit value",
                                                    "ui.mate_preview",
                                                    json!({"id": id, "value": val}),
                                                    ui::ButtonVariant::Quiet,
                                                )
                                                .h(px(18.))
                                                .px(px(4.)),
                                            );
                                        if is_joint_gizmo {
                                            action_row = action_row.child(
                                                ui::command_button(
                                                    w,
                                                    format!("focus:mate:select:{id}"),
                                                    "3D handle",
                                                    "select.entity",
                                                    json!({"entity": child_id, "additive": false}),
                                                    ui::ButtonVariant::Quiet,
                                                )
                                                .h(px(18.))
                                                .px(px(4.)),
                                            );
                                        }
                                        row = row.child(action_row);
                                    }
                                    mates_col = mates_col.child(pane(
                                        w,
                                        format!("inspector:mate:{id}"),
                                        row,
                                    ));
                                }
                                root = root.child(pane(w, "inspector:mates", mates_col));
                            }

                            // Kinematic Sweep section — clean vertical Swiss layout with ZERO `KINE...` truncation.
                            if let Some(s) = sweep {
                                let target_display = clean_name(&s.target, &s.target);
                                let mut sweep_box = view()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .px(px(12.))
                                    .py(px(10.))
                                    .border_b(px(1.))
                                    .border_color(crate::theme::nsh::border)
                                    .child(
                                        view()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.))
                                            .child(
                                                text("Kinematic Sweep")
                                                    .text_size(px(t.text_caption))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(crate::theme::nsh::foreground),
                                            )
                                            .child(swiss_sweep_btn(
                                                w,
                                                "run",
                                                "Run sweep".into(),
                                                true,
                                            )),
                                    )
                                    .child(
                                        view()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.))
                                            .child(
                                                text("Target")
                                                    .text_size(px(t.text_micro))
                                                    .text_color(
                                                        crate::theme::nsh::muted_foreground,
                                                    ),
                                            )
                                            .child(
                                                swiss_sweep_btn(w, "target", target_display, false)
                                                    .max_w(px(155.)),
                                            ),
                                    )
                                    .child(
                                        view()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.))
                                            .child(
                                                text("Axis")
                                                    .text_size(px(t.text_micro))
                                                    .text_color(
                                                        crate::theme::nsh::muted_foreground,
                                                    ),
                                            )
                                            .child(swiss_sweep_btn(
                                                w,
                                                "preset",
                                                format!("{} axis", s.axis),
                                                false,
                                            )),
                                    );

                                if s.count > 0 {
                                    let seek = move |x: f32| {
                                        w.workbench_event(|wb| {
                                            if let (Some(h), Some(sv)) = (
                                                wb.handles.get("inspector:sweep:scrubber"),
                                                wb.sweep_view(),
                                            ) && h.width > 0.
                                                && sv.count > 0
                                            {
                                                wb.sweep_seek(
                                                    ((x / h.width).clamp(0., 1.)
                                                        * (sv.count - 1) as f32)
                                                        .round()
                                                        as usize,
                                                );
                                            }
                                            Ok(())
                                        })
                                    };
                                    let frac = if s.count > 1 {
                                        (s.index as f32) / ((s.count - 1) as f32)
                                    } else {
                                        0.0
                                    };
                                    let scrubber = pane(
                                        w,
                                        "inspector:sweep:scrubber",
                                        view()
                                            .relative()
                                            .w_full()
                                            .h(px(22.))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_center()
                                            .cursor(Cursor::Pointer)
                                            .bg(crate::theme::nsh::muted)
                                            .border(px(1.))
                                            .border_color(crate::theme::nsh::border)
                                            .on_press_down(move |e: &PressEvent| {
                                                seek(e.position.x.0)
                                            })
                                            .on_mouse_move(move |e: &MouseEvent| {
                                                if e.pressed_button == Some(MouseButton::Left) {
                                                    seek(e.position.x.0);
                                                }
                                            })
                                            .child(
                                                view()
                                                    .absolute()
                                                    .left(px(0.))
                                                    .top(px(0.))
                                                    .bottom(px(0.))
                                                    .w(percentage(frac))
                                                    .bg(crate::theme::nsh::secondary),
                                            )
                                            .child(
                                                text(format!(
                                                    "Waypoint {} / {}",
                                                    s.index + 1,
                                                    s.count
                                                ))
                                                .font_family("monospace")
                                                .tabular_nums()
                                                .text_size(px(t.text_micro))
                                                .text_color(crate::theme::nsh::foreground),
                                            ),
                                    );
                                    let collisions = s.collisions;
                                    let clearance_text = s
                                        .clearance
                                        .map(|v| format!("{v:.2} {unit}"))
                                        .unwrap_or_else(|| "—".into());
                                    sweep_box = sweep_box
                                        .child(scrubber)
                                        .child(
                                            view()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.))
                                                .child(swiss_sweep_btn(
                                                    w,
                                                    "prev",
                                                    "‹".into(),
                                                    false,
                                                ))
                                                .child(swiss_sweep_btn(
                                                    w,
                                                    "play",
                                                    if s.playing { "Pause" } else { "Play" }.into(),
                                                    false,
                                                ))
                                                .child(swiss_sweep_btn(
                                                    w,
                                                    "next",
                                                    "›".into(),
                                                    false,
                                                ))
                                                .child(view().flex_1())
                                                .child(swiss_sweep_btn(
                                                    w,
                                                    "close",
                                                    "Reset".into(),
                                                    false,
                                                )),
                                        )
                                        .child(pane(
                                            w,
                                            "inspector:sweep:clearance",
                                            view()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    text(format!("Clearance {clearance_text}"))
                                                        .font_family("monospace")
                                                        .tabular_nums()
                                                        .text_size(px(t.text_micro))
                                                        .text_color(crate::theme::nsh::dim),
                                                )
                                                .child(
                                                    text(format!("DOF {}", s.dof))
                                                        .font_family("monospace")
                                                        .tabular_nums()
                                                        .text_size(px(t.text_micro))
                                                        .text_color(
                                                            crate::theme::nsh::muted_foreground,
                                                        ),
                                                ),
                                        ))
                                        .child(pane(
                                            w,
                                            "inspector:sweep:clash_badge",
                                            view().child(
                                                text(if collisions == 0 {
                                                    "0 interfering pairs".into()
                                                } else {
                                                    format!("{collisions} interfering pairs")
                                                })
                                                .font_family("monospace")
                                                .tabular_nums()
                                                .text_size(px(t.text_micro))
                                                .text_color(move || {
                                                    if collisions == 0 {
                                                        crate::theme::nsh::ok()
                                                    } else {
                                                        crate::theme::nsh::warning()
                                                    }
                                                }),
                                            ),
                                        ));
                                }
                                root = root.child(pane(w, "inspector:sweep", sweep_box));
                            }

                            if !bindings.is_empty() {
                                let mut bind_box = view()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .px(px(12.))
                                    .py(px(8.))
                                    .child(
                                        text("Mate bindings")
                                            .text_size(px(t.text_caption))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(crate::theme::nsh::dim),
                                    );
                                for (lhs, rhs) in bindings {
                                    bind_box = bind_box.child(
                                        text(format!("{lhs} = {rhs}"))
                                            .truncate()
                                            .font_family("monospace")
                                            .text_size(px(t.text_micro))
                                            .text_color(crate::theme::nsh::muted_foreground),
                                    );
                                }
                                root = root.child(pane(w, "inspector:mate_bindings", bind_box));
                            }

                            if empty {
                                root = root.child(
                                    view().px(px(12.)).py(px(12.)).child(
                                        text("No mates or occurrences in this document.")
                                            .text_size(px(t.text_caption))
                                            .text_color(crate::theme::nsh::dim),
                                    ),
                                );
                            }

                            pane(w, "focus:params:mates_panel", root)
                        })),
                ),
        )
}

/// Clean Swiss Configurations body inside the Focus `Parameters` card (`Configs` tab).
pub(super) fn configs_body(w: Window, max_h: Memo<f32>) -> View {
    let t = w.colors();
    let draft_name = signal(String::new());
    let model = computed(move || {
        w.changed.get();
        w.read(|s| {
            let doc = s.session();
            let draft_active = s
                .typed
                .active()
                .is_some_and(|(cmd, _)| cmd == "ui.config_draft");
            (
                doc.configurations().keys().cloned().collect::<Vec<_>>(),
                doc.active_configuration().map(str::to_owned),
                draft_active,
            )
        })
    });

    view().flex().flex_col().w_full().min_w_0().child(
        scroll()
            .max_h(move || px((max_h.get() - 68.0).max(160.0)))
            .min_h(px(0.))
            .child(dynamic(move || {
                let (configs, active, draft_active) = model.get();
                let active_name = active.as_deref().unwrap_or("base").to_owned();
                let mut list = view().flex().flex_col().w_full().min_w_0().child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(12.))
                        .py(px(8.))
                        .border_b(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(
                            text(format!("Active · {active_name}"))
                                .truncate()
                                .text_size(px(t.text_micro))
                                .font_family("monospace")
                                .text_color(crate::theme::nsh::dim),
                        )
                        .child(add_config_button(w, false)),
                );

                if draft_active {
                    let name_input_parts = use_input_parts(InputPartsConfig::new(
                        "cadio.focus:params:config_name",
                        "Configuration name",
                        move || draft_name.get(),
                        move |val| {
                            draft_name.set(val.to_owned());
                            let _ = w.run("ui.config_draft", json!({"name": val}));
                            Ok(())
                        },
                    ));
                    let on_change_parts = name_input_parts.clone();
                    let save_btn = dynamic(move || {
                        let name = draft_name.get().trim().to_owned();
                        let run_name = name.clone();
                        let save_parts = use_button_parts(ButtonPartsConfig::new(
                            "cadio.focus:params:config_save",
                            "Save configuration",
                            move || {
                                let res = w.run(
                                    "ui.config_draft",
                                    json!({"name": run_name, "commit": true}),
                                );
                                if res.is_ok() {
                                    draft_name.set(String::new());
                                }
                                res
                            },
                        ));
                        named(
                            w,
                            "focus:params:config_save".into(),
                            Some("ui.config_draft".into()),
                            Some(json!({"name": name, "commit": true})),
                            save_parts.bind_trigger(
                                view()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .flex_1()
                                    .h(px(22.))
                                    .cursor(Cursor::Pointer)
                                    .bg(crate::theme::nsh::accent_soft)
                                    .border(px(1.))
                                    .border_color(crate::theme::nsh::accent)
                                    .child(
                                        text("Save")
                                            .text_size(px(t.text_micro))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(crate::theme::nsh::accent_ink),
                                    ),
                            ),
                        )
                    });
                    let cancel_parts = use_button_parts(ButtonPartsConfig::new(
                        "cadio.focus:params:config_cancel",
                        "Cancel configuration",
                        move || {
                            draft_name.set(String::new());
                            w.run("ui.config_draft", json!({"cancel": true}))
                        },
                    ));
                    let draft_card = view()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .px(px(12.))
                        .py(px(8.))
                        .bg(crate::theme::nsh::muted)
                        .border_b(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(
                            name_input_parts
                                .bind_text_input(
                                    input()
                                        .test_id("focus:params:config_name")
                                        .placeholder("Configuration name…")
                                        .value(move || draft_name.get())
                                        .h(px(24.))
                                        .px(px(6.))
                                        .font_family("monospace")
                                        .bg(crate::theme::nsh::card)
                                        .text_color(crate::theme::nsh::foreground),
                                )
                                .on_change(move |v: &str| {
                                    let _ = on_change_parts.set_value(v);
                                }),
                        )
                        .child(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(view().flex().flex_1().child(save_btn))
                                .child(named(
                                    w,
                                    "focus:params:config_cancel".into(),
                                    Some("ui.config_draft".into()),
                                    Some(json!({"cancel": true})),
                                    cancel_parts.bind_trigger(
                                        view()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_center()
                                            .flex_1()
                                            .h(px(22.))
                                            .cursor(Cursor::Pointer)
                                            .bg(crate::theme::nsh::card)
                                            .border(px(1.))
                                            .border_color(crate::theme::nsh::border)
                                            .hover(|v| v.bg(crate::theme::nsh::secondary))
                                            .child(
                                                text("Cancel")
                                                    .text_size(px(t.text_micro))
                                                    .text_color(crate::theme::nsh::dim),
                                            ),
                                    ),
                                )),
                        );
                    list = list.child(pane(w, "focus:params:config_draft", draft_card));
                }

                // Base row indicator.
                let base_active = active.is_none();
                list = list.child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .h(px(28.))
                        .px(px(12.))
                        .border_b(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(
                            text("base")
                                .font_family("monospace")
                                .text_size(px(t.text_caption))
                                .font_weight(if base_active {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(move || {
                                    if base_active {
                                        crate::theme::nsh::foreground()
                                    } else {
                                        crate::theme::nsh::dim()
                                    }
                                }),
                        )
                        .child(
                            text(if base_active { "✓" } else { "" })
                                .text_size(px(t.text_caption))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(crate::theme::nsh::accent_ink),
                        ),
                );

                for name in configs {
                    let is_active = active.as_deref() == Some(name.as_str());
                    let activate_name = name.clone();
                    let handle = format!("inspector:config:{name}");
                    let activate_parts = use_button_parts(ButtonPartsConfig::new(
                        format!("cadio.{handle}"),
                        name.clone(),
                        move || w.run("doc.activate_configuration", json!({"name": activate_name})),
                    ));
                    let activate_btn = named(
                        w,
                        handle,
                        Some("doc.activate_configuration".into()),
                        Some(json!({"name": name})),
                        activate_parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .cursor(Cursor::Pointer)
                                .child(
                                    text(name.clone())
                                        .truncate()
                                        .min_w_0()
                                        .text_size(px(t.text_caption))
                                        .font_weight(if is_active {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(move || {
                                            if is_active {
                                                crate::theme::nsh::foreground()
                                            } else {
                                                crate::theme::nsh::dim()
                                            }
                                        }),
                                )
                                .child(
                                    text(if is_active { "✓" } else { "" })
                                        .text_size(px(t.text_caption))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(crate::theme::nsh::accent_ink),
                                ),
                        ),
                    );
                    let remove_name = name.clone();
                    let remove_handle = format!("inspector:config:remove:{name}");
                    let remove_parts = use_button_parts(ButtonPartsConfig::new(
                        format!("cadio.{remove_handle}"),
                        format!("Remove {name}"),
                        move || w.run("doc.remove_configuration", json!({"name": remove_name})),
                    ));
                    let remove_btn = named(
                        w,
                        remove_handle,
                        Some("doc.remove_configuration".into()),
                        Some(json!({"name": name})),
                        remove_parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .h(px(20.))
                                .px(px(5.))
                                .cursor(Cursor::Pointer)
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text("Remove")
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::muted_foreground),
                                ),
                        ),
                    );
                    list = list.child(
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .h(px(28.))
                            .px(px(12.))
                            .gap(px(6.))
                            .border_b(px(1.))
                            .border_color(crate::theme::nsh::border)
                            .hover(|v| v.bg(crate::theme::nsh::secondary))
                            .child(activate_btn)
                            .child(remove_btn),
                    );
                }

                pane(w, "focus:params:configs_panel", list)
            })),
    )
}
