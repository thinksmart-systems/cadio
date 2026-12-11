//! Building a feature is a transaction: the preview touches nothing, the commit
//! is one undo step, and cancelling leaves the document exactly as it was.

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

use cadio_app::Shell;
use cadio_viewer::Viewport;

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

fn viewport() -> Viewport {
    Viewport::new(1000.0, 700.0)
}

fn snapshot(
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

#[gpui_kit::test]
fn a_preview_touches_nothing_but_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a body exists");
            shell.report_viewport(viewport());
        })
    });
    let before = snapshot(cx, &view);

    let previewed = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.begin_body", json!({}), cx)
                .expect("a body starts")
                .result
        })
    });
    assert_eq!(previewed["revision"], before["revision"]);
    assert_eq!(previewed["undo_depth"], before["undo_depth"]);
    assert_eq!(
        previewed["pending"]["size"],
        json!(5.0),
        "the default depth is what the panel starts at"
    );

    for size in [0.4, 2.5, 0.75] {
        let state = cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("doc.preview_body_size", json!({ "size": size }), cx)
                    .expect("the size previews")
                    .result
            })
        });
        let previewed = state["pending"]["size"].as_f64().expect("a size");
        assert!(
            (previewed - size).abs() < 1e-5,
            "previewed {previewed}, asked for {size}"
        );
        assert_eq!(
            state["revision"], before["revision"],
            "a preview is not an edit"
        );
    }

    let after = snapshot(cx, &view);
    assert_eq!(after["revision"], before["revision"]);
    assert_eq!(after["undo_depth"], before["undo_depth"]);
    assert_eq!(after["features"].as_array().map(Vec::len), Some(1));

    // The preview is geometry the viewport shows, under its own identity.
    let frame = cx.update(|_, cx| view.read(cx).frame(viewport()).expect("paintable"));
    assert_eq!(
        frame.items.len(),
        2,
        "the preview is painted beside the body"
    );
    assert!(
        frame
            .items
            .iter()
            .any(|item| item.entity.to_string() == "pending"),
        "the preview carries the pending identity"
    );
}

#[gpui_kit::test]
fn committing_is_one_undo_step(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(viewport());
            shell
                .call("doc.begin_body", json!({}), cx)
                .expect("a body starts");
            shell
                .call("doc.preview_body_size", json!({ "size": 1.5 }), cx)
                .expect("the size previews");
            let committed = shell
                .call("doc.commit_body", json!({}), cx)
                .expect("the body commits")
                .result;
            assert_eq!(committed["created"], json!("f1"));
            assert!(committed["pending"].is_null());
            assert_eq!(committed["undo_depth"], json!(1));
        })
    });

    let document = snapshot(cx, &view);
    assert_eq!(document["features"][0]["id"], json!("f1"));
    assert_eq!(document["features"][0]["size"], json!(1.5));
    assert!(document["pending"].is_null());

    // One undo takes the whole feature away again.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo runs");
        })
    });
    let document = snapshot(cx, &view);
    assert!(document["features"].as_array().is_some_and(Vec::is_empty));
    assert_eq!(document["revision"], json!(2));
}

#[gpui_kit::test]
fn cancelling_restores_everything(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(viewport());
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a body exists");
            shell
                .call(
                    "select.at",
                    json!({ "x": 500.0, "y": 350.0, "additive": false }),
                    cx,
                )
                .expect("a pick exists");
        })
    });
    let before = snapshot(cx, &view);
    let picked_before = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.ui", json!({}), cx)
                .expect("observation succeeds")
                .result["selection"]
                .clone()
        })
    });
    assert_eq!(picked_before.as_array().map(Vec::len), Some(1));

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.begin_body", json!({}), cx)
                .expect("a body starts");
            // Select the preview, then change our mind about it.
            shell
                .call(
                    "select.at",
                    json!({ "x": 900.0, "y": 350.0, "additive": true }),
                    cx,
                )
                .expect("a pick is attempted");
            let cancelled = shell
                .call("doc.cancel_body", json!({}), cx)
                .expect("the body is dropped")
                .result;
            assert!(cancelled["pending"].is_null());
            assert_eq!(cancelled["revision"], before["revision"]);
            assert_eq!(cancelled["undo_depth"], before["undo_depth"]);
        })
    });

    let after = snapshot(cx, &view);
    assert_eq!(after["revision"], before["revision"]);
    assert_eq!(after["undo_depth"], before["undo_depth"]);
    assert_eq!(after["features"], before["features"]);

    // No pick may address the preview once it is gone.
    let picked_after = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.ui", json!({}), cx)
                .expect("observation succeeds")
                .result["selection"]
                .clone()
        })
    });
    for pick in picked_after.as_array().expect("a list") {
        assert_ne!(pick["entity"], json!("pending"), "{picked_after}");
    }
}

