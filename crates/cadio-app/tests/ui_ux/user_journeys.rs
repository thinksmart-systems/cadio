//! End-to-end interactive user journeys for the Cadio desktop shell:
//! (a) First launch -> Start Surface -> Build a body / New part -> modeling features -> tree & solid state
//! (b) Crash recovery & recent files -> Recover / Discard / recent row / safe refusal for invalid path
//! (c) Sketch workflow -> enter Sketch -> create entities/constraints/dimensions -> confirm/exit -> 3D extrude
//! (d) 3D modeling + Inspect + Undo/Redo consistency
//! (e) Export & Drawing mode switch -> STEP / 3MF / PDF / SVG / DXF valid outputs
//! (f) Multi-resolution (`1280x720`, `2560x1440`) x Dark/Light layout invariant matrix

use std::path::PathBuf;

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_app::session::program;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};
use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cadio-journeys-{prefix}-{}-{nanos}",
            std::process::id()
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
    app_cx: &mut TestAppContext,
    width: f32,
    height: f32,
    dark: bool,
    recovery: bool,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = app_cx.open_window(size(px(width), px(height)), |window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::with_dark_and_recovery(dark, recovery, window, cx);
        shell.set_frame_pump(false);
        shell.report_scale(1.0);
        shell
    });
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

fn snapshot(visual: &mut VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    snapshot(visual)
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    snapshot(visual).iter().any(|h| h.name == name)
}

fn centre(h: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    point(px(h.x + h.width * 0.5), px(h.y + h.height * 0.5))
}

fn click_at(visual: &mut VisualTestContext, pt: gpui_kit::Point<gpui_kit::Pixels>) {
    let mods = Modifiers::default();
    visual.simulate_mouse_down(pt, MouseButton::Left, mods);
    visual.simulate_mouse_up(pt, MouseButton::Left, mods);
    frame(visual);
}

fn click_handle(visual: &mut VisualTestContext, name: &str) {
    let target = find_handle(visual, name);
    click_at(visual, centre(&target));
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    const EPS: f32 = 0.5;
    a.x + EPS < b.x + b.width
        && b.x + EPS < a.x + a.width
        && a.y + EPS < b.y + b.height
        && b.y + EPS < a.y + a.height
}

