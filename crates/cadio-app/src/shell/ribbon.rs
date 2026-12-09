//! Declarative CAD workflow Ribbon with two-tier Hero + 2-row Compact tiles,
//! split-button dropdowns, contextual Sketch & Drawing tabs, registry fallback
//! coverage, active tab underline, and stateful highlighting.

use std::collections::BTreeSet;

use gpui_kit::component::Sizable as _;
use gpui_kit::{
    FontWeight, IntoElement, MouseButton, Pixels, SharedString, Size, div, prelude::*, px,
};
use serde_json::{Value, json};

use crate::handles::{named, named_command, named_disabled, named_div};
use crate::session::{Group, HandleInfo};
use crate::theme::Tokens;

use super::icons::cad_icon;
use super::sketch::SketchTool;
use super::{CadioIcon, Shell, icon, tile_glyph};

pub(super) const TABS: [&str; 3] = ["Model", "View", "Inspect"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum RibbonTab {
    #[default]
    Model,
    View,
    Inspect,
    Sketch,
    Drawing,
}

impl RibbonTab {
    pub(super) const fn from_base_index(index: usize) -> Self {
        match index {
            1 => Self::View,
            2 => Self::Inspect,
            _ => Self::Model,
        }
    }

    pub(super) const fn base_index(self) -> usize {
        match self {
            Self::Model => 0,
            Self::View => 1,
            Self::Inspect => 2,
            Self::Sketch | Self::Drawing => 0,
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Model => "Model",
            Self::View => "View",
            Self::Inspect => "Inspect",
            Self::Sketch => "Sketch",
            Self::Drawing => "Drawing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RibbonMenu {
    Export,
    Boolean,
}

impl RibbonMenu {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Export => "export",
            Self::Boolean => "boolean",
        }
    }
}

#[derive(Clone, Copy)]
enum RibbonItem {
    Command(&'static str),
    Trigger(&'static str),
    Preset(&'static str, &'static str),
}

#[derive(Clone, Copy)]
enum RibbonSlot {
    Hero(RibbonItem),
    SplitHero {
        primary: RibbonItem,
        menu: RibbonMenu,
        caret_name: &'static str,
    },
    Stack([Option<RibbonItem>; 2]),
}

struct RibbonSection {
    key: &'static str,
    label: &'static str,
    slots: &'static [RibbonSlot],
}

#[derive(Clone, Copy)]
struct OverflowCommand {
    id: &'static str,
    group: Group,
    preset_count: usize,
}

struct ResolvedTile {
    name: SharedString,
    target: &'static str,
    params: Value,
    label: &'static str,
    glyph_id: &'static str,
    glyph_params: Value,
    available: bool,
    chosen: bool,
}

const fn cmd(id: &'static str) -> RibbonItem {
    RibbonItem::Command(id)
}

const fn trigger(id: &'static str) -> RibbonItem {
    RibbonItem::Trigger(id)
}

const fn preset(id: &'static str, value: &'static str) -> RibbonItem {
    RibbonItem::Preset(id, value)
}

const fn hero(id: &'static str) -> RibbonSlot {
    RibbonSlot::Hero(cmd(id))
}

const fn hero_preset(id: &'static str, value: &'static str) -> RibbonSlot {
    RibbonSlot::Hero(preset(id, value))
}

const fn split_hero(id: &'static str, menu: RibbonMenu, caret_name: &'static str) -> RibbonSlot {
    RibbonSlot::SplitHero {
        primary: cmd(id),
        menu,
        caret_name,
    }
}

const fn stack(top: RibbonItem, bottom: RibbonItem) -> RibbonSlot {
    RibbonSlot::Stack([Some(top), Some(bottom)])
}

const MODEL_SECTIONS: &[RibbonSection] = &[
    RibbonSection {
        key: "Sketch",
        label: "Sketch",
        slots: &[hero("sketch.begin")],
    },
    RibbonSection {
        key: "Create",
        label: "Create",
        slots: &[
            hero("doc.create_body"),
            stack(cmd("doc.create_cylinder"), cmd("doc.create_slot")),
            stack(cmd("doc.revolve"), trigger("doc.sweep")),
            stack(trigger("ui.begin_loft"), trigger("doc.extrude_to_limit")),
            RibbonSlot::Stack([Some(trigger("doc.create_datum_plane")), None]),
        ],
    },
    RibbonSection {
        key: "Modify",
        label: "Modify",
        slots: &[
            hero("doc.fillet"),
            stack(trigger("ui.begin_chamfer"), trigger("ui.begin_draft")),
            stack(cmd("doc.shell"), trigger("ui.begin_push_pull")),
            stack(cmd("doc.cut_hole"), cmd("doc.union_rod")),
            RibbonSlot::Stack([Some(trigger("doc.fillet_tritangent")), None]),
        ],
    },
    RibbonSection {
        key: "Boolean",
        label: "Boolean",
        slots: &[split_hero(
            "doc.boolean",
            RibbonMenu::Boolean,
            "toolbar:dropdown:boolean",
        )],
    },
    RibbonSection {
        key: "Arrange",
        label: "Arrange",
        slots: &[
            stack(trigger("ui.begin_mirror"), trigger("ui.begin_pattern")),
            stack(cmd("doc.occurrence"), cmd("doc.fit")),
            stack(cmd("doc.set_suppressed"), cmd("doc.delete_features")),
        ],
    },
];

/// Commands intentionally omitted from the slimmed `Model` ribbon because they
/// moved to the App Bar, folded into `RibbonMenu::Boolean`, or are legacy draft
/// commands kept callable via registry/palette/CLI.
const MODEL_PLACED_OFF_RIBBON: &[&str] = &[
    // Moved to App Bar Quick Access & Export popover
    "ui.picker",
    "doc.save",
    "doc.export_step",
    "doc.export_stl",
    "doc.export_3mf",
    "doc.export_dxf",
    "doc.export_svg",
    "doc.export_pdf",
    "doc.undo",
    "doc.redo",
    // Legacy Build section
    "doc.begin_body",
    "doc.begin_cylinder",
    "doc.commit_body",
    "doc.cancel_body",
    // Folded into RibbonMenu::Boolean
    "doc.combine_union",
    "doc.combine_removal",
    "doc.combine_intersection",
    "doc.cut",
];

const VIEW_SECTIONS: &[RibbonSection] = &[
    RibbonSection {
        key: "Orient",
        label: "Camera",
        slots: &[
            hero("view.fit"),
            stack(preset("view.named", "front"), preset("view.named", "top")),
            stack(preset("view.named", "right"), preset("view.named", "iso")),
            stack(cmd("view.projection"), cmd("view.normal_to")),
        ],
    },
    RibbonSection {
        key: "Display",
        label: "Display",
        slots: &[
            hero_preset("view.style", "shaded_edges"),
            hero_preset("view.style", "shaded"),
            stack(
                preset("view.style", "wireframe"),
                preset("view.style", "see_through"),
            ),
            stack(
                preset("view.material", "clay"),
                preset("view.material", "aluminum"),
            ),
            stack(
                preset("view.material", "slate"),
                preset("view.material", "acrylic"),
            ),
            hero("view.section"),
            hero("view.toggle_grid"),
        ],
    },
    RibbonSection {
        key: "Selection",
        label: "Selection",
        slots: &[
            stack(
                preset("select.filter", "both"),
                preset("select.filter", "faces"),
            ),
            stack(preset("select.filter", "edges"), cmd("select.clear")),
            stack(cmd("select.box_mode"), cmd("ui.escape")),
        ],
    },
    RibbonSection {
        key: "Drawing",
        label: "Drawing",
        slots: &[RibbonSlot::Hero(trigger("ui.drawing_view"))],
    },
];

const INSPECT_SECTIONS: &[RibbonSection] = &[
    RibbonSection {
        key: "Panels",
        label: "Panels",
        slots: &[
            hero("ui.toggle_measure"),
            hero("ui.toggle_bom"),
            hero("ui.toggle_diff"),
            hero("ui.toggle_text"),
            hero("ui.toggle_agent"),
        ],
    },
    RibbonSection {
        key: "Diagnostics",
        label: "Diagnostics",
        slots: &[
            stack(cmd("observe.document"), cmd("observe.ui")),
            stack(cmd("observe.handles"), cmd("system.commands")),
        ],
    },
];

const EXPORT_MENU_ITEMS: &[&str] = &[
    "doc.export_step",
    "doc.export_stl",
    "doc.export_3mf",
    "doc.export_dxf",
    "doc.export_svg",
    "doc.export_pdf",
];

const BOOLEAN_MENU_ITEMS: &[&str] = &[
    "doc.combine_union",
    "doc.combine_removal",
    "doc.combine_intersection",
    "doc.cut",
    "doc.partition",
];

fn tab_sections(tab: RibbonTab) -> &'static [RibbonSection] {
    match tab {
        RibbonTab::View => VIEW_SECTIONS,
        RibbonTab::Inspect => INSPECT_SECTIONS,
        RibbonTab::Model => MODEL_SECTIONS,
        RibbonTab::Sketch | RibbonTab::Drawing => &[],
    }
}

fn tab_groups(tab: RibbonTab) -> &'static [Group] {
    match tab {
        RibbonTab::View => &[Group::Orient, Group::Display, Group::View],
        RibbonTab::Inspect => &[Group::Observe, Group::System],
        RibbonTab::Model => &[Group::Document, Group::Modify],
        RibbonTab::Sketch | RibbonTab::Drawing => &[],
    }
}

fn resolve_item(shell: &Shell, item: RibbonItem) -> Option<ResolvedTile> {
    match item {
        RibbonItem::Command(id) => {
            let command = shell.registry.get(id)?;
            if !command.on_tile {
                return None;
            }
            let available = command.available(&shell.session);
            let (name, target, params, label, glyph_params) =
                if let Some(key) = command.selection_param {
                    let params = if command.selection_is_array() {
                        let selected = shell.session.selected_feature_ids();
                        if selected.is_empty() {
                            json!({})
                        } else {
                            json!({ key: selected })
                        }
                    } else {
                        shell
                            .session
                            .selected_feature_id()
                            .map(|selected| json!({ key: selected }))
                            .unwrap_or_else(|| json!({}))
                    };
                    (
                        format!("toolbar:{id}").into(),
                        id,
                        params.clone(),
                        command.short,
                        params,
                    )
                } else if command.requires_params() {
                    (
                        format!("toolbar:{id}").into(),
                        "ui.task",
                        json!({ "command": id }),
                        command.short,
                        json!({}),
                    )
                } else {
                    (
                        format!("toolbar:{id}").into(),
                        id,
                        json!({}),
                        command.short,
                        json!({}),
                    )
                };

            let chosen = if target == "ui.task" {
                shell.task.as_ref().is_some_and(|task| task.command == id)
            } else {
                let value = params
                    .as_object()
                    .and_then(|object| object.values().next())
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                shell.is_current(id, value)
            };

            Some(ResolvedTile {
                name,
                target,
                params,
                label,
                glyph_id: id,
                glyph_params,
                available,
                chosen,
            })
        }
        RibbonItem::Trigger(id) => {
            let command = shell.registry.get(id)?;
            let available = command.available(&shell.session);
            let (target, params, chosen) = if command.requires_params()
                || matches!(
                    id,
                    "doc.sweep"
                        | "doc.create_datum_plane"
                        | "doc.extrude_to_limit"
                        | "doc.fillet_tritangent"
                        | "doc.partition"
                ) {
                (
                    "ui.task",
                    json!({ "command": id }),
                    shell.task.as_ref().is_some_and(|task| task.command == id),
                )
            } else {
                let chosen = match id {
                    "ui.begin_mirror" => shell.mirror_task.is_some(),
                    "ui.begin_pattern" => shell.pattern_task.is_some(),
                    "ui.begin_chamfer" => shell.chamfer_task.is_some(),
                    "ui.begin_draft" => shell.draft_task.is_some(),
                    "ui.begin_loft" => shell.loft_task.is_some(),
                    "ui.begin_push_pull" => shell.push_pull_task.is_some(),
                    "ui.drawing_view" => shell.drawing_view_open,
                    _ => false,
                };
                (id, json!({}), chosen)
            };
            Some(ResolvedTile {
                name: format!("toolbar:{id}").into(),
                target,
                params,
                label: command.short,
                glyph_id: id,
                glyph_params: json!({}),
                available,
                chosen,
            })
        }
        RibbonItem::Preset(id, preset_value) => {
            let command = shell.registry.get(id)?;
            if !command.on_tile {
                return None;
            }
            let preset = command.presets.iter().find(|p| p.value == preset_value)?;
            let params = preset.params();
            Some(ResolvedTile {
                name: format!("toolbar:{id}:{}", preset.value).into(),
                target: id,
                params: params.clone(),
                label: preset.label,
                glyph_id: id,
                glyph_params: params,
                available: command.available(&shell.session),
                chosen: shell.is_current(id, preset.value),
            })
        }
    }
}

fn ribbon_tile_icon(id: &str, params: &Value) -> CadioIcon {
    let value = params
        .as_object()
        .and_then(|map| map.values().next())
        .and_then(Value::as_str)
        .unwrap_or_default();
    match (id, value) {
        ("ui.begin_mirror", _) => CadioIcon::Mirror,
        ("ui.begin_pattern", _) => CadioIcon::Pattern,
        ("doc.extrude_to_limit", _) => CadioIcon::ExtrudeBody,
        ("doc.fillet_tritangent", _) => CadioIcon::Fillet,
        ("sketch.tool", "line") => CadioIcon::SketchLine,
        ("sketch.tool", "rect") => CadioIcon::SketchRect,
        ("sketch.tool", "center_rect") => CadioIcon::SketchCenterRect,
        ("sketch.tool", "circle") => CadioIcon::SketchCircle,
        ("sketch.tool", "slot") => CadioIcon::SketchSlot,
        ("sketch.tool", "trim") | ("sketch.trim", _) => CadioIcon::SketchTrim,
        ("sketch.tool", "mirror") | ("sketch.mirror", _) => CadioIcon::SketchMirror,
        ("sketch.arc", _) => CadioIcon::SketchArc,
        ("sketch.construction", _) => CadioIcon::SketchConstruction,
        ("sketch.offset", _) => CadioIcon::SketchOffset,
        (cadio_model::commands::SKETCH_EXTEND, _) => CadioIcon::SketchOffset,
        (cadio_model::commands::SKETCH_FILLET, _) => CadioIcon::Fillet,
        (cadio_model::commands::SKETCH_CHAMFER, _) => CadioIcon::Chamfer,
        ("sketch.project_edges", _)
        | ("sketch.project_reference", _)
        | ("sketch.project_picked", _) => CadioIcon::SketchProject,
        ("sketch.constrain", "horizontal") => CadioIcon::ConstrainH,
        ("sketch.constrain", "vertical") => CadioIcon::ConstrainV,
        ("sketch.constrain", "parallel") => CadioIcon::ConstrainParallel,
        ("sketch.constrain", "perpendicular") => CadioIcon::ConstrainPerpendicular,
        ("sketch.constrain", "tangent") => CadioIcon::ConstrainTangent,
        ("sketch.constrain", "equal") => CadioIcon::ConstrainEqual,
        ("sketch.constrain", "concentric") => CadioIcon::ConstrainConcentric,
        ("sketch.constrain", "fixed") => CadioIcon::ConstrainFixed,
        ("sketch.constrain", "distance") => CadioIcon::DimensionLine,
        ("sketch.constrain", "radius") => CadioIcon::ConstrainRadius,
        ("sketch.solve", _) => CadioIcon::SketchSolve,
        ("doc.export_dxf", _) => CadioIcon::ExportDxf,
        ("doc.export_svg", _) => CadioIcon::ExportSvg,
        ("doc.export_pdf", _) => CadioIcon::ExportPdf,
        _ => tile_glyph(id, params),
    }
}

fn render_tile_button(
    tile: ResolvedTile,
    hero_tier: bool,
    dark: bool,
    t: &Tokens,
    cx: &mut gpui_kit::Context<Shell>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let ink = if tile.chosen {
        t.accent_ink
    } else if tile.available {
        t.dim
    } else {
        t.muted
    };
    let bg = if tile.chosen { t.accent_soft } else { t.card };
    let border = if tile.chosen { t.accent } else { t.card };

    let glyph = cad_icon(
        ribbon_tile_icon(tile.glyph_id, &tile.glyph_params),
        if hero_tier { 24.0 } else { 16.0 },
        dark,
        tile.chosen,
        !tile.available,
        t,
    );

    let base = div()
        .id(tile.name.clone())
        .flex()
        .items_center()
        .rounded(px(t.radius_control))
        .bg(bg)
        .border_1()
        .border_color(border);

    let laid_out = if hero_tier {
        base.flex_col()
            .justify_center()
            .gap(px(2.))
            .min_w(px(t.tile_width))
            .h(px(t.tile_height))
            .px_1()
            .flex_none()
    } else {
        base.flex_row()
            .justify_start()
            .gap(px(4.))
            .w_full()
            .h(px(t.tile_compact_height))
            .px(px(4.))
    };

    let content = laid_out.child(glyph).child(
        div()
            .whitespace_nowrap()
            .text_size(px(t.text_caption))
            .text_color(ink)
            .child(tile.label),
    );

    let target = tile.target;
    let params = tile.params;
    let pressed = params.clone();
    let handle_name = tile.name.clone();
    let tip_cmd = tile.glyph_id;
    let tip_label = tile.label;
    let hover_handle = handle_name.clone();
    if tile.available {
        let interactive = content
            .cursor_pointer()
            .hover(|style| style.bg(t.hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.hovered_tip = None;
                let _ = this.call(target, pressed.clone(), cx);
                cx.notify();
            }));
        named_command(tile.name, target, params, interactive).on_hover(cx.listener(
            move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.set_tooltip_for_command(
                        hover_handle.as_ref(),
                        tip_cmd,
                        Some(tip_label),
                        false,
                        cx,
                    );
                } else {
                    this.clear_tooltip_for_handle(hover_handle.as_ref());
                }
                cx.notify();
            },
        ))
    } else {
        named_disabled(tile.name, target, params, content).on_hover(cx.listener(
            move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.set_tooltip_for_command(
                        hover_handle.as_ref(),
                        tip_cmd,
                        Some(tip_label),
                        false,
                        cx,
                    );
                } else {
                    this.clear_tooltip_for_handle(hover_handle.as_ref());
                }
                cx.notify();
            },
        ))
    }
}

