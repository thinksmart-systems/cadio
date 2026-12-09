//! Real-click parity and mouse propagation tests across all interactive Shell surfaces:
//! Ribbon tabs/tiles/menus, App Bar quick-access & document switcher, Start Surface &
//! Recovery Bar & Picker backdrop, Feature Tree & context menu, ViewCube (`88 px` alignment)
//! & Nav Bar, Right-Rail Inspector/Code tabs, History strip, Status Bar, Confirm Bar, and Task dialogs.

use std::path::PathBuf;

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_app::session::program;
use cadio_viewer::NamedView;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};
use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cadio-click-parity-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_window(
    app_cx: &mut TestAppContext,
    width: f32,
    height: f32,
    dark: bool,
    recovery: bool,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = app_cx.open_window(size(px(width), px(height)), |window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::with_dark_and_recovery(dark, recovery, window, cx);
        shell.set_frame_pump(false);
        shell.report_scale(1.0);
        shell
    });
    let mut visual = VisualTestContext::from_window(handle.into(), app_cx);
    let focus = handle
        .update(&mut visual, |shell, _, _| shell.focus_handle())
        .expect("shell focus");
    visual.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    (handle, visual)
}

fn frame(visual: &mut VisualTestContext) {
    visual.update(|window, cx| window.render_frame(cx));
}

fn call(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
        .expect("shell update");
    frame(visual);
    out
}

fn press(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    name: &str,
) -> Result<Value, Value> {
    call(visual, handle, "system.press", json!({ "name": name }))
}

fn snapshot(visual: &mut VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    snapshot(visual)
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    snapshot(visual).iter().any(|h| h.name == name)
}

fn centre(h: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    point(px(h.x + h.width * 0.5), px(h.y + h.height * 0.5))
}

fn click_at(
    visual: &mut VisualTestContext,
    pt: gpui_kit::Point<gpui_kit::Pixels>,
    button: MouseButton,
) {
    let mods = Modifiers::default();
    visual.simulate_mouse_down(pt, button, mods);
    visual.simulate_mouse_up(pt, button, mods);
    frame(visual);
}

fn click_handle(visual: &mut VisualTestContext, name: &str) {
    let target = find_handle(visual, name);
    click_at(visual, centre(&target), MouseButton::Left);
}

fn right_click_handle(visual: &mut VisualTestContext, name: &str) {
    let target = find_handle(visual, name);
    click_at(visual, centre(&target), MouseButton::Right);
}

fn yaw_delta(a: f32, b: f32) -> f32 {
    let diff = (a - b).rem_euclid(std::f32::consts::TAU);
    diff.min(std::f32::consts::TAU - diff)
}

fn expected_angles(view: NamedView) -> (f32, f32) {
    let mut cam = cadio_viewer::CameraState::default();
    cam.set_named_view(view);
    (cam.yaw(), cam.pitch())
}