fn assert_layout_invariants(visual: &mut VisualTestContext, win_w: f32, win_h: f32, label: &str) {
    let all = snapshot(visual);
    let mut visible_controls: Vec<&HandleInfo> = Vec::new();
    for h in &all {
        assert!(
            h.x.is_finite() && h.y.is_finite() && h.width.is_finite() && h.height.is_finite(),
            "[{label}] non-finite handle `{}`: {h:?}",
            h.name
        );
        assert!(
            h.width > 0.0 && h.height > 0.0,
            "[{label}] collapsed/zero-sized handle `{}`: {h:?}",
            h.name
        );
        // Controls with labels must not collapse below readable dimensions.
        if h.name.starts_with("appbar:")
            || h.name.starts_with("ribbon:tab:")
            || h.name.starts_with("toolbar:")
            || h.name.starts_with("status:")
            || h.name.starts_with("compass:")
            || h.name.starts_with("nav:")
        {
            assert!(
                h.width >= 10.0 && h.height >= 12.0,
                "[{label}] collapsed control `{}`: {h:?}",
                h.name
            );
        }
        // Zero out-of-bounds clipping for non-scrolled top-level chrome, docks, ribbon, status & HUDs.
        let inside_scroll_body = h.name.starts_with("inspector:provenance")
            || h.name.starts_with("inspector:recognized")
            || h.name.starts_with("inspector:config")
            || h.name.starts_with("inspector:mate")
            || h.name.starts_with("inspector:param")
            || h.name.starts_with("inspector:heal")
            || h.name.starts_with("inspector:var")
            || h.name.starts_with("inspector:lock")
            || h.name.starts_with("param:")
            || h.name.starts_with("outcome:")
            || h.name.starts_with("report:selected")
            || h.name.starts_with("report:claims")
            || h.name.starts_with("report:refusal")
            || h.name.starts_with("tree:feature:")
            || h.name.starts_with("tree:detail:")
            || h.name.starts_with("tree:vis:")
            || h.name.starts_with("tree:mate:")
            || h.name.starts_with("source:line:")
            || h.name.starts_with("source:rust:line:");
        if !inside_scroll_body {
            assert!(
                h.x >= -0.5
                    && h.y >= -0.5
                    && h.x + h.width <= win_w + 0.5
                    && h.y + h.height <= win_h + 0.5,
                "[{label}] out-of-bounds handle `{}` in {win_w}x{win_h}: {h:?}",
                h.name
            );
        }
        visible_controls.push(h);
    }

    // Disjoint docks and center pane.
    let browser = find_handle(visual, "card:browser");
    let properties = find_handle(visual, "panel:properties");
    let center = all
        .iter()
        .find(|h| h.name == "viewport" || h.name == "sketch:add" || h.name == "drawing:view")
        .expect("center pane");
    assert!(
        !boxes_overlap(&browser, center),
        "[{label}] browser overlaps center"
    );
    assert!(
        !boxes_overlap(center, &properties),
        "[{label}] center overlaps properties"
    );
    assert!(
        !boxes_overlap(&browser, &properties),
        "[{label}] browser overlaps properties"
    );

    // Non-overlapping App Bar items.
    let appbar: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| h.name.starts_with("appbar:"))
        .collect();
    for (i, a) in appbar.iter().enumerate() {
        for b in appbar.iter().skip(i + 1) {
            assert!(
                !boxes_overlap(a, b),
                "[{label}] overlapping appbar items `{}` and `{}`",
                a.name,
                b.name
            );
        }
    }

    // Non-overlapping Ribbon toolbar items & tabs.
    let ribbon_tabs: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| h.name.starts_with("ribbon:tab:"))
        .collect();
    for (i, a) in ribbon_tabs.iter().enumerate() {
        for b in ribbon_tabs.iter().skip(i + 1) {
            assert!(
                !boxes_overlap(a, b),
                "[{label}] overlapping ribbon tabs `{}` and `{}`",
                a.name,
                b.name
            );
        }
    }
    let toolbar: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| h.name.starts_with("toolbar:"))
        .collect();
    for (i, a) in toolbar.iter().enumerate() {
        for b in toolbar.iter().skip(i + 1) {
            assert!(
                !boxes_overlap(a, b),
                "[{label}] overlapping toolbar items `{}` and `{}`",
                a.name,
                b.name
            );
        }
    }

    // Non-overlapping Status Bar items.
    let status: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| h.name.starts_with("status:"))
        .collect();
    for (i, a) in status.iter().enumerate() {
        for b in status.iter().skip(i + 1) {
            assert!(
                !boxes_overlap(a, b),
                "[{label}] overlapping status items `{}` and `{}`",
                a.name,
                b.name
            );
        }
    }

    // Non-overlapping visible Viewport HUD overlays.
    let hud_names = [
        "viewport:compass",
        "viewport:nav",
        "sketch:bar",
        "section:bar",
        "measure:bar",
        "explode:bar",
        "task:banner",
    ];
    let huds: Vec<&HandleInfo> = all
        .iter()
        .filter(|h| hud_names.contains(&h.name.as_str()))
        .collect();
    for (i, a) in huds.iter().enumerate() {
        for b in huds.iter().skip(i + 1) {
            assert!(
                !boxes_overlap(a, b),
                "[{label}] overlapping HUD `{}` and `{}`: {a:?} vs {b:?}",
                a.name,
                b.name
            );
        }
    }
}

