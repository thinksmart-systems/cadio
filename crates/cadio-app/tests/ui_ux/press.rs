//! A caller presses a control by the name it publishes, and the press does
//! exactly what a click does — including refusing furniture.

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

use cadio_app::Shell;

fn shell(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn press(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    name: &str,
) -> Result<serde_json::Value, serde_json::Value> {
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("system.press", json!({ "name": name }), cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    })
}

#[gpui_kit::test]
fn a_named_control_runs_the_command_a_click_runs(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let outcome = press(cx, &view, "panel:add_body").expect("the button is a control");
    assert_eq!(outcome["command"], json!("doc.create_body"));
    assert_eq!(outcome["result"]["id"], json!("f1"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        1,
        "the press added the body, exactly as a click would"
    );

    cx.update(|window, cx| window.render_frame(cx));
    let outcome = press(cx, &view, "appbar:undo").expect("the control is pressable");
    assert_eq!(outcome["command"], json!("edit.undo"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        0,
        "the press undid it"
    );
}

#[gpui_kit::test]
fn a_tile_that_cannot_run_is_disabled_and_says_so(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let enabled = |cx: &mut gpui_kit::VisualTestContext, name: &str| {
        cx.update(|_, cx| cadio_app::handles::snapshot(cx))
            .into_iter()
            .find(|handle| handle.name == name)
            .unwrap_or_else(|| panic!("no control is named `{name}`"))
            .enabled
    };
    // An empty document has nothing to undo or redo, and nothing selected to delete.
    for name in ["appbar:undo", "appbar:redo", "toolbar:doc.delete_features"] {
        assert!(
            !enabled(cx, name),
            "`{name}` is disabled with an empty document"
        );
        let error = press(cx, &view, name).expect_err("a disabled control refuses");
        assert_eq!(error["kind"], json!("refused"));
        assert!(
            error["message"]
                .as_str()
                .unwrap_or_default()
                .contains("disabled"),
            "the refusal says it is disabled: {error}"
        );
    }
    assert!(
        enabled(cx, "toolbar:doc.create_body"),
        "adding a body is always possible"
    );

    // Undo becomes possible exactly when there is something to undo.
    press(cx, &view, "toolbar:doc.create_body").expect("a body exists");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(enabled(cx, "appbar:undo"), "now there is something to undo");
    assert!(!enabled(cx, "appbar:redo"), "and still nothing to redo");
    press(cx, &view, "appbar:undo").expect("the control is pressable now");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(enabled(cx, "appbar:redo"), "undo left something to redo");
}

#[gpui_kit::test]
fn a_control_that_needs_a_value_carries_it(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    for _ in 0..3 {
        press(cx, &view, "panel:add_body").expect("a body exists");
    }
    cx.update(|window, cx| window.render_frame(cx));

    // The second chip on the timeline rolls the model back to two bodies.
    let outcome = press(cx, &view, "history:f2").expect("a chip is a control");
    assert_eq!(outcome["command"], json!("doc.rollback"));
    assert_eq!(outcome["result"]["rollback"], json!(2));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().rollback()),
        2,
        "pressing the chip did what clicking it does"
    );
}

#[gpui_kit::test]
fn furniture_is_refused_by_name(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let error = press(cx, &view, "card:browser").expect_err("the browser card is furniture");
    assert_eq!(error["kind"], json!("refused"));
    assert!(
        error["message"]
            .as_str()
            .unwrap_or_default()
            .contains("furniture"),
        "the refusal says why: {error}"
    );

    let error = press(cx, &view, "no:such:control").expect_err("nothing is named that");
    assert_eq!(error["kind"], json!("refused"));
    assert!(
        error["message"]
            .as_str()
            .unwrap_or_default()
            .contains("no:such:control"),
        "the refusal names what it could not find: {error}"
    );
}

#[gpui_kit::test]
fn every_published_control_says_what_it_runs(cx: &mut gpui_kit::TestAppContext) {
    let (view, cx) = shell(cx);
    let handles = cx.update(|_, cx| cadio_app::handles::snapshot(cx));
    let registry = cx.update(|_, cx| view.read(cx).registry().commands().len());
    assert!(registry > 0);

    // A named control either runs a command or is furniture; there is no third
    // state, and nothing here claims to run a command that does not exist.
    let ids: Vec<String> = cx.update(|_, cx| {
        view.read(cx)
            .registry()
            .commands()
            .iter()
            .map(|command| command.id.to_owned())
            .collect()
    });
    for handle in handles {
        if let Some(command) = handle.command.as_deref() {
            assert!(
                ids.iter().any(|id| id == command),
                "`{}` claims to run `{command}`, which is not registered",
                handle.name
            );
        }
    }
}

#[gpui_kit::test]
fn a_compass_axis_presses_like_a_click(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let outcome = press(cx, &view, "compass:x").expect("an axis is a control");
    assert_eq!(outcome["command"], json!("view.named"));
    // The press takes the named view the click takes, and reports the camera.
    let right = outcome["result"].clone();
    assert!(
        right["yaw"].is_number() && right["pitch"].is_number(),
        "the camera came back: {right}"
    );
    let front = press(cx, &view, "compass:z").expect("an axis is a control");
    assert_ne!(
        front["result"]["yaw"], right["yaw"],
        "two axes are two views"
    );
}
