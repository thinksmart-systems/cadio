//! Wave 5 desktop shell integration tests: unclipped Properties inspector with
//! side-by-side compact footer, Browser guide-railed rows and nested detail
//! rows, standard History transport ordering, and non-overlapping Status Bar.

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

fn centre(handle: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(handle.x + handle.width / 2.0),
        gpui_kit::px(handle.y + handle.height / 2.0),
    )
}

#[gpui_kit::test]
fn properties_panel_fills_height_without_clipping_and_aligns_footer_side_by_side(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    call(cx, &view, "doc.create_body", json!({})).expect("box");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");
    cx.update(|window, cx| window.render_frame(cx));

    let summary = find_handle(cx, "report:summary");
    let roll = find_handle(cx, "param:roll");
    let selected = find_handle(cx, "report:selected");
    let has_refusals = cadio_kernel::matrix()
        .into_iter()
        .any(|(_, support)| matches!(support, cadio_kernel::Support::Unsupported(_)));
    let refusals = has_refusals.then(|| find_handle(cx, "report:refusals"));
    let claims = find_handle(cx, "report:claims");
    let add_btn = find_handle(cx, "panel:add_body");
    let begin_btn = find_handle(cx, "panel:begin_body");

    assert!(
        summary.y + summary.height < roll.y,
        "document summary renders above parameter sliders"
    );
    let roll_gap = selected.y - (roll.y + roll.height);
    assert!(
        (0.0..20.0).contains(&roll_gap),
        "selected header sits right after param:roll divider (gap={roll_gap})"
    );
    assert!(
        selected.y + selected.height < add_btn.y
            && claims.y > selected.y
            && refusals
                .as_ref()
                .is_none_or(|r| r.y > selected.y && claims.y > r.y),
        "properties body reaches all the way down to footer without mid-panel void: selected={selected:?}, refusals={refusals:?}, claims={claims:?}, footer={add_btn:?}"
    );
    assert!(
        (add_btn.y - begin_btn.y).abs() <= 2.0 && add_btn.x + add_btn.width <= begin_btn.x,
        "Add body and Preview sit cleanly side-by-side: add={add_btn:?}, preview={begin_btn:?}"
    );

    // Without parameter sliders open, the whole diagnostics block fits above the footer.
    call(cx, &view, "select.clear", json!({})).expect("clear selection");
    cx.update(|window, cx| window.render_frame(cx));
    let idle_claims = find_handle(cx, "report:claims");
    let idle_add = find_handle(cx, "panel:add_body");
    assert!(
        idle_claims.y + idle_claims.height <= idle_add.y,
        "idle properties fits diagnostics cleanly above footer: claims={idle_claims:?}, add={idle_add:?}"
    );
}

#[gpui_kit::test]
fn browser_tree_uses_nested_details_and_unobstructed_visibility_buttons(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "doc.create_body", json!({})).expect("first box");
    call(cx, &view, "doc.create_body", json!({})).expect("second box");
    cx.update(|window, cx| window.render_frame(cx));

    let row1 = find_handle(cx, "tree:feature:f1");
    let detail1 = find_handle(cx, "tree:detail:f1");
    let vis1 = find_handle(cx, "tree:vis:f1");
    assert!(
        row1.height >= 22.0,
        "polished feature row height must be >= 22 px: {row1:?}"
    );
    assert!(
        vis1.x > row1.x + row1.width / 2.0 + 4.0,
        "trailing eye toggle stays clear of row centre: row={row1:?}, vis={vis1:?}"
    );
    assert!(
        detail1.y >= row1.y + row1.height - 1.0 && detail1.x > row1.x,
        "nested detail sits beneath and indented inside tree rail: row={row1:?}, detail={detail1:?}"
    );

    press(cx, &view, "tree:detail:f2").expect("detail row selects owning body");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().selected_feature_ids()),
        vec!["f2".to_owned()]
    );
}

#[gpui_kit::test]
fn history_timeline_orders_transport_start_back_forward_finish(cx: &mut TestAppContext) {
    let (_view, cx) = shell(cx);

    let start = find_handle(cx, "history:start");
    let back = find_handle(cx, "history:back");
    let forward = find_handle(cx, "history:forward");
    let finish = find_handle(cx, "history:finish");

    assert!(
        start.x < back.x && back.x < forward.x && forward.x < finish.x,
        "transport buttons must order start < back < forward < finish: {start:?} {back:?} {forward:?} {finish:?}"
    );
    assert!(
        (start.y - finish.y).abs() <= 2.0,
        "transport buttons share one horizontal pill row"
    );
}

#[gpui_kit::test]
fn status_bar_segments_stay_non_overlapping_and_cycle_filter(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);

    let ordered = [
        "status:unit",
        "status:source",
        "status:revision",
        "status:undo",
        "status:filter",
        "status:message",
        "status:mode",
    ];
    let handles: Vec<HandleInfo> = ordered.iter().map(|name| find_handle(cx, name)).collect();
    for pair in handles.windows(2) {
        let left = &pair[0];
        let right = &pair[1];
        assert!(
            left.width > 0.0 && left.height > 0.0 && right.width > 0.0 && right.height > 0.0,
            "status handles must have positive bounds: {left:?} / {right:?}"
        );
        assert!(
            left.x + left.width <= right.x + 1.0,
            "status segments must not overlap: {left:?} vs {right:?}"
        );
    }

    let filter_btn = find_handle(cx, "status:filter");
    let pt = centre(&filter_btn);
    let mods = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(pt, gpui_kit::MouseButton::Left, mods);
    cx.simulate_mouse_up(pt, gpui_kit::MouseButton::Left, mods);
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().filter()),
        PickFilter::Faces
    );
}
