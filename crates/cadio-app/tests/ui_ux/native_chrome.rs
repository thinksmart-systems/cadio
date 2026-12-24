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
    let split_before = a.node("split:browser");
    let status_before = a.node("status:bar");
    assert!(
        a.core_mut().tokens().color("background").is_some()
            && a.core_mut().tokens().color("accent").is_some(),
        "mounted workbench should publish standard NSH theme tokens"
    );
    assert_eq!(a.call("observe.ui", json!({})).unwrap()["theme"], "dark");
    a.click("appbar:theme");
    assert_eq!(a.call("observe.ui", json!({})).unwrap()["theme"], "light");
    assert_eq!(
        a.node("split:browser"),
        split_before,
        "token-backed split divider should restyle without rebuilding"
    );
    assert_eq!(
        a.node("status:bar"),
        status_before,
        "token-backed status bar should restyle without rebuilding"
    );
    a.call("ui.toggle_theme", json!({})).unwrap();
    assert_eq!(a.call("observe.ui", json!({})).unwrap()["theme"], "dark");
    assert_eq!(a.node("split:browser"), split_before);
    assert_eq!(a.node("status:bar"), status_before);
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

#[test]
fn a_tiled_workbench_keeps_the_model_and_recovers_the_wide_arrangement() {
    let mut w = app();
    w.call("doc.create_body", json!({})).unwrap();
    w.call("select.entity", json!({"entity":"f1"})).unwrap();
    let undo = w.state.borrow().session().undo_depth();
    let selection = w.call("observe.ui", json!({})).unwrap()["selection"].clone();
    drag(&mut w, "split:browser", 30.);
    let wide = w.handle("card:browser").width;
    for width in [960., 800., 640.] {
        w.resize(width, 600.);
        assert!(!w.has("card:browser"));
        for id in [
            "workspace:code",
            "workspace:review",
            "workspace:side",
            "appbar:palette",
            "workspace:ribbon",
        ] {
            let h = w.handle(id);
            assert!(
                h.x >= 0. && h.x + h.width <= width && h.width >= 20.,
                "{id} at {width}: {h:?}"
            );
        }
        w.click("workspace:code");
        assert!(w.has("source:mode:rust"));
        let model = w.handle("viewport").width;
        assert!(model >= width * 0.4);
        w.click("workspace:side");
        assert!(w.handle("viewport").width > model);
        w.click("workspace:model");
    }
    w.resize(1280., 720.);
    assert_eq!(w.handle("card:browser").width, wide);
    assert_eq!(w.state.borrow().session().undo_depth(), undo);
    assert_eq!(
        w.call("observe.ui", json!({})).unwrap()["selection"],
        selection
    );
}

#[test]
fn sdk_actions_keep_independent_layouts_and_expose_advanced_tools() {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
    let (mut harness, state) =
        AgentCoreHarness::mount_with_tokens(Some(cadio_app::theme::nsh::default_tokens()), || {
            let mut wb = Workbench::new();
            wb.set_focus_mode(false);
            let state = std::rc::Rc::new(std::cell::RefCell::new(wb));
            (
                cadio_app::shell_nsh::workbench(state.clone(), signal(0), view()),
                state,
            )
        });
    let mut press = |name: &str| {
        let outcome = harness.act(&[AgentStep::new(format!("cadio.{name}"), "press")]);
        assert!(outcome[0].ok, "{name}: {outcome:?}");
    };
    press("workspace:ribbon");
    press("toolbar:doc.create_cylinder");
    press("workspace:ribbon");
    let before = state.borrow().session().revision();
    press("workspace:history");
    press("workspace:code");
    press("workspace:history");
    press("history:start");
    press("history:finish");
    press("workspace:review");
    press("agent:filter:mutations");
    press("workspace:model");
    assert_eq!(state.borrow().session().revision(), before);
    let absent = harness.act(&[AgentStep::new("cadio.history:start", "press")]);
    assert_eq!(absent[0].error, Some(nsh_ui_sdk::AgentErrorCode::NotFound));
}

