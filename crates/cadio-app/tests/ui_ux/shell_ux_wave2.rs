//! Wave 1.5 shell polish and Wave 2 multi-highlight + diagnostic viewport
//! highlighting integration tests.

use cadio_app::Shell;
use cadio_app::gpu::HighlightKind;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_viewer::PickKind;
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

/// `gpu_frame()` returns BGRA bytes `[b, g, r, a]`; convert to `[r, g, b, a]`.
fn rgb_at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [
        pixels[idx + 2],
        pixels[idx + 1],
        pixels[idx],
        pixels[idx + 3],
    ]
}

fn fixture_copy(tag: &str) -> std::path::PathBuf {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root");
    let source = repo.join("fixtures/design/ereader");
    let crate_name = std::fs::read_to_string(source.join("Cargo.toml"))
        .expect("fixture Cargo.toml")
        .lines()
        .find_map(|line| line.strip_prefix("name = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("package name")
        .to_owned();
    let package = format!(
        "{}_wave2_{}",
        crate_name.replace('-', "_"),
        tag.replace('-', "_")
    );
    let dir = std::env::temp_dir().join(format!("cadio-wave2-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/bin")).expect("project tree");
    let manifest = std::fs::read_to_string(source.join("Cargo.toml"))
        .expect("fixture Cargo.toml")
        .replacen(
            &format!("name = \"{crate_name}\""),
            &format!("name = \"{package}\""),
            1,
        )
        .replace(
            "../../../crates/cadio-design",
            &repo.join("crates/cadio-design").display().to_string(),
        )
        .replace(
            "../../../crates/cadio-model",
            &repo.join("crates/cadio-model").display().to_string(),
        );
    std::fs::write(dir.join("Cargo.toml"), manifest).expect("write Cargo.toml");
    let workspace_lock = repo.join("Cargo.lock");
    if workspace_lock.is_file() {
        let _ = std::fs::copy(&workspace_lock, dir.join("Cargo.lock"));
    }
    let bin = format!("design-wave2-{}", tag.replace('_', "-"));
    let project = std::fs::read_to_string(source.join("Cadio.toml"))
        .expect("Cadio.toml")
        .replace("--bin design", &format!("--bin {bin}"));
    std::fs::write(dir.join("Cadio.toml"), project).expect("write Cadio.toml");
    std::fs::copy(source.join("src/lib.rs"), dir.join("src/lib.rs")).expect("copy lib.rs");
    let builder = std::fs::read_to_string(source.join("src/bin/design.rs"))
        .expect("fixture builder")
        .replace(
            &format!("{}::", crate_name.replace('-', "_")),
            &format!("{package}::"),
        );
    std::fs::write(dir.join(format!("src/bin/{bin}.rs")), builder).expect("write builder");
    dir
}

#[gpui_kit::test]
fn palette_unavailable_command_keeps_open_with_picker_refusal_and_unsaved_open_shows_confirm(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    let rev_before = cx.update(|_, cx| view.read(cx).session().revision());

    // Open palette and filter to unavailable `doc.undo`.
    call(cx, &view, "ui.palette", json!({})).expect("palette opens");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "picker"));

    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("d o c . u n d o");
    cx.update(|window, cx| window.render_frame(cx));

    // Pressing Enter on unavailable `doc.undo` leaves palette open with `picker:refusal`.
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "picker"),
        "unavailable Enter activation must keep palette open"
    );
    assert!(
        has_handle(cx, "picker:refusal"),
        "picker:refusal handle must be rendered inline"
    );
    let refusal_box = find_handle(cx, "picker:refusal");
    assert!(refusal_box.width > 0.0 && refusal_box.height > 0.0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev_before,
        "unavailable command must not mutate document"
    );
    let outcome = cx.update(|_, cx| view.read(cx).last_outcome().map(str::to_owned));
    assert!(
        outcome
            .as_deref()
            .is_some_and(|text| text.contains("nothing to undo")),
        "expected refusal reason in outcome, got {outcome:?}"
    );

    // Moving cursor or editing clears `picker:refusal`.
    cx.simulate_keystrokes("backspace");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        !has_handle(cx, "picker:refusal"),
        "editing picker query clears stale picker:refusal"
    );

    // Calling `ui.palette_run` directly on an unknown command leaves open palette with `picker:refusal`.
    let err = call(
        cx,
        &view,
        "ui.palette_run",
        json!({ "command": "doc.no_such_command" }),
    )
    .expect_err("unknown command must refuse");
    assert_eq!(err["kind"], json!("unknown_command"));
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "picker"));
    assert!(has_handle(cx, "picker:refusal"));

    // Escape closes picker, then test missing `.step` import from picker keeps picker open with refusal.
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "picker"));

    let missing_step =
        std::env::temp_dir().join(format!("cadio-wave2-missing-{}.step", std::process::id()));
    call(
        cx,
        &view,
        "ui.picker_query",
        json!({ "query": missing_step.to_string_lossy() }),
    )
    .expect("picker query opens");
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "picker"),
        "failed STEP import via Enter leaves picker open"
    );
    assert!(
        has_handle(cx, "picker:refusal"),
        "failed STEP import renders picker:refusal"
    );
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));

    // Choosing a saved document over unsaved work via Enter closes picker and opens a new tab cleanly,
    // while direct `doc.open` still triggers `confirm:open` + `confirm:cancel`.
    let saved_path = std::env::temp_dir().join(format!("w2confirm-{}.cadio", std::process::id()));
    call(cx, &view, "doc.create_body", json!({})).expect("body");
    call(
        cx,
        &view,
        "doc.save",
        json!({ "path": saved_path.to_string_lossy() }),
    )
    .expect("save");
    call(cx, &view, "doc.new", json!({ "discard": true })).expect("new");
    call(cx, &view, "doc.create_body", json!({})).expect("unsaved work");
    call(
        cx,
        &view,
        "ui.picker_query",
        json!({ "query": format!("w2confirm-{}", std::process::id()) }),
    )
    .expect("picker query for saved file");
    cx.update(|window, cx| window.render_frame(cx));

    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        !has_handle(cx, "picker"),
        "picker must close after opening document in tab"
    );
    assert!(
        has_handle(cx, "appbar:tab:1"),
        "picker over unsaved tab must open saved document in new tab"
    );
    call(cx, &view, "ui.close_tab", json!({ "index": 1 })).expect("close clean tab 1");
    let _ = call(
        cx,
        &view,
        "doc.open",
        json!({ "path": saved_path.to_string_lossy() }),
    );
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "confirm:open") && has_handle(cx, "confirm:cancel"),
        "direct doc.open over unsaved work must show confirmation bar"
    );
    let _ = std::fs::remove_file(&saved_path);
}