#[gpui_kit::test]
fn click_parity_ribbon_tabs_tiles_and_boolean_split(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);

    // Ribbon tabs: real clicks match `system.press` transitions.
    for (tab_handle, expected_section) in [
        ("ribbon:tab:View", "ribbon:section:Orient"),
        ("ribbon:tab:Inspect", "ribbon:section:Panels"),
        ("ribbon:tab:Model", "ribbon:section:Sketch"),
    ] {
        click_handle(&mut visual, tab_handle);
        assert!(
            has_handle(&mut visual, expected_section),
            "real click on `{tab_handle}` must activate `{expected_section}`"
        );
    }
    for (tab_handle, expected_section) in [
        ("ribbon:tab:View", "ribbon:section:Orient"),
        ("ribbon:tab:Inspect", "ribbon:section:Panels"),
        ("ribbon:tab:Model", "ribbon:section:Sketch"),
    ] {
        press(&mut visual, &handle, tab_handle).expect("system.press ribbon tab");
        assert!(
            has_handle(&mut visual, expected_section),
            "system.press on `{tab_handle}` must activate `{expected_section}`"
        );
    }

    // Create two overlapping bodies: one via real click, one via `system.press`.
    click_handle(&mut visual, "toolbar:doc.create_body");
    let after_click_count = handle
        .update(&mut visual, |s, _, _| s.session().features().len())
        .expect("count");
    assert_eq!(after_click_count, 1);

    press(&mut visual, &handle, "toolbar:doc.create_cylinder").expect("press cylinder");
    let after_press_count = handle
        .update(&mut visual, |s, _, _| s.session().features().len())
        .expect("count");
    assert_eq!(after_press_count, 2);

    // Boolean split hero: create two overlapping profiles, select f1 + f2, click caret, click union.
    call(&mut visual, &handle, "doc.new", json!({ "discard": true }))
        .expect("reset for overlapping boolean");
    call(
        &mut visual,
        &handle,
        "doc.create_profile",
        json!({
            "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            "below": 5.0,
            "above": 5.0
        }),
    )
    .expect("overlapping box 1");
    call(
        &mut visual,
        &handle,
        "doc.create_profile",
        json!({
            "points": [[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]],
            "below": 1.0,
            "above": 9.0
        }),
    )
    .expect("overlapping box 2");
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "f1" }),
    )
    .expect("select f1");
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "f2", "additive": true }),
    )
    .expect("select f2");
    click_handle(&mut visual, "toolbar:dropdown:boolean");
    assert!(has_handle(&mut visual, "ribbon:menu:boolean"));
    click_handle(&mut visual, "toolbar:doc.combine_union");
    assert!(!has_handle(&mut visual, "ribbon:menu:boolean"));
    let count_after_union = handle
        .update(&mut visual, |s, _, _| s.session().features().len())
        .expect("union feature");
    assert_eq!(count_after_union, 3);

    // View tab toggles: compare real click vs `system.press`.
    click_handle(&mut visual, "ribbon:tab:View");
    let grid_0 = call(&mut visual, &handle, "observe.ui", json!({})).expect("ui")["grid"]
        .as_bool()
        .expect("grid bool");
    click_handle(&mut visual, "toolbar:view.toggle_grid");
    let grid_1 = call(&mut visual, &handle, "observe.ui", json!({})).expect("ui")["grid"]
        .as_bool()
        .expect("grid bool");
    assert_ne!(grid_0, grid_1, "real click must toggle grid");
    press(&mut visual, &handle, "toolbar:view.toggle_grid").expect("press grid toggle");
    let grid_2 = call(&mut visual, &handle, "observe.ui", json!({})).expect("ui")["grid"]
        .as_bool()
        .expect("grid bool");
    assert_eq!(grid_2, grid_0, "press must toggle grid back identically");

    // Contextual Sketch & Drawing tabs via real clicks.
    click_handle(&mut visual, "ribbon:tab:Model");
    click_handle(&mut visual, "toolbar:sketch.begin");
    assert!(has_handle(&mut visual, "ribbon:tab:Sketch"));
    click_handle(&mut visual, "toolbar:sketch.tool:rect");
    let tool_after_click = handle
        .update(&mut visual, |s, _, _| {
            s.sketch_tool().map(|t| t.as_str().to_owned())
        })
        .expect("tool");
    assert_eq!(tool_after_click.as_deref(), Some("rect"));
    click_handle(&mut visual, "toolbar:sketch.cancel");
    assert!(!has_handle(&mut visual, "ribbon:tab:Sketch"));

    click_handle(&mut visual, "ribbon:tab:View");
    click_handle(&mut visual, "toolbar:ui.drawing_view");
    assert!(has_handle(&mut visual, "ribbon:tab:Drawing"));
    assert!(has_handle(&mut visual, "drawing:view"));
    click_handle(&mut visual, "toolbar:drawing.close");
    assert!(!has_handle(&mut visual, "ribbon:tab:Drawing"));
}

