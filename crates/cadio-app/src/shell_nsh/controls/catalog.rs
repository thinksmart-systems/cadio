//! Document-owned drawings and external references shown by both native sidebars.
use super::*;
use crate::session::links::LinkedComponentInfo;

#[derive(Clone, PartialEq, Default)]
pub(super) struct Catalog {
    links: Vec<LinkedComponentInfo>,
    sheets: Vec<Sheet>,
}
#[derive(Clone, PartialEq)]
struct Sheet {
    name: String,
    size: [f64; 2],
    views: Vec<(String, String, usize)>,
}

pub(super) fn watch(state: Stored<Shared>, context: Memo<CommandContext>) -> Memo<Catalog> {
    // Checking a linked file's digest reads disk. Both panels share the result, and camera
    // motion must not touch disk. Returning from a linked file's editor refreshes its status.
    let identity = computed(move || {
        let d = context.get();
        (d.tab, d.revision, d.rollback)
    });
    computed(move || {
        identity.get();
        let _focus = nsh_core::element::lifecycle();
        state.with(|s| {
            let s = s.borrow();
            let doc = s.session();
            Catalog {
                links: doc.linked_components(),
                sheets: doc
                    .drawing_sheets()
                    .iter()
                    .map(|(name, sheet)| Sheet {
                        name: name.clone(),
                        size: sheet.size_mm(),
                        views: sheet
                            .views
                            .iter()
                            .map(|(id, v)| (id.clone(), v.label(), sheet.annotations_of(id).len()))
                            .collect(),
                    })
                    .collect(),
            }
        })
    })
}
pub(super) fn panel(w: Window, prefix: &'static str) -> View {
    let t = w.colors();
    let note = move |id: String, label: String| {
        pane(
            w,
            id,
            view().child(
                text(label)
                    .text_color(crate::theme::nsh::dim)
                    .text_size(px(t.text_caption)),
            ),
        )
    };
    view().child(dynamic(move || {
        let c = w.catalog.get();
        let mut panel = col().gap(px(2.));
        if !c.links.is_empty() {
            let mut links = col().gap(px(2.)).child(
                text("Linked parts")
                    .text_color(crate::theme::nsh::foreground)
                    .text_size(px(t.text_body)),
            );
            for link in c.links {
                let status = if !link.readable {
                    "missing"
                } else if link.changed {
                    "changed"
                } else {
                    "current"
                };
                links = links.child(note(
                    format!("{prefix}:link:{}", link.definition),
                    format!(
                        "{} · {status}\n{} · {} placed · {} parts",
                        link.definition,
                        link.path,
                        link.quantity,
                        link.parts.len()
                    ),
                ));
            }
            links = links.child(button(
                w,
                format!("{prefix}:links:reload"),
                "Reload linked files",
                "doc.reload_links",
                json!({}),
            ));
            panel = panel.child(pane(w, format!("{prefix}:links"), links));
        }
        if !c.sheets.is_empty() {
            let group = if prefix == "tree" {
                "sheets"
            } else {
                "drawings"
            };
            let mut sheets = col().gap(px(2.)).child(
                text("Drawing sheets")
                    .text_color(crate::theme::nsh::foreground)
                    .text_size(px(t.text_body)),
            );
            for sheet in c.sheets {
                sheets = sheets.child(button(
                    w,
                    format!("{prefix}:sheet:{}", sheet.name),
                    format!(
                        "{} · {:.0}×{:.0} mm",
                        sheet.name, sheet.size[0], sheet.size[1]
                    ),
                    "ui.drawing_view",
                    json!({"open":true,"sheet":sheet.name}),
                ));
                for (id, label, n) in sheet.views {
                    sheets = sheets.child(note(
                        format!("{prefix}:sheet:{}:view:{id}", sheet.name),
                        format!("{label} · {n} annotations"),
                    ));
                }
            }
            panel = panel.child(pane(w, format!("{prefix}:{group}"), sheets));
        }
        panel
    }))
}