#[test]
fn first_launch_opens_the_example_or_starts_a_sketch_in_the_same_tab() {
    let temp = super::tab_contract::TempDirGuard::new("first-launch");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut blank = Mounted::sized(Workbench::at_start(), 640., 520.);
        assert!(blank.has("start:page") && blank.has("start:open"));
        blank.click("workspace:new");
        assert!(!blank.has("start:page"));
        blank.call("sketch.begin", json!({"tool":"rect"})).unwrap();
        blank
            .call("sketch.set_depth", json!({"depth":3.0}))
            .unwrap();
        blank.call("sketch.input", json!({"value":"0,0"})).unwrap();
        blank
            .call("sketch.input", json!({"value":"8x4", "commit":false}))
            .unwrap();
        assert!(blank.state.borrow().session().features().is_empty());
        let apply = blank.handle("sketch:close");
        let canvas = blank.handle("viewport");
        assert!(
            apply.x >= canvas.x
                && apply.x + apply.width <= canvas.x + canvas.width - 50.
                && apply.y >= canvas.y
                && apply.y + apply.height <= canvas.y + canvas.height,
            "{apply:?} {canvas:?}"
        );
        blank.click("sketch:close");
        let volume = blank.call("observe.report", json!({})).unwrap()["volume"]
            .as_f64()
            .unwrap();
        assert!((volume - 96.).abs() < 1e-6);
        blank.click("appbar:undo");
        assert!(blank.state.borrow().session().features().is_empty());
        drop(blank);
        let mut app = Mounted::sized(Workbench::at_start(), 1280., 720.);
        app.click("start:plate");
        assert!(app.state.borrow().session().path().is_none());
        assert!(!app.has("start:page"));
        assert_eq!(app.call("observe.tabs", json!({})).unwrap()["count"], 1);
        assert_eq!(app.input_value("dimension:diameter:input"), "21.0");
        assert!(!app.has("inspector:param:bore:input"));
        let before = app.state.borrow().session().revision();
        app.click("inspector:details");
        assert!(app.has("inspector:config:add"));
        assert!(app.has("inspector:param:thickness"));
        assert_eq!(app.input_value("inspector:param:bore:input"), "21");
        app.click("inspector:details");
        assert!(!app.has("inspector:param:thickness"));
        assert_eq!(app.input_value("dimension:diameter:input"), "21.0");
        assert!(!app.has("inspector:param:bore:input"));
        assert_eq!(app.state.borrow().session().revision(), before);
    });
}

#[test]
fn step_open_preserves_placements_measurement_and_the_unsaved_document() {
    let temp = super::tab_contract::TempDirGuard::new("open-assembly");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut app = app();
        app.call("doc.create_body", json!({})).unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/exchange/assembly-two-plates.step");
        let prior = app.call("observe.document", json!({})).unwrap();
        assert!(
            app.call("ui.open_tab", json!({"path":temp.0.join("missing.STP")}))
                .is_err()
        );
        assert_eq!(app.call("observe.document", json!({})).unwrap(), prior);
        app.call("ui.open_tab", json!({"path":path})).unwrap();
        assert_eq!(app.call("observe.tabs", json!({})).unwrap()["count"], 2);
        assert!(app.state.borrow().session().path().is_none());
        assert!(app.text_count("STEP assembly") > 0);
        assert!(!app.has("inspector:metrics"));
        app.click("inspect:pair");
        assert!(app.text_count("50.00 mm") > 0);
        app.click("context:close_measure");
        assert!(app.has("context:action:mate"));
        app.click("context:action:clash");
        assert_eq!(app.text_count("Interference"), 1);
        app.click("tool:explode");
        app.submit("explode:factor", "32");
        assert_eq!(app.input_value("explode:factor"), "32.00");
        app.click("explode:reset");
        app.click("explode:close");
        app.click("inspector:details");
        assert!(app.text_count("4000.000 mm³") > 0);
        app.click("inspector:details");
        let doc = app.call("observe.document", json!({})).unwrap();
        let parts = &doc["features"];
        assert_eq!(parts[0]["hidden"], true);
        assert_eq!(parts[1]["placement"]["x"], 30.);
        assert_eq!(parts[2]["placement"]["y"], 40.);
        app.call("select.entity", json!({"entity":"f3"})).unwrap();
        app.call("ui.toggle_measure", json!({})).unwrap();
        let body = app.call("observe.measure", json!({})).unwrap();
        assert_eq!(body["kind"], "none");
        assert!(body["primary_value"].is_null());
        app.call("select.face", json!({"entity":"f3","index":0}))
            .unwrap();
        let measure = app.call("observe.measure", json!({})).unwrap();
        assert_eq!(measure["kind"], "face", "{measure}");
        assert_eq!(measure["primary_value"], 200.);
        assert!(measure["entities"][0].as_str().unwrap().starts_with("f3/"));
        let isolate = app.handle("tool:isolate");
        assert!(isolate.enabled);
        assert!(!app.has("dock:split"));
        assert!(app.has("inspect:pair"));
        assert!(app.text_count("20 × 10 × 10 mm") > 0);
        app.click("inspect:isolate");
        assert!(app.has("inspect:restore") && !app.has("inspect:pair"));
        assert_eq!(
            app.state
                .borrow()
                .session()
                .scene()
                .iter()
                .filter(|e| e.visible)
                .count(),
            1
        );
        app.click("inspect:restore");
        app.click("inspect:pair");
        assert!(!app.handle("inspect:isolate").enabled);
        assert_eq!(app.text_count("Centre distance"), 2);
        assert!(app.text_count("50.00 mm") > 0);
        assert_eq!(app.text_count("Centres   "), 0);
        assert!(app.has("context:close_measure"));
        let multi = app.handle("tool:isolate");
        assert!(!multi.enabled);
        assert_eq!((multi.x, multi.width), (isolate.x, isolate.width));
        assert!(!app.has("inspector:metrics"));
        app.click("inspector:details");
        assert!(app.text_count("4000.000 mm³") > 0);
        assert!(app.has("inspector:sweep:run"));
        app.click("inspector:details");
        assert!(!app.has("inspector:sweep:run"));
        assert!(app.text_count("Origin · f2") > 0 && app.text_count("Origin · f3") > 0);
        assert!(!app.has("history"));
        app.click("workspace:history");
        assert!(app.has("history"));
        app.click("workspace:history");
        assert!(!app.has("history"));
        app.click("workspace:code");
        assert!(app.has("source:step"));
        assert_eq!(
            app.call("observe.rust_dsl", json!({})).unwrap()["complete"],
            false
        );
        app.call("ui.switch_tab", json!({"index":0})).unwrap();
        assert_eq!(app.call("observe.document", json!({})).unwrap(), prior);
    });
}

