//! Wave 13B desktop shell integration tests:
//! 1. Eliminating ephemeral `Shell::sketch_constraints`: `sketch.edit` loads persisted
//!    constraints from `Session::sketch_constraints(id)` across both in-session re-edit and
//!    `doc.save` -> `doc.open` / `doc.load_text`; `sketch.close` commits geometry +
//!    `doc.set_constraints` (and clears with `[]` when emptied) in 1 undo step (`doc.undo` /
//!    `doc.redo`); `OverConstrained` `sketch.close` refuses cleanly while keeping sketch open.
//! 2. `sketch.constrain` and `sketch:bar` controls (`sketch:constrain:parallel`,
//!    `sketch:constrain:perpendicular`, `sketch:constrain:fixed`, `sketch:constrain:tangent`) +
//!    crisp `∥`, `⊥`, `Fix`, `T` glyphs, unpinned `H+V+H+V+D+D` -> `Under-constrained (2 DOF)` vs.
//!    adding `Fix` -> `Fully constrained` (`0 DOF`), and `1280×720` / `3840×2160` zero HUD overlap
//!    (`viewport:compass`, `viewport:nav`, `sketch:bar`) + `112 px` / `66 px` fixed chrome.
//! 3. `text_pane` bidirectional linking of `doc.set_constraints` lines (`source:line:{n}`) with
//!    their owning feature (`linked_source_lines` + `ui.source_hover`), and live non-mutating
//!    `ui.source_scrub` on `Distance` (`value`) and `Fixed` (`x`, `y`) `source:literal:{line}:{nth}`
//!    pills driving the 3D preview solid live, refusing `OverConstrained` scrubs in
//!    `source:preview_status`, committing in 1 undo step, and reverting on `Escape`.

use cadio_app::Shell;
use cadio_app::gpu::HighlightKind;
use cadio_app::handles;
use cadio_app::session::program::save;
use cadio_app::session::sketch_constraints::{ArcTarget, ConstraintKind, SketchConstraint};
use cadio_app::session::{HandleInfo, Session};
use cadio_model::Point2;
use cadio_viewer::{Frame, Viewport};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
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
        .find(|handle| handle.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    snapshot(visual).iter().any(|handle| handle.name == name)
}

fn centre(handle: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(handle.x + handle.width / 2.0),
        gpui_kit::px(handle.y + handle.height / 2.0),
    )
}

fn line_number_containing(text: &str, needle: &str) -> usize {
    text.lines()
        .enumerate()
        .find(|(_, line)| line.contains(needle))
        .map(|(idx, _)| idx + 1)
        .unwrap_or_else(|| panic!("missing line containing `{needle}` in:\n{text}"))
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    const EPS: f32 = 0.5;
    let a_right = a.x + a.width;
    let a_bottom = a.y + a.height;
    let b_right = b.x + b.width;
    let b_bottom = b.y + b.height;
    a.x + EPS < b_right && b.x + EPS < a_right && a.y + EPS < b_bottom && b.y + EPS < a_bottom
}

fn rgb_close_linear(lhs: [f32; 4], rhs: gpui_kit::Rgba) -> bool {
    let target = cadio_app::gpu::linear(rhs.r, rhs.g, rhs.b, 1.0);
    (lhs[0] - target[0]).abs() < 0.05
        && (lhs[1] - target[1]).abs() < 0.05
        && (lhs[2] - target[2]).abs() < 0.05
}

fn screen_x_bounds(frame: &Frame, entity_prefix: &str) -> Option<(f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut any = false;
    for item in &frame.items {
        if !item.entity.to_string().starts_with(entity_prefix) {
            continue;
        }
        for face in &item.faces {
            for pt in &face.points {
                min_x = min_x.min(pt.x);
                max_x = max_x.max(pt.x);
                any = true;
            }
        }
        for edge in &item.edges {
            for pt in &edge.points {
                min_x = min_x.min(pt.x);
                max_x = max_x.max(pt.x);
                any = true;
            }
        }
    }
    any.then_some((min_x, max_x))
}

fn add_sketch_points(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    pts: &[[f64; 2]],
) {
    let add_h = find_handle(visual, "sketch:add");
    let vp = Viewport::new(add_h.width, add_h.height);
    for &[u, v] in pts {
        let screen = handle
            .update(visual, |shell, _, _| {
                let cam = *shell.session().view().camera();
                cam.project(cadio_viewer::Vec3::new(u as f32, v as f32, 0.0), vp)
                    .unwrap_or_else(|| panic!("point ({u}, {v}) not on screen"))
                    .screen
            })
            .expect("project sketch point");
        call(
            visual,
            handle,
            "sketch.add",
            json!({ "x": screen.x, "y": screen.y }),
        )
        .expect("sketch.add");
    }
}

fn temp_cadio_path(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "cadio-wave13b-{tag}-{}-{nanos}.cadio",
        std::process::id()
    ))
}

fn assert_sketch_constraints_eq(session: &Session, id: &str, expected_len: usize) {
    assert_eq!(session.sketch_constraints(id).len(), expected_len);
}

