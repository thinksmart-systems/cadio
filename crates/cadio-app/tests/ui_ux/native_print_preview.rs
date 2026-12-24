use cadio_app::session::{SectionAxis, SectionPlane};
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn print_preview_sweeps_section_plane_without_mutating_document_and_restores_prior_section() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({ "width": 20.0, "height": 12.0, "above": 16.0, "below": 4.0 }),
    )
    .unwrap();

    // Configure an existing section plane before entering print preview so we can verify restore.
    w.call(
        "view.section",
        json!({ "enabled": true, "axis": "x", "offset": 3.5, "flip": true }),
    )
    .unwrap();
    let prior_section = w.session().view().section();
    assert_eq!(
        prior_section,
        SectionPlane {
            enabled: true,
            axis: SectionAxis::X,
            offset: 3.5,
            flip: true,
        }
    );

    let rev_before = w.session().revision();
    let undo_before = w.session().undo_depth();

    // Enable print preview at progress = 0.25 along Z.
    let started = w
        .call(
            "ui.print_preview",
            json!({ "enabled": true, "build_axis": "z", "progress": 0.25, "limit_deg": 45.0 }),
        )
        .unwrap()
        .result;
    assert_eq!(started["enabled"], true);
    assert_eq!(started["build_axis"], "z");
    assert_eq!(started["offending_faces"], 0);
    assert!(w.print_preview_highlights().is_empty());

    let min_proj = started["min_proj"].as_f64().unwrap();
    let max_proj = started["max_proj"].as_f64().unwrap();
    assert!(
        (max_proj - min_proj - 20.0).abs() < 1e-3,
        "box height should span 20.0 (below=4, above=16), got {min_proj}..{max_proj}"
    );
    let expected_25 = min_proj + 0.25 * (max_proj - min_proj);
    let sec_25 = w.session().view().section();
    assert!(sec_25.enabled);
    assert_eq!(sec_25.axis, SectionAxis::Z);
    assert!(!sec_25.flip);
    assert!(
        (f64::from(sec_25.offset) - expected_25).abs() < 1e-3,
        "expected section offset {expected_25}, got {}",
        sec_25.offset
    );
    assert_eq!(w.print_preview_eval_count(), 1);

    // Scrubbing progress updates the live section offset without mutating revision/undo or
    // recomputing overhang evaluation.
    let scrubbed = w
        .call("ui.print_preview", json!({ "progress": 0.75 }))
        .unwrap()
        .result;
    let expected_75 = min_proj + 0.75 * (max_proj - min_proj);
    let sec_75 = w.session().view().section();
    assert!(
        (f64::from(sec_75.offset) - expected_75).abs() < 1e-3,
        "expected scrubbed offset {expected_75}, got {}",
        sec_75.offset
    );
    assert!(
        (scrubbed["layer_height_mm"].as_f64().unwrap() - 15.0).abs() < 1e-2,
        "expected 15.0 mm layer height at progress 0.75, got {}",
        scrubbed["layer_height_mm"]
    );
    assert_eq!(w.session().revision(), rev_before);
    assert_eq!(w.session().undo_depth(), undo_before);
    assert_eq!(
        w.print_preview_eval_count(),
        1,
        "scrubbing progress must reuse cached overhang evaluation"
    );

    // Disabling print preview restores the prior section plane state cleanly.
    let stopped = w
        .call("ui.print_preview", json!({ "enabled": false }))
        .unwrap()
        .result;
    assert_eq!(stopped["enabled"], false);
    assert_eq!(w.session().view().section(), prior_section);
    assert_eq!(w.session().revision(), rev_before);
    assert_eq!(w.session().undo_depth(), undo_before);
}

#[test]
fn print_preview_highlights_overhang_faces_on_60_deg_cantilever_and_zero_on_plain_box() {
    // 1. Plain box reports 0 offending faces and emits no overhang highlights.
    let mut box_wb = Workbench::new();
    box_wb
        .call(
            "doc.create_body",
            json!({ "width": 16.0, "height": 16.0, "above": 12.0, "below": 1.0 }),
        )
        .unwrap();
    let box_info = box_wb
        .call(
            "ui.print_preview",
            json!({ "enabled": true, "build_axis": "z", "limit_deg": 45.0 }),
        )
        .unwrap()
        .result;
    assert_eq!(box_info["offending_faces"], 0);
    assert!(box_wb.print_preview_highlights().is_empty());

    // 2. 60-degree cantilever profile in XY (Y is build axis) has a slanted underside at 60 deg
    // from vertical: dx = 10, dy = 10 / sqrt(3) => atan2(10, 10/sqrt(3)) = 60 deg.
    let dz = 10.0 / 3.0_f64.sqrt();
    let mut cant_wb = Workbench::new();
    let id = cant_wb
        .call(
            "doc.create_profile",
            json!({
                "points": [
                    [0.0, 0.0],
                    [10.0, 0.0],
                    [10.0, 10.0],
                    [20.0, 10.0 + dz],
                    [20.0, 22.0],
                    [0.0, 22.0]
                ],
                "above": 15.0,
                "below": 1.0
            }),
        )
        .unwrap()
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Rotate +90 deg around X (tilt = 90) so the profile's Y axis becomes the world +Z build axis.
    cant_wb
        .call("doc.place", json!({ "id": id, "tilt": 90.0 }))
        .unwrap();

    let info = cant_wb
        .call(
            "ui.print_preview",
            json!({ "enabled": true, "build_axis": "z", "limit_deg": 45.0, "progress": 0.5 }),
        )
        .unwrap()
        .result;
    let offending = info["offending_faces"].as_u64().unwrap();
    let worst = info["worst_overhang_deg"].as_f64().unwrap();
    assert!(
        offending > 0,
        "60-deg cantilever must report offending_faces > 0, got {info}"
    );
    assert!(
        (worst - 60.0).abs() < 0.5,
        "expected ~60.0 deg worst overhang, got {worst}"
    );

    let highlights = cant_wb.print_preview_highlights();
    assert_eq!(
        highlights.len(),
        offending as usize,
        "each offending overhang face should emit a GPU face highlight"
    );
    assert!(
        highlights
            .iter()
            .all(|h| h.kind == cadio_app::gpu::HighlightKind::Face),
        "overhang highlights must target individual faces"
    );

    // Disabling print preview clears overhang highlights and restores unclipped view.
    cant_wb
        .call("ui.print_preview", json!({ "enabled": false }))
        .unwrap();
    assert!(cant_wb.print_preview_highlights().is_empty());
    assert!(!cant_wb.session().view().section().enabled);
}

