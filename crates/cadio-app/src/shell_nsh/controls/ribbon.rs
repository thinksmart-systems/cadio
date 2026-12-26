//! Native presentation of the shared command table. Menus sit above the window
//! independently of the scrolling tool strip so that rows remain clickable.
use super::*;
use crate::{
    icons::{CadioIcon, resolve_semantic_svg, ribbon_tile_icon},
    ribbon::{self, RibbonItem, RibbonMenu, RibbonSlot, RibbonTab},
    theme::Tokens,
};
use nsh_ui_sdk::{
    AgentItem, PopoverPartsConfig, TabsPartsConfig, use_popover_parts, use_tabs_parts,
};
use std::collections::BTreeSet;

/// A layout measurement already includes the scroll offset at the instant
/// it was requested. Retain its content coordinate so scrolling alone can
/// update Cadio's window-coordinate handles without remeasuring every tile.
#[derive(Clone, Default)]
pub(super) struct ScrollGeometry {
    offset: std::rc::Rc<std::cell::Cell<f32>>,
    content_x: std::rc::Rc<std::cell::RefCell<std::collections::BTreeMap<String, f32>>>,
}
impl ScrollGeometry {
    pub(super) fn offset(&self) -> f32 {
        self.offset.get()
    }
    pub(super) fn measure(&self, name: &str, page_x: f32, at: f32) -> f32 {
        let x = page_x + at;
        self.content_x.borrow_mut().insert(name.into(), x);
        x - self.offset.get()
    }
    pub(super) fn remove(&self, name: &str) {
        self.content_x.borrow_mut().remove(name);
    }
    pub(super) fn scroll(&self, w: Window, offset: f32) {
        self.offset.set(offset);
        w.state.with(|s| {
            let mut s = s.borrow_mut();
            for (name, x) in self.content_x.borrow().iter() {
                if let Some(h) = s.handles.get_mut(name) {
                    h.x = x - offset;
                }
            }
        });
    }
}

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
    let v = s.session().view();
    match id {
        "ui.task" => s.task.as_ref().is_some_and(|t| t.command == value),
        "view.style" => v.display().label() == value,
        "view.material" => v.material().label() == value,
        "view.toggle_grid" => v.grid(),
        "view.projection" => v.camera().projection() == cadio_viewer::Projection::Orthographic,
        "view.render_mode" => v.render_mode() == cadio_viewer::RenderMode::StudioRt,
        "view.section" => v.section().enabled,
        "view.explode" => v.explode() > 0.,
        "view.named" => {
            use cadio_viewer::NamedView::*;
            let axis = match value {
                "iso" => Iso,
                "front" => Front,
                "right" => Right,
                "top" => Top,
                _ => return false,
            };
            let mut c = cadio_viewer::CameraState::default();
            c.set_named_view(axis);
            let dy = (v.camera().yaw() - c.yaw()).rem_euclid(std::f32::consts::TAU);
            dy.min(std::f32::consts::TAU - dy) < 1e-3
                && (v.camera().pitch() - c.pitch()).abs() < 1e-3
        }
        "select.filter" => {
            use cadio_viewer::PickFilter::*;
            matches!(
                (v.selection().filter(), value),
                (Both, "both") | (Faces, "faces") | (Edges, "edges")
            )
        }
        "sketch.begin" => s.sketch_open(),
        "ui.drawing_view" => s.drawing().is_open(),
        "ui.toggle_agent" => s.agent_open,
        "ui.toggle_bom" => s.panels().bom,
        "ui.toggle_measure" => s.panels().measure,
        "ui.toggle_text" => s.panels().source,
        "ui.toggle_diff" => s.review().open,
        _ => false,
    }
}

pub(super) fn menu_button(w: Window, menu: RibbonMenu, name: &str, label: &str) -> View {
    let t = w.colors();
    let action = move || {
        w.workbench_event(|s| {
            s.toggle_ribbon_menu(menu);
            Ok(())
        });
        Ok(())
    };
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label,
        action,
    ));
    let open = computed(move || {
        w.changed.get();
        w.read(|s| s.ribbon_menu == Some(menu))
    });
    let mut body = row()
        .flex_shrink_0()
        .h(px(if menu == RibbonMenu::Export {
            24.
        } else {
            t.tile_height
        }))
        .px(px(4.))
        .rounded(px(t.radius_control))
        .bg(move || {
            if open.get() {
                crate::theme::nsh::accent_soft()
            } else {
                crate::theme::nsh::card()
            }
        })
        .hover(move |v| v.bg(crate::theme::nsh::secondary))
        .active(move |v| v.bg(crate::theme::nsh::pressed));
    if menu == RibbonMenu::Export {
        body = super::hover_warmup::attach_tooltip(
            body.w(px(34.))
                .gap(px(1.))
                .justify_center()
                .child(glyph(&t, CadioIcon::ExportStep, false, 15.))
                .child(glyph(&t, CadioIcon::ChevronDown, false, 10.)),
            t,
            "Export".into(),
        );
    } else {
        body = body.child(
            text(label.to_owned())
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground),
        );
    }
    let control = parts.bind_trigger(body);
    // The published action for these two presentation handles is system.press.
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(json!({"name":name})),
        control,
    )
}