#[gpui_kit::test]
fn pending_body_build_and_task_card_are_mutually_exclusive(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "doc.create_body", json!({})).expect("f1");
    cx.update(|window, cx| window.render_frame(cx));

    // Start pending build, then open `ui.task` for `doc.shell` -> pending must cancel.
    call(cx, &view, "doc.begin_body", json!({})).expect("begin body");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|_, cx| view.read(cx).session().pending().is_some()));

    call(cx, &view, "ui.task", json!({ "command": "doc.shell" })).expect("open doc.shell task");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        cx.update(|_, cx| view.read(cx).session().pending().is_none()),
        "ui.task must cancel active Session::pending"
    );
    assert!(
        has_handle(cx, "task:commit"),
        "task card must be visible after opening ui.task"
    );

    // Start `doc.begin_body` while `Shell::task` is open -> task must cancel.
    call(cx, &view, "doc.begin_body", json!({})).expect("begin body cancels task");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        cx.update(|_, cx| view.read(cx).session().pending().is_some()),
        "pending body must be active"
    );
    assert!(
        !has_handle(cx, "task:commit"),
        "doc.begin_body must cancel active Shell::task"
    );

    // Pressing Enter must commit the pending body (`f2`), NOT the cancelled task.
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|_, cx| view.read(cx).session().pending().is_none()));
    let features = cx.update(|_, cx| view.read(cx).session().features().to_vec());
    assert_eq!(features.len(), 2, "enter committed pending body");
    assert_eq!(
        features[1].recipe.as_ref().map(|r| r.command.as_str()),
        Some("doc.create_body")
    );
}