#[gpui_kit::test]
fn click_parity_appbar_quick_access_and_switcher(app_cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("appbar");
    let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);

    // Theme toggle parity: real click vs `system.press`.
    assert_eq!(
        call(&mut visual, &handle, "observe.ui", json!({})).expect("ui")["theme"],
        json!("dark")
    );
    click_handle(&mut visual, "appbar:theme");
    assert_eq!(
        call(&mut visual, &handle, "observe.ui", json!({})).expect("ui")["theme"],
        json!("light")
    );
    press(&mut visual, &handle, "appbar:theme").expect("press theme");
    assert_eq!(
        call(&mut visual, &handle, "observe.ui", json!({})).expect("ui")["theme"],
        json!("dark")
    );

    // `appbar:open` and `appbar:palette` open `picker`.
    click_handle(&mut visual, "appbar:open");
    assert!(has_handle(&mut visual, "picker"));
    call(&mut visual, &handle, "ui.escape", json!({})).expect("close picker");
    assert!(!has_handle(&mut visual, "picker"));

    click_handle(&mut visual, "appbar:palette");
    assert!(has_handle(&mut visual, "picker"));
    call(&mut visual, &handle, "ui.escape", json!({})).expect("close palette");
    assert!(!has_handle(&mut visual, "picker"));

    // `appbar:new_tab` creates a tab, `appbar:tab:0` switches back, `appbar:tab:close:1` closes it.
    click_handle(&mut visual, "appbar:new_tab");
    assert!(has_handle(&mut visual, "appbar:tab:1"));
    click_handle(&mut visual, "appbar:tab:0");
    assert_eq!(
        call(&mut visual, &handle, "observe.tabs", json!({})).expect("tabs")["active"],
        json!(0)
    );
    click_handle(&mut visual, "appbar:tab:close:1");
    assert!(!has_handle(&mut visual, "appbar:tab:1"));

    // `ui.switcher` still opens the switcher menu and `ui.escape` closes it.
    call(&mut visual, &handle, "ui.switcher", json!({})).expect("switcher");
    assert!(has_handle(&mut visual, "switcher"));
    assert!(has_handle(&mut visual, "switcher:new"));
    assert!(has_handle(&mut visual, "switcher:open"));
    call(&mut visual, &handle, "ui.escape", json!({})).expect("close switcher");
    assert!(!has_handle(&mut visual, "switcher"));

    // Undo / Redo parity between real clicks and `system.press`.
    click_handle(&mut visual, "toolbar:doc.create_body");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        1
    );
    click_handle(&mut visual, "appbar:undo");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        0
    );
    click_handle(&mut visual, "appbar:redo");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        1
    );
    press(&mut visual, &handle, "appbar:undo").expect("press undo");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        0
    );
    press(&mut visual, &handle, "appbar:redo").expect("press redo");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        1
    );

    // Save + Export popover parity.
    let doc_path = tmp.path("appbar_export.cadio");
    call(
        &mut visual,
        &handle,
        "doc.save",
        json!({ "path": doc_path.display().to_string() }),
    )
    .expect("initial save");
    click_handle(&mut visual, "toolbar:doc.create_cylinder");
    assert!(
        handle
            .update(&mut visual, |s, _, _| s.session().is_dirty())
            .unwrap()
    );
    click_handle(&mut visual, "appbar:save");
    assert!(
        !handle
            .update(&mut visual, |s, _, _| s.session().is_dirty())
            .unwrap(),
        "clicking appbar:save must save dirty document"
    );

    click_handle(&mut visual, "appbar:export");
    assert!(has_handle(&mut visual, "ribbon:menu:export"));
    click_handle(&mut visual, "toolbar:doc.export_step");
    assert!(!has_handle(&mut visual, "ribbon:menu:export"));
    assert!(doc_path.with_extension("step").is_file());
}

