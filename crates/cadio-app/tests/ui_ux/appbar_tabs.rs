//! Wave 28 App Bar simplification & single-row multi-document tab integration tests.

use std::path::{Path, PathBuf};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::{HandleInfo, program};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cadio-w28-tabs-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn gallery_path(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join("gallery")
        .join(file)
        .canonicalize()
        .unwrap_or_else(|err| panic!("missing gallery `{file}`: {err}"))
}

fn open_window(
    app_cx: &mut TestAppContext,
    width: f32,
    height: f32,
    dark: bool,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = app_cx.open_window(size(px(width), px(height)), |window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::with_dark_and_recovery(dark, false, window, cx);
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
    let res = handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|err| err.to_json())
        })
        .expect("shell update");
    frame(visual);
    res
}

fn snapshot(visual: &mut VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(all: &[HandleInfo], name: &str) -> HandleInfo {
    all.iter()
        .find(|h| h.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(all: &[HandleInfo], name: &str) -> bool {
    all.iter().any(|h| h.name == name)
}

fn click_handle(visual: &mut VisualTestContext, name: &str) {
    let all = snapshot(visual);
    let target = find_handle(&all, name);
    let pt = point(
        px(target.x + target.width * 0.5),
        px(target.y + target.height * 0.5),
    );
    let mods = Modifiers::default();
    visual.simulate_mouse_down(pt, MouseButton::Left, mods);
    visual.simulate_mouse_up(pt, MouseButton::Left, mods);
    frame(visual);
}

fn hover_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    let all = snapshot(visual);
    let target = find_handle(&all, name);
    let pt = point(
        px(target.x + target.width * 0.5),
        px(target.y + target.height * 0.5),
    );
    visual.simulate_mouse_move(pt, None, Modifiers::default());
    frame(visual);
    target
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    a.x < b.x + b.width - 0.5
        && b.x < a.x + a.width - 0.5
        && a.y < b.y + b.height - 0.5
        && b.y < a.y + a.height - 0.5
}

#[gpui_kit::test]
fn appbar_quick_access_icon_only_widths_tooltips_and_no_source_badge(app_cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("quick");
    program::with_data_dir(&tmp.0, || {
        let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true);
        let all = snapshot(&mut visual);

        assert!(
            !has_handle(&all, "appbar:source"),
            "appbar:source must be removed from App Bar"
        );

        let open = find_handle(&all, "appbar:open");
        let save = find_handle(&all, "appbar:save");
        let export = find_handle(&all, "appbar:export");
        let undo = find_handle(&all, "appbar:undo");
        let new_tab = find_handle(&all, "appbar:new_tab");

        assert!(
            open.width <= 28.0 && (open.width - undo.width).abs() <= 4.0,
            "appbar:open must be compact icon-only: open={open:?} undo={undo:?}"
        );
        assert!(
            save.width <= 28.0 && (save.width - undo.width).abs() <= 4.0,
            "appbar:save must be compact icon-only: save={save:?} undo={undo:?}"
        );
        assert!(
            export.width <= 44.0,
            "appbar:export must be icon+caret without text label: export={export:?}"
        );
        assert!(
            new_tab.width <= 28.0 && new_tab.height >= 18.0,
            "appbar:new_tab must be compact icon button: {new_tab:?}"
        );

        // Hover rich tooltips on quick access & new tab buttons.
        for (name, expected_title, expected_shortcut) in [
            ("appbar:open", "Open", Some("Ctrl+O")),
            ("appbar:save", "Save", Some("Ctrl+S")),
            ("appbar:export", "Export", None),
            ("appbar:new_tab", "New document tab", Some("Ctrl+N")),
        ] {
            let _ = hover_handle(&mut visual, name);
            assert!(
                has_handle(&snapshot(&mut visual), "tooltip:card"),
                "hovering `{name}` must render tooltip:card"
            );
            let tip = handle
                .update(&mut visual, |s, _, _| s.hovered_tooltip().cloned())
                .unwrap()
                .expect("tooltip populated");
            assert_eq!(tip.title, expected_title, "tooltip title for {name}");
            assert_eq!(
                tip.shortcut.as_deref(),
                expected_shortcut,
                "tooltip shortcut for {name}"
            );
        }
    });
}

#[gpui_kit::test]
fn appbar_new_tab_and_ctrl_n_create_tabs_preserving_existing_tab(app_cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("newtab");
    program::with_data_dir(&tmp.0, || {
        let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true);

        call(&mut visual, &handle, "doc.create_body", json!({})).expect("box in tab 0");
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().len())
                .unwrap(),
            1
        );

        click_handle(&mut visual, "appbar:new_tab");
        let tabs = call(&mut visual, &handle, "observe.tabs", json!({})).expect("observe.tabs");
        assert_eq!(tabs["count"], json!(2));
        assert_eq!(tabs["active"], json!(1));
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().len())
                .unwrap(),
            0
        );
        assert!(has_handle(&snapshot(&mut visual), "appbar:tab:0"));
        assert!(has_handle(&snapshot(&mut visual), "appbar:tab:1"));

        // Ctrl+N opens tab 2.
        let focus = handle
            .update(&mut visual, |s, _, _| s.focus_handle())
            .unwrap();
        visual.update(|window, cx| window.focus(&focus, cx));
        visual.simulate_keystrokes("ctrl-n");
        frame(&mut visual);
        let tabs = call(&mut visual, &handle, "observe.tabs", json!({})).expect("observe.tabs");
        assert_eq!(tabs["count"], json!(3));
        assert_eq!(tabs["active"], json!(2));

        // Switch back to tab 0 via click and verify body survived.
        click_handle(&mut visual, "appbar:tab:0");
        let tabs = call(&mut visual, &handle, "observe.tabs", json!({})).expect("observe.tabs");
        assert_eq!(tabs["active"], json!(0));
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().len())
                .unwrap(),
            1
        );
    });
}