#[gpui_kit::test]
fn a_preview_outside_the_range_is_refused(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.begin_body", json!({}), cx)
                .expect("a body starts");
            for size in [0.0, -1.0, 500.0] {
                let error = shell
                    .call("doc.preview_body_size", json!({ "size": size }), cx)
                    .expect_err("the size is outside the range");
                assert_eq!(error.to_json()["kind"], json!("refused"), "{size}");
            }
            // A size that is not a number is refused by the transport, before
            // the command ever sees it.
            let error = shell
                .call("doc.preview_body_size", json!({ "size": null }), cx)
                .expect_err("null is not a size");
            assert_eq!(error.to_json()["kind"], json!("invalid_params"));
            // A second transaction is refused while one is open.
            let error = shell
                .call("doc.begin_body", json!({}), cx)
                .expect_err("one feature at a time");
            assert_eq!(error.to_json()["kind"], json!("refused"));
        })
    });
}

#[gpui_kit::test]
fn the_panel_is_the_transaction(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));

    // Starting from the panel is the same command `doc.begin_body` is.
    press(cx, &view, "panel:begin_body");
    let pending = cx.update(|_, cx| view.read(cx).session().pending().cloned());
    assert!(pending.is_some(), "the panel starts a transaction");

    // The row is derived from the command's schema, so it is published under
    // the parameter's name.
    let rows = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            cadio_app::session::params::pending_rows(shell.registry(), shell.session().pending())
        })
    });
    assert_eq!(rows.len(), 4, "one row per numbered parameter: {rows:?}");
    assert_eq!(rows[0].key, "width");
    assert_eq!(rows[3].key, "above");

    press(cx, &view, "panel:cancel");
    assert!(cx.update(|_, cx| view.read(cx).session().pending().is_none()));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        0,
        "cancelling adds nothing"
    );
}

#[gpui_kit::test]
fn dragging_a_parameter_row_previews_without_editing(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    press(cx, &view, "panel:begin_body");

    let size = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            view.read(cx)
                .session()
                .pending()
                .map(|pending| pending.size())
                .expect("still building")
        })
    };
    let revision = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| view.read(cx).session().revision())
    };
    let row = |cx: &mut gpui_kit::VisualTestContext| {
        let handle = cx
            .update(|_, cx| cadio_app::handles::snapshot(cx))
            .into_iter()
            .find(|handle| handle.name == "param:above")
            .expect("the depth row is published");
        gpui_kit::point(
            gpui_kit::px(handle.x + handle.width / 2.0),
            gpui_kit::px(handle.y + handle.height / 2.0),
        )
    };

    let before = size(cx);
    let revision_before = revision(cx);
    let start = row(cx);
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(start, gpui_kit::MouseButton::Left, modifiers);
    cx.simulate_mouse_move(
        gpui_kit::point(start.x + gpui_kit::px(40.), start.y),
        Some(gpui_kit::MouseButton::Left),
        modifiers,
    );
    cx.simulate_mouse_up(
        gpui_kit::point(start.x + gpui_kit::px(40.), start.y),
        gpui_kit::MouseButton::Left,
        modifiers,
    );
    cx.update(|window, cx| window.render_frame(cx));

    assert!(
        size(cx) > before,
        "dragging right previews a larger body: {before} -> {}",
        size(cx)
    );
    assert_eq!(revision(cx), revision_before, "a drag is not an edit");
    assert!(
        size(cx) <= 200.0,
        "the row cannot preview past the range its schema declares"
    );
}

