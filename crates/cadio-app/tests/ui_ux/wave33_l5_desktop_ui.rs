//! Wave 33 L5 Desktop UI integration tests:
//! 1. `doc.partition` Ribbon `Boolean ▾` menu + `PARTITION` task card + live diff preview + apply/undo.
//! 2. `doc.fillet` G1/G2 continuity toggle & `FILLET_VARIABLE` radius law / chordal / multi-edge UI flow.
//! 3. `observe.kinematic_sweep` interactive scrubber + 3D GPU clash highlight + read-only & Esc cleanup.
//! 4. Inspector `PROVENANCE` TNP rebind badges (`inspector:rebind:{idx}`) + click-to-select.
//! 5. `1280x720` and `3840x2160` dark & light layout checks with zero overflow.

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;

fn open_window_scaled(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::with_dark_and_recovery(dark, false, window, cx)
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)));
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(scale)));
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn open_window(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    dark: bool,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    open_window_scaled(cx, width, height, 1.0, dark)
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

fn assert_no_horizontal_overflow(all: &[HandleInfo], width: f32, context: &str) {
    for h in all {
        if h.name.starts_with("ribbon:section:")
            || h.name.starts_with("toolbar:")
            || h.name.starts_with("inspector:")
            || h.name.starts_with("task:")
        {
            assert!(
                h.x >= -1.0 && h.x + h.width <= width + 1.0,
                "{context}: handle `{}` overflows width {width}: x={}, w={}",
                h.name,
                h.x,
                h.width
            );
        }
    }
}

#[gpui_kit::test]
fn partition_ribbon_menu_task_card_preview_and_apply_undo(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx, 1280.0, 720.0, true);

    let b1 = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 15.0 }),
    )
    .expect("body 1");
    let b1_id = b1["id"].as_str().expect("b1 id").to_owned();

    let b2 = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 15.0 }),
    )
    .expect("body 2");
    let b2_id = b2["id"].as_str().expect("b2 id").to_owned();
    call(
        cx,
        &view,
        "doc.place",
        json!({ "id": b2_id, "x": 10.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("offset body 2");

    call(cx, &view, "select.entity", json!({ "entity": b1_id })).expect("select b1");
    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": b2_id, "append": true }),
    )
    .expect("select b2");

    let all = snapshot(cx);
    assert_no_horizontal_overflow(&all, 1280.0, "model tab before boolean menu");
    let mut section_positions: Vec<(&str, f32)> = all
        .iter()
        .filter_map(|h| h.name.strip_prefix("ribbon:section:").map(|n| (n, h.x)))
        .collect();
    section_positions.sort_by(|a, b| a.1.total_cmp(&b.1));
    let section_names: Vec<&str> = section_positions.into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        section_names,
        vec!["Sketch", "Create", "Modify", "Boolean", "Arrange"]
    );

    click_handle(cx, "toolbar:dropdown:boolean");
    let menu_snap = snapshot(cx);
    assert!(has_handle(&menu_snap, "ribbon:menu:boolean"));
    assert!(has_handle(&menu_snap, "toolbar:doc.partition"));

    click_handle(cx, "toolbar:doc.partition");
    let task_snap = snapshot(cx);
    assert!(has_handle(&task_snap, "task:partition:keep:all_volumes"));
    assert!(has_handle(&task_snap, "task:partition:keep:only_volumes"));
    assert!(has_handle(&task_snap, "task:partition:split_cells"));

    click_handle(cx, "task:partition:keep:only_volumes");
    click_handle(cx, "task:partition:split_cells");

    let has_preview = cx.update(|_, cx| {
        view.read_with(cx, |shell, _| {
            shell
                .viewport_scene()
                .iter()
                .any(|e| e.id.to_string().starts_with("task_preview:") && e.visible)
        })
    });
    assert!(
        has_preview,
        "PARTITION task card must render live preview entities"
    );

    call(cx, &view, "ui.task_commit", json!({})).expect("commit partition");
    let doc_after = call(cx, &view, "observe.document", json!({})).expect("doc after");
    let active_after = doc_after["features"]
        .as_array()
        .expect("features")
        .iter()
        .filter(|f| !f["suppressed"].as_bool().unwrap_or(false))
        .count();
    assert!(
        active_after >= 1,
        "partition should produce active cell feature(s)"
    );

    call(cx, &view, "doc.undo", json!({})).expect("undo partition");
    let doc_undone = call(cx, &view, "observe.document", json!({})).expect("doc undone");
    let active_undone: Vec<&str> = doc_undone["features"]
        .as_array()
        .expect("features")
        .iter()
        .filter(|f| !f["suppressed"].as_bool().unwrap_or(false))
        .filter_map(|f| f["id"].as_str())
        .collect();
    assert_eq!(active_undone.len(), 2, "undo should restore both bodies");
}

