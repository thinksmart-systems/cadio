//! Desktop Export and Boolean menu descriptors and dispatch target resolution.
use crate::session::{Registry, Session};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RibbonMenu {
    Export,
    Boolean,
}

impl RibbonMenu {
    #[cfg(feature = "nsh-workbench")]
    pub(crate) fn from_handle(name: &str) -> Option<Self> {
        match name {
            "appbar:export" | "appbar:topbar_export" => Some(Self::Export),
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
}

pub(crate) struct ResolvedTile<N = String> {
    pub name: N,
    pub target: &'static str,
    pub params: Value,
    pub label: &'static str,
    pub glyph_id: &'static str,
    pub glyph_params: Value,
}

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

pub(crate) fn resolve_item<N: From<String>>(
    registry: &Registry,
    session: &Session,
    item: RibbonItem,
    _current: impl Fn(&str, &str) -> bool,
) -> Option<ResolvedTile<N>> {
    match item {
        RibbonItem::Command(id) => {
            let command = registry.get(id)?;
            if !command.on_tile {
                return None;
            }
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

            Some(ResolvedTile {
                name,
                target,
                params,
                label,
                glyph_id: id,
                glyph_params,
            })
        }
        RibbonItem::Trigger(id) => {
            let command = registry.get(id)?;
            let (target, params) = if command.requires_params()
                || matches!(
                    id,
                    "doc.sweep"
                        | "doc.create_datum_plane"
                        | "doc.extrude_to_limit"
                        | "doc.fillet_tritangent"
                        | "doc.partition"
                ) {
                ("ui.task", json!({ "command": id }))
            } else {
                (id, json!({}))
            };
            Some(ResolvedTile {
                name: format!("toolbar:{id}").into(),
                target,
                params,
                label: command.short,
                glyph_id: id,
                glyph_params: json!({}),
            })
        }
    }
}