#[gpui_kit::test]
fn switching_fillet_target_id_clears_stale_edges(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    // f1: box (4 vertical edges); f2: triangular prism (3 vertical edges).
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("f1 box");
    call(
        cx,
        &view,
        "doc.create_profile",
        json!({ "points": [[0.0, 0.0], [16.0, 0.0], [8.0, 14.0]], "below": 5.0, "above": 5.0 }),
    )
    .expect("f2 triangle prism");
    call(cx, &view, "select.filter", json!({ "filter": "edges" })).expect("filter edges");
    cx.update(|window, cx| window.render_frame(cx));

    // Pick one vertical edge of `f1`.
    let candidates = cx.update(|_, cx| {
        let shell = view.read(cx);
        let frame = shell
            .frame(shell.session().view().viewport())
            .expect("frame");
        frame.items[0]
            .edges
            .iter()
            .filter_map(|line| line.points.get(line.points.len() / 2).copied())
            .collect::<Vec<_>>()
    });
    for pt in candidates {
        call(
            cx,
            &view,
            "select.at",
            json!({ "x": pt.x, "y": pt.y, "additive": false }),
        )
        .expect("select edge");
        if cx
            .update(|_, cx| view.read(cx).session().selected_vertical_edges("f1"))
            .is_some()
        {
            break;
        }
    }
    assert!(
        cx.update(|_, cx| view.read(cx).session().selected_vertical_edges("f1"))
            .is_some(),
        "expected an explicit vertical edge selected on f1"
    );

    // Open `doc.fillet` task card (seeded with f1 + its selected edge), then switch `id` to `f2`.
    call(cx, &view, "ui.task", json!({ "command": "doc.fillet" })).expect("open fillet task");
    call(
        cx,
        &view,
        "ui.task_param",
        json!({ "key": "id", "value": "f2" }),
    )
    .expect("switch target to f2");
    call(
        cx,
        &view,
        "ui.task_param",
        json!({ "key": "radius", "value": 1.0 }),
    )
    .expect("set radius 1.0");
    call(cx, &view, "ui.task_commit", json!({})).expect("commit fillet on f2");

    let features = cx.update(|_, cx| view.read(cx).session().features().to_vec());
    assert!(features[0].fillet.is_none(), "f1 was not filleted");
    let f2_fillet = features[1].fillet.as_ref().expect("f2 was filleted");
    assert!(
        f2_fillet.edges.is_none(),
        "stale edges from f1 must be cleared when switching to f2: {:?}",
        f2_fillet.edges
    );
    // Triangle prism with all 3 vertical edges filleted has 3 flat sides + 3 fillets + 2 caps = 8 faces.
    assert_eq!(
        features[1].face_count(),
        Some(8),
        "all 3 vertical edges of f2 filleted when stale edges cleared"
    );
}

#[gpui_kit::test]
fn focused_task_text_input_isolates_multi_char_shortcuts(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(cx, &view, "doc.create_body", json!({})).expect("f1");
    call(cx, &view, "doc.create_body", json!({})).expect("f2");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");
    cx.update(|window, cx| window.render_frame(cx));

    // Open `doc.import_step` task card where `focused_text` starts on `path`.
    call(
        cx,
        &view,
        "ui.task",
        json!({ "command": "doc.import_step" }),
    )
    .expect("open import_step task");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "task:input:path"));

    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));

    // Multi-char shortcuts (`tab`, `ctrl-z`, `shift-delete`, `ctrl-n`, `ctrl-o`, `ctrl-k`) must be swallowed.
    for keys in [
        "tab",
        "ctrl-z",
        "shift-delete",
        "ctrl-n",
        "ctrl-o",
        "ctrl-k",
    ] {
        cx.simulate_keystrokes(keys);
        cx.update(|window, cx| window.render_frame(cx));
    }

    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        2,
        "multi-char shortcuts must not undo, delete, or clear document while typing"
    );
    assert_eq!(
        cx.update(|_, cx| view
            .read(cx)
            .session()
            .selected_feature_id()
            .map(str::to_owned)),
        Some("f1".to_owned()),
        "tab must not advance selection while task text input has focus"
    );
    assert!(
        !has_handle(cx, "picker"),
        "ctrl-o / ctrl-k must not open picker while task text input has focus"
    );
    assert!(has_handle(cx, "task:commit"), "task card remains open");

    // Printable chars still edit the field, and Escape cancels.
    cx.simulate_keystrokes("b o x . s t p");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().features().len()),
        2
    );

    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "task:commit"), "escape cancels task card");
}

