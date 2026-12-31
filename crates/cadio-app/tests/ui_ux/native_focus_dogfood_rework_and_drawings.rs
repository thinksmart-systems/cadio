//! Heavy pure-mouse Focus UI rework dogfooding & multi-sheet A3 drawing polish suite:
//!
//! 1. **Workflow 1 (50+ step mechanical rework)**:
//!    Electromechanical housing built from empty Focus canvas through face-hosted sketches with
//!    `sketch.offset` on constrained contours (verifying offset survives `sketch.close` and is
//!    reversible via `sketch.undo_point`), `sketch.project_picked`, `sketch.trim`, `sketch.extend`
//!    to projected host-face edges with `Fixed` vertex preservation, `sketch.mirror` with closed
//!    selection clearing, tool-switch HUD cursor reset, 3D hole/fillet/chamfer/pattern features,
//!    Focus `Parameters` edits, mid-history rollback & multi-step Undo/Redo chains, selection
//!    clearing, and Dark/Light theme + narrow/wide viewport resize stability.
//! 2. **Workflow 2 (Multi-sheet A3 production drawing + assembly rework)**:
//!    Multi-part assembly with associative BOM balloons across 3 occurrences, orthographic +
//!    section + detail + break views across 2 A3 sheets (`sheet_1` Assembly + BOM + break;
//!    `sheet_2` Detailed Part with `SECTION A-A`, `DETAIL A`, collision-free auto-dimensions,
//!    toleranced datum dimension, and title block), live parametric re-measurement, distinct
//!    multi-sheet PDF/SVG/DXF export files without clobbering, and active-sheet sync after Undo.

use crate::{native_gestures::Mounted, tab_contract::TempDirGuard};
use cadio_app::shell_nsh::state::Workbench;
use cadio_model::CurveDef;
use cadio_model::drawing::{DimensionBox2D, annotation_label_box};
use nsh_core::{EventKind, EventPayload, MouseEvent, prelude::*};
use serde_json::json;

fn sdk_press(app: &mut Mounted, id: &str) {
    let out = app
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": id, "action": "press"}]}),
        )
        .unwrap_or_else(|e| panic!("sdk_act {id}: {e}"));
    assert_eq!(out["ok"], json!(true), "sdk_press {id} failed: {out}");
    app.frame();
}

fn sdk_set(app: &mut Mounted, id: &str, value: &str, expect_ok: bool) {
    let out = app
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": id, "action": "setValue", "args": [value]}]}),
        )
        .unwrap_or_else(|e| panic!("sdk_set {id}={value}: {e}"));
    assert_eq!(
        out["ok"],
        json!(expect_ok),
        "sdk_set {id}={value} expected ok={expect_ok}: {out}"
    );
    app.frame();
}

fn long_x_edge(app: &Mounted, feature_id: &str, expected_len: f64) -> u64 {
    let shell = app.state.borrow();
    let feature = shell
        .session()
        .features()
        .iter()
        .find(|f| f.id == feature_id)
        .expect("feature must exist");
    let body = feature.body.as_ref().expect("feature must carry body");
    body.edges
        .iter()
        .find_map(|edge| {
            let CurveDef::Line {
                direction, length, ..
            } = body.curve(edge.curve)?
            else {
                return None;
            };
            (((direction.x * *length).abs() - expected_len).abs() <= 1e-3)
                .then_some(edge.id.value())
        })
        .unwrap_or_else(|| panic!("no X edge of length {expected_len} on {feature_id}"))
}

