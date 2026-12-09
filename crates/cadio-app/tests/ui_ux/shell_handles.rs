//! The shell's contract with anything that is not a person: named controls and
//! one command path.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::json;

use cadio_app::Shell;
use cadio_app::handles;

fn render(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.render_frame(cx));
}

/// Press a named control the way a caller does: by name, through `system.press`.
fn press(cx: &mut gpui_kit::VisualTestContext, view: &gpui_kit::Entity<Shell>, name: &str) {
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("system.press", serde_json::json!({ "name": name }), cx)
                .unwrap_or_else(|error| panic!("pressing `{name}` failed: {error}"));
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
}

#[gpui_kit::test]
fn the_shell_publishes_a_name_for_every_control(cx: &mut TestAppContext) {
    let (_view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    render(cx);

    let handles = cx.update(|_, cx| handles::snapshot(cx));
    let names: Vec<&str> = handles.iter().map(|handle| handle.name.as_str()).collect();

    for expected in [
        "appbar:open",
        "appbar:save",
        "appbar:export",
        "appbar:undo",
        "appbar:redo",
        "appbar:tab:0",
        "appbar:tab:close:0",
        "appbar:new_tab",
        "appbar:theme",
        "toolbar:doc.create_body",
        "toolbar:dropdown:boolean",
        "card:browser",
        "panel:properties",
        "viewport:compass",
        "history",
        "viewport:nav",
        "panel:add_body",
        "viewport",
        "status:source",
    ] {
        assert!(
            names.contains(&expected),
            "missing handle `{expected}` in {names:?}"
        );
    }

    let viewport = handles
        .iter()
        .find(|handle| handle.name == "viewport")
        .expect("the viewport publishes its rectangle");
    assert!(
        viewport.width > 0.0 && viewport.height > 0.0,
        "viewport has a real rectangle"
    );
}

#[gpui_kit::test]
fn a_control_runs_the_same_command_a_caller_runs(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    render(cx);

    let before = cx.update(|_, cx| view.read(cx).session().revision());
    // The panel's control carries its command id as its click target.
    press(cx, &view, "panel:add_body");
    render(cx);
    let after_click = cx.update(|_, cx| {
        let shell = view.read(cx);
        (shell.session().revision(), shell.session().features().len())
    });
    assert_eq!(
        after_click.0,
        before + 1,
        "a control is one command, not a special path"
    );
    assert_eq!(after_click.1, 1);

    let observed = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.document", json!({}), cx)
                .expect("observation succeeds")
                .result
        })
    });
    assert_eq!(observed["features"][0]["id"], json!("f1"));
    assert_eq!(
        observed["source"],
        json!("kernel"),
        "the button builds a kernel body"
    );
}