#[gpui_kit::test]
fn wave13_sketch_persistence_save_open_load_text_clear_overconstrained_and_single_step_undo(
    cx: &mut TestAppContext,
) {
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);

    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy", "depth": 10.0 }),
    )
    .expect("begin sketch");
    add_sketch_points(
        &mut visual,
        &handle,
        &[[0.0, 0.0], [35.0, 2.0], [37.0, 18.0], [-2.0, 16.0]],
    );

    // Pin vertex 0 and fully constrain a 40x20 rectangle (`0 DOF`).
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0 }),
    )
    .expect("fix v0");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 0 }),
    )
    .expect("H0");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "vertical", "segment": 1 }),
    )
    .expect("V1");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 2 }),
    )
    .expect("H2");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "vertical", "segment": 3 }),
    )
    .expect("V3");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "distance", "points": [0, 1], "value": 40.0 }),
    )
    .expect("D01");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "distance", "points": [1, 2], "value": 20.0 }),
    )
    .expect("D12");

    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(
                shell.sketch_constraint_status().as_deref(),
                Some("Fully constrained")
            );
            assert_eq!(shell.sketch_dof(), Some(0));
        })
        .expect("check 0 DOF");

    let undo_before_close = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .expect("undo before close");

    // 1. Closing a constrained new sketch commits `doc.create_profile` + `doc.set_constraints`
    //    in ONE single undo step (`undo_depth == undo_before_close + 1`).
    call(&mut visual, &handle, "sketch.close", json!({})).expect("close constrained sketch");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.sketch_at(), None);
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_before_close + 1);
            assert_eq!(s.features().len(), 1);
            let vol = s.features()[0].volume().expect("volume");
            assert!((vol - 8000.0).abs() < 1e-2, "expected 8000, got {vol}");
            assert_sketch_constraints_eq(s, "f1", 7);
            let text = save(s).to_text();
            assert!(text.contains("doc.create_profile"));
            assert!(text.contains("doc.set_constraints"));
        })
        .expect("verify persisted close");

    // `doc.undo` reverts BOTH geometry and persisted constraints in 1 step; `doc.redo` restores both.
    call(&mut visual, &handle, "doc.undo", json!({})).expect("single undo");
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_before_close);
            assert!(s.features().is_empty());
            assert!(s.sketch_constraints("f1").is_empty());
        })
        .expect("verify undo");
    call(&mut visual, &handle, "doc.redo", json!({})).expect("single redo");
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_before_close + 1);
            assert_eq!(s.features().len(), 1);
            let vol = s.features()[0].volume().expect("volume");
            assert!((vol - 8000.0).abs() < 1e-2);
            assert_sketch_constraints_eq(s, "f1", 7);
        })
        .expect("verify redo");

    // 2. `sketch.edit` loads persisted constraints from `Session::sketch_constraints` without mutation.
    let (rev_pre_edit, undo_pre_edit, dirty_pre_edit) = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (s.revision(), s.undo_depth(), s.is_dirty())
        })
        .expect("pre-edit snapshot");
    call(&mut visual, &handle, "sketch.edit", json!({ "id": "f1" })).expect("re-enter edit");
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(
                (s.revision(), s.undo_depth(), s.is_dirty()),
                (rev_pre_edit, undo_pre_edit, dirty_pre_edit)
            );
            assert_eq!(shell.sketch_constraints_count(), 7);
            assert_eq!(
                shell.sketch_constraint_status().as_deref(),
                Some("Fully constrained")
            );
            assert_eq!(shell.sketch_dof(), Some(0));
        })
        .expect("verify edit loaded persisted constraints");

    // 3. Over-constrained `sketch.close` refuses cleanly while keeping sketch open & session untouched.
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "equal", "segment": 0, "other_segment": 1 }),
    )
    .expect("conflicting equal");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(
                shell.sketch_constraint_status().as_deref(),
                Some("Over-constrained")
            );
        })
        .expect("status over-constrained");
    let over_err = call(&mut visual, &handle, "sketch.close", json!({}))
        .expect_err("over-constrained sketch.close must refuse");
    assert_eq!(over_err["kind"], json!("refused"));
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.sketch_edit_target(), Some("f1"));
            assert_eq!(shell.session().undo_depth(), undo_pre_edit);
            assert!((shell.session().features()[0].volume().unwrap() - 8000.0).abs() < 1e-2);
        })
        .expect("refused close kept sketch open");

    // Undo the conflicting constraint, widen Distance(0, 1) -> 50.0, and close in 1 undo step.
    press(&mut visual, &handle, "sketch:undo").expect("undo conflicting equal");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "distance", "points": [0, 1], "value": 50.0 }),
    )
    .expect("widen to 50");
    call(&mut visual, &handle, "sketch.close", json!({})).expect("commit edit");
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_pre_edit + 1);
            let vol = s.features()[0].volume().expect("updated vol");
            assert!((vol - 10000.0).abs() < 1e-2, "expected 10000, got {vol}");
            assert_sketch_constraints_eq(s, "f1", 7);
        })
        .expect("verify edited commit");

    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo edit commit in 1 step");
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_pre_edit);
            let vol = s.features()[0].volume().expect("reverted vol");
            assert!((vol - 8000.0).abs() < 1e-2);
            let dist01 = s
                .sketch_constraints("f1")
                .iter()
                .find_map(|c| match c.kind {
                    ConstraintKind::Distance { a: 0, b: 1, value } => Some(value),
                    _ => None,
                })
                .expect("restored distance");
            assert!((dist01 - 40.0).abs() < 1e-6);
        })
        .expect("verify 1-step undo of edit");
    call(&mut visual, &handle, "doc.redo", json!({})).expect("redo edit commit");

    // 4. `doc.save` -> fresh Shell `doc.open` AND `doc.load_text` preserve persisted constraints
    //    into `sketch.edit` (proving `Shell::sketch_constraints` is truly gone).
    let path = temp_cadio_path("persist");
    let path_str = path.to_string_lossy().into_owned();
    call(
        &mut visual,
        &handle,
        "doc.save",
        json!({ "path": path_str }),
    )
    .expect("doc.save");
    let saved_text = std::fs::read_to_string(&path).expect("read saved .cadio");

    let (open_handle, mut open_visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);
    call(
        &mut open_visual,
        &open_handle,
        "doc.open",
        json!({ "path": path_str }),
    )
    .expect("doc.open in fresh shell");
    call(
        &mut open_visual,
        &open_handle,
        "sketch.edit",
        json!({ "id": "f1" }),
    )
    .expect("sketch.edit after doc.open");
    open_handle
        .update(&mut open_visual, |shell, _, _| {
            assert_eq!(shell.sketch_constraints_count(), 7);
            assert_eq!(
                shell.sketch_constraint_status().as_deref(),
                Some("Fully constrained")
            );
            assert_eq!(shell.sketch_dof(), Some(0));
            let p1 = shell.sketch_point_at(1).expect("p1");
            assert!((p1.x - 50.0).abs() < 1e-4, "expected x=50, got {p1:?}");
        })
        .expect("verify doc.open -> sketch.edit");

    let (load_handle, mut load_visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);
    call(
        &mut load_visual,
        &load_handle,
        "doc.load_text",
        json!({ "text": saved_text }),
    )
    .expect("doc.load_text in fresh shell");
    call(
        &mut load_visual,
        &load_handle,
        "sketch.edit",
        json!({ "id": "f1" }),
    )
    .expect("sketch.edit after doc.load_text");
    load_handle
        .update(&mut load_visual, |shell, _, _| {
            assert_eq!(shell.sketch_constraints_count(), 7);
            assert_eq!(shell.sketch_dof(), Some(0));
        })
        .expect("verify doc.load_text -> sketch.edit");

    // 5. Emptying constraints in `sketch.edit` (via CenterRect replacement) -> `sketch.close`
    //    clears `doc.set_constraints` with `[]` in 1 undo step (`doc.undo` restores all 7!).
    let undo_before_clear = load_handle
        .update(&mut load_visual, |shell, _, _| shell.session().undo_depth())
        .expect("undo before clear");
    call(
        &mut load_visual,
        &load_handle,
        "sketch.tool",
        json!({ "tool": "center_rect" }),
    )
    .expect("center_rect");
    add_sketch_points(&mut load_visual, &load_handle, &[[0.0, 0.0], [10.0, 5.0]]);
    load_handle
        .update(&mut load_visual, |shell, _, _| {
            assert_eq!(shell.sketch_constraints_count(), 0);
        })
        .expect("constraints cleared on contour replace");
    call(&mut load_visual, &load_handle, "sketch.close", json!({})).expect("close cleared edit");
    load_handle
        .update(&mut load_visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_before_clear + 1);
            assert!(s.sketch_constraints("f1").is_empty());
            let vol = s.features()[0].volume().unwrap();
            assert!(
                (vol - 2000.0).abs() < 1e-2,
                "expected 20x10x10=2000, got {vol}"
            );
        })
        .expect("verify cleared constraints persisted");

    let doc_obs = call(
        &mut load_visual,
        &load_handle,
        "observe.document",
        json!({}),
    )
    .expect("observe.document");
    assert!(doc_obs["features"][0].get("constraints").is_none());

    call(&mut load_visual, &load_handle, "doc.undo", json!({}))
        .expect("1-step undo restores cleared constraints");
    load_handle
        .update(&mut load_visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo_before_clear);
            assert_eq!(s.sketch_constraints("f1").len(), 7);
            assert!((s.features()[0].volume().unwrap() - 10000.0).abs() < 1e-2);
        })
        .expect("verify undo restored constraints");

    // 6. ProjectedCircle concentric constraint reloads cleanly across `doc.load_text` -> `sketch.edit`
    //    even though `projected_circles` UI buffer starts empty.
    let (slot_pts, slot_arcs) = cadio_app::session::sketch_constraints::slot_profile(
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 0.0),
        2.0,
    )
    .expect("slot loop");
    let slot_id = call(
        &mut load_visual,
        &load_handle,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": slot_pts.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "arcs": slot_arcs.iter().map(|(a, t)| json!({"after": a, "through": [t.x, t.y]})).collect::<Vec<_>>(),
            "below": 2.0,
            "above": 2.0,
        }),
    )
    .expect("slot profile")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let proj_c = vec![SketchConstraint::new(ConstraintKind::Concentric {
        a: 1,
        b: ArcTarget::ProjectedCircle {
            index: 0,
            center: Point2::new(12.0, 4.0),
        },
    })];
    call(
        &mut load_visual,
        &load_handle,
        "doc.set_constraints",
        json!({ "id": slot_id, "constraints": proj_c }),
    )
    .expect("persist projected circle concentric");
    let reload_text = load_handle
        .update(&mut load_visual, |shell, _, _| {
            save(shell.session()).to_text()
        })
        .expect("save text");
    call(
        &mut load_visual,
        &load_handle,
        "doc.load_text",
        json!({ "text": reload_text }),
    )
    .expect("reload");
    call(
        &mut load_visual,
        &load_handle,
        "sketch.edit",
        json!({ "id": slot_id }),
    )
    .expect("edit slot with projected circle constraint");
    load_handle
        .update(&mut load_visual, |shell, _, _| {
            assert_eq!(shell.sketch_constraints_count(), 1);
        })
        .expect("projected circle constraint reloaded via validate_persisted_constraint");

    let _ = std::fs::remove_file(&path);
}