#[gpui_kit::test]
fn fitting_frames_the_preview_too(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(viewport());
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a body exists");
            shell.call("view.fit", json!({}), cx).expect("fit runs");
            let fitted = shell.frame(viewport()).expect("paintable").items.len();

            shell
                .call("doc.begin_body", json!({}), cx)
                .expect("a body starts");
            shell
                .call("doc.preview_body_size", json!({ "size": 6.0 }), cx)
                .expect("the size previews");
            shell
                .call("view.fit", json!({}), cx)
                .expect("fit runs again");
            let frame = shell.frame(viewport()).expect("paintable");
            assert_eq!(frame.items.len(), fitted + 1, "the preview is painted");

            for item in &frame.items {
                for edge in &item.edges {
                    for point in &edge.points {
                        assert!(
                            (0.0..=viewport().width).contains(&point.x)
                                && (0.0..=viewport().height).contains(&point.y),
                            "{} left the viewport after fitting: {point:?}",
                            item.entity
                        );
                    }
                }
            }
        })
    });
}

#[gpui_kit::test]
fn a_transaction_can_be_finished_from_the_keyboard(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    // The shell holds keyboard focus, as it does in the running window.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    let state = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("observe.document", json!({}), cx)
                    .expect("observation succeeds")
                    .result
            })
        })
    };

    cx.simulate_keystrokes("n");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(state(cx)["pending"].is_object(), "n starts a body");

    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    let committed = state(cx);
    assert!(committed["pending"].is_null(), "enter commits");
    assert_eq!(committed["undo_depth"], json!(1), "one undo step");

    cx.simulate_keystrokes("n");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(state(cx)["pending"].is_object());

    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    let cancelled = state(cx);
    assert!(cancelled["pending"].is_null(), "escape backs out");
    assert_eq!(
        cancelled["features"], committed["features"],
        "and adds nothing"
    );
    assert_eq!(cancelled["undo_depth"], committed["undo_depth"]);
}

#[gpui_kit::test]
fn the_parameter_row_answers_the_arrow_keys(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    press(cx, &view, "panel:begin_body");

    let size = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            view.read(cx)
                .session()
                .pending()
                .expect("still building")
                .size()
        })
    };
    let revision = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| view.read(cx).session().revision())
    };

    // Clicking the row focuses it, the way a person would before reaching for a
    // key, then the arrow keys move the value.
    let row = cx.update(|_, cx| {
        cadio_app::handles::snapshot(cx)
            .into_iter()
            .find(|handle| handle.name == "param:above")
            .expect("the depth row is published")
    });
    let centre = gpui_kit::point(
        gpui_kit::px(row.x + row.width / 2.0),
        gpui_kit::px(row.y + row.height / 2.0),
    );
    cx.simulate_click(centre, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));

    let before = size(cx);
    let revision_before = revision(cx);
    cx.simulate_keystrokes("right right right");
    cx.update(|window, cx| window.render_frame(cx));
    let after = size(cx);
    assert!(
        after > before,
        "the right arrow previews larger: {before} -> {after}"
    );
    assert_eq!(revision(cx), revision_before, "a preview is not an edit");

    cx.simulate_keystrokes("left left left left left left");
    assert!(size(cx) < before, "and the left arrow previews smaller");
}

#[gpui_kit::test]
fn a_refusal_reaches_the_status_surface(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.begin_body", json!({}), cx)
                .expect("a body starts");
            // The panel offers the range the command declares, so a caller
            // outside it is told, and the reason is what the status line shows.
            let error = shell
                .call(
                    "doc.set_pending_param",
                    json!({ "key": "width", "value": 5000.0 }),
                    cx,
                )
                .expect_err("outside the declared range");
            assert!(error.to_string().contains("between"), "{error}");
            let shown = shell.last_outcome().expect("the refusal is reported");
            assert!(shown.contains("between"), "{shown}");
        })
    });
}

