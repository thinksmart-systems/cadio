//! The rollback bar changes what the model is built from, not the document:
//! the rolled-back features stay, stay undoable, and reappear at no cost.

use gpui_kit::TestAppContext;
use serde_json::json;

use cadio_app::Shell;
use cadio_viewer::Viewport;

fn viewport() -> Viewport {
    Viewport::new(1000.0, 700.0)
}

/// A shell holding `bodies` bodies, in a window that has measured a viewport.
macro_rules! shell_with {
    ($context:expr, $bodies:expr) => {{
        let (view, cx) = $context.add_window_view(|window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            Shell::new(window, cx)
        });
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell.report_viewport(viewport());
                for _ in 0..$bodies {
                    shell
                        .call("doc.fixture_add_body", json!({}), cx)
                        .expect("a body exists");
                }
            })
        });
        (view, cx)
    }};
}

fn document(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
) -> serde_json::Value {
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.document", json!({}), cx)
                .expect("observation succeeds")
                .result
        })
    })
}

fn painted(cx: &mut gpui_kit::VisualTestContext, view: &gpui_kit::Entity<Shell>) -> usize {
    cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell
                .frame(viewport())
                .expect("a viewport holding bodies is paintable")
                .items
                .len()
        })
    })
}

#[gpui_kit::test]
fn rolling_back_leaves_the_document_alone(cx: &mut TestAppContext) {
    let (view, cx) = shell_with!(cx, 3);
    let before = document(cx, &view);
    let items = painted(cx, &view);
    assert_eq!(items, 3);

    let rolled = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.rollback", json!({ "index": 1 }), cx)
                .expect("the bar moves")
                .result
        })
    });
    assert_eq!(rolled["changed"], json!(true));
    assert_eq!(rolled["rollback"], json!(1));
    assert_eq!(rolled["features"], json!(3));

    assert_eq!(painted(cx, &view), 1, "one body is built from one feature");
    let after = document(cx, &view);
    assert_eq!(after["features"], before["features"], "nothing was deleted");
    assert_eq!(after["revision"], before["revision"], "not an edit");
    assert_eq!(after["undo_depth"], before["undo_depth"]);
    assert_eq!(
        after["dirty"], before["dirty"],
        "rolling back is not an edit"
    );
    assert_eq!(after["rollback"], json!(1));

    // Undo steps still walk the whole document, bar or no bar.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo runs");
            shell.call("doc.redo", json!({}), cx).expect("redo runs");
        })
    });
    assert_eq!(document(cx, &view)["rollback"], json!(1));
    assert_eq!(painted(cx, &view), 1);
}

#[gpui_kit::test]
fn the_bar_cannot_go_past_the_end_or_nowhere(cx: &mut TestAppContext) {
    let (view, cx) = shell_with!(cx, 2);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            let past = shell.call("doc.rollback", json!({ "index": 3 }), cx);
            let error = past.expect_err("three is past two");
            assert_eq!(error.to_json()["kind"], json!("invalid_params"));

            let same = shell
                .call("doc.rollback", json!({ "index": 2 }), cx)
                .expect("the whole model is a legal position")
                .result;
            assert_eq!(same["changed"], json!(false), "already there");

            let empty = shell
                .call("doc.rollback", json!({ "index": 0 }), cx)
                .expect("an empty model is a legal position")
                .result;
            assert_eq!(empty["rollback"], json!(0));
        })
    });
    let items = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.frame(viewport()).map(|frame| frame.items.len())
        })
    });
    assert_eq!(
        items,
        Some(0),
        "nothing is painted when nothing is computed"
    );
}

#[gpui_kit::test]
fn a_new_body_lands_past_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = shell_with!(cx, 1);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.rollback", json!({ "index": 0 }), cx)
                .expect("roll all the way back");
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a body still appends");
        })
    });
    let state = document(cx, &view);
    assert_eq!(state["features"].as_array().map(Vec::len), Some(2));
    assert_eq!(state["rollback"], json!(2), "the new feature is visible");
    assert_eq!(painted(cx, &view), 2);
}

#[gpui_kit::test]
fn a_rolled_back_body_cannot_stay_selected(cx: &mut TestAppContext) {
    let (view, cx) = shell_with!(cx, 2);
    // Pick a face of the second body, using the geometry the viewport painted.
    let target = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            let frame = shell.frame(viewport()).expect("paintable");
            let item = frame
                .items
                .iter()
                .find(|item| item.entity.to_string() == "f2")
                .expect("f2 is painted");
            let points: Vec<_> = item
                .faces
                .iter()
                .flat_map(|face| face.points.iter().copied())
                .collect();
            let x = points.iter().map(|point| point.x).sum::<f32>() / points.len() as f32;
            let y = points.iter().map(|point| point.y).sum::<f32>() / points.len() as f32;
            let picked = shell
                .call(
                    "select.at",
                    json!({ "x": x, "y": y, "additive": false }),
                    cx,
                )
                .expect("a click lands on the body")
                .result;
            assert_eq!(picked["picks"][0]["entity"], json!("f2"));
            (x, y)
        })
    });
    let _ = target;

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.rollback", json!({ "index": 1 }), cx)
                .expect("the bar moves");
        })
    });
    let selection = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.ui", json!({}), cx)
                .expect("observation succeeds")
                .result
        })
    });
    assert_eq!(
        selection["selection"],
        json!([]),
        "a hidden body cannot be the selection"
    );
    assert!(selection["preselect"].is_null());
}

#[gpui_kit::test]
fn clicking_a_feature_in_the_timeline_moves_the_bar(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = shell_with!(cx, 3);
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(painted(cx, &view), 3);

    // A person clicks the chip where it was painted; the handle is the same
    // name an agent would use.
    let chip = cx.update(|_, cx| {
        cadio_app::handles::snapshot(cx)
            .into_iter()
            .find(|handle| handle.name == "history:f2")
            .expect("the second feature is on the timeline")
    });
    let centre = gpui_kit::point(
        gpui_kit::px(chip.x + chip.width / 2.0),
        gpui_kit::px(chip.y + chip.height / 2.0),
    );
    cx.simulate_click(centre, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));

    let state = document(cx, &view);
    assert_eq!(
        state["rollback"],
        json!(2),
        "the bar sits after the second body"
    );
    assert_eq!(state["features"].as_array().map(Vec::len), Some(3));
    assert_eq!(painted(cx, &view), 2);
}
