//! Wave 1 desktop shell integration tests: full-catalogue palette, schema-driven
//! task cards, multi-selection deletion, inspect compare tile, non-duplicated
//! property summary with always-visible capability refusals, and scrollable panes.

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::{CommandError, HandleInfo, Registry, Session, UiSnapshot, builtin};

fn shell(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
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

#[gpui_kit::test]
fn palette_shows_full_catalogue_with_reasons_and_appbar_opens_it(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    let total_commands = cx.update(|_, cx| view.read(cx).registry().commands().len());
    assert!(total_commands > 8, "expected > 8 built-in commands");

    // App bar publishes `appbar:palette` bound to `ui.palette` with no inert `appbar:settings`.
    assert!(
        !has_handle(cx, "appbar:settings"),
        "inert appbar:settings furniture must be removed"
    );
    let palette_btn = find_handle(cx, "appbar:palette");
    assert!(palette_btn.enabled, "appbar:palette must be enabled");
    assert_eq!(palette_btn.command.as_deref(), Some("ui.palette"));

    // Pressing `appbar:palette` opens the palette showing the full catalogue without an 8-item cap.
    press(cx, &view, "appbar:palette").expect("appbar:palette opens palette");
    assert!(has_handle(cx, "picker"), "palette overlay must be open");

    let all_handles = snapshot(cx);
    let entries: Vec<&HandleInfo> = all_handles
        .iter()
        .filter(|handle| handle.name.starts_with("picker:entry:"))
        .collect();
    assert!(
        entries.len() >= total_commands,
        "palette must list all {total_commands} commands without an 8-item cap, got {}",
        entries.len()
    );
    assert!(
        entries[0].height >= 18.0,
        "scrollable entries must retain row height instead of squishing: {:?}",
        entries[0]
    );
    let last_entry = entries.last().expect("at least one entry");
    assert!(
        last_entry.y > entries[0].y + 340.0,
        "full command list overflows vertically inside the bounded scroll container"
    );

    // Unavailable commands (such as `doc.undo` on a fresh document) appear disabled.
    let undo_entry = entries
        .iter()
        .copied()
        .find(|handle| handle.params == Some(json!({ "command": "doc.undo" })))
        .expect("doc.undo must appear in full palette");
    assert_eq!(undo_entry.command.as_deref(), Some("ui.palette_run"));
    assert!(
        !undo_entry.enabled,
        "doc.undo must be disabled when nothing is undoable: {undo_entry:?}"
    );

    // Filtering matches group label + id/label (`Modify` + `shell` -> includes `doc.shell`).
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("m o d i f y space s h e l l");
    cx.update(|window, cx| window.render_frame(cx));

    let filtered: Vec<HandleInfo> = snapshot(cx)
        .into_iter()
        .filter(|handle| handle.name.starts_with("picker:entry:"))
        .collect();
    assert!(
        filtered
            .iter()
            .any(|handle| handle.params == Some(json!({ "command": "doc.shell" }))),
        "group + command filter must match doc.shell: {filtered:?}"
    );

    // Clear query and filter specifically to `doc.undo`, then verify activating disabled `doc.undo`
    // refuses cleanly without mutating the document.
    for _ in 0..12 {
        cx.simulate_keystrokes("backspace");
    }
    cx.simulate_keystrokes("d o c . u n d o");
    cx.update(|window, cx| window.render_frame(cx));

    let undo_filtered = snapshot(cx)
        .into_iter()
        .find(|handle| {
            handle.name.starts_with("picker:entry:")
                && handle.params == Some(json!({ "command": "doc.undo" }))
        })
        .expect("doc.undo filtered row");
    assert!(!undo_filtered.enabled);

    let rev_before = cx.update(|_, cx| view.read(cx).session().revision());
    let press_err =
        press(cx, &view, &undo_filtered.name).expect_err("pressing disabled row must refuse");
    assert_eq!(press_err["kind"], json!("refused"));

    let run_err = call(
        cx,
        &view,
        "ui.palette_run",
        json!({ "command": "doc.undo" }),
    )
    .expect_err("ui.palette_run on unavailable command must refuse");
    assert_eq!(run_err["kind"], json!("refused"));
    assert!(
        run_err["message"]
            .as_str()
            .unwrap_or_default()
            .contains("nothing to undo"),
        "expected unavailability reason, got {run_err}"
    );
    let outcome = cx.update(|_, cx| view.read(cx).last_outcome().map(str::to_owned));
    assert!(
        outcome
            .as_deref()
            .unwrap_or_default()
            .contains("nothing to undo"),
        "refusal reason must surface on last_outcome: {outcome:?}"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev_before,
        "refused palette command must not mutate document"
    );
}

#[gpui_kit::test]
fn shell_ribbon_tile_opens_task_card_commits_and_keeps_card_on_refusal(cx: &mut TestAppContext) {
    // Headless Registry::call remains strict and side-effect-free for parameterized & ui.task* commands.
    let reg = Registry::new(builtin());
    let mut headless = Session::new();
    let ui = UiSnapshot::default();
    headless
        .create_body(20.0, 10.0, 5.0, 5.0, None, None)
        .expect("box");
    let headless_before = (headless.revision(), headless.features().len());
    let err = reg
        .call("doc.shell", json!({}), &mut headless, &ui)
        .expect_err("headless doc.shell without params must return InvalidParams");
    assert!(matches!(err, CommandError::InvalidParams(_)));
    reg.call(
        "ui.task",
        json!({ "command": "doc.shell" }),
        &mut headless,
        &ui,
    )
    .expect("ui.task validates");
    assert_eq!(
        (headless.revision(), headless.features().len()),
        headless_before,
        "headless calls must stay side-effect-free"
    );

    // Interactive shell flow: create box -> open doc.shell task card from ribbon tile.
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("box created");
    cx.update(|window, cx| window.render_frame(cx));

    let shell_tile = find_handle(cx, "toolbar:doc.shell");
    assert!(
        shell_tile.enabled,
        "toolbar:doc.shell must be enabled when a body exists"
    );
    assert_eq!(shell_tile.command.as_deref(), Some("ui.task"));
    assert_eq!(
        shell_tile.params,
        Some(json!({ "command": "doc.shell" })),
        "ribbon tile must launch ui.task for doc.shell"
    );

    press(cx, &view, "toolbar:doc.shell").expect("ribbon tile opens task card");
    for expected in [
        "task:target:id",
        "param:wall",
        "param:open",
        "task:commit",
        "task:cancel",
    ] {
        assert!(
            has_handle(cx, expected),
            "expected task card handle `{expected}`"
        );
    }

    // Exercise task target and choice controls.
    press(cx, &view, "task:target:id").expect("target slot updates");
    let open_chip = find_handle(cx, "param:open");
    let open_center = gpui_kit::point(
        gpui_kit::px(open_chip.x + open_chip.width / 2.0),
        gpui_kit::px(open_chip.y + open_chip.height / 2.0),
    );
    cx.simulate_mouse_down(
        open_center,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        open_center,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));

    // Set impossible wall thickness (40.0 on 10mm box) -> commit refuses and keeps task card open.
    call(
        cx,
        &view,
        "ui.task_param",
        json!({ "key": "wall", "value": 40.0 }),
    )
    .expect("wall param updated");
    cx.update(|window, cx| window.render_frame(cx));

    let refused = press(cx, &view, "task:commit").expect_err("impossible wall must refuse");
    assert_eq!(refused["kind"], json!("refused"));
    assert!(
        has_handle(cx, "task:commit") && has_handle(cx, "param:wall"),
        "task card must stay open on refusal"
    );
    let msg = cx.update(|_, cx| view.read(cx).task_message());
    assert!(
        msg.as_deref().is_some_and(|text| !text.is_empty()),
        "task card must surface refusal reason: {msg:?}"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        1,
        "refused commit must not create a feature"
    );

    // Fix wall to 2.0 and commit -> succeeds as 1 undoable step and closes task card.
    call(
        cx,
        &view,
        "ui.task_param",
        json!({ "key": "wall", "value": 2.0 }),
    )
    .expect("valid wall param updated");
    cx.update(|window, cx| window.render_frame(cx));

    press(cx, &view, "task:commit").expect("valid shell commits");
    assert!(
        !has_handle(cx, "task:commit"),
        "task card must close after successful commit"
    );
    let feature_ids: Vec<String> = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .iter()
            .map(|f| f.id.clone())
            .collect()
    });
    assert_eq!(feature_ids, vec!["f1".to_owned(), "f2".to_owned()]);

    // One undo removes f2 and leaves f1.
    call(cx, &view, "doc.undo", json!({})).expect("undo shell");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        1
    );
}

