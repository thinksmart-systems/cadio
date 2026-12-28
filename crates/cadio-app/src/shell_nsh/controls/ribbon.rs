//! Shared vector glyph helper, button icon mapping, and top-bar Export menu overlay.
use super::*;
use crate::{
    icons::{CadioIcon, resolve_semantic_svg, ribbon_tile_icon},
    ribbon::{self, RibbonItem, RibbonMenu},
    theme::Tokens,
};
use nsh_ui_sdk::{PopoverPartsConfig, use_popover_parts};

pub(in crate::shell_nsh) fn glyph(t: &Tokens, icon: CadioIcon, chosen: bool, size: f32) -> View {
    let markup = match icon.semantic_svg() {
        Some(template) => resolve_semantic_svg(template, t, chosen),
        None => {
            let c = if chosen { t.accent_ink } else { t.ink };
            icon.svg().replace(
                "currentColor",
                &format!(
                    "#{:02x}{:02x}{:02x}",
                    (c.r * 255.).round() as u8,
                    (c.g * 255.).round() as u8,
                    (c.b * 255.).round() as u8
                ),
            )
        }
    };
    view()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .pointer_events(nsh_core::PointerEvents::None)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(&markup))
                .w_full()
                .h_full(),
        )
}

pub(super) fn button_icon(name: &str, id: &str, p: &Value) -> Option<CadioIcon> {
    Some(match name {
        _ if name.starts_with("appbar:tab:close:") => CadioIcon::Close,
        "history:start" => CadioIcon::ChevronsLeft,
        "history:back" => CadioIcon::ChevronLeft,
        "history:forward" => CadioIcon::ChevronRight,
        "history:finish" => CadioIcon::ChevronsRight,
        "status:filter" => CadioIcon::SelectPointer,
        "appbar:theme" => CadioIcon::Sun,
        "appbar:switcher" => CadioIcon::Menu,
        "appbar:palette" => CadioIcon::Search,
        "start:open" => CadioIcon::FolderOpen,
        "start:import" => CadioIcon::FolderOpen,
        "start:example" => CadioIcon::ExtrudeBody,
        "start:assembly" => CadioIcon::DisplayLayers,
        _ if name.starts_with("operation:bore:") => ribbon_tile_icon("doc.cut_hole", p),
        "tool:isolate" | "inspect:isolate" => CadioIcon::Isolate,
        "tool:show_all" | "inspect:restore" => CadioIcon::Unisolate,
        "tool:style" => CadioIcon::DisplayLayers,
        "tool:select" => CadioIcon::SelectPointer,
        "tool:section" => CadioIcon::SectionPlane,
        "tool:explode" => CadioIcon::ExplodeView,
        "tool:import" => CadioIcon::FolderOpen,
        "context:action:union" => CadioIcon::BooleanUnion,
        "context:action:difference" => CadioIcon::BooleanSubtract,
        "context:action:intersection" => CadioIcon::BooleanIntersect,
        "context:action:source" => CadioIcon::SourceCode,
        "context:action:clash" => CadioIcon::FitTolerance,
        "context:action:apply" => CadioIcon::Commit,
        "context:action:cancel" => CadioIcon::Cancel,
        "context:action:preview" => CadioIcon::Eye,
        "context:action:isolate" => CadioIcon::Isolate,
        "context:action:restore" => CadioIcon::Unisolate,
        _ if name.starts_with("context:action:") => {
            ribbon_tile_icon(p["command"].as_str().unwrap_or(id), p)
        }
        "tool:box" => CadioIcon::BoxSelect,
        "appbar:open" => CadioIcon::FolderOpen,
        "appbar:save" => CadioIcon::Save,
        "appbar:undo" => CadioIcon::Undo,
        "appbar:redo" => CadioIcon::Redo,
        "appbar:new_tab" => CadioIcon::Plus,
        _ if name.starts_with("tree:vis:") => {
            if p["hidden"] == Value::Bool(true) {
                CadioIcon::Eye
            } else {
                CadioIcon::EyeOff
            }
        }
        "nav:fit" => CadioIcon::ZoomFit,
        "nav:normal_to" => CadioIcon::NormalTo,
        "nav:section" => CadioIcon::SectionPlane,
        "nav:measure" => CadioIcon::Measure,
        "nav:grid" => CadioIcon::ViewGrid,
        "nav:box_select" => CadioIcon::BoxSelect,
        "nav:gizmo" => CadioIcon::AxisTriad,
        "nav:explode" => CadioIcon::ExplodeView,
        "sketch:arc"
        | "sketch:snap"
        | "sketch:construction"
        | "sketch:project_pick"
        | "sketch:offset"
        | "sketch:undo" => ribbon_tile_icon(id, p),
        _ if name.starts_with("sketch:tool:") || name.contains(":constrain:") => {
            ribbon_tile_icon(id, p)
        }
        _ => return None,
    })
}

