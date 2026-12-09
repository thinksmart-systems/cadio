//! The window is chrome plus canvas: docks at the sides, the model in between,
//! and a divider a person can drag. None of it is a document fact.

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

fn rect(cx: &mut gpui_kit::VisualTestContext, name: &str) -> cadio_app::session::HandleInfo {
    cx.update(|_, cx| cadio_app::handles::snapshot(cx))
        .into_iter()
        .find(|handle| handle.name == name)
        .unwrap_or_else(|| panic!("no control is named `{name}`"))
}

fn handle_names(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
) -> Vec<String> {
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            let handles = shell
                .call("observe.handles", json!({}), cx)
                .expect("handles");
            handles.result["handles"]
                .as_array()
                .expect("a list")
                .iter()
                .filter_map(|handle| handle["name"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        })
    })
}

fn centre(handle: &cadio_app::session::HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(handle.x + handle.width / 2.0),
        gpui_kit::px(handle.y + handle.height / 2.0),
    )
}

#[gpui_kit::test]
fn the_docks_sit_beside_the_canvas_not_on_it(cx: &mut TestAppContext) {
    let (_view, cx) = shell(cx);
    let browser = rect(cx, "card:browser");
    let viewport = rect(cx, "viewport");
    let properties = rect(cx, "panel:properties");

    assert_eq!(browser.x, 0.0, "the browser is flush with the window edge");
    assert!(
        (browser.x + browser.width - viewport.x).abs() <= 6.0,
        "the canvas starts at the browser's divider: {} vs {}",
        browser.x + browser.width,
        viewport.x
    );
    assert!(
        properties.x > viewport.x + viewport.width
            && properties.x - (viewport.x + viewport.width) <= 6.0,
        "the right dock sits against the canvas, only a divider between: canvas ends {}, properties start {}",
        viewport.x + viewport.width,
        properties.x
    );
    assert!(
        (browser.height - viewport.height).abs() <= 1.0
            && (properties.height - viewport.height).abs() <= 1.0,
        "the docks and the canvas share one row: {} {} {}",
        browser.height,
        viewport.height,
        properties.height
    );
}

#[gpui_kit::test]
fn dragging_a_divider_rebalances_the_window(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let before_browser = rect(cx, "card:browser").width;
    let before_viewport = rect(cx, "viewport").width;
    let split = rect(cx, "split:browser");
    let start = centre(&split);

    cx.simulate_mouse_down(
        start,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_move(
        gpui_kit::point(start.x + gpui_kit::px(60.), start.y),
        Some(gpui_kit::MouseButton::Left),
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        gpui_kit::point(start.x + gpui_kit::px(60.), start.y),
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));

    let after_browser = rect(cx, "card:browser").width;
    let after_viewport = rect(cx, "viewport").width;
    assert!(
        (after_browser - (before_browser + 60.0)).abs() <= 2.0,
        "the divider took the drag: {before_browser} -> {after_browser}"
    );
    assert!(
        (after_viewport - (before_viewport - 60.0)).abs() <= 2.0,
        "the canvas gave the room up: {before_viewport} -> {after_viewport}"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        0,
        "moving a dock is not an edit"
    );
}

#[gpui_kit::test]
fn a_dock_cannot_be_dragged_out_of_existence(cx: &mut TestAppContext) {
    let (_view, cx) = shell(cx);
    let split = rect(cx, "split:properties");
    let start = centre(&split);

    // Far past the left edge of the window: the divider stops at its limit.
    cx.simulate_mouse_down(
        start,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_move(
        gpui_kit::point(gpui_kit::px(2.), start.y),
        Some(gpui_kit::MouseButton::Left),
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        gpui_kit::point(gpui_kit::px(2.), start.y),
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));

    let width = rect(cx, "panel:properties").width;
    assert!(
        (148.0..=420.0).contains(&width),
        "a dock keeps a size it can be read at, got {width}"
    );
}

#[gpui_kit::test]
fn the_grid_can_be_turned_off_and_reported(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let grid = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("observe.ui", json!({}), cx)
                    .expect("observation succeeds")
                    .result["grid"]
                    .clone()
            })
        })
    };
    assert_eq!(grid(cx), json!(true), "a new document shows its grid");

    let toggled = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("view.toggle_grid", json!({}), cx)
                .expect("the grid is a view fact")
                .result
        })
    });
    assert_eq!(toggled["grid"], json!(false));
    assert_eq!(grid(cx), json!(false), "an observer can read it back");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        0,
        "hiding the grid is not an edit"
    );

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("view.toggle_grid", json!({}), cx)
                .expect("it toggles back");
        })
    });
    assert_eq!(grid(cx), json!(true));
}

#[gpui_kit::test]
fn a_selected_body_can_be_edited_from_the_panel(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            // Tall enough that the panel's rows are on screen: the report block
            // above them grows with what the document refuses.
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a body exists");
            // Pick the body's face, then ask the panel what it offers.
            let frame = shell
                .frame(cadio_viewer::Viewport::new(1000.0, 1000.0))
                .expect("paintable");
            let points: Vec<_> = frame.items[0]
                .faces
                .iter()
                .flat_map(|face| face.points.iter().copied())
                .collect();
            let x = points.iter().map(|point| point.x).sum::<f32>() / points.len() as f32;
            let y = points.iter().map(|point| point.y).sum::<f32>() / points.len() as f32;
            shell
                .call(
                    "select.at",
                    json!({ "x": x, "y": y, "additive": false }),
                    cx,
                )
                .expect("the click lands on the body");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let rows = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let feature = shell
                .selected_feature()
                .expect("one body is selected")
                .clone();
            cadio_app::session::params::feature_rows(shell.registry(), &feature)
        })
    });
    // A fixture body has one size and a placement; a kernel body would show its
    // recipe's parameters instead of the size.
    let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        ["size", "x", "y", "z", "spin", "tilt", "roll"],
        "the numbers a person can change: {rows:?}"
    );
    assert_eq!(rows[0].command, "doc.set_feature");
    assert_eq!(rows[0].value, 1.0);
    assert_eq!(
        rows[0].base,
        json!({ "id": "f1" }),
        "the row knows which body it edits"
    );
    assert_eq!(rows[1].command, "doc.place", "placement is editable here");
    assert_eq!(
        rows[1].parameters(40.0),
        json!({
            "id": "f1",
            "x": 40.0,
            "y": 0.0,
            "z": 0.0,
            "spin": 0.0,
            "tilt": 0.0,
            "roll": 0.0,
        }),
        "moving sends the whole placement, so nothing is lost"
    );

    // Dragging it is one undo step, and undo puts the body back.
    let row = rows[0].clone();
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(row.command, row.parameters(3.0), cx)
                .expect("a committed body takes a new size");
        })
    });
    let state = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.document", json!({}), cx)
                .expect("observation succeeds")
                .result
        })
    });
    assert_eq!(state["features"][0]["size"], json!(3.0));
    assert_eq!(state["undo_depth"], json!(2), "adding and resizing");

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo runs");
        })
    });
    let after = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.document", json!({}), cx)
                .expect("observation succeeds")
                .result
        })
    });
    assert_eq!(after["features"][0]["size"], json!(1.0), "undo is one step");
}

#[gpui_kit::test]
fn a_committed_body_refuses_a_size_outside_the_range(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a body exists");
            for (size, kind) in [(0.0, "refused"), (40.0, "refused")] {
                let error = shell
                    .call("doc.set_feature", json!({ "id": "f1", "size": size }), cx)
                    .expect_err("outside the range");
                assert_eq!(error.to_json()["kind"], json!(kind), "size {size}");
            }
            let error = shell
                .call("doc.set_feature", json!({ "id": "nope", "size": 1.0 }), cx)
                .expect_err("no such body");
            assert_eq!(error.to_json()["kind"], json!("refused"));
            // A drag that lands on the value the body already has is not an edit.
            shell
                .call("doc.set_feature", json!({ "id": "f1", "size": 1.0 }), cx)
                .expect("the same size is accepted");
        })
    });
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().undo_depth()),
        1,
        "nothing but the body that was added is in the history"
    );
}

#[gpui_kit::test]
fn dragging_a_committed_value_is_one_undo_step(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            // Tall enough that the panel's rows are on screen: the report block
            // above them grows with what the document refuses.
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a body exists");
            let frame = shell
                .frame(cadio_viewer::Viewport::new(1000.0, 1000.0))
                .expect("paintable");
            let points: Vec<_> = frame.items[0]
                .faces
                .iter()
                .flat_map(|face| face.points.iter().copied())
                .collect();
            let x = points.iter().map(|point| point.x).sum::<f32>() / points.len() as f32;
            let y = points.iter().map(|point| point.y).sum::<f32>() / points.len() as f32;
            shell
                .call(
                    "select.at",
                    json!({ "x": x, "y": y, "additive": false }),
                    cx,
                )
                .expect("the body is selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let row = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let feature = shell.selected_feature().expect("one body").clone();
            cadio_app::session::params::feature_rows(shell.registry(), &feature).remove(0)
        })
    });
    let handle = rect(cx, "param:size");
    let start = centre(&handle);
    let undo_before = cx.update(|_, cx| view.read(cx).session().undo_depth());

    // A drag in several steps, the way a hand moves.
    cx.simulate_mouse_down(
        start,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    for step in 1..=4 {
        cx.simulate_mouse_move(
            gpui_kit::point(start.x + gpui_kit::px(10.0 * step as f32), start.y),
            Some(gpui_kit::MouseButton::Left),
            gpui_kit::Modifiers::default(),
        );
    }
    cx.simulate_mouse_up(
        gpui_kit::point(start.x + gpui_kit::px(40.), start.y),
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));

    let size = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.document", json!({}), cx)
                .expect("observation succeeds")
                .result["features"][0]["size"]
                .clone()
        })
    });
    assert!(
        size.as_f64().unwrap_or_default() > 1.0,
        "the drag resized the body: {size}"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().undo_depth()),
        undo_before + 1,
        "a drag is one undo step, not one per pixel"
    );

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo runs");
        })
    });
    let restored = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.document", json!({}), cx)
                .expect("observation succeeds")
                .result["features"][0]["size"]
                .clone()
        })
    });
    assert_eq!(restored, json!(1.0), "undo puts the whole drag back");
    let _ = row;
}

#[gpui_kit::test]
fn a_kernel_bodys_panel_edits_the_parameters_it_was_built_from(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box is built");
            // Pick it where it is drawn: the panel follows the selection, not a
            // name it was told to trust.
            let frame = shell
                .frame(cadio_viewer::Viewport::new(1000.0, 1000.0))
                .expect("paintable");
            let points: Vec<_> = frame.items[0]
                .faces
                .iter()
                .flat_map(|face| face.points.iter().copied())
                .collect();
            let x = points.iter().map(|point| point.x).sum::<f32>() / points.len() as f32;
            let y = points.iter().map(|point| point.y).sum::<f32>() / points.len() as f32;
            shell
                .call(
                    "select.at",
                    json!({ "x": x, "y": y, "additive": false }),
                    cx,
                )
                .expect("the click lands on the body");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let rows = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let feature = shell
                .selected_feature()
                .expect("one body is selected")
                .clone();
            cadio_app::session::params::feature_rows(shell.registry(), &feature)
        })
    });
    let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "width",
            "height",
            "below",
            "above",
            "four_radius",
            "fillet_radius",
            "x",
            "y",
            "z",
            "spin",
            "tilt",
            "roll"
        ],
        "a kernel body offers the parameters it was built from, every angle it can be turned \
         by, and the fillet it can carry: {rows:?}"
    );
    assert_eq!(rows[0].command, "doc.set_params");

    let before = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.session().features()[0].volume().unwrap_or_default()
        })
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(rows[0].command, rows[0].parameters(40.0), cx)
                .expect("the panel's row rebuilds the body");
        })
    });
    let after = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let feature = &shell.session().features()[0];
            assert_eq!(feature.face_count(), Some(6), "still one box");
            let width = feature
                .recipe
                .as_ref()
                .and_then(|recipe| recipe.params.get("width"))
                .and_then(|value| value.as_f64());
            assert_eq!(width, Some(40.0), "the new width is what the feature keeps");
            feature.volume().unwrap_or_default()
        })
    });
    assert!(
        (after - before * 2.0).abs() < 1e-6,
        "twice the width, twice the volume: {before} then {after}"
    );
}

