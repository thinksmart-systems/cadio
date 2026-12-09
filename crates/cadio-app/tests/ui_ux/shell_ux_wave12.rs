//! Wave 12 desktop shell integration tests:
//! 1. Async background rebuild progress telemetry (`observe.ui["rebuild"]`, `status:rebuild`,
//!    `status:rebuild_stop`), cooperative cancellation via `status:rebuild_stop` / `ui.rebuild_cancel`
//!    / idle-modal `ui.escape`, single-undo-step completion, stale generation dropping & burst
//!    coalescing, and non-mutating pre-submit / off-thread failure preservation.
//! 2. Multi-resolution (`1280×720` @ `1×`, `1440×900` @ `1×`, `3840×2160` physical = `1920×1080`
//!    logical @ `2×`) dark/light layout invariants across `Model`/`View`/`Inspect` tabs, `status_bar`
//!    non-overlap/truncation, and zero pairwise viewport HUD overlap.
//! 3. 50-body GPU scene mesh-generation cache reuse (`Shell::gpu_mesh_generation()`) across
//!    `view.orbit` and `select.hover*` updates, advancing strictly when geometry mutates.

use std::time::{Duration, Instant};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::program::save;
use cadio_app::session::{HandleInfo, ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_model::{Document, DocumentId, Record, Unit};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

fn open_shell_window(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(dark, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(scale);
            shell
        },
    );
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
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

fn call_no_frame(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
        .expect("shell update")
}

fn snapshot(visual: &mut VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    snapshot(visual)
        .into_iter()
        .find(|handle| handle.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    snapshot(visual).iter().any(|handle| handle.name == name)
}

fn build_program_text(name: &str, widths: &[f64]) -> String {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.set_name(name.to_owned());
    for &width in widths {
        registry
            .call(
                "doc.create_body",
                json!({ "width": width, "height": 10.0, "below": 5.0, "above": 5.0 }),
                &mut session,
                &ui,
            )
            .expect("create body for program");
    }
    save(&session).to_text()
}

fn wait_until_rebuild_active_phase(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    generation: u64,
    timeout: Duration,
) -> Value {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        frame(visual);
        let progress = handle
            .update(visual, |shell, _, cx| shell.ui_snapshot(cx).rebuild)
            .expect("read ui_snapshot");
        if let Some(p) = progress
            && p.generation == generation
            && matches!(
                p.phase,
                cadio_app::session::rebuild::RebuildPhase::Replaying
                    | cadio_app::session::rebuild::RebuildPhase::Finalizing
            )
        {
            return call_no_frame(visual, handle, "observe.ui", json!({})).expect("observe.ui");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!(
        "timed out waiting for rebuild generation {generation} to enter replaying/finalizing; last ui = {}",
        call_no_frame(visual, handle, "observe.ui", json!({})).expect("observe.ui")
    );
}

fn wait_until_rebuild_settled(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    generation: u64,
    timeout: Duration,
) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        frame(visual);
        let progress = handle
            .update(visual, |shell, _, cx| shell.ui_snapshot(cx).rebuild)
            .expect("read ui_snapshot");
        if let Some(p) = progress
            && p.generation == generation
            && matches!(
                p.phase,
                cadio_app::session::rebuild::RebuildPhase::Completed
                    | cadio_app::session::rebuild::RebuildPhase::Cancelled
                    | cadio_app::session::rebuild::RebuildPhase::Failed
            )
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!(
        "timed out waiting for rebuild generation {generation} to settle; last ui = {}",
        call_no_frame(visual, handle, "observe.ui", json!({})).expect("observe.ui")
    );
}

fn total_feature_volume(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
) -> f64 {
    let doc =
        call_no_frame(visual, handle, "observe.document", json!({})).expect("observe.document");
    doc["features"]
        .as_array()
        .expect("features array")
        .iter()
        .filter_map(|f| f["volume"].as_f64())
        .sum()
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    const EPS: f32 = 0.5;
    let a_right = a.x + a.width;
    let a_bottom = a.y + a.height;
    let b_right = b.x + b.width;
    let b_bottom = b.y + b.height;
    a.x + EPS < b_right && b.x + EPS < a_right && a.y + EPS < b_bottom && b.y + EPS < a_bottom
}

fn assert_status_bar_layout(
    visual: &mut VisualTestContext,
    win_w: f32,
    win_h: f32,
    names: &[&str],
    context: &str,
) {
    let history = find_handle(visual, "history");
    let status_top = history.y + history.height;
    assert!(
        (status_top - (win_h - 28.0)).abs() <= 1.0,
        "[{context}] bottom chrome must keep 66 px (history 38 + status 28): history={history:?}, win_h={win_h}"
    );
    let handles: Vec<HandleInfo> = names.iter().map(|n| find_handle(visual, n)).collect();
    for h in &handles {
        assert!(
            h.width > 0.0 && h.height > 0.0,
            "[{context}] status handle `{}` must have non-zero size: {h:?}",
            h.name
        );
        assert!(
            h.x >= 0.0 && h.x + h.width <= win_w + 0.5,
            "[{context}] status handle `{}` overflows window width {win_w}: {h:?}",
            h.name
        );
        assert!(
            h.y >= status_top - 0.5 && h.y + h.height <= win_h + 0.5,
            "[{context}] status handle `{}` outside 28 px status bar [{status_top}..{win_h}]: {h:?}",
            h.name
        );
    }
    for pair in handles.windows(2) {
        let left = &pair[0];
        let right = &pair[1];
        assert!(
            left.x + left.width <= right.x + 0.5,
            "[{context}] status handles overlap or out of order: `{}` ({left:?}) vs `{}` ({right:?})",
            left.name,
            right.name
        );
    }
}

fn assert_hud_overlays_disjoint(
    visual: &mut VisualTestContext,
    viewport: &HandleInfo,
    expected_present: &[&str],
    context: &str,
) {
    let all_handles = snapshot(visual);
    for req in expected_present {
        assert!(
            all_handles.iter().any(|h| h.name == *req),
            "[{context}] expected HUD handle `{req}` to be mounted"
        );
    }
    let hud_names = [
        "viewport:compass",
        "viewport:nav",
        "isolate:banner",
        "section:bar",
        "measure:bar",
        "explode:bar",
        "task:banner",
        "patch:bar",
        "sketch:bar",
    ];
    let active_huds: Vec<HandleInfo> = all_handles
        .iter()
        .filter(|h| hud_names.contains(&h.name.as_str()))
        .cloned()
        .collect();
    for h in &active_huds {
        assert!(
            h.width > 0.0 && h.height > 0.0,
            "[{context}] HUD `{}` empty bounds: {h:?}",
            h.name
        );
        assert!(
            h.x >= viewport.x - 0.5
                && h.y >= viewport.y - 0.5
                && h.x + h.width <= viewport.x + viewport.width + 0.5
                && h.y + h.height <= viewport.y + viewport.height + 0.5,
            "[{context}] HUD `{}` escapes viewport {viewport:?}: {h:?}",
            h.name
        );
    }
    for (i, a) in active_huds.iter().enumerate() {
        for b in &active_huds[i + 1..] {
            assert!(
                !boxes_overlap(a, b),
                "[{context}] HUD bounding-box overlap between `{}` ({a:?}) and `{}` ({b:?}) inside viewport {viewport:?}",
                a.name,
                b.name
            );
        }
    }
    // Verify individual nav:* chips sit inside viewport:nav cleanly without overlapping each other.
    let nav_items: Vec<HandleInfo> = all_handles
        .iter()
        .filter(|h| h.name.starts_with("nav:"))
        .cloned()
        .collect();
    let nav_bar = find_handle(visual, "viewport:nav");
    for item in &nav_items {
        assert!(
            item.x >= nav_bar.x - 0.5
                && item.x + item.width <= nav_bar.x + nav_bar.width + 0.5
                && item.y >= nav_bar.y - 0.5
                && item.y + item.height <= nav_bar.y + nav_bar.height + 0.5,
            "[{context}] nav item `{}` escapes viewport:nav {nav_bar:?}: {item:?}",
            item.name
        );
    }
    for (i, a) in nav_items.iter().enumerate() {
        for b in &nav_items[i + 1..] {
            assert!(
                !boxes_overlap(a, b),
                "[{context}] nav item overlap between `{}` ({a:?}) and `{}` ({b:?})",
                a.name,
                b.name
            );
        }
    }
}

#[gpui_kit::test]
fn wave12_async_rebuild_progress_cancellation_and_stale_drop(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);

    // Build initial 1-body baseline (`f1`).
    call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create baseline f1");

    let (rev0, undo0, prog0, vol0) = {
        let vol = total_feature_volume(&mut visual, &handle);
        let state = handle
            .update(&mut visual, |shell, _, _| {
                (
                    shell.session().revision(),
                    shell.session().undo_depth(),
                    shell.session().program().to_vec(),
                )
            })
            .expect("baseline state");
        (state.0, state.1, state.2, vol)
    };

    let program_3 = build_program_text("async-three", &[14.0, 16.0, 18.0]);

    // 1. Trigger `ui.rebuild_async` with delay_ms=120 -> verify `status:rebuild`, `status:rebuild_stop`,
    //    `observe.ui["rebuild"]`, and cancel via `status:rebuild_stop` preserving `f1` untouched.
    let submitted = call_no_frame(
        &mut visual,
        &handle,
        "ui.rebuild_async",
        json!({ "text": program_3, "delay_ms": 120 }),
    )
    .expect("submit async rebuild");
    assert_eq!(submitted["accepted"], json!(true));
    let gen1 = submitted["generation"].as_u64().expect("generation");
    assert!(gen1 >= 1);
    assert_eq!(submitted["total"], json!(3));
    assert_eq!(submitted["delay_ms"], json!(120));

    let ui_mid =
        wait_until_rebuild_active_phase(&mut visual, &handle, gen1, Duration::from_secs(2));
    assert_eq!(ui_mid["rebuild"]["generation"], json!(gen1));
    assert!(
        matches!(
            ui_mid["rebuild"]["phase"].as_str(),
            Some("queued" | "replaying" | "finalizing")
        ),
        "unexpected mid-flight phase: {}",
        ui_mid["rebuild"]
    );
    assert!(has_handle(&mut visual, "status:rebuild"));
    assert!(has_handle(&mut visual, "status:rebuild_stop"));
    let stop_handle = find_handle(&mut visual, "status:rebuild_stop");
    assert_eq!(
        stop_handle.command.as_deref(),
        Some("ui.rebuild_cancel"),
        "status:rebuild_stop must fire ui.rebuild_cancel"
    );
    assert_status_bar_layout(
        &mut visual,
        1280.0,
        720.0,
        &[
            "status:unit",
            "status:source",
            "status:revision",
            "status:agent",
            "status:undo",
            "status:filter",
            "status:rebuild",
            "status:rebuild_stop",
            "status:message",
            "status:mode",
        ],
        "active-rebuild-status-bar",
    );

    // Press `status:rebuild_stop` -> cancels cleanly without mutating f1.
    let pressed = call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "status:rebuild_stop" }),
    )
    .expect("press status:rebuild_stop");
    assert_eq!(pressed["command"], json!("ui.rebuild_cancel"));
    assert_eq!(pressed["result"]["cancelled"], json!(true));
    assert_eq!(pressed["result"]["generation"], json!(gen1));

    // Wait past delay_ms and pump frames -> prior f1 stays completely untouched.
    std::thread::sleep(Duration::from_millis(160));
    frame(&mut visual);
    frame(&mut visual);

    assert!(!has_handle(&mut visual, "status:rebuild"));
    assert!(!has_handle(&mut visual, "status:rebuild_stop"));
    let ui_after_cancel =
        call_no_frame(&mut visual, &handle, "observe.ui", json!({})).expect("observe.ui");
    assert_eq!(ui_after_cancel["rebuild"]["phase"], json!("cancelled"));
    let vol_after_cancel = total_feature_volume(&mut visual, &handle);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().revision(), rev0);
            assert_eq!(shell.session().undo_depth(), undo0);
            assert_eq!(shell.session().features().len(), 1);
            assert_eq!(shell.session().program(), prog0.as_slice());
        })
        .expect("check baseline after cancel");
    assert!(
        (vol_after_cancel - vol0).abs() < 1e-6,
        "volume changed after cancel: {vol_after_cancel} vs {vol0}"
    );

    // 1b. Idle-modal/task-free `ui.escape` cancels active rebuild; modal-open `ui.escape` dismisses modal first.
    let sub_esc = call_no_frame(
        &mut visual,
        &handle,
        "ui.rebuild_async",
        json!({ "text": program_3, "delay_ms": 180 }),
    )
    .expect("submit for escape");
    let gen_esc = sub_esc["generation"].as_u64().expect("gen_esc");
    wait_until_rebuild_active_phase(&mut visual, &handle, gen_esc, Duration::from_secs(2));
    let esc_res = call(&mut visual, &handle, "ui.escape", json!({})).expect("ui.escape");
    assert_eq!(esc_res["escaped"], json!("rebuild"));
    assert_eq!(esc_res["cancelled"], json!(true));
    std::thread::sleep(Duration::from_millis(210));
    frame(&mut visual);
    assert!(!has_handle(&mut visual, "status:rebuild"));
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().revision(), rev0);
            assert_eq!(shell.session().features().len(), 1);
        })
        .expect("escape cancel preserved document");

    // With modal (`ui.picker`) open, `ui.escape` closes the picker without cancelling rebuild.
    let sub_modal = call_no_frame(
        &mut visual,
        &handle,
        "ui.rebuild_async",
        json!({ "text": program_3, "delay_ms": 200 }),
    )
    .expect("submit for modal escape");
    let gen_modal = sub_modal["generation"].as_u64().expect("gen_modal");
    frame(&mut visual);
    call(&mut visual, &handle, "ui.picker", json!({})).expect("open picker");
    assert!(has_handle(&mut visual, "picker"));
    call(&mut visual, &handle, "ui.escape", json!({})).expect("escape picker");
    assert!(!has_handle(&mut visual, "picker"));
    assert!(
        has_handle(&mut visual, "status:rebuild"),
        "modal escape must not cancel active rebuild gen {gen_modal}"
    );
    call(&mut visual, &handle, "ui.rebuild_cancel", json!({})).expect("cancel modal rebuild");

    // 2. Run `ui.rebuild_async` to completion (no cancel) -> 1 undo step, idle status bar.
    let sub_ok = call_no_frame(
        &mut visual,
        &handle,
        "ui.rebuild_async",
        json!({ "text": program_3, "delay_ms": 40 }),
    )
    .expect("submit completion rebuild");
    let gen_ok = sub_ok["generation"].as_u64().expect("gen_ok");
    wait_until_rebuild_settled(&mut visual, &handle, gen_ok, Duration::from_secs(3));
    let ui_done = call_no_frame(&mut visual, &handle, "observe.ui", json!({})).expect("observe.ui");
    assert_eq!(ui_done["rebuild"]["phase"], json!("completed"));
    assert_eq!(ui_done["rebuild"]["completed"], json!(3));
    assert_eq!(ui_done["rebuild"]["total"], json!(3));
    assert!(!has_handle(&mut visual, "status:rebuild"));
    assert!(!has_handle(&mut visual, "status:rebuild_stop"));
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().name(), "async-three");
            assert_eq!(shell.session().features().len(), 3);
            assert_eq!(shell.session().revision(), rev0 + 1);
            assert_eq!(shell.session().undo_depth(), undo0 + 1);
        })
        .expect("completed rebuild applied");

    call(&mut visual, &handle, "doc.undo", json!({})).expect("single-step undo");
    let vol_undone = total_feature_volume(&mut visual, &handle);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().features().len(), 1);
        })
        .expect("undo restored single body");
    assert!((vol_undone - vol0).abs() < 1e-6);

    // 3. Rapid gen 1 (`delay_ms: 140`) superseded by burst + gen 2 (`delay_ms: 10`) -> only gen 2 applies.
    let doc_stale = build_program_text("stale-gen1", &[22.0, 24.0]);
    let doc_mid = build_program_text("mid-coalesced", &[26.0]);
    let doc_gen2 = build_program_text("winner-gen2", &[30.0, 32.0]);

    let s1 = call_no_frame(
        &mut visual,
        &handle,
        "ui.rebuild_async",
        json!({ "text": doc_stale, "delay_ms": 140 }),
    )
    .expect("gen1 slow");
    let g_stale = s1["generation"].as_u64().expect("g_stale");
    wait_until_rebuild_active_phase(&mut visual, &handle, g_stale, Duration::from_secs(2));

    let _smid = call_no_frame(
        &mut visual,
        &handle,
        "ui.rebuild_async",
        json!({ "text": doc_mid, "delay_ms": 120 }),
    )
    .expect("coalesced mid");
    let s2 = call_no_frame(
        &mut visual,
        &handle,
        "ui.rebuild_async",
        json!({ "text": doc_gen2, "delay_ms": 10 }),
    )
    .expect("gen2 winner");
    let g_winner = s2["generation"].as_u64().expect("g_winner");
    assert!(g_winner > g_stale);

    wait_until_rebuild_settled(&mut visual, &handle, g_winner, Duration::from_secs(3));
    let ui_winner =
        call_no_frame(&mut visual, &handle, "observe.ui", json!({})).expect("observe.ui");
    assert_eq!(ui_winner["rebuild"]["phase"], json!("completed"));
    std::thread::sleep(Duration::from_millis(160));
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().name(), "winner-gen2");
            assert_eq!(shell.session().features().len(), 2);
            let widths: Vec<f64> = shell
                .session()
                .program()
                .iter()
                .filter_map(|r| r.params["width"].as_f64())
                .collect();
            assert_eq!(widths, vec![30.0, 32.0]);
        })
        .expect("only gen2 geometry applied");

    // 4. Pre-submit refusal and off-thread failing program preserve prior valid session.
    let (rev_valid, undo_valid, vol_valid) = {
        let vol = total_feature_volume(&mut visual, &handle);
        let state = handle
            .update(&mut visual, |shell, _, _| {
                (shell.session().revision(), shell.session().undo_depth())
            })
            .expect("valid snapshot");
        (state.0, state.1, vol)
    };

    assert!(
        call(
            &mut visual,
            &handle,
            "ui.rebuild_async",
            json!({ "text": "   \n" }),
        )
        .is_err(),
        "blank text must refuse pre-submit"
    );

    let mut failing_doc = Document::new(
        DocumentId::new("failing").expect("doc id"),
        "failing",
        Unit::Millimetre,
    );
    failing_doc.push(Record::new(
        "h1",
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    ));
    failing_doc.push(Record::new(
        "h2",
        "doc.cut_hole",
        json!({ "id": "f1", "radius": 100.0 }),
    ));
    let sub_fail = call_no_frame(
        &mut visual,
        &handle,
        "ui.rebuild_async",
        json!({ "text": failing_doc.to_text(), "delay_ms": 10 }),
    )
    .expect("syntactically valid failing program accepted for async eval");
    let g_fail = sub_fail["generation"].as_u64().expect("g_fail");
    wait_until_rebuild_settled(&mut visual, &handle, g_fail, Duration::from_secs(3));

    handle
        .update(&mut visual, |shell, _, cx| {
            assert_eq!(shell.session().name(), "winner-gen2");
            assert_eq!(shell.session().revision(), rev_valid);
            assert_eq!(shell.session().undo_depth(), undo_valid);
            assert!(
                shell
                    .last_outcome()
                    .is_some_and(|msg| msg.contains("h2") || msg.contains("ui.rebuild_async")),
                "expected failure surfaced in last_outcome, got {:?}",
                shell.last_outcome()
            );
            assert!(
                !shell.pump_rebuild(cx),
                "pump_rebuild should report idle after rebuild settles"
            );
        })
        .expect("prior valid session intact after off-thread failure");

    let ui_fail = call_no_frame(&mut visual, &handle, "observe.ui", json!({})).expect("observe.ui");
    assert_eq!(ui_fail["rebuild"]["phase"], json!("failed"));

    let vol_after_fail = total_feature_volume(&mut visual, &handle);
    assert!((vol_after_fail - vol_valid).abs() < 1e-6);

    // Idle cancel returns `{ cancelled: false, generation: null }`.
    let idle_cancel =
        call(&mut visual, &handle, "ui.rebuild_cancel", json!({})).expect("idle rebuild_cancel");
    assert_eq!(
        idle_cancel,
        json!({ "cancelled": false, "generation": null })
    );
}

