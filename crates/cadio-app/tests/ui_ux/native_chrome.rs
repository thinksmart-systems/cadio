use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

fn app() -> Mounted {
    Mounted::sized(Workbench::new(), 1280., 720.)
}

#[test]
fn start_page_reflows_in_the_same_window() {
    let temp = super::tab_contract::TempDirGuard::new("resize-start");
    cadio_app::session::program::with_data_dir(&temp.0, || {
        let mut a = Mounted::sized(Workbench::at_start(), 1280., 1040.);
        for width in [1280., 640., 1040.] {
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

#[test]
fn unified_focus_chrome_has_no_pro_switcher_or_dead_docks() {
    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("workspace:focus"));
    assert!(!a.has("workspace:pro"));
    assert!(!a.has("workspace:model"));
    assert!(!a.has("workspace:code"));
    assert!(!a.has("workspace:review"));
    assert!(!a.has("card:browser"));
    assert!(!a.has("panel:properties"));
    assert!(!a.has("history"));
    assert!(a.has("appbar:switcher"));
    assert!(a.has("workspace:parts"));
    assert!(a.has("workspace:history_panel"));
    assert!(a.has("workspace:parameters"));
    assert!(a.has("focus:code_trigger"));
    assert!(a.has("appbar:topbar_export"));
    assert!(a.has("appbar:share"));
    assert!(a.has("appbar:palette"));
    assert!(a.has("appbar:theme"));
    let vp = a.handle("viewport");
    assert!(
        vp.width >= 1438. && vp.height >= 830.,
        "Unified Focus viewport must be full-bleed: {vp:?}"
    );
}

#[test]
fn the_theme_switches_by_command_and_says_which_way_it_went() {
    let mut a = app();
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
        a.node("status:bar"),
        status_before,
        "token-backed status bar should restyle without rebuilding"
    );
    a.call("ui.toggle_theme", json!({})).unwrap();
    assert_eq!(a.call("observe.ui", json!({})).unwrap()["theme"], "dark");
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
        blank.call("sketch.input", json!({"value":"8x4"})).unwrap();
        let volume = blank.call("observe.report", json!({})).unwrap()["volume"]
            .as_f64()
            .unwrap();
        assert!((volume - 96.).abs() < 1e-6);
        blank.call("doc.undo", json!({})).unwrap();
        assert!(blank.state.borrow().session().features().is_empty());
        drop(blank);

        let mut app = Mounted::sized(Workbench::at_start(), 1280., 720.);
        app.click("start:plate");
        assert!(app.state.borrow().session().path().is_none());
        assert!(!app.has("start:page"));
        assert_eq!(app.call("observe.tabs", json!({})).unwrap()["count"], 1);
        assert!(app.state.borrow().focus_mode());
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