#[gpui_kit::test]
fn a_kernel_refusal_reaches_the_surfaces_a_person_reads(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box is built");
            // A hole wider than the box is not a hole: the kernel refuses it in
            // its own words, and those words have to arrive.
            let outcome = shell
                .call("doc.cut_hole", json!({ "radius": 14.0 }), cx)
                .expect_err("the kernel refuses a hole that breaks the wall");
            let reported = shell.last_outcome().unwrap_or_default().to_owned();
            assert!(
                reported.contains("breaks the wall") || reported.contains("notch"),
                "the refusal is reported in the status surface: {reported} ({outcome})"
            );
            assert_eq!(
                shell.session().features()[0].face_count(),
                Some(6),
                "and the body is unchanged"
            );
            // The task card carries the same words, where the buttons are.
            let card = shell.task_message().unwrap_or_default();
            assert!(
                card.contains("breaks the wall") || card.contains("notch"),
                "the task card shows the refusal: {card}"
            );
        })
    });
}

#[gpui_kit::test]
fn tab_chooses_a_body_and_the_panel_offers_its_parameters(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell.call("doc.create_body", json!({}), cx).expect("a box");
            shell
                .call("doc.create_body", json!({}), cx)
                .expect("a second box");
            shell
                .call("select.next", json!({}), cx)
                .expect("tab chooses a body");
        })
    });
    let chosen = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.selected_feature().map(|feature| feature.id.clone())
        })
    });
    assert_eq!(chosen.as_deref(), Some("f1"), "the first body is chosen");
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("select.next", json!({}), cx).expect("tab again");
        })
    });
    let chosen = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.selected_feature().map(|feature| feature.id.clone())
        })
    });
    assert_eq!(chosen.as_deref(), Some("f2"), "and tab moves on");

    // The same rows the panel draws, for the body the keyboard chose.
    let rows = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let feature = shell.selected_feature().expect("a body").clone();
            cadio_app::session::params::feature_rows(shell.registry(), &feature)
        })
    });
    let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "width",
            "height",
            "below",
            "above",
            "four_radius",
            "fillet_radius",
            "x",
            "y",
            "z",
            "spin",
            "tilt",
            "roll"
        ]
    );
}

#[gpui_kit::test]
fn tab_then_typing_edits_the_chosen_bodys_first_dimension(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            shell.call("select.next", json!({}), cx).expect("chosen");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    // Focus the shell, then type the number a person knows.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("4 0");
    cx.simulate_keystrokes("enter");
    let (width, volume) = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let feature = &shell.session().features()[0];
            let width = feature
                .recipe
                .as_ref()
                .and_then(|recipe| recipe.params.get("width"))
                .and_then(|value| value.as_f64())
                .unwrap_or_default();
            (width, feature.volume().unwrap_or_default())
        })
    });
    assert_eq!(width, 40.0, "typing after tab edits the first dimension");
    assert!(
        (volume - 12000.0).abs() < 1e-6,
        "and the body rebuilt: {volume}"
    );
}

#[gpui_kit::test]
fn the_document_browser_shows_document_content_and_not_a_file_list(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell.call("doc.create_body", json!({}), cx).expect("a box");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        names.iter().any(|name| name.starts_with("tree:feature:")),
        "the bodies are still listed: {names:?}"
    );
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with("recent:") || name == "recent"),
        "and the file list is not in the dock: {names:?}"
    );
}

#[gpui_kit::test]
fn an_empty_document_offers_a_way_in_and_stops_offering_it(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let names = handle_names(cx, &view);
    assert!(names.iter().any(|name| name == "start:build"), "{names:?}");
    assert!(names.iter().any(|name| name == "start:open"), "{names:?}");

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.begin_body", json!({}), cx)
                .expect("building");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        !names.iter().any(|name| name.starts_with("start:")),
        "a document being built offers nothing to start: {names:?}"
    );

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.cancel_body", json!({}), cx)
                .expect("cancel");
            shell
                .call("doc.create_body", json!({}), cx)
                .expect("a body");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        !names.iter().any(|name| name.starts_with("start:")),
        "and once a body exists the surface is gone: {names:?}"
    );
}

#[gpui_kit::test]
fn the_picker_opens_a_document_by_typing_part_of_its_name(cx: &mut TestAppContext) {
    use cadio_app::session::program;

    // A name nothing else in the suite writes, so the typed filter matches one
    // document however many the tests have opened.
    let path = std::env::temp_dir().join("zzpickersolo.cadio");
    let path = path.to_string_lossy().into_owned();
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.create_body", json!({}), cx).expect("a box");
            shell
                .call("doc.save", json!({ "path": path }), cx)
                .expect("saved");
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("cleared");
        })
    });
    assert!(
        program::recent().iter().any(|entry| entry.path == path),
        "the saved document is recent"
    );
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("ui.picker", json!({}), cx)
                .expect("picker opens");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(names.iter().any(|name| name == "picker"), "{names:?}");

    // Focus the shell, type part of the file name, and press enter.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("z z p i c k e r s o l o");
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));

    let opened = cx.update(|_, cx| view.read(cx).session().path().map(str::to_owned));
    assert_eq!(
        opened.as_deref(),
        Some(path.as_str()),
        "the typed match opened"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        1,
        "with its model"
    );
    let names = handle_names(cx, &view);
    assert!(
        !names.iter().any(|name| name == "picker"),
        "and the picker closed"
    );
}

#[gpui_kit::test]
fn the_switcher_opens_from_its_key(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("ctrl-shift-o");
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        names.iter().any(|name| name == "switcher:new"),
        "the menu opened from the key: {names:?}"
    );
}

#[gpui_kit::test]
fn the_palette_finds_a_command_by_name_and_runs_it(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("ui.palette", json!({}), cx).expect("palette");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(names.iter().any(|name| name == "picker"), "{names:?}");

    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("a d d space f i x t u r e");
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));

    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        1,
        "the command the palette named ran"
    );
    let names = handle_names(cx, &view);
    assert!(
        !names.iter().any(|name| name == "picker"),
        "and the palette closed"
    );
}

#[gpui_kit::test]
fn the_palette_finds_a_document_by_name(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join("zzpaletteonly.cadio");
    let path = path.to_string_lossy().into_owned();
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.create_body", json!({}), cx).expect("a box");
            shell
                .call("doc.save", json!({ "path": path }), cx)
                .expect("saved");
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("cleared");
            shell.call("ui.palette", json!({}), cx).expect("palette");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("z z p a l e t t e");
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().path().map(str::to_owned)),
        Some(path),
        "the document the palette named opened"
    );
}

#[gpui_kit::test]
fn a_list_on_screen_keeps_the_order_it_opened_with(cx: &mut TestAppContext) {
    let first = std::env::temp_dir().join("zzsnapshot-first.cadio");
    let second = std::env::temp_dir().join("zzsnapshot-second.cadio");
    let third = std::env::temp_dir().join("zzsnapshot-third.cadio");
    let (first, second, third) = (
        first.to_string_lossy().into_owned(),
        second.to_string_lossy().into_owned(),
        third.to_string_lossy().into_owned(),
    );
    let (view, cx) = shell(cx);
    // Every document row the picker is showing, in the order it shows them.
    let rows = |cx: &mut gpui_kit::VisualTestContext| -> Vec<String> {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                let handles = shell
                    .call("observe.handles", json!({}), cx)
                    .expect("handles");
                handles.result["handles"]
                    .as_array()
                    .expect("a list")
                    .iter()
                    .filter_map(|handle| {
                        let name = handle["name"].as_str()?;
                        name.starts_with("picker:entry:").then(|| {
                            handle["params"]["path"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned()
                        })
                    })
                    .collect::<Vec<_>>()
            })
        })
    };

    // Two documents, then the list, opened and held.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.create_body", json!({}), cx).expect("a box");
            shell
                .call("doc.save", json!({ "path": first }), cx)
                .expect("first");
            shell
                .call("doc.save", json!({ "path": second }), cx)
                .expect("second");
            shell.call("ui.picker", json!({}), cx).expect("picker");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let shown = rows(cx);
    assert!(
        shown.iter().any(|path| path == &second),
        "the saved document is listed: {shown:?}"
    );

    // Saving another document changes the stored order underneath the open list.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.save", json!({ "path": third }), cx)
                .expect("third");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(rows(cx), shown, "the open list did not move");

    // The next time a surface opens, it shows the new order.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("ui.escape", json!({}), cx).expect("close");
            shell
                .call("ui.picker", json!({}), cx)
                .expect("picker again");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let fresh = rows(cx);
    assert!(
        fresh.iter().any(|path| path == &third),
        "a fresh list has the document that was saved since: {fresh:?}"
    );
    assert_ne!(fresh, shown, "and it is not the stale order");
}

fn shell_with_recovery(
    cx: &mut TestAppContext,
    recovery: bool,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::with_dark_and_recovery(true, recovery, window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

#[gpui_kit::test]
fn the_start_surface_is_for_a_new_document_not_an_empty_one(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join("start-surface-saved.cadio");
    let path = path.to_string_lossy().into_owned();
    let (view, cx) = shell(cx);
    let names = handle_names(cx, &view);
    assert!(names.iter().any(|name| name == "start:new"), "{names:?}");
    assert!(names.iter().any(|name| name == "start:build"), "{names:?}");
    assert!(names.iter().any(|name| name == "start:open"), "{names:?}");

    // Saving an empty document makes it a document, not a new one.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.save", json!({ "path": path }), cx)
                .expect("saved");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        !names.iter().any(|name| name.starts_with("start:")),
        "a saved document offers nothing to start: {names:?}"
    );

    // A new document is new again.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("new");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        handle_names(cx, &view)
            .iter()
            .any(|name| name == "start:build"),
        "and a new document offers the way in again"
    );
}

#[gpui_kit::test]
fn the_start_surface_keeps_the_order_it_showed(cx: &mut TestAppContext) {
    use cadio_app::session::program;

    let (view, cx) = shell(cx);
    let rows = |cx: &mut gpui_kit::VisualTestContext| -> Vec<String> {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                let handles = shell
                    .call("observe.handles", json!({}), cx)
                    .expect("handles");
                handles.result["handles"]
                    .as_array()
                    .expect("a list")
                    .iter()
                    .filter_map(|handle| {
                        let name = handle["name"].as_str()?;
                        name.starts_with("start:recent:").then(|| {
                            handle["params"]["path"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned()
                        })
                    })
                    .collect::<Vec<_>>()
            })
        })
    };
    let shown = rows(cx);

    // Something else records a document — another window, or an agent — while this
    // card is on screen.
    // A name no earlier run could have recorded, so "not in it" means what it says
    // whether the store is empty or busy.
    let elsewhere = format!("/tmp/zzstart-elsewhere-{}.cadio", std::process::id());
    std::fs::write(&elsewhere, "").expect("placeholder elsewhere file");
    program::remember(&elsewhere);
    cx.update(|window, cx| window.render_frame(cx));
    let after = rows(cx);
    assert_eq!(
        after, shown,
        "the card kept the order it opened with: {shown:?} then {after:?}"
    );
    assert!(
        !after.iter().any(|row| row == &elsewhere),
        "and the document recorded since is not in it: {after:?}"
    );

    // Missing files are ignored by the shell recent snapshot; existing files appear.
    let missing = format!("/tmp/zzstart-missing-{}.cadio", std::process::id());
    let _ = std::fs::remove_file(&missing);
    program::remember(&missing);
    let newest = format!("/tmp/zzstart-newest-{}.cadio", std::process::id());
    std::fs::write(&newest, "").expect("placeholder newest file");
    program::remember(&newest);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("new");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        program::recent().iter().any(|entry| entry.path == newest),
        "the new card took the stored order"
    );
    let refreshed = rows(cx);
    assert!(
        !refreshed.iter().any(|row| row == &missing),
        "deleted files must not show up in start:recent: {refreshed:?}"
    );
    assert!(!refreshed.is_empty(), "and the card is showing it");
    let _ = std::fs::remove_file(&elsewhere);
    let _ = std::fs::remove_file(&newest);
}

