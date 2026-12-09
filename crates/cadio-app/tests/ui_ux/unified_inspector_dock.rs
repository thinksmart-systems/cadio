//! Public-interface integration tests for the Unified Right Inspector Dock:
//! `Inspector | Rust DSL | Program` segmented tabs, persistent collapsible `inspector:metrics`,
//! `inspector:split` (`ui.right_dock_split`), and single-panel viewport space savings.

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

fn open_shell_window(
    app_cx: &mut TestAppContext,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = app_cx.open_window(
        gpui_kit::size(gpui_kit::px(1440.0), gpui_kit::px(900.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(true, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(1.0);
            shell
        },
    );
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

fn find_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    visual
        .update(|_, cx| handles::snapshot(cx))
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    visual
        .update(|_, cx| handles::snapshot(cx))
        .iter()
        .any(|h| h.name == name)
}

fn centre(h: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(h.x + h.width * 0.5),
        gpui_kit::px(h.y + h.height * 0.5),
    )
}

fn assert_header_pills_aligned(visual: &mut VisualTestContext, names: &[&str]) {
    let dock = find_handle(visual, "panel:properties");
    let pills: Vec<HandleInfo> = names.iter().map(|n| find_handle(visual, n)).collect();
    for pill in &pills {
        assert!(
            pill.y >= dock.y
                && pill.y + pill.height <= dock.y + 36.0
                && pill.height <= 28.0
                && pill.x >= dock.x
                && pill.x + pill.width <= dock.x + dock.width + 0.5,
            "header pill outside dock header strip: dock={dock:?} pill={pill:?}"
        );
    }
    for pair in pills.windows(2) {
        assert!(
            pair[0].x + pair[0].width <= pair[1].x + 0.5,
            "header pills overlap: left={:?} right={:?}",
            pair[0],
            pair[1]
        );
        assert!(
            (pair[0].y - pair[1].y).abs() <= 2.0,
            "header pills misaligned vertically: left={:?} right={:?}",
            pair[0],
            pair[1]
        );
    }
}

#[gpui_kit::test]
fn unified_dock_startup_tabs_live_metrics_collapse_and_split_mode(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(app_cx);

    // 1. Default unified startup: !text_open, !right_dock_split, inspector:metrics present,
    //    header tabs + split pill aligned inside dock header with zero overlap/clipping,
    //    and 112 px top / 66 px bottom chrome preserved.
    let text_open_init = handle
        .update(&mut visual, |shell, _, cx| shell.ui_snapshot(cx).text_open)
        .expect("snapshot");
    assert!(!text_open_init, "text_open must start false");
    assert!(!has_handle(&mut visual, "text:pane"));
    assert!(has_handle(&mut visual, "inspector:metrics"));
    assert!(has_handle(&mut visual, "report:summary"));
    assert_header_pills_aligned(
        &mut visual,
        &[
            "inspector:tab:inspector",
            "source:mode:rust",
            "source:mode:program",
            "inspector:split",
        ],
    );
    let viewport_init = find_handle(&mut visual, "viewport");
    let history = find_handle(&mut visual, "history");
    assert!(
        (viewport_init.y - 136.0).abs() <= 1.0,
        "top chrome 126 px preserved: {viewport_init:?}"
    );
    assert!(
        (900.0 - history.y - 66.0).abs() <= 1.0,
        "bottom chrome 66 px preserved: {history:?}"
    );

    // Create and select a body so Inspector shows parameter rows.
    let body = call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create body");
    let body_id = body["id"].as_str().expect("id").to_owned();
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": body_id, "additive": false }),
    )
    .expect("select body");
    assert!(has_handle(&mut visual, "param:width"));

    let report0 = call(&mut visual, &handle, "observe.report", json!({})).expect("report0");
    let vol0 = report0["volume"].as_f64().expect("vol0");
    let area0 = report0["area"].as_f64().expect("area0");

    // 2. Switch to Rust DSL in unified mode: ONE right panel (`panel:properties` containing `text:pane`),
    //    no duplicated `param:*` sliders, `inspector:metrics` stays visible, and dragging a
    //    `source:rust:literal:*` pill updates Volume & Area!
    call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "source:mode:rust" }),
    )
    .expect("switch to Rust DSL");
    assert!(has_handle(&mut visual, "text:pane"));
    assert!(has_handle(&mut visual, "inspector:metrics"));
    assert!(has_handle(&mut visual, "report:summary"));
    assert!(
        !has_handle(&mut visual, "param:width"),
        "parameter sliders must not duplicate inside Rust DSL code tab"
    );
    assert_header_pills_aligned(
        &mut visual,
        &[
            "inspector:tab:inspector",
            "source:mode:rust",
            "source:mode:program",
            "source:copy_rust",
            "inspector:split",
        ],
    );

    let dock_unified = find_handle(&mut visual, "panel:properties");
    let text_unified = find_handle(&mut visual, "text:pane");
    let metrics_unified = find_handle(&mut visual, "inspector:metrics");
    let viewport_unified = find_handle(&mut visual, "viewport");
    assert!(
        text_unified.x >= dock_unified.x - 0.5
            && text_unified.x + text_unified.width <= dock_unified.x + dock_unified.width + 0.5
            && text_unified.y >= metrics_unified.y + metrics_unified.height - 0.5
            && text_unified.y + text_unified.height <= dock_unified.y + dock_unified.height + 0.5,
        "text:pane must sit inside unified dock below metrics: dock={dock_unified:?} metrics={metrics_unified:?} text={text_unified:?}"
    );
    assert!(
        dock_unified.width >= 360.0 - 0.5,
        "unified code dock uses comfortable >=360px width, got {}",
        dock_unified.width
    );

    let dsl = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("observe rust dsl");
    let rust_src = dsl["source"].as_str().expect("rust source");
    let feature_line = rust_src
        .lines()
        .enumerate()
        .find_map(|(i, line)| line.contains(".box_(").then_some(i + 1))
        .expect(".box_ line");
    let lit_handle = find_handle(
        &mut visual,
        &format!("source:rust:literal:{feature_line}:0"),
    );
    let start = centre(&lit_handle);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        gpui_kit::point(start.x + gpui_kit::px(36.0), start.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    visual.simulate_mouse_up(
        gpui_kit::point(start.x + gpui_kit::px(36.0), start.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(&mut visual);
    let report1 = call(&mut visual, &handle, "observe.report", json!({})).expect("report1");
    let vol1 = report1["volume"].as_f64().expect("vol1");
    let area1 = report1["area"].as_f64().expect("area1");
    assert!(
        vol1 > vol0 + 10.0 && area1 > area0 + 1.0,
        "Volume & Area must update after dragging Rust literal pill: ({vol0}, {area0}) -> ({vol1}, {area1})"
    );
    assert!(has_handle(&mut visual, "inspector:metrics"));

    // 3. Toggling `metrics_toggle` collapses/expands the metrics summary cleanly across tabs.
    let metrics_expanded_h = find_handle(&mut visual, "inspector:metrics").height;
    call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "inspector:metrics_toggle" }),
    )
    .expect("collapse metrics");
    assert!(!has_handle(&mut visual, "report:summary"));
    let metrics_collapsed_h = find_handle(&mut visual, "inspector:metrics").height;
    assert!(
        metrics_collapsed_h < metrics_expanded_h - 30.0,
        "collapsed metrics height {metrics_collapsed_h} must shrink below {metrics_expanded_h}"
    );

    // Collapsed state persists across Program and Inspector tabs.
    call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "source:mode:program" }),
    )
    .expect("switch to Program tab");
    assert!(has_handle(&mut visual, "source:line:1"));
    assert!(!has_handle(&mut visual, "report:summary"));
    assert!(has_handle(&mut visual, "inspector:metrics"));

    call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "inspector:tab:inspector" }),
    )
    .expect("switch back to Inspector tab");
    assert!(!has_handle(&mut visual, "text:pane"));
    assert!(has_handle(&mut visual, "param:width"));
    assert!(!has_handle(&mut visual, "report:summary"));

    // Expand metrics again and switch back to Rust DSL.
    call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "inspector:metrics_toggle" }),
    )
    .expect("expand metrics");
    assert!(has_handle(&mut visual, "report:summary"));
    call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "source:mode:rust" }),
    )
    .expect("switch to Rust DSL");

    // 4. Toggling `inspector:split` splits `text:pane` and `Properties` side-by-side and reduces
    //    viewport width cleanly, then merges back when toggled off.
    let split_on = call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "inspector:split" }),
    )
    .expect("enable split mode");
    assert_eq!(split_on["result"]["split"], json!(true));
    let viewport_split = find_handle(&mut visual, "viewport");
    let text_split = find_handle(&mut visual, "text:pane");
    let dock_split = find_handle(&mut visual, "panel:properties");
    assert!(
        text_split.x >= viewport_split.x + viewport_split.width - 1.0
            && text_split.x + text_split.width <= dock_split.x + 1.0,
        "split mode places text:pane between viewport and panel:properties: vp={viewport_split:?} text={text_split:?} dock={dock_split:?}"
    );
    assert!(
        viewport_unified.width >= viewport_split.width + 260.0,
        "unified mode must give viewport >=260px more width than split mode: unified={} split={}",
        viewport_unified.width,
        viewport_split.width
    );

    // Merge back by toggling `inspector:split` off.
    let split_off = call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "inspector:split" }),
    )
    .expect("disable split mode");
    assert_eq!(split_off["result"]["split"], json!(false));
    let viewport_remerged = find_handle(&mut visual, "viewport");
    let dock_remerged = find_handle(&mut visual, "panel:properties");
    let text_remerged = find_handle(&mut visual, "text:pane");
    assert!(
        (viewport_remerged.width - viewport_unified.width).abs() <= 1.0,
        "merging back restores wide unified viewport: before={} after={}",
        viewport_unified.width,
        viewport_remerged.width
    );
    assert!(
        text_remerged.x >= dock_remerged.x - 0.5
            && text_remerged.x + text_remerged.width <= dock_remerged.x + dock_remerged.width + 0.5,
        "remerged text:pane sits back inside panel:properties: text={text_remerged:?} dock={dock_remerged:?}"
    );
}
