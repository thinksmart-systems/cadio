//! Wave 26 Stage P0 integration tests:
//! 1. App Bar Quick Access (`Open`, `Save`, `Export ▾`, `Undo`, `Redo`) and `RibbonMenu::Export`
//!    top-layer overlay + Escape/backdrop dismissal.
//! 2. Slimmed `Model` tab (`Sketch`, `Create`, `Modify`, `Boolean` split hero, `Arrange`) with no
//!    fallback overflow re-injection and legacy `Build` commands kept callable programmatically.
//! 3. Proportions (`TABS_HEIGHT = 26`, `RIBBON_HEIGHT = 68`, `TILE_HEIGHT = 48`,
//!    `TILE_COMPACT_HEIGHT = 23`) and zero horizontal overflow at `1280x720` across all tabs.
//! 4. Contextual `Sketch` and `Drawing` tabs: visibility, auto-activation, restoration on exit,
//!    and real wired actions.

use std::path::PathBuf;

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-w26-{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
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
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    scale: f32,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::with_dark_and_recovery(true, false, window, cx)
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)));
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(scale)));
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn call(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let res = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|err| err.to_json())
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    res
}

fn press(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    name: &str,
) -> Result<Value, Value> {
    call(cx, view, "system.press", json!({ "name": name }))
}

fn snapshot(cx: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    cx.update(|_, cx| handles::snapshot(cx))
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

fn click_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) {
    let all = snapshot(cx);
    let target = find_handle(&all, name);
    let pt = gpui_kit::point(
        gpui_kit::px(target.x + target.width * 0.5),
        gpui_kit::px(target.y + target.height * 0.5),
    );
    let mods = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(pt, gpui_kit::MouseButton::Left, mods);
    cx.simulate_mouse_up(pt, gpui_kit::MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    let eps = 0.5;
    a.x + eps < b.x + b.width
        && b.x + eps < a.x + a.width
        && a.y + eps < b.y + b.height
        && b.y + eps < a.y + a.height
}

fn assert_ribbon_no_overflow(all: &[HandleInfo], width: f32, label: &str) {
    let viewport = all
        .iter()
        .find(|h| h.name == "viewport")
        .or_else(|| all.iter().find(|h| h.name == "sketch:add"))
        .or_else(|| all.iter().find(|h| h.name == "drawing:view"))
        .cloned()
        .expect("missing center pane handle");
    assert!(
        (viewport.y - 136.0).abs() <= 0.5,
        "[{label}] expected top chrome 136.0 -> got {}",
        viewport.y
    );

    let items: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| {
            h.name.starts_with("ribbon:tab:")
                || h.name.starts_with("ribbon:section:")
                || h.name.starts_with("toolbar:")
        })
        .collect();
    assert!(!items.is_empty(), "[{label}] ribbon has no items");

    for h in &items {
        assert!(
            h.width > 0.0 && h.height > 0.0,
            "[{label}] zero-sized ribbon item `{}`: {h:?}",
            h.name
        );
        assert!(
            h.x >= 0.0 && h.x + h.width <= width + 0.5,
            "[{label}] horizontal overflow on `{}` (win_w={width}): {h:?}",
            h.name
        );
        assert!(
            h.y >= 32.0 - 0.5 && h.y + h.height <= viewport.y + 0.5,
            "[{label}] vertical overflow on `{}` (viewport.y={}): {h:?}",
            h.name,
            viewport.y
        );
    }

    let toolbar_items: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| h.name.starts_with("toolbar:"))
        .collect();
    for (i, a) in toolbar_items.iter().enumerate() {
        for b in toolbar_items.iter().skip(i + 1) {
            assert!(
                !boxes_overlap(a, b),
                "[{label}] overlapping toolbar items `{}` and `{}`: {a:?} vs {b:?}",
                a.name,
                b.name
            );
        }
    }
}