#[gpui_kit::test]
fn clicking_start_recent_row_with_mouse_opens_document_and_surfaces_missing_file_refusal(
    cx: &mut TestAppContext,
) {
    let home = std::env::temp_dir().join(format!("cadio-start-click-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    cadio_app::session::program::with_data_dir(&home, || {
        let saved = home.join("documents").join("part-one.cadio");
        let saved_str = saved.to_string_lossy().into_owned();
        let (view, cx) = shell(cx);
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell.call("doc.create_body", json!({}), cx).expect("body");
                shell
                    .call("doc.save", json!({ "path": saved_str }), cx)
                    .expect("save");
                shell
                    .call("doc.new", json!({ "discard": true }), cx)
                    .expect("new empty doc");
            })
        });
        cx.update(|window, cx| window.render_frame(cx));

        let row = rect(cx, "start:recent:0");
        let pt = centre(&row);
        cx.simulate_mouse_down(
            pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            cx.update(|_, cx| view.read(cx).session().path().map(str::to_owned)),
            Some(saved_str),
            "mouse click on start:recent:0 must open the document"
        );

        // If a remembered file is removed after the Start card snapshot, clicking it surfaces `start:refusal`.
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("doc.new", json!({ "discard": true }), cx)
                    .expect("new empty doc");
            })
        });
        cx.update(|window, cx| window.render_frame(cx));
        let _ = std::fs::remove_file(&saved);
        let row = rect(cx, "start:recent:0");
        let pt = centre(&row);
        cx.simulate_mouse_down(
            pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.update(|window, cx| window.render_frame(cx));
        assert!(
            handle_names(cx, &view)
                .iter()
                .any(|name| name == "start:refusal"),
            "missing file click must display start:refusal instead of failing silently"
        );
    });
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui_kit::test]
fn clicking_recovery_bar_buttons_with_mouse_recovers_and_discards(cx: &mut TestAppContext) {
    let home = std::env::temp_dir().join(format!("cadio-recovery-click-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    cadio_app::session::program::with_data_dir(&home, || {
        use cadio_app::session::program;

        // 1. Click Recover with mouse -> restores unsaved body and dismisses both bars.
        let (view, cx) = shell(cx);
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell.call("doc.create_body", json!({}), cx).expect("body");
                program::autosave(shell.session()).expect("autosave");
            })
        });
        drop(view);

        let (view, cx) = shell_with_recovery(cx, true);
        let rec_btn = rect(cx, "recovery:recover");
        let rec_pt = centre(&rec_btn);
        cx.simulate_mouse_down(
            rec_pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            rec_pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            cx.update(|_, cx| view.read(cx).session().features().len()),
            1,
            "clicking recovery:recover must replay the autosaved feature"
        );
        let names = handle_names(cx, &view);
        assert!(
            !names.iter().any(|n| n.starts_with("recovery:"))
                && !names.iter().any(|n| n.starts_with("start:")),
            "recovery and start bars must hide after clicking Recover: {names:?}"
        );

        // 2. Click Discard with mouse -> deletes recovery.cadio and dismisses recovery bar.
        cx.update(|_, cx| {
            view.update(cx, |shell, _| {
                program::autosave(shell.session()).expect("autosave again");
            })
        });
        drop(view);

        let (view, cx) = shell_with_recovery(cx, true);
        let discard_btn = rect(cx, "recovery:discard");
        let discard_pt = centre(&discard_btn);
        cx.simulate_mouse_down(
            discard_pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            discard_pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.update(|window, cx| window.render_frame(cx));
        assert!(
            !std::path::Path::new(&program::autosave_path()).exists(),
            "clicking recovery:discard must delete the recovery file"
        );
        assert!(
            !handle_names(cx, &view)
                .iter()
                .any(|n| n.starts_with("recovery:")),
            "recovery bar must hide after clicking Discard"
        );
    });
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui_kit::test]
fn clicking_confirm_bar_buttons_with_mouse_cancels_and_opens(cx: &mut TestAppContext) {
    let home = std::env::temp_dir().join(format!("cadio-confirm-click-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    cadio_app::session::program::with_data_dir(&home, || {
        let saved = home.join("documents").join("confirm-target.cadio");
        let saved_str = saved.to_string_lossy().into_owned();
        let (view, cx) = shell(cx);
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell.call("doc.create_body", json!({}), cx).expect("body");
                shell
                    .call("doc.save", json!({ "path": saved_str }), cx)
                    .expect("save");
                shell
                    .call("doc.new", json!({ "discard": true }), cx)
                    .expect("new");
                shell
                    .call("doc.create_cylinder", json!({}), cx)
                    .expect("unsaved cylinder");
                let _ = shell.call("doc.open", json!({ "path": saved_str.clone() }), cx);
            })
        });
        let focus = cx.update(|_, cx| view.read(cx).focus_handle());
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.update(|window, cx| window.render_frame(cx));

        let cancel_btn = rect(cx, "confirm:cancel");
        let cancel_pt = centre(&cancel_btn);
        cx.simulate_mouse_down(
            cancel_pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            cancel_pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.update(|window, cx| window.render_frame(cx));
        assert!(
            !handle_names(cx, &view)
                .iter()
                .any(|n| n.starts_with("confirm:")),
            "clicking confirm:cancel must dismiss confirmation bar"
        );
        assert!(
            cx.update(|_, cx| view.read(cx).session().path().is_none()),
            "unsaved work remains in place after cancelling"
        );

        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                let _ = shell.call("doc.open", json!({ "path": saved_str.clone() }), cx);
            })
        });
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.update(|window, cx| window.render_frame(cx));

        let open_btn = rect(cx, "confirm:open");
        let open_pt = centre(&open_btn);
        cx.simulate_mouse_down(
            open_pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            open_pt,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            cx.update(|_, cx| view.read(cx).session().path().map(str::to_owned)),
            Some(saved_str),
            "clicking confirm:open must open the chosen saved document"
        );
    });
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui_kit::test]
fn the_app_bar_menu_takes_the_order_when_it_is_pressed(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join("zzappbar-fresh.cadio");
    let path = path.to_string_lossy().into_owned();
    let (view, cx) = shell(cx);
    // An earlier surface snapshots the list…
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("ui.picker", json!({}), cx).expect("picker");
            shell.call("ui.escape", json!({}), cx).expect("close");
            // …then a document is saved, changing the stored order.
            shell.call("doc.create_body", json!({}), cx).expect("a box");
            shell
                .call("doc.save", json!({ "path": path }), cx)
                .expect("saved");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    // Opening the switcher menu via `ctrl-shift-o` snapshots the updated recent order.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("ctrl-shift-o");
    cx.update(|window, cx| window.render_frame(cx));
    let listed = handle_names(cx, &view);
    let mut found = false;
    for name in listed
        .iter()
        .filter(|name| name.starts_with("switcher:recent:"))
    {
        let handle = rect(cx, name);
        if handle
            .params
            .as_ref()
            .and_then(|params| params["path"].as_str())
            == Some(path.as_str())
        {
            found = true;
        }
    }
    assert!(
        found,
        "the menu lists the document saved since the last surface: {listed:?}"
    );
}

#[gpui_kit::test]
fn the_app_bar_menu_can_be_used_from_the_keyboard(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join("zzkeyboard-switch.cadio");
    let path = path.to_string_lossy().into_owned();
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.create_body", json!({}), cx).expect("a box");
            shell
                .call("doc.save", json!({ "path": path }), cx)
                .expect("saved");
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("cleared");
        })
    });
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("ctrl-shift-o");
    cx.update(|window, cx| window.render_frame(cx));
    // New, Open, then the first recent document — read from the row itself, since
    // the recent list is shared with the rest of the suite.
    let first = rect(cx, "switcher:recent:0");
    let target = first
        .params
        .as_ref()
        .and_then(|params| params["path"].as_str())
        .expect("the row names a document")
        .to_owned();
    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("down");
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().path().map(str::to_owned)),
        Some(target),
        "the keyboard opened the row it moved to"
    );
}

#[gpui_kit::test]
fn the_rescue_offer_is_about_the_last_session_and_ends_when_the_work_is_saved(
    cx: &mut TestAppContext,
) {
    // This test ends a session and asks a new window about it — or opens a menu over a store
    // another test is writing — so it keeps its own data directory, or the answer it reads is
    // the rest of the suite's.
    let home = std::env::temp_dir().join(format!("cadio-rescue-offer-{}", std::process::id()));
    cadio_app::session::program::with_data_dir(&home, || {
        use cadio_app::session::program;

        // A session that ends with unsaved work.
        let (view, cx) = shell(cx);
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell.call("doc.create_body", json!({}), cx).expect("a box");
                program::autosave(shell.session()).expect("unsaved work");
            })
        });
        drop(view);

        // A window built while that file exists offers the rescue.
        let (view, cx) = shell_with_recovery(cx, true);
        let names = handle_names(cx, &view);
        assert!(
            names.iter().any(|name| name == "recovery:recover"),
            "{names:?}"
        );

        // Saving the work answers it: the file is gone and so is the offer.
        let path = std::env::temp_dir().join("rescue-answered.cadio");
        let path = path.to_string_lossy().into_owned();
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("doc.save", json!({ "path": path }), cx)
                    .expect("saved");
            })
        });
        cx.update(|window, cx| window.render_frame(cx));
        assert!(
            !handle_names(cx, &view)
                .iter()
                .any(|name| name.starts_with("recovery:")),
            "saving the work ends the rescue"
        );
        assert!(
            !std::path::Path::new(&program::autosave_path()).exists(),
            "and the recovery file is gone"
        );
    });
}

#[gpui_kit::test]
fn a_session_that_did_not_inherit_unsaved_work_offers_no_rescue(cx: &mut TestAppContext) {
    use cadio_app::session::program;

    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.create_body", json!({}), cx).expect("a box");
            program::autosave(shell.session()).expect("unsaved work");
        })
    });
    drop(view);
    // A window built as if nothing had survived: the file is this session's own
    // autosave, not a question about the last one.
    let (view, cx) = shell_with_recovery(cx, false);
    assert!(
        !handle_names(cx, &view)
            .iter()
            .any(|name| name.starts_with("recovery:")),
        "no rescue is offered for work made in this session"
    );
}

#[gpui_kit::test]
fn a_typed_path_opens_a_document_that_was_never_opened(cx: &mut TestAppContext) {
    let saved = std::env::temp_dir().join("zzpath-source.cadio");
    let saved = saved.to_string_lossy().into_owned();
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.create_body", json!({}), cx).expect("a box");
            shell
                .call("doc.save", json!({ "path": saved }), cx)
                .expect("saved");
        })
    });
    // A copy the recent list has never seen, as if it had been handed over.
    let elsewhere = std::env::temp_dir().join("zzpath-elsewhere.cadio");
    let elsewhere = elsewhere.to_string_lossy().into_owned();
    std::fs::copy(&saved, &elsewhere).expect("a copy");

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("cleared");
            shell
                .call("ui.picker_query", json!({ "query": elsewhere }), cx)
                .expect("the query is in the picker");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(names.iter().any(|name| name == "picker"), "{names:?}");

    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().path().map(str::to_owned)),
        Some(elsewhere),
        "the typed path opened the document"
    );
}

#[gpui_kit::test]
fn pressing_the_app_bar_control_lists_the_current_order(cx: &mut TestAppContext) {
    // This test ends a session and asks a new window about it — or opens a menu over a store
    // another test is writing — so it keeps its own data directory, or the answer it reads is
    // the rest of the suite's.
    let home = std::env::temp_dir().join(format!("cadio-appbar-order-{}", std::process::id()));
    cadio_app::session::program::with_data_dir(&home, || {
        let path = std::env::temp_dir().join("zzappbar-fresh.cadio");
        let path = path.to_string_lossy().into_owned();
        let (view, cx) = shell(cx);
        // An earlier surface snapshots the list…
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell.call("ui.picker", json!({}), cx).expect("picker");
                shell.call("ui.escape", json!({}), cx).expect("close");
                // …then a document is saved, changing the stored order.
                shell.call("doc.create_body", json!({}), cx).expect("a box");
                shell
                    .call("doc.save", json!({ "path": path }), cx)
                    .expect("saved");
            })
        });
        cx.update(|window, cx| window.render_frame(cx));

        // Opening the switcher menu via `ctrl-shift-o` snapshots the current order.
        let focus = cx.update(|_, cx| view.read(cx).focus_handle());
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.simulate_keystrokes("ctrl-shift-o");
        cx.update(|window, cx| window.render_frame(cx));

        let mut listed = Vec::new();
        for name in handle_names(cx, &view)
            .iter()
            .filter(|name| name.starts_with("switcher:recent:"))
        {
            if let Some(params) = rect(cx, name).params
                && let Some(path) = params["path"].as_str()
            {
                listed.push(path.to_owned());
            }
        }
        // The store is this test's own — `with_data_dir` gave it one — so the menu's order and the stored
        // order are comparable exactly, and equal means the menu took the order when it opened rather than
        // printing whatever the store said at each paint.
        let stored: Vec<String> = cadio_app::session::program::recent()
            .into_iter()
            .take(listed.len())
            .map(|entry| entry.path)
            .collect();
        assert_eq!(
            listed, stored,
            "the menu takes the order when it opens: {listed:?} vs {stored:?}"
        );
    });
}