fn render_split_hero(
    tile: ResolvedTile,
    menu: RibbonMenu,
    caret_name: &'static str,
    menu_open: bool,
    dark: bool,
    t: &Tokens,
    cx: &mut gpui_kit::Context<Shell>,
) -> gpui_kit::Div {
    let ink = if tile.chosen {
        t.accent_ink
    } else if tile.available {
        t.dim
    } else {
        t.muted
    };
    let bg = if tile.chosen { t.accent_soft } else { t.card };
    let border = if tile.chosen { t.accent } else { t.card };

    let primary_content = div()
        .id(tile.name.clone())
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .min_w(px(t.tile_width - 4.))
        .h(px(t.tile_height))
        .px_1()
        .rounded_l(px(t.radius_control))
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(cad_icon(
            ribbon_tile_icon(tile.glyph_id, &tile.glyph_params),
            24.0,
            dark,
            tile.chosen,
            !tile.available,
            t,
        ))
        .child(
            div()
                .whitespace_nowrap()
                .text_size(px(t.text_caption))
                .text_color(ink)
                .child(tile.label),
        );

    let target = tile.target;
    let params = tile.params;
    let pressed = params.clone();
    let tip_handle = tile.name.clone();
    let tip_cmd = tile.glyph_id;
    let tip_label = tile.label;
    let primary = if tile.available {
        named_command(
            tile.name,
            target,
            params,
            primary_content
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ribbon_menu = None;
                    this.hovered_tip = None;
                    let _ = this.call(target, pressed.clone(), cx);
                    cx.notify();
                })),
        )
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.set_tooltip_for_command(
                    tip_handle.as_ref(),
                    tip_cmd,
                    Some(tip_label),
                    false,
                    cx,
                );
            } else {
                this.clear_tooltip_for_handle(tip_handle.as_ref());
            }
            cx.notify();
        }))
    } else {
        named_disabled(tile.name, target, params, primary_content).on_hover(cx.listener(
            move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.set_tooltip_for_command(
                        tip_handle.as_ref(),
                        tip_cmd,
                        Some(tip_label),
                        false,
                        cx,
                    );
                } else {
                    this.clear_tooltip_for_handle(tip_handle.as_ref());
                }
                cx.notify();
            },
        ))
    };

    let caret_ink = if menu_open { t.accent_ink } else { t.dim };
    let caret_bg = if menu_open { t.accent_soft } else { t.card };
    let caret_border = if menu_open { t.accent } else { t.rule };
    let caret = named(
        caret_name,
        div()
            .id(caret_name)
            .flex()
            .items_center()
            .justify_center()
            .w(px(16.))
            .h(px(t.tile_height))
            .rounded_r(px(t.radius_control))
            .bg(caret_bg)
            .border_1()
            .border_color(caret_border)
            .cursor_pointer()
            .hover(|style| style.bg(t.hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.hovered_tip = None;
                this.toggle_ribbon_menu(menu);
                cx.notify();
            }))
            .child(icon(CadioIcon::ChevronDown).xsmall().text_color(caret_ink)),
    )
    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
        if *hovered {
            this.set_tooltip_for_command(caret_name, tip_cmd, Some("Options"), true, cx);
        } else {
            this.clear_tooltip_for_handle(caret_name);
        }
        cx.notify();
    }));

    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .child(primary)
        .child(caret)
}