#[gpui_kit::test]
fn app_bar_quick_access_and_export_popover_lifecycle(cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("export");
    let (view, cx) = open_window(cx, 1280.0, 720.0, 1.0);

    let all = snapshot(cx);
    for expected in [
        "appbar:brand",
        "appbar:open",
        "appbar:save",
        "appbar:export",
        "appbar:undo",
        "appbar:redo",
        "appbar:tab:0",
        "appbar:tab:close:0",
        "appbar:new_tab",
    ] {
        assert!(has_handle(&all, expected), "missing `{expected}`");
    }

    // `appbar:open` opens the document picker.
    click_handle(cx, "appbar:open");
    assert!(has_handle(&snapshot(cx), "picker"));
    call(cx, &view, "ui.escape", json!({})).expect("close picker");

    // `appbar:export` toggles `RibbonMenu::Export` in the top overlay layer (below app bar, not clipped by ribbon).
    click_handle(cx, "appbar:export");
    let menu_snap = snapshot(cx);
    let menu = find_handle(&menu_snap, "ribbon:menu:export");
    let viewport = find_handle(&menu_snap, "viewport");
    assert!(
        menu.y + menu.height > viewport.y,
        "Export popover must extend past ribbon into top overlay layer unclipped: menu={menu:?}, viewport={viewport:?}"
    );
    for item in [
        "toolbar:doc.export_step",
        "toolbar:doc.export_stl",
        "toolbar:doc.export_3mf",
        "toolbar:doc.export_dxf",
        "toolbar:doc.export_svg",
        "toolbar:doc.export_pdf",
    ] {
        assert!(has_handle(&menu_snap, item), "missing export item `{item}`");
    }

    // Escape closes the Export popover.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        !has_handle(&snapshot(cx), "ribbon:menu:export"),
        "Escape must close Export popover"
    );

    // Reopen and verify backdrop click closes.
    click_handle(cx, "appbar:export");
    assert!(has_handle(&snapshot(cx), "ribbon:menu:export"));
    let backdrop_pt = gpui_kit::point(gpui_kit::px(900.0), gpui_kit::px(400.0));
    let mods = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(backdrop_pt, gpui_kit::MouseButton::Left, mods);
    cx.simulate_mouse_up(backdrop_pt, gpui_kit::MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        !has_handle(&snapshot(cx), "ribbon:menu:export"),
        "backdrop click must close Export popover"
    );

    // Clicking an export item runs the export and closes the popover.
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 12.0, "below": 4.0, "above": 4.0 }),
    )
    .expect("create body");
    let doc_path = tmp.path("quick_access.cadio");
    call(
        cx,
        &view,
        "doc.save",
        json!({ "path": doc_path.display().to_string() }),
    )
    .expect("save doc");

    click_handle(cx, "appbar:export");
    click_handle(cx, "toolbar:doc.export_step");
    assert!(
        !has_handle(&snapshot(cx), "ribbon:menu:export"),
        "clicking export item must close Export popover"
    );
    assert!(
        doc_path.with_extension("step").exists(),
        "clicking STEP item must write STEP file"
    );
}