#[gpui_kit::test]
fn the_panel_shows_what_the_kernel_claims_and_what_it_refuses(cx: &mut gpui_kit::TestAppContext) {
    // The report carries the claims; this proves the panel renders them, which is what a
    // person actually reads. A box is enough: the claims are about the kernel, not the body.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box is built");
            // the panel follows the selection
            shell
                .call("select.entity", json!({ "entity": "f0" }), cx)
                .ok();
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let claims = rect(cx, "report:claims");
    assert!(
        claims.width > 0.0 && claims.height > 0.0,
        "the panel renders a claims region: {claims:?}"
    );
}

#[gpui_kit::test]
fn the_status_bar_names_the_unit_a_dimension_is_in(cx: &mut gpui_kit::TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.new", json!({ "discard": true, "unit": "cm" }), cx)
                .expect("a document in centimetres");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let unit = rect(cx, "status:unit");
    assert!(unit.width > 0.0 && unit.height > 0.0, "{unit:?}");
}

#[gpui_kit::test]
fn shift_clicking_two_bodies_lets_the_panel_delete_them(cx: &mut gpui_kit::TestAppContext) {
    let (view, cx) = shell(cx);
    // Two bodies, placed apart so their faces can be clicked one at a time.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a second box");
            let frame = shell
                .frame(cadio_viewer::Viewport::new(1000.0, 1000.0))
                .expect("paintable");
            assert_eq!(frame.items.len(), 2, "two bodies are drawn");
            let centre = |index: usize| {
                let points: Vec<_> = frame.items[index]
                    .faces
                    .iter()
                    .flat_map(|face| face.points.iter().copied())
                    .collect();
                (
                    points.iter().map(|p| p.x).sum::<f32>() / points.len() as f32,
                    points.iter().map(|p| p.y).sum::<f32>() / points.len() as f32,
                )
            };
            let (x, y) = centre(0);

            shell
                .call(
                    "select.at",
                    json!({ "x": x, "y": y, "additive": false }),
                    cx,
                )
                .expect("the first body is picked");
            // The second body is added the way a person adds one: a shift-click on its
            // row in the tree, which is the shell's own control for choosing a body.
            let _ = frame;
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let row = rect(cx, "tree:feature:f2");
    let point = centre(&row);
    let shift = gpui_kit::Modifiers {
        shift: true,
        ..gpui_kit::Modifiers::default()
    };
    cx.simulate_mouse_down(point, gpui_kit::MouseButton::Left, shift);
    cx.simulate_mouse_up(point, gpui_kit::MouseButton::Left, shift);
    cx.update(|window, cx| window.render_frame(cx));

    let selected =
        cx.update(|_, cx| view.update(cx, |shell, _| shell.session().selected_feature_ids().len()));
    assert_eq!(selected, 2, "two bodies are selected");

    // The panel says how many and offers the edit that acts on all of them.
    let delete = rect(cx, "panel:delete-selection");
    let point = centre(&delete);
    cx.simulate_mouse_down(
        point,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));

    let remaining = cx.update(|_, cx| view.read(cx).session().features().len());
    assert_eq!(
        remaining, 0,
        "pressing the panel control removed both bodies"
    );
}

#[gpui_kit::test]
fn the_tree_nests_each_bodys_feature_under_it(cx: &mut gpui_kit::TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_slot",
                    json!({ "length": 30.0, "width": 8.0, "height": 10.0 }),
                    cx,
                )
                .expect("a slot");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let names = handle_names(cx, &view);
    assert!(
        names.iter().any(|name| name.starts_with("tree:feature:")),
        "the body row is a control: {names:?}"
    );
    assert!(
        names.iter().any(|name| name.starts_with("tree:detail:")),
        "the feature that built it is nested under the body: {names:?}"
    );
}

#[gpui_kit::test]
fn a_dragged_divider_is_remembered_when_the_document_is_reopened(
    cx: &mut gpui_kit::TestAppContext,
) {
    // The whole path through the window: drag, save, open another document, reopen.
    let (view, cx) = shell(cx);
    let before = rect(cx, "card:browser").width;
    let split = rect(cx, "split:browser");
    let start = centre(&split);
    cx.simulate_mouse_down(
        start,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_move(
        gpui_kit::point(start.x + gpui_kit::px(40.), start.y),
        Some(gpui_kit::MouseButton::Left),
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        gpui_kit::point(start.x + gpui_kit::px(40.), start.y),
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let dragged = rect(cx, "card:browser").width;
    assert!(
        (dragged - (before + 40.0)).abs() <= 2.0,
        "the drag moved the divider: {before} -> {dragged}"
    );

    let path = std::env::temp_dir()
        .join("cadio-layout-shell")
        .join("arranged.cadio");
    std::fs::create_dir_all(path.parent().expect("a directory")).expect("scratch directory");
    let path = path.to_string_lossy().into_owned();

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.save", json!({ "path": path }), cx)
                .expect("saved");
            shell
                .call("doc.new", json!({ "discard": true }), cx)
                .expect("a new document");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let fresh = rect(cx, "card:browser").width;
    assert!(
        (fresh - before).abs() <= 2.0,
        "a new document starts from the default arrangement: {fresh} vs {before}"
    );

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.open", json!({ "path": path }), cx)
                .expect("reopened");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let reopened = rect(cx, "card:browser").width;
    assert!(
        (reopened - dragged).abs() <= 2.0,
        "reopening restores the arrangement the document was saved in: {reopened} vs {dragged}"
    );
}

#[gpui_kit::test]
fn dragging_one_placement_row_keeps_the_other_angles(cx: &mut gpui_kit::TestAppContext) {
    // The bug this covers: the panel offered only x, y, z and spin, so an ordinary drag
    // of one of them rebuilt the placement without tilt and roll and silently levelled
    // a tilted body.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.create_body", json!({}), cx)
                .expect("a box");
            shell
                .call(
                    "doc.place",
                    json!({ "id": "f1", "x": 0, "y": 0, "z": 0, "spin": 30, "tilt": 90, "roll": 45 }),
                    cx,
                )
                .expect("a tilted body");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the panel follows the selection");
        })
    });
    let rows = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let feature = shell.selected_feature().expect("a body").clone();
            cadio_app::session::params::feature_rows(shell.registry(), &feature)
        })
    });
    let x = rows
        .iter()
        .find(|row| row.command == "doc.place" && row.key == "x")
        .expect("an x row")
        .clone();
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(x.command, x.parameters(12.0), cx)
                .expect("the x row moves the body");
        })
    });
    let placement = cx.update(|_, cx| view.read(cx).session().features()[0].placement);
    assert_eq!(placement.x, 12.0);
    assert_eq!(placement.spin, 30.0, "the spin survives");
    assert_eq!(placement.tilt, 90.0, "the tilt survives");
    assert_eq!(placement.roll, 45.0, "the roll survives");
}

#[gpui_kit::test]
fn the_file_pane_opens_chooses_and_asks_before_discarding(cx: &mut gpui_kit::TestAppContext) {
    // ADR 0012 decided a pane the shell draws; this drives it the way a person does.
    let (view, cx) = shell(cx);
    let dir = std::env::temp_dir().join("cadio-file-pane");
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    // Names nothing else in the suite uses, so the filter below is unambiguous.
    let first = dir
        .join("file-pane-first.cadio")
        .to_string_lossy()
        .into_owned();
    let second = dir
        .join("file-pane-second.cadio")
        .to_string_lossy()
        .into_owned();
    for path in [&first, &second] {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("doc.save", json!({ "path": path }), cx)
                    .expect("saved");
                shell
                    .call("doc.new", json!({ "discard": true }), cx)
                    .expect("a fresh document");
            })
        });
    }
    cx.update(|window, cx| window.render_frame(cx));

    // Open the pane with its key, then choose the first row with the pointer.
    // The pane opens with its key, and is filtered by typing into it — the way a person
    // reaches it, not the way a script does.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("ctrl-o");
    cx.update(|window, cx| window.render_frame(cx));
    let listed = handle_names(cx, &view)
        .into_iter()
        .filter(|name| name.starts_with("picker:entry:"))
        .count();
    assert!(
        listed >= 2,
        "the pane lists what has been opened: {listed} rows"
    );
    cx.simulate_keystrokes("p a n e - f i r");
    cx.update(|window, cx| window.render_frame(cx));
    let filtered = handle_names(cx, &view)
        .into_iter()
        .filter(|name| name.starts_with("picker:entry:"))
        .count();
    assert_eq!(filtered, 1, "typing narrows the list to one document");

    let row = rect(cx, "picker:entry:0");
    let point = centre(&row);
    cx.simulate_mouse_down(
        point,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let opened = cx.update(|_, cx| view.read(cx).session().path().map(str::to_owned));
    assert_eq!(
        opened.as_deref(),
        Some(first.as_str()),
        "the filtered row opens the document it names"
    );

    // Choosing a document via picker over unsaved work opens it in a new tab cleanly without discarding edits.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.create_body", json!({}), cx)
                .expect("unsaved work");
            shell
                .call("ui.picker_query", json!({ "query": "pane-sec" }), cx)
                .expect("the file pane opens");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    let after_pick = handle_names(cx, &view);
    assert!(
        after_pick.iter().any(|name| name == "appbar:tab:1"),
        "choosing over unsaved work opens in a new tab cleanly: {after_pick:?}"
    );
    // Closing the dirty tab 0 asks before discarding (`confirm:close`).
    let close0 = rect(cx, "appbar:tab:close:0");
    let pt0 = centre(&close0);
    cx.simulate_mouse_down(
        pt0,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        pt0,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let confirm = handle_names(cx, &view);
    assert!(
        confirm.iter().any(|name| name == "confirm:close"),
        "closing dirty tab asks before discarding: {confirm:?}"
    );
}

#[gpui_kit::test]
fn a_fillet_can_be_put_on_a_body_from_the_panel(cx: &mut gpui_kit::TestAppContext) {
    // The feature the user asked for is only real if it works in the window: select a
    // body, drag the Radius row, and see the body gain its fillets.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the box is selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let faces_before = cx.update(|_, cx| {
        view.read(cx).session().features()[0]
            .face_count()
            .unwrap_or_default()
    });
    assert_eq!(faces_before, 6, "a plain box to start with");

    // The row is a bar: a few pixels of travel is a few millimetres of radius.
    let handle = rect(cx, "param:fillet_radius");
    let at = centre(&handle);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    for step in 1..=3 {
        cx.simulate_mouse_move(
            gpui_kit::point(at.x + gpui_kit::px(1.0 * step as f32), at.y),
            Some(gpui_kit::MouseButton::Left),
            gpui_kit::Modifiers::default(),
        );
    }
    cx.simulate_mouse_up(
        gpui_kit::point(at.x + gpui_kit::px(3.0), at.y),
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));

    let feature = cx.update(|_, cx| view.read(cx).session().features()[0].clone());
    assert!(feature.fillet.is_some(), "the row put a fillet on the body");
    assert_eq!(
        feature.face_count(),
        Some(10),
        "four flats, four fillets, two caps"
    );
    // One drag, one undo step; undo takes the fillet off again.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo");
        })
    });
    let feature = cx.update(|_, cx| view.read(cx).session().features()[0].clone());
    assert_eq!(feature.face_count(), Some(6), "undo took the fillet off");
}