#[gpui_kit::test]
fn multi_entity_selection_highlights_both_bodies_on_gpu(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(480.0, 360.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 16.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("f1");
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 16.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("f2");
            let _ = shell.call("view.fit", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let Some((baseline, size)) = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
    else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    let (width, height) = size;

    // Locate interior pixel + face index for both `f1` and `f2`.
    let mut f1_sample: Option<(u32, u32, usize)> = None;
    let mut f2_sample: Option<(u32, u32, usize)> = None;
    for y in (8..height - 8).step_by(6) {
        for x in (8..width - 8).step_by(6) {
            if let Some((ent, face)) =
                cx.update(|_, cx| view.update(cx, |s, _| s.gpu_pick(x as f32, y as f32)))
            {
                let interior = [(-2, 0), (2, 0), (0, -2), (0, 2)].iter().all(|(dx, dy)| {
                    cx.update(|_, cx| {
                        view.update(cx, |s, _| {
                            s.gpu_pick((x as i32 + dx) as f32, (y as i32 + dy) as f32)
                        })
                    }) == Some((ent.clone(), face))
                });
                if !interior {
                    continue;
                }
                if ent == "f1" && f1_sample.is_none() {
                    f1_sample = Some((x, y, face));
                } else if ent == "f2" && f2_sample.is_none() {
                    f2_sample = Some((x, y, face));
                }
            }
        }
    }
    let (x1, y1, face1) = f1_sample.expect("f1 visible");
    let (x2, y2, face2) = f2_sample.expect("f2 visible");

    // Select both faces concurrently (`additive: true`).
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": "f1", "index": face1, "additive": false }),
    )
    .expect("select f1 face");
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": "f2", "index": face2, "additive": true }),
    )
    .expect("additive select f2 face");
    cx.update(|window, cx| window.render_frame(cx));

    let highlights = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert_eq!(
        highlights.len(),
        2,
        "both picks sent to GPU: {highlights:?}"
    );
    assert!(highlights.iter().all(|h| h.kind == HighlightKind::Face));

    let (lit, _) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("gpu frame");
    let base1 = rgb_at(&baseline, width, x1, y1);
    let lit1 = rgb_at(&lit, width, x1, y1);
    let base2 = rgb_at(&baseline, width, x2, y2);
    let lit2 = rgb_at(&lit, width, x2, y2);
    assert!(
        lit1[2] > base1[2].saturating_add(10) && lit1[0].saturating_add(10) < base1[0],
        "f1 highlighted in accent blue: base={base1:?} lit={lit1:?}"
    );
    assert!(
        lit2[2] > base2[2].saturating_add(10) && lit2[0].saturating_add(10) < base2[0],
        "f2 highlighted concurrently in accent blue: base={base2:?} lit={lit2:?}"
    );
}