#[gpui_kit::test]
fn palette_opens_task_card_for_fillet_and_escape_cancels_before_selection(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("box");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");
    cx.update(|window, cx| window.render_frame(cx));

    let opened = call(
        cx,
        &view,
        "ui.palette_run",
        json!({ "command": "doc.fillet" }),
    )
    .expect("palette opens doc.fillet task card");
    assert_eq!(opened["open"], json!(true));
    assert_eq!(opened["command"], json!("doc.fillet"));
    cx.update(|window, cx| window.render_frame(cx));

    assert!(has_handle(cx, "task:target:id"));
    assert!(has_handle(cx, "param:radius"));
    assert!(has_handle(cx, "task:commit"));

    // First Escape cancels task card while keeping `f1` selected.
    let esc1 = call(cx, &view, "ui.escape", json!({})).expect("first escape");
    assert_eq!(esc1["escaped"], json!("task"));
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "task:commit"), "task card must close");
    assert_eq!(
        cx.update(|_, cx| view
            .read(cx)
            .session()
            .selected_feature_id()
            .map(str::to_owned)),
        Some("f1".to_owned()),
        "selection must remain intact after cancelling task card"
    );

    // Second Escape clears the selection as usual.
    call(cx, &view, "ui.escape", json!({})).expect("second escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view
            .read(cx)
            .session()
            .selected_feature_id()
            .map(str::to_owned)),
        None,
        "second escape clears selection"
    );
}

