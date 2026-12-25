//! Behavior-driven UI tests for Focus Mode collapsed mid-left `+` Create trigger & popover:
//! - Pure top-center viewport micro-bar (no `+` in `viewport:views`);
//! - Compact `32×32` `+` trigger anchored on the mid-left edge (`left: 16px`, vertically centered)
//!   when nothing is selected, transitioning cleanly into the Adaptive Context Rail on selection;
//! - Anchored Create popover opening to the right of `+`, closing on selection / Escape / mutual
//!   exclusion / item invocation;
//! - Empty-document starter strip (0 solid bodies only);
//! - `S` hotkey preservation with empty selection;
//! - `Import STEP…` discoverable in the document switcher dropdown.

use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn focus_left_plus_popover_anchoring_selection_transition_mutual_exclusion_and_dispatch() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let id = a
        .call(
            "doc.create_body",
            json!({"width": 36.0, "height": 24.0, "above": 6.0, "below": 2.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.frame();

    // Non-empty document with empty selection: bulky rail and empty-doc starter strip are absent;
    // only the compact mid-left `32×32` `+` trigger is mounted.
    assert!(!a.has("focus:adaptive_rail"));
    assert!(!a.has("focus:empty_starter"));
    assert!(!a.has("focus:create_popover"));

    let trigger = a.handle("focus:create_trigger");
    let views_bar = a.handle("viewport:views");
    let iso = a.handle("compass:iso");
    assert!(
        (trigger.width - 32.0).abs() <= 0.5 && (trigger.height - 32.0).abs() <= 0.5,
        "mid-left `+` trigger must be compact 32×32: {trigger:?}"
    );
    assert!(
        (trigger.x - 16.0).abs() <= 1.0,
        "mid-left `+` trigger must anchor at left=16px: {trigger:?}"
    );
    assert!(
        trigger.y > views_bar.y + views_bar.height + 100.0,
        "mid-left `+` trigger must sit vertically centered below top-center viewport bar: trigger={trigger:?}, views_bar={views_bar:?}"
    );
    // Top-center viewport bar remains 100% pure viewport controls (`Iso` is its leftmost button).
    assert!(
        (iso.x - views_bar.x).abs() <= 2.0,
        "top-center viewport micro-bar must start directly with `Iso`: iso={iso:?}, views_bar={views_bar:?}"
    );

    // Click `+` via SDK semantics (`cadio.focus:create_trigger`) to open the Create popover.
    let open_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create_trigger", "action": "press"}]}),
        )
        .expect("sdk_act press on cadio.focus:create_trigger must succeed");
    assert_eq!(open_out["ok"], json!(true), "open_out: {open_out}");
    a.frame();

    assert!(a.has("focus:create_popover"));
    for handle in [
        "focus:create:sketch",
        "focus:create:box",
        "focus:create:cylinder",
        "focus:create:import_step",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "Create popover must expose `{handle}`"
        );
    }
    let pop = a.handle("focus:create_popover");
    assert!(
        pop.x >= trigger.x + trigger.width + 6.0 && pop.x <= trigger.x + trigger.width + 10.0,
        "Create popover must open cleanly to the right of `+` with 6-8px gap: pop={pop:?}, trigger={trigger:?}"
    );
    assert!(
        (pop.y - trigger.y).abs() <= 1.5,
        "Create popover top edge must align with `+`: pop={pop:?}, trigger={trigger:?}"
    );

    // Toggling Light/Dark theme while Create popover is open must preserve exact anchoring.
    a.call("ui.toggle_theme", json!({})).unwrap();
    a.frame();
    let pop_dark = a.handle("focus:create_popover");
    let trigger_dark = a.handle("focus:create_trigger");
    assert!(
        (pop_dark.x - (trigger_dark.x + trigger_dark.width + 8.0)).abs() <= 1.5
            && (pop_dark.y - trigger_dark.y).abs() <= 1.5,
        "Create popover must stay aligned to `+` across Light/Dark theme toggle: pop={pop_dark:?}, trigger={trigger_dark:?}"
    );
    a.call("ui.toggle_theme", json!({})).unwrap();
    a.frame();

    // Verify nsh-agent/0.3 semantic components are published in `ui.sdk_snapshot` and addressable
    // by stable semantic IDs (`cadio.focus:create_popover`, `cadio.focus:create:*`).
    let snap = a
        .sdk_call("ui.sdk_snapshot", json!({}))
        .unwrap()
        .to_string();
    for fragment in [
        "\"component\":\"popover\",\"label\":\"Create\"",
        "\"open\":true",
        "\"component\":\"button\",\"label\":\"Create\"",
        "\"component\":\"button\",\"label\":\"Sketch\"",
        "\"component\":\"button\",\"label\":\"Box\"",
        "\"component\":\"button\",\"label\":\"Cylinder\"",
        "\"component\":\"button\",\"label\":\"Import STEP\"",
    ] {
        assert!(
            snap.contains(fragment),
            "sdk_snapshot must publish `{fragment}`: {snap}"
        );
    }
    let close_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create_popover", "action": "close"}]}),
        )
        .expect("sdk_act close on cadio.focus:create_popover must succeed");
    assert_eq!(close_out["ok"], json!(true), "close_out: {close_out}");
    a.frame();
    assert!(!a.has("focus:create_popover"));

    // Re-open `+` and confirm selecting a face closes the popover and transitions the
    // mid-left anchor slot cleanly into the Adaptive Context Rail at the same left edge.
    a.click("focus:create_trigger");
    assert!(a.has("focus:create_popover"));
    a.call("select.face", json!({"entity": id, "index": 0}))
        .unwrap();
    a.frame();
    assert!(!a.has("focus:create_popover"));
    assert!(!a.has("focus:create_trigger"));
    assert!(a.has("focus:adaptive_rail"));
    let rail = a.handle("focus:adaptive_rail");
    assert!(
        (rail.x - trigger.x).abs() <= 1.0,
        "Adaptive Context Rail must share the mid-left anchor edge with `+`: rail={rail:?}, trigger={trigger:?}"
    );
    a.call("select.clear", json!({})).unwrap();
    a.frame();
    assert!(!a.has("focus:adaptive_rail"));
    assert!(a.has("focus:create_trigger"));
    assert!(!a.has("focus:create_popover"));

    // Escape dismisses the Create popover cleanly.
    a.click("focus:create_trigger");
    assert!(a.has("focus:create_popover"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();
    assert!(!a.has("focus:create_popover"));

    // Mutual exclusion with Parts, History, Parameters, Share, Export, and Switcher.
    a.click("focus:create_trigger");
    assert!(a.has("focus:create_popover"));
    for other in [
        "workspace:parts",
        "workspace:history_panel",
        "workspace:parameters",
        "appbar:share",
        "appbar:topbar_export",
    ] {
        a.press(other).unwrap();
        a.frame();
        assert!(
            !a.has("focus:create_popover"),
            "opening `{other}` must close Create popover"
        );
        a.click("focus:create_trigger");
        assert!(
            a.has("focus:create_popover"),
            "opening Create popover must succeed after `{other}`"
        );
        assert!(!a.has("focus:parts_card"));
        assert!(!a.has("focus:history_card"));
        assert!(!a.has("focus:parameters_drawer"));
        assert!(!a.has("share:popover"));
        assert!(!a.has("ribbon:menu:export"));
    }
    a.call("ui.switcher", json!({})).unwrap();
    a.frame();
    assert!(!a.has("focus:create_popover"));
    assert!(a.has("switcher:import_step"));
    a.click("focus:create_trigger");
    assert!(a.has("focus:create_popover"));
    assert!(!a.has("switcher:import_step"));

    // Invoking `Box` from the Create popover opens the Box Focus Task Card and auto-closes popover.
    let box_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:box", "action": "press"}]}),
        )
        .expect("sdk_act press on cadio.focus:create:box must succeed");
    assert_eq!(box_out["ok"], json!(true), "box_out: {box_out}");
    a.frame();
    assert!(!a.has("focus:create_popover"));
    assert!(a.has("focus:task_card"));
    a.call("ui.task_cancel", json!({})).unwrap();
    a.frame();

    // Invoking `Cylinder` and `Import STEP` each dispatch their task and auto-close the popover.
    for (item, expected_title) in [
        ("cadio.focus:create:cylinder", "Cylinder"),
        ("cadio.focus:create:import_step", "Import STEP"),
    ] {
        a.click("focus:create_trigger");
        assert!(a.has("focus:create_popover"));
        let out = a
            .sdk_call(
                "ui.sdk_act",
                json!({"steps": [{"ref": item, "action": "press"}]}),
            )
            .unwrap();
        assert_eq!(out["ok"], json!(true), "out: {out}");
        a.frame();
        assert!(!a.has("focus:create_popover"));
        assert!(a.has("focus:task_card"));
        assert!(
            a.text_count(expected_title) > 0,
            "Focus task card must display `{expected_title}` for `{item}`"
        );
        assert_eq!(
            a.handle("task:commit").command.as_deref(),
            Some("ui.task_commit")
        );
        a.call("ui.task_cancel", json!({})).unwrap();
        a.frame();
    }

    // Invoking `Sketch` enters Sketch mode and auto-closes the Create popover.
    a.click("focus:create_trigger");
    assert!(a.has("focus:create_popover"));
    let sketch_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:sketch", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(sketch_out["ok"], json!(true), "sketch_out: {sketch_out}");
    a.frame();
    assert!(!a.has("focus:create_popover"));
    assert!(!a.has("focus:create_trigger"));
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_string());
    a.call("ui.escape", json!({})).unwrap();
    a.frame();
    assert!(a.has("focus:create_trigger"));
}