#[gpui_kit::test]
fn single_edge_selection_highlights_only_that_edge_on_gpu(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(480.0, 360.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("f1");
            shell
                .call("select.filter", json!({ "filter": "edges" }), cx)
                .expect("edges filter");
            let _ = shell.call("view.fit", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let Some((baseline, size)) = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
    else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    let (width, height) = size;
    let viewport = cadio_viewer::Viewport::new(width as f32, height as f32);

    // Find projected edge midpoints ordered nearest-to-camera first (guaranteed unoccluded).
    let mut edge_mids: Vec<(usize, f32, f32, f32)> = cx.update(|_, cx| {
        let shell = view.read(cx);
        let camera = shell.session().view().camera();
        let scene = shell.session().scene();
        scene[0]
            .edges
            .iter()
            .enumerate()
            .filter_map(|(index, curve)| {
                let pts = curve.sampled_between();
                let mid = if pts.len() == 2 {
                    (pts[0] + pts[1]) * 0.5
                } else {
                    *pts.get(pts.len() / 2)?
                };
                let proj = camera.project(mid, viewport)?;
                Some((index, proj.depth, proj.screen.x, proj.screen.y))
            })
            .collect()
    });
    edge_mids.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert!(edge_mids.len() >= 2, "expected multiple projected edges");
    let (_, _, sx, sy) = edge_mids[0];

    // Find an interior face pixel away from edges.
    let mut face_px: Option<(u32, u32)> = None;
    for y in (10..height - 10).step_by(6) {
        for x in (10..width - 10).step_by(6) {
            if let Some((ent, face)) =
                cx.update(|_, cx| view.update(cx, |s, _| s.gpu_pick(x as f32, y as f32)))
                && ent == "f1"
                && [(-4, 0), (4, 0), (0, -4), (0, 4)].iter().all(|(dx, dy)| {
                    cx.update(|_, cx| {
                        view.update(cx, |s, _| {
                            s.gpu_pick((x as i32 + dx) as f32, (y as i32 + dy) as f32)
                        })
                    }) == Some((ent.clone(), face))
                })
                && (x as f32 - sx).hypot(y as f32 - sy) > 12.0
            {
                face_px = Some((x, y));
                break;
            }
        }
        if face_px.is_some() {
            break;
        }
    }
    let face_px = face_px.expect("interior face pixel");

    // Select that single front edge via `select.at`.
    call(
        cx,
        &view,
        "select.at",
        json!({ "x": sx, "y": sy, "additive": false }),
    )
    .expect("select single edge");
    cx.update(|window, cx| window.render_frame(cx));

    let picks = cx.update(|_, cx| view.read(cx).session().view().selection().picks().to_vec());
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].kind, PickKind::Edge);
    let (_, _, ox, oy) = edge_mids
        .iter()
        .copied()
        .find(|(idx, _, x, y)| *idx != picks[0].index && (*x - sx).hypot(*y - sy) > 25.0)
        .expect("a second distant unselected sibling edge");

    let highlights = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert_eq!(highlights.len(), 1);
    assert_eq!(highlights[0].kind, HighlightKind::Edge);
    assert_eq!(highlights[0].index, picks[0].index as u32);

    let (lit, _) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("edge highlighted gpu frame");

    // Face interior must remain identical to baseline.
    assert_eq!(
        rgb_at(&lit, width, face_px.0, face_px.1),
        rgb_at(&baseline, width, face_px.0, face_px.1),
        "single edge highlight must not wash face interiors"
    );

    // Selected edge pixels show accent blue tint.
    let (sx_u, sy_u) = (sx.round() as i32, sy.round() as i32);
    let edge_accent = (-3i32..=3)
        .flat_map(|dy| (-3i32..=3).map(move |dx| (dx, dy)))
        .any(|(dx, dy)| {
            let x = (sx_u + dx).clamp(0, width as i32 - 1) as u32;
            let y = (sy_u + dy).clamp(0, height as i32 - 1) as u32;
            let px = rgb_at(&lit, width, x, y);
            let bp = rgb_at(&baseline, width, x, y);
            px != bp && px[2] > px[0].saturating_add(30)
        });
    assert!(edge_accent, "selected edge must render accent blue pixels");

    // Distant sibling edge stays identical to baseline.
    let (ox_u, oy_u) = (ox.round() as i32, oy.round() as i32);
    for dy in -1i32..=1 {
        for dx in -1i32..=1 {
            let x = (ox_u + dx).clamp(0, width as i32 - 1) as u32;
            let y = (oy_u + dy).clamp(0, height as i32 - 1) as u32;
            assert_eq!(
                rgb_at(&lit, width, x, y),
                rgb_at(&baseline, width, x, y),
                "unselected sibling edge at ({x},{y}) must stay unchanged"
            );
        }
    }
}

