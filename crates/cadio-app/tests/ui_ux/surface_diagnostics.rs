//! Native workbench UI/UX & refusal contract tests for real-time Zebra reflection stripes
//! (`view.zebra`) and exact `SurfaceEval` Curvature Comb overlays (`view.curvature_comb`).

use cadio_app::session::{CommandError, CurvatureCombMetric, ZebraAxis};
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn workbench_zebra_and_curvature_comb_preserve_revision_and_undo_across_toggles() {
    let mut wb = Workbench::new();
    let cyl_id = wb
        .call(
            "doc.create_cylinder",
            json!({ "radius": 10.0, "height": 20.0 }),
        )
        .expect("create cylinder")
        .result["id"]
        .as_str()
        .expect("cyl id")
        .to_owned();

    let rev_before = wb.session().revision();
    let undo_before = wb.session().undo_depth();
    let redo_before = wb.session().redo_depth();
    let dirty_before = wb.session().is_dirty();

    // 1. Toggle Zebra on with explicit parameters, then tune, then toggle off with empty params.
    let z_on = wb
        .call(
            "view.zebra",
            json!({ "enabled": true, "stripe_count": 20, "orientation_deg": 30.0, "axis": "z" }),
        )
        .expect("enable zebra")
        .result;
    assert_eq!(z_on["enabled"], json!(true));
    assert_eq!(z_on["stripe_count"], json!(20));
    assert_eq!(z_on["axis"], json!("z"));
    assert_eq!(wb.session().view().zebra().axis, ZebraAxis::Z);
    assert_eq!(wb.session().revision(), rev_before);
    assert_eq!(wb.session().undo_depth(), undo_before);
    assert_eq!(wb.session().redo_depth(), redo_before);
    assert_eq!(wb.session().is_dirty(), dirty_before);

    let z_toggled = wb.call("view.zebra", json!({})).expect("toggle off").result;
    assert_eq!(z_toggled["enabled"], json!(false));
    assert_eq!(wb.session().revision(), rev_before);
    assert_eq!(wb.session().undo_depth(), undo_before);

    // 2. Enable Curvature Comb with face mean curvature and edge curvature, then disable.
    let c_mean = wb
        .call(
            "view.curvature_comb",
            json!({ "enabled": true, "metric": "mean", "scale": 10.0, "samples": 24 }),
        )
        .expect("enable mean comb")
        .result;
    assert_eq!(c_mean["enabled"], json!(true));
    assert_eq!(c_mean["metric"], json!("mean"));
    assert!(c_mean["non_zero_quill_count"].as_u64().unwrap_or(0) > 0);
    assert_eq!(
        wb.session().view().curvature_comb_config().metric,
        CurvatureCombMetric::Mean
    );
    assert_eq!(wb.session().revision(), rev_before);
    assert_eq!(wb.session().undo_depth(), undo_before);

    let c_edge = wb
        .call(
            "view.curvature_comb",
            json!({ "enabled": true, "metric": "edge", "scale": 5.0, "samples": 16, "entity": cyl_id }),
        )
        .expect("enable edge comb")
        .result;
    assert_eq!(c_edge["enabled"], json!(true));
    assert_eq!(c_edge["metric"], json!("edge"));
    assert!(c_edge["non_zero_quill_count"].as_u64().unwrap_or(0) > 0);
    assert_eq!(wb.session().revision(), rev_before);
    assert_eq!(wb.session().undo_depth(), undo_before);

    // Editing geometry invalidates cached overlay and refreshes automatically on resolve.
    wb.call(
        "doc.set_params",
        json!({ "id": cyl_id, "params": { "radius": 4.0 } }),
    )
    .expect("resize cylinder");
    let rev_after_edit = wb.session().revision();
    assert!(rev_after_edit > rev_before);
    assert!(
        wb.session()
            .view()
            .active_curvature_comb(rev_after_edit)
            .is_none(),
        "stale comb cache must invalidate immediately on edit"
    );
    let refreshed = wb
        .session()
        .resolve_curvature_comb()
        .expect("auto-refreshed edge comb");
    assert_eq!(refreshed.document_revision, rev_after_edit);
    assert_eq!(wb.session().revision(), rev_after_edit);
    // Circular rim edge of radius 4.0 has kappa = 1/4 = 0.25 -> with scale 5.0 -> length 1.25.
    let max_len = refreshed
        .strands
        .iter()
        .flat_map(|s| &s.samples)
        .map(|p| p.length())
        .fold(0.0_f32, f32::max);
    assert!(
        (max_len - 1.25_f32).abs() <= 1e-3,
        "refreshed R=4 circular edge quill length {max_len} expected 1.25"
    );

    let c_off = wb
        .call("view.curvature_comb", json!({ "enabled": false }))
        .expect("disable comb")
        .result;
    assert_eq!(c_off["enabled"], json!(false));
    assert!(wb.session().resolve_curvature_comb().is_none());
}