fn render_slot(
    shell: &Shell,
    slot: RibbonSlot,
    t: &Tokens,
    cx: &mut gpui_kit::Context<Shell>,
) -> Option<gpui_kit::Div> {
    match slot {
        RibbonSlot::Hero(item) => {
            let resolved = resolve_item(shell, item)?;
            Some(
                div()
                    .flex_none()
                    .child(render_tile_button(resolved, true, shell.dark, t, cx)),
            )
        }
        RibbonSlot::SplitHero {
            primary,
            menu,
            caret_name,
        } => {
            let resolved = resolve_item(shell, primary)?;
            let open = shell.ribbon_menu == Some(menu);
            Some(div().flex_none().child(render_split_hero(
                resolved, menu, caret_name, open, shell.dark, t, cx,
            )))
        }
        RibbonSlot::Stack([top, bottom]) => {
            let mut column = div()
                .flex()
                .flex_col()
                .items_stretch()
                .justify_start()
                .flex_none()
                .h(px(t.tile_height))
                .gap(px(2.));
            let mut rendered = 0usize;
            for item in [top, bottom].into_iter().flatten() {
                if let Some(resolved) = resolve_item(shell, item) {
                    column = column.child(render_tile_button(resolved, false, shell.dark, t, cx));
                    rendered += 1;
                }
            }
            (rendered > 0).then_some(column)
        }
    }
}