#[gpui_kit::test]
fn boolean_and_fit_task_cards_bind_two_bodies_and_commit(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({
            "points": [[-10, -5], [10, -5], [10, 5], [-10, 5]],
            "below": 5.0,
            "above": 5.0
        }),
    )
    .expect("first box");
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({
            "points": [[0, -3], [20, -3], [20, 3], [0, 3]],
            "below": 5.0,
            "above": 5.0
        }),
    )
    .expect("second overlapping crossing box");
    cx.update(|window, cx| window.render_frame(cx));

    // 1. doc.fit task card binds `a` and `b` and commits.
    press(cx, &view, "toolbar:doc.fit").expect("open doc.fit task card");
    assert!(has_handle(cx, "task:target:a"));
    assert!(has_handle(cx, "task:target:b"));
    assert!(has_handle(cx, "param:declared"));
    assert!(has_handle(cx, "param:tolerance"));

    // Cycle `a` and `b` via target handles, then set `a=f1`, `b=f2` via selection sync.
    press(cx, &view, "task:target:a").expect("focus/cycle target a");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("bind a=f1");
    call(cx, &view, "select.entity", json!({ "entity": "f2" })).expect("bind b=f2");
    cx.update(|window, cx| window.render_frame(cx));

    press(cx, &view, "task:commit").expect("commit doc.fit");
    assert!(!has_handle(cx, "task:commit"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        3,
        "fit feature added"
    );

    // Undo fit so f1 & f2 remain the active bodies for boolean.
    call(cx, &view, "doc.undo", json!({})).expect("undo fit");
    cx.update(|window, cx| window.render_frame(cx));

    // 2. doc.boolean task card binds `a` and `b` and commits.
    press(cx, &view, "toolbar:doc.boolean").expect("open doc.boolean task card");
    assert!(has_handle(cx, "task:target:a"));
    assert!(has_handle(cx, "task:target:b"));
    assert!(has_handle(cx, "param:operation"));

    press(cx, &view, "task:commit").expect("commit doc.boolean");
    assert!(!has_handle(cx, "task:commit"));
    let count = cx.update(|_, cx| view.read(cx).session().features().len());
    assert_eq!(count, 3, "boolean added resulting body f3");
}