#[gpui_kit::test]
fn click_parity_start_surface_recovery_bar_and_picker_backdrop(app_cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("start_recovery");
    program::with_data_dir(&tmp.0, || {
        let saved_path = tmp.path("recent_part.cadio");

        // Seed a recent file and an autosave file.
        {
            let (seed_h, mut seed_v) = open_window(app_cx, 1280.0, 720.0, true, false);
            call(&mut seed_v, &seed_h, "doc.create_body", json!({})).expect("body");
            call(
                &mut seed_v,
                &seed_h,
                "doc.save",
                json!({ "path": saved_path.display().to_string() }),
            )
            .expect("save recent");
            call(&mut seed_v, &seed_h, "doc.new", json!({ "discard": true })).expect("new");
            call(&mut seed_v, &seed_h, "doc.create_cylinder", json!({})).expect("unsaved cyl");
            seed_h
                .update(&mut seed_v, |s, _, _| {
                    program::autosave(s.session()).expect("autosave")
                })
                .unwrap();
        }

        // Launch with recovery: verify `recovery` and `start` do not overlap and real click Discard works.
        let (h1, mut v1) = open_window(app_cx, 1280.0, 720.0, true, true);
        let start_h = find_handle(&mut v1, "start");
        let rec_h = find_handle(&mut v1, "recovery");
        assert!(
            start_h.y + start_h.height <= rec_h.y + 0.5
                || rec_h.y + rec_h.height <= start_h.y + 0.5,
            "start surface and recovery bar must not overlap: start={start_h:?} recovery={rec_h:?}"
        );
        assert!(has_handle(&mut v1, "start:recent:0"));

        click_handle(&mut v1, "recovery:discard");
        assert!(!std::path::Path::new(&program::autosave_path()).exists());
        assert!(!has_handle(&mut v1, "recovery:discard"));
        assert!(has_handle(&mut v1, "start"));

        // Click `start:build` -> begins pending body; click `panel:cancel` -> returns to start.
        click_handle(&mut v1, "start:build");
        assert!(
            h1.update(&mut v1, |s, _, _| s.session().pending().is_some())
                .unwrap()
        );
        click_handle(&mut v1, "panel:cancel");
        assert!(has_handle(&mut v1, "start"));

        // Click `start:open` -> opens picker; clicking picker backdrop must NOT leak to viewport!
        click_handle(&mut v1, "start:open");
        assert!(has_handle(&mut v1, "picker"));
        let cam_before = h1
            .update(&mut v1, |s, _, _| *s.session().view().camera())
            .unwrap();
        let vp_h = find_handle(&mut v1, "viewport");
        let backdrop_pt = point(px(vp_h.x + 24.0), px(vp_h.y + 24.0));
        click_at(&mut v1, backdrop_pt, MouseButton::Left);
        click_at(&mut v1, backdrop_pt, MouseButton::Right);
        assert!(
            !has_handle(&mut v1, "viewport:menu"),
            "right-click on picker backdrop must NOT open viewport:menu behind picker"
        );
        let cam_after = h1
            .update(&mut v1, |s, _, _| *s.session().view().camera())
            .unwrap();
        assert_eq!(cam_before, cam_after);

        // Close picker with Escape, then click `start:recent:0` -> opens recent file.
        call(&mut v1, &h1, "ui.escape", json!({})).expect("close picker");
        assert!(has_handle(&mut v1, "start:recent:0"));
        click_handle(&mut v1, "start:recent:0");
        let opened = h1
            .update(&mut v1, |s, _, _| s.session().path().map(str::to_owned))
            .unwrap();
        assert_eq!(
            opened.as_deref(),
            Some(saved_path.to_string_lossy().as_ref())
        );

        // Re-seed autosave and test `recovery:recover` via real click.
        call(&mut v1, &h1, "doc.new", json!({ "discard": true })).expect("new");
        call(&mut v1, &h1, "doc.create_cylinder", json!({})).expect("unsaved cyl");
        h1.update(&mut v1, |s, _, _| {
            program::autosave(s.session()).expect("autosave")
        })
        .unwrap();

        let (h2, mut v2) = open_window(app_cx, 1280.0, 720.0, true, true);
        click_handle(&mut v2, "recovery:recover");
        assert_eq!(
            h2.update(&mut v2, |s, _, _| s.session().features().len())
                .unwrap(),
            1
        );
        assert!(!has_handle(&mut v2, "recovery:recover"));
        assert!(!has_handle(&mut v2, "start"));
    });
}

#[gpui_kit::test]
fn click_parity_feature_tree_visibility_and_context_menu(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);
    call(&mut visual, &handle, "doc.create_body", json!({})).expect("f1");
    call(&mut visual, &handle, "doc.create_cylinder", json!({})).expect("f2");

    // Tree selection: real click vs `system.press`.
    click_handle(&mut visual, "tree:feature:f1");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().selected_feature_ids())
            .unwrap(),
        vec!["f1".to_owned()]
    );
    press(&mut visual, &handle, "tree:feature:f2").expect("press f2");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().selected_feature_ids())
            .unwrap(),
        vec!["f2".to_owned()]
    );

    // Tree visibility eye toggle stops propagation and toggles hidden without altering selection.
    click_handle(&mut visual, "tree:vis:f1");
    let (f1_hidden, selected) = handle
        .update(&mut visual, |s, _, _| {
            (
                s.session().features()[0].hidden,
                s.session().selected_feature_ids(),
            )
        })
        .unwrap();
    assert!(f1_hidden, "real click on tree:vis:f1 must hide f1");
    assert_eq!(
        selected,
        vec!["f2".to_owned()],
        "tree:vis:f1 click must stop propagation and preserve f2 selection"
    );
    press(&mut visual, &handle, "tree:vis:f1").expect("press vis toggle");
    let f1_hidden_after = handle
        .update(&mut visual, |s, _, _| s.session().features()[0].hidden)
        .unwrap();
    assert!(!f1_hidden_after);

    // Right-click feature row -> opens `tree:menu` -> click `tree:menu:suppress`.
    right_click_handle(&mut visual, "tree:feature:f2");
    assert!(has_handle(&mut visual, "tree:menu"));
    click_handle(&mut visual, "tree:menu:suppress");
    assert!(!has_handle(&mut visual, "tree:menu"));
    assert!(
        handle
            .update(&mut visual, |s, _, _| s.session().features()[1].suppressed)
            .unwrap(),
        "tree:menu:suppress must suppress f2"
    );
}

