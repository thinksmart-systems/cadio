//! Pure-mouse Focus UI dogfooding regression suite covering three real mechanical workflows
//! end-to-end without any Rust DSL / code editing:
//!
//! 1. **Part + Sketch**: empty starter -> 2D Sketch -> snap/DOF telemetry -> live canvas dimension
//!    badge edit (`focus:sketch:dim_input` + `focus:sketch:dim_apply` + invalid input rejection) ->
//!    conflict detection & one-click removal (`sketch:relation:remove:*`) -> Extrude -> Box +
//!    Fillet + Cut Hole -> Focus `Parameters` editable selected-feature dimensions & persistent
//!    Transform disclosure (`focus:feat_param:*`) -> mouse Undo/Redo in Focus `History` card;
//! 2. **Assembly**: Shift+Click additive multi-body selection in Focus `Parts` -> `MultiBody`
//!    Adaptive Context Rail -> Mate Wizard step indicator, inline refusal, `Reset picks`, active
//!    `MateKind` selection -> post-mate auto-selection & live 3D Revolute joint gizmo -> smart
//!    `Parameters -> Mates` default tab + `3D handle` focus button -> `Parts -> BOM` & `Check`;
//! 3. **Drawing**: Focus 2D Drawing `+ Sheet` production sheet creation -> `+ View` (`Section A-A`)
//!    -> `+ Dim` associative bore diameter & linear edge dimensions -> sheet switcher (`Quick
//!    4-View` round-trip) -> unsaved `Save to export` -> saved PDF & SVG disk export +
//!    `drawing:export_status` confirmation pill.

use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use nsh_core::{EventKind, EventPayload, MouseEvent, PressEvent, keymap::Modifiers, prelude::*};
use serde_json::json;

fn shift_click(app: &mut Mounted, name: &str) {
    let h = app.handle(name);
    let node = app.node(name);
    let local = point(px(h.width * 0.5), px(h.height * 0.5));
    let page = point(px(h.x + h.width * 0.5), px(h.y + h.height * 0.5));
    let modifiers = Modifiers {
        shift: true,
        ..Default::default()
    };
    let press = PressEvent {
        position: local,
        page_position: page,
        modifiers,
        clicks: 1,
    };
    app.core_mut()
        .component_event(node, EventKind::PressDown, &EventPayload::Press(press));
    app.core_mut()
        .component_event(node, EventKind::PressUp, &EventPayload::Press(press));
    app.core_mut()
        .component_event(node, EventKind::Press, &EventPayload::Press(press));
    app.commit();
}