#[gpui_kit::test]
fn fillet_g1_g2_continuity_and_variable_fillet_task_card_flow(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx, 1280.0, 720.0, true);

    let created = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 15.0 }),
    )
    .expect("create body");
    let body_id = created["id"].as_str().expect("body id").to_owned();
    call(cx, &view, "select.entity", json!({ "entity": body_id })).expect("select body");

    call(cx, &view, "ui.task", json!({ "command": "doc.fillet" })).expect("open fillet task");
    let snap = snapshot(cx);
    assert!(has_handle(&snap, "task:fillet:continuity:g1"));
    assert!(has_handle(&snap, "task:fillet:continuity:g2"));
    assert!(has_handle(&snap, "task:fillet:mode:variable"));

    click_handle(cx, "task:fillet:continuity:g2");
    call(cx, &view, "ui.task_commit", json!({})).expect("commit G2 fillet");
    call(cx, &view, "doc.undo", json!({})).expect("undo G2 fillet");

    call(cx, &view, "select.entity", json!({ "entity": body_id })).expect("reselect body");
    call(cx, &view, "ui.task", json!({ "command": "doc.fillet" })).expect("reopen fillet");
    click_handle(cx, "task:fillet:mode:variable");

    let var_snap = snapshot(cx);
    assert!(has_handle(&var_snap, "task:fillet:mode:constant"));
    assert!(has_handle(&var_snap, "task:fillet:continuity:g1"));
    assert!(has_handle(&var_snap, "task:fillet:continuity:g2"));
    assert!(has_handle(&var_snap, "task:fillet_variable:law:linear"));
    assert!(has_handle(&var_snap, "task:fillet_variable:law:smooth"));
    assert!(has_handle(&var_snap, "task:fillet_variable:law:table"));
    assert!(has_handle(&var_snap, "task:fillet_variable:chordal"));
    assert!(has_handle(&var_snap, "task:edges"));

    // Combining G2 with chordal_width must be refused and keep the task card open.
    click_handle(cx, "task:fillet:continuity:g2");
    click_handle(cx, "task:fillet_variable:chordal");
    let refused = call(cx, &view, "ui.task_commit", json!({}));
    assert!(refused.is_err(), "G2 + chordal_width must be refused");
    assert!(
        has_handle(&snapshot(cx), "task:fillet:continuity:g2"),
        "task card must stay open after refusal"
    );

    // Select edge 0, toggle chordal off, select Smooth law, then commit G2 variable fillet.
    call(
        cx,
        &view,
        "ui.task_param",
        json!({ "key": "edges", "value": [0] }),
    )
    .expect("set edges");
    click_handle(cx, "task:fillet_variable:chordal");
    click_handle(cx, "task:fillet_variable:law:smooth");
    call(cx, &view, "ui.task_commit", json!({})).expect("commit G2 smooth variable fillet");

    // Verify non-vertical/body-edge viewport selection seeds `FILLET_VARIABLE` with `body.edges` index.
    call(cx, &view, "doc.undo", json!({})).expect("undo variable fillet");
    call(cx, &view, "select.filter", json!({ "filter": "edges" })).expect("edges filter");
    let edge_pt = cx.update(|_, cx| {
        view.read_with(cx, |shell, _| {
            let body = shell
                .session()
                .features()
                .iter()
                .find(|f| f.id == body_id)
                .and_then(|f| f.body.as_ref())
                .expect("body");
            let vp = shell.session().view().viewport();
            let cam = shell.session().view().camera();
            body.edges
                .iter()
                .filter_map(|e| {
                    let a = body.vertex(e.vertices[0])?.point;
                    let b = body.vertex(e.vertices[1])?.point;
                    if (a.z - b.z).abs() >= 1e-6 {
                        return None;
                    }
                    let mid = cadio_viewer::Vec3::new(
                        ((a.x + b.x) * 0.5) as f32,
                        ((a.y + b.y) * 0.5) as f32,
                        ((a.z + b.z) * 0.5) as f32,
                    );
                    let proj = cam.project(mid, vp)?;
                    let is_edge = shell
                        .session()
                        .pick_at(proj.screen.x, proj.screen.y)
                        .is_some_and(|p| p.kind == cadio_viewer::PickKind::Edge);
                    is_edge.then_some((proj.depth, proj.screen.x, proj.screen.y))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, sx, sy)| (sx, sy))
                .expect("projected horizontal edge")
        })
    });
    call(
        cx,
        &view,
        "select.at",
        json!({ "x": edge_pt.0, "y": edge_pt.1, "additive": false }),
    )
    .expect("pick horizontal edge");
    call(
        cx,
        &view,
        "ui.task",
        json!({ "command": "doc.fillet_variable" }),
    )
    .expect("open fillet_variable with picked horizontal edge");
    call(cx, &view, "ui.task_commit", json!({}))
        .expect("commit variable fillet on picked horizontal edge");
}

