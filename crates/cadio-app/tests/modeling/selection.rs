//! Selection is data the commands own: a click, a shift-click and an escape are
//! the same transitions a test drives and an agent reads back.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::json;

use cadio_app::Shell;

fn add(shell: &mut Shell, cx: &mut gpui_kit::App, count: usize) {
    for _ in 0..count {
        shell
            .call("doc.fixture_add_body", json!({}), cx)
            .expect("a fixture body is added");
    }
    shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 700.0));
    shell.call("view.fit", json!({}), cx).expect("fit runs");
}

fn selection(cx: &mut VisualTestContext, view: &gpui_kit::Entity<Shell>) -> serde_json::Value {
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.ui", json!({}), cx)
                .expect("observation succeeds")
                .result
        })
    })
}

#[gpui_kit::test]
fn a_click_selects_the_face_under_the_pointer(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| view.update(cx, |shell, cx| add(shell, cx, 1)));

    // The fitted body sits in the middle of the viewport.
    let picked = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "select.at",
                    json!({ "x": 500.0, "y": 350.0, "additive": false }),
                    cx,
                )
                .expect("a click runs")
                .result
        })
    });
    assert_eq!(
        picked["picks"].as_array().map(Vec::len),
        Some(1),
        "{picked}"
    );
    assert_eq!(picked["picks"][0]["kind"], json!("face"));
    assert_eq!(picked["picks"][0]["entity"], json!("f1"));

    let observed = selection(cx, &view);
    assert_eq!(observed["selection"][0]["entity"], json!("f1"));
    assert_eq!(observed["pick_filter"], json!("both"));
}

#[gpui_kit::test]
fn shift_click_adds_and_removes_the_same_geometry(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            add(shell, cx, 2);
            // Two bodies stand side by side: the fitted view puts them left and right.
            shell
                .call(
                    "select.at",
                    json!({ "x": 480.0, "y": 350.0, "additive": false }),
                    cx,
                )
                .expect("a click runs");
        })
    });
    let first = selection(cx, &view);
    assert_eq!(first["selection"].as_array().map(Vec::len), Some(1));

    // Shift-clicking the same face removes it again.
    let after = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "select.at",
                    json!({ "x": 480.0, "y": 350.0, "additive": true }),
                    cx,
                )
                .expect("a shift click runs")
                .result
        })
    });
    assert_eq!(after["picks"].as_array().map(Vec::len), Some(0));
}

#[gpui_kit::test]
fn escape_clears_the_preselect_first_then_the_selection(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            add(shell, cx, 1);
            shell
                .call(
                    "select.at",
                    json!({ "x": 500.0, "y": 350.0, "additive": false }),
                    cx,
                )
                .expect("a click runs");
            // Hover again, so both a preselect and a pick are live.
            shell
                .call("select.hover", json!({ "x": 500.0, "y": 350.0 }), cx)
                .expect("hover runs");
        })
    });

    let first = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("ui.escape", json!({}), cx)
                .expect("escape runs")
                .result
        })
    });
    assert_eq!(first["consumed"], json!(true));
    assert!(
        first["selection"]["preselect"].is_null(),
        "escape drops the preselect"
    );
    assert_eq!(
        first["selection"]["picks"].as_array().map(Vec::len),
        Some(1)
    );

    let second = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("ui.escape", json!({}), cx)
                .expect("escape runs")
                .result
        })
    });
    assert_eq!(
        second["selection"]["picks"].as_array().map(Vec::len),
        Some(0)
    );

    let third = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("ui.escape", json!({}), cx)
                .expect("escape runs")
                .result
        })
    });
    assert_eq!(
        third["consumed"],
        json!(false),
        "an empty selection lets escape through"
    );
}

#[gpui_kit::test]
fn a_filter_drops_what_it_forbids(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            add(shell, cx, 1);
            shell
                .call(
                    "select.at",
                    json!({ "x": 500.0, "y": 350.0, "additive": false }),
                    cx,
                )
                .expect("a face is selected");
            let edges = shell
                .call("select.filter", json!({ "filter": "edges" }), cx)
                .expect("the filter changes")
                .result;
            assert_eq!(edges["filter"], json!("edges"));
            assert_eq!(
                edges["picks"].as_array().map(Vec::len),
                Some(0),
                "the face is no longer allowed"
            );
        })
    });
}

#[gpui_kit::test]
fn hovering_only_preselects(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            add(shell, cx, 1);
            let hovered = shell
                .call("select.hover", json!({ "x": 500.0, "y": 350.0 }), cx)
                .expect("hover runs")
                .result;
            assert!(hovered["preselect"].is_object(), "{hovered}");
            assert_eq!(hovered["picks"].as_array().map(Vec::len), Some(0));

            // Hovering empty space clears it again.
            let empty = shell
                .call("select.hover", json!({ "x": 5.0, "y": 5.0 }), cx)
                .expect("hover runs")
                .result;
            assert!(empty["preselect"].is_null(), "{empty}");
        })
    });
}

#[gpui_kit::test]
fn a_click_on_the_viewport_selects_what_the_pointer_is_over(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| view.update(cx, |shell, cx| add(shell, cx, 1)));
    cx.update(|window, cx| window.render_frame(cx));
    // A second frame adopts the viewport size the paint pass reported.
    cx.update(|window, cx| window.render_frame(cx));

    let centre = {
        let handle = cx
            .update(|_, cx| cadio_app::handles::snapshot(cx))
            .into_iter()
            .find(|handle| handle.name == "viewport")
            .expect("the viewport publishes a handle");
        gpui_kit::point(
            gpui_kit::px(handle.x + handle.width / 2.0),
            gpui_kit::px(handle.y + handle.height / 2.0),
        )
    };
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(centre, gpui_kit::MouseButton::Left, modifiers);
    cx.simulate_mouse_up(centre, gpui_kit::MouseButton::Left, modifiers);
    cx.update(|window, cx| window.render_frame(cx));

    let observed = selection(cx, &view);
    assert_eq!(
        observed["selection"].as_array().map(Vec::len),
        Some(1),
        "a click on the body selects its face: {observed}"
    );
    assert_eq!(observed["selection"][0]["entity"], json!("f1"));
}

#[gpui_kit::test]
fn the_status_bar_filter_cycles_what_can_be_picked(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));

    let filter = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("observe.ui", json!({}), cx)
                    .expect("observation succeeds")
                    .result["pick_filter"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
        })
    };

    assert_eq!(filter(cx), "both");
    let at = {
        let handle = cx
            .update(|_, cx| cadio_app::handles::snapshot(cx))
            .into_iter()
            .find(|handle| handle.name == "status:filter")
            .expect("the filter publishes a handle");
        gpui_kit::point(
            gpui_kit::px(handle.x + handle.width / 2.0),
            gpui_kit::px(handle.y + handle.height / 2.0),
        )
    };
    let modifiers = gpui_kit::Modifiers::default();
    for expected in ["faces", "edges", "both"] {
        cx.simulate_mouse_down(at, gpui_kit::MouseButton::Left, modifiers);
        cx.simulate_mouse_up(at, gpui_kit::MouseButton::Left, modifiers);
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(filter(cx), expected);
    }
}