enum ContextualSlot {
    Hero(ResolvedTile),
    Stack(Vec<ResolvedTile>),
}

struct ContextualSection {
    key: &'static str,
    label: &'static str,
    slots: Vec<ContextualSlot>,
}

fn render_contextual_section(
    section: ContextualSection,
    dark: bool,
    t: &Tokens,
    cx: &mut gpui_kit::Context<Shell>,
) -> Option<gpui_kit::Stateful<gpui_kit::Div>> {
    let mut tiles = div().flex().flex_row().items_start().gap(px(4.));
    let mut count = 0usize;
    for slot in section.slots {
        match slot {
            ContextualSlot::Hero(tile) => {
                tiles = tiles.child(
                    div()
                        .flex_none()
                        .child(render_tile_button(tile, true, dark, t, cx)),
                );
                count += 1;
            }
            ContextualSlot::Stack(items) if !items.is_empty() => {
                let mut col = div()
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .justify_start()
                    .flex_none()
                    .h(px(t.tile_height))
                    .gap(px(2.));
                for tile in items {
                    col = col.child(render_tile_button(tile, false, dark, t, cx));
                }
                tiles = tiles.child(col);
                count += 1;
            }
            ContextualSlot::Stack(_) => {}
        }
    }
    (count > 0).then(|| render_section_container(section.key, section.label, tiles, t))
}