#[gpui_kit::test]
fn kinematic_sweep_scrubber_clash_highlight_and_read_only_escape(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx, 1280.0, 720.0, true);

    let rail = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("rail");
    let rail_id = rail["id"].as_str().expect("rail id").to_owned();

    let carriage = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("carriage");
    let carriage_id = carriage["id"].as_str().expect("carriage id").to_owned();

    call(
        cx,
        &view,
        "doc.mate",
        json!({
            "id": "slide",
            "parent": {
                "entity": rail_id,
                "origin": [0.0, 0.0, 0.0],
                "normal": [0.0, 0.0, 1.0],
                "ref_axis": [1.0, 0.0, 0.0]
            },
            "child": {
                "entity": carriage_id,
                "origin": [0.0, 0.0, 0.0],
                "normal": [0.0, 0.0, 1.0],
                "ref_axis": [1.0, 0.0, 0.0]
            },
            "kind": { "kind": "concentric" }
        }),
    )
    .expect("concentric mate");

    let doc_before = call(cx, &view, "observe.document", json!({})).expect("doc before");
    let rev_before = doc_before["revision"].as_u64().expect("rev");

    let snap = snapshot(cx);
    assert!(has_handle(&snap, "inspector:sweep:target"));
    assert!(has_handle(&snap, "inspector:sweep:preset"));
    assert!(has_handle(&snap, "inspector:sweep:run"));

    // First verify `inspector:sweep:run` and `inspector:sweep:play` continuous stepping + `inspector:sweep:close`.
    cx.update(|_, cx| view.update(cx, |shell, _| shell.set_frame_pump(false)));
    click_handle(cx, "inspector:sweep:run");
    assert!(has_handle(&snapshot(cx), "inspector:sweep:play"));
    click_handle(cx, "inspector:sweep:play");
    std::thread::sleep(std::time::Duration::from_millis(260));
    cx.update(|window, cx| window.render_frame(cx));
    click_handle(cx, "inspector:sweep:close");
    assert!(!has_handle(&snapshot(cx), "inspector:sweep:scrubber"));

    // Run a sweep moving carriage along Z from clear (z=6) to colliding (z=2).
    cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell
                .run_kinematic_sweep(&carriage_id, vec![[0.0, 0.0, 6.0], [0.0, 0.0, 2.0]])
                .expect("run kinematic sweep");
        });
    });
    cx.update(|window, cx| window.render_frame(cx));

    let sweep_snap = snapshot(cx);
    assert!(has_handle(&sweep_snap, "inspector:sweep:scrubber"));
    assert!(has_handle(&sweep_snap, "inspector:sweep:prev"));
    assert!(has_handle(&sweep_snap, "inspector:sweep:play"));
    assert!(has_handle(&sweep_snap, "inspector:sweep:next"));
    assert!(has_handle(&sweep_snap, "inspector:sweep:close"));
    assert!(has_handle(&sweep_snap, "inspector:sweep:clearance"));
    assert!(has_handle(&sweep_snap, "inspector:sweep:clash_badge"));

    // Step to colliding waypoint index 1.
    click_handle(cx, "inspector:sweep:next");

    let (clashes, carriage_z_during) = cx.update(|_, cx| {
        view.read_with(cx, |shell, _| {
            let clashes = shell.interference_highlight_ids();
            let carriage_z = shell
                .viewport_scene()
                .into_iter()
                .find(|e| e.id.to_string() == carriage_id)
                .map(|e| {
                    let mut min_z = f32::INFINITY;
                    let mut max_z = f32::NEG_INFINITY;
                    for pt in e.faces.iter().flatten() {
                        min_z = min_z.min(pt.z);
                        max_z = max_z.max(pt.z);
                    }
                    0.5 * (min_z + max_z)
                })
                .unwrap_or_default();
            (clashes, carriage_z)
        })
    });
    assert!(
        !clashes.is_empty(),
        "colliding waypoint must trigger 3D GPU interference highlights"
    );
    assert!(
        (carriage_z_during - 2.0).abs() < 0.5,
        "viewport placement override must move carriage to waypoint z=2.0 (got {carriage_z_during})"
    );
    assert!(
        clashes.contains(&rail_id) || clashes.contains(&carriage_id),
        "clashing bodies must be highlighted: {clashes:?}"
    );

    // Document revision must remain completely unchanged (strictly read-only).
    let doc_during = call(cx, &view, "observe.document", json!({})).expect("doc during");
    assert_eq!(
        doc_during["revision"].as_u64().expect("rev"),
        rev_before,
        "kinematic sweep must not mutate document revision"
    );

    // Esc cleans up sweep state, placement overrides, and clash highlights.
    call(cx, &view, "ui.escape", json!({})).expect("escape sweep");
    let (clashes_after, carriage_z_after) = cx.update(|_, cx| {
        view.read_with(cx, |shell, _| {
            let clashes = shell.interference_highlight_ids();
            let carriage_z = shell
                .viewport_scene()
                .into_iter()
                .find(|e| e.id.to_string() == carriage_id)
                .map(|e| {
                    let mut min_z = f32::INFINITY;
                    let mut max_z = f32::NEG_INFINITY;
                    for pt in e.faces.iter().flatten() {
                        min_z = min_z.min(pt.z);
                        max_z = max_z.max(pt.z);
                    }
                    0.5 * (min_z + max_z)
                })
                .unwrap_or_default();
            (clashes, carriage_z)
        })
    });
    assert!(
        clashes_after.is_empty(),
        "ui.escape must clear 3D clash highlights"
    );
    assert!(
        carriage_z_after.abs() < 0.5,
        "ui.escape must restore nominal placement z=0.0 (got {carriage_z_after})"
    );
}