#[test]
fn start_keeps_the_wordmark_centered_and_the_appearance_controls_together() {
    let mut a = Mounted::sized(Workbench::at_start(), 1440., 887.);
    for (width, height) in [(1440., 887.), (1440., 720.), (640., 520.), (960., 720.)] {
        a.resize(width, height);
        for button in ["appbar:theme", "workspace:system"] {
            let mark = a.handle("appbar:brand");
            assert!((mark.x + mark.width / 2. - width / 2.).abs() <= 1.);
            let inset = if width < 850. { 28. } else { 45. };
            assert!(
                (mark.y + mark.height / 2. - height + inset).abs() <= 1.,
                "{mark:?}"
            );
            let sys = a.handle("workspace:system");
            let toggle = a.handle("appbar:theme");
            assert_eq!(sys.y, toggle.y);
            assert_eq!(sys.height, toggle.height);
            assert!(toggle.height >= 30. && toggle.x + toggle.width <= width - 24.);
            assert!((toggle.x - sys.x - sys.width - 1.).abs() <= 1.);
            assert!(!a.has("appbar:switcher"));
            a.click(button);
        }
    }
}

#[test]
fn the_reference_and_bore_controls_follow_the_same_live_model() {
    let mut a = Mounted::sized(Workbench::at_start(), 1440., 887.);
    a.click("start:plate");
    let volume = |a: &mut Mounted| {
        a.call("observe.report", json!({})).unwrap()["volume"]
            .as_f64()
            .unwrap()
    };
    let original = volume(&mut a);
    a.click("workspace:motor");
    assert_eq!(volume(&mut a), original);
    a.click("nav:measure");
    a.click("tool:select");
    assert!(a.has("context:edit_bore"));
    a.click("tree:bore:f1");
    assert_eq!(a.input_value("dimension:diameter:input"), "21.0");
    assert!(a.text_count("Interference") > 0);
    assert!(a.text_count("-0.50 mm") > 0);
    a.click("dimension:try");
    assert_eq!(a.input_value("dimension:diameter:input"), "22.4");
    assert!(a.text_count("Clearance") > 0);
    assert!(a.text_count("+0.20 mm") > 0);
    assert!(volume(&mut a) < original);
    a.click("appbar:undo");
    assert_eq!(a.input_value("dimension:diameter:input"), "21.0");
    assert!(a.text_count("Interference") > 0);
    assert!(a.text_count("-0.50 mm") > 0);
    assert_eq!(volume(&mut a), original);
    a.click("operation:bore:f1");
    a.submit("dimension:diameter:input", "22");
    assert_eq!(a.input_value("dimension:diameter:input"), "22.0");
    assert!(a.text_count("Line to line") > 0);
    assert!(a.text_count("+0.00 mm") > 0);
    a.click("appbar:undo");
    assert_eq!(volume(&mut a), original);
}

