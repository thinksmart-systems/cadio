//! Behavior-driven UI tests for Focus Mode P1 Core Modeling Loops:
//! 1. Multi-Selection Adaptive Context Rail (`SelectionKind::MultiBody` booleans + mate + `U`/`X`
//!    shortcuts, and `SelectionKind::MultiPick` across multiple bodies);
//! 2. Progressive Full-Feature Focus Sketch Toolbar (`Arc` + `More ▾` upward-anchored popover with
//!    tools/modifiers, plane switcher, extrude depth input, explicit constraints, Escape/outside-click
//!    dismissal, and full `ui.sdk_act` operability);
//! 3. Full Feature Management inside Focus `Parts` Card (`•••` row action popover with `Edit Sketch`,
//!    `Zoom to Fit`, `Suppress`/`Unsuppress` + suppressed indicator, and `Delete`).

use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn focus_multibody_and_multipick_adaptive_rail_booleans_mate_and_shortcuts() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let box_a = a
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 30.0, "above": 9.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let box_b = a
        .call(
            "doc.create_body",
            json!({"width": 20.0, "height": 20.0, "above": 9.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.call("doc.place", json!({"id": box_b, "x": 10.0}))
        .unwrap();
    let vol_a = a
        .state
        .borrow()
        .session()
        .document_feature(&box_a)
        .unwrap()
        .volume()
        .unwrap();

    // 1. Selecting 2 bodies shows `SelectionKind::MultiBody` ("Bodies") rail with Boolean ops,
    //    Mate, Measure, and Agent (and hides single-body Shell/Extrude).
    a.call("select.entity", json!({"entity": box_a, "additive": false}))
        .unwrap();
    a.call("select.entity", json!({"entity": box_b, "additive": true}))
        .unwrap();
    a.frame();

    assert!(a.has("focus:adaptive_rail"));
    assert!(a.text_count("Bodies") > 0);
    for handle in [
        "focus:rail:union",
        "focus:rail:subtract",
        "focus:rail:intersect",
        "focus:rail:mate",
        "focus:rail:measure",
        "focus:rail:ask_agent",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "MultiBody rail must expose `{handle}`"
        );
    }
    assert!(!a.has("focus:rail:shell"));
    assert!(!a.has("focus:rail:extrude"));
    assert!(a.has("focus:measurement_strip"));
    assert!(a.text_count("2 bodies") > 0);
    assert!(a.text_count("mm³") > 0);
    assert_eq!(a.text_count("Select 1 or 2 faces or edges"), 0);

    // 2. Pressing `U` opens Union task prefilled with `a = box_a`, `b = box_b`, commits cleanly.
    assert!(a.keyboard_chord("u"));
    a.frame();
    assert!(a.has("focus:task_card"));
    let union_out = a.call("ui.task_commit", json!({})).unwrap();
    let union_id = union_out["id"].as_str().unwrap().to_owned();
    let union_vol = a
        .state
        .borrow()
        .session()
        .document_feature(&union_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        union_vol > vol_a,
        "Union volume ({union_vol}) must exceed box_a volume ({vol_a})"
    );

    // Undo and verify `X` shortcut executes Subtract (`difference`) preserving pick order.
    a.call("edit.undo", json!({})).unwrap();
    a.call("select.entity", json!({"entity": box_a, "additive": false}))
        .unwrap();
    a.call("select.entity", json!({"entity": box_b, "additive": true}))
        .unwrap();
    a.frame();
    assert!(a.keyboard_chord("x"));
    a.frame();
    assert!(a.has("focus:task_card"));
    let sub_out = a.call("ui.task_commit", json!({})).unwrap();
    let sub_id = sub_out["id"].as_str().unwrap().to_owned();
    let sub_vol = a
        .state
        .borrow()
        .session()
        .document_feature(&sub_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        sub_vol < vol_a,
        "Subtract volume ({sub_vol}) must be strictly smaller than box_a volume ({vol_a})"
    );

    // Undo and verify clicking `Intersect` via SDK executes intersection cleanly.
    a.call("edit.undo", json!({})).unwrap();
    a.call("select.entity", json!({"entity": box_a, "additive": false}))
        .unwrap();
    a.call("select.entity", json!({"entity": box_b, "additive": true}))
        .unwrap();
    a.frame();
    let inter_press = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:intersect", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(inter_press["ok"], json!(true), "inter_press: {inter_press}");
    a.frame();
    assert!(a.has("focus:task_card"));
    let inter_out = a.call("ui.task_commit", json!({})).unwrap();
    let inter_id = inter_out["id"].as_str().unwrap().to_owned();
    let inter_vol = a
        .state
        .borrow()
        .session()
        .document_feature(&inter_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        inter_vol > 0.0 && inter_vol < vol_a,
        "Intersect volume ({inter_vol}) must be positive and smaller than box_a ({vol_a})"
    );

    // 3. Undo and select 2 faces across distinct bodies -> `SelectionKind::MultiPick` rail with
    //    Mate prefilled, Measure, Agent (and no Booleans).
    a.call("edit.undo", json!({})).unwrap();
    a.call(
        "select.face",
        json!({"entity": box_a, "index": 0, "additive": false}),
    )
    .unwrap();
    a.call(
        "select.face",
        json!({"entity": box_b, "index": 0, "additive": true}),
    )
    .unwrap();
    a.frame();

    assert!(a.has("focus:adaptive_rail"));
    assert!(a.text_count("Selection") > 0);
    assert!(a.handle("focus:rail:mate").width > 0.0);
    assert!(a.handle("focus:rail:measure").width > 0.0);
    assert!(a.handle("focus:rail:ask_agent").width > 0.0);
    assert!(!a.has("focus:rail:union"));
    assert!(!a.has("focus:rail:extrude"));

    let mate_press = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:mate", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(mate_press["ok"], json!(true), "mate_press: {mate_press}");
    a.frame();
    assert!(
        a.has("focus:task_card"),
        "Mate on MultiPick rail must open the Mate Wizard in Focus Task Card"
    );
    assert!(
        a.text_count("Mate") > 0,
        "Mate Wizard Focus Task Card must title itself `Mate`, not generic `Tool`"
    );
    assert!(
        a.has("task:ui.mate_wizard:kind:coincident"),
        "Mate Wizard controls must be visible in Focus Task Card"
    );
    a.call("ui.escape", json!({})).unwrap();
    a.frame();

    // 4. Selecting 2 edges across distinct bodies also shows `SelectionKind::MultiPick`.
    {
        let mut wb = a.state.borrow_mut();
        let sel = wb.session_mut().view_mut().selection_mut();
        sel.hover(Some(cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&box_a),
            kind: cadio_viewer::PickKind::Edge,
            index: 0,
            depth: 0.0,
        }));
        sel.click(false);
        sel.hover(Some(cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&box_b),
            kind: cadio_viewer::PickKind::Edge,
            index: 0,
            depth: 0.0,
        }));
        sel.click(true);
    }
    a.frame();
    assert!(a.has("focus:adaptive_rail"));
    assert!(a.has("focus:rail:mate"));
    assert!(a.has("focus:rail:measure"));
    assert!(a.has("focus:rail:ask_agent"));
    assert!(!a.has("focus:rail:fillet"));
}