#[gpui_kit::test]
fn parallel_gallery_tabs_preserve_geometry_undo_selection_and_deduplicate_paths(
    app_cx: &mut TestAppContext,
) {
    let tmp = TempDirGuard::new("gallery_tabs");
    program::with_data_dir(&tmp.0, || {
        let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true);

        // 1. Clicking gallery item on clean untouched tab 0 opens inside tab 0.
        click_handle(&mut visual, "start:gallery:l_bracket");
        let tabs = call(&mut visual, &handle, "observe.tabs", json!({})).expect("tabs");
        assert_eq!(tabs["count"], json!(1));
        assert_eq!(tabs["active"], json!(0));
        let l_bracket_features = handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap();
        let l_bracket_initial_undo = handle
            .update(&mut visual, |s, _, _| s.session().undo_depth())
            .unwrap();
        assert!(l_bracket_features > 0);

        // Edit tab 0 (adds undo frame) and select a feature + move camera.
        call(&mut visual, &handle, "doc.create_cylinder", json!({})).expect("cyl on tab 0");
        call(
            &mut visual,
            &handle,
            "select.entity",
            json!({ "entity": "f1" }),
        )
        .expect("sel f1");
        call(
            &mut visual,
            &handle,
            "view.named",
            json!({ "name": "front" }),
        )
        .expect("front view");
        let tab0_undo = handle
            .update(&mut visual, |s, _, _| s.session().undo_depth())
            .unwrap();
        let tab0_sel = handle
            .update(&mut visual, |s, _, _| s.session().selected_feature_ids())
            .unwrap();
        let tab0_yaw = handle
            .update(&mut visual, |s, _, _| s.session().view().camera().yaw())
            .unwrap();
        assert_eq!(tab0_undo, l_bracket_initial_undo + 1);
        assert_eq!(tab0_sel, vec!["f1".to_owned()]);

        // 2. Open second gallery model via `ui.open_tab` -> parks tab 0 and opens tab 1.
        let flange = gallery_path("bolted_flange.cadio");
        call(
            &mut visual,
            &handle,
            "ui.open_tab",
            json!({ "path": flange.display().to_string() }),
        )
        .expect("open flange in tab 1");
        let tabs = call(&mut visual, &handle, "observe.tabs", json!({})).expect("tabs");
        assert_eq!(tabs["count"], json!(2));
        assert_eq!(tabs["active"], json!(1));
        let tab1_features = handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap();
        let tab1_undo_before = handle
            .update(&mut visual, |s, _, _| s.session().undo_depth())
            .unwrap();
        assert!(tab1_features > 0);
        assert!(
            handle
                .update(&mut visual, |s, _, _| s.session().selected_feature_ids())
                .unwrap()
                .is_empty()
        );

        // Undo once inside tab 1 and verify tab 1 changes independently of tab 0.
        call(&mut visual, &handle, "doc.undo", json!({})).expect("undo inside tab 1");
        let tab1_undo_after = handle
            .update(&mut visual, |s, _, _| s.session().undo_depth())
            .unwrap();
        let tab1_features_after = handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap();
        assert_eq!(tab1_undo_after, tab1_undo_before - 1);
        assert!(tab1_features_after < tab1_features);

        // Modify tab 1 camera & selection independently.
        call(&mut visual, &handle, "view.named", json!({ "name": "top" })).expect("top view");
        let tab1_yaw = handle
            .update(&mut visual, |s, _, _| s.session().view().camera().yaw())
            .unwrap();

        // 3. Reopen `l_bracket.cadio` via non-canonical path -> deduplicates & focuses tab 0!
        let non_canonical = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("examples")
            .join("gallery")
            .join("../gallery/l_bracket.cadio");
        let dedup = call(
            &mut visual,
            &handle,
            "ui.open_tab",
            json!({ "path": non_canonical.display().to_string() }),
        )
        .expect("dedup open");
        assert_eq!(dedup["count"], json!(2));
        assert_eq!(dedup["active"], json!(0));
        assert_eq!(dedup["created"], json!(false));
        assert_eq!(dedup["switched"], json!(true));

        // Verify tab 0 geometry, undo depth, selection, and camera survived round-trip.
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().len())
                .unwrap(),
            l_bracket_features + 1
        );
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().undo_depth())
                .unwrap(),
            tab0_undo
        );
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().selected_feature_ids())
                .unwrap(),
            tab0_sel
        );
        let restored_yaw = handle
            .update(&mut visual, |s, _, _| s.session().view().camera().yaw())
            .unwrap();
        assert!((restored_yaw - tab0_yaw).abs() < 1e-4);

        // Switch back to tab 1 via handle click and verify tab 1 camera, features, and undo survived.
        click_handle(&mut visual, "appbar:tab:1");
        let restored_tab1_yaw = handle
            .update(&mut visual, |s, _, _| s.session().view().camera().yaw())
            .unwrap();
        assert!((restored_tab1_yaw - tab1_yaw).abs() < 1e-4);
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().len())
                .unwrap(),
            tab1_features_after
        );
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().undo_depth())
                .unwrap(),
            tab1_undo_after
        );
    });
}