#[gpui_kit::test]
fn slimmed_model_tab_boolean_split_hero_and_zero_overflow_at_1280x720(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx, 1280.0, 720.0, 1.0);

    // Verify zero horizontal overflow across all base tabs at 1280x720.
    for tab in ["Model", "View", "Inspect"] {
        call(cx, &view, "ui.tab", json!({ "tab": tab })).expect("switch tab");
        let all = snapshot(cx);
        assert_ribbon_no_overflow(&all, 1280.0, tab);
    }

    call(cx, &view, "ui.tab", json!({ "tab": "Model" })).expect("Model tab");
    let all = snapshot(cx);
    let mut section_positions: Vec<(&str, f32)> = all
        .iter()
        .filter_map(|h| h.name.strip_prefix("ribbon:section:").map(|n| (n, h.x)))
        .collect();
    section_positions.sort_by(|a, b| a.1.total_cmp(&b.1));
    let section_names: Vec<&str> = section_positions.into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        section_names,
        vec!["Sketch", "Create", "Modify", "Boolean", "Arrange"],
        "Model tab must contain only the 5 slimmed sections without overflow fallbacks"
    );

    // Verify proportions: Hero = 48 px, Compact = 23 px.
    let sketch_hero = find_handle(&all, "toolbar:sketch.begin");
    assert!(
        (sketch_hero.height - 48.0).abs() <= 1.0,
        "Hero height should be 48 px: {sketch_hero:?}"
    );
    let cyl_compact = find_handle(&all, "toolbar:doc.create_cylinder");
    assert!(
        (cyl_compact.height - 23.0).abs() <= 1.0,
        "Compact height should be 23 px: {cyl_compact:?}"
    );

    // Boolean split hero opens `RibbonMenu::Boolean` and executes on selected bodies.
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({ "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], "below": 5.0, "above": 5.0 }),
    )
    .expect("first body");
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({ "points": [[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]], "below": 1.0, "above": 9.0 }),
    )
    .expect("second body");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("sel f1");
    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f2", "additive": true }),
    )
    .expect("sel f2");

    click_handle(cx, "toolbar:dropdown:boolean");
    let bool_snap = snapshot(cx);
    assert!(has_handle(&bool_snap, "ribbon:menu:boolean"));
    for item in [
        "toolbar:doc.combine_union",
        "toolbar:doc.combine_removal",
        "toolbar:doc.combine_intersection",
        "toolbar:doc.cut",
    ] {
        assert!(has_handle(&bool_snap, item), "missing `{item}`");
    }

    click_handle(cx, "toolbar:doc.combine_union");
    assert!(
        !has_handle(&snapshot(cx), "ribbon:menu:boolean"),
        "clicking Boolean menu item must close popover"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        3,
        "union created third feature"
    );

    // Legacy Build commands stay callable programmatically.
    call(cx, &view, "doc.begin_body", json!({})).expect("doc.begin_body callable");
    call(cx, &view, "doc.cancel_body", json!({})).expect("doc.cancel_body callable");
}