#[test]
fn focus_sketch_progressive_toolbar_arc_more_popover_and_sdk_act() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    // Create a reference body first so we can verify `Project Picked` enables when geometry is picked.
    let ref_body = a
        .call(
            "doc.create_body",
            json!({"width": 20.0, "height": 20.0, "above": 5.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.call("select.entity", json!({"entity": ref_body}))
        .unwrap();

    // Enter unhosted sketch in Focus mode.
    a.call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    a.frame();

    // Compact resting bar exposes all 8 core controls including Arc and More ▾; popover closed.
    for handle in [
        "focus:sketch_bar",
        "focus:sketch:rect",
        "focus:sketch:circle",
        "focus:sketch:line",
        "focus:sketch:arc",
        "focus:sketch:constraint",
        "focus:sketch:more",
        "focus:sketch:finish",
        "focus:sketch:cancel",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "compact Focus Sketch toolbar must expose `{handle}`"
        );
    }
    assert!(!a.has("focus:sketch:more_popover"));
    let bar_before = a.handle("focus:sketch_bar");

    // Clicking Arc via SDK arms arc tool.
    let arc_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:arc", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(arc_out["ok"], json!(true), "arc_out: {arc_out}");

    // Open `More ▾` popover via `ui.sdk_act` (`cadio.focus:sketch:more`).
    let open_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:more", "action": "open"}]}),
        )
        .unwrap();
    assert_eq!(open_out["ok"], json!(true), "open_out: {open_out}");
    a.frame();

    assert!(a.has("focus:sketch:more_popover"));
    let pop = a.handle("focus:sketch:more_popover");
    let bar_after = a.handle("focus:sketch_bar");
    assert!(
        (bar_after.y - bar_before.y).abs() <= 1.0,
        "opening More popover must not shift sketch bar vertically: before={bar_before:?}, after={bar_after:?}"
    );
    assert!(
        pop.y + pop.height <= bar_after.y + 1.0,
        "More popover must anchor cleanly upward above sketch bar: pop={pop:?}, bar={bar_after:?}"
    );
    let xy_btn = a.handle("focus:sketch:plane:xy");
    assert!(
        xy_btn.width >= 30.0,
        "Plane XY chip must have full fixed width without flex-basis collapse: {xy_btn:?}"
    );

    // Modifiers: Construction, Snap, Plane switcher (XY -> XZ -> XY), Depth input (`sketch.set_depth`),
    // and Project Picked all work via `ui.sdk_act`.
    let mods_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:plane:xz", "action": "press"},
                    {"ref": "cadio.focus:sketch:depth", "action": "setValue", "args": ["24"]},
                    {"ref": "cadio.focus:sketch:snap", "action": "press"},
                    {"ref": "cadio.focus:sketch:construction", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(mods_out["ok"], json!(true), "mods_out: {mods_out}");
    a.frame();
    let obs = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(obs["plane"], "xz");

    // Toggle construction back off, switch plane back to XY, and test Project Picked.
    let reset_and_project = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:construction", "action": "press"},
                    {"ref": "cadio.focus:sketch:plane:xy", "action": "press"},
                    {"ref": "cadio.focus:sketch:project_picked", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(
        reset_and_project["ok"],
        json!(true),
        "reset_and_project: {reset_and_project}"
    );
    a.frame();
    let after_proj = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(after_proj["plane"], "xy");
    assert!(
        after_proj["projected"].as_u64().unwrap_or(0) > 0,
        "Project Picked must project picked entity edges: {after_proj}"
    );

    // Escape closes ONLY the More popover while leaving Sketch open.
    assert!(a.keyboard_chord("escape"));
    a.frame();
    assert!(!a.has("focus:sketch:more_popover"));
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_string());

    // Re-open via pointer click on `More ▾`, then outside-click backdrop dismisses popover.
    a.click("focus:sketch:more");
    assert!(a.has("focus:sketch:more_popover"));
    a.click("focus:sketch:more_backdrop");
    assert!(!a.has("focus:sketch:more_popover"));
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_string());

    // Draw a closed 4-point contour via numeric input so Offset, Undo Point, and Constraints enable.
    a.call("sketch.tool", json!({"tool": "line"})).unwrap();
    for pt in ["0,0", "20,0", "20,12", "0,12"] {
        a.call("sketch.input", json!({"value": pt})).unwrap();
    }
    a.frame();

    // Open More popover and verify Undo Point & Offset work via SDK.
    a.sdk_call(
        "ui.sdk_act",
        json!({"steps": [{"ref": "cadio.focus:sketch:more", "action": "open"}]}),
    )
    .unwrap();
    a.frame();
    let offset_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:offset", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(offset_out["ok"], json!(true), "offset_out: {offset_out}");
    let undo_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:undo_point", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(undo_out["ok"], json!(true), "undo_out: {undo_out}");
    a.frame();

    // Select 1 straight segment: Horizontal & Distance enable while Parallel stays disabled.
    a.call("sketch.select_segment", json!({"segment": 0}))
        .unwrap();
    a.frame();
    let clear_btn = a.handle("focus:sketch:clear_selection");
    assert!(
        clear_btn.width >= 44.0,
        "Constraints Clear button must have full fixed width without clipping: {clear_btn:?}"
    );
    let disabled_parallel = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:constrain:parallel", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        disabled_parallel["ok"],
        json!(false),
        "Parallel must stay disabled with only 1 segment selected"
    );
    let horiz_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:constrain:h", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(horiz_out["ok"], json!(true), "horiz_out: {horiz_out}");
    a.frame();
    let constraints_after_h = a.call("observe.sketch", json!({})).unwrap()["constraints"]
        .as_array()
        .unwrap()
        .len();
    assert!(
        constraints_after_h >= 1,
        "pressing Horizontal must add a sketch constraint"
    );

    // Select a second straight segment (0 and 2): Equal enables and applies cleanly via SDK.
    a.call("sketch.select_segment", json!({"segment": 2}))
        .unwrap();
    a.frame();
    let eq_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:constrain:eq", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(eq_out["ok"], json!(true), "eq_out: {eq_out}");
    a.frame();
    let constraints_after_eq = a.call("observe.sketch", json!({})).unwrap()["constraints"]
        .as_array()
        .unwrap()
        .len();
    assert!(
        constraints_after_eq > constraints_after_h,
        "pressing Equal on 2 segments must add an Equal constraint"
    );

    // Finish commits the extruded profile with our customized depth (24 mm).
    a.call("sketch.select_segment", json!({"clear": true}))
        .unwrap();
    a.frame();
    let finish_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:finish", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(finish_out["ok"], json!(true), "finish_out: {finish_out}");
    a.frame();
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_null());
    assert!(!a.has("focus:sketch:more_popover"));
}

