//! Native workbench integration test for FEA stress heatmap overlay & disclaimer lifecycle.

use cadio_app::shell_nsh::state::Workbench;
use cadio_kernel::EARLY_WARNING_DISCLAIMER;
use serde_json::{Value, json};

fn find_face_by_normal(topology: &Value, expected: [f64; 3]) -> u64 {
    for face in topology["faces"].as_array().expect("faces") {
        if let Some(norm) = face["normal"].as_array()
            && norm.len() == 3
        {
            let dot = norm[0].as_f64().unwrap() * expected[0]
                + norm[1].as_f64().unwrap() * expected[1]
                + norm[2].as_f64().unwrap() * expected[2];
            if dot > 0.99 {
                return face["face_id"].as_u64().expect("face_id");
            }
        }
    }
    panic!("no face aligned with {expected:?}");
}

#[test]
fn workbench_stress_estimate_sets_early_warning_overlay_and_invalidates_on_edit() {
    let mut wb = Workbench::new();
    let created = wb
        .call(
            "doc.create_body",
            json!({ "width": 50.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        )
        .expect("create beam")
        .result;
    let body_id = created["id"].as_str().expect("body id").to_owned();
    let topo = wb
        .call(
            "observe.topology",
            json!({ "body_id": body_id, "kind": "faces" }),
        )
        .expect("topology")
        .result;
    let fixed_face = find_face_by_normal(&topo, [-1.0, 0.0, 0.0]);
    let tip_face = find_face_by_normal(&topo, [1.0, 0.0, 0.0]);

    let rev_before = wb.session().revision();
    let undo_before = wb.session().undo_depth();

    let out = wb
        .call(
            "observe.stress_estimate",
            json!({
                "body_id": body_id,
                "fixed_faces": [fixed_face],
                "loads": [{ "face_id": tip_face, "force_n": [0.0, 0.0, -250.0] }],
                "target_elements_per_axis": 2
            }),
        )
        .expect("stress estimate")
        .result;

    assert_eq!(out["early_warning_only"], json!(true));
    assert_eq!(out["disclaimer"], json!(EARLY_WARNING_DISCLAIMER));
    assert_eq!(wb.session().revision(), rev_before);
    assert_eq!(wb.session().undo_depth(), undo_before);

    let active = wb
        .session()
        .view()
        .active_stress_heatmap(wb.session().revision())
        .expect("overlay active on workbench");
    assert!(active.early_warning_only);
    assert_eq!(active.disclaimer, EARLY_WARNING_DISCLAIMER);
    assert!(active.peak_von_mises_mpa > 0.0 && active.peak_von_mises_mpa.is_finite());

    // Any geometry edit increments revision and automatically invalidates the stale overlay.
    wb.call("doc.cut_hole", json!({ "id": body_id, "radius": 2.0 }))
        .expect("cut hole");
    assert!(wb.session().revision() > rev_before);
    assert!(
        wb.session()
            .view()
            .active_stress_heatmap(wb.session().revision())
            .is_none(),
        "stale stress heatmap must not remain active after document mutation"
    );
}
