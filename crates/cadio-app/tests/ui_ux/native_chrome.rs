use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use nsh_core::TouchPhase;
use serde_json::json;
fn app() -> Mounted {
    Mounted::sized(Workbench::new(), 1280., 720.)
}
#[test]
fn start_page_reflows_in_the_same_window() {
    let temp = super::tab_contract::TempDirGuard::new("resize-start");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut a = Mounted::sized(Workbench::at_start(), 1280., 1040.);
        for width in [1280., 640., 1024.] {
            a.resize(width, 1040.);
            let open = a.handle("start:open");
            let cover = a.handle("start:plate");
            assert!(cover.x >= 0. && cover.x + cover.width <= width + 1.);
            if width < 850. {
                assert!(cover.y > open.y + open.height, "{cover:?} {open:?}");
            } else {
                assert!(cover.x > open.x + open.width, "{cover:?} {open:?}");
            }
        }
    });
}
fn drag(a: &mut Mounted, name: &str, by: f32) {
    let h = a.handle(name);
    let n = a.node(name);
    let (x, y) = (h.x + h.width / 2., h.y + h.height / 2.);
    a.touch(n, TouchPhase::Start, x, y);
    a.touch(n, TouchPhase::Move, x + by, y);
    a.touch(n, TouchPhase::End, x + by, y);
}
#[test]
fn the_docks_sit_beside_the_canvas_not_on_it() {
    let mut a = app();
    for (width, height) in [(1280., 720.), (1024., 680.), (3840., 2160.)] {
        a.resize(width, height);
        let b = a.handle("card:browser");
        let v = a.handle("viewport");
        let p = a.handle("panel:properties");
        assert_eq!(b.x, 0.);
        assert!((v.x - b.width - 1.).abs() <= 1.);
        assert!((p.x - v.x - v.width - 1.).abs() <= 1.);
        assert!((b.height - v.height - 36.).abs() <= 1. && (p.height - v.height - 36.).abs() <= 1.);
        assert!((v.y - 72.).abs() <= 1. && (v.y + v.height - height + 59.).abs() <= 1.);
    }
}
#[test]
fn the_compact_workbench_reserves_the_center_for_the_model() {
    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    a.call(
        "ui.open_tab",
        json!({
            "path": super::gallery::gallery_path("bolted_flange.cadio")
        }),
    )
    .unwrap();
    let canvas = a.handle("viewport");
    for name in ["viewport:compass", "viewport:nav"] {
        let h = a.handle(name);
        assert!(
            h.x >= canvas.x
                && h.x + h.width <= canvas.x + canvas.width
                && h.y >= canvas.y
                && h.y + h.height <= canvas.y + canvas.height
                && h.width >= 80.
                && h.height >= 22.,
            "{name} must remain inside the canvas: {h:?}"
        );
    }
    // The title bar has no OS controls in this headless surface.
    for name in [
        "appbar:switcher",
        "appbar:palette",
        "workspace:model",
        "workspace:code",
        "workspace:review",
    ] {
        let h = a.handle(name);
        assert!(
            h.y >= 0. && h.y + h.height <= 37. && h.width >= 20. && h.height >= 22.,
            "{h:?}"
        );
    }
    for name in [
        "toolbar:ui.toggle_measure",
        "tool:select",
        "workspace:ribbon",
    ] {
        let h = a.handle(name);
        assert!(
            h.y >= 37. && h.y + h.height <= 72. && h.width >= 22. && h.height >= 22.,
            "{h:?}"
        );
    }
    for (name, expected) in [
        ("card:browser", [0., 72., 208., 805.]),
        ("tree:bodies", [6., 130., 196., 22.]),
        ("viewport", [209., 72., 986., 769.]),
        ("panel:properties", [1196., 72., 244., 805.]),
        ("history", [209., 841., 986., 36.]),
    ] {
        let handle = a.handle(name);
        let actual = [handle.x, handle.y, handle.width, handle.height];
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(value, baseline)| (value - baseline).abs() <= 1.),
            "{name}: expected {expected:?}, measured {actual:?}",
        );
    }
}
#[test]
fn a_task_temporarily_takes_priority_over_the_journal_and_browser() {
    let mut a = app();
    for mode in ["workspace:review", "workspace:code", "workspace:model"] {
        a.click(mode);
        if mode == "workspace:model" {
            a.resize(800., 720.);
            a.click("workspace:browser");
            assert!(a.has("card:browser"));
        }
        assert!(!a.has("panel:properties"));
        a.call("ui.task", json!({"command":"doc.create_body"}))
            .unwrap();
        assert!(a.has("task:commit") && !a.has("card:browser"));
        a.press("task:cancel").unwrap();
        assert!(!a.has("panel:properties"));
    }
    assert!(a.has("card:browser"));
    assert_eq!(a.state.borrow().session().revision(), 0);
}
#[test]
fn drawing_tasks_and_wide_source_resizing_keep_their_controls() {
    let mut a = Mounted::sized(Workbench::new(), 1800., 920.);
    a.click("workspace:code");
    let before = a.handle("split:properties").x;
    drag(&mut a, "split:properties", -8.);
    assert_eq!(a.handle("split:properties").x, before - 8.);
    a.click("workspace:model");
    a.call("doc.create_body", json!({})).unwrap();
    a.call("ui.drawing_view", json!({"open":true})).unwrap();
    a.call("ui.task", json!({"command":"doc.create_body"}))
        .unwrap();
    assert!(a.has("task:commit"));
    a.press("task:cancel").unwrap();
    assert!(a.has("drawing:close"));
}
#[test]
fn step_inspector_publishes_callable_details_and_pair_handles() {
    let temp = super::tab_contract::TempDirGuard::new("inspect-step");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut a = app();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/exchange/assembly-two-plates.step");
        a.call("ui.open_tab", json!({"path":path})).unwrap();
        a.call("select.clear", json!({})).unwrap();
        a.call("select.face", json!({"entity":"f2","index":0}))
            .unwrap();
        for name in ["inspect:pair", "inspector:details"] {
            let h = a.handle(name);
            assert_eq!(h.command.as_deref(), Some("system.press"));
            assert_eq!(h.params, Some(json!({"name":name})));
            let result = a.press(name).unwrap();
            if name == "inspect:pair" {
                assert_eq!(result["entities"], json!(["f2", "f3"]));
            }
        }
        assert!(a.text_count("50.00 mm") > 0);
        assert!(a.text_count("Centre distance") > 0);
        assert!(a.has("inspector:sweep:run"));
        a.click("inspector:details");
        assert!(!a.has("inspector:sweep:run"));
        a.click("inspect:pair");
        assert!(a.text_count("50.00 mm") > 0);
    });
}
#[test]
fn dimension_actions_focus_the_live_field_and_respect_later_overrides() {
    let temp = super::tab_contract::TempDirGuard::new("dimension-inspector");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut a = Mounted::sized(Workbench::at_start(), 1280., 720.);
        a.click("start:plate");
        a.press("inspector:fit").unwrap();
        assert_eq!(a.text_count("Radial clearance"), 0);
        a.click("inspector:fit");
        assert!(a.text_count("Radial clearance") > 0);
        a.press("inspector:blank").unwrap();
        assert!(!a.has("dimension:thickness:edit"));
        assert!(a.press("dimension:thickness:edit").is_err());
        a.click("inspector:blank");
        for key in ["diameter", "width", "height", "thickness"] {
            let name = format!("dimension:{key}:edit");
            assert!(a.handle(&name).enabled);
            a.press(&name).unwrap();
            assert_eq!(
                a.last_focus,
                Some(a.node(&format!("dimension:{key}:input")))
            );
        }
        a.call(
            "doc.set_params",
            json!({"id":"f1","params":{"radius":12.0,"above":4.0,"below":4.0}}),
        )
        .unwrap();
        a.click("tree:bore:f1");
        for key in ["diameter", "thickness"] {
            assert!(!a.has(&format!("dimension:{key}:input")));
            assert!(a.press(&format!("dimension:{key}:edit")).is_err());
        }
        assert!(!a.has("bore:source"));
        assert!(a.has("dimension:width:edit"));
    });
}
#[test]
fn bore_actions_keep_the_original_view_controls_reachable() {
    let temp = super::tab_contract::TempDirGuard::new("bore-nav");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut a = Mounted::sized(Workbench::at_start(), 1280., 720.);
        a.click("start:plate");
        let before = a.call("observe.ui", json!({})).unwrap()["selection"].clone();
        for width in [1280., 640.] {
            a.resize(width, 720.);
            assert!(a.has("context:edit_bore") && !a.has("nav:projection"));
            a.press("context:navigation").unwrap();
            for id in [
                "nav:projection",
                "nav:section",
                "nav:gizmo",
                "nav:measure",
                "context:edit_bore",
            ] {
                let h = a.handle(id);
                let canvas = a.handle("viewport");
                assert!(
                    h.x >= canvas.x && h.x + h.width <= canvas.x + canvas.width,
                    "{id} {h:?}"
                );
            }
            a.click("context:navigation");
            assert!(!a.has("viewport:navigation"));
            assert_eq!(
                a.call("observe.ui", json!({})).unwrap()["selection"],
                before
            );
        }
        a.press("context:edit_bore").unwrap();
        assert!(a.has("gizmo:inline_input"));
    });
}
#[test]
fn a_narrow_divider_drag_updates_and_preserves_the_visible_width() {
    let mut a = app();
    a.resize(820., 720.);
    let before = a.handle("panel:properties").width;
    drag(&mut a, "split:properties", 40.);
    assert_eq!(a.handle("panel:properties").width, before - 40.);
    a.resize(1280., 720.);
    assert_eq!(a.handle("panel:properties").width, before - 40.);
}
#[test]
fn dragging_a_divider_rebalances_the_window() {
    let mut a = app();
    let b = a.handle("card:browser");
    let v = a.handle("viewport");
    drag(&mut a, "split:browser", 60.);
    assert_eq!(a.handle("card:browser").width, b.width + 60.);
    assert_eq!(a.handle("viewport").width, v.width - 60.);
    assert_eq!(a.state.borrow().session().revision(), 0);
}
#[test]
fn a_dock_cannot_be_dragged_out_of_existence() {
    let mut a = app();
    drag(&mut a, "split:properties", -2000.);
    assert_eq!(a.handle("panel:properties").width, 420.);
    drag(&mut a, "split:properties", 2000.);
    assert_eq!(a.handle("panel:properties").width, 148.);
}
#[test]
fn the_theme_switches_by_command_and_says_which_way_it_went() {
    let mut a = app();
    assert_eq!(a.call("observe.ui", json!({})).unwrap()["theme"], "dark");
    a.click("appbar:theme");
    assert_eq!(a.call("observe.ui", json!({})).unwrap()["theme"], "light");
    a.call("ui.toggle_theme", json!({})).unwrap();
    assert_eq!(a.call("observe.ui", json!({})).unwrap()["theme"], "dark");
}
#[test]
fn the_grid_can_be_turned_off_and_reported() {
    let mut a = app();
    for expected in [true, false, true] {
        assert_eq!(a.call("observe.ui", json!({})).unwrap()["grid"], expected);
        assert_eq!(
            a.call("view.toggle_grid", json!({})).unwrap()["grid"],
            !expected
        );
    }
    assert_eq!(a.state.borrow().session().revision(), 0);
}
#[test]
fn a_shortcut_runs_the_command_it_names() {
    let mut a = app();
    a.click("toolbar:doc.create_cylinder");
    assert_eq!(a.state.borrow().session().features().len(), 1);
    assert!(a.keyboard_chord("mod+z"));
    assert_eq!(a.state.borrow().session().features().len(), 0);
}
#[test]
fn a_tile_that_cannot_run_is_disabled_and_says_so() {
    let mut a = app();
    for id in ["appbar:undo", "appbar:redo"] {
        assert!(!a.handle(id).enabled);
        assert_eq!(a.press(id).unwrap_err()["kind"], "refused");
    }
    assert!(a.handle("toolbar:doc.create_cylinder").enabled);
    a.click("toolbar:doc.create_cylinder");
    assert!(a.handle("appbar:undo").enabled);
    a.click("appbar:undo");
    assert!(a.handle("appbar:redo").enabled);
}
#[test]
fn one_command_leaves_one_document_from_the_bar_the_palette_and_a_caller() {
    use cadio_app::session::driver::Driver;
    let mut a = app();
    a.click("toolbar:doc.create_body");
    let bar = a.call("observe.document", json!({})).unwrap()["features"][0].clone();
    a.click("appbar:palette");
    a.call("ui.picker_query", json!({"query":"doc.create_body"}))
        .unwrap();
    a.click("palette:doc.create_body");
    let list = a.call("observe.document", json!({})).unwrap()["features"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0], bar);
    let mut driver = Driver::new();
    let reply: serde_json::Value =
        serde_json::from_str(&driver.request(r#"{"id":"doc.create_body","params":{}}"#)).unwrap();
    assert_eq!(reply["ok"], true);
    let caller: serde_json::Value =
        serde_json::from_str(&driver.request(r#"{"id":"observe.document","params":{}}"#)).unwrap();
    assert_eq!(caller["result"]["features"][0], bar);
    let mut geometry = list.clone();
    for f in &mut geometry {
        for k in ["id", "name", "placement"] {
            f.as_object_mut().unwrap().remove(k);
        }
    }
    assert_eq!(geometry[0], geometry[1]);
    assert_eq!(list[1]["name"], "Body f2");
    assert!(list[1]["placement"]["x"].as_f64().unwrap() > 0.);
}
#[test]
fn dragging_a_parameter_in_the_inspector_commits_one_undoable_change() {
    let mut a = app();
    a.call("doc.create_body", json!({"width":12.})).unwrap();
    a.call("select.entity", json!({"entity":"f1"})).unwrap();
    let before = a.call("observe.document", json!({})).unwrap();
    let depth = a.state.borrow().session().undo_depth();
    let node = a.node("param:width:drag");
    let row = a.handle("param:width");
    let x = row.x + 14.;
    let y = row.y + row.height / 2.;
    a.touch(node, TouchPhase::Start, x, y);
    a.touch(node, TouchPhase::Move, x + 24., y);
    assert_eq!(a.state.borrow().session().undo_depth(), depth);
    a.touch(node, TouchPhase::End, x + 24., y);
    assert_eq!(a.state.borrow().session().undo_depth(), depth + 1);
    let after = a.call("observe.document", json!({})).unwrap();
    assert_ne!(before["features"], after["features"]);
    a.call("edit.undo", json!({})).unwrap();
    assert_eq!(
        a.call("observe.document", json!({})).unwrap()["features"],
        before["features"]
    );
}
#[test]
fn a_committed_body_refuses_a_size_outside_the_range() {
    let mut a = app();
    a.call("doc.fixture_add_body", json!({})).unwrap();
    for (id, size) in [("f1", 0.), ("f1", 40.), ("nope", 1.)] {
        assert_eq!(
            a.call("doc.set_feature", json!({"id":id,"size":size}))
                .unwrap_err()["kind"],
            "refused"
        );
    }
    a.call("doc.set_feature", json!({"id":"f1","size":1.}))
        .unwrap();
    assert_eq!(a.state.borrow().session().undo_depth(), 1);
}
#[test]
fn a_body_of_revolution_is_made_and_turned_from_the_panel() {
    let mut a = app();
    a.call("doc.revolve", json!({"inner":1.,"outer":3.,"height":4.}))
        .unwrap();
    a.call("select.entity", json!({"entity":"f1"})).unwrap();
    let volume = |a: &Mounted| {
        let b = a.state.borrow();
        let f = &b.session().features()[0];
        assert_eq!(f.face_count(), Some(4));
        cadio_kernel::mass::volume(f.body.as_ref().unwrap())
    };
    let expected = 32. * std::f64::consts::PI;
    assert!((volume(&a) - expected).abs() < 1e-9);
    for k in [
        "inner", "outer", "top", "height", "angle", "x", "spin", "axis",
    ] {
        assert!(a.handle(&format!("param:{k}")).width > 0.);
    }
    let axis = a.handle("param:axis").params.unwrap();
    a.click("param:axis");
    assert_ne!(axis, a.handle("param:axis").params.unwrap());
    assert!((volume(&a) - expected).abs() < 1e-9);
    let history = a.state.borrow().session().undo_depth();
    a.submit("param:inner:input", "30");
    assert_eq!(a.state.borrow().session().undo_depth(), history);
    assert!((volume(&a) - expected).abs() < 1e-9);
    a.submit("param:angle:input", "0");
    assert_eq!(a.state.borrow().session().undo_depth(), history);
    assert!((volume(&a) - expected).abs() < 1e-9);
}
#[test]
fn every_published_control_says_what_it_runs() {
    use cadio_app::session::{Registry, builtin};
    let mut a = app();
    let registry = Registry::new(builtin());
    assert!(!registry.commands().is_empty());
    for h in a.handles() {
        if let Some(cmd) = h.command {
            assert!(
                registry.get(&cmd).is_some(),
                "{} claims to run {cmd}",
                h.name
            );
        }
    }
    assert_eq!(a.press("card:browser").unwrap_err()["kind"], "refused");
    assert!(
        a.press("missing:control").unwrap_err()["message"]
            .as_str()
            .unwrap()
            .contains("missing:control")
    );
}
#[test]
fn five_open_tabs_fit_at_two_resolutions_in_both_themes() {
    let temp = super::tab_contract::TempDirGuard::new("five-tabs");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut a = app();
        for name in [
            "l_bracket.cadio",
            "bolted_flange.cadio",
            "heatsink_housing.cadio",
            "stepped_shaft.cadio",
            "hinge_assembly.cadio",
        ] {
            a.call(
                "ui.open_tab",
                json!({"path":super::gallery::gallery_path(name)}),
            )
            .unwrap();
        }
        assert_eq!(a.call("observe.tabs", json!({})).unwrap()["count"], 5);
        for (w, h) in [(1280., 720.), (2560., 1440.)] {
            a.resize(w, h);
            for _ in 0..2 {
                let all: Vec<_> = a
                    .handles()
                    .into_iter()
                    .filter(|h| h.name.starts_with("appbar:"))
                    .collect();
                for n in 0..5 {
                    for prefix in ["appbar:tab", "appbar:tab:close"] {
                        let name = format!("{prefix}:{n}");
                        assert!(all.iter().any(|h| h.name == name), "{name}");
                    }
                }
                for (i, r) in all.iter().enumerate() {
                    assert!(
                        r.width >= 10.
                            && r.height >= 12.
                            && r.x >= -0.5
                            && r.x + r.width <= w + 0.5
                            && r.y >= -0.5
                            && if matches!(r.name.as_str(), "appbar:undo" | "appbar:redo") {
                                r.y >= 37. && r.y + r.height <= 72.
                            } else {
                                r.y + r.height <= 37.5
                            },
                        "{w}x{h}: {r:?}"
                    );
                    for other in &all[i + 1..] {
                        assert!(
                            r.x + r.width <= other.x + 0.5
                                || other.x + other.width <= r.x + 0.5
                                || r.y + r.height <= other.y
                                || other.y + other.height <= r.y,
                            "{} hits {}",
                            r.name,
                            other.name
                        );
                    }
                }
                a.call("ui.toggle_theme", json!({})).unwrap();
            }
        }
    });
}

#[test]
fn the_workbench_keeps_the_browser_metrics_status_and_view_tools_in_their_original_regions() {
    use crate::native_gestures::Mounted;
    use cadio_app::shell_nsh::state::Workbench;
    use serde_json::json;

    let mut app = Mounted::sized(Workbench::new(), 1280., 720.);
    app.call(
        "doc.create_body",
        json!({"width":20.,"height":10.,"above":5.,"below":5.}),
    )
    .unwrap();
    let revision = app.state.borrow().session().revision();
    for _ in 0..2 {
        let canvas = app.handle("viewport");
        let body = app.handle("tree:feature:f1");
        let details = app.handle("tree:detail:f1");
        let inspector = app.handle("inspector:metrics");
        let units = app.handle("status:unit");
        let nav = app.handle("viewport:nav");
        assert!(body.x + body.width <= canvas.x + 1. && details.y >= body.y + body.height - 1.);
        assert!(inspector.x >= canvas.x + canvas.width - 1.);
        assert!(units.y >= canvas.y + canvas.height);
        assert!(((nav.x + nav.width / 2.) - (canvas.x + canvas.width / 2.)).abs() < 2.);
        assert!(app.has("status:source") && app.has("status:revision") && app.has("status:agent"));
        app.click("appbar:theme");
    }
    app.click("nav:box_select");
    assert_eq!(
        app.call("select.box_mode", json!({})).unwrap()["open"],
        false
    );
    app.click("nav:section");
    assert!(app.has("viewport:section"));
    app.click("section:axis:y");
    assert_eq!(
        app.state.borrow().session().view().section().axis.as_str(),
        "y"
    );
    app.click("section:close");
    assert!(!app.has("viewport:section"));
    app.click("nav:explode");
    assert!(app.has("viewport:explode"));
    app.click("explode:plus");
    assert_eq!(app.state.borrow().session().view().explode(), 5.);
    app.click("explode:close");
    assert!(!app.has("viewport:explode"));
    assert_eq!(app.state.borrow().session().revision(), revision);
}