#[gpui_kit::test]
fn closing_clean_and_dirty_tabs_respects_confirm_bar_and_resets_sole_tab(
    app_cx: &mut TestAppContext,
) {
    let tmp = TempDirGuard::new("close_tabs");
    program::with_data_dir(&tmp.0, || {
        let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true);

        // Open l_bracket in tab 0 (clean) and stepped_shaft in tab 1 (clean).
        call(
            &mut visual,
            &handle,
            "ui.open_tab",
            json!({ "path": gallery_path("l_bracket.cadio").display().to_string() }),
        )
        .expect("tab 0");
        call(
            &mut visual,
            &handle,
            "ui.open_tab",
            json!({ "path": gallery_path("stepped_shaft.cadio").display().to_string() }),
        )
        .expect("tab 1");
        assert_eq!(
            call(&mut visual, &handle, "observe.tabs", json!({})).expect("tabs")["count"],
            json!(2)
        );

        // Close clean tab 1 -> activates tab 0.
        click_handle(&mut visual, "appbar:tab:close:1");
        let tabs = call(&mut visual, &handle, "observe.tabs", json!({})).expect("tabs");
        assert_eq!(tabs["count"], json!(1));
        assert_eq!(tabs["active"], json!(0));
        assert!(
            handle
                .update(&mut visual, |s, _, _| s.session().path().is_some())
                .unwrap()
        );

        // Close sole remaining clean tab 0 -> resets to fresh empty tab.
        click_handle(&mut visual, "appbar:tab:close:0");
        let tabs = call(&mut visual, &handle, "observe.tabs", json!({})).expect("tabs");
        assert_eq!(tabs["count"], json!(1));
        assert_eq!(tabs["active"], json!(0));
        assert!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().is_empty()
                    && s.session().path().is_none())
                .unwrap(),
            "closing sole remaining clean tab must reset to fresh empty tab"
        );

        // Make tab 0 dirty, click close -> confirm:close / confirm:cancel appears.
        call(&mut visual, &handle, "doc.create_body", json!({})).expect("dirty box");
        click_handle(&mut visual, "appbar:tab:close:0");
        assert!(has_handle(&snapshot(&mut visual), "confirm:close"));
        assert!(has_handle(&snapshot(&mut visual), "confirm:cancel"));

        // Cancel preserves dirty edits.
        click_handle(&mut visual, "confirm:cancel");
        assert!(!has_handle(&snapshot(&mut visual), "confirm:close"));
        assert_eq!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().len())
                .unwrap(),
            1
        );

        // Close again and confirm "Close anyway" (`confirm:close`).
        click_handle(&mut visual, "appbar:tab:close:0");
        assert!(has_handle(&snapshot(&mut visual), "confirm:close"));
        click_handle(&mut visual, "confirm:close");
        assert!(!has_handle(&snapshot(&mut visual), "confirm:close"));
        assert!(
            handle
                .update(&mut visual, |s, _, _| s.session().features().is_empty()
                    && !s.session().is_dirty())
                .unwrap(),
            "confirm:close must close dirty tab"
        );
    });
}