#[test]
fn workbench_surface_diagnostics_refuse_invalid_parameters_and_preserve_prior_state() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_cylinder",
        json!({ "radius": 10.0, "height": 20.0 }),
    )
    .expect("create cylinder");

    // Seed known-good Zebra and Curvature Comb settings.
    wb.call(
        "view.zebra",
        json!({ "enabled": true, "stripe_count": 12, "orientation_deg": 15.0, "axis": "y" }),
    )
    .expect("seed zebra");
    wb.call(
        "view.curvature_comb",
        json!({ "enabled": true, "metric": "gaussian", "scale": 8.0, "samples": 20 }),
    )
    .expect("seed comb");

    let rev_before = wb.session().revision();
    let zebra_before = wb.session().view().zebra();
    let comb_cfg_before = wb.session().view().curvature_comb_config().clone();

    // Out-of-range Zebra parameters refuse with CommandError::Refused and preserve state.
    for (bad_params, expected_token) in [
        (json!({ "stripe_count": 0 }), "stripe_count"),
        (json!({ "stripe_count": 256 }), "stripe_count"),
        (json!({ "orientation_deg": 1.0e40 }), "orientation_deg"),
        (json!({ "axis": "diagonal" }), "axis"),
    ] {
        let err = wb
            .call("view.zebra", bad_params.clone())
            .expect_err("invalid zebra params must refuse");
        assert!(
            matches!(err, CommandError::Refused(ref msg) if msg.contains(expected_token)),
            "params={bad_params} expected Refused naming `{expected_token}`, got {err:?}"
        );
        assert_eq!(wb.session().view().zebra(), zebra_before);
        assert_eq!(wb.session().revision(), rev_before);
    }

    // Out-of-range Curvature Comb parameters refuse with CommandError::Refused and preserve state.
    for (bad_params, expected_token) in [
        (json!({ "scale": 0.0 }), "scale"),
        (json!({ "scale": -4.0 }), "scale"),
        (json!({ "scale": 1.0e40 }), "scale"),
        (json!({ "samples": 1 }), "samples"),
        (json!({ "samples": 999 }), "samples"),
        (json!({ "iso_curves": 0 }), "iso_curves"),
        (json!({ "metric": "torsion" }), "metric"),
        (json!({ "entity": "nonexistent_body" }), "nonexistent_body"),
        (
            json!({ "entities": ["nonexistent_body"] }),
            "nonexistent_body",
        ),
    ] {
        let err = wb
            .call("view.curvature_comb", bad_params.clone())
            .expect_err("invalid curvature comb params must refuse");
        assert!(
            matches!(err, CommandError::Refused(ref msg) if msg.contains(expected_token)),
            "params={bad_params} expected Refused naming `{expected_token}`, got {err:?}"
        );
        assert_eq!(
            wb.session().view().curvature_comb_config(),
            &comb_cfg_before
        );
        assert_eq!(wb.session().revision(), rev_before);
    }
}