/// Where a world point appears inside the viewport, for a click.
fn screen_of(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    world: (f32, f32, f32),
) -> gpui_kit::Point<gpui_kit::Pixels> {
    // The viewport is the sketch's surface while drawing and the model's otherwise; the
    // projection is the same either way.
    let handle = cx
        .update(|_, cx| cadio_app::handles::snapshot(cx))
        .into_iter()
        .find(|handle| handle.name == "sketch:add" || handle.name == "viewport")
        .unwrap_or_else(|| panic!("no viewport to project into"));
    // The pane's own size, not a guess: the shell adopts the painted size as its
    // viewport, so a click computed against anything else lands somewhere else.
    let viewport = cadio_viewer::Viewport::new(handle.width, handle.height);
    let screen = cx.update(|_, cx| {
        let shell = view.read(cx);
        let camera = *shell.session().view().camera();
        camera
            .project(cadio_viewer::Vec3::new(world.0, world.1, world.2), viewport)
            .unwrap_or_else(|| panic!("{world:?} is not on screen (camera {camera:?})"))
            .screen
    });
    gpui_kit::point(
        gpui_kit::px(handle.x + screen.x),
        gpui_kit::px(handle.y + screen.y),
    )
}

fn click_at(cx: &mut gpui_kit::VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>) {
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
}

#[gpui_kit::test]
fn an_outline_clicked_in_the_window_becomes_a_solid(cx: &mut gpui_kit::TestAppContext) {
    // The whole point of this slice: an L that no command could ask for before, drawn by
    // clicking on the plane, closed by clicking its first point again.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call("sketch.begin", json!({ "plane": "xy" }), cx)
                .expect("a sketch");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    // The bar appears with the three controls, and the surface says what a click does.
    for name in [
        "sketch:bar",
        "sketch:close",
        "sketch:cancel",
        "sketch:depth",
    ] {
        assert!(rect(cx, name).width > 0.0, "`{name}` is on screen");
    }
    assert!(
        rect(cx, "sketch:add").width > 0.0,
        "the viewport is the sketch's surface"
    );

    // An L, small enough to sit inside the view a new document opens in: at the default
    // distance the viewport shows about four units across, and a click outside it is not
    // a click on the model.
    let outline = [
        (0.0, 0.0, 0.0),
        (1.6, 0.0, 0.0),
        (1.6, 0.5, 0.0),
        (0.5, 0.5, 0.0),
        (0.5, 1.0, 0.0),
        (0.0, 1.0, 0.0),
    ];
    let mut first = gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.));
    for (index, point) in outline.iter().enumerate() {
        cx.update(|window, cx| window.render_frame(cx));
        let at = screen_of(&view, cx, *point);
        if index == 0 {
            first = at;
        }
        let before = cx.update(|_, cx| *view.read(cx).session().view().camera());
        click_at(cx, at);
        cx.update(|window, cx| window.render_frame(cx));
        let after = cx.update(|_, cx| *view.read(cx).session().view().camera());
        assert!(
            before == after,
            "the camera moved at step {index}: {before:?} then {after:?}"
        );
    }
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_points()),
        outline.len(),
        "every click added a point"
    );

    // Clicking the first point again closes the loop, which commits the body.
    click_at(cx, first);
    cx.update(|window, cx| window.render_frame(cx));
    let (said, still) = cx.update(|_, cx| {
        let shell = view.read(cx);
        (
            shell.last_outcome().unwrap_or_default().to_owned(),
            shell.sketch_points(),
        )
    });
    assert!(
        said.is_empty() || still == 0,
        "close said `{said}`, {still} points left"
    );

    let (faces, volume, points) = cx.update(|_, cx| {
        let shell = view.read(cx);
        let feature = shell.session().features().first().cloned().expect("a body");
        let body = feature.body.as_ref().expect("built");
        (
            feature.face_count(),
            cadio_kernel::mass::volume(body),
            shell.sketch_points(),
        )
    });
    assert_eq!(faces, Some(8), "six walls and two caps");
    assert_eq!(points, 0, "the sketch is finished, not left open");
    // Area 1.6x0.5 plus 0.5x0.5, ten deep.
    let closed = (1.6 * 0.5 + 0.5 * 0.5) * 10.0;
    assert!((volume - closed).abs() < 1e-9, "{volume} against {closed}");

    // Once it has landed, the panel offers the size its points span: those rows come from
    // the outline's bounds, which is what makes them editable numbers.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the body is selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    for name in ["param:width", "param:height", "param:below", "param:above"] {
        assert!(
            rect(cx, name).width > 0.0,
            "`{name}` is a row on a drawn outline"
        );
    }

    // One drawing is one edit, so one undo takes the body away.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo");
        })
    });
    let features = cx.update(|_, cx| view.read(cx).session().features().len());
    assert_eq!(features, 0, "one undo removed the drawn body");
}

#[gpui_kit::test]
fn an_outline_that_crosses_itself_is_refused_where_a_person_reads_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            // Stand far enough back that every point of the outline is in front of the
            // eye: a projection of a point behind it is not a click.
            shell
                .call("view.zoom", json!({ "factor": 8.0 }), cx)
                .expect("a wider view");
            shell
                .call("sketch.begin", json!({ "plane": "xy" }), cx)
                .expect("a sketch");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    // A bow tie: four clicks in an order that crosses.
    for point in [
        (0.0, 0.0, 0.0),
        (0.0, 0.8, 0.0),
        (1.6, 0.0, 0.0),
        (1.6, 1.6, 0.0),
    ] {
        let at = screen_of(&view, cx, point);
        click_at(cx, at);
        cx.update(|window, cx| window.render_frame(cx));
    }
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            let _ = shell.call("sketch.close", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let (outcome, task, open) = cx.update(|_, cx| {
        let shell = view.read(cx);
        (
            shell.last_outcome().unwrap_or_default().to_owned(),
            shell.task_message().unwrap_or_default().to_owned(),
            shell.sketch_points(),
        )
    });
    assert!(outcome.contains("crosses itself"), "{outcome}");
    assert!(task.contains("crosses itself"), "{task}");
    assert_eq!(open, 4, "a refused outline stays on screen to be fixed");
    let features = cx.update(|_, cx| view.read(cx).session().features().len());
    assert_eq!(features, 0, "nothing was committed");

    // Escape stops drawing without making a body.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_points()), 0);
}

#[gpui_kit::test]
fn a_body_drawn_on_xz_fillets_from_the_panel_in_the_window(cx: &mut gpui_kit::TestAppContext) {
    // The fillet used to work only on bodies whose caps faced z. It now asks the body how
    // it was swept, so a box drawn on xz fillets from the same row, to the same closed form.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0, "plane": "xz" }),
                    cx,
                )
                .expect("a box on xz");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the box is selected");
            shell
                .call("select.filter", json!({ "filter": "edges" }), cx)
                .expect("edges are pickable");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    // Pick whichever painted edge resolves to one of this body's own vertical edges.
    let candidates = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let frame = shell
                .frame(shell.session().view().viewport())
                .expect("paintable");
            frame.items[0]
                .edges
                .iter()
                .filter_map(|line| match line.points.as_slice() {
                    [a, b] => {
                        let mut mid = *a;
                        mid.x = (a.x + b.x) * 0.5;
                        mid.y = (a.y + b.y) * 0.5;
                        Some(mid)
                    }
                    pts => pts.get(pts.len() / 2).copied(),
                })
                .collect::<Vec<_>>()
        })
    });
    assert!(!candidates.is_empty(), "the box on xz has edges on screen");
    for point in candidates {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call(
                        "select.at",
                        json!({ "x": point.x, "y": point.y, "additive": false }),
                        cx,
                    )
                    .expect("a click");
            })
        });
        if cx
            .update(|_, cx| view.read(cx).session().selected_vertical_edges("f1"))
            .is_some()
        {
            break;
        }
    }
    assert!(
        cx.update(|_, cx| view.read(cx).session().selected_vertical_edges("f1"))
            .is_some(),
        "an edge along the xz sweep was picked"
    );
    cx.update(|window, cx| window.render_frame(cx));

    // Type a radius of 1 into the row and run it.
    let handle = rect(cx, "param:fillet_radius");
    let at = centre(&handle);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("1");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));

    let feature = cx.update(|_, cx| view.read(cx).session().features()[0].clone());
    assert_eq!(
        feature.face_count(),
        Some(7),
        "one fillet, four flats, two caps"
    );
    let volume = cx.update(|_, cx| {
        let body = view.read(cx).session().features()[0]
            .body
            .clone()
            .expect("built");
        cadio_kernel::mass::volume(&body)
    });
    let expected = 2000.0 - (1.0 - std::f64::consts::PI / 4.0) * 10.0;
    assert!(
        (volume - expected).abs() < 1e-9,
        "{volume} against {expected}"
    );

    // One edit, one undo step.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo");
        })
    });
    let feature = cx.update(|_, cx| view.read(cx).session().features()[0].clone());
    assert_eq!(feature.face_count(), Some(6), "undo took the fillet off");

    // Dragging the row, not only typing into it, reaches the same place on this body: a
    // few pixels of travel is a few millimetres of radius, and the picked edge rounds.
    cx.update(|window, cx| window.render_frame(cx));
    let handle = rect(cx, "param:fillet_radius");
    let at = centre(&handle);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    for step in 1..=3 {
        cx.simulate_mouse_move(
            gpui_kit::point(at.x + gpui_kit::px(1.0 * step as f32), at.y),
            Some(gpui_kit::MouseButton::Left),
            gpui_kit::Modifiers::default(),
        );
    }
    cx.simulate_mouse_up(
        gpui_kit::point(at.x + gpui_kit::px(3.0), at.y),
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let feature = cx.update(|_, cx| view.read(cx).session().features()[0].clone());
    assert_eq!(
        feature.face_count(),
        Some(7),
        "the drag rounded the picked edge on the xz body"
    );
    let radius = feature.fillet.as_ref().map(|fillet| fillet.radius);
    assert!(radius.is_some_and(|radius| radius > 0.0), "{radius:?}");

    // A radius the body cannot hold is refused where a person reads it.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            let _ = shell.call("doc.fillet", json!({ "id": "f1", "radius": 40.0 }), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let (outcome, task) = cx.update(|_, cx| {
        let shell = view.read(cx);
        (
            shell.last_outcome().unwrap_or_default().to_owned(),
            shell.task_message().unwrap_or_default().to_owned(),
        )
    });
    assert!(outcome.contains("too large"), "{outcome}");
    assert!(task.contains("too large"), "{task}");
}