#[test]
fn workspace_tabs_and_common_tools_keep_their_compact_targets() {
    let mut a = Mounted::sized(Workbench::at_start(), 1440., 887.);
    a.click("start:plate");
    for id in ["workspace:code", "workspace:review", "workspace:model"] {
        a.click(id);
        for (name, x) in [
            ("workspace:model", 622.5),
            ("workspace:code", 687.5),
            ("workspace:review", 752.5),
        ] {
            let h = a.handle(name);
            assert!(
                (h.x - x).abs() <= 0.5 && (h.width - 65.).abs() <= 0.5,
                "{h:?}"
            );
        }
        let canvas = a.handle("viewport");
        let tag = a.handle("gizmo:radius");
        assert!(
            tag.x >= canvas.x && tag.x + tag.width <= canvas.x + canvas.width,
            "{tag:?}"
        );
    }
    for name in [
        "appbar:undo",
        "tool:select",
        "toolbar:sketch.begin",
        "toolbar:doc.cut_hole",
        "toolbar:ui.toggle_measure",
        "tool:palette",
        "tool:box",
        "tool:section",
        "tool:style",
    ] {
        let h = a.handle(name);
        assert!(
            (h.y - 41.5).abs() <= 0.5 && (h.height - 25.).abs() <= 0.5,
            "{h:?}"
        );
    }
    let before = a.state.borrow().session().revision();
    a.click("tool:style");
    assert_eq!(a.state.borrow().session().revision(), before);
}

#[test]
fn a_dimension_pair_previews_a_centered_rectangle_then_accepts_depth_in_one_undo() {
    let mut a = Mounted::sized(Workbench::new(), 1440., 887.);
    a.call("sketch.begin", json!({})).unwrap();
    a.call("sketch.input", json!({"value":"8×4","commit":false}))
        .unwrap();
    assert!(a.has("sketch:dim") && a.has("sketch:height"));
    assert!(!a.has("dock:split"));
    assert!(a.text_count("Closed profile") > 0 && a.text_count("32.00 mm²") > 0);
    let start = a.handle("sketch:tool:line").x;
    assert!(!a.has("sketch:next") && !a.has("sketch:previous"));
    assert!(!a.has("sketch:typed:input"));
    assert_eq!(a.input_value("profile:typed:input"), "8×4");
    a.click("workspace:side");
    assert!(!a.has("profile:typed:input"));
    assert!(a.handle("sketch:typed").x >= a.handle("sketch:bar").x);
    assert_eq!(a.input_value("sketch:typed:input"), "8×4");
    a.click("workspace:side");
    assert_eq!(a.input_value("profile:typed:input"), "8×4");
    assert_eq!(a.handle("viewport:nav").height, 31.);
    a.click("context:navigation");
    assert!(a.has("nav:grid"));
    assert!((a.handle("sketch:tool:line").x - start).abs() < 1.);
    a.click("sketch:close");
    assert!(a.state.borrow().session().features().is_empty());
    assert!(a.call("sketch.input", json!({"value":"-3"})).is_err());
    a.submit("profile:typed:input", "3");
    let report = a.call("observe.report", json!({})).unwrap();
    assert!((report["volume"].as_f64().unwrap() - 96.).abs() < 1e-6);
    let bounds = a.state.borrow().session().scene_bounds().unwrap();
    assert!(bounds.center().x.abs() < 1e-5 && bounds.center().y.abs() < 1e-5);
    a.click("appbar:undo");
    assert!(a.state.borrow().session().features().is_empty());
}

#[test]
fn canvas_tracks_workspace_and_window_without_overwriting_manual_widths() {
    let mut a = Mounted::sized(Workbench::at_start(), 1440., 887.);
    a.click("start:plate");
    for (mode, origin, width, height) in [
        ("code", 0., 950., 792.),
        ("review", 0., 1152., 756.),
        ("model", 209., 986., 756.),
    ] {
        a.click(&format!("workspace:{mode}"));
        let canvas = a.handle("viewport");
        assert_eq!(
            [canvas.x, canvas.y, canvas.width, canvas.height],
            [origin, 72., width, height]
        );
        let views = a.handle("viewport:views");
        assert!((views.x + views.width / 2. - origin - width / 2.).abs() <= 1.);
        assert_eq!(views.y, 82.);
    }
    a.resize(1280., 720.);
    assert_eq!(a.handle("viewport").width, 859.);
    a.resize(1024., 680.);
    assert_eq!(a.handle("viewport").width, 607.);
}

