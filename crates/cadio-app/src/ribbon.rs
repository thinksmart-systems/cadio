//! Desktop ribbon commands, presets and dispatch targets.
use crate::session::{Group, Registry, Session};
use serde_json::{Value, json};
use std::collections::BTreeSet;
pub(crate) const TABS: [&str; 3] = ["Model", "View", "Inspect"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RibbonTab {
    #[default]
    Model,
    View,
    Inspect,
    Sketch,
    Drawing,
}

impl RibbonTab {
    pub(crate) const fn from_base_index(index: usize) -> Self {
        match index {
            1 => Self::View,
            2 => Self::Inspect,
            _ => Self::Model,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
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
pub(crate) enum RibbonMenu {
    Export,
    Boolean,
}

impl RibbonMenu {
    #[cfg(feature = "nsh-workbench")]
    pub(crate) fn from_handle(name: &str) -> Option<Self> {
        match name {
            "appbar:export" => Some(Self::Export),
            "toolbar:dropdown:boolean" => Some(Self::Boolean),
            _ => None,
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Export => "export",
            Self::Boolean => "boolean",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum RibbonItem {
    Command(&'static str),
    Trigger(&'static str),
    Preset(&'static str, &'static str),
}

#[derive(Clone, Copy)]
pub(crate) enum RibbonSlot {
    Hero(RibbonItem),
    SplitHero {
        primary: RibbonItem,
        menu: RibbonMenu,
        caret_name: &'static str,
    },
    Stack([Option<RibbonItem>; 2]),
}

pub(crate) struct RibbonSection {
    pub key: &'static str,
    pub label: &'static str,
    pub slots: &'static [RibbonSlot],
}

#[derive(Clone, Copy)]
struct OverflowCommand {
    id: &'static str,
    group: Group,
    preset_count: usize,
}

pub(crate) struct ResolvedTile<N = String> {
    pub name: N,
    pub target: &'static str,
    pub params: Value,
    pub label: &'static str,
    pub glyph_id: &'static str,
    pub glyph_params: Value,
    pub available: bool,
    pub chosen: bool,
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
pub(crate) const MODEL_PLACED_OFF_RIBBON: &[&str] = &[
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

pub(crate) const EXPORT_MENU_ITEMS: &[&str] = &[
    "doc.export_step",
    "doc.export_stl",
    "doc.export_3mf",
    "doc.export_dxf",
    "doc.export_svg",
    "doc.export_pdf",
];

pub(crate) const BOOLEAN_MENU_ITEMS: &[&str] = &[
    "doc.combine_union",
    "doc.combine_removal",
    "doc.combine_intersection",
    "doc.cut",
    "doc.partition",
];

pub(crate) fn tab_sections(tab: RibbonTab) -> &'static [RibbonSection] {
    match tab {
        RibbonTab::View => VIEW_SECTIONS,
        RibbonTab::Inspect => INSPECT_SECTIONS,
        RibbonTab::Model => MODEL_SECTIONS,
        RibbonTab::Sketch | RibbonTab::Drawing => &[],
    }
}

pub(crate) fn tab_groups(tab: RibbonTab) -> &'static [Group] {
    match tab {
        RibbonTab::View => &[Group::Orient, Group::Display, Group::View],
        RibbonTab::Inspect => &[Group::Observe, Group::System],
        RibbonTab::Model => &[Group::Document, Group::Modify],
        RibbonTab::Sketch | RibbonTab::Drawing => &[],
    }
}

pub(crate) fn resolve_item<N: From<String>>(
    registry: &Registry,
    session: &Session,
    item: RibbonItem,
    current: impl Fn(&str, &str) -> bool,
) -> Option<ResolvedTile<N>> {
    match item {
        RibbonItem::Command(id) => {
            let command = registry.get(id)?;
            if !command.on_tile {
                return None;
            }
            let available = command.available(session);
            let (name, target, params, label, glyph_params) =
                if let Some(key) = command.selection_param {
                    let params = if command.selection_is_array() {
                        let selected = session.selected_feature_ids();
                        if selected.is_empty() {
                            json!({})
                        } else {
                            json!({ key: selected })
                        }
                    } else {
                        session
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
                current("ui.task", id)
            } else {
                let value = params
                    .as_object()
                    .and_then(|object| object.values().next())
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                current(id, value)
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
            let command = registry.get(id)?;
            let available = command.available(session);
            let (target, params, chosen) = if command.requires_params()
                || matches!(
                    id,
                    "doc.sweep"
                        | "doc.create_datum_plane"
                        | "doc.extrude_to_limit"
                        | "doc.fillet_tritangent"
                        | "doc.partition"
                ) {
                ("ui.task", json!({ "command": id }), current("ui.task", id))
            } else {
                let chosen = current(id, "");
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
            let command = registry.get(id)?;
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
                available: command.available(session),
                chosen: current(id, preset.value),
            })
        }
    }
}

pub(crate) fn collect_overflow_items(
    registry: &Registry,
    tab: RibbonTab,
    placed: &BTreeSet<&'static str>,
) -> Vec<(Group, Vec<RibbonItem>)> {
    let groups = tab_groups(tab);
    if groups.is_empty() {
        return Vec::new();
    }
    let commands: Vec<OverflowCommand> = registry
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
                if let Some(command) = registry.get(cmd_info.id) {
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

pub(crate) enum ContextualSlot<N = String> {
    Hero(ResolvedTile<N>),
    Stack(Vec<ResolvedTile<N>>),
}

pub(crate) struct ContextualSection<N = String> {
    pub key: &'static str,
    pub label: &'static str,
    pub slots: Vec<ContextualSlot<N>>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct SketchRibbon {
    pub tool: String,
    pub armed: bool,
    pub construction: bool,
    pub grid_snap: bool,
    pub can_undo: bool,
    pub projected_edges: bool,
    pub projected_circles: bool,
    pub offset_dist: f64,
    pub constraints: Vec<Value>,
}

pub(crate) fn sketch_sections<N: From<String>>(
    registry: &Registry,
    session: &Session,
    state: &SketchRibbon,
) -> Vec<ContextualSection<N>> {
    let SketchRibbon {
        tool,
        armed,
        construction: const_mode,
        grid_snap,
        can_undo,
        projected_edges,
        projected_circles,
        offset_dist,
        ..
    } = state;
    let (armed, const_mode, grid_snap, can_undo, projected_edges, projected_circles) = (
        *armed,
        *const_mode,
        *grid_snap,
        *can_undo,
        *projected_edges,
        *projected_circles,
    );
    let constraint = |key: &str| {
        state
            .constraints
            .iter()
            .find(|p| p["kind"] == key)
            .cloned()
            .unwrap_or_else(|| json!({"kind":key}))
    };
    let tool_tile = |code: &'static str, label: &'static str, chosen: bool| {
        let params = json!({ "tool": code });
        ResolvedTile {
            name: format!("toolbar:sketch.tool:{code}").into(),
            target: "sketch.tool",
            params: params.clone(),
            label,
            glyph_id: "sketch.tool",
            glyph_params: params,
            available: registry
                .get("sketch.tool")
                .is_some_and(|c| c.available(session)),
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
        name: name.to_owned().into(),
        target: id,
        params,
        label,
        glyph_id,
        glyph_params,
        available: available && registry.get(id).is_some_and(|c| c.available(session)),
        chosen,
    };

    let constrain_tile = |key: &'static str, label: &'static str, params: Value| ResolvedTile {
        name: format!("toolbar:sketch.constrain:{key}").into(),
        target: "sketch.constrain",
        params,
        label,
        glyph_id: "sketch.constrain",
        glyph_params: json!({ "kind": key }),
        available: registry
            .get("sketch.constrain")
            .is_some_and(|c| c.available(session)),
        chosen: false,
    };

    vec![
        ContextualSection {
            key: "SketchDraw",
            label: "Draw",
            slots: vec![
                ContextualSlot::Hero(tool_tile("line", "Line", tool == "line" && !armed)),
                ContextualSlot::Stack(vec![
                    tool_tile("rect", "Rect", tool == "rect"),
                    tool_tile("center_rect", "Center", tool == "center_rect"),
                ]),
                ContextualSlot::Stack(vec![
                    tool_tile("circle", "Circle", tool == "circle"),
                    tool_tile("slot", "Slot", tool == "slot"),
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
                    tool_tile("trim", "Trim", tool == "trim"),
                    tool_tile("mirror", "Mirror", tool == "mirror"),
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
                        projected_edges,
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
                        projected_edges || projected_circles,
                    ),
                    cmd_tile(
                        "toolbar:sketch.project_picked",
                        "sketch.project_picked",
                        json!({}),
                        "Proj Pick",
                        "sketch.project_picked",
                        json!({}),
                        true,
                        projected_edges || projected_circles,
                    ),
                ]),
            ],
        },
        ContextualSection {
            key: "SketchConstrain",
            label: "Constrain",
            slots: vec![
                ContextualSlot::Stack(vec![
                    constrain_tile("horizontal", "Horiz", constraint("horizontal")),
                    constrain_tile("vertical", "Vert", constraint("vertical")),
                ]),
                ContextualSlot::Stack(vec![
                    constrain_tile("parallel", "Parallel", constraint("parallel")),
                    constrain_tile("perpendicular", "Perp", constraint("perpendicular")),
                ]),
                ContextualSlot::Stack(vec![
                    constrain_tile("tangent", "Tangent", constraint("tangent")),
                    constrain_tile("equal", "Equal", constraint("equal")),
                ]),
                ContextualSlot::Stack(vec![
                    constrain_tile("concentric", "Concent", constraint("concentric")),
                    constrain_tile("fixed", "Fix", constraint("fixed")),
                ]),
                ContextualSlot::Stack(vec![
                    constrain_tile("distance", "Dist", constraint("distance")),
                    constrain_tile("radius", "Radius", constraint("radius")),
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

pub(crate) fn drawing_sections<N: From<String>>(
    registry: &Registry,
    session: &Session,
    zoom: f32,
    section_on: bool,
) -> Vec<ContextualSection<N>> {
    let zoom_in = (zoom * 1.25).clamp(0.25, 8.);
    let zoom_out = (zoom / 1.25).clamp(0.25, 8.);
    let drawing_cmd = |name: &'static str,
                       target: &'static str,
                       params: Value,
                       label: &'static str,
                       glyph_id: &'static str,
                       chosen: bool| ResolvedTile {
        name: name.to_owned().into(),
        target,
        params,
        label,
        glyph_id,
        glyph_params: json!({}),
        available: registry.get(target).is_some_and(|c| c.available(session)),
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