#[gpui_kit::test]
fn journey_a_first_launch_and_modeling(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);

    // 1. First launch shows Start Surface on empty document.
    assert!(has_handle(&mut visual, "start"));
    assert!(has_handle(&mut visual, "start:new"));
    assert!(has_handle(&mut visual, "start:build"));
    assert!(has_handle(&mut visual, "start:open"));

    // Click `New part` keeps clean empty start state.
    click_handle(&mut visual, "start:new");
    assert!(has_handle(&mut visual, "start"));

    // 2. Click `Build a body` -> pending draft opens -> Commit first body.
    click_handle(&mut visual, "start:build");
    assert!(has_handle(&mut visual, "panel:commit"));
    click_handle(&mut visual, "panel:commit");
    assert!(!has_handle(&mut visual, "start"));
    assert!(has_handle(&mut visual, "tree:feature:f1"));
    assert!(has_handle(&mut visual, "history:f1"));

    // 3. Add a cylinder from Ribbon -> verify feature tree & solid metrics.
    click_handle(&mut visual, "toolbar:doc.create_cylinder");
    assert!(has_handle(&mut visual, "tree:feature:f2"));
    assert!(has_handle(&mut visual, "history:f2"));

    let report = call(&mut visual, &handle, "observe.report", json!({})).expect("report");
    assert_eq!(report["bodies"], json!(2));
    assert!(report["volume"].as_f64().unwrap_or(0.0) > 0.0);
    assert_eq!(report["source"], json!("kernel"));
}

#[gpui_kit::test]
fn journey_b_crash_recovery_and_recent_files(app_cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("journey_b");
    program::with_data_dir(&tmp.0, || {
        let valid_recent = tmp.path("bracket_recent.cadio");

        // Seed a saved recent file and an autosave file.
        {
            let (seed_h, mut seed_v) = open_window(app_cx, 1280.0, 720.0, true, false);
            call(&mut seed_v, &seed_h, "doc.create_body", json!({})).expect("box");
            call(
                &mut seed_v,
                &seed_h,
                "doc.save",
                json!({ "path": valid_recent.display().to_string() }),
            )
            .expect("save valid");
            call(&mut seed_v, &seed_h, "doc.new", json!({ "discard": true })).expect("new");
            call(&mut seed_v, &seed_h, "doc.create_cylinder", json!({})).expect("cyl");
            seed_h
                .update(&mut seed_v, |s, _, _| {
                    program::autosave(s.session()).expect("autosave")
                })
                .unwrap();
        }

        // 1. Recover autosave via real click on `recovery:recover`.
        let (h1, mut v1) = open_window(app_cx, 1280.0, 720.0, true, true);
        assert!(has_handle(&mut v1, "recovery:recover"));
        click_handle(&mut v1, "recovery:recover");
        assert_eq!(
            h1.update(&mut v1, |s, _, _| s.session().features().len())
                .unwrap(),
            1
        );
        assert!(!has_handle(&mut v1, "recovery:recover"));

        // 2. Re-seed autosave, relaunch, discard via `recovery:discard`, then click recent row.
        h1.update(&mut v1, |s, _, _| {
            program::autosave(s.session()).expect("autosave 2")
        })
        .unwrap();
        let (h2, mut v2) = open_window(app_cx, 1280.0, 720.0, true, true);
        click_handle(&mut v2, "recovery:discard");
        assert!(!std::path::Path::new(&program::autosave_path()).exists());
        assert!(!has_handle(&mut v2, "recovery:discard"));

        // Click the valid recent entry (`start:recent:0`) -> loads cleanly.
        click_handle(&mut v2, "start:recent:0");
        assert_eq!(
            h2.update(&mut v2, |s, _, _| s.session().path().map(str::to_owned))
                .unwrap()
                .as_deref(),
            Some(valid_recent.to_string_lossy().as_ref())
        );
        assert_eq!(
            h2.update(&mut v2, |s, _, _| s.session().features().len())
                .unwrap(),
            1
        );

        // 3. Open a fresh Start window while recent entry is visible, delete file on disk, then click -> safe refusal.
        let (h3, mut v3) = open_window(app_cx, 1280.0, 720.0, true, true);
        assert!(has_handle(&mut v3, "start:recent:0"));
        std::fs::remove_file(&valid_recent).expect("remove recent file");
        click_handle(&mut v3, "start:recent:0");
        assert!(
            has_handle(&mut v3, "start:refusal"),
            "missing recent path must display start:refusal safely"
        );
        assert!(
            h3.update(&mut v3, |s, _, _| s.session().features().is_empty())
                .unwrap()
        );

        // 4. Invalid explicit path in picker -> safe refusal with `picker:refusal`.
        let invalid_path = tmp.path("does_not_exist.cadio");
        call(
            &mut v3,
            &h3,
            "ui.picker_query",
            json!({ "query": invalid_path.display().to_string() }),
        )
        .expect("picker query");
        let focus = h3.update(&mut v3, |s, _, _| s.focus_handle()).unwrap();
        v3.update(|window, cx| window.focus(&focus, cx));
        v3.simulate_keystrokes("enter");
        frame(&mut v3);
        assert!(has_handle(&mut v3, "picker"));
        assert!(has_handle(&mut v3, "picker:refusal"));
        call(&mut v3, &h3, "ui.escape", json!({})).expect("close picker");
    });
}