fn tile(w: Window, item: RibbonItem, tier: Tier) -> Option<View> {
    let info: ribbon::ResolvedTile = w.read(|s| {
        ribbon::resolve_item(&s.registry, s.session(), item, |id, v| current(s, id, v))
    })?;
    Some(resolved(w, info, tier, false))
}

fn resolved(w: Window, info: ribbon::ResolvedTile, tier: Tier, contextual: bool) -> View {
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
        if id == "view.named" {
            w.camera_rev.get();
        }
        if contextual {
            info.chosen
        } else {
            w.read(|s| current(s, id, &active_value))
        }
    });
    let enabled = computed(move || {
        w.command_context.get();
        if contextual {
            info.available
        } else {
            w.read(|s| s.command_available(command))
        }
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
    let hero = matches!(tier, Tier::Hero);
    let menu = matches!(tier, Tier::Menu);
    let body = if hero {
        col()
            .items_center()
            .justify_center()
            .min_w(px(t.tile_width))
            .h(px(t.tile_height))
            .gap(px(2.))
            .px(px(4.))
    } else {
        row()
            .h(px(if menu { 25. } else { t.tile_compact_height }))
            .gap(px(4.))
            .px(px(4.))
    };
    let icon = ribbon_tile_icon(command, &info.glyph_params);
    let body = body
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
            glyph(&t, icon, chosen, if hero { 26. } else { 19. }).opacity(if enabled {
                1.
            } else {
                0.42
            })
        }));
    let shortcut = w
        .read(|s| s.registry.get(command).and_then(|c| c.shortcut))
        .map(super::super::shortcuts::label);
    let hint = shortcut.map_or_else(|| info.label.to_owned(), |k| format!("{}  {k}", info.label));
    let body = if matches!(tier, Tier::Icon) {
        super::hover_warmup::attach_tooltip(body.w(px(27.)).px(px(0.)).justify_center(), t, hint)
    } else {
        super::hover_warmup::attach_tooltip(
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
                    .text_size(px(if hero || menu {
                        t.text_caption
                    } else {
                        t.text_ui
                    })),
            ),
            t,
            hint,
        )
    };
    named(
        w,
        info.name,
        Some(id.into()),
        Some(info.params),
        parts.bind_trigger(body),
    )
}

#[derive(Clone, Copy)]
enum Tier {
    Hero,
    Icon,
    Compact,
    Menu,
}

fn slot(w: Window, slot: RibbonSlot, placed: &mut BTreeSet<&'static str>) -> Option<View> {
    let mut add = |it: RibbonItem, tier| {
        let (RibbonItem::Command(id) | RibbonItem::Trigger(id) | RibbonItem::Preset(id, _)) = it;
        placed.insert(id);
        tile(w, it, tier)
    };
    match slot {
        RibbonSlot::Hero(it) => add(it, Tier::Hero),
        RibbonSlot::SplitHero {
            primary,
            menu,
            caret_name,
        } => Some(
            row()
                .child(add(primary, Tier::Hero)?)
                .child(menu_button(w, menu, caret_name, "▾")),
        ),
        RibbonSlot::Stack(pair) => {
            let mut tiles = pair
                .into_iter()
                .flatten()
                .filter_map(|it| add(it, Tier::Compact))
                .peekable();
            tiles.peek()?;
            Some(tiles.fold(col().gap(px(2.)).flex_shrink_0(), View::child))
        }
    }
}

fn group(
    w: Window,
    key: &str,
    label: &str,
    slots: impl Iterator<Item = RibbonSlot>,
    placed: &mut BTreeSet<&'static str>,
) -> Option<View> {
    let mut slots = slots.filter_map(|s| slot(w, s, placed)).peekable();
    slots.peek()?;
    let strip = slots.fold(row().items_start().gap(px(4.)).flex_shrink_0(), View::child);
    Some(section_container(w, key, label, strip))
}
fn section_container(w: Window, key: &str, label: &str, strip: View) -> View {
    let t = w.colors();
    pane(
        w,
        format!("ribbon:section:{key}"),
        col()
            .items_center()
            .justify_between()
            .flex_shrink_0()
            .h(px(t.ribbon_tiles_height - 6.))
            .px(px(6.))
            .bg(crate::theme::nsh::card)
            .child(strip)
            .child(
                text(label.to_owned())
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground),
            ),
    )
}

#[path = "ribbon_compact.rs"]
mod compact;