#[test]
fn focus_empty_doc_starter_strip_shortcut_s_and_switcher_import_step() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);

    // Blank document (0 solid bodies): bulky rail is hidden, mid-left `+` trigger is shown,
    // and quiet bottom starter strip floats cleanly above the resting Agent Bar.
    assert!(!a.has("focus:adaptive_rail"));
    assert!(a.has("focus:create_trigger"));
    assert!(a.has("focus:empty_starter"));
    let starter = a.handle("focus:empty_starter");
    let resting = a.handle("agent_bar:resting");
    assert!(starter.width > 0.0 && starter.height > 0.0);
    assert!(
        starter.y + starter.height <= resting.y,
        "empty-doc starter strip must sit cleanly above resting Agent Bar: starter={starter:?}, resting={resting:?}"
    );
    for handle in [
        "focus:empty_starter:sketch",
        "focus:empty_starter:box",
        "focus:empty_starter:cylinder",
        "focus:empty_starter:import_step",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "missing starter chip `{handle}`"
        );
    }

    // Expanding the Agent Bar hides the empty-doc starter strip; collapsing restores it.
    a.click("agent_bar:resting");
    assert!(!a.has("focus:empty_starter"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();
    assert!(a.has("focus:empty_starter"));

    // Pressing `S` with empty selection still launches `sketch.begin` cleanly in Focus Mode.
    assert!(a.keyboard_chord("s"));
    a.frame();
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_string());
    assert!(!a.has("focus:empty_starter"));
    assert!(!a.has("focus:create_trigger"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_null());
    assert!(a.has("focus:empty_starter"));
    assert!(a.has("focus:create_trigger"));

    // Document switcher exposes `Import STEP…`, closes when clicked, and opens Import STEP task.
    a.call("ui.switcher", json!({})).unwrap();
    a.frame();
    assert!(a.handle("switcher:import_step").width > 0.0);
    a.click("switcher:import_step");
    assert!(
        !a.has("switcher:import_step"),
        "clicking Import STEP in document switcher must close switcher"
    );
    assert!(a.has("focus:task_card"));
    assert!(
        a.text_count("Import STEP") > 0,
        "clicking Import STEP in switcher must open the Import STEP Focus task card"
    );
    assert_eq!(
        a.handle("task:commit").command.as_deref(),
        Some("ui.task_commit")
    );
    a.call("ui.task_cancel", json!({})).unwrap();
    a.frame();
    assert!(a.has("focus:empty_starter"));

    // Creating a body makes the empty-doc starter strip disappear permanently while `+` and `S` work.
    a.call("doc.create_body", json!({})).unwrap();
    a.frame();
    assert!(!a.has("focus:empty_starter"));
    assert!(!a.has("focus:adaptive_rail"));
    assert!(a.has("focus:create_trigger"));
    assert!(a.keyboard_chord("s"));
    a.frame();
    assert!(
        a.call("observe.sketch", json!({})).unwrap()["tool"].is_string(),
        "`S` hotkey must still enter Sketch with empty selection on a non-empty Focus document"
    );
}
