use super::{
    clean_name, collect_parts, format_parts_count, part_matches_query, section_slider_bounds,
};
use crate::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn section_slider_bounds_tracks_off_origin_geometry() {
    let mut wb = Workbench::new();
    let id = wb
        .call(
            "doc.create_body",
            json!({"width": 20.0, "height": 20.0, "above": 9.0, "below": 1.0}),
        )
        .expect("create body")
        .result["id"]
        .as_str()
        .expect("id")
        .to_owned();
    wb.call("doc.place", json!({"id": id, "x": 110.0}))
        .expect("move body to x=110");
    wb.call("view.section", json!({"enabled": true, "axis": "x"}))
        .expect("enable x section");
    let sec = wb.session().view().section();
    let (min, max, _step) = section_slider_bounds(wb.session(), sec);
    assert!(
        min <= 100.0 && max >= 120.0,
        "section slider bounds must cover off-origin geometry X=100..120, got [{min}, {max}]"
    );
}

#[test]
fn clean_name_strips_body_and_suffixed_body_feature_paths() {
    assert_eq!(
        clean_name(
            "crankcase_half/case_body__od difference crankcase_half/case_body__id",
            "crankcase_half/case_body"
        ),
        "crankcase_half"
    );
    assert_eq!(
        clean_name("crankcase_half/case_body", "crankcase_half/case_body"),
        "crankcase_half"
    );
    assert_eq!(
        clean_name("crankcase_skirt/body", "crankcase_skirt/body"),
        "crankcase_skirt"
    );
    assert_eq!(
        clean_name("housing/top_cover", "housing/top_cover"),
        "housing/top_cover"
    );
}

#[test]
fn collect_parts_excludes_hidden_template_prototypes_and_indexes_grouped_instances() {
    let source = r#"use cadio_design::prelude::*;

pub fn crankcase_half() -> Part {
    Part::build("crankcase_half", |p| {
        p.tube("case_body", 20.0.mm(), 14.0.mm(), 8.0.mm());
    })
}

pub fn crankcase_skirt() -> Part {
    Part::new("crankcase_skirt").box_("body", 6.0.mm(), 4.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn engine() -> Assembly {
    Assembly::build("engine", |asm| {
        asm.place(crankcase_half, Placement::at_z(0.0.mm()));
        asm.place(crankcase_half, Placement::at_z(10.0.mm()));
        asm.place(crankcase_skirt, Placement::at_x(20.0.mm()));
        asm.place(crankcase_skirt, Placement::at_x(30.0.mm()));
        asm.place(crankcase_skirt, Placement::at_x(40.0.mm()));
    })
}
"#;

    let mut wb = Workbench::new();
    wb.call("doc.apply_rust_dsl", json!({"source": source}))
        .expect("apply engine dsl");

    let (rows, _) = collect_parts(&wb);
    assert_eq!(
        rows.len(),
        5,
        "only placed occurrences (2 halves + 3 skirts) should appear, excluding hidden template prototypes: {rows:?}"
    );
    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(
        titles,
        vec![
            "crankcase_half #1",
            "crankcase_half #2",
            "crankcase_skirt #1",
            "crankcase_skirt #2",
            "crankcase_skirt #3",
        ]
    );
    assert!(
        rows.iter().all(|r| !r.title.contains("/case_body")),
        "occurrence titles must not leak `/case_body`: {rows:?}"
    );
    assert!(
        rows.iter()
            .all(|r| r.group_key.as_deref() != Some("crankcase_half/case_body")),
        "group keys must not leak `/case_body`: {rows:?}"
    );

    // Filtered count formatting: `M / N` when query active, `N` when empty.
    let matched = rows
        .iter()
        .filter(|r| part_matches_query(r, "half"))
        .count();
    assert_eq!(matched, 2);
    assert_eq!(format_parts_count(matched, rows.len(), true), "2 / 5");
    assert_eq!(format_parts_count(rows.len(), rows.len(), false), "5");

    // Hiding a real placed occurrence keeps it visible in Parts so the user can toggle it back on.
    let first_id = rows[0].id.clone();
    wb.call("doc.set_hidden", json!({"id": first_id, "hidden": true}))
        .expect("hide first crankcase_half");
    let (after_hide, _) = collect_parts(&wb);
    assert_eq!(after_hide.len(), 5);
    assert!(after_hide[0].hidden);
    assert_eq!(after_hide[0].title, "crankcase_half #1");
}