pub(super) fn render(w: Window, inspector: Memo<bool>) -> View {
    provide_agent_scope(AgentScope::section("ribbon"));
    let t = w.colors();
    let active = w.read(|s| match s.ribbon.as_str() {
        "View" => RibbonTab::View,
        "Inspect" => RibbonTab::Inspect,
        "Sketch" => RibbonTab::Sketch,
        "Drawing" => RibbonTab::Drawing,
        _ => RibbonTab::Model,
    });
    let full = w.read(|s| s.workspace.expanded);
    let layout = workspace::layout(w);
    let divider = || {
        view()
            .w(px(1.))
            .h(px(15.))
            .mx(px(4.))
            .bg(crate::theme::nsh::border)
    };
    let mut pages = (0..ribbon::TABS.len())
        .map(RibbonTab::from_base_index)
        .collect::<Vec<_>>();
    if w.read(|s| s.sketch_open()) {
        pages.push(RibbonTab::Sketch);
    }
    if w.read(|s| s.drawing().is_open()) {
        pages.push(RibbonTab::Drawing);
    }
    let tab_items: Vec<AgentItem> = pages
        .iter()
        .map(|tab| AgentItem::new(tab.label(), tab.label()))
        .collect();
    let tabs_parts = use_tabs_parts(TabsPartsConfig::new(
        "cadio.ribbon:tabs",
        "Ribbon tabs",
        tab_items,
        move || w.read(|s| s.ribbon.clone()),
        move |tab| w.run("ui.tab", json!({"tab": tab})),
    ));
    let mut tabs = tabs_parts.bind_list_with_presence(
        row()
            .h(px(crate::theme::TOOL_ROW))
            .w_full()
            .gap(px(2.))
            .px(px(7.))
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .flex_shrink_0()
            .bg(crate::theme::nsh::card)
            .child(dynamic(move || {
                workspace::action(w, "workspace:browser", "◧", layout.get().browser).w(px(29.))
            }))
            .child(divider())
            .child(if w.read(|s| s.sketch_open()) {
                button(
                    w,
                    "appbar:undo",
                    "Undo sketch change",
                    "sketch.undo_point",
                    json!({}),
                )
            } else {
                button(w, "appbar:undo", "Undo", "edit.undo", json!({}))
            })
            .child(button(w, "appbar:redo", "Redo", "doc.redo", json!({}))),
    );
    if !full && active == RibbonTab::Model {
        tabs = tabs.child(divider());
    }
    for tab in pages.into_iter().filter(|_| full) {
        let label = tab.label();
        let chosen = active == tab;
        let name = format!("ribbon:tab:{label}");
        let p = json!({"tab":label});
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.{name}"),
            label,
            move || w.run("ui.tab", json!({"tab":label})),
        ));
        let v = col()
            .justify_between()
            .h(px(t.tabs_height))
            .min_w(px(match tab {
                RibbonTab::Model => 64.,
                RibbonTab::View => 52.,
                RibbonTab::Inspect => 62.,
                RibbonTab::Sketch => 64.,
                RibbonTab::Drawing => 70.,
            }))
            .flex_shrink_0()
            .bg(crate::theme::nsh::card)
            .hover(move |v| v.bg(crate::theme::nsh::secondary))
            .child(
                row().flex_1().justify_center().px(px(12.)).child(
                    text(label)
                        .text_size(px(t.text_ui))
                        .font_weight(
                            if chosen || matches!(tab, RibbonTab::Sketch | RibbonTab::Drawing) {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            },
                        )
                        .text_color(crate::theme::nsh::foreground),
                ),
            )
            .child(view().w_full().h(px(2.)).bg(move || {
                if chosen {
                    crate::theme::nsh::accent()
                } else {
                    crate::theme::nsh::card()
                }
            }));
        tabs = tabs.child(named(
            w,
            name,
            Some("ui.tab".into()),
            Some(p),
            parts.bind_trigger(v),
        ));
    }
    if !full {
        if active == RibbonTab::Sketch {
            tabs = tabs.child(sketch::bar(w, inspector))
        } else if active == RibbonTab::Drawing {
            tabs = tabs
                .child(super::super::drawing::tools(w))
                .child(view().flex_1());
        } else {
            tabs = tabs.child(compact::tools(w, active));
        }
    } else {
        tabs = tabs.child(view().flex_1());
    }
    {
        tabs = tabs.child(workspace::action(
            w,
            "workspace:ribbon",
            if full { "Less" } else { "•••" },
            full,
        ));
    }
    tabs = tabs.child(workspace::docks(w));
    if !full {
        return tabs;
    }
    if active == RibbonTab::Drawing {
        return col().child(tabs).child(
            row()
                .px(px(8.))
                .bg(crate::theme::nsh::card)
                .child(super::super::drawing::tools(w)),
        );
    }
    let selection = computed(move || {
        w.changed.get();
        w.read(|s| (s.active_tab_id(), s.session().selected_feature_ids()))
    });
    let sketch = computed(move || {
        w.changed.get();
        w.read(|s| {
            if active == RibbonTab::Sketch {
                s.sketch_draft().map(|d| d.ribbon(s.sketch_grid_snap))
            } else {
                None
            }
        })
    });
    let geometry = ScrollGeometry::default();
    let sampled = geometry.clone();
    let hover_group = super::hover_warmup::HoverGroup::new();
    let sections = dynamic(move || {
        provide_context(sampled.clone());
        provide_context(hover_group.clone());
        selection.get();
        let mut placed = BTreeSet::new();
        if active == RibbonTab::Model {
            placed.extend(ribbon::MODEL_PLACED_OFF_RIBBON.iter().copied());
        }
        let mut sections = row()
            .items_start()
            .h(px(t.ribbon_tiles_height))
            .gap(px(4.))
            .px(px(4.));
        let mut separated = false;
        let mut add = |strip: View, section: View| {
            let strip = if separated {
                strip.child(
                    view()
                        .w(px(1.))
                        .h(px(t.ribbon_tiles_height - 8.))
                        .mt(px(4.))
                        .bg(crate::theme::nsh::border)
                        .flex_shrink_0(),
                )
            } else {
                separated = true;
                strip
            };
            strip.child(section)
        };
        let contextual = if let Some(state) = sketch.get() {
            w.read(|s| ribbon::sketch_sections(&s.registry, s.session(), &state))
        } else {
            Vec::new()
        };
        for section in contextual {
            let mut strip = row().gap(px(4.)).items_start();
            for slot in section.slots {
                strip = strip.child(match slot {
                    ribbon::ContextualSlot::Hero(tile) => resolved(w, tile, Tier::Hero, true),
                    ribbon::ContextualSlot::Stack(items) => {
                        items.into_iter().fold(col().gap(px(2.)), |c, t| {
                            c.child(resolved(w, t, Tier::Compact, true))
                        })
                    }
                });
            }
            sections = add(
                sections,
                section_container(w, section.key, section.label, strip),
            );
        }
        for g in ribbon::tab_sections(active) {
            if let Some(v) = group(w, g.key, g.label, g.slots.iter().copied(), &mut placed) {
                sections = add(sections, v);
            }
        }
        for (g, items) in w.read(|s| ribbon::collect_overflow_items(&s.registry, active, &placed)) {
            let slots = items.chunks(2).map(|it| {
                if it.len() == 1 {
                    RibbonSlot::Hero(it[0])
                } else {
                    RibbonSlot::Stack([Some(it[0]), Some(it[1])])
                }
            });
            if let Some(v) = group(w, &format!("{g:?}"), g.label(), slots, &mut placed) {
                sections = add(sections, v);
            }
        }
        pane(w, "ribbon:commands", sections)
    });
    col()
        .flex_shrink_0()
        .w_full()
        .bg(crate::theme::nsh::card)
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(tabs)
        .child(
            view().py(px(4.)).child(
                scroll()
                    .horizontal()
                    .test_id("ribbon:scroll")
                    .on_scroll(move |event: &ScrollEvent| geometry.scroll(w, event.offset.x.0))
                    .w_full()
                    .h(px(t.ribbon_tiles_height))
                    .child(sections),
            ),
        )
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
        let (handle, list, popover) = match menu {
            RibbonMenu::Export => ("appbar:export", ribbon::EXPORT_MENU_ITEMS, &export_popover),
            RibbonMenu::Boolean => (
                "toolbar:dropdown:boolean",
                ribbon::BOOLEAN_MENU_ITEMS,
                &boolean_popover,
            ),
        };
        let focus_export = menu == RibbonMenu::Export && w.read(Workbench::focus_mode);
        let menu_w = if focus_export { 184.0_f32 } else { 168.0_f32 };
        let (x, y) = w.read(|s| {
            let focus = s.focus_mode();
            if menu == RibbonMenu::Export && focus {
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
            } else if let Some(h) = s.handles.get(handle) {
                (h.x, h.y + h.height + 2.)
            } else if menu == RibbonMenu::Export
                && let Some(h) = s.handles.get("appbar:topbar_export")
            {
                (
                    h.x.min((s.window_width - menu_w - 8.0).max(0.)),
                    h.y + h.height + 4.,
                )
            } else {
                (
                    8.,
                    t.app_bar_height + t.tabs_height + t.ribbon_tiles_height + 10.,
                )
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
        if focus_export {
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
                    tile(
                        w,
                        if id == cadio_model::commands::PARTITION {
                            RibbonItem::Trigger(id)
                        } else {
                            RibbonItem::Command(id)
                        },
                        Tier::Menu,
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