#[test]
fn workflow1_part_sketch_live_dim_edit_conflict_removal_and_focus_feature_params() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    assert!(a.has("focus:empty_starter"));

    // 1. Start a 2D sketch strictly from the Focus empty-canvas starter.
    let start_sketch = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:empty_starter:sketch", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        start_sketch["ok"],
        json!(true),
        "start_sketch: {start_sketch}"
    );
    a.frame();
    assert!(a.has("focus:sketch_bar"));
    assert!(!a.has("focus:adaptive_rail"));

    // Place first vertex and hover horizontally to verify live snap cue & DOF telemetry.
    a.call("sketch.input", json!({"value": "0,0"})).unwrap();
    let vp = a.handle("viewport");
    let local = point(px(vp.width * 0.5 + 80.0), px(vp.height * 0.5 + 2.0));
    let page = point(px(vp.x + local.x.0), px(vp.y + local.y.0));
    let vp_node = a.node("viewport");
    a.core_mut().component_event(
        vp_node,
        EventKind::MouseMove,
        &EventPayload::Mouse(MouseEvent::new(local, page, Default::default(), None)),
    );
    a.commit();
    assert!(
        a.has("sketch:snap_preview"),
        "Hovering horizontally must surface the snap preview telemetry badge"
    );

    // Draw a 4-point closed contour via sketch inputs (stays open for constraining).
    for pt in ["30,0", "30,20", "0,20"] {
        a.call("sketch.input", json!({"value": pt})).unwrap();
    }
    a.frame();
    assert!(a.has("sketch:constraint_status"));
    assert!(a.has("sketch:dof"));

    // 2. Select segment 0 -> mid-left rail opens with live Dimension editor + Distance constraint.
    a.call("sketch.select_segment", json!({"segment": 0}))
        .unwrap();
    a.frame();
    assert!(a.has("focus:adaptive_rail"));
    assert!(a.has("focus:sketch:dim_editor"));
    assert!(a.has("focus:sketch:dim_apply"));

    let add_dist = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:constrain:dist", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(add_dist["ok"], json!(true), "add_dist: {add_dist}");
    a.frame();
    assert!(
        a.has("focus:sketch:applied_constraints"),
        "Applied constraints list must mount inside the Focus Sketch rail"
    );
    assert!(a.has("sketch:relation:locate:0"));
    assert!(a.has("sketch:relation:remove:0"));
    assert!(a.has("sketch:constraint:0"));

    // Click canvas dimension badge `sketch:constraint:0` -> edits that exact dimension inline.
    a.press("sketch:constraint:0").unwrap();
    a.frame();
    assert!(
        a.has("focus:sketch:dim_cancel"),
        "Clicking a canvas dimension badge must enter live badge-edit mode in the rail"
    );

    // Invalid dimension value must be refused with inline error and leave geometry untouched.
    let bad_set = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:dim_input", "action": "setValue", "args": ["-5"]},
                    {"ref": "cadio.focus:sketch:dim_apply", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(
        bad_set["ok"],
        json!(false),
        "Negative sketch dimension must be rejected: {bad_set}"
    );
    a.frame();

    // Valid dimension edit (`64`) updates solved contour width immediately.
    let good_set = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:dim_input", "action": "setValue", "args": ["64"]},
                    {"ref": "cadio.focus:sketch:dim_apply", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(good_set["ok"], json!(true), "good_set: {good_set}");
    a.frame();
    let after_edit = a.call("observe.sketch", json!({})).unwrap();
    let verts = after_edit["vertices"].as_array().unwrap();
    let seg0_len = (verts[1][0].as_f64().unwrap() - verts[0][0].as_f64().unwrap())
        .hypot(verts[1][1].as_f64().unwrap() - verts[0][1].as_f64().unwrap());
    assert!(
        (seg0_len - 64.0).abs() < 0.05,
        "Live badge dimension edit must solve segment 0 to 64mm, got {seg0_len}"
    );

    // 3. Introduce an explicit conflict purely through the Adaptive Context Rail:
    //    constrain segment 0 Horizontal, segment 2 Horizontal + Distance, then make 0 ⟂ 2.
    //    Clearing selection must keep the rail open to surface Conflicts + one-click Remove (`×`).
    let add_h0 = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:constrain:h", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(add_h0["ok"], json!(true), "add_h0: {add_h0}");
    a.frame();
    a.call("sketch.select_segment", json!({"clear": true}))
        .unwrap();
    a.call("sketch.select_segment", json!({"segment": 2}))
        .unwrap();
    a.frame();
    let add_h2 = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:constrain:h", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(add_h2["ok"], json!(true), "add_h2: {add_h2}");
    a.frame();
    let add_d2 = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:constrain:dist", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(add_d2["ok"], json!(true), "add_d2: {add_d2}");
    a.frame();
    a.call("sketch.select_segment", json!({"segment": 0}))
        .unwrap();
    a.frame();
    let add_perp = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:constrain:perpendicular", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(add_perp["ok"], json!(true), "add_perp: {add_perp}");
    a.frame();
    a.call("sketch.select_segment", json!({"clear": true}))
        .unwrap();
    a.frame();
    assert!(
        a.has("focus:adaptive_rail") && a.has("focus:sketch:applied_constraints"),
        "Conflicting sketch constraints must keep the rail open even with 0 segments selected"
    );
    assert!(a.text_count("Conflicts") > 0);
    let constraints_before_remove = a.call("observe.sketch", json!({})).unwrap()["constraints"]
        .as_array()
        .unwrap()
        .len();
    assert!(constraints_before_remove >= 3);
    let last_idx = constraints_before_remove - 1;
    let rm = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": format!("cadio.sketch:relation:remove:{last_idx}"), "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(rm["ok"], json!(true), "remove conflict: {rm}");
    a.frame();
    let constraints_after_remove = a.call("observe.sketch", json!({})).unwrap()["constraints"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(constraints_after_remove, constraints_before_remove - 1);
    assert_eq!(
        a.text_count("Conflicts"),
        0,
        "Removing the conflicting Vertical constraint must clear the conflict state"
    );

    // Finish sketch -> extruded solid feature created.
    let finish = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:finish", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(finish["ok"], json!(true), "sketch finish: {finish}");
    a.frame();
    assert!(!a.has("focus:sketch_bar"));

    // 4. Create a parametric Box via Focus `+` Create -> Fillet edge -> Cut Hole on top face ->
    //    edit Box dimensions & Transform inside Focus `Parameters` card (ZERO Rust DSL!).
    let open_create = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create_trigger", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_create["ok"], json!(true), "open_create: {open_create}");
    a.frame();
    let create_box = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:box", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(create_box["ok"], json!(true), "create_box: {create_box}");
    a.frame();
    a.call("ui.task_commit", json!({})).unwrap();
    let box_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .expect("committed box feature must exist")
        .id
        .clone();
    a.frame();

    // Select a vertical edge on the box and apply Fillet through the Adaptive Context Rail.
    let vertical_edge_idx = {
        let wb = a.state.borrow();
        let body = wb
            .session()
            .document_feature(&box_id)
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        body.edges
            .iter()
            .position(|e| {
                matches!(
                    body.curve(e.curve),
                    Some(cadio_model::CurveDef::Line { direction, .. }) if direction.z.abs() > 0.9
                )
            })
            .expect("box must have a vertical edge")
    };
    {
        let mut wb = a.state.borrow_mut();
        let sel = wb.session_mut().view_mut().selection_mut();
        sel.hover(Some(cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&box_id),
            kind: cadio_viewer::PickKind::Edge,
            index: vertical_edge_idx,
            depth: 0.0,
        }));
        sel.click(false);
    }
    a.frame();
    let open_fillet = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:fillet", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_fillet["ok"], json!(true), "open_fillet: {open_fillet}");
    a.frame();
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();

    // Select top face of box and cut a hole through the Adaptive Context Rail.
    a.call("select.face", json!({"entity": box_id, "index": 0}))
        .unwrap();
    a.frame();
    let open_hole = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:cut_hole", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_hole["ok"], json!(true), "open_hole: {open_hole}");
    a.frame();
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();

    // Select the box and open Focus `Parameters` (`workspace:parameters`):
    // with ZERO `#[param]` declared, editable feature dimensions (`radius`, `fillet_radius`,
    // `hole_x`, `hole_y`, + `Transform`) must render directly for the holed+filleted box.
    a.call("select.entity", json!({"entity": box_id})).unwrap();
    a.press("workspace:parameters").unwrap();
    a.frame();
    assert!(a.has("focus:parameters_drawer"));
    assert!(
        a.has("focus:feature_params"),
        "Focus Parameters must render selected feature dimensions for pure-mouse parts"
    );
    assert!(a.has("focus:feat_param:radius"));
    assert!(a.has("focus:feat_param:radius:dec"));
    assert!(a.has("focus:feat_param:radius:inc"));

    let vol_before = a
        .state
        .borrow()
        .session()
        .document_feature(&box_id)
        .unwrap()
        .volume()
        .unwrap();

    // Increment hole radius via `+` stepper button -> larger bore removes more material.
    let inc = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:feat_param:radius:inc", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(inc["ok"], json!(true), "radius inc: {inc}");
    a.frame();
    let vol_after_inc = a
        .state
        .borrow()
        .session()
        .document_feature(&box_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        vol_after_inc < vol_before,
        "Hole radius increment must reduce solid volume: {vol_before} -> {vol_after_inc}"
    );

    // Out-of-range invalid edit must be rejected cleanly with zero geometry mutation.
    let bad_radius = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:feat_param:radius:input", "action": "setValue", "args": ["-25"]}]}),
        )
        .unwrap();
    assert_eq!(
        bad_radius["ok"],
        json!(false),
        "Negative radius must be rejected: {bad_radius}"
    );
    a.frame();
    let vol_after_bad = a
        .state
        .borrow()
        .session()
        .document_feature(&box_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!((vol_after_bad - vol_after_inc).abs() < 1e-3);

    // Exact numeric edit (`5`) via Focus feature input updates hole radius immediately.
    let set_5 = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:feat_param:radius:input", "action": "setValue", "args": ["5"]}]}),
        )
        .unwrap();
    assert_eq!(set_5["ok"], json!(true), "set radius=5: {set_5}");
    a.frame();
    let vol_after_5 = a
        .state
        .borrow()
        .session()
        .document_feature(&box_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        (vol_after_5 - vol_after_inc).abs() > 1.0,
        "Setting radius=5 must update solid volume: {vol_after_inc} -> {vol_after_5}"
    );

    // Expand `Transform`, step X once, and confirm Transform stays expanded (does not collapse).
    let open_xf = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:feat_param:transform_toggle", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_xf["ok"], json!(true), "open_xf: {open_xf}");
    a.frame();
    assert!(a.has("focus:feat_param:x:inc"));
    let step_x = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:feat_param:x:inc", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(step_x["ok"], json!(true), "step_x: {step_x}");
    a.frame();
    assert!(
        a.has("focus:feat_param:x:inc"),
        "Transform disclosure must remain expanded after stepping a transform coordinate"
    );

    // 5. Open Focus History card and exercise mouse-clickable Undo & Redo buttons.
    a.press("workspace:history_panel").unwrap();
    a.frame();
    assert!(a.has("focus:history_card"));
    assert!(a.handle("focus:history:undo").width > 0.0);
    assert!(a.handle("focus:history:redo").width > 0.0);

    let rev_before_undo = a.state.borrow().session().revision();
    let undo_click = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:history:undo", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(undo_click["ok"], json!(true), "history undo: {undo_click}");
    a.frame();
    assert_ne!(a.state.borrow().session().revision(), rev_before_undo);

    let redo_click = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:history:redo", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(redo_click["ok"], json!(true), "history redo: {redo_click}");
    a.frame();
}