#[gpui_kit::test]
fn wave13_nine_constraints_sketch_bar_glyphs_dof_and_multires_hud_layout(cx: &mut TestAppContext) {
    // 1. Validate unpinned H+V+H+V+D+D (2 DOF) vs Fix (0 DOF), Parallel, Perpendicular, Tangent,
    //    invalid sketch.constrain refusals, and crisp canvas glyph badges (`∥`, `⊥`, `Fix`, `T`).
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);
    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy" }),
    )
    .expect("begin sketch");
    add_sketch_points(
        &mut visual,
        &handle,
        &[[2.0, 1.0], [22.0, 2.5], [23.0, 12.0], [1.5, 11.0]],
    );

    // Negative controls on `sketch.constrain` leave points and constraints untouched.
    let pts_before: Vec<Point2> = handle
        .update(&mut visual, |shell, _, _| {
            (0..shell.sketch_points())
                .filter_map(|i| shell.sketch_point_at(i))
                .collect()
        })
        .expect("pts before");
    for bad in [
        json!({ "kind": "parallel", "segment": 0, "other_segment": 0 }),
        json!({ "kind": "parallel", "segment": 0, "other_segment": 2, "value": 1.0 }),
        json!({ "kind": "perpendicular", "segment": 0, "other_segment": 9 }),
        json!({ "kind": "perpendicular", "segment": 0, "other_segment": 1, "vertex": 0 }),
        json!({ "kind": "fixed", "vertex": 0, "x": 1.0 }),
        json!({ "kind": "fixed", "vertex": 0, "y": 2.0 }),
        json!({ "kind": "fixed", "vertex": 99, "x": 0.0, "y": 0.0 }),
        json!({ "kind": "fixed", "vertex": 0, "segment": 0 }),
        json!({ "kind": "tangent", "line": 0, "arc": 1 }),
        json!({ "kind": "tangent", "segment": 0, "other_segment": 1 }),
        json!({ "kind": "tangent", "line": 0, "arc": 1, "value": 5.0 }),
        json!({ "kind": "tangent", "line": 0, "arc": 1, "segment": 0 }),
    ] {
        assert!(
            call(&mut visual, &handle, "sketch.constrain", bad.clone()).is_err(),
            "expected refusal for {bad}"
        );
    }
    handle
        .update(&mut visual, |shell, _, _| {
            let pts_after: Vec<Point2> = (0..shell.sketch_points())
                .filter_map(|i| shell.sketch_point_at(i))
                .collect();
            assert_eq!(pts_after, pts_before);
            assert_eq!(shell.sketch_constraints_count(), 0);
        })
        .expect("negative controls did not mutate sketch");

    // Apply `Parallel` via `sketch:constrain:parallel` and `Perpendicular` via `sketch:constrain:perpendicular`.
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 0 }),
    )
    .expect("sel 0");
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 2 }),
    )
    .expect("sel 2");
    press(&mut visual, &handle, "sketch:constrain:parallel").expect("parallel 0 & 2");

    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "clear": true }),
    )
    .expect("clear sel");
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 0 }),
    )
    .expect("sel 0");
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 1 }),
    )
    .expect("sel 1");
    press(&mut visual, &handle, "sketch:constrain:perpendicular").expect("perp 0 & 1");

    // Verify `∥` and `⊥` glyphs & geometry residuals.
    let obs_par_perp = call(&mut visual, &handle, "observe.sketch", json!({})).expect("observe");
    assert_eq!(obs_par_perp["constraints"][0]["label"], json!("∥"));
    assert_eq!(obs_par_perp["constraints"][1]["label"], json!("⊥"));
    assert!(has_handle(&mut visual, "sketch:constraint:0"));
    assert!(has_handle(&mut visual, "sketch:constraint:1"));
    handle
        .update(&mut visual, |shell, _, _| {
            let p0 = shell.sketch_point_at(0).unwrap();
            let p1 = shell.sketch_point_at(1).unwrap();
            let p2 = shell.sketch_point_at(2).unwrap();
            let p3 = shell.sketch_point_at(3).unwrap();
            let d0 = Point2::new(p1.x - p0.x, p1.y - p0.y);
            let d1 = Point2::new(p2.x - p1.x, p2.y - p1.y);
            let d2 = Point2::new(p3.x - p2.x, p3.y - p2.y);
            assert!((d0.x * d2.y - d0.y * d2.x).abs() < 1e-4);
            assert!((d0.x * d1.x + d0.y * d1.y).abs() < 1e-4);
        })
        .expect("parallel & perpendicular geometry converged");

    // Start fresh sketch for exact unpinned `H+V+H+V+D+D` (2 DOF) -> `Fix` (0 DOF).
    call(&mut visual, &handle, "sketch.cancel", json!({})).expect("cancel");
    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy" }),
    )
    .expect("begin rect sketch");
    add_sketch_points(
        &mut visual,
        &handle,
        &[[2.0, 1.0], [22.0, 2.0], [23.0, 12.0], [1.0, 11.0]],
    );
    for payload in [
        json!({ "kind": "horizontal", "segment": 0 }),
        json!({ "kind": "vertical", "segment": 1 }),
        json!({ "kind": "horizontal", "segment": 2 }),
        json!({ "kind": "vertical", "segment": 3 }),
        json!({ "kind": "distance", "points": [0, 1], "value": 20.0 }),
        json!({ "kind": "distance", "points": [1, 2], "value": 10.0 }),
    ] {
        call(&mut visual, &handle, "sketch.constrain", payload).expect("apply H/V/D");
    }
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(
                shell.sketch_constraint_status().as_deref(),
                Some("Under-constrained (2 DOF)")
            );
            assert_eq!(shell.sketch_dof(), Some(2));
        })
        .expect("unpinned H+V+H+V+D+D reports Under-constrained (2 DOF)");

    // Add `Fix` via `sketch:constrain:fixed` -> `Fully constrained` (`0 DOF`) and `"Fix"` glyph!
    press(&mut visual, &handle, "sketch:constrain:fixed").expect("press Fix");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(
                shell.sketch_constraint_status().as_deref(),
                Some("Fully constrained")
            );
            assert_eq!(shell.sketch_dof(), Some(0));
        })
        .expect("Fix reduces DOF to 0");
    let obs_fix = call(&mut visual, &handle, "observe.sketch", json!({})).expect("observe fix");
    assert_eq!(obs_fix["constraints"][6]["label"], json!("Fix"));

    // Offset a `Fixed`-pinned rectangle -> `offset_sketch_loop` updates `Fixed` anchor coordinates
    // to match the offset vertex so it stays `Fully constrained` (`0 DOF`).
    call(
        &mut visual,
        &handle,
        "sketch.offset",
        json!({ "distance": 1.0 }),
    )
    .expect("offset fixed-pinned loop");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(
                shell.sketch_constraint_status().as_deref(),
                Some("Fully constrained")
            );
            assert_eq!(shell.sketch_dof(), Some(0));
            let p0 = shell.sketch_point_at(0).unwrap();
            let p1 = shell.sketch_point_at(1).unwrap();
            assert!((p0.distance(p1) - 22.0).abs() < 1e-3);
        })
        .expect("offset updated Fixed + Distance cleanly");

    // Start fresh sketch with straight + arc segment (`Tangent` via `sketch:constrain:tangent`).
    call(&mut visual, &handle, "sketch.cancel", json!({})).expect("cancel");
    call(
        &mut visual,
        &handle,
        "sketch.begin",
        json!({ "plane": "xy" }),
    )
    .expect("begin tangent sketch");
    let add_h = find_handle(&mut visual, "sketch:add");
    let vp = Viewport::new(add_h.width, add_h.height);
    let project_pt = |vis: &mut VisualTestContext, u: f64, v: f64| {
        handle
            .update(vis, |shell, _, _| {
                shell
                    .session()
                    .view()
                    .camera()
                    .project(cadio_viewer::Vec3::new(u as f32, v as f32, 0.0), vp)
                    .unwrap()
                    .screen
            })
            .unwrap()
    };
    // Segment 0: (0, 1.5) -> (10, 0), Segment 1 (arc): (10, 0) -> (10, 8) through (14, 4),
    // Segment 2: (10, 8) -> (0, 8).
    let p0s = project_pt(&mut visual, 0.0, 1.5);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": p0s.x, "y": p0s.y }),
    )
    .unwrap();
    let p1s = project_pt(&mut visual, 10.0, 0.0);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": p1s.x, "y": p1s.y }),
    )
    .unwrap();
    call(&mut visual, &handle, "sketch.arc", json!({})).unwrap();
    let arcs = project_pt(&mut visual, 14.0, 4.0);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": arcs.x, "y": arcs.y }),
    )
    .unwrap();
    let p2s = project_pt(&mut visual, 10.0, 8.0);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": p2s.x, "y": p2s.y }),
    )
    .unwrap();
    let p3s = project_pt(&mut visual, 0.0, 8.0);
    call(
        &mut visual,
        &handle,
        "sketch.add",
        json!({ "x": p3s.x, "y": p3s.y }),
    )
    .unwrap();

    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "fixed", "vertex": 1, "x": 10.0, "y": 0.0 }),
    )
    .expect("fix v1");
    call(
        &mut visual,
        &handle,
        "sketch.constrain",
        json!({ "kind": "fixed", "vertex": 2, "x": 10.0, "y": 8.0 }),
    )
    .expect("fix v2");
    // Select arc (1) then straight line (0) -> `sketch:constrain:tangent` works in either order!
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 1 }),
    )
    .expect("select arc");
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 0 }),
    )
    .expect("select line");
    press(&mut visual, &handle, "sketch:constrain:tangent").expect("apply tangent");
    let obs_tan = call(&mut visual, &handle, "observe.sketch", json!({})).expect("observe tan");
    assert_eq!(obs_tan["constraints"][2]["label"], json!("T"));
    assert!(has_handle(&mut visual, "sketch:constraint:2"));
    handle
        .update(&mut visual, |shell, _, _| {
            let p0 = shell.sketch_point_at(0).unwrap();
            assert!(
                p0.y.abs() < 1e-3,
                "tangent line to semicircle at (10, 0) must level p0.y -> 0, got {p0:?}"
            );
        })
        .expect("tangent converged");

    // 2. Multi-resolution `1280×720` (`1×`) & `3840×2160` (`1920×1080` logical @ `2×`) dark/light
    //    zero HUD overlap & fixed `112 px` / `66 px` chrome invariants with all 9 controls + badges.
    for (win_w, win_h, scale, label) in [
        (1280.0_f32, 720.0_f32, 1.0_f32, "1280x720-1x"),
        (1920.0_f32, 1080.0_f32, 2.0_f32, "3840x2160-2x"),
    ] {
        for dark in [true, false] {
            let ctx = format!("{label}-{}", if dark { "dark" } else { "light" });
            let (wh, mut vis) = open_shell_window(cx, win_w, win_h, scale, dark);
            call(&mut vis, &wh, "sketch.begin", json!({ "plane": "xy" })).expect("begin");
            add_sketch_points(
                &mut vis,
                &wh,
                &[[0.0, 0.0], [20.0, 1.0], [21.0, 11.0], [0.0, 10.0]],
            );
            call(
                &mut vis,
                &wh,
                "sketch.constrain",
                json!({ "kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0 }),
            )
            .unwrap();
            call(
                &mut vis,
                &wh,
                "sketch.constrain",
                json!({ "kind": "parallel", "segment": 0, "other_segment": 2 }),
            )
            .unwrap();
            call(
                &mut vis,
                &wh,
                "sketch.constrain",
                json!({ "kind": "perpendicular", "segment": 0, "other_segment": 1 }),
            )
            .unwrap();

            let viewport = find_handle(&mut vis, "sketch:add");
            let history = find_handle(&mut vis, "history");
            assert!(
                (viewport.y - 136.0).abs() <= 0.5,
                "[{ctx}] top chrome 126 px -> viewport.y == 136.0, got {}",
                viewport.y
            );
            assert!(
                (history.height - 38.0).abs() <= 0.5
                    && ((win_h - (history.y + history.height)) - 28.0).abs() <= 0.5,
                "[{ctx}] bottom chrome must stay 66 px (38+28): {history:?}"
            );

            let bar = find_handle(&mut vis, "sketch:bar");
            let compass = find_handle(&mut vis, "viewport:compass");
            let nav = find_handle(&mut vis, "viewport:nav");
            // `named_div` records inner children bounds (`316 - 2*6 padding - 2*1 border = 302 px`).
            assert!(
                (bar.width - 302.0).abs() <= 1.0,
                "[{ctx}] sketch:bar inner width={} (expected 302 for 316 px card)",
                bar.width
            );
            assert!(!boxes_overlap(&bar, &compass), "[{ctx}] bar vs compass");
            assert!(!boxes_overlap(&bar, &nav), "[{ctx}] bar vs nav");
            assert!(!boxes_overlap(&compass, &nav), "[{ctx}] compass vs nav");
            assert!(
                bar.x + bar.width + 7.0 < compass.x,
                "[{ctx}] outer 316 px sketch:bar card must clear viewport:compass"
            );

            let bar_controls = [
                "sketch:construction",
                "sketch:project_edges",
                "sketch:offset",
                "sketch:constrain:h",
                "sketch:constrain:v",
                "sketch:constrain:eq",
                "sketch:constrain:concentric",
                "sketch:constrain:dist",
                "sketch:constrain:parallel",
                "sketch:constrain:perpendicular",
                "sketch:constrain:fixed",
                "sketch:constrain:tangent",
            ];
            let btns: Vec<HandleInfo> = bar_controls
                .iter()
                .map(|name| find_handle(&mut vis, name))
                .collect();
            for b in &btns {
                assert!(
                    b.width > 0.0
                        && b.height > 0.0
                        && b.x >= bar.x - 0.5
                        && b.x + b.width <= bar.x + bar.width + 0.5
                        && b.y >= bar.y - 0.5
                        && b.y + b.height <= bar.y + bar.height + 0.5,
                    "[{ctx}] button `{}` escapes sketch:bar {bar:?}: {b:?}",
                    b.name
                );
            }
            for (i, a) in btns.iter().enumerate() {
                for b in &btns[i + 1..] {
                    assert!(
                        !boxes_overlap(a, b),
                        "[{ctx}] constraint button overlap: `{}` vs `{}`",
                        a.name,
                        b.name
                    );
                }
            }
            for idx in 0..3 {
                assert!(has_handle(&mut vis, &format!("sketch:constraint:{idx}")));
            }
        }
    }
}

#[gpui_kit::test]
fn wave13_text_pane_set_constraints_linking_and_live_source_scrub(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);

    let f1_id = call(
        &mut visual,
        &handle,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [[0.0, 0.0], [35.0, 2.0], [37.0, 18.0], [-2.0, 16.0]],
            "below": 5.0,
            "above": 5.0,
        }),
    )
    .expect("f1")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let f1_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 40.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: 20.0,
        }),
    ];
    call(
        &mut visual,
        &handle,
        "doc.set_constraints",
        json!({ "id": f1_id, "constraints": f1_constraints }),
    )
    .expect("set constraints on f1");

    // Second profile `f2` with non-scrubbable constraint kinds (`Parallel`, `ProjectedCircle`).
    let (slot_pts, slot_arcs) = cadio_app::session::sketch_constraints::slot_profile(
        Point2::new(60.0, 0.0),
        Point2::new(72.0, 0.0),
        2.0,
    )
    .expect("slot");
    let f2_id = call(
        &mut visual,
        &handle,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": slot_pts.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "arcs": slot_arcs.iter().map(|(a, t)| json!({"after": a, "through": [t.x, t.y]})).collect::<Vec<_>>(),
            "below": 2.0,
            "above": 2.0,
        }),
    )
    .expect("f2")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &mut visual,
        &handle,
        "doc.set_constraints",
        json!({
            "id": f2_id,
            "constraints": [
                SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 2 }),
                SketchConstraint::new(ConstraintKind::Concentric {
                    a: 1,
                    b: ArcTarget::ProjectedCircle {
                        index: 0,
                        center: Point2::new(72.0, 0.0),
                    },
                }),
            ]
        }),
    )
    .expect("set non-scrubbable constraints on f2");

    call(&mut visual, &handle, "ui.toggle_text", json!({})).expect("open text_pane");
    let orig_text = handle
        .update(&mut visual, |shell, _, cx| {
            shell.ui_snapshot(cx).text_source
        })
        .expect("text_source");
    let create_f1_line = line_number_containing(&orig_text, "doc.create_profile");
    let set_f1_line = line_number_containing(&orig_text, "\"kind\":\"fixed\"");
    let set_f2_line = line_number_containing(&orig_text, "\"projected_circle\"");

    // 1. Viewport -> Source: selecting `f1` highlights BOTH creation line and `doc.set_constraints` line,
    //    with creation line first.
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "f1", "additive": false }),
    )
    .expect("select f1");
    handle
        .update(&mut visual, |shell, _, _| {
            let linked = shell.linked_source_lines();
            assert_eq!(linked.first().copied(), Some(create_f1_line));
            assert!(
                linked.contains(&set_f1_line),
                "linked lines {linked:?} must include doc.set_constraints line {set_f1_line}"
            );
        })
        .expect("verify linked lines");

    // 2. Source -> Viewport: hovering `doc.set_constraints` line preselects `f1` non-mutatingly.
    let (rev0, undo0, dirty0, picks0) = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                s.is_dirty(),
                s.view().selection().picks().to_vec(),
            )
        })
        .expect("baseline state");
    let hover = call(
        &mut visual,
        &handle,
        "ui.source_hover",
        json!({ "line": set_f1_line }),
    )
    .expect("source_hover on doc.set_constraints");
    assert_eq!(hover["entities"], json!(["f1"]));
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(
                (s.revision(), s.undo_depth(), s.is_dirty()),
                (rev0, undo0, dirty0)
            );
            assert_eq!(s.view().selection().picks(), picks0.as_slice());
            assert!(
                shell
                    .viewport_highlights()
                    .iter()
                    .any(|h| h.kind == HighlightKind::Entity)
            );
        })
        .expect("non-mutating hover");
    call(&mut visual, &handle, "ui.source_hover", json!({})).expect("clear hover");

    // 3. Literal filtering: ONLY `Fixed::{x, y}` (`0`, `1`) and `Distance::value` (`2`, `3`)
    //    become pills on `set_f1_line`, and ZERO pills exist on `set_f2_line` (ProjectedCircle + Parallel).
    let text_pane = find_handle(&mut visual, "text:pane");
    for nth in 0..4 {
        let pill = find_handle(&mut visual, &format!("source:literal:{set_f1_line}:{nth}"));
        assert!(
            pill.width > 0.0
                && pill.x >= text_pane.x - 0.5
                && pill.x + pill.width <= text_pane.x + text_pane.width + 0.5,
            "pill {nth} must fit inside text:pane {text_pane:?}: {pill:?}"
        );
    }
    assert!(!has_handle(
        &mut visual,
        &format!("source:literal:{set_f1_line}:4")
    ));
    assert!(!has_handle(
        &mut visual,
        &format!("source:literal:{set_f2_line}:0")
    ));
    assert!(
        call(
            &mut visual,
            &handle,
            "ui.source_scrub",
            json!({ "line": set_f2_line, "nth": 0, "value": 9.0, "commit": false }),
        )
        .is_err(),
        "topology indices and ProjectedCircle::center must not be scrubbable"
    );

    // 4. Live non-mutating scrub on `Distance` (`nth: 2`, 40.0 -> 80.0) & `Fixed::x` (`nth: 0`, 0.0 -> 15.0)
    //    drives the 3D preview solid live while keeping Session untouched.
    let base_frame = handle
        .update(&mut visual, |shell, _, _| {
            shell
                .frame(Viewport::new(800.0, 600.0))
                .expect("base frame")
        })
        .expect("read base frame");
    let (base_min_x, base_max_x) = screen_x_bounds(&base_frame, "f1").expect("f1 bounds");

    let scrub_dist = call(
        &mut visual,
        &handle,
        "ui.source_scrub",
        json!({ "line": set_f1_line, "nth": 2, "value": 80.0, "commit": false }),
    )
    .expect("live Distance scrub");
    assert_eq!(scrub_dist["active"], json!(true));
    assert_eq!(scrub_dist["committed"], json!(false));

    let dist_frame = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(
                (s.revision(), s.undo_depth(), s.is_dirty()),
                (rev0, undo0, dirty0)
            );
            shell
                .frame(Viewport::new(800.0, 600.0))
                .expect("dist preview frame")
        })
        .expect("read dist preview");
    let (dist_min_x, dist_max_x) =
        screen_x_bounds(&dist_frame, "task_preview:").expect("task_preview bounds");
    assert!(
        (dist_max_x - dist_min_x) > (base_max_x - base_min_x) + 10.0,
        "scrubbing Distance 40 -> 80 must widen 3D preview solid"
    );

    // Escape cancels cleanly without mutating Session.
    call(&mut visual, &handle, "ui.escape", json!({})).expect("escape reverts scrub");
    handle
        .update(&mut visual, |shell, _, cx| {
            assert_eq!(shell.ui_snapshot(cx).text_source, orig_text);
            let s = shell.session();
            assert_eq!(
                (s.revision(), s.undo_depth(), s.is_dirty()),
                (rev0, undo0, dirty0)
            );
            let reverted_frame = shell
                .frame(Viewport::new(800.0, 600.0))
                .expect("reverted frame");
            assert!(screen_x_bounds(&reverted_frame, "task_preview:").is_none());
        })
        .expect("verify escape revert");

    // Scrub `Fixed::x` (`nth: 0`, 0.0 -> 20.0) non-mutatingly -> preview shifts right.
    call(
        &mut visual,
        &handle,
        "ui.source_scrub",
        json!({ "line": set_f1_line, "nth": 0, "value": 20.0, "commit": false }),
    )
    .expect("live Fixed::x scrub");
    let fixed_frame = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(
                (s.revision(), s.undo_depth(), s.is_dirty()),
                (rev0, undo0, dirty0)
            );
            shell
                .frame(Viewport::new(800.0, 600.0))
                .expect("fixed preview frame")
        })
        .expect("read fixed preview");
    let (fixed_min_x, _) =
        screen_x_bounds(&fixed_frame, "task_preview:").expect("fixed preview bounds");
    assert!(
        fixed_min_x > base_min_x + 5.0,
        "scrubbing Fixed::x 0 -> 20 must shift 3D preview solid"
    );
    call(&mut visual, &handle, "ui.source_scrub_cancel", json!({})).expect("cancel fixed scrub");

    // 5. Commit scrub via pointer drag OR `commit: true` -> 1 undo step, and verify `OverConstrained` refusal.
    let dist_pill = find_handle(&mut visual, &format!("source:literal:{set_f1_line}:2"));
    let start = centre(&dist_pill);
    let drag_end = gpui_kit::point(
        (start.x + gpui_kit::px(48.0)).min(gpui_kit::px(text_pane.x + text_pane.width - 2.0)),
        start.y,
    );
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(drag_end, Some(MouseButton::Left), Modifiers::default());
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().revision(), rev0, "mid-drag must not mutate");
        })
        .expect("mid-drag non-mutating");
    visual.simulate_mouse_up(drag_end, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            assert_eq!(s.undo_depth(), undo0 + 1, "drag commit must be 1 undo step");
            let vol = s.features()[0].volume().unwrap();
            assert!(
                vol > 8000.0 + 50.0,
                "expected widened volume > 8050, got {vol}"
            );
        })
        .expect("verify pointer scrub commit");
    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo scrub commit");
    handle
        .update(&mut visual, |shell, _, cx| {
            assert_eq!(shell.ui_snapshot(cx).text_source, orig_text);
            assert!((shell.session().features()[0].volume().unwrap() - 8000.0).abs() < 1e-2);
        })
        .expect("undo restored solid and text");

    // OverConstrained refusal in `ui.source_scrub`: attach `Equal(0, 1)` + `Distance(0,1)=20` +
    // `Distance(1,2)=20`, then scrub `Distance(0,1)` to `45.0` -> `source:preview_status` + red highlight!
    let conflict_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Equal { a: 0, b: 1 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 20.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: 20.0,
        }),
    ];
    call(
        &mut visual,
        &handle,
        "doc.set_constraints",
        json!({ "id": f1_id, "constraints": conflict_constraints }),
    )
    .expect("set square constraints");
    let square_text = handle
        .update(&mut visual, |shell, _, cx| {
            shell.ui_snapshot(cx).text_source
        })
        .expect("square text");
    let sq_line = line_number_containing(&square_text, "\"kind\":\"equal\"");
    let rev_sq = handle
        .update(&mut visual, |shell, _, _| shell.session().revision())
        .expect("rev_sq");

    call(
        &mut visual,
        &handle,
        "ui.source_scrub",
        json!({ "line": sq_line, "nth": 2, "value": 45.0, "commit": false }),
    )
    .expect("overconstrained scrub enters refused preview state");
    let preview_status = find_handle(&mut visual, "source:preview_status");
    let tp_after = find_handle(&mut visual, "text:pane");
    assert!(
        preview_status.y >= tp_after.y
            && preview_status.y + preview_status.height <= tp_after.y + tp_after.height + 1.0,
        "source:preview_status must sit inside text:pane"
    );
    let red = cadio_app::theme::tokens(true).axis_x;
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().revision(), rev_sq);
            assert!(
                shell
                    .viewport_highlights()
                    .iter()
                    .any(|h| rgb_close_linear(h.rgba, red)),
                "OverConstrained scrub must highlight f1 in Tokens::axis_x"
            );
        })
        .expect("verify over-constrained preview refusal");
    call(&mut visual, &handle, "ui.escape", json!({})).expect("escape clears refused scrub");
}