#[gpui_kit::test]
fn journey_c_sketch_create_constrain_and_extrude(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);

    // Enter sketch from Ribbon.
    click_handle(&mut visual, "toolbar:sketch.begin");
    assert!(has_handle(&mut visual, "ribbon:tab:Sketch"));
    assert!(has_handle(&mut visual, "sketch:bar"));
    click_handle(&mut visual, "sketch:plane:xy");

    // Click 4 points inside the centered region of `sketch:add` (well clear of `sketch:bar`).
    let canvas = find_handle(&mut visual, "sketch:add");
    let cx0 = canvas.x + canvas.width * 0.5;
    let cy0 = canvas.y + canvas.height * 0.5;
    for [dx, dy] in [[0.0_f32, 0.0], [80.0, 0.0], [80.0, -60.0], [0.0, -60.0]] {
        click_at(&mut visual, point(px(cx0 + dx), px(cy0 + dy)));
    }
    assert!(
        handle
            .update(&mut visual, |s, _, _| s.sketch_plane().is_some())
            .unwrap(),
        "sketch must remain open before constraints and extrude"
    );

    // Apply constraints via UI controls.
    click_handle(&mut visual, "sketch:constrain:fixed");
    call(
        &mut visual,
        &handle,
        "sketch.select_segment",
        json!({ "segment": 0 }),
    )
    .expect("sel seg 0");
    click_handle(&mut visual, "sketch:constrain:h");
    click_handle(&mut visual, "sketch:constrain:dist");
    assert!(
        handle
            .update(&mut visual, |s, _, _| s.sketch_constraints_count() >= 3)
            .unwrap()
    );
    assert!(has_handle(&mut visual, "sketch:constraint:0"));
    click_handle(&mut visual, "toolbar:sketch.close");

    assert!(!has_handle(&mut visual, "ribbon:tab:Sketch"));
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        1,
        "extruding closed sketch must create 3D body f1"
    );
    let report = call(&mut visual, &handle, "observe.report", json!({})).expect("report");
    assert!(report["volume"].as_f64().unwrap_or(0.0) > 0.0);
}

