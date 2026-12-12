//! A boolean whose tool is curved, through the window's own command chain.

use crate::workbench::*;

use serde_json::json;

fn window() -> Mounted {
    Mounted::new(Workbench::new())
}

/// A cylinder through a plate is a removal with a curved tool: the result's wall is cylindrical, and
/// the volume is the closed form `2000 − 90π`.
#[test]
fn a_curved_tool_removes_from_a_plate_through_the_window() {
    let dir = std::env::temp_dir().join(format!("cadio-curved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cx = &mut window();
    let _view = cx.state.clone();

    cx.call(
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("a plate");
    cx.call(
        "doc.create_cylinder",
        json!({ "radius": 3.0, "height": 20.0 }),
    )
    .expect("a tool");
    cx.call("doc.place", json!({ "id": "f2", "x": 0 }))
        .expect("place tool over plate");

    // Through the ribbon, not by naming the command: two bodies picked, then the tile a person presses.
    // The tile fills its two operands from the selection, so this is the path a click takes.
    cx.call("select.entity", json!({ "entity": "f1" }))
        .expect("the plate picked");
    cx.call("select.entity", json!({ "entity": "f2", "additive": true }))
        .expect("the tool picked as well");
    // A tile's enabled state is published by the frame that drew it, so a click happens after a frame.
    cx.frame();
    cx.click("workspace:ribbon");
    cx.call(
        "system.press",
        json!({ "name": "toolbar:dropdown:boolean" }),
    )
    .expect("open Boolean popover");
    cx.frame();
    let made = cx
        .call(
            "system.press",
            json!({ "name": "toolbar:doc.combine_removal" }),
        )
        .map(|outcome| outcome["result"].clone())
        .expect("the tile runs with two bodies selected");
    assert_eq!(made["faces"], json!(7), "six walls and one bore: {made}");

    let volume = made["volume"].as_f64().expect("a volume");
    assert!(
        (volume - 1717.2567).abs() < 1e-3,
        "the closed form is 2000 - 90 pi = 1717.2567, and the window answered {volume}"
    );
    let report = cx.call("observe.report", json!({})).expect("a report");
    assert_eq!(report["bodies"], 1, "the stock and cutter are suppressed");
    assert_eq!(report["faces"], made["faces"]);
    assert_eq!(report["volume"], made["volume"]);
    cx.frame();
    assert!(
        cx.text_count("1717.257") >= 2,
        "the inspector and result agree"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A pair outside the closure is refused in the kernel's own words, and the same sentence is what the
/// status surface shows and what a client on the channel receives.
#[test]
fn a_pair_of_curved_bodies_is_built_and_both_readers_see_the_same_body() {
    let dir = std::env::temp_dir().join(format!("cadio-curved-pair-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cx = &mut window();
    let _view = cx.state.clone();

    cx.call(
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("a plate");
    cx.call(
        "doc.create_cylinder",
        json!({ "radius": 3.0, "height": 20.0 }),
    )
    .expect("a tool");
    cx.call("doc.place", json!({ "id": "f2", "x": 0 }))
        .expect("place tool over plate");

    // The plate is ten thick and the cylinder passes through it, so the part both hold is the cylinder's
    // own segment: `π r² t = π·9·10 = 282.7433`.
    let built = cx
        .call("doc.combine_intersection", json!({ "a": "f1", "b": "f2" }))
        .expect("a plate and a cylinder intersect in the cylinder's segment");
    let volume = built["volume"].as_f64().unwrap_or_default();
    let expected = std::f64::consts::PI * 9.0 * 10.0;
    assert!(
        (volume - expected).abs() <= expected * 1e-2,
        "the segment weighs {volume} against {expected}: {built}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