#[test]
fn print_preview_toolbar_mounts_in_viewport_and_replaces_generic_section_bar() {
    use super::native_gestures::Mounted;

    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 10.0, "below": 1.0 }),
    )
    .unwrap();
    let mut app = Mounted::new(w);

    assert!(!app.has("viewport:print_preview"));
    app.call(
        "ui.print_preview",
        json!({ "enabled": true, "progress": 0.4 }),
    )
    .unwrap();
    assert!(app.has("viewport:print_preview"));
    assert!(app.has("print_preview:play"));
    assert!(app.has("print_preview:scrubber"));
    assert!(app.has("print_preview:close"));
    assert!(
        !app.has("viewport:section"),
        "generic section bar must stay hidden while print preview toolbar is active"
    );

    app.click("print_preview:close");
    assert!(!app.has("viewport:print_preview"));
    assert!(!app.state.borrow().session().view().section().enabled);
}

#[test]
fn print_preview_refreshes_cache_highlights_and_section_plane_when_body_edited_while_paused() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 6.0, "below": 2.0 }),
    )
    .unwrap();

    // Enable print preview paused at progress = 0.5 on the initial plain box (height 8 mm).
    let initial = w
        .call(
            "ui.print_preview",
            json!({ "enabled": true, "playing": false, "build_axis": "z", "progress": 0.5, "limit_deg": 45.0 }),
        )
        .unwrap()
        .result;
    assert_eq!(initial["offending_faces"], 0);
    assert!(w.print_preview_highlights().is_empty());
    let evals_initial = w.print_preview_eval_count();
    let offset_initial = w.session().view().section().offset;

    // While print preview remains enabled and paused, add and rotate a taller 60-deg cantilever
    // body (Z height 0..22), changing both overhangs and scene Z bounds without scrubbing.
    let dz = 10.0 / 3.0_f64.sqrt();
    let cant_id = w
        .call(
            "doc.create_profile",
            json!({
                "points": [
                    [0.0, 0.0],
                    [10.0, 0.0],
                    [10.0, 10.0],
                    [20.0, 10.0 + dz],
                    [20.0, 22.0],
                    [0.0, 22.0]
                ],
                "above": 15.0,
                "below": 1.0
            }),
        )
        .unwrap()
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.call("doc.place", json!({ "id": cant_id, "tilt": 90.0 }))
        .unwrap();

    // Without any follow-up `ui.print_preview` call, highlights, telemetry, and section offset
    // must already reflect the edited scene.
    assert!(
        w.print_preview_eval_count() > evals_initial,
        "cache must refresh automatically when document edits occur while paused"
    );
    let refreshed = w.print_preview_info();
    assert!(
        refreshed.offending_faces > 0,
        "toolbar/telemetry must report new overhangs immediately, got {refreshed:?}"
    );
    assert!(
        (refreshed.worst_overhang_deg - 60.0).abs() < 0.5,
        "expected ~60 deg overhang after placing cantilever, got {}",
        refreshed.worst_overhang_deg
    );
    assert_eq!(
        w.print_preview_highlights().len(),
        refreshed.offending_faces,
        "viewport highlights must immediately show the new offending faces"
    );
    let expected_offset = refreshed.min_proj + 0.5 * (refreshed.max_proj - refreshed.min_proj);
    let offset_after = w.session().view().section().offset;
    assert!(
        (f64::from(offset_after) - expected_offset).abs() < 1e-3,
        "section plane offset must update to new midpoint {expected_offset}, got {offset_after}"
    );
    assert!(
        (offset_after - offset_initial).abs() > 1.0,
        "section offset should have shifted from {offset_initial} to {offset_after}"
    );
}

#[test]
fn print_preview_exits_cleanly_when_manual_view_section_is_invoked() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({ "width": 16.0, "height": 12.0, "above": 10.0, "below": 2.0 }),
    )
    .unwrap();

    w.call(
        "ui.print_preview",
        json!({ "enabled": true, "playing": true, "build_axis": "z", "progress": 0.4 }),
    )
    .unwrap();
    assert!(w.print_preview_info().enabled);
    assert!(w.print_preview_info().playing);

    // Invoking `view.section` manually while print preview is active exits print preview cleanly
    // and keeps the user's manual section plane intact.
    w.call(
        "view.section",
        json!({ "enabled": true, "axis": "y", "offset": 2.25, "flip": true }),
    )
    .unwrap();
    let info = w.print_preview_info();
    assert!(!info.enabled);
    assert!(!info.playing);
    assert!(w.print_preview_highlights().is_empty());
    assert_eq!(
        w.session().view().section(),
        SectionPlane {
            enabled: true,
            axis: SectionAxis::Y,
            offset: 2.25,
            flip: true,
        }
    );
}