#[gpui_kit::test]
fn journey_d_3d_modeling_inspect_and_undo_redo(app_cx: &mut TestAppContext) {
    let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);

    // Create box `f1` & fillet via real clicks (`doc.fillet` mutates `f1` in-place with undo checkpoint).
    click_handle(&mut visual, "toolbar:doc.create_body");
    let initial_vol =
        call(&mut visual, &handle, "observe.report", json!({})).expect("r0")["volume"]
            .as_f64()
            .unwrap();
    click_handle(&mut visual, "tree:feature:f1");
    click_handle(&mut visual, "toolbar:doc.fillet");
    assert!(has_handle(&mut visual, "task:commit"));
    click_handle(&mut visual, "task:commit");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        1
    );
    assert!(
        handle
            .update(&mut visual, |s, _, _| s.session().features()[0]
                .fillet
                .is_some())
            .unwrap(),
        "fillet must modify f1"
    );
    let after_fillet_vol =
        call(&mut visual, &handle, "observe.report", json!({})).expect("r1")["volume"]
            .as_f64()
            .unwrap();
    assert!(after_fillet_vol < initial_vol);

    // Add cylinder `f2` and box `f3`, then chamfer edge 0 of `f3` via `ui.begin_chamfer`.
    click_handle(&mut visual, "toolbar:doc.create_cylinder");
    click_handle(&mut visual, "toolbar:doc.create_body");
    let pre_chamfer_vol =
        call(&mut visual, &handle, "observe.report", json!({})).expect("r_pre")["volume"]
            .as_f64()
            .unwrap();
    click_handle(&mut visual, "tree:feature:f3");
    click_handle(&mut visual, "toolbar:ui.begin_chamfer");
    call(
        &mut visual,
        &handle,
        "ui.begin_chamfer",
        json!({ "id": "f3", "edges": [0], "distance": 0.5 }),
    )
    .expect("seed chamfer edge");
    assert!(has_handle(&mut visual, "task:chamfer:confirm"));
    click_handle(&mut visual, "task:chamfer:confirm");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        3
    );
    let after_chamfer_vol =
        call(&mut visual, &handle, "observe.report", json!({})).expect("r2")["volume"]
            .as_f64()
            .unwrap();
    assert!(after_chamfer_vol < pre_chamfer_vol);

    // Switch to Inspect tab & open Measure tool.
    click_handle(&mut visual, "ribbon:tab:Inspect");
    click_handle(&mut visual, "toolbar:ui.toggle_measure");
    assert!(has_handle(&mut visual, "measure:bar"));
    assert!(has_handle(&mut visual, "measure:value"));
    click_handle(&mut visual, "measure:close");
    assert!(!has_handle(&mut visual, "measure:bar"));

    // Undo chamfer -> verify volume matches pre-chamfer; Undo `f3` & `f2` -> matches post-fillet.
    click_handle(&mut visual, "appbar:undo");
    let undone_chamfer_vol = call(&mut visual, &handle, "observe.report", json!({}))
        .expect("r_uch")["volume"]
        .as_f64()
        .unwrap();
    assert!((undone_chamfer_vol - pre_chamfer_vol).abs() < 1e-3);

    click_handle(&mut visual, "appbar:undo");
    click_handle(&mut visual, "appbar:undo");
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        1
    );
    let undone_fillet_state_vol = call(&mut visual, &handle, "observe.report", json!({}))
        .expect("r3")["volume"]
        .as_f64()
        .unwrap();
    assert!((undone_fillet_state_vol - after_fillet_vol).abs() < 1e-3);

    // Undo fillet -> restores initial unfilleted box volume.
    click_handle(&mut visual, "appbar:undo");
    assert!(
        handle
            .update(&mut visual, |s, _, _| s.session().features()[0]
                .fillet
                .is_none())
            .unwrap()
    );
    let undone_initial_vol = call(&mut visual, &handle, "observe.report", json!({}))
        .expect("r_init")["volume"]
        .as_f64()
        .unwrap();
    assert!((undone_initial_vol - initial_vol).abs() < 1e-3);

    // Redo all 4 steps -> restores 3 features and post-chamfer volume.
    for _ in 0..4 {
        click_handle(&mut visual, "appbar:redo");
    }
    assert_eq!(
        handle
            .update(&mut visual, |s, _, _| s.session().features().len())
            .unwrap(),
        3
    );
    let redone_vol = call(&mut visual, &handle, "observe.report", json!({})).expect("r4")["volume"]
        .as_f64()
        .unwrap();
    assert!((redone_vol - after_chamfer_vol).abs() < 1e-3);
}