#[test]
fn focus_parts_card_row_actions_suppress_unsuppress_zoom_edit_sketch_and_delete() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let profile_id = a
        .call(
            "doc.create_profile",
            json!({
                "points": [[0.0, 0.0], [20.0, 0.0], [20.0, 12.0], [0.0, 12.0]],
                "plane": "xy",
                "above": 5.0,
                "below": 1.0
            }),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let box_id = a
        .call(
            "doc.create_body",
            json!({"width": 16.0, "height": 16.0, "above": 7.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.call("doc.place", json!({"id": box_id, "x": 45.0}))
        .unwrap();
    a.frame();

    // Open Parts card in Focus mode.
    a.click("workspace:parts");
    assert!(a.has("focus:parts_card"));
    assert!(!a.has("focus:parts:actions_popover"));
    assert!(a.handle(&format!("focus:parts:more:{box_id}")).width > 0.0);
    assert!(a.handle(&format!("focus:parts:more:{profile_id}")).width > 0.0);

    // 1. Open row actions popover for `box_id` via SDK: opens cleanly to the left of Parts card,
    //    exposes Zoom to Fit, Suppress, Delete, and omits Edit Sketch for non-profile box.
    let open_box = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": format!("cadio.focus:parts:more:{box_id}"), "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_box["ok"], json!(true), "open_box: {open_box}");
    a.frame();
    assert!(a.has("focus:parts:actions_popover"));
    let card = a.handle("focus:parts_card");
    let menu = a.handle("focus:parts:actions_popover");
    assert!(
        menu.x + menu.width <= card.x + 1.0,
        "row actions popover must anchor cleanly to the left of Parts card: menu={menu:?}, card={card:?}"
    );
    assert!(!a.has("focus:parts:action:edit_sketch"));
    assert!(a.has("focus:parts:action:zoom"));
    assert!(a.has("focus:parts:action:suppress"));
    assert!(a.has("focus:parts:action:delete"));

    // Escape closes ONLY the row action popover while keeping Parts card open.
    assert!(a.keyboard_chord("escape"));
    a.frame();
    assert!(!a.has("focus:parts:actions_popover"));
    assert!(a.has("focus:parts_card"));

    // 2. Zoom to Fit frames the off-origin box cleanly.
    let cam_before = *a.state.borrow().session().view().camera();
    a.click(&format!("focus:parts:more:{box_id}"));
    let zoom_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:action:zoom", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(zoom_out["ok"], json!(true), "zoom_out: {zoom_out}");
    a.frame();
    assert!(!a.has("focus:parts:actions_popover"));
    let cam_after = *a.state.borrow().session().view().camera();
    assert_ne!(
        cam_before, cam_after,
        "Zoom to Fit must frame the camera onto the target part"
    );

    // 3. Suppress marks the part suppressed, keeps it visible in Parts with `Suppressed` indicator,
    //    disables Zoom to Fit while suppressed, and Unsuppress restores it cleanly.
    a.click(&format!("focus:parts:more:{box_id}"));
    let suppress_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:action:suppress", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        suppress_out["ok"],
        json!(true),
        "suppress_out: {suppress_out}"
    );
    a.frame();
    assert!(
        a.state
            .borrow()
            .session()
            .document_feature(&box_id)
            .unwrap()
            .suppressed
    );
    assert!(
        a.has(&format!("focus:parts:row:{box_id}")),
        "suppressed part must remain listed in Focus Parts card so user can unsuppress it"
    );
    assert!(
        a.text_count("Suppressed") > 0,
        "suppressed part must display a Suppressed indicator in Parts card"
    );

    a.click(&format!("focus:parts:more:{box_id}"));
    assert!(a.text_count("Unsuppress") > 0);
    let zoom_suppressed = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:action:zoom", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        zoom_suppressed["ok"],
        json!(false),
        "Zoom to Fit must be disabled while part is suppressed"
    );
    let unsuppress_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:action:suppress", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        unsuppress_out["ok"],
        json!(true),
        "unsuppress_out: {unsuppress_out}"
    );
    a.frame();
    assert!(
        !a.state
            .borrow()
            .session()
            .document_feature(&box_id)
            .unwrap()
            .suppressed
    );
    assert_eq!(a.text_count("Suppressed"), 0);

    // 4. Delete removes the box feature from the document cleanly.
    a.click(&format!("focus:parts:more:{box_id}"));
    let delete_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:action:delete", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(delete_out["ok"], json!(true), "delete_out: {delete_out}");
    a.frame();
    assert!(
        a.state
            .borrow()
            .session()
            .document_feature(&box_id)
            .is_none(),
        "Delete must remove `{box_id}` from the document"
    );
    assert!(!a.has(&format!("focus:parts:row:{box_id}")));

    // 5. Edit Sketch appears for sketch-backed profiles, enters Sketch edit mode, and closes Parts.
    a.click(&format!("focus:parts:more:{profile_id}"));
    assert!(
        a.has("focus:parts:action:edit_sketch"),
        "sketch-backed profile must expose Edit Sketch in row actions"
    );
    let edit_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:action:edit_sketch", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(edit_out["ok"], json!(true), "edit_out: {edit_out}");
    a.frame();
    assert!(!a.has("focus:parts_card"));
    assert!(a.has("focus:sketch_bar"));
    let sketch = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(sketch["edit_target"], profile_id);
}

