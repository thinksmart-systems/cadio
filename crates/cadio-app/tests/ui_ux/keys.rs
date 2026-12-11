//! A shortcut, a tile and a caller are the same command.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};

use cadio_app::Shell;

fn render(cx: &mut VisualTestContext, view: &gpui_kit::Entity<Shell>) {
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn a_shortcut_runs_the_command_it_names(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    render(cx, &view);

    // `b` is the shortcut the command table declares for adding a body.
    cx.simulate_keystrokes("b");
    render(cx, &view);

    let after_key = cx.update(|_, cx| {
        let shell = view.read(cx);
        (
            shell.session().features().len(),
            shell.last_outcome().map(str::to_owned),
        )
    });
    assert_eq!(after_key.0, 1, "the keystroke reached the command");
    assert_eq!(after_key.1.as_deref(), Some("doc.create_body"));

    // The same command, reached the way a caller reaches it, leaves the same
    // state behind.
    let by_call = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.undo", serde_json::json!({}), cx)
                .expect("undo runs");
            shell.session().features().len()
        })
    });
    assert_eq!(by_call, 0, "undo reversed what the keystroke did");
}

#[gpui_kit::test]
fn undo_and_redo_are_bound(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    render(cx, &view);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", serde_json::json!({}), cx)
                .expect("a body is added");
        })
    });
    render(cx, &view);

    cx.simulate_keystrokes("ctrl-z");
    render(cx, &view);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        0
    );

    cx.simulate_keystrokes("ctrl-shift-z");
    render(cx, &view);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        1
    );
}

#[gpui_kit::test]
fn escape_is_bound_to_clearing_the_selection(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    render(cx, &view);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", serde_json::json!({}), cx)
                .expect("a body is added");
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 700.0));
            shell
                .call("view.fit", serde_json::json!({}), cx)
                .expect("fit runs");
            shell
                .call(
                    "select.at",
                    serde_json::json!({ "x": 500.0, "y": 350.0, "additive": false }),
                    cx,
                )
                .expect("a face is selected");
            assert_eq!(shell.session().view().selection().picks().len(), 1);
        })
    });

    // Escape first drops the preselect of a click that just happened, then the pick.
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("escape");
    render(cx, &view);
    let picks = cx.update(|_, cx| view.read(cx).session().view().selection().picks().len());
    assert_eq!(picks, 0, "escape reached ui.escape");
}
