//! Bill of materials table and display name cleanup.
use super::*;
use nsh_ui_sdk::{TablePartsConfig, TableRowMeta, use_table_parts};

pub(super) fn clean_display_name(raw: &str, fallback_id: &str) -> String {
    let base = raw
        .split(" difference ")
        .next()
        .and_then(|s| s.split(" union ").next())
        .and_then(|s| s.split(" intersect ").next())
        .unwrap_or(raw)
        .trim();
    let cleaned = if let Some((prefix, tail)) = base.rsplit_once('/') {
        let tail = tail.split("__").next().unwrap_or(tail);
        if tail.is_empty() || tail == "body" {
            prefix.to_owned()
        } else {
            format!("{prefix}/{tail}")
        }
    } else {
        base.split("__").next().unwrap_or(base).to_owned()
    };
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        fallback_id.to_owned()
    } else {
        cleaned.to_owned()
    }
}

pub(super) fn bill(w: Window) -> View {
    let t = w.colors();
    let open = computed(move || {
        w.changed.get();
        w.read(|s| s.panels().bom)
    });
    // Mass properties are document data. Orbit, hover and moving a divider do not change them.
    let identity = computed(move || {
        let d = w.command_context.get();
        (d.tab, d.revision, d.rollback)
    });
    let rows = computed(move || {
        if open.get() {
            identity.get();
            Some(w.read(|s| s.session().bom()))
        } else {
            None
        }
    });
    view().child(dynamic(move || {
        let Some(rows) = rows.get() else {
            return view();
        };
        let row_metas: Vec<TableRowMeta> = rows
            .iter()
            .map(|r| {
                let display_name = clean_display_name(&r.name, &r.definition);
                let volume = r
                    .volume
                    .map_or_else(|| "Unavailable".into(), |v| format!("{v:.2} {}³", r.unit));
                TableRowMeta::new(
                    r.definition.clone(),
                    format!("{display_name} ×{} · {volume}", r.quantity),
                )
            })
            .collect();
        let table = use_table_parts(TablePartsConfig::new(
            "cadio.bom:table",
            "Bill of materials",
            row_metas,
        ));
        let mut list = col()
            .w_full()
            .min_w(px(0.))
            .overflow_hidden()
            .gap(px(2.))
            .child(
                text("Bill of materials")
                    .text_color(crate::theme::nsh::foreground)
                    .text_size(px(t.text_body)),
            );
        if rows.is_empty() {
            list = list
                .child(text("No occurrences yet").text_color(crate::theme::nsh::muted_foreground));
        }
        for r in rows {
            let display_name = clean_display_name(&r.name, &r.definition);
            let volume = r
                .volume
                .map_or_else(|| "Unavailable".into(), |v| format!("{v:.2} {}³", r.unit));
            let metric = format!("×{} · {volume}", r.quantity);
            let label = format!("{display_name} {metric}");
            list = list.child(pane(
                w,
                format!("bom:row:{}", r.definition),
                table.bind_row(
                    row()
                        .w_full()
                        .min_w(px(0.))
                        .min_h(px(t.row_height))
                        .gap(px(6.))
                        .px(px(4.))
                        .overflow_hidden()
                        .items_center()
                        .tooltip(tooltip_text(t, label.clone()))
                        .child(
                            text(display_name)
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_color(crate::theme::nsh::foreground)
                                .text_size(px(t.text_caption)),
                        )
                        .child(
                            text(metric)
                                .flex_shrink_0()
                                .tabular_nums()
                                .text_color(crate::theme::nsh::dim)
                                .text_size(px(t.text_micro)),
                        ),
                    r.definition,
                    label,
                ),
            ));
        }
        pane(w, "bom", table.bind_root(list))
    }))
}

#[cfg(test)]
mod tests {
    use super::clean_display_name;

    #[test]
    fn clean_display_name_strips_boolean_recipes_and_operand_suffixes() {
        assert_eq!(
            clean_display_name(
                "crankcase_half/case_body__od difference crankcase_half/case_body__id",
                "crankcase_half/case_body"
            ),
            "crankcase_half/case_body"
        );
        assert_eq!(
            clean_display_name(
                "flange_washer/body__od difference flange_washer/body__id",
                "flange_washer/body"
            ),
            "flange_washer"
        );
        assert_eq!(
            clean_display_name("flange_bolt/body", "flange_bolt/body"),
            "flange_bolt"
        );
        assert_eq!(clean_display_name("plate", "f1"), "plate");
    }
}