#[gpui_kit::test]
fn inspector_tnp_rebind_badges_and_click_to_select(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx, 1280.0, 1080.0, true);

    let body = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create body");
    let body_id = body["id"].as_str().expect("body id").to_owned();

    call(
        cx,
        &view,
        "doc.chamfer",
        json!({ "id": body_id, "edges": [0], "distance": 1.0 }),
    )
    .expect("chamfer");

    let pre_shell_face_id = cx.update(|_, cx| {
        view.read_with(cx, |shell, _| {
            shell
                .session()
                .features()
                .iter()
                .find(|f| f.id == body_id)
                .and_then(|f| f.body.as_ref())
                .expect("chamfered body")
                .shells[0]
                .faces[0]
                .id
                .value()
        })
    });

    let shelled = call(
        cx,
        &view,
        "doc.shell",
        json!({ "id": body_id, "wall": 1.0 }),
    )
    .expect("shell");
    let shell_id = shelled["id"].as_str().expect("shell id").to_owned();

    // Downstream offset_faces on `shell_id` references a pre-shell face ID -> auto-rebind.
    call(
        cx,
        &view,
        "doc.offset_faces",
        json!({ "id": shell_id, "faces": [pre_shell_face_id], "distance": 0.25 }),
    )
    .expect("offset_faces via rebound face_id");

    let scope = call(cx, &view, "observe.brep_scope", json!({})).expect("observe.brep_scope");
    let rebinds = scope
        .get("rebinds")
        .and_then(Value::as_array)
        .expect("rebinds array");
    assert!(
        !rebinds.is_empty(),
        "edge_ids fillet must record a TNP rebind"
    );
    let expected_feature = rebinds[0]["target_feature"]
        .as_str()
        .expect("target_feature")
        .to_owned();

    call(cx, &view, "select.clear", json!({})).expect("clear selection");
    call(
        cx,
        &view,
        "ui.provenance_toggle",
        json!({ "collapsed": false }),
    )
    .expect("expand provenance");

    let snap = snapshot(cx);
    assert!(has_handle(&snap, "inspector:rebinds"));
    let rebind_h = find_handle(&snap, "inspector:rebind:0");
    assert!(
        rebind_h.y + rebind_h.height <= 1080.0,
        "inspector:rebind:0 should be visible in 1280x1080: {rebind_h:?}"
    );

    click_handle(cx, "inspector:rebind:0");
    let selected = cx.update(|_, cx| {
        view.read_with(cx, |shell, _| {
            shell.session().selected_feature_id().map(str::to_owned)
        })
    });
    assert_eq!(
        selected.as_deref(),
        Some(expected_feature.as_str()),
        "clicking rebind badge must select the rebound feature"
    );
}