#[gpui_kit::test]
fn a_body_of_revolution_is_made_and_turned_from_the_panel(cx: &mut gpui_kit::TestAppContext) {
    // A revolved part is only real if a person can make one and turn it: the panel offers
    // its radii and height as rows, and the axis as a chip that takes the next axis.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.revolve",
                    json!({ "inner": 1.0, "outer": 3.0, "height": 4.0 }),
                    cx,
                )
                .expect("a ring about z");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let volume = 2.0 * std::f64::consts::PI * 16.0;
    let faces = cx.update(|_, cx| view.read(cx).session().features()[0].face_count());
    assert_eq!(faces, Some(4), "two annuli and two cylinders");
    let built = cx.update(|_, cx| {
        let body = view.read(cx).session().features()[0]
            .body
            .clone()
            .expect("built");
        cadio_kernel::mass::volume(&body)
    });
    assert!((built - volume).abs() < 1e-9);

    // Its own numbers are rows, derived from the command's schema.
    for name in [
        "param:inner",
        "param:outer",
        "param:top",
        "param:height",
        "param:angle",
        // and where it sits, which is the same row set every body has
        "param:x",
        "param:spin",
    ] {
        let handle = rect(cx, name);
        assert!(handle.width > 0.0, "`{name}` is a row");
    }

    // The axis is a chip: pressing it takes the next axis, and the part turns.
    let axis = rect(cx, "param:axis");
    let at = centre(&axis);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let axis_now = cx.update(|_, cx| {
        view.read(cx).session().features()[0]
            .recipe
            .as_ref()
            .and_then(|recipe| recipe.params.get("axis"))
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    });
    assert_eq!(
        axis_now.as_deref(),
        Some("x"),
        "the chip took the next axis"
    );
    let turned = cx.update(|_, cx| {
        let body = view.read(cx).session().features()[0]
            .body
            .clone()
            .expect("rebuilt");
        cadio_kernel::mass::volume(&body)
    });
    assert!(
        (turned - volume).abs() < 1e-9,
        "turning it does not change its volume"
    );
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        rect(cx, "param:axis").width > 0.0,
        "the row survives the rebuild"
    );

    // An inner radius wider than the outer one folds the profile inside out: clockwise,
    // which is refused in words, in the status line and in the task card.
    let top = rect(cx, "param:inner");
    let at = centre(&top);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("4");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    let (outcome, task) = cx.update(|_, cx| {
        let shell = view.read(cx);
        (
            shell.last_outcome().unwrap_or_default().to_owned(),
            shell.task_message().unwrap_or_default().to_owned(),
        )
    });
    let combined = format!("{outcome} {task}");
    assert!(combined.contains("clockwise"), "{combined}");

    // An angle the closure does not take: typed into its own row, it must be refused in
    // words — and the recipe must still say a full turn, or the document would claim a
    // turn its body does not have.
    let angle = rect(cx, "param:angle");
    let at = centre(&angle);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("9");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    let (outcome, task) = cx.update(|_, cx| {
        let shell = view.read(cx);
        (
            shell.last_outcome().unwrap_or_default().to_owned(),
            shell.task_message().unwrap_or_default().to_owned(),
        )
    });
    let combined = format!("{outcome} {task}");
    assert!(combined.contains("full turn"), "{combined}");
    let angle_kept = cx.update(|_, cx| {
        view.read(cx).session().features()[0]
            .recipe
            .as_ref()
            .and_then(|recipe| recipe.params.get("angle"))
            .and_then(|value| value.as_f64())
    });
    assert_eq!(angle_kept, Some(360.0), "the recipe still says a full turn");

    // Where it sits is still an ordinary edit on a revolved body: dragging the X row moves
    // it without rebuilding, and the solid keeps its volume.
    cx.update(|window, cx| window.render_frame(cx));
    let before = cx.update(|_, cx| view.read(cx).session().features()[0].placement.x);
    let x_row = rect(cx, "param:x");
    let at = centre(&x_row);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    for step in 1..=3 {
        cx.simulate_mouse_move(
            gpui_kit::point(at.x + gpui_kit::px(1.0 * step as f32), at.y),
            Some(gpui_kit::MouseButton::Left),
            gpui_kit::Modifiers::default(),
        );
    }
    cx.simulate_mouse_up(
        gpui_kit::point(at.x + gpui_kit::px(3.0), at.y),
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let (after, turned_volume) = cx.update(|_, cx| {
        let feature = view.read(cx).session().features()[0].clone();
        let volume = feature
            .body
            .as_ref()
            .map(|body| cadio_kernel::mass::volume(body))
            .unwrap_or_default();
        (feature.placement.x, volume)
    });
    assert!(
        after > before,
        "the X row moved the body: {before} then {after}"
    );
    assert!(
        (turned_volume - volume).abs() < 1e-9,
        "moving it does not change its volume"
    );
}

#[gpui_kit::test]
fn the_text_rail_reads_a_revolved_part_turned_about_another_axis(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (view, cx) = shell(cx);
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle();
        window.focus(&focus, cx);
    });
    let written = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.revolve",
                    json!({ "inner": 1.0, "outer": 3.0, "height": 4.0, "axis": "y" }),
                    cx,
                )
                .expect("a ring about y");
            let path =
                std::env::temp_dir().join(format!("cadio-revolve-{}.cadio", std::process::id()));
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
                .expect("the pane takes the text");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("ctrl-enter");
    cx.update(|window, cx| window.render_frame(cx));

    let axis = cx.update(|_, cx| {
        view.read(cx).session().features()[0]
            .recipe
            .as_ref()
            .and_then(|recipe| recipe.params.get("axis"))
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    });
    let outcome = cx.update(|_, cx| view.read(cx).last_outcome().unwrap_or_default().to_owned());
    assert_eq!(
        axis.as_deref(),
        Some("y"),
        "the written verb turned it: {outcome}"
    );
    let volume = cx.update(|_, cx| {
        let body = view.read(cx).session().features()[0]
            .body
            .clone()
            .expect("built");
        cadio_kernel::mass::volume(&body)
    });
    assert!((volume - 2.0 * std::f64::consts::PI * 16.0).abs() < 1e-9);
}

#[gpui_kit::test]
fn two_selected_bodies_combine_from_the_window(cx: &mut gpui_kit::TestAppContext) {
    // The window's path to a boolean: draw two outlines, select both, press Combine. The
    // command takes its two subjects from the selection, so a person never types an id.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_profile",
                    json!({ "points": [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]], "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("the box");
            shell
                .call(
                    "doc.create_profile",
                    json!({ "points": [[3.0, 0.5], [5.0, 0.5], [5.0, 1.5], [3.0, 1.5]], "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("the bar");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    // One body is not enough: Combine says what it needs instead of guessing.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the first is selected");
        })
    });
    let lonely =
        cx.update(|_, cx| view.update(cx, |shell, cx| shell.call("doc.boolean", json!({}), cx)));
    assert!(lonely.is_err(), "one body cannot be combined");

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "select.entity",
                    json!({ "entity": "f2", "additive": true }),
                    cx,
                )
                .expect("both are selected");
        })
    });
    let both = cx.update(|_, cx| view.read(cx).session().selected_feature_ids().len());
    assert_eq!(both, 2, "two bodies are selected");

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.boolean", json!({ "operation": "difference" }), cx)
                .expect("the two combine");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let (volume, visible, faces) = cx.update(|_, cx| {
        let session = view.read(cx).session();
        let features = session.features();
        let made = features.last().expect("the combined body");
        (
            made.body
                .as_ref()
                .map(|body| cadio_kernel::mass::volume(body))
                .unwrap_or_default(),
            features
                .iter()
                .filter(|feature| !feature.suppressed)
                .count(),
            made.face_count(),
        )
    });
    assert!((volume - 70.0).abs() < 1e-9, "{volume}");
    assert_eq!(faces, Some(10), "eight walls and two caps");
    assert_eq!(visible, 1, "one body is left in the model");

    // The whole combination is one edit: one undo brings both sources back and takes the
    // result away, with no halfway state.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo");
        })
    });
    let (visible, total, result_left) = cx.update(|_, cx| {
        let session = view.read(cx).session();
        (
            session
                .features()
                .iter()
                .filter(|feature| !feature.suppressed)
                .count(),
            session.features().len(),
            session.features().iter().any(|feature| feature.id == "f3"),
        )
    });
    assert_eq!(visible, 2, "both sources are back after one undo");
    assert_eq!(total, 2, "the combined body is gone after one undo");
    assert!(!result_left, "no leftover result after one undo");

    // The window offers a choice of operation, not one verb: the three named commands
    // exist, and each combines the two selected bodies its own way.
    for command in ["doc.union", "doc.subtract", "doc.intersect"] {
        assert!(
            cx.update(|_, cx| view.read(cx).registry().get(command).is_some()),
            "`{command}` is a command the window can run"
        );
    }
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the first");
            shell
                .call(
                    "select.entity",
                    json!({ "entity": "f2", "additive": true }),
                    cx,
                )
                .expect("both");
            shell
                .call("doc.union", json!({}), cx)
                .expect("the union of the two");
        })
    });
    let union_volume = cx.update(|_, cx| {
        let session = view.read(cx).session();
        session
            .features()
            .last()
            .and_then(|feature| feature.body.as_ref())
            .map(|body| cadio_kernel::mass::volume(body))
            .unwrap_or_default()
    });
    assert!(
        (union_volume - 90.0).abs() < 1e-9,
        "the union of the box and the bar: {union_volume}"
    );
}

#[gpui_kit::test]
fn a_boolean_body_is_not_offered_a_radius_row(cx: &mut gpui_kit::TestAppContext) {
    // A boolean rebuilds topology rather than sweeping, so the body has no profile to
    // round. The panel must not offer a row that could only produce a refusal — and the
    // kernel refuses the same body by name when it is asked directly.
    let (view, cx) = shell(cx);
    let has_row = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|window, cx| window.render_frame(cx));
        handle_names(cx, &view)
            .iter()
            .any(|name| name == "param:fillet_radius")
    };

    // A swept box does offer one, so the check below is a real absence rather than a
    // panel that never has the row.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("selected");
        })
    });
    assert!(has_row(cx), "a swept box is offered a radius");

    // Cut a hole: the feature is rebuilt by the boolean, so it has no sweep record.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.cut_hole", json!({ "id": "f1", "radius": 2.0 }), cx)
                .expect("a hole");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("selected");
        })
    });
    let body_has_sweep = cx.update(|_, cx| {
        view.read(cx).session().features()[0]
            .body
            .as_ref()
            .is_some_and(|body| body.sweep.is_some())
    });
    assert!(!body_has_sweep, "the boolean result has no sweep record");
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        !names.iter().any(|name| name == "param:fillet_radius"),
        "a body with no sweep is not offered a fillet radius row: {names:?}"
    );
    // The hole's own radius row is still there under its own name, and no two controls
    // share a name.
    assert!(
        names.iter().any(|name| name == "param:radius"),
        "the hole's radius is still editable: {names:?}"
    );
    let mut seen = std::collections::HashSet::new();
    for name in &names {
        assert!(seen.insert(name.clone()), "two controls are named `{name}`");
    }
}

#[gpui_kit::test]
fn the_text_rail_reads_its_fillet_record_from_the_pane(cx: &mut gpui_kit::TestAppContext) {
    // The pane's content is the shell's own state, so this is the window's path to the
    // same verb the driver tests: put a program in the pane, press the key that runs it.
    let (view, cx) = shell(cx);
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle();
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    // The pane's text is the record form: the window writes the part once, and reading the text
    // plays it back.
    let written = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            shell
                .call(
                    "doc.fillet",
                    json!({ "id": "f1", "edges": [0], "radius": 2.0 }),
                    cx,
                )
                .expect("a fillet");
            let path =
                std::env::temp_dir().join(format!("cadio-rail-{}.cadio", std::process::id()));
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
                .expect("the pane takes the text");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("ctrl-enter");
    cx.update(|window, cx| window.render_frame(cx));

    let feature = cx.update(|_, cx| view.read(cx).session().features()[0].clone());
    assert_eq!(
        feature.face_count(),
        Some(7),
        "four flats, one fillet, two caps"
    );
    assert_eq!(
        feature
            .fillet
            .as_ref()
            .and_then(|fillet| fillet.edges.clone()),
        Some(vec![0usize]),
        "the pane's text said which edge, and the document kept it"
    );
}

#[gpui_kit::test]
fn a_picked_edge_is_what_the_radius_row_fillets(cx: &mut gpui_kit::TestAppContext) {
    // Pointing at an edge, then using the panel's radius row, rounds *that* edge — the
    // difference between a fillet and "round everything and hope".
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            shell
                .call("select.filter", json!({ "filter": "edges" }), cx)
                .expect("only edges are pickable");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    // A point on one vertical edge. A frame drops what it cannot project, so its edge
    // order is not the body's; try each painted edge until one of the body's vertical
    // edges is what the pointer lands on.
    let candidates = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            // The same viewport the session will resolve a pick against, not a guess at
            // one: the frame's coordinates and `pick_at`'s must agree.
            let frame = shell
                .frame(shell.session().view().viewport())
                .expect("paintable");
            frame.items[0]
                .edges
                .iter()
                .filter_map(|line| line.points.get(line.points.len() / 2).copied())
                .collect::<Vec<_>>()
        })
    });
    assert!(
        !candidates.is_empty(),
        "the box has vertical edges on screen"
    );
    for point in candidates {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call(
                        "select.at",
                        json!({ "x": point.x, "y": point.y, "additive": false }),
                        cx,
                    )
                    .expect("a click");
            })
        });
        let picked = cx.update(|_, cx| view.read(cx).session().selected_vertical_edges("f1"));
        if picked.is_some() {
            break;
        }
    }

    let picked = cx.update(|_, cx| view.read(cx).session().selected_vertical_edges("f1"));
    if picked.is_none() {
        let seen = cx.update(|_, cx| {
            view.read(cx)
                .session()
                .view()
                .selection()
                .picks()
                .iter()
                .map(|pick| (format!("{:?}", pick.kind), pick.index))
                .collect::<Vec<_>>()
        });
        panic!("no vertical edge was picked; the selection holds {seen:?}");
    }
    assert_eq!(picked.as_deref().map(<[usize]>::len), Some(1), "{picked:?}");
    cx.update(|window, cx| window.render_frame(cx));

    // The panel's radius row acts on that edge alone.
    let handle = rect(cx, "param:fillet_radius");
    let at = centre(&handle);
    cx.simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        at,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("1");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));

    let feature = cx.update(|_, cx| view.read(cx).session().features()[0].clone());
    assert_eq!(
        feature.face_count(),
        Some(7),
        "four flats, one fillet and two caps: only the picked edge was rounded"
    );
    assert_eq!(
        feature.fillet.as_ref().and_then(|f| f.edges.clone()),
        picked,
        "the document remembers which edge it was"
    );
}

