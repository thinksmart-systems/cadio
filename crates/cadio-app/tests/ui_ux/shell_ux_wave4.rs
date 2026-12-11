//! Wave 4 desktop shell integration tests: angular typographic `CADIO` wordmark
//! (`appbar:brand`), workflow-ordered two-tier Ribbon sections and Hero/Compact
//! slot geometry, duplicate tile cleanup, `View` selection filter presets, and
//! `Inspect` panel toggles.

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_viewer::PickFilter;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

fn shell(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(1.0)));
    (view, cx)
}

fn call(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    })
}

fn press(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    name: &str,
) -> Result<Value, Value> {
    let result = call(cx, view, "system.press", json!({ "name": name }));
    cx.update(|window, cx| window.render_frame(cx));
    result
}

fn snapshot(cx: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    cx.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) -> HandleInfo {
    snapshot(cx)
        .into_iter()
        .find(|handle| handle.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) -> bool {
    snapshot(cx).iter().any(|handle| handle.name == name)
}

fn centre(handle: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(handle.x + handle.width / 2.0),
        gpui_kit::px(handle.y + handle.height / 2.0),
    )
}

fn click_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) {
    let target = find_handle(cx, name);
    let at = centre(&target);
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(at, gpui_kit::MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, gpui_kit::MouseButton::Left, modifiers);
    cx.update(|window, cx| window.render_frame(cx));
}

#[gpui_kit::test]
fn app_bar_renders_typographic_cadio_wordmark_at_top_left(cx: &mut TestAppContext) {
    let (_view, cx) = shell(cx);
    let brand = find_handle(cx, "appbar:brand");
    let open = find_handle(cx, "appbar:open");
    let save = find_handle(cx, "appbar:save");
    let export = find_handle(cx, "appbar:export");
    let undo = find_handle(cx, "appbar:undo");
    let redo = find_handle(cx, "appbar:redo");
    let tab0 = find_handle(cx, "appbar:tab:0");
    let close0 = find_handle(cx, "appbar:tab:close:0");
    let new_tab = find_handle(cx, "appbar:new_tab");

    assert!(
        brand.width >= 60.0 && brand.height >= 12.0,
        "CADIO wordmark must occupy a clear horizontal brand footprint: {brand:?}"
    );
    assert!(
        brand.x < open.x
            && open.x < save.x
            && save.x < export.x
            && export.x < undo.x
            && undo.x < redo.x
            && redo.x < tab0.x
            && tab0.x < close0.x
            && close0.x < new_tab.x,
        "wordmark sits left of quick-access and appbar controls: brand={brand:?}, undo={undo:?}"
    );
    assert!(
        (brand.y - undo.y).abs() <= 8.0,
        "wordmark shares the app bar row: brand={brand:?}, undo={undo:?}"
    );
}