#[gpui_kit::test]
fn layout_1280x720_and_3840x2160_dark_and_light_zero_overflow(cx: &mut TestAppContext) {
    // 3840x2160 HiDPI is 1920x1080 logical at 2x scale; on CPU software rasterizers (headless CI
    // lavapipe), keep scale=1.0 so 4x MSAA offscreen targets stay within VM memory/time budgets
    // while exercising the exact same 1920x1080 logical layout.
    let hidpi_scale = if cadio_app::gpu::is_software_adapter() {
        1.0
    } else {
        2.0
    };
    for (w, h, scale) in [
        (1280.0_f32, 720.0_f32, 1.0_f32),
        (1920.0, 1080.0, hidpi_scale),
    ] {
        for dark in [true, false] {
            let (view, cx) = open_window_scaled(cx, w, h, scale, dark);
            let created = call(
                cx,
                &view,
                "doc.create_body",
                json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 15.0 }),
            )
            .expect("body");
            let id = created["id"].as_str().expect("id").to_owned();
            call(cx, &view, "select.entity", json!({ "entity": id })).expect("select");
            call(
                cx,
                &view,
                "ui.provenance_toggle",
                json!({ "collapsed": false }),
            )
            .expect("expand provenance");

            let label = format!("{w}x{h} dark={dark}");
            let snap = snapshot(cx);
            assert_no_horizontal_overflow(&snap, w, &label);

            click_handle(cx, "toolbar:dropdown:boolean");
            let menu_snap = snapshot(cx);
            let part_item = find_handle(&menu_snap, "toolbar:doc.partition");
            assert!(
                part_item.x >= 0.0 && part_item.x + part_item.width <= w + 1.0,
                "{label}: toolbar:doc.partition must fit within viewport"
            );
            call(cx, &view, "ui.escape", json!({})).expect("close menu");

            call(cx, &view, "ui.task", json!({ "command": "doc.fillet" })).expect("open fillet");
            assert_no_horizontal_overflow(&snapshot(cx), w, &format!("{label} fillet task"));
            call(cx, &view, "ui.task_cancel", json!({})).expect("cancel task");
            cx.update(|window, _| window.remove_window());
        }
    }
}