#[gpui_kit::test]
fn wave13_polish_concentric_glyph_patch_diff_clamp_and_sketch_bar_z_order(cx: &mut TestAppContext) {
    // 1. Concentric glyph uses larger `◎` (`U+25CE`) on `SketchConstraint::glyph_label` and canvas badge.
    assert_eq!(
        SketchConstraint::new(ConstraintKind::Concentric {
            a: 1,
            b: ArcTarget::SketchArc(3),
        })
        .glyph_label(),
        "◎"
    );

    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);
    let (slot_pts, slot_arcs) = cadio_app::session::sketch_constraints::slot_profile(
        Point2::new(0.0, 0.0),
        Point2::new(1.0, 0.0),
        4.0,
    )
    .expect("slot");
    let slot_id = call(
        &mut visual,
        &handle,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": slot_pts.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
            "arcs": slot_arcs.iter().map(|(a, t)| json!({"after": a, "through": [t.x, t.y]})).collect::<Vec<_>>(),
            "below": 2.0,
            "above": 2.0,
        }),
    )
    .expect("create slot")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &mut visual,
        &handle,
        "sketch.edit",
        json!({ "id": slot_id }),
    )
    .expect("edit slot");
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 1 }),
    )
    .expect("sel arc 1");
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 3 }),
    )
    .expect("sel arc 3");
    press(&mut visual, &handle, "sketch:constrain:concentric").expect("press concentric");
    let obs_conc = call(&mut visual, &handle, "observe.sketch", json!({})).expect("observe conc");
    assert_eq!(obs_conc["constraints"][0]["kind"], json!("concentric"));
    assert_eq!(obs_conc["constraints"][0]["label"], json!("◎"));
    assert!(has_handle(&mut visual, "sketch:constraint:0"));
    call(&mut visual, &handle, "sketch.cancel", json!({})).expect("cancel slot edit");

    // 2. PATCH REVIEW `diff:row:f1:constraints` renders cleanly inside `diff` without crushing label
    //    or overflowing right edge.
    let (patch_handle, mut patch_visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);
    let f1_id = call(
        &mut patch_visual,
        &patch_handle,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [[0.0, 0.0], [35.0, 1.0], [36.0, 18.0], [-1.0, 17.0]],
            "below": 5.0,
            "above": 5.0,
        }),
    )
    .expect("f1")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let base_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 40.0,
        }),
    ];
    call(
        &mut patch_visual,
        &patch_handle,
        "doc.set_constraints",
        json!({ "id": f1_id, "constraints": base_constraints }),
    )
    .expect("set 6 constraints");
    let text_before_patch = patch_handle
        .update(&mut patch_visual, |shell, _, _| {
            save(shell.session()).to_text()
        })
        .expect("save text before patch");

    let mut next_constraints = base_constraints.clone();
    next_constraints.push(SketchConstraint::new(ConstraintKind::Distance {
        a: 1,
        b: 2,
        value: 20.0,
    }));
    let next_constraints_json = serde_json::to_string(&next_constraints).expect("serialize 7");
    let mut patch_lines = Vec::new();
    let mut replaced = false;
    for raw in text_before_patch.lines() {
        if raw.contains("doc.set_constraints") {
            let mut rec: Value = {
                let start = raw.find('{').expect("json start");
                let end = raw.rfind(" -> ").unwrap_or(raw.len());
                serde_json::from_str(&raw[start..end]).expect("parse params")
            };
            rec["constraints"] = serde_json::from_str(&next_constraints_json).expect("next");
            let updated_params = serde_json::to_string(&rec).expect("params");
            let old_params_start = raw.find('{').expect("json start");
            let old_params_end = raw.rfind(" -> ").unwrap_or(raw.len());
            let mut line = String::new();
            line.push_str(&raw[..old_params_start]);
            line.push_str(&updated_params);
            line.push_str(&raw[old_params_end..]);
            patch_lines.push(line);
            replaced = true;
        } else {
            patch_lines.push(raw.to_owned());
        }
    }
    assert!(
        replaced,
        "expected doc.set_constraints line in:\n{text_before_patch}"
    );
    let patch_text = format!("{}\n", patch_lines.join("\n"));
    let patch_path = temp_cadio_path("patch-constraints");
    std::fs::write(&patch_path, &patch_text).expect("write patch");
    call(
        &mut patch_visual,
        &patch_handle,
        "doc.patch",
        json!({ "path": patch_path.to_string_lossy() }),
    )
    .expect("doc.patch");
    let diff_pane = find_handle(&mut patch_visual, "diff");
    let row = find_handle(&mut patch_visual, &format!("diff:row:{f1_id}:constraints"));
    let row_label = find_handle(
        &mut patch_visual,
        &format!("diff:row:{f1_id}:constraints:label"),
    );
    let row_value = find_handle(
        &mut patch_visual,
        &format!("diff:row:{f1_id}:constraints:value"),
    );
    assert!(
        row.x >= diff_pane.x - 0.5 && row.x + row.width <= diff_pane.x + diff_pane.width + 0.5,
        "diff:row:{f1_id}:constraints must fit inside PATCH REVIEW: row={row:?} diff={diff_pane:?}"
    );
    assert!(
        row_label.width >= 55.0 && row_label.width <= 112.5,
        "label `{f1_id} constraints` must remain un-crushed inside 112 px max: {row_label:?}"
    );
    assert!(
        !boxes_overlap(&row_label, &row_value),
        "label and value must not overlap: label={row_label:?} value={row_value:?}"
    );
    assert!(
        row_value.x >= row_label.x + row_label.width - 0.5
            && row_value.x + row_value.width <= diff_pane.x + diff_pane.width + 0.5,
        "value must sit right of label and clamp inside PATCH REVIEW: value={row_value:?} diff={diff_pane:?}"
    );
    let _ = std::fs::remove_file(&patch_path);

    // 3. `sketch:bar` is mounted after/above `sketch_canvas_overlays` so overlapping constraint badges
    //    cannot draw or intercept clicks over `sketch:bar`.
    let (z_handle, mut z_visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);
    call(
        &mut z_visual,
        &z_handle,
        "sketch.begin",
        json!({ "plane": "xy" }),
    )
    .expect("begin z sketch");
    let vp_h = find_handle(&mut z_visual, "sketch:add");
    let bar_h = find_handle(&mut z_visual, "sketch:bar");
    let depth_h = find_handle(&mut z_visual, "sketch:depth");
    let close_h = find_handle(&mut z_visual, "sketch:close");
    let spacer_x = (depth_h.x + depth_h.width + close_h.x) * 0.5;
    let spacer_y = depth_h.y + depth_h.height * 0.5;
    let vp = Viewport::new(vp_h.width, vp_h.height);
    let anchor_world = z_handle
        .update(&mut z_visual, |shell, _, _| {
            let cam = *shell.session().view().camera();
            // Badge renders at `left = proj.screen.x`, `top = proj.screen.y - 12.0` inside viewport.
            let target_screen =
                cadio_viewer::Point2::new(spacer_x - vp_h.x - 14.0, spacer_y - vp_h.y - 8.0 + 12.0);
            cam.on_plane(
                target_screen,
                vp,
                cadio_viewer::Vec3::new(0.0, 0.0, 0.0),
                cadio_viewer::Vec3::new(0.0, 0.0, 1.0),
            )
            .expect("project spacer onto xy plane")
        })
        .expect("anchor_world");
    add_sketch_points(
        &mut z_visual,
        &z_handle,
        &[
            [anchor_world.x as f64 - 8.0, anchor_world.y as f64],
            [anchor_world.x as f64 + 8.0, anchor_world.y as f64],
            [anchor_world.x as f64 + 8.0, anchor_world.y as f64 - 8.0],
        ],
    );
    call(
        &mut z_visual,
        &z_handle,
        "sketch.constrain",
        json!({ "kind": "distance", "points": [0, 1], "value": 16.0 }),
    )
    .expect("distance badge overlapping sketch:bar");

    let badge_h = find_handle(&mut z_visual, "sketch:constraint:0");
    assert!(
        boxes_overlap(&badge_h, &bar_h),
        "test setup requires badge {badge_h:?} to overlap sketch:bar {bar_h:?}"
    );
    let hit_pt = gpui_kit::point(
        gpui_kit::px(spacer_x.clamp(badge_h.x + 1.0, badge_h.x + badge_h.width - 1.0)),
        gpui_kit::px(spacer_y.clamp(badge_h.y + 1.0, badge_h.y + badge_h.height - 1.0)),
    );
    z_visual.simulate_mouse_down(hit_pt, MouseButton::Left, Modifiers::default());
    z_visual.simulate_mouse_up(hit_pt, MouseButton::Left, Modifiers::default());
    frame(&mut z_visual);
    assert!(
        !has_handle(&mut z_visual, "sketch:typed"),
        "sketch:bar must sit above sketch_canvas_overlays and block click-through to {badge_h:?}"
    );

    // Move camera so badge no longer overlaps `sketch:bar`, then verify clicking the badge works.
    call(
        &mut z_visual,
        &z_handle,
        "view.pan",
        json!({ "dx": 240.0, "dy": 160.0 }),
    )
    .expect("pan away from sketch:bar");
    let badge_clear = find_handle(&mut z_visual, "sketch:constraint:0");
    let bar_after = find_handle(&mut z_visual, "sketch:bar");
    assert!(
        !boxes_overlap(&badge_clear, &bar_after),
        "panned badge {badge_clear:?} should clear sketch:bar {bar_after:?}"
    );
    let clear_pt = centre(&badge_clear);
    z_visual.simulate_mouse_down(clear_pt, MouseButton::Left, Modifiers::default());
    z_visual.simulate_mouse_up(clear_pt, MouseButton::Left, Modifiers::default());
    frame(&mut z_visual);
    assert!(
        has_handle(&mut z_visual, "sketch:typed"),
        "uncovered badge must enter distance edit mode when clicked"
    );
}
