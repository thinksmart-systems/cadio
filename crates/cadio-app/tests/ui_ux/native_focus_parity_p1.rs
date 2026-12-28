//! Behavior-driven UI tests for Focus Mode Core Modeling Loops & Wave B Contextual Cohesion:
//! 1. Multi-Selection Adaptive Context Rail (`SelectionKind::MultiBody` booleans + mate + `U`/`X`
//!    shortcuts, `SelectionKind::MultiPick`, and clean de-duplicated Multi-Body Measurement Strip);
//! 2. Zero-Obstruction Single-Row Focus Sketch Toolbar, Blank-Canvas Top-Left Plane Chip,
//!    Auto-Orthographic 2D Sketch projection (+ restore on close/cancel), Narrow Overflow Menu,
//!    and Contextual Sketch Constraints in the Mid-Left Adaptive Context Rail;
//! 3. Semantic Modify/Arrange & Material in Face/Body Adaptive Context Rail (`Cut Hole`, `Draft`,
//!    `Mirror`, `Pattern`, compact Swiss Material swatch popover) + Clickable Live Measurement
//!    Strip expanding the upward-anchored Physical Properties & Provenance micro-card;
//! 4. Full Feature Management inside Focus `Parts` Card (`•••` row action popover).

use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use cadio_viewer::Projection;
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
    //    Mate, Measure, and Agent, and pure geometry telemetry in the Measurement Strip
    //    (zero duplicate `U Union · X Subtract` hint).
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
    assert_eq!(a.text_count("U Union"), 0);
    assert_eq!(a.text_count("X Subtract"), 0);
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
fn focus_sketch_single_row_bar_auto_ortho_plane_chip_and_contextual_constraint_rail() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    // Create a reference body first in Perspective projection to verify both auto-Orthographic
    // entry on a non-empty document and `Project Picked`.
    let ref_body = a
        .call(
            "doc.create_body",
            json!({"width": 20.0, "height": 20.0, "above": 5.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.state
        .borrow_mut()
        .session_mut()
        .view_mut()
        .camera_mut()
        .set_projection(Projection::Perspective);
    assert_eq!(
        a.state.borrow().session().view().camera().projection(),
        Projection::Perspective
    );

    // 1. Sketch on Face on a non-empty Perspective document auto-switches to Orthographic,
    //    hides the blank-canvas top-left Plane chip, and restores Perspective on cancel.
    a.call("select.face", json!({"entity": ref_body, "index": 0}))
        .unwrap();
    a.call("sketch.begin", json!({"on_face": true, "tool": "line"}))
        .unwrap();
    a.frame();
    assert_eq!(
        a.state.borrow().session().view().camera().projection(),
        Projection::Orthographic,
        "Entering 2D Sketch on Face in a non-empty Perspective document must switch to Orthographic"
    );
    assert!(
        !a.has("focus:sketch:plane_chip"),
        "Plane XY/XZ/YZ chip must NOT appear when sketching on a host face"
    );
    a.call("sketch.cancel", json!({})).unwrap();
    a.frame();
    assert_eq!(
        a.state.borrow().session().view().camera().projection(),
        Projection::Perspective,
        "Cancelling 2D Sketch must restore the original Perspective projection"
    );

    // 2. Unhosted blank-canvas Sketch on non-empty Perspective document:
    //    switches to Orthographic, shows whisper-quiet top-left Plane chip, single-row bar with
    //    ZERO giant 24-button `More ▾` box, and keeps left edge 100% quiet when 0 segments selected.
    a.call("select.entity", json!({"entity": ref_body}))
        .unwrap();
    a.call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    a.frame();
    assert_eq!(
        a.state.borrow().session().view().camera().projection(),
        Projection::Orthographic,
        "Entering unhosted 2D Sketch on non-empty Perspective document must switch to Orthographic"
    );
    assert!(
        a.handle("focus:sketch:plane_chip").width > 0.0,
        "Blank-canvas unhosted sketch must expose top-left Plane chip"
    );
    assert!(a.handle("focus:sketch:plane:xy").width > 0.0);
    assert!(a.handle("focus:sketch:plane:xz").width > 0.0);
    assert!(a.handle("focus:sketch:plane:yz").width > 0.0);
    assert!(
        !a.has("focus:sketch:more") && !a.has("focus:sketch:more_popover"),
        "Giant center-covering More ▾ popup must be completely eliminated"
    );
    assert!(
        !a.has("focus:adaptive_rail"),
        "Left edge must stay 100% quiet when 0 sketch segments are selected"
    );

    // Sleek single-row bottom bar exposes all drawing, modify, modifier, undo, and commit tools inline.
    for handle in [
        "focus:sketch_bar",
        "focus:sketch:line",
        "focus:sketch:rect",
        "focus:sketch:tool:center_rect",
        "focus:sketch:circle",
        "focus:sketch:arc",
        "focus:sketch:tool:slot",
        "focus:sketch:offset",
        "focus:sketch:tool:trim",
        "focus:sketch:tool:mirror",
        "focus:sketch:constraint",
        "focus:sketch:construction",
        "focus:sketch:snap",
        "focus:sketch:project_picked",
        "focus:sketch:undo_point",
        "focus:sketch:finish",
        "focus:sketch:cancel",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "Single-row Focus Sketch bar must expose `{handle}` inline on 1440px viewport"
        );
    }
    // Verify wide-viewport `C-Rect` switches active tool to `center_rect` cleanly, and
    // inline `Depth` control (`cadio.focus:sketch:depth`) updates extrusion depth before Finish.
    a.click("focus:sketch:tool:center_rect");
    a.frame();
    assert_eq!(
        a.call("observe.sketch", json!({})).unwrap()["tool"],
        "center_rect"
    );
    let set_depth = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:depth", "action": "setValue", "args": ["24"]}]}),
        )
        .unwrap();
    assert_eq!(set_depth["ok"], json!(true), "set_depth: {set_depth}");
    let bad_depth = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:depth", "action": "setValue", "args": ["0"]}]}),
        )
        .unwrap();
    assert_eq!(
        bad_depth["ok"],
        json!(false),
        "Non-positive sketch depth must be rejected: {bad_depth}"
    );
    a.frame();
    a.click("focus:sketch:line");
    a.frame();
    let bar_rect = a.handle("focus:sketch_bar");
    assert!(
        bar_rect.height <= 34.0,
        "Focus Sketch bar must stay a sleek single-row strip: {bar_rect:?}"
    );

    // Switch Plane via top-left chip, toggle Snap & Construction, and Project Picked via SDK.
    let plane_and_mods = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:plane:xz", "action": "press"},
                    {"ref": "cadio.focus:sketch:snap", "action": "press"},
                    {"ref": "cadio.focus:sketch:construction", "action": "press"},
                    {"ref": "cadio.focus:sketch:construction", "action": "press"},
                    {"ref": "cadio.focus:sketch:plane:xy", "action": "press"},
                    {"ref": "cadio.focus:sketch:project_picked", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(
        plane_and_mods["ok"],
        json!(true),
        "plane_and_mods: {plane_and_mods}"
    );
    a.frame();
    let after_proj = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(after_proj["plane"], "xy");
    assert!(
        after_proj["projected"].as_u64().unwrap_or(0) > 0,
        "Project must project picked entity edges: {after_proj}"
    );

    // 3. Draw a closed 4-point contour: top-left Plane chip disappears; Offset & Undo work inline.
    a.call("sketch.tool", json!({"tool": "line"})).unwrap();
    for pt in ["0,0", "20,0", "20,12", "0,12"] {
        a.call("sketch.input", json!({"value": pt})).unwrap();
    }
    a.frame();
    assert!(
        !a.has("focus:sketch:plane_chip"),
        "Top-left Plane chip must disappear once geometry is drawn"
    );
    assert!(
        !a.has("focus:adaptive_rail"),
        "Left rail stays hidden until a sketch segment is selected"
    );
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

    // 4. Select 1 straight line segment -> mid-left Adaptive Context Rail shows ONLY the 4 valid
    //    single-line constraints (`Horizontal`, `Vertical`, `Distance`, `Fix Start`) + Clear Selection!
    a.call("sketch.select_segment", json!({"segment": 0}))
        .unwrap();
    a.frame();
    assert!(a.has("focus:adaptive_rail"));
    for valid in [
        "focus:rail:constrain:h",
        "focus:rail:constrain:v",
        "focus:rail:constrain:dist",
        "focus:rail:constrain:fixed",
        "focus:rail:sketch_clear",
    ] {
        assert!(
            a.handle(valid).width > 0.0,
            "1-line Sketch rail must expose valid constraint `{valid}`"
        );
    }
    for invalid in [
        "focus:rail:constrain:parallel",
        "focus:rail:constrain:perpendicular",
        "focus:rail:constrain:eq",
        "focus:rail:constrain:angle",
        "focus:rail:constrain:coincident",
        "focus:rail:constrain:radius",
        "focus:rail:constrain:concentric",
        "focus:rail:constrain:tangent",
    ] {
        assert!(
            !a.has(invalid),
            "1-line Sketch rail must omit invalid constraint `{invalid}` (zero disabled gray wall)"
        );
    }

    // Apply Horizontal via SDK and verify constraint count grows.
    let horiz_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:constrain:h", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(horiz_out["ok"], json!(true), "horiz_out: {horiz_out}");
    a.frame();
    let count_after_h = a.call("observe.sketch", json!({})).unwrap()["constraints"]
        .as_array()
        .unwrap()
        .len();
    assert!(count_after_h >= 1);

    // 5. Select a second non-adjacent line segment (0 & 2) -> mid-left rail switches strictly to
    //    2-line constraints (`Parallel`, `Perpendicular`, `Equal`, `Angle`, `Coincident`).
    a.call("sketch.select_segment", json!({"segment": 2}))
        .unwrap();
    a.frame();
    for valid in [
        "focus:rail:constrain:parallel",
        "focus:rail:constrain:perpendicular",
        "focus:rail:constrain:eq",
        "focus:rail:constrain:angle",
        "focus:rail:constrain:coincident",
        "focus:rail:sketch_clear",
    ] {
        assert!(
            a.handle(valid).width > 0.0,
            "2-line Sketch rail must expose valid constraint `{valid}`"
        );
    }
    for invalid in [
        "focus:rail:constrain:h",
        "focus:rail:constrain:v",
        "focus:rail:constrain:radius",
        "focus:rail:constrain:tangent",
    ] {
        assert!(
            !a.has(invalid),
            "2-line Sketch rail must omit invalid constraint `{invalid}`"
        );
    }
    let eq_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:constrain:eq", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(eq_out["ok"], json!(true), "eq_out: {eq_out}");
    a.frame();
    let count_after_eq = a.call("observe.sketch", json!({})).unwrap()["constraints"]
        .as_array()
        .unwrap()
        .len();
    assert!(count_after_eq > count_after_h);

    // Clear Selection via mid-left rail hides the constraint rail cleanly.
    let clear_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:sketch_clear", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(clear_out["ok"], json!(true), "clear_out: {clear_out}");
    a.frame();
    assert!(!a.has("focus:adaptive_rail"));

    // Finish commits the profile and restores Perspective projection.
    let finish_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:finish", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(finish_out["ok"], json!(true), "finish_out: {finish_out}");
    a.frame();
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_null());
    assert_eq!(
        a.state.borrow().session().view().camera().projection(),
        Projection::Perspective,
        "Finishing 2D Sketch must restore the original Perspective projection"
    );

    // 6. Arc / Circle contextual constraints in mid-left rail: draw a slot (2 lines + 2 arcs).
    a.call("sketch.begin", json!({"plane": "xy", "tool": "slot"}))
        .unwrap();
    a.call("sketch.input", json!({"value": "0,0"})).unwrap();
    a.call("sketch.input", json!({"value": "20,0"})).unwrap();
    a.call("sketch.input", json!({"value": "8"})).unwrap();
    a.frame();
    let arcs: Vec<usize> = a.call("observe.sketch", json!({})).unwrap()["arcs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["segment"].as_u64().map(|n| n as usize))
        .collect();
    assert_eq!(arcs.len(), 2, "Slot profile must contain 2 arcs: {arcs:?}");
    let line_seg = (0..4).find(|s| !arcs.contains(s)).unwrap();

    // 1 arc selected -> Radius appears; line-only constraints omitted.
    a.call("sketch.select_segment", json!({"segment": arcs[0]}))
        .unwrap();
    a.frame();
    assert!(a.handle("focus:rail:constrain:radius").width > 0.0);
    assert!(!a.has("focus:rail:constrain:h"));
    assert!(!a.has("focus:rail:constrain:parallel"));

    // 2 arcs selected -> Concentric & Equal appear.
    a.call("sketch.select_segment", json!({"segment": arcs[1]}))
        .unwrap();
    a.frame();
    assert!(a.handle("focus:rail:constrain:concentric").width > 0.0);
    assert!(a.handle("focus:rail:constrain:eq").width > 0.0);
    assert!(!a.has("focus:rail:constrain:parallel"));

    // 1 line + 1 arc selected -> Tangent appears.
    a.call("sketch.select_segment", json!({"clear": true}))
        .unwrap();
    a.call("sketch.select_segment", json!({"segment": line_seg}))
        .unwrap();
    a.call("sketch.select_segment", json!({"segment": arcs[0]}))
        .unwrap();
    a.frame();
    assert!(a.handle("focus:rail:constrain:tangent").width > 0.0);
    assert!(!a.has("focus:rail:constrain:radius"));
    a.call("sketch.cancel", json!({})).unwrap();
}