#[gpui_kit::test]
fn wave12_multiresolution_layout_invariants_720p_and_4k(cx: &mut TestAppContext) {
    let configs = [
        (1280.0_f32, 720.0_f32, 1.0_f32, "1280x720-1x"),
        (1440.0_f32, 900.0_f32, 1.0_f32, "1440x900-1x"),
        // 3840x2160 physical pixels at scale=2.0 -> 1920x1080 logical window.
        (1920.0_f32, 1080.0_f32, 2.0_f32, "3840x2160-2x"),
    ];

    for (win_w, win_h, scale, res_label) in configs {
        for dark in [true, false] {
            let ctx_label = format!("{res_label}-{}", if dark { "dark" } else { "light" });
            let (handle, mut visual) = open_shell_window(cx, win_w, win_h, scale, dark);

            call(
                &mut visual,
                &handle,
                "doc.create_body",
                json!({ "width": 16.0, "height": 12.0, "below": 6.0, "above": 6.0 }),
            )
            .expect("create body");
            call(
                &mut visual,
                &handle,
                "doc.create_body",
                json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            )
            .expect("create second body");

            // 1. Fixed top/bottom chrome, docks >= 148 px, viewport.height > 400 px.
            let viewport = find_handle(&mut visual, "viewport");
            let browser = find_handle(&mut visual, "card:browser");
            let properties = find_handle(&mut visual, "panel:properties");
            let history = find_handle(&mut visual, "history");

            assert!(
                (viewport.y - 136.0).abs() <= 0.5,
                "[{ctx_label}] expected 126 px top token sum -> viewport.y == 136.0, got {}",
                viewport.y
            );
            assert!(
                (history.height - 38.0).abs() <= 0.5,
                "[{ctx_label}] expected 38 px history strip, got {}",
                history.height
            );
            assert!(
                ((win_h - (history.y + history.height)) - 28.0).abs() <= 0.5,
                "[{ctx_label}] expected 28 px status bar below history: win_h={win_h}, history={history:?}"
            );
            assert!(
                (viewport.y + viewport.height - history.y).abs() <= 1.0,
                "[{ctx_label}] viewport must end at history top: viewport={viewport:?}, history={history:?}"
            );
            assert!(
                browser.width >= 148.0,
                "[{ctx_label}] browser collapsed: {}",
                browser.width
            );
            assert!(
                properties.width >= 148.0,
                "[{ctx_label}] properties collapsed: {}",
                properties.width
            );
            assert!(
                viewport.height > 400.0 && viewport.width >= 400.0,
                "[{ctx_label}] viewport unusable: {viewport:?}"
            );

            // Verify 2x physical GPU target matches scale at 3840x2160.
            let gpu_size = handle
                .update(&mut visual, |shell, _, _| shell.clone_gpu_frame_size())
                .expect("read gpu size");
            if let Some((pw, ph)) = gpu_size {
                assert!(
                    (pw as f32 - viewport.width * scale).abs() <= 4.0
                        && (ph as f32 - viewport.height * scale).abs() <= 4.0,
                    "[{ctx_label}] GPU size {pw}x{ph} mismatch for viewport {:?} * scale {scale}",
                    (viewport.width, viewport.height)
                );
            }

            // 2. Check ribbon tabs (`Model`, `View`, `Inspect`) for zero vertical/horizontal clipping.
            for tab in ["Model", "View", "Inspect"] {
                call(&mut visual, &handle, "ui.tab", json!({ "tab": tab }))
                    .expect("switch ribbon tab");
                let tab_handles = snapshot(&mut visual);
                for h in tab_handles.iter().filter(|h| {
                    h.name.starts_with("ribbon:section:") || h.name.starts_with("toolbar:")
                }) {
                    assert!(
                        h.width > 0.0 && h.height > 0.0,
                        "[{ctx_label}:{tab}] zero-sized ribbon item `{}`: {h:?}",
                        h.name
                    );
                    assert!(
                        h.y >= 32.0 - 0.5 && h.y + h.height <= 136.0 + 0.5,
                        "[{ctx_label}:{tab}] vertical ribbon clip on `{}`: {h:?}",
                        h.name
                    );
                    assert!(
                        h.x >= 0.0 && h.x + h.width <= win_w + 0.5,
                        "[{ctx_label}:{tab}] horizontal ribbon clip on `{}` (win_w={win_w}): {h:?}",
                        h.name
                    );
                }
            }
            call(&mut visual, &handle, "ui.tab", json!({ "tab": "Model" }))
                .expect("restore Model tab");

            // 3. Idle status bar invariants & active rebuild + long message status bar invariants.
            assert_status_bar_layout(
                &mut visual,
                win_w,
                win_h,
                &[
                    "status:unit",
                    "status:source",
                    "status:revision",
                    "status:agent",
                    "status:undo",
                    "status:filter",
                    "status:message",
                    "status:mode",
                ],
                &format!("{ctx_label}-idle-status"),
            );

            let slow_text = build_program_text("multires-slow", &[16.0, 12.0, 14.0]);
            let sub = call_no_frame(
                &mut visual,
                &handle,
                "ui.rebuild_async",
                json!({ "text": slow_text, "delay_ms": 140 }),
            )
            .expect("submit slow rebuild");
            let generation = sub["generation"].as_u64().expect("generation");
            wait_until_rebuild_active_phase(
                &mut visual,
                &handle,
                generation,
                Duration::from_secs(2),
            );
            assert_status_bar_layout(
                &mut visual,
                win_w,
                win_h,
                &[
                    "status:unit",
                    "status:source",
                    "status:revision",
                    "status:agent",
                    "status:undo",
                    "status:filter",
                    "status:rebuild",
                    "status:rebuild_stop",
                    "status:message",
                    "status:mode",
                ],
                &format!("{ctx_label}-active-rebuild-status"),
            );
            call(&mut visual, &handle, "ui.rebuild_cancel", json!({})).expect("cancel rebuild");

            // Trigger a long refusal message to verify `status:message` truncates cleanly without pushing `status:mode`.
            let _ = call(
                &mut visual,
                &handle,
                "doc.cut_hole",
                json!({ "id": "f1", "radius": 999.0 }),
            );
            assert_status_bar_layout(
                &mut visual,
                win_w,
                win_h,
                &[
                    "status:unit",
                    "status:source",
                    "status:revision",
                    "status:agent",
                    "status:undo",
                    "status:filter",
                    "status:message",
                    "status:mode",
                ],
                &format!("{ctx_label}-long-refusal-status"),
            );
            let _ = call(&mut visual, &handle, "ui.dismiss_refusal", json!({}));

            // 4. Viewport HUD combinations:
            // State A: `section:bar` + `measure:bar` + `explode:bar` all active simultaneously.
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
                "view.section",
                json!({ "enabled": true, "axis": "z", "offset": 0.0 }),
            )
            .expect("enable section");
            call(
                &mut visual,
                &handle,
                "ui.toggle_measure",
                json!({ "open": true }),
            )
            .expect("open measure");
            call(
                &mut visual,
                &handle,
                "view.explode",
                json!({ "open": true, "factor": 20.0 }),
            )
            .expect("open explode");
            assert_hud_overlays_disjoint(
                &mut visual,
                &viewport,
                &[
                    "viewport:compass",
                    "viewport:nav",
                    "section:bar",
                    "measure:bar",
                    "explode:bar",
                ],
                &format!("{ctx_label}-hud-stack"),
            );

            // State B: `task:banner` WITH `section:bar` + `measure:bar` + `explode:bar` active.
            call(
                &mut visual,
                &handle,
                "ui.task",
                json!({ "command": "doc.fillet" }),
            )
            .expect("open task banner");
            assert_hud_overlays_disjoint(
                &mut visual,
                &viewport,
                &[
                    "viewport:compass",
                    "viewport:nav",
                    "section:bar",
                    "measure:bar",
                    "explode:bar",
                    "task:banner",
                ],
                &format!("{ctx_label}-task-plus-huds"),
            );
            call(&mut visual, &handle, "ui.task_cancel", json!({})).expect("close task");

            // State C: `patch:bar` (which opens `diff_pane` narrowing the viewport!) WITH active HUD stack and alone.
            let base_text = handle
                .update(&mut visual, |shell, _, _| save(shell.session()).to_text())
                .expect("save text");
            let mut patch_lines: Vec<String> = base_text.lines().map(str::to_owned).collect();
            patch_lines.push(
                "+ h_patch_add doc.create_body {\"above\":8.0,\"below\":4.0,\"height\":8.0,\"name\":\"patched\",\"width\":8.0}".to_owned(),
            );
            let patch_path = std::env::temp_dir().join(format!(
                "cadio-w12-patch-{res_label}-{}-{}.cadio",
                if dark { "d" } else { "l" },
                std::process::id()
            ));
            std::fs::write(&patch_path, format!("{}\n", patch_lines.join("\n")))
                .expect("write temp patch");
            call(
                &mut visual,
                &handle,
                "doc.patch",
                json!({ "path": patch_path.to_string_lossy() }),
            )
            .expect("open patch review");
            let _ = std::fs::remove_file(&patch_path);

            let patch_viewport = find_handle(&mut visual, "viewport");
            assert_hud_overlays_disjoint(
                &mut visual,
                &patch_viewport,
                &[
                    "viewport:compass",
                    "viewport:nav",
                    "section:bar",
                    "measure:bar",
                    "explode:bar",
                    "patch:bar",
                ],
                &format!("{ctx_label}-patch-plus-huds-and-diff-pane"),
            );
            call(&mut visual, &handle, "ui.patch_reject", json!({})).expect("reject patch");
            call(
                &mut visual,
                &handle,
                "ui.toggle_diff",
                json!({ "open": false }),
            )
            .expect("close diff pane");
            call(
                &mut visual,
                &handle,
                "view.section",
                json!({ "enabled": false }),
            )
            .expect("close section");
            call(
                &mut visual,
                &handle,
                "ui.toggle_measure",
                json!({ "open": false }),
            )
            .expect("close measure");
            call(
                &mut visual,
                &handle,
                "view.explode",
                json!({ "open": false, "factor": 0.0 }),
            )
            .expect("close explode");

            // State D: `sketch:bar` active with `status:sketch` + `viewport:compass` + `viewport:nav`.
            call(
                &mut visual,
                &handle,
                "sketch.begin",
                json!({ "plane": "xy" }),
            )
            .expect("begin sketch");
            let sketch_viewport = find_handle(&mut visual, "sketch:add");
            assert_hud_overlays_disjoint(
                &mut visual,
                &sketch_viewport,
                &["viewport:compass", "viewport:nav", "sketch:bar"],
                &format!("{ctx_label}-sketch-bar"),
            );
            assert_status_bar_layout(
                &mut visual,
                win_w,
                win_h,
                &[
                    "status:unit",
                    "status:source",
                    "status:revision",
                    "status:agent",
                    "status:undo",
                    "status:filter",
                    "status:sketch",
                    "status:message",
                    "status:mode",
                ],
                &format!("{ctx_label}-sketch-status"),
            );
            call(&mut visual, &handle, "sketch.cancel", json!({})).expect("cancel sketch");
        }
    }
}