#[gpui_kit::test]
fn click_parity_viewcube_88px_alignment_and_nav_bar_propagation(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);
    call(&mut visual, &handle, "doc.create_body", json!({})).expect("f1");
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "f1" }),
    )
    .expect("select f1");

    // 88 px alignment check for ViewCube + F|T|R|Iso strip.
    let compass = find_handle(&mut visual, "viewport:compass");
    assert!(
        (compass.width - 88.0).abs() <= 0.5,
        "ViewCube width must be 88 px, got {}",
        compass.width
    );
    let front_btn = find_handle(&mut visual, "compass:front");
    let iso_btn = find_handle(&mut visual, "compass:iso");
    let left_pad = front_btn.x - compass.x;
    let right_pad = (compass.x + compass.width) - (iso_btn.x + iso_btn.width);
    assert!(
        front_btn.x >= compass.x
            && iso_btn.x + iso_btn.width <= compass.x + compass.width
            && (left_pad - right_pad).abs() <= 1.5,
        "F|T|R|Iso pills must align symmetrically inside 88 px compass: left={left_pad}, right={right_pad}"
    );

    // Parity across all 7 ViewCube / strip controls: real click vs `system.press`.
    for (name, expected_view) in [
        ("compass:front", NamedView::Front),
        ("compass:top", NamedView::Top),
        ("compass:right", NamedView::Right),
        ("compass:iso", NamedView::Iso),
        ("compass:x", NamedView::Right),
        ("compass:y", NamedView::Top),
        ("compass:z", NamedView::Front),
    ] {
        // Orbit away first so each named view actually moves the camera.
        call(
            &mut visual,
            &handle,
            "view.orbit",
            json!({ "yaw": 0.45, "pitch": -0.22 }),
        )
        .expect("orbit");
        click_handle(&mut visual, name);
        let cam_click = handle
            .update(&mut visual, |s, _, _| *s.session().view().camera())
            .unwrap();
        let (eyaw, epitch) = expected_angles(expected_view);
        assert!(
            yaw_delta(cam_click.yaw(), eyaw) < 1e-3 && (cam_click.pitch() - epitch).abs() < 1e-3,
            "real click on `{name}` did not reach {expected_view:?}"
        );

        call(
            &mut visual,
            &handle,
            "view.orbit",
            json!({ "yaw": 0.45, "pitch": -0.22 }),
        )
        .expect("orbit");
        press(&mut visual, &handle, name).expect("press compass");
        let cam_press = handle
            .update(&mut visual, |s, _, _| *s.session().view().camera())
            .unwrap();
        assert!(
            yaw_delta(cam_click.yaw(), cam_press.yaw()) < 1e-3
                && (cam_click.pitch() - cam_press.pitch()).abs() < 1e-3,
            "click and press diverged on `{name}`"
        );
    }

    // Nav bar buttons parity + container padding propagation stop.
    for btn in [
        "nav:projection",
        "nav:grid",
        "nav:measure",
        "nav:section",
        "nav:explode",
    ] {
        let before = call(&mut visual, &handle, "observe.ui", json!({})).expect("ui");
        click_handle(&mut visual, btn);
        let after_click = call(&mut visual, &handle, "observe.ui", json!({})).expect("ui");
        assert_ne!(
            before, after_click,
            "real click on `{btn}` must mutate UI state"
        );

        press(&mut visual, &handle, btn).expect("press nav");
        let after_press = call(&mut visual, &handle, "observe.ui", json!({})).expect("ui");
        // For toggles, pressing again returns to `before` (except explode open vs factor; check section/measure/grid/projection).
        if btn != "nav:explode" {
            assert_eq!(after_press, before, "`{btn}` click/press parity failed");
        }
    }

    // Open measure + section HUDs and verify right-click on HUD cards & nav container does NOT open `viewport:menu`.
    click_handle(&mut visual, "nav:measure");
    click_handle(&mut visual, "nav:section");
    let nav_h = find_handle(&mut visual, "viewport:nav");
    let nav_edge = point(px(nav_h.x + 2.0), px(nav_h.y + 2.0));
    let cam_before = handle
        .update(&mut visual, |s, _, _| *s.session().view().camera())
        .unwrap();
    click_at(&mut visual, nav_edge, MouseButton::Left);
    click_at(&mut visual, nav_edge, MouseButton::Right);
    assert!(
        !has_handle(&mut visual, "viewport:menu"),
        "right-click on viewport:nav padding must NOT open viewport:menu"
    );
    right_click_handle(&mut visual, "measure:bar");
    assert!(
        !has_handle(&mut visual, "viewport:menu"),
        "right-click on measure:bar must NOT open viewport:menu"
    );
    right_click_handle(&mut visual, "section:bar");
    assert!(
        !has_handle(&mut visual, "viewport:menu"),
        "right-click on section:bar must NOT open viewport:menu"
    );
    let cam_after = handle
        .update(&mut visual, |s, _, _| *s.session().view().camera())
        .unwrap();
    assert_eq!(cam_before, cam_after);
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().selected_feature_ids())
            .unwrap(),
        vec!["f1".to_owned()],
        "clicking nav padding must NOT clear selection"
    );
}

