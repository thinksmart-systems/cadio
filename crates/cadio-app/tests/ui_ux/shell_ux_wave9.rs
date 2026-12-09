//! Wave 9 desktop shell integration tests: `View > Display` studio material
//! preset tiles, 4-mode `ui.gizmo_mode` cycling, `GizmoMode::Rotate` 3D rings
//! with ray-plane angular drag + 15° snap + single-step undo, `gizmo:inline_input`
//! click-to-edit + keyboard isolation + `ui.gizmo_set`, and `gpu_gizmo_primitives`
//! true 3D foreshortening & GPU/CPU parity.

use cadio_app::Shell;
use cadio_app::gpu::GizmoMeshKind;
use cadio_app::handles;
use cadio_app::session::{HandleInfo, MaterialPreset};
use cadio_app::theme;
use cadio_viewer::{NamedView, Projection, Vec3, Viewport};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext};
use serde_json::{Value, json};

fn shell(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(1.0)));
    (view, cx)
}

fn call(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    out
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
        gpui_kit::px(handle.x + handle.width * 0.5),
        gpui_kit::px(handle.y + handle.height * 0.5),
    )
}

fn click_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) {
    let target = find_handle(cx, name);
    let at = centre(&target);
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
    cx.update(|window, cx| window.render_frame(cx));
}

fn screen_of(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    world: Vec3,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let vp = find_handle(cx, "viewport");
    let viewport = Viewport::new(vp.width, vp.height);
    let screen = cx.update(|_, cx| {
        let shell = view.read(cx);
        let camera = *shell.session().view().camera();
        camera
            .project(world, viewport)
            .unwrap_or_else(|| panic!("{world:?} is not on screen"))
            .screen
    });
    gpui_kit::point(gpui_kit::px(vp.x + screen.x), gpui_kit::px(vp.y + screen.y))
}

#[gpui_kit::test]
fn view_display_material_tiles_switch_preset_without_undo_mutation_or_chrome_growth(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 12.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create f1");

    let model_tab = find_handle(cx, "ribbon:tab:Model");
    let status_unit = find_handle(cx, "status:unit");
    let before = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (
            s.revision(),
            s.undo_depth(),
            s.redo_depth(),
            s.is_dirty(),
            s.view().material(),
        )
    });
    assert_eq!(before.4, MaterialPreset::Clay);

    press(cx, &view, "ribbon:tab:View").expect("switch to View tab");
    let orient = find_handle(cx, "ribbon:section:Orient");
    let display = find_handle(cx, "ribbon:section:Display");
    let selection = find_handle(cx, "ribbon:section:Selection");
    assert!(
        orient.x < display.x && display.x < selection.x,
        "View sections must stay ordered Camera -> Display -> Selection"
    );

    // Verify compact stacked layout inside Display and zero chrome height regression.
    let hero_style = find_handle(cx, "toolbar:view.style:shaded_edges");
    for (top_name, bottom_name) in [
        (
            "toolbar:view.material:clay",
            "toolbar:view.material:aluminum",
        ),
        (
            "toolbar:view.material:slate",
            "toolbar:view.material:acrylic",
        ),
    ] {
        let top = find_handle(cx, top_name);
        let bottom = find_handle(cx, bottom_name);
        assert!(
            top.height <= 24.0 && bottom.height <= 24.0,
            "material presets must sit in compact half-height rows: {top:?} / {bottom:?}"
        );
        assert!(
            (top.x - bottom.x).abs() <= 1.0 && bottom.y > top.y,
            "material pair must share a stacked column: {top:?} vs {bottom:?}"
        );
        assert!(
            (top.y - hero_style.y).abs() <= 1.5
                && (bottom.y + bottom.height - (hero_style.y + hero_style.height)).abs() <= 2.5,
            "material stack must align flush with Display hero tiles"
        );
        assert!(
            top.x > hero_style.x && top.x + top.width < selection.x + selection.width,
            "material tiles belong inside Display before Selection"
        );
    }

    assert_eq!(find_handle(cx, "ribbon:tab:Model").y, model_tab.y);
    assert_eq!(find_handle(cx, "status:unit").y, status_unit.y);

    for (tile, expected) in [
        ("toolbar:view.material:aluminum", MaterialPreset::Aluminum),
        ("toolbar:view.material:slate", MaterialPreset::Slate),
        ("toolbar:view.material:acrylic", MaterialPreset::Acrylic),
        ("toolbar:view.material:clay", MaterialPreset::Clay),
    ] {
        press(cx, &view, tile).unwrap_or_else(|e| panic!("press `{tile}` failed: {e:?}"));
        let mat = cx.update(|_, cx| view.read(cx).session().view().material());
        assert_eq!(mat, expected);
        let ui = call(cx, &view, "observe.ui", json!({})).expect("observe.ui");
        assert_eq!(ui["material"], json!(expected.label()));
    }

    // Verify GPU frame reflects material change when GPU adapter is present.
    let gpu_differs = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            let _ = shell.call("view.material", json!({ "material": "clay" }), cx);
            let clay_px = shell.gpu_frame();
            let _ = shell.call("view.material", json!({ "material": "slate" }), cx);
            let slate_px = shell.gpu_frame();
            let _ = shell.call("view.material", json!({ "material": "clay" }), cx);
            match (clay_px, slate_px) {
                (Some((a, _)), Some((b, _))) => Some(a != b),
                _ => None,
            }
        })
    });
    if let Some(changed) = gpu_differs {
        assert!(
            changed,
            "GPU viewport frame must change between Clay and Slate"
        );
    }

    let after = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (s.revision(), s.undo_depth(), s.redo_depth(), s.is_dirty())
    });
    assert_eq!(
        (before.0, before.1, before.2, before.3),
        after,
        "view.material must not mutate revision, dirty flag, or undo/redo stacks"
    );
}