#[test]
fn focus_face_body_semantic_rail_material_popover_and_clickable_measurement_detail() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let box_id = a
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 20.0, "above": 8.0, "below": 2.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cyl_id = a
        .call(
            "doc.create_cylinder",
            json!({"radius": 8.0, "height": 12.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.call("doc.place", json!({"id": cyl_id, "x": 40.0}))
        .unwrap();
    a.frame();

    // 1. Face selected on a `CREATE_BODY` box: exposes `Cut Hole` AND `Draft` in Face rail.
    a.call("select.face", json!({"entity": box_id, "index": 0}))
        .unwrap();
    a.frame();
    for handle in [
        "focus:rail:extrude",
        "focus:rail:offset",
        "focus:rail:sketch",
        "focus:rail:cut_hole",
        "focus:rail:draft",
        "focus:rail:measure",
        "focus:rail:ask_agent",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "Face rail on CREATE_BODY box must expose `{handle}`"
        );
    }
    let hole_press = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:cut_hole", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(hole_press["ok"], json!(true));
    a.frame();
    assert!(a.has("focus:task_card"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();

    let draft_press = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:draft", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(draft_press["ok"], json!(true));
    a.frame();
    assert!(a.has("focus:task_card"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();

    // Face selected on Cylinder (non-CREATE_BODY): omits `Cut Hole`, keeps `Draft`.
    a.call("select.face", json!({"entity": cyl_id, "index": 0}))
        .unwrap();
    a.frame();
    assert!(!a.has("focus:rail:cut_hole"));
    assert!(a.handle("focus:rail:draft").width > 0.0);

    // 2. Body selected: exposes `Move`, `Fillet`, `Shell`, `Mirror`, `Pattern`, `Material`,
    //    `Measure`, and `Agent`!
    a.call("select.entity", json!({"entity": box_id})).unwrap();
    a.frame();
    for handle in [
        "focus:rail:move",
        "focus:rail:fillet",
        "focus:rail:shell",
        "focus:rail:mirror",
        "focus:rail:pattern",
        "focus:rail:material",
        "focus:rail:measure",
        "focus:rail:ask_agent",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "Body rail must expose `{handle}`"
        );
    }

    // Mirror & Pattern open their respective Focus Task Cards cleanly.
    let mirror_press = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:mirror", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(mirror_press["ok"], json!(true));
    a.frame();
    assert!(a.has("focus:task_card"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();

    let pattern_press = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:pattern", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(pattern_press["ok"], json!(true));
    a.frame();
    assert!(a.has("focus:task_card"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();

    // 3. Material swatch popover opens beside Body rail, assigns per-body material in 1 click,
    //    and dismisses cleanly on Escape / backdrop / conflicting overlay.
    assert!(!a.has("focus:material_popover"));
    let open_mat = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:rail:material", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_mat["ok"], json!(true), "open_mat: {open_mat}");
    a.frame();
    assert!(a.has("focus:material_popover"));
    let rail_rect = a.handle("focus:adaptive_rail");
    let mat_rect = a.handle("focus:material_popover");
    assert!(
        mat_rect.x >= rail_rect.x + rail_rect.width,
        "Material swatch popover must open beside the Body rail: mat={mat_rect:?}, rail={rail_rect:?}"
    );
    let pick_al = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:material:brushed_aluminum", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(pick_al["ok"], json!(true), "pick_al: {pick_al}");
    a.frame();
    assert_eq!(
        a.state
            .borrow()
            .session()
            .entity_materials()
            .get(&box_id)
            .map(String::as_str),
        Some("brushed_aluminum")
    );
    assert!(
        a.handle("focus:material:reset").width > 0.0,
        "Reset material button must appear when per-body override is active"
    );

    // Escape closes ONLY Material popover while keeping the body selected.
    assert!(a.keyboard_chord("escape"));
    a.frame();
    assert!(!a.has("focus:material_popover"));
    assert_eq!(
        a.state.borrow().session().selected_feature_id(),
        Some(box_id.as_str())
    );

    // Reopen Material popover, then open Agent Bar -> auto-closes Material popover cleanly.
    a.click("focus:rail:material");
    assert!(a.has("focus:material_popover"));
    assert!(a.keyboard_chord("mod+i"));
    a.frame();
    assert!(!a.has("focus:material_popover"));
    assert!(a.state.borrow().agent_bar_expanded());
    assert!(a.keyboard_chord("escape"));
    a.frame();
    assert!(!a.state.borrow().agent_bar_expanded());

    // 4. Clickable Live Measurement Strip toggles upward-anchored Physical Properties micro-card
    //    without shifting the strip vertically.
    assert!(a.has("focus:measurement_strip"));
    assert!(a.handle("focus:measurement_detail_trigger").width > 0.0);
    assert!(!a.has("focus:measure_detail_card"));
    let strip_before = a.handle("focus:measurement_strip");

    let open_detail = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:measurement_detail_trigger", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open_detail["ok"], json!(true), "open_detail: {open_detail}");
    a.frame();
    assert!(a.has("focus:measure_detail_card"));
    let card_rect = a.handle("focus:measure_detail_card");
    let strip_after = a.handle("focus:measurement_strip");
    assert!(
        (strip_after.y - strip_before.y).abs() <= 1.0,
        "Expanding Physical Properties card must not shift measurement strip: before={strip_before:?}, after={strip_after:?}"
    );
    assert!(
        card_rect.y + card_rect.height <= strip_after.y + 1.0,
        "Physical Properties card must anchor cleanly upward above measurement strip: card={card_rect:?}, strip={strip_after:?}"
    );
    for label in [
        "Faces",
        "Edges",
        "Vertices",
        "Volume",
        "Surface area",
        "Centroid",
        "Inertia (Ixx, Iyy, Izz)",
        "Source",
    ] {
        assert!(
            a.text_count(label) > 0,
            "Physical Properties micro-card must display `{label}`"
        );
    }
    assert_eq!(
        a.text_count("Principal inertia"),
        0,
        "Centroidal diagonal inertia moments must not be mislabeled as Principal inertia"
    );

    // Escape closes ONLY Physical Properties card while keeping body selected.
    assert!(a.keyboard_chord("escape"));
    a.frame();
    assert!(!a.has("focus:measure_detail_card"));
    assert_eq!(
        a.state.borrow().session().selected_feature_id(),
        Some(box_id.as_str())
    );

    // Reopen and dismiss via outside backdrop click.
    a.click("focus:measurement_detail_trigger");
    assert!(a.has("focus:measure_detail_card"));
    a.click("focus:measure_detail:backdrop");
    assert!(!a.has("focus:measure_detail_card"));

    // Authored Rust DSL provenance shows clickable `file:line` inside the micro-card.
    let rust_src = r#"use cadio_design::prelude::*;

pub fn mount_plate() -> Part {
    Part::new("mount_plate").box_("plate", 30.0.mm(), 20.0.mm(), 4.0.mm(), 4.0.mm())
}
"#;
    a.call("doc.apply_rust_dsl", json!({"source": rust_src}))
        .unwrap();
    let plate_id = a
        .state
        .borrow()
        .session()
        .computed_features()
        .iter()
        .find(|f| f.body.is_some())
        .unwrap()
        .id
        .clone();
    a.call("select.entity", json!({"entity": plate_id}))
        .unwrap();
    a.frame();
    a.click("focus:measurement_detail_trigger");
    assert!(a.has("focus:measure_detail_card"));
    assert!(
        a.handle("focus:measure_detail:source").width > 0.0,
        "Authored Rust DSL body must expose clickable Source file:line provenance"
    );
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
    // 1. Narrow viewport (< 820px) Sketch overflow menu: compact 148px menu anchored above `•••`
    //    (zero 24-button center box), Escape closes ONLY overflow menu, and conflicting overlays
    //    auto-close without stealing Escape.
    let mut narrow_sketch = Mounted::sized_focus(Workbench::new(), 720., 500.);
    narrow_sketch
        .call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    narrow_sketch.frame();
    assert!(narrow_sketch.handle("focus:sketch:overflow").width > 0.0);
    assert!(!narrow_sketch.has("focus:sketch:construction"));
    assert!(!narrow_sketch.has("focus:sketch:overflow_popover"));

    narrow_sketch.click("focus:sketch:overflow");
    narrow_sketch.frame();
    assert!(narrow_sketch.has("focus:sketch:overflow_popover"));
    let ov_rect = narrow_sketch.handle("focus:sketch:overflow_popover");
    let bar_rect = narrow_sketch.handle("focus:sketch_bar");
    assert!(
        ov_rect.width <= 152.0 && ov_rect.y + ov_rect.height <= bar_rect.y + 1.0,
        "Narrow Sketch overflow menu must be a tiny 148px menu anchored above the bar: ov={ov_rect:?}, bar={bar_rect:?}"
    );
    assert!(narrow_sketch.handle("focus:sketch:construction").width > 0.0);
    assert!(narrow_sketch.handle("focus:sketch:snap").width > 0.0);
    assert!(narrow_sketch.handle("focus:sketch:project_picked").width > 0.0);
    assert!(narrow_sketch.handle("focus:sketch:tool:center_rect").width > 0.0);
    let narrow_depth = narrow_sketch
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:depth", "action": "setValue", "args": ["18"]}]}),
        )
        .unwrap();
    assert_eq!(
        narrow_depth["ok"],
        json!(true),
        "narrow_depth: {narrow_depth}"
    );
    narrow_sketch.frame();

    // Escape closes ONLY the narrow overflow menu while keeping Sketch open.
    assert!(narrow_sketch.keyboard_chord("escape"));
    narrow_sketch.frame();
    assert!(!narrow_sketch.has("focus:sketch:overflow_popover"));
    assert!(narrow_sketch.call("observe.sketch", json!({})).unwrap()["tool"].is_string());

    // 1b. Very narrow viewport (400px < 600px): overflows Arc/Slot/Offset/Trim/Mirror too so
    //     the single-row sketch bar stays strictly inside the viewport and all tools remain reachable.
    let mut compact_sketch = Mounted::sized_focus(Workbench::new(), 400., 500.);
    compact_sketch
        .call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    compact_sketch.frame();
    let compact_bar = compact_sketch.handle("focus:sketch_bar");
    assert!(
        compact_bar.x >= 0.0 && compact_bar.x + compact_bar.width <= 400.0,
        "400px compact Sketch bar must fit completely inside viewport: {compact_bar:?}"
    );
    assert!(!compact_sketch.has("focus:sketch:arc"));
    compact_sketch.click("focus:sketch:overflow");
    compact_sketch.frame();
    assert!(compact_sketch.has("focus:sketch:overflow_popover"));
    for handle in [
        "focus:sketch:arc",
        "focus:sketch:tool:slot",
        "focus:sketch:offset",
        "focus:sketch:tool:trim",
        "focus:sketch:tool:mirror",
        "focus:sketch:construction",
        "focus:sketch:snap",
        "focus:sketch:project_picked",
        "focus:sketch:tool:center_rect",
    ] {
        assert!(
            compact_sketch.handle(handle).width > 0.0,
            "400px compact Sketch overflow menu must keep `{handle}` reachable"
        );
    }
    // Selecting Arc from the compact overflow menu must succeed and dismiss the popover cleanly.
    let compact_arc = compact_sketch
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:arc", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(compact_arc["ok"], json!(true), "compact_arc: {compact_arc}");
    compact_sketch.frame();
    assert!(!compact_sketch.has("focus:sketch:overflow_popover"));

    // Opening Agent Bar (`⌘I`) auto-closes overflow menu so Escape dismisses Agent Bar cleanly.
    narrow_sketch.click("focus:sketch:overflow");
    narrow_sketch.frame();
    assert!(narrow_sketch.has("focus:sketch:overflow_popover"));
    assert!(narrow_sketch.keyboard_chord("mod+i"));
    narrow_sketch.frame();
    assert!(!narrow_sketch.has("focus:sketch:overflow_popover"));
    assert!(narrow_sketch.state.borrow().agent_bar_expanded());
    assert!(narrow_sketch.keyboard_chord("escape"));
    narrow_sketch.frame();
    assert!(!narrow_sketch.state.borrow().agent_bar_expanded());

    // Reopen overflow menu, then open Command Palette -> auto-closes overflow menu cleanly.
    narrow_sketch.click("focus:sketch:overflow");
    narrow_sketch.frame();
    assert!(narrow_sketch.has("focus:sketch:overflow_popover"));
    narrow_sketch.call("ui.palette", json!({})).unwrap();
    narrow_sketch.frame();
    assert!(!narrow_sketch.has("focus:sketch:overflow_popover"));
    assert!(narrow_sketch.has("palette:modal"));
    assert!(narrow_sketch.keyboard_chord("escape"));
    narrow_sketch.frame();
    assert!(!narrow_sketch.has("palette:modal"));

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

    // Reopen menu on `alpha`, then open Agent Bar -> auto-closes menu so Escape is not stolen.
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