#[test]
fn workflow2_assembly_shift_multiselect_mate_wizard_joint_gizmo_bom_and_interference() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let base = a
        .call(
            "doc.create_body",
            json!({"name": "base", "width": 40.0, "height": 40.0, "above": 10.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let arm = a
        .call(
            "doc.create_body",
            json!({"name": "arm", "width": 24.0, "height": 12.0, "above": 8.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.call("doc.place", json!({"id": arm, "x": 30.0})).unwrap();
    a.frame();

    // 1. Pure-mouse multi-body selection via Shift+Click inside Focus `Parts` card.
    a.press("workspace:parts").unwrap();
    a.frame();
    assert!(a.has("focus:parts_card"));
    a.click(&format!("focus:parts:row:{base}"));
    a.frame();
    assert_eq!(
        a.state.borrow().session().selected_feature_ids(),
        vec![base.clone()]
    );

    shift_click(&mut a, &format!("focus:parts:row:{arm}"));
    a.frame();
    let selected = a.state.borrow().session().selected_feature_ids();
    assert_eq!(
        selected.len(),
        2,
        "Shift+Click on a second Parts row must select both bodies: {selected:?}"
    );
    assert!(selected.contains(&base) && selected.contains(&arm));
    assert!(
        a.has("focus:adaptive_rail")
            && a.has("focus:rail:union")
            && a.has("focus:rail:subtract")
            && a.has("focus:rail:intersect")
            && a.has("focus:rail:mate"),
        "Multi-body Shift+Click selection must unlock Booleans + Mate in Adaptive Context Rail"
    );

    // 2. Launch Mate Wizard from the rail -> verify step status, inline refusal, and Reset picks.
    let open_mate = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:mate", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_mate["ok"], json!(true), "open_mate: {open_mate}");
    a.frame();
    assert!(a.has("focus:task_card"));
    assert!(a.text_count("Step 1/2") > 0);
    assert!(
        !a.has("task:ui.mate_wizard:reset"),
        "Reset picks stays cleanly hidden before any pick is made"
    );

    // Clicking Apply before picking two faces shows inline refusal without dismissing the wizard.
    let bad_apply = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.task:ui.mate_wizard:confirm", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        bad_apply["ok"],
        json!(false),
        "Applying Mate with missing picks must be refused: {bad_apply}"
    );
    assert_ne!(
        bad_apply["results"][0]["error"],
        json!("not-found"),
        "Confirm button must exist and return a real Mate refusal: {bad_apply}"
    );
    a.frame();
    assert!(
        a.has("focus:task_card") && a.has("task:ui.mate_wizard:refusal"),
        "Mate Wizard must stay open and show inline refusal feedback"
    );

    // Pick parent & child faces -> reaches Ready -> Reset picks returns to Step 1/2.
    a.call("select.face", json!({"entity": base, "index": 0}))
        .unwrap();
    a.call("select.face", json!({"entity": arm, "index": 0}))
        .unwrap();
    a.frame();
    assert!(
        a.text_count("Ready") > 0,
        "Picking two distinct body faces must advance Mate Wizard to Ready"
    );
    assert!(
        a.has("task:ui.mate_wizard:reset"),
        "Reset picks must appear once parent/child faces are picked"
    );
    let reset = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.task:ui.mate_wizard:reset", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(reset["ok"], json!(true), "reset picks: {reset}");
    a.frame();
    assert!(
        a.text_count("Step 1/2") > 0,
        "Reset picks must clear parent/child selections back to Step 1/2"
    );

    // 3. Re-pick parent & child faces, choose Revolute, and Apply ->
    //    child body must auto-select so the 3D Revolute joint gizmo appears immediately!
    a.call("select.face", json!({"entity": base, "index": 0}))
        .unwrap();
    a.call("select.face", json!({"entity": arm, "index": 0}))
        .unwrap();
    a.frame();
    let pick_rev = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.task:ui.mate_wizard:kind:revolute", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(pick_rev["ok"], json!(true), "pick_rev: {pick_rev}");
    a.frame();
    let commit_rev = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.task:ui.mate_wizard:confirm", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        commit_rev["ok"],
        json!(true),
        "commit revolute: {commit_rev}"
    );
    a.frame();

    let mates = a.state.borrow().session().mates().to_vec();
    assert_eq!(mates.len(), 1, "Revolute mate must be created");
    let mate_id = mates[0].id.clone();
    assert_eq!(
        a.state.borrow().session().selected_feature_id(),
        Some(arm.as_str()),
        "Committing a driven Revolute mate must auto-select the child body for 3D joint dragging"
    );
    assert!(
        a.has("joint:leader_tag"),
        "3D Revolute joint gizmo & leader tag must be immediately active after Mate Wizard Apply"
    );

    // 4. Clear selection and open Focus `Parameters`:
    //    with 0 doc params, 0 selected feature, and >= 1 mate, it smart-defaults to `Mates` tab
    //    and offers the `3D handle` button to re-arm the 3D joint gizmo in one click.
    a.call("select.clear", json!({})).unwrap();
    a.frame();
    assert!(
        !a.has("joint:leader_tag"),
        "Clearing selection must hide the 3D Revolute joint gizmo"
    );
    a.press("workspace:parameters").unwrap();
    a.frame();
    let select_handle = format!("focus:mate:select:{mate_id}");
    assert!(
        a.handle(&select_handle).width > 0.0,
        "Opening Parameters with mates and no declared params must default to the Mates tab and expose `3D handle`"
    );
    let arm_gizmo = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": format!("cadio.{select_handle}"), "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(arm_gizmo["ok"], json!(true), "arm_gizmo: {arm_gizmo}");
    a.frame();
    assert_eq!(
        a.state.borrow().session().selected_feature_id(),
        Some(arm.as_str())
    );
    assert!(
        a.has("joint:leader_tag"),
        "Clicking `3D handle` must re-activate the 3D Revolute joint gizmo"
    );

    // 5. Place a linked occurrence and inspect BOM & Interference inside Focus `Parts` tabs.
    a.call("doc.occurrence", json!({"definition": arm, "x": 60.0}))
        .unwrap();
    a.press("workspace:parts").unwrap();
    a.frame();
    let bom_tab = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:tab:bom", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(bom_tab["ok"], json!(true), "bom_tab: {bom_tab}");
    a.frame();
    assert!(
        a.text_count("Qty · Volume") > 0 && a.text_count("×1") > 0,
        "BOM tab must list placed assembly occurrences with quantity and volume"
    );

    let check_tab = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:tab:check", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(check_tab["ok"], json!(true), "check_tab: {check_tab}");
    a.frame();
    assert!(
        a.text_count("Interference") > 0
            || a.text_count("Clearance") > 0
            || a.text_count("No interference") > 0,
        "Check tab must display interference inspection UI"
    );
}

#[test]
fn workflow3_drawing_production_sheet_views_auto_dim_switcher_and_export() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    // Build a flanged part with a circular bore so `+ Dim` exercises both diameter & linear dims.
    let plate = a
        .call(
            "doc.create_body",
            json!({"name": "flange", "width": 60.0, "height": 40.0, "above": 10.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.call(
        "doc.cut_hole",
        json!({"id": plate, "diameter": 12.0, "depth": 10.0}),
    )
    .unwrap();
    a.frame();

    // 1. Open Focus 2D Drawing via Export menu (`ribbon:export:drawing` / `ui.drawing_view`).
    a.call("ui.drawing_view", json!({"open": true})).unwrap();
    a.frame();
    assert!(a.has("drawing:toolbar"));
    assert!(
        a.handle("drawing:new_sheet").width > 0.0,
        "Quick 4-View toolbar must offer `+ Sheet` to create a production drawing sheet"
    );

    // 2. Click `+ Sheet` -> creates production sheet `sheet_1` with 4 views + live SVG + clickable
    //    `Save to export` on unsaved documents.
    let new_sheet = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:new_sheet", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(new_sheet["ok"], json!(true), "new_sheet: {new_sheet}");
    a.frame();
    {
        let wb = a.state.borrow();
        let sheet = wb
            .session()
            .drawing_sheet("sheet_1")
            .expect("sheet_1 must be created");
        assert_eq!(
            sheet.views.len(),
            4,
            "sheet_1 must initialize 4 standard views"
        );
    }
    assert!(a.has("drawing:sheet_picker"));
    assert!(a.has("drawing:add_view_trigger"));
    assert!(a.has("drawing:add_dim"));
    assert!(a.text_count("Save to export") > 0);
    assert!(a.has("drawing:canvas"));
    assert!(!a.has("drawing:refusal_banner"));

    // 3. Open `+ View` popover and add a Section A-A view.
    let open_view_menu = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:add_view_trigger", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        open_view_menu["ok"],
        json!(true),
        "open_view_menu: {open_view_menu}"
    );
    a.frame();
    let add_sec = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:add_view:section", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(add_sec["ok"], json!(true), "add_section: {add_sec}");
    a.frame();
    {
        let wb = a.state.borrow();
        let sheet = wb.session().drawing_sheet("sheet_1").unwrap();
        assert_eq!(
            sheet.views.len(),
            5,
            "Section A-A view must be added to sheet_1"
        );
    }

    // 4. Click `+ Dim` twice -> adds associative bore diameter and linear edge dimensions.
    for step in 1..=2 {
        let dim = a
            .sdk_call(
                "ui.sdk_act",
                json!({"steps": [{"ref": "cadio.drawing:add_dim", "action": "press"}]}),
            )
            .unwrap();
        assert_eq!(dim["ok"], json!(true), "add_dim #{step}: {dim}");
        a.frame();
    }
    {
        let wb = a.state.borrow();
        let sheet = wb.session().drawing_sheet("sheet_1").unwrap();
        let total_anns: usize = sheet.annotations.values().map(Vec::len).sum();
        assert_eq!(
            total_anns, 2,
            "Two clicks on `+ Dim` must add 2 associative dimensions"
        );
    }

    // 5. Switch between `sheet_1` and `Quick 4-View` via `drawing:sheet_picker`.
    let open_sheets = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:sheet_picker", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_sheets["ok"], json!(true), "open_sheets: {open_sheets}");
    a.frame();
    let to_quick = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:sheet:quick", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(to_quick["ok"], json!(true), "to_quick: {to_quick}");
    a.frame();
    assert!(
        a.has("drawing:toggle_section"),
        "Switching to Quick 4-View must restore Quick Section toggle"
    );
    // Zoom, Fit, and Section updates while in Quick 4-View must preserve Quick mode and never
    // silently re-select `sheet_1` or surface a production-sheet refusal banner.
    let quick_zoom = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:zoom_in", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(quick_zoom["ok"], json!(true), "quick_zoom: {quick_zoom}");
    a.frame();
    let quick_sec = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:toggle_section", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(quick_sec["ok"], json!(true), "quick_sec: {quick_sec}");
    a.frame();
    let quick_fit = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:zoom_fit", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(quick_fit["ok"], json!(true), "quick_fit: {quick_fit}");
    a.frame();
    assert!(
        a.has("drawing:toggle_section") && !a.has("drawing:refusal_banner"),
        "Zoom/Section/Fit in Quick 4-View must keep Quick mode active without stale sheet refusal"
    );

    let open_sheets_2 = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:sheet_picker", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        open_sheets_2["ok"],
        json!(true),
        "open_sheets_2: {open_sheets_2}"
    );
    a.frame();
    let back_to_sheet = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:sheet:sheet_1", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        back_to_sheet["ok"],
        json!(true),
        "back_to_sheet: {back_to_sheet}"
    );
    a.frame();
    assert!(a.has("drawing:add_dim"));

    // 6. Save document to a temp file and export real PDF + SVG via Focus toolbar buttons,
    //    verifying files on disk and the `drawing:export_status` confirmation pill.
    let dir = std::env::temp_dir().join(format!(
        "cadio-focus-dogfood-drawing-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let doc_path = dir.join("flange.cadio");
    a.call("doc.save", json!({"path": doc_path})).unwrap();
    a.frame();
    assert!(a.has("drawing:export_sheet"));
    assert!(a.has("drawing:export_sheet_svg"));

    a.click("drawing:export_sheet");
    a.frame();
    assert!(
        a.has("drawing:export_status") && a.text_count("Exported") > 0,
        "PDF export must surface an `Exported ...` confirmation pill"
    );
    let pdf_path = dir.join("flange_sheet.pdf");
    let pdf_bytes = std::fs::read(&pdf_path).expect("exported PDF must exist on disk");
    assert!(
        pdf_bytes.starts_with(b"%PDF-"),
        "exported PDF must start with %PDF- header"
    );

    a.click("drawing:export_sheet_svg");
    a.frame();
    let svg_path = dir.join("flange_sheet.svg");
    let svg_text = std::fs::read_to_string(&svg_path).expect("exported SVG must exist on disk");
    assert!(svg_text.contains("<svg") && svg_text.contains("FRONT"));

    let _ = std::fs::remove_dir_all(&dir);

    // 7. Regression check for large parts (100×100×100 mm cube): clicking `+ Sheet` and `+ View`
    //    must compute a fitting scale and lower-left origins so every resolved view stays strictly
    //    inside the A3 (420×297 mm) sheet bounds with `laid_out = false` (default export path).
    let mut big = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    big.call(
        "doc.create_body",
        json!({"name": "cube100", "width": 100.0, "height": 100.0, "above": 99.0, "below": 1.0}),
    )
    .unwrap();
    big.call("ui.drawing_view", json!({"open": true})).unwrap();
    big.frame();
    let seed_big = big
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:new_sheet", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(seed_big["ok"], json!(true), "seed_big: {seed_big}");
    big.frame();
    let open_vm = big
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:add_view_trigger", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_vm["ok"], json!(true));
    big.frame();
    let add_sec_big = big
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.drawing:add_view:section", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(add_sec_big["ok"], json!(true), "add_sec_big: {add_sec_big}");
    big.frame();
    {
        let wb = big.state.borrow();
        let resolved = wb
            .session()
            .resolve_drawing_sheet("sheet_1", false)
            .expect("100mm cube production sheet must resolve cleanly")
            .sheet;
        let [sw, sh] = resolved.size_mm;
        assert_eq!(resolved.views.len(), 5);
        for view in &resolved.views {
            let (lo, hi) = view.bounds_mm;
            assert!(
                lo[0] >= 0.0 && lo[1] >= 0.0 && hi[0] <= sw && hi[1] <= sh,
                "view `{}` bounds ({lo:?}..{hi:?}) must stay strictly inside A3 sheet ({sw}×{sh} mm)",
                view.name
            );
        }
    }
}