#[gpui_kit::test]
fn multi_delete_compare_tile_and_visible_refusals_with_selected_body(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("f1");
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 12.0, "height": 12.0, "below": 4.0, "above": 4.0 }),
    )
    .expect("f2");
    cx.update(|window, cx| window.render_frame(cx));

    // With nothing selected, `toolbar:doc.delete_features` is disabled.
    let del_idle = find_handle(cx, "toolbar:doc.delete_features");
    assert!(!del_idle.enabled);

    // Select both bodies -> `toolbar:doc.delete_features` becomes enabled with `ids: ["f1", "f2"]`.
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");
    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f2", "additive": true }),
    )
    .expect("select f2");
    cx.update(|window, cx| window.render_frame(cx));

    let del_active = find_handle(cx, "toolbar:doc.delete_features");
    assert!(del_active.enabled);
    assert_eq!(
        del_active.params,
        Some(json!({ "ids": ["f1", "f2"] })),
        "multi-selection binds ids array"
    );

    // Selecting a body keeps capability refusals visible and avoids duplicate `Bodies` summary.
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select single body f1");
    cx.update(|window, cx| window.render_frame(cx));
    let report = call(cx, &view, "observe.report", json!({})).expect("report");
    if !report["refusals"]
        .as_array()
        .is_some_and(|items| items.is_empty())
    {
        let refusals = find_handle(cx, "report:refusals");
        assert!(
            refusals.width > 0.0 && refusals.height > 0.0,
            "capability refusals must remain visible when a body is selected: {refusals:?}"
        );
    }
    let summary = find_handle(cx, "report:summary");
    let first_param = find_handle(cx, "param:width");
    let last_param = find_handle(cx, "param:roll");
    let selected_hdr = find_handle(cx, "report:selected");
    assert!(
        summary.y + summary.height < first_param.y,
        "document summary renders once above selected parameters"
    );
    // Only the single divider (~9px) sits between `param:roll` and `SELECTED BODY`.
    let gap = selected_hdr.y - (last_param.y + last_param.height);
    assert!(
        gap < 20.0,
        "expected no duplicate document summary below param rows (gap={gap})"
    );

    // Re-select both and delete via `toolbar:doc.delete_features`, then undo and delete via shift-delete.
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");
    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f2", "additive": true }),
    )
    .expect("select f2");
    cx.update(|window, cx| window.render_frame(cx));

    press(cx, &view, "toolbar:doc.delete_features").expect("delete both bodies");
    assert!(cx.update(|_, cx| view.read(cx).session().features().is_empty()));
    assert!(cx.update(|_, cx| view.read(cx).session().selected_feature_ids().is_empty()));

    // Undo restores both in one step; roll forward to restored features and test shortcut path (`doc.delete_features` with `{}`).
    call(cx, &view, "doc.undo", json!({})).expect("undo multi-delete");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        2
    );
    call(cx, &view, "doc.rollback", json!({ "index": 2 })).expect("roll forward after undo");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");
    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f2", "additive": true }),
    )
    .expect("select f2");
    call(cx, &view, "doc.delete_features", json!({}))
        .expect("shortcut dispatch binds multi-selection ids");
    assert!(cx.update(|_, cx| view.read(cx).session().features().is_empty()));

    // Switch to Inspect ribbon tab and toggle Compare (`ui.toggle_diff`).
    let tab_inspect = find_handle(cx, "ribbon:tab:Inspect");
    let tab_pt = gpui_kit::point(
        gpui_kit::px(tab_inspect.x + tab_inspect.width / 2.0),
        gpui_kit::px(tab_inspect.y + tab_inspect.height / 2.0),
    );
    cx.simulate_mouse_down(
        tab_pt,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        tab_pt,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::default(),
    );
    cx.update(|window, cx| window.render_frame(cx));

    let compare_tile = find_handle(cx, "toolbar:ui.toggle_diff");
    assert!(compare_tile.enabled);
    let toggled = press(cx, &view, "toolbar:ui.toggle_diff").expect("toggle compare pane");
    assert_eq!(toggled["result"]["open"], json!(true));
    assert!(has_handle(cx, "diff"), "diff pane must be visible");

    // Verify fixed history transport controls remain visible alongside scrollable history strip
    // even when many bodies are added.
    for _ in 0..25 {
        call(cx, &view, "doc.create_body", json!({})).expect("body");
    }
    cx.update(|window, cx| window.render_frame(cx));
    for fixed in [
        "history:back",
        "history:forward",
        "history:start",
        "history:finish",
    ] {
        let h = find_handle(cx, fixed);
        assert!(
            h.width > 0.0 && h.height > 0.0,
            "`{fixed}` must stay visible"
        );
    }

    // Verify browser tree rows keep height rather than compressing when overflowing.
    let feature_ids: Vec<String> = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .iter()
            .map(|f| f.id.clone())
            .collect()
    });
    let browser = find_handle(cx, "card:browser");
    let first_tree = find_handle(cx, &format!("tree:feature:{}", feature_ids[0]));
    let last_tree = find_handle(
        cx,
        &format!("tree:feature:{}", feature_ids.last().expect("last feature")),
    );
    assert!(first_tree.height >= 16.0);
    assert!(
        last_tree.y > browser.y + browser.height,
        "overflowing browser rows scroll rather than inflating browser card height"
    );

    // Verify side panes (`text`, `bom`, `agent`, `diff`) render cleanly when opened.
    call(cx, &view, "ui.toggle_text", json!({})).expect("open text pane");
    call(cx, &view, "ui.toggle_bom", json!({})).expect("open bom pane");
    call(cx, &view, "ui.toggle_agent", json!({})).expect("open agent pane");
    cx.update(|window, cx| window.render_frame(cx));
    for pane_name in ["text:pane", "bom", "agent", "diff"] {
        let pane_handle = find_handle(cx, pane_name);
        assert!(
            pane_handle.width > 0.0 && pane_handle.height > 0.0,
            "`{pane_name}` must render cleanly"
        );
    }
}

#[gpui_kit::test]
fn task_text_input_consumes_shortcut_keys_and_escape_cancels(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "doc.create_body", json!({})).expect("box");
    cx.update(|window, cx| window.render_frame(cx));

    // `doc.import_step` has required `path: String` and no Number fields, so `focused_text` starts on `path`.
    call(
        cx,
        &view,
        "ui.palette_run",
        json!({ "command": "doc.import_step" }),
    )
    .expect("open doc.import_step task card");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "task:input:path"));
    assert!(has_handle(cx, "task:commit"));

    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    // 'b' is bound to `doc.create_body`; while `focused_text` is active it must type, not add a box.
    cx.simulate_keystrokes("b");
    cx.simulate_keystrokes("backspace");
    cx.simulate_keystrokes("p a r t . s t p");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        1,
        "bound shortcut `b` must be consumed by task text field"
    );

    // Escape closes the task card (`focused_param` is None on doc.import_step).
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "task:commit"), "escape cancels task card");
}
