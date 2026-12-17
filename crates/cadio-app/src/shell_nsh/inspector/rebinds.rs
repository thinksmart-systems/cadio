//! Inspect recorded topological reattachments and select the feature they affect.
use super::*;

pub(super) fn panel(w: Window) -> View {
    let expanded = computed(move || {
        w.changed.get();
        w.read(|s| !s.provenance_collapsed)
    });
    let rows = computed(move || {
        if !expanded.get() {
            return Vec::new();
        }
        w.command_context.get();
        w.read(|s| {
            let d = s.session();
            d.brep_scope()
                .rebinds()
                .iter()
                .map(|r| {
                    let target = if d.document_feature(&r.consumer_feature).is_some() {
                        &r.consumer_feature
                    } else {
                        &r.target_feature
                    };
                    let ids = r
                        .resolved_ids
                        .iter()
                        .map(u64::to_string)
                        .collect::<Vec<_>>()
                        .join(", ");
                    (
                        target.clone(),
                        format!(
                            "{} · {} → {} · {}",
                            r.consumer_feature,
                            r.origin_id,
                            if ids.is_empty() { "∅" } else { &ids },
                            r.method.as_str()
                        ),
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    let t = w.colors();
    view().child(dynamic(move || {
        let rows = rows.get();
        if rows.is_empty() {
            return view();
        }
        let mut group = view().flex().flex_col().gap(px(2.)).child(
            text(format!("Topology reattachments ({})", rows.len()))
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        );
        for (index, (target, label)) in rows.into_iter().enumerate() {
            group = group.child(
                button(
                    w,
                    format!("inspector:rebind:{index}"),
                    label,
                    "select.entity",
                    json!({"entity":target}),
                )
                .on_mouse_enter(move |_: &MouseEvent| {
                    let _ = w.run("select.hover_entity", json!({"entity":target}));
                })
                .on_mouse_leave(move |_: &MouseEvent| {
                    let _ = w.run("select.hover_entity", json!({"entity":null}));
                }),
            );
        }
        pane(w, "inspector:rebinds", group)
    }))
}