#[gpui_kit::test]
fn contextual_sketch_and_drawing_tabs_auto_activate_and_restore(cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("contextual");
    let (view, cx) = open_window(cx, 1280.0, 720.0, 1.0);

    let initial = snapshot(cx);
    assert!(!has_handle(&initial, "ribbon:tab:Sketch"));
    assert!(!has_handle(&initial, "ribbon:tab:Drawing"));

    // Start on View tab -> enter sketch -> `Sketch` contextual tab appears & auto-activates.
    call(cx, &view, "ui.tab", json!({ "tab": "View" })).expect("View tab");
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("enter sketch");

    let sketch_snap = snapshot(cx);
    assert!(has_handle(&sketch_snap, "ribbon:tab:Sketch"));
    assert!(!has_handle(&sketch_snap, "ribbon:tab:Drawing"));
    assert_ribbon_no_overflow(&sketch_snap, 1280.0, "Sketch");

    for handle in [
        "toolbar:sketch.tool:line",
        "toolbar:sketch.tool:rect",
        "toolbar:sketch.tool:circle",
        "toolbar:sketch.arc",
        "toolbar:sketch.construction",
        "toolbar:sketch.constrain:horizontal",
        "toolbar:sketch.solve",
        "toolbar:sketch.toggle_snap",
        "toolbar:sketch.close",
        "toolbar:sketch.cancel",
    ] {
        assert!(
            has_handle(&sketch_snap, handle),
            "missing wired sketch action `{handle}`"
        );
    }

    // Exercise wired sketch actions via ribbon, then cancel -> restores `View` tab!
    press(cx, &view, "toolbar:sketch.tool:rect").expect("switch to rect via ribbon");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_tool().map(|t| t.as_str())),
        Some("rect")
    );
    press(cx, &view, "toolbar:sketch.cancel").expect("cancel sketch via ribbon");

    let after_cancel = snapshot(cx);
    assert!(
        !has_handle(&after_cancel, "ribbon:tab:Sketch"),
        "Sketch tab disappears on exit"
    );
    assert!(
        has_handle(&after_cancel, "ribbon:section:Orient"),
        "previous `View` tab restored after sketch cancel"
    );

    // Start on Inspect tab -> enter sketch -> draw triangle -> Finish (`toolbar:sketch.close`) -> restores `Inspect`!
    call(cx, &view, "ui.tab", json!({ "tab": "Inspect" })).expect("Inspect tab");
    call(cx, &view, "sketch.begin", json!({ "plane": "xy" })).expect("enter sketch");
    let canvas = find_handle(&snapshot(cx), "sketch:add");
    let (cx0, cy0) = (
        canvas.x + canvas.width * 0.5,
        canvas.y + canvas.height * 0.5,
    );
    for [dx, dy] in [[0.0, 0.0], [60.0, 0.0], [0.0, -40.0]] {
        call(
            cx,
            &view,
            "sketch.add",
            json!({ "x": cx0 + dx, "y": cy0 + dy }),
        )
        .expect("add sketch point");
    }
    press(cx, &view, "toolbar:sketch.close").expect("finish sketch via ribbon");
    let after_close = snapshot(cx);
    assert!(!has_handle(&after_close, "ribbon:tab:Sketch"));
    assert!(
        has_handle(&after_close, "ribbon:section:Panels"),
        "previous `Inspect` tab restored after sketch finish"
    );

    // Save document so Drawing exports work.
    let doc_path = tmp.path("drawing_ctx.cadio");
    call(
        cx,
        &view,
        "doc.save",
        json!({ "path": doc_path.display().to_string() }),
    )
    .expect("save doc");

    // From `View` tab, open 2D Drawing View -> `Drawing` contextual tab appears & auto-activates.
    call(cx, &view, "ui.tab", json!({ "tab": "View" })).expect("View tab");
    press(cx, &view, "toolbar:ui.drawing_view").expect("open 2D drawing view");

    let drawing_snap = snapshot(cx);
    assert!(has_handle(&drawing_snap, "ribbon:tab:Drawing"));
    assert!(!has_handle(&drawing_snap, "ribbon:tab:Sketch"));
    assert!(has_handle(&drawing_snap, "drawing:view"));

    // Verify Drawing contextual tab items fit cleanly below top chrome (`y <= drawing:view.y`).
    let drawing_view = find_handle(&drawing_snap, "drawing:view");
    assert!(
        (drawing_view.y - 136.0).abs() <= 1.0,
        "drawing:view starts at 136.0: {drawing_view:?}"
    );
    for handle in [
        "toolbar:drawing.fit",
        "toolbar:drawing.zoom_in",
        "toolbar:drawing.zoom_out",
        "toolbar:drawing.section",
        "toolbar:drawing.export_pdf",
        "toolbar:drawing.export_dxf",
        "toolbar:drawing.export_svg",
        "toolbar:drawing.close",
    ] {
        let h = find_handle(&drawing_snap, handle);
        assert!(
            h.x >= 0.0 && h.x + h.width <= 1280.5 && h.y >= 32.0 - 0.5 && h.y + h.height <= 136.5,
            "Drawing contextual item `{handle}` overflowed: {h:?}"
        );
    }

    // Exercise wired Drawing contextual actions.
    let z1 = press(cx, &view, "toolbar:drawing.zoom_in").expect("Zoom In");
    assert!(z1["result"]["zoom"].as_f64().unwrap() > 1.1);
    let sec = press(cx, &view, "toolbar:drawing.section").expect("Section");
    assert_eq!(sec["result"]["include_section"], json!(true));
    let fit = press(cx, &view, "toolbar:drawing.fit").expect("Fit");
    assert_eq!(fit["result"]["zoom"], json!(1.0));
    press(cx, &view, "toolbar:drawing.export_pdf").expect("PDF export");
    assert!(doc_path.with_extension("pdf").exists());

    // Close 2D -> removes `Drawing` tab and restores `View` tab.
    press(cx, &view, "toolbar:drawing.close").expect("Close 2D");
    let after_drawing = snapshot(cx);
    assert!(!has_handle(&after_drawing, "ribbon:tab:Drawing"));
    assert!(
        has_handle(&after_drawing, "ribbon:section:Orient"),
        "previous `View` tab restored after closing Drawing"
    );
}