#[gpui_kit::test]
fn five_open_tabs_fit_1280x720_and_2560x1440_dark_and_light_zero_overlap_or_clip(
    app_cx: &mut TestAppContext,
) {
    let tmp = TempDirGuard::new("five_tabs_layout");
    program::with_data_dir(&tmp.0, || {
        let models = [
            "l_bracket.cadio",
            "bolted_flange.cadio",
            "heatsink_housing.cadio",
            "stepped_shaft.cadio",
            "hinge_assembly.cadio",
        ];

        for (win_w, win_h) in [(1280.0_f32, 720.0_f32), (2560.0_f32, 1440.0_f32)] {
            for dark in [true, false] {
                let (handle, mut visual) = open_window(app_cx, win_w, win_h, dark);
                for file in &models {
                    call(
                        &mut visual,
                        &handle,
                        "ui.open_tab",
                        json!({ "path": gallery_path(file).display().to_string() }),
                    )
                    .expect("open gallery tab");
                }
                let tabs = call(&mut visual, &handle, "observe.tabs", json!({})).expect("tabs");
                assert_eq!(tabs["count"], json!(5));

                let all = snapshot(&mut visual);
                assert!(!has_handle(&all, "appbar:source"));
                for idx in 0..5 {
                    assert!(
                        has_handle(&all, &format!("appbar:tab:{idx}")),
                        "missing appbar:tab:{idx} at {win_w}x{win_h} dark={dark}"
                    );
                    assert!(
                        has_handle(&all, &format!("appbar:tab:close:{idx}")),
                        "missing appbar:tab:close:{idx} at {win_w}x{win_h} dark={dark}"
                    );
                }

                let appbar: Vec<&HandleInfo> = all
                    .iter()
                    .filter(|h| h.name.starts_with("appbar:"))
                    .collect();
                for h in &appbar {
                    assert!(
                        h.width >= 10.0 && h.height >= 12.0,
                        "[{win_w}x{win_h} dark={dark}] collapsed appbar control `{}`: {h:?}",
                        h.name
                    );
                    assert!(
                        h.x >= -0.5
                            && h.y >= -0.5
                            && h.x + h.width <= win_w + 0.5
                            && h.y + h.height <= 32.5,
                        "[{win_w}x{win_h} dark={dark}] clipped appbar control `{}`: {h:?}",
                        h.name
                    );
                    if h.name != "appbar:brand" {
                        let center_y = h.y + h.height * 0.5;
                        assert!(
                            (center_y - 16.0).abs() <= 0.75,
                            "[{win_w}x{win_h} dark={dark}] `{}` not vertically centered on 32px App Bar (center_y={center_y:.2}): {h:?}",
                            h.name
                        );
                    }
                }
                let tab0 = find_handle(&all, "appbar:tab:0");
                for idx in 0..5 {
                    let tab = find_handle(&all, &format!("appbar:tab:{idx}"));
                    let close = find_handle(&all, &format!("appbar:tab:close:{idx}"));
                    assert!(
                        (tab.y - tab0.y).abs() <= 0.5 && (tab.height - tab0.height).abs() <= 0.5,
                        "[{win_w}x{win_h} dark={dark}] active/inactive tab `{}` misaligned vs tab0: {tab:?} vs {tab0:?}",
                        tab.name
                    );
                    let tab_mid = tab.y + tab.height * 0.5;
                    let close_mid = close.y + close.height * 0.5;
                    assert!(
                        (tab_mid - close_mid).abs() <= 0.5,
                        "[{win_w}x{win_h} dark={dark}] close button `{}` not centered with tab `{}` ({close_mid:.2} vs {tab_mid:.2})",
                        close.name,
                        tab.name
                    );
                }
                for (i, a) in appbar.iter().enumerate() {
                    for b in appbar.iter().skip(i + 1) {
                        assert!(
                            !boxes_overlap(a, b),
                            "[{win_w}x{win_h} dark={dark}] overlapping appbar controls `{}` and `{}`: {a:?} vs {b:?}",
                            a.name,
                            b.name
                        );
                    }
                }
            }
        }
    });
}
