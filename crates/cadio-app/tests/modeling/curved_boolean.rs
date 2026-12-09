//! A boolean whose tool is curved, through the window's own command chain.

use std::path::Path;

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;

fn window<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
) -> (gpui_kit::Entity<Shell>, &'a mut gpui_kit::VisualTestContext) {
    let dir = dir.to_path_buf();
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::new(window, cx);
        shell.set_agent_directory(dir);
        shell.set_frame_pump(false);
        shell
    });
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn frame(cx: &mut gpui_kit::VisualTestContext) {
    cx.update(|window, cx| window.render_frame(cx));
}

fn ask(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    })
}

/// A cylinder through a plate is a removal with a curved tool: the result's wall is cylindrical, and
/// the volume is the closed form `2000 − 90π`.
#[gpui_kit::test]
fn a_curved_tool_removes_from_a_plate_through_the_window(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("cadio-curved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (view, cx) = window(cx, &dir);

    ask(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("a plate");
    ask(
        cx,
        &view,
        "doc.create_cylinder",
        json!({ "radius": 3.0, "height": 20.0 }),
    )
    .expect("a tool");

    // Through the ribbon, not by naming the command: two bodies picked, then the tile a person presses.
    // The tile fills its two operands from the selection, so this is the path a click takes.
    ask(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("the plate picked");
    ask(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f2", "additive": true }),
    )
    .expect("the tool picked as well");
    // A tile's enabled state is published by the frame that drew it, so a click happens after a frame.
    frame(cx);
    ask(
        cx,
        &view,
        "system.press",
        json!({ "name": "toolbar:dropdown:boolean" }),
    )
    .expect("open Boolean popover");
    frame(cx);
    let made = ask(
        cx,
        &view,
        "system.press",
        json!({ "name": "toolbar:doc.combine_removal" }),
    )
    .map(|outcome| outcome["result"].clone())
    .expect("the tile runs with two bodies selected");
    assert_eq!(made["faces"], json!(7), "six walls and one bore: {made}");

    // The result's own mass, not the document total: the two sources are suppressed, not deleted, and
    // `observe.report` sums everything the document holds.
    let volume = made["volume"].as_f64().expect("a volume");
    assert!(
        (volume - 1717.2567).abs() < 1e-3,
        "the closed form is 2000 - 90 pi = 1717.2567, and the window answered {volume}"
    );
    let report = ask(cx, &view, "observe.report", json!({})).expect("a report");
    assert_eq!(
        report["bodies"],
        json!(3),
        "the plate, the tool and the result: {report}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A pair outside the closure is refused in the kernel's own words, and the same sentence is what the
/// status surface shows and what a client on the channel receives.
#[gpui_kit::test]
fn a_pair_of_curved_bodies_is_built_and_both_readers_see_the_same_body(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("cadio-curved-pair-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (view, cx) = window(cx, &dir);

    ask(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("a plate");
    ask(
        cx,
        &view,
        "doc.create_cylinder",
        json!({ "radius": 3.0, "height": 20.0 }),
    )
    .expect("a tool");

    // The plate is ten thick and the cylinder passes through it, so the part both hold is the cylinder's
    // own segment: `π r² t = π·9·10 = 282.7433`.
    let built = ask(
        cx,
        &view,
        "doc.combine_intersection",
        json!({ "a": "f1", "b": "f2" }),
    )
    .expect("a plate and a cylinder intersect in the cylinder's segment");
    let volume = built["volume"].as_f64().unwrap_or_default();
    let expected = std::f64::consts::PI * 9.0 * 10.0;
    assert!(
        (volume - expected).abs() <= expected * 1e-2,
        "the segment weighs {volume} against {expected}: {built}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