#[gpui_kit::test]
fn click_parity_right_rail_history_status_confirm_and_dialogs(app_cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("rail_status");
    program::with_data_dir(&tmp.0, || {
        let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);
        call(&mut visual, &handle, "doc.create_body", json!({})).expect("f1");
        call(&mut visual, &handle, "doc.create_body", json!({})).expect("f2");
        call(
            &mut visual,
            &handle,
            "select.entity",
            json!({ "entity": "f1" }),
        )
        .expect("select f1");

        // Right-rail tabs & metrics collapse & split toggle: real click vs `system.press`.
        click_handle(&mut visual, "source:mode:rust");
        assert!(has_handle(&mut visual, "text:pane"));
        click_handle(&mut visual, "source:mode:program");
        assert!(has_handle(&mut visual, "text:pane"));
        click_handle(&mut visual, "inspector:tab:inspector");
        assert!(!has_handle(&mut visual, "text:pane"));
        press(&mut visual, &handle, "source:mode:rust").expect("press rust tab");
        assert!(has_handle(&mut visual, "text:pane"));
        press(&mut visual, &handle, "inspector:tab:inspector").expect("press inspector tab");
        assert!(!has_handle(&mut visual, "text:pane"));

        click_handle(&mut visual, "inspector:metrics_toggle");
        assert!(!has_handle(&mut visual, "report:summary"));
        press(&mut visual, &handle, "inspector:metrics_toggle").expect("press metrics toggle");
        assert!(has_handle(&mut visual, "report:summary"));

        click_handle(&mut visual, "inspector:split");
        assert_eq!(
            find_handle(&mut visual, "inspector:split").params,
            Some(json!({ "split": false })),
            "clicking inspector:split enables split mode"
        );
        press(&mut visual, &handle, "inspector:split").expect("press split");
        assert_eq!(
            find_handle(&mut visual, "inspector:split").params,
            Some(json!({ "split": true })),
            "pressing inspector:split disables split mode"
        );

        // Status bar selection filter cycles both -> faces -> edges -> both.
        click_handle(&mut visual, "status:filter");
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s
                    .session()
                    .view()
                    .selection()
                    .filter())
                .unwrap(),
            cadio_viewer::PickFilter::Faces
        );
        click_handle(&mut visual, "status:filter");
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s
                    .session()
                    .view()
                    .selection()
                    .filter())
                .unwrap(),
            cadio_viewer::PickFilter::Edges
        );
        click_handle(&mut visual, "status:filter");
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s
                    .session()
                    .view()
                    .selection()
                    .filter())
                .unwrap(),
            cadio_viewer::PickFilter::Both
        );

        // History strip rollback parity: real click `history:f1` and `history:end` vs `system.press`.
        click_handle(&mut visual, "history:f1");
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().rollback())
                .unwrap(),
            1
        );
        assert!(has_handle(&mut visual, "history:end"));
        click_handle(&mut visual, "history:end");
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().rollback())
                .unwrap(),
            2
        );
        press(&mut visual, &handle, "history:start").expect("press history:start");
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().rollback())
                .unwrap(),
            0
        );
        press(&mut visual, &handle, "history:finish").expect("press history:finish");
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().rollback())
                .unwrap(),
            2
        );

        // Task dialog (`doc.fillet`) parity: `task:preview_toggle`, `task:banner:cancel`, `task:commit`.
        click_handle(&mut visual, "toolbar:doc.fillet");
        assert!(has_handle(&mut visual, "task:banner"));
        assert!(has_handle(&mut visual, "task:commit"));
        click_handle(&mut visual, "task:preview_toggle");
        let toggled_back =
            press(&mut visual, &handle, "task:preview_toggle").expect("press preview toggle");
        assert_eq!(
            toggled_back["result"]["open"],
            json!(true),
            "click turned preview off, so press toggles it back on"
        );
        click_handle(&mut visual, "task:banner:cancel");
        assert!(!has_handle(&mut visual, "task:banner"));

        click_handle(&mut visual, "toolbar:doc.fillet");
        click_handle(&mut visual, "task:commit");
        assert!(!has_handle(&mut visual, "task:banner"));
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().len())
                .unwrap(),
            2
        );
        assert!(
            handle
                .update(&mut visual, |s, _, _| {
                    s.session().features().iter().any(|f| f.fillet.is_some())
                })
                .unwrap(),
            "fillet must modify target body"
        );

        // Picker selection over a dirty tab opens in a new tab cleanly without losing dirty edits.
        let saved_path = tmp.path("confirm_parity.cadio");
        call(
            &mut visual,
            &handle,
            "doc.save",
            json!({ "path": saved_path.display().to_string() }),
        )
        .expect("save target");
        call(&mut visual, &handle, "doc.new", json!({ "discard": true })).expect("new unsaved");
        call(&mut visual, &handle, "doc.create_cylinder", json!({})).expect("dirty doc");
        call(
            &mut visual,
            &handle,
            "ui.picker_query",
            json!({ "query": "confirm_parity" }),
        )
        .expect("query picker");
        let focus = handle
            .update(&mut visual, |s, _, _| s.focus_handle())
            .unwrap();
        visual.update(|window, cx| window.focus(&focus, cx));
        visual.simulate_keystrokes("enter");
        frame(&mut visual);
        assert!(has_handle(&mut visual, "appbar:tab:1"));
        assert!(!has_handle(&mut visual, "confirm:open"));
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().path().map(str::to_owned))
                .unwrap()
                .as_deref(),
            Some(saved_path.to_string_lossy().as_ref())
        );

        // Close clean tab 1 and return to dirty tab 0, then verify confirm bar parity via `doc.open`.
        click_handle(&mut visual, "appbar:tab:close:1");
        assert!(!has_handle(&mut visual, "appbar:tab:1"));
        assert!(
            handle
                .update(&mut visual, |s, _, _| s.session().is_dirty()
                    && s.session().path().is_none())
                .unwrap(),
            "dirty tab 0 must remain preserved after closing tab 1"
        );

        let err = call(
            &mut visual,
            &handle,
            "doc.open",
            json!({ "path": saved_path.display().to_string() }),
        )
        .expect_err("direct doc.open over dirty doc asks first");
        assert_eq!(err["kind"], json!("refused"));
        assert!(has_handle(&mut visual, "confirm:cancel"));
        assert!(has_handle(&mut visual, "confirm:open"));
        click_handle(&mut visual, "confirm:cancel");
        assert!(!has_handle(&mut visual, "confirm:open"));
        assert!(
            handle
                .update(&mut visual, |s, _, _| s.session().path().is_none())
                .unwrap(),
            "confirm:cancel keeps dirty unsaved document"
        );

        let _ = call(
            &mut visual,
            &handle,
            "doc.open",
            json!({ "path": saved_path.display().to_string() }),
        );
        assert!(has_handle(&mut visual, "confirm:open"));
        click_handle(&mut visual, "confirm:open");
        assert!(!has_handle(&mut visual, "confirm:open"));
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().path().map(str::to_owned))
                .unwrap()
                .as_deref(),
            Some(saved_path.to_string_lossy().as_ref())
        );
    });
}