fn build_sketch_sections(shell: &Shell) -> Vec<ContextualSection> {
    let Some(sketch) = shell.sketch.as_ref() else {
        return Vec::new();
    };
    let tool = sketch.tool;
    let armed = sketch.arc_armed;
    let const_mode = sketch.construction_mode;
    let grid_snap = sketch.grid_snap;
    let can_undo = !sketch.undo_snapshots.is_empty();

    let sel = &sketch.selected_segments;
    let last_seg = sel.last().copied();
    let prev_seg = sel.len().checked_sub(2).map(|i| sel[i]);
    let arc_segs: Vec<usize> = sel
        .iter()
        .copied()
        .filter(|seg| sketch.arcs.iter().any(|(after, _)| after == seg))
        .collect();
    let straight_segs: Vec<usize> = sel
        .iter()
        .copied()
        .filter(|seg| !sketch.arcs.iter().any(|(after, _)| after == seg))
        .collect();

    let h_params = match last_seg {
        Some(s) => json!({ "kind": "horizontal", "segment": s }),
        None => json!({ "kind": "horizontal" }),
    };
    let v_params = match last_seg {
        Some(s) => json!({ "kind": "vertical", "segment": s }),
        None => json!({ "kind": "vertical" }),
    };
    let eq_params = match (prev_seg, last_seg) {
        (Some(a), Some(b)) => json!({ "kind": "equal", "segment": a, "other_segment": b }),
        _ => json!({ "kind": "equal" }),
    };
    let par_params = match (prev_seg, last_seg) {
        (Some(a), Some(b)) => json!({ "kind": "parallel", "segment": a, "other_segment": b }),
        _ => json!({ "kind": "parallel" }),
    };
    let perp_params = match (prev_seg, last_seg) {
        (Some(a), Some(b)) => json!({ "kind": "perpendicular", "segment": a, "other_segment": b }),
        _ => json!({ "kind": "perpendicular" }),
    };
    let conc_params = match arc_segs.as_slice() {
        [a, b, ..] => json!({ "kind": "concentric", "segment": a, "other_segment": b }),
        [a] if !sketch.projected_circles.is_empty() => {
            json!({ "kind": "concentric", "segment": a, "projected_index": 0 })
        }
        [a] => json!({ "kind": "concentric", "segment": a }),
        _ => json!({ "kind": "concentric" }),
    };
    let fixed_vertex = last_seg
        .and_then(|s| sketch.segment_endpoints(s).map(|(a, _)| a))
        .or_else(|| (!sketch.points.is_empty()).then_some(0));
    let fixed_params = match fixed_vertex {
        Some(vertex) => json!({ "kind": "fixed", "vertex": vertex }),
        None => json!({ "kind": "fixed" }),
    };
    let tan_params = match (straight_segs.last().copied(), arc_segs.last().copied()) {
        (Some(line), Some(arc)) => json!({ "kind": "tangent", "line": line, "arc": arc }),
        _ => json!({ "kind": "tangent" }),
    };
    let typed_dist = if let Some(raw_expr) = sketch.typed.trim().strip_prefix('=') {
        cadio_model::evaluate_expression(raw_expr.trim(), shell.session.evaluated_parameters())
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
    } else {
        sketch
            .typed
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
    };
    let dist_val = typed_dist.or_else(|| last_seg.and_then(|s| sketch.segment_length(s)));
    let dist_params = match (last_seg, dist_val) {
        (Some(s), Some(v)) => json!({ "kind": "distance", "segment": s, "value": v }),
        _ => json!({ "kind": "distance" }),
    };
    let radius_arc = arc_segs
        .last()
        .copied()
        .or_else(|| (sketch.arcs.len() == 1).then(|| sketch.arcs[0].0));
    let radius_val = typed_dist.or_else(|| {
        radius_arc.and_then(|seg| {
            let (from_idx, to_idx) = sketch.segment_endpoints(seg)?;
            let from = *sketch.points.get(from_idx)?;
            let to = *sketch.points.get(to_idx)?;
            let through = sketch.arcs.iter().find(|(a, _)| *a == seg)?.1;
            match cadio_model::Segment::arc_through(from, through, to).ok()? {
                cadio_model::Segment::Arc { radius, .. } => Some(radius),
                _ => None,
            }
        })
    });
    let radius_params = match (radius_arc, radius_val) {
        (Some(arc), Some(value)) => json!({ "kind": "radius", "arc": arc, "value": value }),
        _ => json!({ "kind": "radius" }),
    };
    let offset_dist = sketch
        .typed
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() >= 1e-6)
        .unwrap_or(1.0);

    let tool_tile = |code: &'static str, label: &'static str, chosen: bool| {
        let params = json!({ "tool": code });
        ResolvedTile {
            name: format!("toolbar:sketch.tool:{code}").into(),
            target: "sketch.tool",
            params: params.clone(),
            label,
            glyph_id: "sketch.tool",
            glyph_params: params,
            available: shell
                .registry
                .get("sketch.tool")
                .is_some_and(|c| c.available(&shell.session)),
            chosen,
        }
    };

    let cmd_tile = |name: &'static str,
                    id: &'static str,
                    params: Value,
                    label: &'static str,
                    glyph_id: &'static str,
                    glyph_params: Value,
                    available: bool,
                    chosen: bool| ResolvedTile {
        name: name.into(),
        target: id,
        params,
        label,
        glyph_id,
        glyph_params,
        available: available
            && shell
                .registry
                .get(id)
                .is_some_and(|c| c.available(&shell.session)),
        chosen,
    };

    let constrain_tile = |key: &'static str, label: &'static str, params: Value| ResolvedTile {
        name: format!("toolbar:sketch.constrain:{key}").into(),
        target: "sketch.constrain",
        params,
        label,
        glyph_id: "sketch.constrain",
        glyph_params: json!({ "kind": key }),
        available: shell
            .registry
            .get("sketch.constrain")
            .is_some_and(|c| c.available(&shell.session)),
        chosen: false,
    };

    vec![
        ContextualSection {
            key: "SketchDraw",
            label: "Draw",
            slots: vec![
                ContextualSlot::Hero(tool_tile(
                    "line",
                    "Line",
                    tool == SketchTool::Line && !armed,
                )),
                ContextualSlot::Stack(vec![
                    tool_tile("rect", "Rect", tool == SketchTool::Rectangle),
                    tool_tile("center_rect", "Center", tool == SketchTool::CenterRect),
                ]),
                ContextualSlot::Stack(vec![
                    tool_tile("circle", "Circle", tool == SketchTool::Circle),
                    tool_tile("slot", "Slot", tool == SketchTool::Slot),
                ]),
                ContextualSlot::Stack(vec![
                    cmd_tile(
                        "toolbar:sketch.arc",
                        "sketch.arc",
                        json!({}),
                        "Arc",
                        "sketch.arc",
                        json!({}),
                        true,
                        armed,
                    ),
                    cmd_tile(
                        "toolbar:sketch.construction",
                        "sketch.construction",
                        json!({}),
                        "Const",
                        "sketch.construction",
                        json!({}),
                        true,
                        const_mode,
                    ),
                ]),
            ],
        },
        ContextualSection {
            key: "SketchModify",
            label: "Modify",
            slots: vec![
                ContextualSlot::Stack(vec![
                    tool_tile("trim", "Trim", tool == SketchTool::Trim),
                    tool_tile("mirror", "Mirror", tool == SketchTool::Mirror),
                ]),
                ContextualSlot::Stack(vec![
                    cmd_tile(
                        "toolbar:sketch.offset",
                        "sketch.offset",
                        json!({ "distance": offset_dist }),
                        "Offset",
                        "sketch.offset",
                        json!({}),
                        true,
                        false,
                    ),
                    cmd_tile(
                        "toolbar:sketch.project_edges",
                        "sketch.project_edges",
                        json!({}),
                        "Proj",
                        "sketch.project_edges",
                        json!({}),
                        true,
                        !sketch.projected_edges.is_empty(),
                    ),
                ]),
                ContextualSlot::Stack(vec![
                    cmd_tile(
                        "toolbar:sketch.project_reference",
                        "sketch.project_reference",
                        json!({}),
                        "Proj 3D",
                        "sketch.project_reference",
                        json!({}),
                        true,
                        !sketch.projected_edges.is_empty() || !sketch.projected_circles.is_empty(),
                    ),
                    cmd_tile(
                        "toolbar:sketch.project_picked",
                        "sketch.project_picked",
                        json!({}),
                        "Proj Pick",
                        "sketch.project_picked",
                        json!({}),
                        true,
                        !sketch.projected_edges.is_empty() || !sketch.projected_circles.is_empty(),
                    ),
                ]),
            ],
        },
        ContextualSection {
            key: "SketchConstrain",
            label: "Constrain",
            slots: vec![
                ContextualSlot::Stack(vec![
                    constrain_tile("horizontal", "Horiz", h_params),
                    constrain_tile("vertical", "Vert", v_params),
                ]),
                ContextualSlot::Stack(vec![
                    constrain_tile("parallel", "Parallel", par_params),
                    constrain_tile("perpendicular", "Perp", perp_params),
                ]),
                ContextualSlot::Stack(vec![
                    constrain_tile("tangent", "Tangent", tan_params),
                    constrain_tile("equal", "Equal", eq_params),
                ]),
                ContextualSlot::Stack(vec![
                    constrain_tile("concentric", "Concent", conc_params),
                    constrain_tile("fixed", "Fix", fixed_params),
                ]),
                ContextualSlot::Stack(vec![
                    constrain_tile("distance", "Dist", dist_params),
                    constrain_tile("radius", "Radius", radius_params),
                ]),
                ContextualSlot::Hero(cmd_tile(
                    "toolbar:sketch.solve",
                    "sketch.solve",
                    json!({}),
                    "Solve",
                    "sketch.solve",
                    json!({}),
                    true,
                    false,
                )),
            ],
        },
        ContextualSection {
            key: "SketchSession",
            label: "Sketch",
            slots: vec![
                ContextualSlot::Stack(vec![
                    cmd_tile(
                        "toolbar:sketch.toggle_snap",
                        "sketch.toggle_snap",
                        json!({}),
                        "Snap",
                        "sketch.toggle_snap",
                        json!({}),
                        true,
                        grid_snap,
                    ),
                    cmd_tile(
                        "toolbar:sketch.undo_point",
                        "sketch.undo_point",
                        json!({}),
                        "Undo",
                        "sketch.undo_point",
                        json!({}),
                        can_undo,
                        false,
                    ),
                ]),
                ContextualSlot::Hero(cmd_tile(
                    "toolbar:sketch.close",
                    "sketch.close",
                    json!({}),
                    "Finish",
                    "sketch.close",
                    json!({}),
                    true,
                    false,
                )),
                ContextualSlot::Hero(cmd_tile(
                    "toolbar:sketch.cancel",
                    "sketch.cancel",
                    json!({}),
                    "Cancel",
                    "sketch.cancel",
                    json!({}),
                    true,
                    false,
                )),
            ],
        },
    ]
}