#[gpui_kit::test]
fn journey_e_export_and_drawing_mode(app_cx: &mut TestAppContext) {
    let tmp = TempDirGuard::new("journey_e");
    let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);

    // Build body with hole and save document.
    click_handle(&mut visual, "toolbar:doc.create_body");
    click_handle(&mut visual, "tree:feature:f1");
    click_handle(&mut visual, "toolbar:doc.cut_hole");
    let doc_path = tmp.path("drawing_export.cadio");
    call(
        &mut visual,
        &handle,
        "doc.save",
        json!({ "path": doc_path.display().to_string() }),
    )
    .expect("save doc");

    // Export STEP & 3MF via Export popover.
    click_handle(&mut visual, "appbar:export");
    click_handle(&mut visual, "toolbar:doc.export_step");
    let step_path = doc_path.with_extension("step");
    let step_text = std::fs::read_to_string(&step_path).expect("read STEP");
    assert!(step_text.contains("ISO-10303-21"));

    click_handle(&mut visual, "appbar:export");
    click_handle(&mut visual, "toolbar:doc.export_3mf");
    let threemf_path = doc_path.with_extension("3mf");
    let threemf_bytes = std::fs::read(&threemf_path).expect("read 3MF");
    assert!(threemf_bytes.starts_with(b"PK"));

    // Switch to View -> Drawing mode.
    click_handle(&mut visual, "ribbon:tab:View");
    click_handle(&mut visual, "toolbar:ui.drawing_view");
    assert!(has_handle(&mut visual, "ribbon:tab:Drawing"));
    assert!(has_handle(&mut visual, "drawing:view"));
    assert!(has_handle(&mut visual, "drawing:toolbar"));
    assert!(has_handle(&mut visual, "drawing:canvas"));

    // Toggle section, zoom, export PDF + SVG + DXF, then close Drawing.
    click_handle(&mut visual, "drawing:toggle_section");
    click_handle(&mut visual, "drawing:zoom_in");
    click_handle(&mut visual, "drawing:zoom_fit");
    click_handle(&mut visual, "drawing:export_pdf");
    click_handle(&mut visual, "drawing:export_svg");
    click_handle(&mut visual, "drawing:export_dxf");

    let pdf_bytes = std::fs::read(doc_path.with_extension("pdf")).expect("read PDF");
    assert!(pdf_bytes.starts_with(b"%PDF-1.4"));
    let svg_text = std::fs::read_to_string(doc_path.with_extension("svg")).expect("read SVG");
    assert!(svg_text.contains("<svg"));
    let dxf_text = std::fs::read_to_string(doc_path.with_extension("dxf")).expect("read DXF");
    assert!(dxf_text.contains("SECTION"));

    click_handle(&mut visual, "drawing:close");
    assert!(!has_handle(&mut visual, "ribbon:tab:Drawing"));
    assert!(has_handle(&mut visual, "ribbon:section:Orient"));
}

#[gpui_kit::test]
fn journey_f_multi_resolution_theme_layout_matrix(app_cx: &mut TestAppContext) {
    for (win_w, win_h, res_name) in [
        (1280.0_f32, 720.0_f32, "1280x720"),
        (2560.0, 1440.0, "2560x1440"),
    ] {
        for dark in [true, false] {
            let theme_name = if dark { "dark" } else { "light" };
            let tag = format!("{res_name}-{theme_name}");
            let (handle, mut visual) = open_window(app_cx, win_w, win_h, dark, false);

            // State 1: Empty launch / Start Surface.
            assert_layout_invariants(&mut visual, win_w, win_h, &format!("{tag}-start"));

            // State 2: Populated model across Model, View, Inspect tabs.
            call(&mut visual, &handle, "doc.create_body", json!({})).expect("f1");
            call(
                &mut visual,
                &handle,
                "select.entity",
                json!({ "entity": "f1" }),
            )
            .expect("select f1");
            for tab in ["Model", "View", "Inspect"] {
                call(&mut visual, &handle, "ui.tab", json!({ "tab": tab })).expect("tab");
                assert_layout_invariants(&mut visual, win_w, win_h, &format!("{tag}-{tab}"));
            }

            // State 3: Active HUD stack + Task banner.
            call(
                &mut visual,
                &handle,
                "view.section",
                json!({ "enabled": true, "axis": "z", "offset": 0.0 }),
            )
            .expect("section");
            call(
                &mut visual,
                &handle,
                "ui.toggle_measure",
                json!({ "open": true }),
            )
            .expect("measure");
            call(
                &mut visual,
                &handle,
                "ui.task",
                json!({ "command": "doc.fillet" }),
            )
            .expect("fillet task");
            assert_layout_invariants(&mut visual, win_w, win_h, &format!("{tag}-hud-task"));
            call(&mut visual, &handle, "ui.task_cancel", json!({})).expect("cancel task");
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

            // State 4: Active Sketch mode.
            call(
                &mut visual,
                &handle,
                "sketch.begin",
                json!({ "plane": "xy" }),
            )
            .expect("begin sketch");
            assert_layout_invariants(&mut visual, win_w, win_h, &format!("{tag}-sketch"));
            call(&mut visual, &handle, "sketch.cancel", json!({})).expect("cancel sketch");
        }
    }
}