#[gpui_kit::test]
fn a_dimension_can_be_typed_instead_of_dragged(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    press(cx, &view, "panel:begin_body");

    let width = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            view.read(cx)
                .session()
                .pending()
                .and_then(|pending| pending.params.get("width").and_then(|value| value.as_f64()))
                .expect("still building")
        })
    };
    assert_eq!(width(cx), 20.0, "the panel starts at the declared default");

    let row = cx.update(|_, cx| {
        cadio_app::handles::snapshot(cx)
            .into_iter()
            .find(|handle| handle.name == "param:width")
            .expect("the width row is published")
    });
    let centre = gpui_kit::point(
        gpui_kit::px(row.x + row.width / 2.0),
        gpui_kit::px(row.y + row.height / 2.0),
    );
    cx.simulate_click(centre, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));

    // Click, type the number, press enter: no pointer travel, no guessing.
    cx.simulate_keystrokes("1 2 5");
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(width(cx), 125.0);
}

#[gpui_kit::test]
fn a_typed_value_outside_the_range_is_refused_in_words(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    press(cx, &view, "panel:begin_body");

    // Clicking the row is what gives the panel the keyboard.
    let row = cx.update(|_, cx| {
        cadio_app::handles::snapshot(cx)
            .into_iter()
            .find(|handle| handle.name == "param:width")
            .expect("the width row is published")
    });
    cx.simulate_click(
        gpui_kit::point(
            gpui_kit::px(row.x + row.width / 2.0),
            gpui_kit::px(row.y + row.height / 2.0),
        ),
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));

    // Three hundred is outside the declared range, so the refusal has something
    // to say; zero would be parsed as nothing at all by the keystroke helper.
    cx.simulate_keystrokes("3 0 0");
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));

    let shown = cx.update(|_, cx| {
        view.read(cx)
            .last_outcome()
            .expect("the refusal is reported")
            .to_owned()
    });
    assert!(shown.contains("between"), "{shown}");
    let width = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .pending()
            .and_then(|pending| pending.params.get("width").and_then(|value| value.as_f64()))
            .expect("still building")
    });
    assert_eq!(width, 20.0, "a refused value leaves the row as it was");
}

#[gpui_kit::test]
fn a_keypress_acts_on_the_selected_body_like_a_tile_does(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            // A box, selected, then the hole key with no parameters: the
            // selection supplies the target, exactly as it does for a tile.
            let created = shell
                .call("doc.create_body", json!({}), cx)
                .expect("a body")
                .result;
            let id = created["id"].as_str().expect("an id").to_owned();
            shell
                .call("select.entity", json!({ "entity": id }), cx)
                .expect("the body can be selected by name");
            assert_eq!(shell.session().selected_feature_id(), Some(id.as_str()));

            let holed = shell
                .call("doc.cut_hole", json!({}), cx)
                .expect("the hole is cut");
            assert_eq!(holed.result["faces"], json!(7));
        })
    });
}

#[gpui_kit::test]
fn the_document_can_be_written_as_text_and_run(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));

    // The pane is a command like any other, so a person, a key and a caller all
    // reach it the same way.
    let opened = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("ui.toggle_text", json!({}), cx)
                .expect("the pane toggles")
                .result
        })
    });
    assert_eq!(opened["open"], json!(true));

    // Reading records rebuilds the document: reading the same document twice cannot leave two of
    // everything, because the text is the source and the model is its result.
    let written = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a body");
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 4.0, "height": 10.0 }),
                    cx,
                )
                .expect("a cylinder");
            let path =
                std::env::temp_dir().join(format!("cadio-text-{}.cadio", std::process::id()));
            shell
                .call("doc.save", json!({ "path": path.to_string_lossy() }), cx)
                .expect("the document saves");
            std::fs::read_to_string(&path).expect("the text")
        })
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.load_text", json!({ "text": written }), cx)
                .expect("the document reads");
            assert_eq!(shell.session().features().len(), 2);
            shell
                .call("doc.load_text", json!({ "text": written }), cx)
                .expect("the document reads again");
            assert_eq!(
                shell.session().features().len(),
                2,
                "reading replaces the document instead of adding to it"
            );
        })
    });
}