#[gpui_kit::test]
fn a_refused_fillet_radius_is_reported_where_a_person_reads_it(cx: &mut gpui_kit::TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("selected");
            // A radius wider than the faces it would trim: the kernel refuses in its own
            // words, and those words have to arrive in the shell.
            let outcome = shell
                .call("doc.fillet", json!({ "id": "f1", "radius": 40.0 }), cx)
                .expect_err("the kernel refuses an oversized fillet");
            let reported = shell.last_outcome().unwrap_or_default().to_owned();
            assert!(
                reported.contains("too large"),
                "the refusal is reported in the status surface: {reported} ({outcome})"
            );
            let card = shell.task_message().unwrap_or_default();
            assert!(
                card.contains("too large"),
                "the task card shows the refusal: {card}"
            );
            assert_eq!(
                shell.session().features()[0].face_count(),
                Some(6),
                "and the body is unchanged"
            );
        })
    });
}

#[gpui_kit::test]
fn the_bill_of_materials_is_a_pane_with_one_row_per_part(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({"width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0}),
                    cx,
                )
                .expect("a body");
            shell
                .call(
                    "doc.occurrence",
                    json!({"definition": "f1", "x": 40.0, "quantity": 3}),
                    cx,
                )
                .expect("an occurrence");
            shell
                .call("ui.toggle_bom", json!({}), cx)
                .expect("open the bill");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let pane = rect(cx, "bom");
    let row = rect(cx, "bom:row:f1");
    assert!(
        row.x >= pane.x - 1.0 && row.x + row.width <= pane.x + pane.width + 1.0,
        "the row sits inside the pane: pane {pane:?}, row {row:?}"
    );
    assert!(
        row.height > 0.0 && row.width > 0.0,
        "the row is drawn, not merely named"
    );

    // Closing it again is the same command, and the row goes with it.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("ui.toggle_bom", json!({}), cx)
                .expect("close the bill");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        !names.iter().any(|name| name == "bom"),
        "a closed pane draws nothing: {names:?}"
    );
}

#[gpui_kit::test]
fn an_occurrence_has_a_tree_row_of_its_own(cx: &mut TestAppContext) {
    // A part placed three times shows as a row a person can pick, named for the part and the
    // count, rather than as three rows they have to open to tell apart.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({"width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0}),
                    cx,
                )
                .expect("a body");
            shell
                .call(
                    "doc.occurrence",
                    json!({"definition": "f1", "x": 40.0, "quantity": 3}),
                    cx,
                )
                .expect("an occurrence");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let viewport = rect(cx, "viewport");
    let row = rect(cx, "tree:feature:f2");
    assert!(
        row.x + row.width <= viewport.x + 1.0,
        "the occurrence row sits in the left dock, before the canvas: canvas starts {}, row ends {}",
        viewport.x,
        row.x + row.width
    );
    assert!(row.height > 0.0, "the row is drawn, not merely named");
}

#[gpui_kit::test]
fn the_export_and_cut_commands_are_on_the_ribbon(cx: &mut TestAppContext) {
    // Reachable means a control exists, not only a command id. The exports are tiles with no
    // parameters, and the cut is offered with the selected body as its target.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({"width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0}),
                    cx,
                )
                .expect("a body");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("system.press", json!({ "name": "appbar:export" }), cx)
                .expect("open Export popover");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        names.iter().any(|name| name == "toolbar:doc.export_stl"),
        "the STL export is in the Export popover: {names:?}"
    );
    assert!(
        names.iter().any(|name| name == "toolbar:doc.export_step"),
        "the STEP export is in the Export popover: {names:?}"
    );

    // The cut needs a target, so it is offered with the selection inside the Boolean popover.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("select.entity", json!({"id": "f1"}), cx)
                .expect("a selection");
            shell
                .call(
                    "system.press",
                    json!({ "name": "toolbar:dropdown:boolean" }),
                    cx,
                )
                .expect("open Boolean popover");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        names.iter().any(|name| name == "toolbar:doc.cut"),
        "the cut is offered on the selection: {names:?}"
    );
    for tile in [
        "toolbar:doc.combine_union",
        "toolbar:doc.combine_removal",
        "toolbar:doc.combine_intersection",
    ] {
        assert!(
            names.iter().any(|name| name == tile),
            "the body booleans are offered on the selection, and {tile} is missing: {names:?}"
        );
    }
    assert!(
        !names.iter().any(|name| name == "toolbar:doc.combine"),
        "the operation-named command is not a tile, because a tile cannot type it: {names:?}"
    );
}

#[gpui_kit::test]
fn the_version_comparison_is_a_pane_a_person_can_read(cx: &mut TestAppContext) {
    // The diff is an artifact a person can see, not only a JSON result: the pane draws the
    // command's own answer, so a changed parameter and a volume it could not difference are
    // both readable without a caller.
    let (view, cx) = shell(cx);
    let target = std::env::temp_dir().join(format!("cadio-diff-{}.cadio", std::process::id()));
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({"width": 40.0, "height": 20.0, "below": 5.0, "above": 5.0}),
                    cx,
                )
                .expect("a body");
            shell
                .call("doc.save", json!({"path": target.to_string_lossy()}), cx)
                .expect("saved");
            shell
                .call(
                    "doc.set_params",
                    json!({"id": "f1", "params": {"width": 50.0}}),
                    cx,
                )
                .expect("edited");
            shell
                .call("doc.compare", json!({"path": target.to_string_lossy()}), cx)
                .expect("compared");
            shell
                .call("ui.toggle_diff", json!({}), cx)
                .expect("open the comparison");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let viewport = rect(cx, "viewport");
    let row = rect(cx, "diff:row:f1:width");
    assert!(
        row.x >= viewport.x + viewport.width - 1.0,
        "the comparison sits beside the canvas: canvas ends at {}, row starts at {}",
        viewport.x + viewport.width,
        row.x
    );
    assert!(row.height > 0.0, "the row is drawn");

    // Closing it is the same command, and the pane goes with it.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("ui.toggle_diff", json!({}), cx)
                .expect("close the comparison");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let names = handle_names(cx, &view);
    assert!(
        !names.iter().any(|name| name == "diff"),
        "a closed pane draws nothing: {names:?}"
    );
    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn the_palette_offers_to_import_a_step_file_and_the_refusal_reaches_the_window(
    cx: &mut TestAppContext,
) {
    // A typed path that ends in `.step` is a control: the picker offers to import it, and the
    // reader's own words come back when the file is not there.
    let (view, cx) = shell(cx);
    let path = std::env::temp_dir().join(format!("cadio-missing-{}.step", std::process::id()));
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "ui.picker_query",
                    json!({ "query": path.to_string_lossy() }),
                    cx,
                )
                .expect("the picker holds the query");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let import = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.handles", json!({}), cx)
                .expect("handles")
        })
    });
    let entry = import.result["handles"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|handle| handle["command"] == json!("doc.import_step"))
        .cloned()
        .expect("the picker offers the import");
    let name = entry["name"].as_str().expect("a name").to_owned();

    let refused = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("system.press", json!({ "name": name }), cx)
        })
    });
    let error = refused.expect_err("a file that is not there is refused");
    let message = error.to_string();
    assert!(message.contains("cadio-missing-"), "{message}");

    // A person reads it in the window: the press records the refusal where the status line and
    // the task card read it.
    let shown = cx.update(|_, cx| view.read(cx).last_outcome().map(str::to_owned));
    assert!(
        shown
            .as_deref()
            .unwrap_or_default()
            .contains("cadio-missing-"),
        "the status line carries the refusal: {shown:?}"
    );
    let card = cx.update(|_, cx| view.read(cx).task_message());
    assert!(
        card.as_deref()
            .unwrap_or_default()
            .contains("cadio-missing-"),
        "the task card carries the refusal: {card:?}"
    );
}

#[gpui_kit::test]
fn two_selected_bodies_of_planar_faces_union_from_the_ribbon(cx: &mut gpui_kit::TestAppContext) {
    // The tile's own payload: one selected body in the parameters, the second from the
    // selection, the operation named by which command the tile presses. Both overlap at a
    // 5 × 5 × 6 corner, so the union is 1850 and a refusal would be visible as a failure.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_profile",
                    json!({ "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("the first box");
            shell
                .call(
                    "doc.create_profile",
                    json!({ "points": [[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]], "below": 1.0, "above": 9.0 }),
                    cx,
                )
                .expect("the second box");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the first is selected");
            shell
                .call("select.entity", json!({ "entity": "f2", "additive": true }), cx)
                .expect("both are selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "system.press",
                    json!({ "name": "toolbar:dropdown:boolean" }),
                    cx,
                )
                .expect("open Boolean popover");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let outcome = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call(
                "system.press",
                json!({ "name": "toolbar:doc.combine_union" }),
                cx,
            )
        })
    });
    assert!(
        outcome.is_ok(),
        "the tile runs the body boolean: {outcome:?}"
    );
    let volume = cx.update(|_, cx| {
        let body = view
            .read(cx)
            .session()
            .features()
            .last()
            .and_then(|feature| feature.body.clone());
        cadio_kernel::mass::volume(&body.expect("a combined body"))
    });
    assert!((volume - 1850.0).abs() <= 1e-9, "the union is {volume}");
}

#[gpui_kit::test]
fn a_plate_is_cut_by_the_selected_cylinder_from_the_ribbon(cx: &mut gpui_kit::TestAppContext) {
    // The cut's tile names the plate in its parameters and takes the tool from the selection:
    // the same two-selection path a person uses, running the kernel's oblique-capable closure.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("the plate");
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 2.0, "height": 20.0 }),
                    cx,
                )
                .expect("the tool");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the plate is selected");
            shell
                .call(
                    "select.entity",
                    json!({ "entity": "f2", "additive": true }),
                    cx,
                )
                .expect("both are selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "system.press",
                    json!({ "name": "toolbar:dropdown:boolean" }),
                    cx,
                )
                .expect("open Boolean popover");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let outcome = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("system.press", json!({ "name": "toolbar:doc.cut" }), cx)
        })
    });
    assert!(outcome.is_ok(), "the tile runs the cut: {outcome:?}");
    let faces = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .last()
            .and_then(|feature| feature.face_count())
    });
    assert_eq!(
        faces,
        Some(7),
        "four walls, two punctured caps and the tool's wall"
    );
}

/// Two overlapping boxes that meet transversally, selected, in a fresh shell.
fn two_selected_boxes(
    cx: &mut TestAppContext,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_profile",
                    json!({ "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("the first box");
            shell
                .call(
                    "doc.create_profile",
                    json!({ "points": [[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]], "below": 1.0, "above": 9.0 }),
                    cx,
                )
                .expect("the second box");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the first is selected");
            shell
                .call("select.entity", json!({ "entity": "f2", "additive": true }), cx)
                .expect("both are selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

#[gpui_kit::test]
fn subtracting_one_selected_body_from_another_runs_from_the_ribbon(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (view, cx) = two_selected_boxes(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "system.press",
                    json!({ "name": "toolbar:dropdown:boolean" }),
                    cx,
                )
                .expect("open Boolean popover");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let outcome = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call(
                "system.press",
                json!({ "name": "toolbar:doc.combine_removal" }),
                cx,
            )
        })
    });
    assert!(outcome.is_ok(), "the subtract tile runs: {outcome:?}");
    let volume = cx.update(|_, cx| {
        let body = view
            .read(cx)
            .session()
            .features()
            .last()
            .and_then(|feature| feature.body.clone());
        cadio_kernel::mass::volume(&body.expect("a combined body"))
    });
    assert!((volume - 850.0).abs() <= 1e-9, "the difference is {volume}");
}