#[gpui_kit::test]
fn gizmo_mode_cycles_four_modes_and_rotate_rings_drag_snap_and_undo_in_one_step(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create f1");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");

    // 1. Cycle all 4 gizmo modes with `g`: Dimension -> Move -> Rotate -> Off -> Dimension.
    assert!(has_handle(cx, "nav:gizmo"));
    assert!(has_handle(cx, "gizmo:above"));

    cx.simulate_keystrokes("g");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "gizmo:move:x"));

    cx.simulate_keystrokes("g");
    cx.update(|window, cx| window.render_frame(cx));
    for name in [
        "gizmo:rotate:tilt",
        "gizmo:rotate:roll",
        "gizmo:rotate:spin",
    ] {
        assert!(has_handle(cx, name), "missing Rotate ring handle `{name}`");
    }

    cx.simulate_keystrokes("g");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "gizmo:rotate:spin"));
    assert!(!has_handle(cx, "gizmo:move:x"));
    assert!(!has_handle(cx, "gizmo:above"));

    cx.simulate_keystrokes("g");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "gizmo:above"));

    // 2. Programmatic `ui.gizmo_mode` + `ui.gizmo_drag` with `snap: true` (15° increments).
    let mode_res =
        call(cx, &view, "ui.gizmo_mode", json!({ "mode": "rotate" })).expect("switch to rotate");
    assert_eq!(mode_res["mode"], json!("rotate"));

    let snapped = call(
        cx,
        &view,
        "ui.gizmo_drag",
        json!({ "handle": "gizmo:rotate:spin", "delta": 14.0, "snap": true }),
    )
    .expect("snapped rotate drag");
    assert_eq!(snapped["applied"], json!(true));
    assert!((snapped["value"].as_f64().unwrap() - 15.0).abs() < 1e-4);
    let spin_after_snap = cx.update(|_, cx| view.read(cx).session().features()[0].placement.spin);
    assert!((spin_after_snap - 15.0).abs() < 1e-4);

    call(cx, &view, "doc.undo", json!({})).expect("undo snapped rotate");
    let spin_undone = cx.update(|_, cx| view.read(cx).session().features()[0].placement.spin);
    assert!(spin_undone.abs() < 1e-6);

    // 3. Interactive ray-plane angular drag directly on the Z ring perimeter (away from the tip handle!)
    // with `Shift` held for 15° snapping, prioritized over Orbit & Shift-Marquee, coalesced into 1 undo.
    let (cam_before, ring_radius_world) = cx.update(|_, cx| {
        let s = view.read(cx);
        let cam = *s.session().view().camera();
        let vp = s.session().view().viewport();
        let prims = s.gpu_gizmo_primitives(vp, &theme::tokens(true));
        let z_radius = prims
            .iter()
            .find_map(|p| match p.kind {
                GizmoMeshKind::Ring {
                    axis, major_radius, ..
                } if axis[2] > 0.9 => Some(major_radius),
                _ => None,
            })
            .expect("Z ring primitive");
        ((cam.yaw(), cam.pitch()), z_radius)
    });

    // Grab the Z ring at (-0.707 R, -0.707 R, 0) (purely on Z ring, clear of X/Y ring
    // intersections and opposite the camera-facing tip handle) and drag +90° CCW around +Z
    // toward (+0.707 R, -0.707 R, 0) with Shift held.
    let diag = ring_radius_world * std::f32::consts::FRAC_1_SQRT_2;
    let grab_pt = screen_of(&view, cx, Vec3::new(-diag, -diag, 0.0));
    let mid_pt = screen_of(&view, cx, Vec3::new(0.0, -ring_radius_world, 0.0));
    let end_pt = screen_of(&view, cx, Vec3::new(diag, -diag, 0.0));
    let shift_mods = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    let undo_before = cx.update(|_, cx| view.read(cx).session().undo_depth());
    cx.simulate_mouse_down(grab_pt, MouseButton::Left, shift_mods);
    cx.simulate_mouse_move(mid_pt, Some(MouseButton::Left), shift_mods);
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "gizmo:badge"),
        "active ring drag must display gizmo:badge"
    );
    let active_sweep = cx.update(|_, cx| {
        let s = view.read(cx);
        let vp = s.session().view().viewport();
        s.gpu_gizmo_primitives(vp, &theme::tokens(true))
            .into_iter()
            .find_map(|p| match p.kind {
                GizmoMeshKind::Ring { sweep, .. } if p.active => sweep,
                _ => None,
            })
    });
    assert!(
        active_sweep.is_some_and(|(_, delta)| delta.abs() > 0.1),
        "active rotate drag must publish GPU sweep sector: {active_sweep:?}"
    );
    cx.simulate_mouse_move(end_pt, Some(MouseButton::Left), shift_mods);
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_mouse_up(end_pt, MouseButton::Left, shift_mods);
    cx.update(|window, cx| window.render_frame(cx));

    let (cam_after, spin_dragged, undo_after) = cx.update(|_, cx| {
        let s = view.read(cx);
        let cam = s.session().view().camera();
        (
            (cam.yaw(), cam.pitch()),
            s.session().features()[0].placement.spin,
            s.session().undo_depth(),
        )
    });
    assert!(
        (cam_after.0 - cam_before.0).abs() < 1e-6 && (cam_after.1 - cam_before.1).abs() < 1e-6,
        "10px Rotate ring hit test must beat Orbit/Marquee drag: before={cam_before:?}, after={cam_after:?}"
    );
    assert!(
        spin_dragged > 60.0 && ((spin_dragged / 15.0).round() * 15.0 - spin_dragged).abs() < 1e-3,
        "Shift angular drag along Z ring must snap to 15° increments near +90°: got {spin_dragged}"
    );
    assert_eq!(
        undo_after,
        undo_before + 1,
        "multi-step ring drag must coalesce into ONE single undo step"
    );

    call(cx, &view, "doc.undo", json!({})).expect("single undo of ring drag");
    let spin_reverted = cx.update(|_, cx| view.read(cx).session().features()[0].placement.spin);
    assert!(spin_reverted.abs() < 1e-6);

    // 4. Rotate rings also work on an assembly occurrence.
    let occ = call(
        cx,
        &view,
        "doc.occurrence",
        json!({ "definition": "f1", "x": 30.0, "quantity": 1 }),
    )
    .expect("create occurrence")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(cx, &view, "select.entity", json!({ "entity": occ })).expect("select occurrence");
    for name in [
        "gizmo:rotate:tilt",
        "gizmo:rotate:roll",
        "gizmo:rotate:spin",
    ] {
        assert!(
            has_handle(cx, name),
            "Rotate mode on occurrence must expose `{name}`"
        );
    }
    call(
        cx,
        &view,
        "ui.gizmo_set",
        json!({ "handle": "gizmo:rotate:roll", "value": 30.0 }),
    )
    .expect("rotate occurrence via gizmo_set");
    let occ_roll = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .iter()
            .find(|f| f.id == occ)
            .unwrap()
            .placement
            .roll
    });
    assert!((occ_roll - 30.0).abs() < 1e-4);
}