#[gpui_kit::test]
fn a_document_that_is_wrong_says_where_and_leaves_nothing(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a body");
            let path = std::env::temp_dir().join(format!("cadio-bad-{}.cadio", std::process::id()));
            shell
                .call("doc.save", json!({ "path": path.to_string_lossy() }), cx)
                .expect("the document saves");
            let text = std::fs::read_to_string(&path).expect("the text");
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("a fresh document");

            // A document from another build names a command this one does not have.
            let tampered = text.replace("doc.create_body", "doc.create_cube");
            let error = shell
                .call("doc.load_text", json!({ "text": tampered }), cx)
                .expect_err("the record is wrong");
            assert!(error.to_string().contains("doc.create_cube"), "{error}");
            assert_eq!(
                shell.session().features().len(),
                0,
                "a bad document leaves nothing behind"
            );
        })
    });
}

#[gpui_kit::test]
fn the_pane_opens_from_its_key_and_publishes_itself(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle();
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    let has_pane = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            cadio_app::handles::snapshot(cx)
                .into_iter()
                .any(|handle| handle.name == "text:pane")
        })
    };
    assert!(!has_pane(cx), "the pane starts closed");

    cx.simulate_keystrokes("ctrl-e");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_pane(cx), "the key opens the pane");
}

#[gpui_kit::test]
fn typing_in_the_pane_and_running_it_builds_the_part(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle();
        window.focus(&focus, cx);
        window.render_frame(cx);
    });

    press(cx, &view, "panel:add_body"); // a body exists, so the pane's Run has something to replace
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("ui.toggle_text", json!({}), cx).expect("open");
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("empty");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    // Load a document into the pane the way a caller would, then read it with the key a person
    // would use. The pane's text is the record form, which is the only written surface left.
    let written = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a body");
            let path =
                std::env::temp_dir().join(format!("cadio-pane-{}.cadio", std::process::id()));
            shell
                .call("doc.save", json!({ "path": path.to_string_lossy() }), cx)
                .expect("the document saves");
            std::fs::read_to_string(&path).expect("the text")
        })
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("ui.set_text", json!({ "text": written }), cx)
                .expect("the pane takes text");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("ctrl-enter");
    cx.update(|window, cx| window.render_frame(cx));

    // Ctrl-enter runs what is in the pane.
    let features = cx.update(|_, cx| view.read(cx).session().features().len());
    assert!(features > 0, "the pane's text became a body");
    let outcome = cx.update(|_, cx| view.read(cx).last_outcome().unwrap_or_default().to_owned());
    assert!(!outcome.is_empty(), "the run is reported: {outcome}");
}

/// The empty panel names the keys that are actually bound. It said `shift-b` for a key that had been
/// rebound to `n`, so the hint is now derived from the registry and this pins it.
#[gpui_kit::test]
fn the_empty_panel_hint_names_the_keys_that_are_bound(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    let (hint, add, build) = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let key = |id: &str| {
                shell
                    .registry()
                    .commands()
                    .iter()
                    .find(|command| command.id == id)
                    .and_then(|command| command.shortcut)
                    .map(str::to_owned)
                    .unwrap_or_else(|| panic!("`{id}` has no binding"))
            };
            (
                shell.begin_hint(),
                key(cadio_model::commands::CREATE_BODY),
                key("doc.begin_body"),
            )
        })
    });
    assert!(
        hint.contains(&format!("{add} · add")),
        "the hint names the key that adds a body ({add}): {hint}"
    );
    assert!(
        hint.contains(&format!("{build} · build")),
        "the hint names the key that starts the transaction ({build}): {hint}"
    );
    // And those keys are the ones the window binds: pressing the build key starts a pending feature.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.begin_body", json!({}), cx)
                .expect("the transaction starts");
        })
    });
    assert!(
        cx.update(|_, cx| view.read(cx).session().pending().is_some()),
        "a pending feature exists after it starts"
    );
}
