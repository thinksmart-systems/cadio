//! Selection is data the commands own: a click, a shift-click and an escape are
//! the same transitions a test drives and an agent reads back.

use crate::workbench::*;
use serde_json::json;

fn add(shell: &mut Workbench, _cx: &mut Mounted, count: usize) {
    for _ in 0..count {
        shell
            .call("doc.fixture_add_body", json!({}))
            .expect("a fixture body is added");
    }
    {
        let vp = cadio_viewer::Viewport::new(1000.0, 700.0);
        shell
            .session_mut()
            .view_mut()
            .set_viewport(vp.width, vp.height);
    };
    shell.call("view.fit", json!({})).expect("fit runs");
}

fn selection(_cx: &mut Mounted, view: &State) -> serde_json::Value {
    {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("observe.ui", json!({}))
                .expect("observation succeeds")
                .result
        }
    }
}

#[test]
fn a_click_selects_the_face_under_the_pointer() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        add(shell, cx, 1)
    };

    // The fitted body sits in the middle of the viewport.
    let picked = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call(
                    "select.at",
                    json!({ "x": 500.0, "y": 350.0, "additive": false }),
                )
                .expect("a click runs")
                .result
        }
    };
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

#[test]
fn shift_click_adds_and_removes_the_same_geometry() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        add(shell, cx, 2);
        // Two bodies stand side by side: the fitted view puts them left and right.
        shell
            .call(
                "select.at",
                json!({ "x": 480.0, "y": 350.0, "additive": false }),
            )
            .expect("a click runs");
    };
    let first = selection(cx, &view);
    assert_eq!(first["selection"].as_array().map(Vec::len), Some(1));

    // Shift-clicking the same face removes it again.
    let after = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call(
                    "select.at",
                    json!({ "x": 480.0, "y": 350.0, "additive": true }),
                )
                .expect("a shift click runs")
                .result
        }
    };
    assert_eq!(after["picks"].as_array().map(Vec::len), Some(0));
}

#[test]
fn escape_clears_the_preselect_first_then_the_selection() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        add(shell, cx, 1);
        shell
            .call(
                "select.at",
                json!({ "x": 500.0, "y": 350.0, "additive": false }),
            )
            .expect("a click runs");
        // Hover again, so both a preselect and a pick are live.
        shell
            .call("select.hover", json!({ "x": 500.0, "y": 350.0 }))
            .expect("hover runs");
    };

    let first = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("ui.escape", json!({}))
                .expect("escape runs")
                .result
        }
    };
    assert_eq!(first["consumed"], json!(true));
    assert!(
        first["selection"]["preselect"].is_null(),
        "escape drops the preselect"
    );
    assert_eq!(
        first["selection"]["picks"].as_array().map(Vec::len),
        Some(1)
    );

    let second = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("ui.escape", json!({}))
                .expect("escape runs")
                .result
        }
    };
    assert_eq!(
        second["selection"]["picks"].as_array().map(Vec::len),
        Some(0)
    );

    let third = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("ui.escape", json!({}))
                .expect("escape runs")
                .result
        }
    };
    assert_eq!(
        third["consumed"],
        json!(false),
        "an empty selection lets escape through"
    );
}

#[test]
fn a_filter_drops_what_it_forbids() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        add(shell, cx, 1);
        shell
            .call(
                "select.at",
                json!({ "x": 500.0, "y": 350.0, "additive": false }),
            )
            .expect("a face is selected");
        let edges = shell
            .call("select.filter", json!({ "filter": "edges" }))
            .expect("the filter changes")
            .result;
        assert_eq!(edges["filter"], json!("edges"));
        assert_eq!(
            edges["picks"].as_array().map(Vec::len),
            Some(0),
            "the face is no longer allowed"
        );
    };
}

#[test]
fn hovering_only_preselects() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        add(shell, cx, 1);
        let hovered = shell
            .call("select.hover", json!({ "x": 500.0, "y": 350.0 }))
            .expect("hover runs")
            .result;
        assert!(hovered["preselect"].is_object(), "{hovered}");
        assert_eq!(hovered["picks"].as_array().map(Vec::len), Some(0));

        // Hovering empty space clears it again.
        let empty = shell
            .call("select.hover", json!({ "x": 5.0, "y": 5.0 }))
            .expect("hover runs")
            .result;
        assert!(empty["preselect"].is_null(), "{empty}");
    };
}

#[test]
fn a_click_on_the_viewport_selects_what_the_pointer_is_over() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    {
        let shell = &mut *view.borrow_mut();
        add(shell, cx, 1)
    };
    cx.frame();
    // A second frame adopts the viewport size the paint pass reported.
    cx.frame();

    let h = cx.handle("viewport");
    let (x, y) = (h.width / 2., h.height / 2.);
    cx.viewport_touch(nsh_core::TouchPhase::Start, x, y);
    cx.viewport_touch(nsh_core::TouchPhase::End, x, y);
    cx.frame();

    let observed = selection(cx, &view);
    assert_eq!(
        observed["selection"].as_array().map(Vec::len),
        Some(1),
        "a click on the body selects its face: {observed}"
    );
    assert_eq!(observed["selection"][0]["entity"], json!("f1"));
}

#[test]
fn the_status_bar_filter_cycles_what_can_be_picked() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();
    cx.frame();

    let filter = |_cx: &mut Mounted| {
        let shell = &mut *view.borrow_mut();
        shell
            .call("observe.ui", json!({}))
            .expect("observation succeeds")
            .result["pick_filter"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };

    assert_eq!(filter(cx), "both");
    for expected in ["faces", "edges", "both"] {
        cx.click("status:filter");
        cx.frame();
        assert_eq!(filter(cx), expected);
    }
}