#[test]
fn focus_p1_popovers_respect_conflicting_overlays_filters_units_and_compact_viewports() {
    // 1. Sketch `More ▾`: short-window vertical clamping, dynamic document unit (`in`),
    //    and auto-close without stealing Escape when Agent Bar / Command Palette opens.
    let mut short_sketch = Mounted::sized_focus(Workbench::new(), 1200., 360.);
    short_sketch
        .call("doc.new", json!({"unit": "in", "discard": true}))
        .unwrap();
    short_sketch
        .call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    short_sketch.frame();
    short_sketch.click("focus:sketch:more");
    short_sketch.frame();
    assert!(short_sketch.has("focus:sketch:more_popover"));
    let more_rect = short_sketch.handle("focus:sketch:more_popover");
    assert!(
        more_rect.y >= 0.0 && more_rect.y + more_rect.height <= 360.0,
        "Sketch More popover must clamp inside 360px viewport height: {more_rect:?}"
    );
    assert!(
        short_sketch.text_count("in") > 0,
        "Depth unit label must reflect the live document unit (`in`), not hardcoded `mm`"
    );

    // Opening Agent Bar (`⌘I`) auto-closes `More ▾` so Escape dismisses Agent Bar cleanly.
    assert!(short_sketch.keyboard_chord("mod+i"));
    short_sketch.frame();
    assert!(
        !short_sketch.has("focus:sketch:more_popover"),
        "Opening Agent Bar must auto-close Sketch More popover"
    );
    assert!(short_sketch.state.borrow().agent_bar_expanded());
    assert!(short_sketch.keyboard_chord("escape"));
    short_sketch.frame();
    assert!(
        !short_sketch.state.borrow().agent_bar_expanded(),
        "Escape must close Agent Bar without being stolen by Sketch More"
    );

    // Reopen `More ▾`, then open Command Palette -> auto-closes `More ▾`, Escape closes Palette.
    short_sketch.click("focus:sketch:more");
    short_sketch.frame();
    assert!(short_sketch.has("focus:sketch:more_popover"));
    short_sketch.call("ui.palette", json!({})).unwrap();
    short_sketch.frame();
    assert!(
        !short_sketch.has("focus:sketch:more_popover"),
        "Opening Command Palette must auto-close Sketch More popover"
    );
    assert!(short_sketch.has("palette:modal"));
    assert!(short_sketch.keyboard_chord("escape"));
    short_sketch.frame();
    assert!(
        !short_sketch.has("palette:modal"),
        "Escape must dismiss Command Palette cleanly"
    );

    // 2. Focus `Parts` `•••` popover: narrow-viewport left clamping, filter staleness,
    //    inside-card row click dismissal, and Agent Bar Escape non-theft.
    let mut narrow_parts = Mounted::sized_focus(Workbench::new(), 400., 640.);
    let alpha = narrow_parts
        .call(
            "doc.create_body",
            json!({"width": 16.0, "height": 16.0, "above": 5.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    narrow_parts
        .call(
            "doc.rename_feature",
            json!({"id": alpha, "name": "alpha_housing"}),
        )
        .unwrap();
    let beta = narrow_parts
        .call(
            "doc.create_body",
            json!({"width": 12.0, "height": 12.0, "above": 5.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    narrow_parts
        .call(
            "doc.rename_feature",
            json!({"id": beta, "name": "beta_cover"}),
        )
        .unwrap();

    narrow_parts.click("workspace:parts");
    narrow_parts.frame();
    narrow_parts.click(&format!("focus:parts:more:{alpha}"));
    narrow_parts.frame();
    assert!(narrow_parts.has("focus:parts:actions_popover"));
    let menu_rect = narrow_parts.handle("focus:parts:actions_popover");
    assert!(
        menu_rect.x >= 0.0 && menu_rect.x + menu_rect.width <= 400.0,
        "Parts row action popover must clamp inside 400px viewport width: {menu_rect:?}"
    );

    // Filtering out `alpha_housing` immediately closes its `•••` menu.
    let filter_out = narrow_parts
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:filter", "action": "setQuery", "args": ["beta"]}]}),
        )
        .unwrap();
    assert_eq!(filter_out["ok"], json!(true), "filter_out: {filter_out}");
    narrow_parts.frame();
    assert!(
        !narrow_parts.has("focus:parts:actions_popover"),
        "Filtering out the targeted part must close the open row action popover"
    );

    // Clear filter, open menu on `alpha`, then click `beta`'s visibility eye -> closes menu cleanly.
    narrow_parts
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:filter", "action": "setQuery", "args": [""]}]}),
        )
        .unwrap();
    narrow_parts.frame();
    narrow_parts.click(&format!("focus:parts:more:{alpha}"));
    narrow_parts.frame();
    assert!(narrow_parts.has("focus:parts:actions_popover"));
    narrow_parts.click(&format!("focus:parts:vis:{beta}"));
    narrow_parts.frame();
    assert!(
        !narrow_parts.has("focus:parts:actions_popover"),
        "Clicking another part row control must dismiss the open row action popover"
    );

    // Reopen menu on `alpha`, then open Agent Bar -> auto-closes menu so Escape is not stolen
    // by the row action popover (first Escape reaches Workbench::escape_overlay -> closes Parts,
    // second Escape closes Agent Bar).
    narrow_parts.click(&format!("focus:parts:more:{alpha}"));
    narrow_parts.frame();
    assert!(narrow_parts.has("focus:parts:actions_popover"));
    assert!(narrow_parts.keyboard_chord("mod+i"));
    narrow_parts.frame();
    assert!(
        !narrow_parts.has("focus:parts:actions_popover"),
        "Opening Agent Bar must auto-close Parts row action popover"
    );
    assert!(narrow_parts.state.borrow().agent_bar_expanded());
    assert!(narrow_parts.keyboard_chord("escape"));
    narrow_parts.frame();
    assert!(
        !narrow_parts.has("focus:parts_card"),
        "First Escape must reach Workbench::escape_overlay (closing Parts) without being stolen"
    );
    assert!(narrow_parts.keyboard_chord("escape"));
    narrow_parts.frame();
    assert!(
        !narrow_parts.state.borrow().agent_bar_expanded(),
        "Second Escape must close Agent Bar cleanly"
    );
}