#[gpui_kit::test]
fn model_ribbon_orders_workflow_sections_with_hero_and_compact_tiers(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);

    let sections = [
        "ribbon:section:Sketch",
        "ribbon:section:Create",
        "ribbon:section:Modify",
        "ribbon:section:Boolean",
        "ribbon:section:Arrange",
    ];
    let mut prev_x = -1.0_f32;
    for name in sections {
        let handle = find_handle(cx, name);
        assert!(
            handle.x > prev_x && handle.width > 0.0 && handle.height > 0.0,
            "section `{name}` out of left-to-right order ({prev_x}): {handle:?}"
        );
        prev_x = handle.x;
    }

    for removed_section in [
        "ribbon:section:Feature",
        "ribbon:section:Assembly",
        "ribbon:section:Build",
        "ribbon:section:File",
        "ribbon:section:Document",
    ] {
        assert!(
            !has_handle(cx, removed_section),
            "slimmed Model tab must omit `{removed_section}`"
        );
    }

    let mut prev_tile_x = -1.0_f32;
    for name in [
        "toolbar:sketch.begin",
        "toolbar:doc.create_body",
        "toolbar:doc.fillet",
        "toolbar:doc.boolean",
        "toolbar:dropdown:boolean",
        "toolbar:ui.begin_mirror",
    ] {
        let handle = find_handle(cx, name);
        assert!(
            handle.x > prev_tile_x,
            "workflow tile `{name}` must follow CAD order ({prev_tile_x}): {handle:?}"
        );
        prev_tile_x = handle.x;
    }

    for hero_name in [
        "toolbar:sketch.begin",
        "toolbar:doc.create_body",
        "toolbar:doc.fillet",
        "toolbar:doc.boolean",
    ] {
        let hero = find_handle(cx, hero_name);
        assert!(
            hero.height >= 46.0,
            "Hero tile `{hero_name}` must span full two-tier height: {hero:?}"
        );
    }

    let hero_create = find_handle(cx, "toolbar:doc.create_body");
    for (top_name, bottom_name) in [
        ("toolbar:doc.create_cylinder", "toolbar:doc.create_slot"),
        ("toolbar:ui.begin_mirror", "toolbar:ui.begin_pattern"),
    ] {
        let top = find_handle(cx, top_name);
        let bottom = find_handle(cx, bottom_name);
        assert!(
            top.height <= 24.0 && bottom.height <= 24.0,
            "Compact rows `{top_name}` / `{bottom_name}` must be half-height: {top:?} / {bottom:?}"
        );
        assert!(
            (top.x - bottom.x).abs() <= 1.0 && bottom.y > top.y,
            "Compact pair must share one stacked column: {top:?} vs {bottom:?}"
        );
        assert!(
            (top.y - hero_create.y).abs() <= 1.5
                && (bottom.y + bottom.height - (hero_create.y + hero_create.height)).abs() <= 2.5,
            "Compact stack must align flush with Hero tier vertical span: {top:?}..{bottom:?} vs {hero_create:?}"
        );
    }

    for removed in [
        "toolbar:doc.union",
        "toolbar:doc.subtract",
        "toolbar:doc.intersect",
        "toolbar:doc.delete_feature",
        "toolbar:doc.open",
        "toolbar:doc.begin_body",
        "toolbar:doc.begin_cylinder",
        "toolbar:doc.commit_body",
        "toolbar:doc.cancel_body",
    ] {
        assert!(
            !has_handle(cx, removed),
            "superseded duplicate `{removed}` must be off the ribbon"
        );
    }

    // Export variants live in `appbar:export` popover, Boolean variants live in `toolbar:dropdown:boolean`.
    press(cx, &view, "appbar:export").expect("open Export popover");
    assert!(has_handle(cx, "toolbar:doc.export_step"));
    assert!(has_handle(cx, "toolbar:doc.export_stl"));
    press(cx, &view, "toolbar:dropdown:boolean").expect("open Boolean popover");
    assert!(has_handle(cx, "toolbar:doc.combine_union"));
    assert!(has_handle(cx, "toolbar:doc.combine_removal"));
    call(cx, &view, "ui.escape", json!({})).expect("close popover");
    cx.update(|window, cx| window.render_frame(cx));

    // Superseded off-tile commands remain callable programmatically.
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
        json!({ "points": [[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]], "below": 5.0, "above": 5.0 }),
    )
    .expect("second body");
    let legacy_union = call(cx, &view, "doc.union", json!({ "a": "f1", "b": "f2" }))
        .expect("off-tile doc.union remains callable");
    let union_id = legacy_union["id"].as_str().expect("union feature id");
    call(cx, &view, "doc.delete_feature", json!({ "id": union_id }))
        .expect("off-tile doc.delete_feature remains callable");
}

#[gpui_kit::test]
fn view_tab_groups_camera_display_and_selection_filter_presets(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    press(cx, &view, "ribbon:tab:View").expect("system.press switches to View tab");

    let orient = find_handle(cx, "ribbon:section:Orient");
    let display = find_handle(cx, "ribbon:section:Display");
    let selection = find_handle(cx, "ribbon:section:Selection");
    assert!(
        orient.x < display.x && display.x < selection.x,
        "View tab sections must order Camera -> Display -> Selection"
    );
    assert!(
        !has_handle(cx, "toolbar:view.style_next")
            && !has_handle(cx, "toolbar:select.hover")
            && !has_handle(cx, "toolbar:select.at"),
        "redundant cycle and raw pointer coordinate commands stay off View ribbon"
    );

    press(cx, &view, "toolbar:select.filter:faces").expect("faces filter preset");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().filter()),
        PickFilter::Faces
    );

    press(cx, &view, "toolbar:select.filter:edges").expect("edges filter preset");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().filter()),
        PickFilter::Edges
    );

    press(cx, &view, "toolbar:select.filter:both").expect("all filter preset");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().filter()),
        PickFilter::Both
    );

    click_handle(cx, "ribbon:tab:Model");
    assert!(has_handle(cx, "ribbon:section:Create"));
}

#[gpui_kit::test]
fn inspect_tab_organizes_panels_and_source_toggle(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    press(cx, &view, "ribbon:tab:Inspect").expect("system.press switches to Inspect tab");

    let panels = find_handle(cx, "ribbon:section:Panels");
    let diagnostics = find_handle(cx, "ribbon:section:Diagnostics");
    assert!(panels.x < diagnostics.x);

    for handle_name in [
        "toolbar:ui.toggle_bom",
        "toolbar:ui.toggle_diff",
        "toolbar:ui.toggle_text",
        "toolbar:ui.toggle_agent",
        "toolbar:observe.document",
        "toolbar:observe.ui",
        "toolbar:observe.handles",
        "toolbar:system.commands",
    ] {
        assert!(
            has_handle(cx, handle_name),
            "Inspect tab missing `{handle_name}`"
        );
    }

    assert!(!has_handle(cx, "text:pane"));
    press(cx, &view, "toolbar:ui.toggle_text").expect("toggle Source pane from Inspect ribbon");
    assert!(
        has_handle(cx, "text:pane"),
        "toolbar:ui.toggle_text must open text:pane"
    );
}