#[gpui_kit::test]
fn see_through_and_wireframe_modes_render_highlights_on_gpu(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(480.0, 360.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("f1");
            let _ = shell.call("view.fit", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let Some((_, size)) = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame())) else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    let (width, height) = size;

    let edge_owners: Vec<usize> =
        cx.update(|_, cx| view.read(cx).session().scene()[0].edge_owners.clone());

    // Locate an interior point on a visible face of f1 that owns boundary edges.
    let mut hit: Option<(u32, u32, usize)> = None;
    for y in (10..height - 10).step_by(6) {
        for x in (10..width - 10).step_by(6) {
            if let Some((ent, face)) =
                cx.update(|_, cx| view.update(cx, |s, _| s.gpu_pick(x as f32, y as f32)))
                && ent == "f1"
                && edge_owners.contains(&face)
                && [(-2, 0), (2, 0), (0, -2), (0, 2)].iter().all(|(dx, dy)| {
                    cx.update(|_, cx| {
                        view.update(cx, |s, _| {
                            s.gpu_pick((x as i32 + dx) as f32, (y as i32 + dy) as f32)
                        })
                    }) == Some((ent.clone(), face))
                })
            {
                hit = Some((x, y, face));
                break;
            }
        }
        if hit.is_some() {
            break;
        }
    }
    let (fx, fy, face) = hit.expect("visible face on f1");

    // 1. SeeThrough mode: baseline vs selected face.
    call(cx, &view, "view.style", json!({ "style": "see_through" })).expect("see_through");
    cx.update(|window, cx| window.render_frame(cx));
    let (ghost_plain, _) = cx
        .update(|_, cx| view.update(cx, |s, _| s.gpu_frame()))
        .expect("ghost plain");

    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": "f1", "index": face, "additive": false }),
    )
    .expect("select face");
    cx.update(|window, cx| window.render_frame(cx));
    let (ghost_lit, _) = cx
        .update(|_, cx| view.update(cx, |s, _| s.gpu_frame()))
        .expect("ghost lit");

    let c_plain = rgb_at(&ghost_plain, width, fx, fy);
    let c_lit = rgb_at(&ghost_lit, width, fx, fy);
    assert!(
        c_lit != c_plain && c_lit[2] > c_lit[0].saturating_add(10) && c_lit[3] < 255,
        "see_through renders translucent accent highlight: plain={c_plain:?} lit={c_lit:?}"
    );

    // 2. Wireframe mode: switches pick filter to Edges, face interior stays unfilled (alpha 0)
    // while a selected edge paints accent.
    call(cx, &view, "view.style", json!({ "style": "wireframe" })).expect("wireframe");
    let (ex, ey) = cx.update(|_, cx| {
        let shell = view.read(cx);
        let camera = shell.session().view().camera();
        let viewport = cadio_viewer::Viewport::new(width as f32, height as f32);
        let curve = &shell.session().scene()[0].edges[0];
        let pts = curve.sampled_between();
        let mid = if pts.len() == 2 {
            (pts[0] + pts[1]) * 0.5
        } else {
            pts[pts.len() / 2]
        };
        let proj = camera.project(mid, viewport).expect("projected edge mid");
        (proj.screen.x, proj.screen.y)
    });
    call(
        cx,
        &view,
        "select.at",
        json!({ "x": ex, "y": ey, "additive": false }),
    )
    .expect("select edge in wireframe");
    cx.update(|window, cx| window.render_frame(cx));
    let wf_hl = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert!(
        wf_hl.iter().any(|h| h.kind == HighlightKind::Edge),
        "wireframe edge selection submits Edge highlight: {wf_hl:?}"
    );
    let (wf_lit, _) = cx
        .update(|_, cx| view.update(cx, |s, _| s.gpu_frame()))
        .expect("wireframe lit");
    let wf_center = rgb_at(&wf_lit, width, fx, fy);
    assert_eq!(
        wf_center[3], 0,
        "wireframe must keep face interior transparent: {wf_center:?}"
    );
    let wf_accent_edges = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let p = rgb_at(&wf_lit, width, x, y);
            p[3] > 0 && p[2] > p[0].saturating_add(30)
        })
        .count();
    assert!(
        wf_accent_edges > 10,
        "wireframe must draw accent-highlighted edges: {wf_accent_edges}"
    );
}

#[gpui_kit::test]
fn stationary_gpu_pick_calls_reuse_cached_identity_pass(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(400.0, 300.0));
            shell.call("doc.create_body", json!({}), cx).expect("f1");
            let _ = shell.call("view.fit", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    if cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .is_none()
    {
        eprintln!("SKIP: no GPU adapter");
        return;
    }

    let before = cx.update(|_, cx| view.read(cx).gpu_pick_passes());
    let (w, h) = cx.update(|_, cx| view.read(cx).painted_size());
    for (x, y) in [
        (w * 0.5, h * 0.5),
        (w * 0.5 + 3.0, h * 0.5 - 3.0),
        (4.0, 4.0),
        (w * 0.48, h * 0.52),
    ] {
        let _ = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(x, y)));
    }
    let after_stationary = cx.update(|_, cx| view.read(cx).gpu_pick_passes());
    assert!(
        after_stationary - before <= 1,
        "stationary repeated gpu_pick calls must use at most 1 GPU pass: before={before}, after={after_stationary}"
    );

    // Moving camera invalidates cache on next pick, then stationary calls reuse again.
    call(cx, &view, "view.orbit", json!({ "yaw": 0.2, "pitch": 0.1 })).expect("orbit");
    let _ = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(w * 0.5, h * 0.5)));
    let after_orbit = cx.update(|_, cx| view.read(cx).gpu_pick_passes());
    assert_eq!(after_orbit, after_stationary + 1);
    let _ = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(w * 0.5 + 2.0, h * 0.5)));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).gpu_pick_passes()),
        after_orbit
    );
}