fn build_drawing_sections(shell: &Shell) -> Vec<ContextualSection> {
    if !shell.drawing_view_open {
        return Vec::new();
    }
    let zoom = shell.drawing_view_state.zoom;
    let zoom_in = (zoom * 1.25).clamp(0.25, 8.0);
    let zoom_out = (zoom / 1.25).clamp(0.25, 8.0);
    let section_on = shell.drawing_view_state.include_section;

    let drawing_cmd = |name: &'static str,
                       target: &'static str,
                       params: Value,
                       label: &'static str,
                       glyph_id: &'static str,
                       chosen: bool| ResolvedTile {
        name: name.into(),
        target,
        params,
        label,
        glyph_id,
        glyph_params: json!({}),
        available: shell
            .registry
            .get(target)
            .is_some_and(|c| c.available(&shell.session)),
        chosen,
    };

    vec![
        ContextualSection {
            key: "DrawingView",
            label: "Sheet View",
            slots: vec![
                ContextualSlot::Hero(drawing_cmd(
                    "toolbar:drawing.fit",
                    "ui.drawing_view",
                    json!({ "open": true, "reset": true }),
                    "Fit",
                    "view.fit",
                    false,
                )),
                ContextualSlot::Stack(vec![
                    drawing_cmd(
                        "toolbar:drawing.zoom_in",
                        "ui.drawing_view",
                        json!({ "open": true, "zoom": zoom_in }),
                        "Zoom In",
                        "view.zoom_feature",
                        false,
                    ),
                    drawing_cmd(
                        "toolbar:drawing.zoom_out",
                        "ui.drawing_view",
                        json!({ "open": true, "zoom": zoom_out }),
                        "Zoom Out",
                        "ui.unisolate",
                        false,
                    ),
                ]),
                ContextualSlot::Hero(drawing_cmd(
                    "toolbar:drawing.section",
                    "ui.drawing_view",
                    json!({ "open": true, "include_section": !section_on }),
                    "Section",
                    "view.section",
                    section_on,
                )),
            ],
        },
        ContextualSection {
            key: "DrawingExport",
            label: "Export",
            slots: vec![
                ContextualSlot::Hero(drawing_cmd(
                    "toolbar:drawing.export_pdf",
                    "doc.export_pdf",
                    json!({ "include_section": section_on }),
                    "PDF",
                    "doc.export_pdf",
                    false,
                )),
                ContextualSlot::Stack(vec![
                    drawing_cmd(
                        "toolbar:drawing.export_dxf",
                        "doc.export_dxf",
                        json!({ "sheet": true }),
                        "DXF",
                        "doc.export_dxf",
                        false,
                    ),
                    drawing_cmd(
                        "toolbar:drawing.export_svg",
                        "doc.export_svg",
                        json!({ "sheet": true }),
                        "SVG",
                        "doc.export_svg",
                        false,
                    ),
                ]),
            ],
        },
        ContextualSection {
            key: "DrawingSession",
            label: "Sheet",
            slots: vec![ContextualSlot::Hero(drawing_cmd(
                "toolbar:drawing.close",
                "ui.drawing_view",
                json!({ "open": false }),
                "Close 2D",
                "doc.cancel_body",
                false,
            ))],
        },
    ]
}