#[test]
fn inspector_folds_and_source_split_preserve_the_selected_bore() {
    let mut a = Mounted::sized(Workbench::at_start(), 1440., 887.);
    a.click("start:plate");
    assert!(!a.has("dock:split"));
    let before = a.call("observe.document", json!({})).unwrap();
    assert!(a.text_count("10,617.84 mm³") > 0);
    a.click("inspector:blank");
    assert!(!a.has("dimension:width:input"));
    a.click("inspector:blank");
    assert!(a.has("dimension:width:input"));
    a.click("properties:metrics");
    assert_eq!(a.text_count("10,617.84 mm³"), 0);
    a.click("properties:metrics");
    assert!(a.text_count("10,617.84 mm³") > 0);
    a.click("inspector:fit");
    assert_eq!(a.text_count("Radial clearance"), 0);
    a.click("inspector:fit");
    assert!(a.text_count("Radial clearance") > 0);
    a.click("bore:source");
    assert!(a.has("dock:split") && !a.has("panel:properties"));
    a.click("dock:split");
    assert!(a.has("panel:properties") && a.has("text:pane"));
    assert!(a.has("dimension:diameter:input"));
    a.click("dock:split");
    assert!(a.has("text:pane") && !a.has("panel:properties"));
    a.click("source:inspector");
    assert!(a.has("dimension:diameter:input") && !a.has("dock:split"));
    assert_eq!(a.call("observe.document", json!({})).unwrap(), before);
}

#[test]
fn plate_dimensions_change_the_solid_and_undo_once() {
    let mut a = Mounted::sized(Workbench::at_start(), 1440., 887.);
    a.click("start:plate");
    let volume = |a: &mut Mounted| {
        a.call("observe.report", json!({})).unwrap()["volume"]
            .as_f64()
            .unwrap()
    };
    let original = volume(&mut a);
    let undo = a.state.borrow().session().undo_depth();
    a.submit("dimension:width:input", "-8");
    assert_eq!(volume(&mut a), original);
    assert_eq!(a.state.borrow().session().undo_depth(), undo);
    for (key, next, expected) in [
        ("width", "48", original + 2. * 46. * 6.),
        ("height", "50", original + 4. * 46. * 6.),
        ("thickness", "8", original * 8. / 6.),
    ] {
        let input = format!("dimension:{key}:input");
        let prior = a.input_value(&input).to_owned();
        a.click(&format!("dimension:{key}:edit"));
        a.submit(&input, next);
        assert!(
            (volume(&mut a) - expected).abs() < 1e-5,
            "{key} {}",
            volume(&mut a)
        );
        assert_eq!(a.input_value(&input), format!("{next}.0"));
        assert_eq!(a.state.borrow().session().undo_depth(), undo + 1);
        if key == "thickness" {
            let state = a.state.borrow();
            let doc = state.session();
            assert_eq!(doc.evaluated_parameters()["thickness"], 8.);
            assert_eq!(doc.evaluated_bindings()["h1.above"], 4.);
            assert_eq!(doc.evaluated_bindings()["h1.below"], 4.);
        }
        a.click("appbar:undo");
        assert_eq!(a.input_value(&input), prior);
        assert_eq!(volume(&mut a), original);
    }
}

#[test]
fn adaptive_sketch_keeps_tools_fixed_and_scopes_actions_to_the_whole_selection() {
    for w in [640., 800., 960., 1180., 1440.] {
        let mut a = Mounted::sized(Workbench::new(), w, 720.);
        a.call("sketch.begin", json!({"tool":"center_rect","plane":"xy"}))
            .unwrap();
        let line = a.handle("sketch:tool:line");
        let bar = a.handle("sketch:bar");
        for name in [
            "sketch:tool:slot",
            "sketch:snap",
            "sketch:auto_constrain",
            "sketch:typed",
        ] {
            let b = a.handle(name);
            if b.y < 72. {
                assert!(b.x + b.width <= bar.x + bar.width + 1., "{w} {b:?} {bar:?}");
            }
        }
        assert!(a.has("sketch:plane:xy") && !a.has("sketch:offset"));
        for v in ["0,0", "32x20"] {
            a.call("sketch.input", json!({"value":v})).unwrap();
        }
        assert!(a.text_count("DOF 8") > 0);
        assert!(a.has("sketch:offset") && !a.has("sketch:plane:xy"));
        a.call("sketch.select_segment", json!({"segment":0}))
            .unwrap();
        assert!(a.has("sketch:constrain:dist") && !a.has("sketch:constrain:parallel"));
        assert!(a.text_count("1 selected") > 0);
        a.call("sketch.select_segment", json!({"segment":2}))
            .unwrap();
        assert!(!a.has("sketch:constrain:h") && !a.has("sketch:constrain:radius"));
        assert!(!a.has("sketch:typed"));
        let viewport = a.handle("viewport");
        for name in [
            "sketch:constrain:eq",
            "sketch:constrain:parallel",
            "sketch:constrain:perpendicular",
            "sketch:clear",
            "context:navigation",
        ] {
            let b = a.handle(name);
            assert!(
                b.x >= viewport.x && b.x + b.width <= viewport.x + viewport.width,
                "{w} {b:?} {viewport:?}"
            );
        }
        assert_eq!(a.handle("sketch:tool:line").x, line.x);
        a.click("sketch:constrain:parallel");
        assert!(a.text_count("DOF 7") > 0 && !a.has("sketch:constrain:parallel"));
        assert!(!a.has("sketch:constrain:perpendicular"));
        if a.has("inspector:sketch") {
            assert!(a.text_count("32.00 mm") >= 2);
            a.click("sketch:relation:remove:0");
            assert!(a.has("sketch:constrain:parallel"));
            a.click("sketch:undo");
            assert!(a.has("sketch:relation:locate:0"));
        }
        a.click("sketch:undo");
        assert!(a.has("sketch:constrain:parallel") && a.text_count("DOF 8") > 0);
        a.call("sketch.select_segment", json!({"segment":1}))
            .unwrap();
        assert!(!a.has("sketch:constrain:parallel") && !a.has("sketch:constrain:h"));
        a.click("sketch:clear");
        assert!(a.has("sketch:offset"));
    }
}