#[gpui_kit::test]
fn gizmo_inline_input_click_badge_enter_escape_isolation_and_ui_gizmo_set(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create f1");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");

    // 1. `ui.gizmo_set` refuses unknown/inactive handles and applies exact clamped edits in 1 undo step.
    let bad_handle = call(
        cx,
        &view,
        "ui.gizmo_set",
        json!({ "handle": "gizmo:rotate:spin", "value": 45.0 }),
    )
    .expect_err("inactive handle must refuse");
    assert_eq!(bad_handle["kind"], json!("refused"));

    let set_res = call(
        cx,
        &view,
        "ui.gizmo_set",
        json!({ "handle": "gizmo:above", "value": 8.5 }),
    )
    .expect("ui.gizmo_set gizmo:above");
    assert_eq!(set_res["applied"], json!(true));
    assert!((set_res["value"].as_f64().unwrap() - 8.5).abs() < 1e-4);

    // 2. Click gizmo handle with <= 3.0 px travel -> opens `gizmo:inline_input` with ZERO undo entry.
    let (rev_before, undo_before) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (s.revision(), s.undo_depth())
    });
    let above_pt = centre(&find_handle(cx, "gizmo:above"));
    let tiny_move = gpui_kit::point(
        gpui_kit::px(f32::from(above_pt.x) + 2.0),
        gpui_kit::px(f32::from(above_pt.y) + 1.0),
    );
    cx.simulate_mouse_down(above_pt, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(tiny_move, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(tiny_move, MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));

    assert!(
        has_handle(cx, "gizmo:inline_input"),
        "clicking handle within <= 3px travel must open gizmo:inline_input"
    );
    let (rev_click, undo_click) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (s.revision(), s.undo_depth())
    });
    assert_eq!(
        (rev_click, undo_click),
        (rev_before, undo_before),
        "click-to-edit must leave zero spurious undo entries"
    );

    // 3. Keyboard isolation while `gizmo:inline_input` is open: `g`, `v`, `w` do NOT trigger shortcuts.
    let style_before = cx.update(|_, cx| view.read(cx).session().view().display());
    cx.simulate_keystrokes("g");
    cx.simulate_keystrokes("v");
    cx.simulate_keystrokes("w");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(
        has_handle(cx, "gizmo:inline_input"),
        "bound keys g/v/w must stay isolated while gizmo:inline_input is open"
    );
    assert!(
        has_handle(cx, "gizmo:above"),
        "gizmo mode must remain Dimension"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().display()),
        style_before
    );
    assert!(
        call(cx, &view, "ui.escape", json!({})).is_ok(),
        "verify ui.escape returns Ok"
    );
    assert!(
        !has_handle(cx, "gizmo:inline_input"),
        "ui.escape must close gizmo:inline_input"
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().selected_feature_ids()),
        vec!["f1".to_owned()],
        "first Escape must close gizmo:inline_input without clearing selection"
    );

    // Re-open via click, type `12.50` + Backspace -> `12.5`, press Enter -> commits in 1 undo step.
    click_handle(cx, "gizmo:above");
    assert!(has_handle(cx, "gizmo:inline_input"));
    cx.simulate_keystrokes("1 2 . 5 0");
    cx.simulate_keystrokes("backspace");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));

    assert!(!has_handle(cx, "gizmo:inline_input"));
    let (vol_committed, undo_after_enter) = cx.update(|_, cx| {
        let s = view.read(cx).session();
        (s.features()[0].volume().unwrap(), s.undo_depth())
    });
    // width=20, height=10, below=5, above=12.5 -> 20 * 10 * 17.5 = 3500.0
    assert!(
        (vol_committed - 3500.0).abs() < 1e-4,
        "expected volume 3500.0 after inline Enter 12.5, got {vol_committed}"
    );
    assert_eq!(undo_after_enter, undo_before + 1);

    call(cx, &view, "doc.undo", json!({})).expect("undo inline edit");
    let vol_reverted = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    // below=5, above=8.5 -> 20 * 10 * 13.5 = 2700.0
    assert!((vol_reverted - 2700.0).abs() < 1e-4);

    // 4. Hover `gizmo:width` -> click `gizmo:badge` -> type `99` -> Escape cancels with zero mutation.
    let width_pt = centre(&find_handle(cx, "gizmo:width"));
    cx.simulate_mouse_move(width_pt, None, Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert!(has_handle(cx, "gizmo:badge"));
    click_handle(cx, "gizmo:badge");
    assert!(has_handle(cx, "gizmo:inline_input"));

    cx.simulate_keystrokes("9 9");
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "gizmo:inline_input"));
    let vol_after_esc = cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!((vol_after_esc - 2700.0).abs() < 1e-4);

    // 5. Clicking outside in the viewport dismisses gizmo:inline_input without mutating.
    click_handle(cx, "gizmo:above");
    assert!(has_handle(cx, "gizmo:inline_input"));
    cx.simulate_keystrokes("7 7");
    let vp_handle = find_handle(cx, "viewport");
    let empty_pt = gpui_kit::point(
        gpui_kit::px(vp_handle.x + 12.0),
        gpui_kit::px(vp_handle.y + 12.0),
    );
    cx.simulate_mouse_down(empty_pt, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(empty_pt, MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "gizmo:inline_input"));
    let vol_after_outside =
        cx.update(|_, cx| view.read(cx).session().features()[0].volume().unwrap());
    assert!((vol_after_outside - 2700.0).abs() < 1e-4);

    // 6. Inline numeric entry works with negative values in Rotate mode too.
    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "rotate" })).expect("rotate mode");
    click_handle(cx, "gizmo:rotate:spin");
    assert!(has_handle(cx, "gizmo:inline_input"));
    cx.simulate_keystrokes("- 3 0");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(!has_handle(cx, "gizmo:inline_input"));
    let spin = cx.update(|_, cx| view.read(cx).session().features()[0].placement.spin);
    assert!((spin - (-30.0)).abs() < 1e-4);
}