fn render_section_container(
    key: &str,
    label: &str,
    tiles: gpui_kit::Div,
    t: &Tokens,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    named(
        format!("ribbon:section:{key}"),
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .flex_none()
            .px(px(6.))
            .child(tiles)
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(t.text_micro))
                    .text_color(t.muted)
                    .child(label.to_owned()),
            ),
    )
}

fn collect_overflow_items(
    shell: &Shell,
    tab: RibbonTab,
    placed: &BTreeSet<&'static str>,
) -> Vec<(Group, Vec<RibbonItem>)> {
    let groups = tab_groups(tab);
    if groups.is_empty() {
        return Vec::new();
    }
    let commands: Vec<OverflowCommand> = shell
        .registry
        .commands()
        .iter()
        .filter(|command| {
            command.on_tile && !placed.contains(command.id) && groups.contains(&command.group)
        })
        .map(|command| OverflowCommand {
            id: command.id,
            group: command.group,
            preset_count: command.presets.len(),
        })
        .collect();
    if commands.is_empty() {
        return Vec::new();
    }
    let mut by_group = Vec::new();
    for group in groups {
        let mut items = Vec::new();
        for cmd_info in commands.iter().filter(|c| c.group == *group) {
            if cmd_info.preset_count > 0 {
                if let Some(command) = shell.registry.get(cmd_info.id) {
                    for p in &command.presets {
                        items.push(RibbonItem::Preset(command.id, p.value));
                    }
                }
            } else {
                items.push(RibbonItem::Command(cmd_info.id));
            }
        }
        if !items.is_empty() {
            by_group.push((*group, items));
        }
    }
    by_group
}