#[test]
fn sketch_conflict_locates_user_relations_even_when_fixed_points_are_emitted_first() {
    let mut a = app();
    a.call("sketch.begin", json!({"tool":"center_rect"}))
        .unwrap();
    for v in ["0,0", "32x20"] {
        a.call("sketch.input", json!({"value":v})).unwrap();
    }
    for c in [
        json!({"kind":"parallel","segment":0,"other_segment":2}),
        json!({"kind":"fixed","vertex":0,"x":-16.,"y":-10.}),
        json!({"kind":"distance","points":[0,1],"value":32.}),
        json!({"kind":"fixed","vertex":1,"x":25.,"y":-10.}),
    ] {
        a.call("sketch.constrain", c).unwrap();
    }
    assert!(a.has("inspector:sketch:conflicts") && !a.has("sketch:close"));
    assert!(!a.has("inspector:conflict:0"));
    for i in [1, 2, 3] {
        assert!(a.has(&format!("inspector:conflict:{i}")), "{i}");
    }
    a.click("sketch:relation:locate:2");
    assert!(a.text_count("1 selected") > 0);
    a.click("sketch:relation:remove:3");
    assert!(!a.has("inspector:sketch:conflicts"));
    assert!(a.keyboard_chord("mod+z"));
    assert!(a.has("inspector:sketch:conflicts"));
    a.click("appbar:undo");
    assert!(!a.has("inspector:sketch:conflicts"));
}

#[test]
fn sketch_selects_arc_relations_and_preserves_formula_when_an_earlier_relation_is_removed() {
    let mut a = app();
    a.call("sketch.begin", json!({"tool":"slot"})).unwrap();
    for v in ["0,0", "32x10"] {
        a.call("sketch.input", json!({"value":v})).unwrap();
    }
    a.call("sketch.select_segment", json!({"segment":1}))
        .unwrap();
    assert!(a.has("sketch:constrain:radius") && !a.has("sketch:constrain:h"));
    a.call("sketch.select_segment", json!({"segment":3}))
        .unwrap();
    assert!(a.has("sketch:constrain:concentric") && a.has("sketch:constrain:eq"));
    a.call("sketch.select_segment", json!({"segment":3}))
        .unwrap();
    a.call("sketch.select_segment", json!({"segment":0}))
        .unwrap();
    assert!(a.has("sketch:constrain:tangent") && !a.has("sketch:constrain:parallel"));
    assert_eq!(
        a.call("ui.escape", json!({})).unwrap()["escaped"],
        "sketch_selection"
    );
    a.call("sketch.select_segment", json!({"segment":0}))
        .unwrap();
    a.click("sketch:constrain:h");
    assert!(!a.has("sketch:constrain:v"));
    a.call("sketch.input", json!({"value":"=16*2"})).unwrap();
    a.click("sketch:relation:remove:0");
    a.click("sketch:relation:locate:0");
    assert_eq!(a.input_value("profile:typed:input"), "=16*2");
    assert_eq!(
        a.call("ui.escape", json!({})).unwrap()["escaped"],
        "sketch_input"
    );
    assert!(a.has("sketch:clear"));
}