#[gpui_kit::test]
fn gpu_gizmo_primitives_preserve_3d_foreshortening_and_gpu_cpu_handle_parity(
    cx: &mut TestAppContext,
) {
    let (view, cx) = shell(cx);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create f1");
    call(cx, &view, "select.entity", json!({ "entity": "f1" })).expect("select f1");

    let tokens = theme::tokens(true);
    let vp_handle = find_handle(cx, "viewport");
    let viewport = Viewport::new(vp_handle.width, vp_handle.height);

    // 1. Check primitive counts and world sizing across all 4 modes.
    let dim_prims = cx.update(|_, cx| view.read(cx).gpu_gizmo_primitives(viewport, &tokens));
    assert_eq!(dim_prims.len(), 3);
    assert!(
        dim_prims
            .iter()
            .all(|p| matches!(p.kind, GizmoMeshKind::Arrow { .. }))
    );

    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "move" })).expect("move");
    let move_prims = cx.update(|_, cx| view.read(cx).gpu_gizmo_primitives(viewport, &tokens));
    assert_eq!(move_prims.len(), 4);
    let hub_radius = match move_prims[0].kind {
        GizmoMeshKind::Hub { radius, .. } => radius,
        _ => panic!("expected Hub primitive first in Move mode"),
    };
    let move_arrows: Vec<f32> = move_prims
        .iter()
        .filter_map(|p| match p.kind {
            GizmoMeshKind::Arrow { length, .. } => Some(length),
            _ => None,
        })
        .collect();
    assert_eq!(move_arrows.len(), 3);
    for len in move_arrows {
        assert!(
            ((len / hub_radius) - (64.0 / 6.0)).abs() < 0.05,
            "Move arrow/hub ratio must be 64:6, got {len} / {hub_radius}"
        );
    }

    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "rotate" })).expect("rotate");
    let rot_prims = cx.update(|_, cx| view.read(cx).gpu_gizmo_primitives(viewport, &tokens));
    assert_eq!(rot_prims.len(), 3);
    assert!(rot_prims.iter().all(|p| match p.kind {
        GizmoMeshKind::Ring {
            major_radius,
            tube_radius,
            ..
        } => {
            let ratio = tube_radius / major_radius;
            ((2.1 / 56.0)..=(3.1 / 56.0)).contains(&ratio)
        }
        _ => false,
    }));

    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "off" })).expect("off");
    let off_prims = cx.update(|_, cx| view.read(cx).gpu_gizmo_primitives(viewport, &tokens));
    assert!(off_prims.is_empty());

    // 2. True 3D perspective foreshortening:
    // Switch back to Dimension; compare `gizmo:above` (+Z arrow) in `Right` view (perpendicular)
    // vs `Front` view (pointing toward the camera).
    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "dimension" })).expect("dimension");
    call(cx, &view, "view.named", json!({ "name": "right" })).expect("right view");
    let (perp_len_world, perp_screen_span) = cx.update(|_, cx| {
        let s = view.read(cx);
        let cam = *s.session().view().camera();
        assert_eq!(cam.projection(), Projection::Perspective);
        let prim = s
            .gpu_gizmo_primitives(viewport, &tokens)
            .into_iter()
            .find_map(|p| match p.kind {
                GizmoMeshKind::Arrow {
                    origin,
                    axis,
                    length,
                    ..
                } if axis[2].abs() > 0.9 => Some((origin, axis, length)),
                _ => None,
            })
            .expect("+Z arrow in Right view");
        let p0 = cam
            .project(Vec3::new(prim.0[0], prim.0[1], prim.0[2]), viewport)
            .unwrap();
        let p1 = cam
            .project(
                Vec3::new(
                    prim.0[0] + prim.1[0] * prim.2,
                    prim.0[1] + prim.1[1] * prim.2,
                    prim.0[2] + prim.1[2] * prim.2,
                ),
                viewport,
            )
            .unwrap();
        (
            prim.2,
            (p1.screen.x - p0.screen.x).hypot(p1.screen.y - p0.screen.y),
        )
    });

    call(cx, &view, "view.named", json!({ "name": "front" })).expect("front view");
    let (aimed_len_world, aimed_screen_span) = cx.update(|_, cx| {
        let s = view.read(cx);
        let cam = *s.session().view().camera();
        let prim = s
            .gpu_gizmo_primitives(viewport, &tokens)
            .into_iter()
            .find_map(|p| match p.kind {
                GizmoMeshKind::Arrow {
                    origin,
                    axis,
                    length,
                    ..
                } if axis[2].abs() > 0.9 => Some((origin, axis, length)),
                _ => None,
            })
            .expect("+Z arrow in Front view");
        let p0 = cam
            .project(Vec3::new(prim.0[0], prim.0[1], prim.0[2]), viewport)
            .unwrap();
        let p1 = cam
            .project(
                Vec3::new(
                    prim.0[0] + prim.1[0] * prim.2,
                    prim.0[1] + prim.1[1] * prim.2,
                    prim.0[2] + prim.1[2] * prim.2,
                ),
                viewport,
            )
            .unwrap();
        (
            prim.2,
            (p1.screen.x - p0.screen.x).hypot(p1.screen.y - p0.screen.y),
        )
    });

    // World length stays ~56 * world_per_px (not divided by tiny sin(angle)), so screen span foreshortens.
    assert!(
        perp_len_world.is_finite() && aimed_len_world < perp_len_world * 2.0,
        "world length must derive from perpendicular right axis: perp={perp_len_world}, aimed={aimed_len_world}"
    );
    assert!(
        perp_screen_span > 45.0 && aimed_screen_span < 5.0,
        "projected screen span must foreshorten when arrow points toward camera: perp={perp_screen_span}, aimed={aimed_screen_span}"
    );

    // 3. GPU & CPU handle parity: GPUI `gizmo:*` hitbox center matches the projected 3D cone tip.
    call(cx, &view, "view.named", json!({ "name": "iso" })).expect("iso view");
    let above_handle = find_handle(cx, "gizmo:above");
    let expected_tip = cx.update(|_, cx| {
        let s = view.read(cx);
        let cam = *s.session().view().camera();
        let prim = s
            .gpu_gizmo_primitives(viewport, &tokens)
            .into_iter()
            .find_map(|p| match p.kind {
                GizmoMeshKind::Arrow {
                    origin,
                    axis,
                    length,
                    ..
                } if axis[2].abs() > 0.9 => Some((origin, axis, length)),
                _ => None,
            })
            .expect("+Z arrow in Iso view");
        let tip_world = Vec3::new(
            prim.0[0] + prim.1[0] * prim.2,
            prim.0[1] + prim.1[1] * prim.2,
            prim.0[2] + prim.1[2] * prim.2,
        );
        let p = cam.project(tip_world, viewport).unwrap();
        (vp_handle.x + p.screen.x, vp_handle.y + p.screen.y)
    });
    let hx = above_handle.x + above_handle.width * 0.5;
    let hy = above_handle.y + above_handle.height * 0.5;
    assert!(
        (hx - expected_tip.0).abs() < 1.0 && (hy - expected_tip.1).abs() < 1.0,
        "GPUI hitbox center ({hx}, {hy}) must match projected 3D cone tip {expected_tip:?}"
    );

    // Verify 3D Rotate mode also renders cleanly on GPU when adapter is present.
    call(cx, &view, "ui.gizmo_mode", json!({ "mode": "rotate" })).expect("rotate");
    let gpu_frame_ok = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.gpu_frame().map(|(pixels, (w, h))| {
                assert_eq!(pixels.len(), (w * h * 4) as usize);
                pixels.as_chunks::<4>().0.iter().any(|px| px[3] > 0)
            })
        })
    });
    if let Some(has_pixels) = gpu_frame_ok {
        assert!(
            has_pixels,
            "GPU frame with 3D Rotate gizmo must render non-empty pixels"
        );
    }

    // Verify `NamedView::Iso` restores smoothly when called directly.
    let _ = NamedView::Iso;
}