#[gpui_kit::test]
fn design_check_finding_highlights_offending_entity_and_clears_on_fix_or_escape(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    let dir = fixture_copy("finding-highlight");

    call(
        cx,
        &view,
        "design.open",
        json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
    )
    .expect("open ereader copy");
    call(cx, &view, "view.fit", json!({})).expect("fit");
    cx.update(|window, cx| window.render_frame(cx));

    // Failing `min_wall(1.3)` finding automatically populates diagnostic highlight on `frame/wall`.
    assert_eq!(
        cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids()),
        vec!["frame/wall".to_owned()]
    );
    let passive_hl = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert!(
        passive_hl
            .iter()
            .any(|h| h.kind == HighlightKind::Entity && h.rgba[0] > h.rgba[2]),
        "passive failing finding produces warning Entity highlight: {passive_hl:?}"
    );

    // Pressing the finding row boosts active warning highlight.
    press(cx, &view, "design:finding:frame:min_wall(1.3)").expect("press finding");
    let focused_hl = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert!(
        focused_hl
            .iter()
            .any(|h| h.kind == HighlightKind::Entity && h.rgba[3] > 0.35),
        "clicked finding boosts active warning highlight: {focused_hl:?}"
    );

    if let Some((warned_pixels, size)) =
        cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
    {
        let (width, height) = size;
        // Locate a pixel on `frame/wall`.
        let mut wall_px = None;
        'scan: for y in (8..height - 8).step_by(6) {
            for x in (8..width - 8).step_by(6) {
                if let Some((ent, _)) =
                    cx.update(|_, cx| view.update(cx, |s, _| s.gpu_pick(x as f32, y as f32)))
                    && ent == "frame/wall"
                {
                    wall_px = Some((x, y));
                    break 'scan;
                }
            }
        }
        let (wx, wy) = wall_px.expect("frame/wall visible in GPU frame");
        let warned_c = rgb_at(&warned_pixels, width, wx, wy);
        assert!(
            warned_c[0] > warned_c[2] + 10,
            "failing finding paints warning-tinted pixels over frame/wall: {warned_c:?}"
        );

        // Fix thickness via literal control so `min_wall(1.3)` flips to `"ok"` -> warning clears!
        press(cx, &view, "design:literal:2:more").expect("step thickness to 0.85 (total 1.45)");
        cx.update(|window, cx| window.render_frame(cx));

        assert!(
            cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()),
            "diagnostic highlights must clear once finding flips to ok"
        );
        assert!(
            cx.update(|_, cx| view.read(cx).viewport_highlights().is_empty()),
            "viewport highlights clear when finding flips to ok"
        );
        let (clean_pixels, _) = cx
            .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
            .expect("clean gpu frame");
        let clean_c = rgb_at(&clean_pixels, width, wx, wy);
        assert!(
            clean_c[2] >= clean_c[0],
            "fixed wall returns to neutral cool grey shading: {clean_c:?}"
        );
    }

    // Reopen failing project and verify `ui.escape` dismisses finding highlights cleanly.
    call(cx, &view, "design.fixture_project", json!({})).expect("reopen failing fixture");
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids()),
        vec!["frame/wall".to_owned()]
    );
    call(cx, &view, "ui.escape", json!({})).expect("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()),
        "ui.escape dismisses failing finding highlights"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn command_refusal_and_pending_error_highlight_offending_entity_and_clear_deterministically(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(480.0, 360.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("f1");
            let _ = shell.call("view.fit", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let Some((baseline, size)) = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
    else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    let (width, height) = size;

    // Locate interior pixel + face on f1.
    let mut hit: Option<(u32, u32, usize)> = None;
    'scan: for y in (8..height - 8).step_by(6) {
        for x in (8..width - 8).step_by(6) {
            if let Some((ent, face)) =
                cx.update(|_, cx| view.update(cx, |s, _| s.gpu_pick(x as f32, y as f32)))
                && ent == "f1"
            {
                hit = Some((x, y, face));
                break 'scan;
            }
        }
    }
    let (fx, fy, face) = hit.expect("f1 visible");

    // Select f1 face, then trigger impossible fillet via task card -> warning must override accent!
    call(
        cx,
        &view,
        "select.face",
        json!({ "entity": "f1", "index": face, "additive": false }),
    )
    .expect("select f1");
    call(cx, &view, "ui.task", json!({ "command": "doc.fillet" })).expect("open fillet task");
    call(
        cx,
        &view,
        "ui.task_param",
        json!({ "key": "radius", "value": 100.0 }),
    )
    .expect("oversize radius");
    call(cx, &view, "ui.task_commit", json!({})).expect_err("impossible fillet must refuse");
    cx.update(|window, cx| window.render_frame(cx));

    let panel_refusal = find_handle(cx, "panel:refusal");
    assert!(
        panel_refusal.width > 0.0 && panel_refusal.height > 0.0,
        "panel:refusal handle must be published with bounds on active refusal"
    );
    if cadio_kernel::matrix()
        .into_iter()
        .any(|(_, support)| matches!(support, cadio_kernel::Support::Unsupported(_)))
    {
        let report_refusal = find_handle(cx, "report:refusal:0");
        assert!(
            report_refusal.width > 0.0 && report_refusal.height > 0.0,
            "report:refusal:0 handle must be published in properties"
        );
    }
    assert_eq!(
        cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids()),
        vec!["f1".to_owned()]
    );
    let hl = cx.update(|_, cx| view.read(cx).viewport_highlights());
    assert_eq!(
        hl[0].kind,
        HighlightKind::Entity,
        "active refusal warning must take priority 1 ahead of selected face: {hl:?}"
    );

    // Hovering (`select.hover*`) preserves the refusal diagnostic.
    call(
        cx,
        &view,
        "select.hover_face",
        json!({ "entity": "f1", "index": face }),
    )
    .expect("hover preserves diagnostic");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "panel:refusal"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids()),
        vec!["f1".to_owned()]
    );

    let (warned, _) = cx
        .update(|_, cx| view.update(cx, |s, _| s.gpu_frame()))
        .expect("warned gpu frame");
    let c_base = rgb_at(&baseline, width, fx, fy);
    let c_warn = rgb_at(&warned, width, fx, fy);
    assert!(
        c_warn[0] > c_base[0].saturating_add(10) && c_warn[0] > c_warn[2].saturating_add(15),
        "active refusal highlights f1 in warning amber over selected blue: base={c_base:?} warn={c_warn:?}"
    );

    // 1. Clearing via `ui.escape` cancels task, clears `panel:refusal` and restores selection accent.
    call(cx, &view, "ui.escape", json!({})).expect("escape clears task & refusal");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "panel:refusal"));
    assert!(cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()));
    let (after_esc, _) = cx
        .update(|_, cx| view.update(cx, |s, _| s.gpu_frame()))
        .expect("after escape frame");
    let c_esc = rgb_at(&after_esc, width, fx, fy);
    assert!(
        c_esc[2] > c_esc[0].saturating_add(15),
        "escaping refusal restores selected accent blue: {c_esc:?}"
    );

    // 2. Refusal from direct command clears on committed `select.clear`.
    call(
        cx,
        &view,
        "doc.shell",
        json!({ "id": "f1", "wall": 40.0, "open": "top" }),
    )
    .expect_err("impossible shell refuses");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "panel:refusal"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids()),
        vec!["f1".to_owned()]
    );
    call(cx, &view, "select.clear", json!({})).expect("select.clear");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "panel:refusal"));
    assert!(cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()));

    // 3. `pending.error` highlights `pending` preview body and clears on `doc.cancel_body`.
    call(cx, &view, "doc.begin_body", json!({})).expect("begin body");
    call(
        cx,
        &view,
        "doc.set_pending_param",
        json!({ "key": "plane", "value": "bogus" }),
    )
    .expect("set_pending_param records pending.error while keeping preview");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "panel:refusal"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids()),
        vec!["pending".to_owned()]
    );
    call(cx, &view, "doc.cancel_body", json!({})).expect("cancel pending");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "panel:refusal"));
    assert!(cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()));
}