#[test]
fn sdk_activates_only_the_current_sketch_suggestions_and_undo_restores_them() {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentErrorCode, AgentStep};
    let (mut harness, state) =
        AgentCoreHarness::mount_with_tokens(Some(cadio_app::theme::nsh::default_tokens()), || {
            let mut w = Workbench::new();
            w.set_focus_mode(false);
            w.call("sketch.begin", json!({"tool":"center_rect"}))
                .unwrap();
            for v in ["0,0", "32x20"] {
                w.call("sketch.input", json!({"value":v})).unwrap();
            }
            for i in [0, 2] {
                w.call("sketch.select_segment", json!({"segment":i}))
                    .unwrap();
            }
            let state = std::rc::Rc::new(std::cell::RefCell::new(w));
            (
                cadio_app::shell_nsh::workbench(state.clone(), signal(0), view()),
                state,
            )
        });
    let mut press =
        |name: &str| harness.act(&[AgentStep::new(format!("cadio.sketch:{name}"), "press")]);
    let dof = || {
        state
            .borrow_mut()
            .call("observe.sketch", json!({}))
            .unwrap()
            .result["dof"]
            .clone()
    };
    assert_eq!(
        press("constrain:h")[0].error,
        Some(AgentErrorCode::NotFound)
    );
    assert!(press("constrain:parallel")[0].ok);
    assert_eq!(dof(), 7);
    assert_eq!(
        press("constrain:perpendicular")[0].error,
        Some(AgentErrorCode::NotFound)
    );
    assert!(press("undo")[0].ok);
    assert_eq!(dof(), 8);
    assert!(press("constrain:parallel")[0].ok);
    assert!(press("clear")[0].ok);
    assert!(press("offset")[0].ok);
    assert!(state.borrow().session().features().is_empty());
}

#[test]
fn adaptive_rows_fit_without_scrolling_and_release_inactive_controls() {
    let mut a = Mounted::sized(Workbench::new(), 640., 620.);
    assert!(a.has("tool:import") && !a.has("toolbar:dropdown:boolean"));
    a.call("doc.create_body", json!({})).unwrap();
    for width in [640., 800., 850., 940., 960., 1180., 1280., 1440.] {
        a.resize(width, 720.);
        for (mode, last) in [
            ("model", "toolbar:ui.drawing_view"),
            ("code", "tool:style"),
            ("review", "tool:style"),
        ] {
            a.click(&format!("workspace:{mode}"));
            let end = a.handle(last);
            let more = a.handle("workspace:ribbon");
            assert!(
                end.x + end.width <= more.x + 0.5 && more.x + more.width < width - 35.,
                "{width} {mode} {end:?} {more:?}"
            );
            assert_eq!(a.has("source:mode:rust"), mode == "code");
            assert_eq!(a.has("agent:filter:all"), mode == "review");
            assert_eq!(a.has("toolbar:doc.cut_hole"), mode == "model");
        }
        a.click("workspace:model");
        a.click("toolbar:ui.drawing_view");
        assert!(!a.has("toolbar:drawing.zoom_in"));
        let dxf = a.handle("drawing:export_dxf");
        assert!(
            dxf.x + dxf.width < a.handle("workspace:ribbon").x,
            "{width} {dxf:?}"
        );
        a.click("drawing:close");
    }
}

#[test]
fn adaptive_face_changes_are_explicit_and_undo_together() {
    let mut a = app();
    a.call("doc.create_body", json!({})).unwrap();
    a.call("select.entity", json!({"entity":"f1"})).unwrap();
    assert!(!a.has("context:action:push"));
    a.call(
        "select.face",
        json!({"entity":"f1","index":2,"additive":true}),
    )
    .unwrap();
    assert!(!a.has("context:action:push"));
    a.click("tool:section");
    a.submit("section:offset", "2.75");
    assert_eq!(a.input_value("section:offset"), "2.75");
    a.click("section:close");
    a.call("select.face", json!({"entity":"f1","index":2}))
        .unwrap();
    assert!(a.has("context:action:sketch"));
    let before = a.call("observe.report", json!({})).unwrap()["volume"].clone();
    a.click("context:action:push");
    assert!(!a.has("context:action:push") && a.has("task:push_pull:distance"));
    a.click("task:push_pull:choose:move");
    assert!(a.has("task:push_pull:dz") && !a.has("task:push_pull:distance"));
    assert_eq!(a.input_value("task:push_pull:dz:input"), "1.0");
    a.submit("task:push_pull:dz:input", "2.5");
    assert_eq!(a.input_value("task:push_pull:dz:input"), "2.5");
    a.click("task:push_pull:choose:offset");
    a.submit("task:push_pull:distance:input", "1.25");
    assert!(a.state.borrow().task_preview_scene().is_some());
    assert_eq!(
        a.call("observe.report", json!({})).unwrap()["volume"],
        before
    );
    a.click("context:action:apply");
    assert_ne!(
        a.call("observe.report", json!({})).unwrap()["volume"],
        before
    );
    a.click("appbar:undo");
    assert_eq!(
        a.call("observe.report", json!({})).unwrap()["volume"],
        before
    );
}