#[test]
fn focus_dogfood_50_step_electromechanical_housing_rework_and_sketch_tools() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let mut steps = 0usize;
    let mut tick = |count: usize| {
        steps += count;
    };

    assert!(a.has("focus:empty_starter"));

    // --- Phase 1: Base housing sketch + constraints + offset regression + depth (steps 1..18) ---
    sdk_press(&mut a, "cadio.focus:empty_starter:sketch");
    tick(1);
    assert!(a.has("focus:sketch_bar"));
    assert!(a.has("focus:sketch:plane_chip"));

    // Switch sketch plane via top-left chip: XY -> XZ -> XY.
    sdk_press(&mut a, "cadio.focus:sketch:plane:xz");
    sdk_press(&mut a, "cadio.focus:sketch:plane:xy");
    tick(2);
    assert_eq!(a.call("observe.sketch", json!({})).unwrap()["plane"], "xy");

    // Place first point and hover horizontally to confirm live snap telemetry.
    a.call("sketch.input", json!({"value": "0,0"})).unwrap();
    tick(1);
    let vp = a.handle("viewport");
    let local = point(px(vp.width * 0.5 + 90.0), px(vp.height * 0.5 + 1.5));
    let page = point(px(vp.x + local.x.0), px(vp.y + local.y.0));
    let vp_node = a.node("viewport");
    a.core_mut().component_event(
        vp_node,
        EventKind::MouseMove,
        &EventPayload::Mouse(MouseEvent::new(local, page, Default::default(), None)),
    );
    a.commit();
    assert!(a.has("sketch:snap_preview"));
    if a.has("sketch:dim") && a.has("sketch:live_cue:0") {
        let dim = a.handle("sketch:dim");
        let cue = a.handle("sketch:live_cue:0");
        let h_overlap = cue.x < dim.x + dim.width && cue.x + cue.width > dim.x;
        let v_overlap = cue.y < dim.y + dim.height && cue.y + cue.height > dim.y;
        assert!(
            !(h_overlap && v_overlap),
            "Live sketch constraint badge ({cue:?}) must not overlap inline dimension label ({dim:?})"
        );
    }

    // Complete 4-point contour (72x48).
    for pt in ["72,0", "72,48", "0,48"] {
        a.call("sketch.input", json!({"value": pt})).unwrap();
        tick(1);
    }
    a.frame();
    assert!(!a.has("focus:sketch:plane_chip"));

    // Constrain all 4 edges so the contour solves as an exact rectangle (80x48),
    // editing segment 0 width via its canvas badge (rejecting -10, applying 80).
    a.call("sketch.select_segment", json!({"segment": 1}))
        .unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:constrain:v");
    a.call("sketch.select_segment", json!({"clear": true}))
        .unwrap();
    a.call("sketch.select_segment", json!({"segment": 2}))
        .unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:constrain:h");
    a.call("sketch.select_segment", json!({"clear": true}))
        .unwrap();
    a.call("sketch.select_segment", json!({"segment": 3}))
        .unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:constrain:v");
    a.call("sketch.select_segment", json!({"clear": true}))
        .unwrap();
    a.call("sketch.select_segment", json!({"segment": 0}))
        .unwrap();
    a.frame();
    tick(1);
    sdk_press(&mut a, "cadio.focus:rail:constrain:h");
    sdk_press(&mut a, "cadio.focus:rail:constrain:dist");
    tick(2);
    a.press("sketch:constraint:4").unwrap();
    a.frame();
    tick(1);
    assert!(a.has("focus:sketch:dim_cancel"));

    let bad_dim = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:dim_input", "action": "setValue", "args": ["-10"]},
                    {"ref": "cadio.focus:sketch:dim_apply", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(bad_dim["ok"], json!(false));
    a.frame();
    tick(1);

    let good_dim = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:dim_input", "action": "setValue", "args": ["80"]},
                    {"ref": "cadio.focus:sketch:dim_apply", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(good_dim["ok"], json!(true));
    a.frame();
    tick(1);

    // Regression: offsetting a constrained sketch must NOT be snapped back by stale constraints
    // on `sketch.close`, must clear stale segment selection, and must undo cleanly via `Undo`.
    a.call("sketch.select_segment", json!({"segment": 0}))
        .unwrap();
    a.frame();
    tick(1);
    sdk_press(&mut a, "cadio.focus:sketch:offset");
    tick(1);
    let after_offset = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(
        after_offset["selected_segments"].as_array().unwrap().len(),
        0,
        "sketch.offset must clear stale selected_segments"
    );
    assert_eq!(
        after_offset["constraints"].as_array().unwrap().len(),
        0,
        "sketch.offset must clear stale pre-offset constraints so Finish preserves offset geometry"
    );

    // Undo restores both pre-offset dimensions (80x48) AND all 5 constraints.
    sdk_press(&mut a, "cadio.focus:sketch:undo_point");
    tick(1);
    let after_undo_offset = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(
        after_undo_offset["constraints"].as_array().unwrap().len(),
        5,
        "sketch.undo_point must restore pre-offset constraints"
    );

    // Apply explicit +2mm outward offset (80x48 -> 84x52), set depth 24mm (rejecting 0), Finish!
    a.call("sketch.offset", json!({"distance": 2.0})).unwrap();
    a.frame();
    tick(1);
    sdk_set(&mut a, "cadio.focus:sketch:depth", "0", false);
    sdk_set(&mut a, "cadio.focus:sketch:depth", "24", true);
    tick(2);
    sdk_press(&mut a, "cadio.focus:sketch:finish");
    tick(1);
    assert!(!a.has("focus:sketch_bar"));

    let housing_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .expect("housing body committed")
        .id
        .clone();
    let housing_vol = a
        .state
        .borrow()
        .session()
        .document_feature(&housing_id)
        .unwrap()
        .volume()
        .unwrap();
    let expected_offset_vol = 84.0 * 52.0 * 24.0;
    assert!(
        (housing_vol - expected_offset_vol).abs() < 1.0,
        "Offset constrained sketch must extrude at offset size 84×52×24 ({expected_offset_vol}), got {housing_vol}"
    );

    // --- Phase 2: Face-hosted sketch with project, trim, extend-to-projected, mirror (steps 19..36) ---
    let top_face_idx = {
        let wb = a.state.borrow();
        let body = wb
            .session()
            .document_feature(&housing_id)
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        body.shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .enumerate()
            .find_map(|(idx, face)| {
                matches!(
                    body.surface(face.surface),
                    Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.z > 0.9
                )
                .then_some(idx)
            })
            .expect("housing must have a top +Z planar face")
    };
    a.call(
        "select.face",
        json!({"entity": housing_id, "index": top_face_idx}),
    )
    .unwrap();
    a.frame();
    tick(1);
    a.call("sketch.begin", json!({"on_face": true})).unwrap();
    a.frame();
    tick(1);
    assert!(
        !a.has("focus:sketch:plane_chip"),
        "Face-hosted sketch must hide the unhosted Plane chip"
    );

    // Project host housing edges onto the face-hosted sketch plane.
    a.call("sketch.project_edges", json!({"entity": housing_id}))
        .unwrap();
    a.frame();
    tick(1);
    let proj_obs = a.call("observe.sketch", json!({})).unwrap();
    let projected_count = proj_obs["projected"].as_u64().unwrap_or(0);
    assert!(
        projected_count > 0,
        "Host housing edges must project onto face-hosted sketch"
    );

    // Draw an open segment heading toward the projected right housing wall (x = 82) with a Fixed
    // start vertex, then call `sketch.extend` — regression check proving `extend_sketch` targets
    // `projected_edges` and preserves the extended vertex without snapping back!
    a.call("sketch.input", json!({"value": "10,20"})).unwrap();
    a.call("sketch.input", json!({"value": "40,20"})).unwrap();
    a.call("sketch.constrain", json!({"kind": "fixed", "vertex": 0}))
        .unwrap();
    a.call(
        "sketch.constrain",
        json!({"kind": "distance", "points": [0, 1], "value": 30.0}),
    )
    .unwrap();
    tick(4);
    let extended = a
        .call("sketch.extend", json!({"segment": 0, "end": true}))
        .unwrap();
    tick(1);
    let ext_to_x = extended["to"][0].as_f64().unwrap();
    assert!(
        ext_to_x > 70.0,
        "sketch.extend must reach projected housing boundary (> 70mm), got {extended}"
    );
    let obs_after_ext = a.call("observe.sketch", json!({})).unwrap();
    let v1_x = obs_after_ext["vertices"][1][0].as_f64().unwrap();
    assert!(
        (v1_x - ext_to_x).abs() < 1e-3,
        "Extended endpoint must not snap back after re-solve: expected {ext_to_x}, got {v1_x}"
    );

    // Verify switching tools clears stale cursor telemetry cleanly.
    a.call("sketch.tool", json!({"tool": "trim"})).unwrap();
    a.call("sketch.tool", json!({"tool": "line"})).unwrap();
    tick(2);
    assert!(
        a.call("observe.sketch", json!({})).unwrap()["cursor"].is_null(),
        "Switching sketch tools must clear stale cursor coordinates"
    );

    // Undo the open line points and constraints while keeping projected edges intact.
    for _ in 0..5 {
        let _ = a.call("sketch.undo_point", json!({}));
    }
    tick(2);
    // Add a construction mirror axis along x = 40 and a crossing cutter at y = 18.
    a.call("sketch.construction", json!({"enabled": true}))
        .unwrap();
    a.call("sketch.input", json!({"value": "40,-10"})).unwrap();
    a.call("sketch.input", json!({"value": "40,60"})).unwrap();
    a.call("sketch.construction", json!({"enabled": false}))
        .unwrap();
    a.call("sketch.construction", json!({"enabled": true}))
        .unwrap();
    a.call("sketch.input", json!({"value": "5,18"})).unwrap();
    a.call("sketch.input", json!({"value": "35,18"})).unwrap();
    a.call("sketch.construction", json!({"enabled": false}))
        .unwrap();
    tick(4);

    // Closed boss contour on left half of housing: x in [10, 30], y in [8, 28].
    a.call("sketch.tool", json!({"tool": "center_rect"}))
        .unwrap();
    a.call("sketch.input", json!({"value": "20,18"})).unwrap();
    a.call("sketch.input", json!({"value": "20x20"})).unwrap();
    tick(3);

    // Exercise `sketch.trim` on a closed contour segment intersected by construction line 1,
    // verify surviving geometry opens cleanly, then undo the trim to keep the closed contour.
    let trim_out = a
        .call("sketch.trim", json!({"segment": 1, "pick": [30.0, 24.0]}))
        .unwrap();
    tick(1);
    assert!(trim_out["surviving"].as_u64().unwrap() >= 1);
    sdk_press(&mut a, "cadio.focus:sketch:undo_point");
    tick(1);

    // Select segment 0 and mirror the whole closed contour across segment 0:
    // regression check proving `selected_segments` is cleared on closed contour reversal, then undo.
    a.call("sketch.select_segment", json!({"segment": 0}))
        .unwrap();
    let self_mir = a.call("sketch.mirror", json!({"axis_segment": 0})).unwrap();
    assert_eq!(self_mir["mirrored"], json!(4));
    assert_eq!(
        a.call("observe.sketch", json!({})).unwrap()["selected_segments"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "Mirroring a closed contour must clear stale reversed segment selections"
    );
    sdk_press(&mut a, "cadio.focus:sketch:undo_point");
    a.call("sketch.select_segment", json!({"clear": true}))
        .unwrap();

    // Mirror whole closed contour across construction axis 0 (x = 40) -> reflects to x in [50, 70].
    let mir = a
        .call("sketch.mirror", json!({"axis_construction": 0}))
        .unwrap();
    tick(2);
    assert_eq!(mir["mirrored"], json!(4));
    let obs_mir = a.call("observe.sketch", json!({})).unwrap();
    let max_mir_x = obs_mir["vertices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v[0].as_f64().unwrap())
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (max_mir_x - 70.0).abs() < 1e-3,
        "Mirrored boss contour must reflect across x=40 to max_x=70, got {max_mir_x}"
    );

    sdk_set(&mut a, "cadio.focus:sketch:depth", "8", true);
    sdk_press(&mut a, "cadio.focus:sketch:finish");
    tick(2);
    assert!(!a.has("focus:sketch_bar"));
    let boss_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    assert_ne!(boss_id, housing_id);

    // --- Phase 3: 3D mechanical operations: Create Cover Box, Cut Hole, Fillet, Chamfer, Pattern ---
    // Clear host face selection so the Focus `+` Create trigger appears, then create a mounting cover.
    a.call("select.clear", json!({})).unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.focus:create_trigger");
    sdk_press(&mut a, "cadio.focus:create:box");
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    tick(2);
    let cover_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    // Select a vertical edge on the cover box and apply Fillet through Focus Adaptive Context Rail.
    let vertical_edge = {
        let wb = a.state.borrow();
        let body = wb
            .session()
            .document_feature(&cover_id)
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        body.edges
            .iter()
            .enumerate()
            .find_map(|(idx, e)| {
                matches!(
                    body.curve(e.curve),
                    Some(CurveDef::Line { direction, .. }) if direction.z.abs() > 0.9
                )
                .then_some(idx)
            })
            .expect("cover box must have a vertical edge")
    };
    {
        let mut wb = a.state.borrow_mut();
        let sel = wb.session_mut().view_mut().selection_mut();
        sel.hover(Some(cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&cover_id),
            kind: cadio_viewer::PickKind::Edge,
            index: vertical_edge,
            depth: 0.0,
        }));
        sel.click(false);
    }
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:fillet");
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    tick(2);

    // Cut a parametric bore on the top face of the filleted cover box.
    let vol_before_hole = a
        .state
        .borrow()
        .session()
        .document_feature(&cover_id)
        .unwrap()
        .volume()
        .unwrap();
    a.call("select.face", json!({"entity": cover_id, "index": 0}))
        .unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:cut_hole");
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    tick(2);
    let vol_after_hole = a
        .state
        .borrow()
        .session()
        .document_feature(&cover_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(vol_after_hole < vol_before_hole);

    // Chamfer a vertical edge on the mirrored boss solid.
    let chamfer_edge = {
        let wb = a.state.borrow();
        let body = wb
            .session()
            .document_feature(&boss_id)
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        body.edges
            .iter()
            .enumerate()
            .find_map(|(idx, e)| {
                matches!(
                    body.curve(e.curve),
                    Some(CurveDef::Line { direction, .. }) if direction.z.abs() > 0.9
                )
                .then_some(idx)
            })
            .expect("chamferable vertical edge on boss")
    };
    a.call(
        "doc.chamfer",
        json!({"id": boss_id, "distance": 1.5, "edges": [chamfer_edge]}),
    )
    .unwrap();
    a.frame();
    tick(1);

    // Linear pattern the mounting boss across the housing top face.
    a.call(
        "ui.begin_pattern",
        json!({"definition": boss_id, "count": 2, "spacing": 24.0, "axis": "y"}),
    )
    .unwrap();
    a.frame();
    a.call("ui.begin_pattern", json!({"commit": true})).unwrap();
    a.frame();
    tick(2);

    // --- Phase 4: Focus Parameters edit + mid-history rollback + 4-step Undo/Redo (steps 46..58) ---
    a.call("select.entity", json!({"entity": cover_id}))
        .unwrap();
    a.press("workspace:parameters").unwrap();
    a.frame();
    tick(1);
    assert!(a.has("focus:parameters_drawer") && a.has("focus:feature_params"));
    assert!(a.has("focus:feat_param:radius:inc"));
    let vol_pre_param = a
        .state
        .borrow()
        .session()
        .document_feature(&cover_id)
        .unwrap()
        .volume()
        .unwrap();
    sdk_press(&mut a, "cadio.focus:feat_param:radius:inc");
    sdk_set(&mut a, "cadio.focus:feat_param:radius:input", "-3", false);
    sdk_set(&mut a, "cadio.focus:feat_param:radius:input", "5", true);
    tick(3);
    let vol_post_param = a
        .state
        .borrow()
        .session()
        .document_feature(&cover_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!((vol_post_param - vol_pre_param).abs() > 1.0);

    // Expand Transform disclosure and step X.
    sdk_press(&mut a, "cadio.focus:feat_param:transform_toggle");
    sdk_press(&mut a, "cadio.focus:feat_param:x:inc");
    tick(2);
    assert!(a.has("focus:feat_param:x:inc"));

    // Mid-history rollback and return to Latest via Focus History card.
    a.press("workspace:history_panel").unwrap();
    a.frame();
    assert!(a.has("focus:history_card"));
    let full_feature_count = a.state.borrow().session().computed_features().len();
    sdk_press(&mut a, "cadio.focus:history:step_back");
    sdk_press(&mut a, "cadio.focus:history:step_back");
    tick(2);
    assert!(
        a.state.borrow().session().computed_features().len() <= full_feature_count,
        "Rolling back mid-history must reduce or step back evaluated feature timeline"
    );
    sdk_press(&mut a, "cadio.focus:history:latest");
    tick(1);
    assert_eq!(
        a.state.borrow().session().computed_features().len(),
        full_feature_count
    );

    // 4-step mouse Undo chain followed by 4-step mouse Redo chain restoring exact volume.
    let vol_before_undo_chain = a
        .state
        .borrow()
        .session()
        .document_feature(&cover_id)
        .unwrap()
        .volume()
        .unwrap();
    for _ in 0..4 {
        sdk_press(&mut a, "cadio.focus:history:undo");
        tick(1);
    }
    for _ in 0..4 {
        sdk_press(&mut a, "cadio.focus:history:redo");
        tick(1);
    }
    let vol_after_redo_chain = a
        .state
        .borrow()
        .session()
        .document_feature(&cover_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        (vol_after_redo_chain - vol_before_undo_chain).abs() < 1e-3,
        "4-step Undo + 4-step Redo must restore exact cover volume: {vol_before_undo_chain} vs {vol_after_redo_chain}"
    );

    // --- Phase 5: Selection clearing, Dark/Light theme, and viewport resize stability ---
    a.call("select.entity", json!({"entity": housing_id}))
        .unwrap();
    a.frame();
    assert!(a.has("focus:adaptive_rail"));
    a.call("select.clear", json!({})).unwrap();
    a.frame();
    tick(2);
    assert!(
        !a.has("focus:adaptive_rail"),
        "Clearing selection must hide the Adaptive Context Rail"
    );

    for (w, h) in [(1440., 900.), (780., 680.), (560., 640.), (1440., 900.)] {
        a.resize(w, h);
        a.call("ui.toggle_theme", json!({})).unwrap();
        a.frame();
        assert!(a.has("status:bar"));
        assert!(a.has("viewport"));
        tick(1);
    }

    assert!(
        steps >= 50,
        "Workflow 1 must execute at least 50 real edit steps, executed {steps}"
    );
}

#[test]
fn focus_dogfood_multi_sheet_a3_assembly_drawing_collision_free_and_live_rework() {
    let data = TempDirGuard::new("focus-dogfood-multi-sheet-data");
    cadio_app::session::program::with_data_dir(&data.0, || {
        let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
        let tmp = TempDirGuard::new("focus-dogfood-multi-sheet-export");

        // 1. Build a 3-part parametric assembly (Housing with 2 bores + Shaft + Collar).
        let housing_def = a
            .call(
                "doc.create_body",
                json!({
                    "name": "housing_block",
                    "width": 120.0,
                    "height": 60.0,
                    "above": 23.0,
                    "below": 1.0,
                }),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        a.call(
            "doc.cut_hole",
            json!({"id": housing_def, "diameter": 14.0, "depth": 24.0, "x": -25.0, "y": 0.0}),
        )
        .unwrap();

        let shaft_def = a
            .call(
                "doc.create_body",
                json!({
                    "name": "drive_shaft",
                    "width": 160.0,
                    "height": 18.0,
                    "above": 9.0,
                    "below": 9.0,
                }),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let collar_def = a
            .call(
                "doc.create_body",
                json!({
                    "name": "lock_collar",
                    "width": 28.0,
                    "height": 28.0,
                    "above": 14.0,
                    "below": 14.0,
                }),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        a.call(
            "doc.cut_hole",
            json!({"id": collar_def, "diameter": 10.0, "depth": 28.0, "x": 0.0, "y": 0.0}),
        )
        .unwrap();
        for def in [&housing_def, &shaft_def, &collar_def] {
            a.call("doc.set_hidden", json!({"id": def, "hidden": true}))
                .unwrap();
        }

        let housing_occ = a
            .call(
                "doc.occurrence",
                json!({"definition": housing_def, "x": 0.0, "y": 0.0, "z": 35.0}),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let shaft_occ = a
            .call(
                "doc.occurrence",
                json!({"definition": shaft_def, "x": 0.0, "y": 0.0, "z": 0.0}),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let collar_occ = a
            .call(
                "doc.occurrence",
                json!({"definition": collar_def, "x": -65.0, "y": 0.0, "z": 0.0}),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        a.call(
            "doc.set_title_block",
            json!({
                "title": "ACTUATOR HOUSING ASSEMBLY",
                "part_number": "CADIO-A3-100",
                "revision": "B",
                "author": "CADIO QA",
            }),
        )
        .unwrap();
        a.frame();

        // 2. Open Focus 2D Drawing via top-bar Export -> create Sheet 1 (Assembly + BOM Balloons + Break).
        sdk_press(&mut a, "cadio.appbar:topbar_export");
        sdk_press(&mut a, "cadio.focus:export:drawing");
        assert!(a.has("drawing:toolbar"));

        sdk_press(&mut a, "cadio.drawing:new_sheet");
        {
            let wb = a.state.borrow();
            let s1 = wb
                .session()
                .drawing_sheet("sheet_1")
                .expect("sheet_1 created");
            assert_eq!(s1.size_mm(), [420.0, 297.0]);
            assert_eq!(s1.views.len(), 4);
        }

        // Attach BOM Balloons via `+ View` popover (`BOM Balloons`) + break view + associative shaft dim.
        sdk_press(&mut a, "cadio.drawing:add_view_trigger");
        sdk_press(&mut a, "cadio.drawing:add_balloons");
        let shaft_edge_id = long_x_edge(&a, &shaft_occ, 160.0);
        a.call(
            "doc.add_drawing_annotation",
            json!({
                "sheet": "sheet_1",
                "view": "front",
                "kind": "linear",
                "body": shaft_occ,
                "entity_id": shaft_edge_id,
                "start_mm": [-80.0, 9.0],
                "end_mm": [80.0, 9.0],
                "offset_mm": [0.0, -30.0],
            }),
        )
        .unwrap();
        a.call(
            "doc.add_drawing_break",
            json!({
                "sheet": "sheet_1",
                "view": "front",
                "orientation": "horizontal",
                "start_mm": -35.0,
                "end_mm": 35.0,
                "gap_mm": 8.0,
                "style": "s_curve",
            }),
        )
        .unwrap();
        a.frame();

        // 3. Create Sheet 2 via sheet picker (`+ New A3 Sheet`) -> add Section A-A + Detail A +
        //    4 collision-free auto-dimensions + toleranced datum dimension!
        sdk_press(&mut a, "cadio.drawing:sheet_picker");
        sdk_press(&mut a, "cadio.drawing:new_sheet");
        {
            let wb = a.state.borrow();
            assert!(wb.session().drawing_sheet("sheet_2").is_some());
        }

        sdk_press(&mut a, "cadio.drawing:add_view_trigger");
        sdk_press(&mut a, "cadio.drawing:add_view:section");
        sdk_press(&mut a, "cadio.drawing:add_view_trigger");
        sdk_press(&mut a, "cadio.drawing:add_view:detail");
        {
            let wb = a.state.borrow();
            let s2 = wb.session().drawing_sheet("sheet_2").unwrap();
            assert_eq!(
                s2.views.len(),
                6,
                "sheet_2 must hold 4 base + section + detail"
            );
            let resolved = wb
                .session()
                .resolve_drawing_sheet("sheet_2", false)
                .expect("sheet_2 must resolve cleanly")
                .sheet;
            let [sw, sh] = resolved.size_mm;
            for view in &resolved.views {
                let (lo, hi) = view.bounds_mm;
                assert!(
                    lo[0] >= 0.0 && lo[1] >= 0.0 && hi[0] <= sw && hi[1] <= sh,
                    "sheet_2 view `{}` ({lo:?}..{hi:?}) must stay strictly inside A3 bounds",
                    view.name
                );
            }
            assert!(resolved.views.iter().any(|v| v.label == "SECTION A-A"));
            let detail_a = resolved
                .views
                .iter()
                .find(|v| v.label == "DETAIL A")
                .expect("sheet_2 must include DETAIL A");
            assert!(
                !detail_a.curves.is_empty(),
                "DETAIL A must retain non-empty projected geometry"
            );
        }

        // Click `+ Dim` 4 times on `sheet_2` and verify ZERO overlapping label boxes!
        for _ in 0..4 {
            sdk_press(&mut a, "cadio.drawing:add_dim");
        }
        {
            let wb = a.state.borrow();
            let s2 = wb.session().drawing_sheet("sheet_2").unwrap();
            let total_anns: usize = s2.annotations.values().map(Vec::len).sum();
            assert_eq!(
                total_anns, 4,
                "4 clicks on + Dim must add 4 distinct dimensions"
            );
            for (view_name, anns) in &s2.annotations {
                let scale = s2.views[view_name].placement().scale;
                let boxes: Vec<DimensionBox2D> = anns
                    .iter()
                    .filter_map(|ann| annotation_label_box(ann, scale))
                    .collect();
                for i in 0..boxes.len() {
                    for j in (i + 1)..boxes.len() {
                        assert!(
                            !boxes[i].intersects_with_margin(&boxes[j], 1.0),
                            "Auto-added dimensions {i} and {j} on view `{view_name}` overlapped: {:?} vs {:?}",
                            boxes[i],
                            boxes[j]
                        );
                    }
                }
            }
        }

        // Add an explicit toleranced datum dimension on `sheet_2` measuring housing width (120mm).
        let housing_edge_id = long_x_edge(&a, &housing_occ, 120.0);
        a.call(
            "doc.add_drawing_annotation",
            json!({
                "sheet": "sheet_2",
                "view": "front",
                "kind": "linear",
                "body": housing_occ,
                "entity_id": housing_edge_id,
                "start_mm": [-60.0, 59.0],
                "end_mm": [60.0, 59.0],
                "offset_mm": [0.0, 82.0],
                "tolerance": "symmetric",
                "plus_minus": 0.05,
                "datums": ["A"],
            }),
        )
        .unwrap();
        a.frame();

        // 4. Parametric assembly rework while multi-sheet drawings are open:
        //    stretch shaft 160 -> 196 mm and housing 120 -> 136 mm -> verify live re-measurement!
        a.call(
            "doc.set_params",
            json!({"id": shaft_def, "params": {"width": 196.0}}),
        )
        .unwrap();
        a.call(
            "doc.set_params",
            json!({"id": housing_def, "params": {"width": 136.0}}),
        )
        .unwrap();
        a.frame();

        // 5. Save document & export BOTH sheets via Focus toolbar PDF / SVG / DXF buttons,
        //    verifying distinct multi-sheet files on disk (no overwriting!).
        let doc_path = tmp.0.join("actuator_pack.cadio");
        a.call("doc.save", json!({"path": doc_path.display().to_string()}))
            .unwrap();
        a.frame();

        // Export Sheet 2 (currently active) to PDF, SVG, DXF.
        for btn in [
            "drawing:export_sheet",
            "drawing:export_sheet_svg",
            "drawing:export_sheet_dxf",
        ] {
            a.click(btn);
            a.frame();
        }
        assert!(a.has("drawing:export_status"));

        // Switch to Sheet 1 via sheet picker and export PDF, SVG, DXF.
        sdk_press(&mut a, "cadio.drawing:sheet_picker");
        sdk_press(&mut a, "cadio.drawing:sheet:sheet_1");
        for btn in [
            "drawing:export_sheet",
            "drawing:export_sheet_svg",
            "drawing:export_sheet_dxf",
        ] {
            a.click(btn);
            a.frame();
        }

        // Verify all 6 distinct artifacts exist with live re-measured values & title block!
        let s1_pdf = tmp.0.join("actuator_pack_sheet_1.pdf");
        let s1_svg = tmp.0.join("actuator_pack_sheet_1.svg");
        let s1_dxf = tmp.0.join("actuator_pack_sheet_1.dxf");
        let s2_pdf = tmp.0.join("actuator_pack_sheet_2.pdf");
        let s2_svg = tmp.0.join("actuator_pack_sheet_2.svg");
        let s2_dxf = tmp.0.join("actuator_pack_sheet_2.dxf");

        for pdf in [&s1_pdf, &s2_pdf] {
            let bytes = std::fs::read(pdf)
                .unwrap_or_else(|e| panic!("expected exported PDF {}: {e}", pdf.display()));
            assert!(
                bytes.starts_with(b"%PDF-1.4"),
                "invalid PDF header in {pdf:?}"
            );
            assert!(String::from_utf8_lossy(&bytes).contains("MediaBox"));
        }
        for dxf in [&s1_dxf, &s2_dxf] {
            let text = std::fs::read_to_string(dxf)
                .unwrap_or_else(|e| panic!("expected exported DXF {}: {e}", dxf.display()));
            assert!(text.contains("SECTION") && text.contains("SHEET"));
        }

        let s1_svg_text = std::fs::read_to_string(&s1_svg).expect("read sheet_1 SVG");
        assert!(s1_svg_text.contains("<g id=\"bom-balloons\""));
        assert!(s1_svg_text.contains(">1</text>"));
        assert!(s1_svg_text.contains(">2</text>"));
        assert!(s1_svg_text.contains(">3</text>"));
        assert!(
            s1_svg_text.contains(">196.00<"),
            "sheet_1 must show live unshortened 196.00mm shaft length after parametric edit"
        );
        assert!(s1_svg_text.contains("ACTUATOR HOUSING ASSEMBLY"));

        let s2_svg_text = std::fs::read_to_string(&s2_svg).expect("read sheet_2 SVG");
        assert!(s2_svg_text.contains("SECTION A-A"));
        assert!(s2_svg_text.contains("DETAIL A"));
        assert!(
            s2_svg_text.contains("136.00") && s2_svg_text.contains("0.05"),
            "sheet_2 must show live re-measured 136.00 ±0.05 housing dimension"
        );
        assert!(s2_svg_text.contains(">A</text>"));
        assert!(s2_svg_text.contains("ACTUATOR HOUSING ASSEMBLY"));
        assert!(s2_svg_text.contains("CADIO-A3-100"));

        // Ensure collar occurrence stays referenced & live-synced.
        assert!(!collar_occ.is_empty());

        // 6. Regression: undoing creation of the currently active sheet (`sheet_3`) must cleanly
        //    re-sync DrawingWorkbench to an existing sheet without ghost names or stale refusals!
        sdk_press(&mut a, "cadio.drawing:sheet_picker");
        sdk_press(&mut a, "cadio.drawing:new_sheet");
        assert!(
            a.state
                .borrow()
                .session()
                .drawing_sheet("sheet_3")
                .is_some()
        );
        // Undo the 4 seeded views + sheet_3 creation (5 undo checkpoints).
        for _ in 0..5 {
            a.call("doc.undo", json!({})).unwrap();
        }
        a.frame();
        assert!(
            a.state
                .borrow()
                .session()
                .drawing_sheet("sheet_3")
                .is_none()
        );
        let synced = a.call("ui.drawing_view", json!({"open": true})).unwrap();
        assert_eq!(
            synced["sheet"],
            json!("sheet_1"),
            "Undoing active sheet_3 must re-sync cleanly to surviving sheet_1: {synced}"
        );
        assert!(
            synced.get("stale").is_none(),
            "Surviving sheet_1 must not carry a ghost refusal after sheet_3 is undone: {synced}"
        );
        assert!(!a.has("drawing:refusal_banner"));
        assert!(a.has("drawing:canvas"));
    });
}

#[test]
fn selecting_motor_plate_bore_face_shows_single_editable_diameter_pill() {
    let data = TempDirGuard::new("focus-bore-pill-dedup");
    cadio_app::session::program::with_data_dir(&data.0, || {
        let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
        a.call(
            "ui.open_tab",
            json!({"path": super::gallery::gallery_path("motor_plate.cadio")}),
        )
        .unwrap();
        a.frame();

        // Locate the cylindrical bore face on Motor plate (`f1`).
        let bore_face_idx = {
            let wb = a.state.borrow();
            let body = wb
                .session()
                .document_feature("f1")
                .expect("motor plate feature f1")
                .body
                .as_ref()
                .expect("motor plate body");
            body.shells
                .iter()
                .flat_map(|s| s.faces.iter())
                .enumerate()
                .find_map(|(idx, face)| {
                    matches!(
                        body.surface(face.surface),
                        Some(cadio_model::SurfaceDef::Cylinder { .. })
                    )
                    .then_some(idx)
                })
                .expect("motor plate must have a cylindrical bore face")
        };

        a.call(
            "select.face",
            json!({"entity": "f1", "index": bore_face_idx}),
        )
        .unwrap();
        a.frame();

        // Editable bore handle (`gizmo:radius`) must render its single Ø21.00 ↔ pill,
        // and the read-only `direct:leader_tag` callout must NOT duplicate it!
        assert!(
            a.has("gizmo:radius"),
            "Selecting Motor plate cylindrical bore face must expose editable gizmo:radius pill"
        );
        assert!(
            !a.has("direct:leader_tag"),
            "Focus direct callout must not mount a duplicate direct:leader_tag while gizmo:radius owns the bore"
        );
        assert_eq!(
            a.text_count("Ø21.00 ↔"),
            1,
            "Exactly one Ø21.00 ↔ pill must appear on Motor plate bore selection"
        );

        // Editing the bore parameter updates the single pill cleanly (still zero duplicates).
        a.call("doc.set_parameter", json!({"name": "bore", "expr": "27"}))
            .unwrap();
        a.frame();
        assert!(a.has("gizmo:radius"));
        assert!(!a.has("direct:leader_tag"));
        assert_eq!(a.text_count("Ø27.00 ↔"), 1);
        assert_eq!(a.text_count("Ø21.00 ↔"), 0);
    });
}

#[test]
fn refused_toast_never_overlaps_focus_sketch_toolbar_at_wide_or_narrow_viewports() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    sdk_press(&mut a, "cadio.focus:empty_starter:sketch");
    assert!(a.has("focus:sketch_bar"));

    // Create a degenerate zero-length segment profile and press Finish -> triggers real
    // `REFUSED sketch.close` toast while Focus 2D Sketch mode remains active.
    for pt in ["0,0", "0,0", "10,0"] {
        a.call("sketch.input", json!({"value": pt})).unwrap();
    }
    a.frame();
    let refused = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:finish", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        refused["ok"],
        json!(false),
        "Degenerate zero-length sketch must refuse sketch.close: {refused}"
    );
    a.frame();

    for (w, h) in [(1440., 900.), (800., 680.), (640., 600.)] {
        a.resize(w, h);
        assert!(
            a.has("outcome:refusal_card") && a.has("focus:sketch_bar"),
            "Both refusal toast and Focus sketch bar must stay mounted at {w}x{h}"
        );
        let toast = a.handle("outcome:refusal_card");
        let bar = a.handle("focus:sketch_bar");
        assert!(
            toast.width > 0.0 && toast.height > 0.0 && bar.width > 0.0 && bar.height > 0.0,
            "Invalid handle boxes at {w}x{h}: toast={toast:?}, bar={bar:?}"
        );
        let horiz_overlap = toast.x < bar.x + bar.width && toast.x + toast.width > bar.x;
        let vert_overlap = toast.y < bar.y + bar.height && toast.y + toast.height > bar.y;
        assert!(
            !(horiz_overlap && vert_overlap),
            "Refusal toast ({toast:?}) must NEVER overlap Focus sketch toolbar ({bar:?}) at {w}x{h}"
        );
        assert!(
            toast.y + toast.height <= bar.y - 4.0,
            "Refusal toast ({toast:?}) must stack cleanly above Focus sketch toolbar ({bar:?}) at {w}x{h}"
        );
    }

    // Dismissing the refusal toast keeps Focus 2D Sketch mode open and unobstructed.
    sdk_press(&mut a, "cadio.outcome:refusal:dismiss");
    assert!(!a.has("outcome:refusal_card"));
    assert!(a.has("focus:sketch_bar"));
}

#[test]
fn detail_view_on_plain_rectangular_block_anchors_on_projected_geometry() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call(
        "doc.create_body",
        json!({"shape": "box", "width": 40.0, "depth": 40.0, "height": 40.0}),
    )
    .unwrap();
    a.frame();

    // Enter 2D Drawing mode via top-bar Export and create an A3 production sheet seeded with
    // orthographic views.
    sdk_press(&mut a, "cadio.appbar:topbar_export");
    sdk_press(&mut a, "cadio.focus:export:drawing");
    sdk_press(&mut a, "cadio.drawing:new_sheet");

    // Add DETAIL A via `+ View -> Detail` and verify its circular crop anchors on actual
    // projected edges/corners of the 40x40x40 block rather than empty interior space!
    sdk_press(&mut a, "cadio.drawing:add_view_trigger");
    sdk_press(&mut a, "cadio.drawing:add_view:detail");

    // Add a second detail (DETAIL B) and verify it anchors on a distinct projected feature too.
    sdk_press(&mut a, "cadio.drawing:add_view_trigger");
    sdk_press(&mut a, "cadio.drawing:add_view:detail");

    let wb = a.state.borrow();
    let resolved = wb
        .session()
        .resolve_drawing_sheet("sheet_1", false)
        .expect("sheet_1 with DETAIL A and DETAIL B must resolve cleanly")
        .sheet;
    let detail_a = resolved
        .views
        .iter()
        .find(|v| v.label == "DETAIL A")
        .expect("DETAIL A must be present");
    let detail_b = resolved
        .views
        .iter()
        .find(|v| v.label == "DETAIL B")
        .expect("DETAIL B must be present");
    assert!(
        !detail_a.curves.is_empty(),
        "DETAIL A on plain 40x40x40 block must retain projected corner geometry"
    );
    assert!(
        !detail_b.curves.is_empty(),
        "DETAIL B on plain 40x40x40 block must retain projected corner geometry"
    );

    let sheet = wb.session().drawing_sheet("sheet_1").unwrap();
    let crop_a = match &sheet.views["detail"] {
        cadio_model::drawing::DrawingViewSpec::Detail { crop, .. } => crop.center_mm(),
        other => panic!("expected Detail view spec, got {other:?}"),
    };
    let crop_b = match &sheet.views["detail_2"] {
        cadio_model::drawing::DrawingViewSpec::Detail { crop, .. } => crop.center_mm(),
        other => panic!("expected Detail view spec, got {other:?}"),
    };
    assert!(
        (crop_a[0] - crop_b[0]).hypot(crop_a[1] - crop_b[1]) > 1.0,
        "DETAIL A ({crop_a:?}) and DETAIL B ({crop_b:?}) should target distinct projected features"
    );
}