#[gpui_kit::test]
fn wave12_fifty_body_scene_reuses_gpu_mesh_across_camera_orbit(cx: &mut TestAppContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(1280.0), gpui_kit::px(720.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(true, window, cx);
            // Before any GPU render pass runs (e.g., on adapter-less hosts), gpu_mesh_generation() returns None.
            assert_eq!(shell.gpu_mesh_generation(), None);
            shell.set_frame_pump(false);
            shell.report_scale(1.0);
            shell
        },
    );
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    frame(&mut visual);

    // Build a 50-body scene via doc.create_body and doc.create_cylinder.
    for idx in 0..50 {
        let cmd = if idx % 5 == 0 {
            "doc.create_cylinder"
        } else {
            "doc.create_body"
        };
        let params = if idx % 5 == 0 {
            json!({ "radius": 3.0, "height": 6.0 })
        } else {
            json!({ "width": 5.0, "height": 5.0, "below": 2.5, "above": 2.5 })
        };
        call_no_frame(&mut visual, &handle, cmd, params).expect("create body in 50-body scene");
    }
    frame(&mut visual);

    let (feature_count, gen0, viewport) = handle
        .update(&mut visual, |shell, _, cx| {
            let vp = handles::snapshot(cx)
                .into_iter()
                .find(|h| h.name == "viewport")
                .expect("viewport handle");
            (
                shell.session().features().len(),
                shell.gpu_mesh_generation(),
                vp,
            )
        })
        .expect("read 50-body scene state");
    assert_eq!(feature_count, 50);

    let Some(gen0) = gen0 else {
        eprintln!("SKIP: no GPU adapter available for 50-body mesh cache test");
        return;
    };
    assert!(gen0 >= 1);

    // Orbit camera repeatedly and hover over viewport / entities -> uploaded gpu::Mesh MUST be reused.
    for (yaw, pitch) in [(0.25, 0.10), (-0.40, 0.15), (0.30, -0.12)] {
        call(
            &mut visual,
            &handle,
            "view.orbit",
            json!({ "yaw": yaw, "pitch": pitch }),
        )
        .expect("view.orbit");
        call(
            &mut visual,
            &handle,
            "select.hover",
            json!({ "x": viewport.width * 0.5, "y": viewport.height * 0.5 }),
        )
        .expect("select.hover");
        call(
            &mut visual,
            &handle,
            "select.hover_entity",
            json!({ "entity": "f1" }),
        )
        .expect("select.hover_entity");
        let current_gen = handle
            .update(&mut visual, |shell, _, _| shell.gpu_mesh_generation())
            .expect("read gpu_mesh_generation");
        assert_eq!(
            current_gen,
            Some(gen0),
            "50-body scene must reuse GPU mesh generation {gen0} across orbit & hover"
        );
    }

    // Mutate geometry (`doc.set_params` on `f2`) -> gpu_mesh_generation MUST advance cleanly.
    call(
        &mut visual,
        &handle,
        "doc.set_params",
        json!({ "id": "f2", "params": { "width": 9.0 } }),
    )
    .expect("modify body f2");
    let gen1 = handle
        .update(&mut visual, |shell, _, _| shell.gpu_mesh_generation())
        .expect("read gpu_mesh_generation after edit")
        .expect("gpu mesh after edit");
    assert!(
        gen1 > gen0,
        "modifying geometry must advance GPU mesh generation: {gen0} -> {gen1}"
    );

    // Add a 51st body -> gpu_mesh_generation advances again.
    call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 6.0, "height": 6.0, "below": 3.0, "above": 3.0 }),
    )
    .expect("add body 51");
    let gen2 = handle
        .update(&mut visual, |shell, _, _| shell.gpu_mesh_generation())
        .expect("read gpu_mesh_generation after add")
        .expect("gpu mesh after add");
    assert!(
        gen2 > gen1,
        "adding a body must advance GPU mesh generation: {gen1} -> {gen2}"
    );
}