#[test]
fn adaptive_subtraction_uses_pick_order_and_cancel_leaves_the_program_intact() {
    let mut a = app();
    for width in [10., 16.] {
        a.call("doc.create_body", json!({"width":width})).unwrap();
    }
    a.call("select.entity", json!({"entity":"f2"})).unwrap();
    a.call("select.entity", json!({"entity":"f1","additive":true}))
        .unwrap();
    a.click("context:action:difference");
    assert_eq!(a.text_count("f2  −  f1"), 1);
    a.click("context:action:cancel");
    assert_eq!(a.state.borrow().session().program().len(), 2);
}

#[test]
fn adaptive_sdk_can_preview_a_face_and_cannot_reuse_a_stale_suggestion() {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentErrorCode, AgentStep};
    let (mut sdk, state) =
        AgentCoreHarness::mount_with_tokens(Some(cadio_app::theme::nsh::default_tokens()), || {
            let mut w = Workbench::new();
            w.set_focus_mode(false);
            w.call("doc.create_body", json!({})).unwrap();
            w.call("select.face", json!({"entity":"f1","index":2}))
                .unwrap();
            let state = std::rc::Rc::new(std::cell::RefCell::new(w));
            (
                cadio_app::shell_nsh::workbench(state.clone(), signal(0), view()),
                state,
            )
        });
    let mut press = |key: &str| {
        sdk.act(&[AgentStep::new(
            format!("cadio.context:action:{key}"),
            "press",
        )])
    };
    assert!(press("push")[0].ok);
    assert!(state.borrow().task_preview_scene().is_some());
    assert_eq!(press("push")[0].error, Some(AgentErrorCode::NotFound));
    assert!(press("cancel")[0].ok);
    assert!(state.borrow().task_preview_scene().is_none());
    assert_eq!(state.borrow().session().program().len(), 1);
}

#[test]
fn adaptive_blends_distinguish_body_indices_from_vertical_edge_positions() {
    use cadio_viewer::{EntityId, Pick, PickKind};
    for vertical in [true, false] {
        let mut w = Workbench::new();
        w.call("doc.create_body", json!({})).unwrap();
        let body = w.session().features()[0].body.as_ref().unwrap();
        let verticals = cadio_kernel::fillet::vertical_edges(body);
        let index = body
            .edges
            .iter()
            .position(|edge| verticals.contains(&edge.id) == vertical)
            .unwrap();
        let position = verticals
            .iter()
            .position(|edge| *edge == body.edges[index].id);
        w.session_mut().view_mut().selection_mut().apply_box(
            vec![Pick {
                entity: EntityId::new("f1"),
                kind: PickKind::Edge,
                index,
                depth: 0.,
            }],
            false,
        );
        let mut a = Mounted::new(w);
        let variable = a.handle("context:action:variable").params.unwrap();
        assert_eq!(variable["params"]["edges"], json!([index]));
        let chamfer = a.handle("context:action:chamfer").params.unwrap();
        assert_eq!(chamfer["edges"], json!([index]));
        assert_eq!(a.has("context:action:fillet"), vertical);
        if let Some(position) = position {
            assert_eq!(
                a.handle("context:action:fillet").params.unwrap()["params"]["edges"],
                json!([position])
            );
        }
    }
}

#[test]
fn scroll_containers_match_content_extent_at_retina_scale() {
    let mut reference: std::collections::BTreeMap<String, (f32, f32)> = Default::default();
    for scale in [1.0_f32, 2.0_f32] {
        let mut w = Workbench::new();
        w.call(
            "doc.load_text",
            json!({"text": include_str!("../../../../examples/gallery/motor_plate.cadio")}),
        )
        .unwrap();
        let a = Mounted::scaled(w, 1440., 900., scale);
        let report = a.scroll_report();
        assert!(!report.is_empty(), "expected mounted scroll containers");
        for (_, label, _frame, content, cw, ch) in report {
            if label == "browser" || label == "panel:properties" {
                assert!(
                    (content.height.0 - ch).abs() <= 2.0,
                    "scale={scale} {label}: scroll content height ({}) diverged from child height ({ch})",
                    content.height.0
                );
                if scale == 1.0 {
                    reference.insert(label, (content.width.0, content.height.0));
                } else if let Some(&(w1, h1)) = reference.get(&label) {
                    assert!(
                        (content.width.0 - w1).abs() <= 1.0 && (content.height.0 - h1).abs() <= 1.0,
                        "Retina scale={scale} must not double-scale scroll extent for {label}: 1x=({w1},{h1}), 2x=({},{})",
                        content.width.0,
                        content.height.0
                    );
                }
            } else if label == "history" {
                assert!(
                    (content.width.0 - cw).abs() <= 2.0,
                    "scale={scale} {label}: horizontal scroll content width ({}) diverged from child width ({cw})",
                    content.width.0
                );
            }
        }
    }
}