fn current(s: &Workbench, id: &str, value: &str) -> bool {
    match id {
        "ui.task" => s.task.as_ref().is_some_and(|t| t.command == value),
        "ui.drawing_view" => s.drawing().is_open(),
        _ => false,
    }
}

fn menu_tile(w: Window, item: RibbonItem) -> Option<View> {
    let info: ribbon::ResolvedTile = w.read(|s| {
        ribbon::resolve_item(&s.registry, s.session(), item, |id, v| current(s, id, v))
    })?;
    let t = w.colors();
    let id = info.target;
    let command = info.glyph_id;
    let active_value = if id == "ui.task" {
        command.to_owned()
    } else {
        info.params
            .as_object()
            .and_then(|o| o.values().next())
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let active = computed(move || {
        w.changed.get();
        w.read(|s| current(s, id, &active_value))
    });
    let enabled = computed(move || {
        w.command_context.get();
        w.read(|s| s.command_available(command))
    });
    let params = info.params.clone();
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{}", info.name), info.label, move || {
            if !enabled.get_untracked() {
                return Err("command is unavailable".into());
            }
            w.run(id, params.clone())
        })
        .disabled_fn(move || !enabled.get()),
    );
    let icon = ribbon_tile_icon(command, &info.glyph_params);
    let body = row()
        .h(px(25.))
        .gap(px(4.))
        .px(px(4.))
        .flex_shrink_0()
        .rounded(px(t.radius_control))
        .bg(move || {
            if active.get() {
                crate::theme::nsh::accent_soft()
            } else {
                crate::theme::nsh::card()
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if active.get() {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .active(move |v| v.bg(crate::theme::nsh::pressed))
        .child(dynamic(move || {
            let chosen = active.get();
            let enabled = enabled.get();
            glyph(&t, icon, chosen, 19.).opacity(if enabled { 1. } else { 0.42 })
        }));
    let shortcut = w
        .read(|s| s.registry.get(command).and_then(|c| c.shortcut))
        .map(super::super::shortcuts::label);
    let hint = shortcut.map_or_else(|| info.label.to_owned(), |k| format!("{}  {k}", info.label));
    let body = super::hover_warmup::attach_tooltip(
        body.child(
            text(info.label)
                .text_color(move || {
                    if active.get() {
                        crate::theme::nsh::accent_ink()
                    } else if enabled.get() {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::muted_foreground()
                    }
                })
                .text_size(px(t.text_caption)),
        ),
        t,
        hint,
    );
    Some(named(
        w,
        info.name,
        Some(id.into()),
        Some(info.params),
        parts.bind_trigger(body),
    ))
}

pub(super) fn menu_overlay(w: Window) -> impl IntoElement {
    let active = computed(move || {
        w.changed.get();
        w.read(|s| s.ribbon_menu)
    });
    let export_popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.ribbon:popover:export",
        "Export menu",
        move || w.read(|s| s.ribbon_menu == Some(RibbonMenu::Export)),
        move |open| {
            w.workbench_event(|s| {
                s.ribbon_menu = open.then_some(RibbonMenu::Export);
                Ok(())
            });
        },
    ));
    let boolean_popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.ribbon:popover:boolean",
        "Boolean menu",
        move || w.read(|s| s.ribbon_menu == Some(RibbonMenu::Boolean)),
        move |open| {
            w.workbench_event(|s| {
                s.ribbon_menu = open.then_some(RibbonMenu::Boolean);
                Ok(())
            });
        },
    ));
    dynamic(move || {
        let Some(menu) = active.get() else {
            return view().hidden();
        };
        let t = w.colors();
        let (list, popover) = match menu {
            RibbonMenu::Export => (ribbon::EXPORT_MENU_ITEMS, &export_popover),
            RibbonMenu::Boolean => (ribbon::BOOLEAN_MENU_ITEMS, &boolean_popover),
        };
        let is_export = menu == RibbonMenu::Export;
        let menu_w = if is_export { 184.0_f32 } else { 168.0_f32 };
        let (x, y) = w.read(|s| {
            if is_export {
                if let Some(h) = s.handles.get("appbar:topbar_export") {
                    let right_aligned = (h.x + h.width - menu_w).max(8.0);
                    let clamped_x = right_aligned.min((s.window_width - menu_w - 8.0).max(8.0));
                    (clamped_x, h.y + h.height + 4.0)
                } else {
                    (
                        (s.window_width - menu_w - 140.0).max(8.0),
                        t.app_bar_height + 4.0,
                    )
                }
            } else {
                (8., t.app_bar_height + 4.)
            }
        });
        let mut container = col()
            .absolute()
            .left(px(x.max(0.)))
            .top(px(y))
            .w(px(menu_w))
            .p(px(3.))
            .rounded(px(t.radius_card))
            .border_1()
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::card);
        if is_export {
            let drawing_open = w.read(|s| s.drawing().is_open());
            let drawing_parts = use_button_parts(ButtonPartsConfig::new(
                "cadio.focus:export:drawing",
                "2D Drawing",
                move || {
                    w.workbench_event(|s| {
                        s.ribbon_menu = None;
                        Ok(())
                    });
                    w.run("ui.drawing_view", json!({}))
                },
            ));
            let drawing_row = named(
                w,
                "focus:export:drawing".into(),
                Some("ui.drawing_view".into()),
                Some(json!({})),
                drawing_parts.bind_trigger(
                    row()
                        .w_full()
                        .h(px(27.))
                        .px(px(6.))
                        .gap(px(6.))
                        .cursor(Cursor::Pointer)
                        .bg(move || {
                            if drawing_open {
                                crate::theme::nsh::accent_soft()
                            } else {
                                AdaptiveColor::TRANSPARENT
                            }
                        })
                        .hover(move |v| {
                            v.bg(move || {
                                if drawing_open {
                                    crate::theme::nsh::accent_soft()
                                } else {
                                    crate::theme::nsh::secondary()
                                }
                            })
                        })
                        .active(|v| v.bg(crate::theme::nsh::pressed))
                        .child(glyph(&t, CadioIcon::Drawing, drawing_open, 16.))
                        .child(
                            text("2D Drawing")
                                .flex_1()
                                .text_size(px(t.text_caption))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    if drawing_open {
                                        crate::theme::nsh::accent_ink()
                                    } else {
                                        crate::theme::nsh::foreground()
                                    }
                                }),
                        )
                        .child(text("↗").text_size(px(t.text_caption)).text_color(move || {
                            if drawing_open {
                                crate::theme::nsh::accent_ink()
                            } else {
                                crate::theme::nsh::muted_foreground()
                            }
                        })),
                ),
            );
            container = container.child(drawing_row).child(
                view()
                    .w_full()
                    .h(px(1.))
                    .my(px(3.))
                    .bg(crate::theme::nsh::border),
            );
        }
        let card = popover.bind_content(
            list.iter()
                .filter_map(|&id| {
                    menu_tile(
                        w,
                        if id == cadio_model::commands::PARTITION {
                            RibbonItem::Trigger(id)
                        } else {
                            RibbonItem::Command(id)
                        },
                    )
                })
                .fold(container, View::child),
        );
        view()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .z_index(35)
            .child(popover.bind_backdrop(view().absolute().w_full().h_full()))
            .child(pane(w, format!("ribbon:menu:{}", menu.as_str()), card))
    })
}