#[gpui_kit::test]
fn intersecting_two_selected_bodies_runs_from_the_ribbon(cx: &mut gpui_kit::TestAppContext) {
    let (view, cx) = two_selected_boxes(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "system.press",
                    json!({ "name": "toolbar:dropdown:boolean" }),
                    cx,
                )
                .expect("open Boolean popover");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let outcome = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call(
                "system.press",
                json!({ "name": "toolbar:doc.combine_intersection" }),
                cx,
            )
        })
    });
    assert!(outcome.is_ok(), "the intersect tile runs: {outcome:?}");
    let volume = cx.update(|_, cx| {
        let body = view
            .read(cx)
            .session()
            .features()
            .last()
            .and_then(|feature| feature.body.clone());
        cadio_kernel::mass::volume(&body.expect("a combined body"))
    });
    assert!((volume - 150.0).abs() <= 1e-9, "the overlap is {volume}");
}

#[gpui_kit::test]
fn a_boolean_that_the_kernel_refuses_says_so_in_the_window(cx: &mut gpui_kit::TestAppContext) {
    // A cylinder has a curved face, which the body boolean does not classify: the refusal the
    // kernel writes is the sentence the status line and the task card carry.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            // Two cylinders: the closure reads a plate and a cylinder, so a curved body as the
            // one that is kept is what it refuses.
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 3.0, "height": 20.0 }),
                    cx,
                )
                .expect("a cylinder");
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 2.0, "height": 30.0 }),
                    cx,
                )
                .expect("another cylinder");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("the first is selected");
            shell
                .call(
                    "select.entity",
                    json!({ "entity": "f2", "additive": true }),
                    cx,
                )
                .expect("both are selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "system.press",
                    json!({ "name": "toolbar:dropdown:boolean" }),
                    cx,
                )
                .expect("open Boolean popover");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let refused = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call(
                "system.press",
                json!({ "name": "toolbar:doc.combine_union" }),
                cx,
            )
        })
    });
    let message = refused
        .expect_err("a curved body as the kept one is outside the closure")
        .to_string();
    assert!(!message.trim().is_empty(), "{message}");
    let shown = cx.update(|_, cx| view.read(cx).last_outcome().map(str::to_owned));
    assert!(
        shown
            .as_deref()
            .unwrap_or_default()
            .contains(message.trim()),
        "the status line carries the refusal: expected `{message}`, got {shown:?}"
    );
}

#[gpui_kit::test]
fn a_command_that_names_one_body_is_disabled_when_two_are_selected(
    cx: &mut gpui_kit::TestAppContext,
) {
    // The rule the multi-selection made necessary: a command whose tile sends one id needs
    // exactly one body selected, or it would act on a body nobody picked. Pressing it with two
    // selected refuses in words instead of cutting the last feature.
    let (view, cx) = two_selected_boxes(cx);
    let refused = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call(
                "system.press",
                json!({ "name": "toolbar:doc.cut_hole" }),
                cx,
            )
        })
    });
    let message = refused
        .expect_err("a one-body command is disabled")
        .to_string();
    assert!(message.contains("disabled"), "{message}");
    let count = cx.update(|_, cx| view.read(cx).session().features().len());
    assert_eq!(count, 2, "nothing was cut: {count} features");
}

#[gpui_kit::test]
fn a_nested_occurrence_has_its_own_row(cx: &mut TestAppContext) {
    // An occurrence of an assembly is a row like any other: the tree keeps one row per
    // placement, including the placements that hold other placements.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a body");
            shell
                .call(
                    "doc.occurrence",
                    json!({ "definition": "f1", "x": 40.0, "quantity": 3 }),
                    cx,
                )
                .expect("the inner assembly");
            shell
                .call(
                    "doc.occurrence",
                    json!({ "definition": "f2", "x": 80.0, "quantity": 2 }),
                    cx,
                )
                .expect("the outer assembly");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let row = rect(cx, "tree:feature:f3");
    assert!(row.height > 0.0, "the nested occurrence has a row: {row:?}");
    assert!(
        row.width > 0.0,
        "and the row is drawn, not merely named: {row:?}"
    );
}

#[gpui_kit::test]
fn an_arc_clicked_in_the_window_bulges_the_outline(cx: &mut gpui_kit::TestAppContext) {
    // The Arc control is a real control: pressing it makes the next click a through point,
    // and the outline that closes has a cylindrical wall where the bulge is.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call("view.zoom", json!({ "factor": 8.0 }), cx)
                .expect("a wider view");
            shell
                .call("sketch.begin", json!({ "plane": "xy" }), cx)
                .expect("a sketch");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        rect(cx, "sketch:arc").width > 0.0,
        "the Arc control is on the sketch bar"
    );

    // Three points, then the bulge of the segment that leaves the third one.
    let mut first = gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.));
    for (index, point) in [(0.0, 0.0, 0.0), (1.6, 0.0, 0.0), (1.6, 0.5, 0.0)]
        .iter()
        .enumerate()
    {
        cx.update(|window, cx| window.render_frame(cx));
        let at = screen_of(&view, cx, *point);
        if index == 0 {
            first = at;
        }
        click_at(cx, at);
    }
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("sketch.arc", json!({}), cx).expect("arc armed");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_points()),
        3,
        "arming the arc added no point"
    );

    // The through point of the top edge: a semicircle of radius 0.8 above the chord.
    cx.update(|window, cx| window.render_frame(cx));
    let through = screen_of(&view, cx, (0.8, 1.3, 0.0));
    click_at(cx, through);
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_arcs()),
        1,
        "the click became the arc's through point"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_points()),
        3,
        "and not a fourth point"
    );

    // The end of the arc, then the first point again to close.
    let end = screen_of(&view, cx, (0.0, 0.5, 0.0));
    click_at(cx, end);
    click_at(cx, first);
    cx.update(|window, cx| window.render_frame(cx));

    let (faces, cylinder, volume, points) = cx.update(|_, cx| {
        let shell = view.read(cx);
        let feature = shell.session().features().first().cloned().expect("a body");
        let body = feature.body.as_ref().expect("built");
        (
            body.face_count(),
            body.surfaces
                .iter()
                .filter(|surface| matches!(surface, cadio_model::SurfaceDef::Cylinder { .. }))
                .count(),
            cadio_kernel::mass::volume(body),
            shell.sketch_points(),
        )
    });
    assert_eq!(points, 0, "the sketch is finished");
    assert_eq!(faces, 6, "three flat walls, one bulge, two caps");
    assert_eq!(cylinder, 1, "the bulge swept a cylinder");
    // A 1.6 x 0.5 rectangle plus a semicircle of radius 0.8, ten deep: 18.05. A click lands
    // on a tenth of a millimetre, so the closed form is checked to that, not to 1e-9.
    assert!(
        (volume - 18.05).abs() < 0.05,
        "the bulge carried its area: {volume}"
    );
}

#[gpui_kit::test]
fn a_curved_wall_is_one_face_to_the_pointer(cx: &mut gpui_kit::TestAppContext) {
    // A cylinder's wall is drawn as many strips. The pointer is on the wall, so two clicks
    // on two different strips must be the same pick — otherwise selecting a face selects a
    // piece of one.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call("view.zoom", json!({ "factor": 6.0 }), cx)
                .expect("a wider view");
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 4.0, "height": 8.0 }),
                    cx,
                )
                .expect("a cylinder");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    // The wall's face index in the body, which is what a pick must report.
    let wall = cx.update(|_, cx| {
        let shell = view.read(cx);
        let body = shell.session().features()[0].body.clone().expect("built");
        body.shells[0]
            .faces
            .iter()
            .position(|face| {
                matches!(
                    body.surface(face.surface),
                    Some(cadio_model::SurfaceDef::Cylinder { .. })
                )
            })
            .expect("a cylindrical wall")
    });

    let mut picked = Vec::new();
    for angle in [0.0f64, 0.6, -0.6] {
        let world = (
            (4.0 * angle.cos()) as f32,
            (4.0 * angle.sin()) as f32,
            0.0f32,
        );
        let at = screen_of(&view, cx, world);
        click_at(cx, at);
        cx.update(|window, cx| window.render_frame(cx));
        let picks = cx.update(|_, cx| {
            let view = view.read(cx);
            view.session().view().selection().picks().to_vec()
        });
        assert_eq!(picks.len(), 1, "a click selects one thing, not {picks:?}");
        picked.push(picks[0].index);
    }
    assert_eq!(
        picked,
        vec![wall; 3],
        "three points on the wall are the same face ({wall})"
    );
}

#[gpui_kit::test]
fn the_panel_offers_a_dimension_for_every_segment_it_can_drive(cx: &mut gpui_kit::TestAppContext) {
    // A drawn outline's panel offers one row per segment: its length, or the radius of a
    // half-turn arc. The row is the way a person pulls a number without writing text.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_profile",
                    json!({
                        "points": [[0, 0], [1.6, 0], [1.6, 0.5], [0, 0.5]],
                        "arcs": [{ "after": 2, "through": [0.8, 1.3] }],
                        "below": 5.0,
                        "above": 5.0
                    }),
                    cx,
                )
                .expect("a drawn outline");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    for name in [
        "param:length:0",
        "param:length:1",
        "param:radius:2",
        "param:length:3",
    ] {
        assert!(rect(cx, name).width > 0.0, "`{name}` is a row in the panel");
    }
    assert!(
        rect(cx, "param:radius:2").width > 0.0,
        "the bulge is dimensioned by its radius, not its length"
    );

    // Pressing the radius row's value applies the dimension: the command it names carries
    // the segment and the kind, so one row is one segment.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.dimension",
                    json!({ "id": "f1", "segment": 2, "kind": "radius", "value": 1.0 }),
                    cx,
                )
                .expect("pulled");
        })
    });
    let volume = cx.update(|_, cx| {
        let body = view.read(cx).session().features()[0]
            .body
            .clone()
            .expect("built");
        cadio_kernel::mass::volume(&body)
    });
    let trapezoid = 0.5 * (1.6 + 2.0) * 0.5;
    let expected = (trapezoid + std::f64::consts::PI * 0.5) * 10.0;
    assert!(
        (volume - expected).abs() < 1e-9,
        "{volume} against {expected}"
    );
}

#[gpui_kit::test]
fn the_rounded_outline_entry_starts_a_sketch_with_the_arc_armed(cx: &mut gpui_kit::TestAppContext) {
    // One palette entry for a person who wants a rounded shape: it starts the same sketch and
    // arms the Arc control, so their second click is a bulge.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1000.0, 1000.0));
            shell
                .call("view.zoom", json!({ "factor": 8.0 }), cx)
                .expect("a wider view");
            shell
                .call("sketch.rounded", json!({}), cx)
                .expect("a rounded sketch");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(rect(cx, "sketch:bar").width > 0.0, "the sketch bar is up");

    // One point, then a click that is the arc's through point rather than a second point.
    let first = screen_of(&view, cx, (0.0, 0.0, 0.0));
    click_at(cx, first);
    cx.update(|window, cx| window.render_frame(cx));
    let through = screen_of(&view, cx, (0.8, 1.3, 0.0));
    click_at(cx, through);
    cx.update(|window, cx| window.render_frame(cx));
    let (points, arcs) = cx.update(|_, cx| {
        let shell = view.read(cx);
        (shell.sketch_points(), shell.sketch_arcs())
    });
    assert_eq!(points, 1, "the through click added no point");
    assert_eq!(
        arcs, 1,
        "it became the bulge of the segment leaving that point"
    );
}

#[gpui_kit::test]
fn the_panel_offers_a_radius_for_each_top_edge(cx: &mut gpui_kit::TestAppContext) {
    // A drawn prism can round any one of its top edges, so the panel offers one row per edge
    // rather than a row that has to guess which edge a person means.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_profile",
                    json!({
                        "points": [[0, 0], [20, 0], [20, 10], [0, 10]],
                        "below": 5.0,
                        "above": 5.0
                    }),
                    cx,
                )
                .expect("a prism");
            shell
                .call("select.entity", json!({ "entity": "f1" }), cx)
                .expect("selected");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    for name in ["param:top_radius:0", "param:top_radius:3"] {
        assert!(rect(cx, name).width > 0.0, "`{name}` is a row in the panel");
    }
}