fn render_tab_button(
    tab: RibbonTab,
    active: bool,
    contextual: bool,
    index: usize,
    t: &Tokens,
    cx: &mut gpui_kit::Context<Shell>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let label = tab.label();
    let bg = if active {
        if contextual { t.accent_soft } else { t.card }
    } else if contextual {
        t.accent_soft
    } else {
        t.status
    };
    let text_color = if contextual {
        t.accent_ink
    } else if active {
        t.ink
    } else {
        t.dim
    };
    let underline_color = if active || contextual {
        t.accent
    } else {
        t.status
    };

    named_command(
        format!("ribbon:tab:{label}"),
        "ui.tab",
        json!({ "tab": label }),
        div()
            .id(("tab", index))
            .flex()
            .flex_col()
            .justify_between()
            .h(px(t.tabs_height))
            .rounded_t(px(t.radius_control))
            .bg(bg)
            .cursor_pointer()
            .hover(|style| style.bg(t.hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                let _ = this.call("ui.tab", json!({ "tab": label }), cx);
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .px_3()
                    .text_size(px(t.text_ui))
                    .font_weight(if active || contextual {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(text_color)
                    .child(label),
            )
            .child(div().h(px(2.)).w_full().bg(underline_color)),
    )
}

pub(super) fn render(
    shell: &Shell,
    t: &Tokens,
    cx: &mut gpui_kit::Context<Shell>,
) -> impl IntoElement {
    let effective_tab = shell.effective_ribbon_tab();
    let mut tabs = div().flex().flex_row().items_center().gap_1().flex_1();
    for (index, tab_kind) in [RibbonTab::Model, RibbonTab::View, RibbonTab::Inspect]
        .into_iter()
        .enumerate()
    {
        let active = effective_tab == tab_kind;
        tabs = tabs.child(render_tab_button(tab_kind, active, false, index, t, cx));
    }
    if shell.sketch.is_some() {
        let active = effective_tab == RibbonTab::Sketch;
        tabs = tabs.child(render_tab_button(RibbonTab::Sketch, active, true, 3, t, cx));
    }
    if shell.drawing_view_open {
        let active = effective_tab == RibbonTab::Drawing;
        tabs = tabs.child(render_tab_button(
            RibbonTab::Drawing,
            active,
            true,
            4,
            t,
            cx,
        ));
    }

    let mut sections = div()
        .id("ribbon-sections")
        .flex()
        .flex_row()
        .items_stretch()
        .gap(px(4.))
        .h(px(t.ribbon_tiles_height))
        .min_w_0()
        .overflow_x_scroll();

    let mut placed: BTreeSet<&'static str> = BTreeSet::new();
    let mut rendered_sections = 0usize;

    match effective_tab {
        RibbonTab::Sketch => {
            for section in build_sketch_sections(shell) {
                if let Some(el) = render_contextual_section(section, shell.dark, t, cx) {
                    if rendered_sections > 0 {
                        sections = sections.child(div().flex_none().w(px(1.)).my_1().bg(t.rule));
                    }
                    sections = sections.child(el);
                    rendered_sections += 1;
                }
            }
        }
        RibbonTab::Drawing => {
            for section in build_drawing_sections(shell) {
                if let Some(el) = render_contextual_section(section, shell.dark, t, cx) {
                    if rendered_sections > 0 {
                        sections = sections.child(div().flex_none().w(px(1.)).my_1().bg(t.rule));
                    }
                    sections = sections.child(el);
                    rendered_sections += 1;
                }
            }
        }
        RibbonTab::Model | RibbonTab::View | RibbonTab::Inspect => {
            if effective_tab == RibbonTab::Model {
                for &id in MODEL_PLACED_OFF_RIBBON {
                    placed.insert(id);
                }
            }

            for section in tab_sections(effective_tab) {
                let mut tiles = div().flex().flex_row().items_start().gap(px(4.));
                let mut slot_count = 0usize;
                for &slot in section.slots {
                    match slot {
                        RibbonSlot::Hero(
                            RibbonItem::Command(id)
                            | RibbonItem::Trigger(id)
                            | RibbonItem::Preset(id, _),
                        )
                        | RibbonSlot::SplitHero {
                            primary:
                                RibbonItem::Command(id)
                                | RibbonItem::Trigger(id)
                                | RibbonItem::Preset(id, _),
                            ..
                        } => {
                            placed.insert(id);
                        }
                        RibbonSlot::Stack([a, b]) => {
                            for item in [a, b].into_iter().flatten() {
                                match item {
                                    RibbonItem::Command(id)
                                    | RibbonItem::Trigger(id)
                                    | RibbonItem::Preset(id, _) => {
                                        placed.insert(id);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(el) = render_slot(shell, slot, t, cx) {
                        tiles = tiles.child(el);
                        slot_count += 1;
                    }
                }
                if slot_count == 0 {
                    continue;
                }
                if rendered_sections > 0 {
                    sections = sections.child(div().flex_none().w(px(1.)).my_1().bg(t.rule));
                }
                sections = sections.child(render_section_container(
                    section.key,
                    section.label,
                    tiles,
                    t,
                ));
                rendered_sections += 1;
            }

            // Safety net: any newly added `on_tile` command in the active tab's groups
            // still surfaces in a fallback section even before bespoke curation.
            for (group, items) in collect_overflow_items(shell, effective_tab, &placed) {
                let mut tiles = div().flex().flex_row().items_start().gap(px(4.));
                let mut idx = 0;
                let mut added = 0usize;
                while idx < items.len() {
                    let slot = if idx + 1 < items.len() {
                        RibbonSlot::Stack([Some(items[idx]), Some(items[idx + 1])])
                    } else {
                        RibbonSlot::Hero(items[idx])
                    };
                    idx += 2;
                    if let Some(el) = render_slot(shell, slot, t, cx) {
                        tiles = tiles.child(el);
                        added += 1;
                    }
                }
                if added > 0 {
                    if rendered_sections > 0 {
                        sections = sections.child(div().flex_none().w(px(1.)).my_1().bg(t.rule));
                    }
                    let key = format!("{group:?}");
                    sections =
                        sections.child(render_section_container(&key, group.label(), tiles, t));
                    rendered_sections += 1;
                }
            }
        }
    }

    div()
        .flex()
        .flex_col()
        .bg(t.card)
        .border_b_1()
        .border_color(t.card_border)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .pl_2()
                .pr_2()
                .bg(t.status)
                .border_b_1()
                .border_color(t.rule)
                .child(tabs),
        )
        .child(div().px_1().py_1().min_w_0().child(sections))
}

pub(super) fn menu_contains_handle(menu: RibbonMenu, handle_name: &str) -> bool {
    let Some(cmd_id) = handle_name.strip_prefix("toolbar:") else {
        return false;
    };
    let items = match menu {
        RibbonMenu::Export => EXPORT_MENU_ITEMS,
        RibbonMenu::Boolean => BOOLEAN_MENU_ITEMS,
    };
    items.contains(&cmd_id)
}

pub(super) fn render_menu_overlay(
    shell: &Shell,
    menu: RibbonMenu,
    t: &Tokens,
    viewport_size: Size<Pixels>,
    export_anchor: Option<&HandleInfo>,
    boolean_anchor: Option<&HandleInfo>,
    cx: &mut gpui_kit::Context<Shell>,
) -> Option<gpui_kit::Stateful<gpui_kit::Div>> {
    let items = match menu {
        RibbonMenu::Export => EXPORT_MENU_ITEMS,
        RibbonMenu::Boolean => BOOLEAN_MENU_ITEMS,
    };
    let (menu_name, fallback_x, fallback_y, anchor) = match menu {
        RibbonMenu::Export => ("ribbon:menu:export", 180.0_f32, 34.0_f32, export_anchor),
        RibbonMenu::Boolean => ("ribbon:menu:boolean", 620.0_f32, 128.0_f32, boolean_anchor),
    };

    let menu_width = 168.0_f32;
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .w(px(menu_width))
        .p(px(t.card_padding / 2.))
        .rounded(px(t.radius_card))
        .bg(t.card)
        .border_1()
        .border_color(t.card_border)
        .shadow_md();

    for (idx, &cmd_id) in items.iter().enumerate() {
        let item = if cmd_id == cadio_model::commands::PARTITION {
            RibbonItem::Trigger(cmd_id)
        } else {
            RibbonItem::Command(cmd_id)
        };
        let Some(tile) = resolve_item(shell, item) else {
            continue;
        };
        let ink = if tile.available { t.ink } else { t.muted };
        let row = div()
            .id(("ribbon-menu-row", idx))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(t.row_height + 6.))
            .px_2()
            .rounded(px(t.radius_control))
            .text_size(px(t.text_body))
            .text_color(ink)
            .child(cad_icon(
                ribbon_tile_icon(tile.glyph_id, &tile.glyph_params),
                16.0,
                shell.dark,
                false,
                !tile.available,
                t,
            ))
            .child(div().flex_1().whitespace_nowrap().child(tile.label));

        let target = tile.target;
        let params = tile.params;
        let click_params = params.clone();
        let entry = if tile.available {
            named_command(
                tile.name,
                target,
                params,
                row.cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ribbon_menu = None;
                        let _ = this.call(target, click_params.clone(), cx);
                        cx.notify();
                    })),
            )
        } else {
            named_disabled(tile.name, target, params, row)
        };
        card = card.child(entry);
    }

    let win_w = f32::from(viewport_size.width).max(320.0);
    let win_h = f32::from(viewport_size.height).max(240.0);
    let (ax, ay) = anchor
        .map(|a| (a.x, a.y + a.height + 4.0))
        .unwrap_or((fallback_x, fallback_y));
    let left = ax.clamp(8.0, (win_w - menu_width - 8.0).max(8.0));
    let top = ay.clamp(8.0, (win_h - 180.0).max(8.0));

    Some(
        div()
            .id("ribbon-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.ribbon_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.ribbon_menu = None;
                    cx.notify();
                }),
            )
            .child(named_div(
                menu_name,
                div().absolute().top(px(top)).left(px(left)).child(
                    div()
                        .id("ribbon-menu-card")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .child(card),
                ),
            )),
    )
}
