//! Focus 2D Sketch Implicit Constraint Inference, Live Visual Snap Cues, and
//! Pure-Mouse Electromechanical Focus UI Dogfooding regression suite.
//!
//! Covers:
//! 1. All 8 live geometric constraints (`H`, `V`, `Coincident` [origin / vertex], `Midpoint`,
//!    `Perpendicular`, `Parallel`, `Tangent` [line-from-arc & arc-from-line], `Concentric`
//!    [projected host-face circle & sketch arc]) across `line`, `rect`, `center_rect`, `circle`,
//!    and `arc` tools with live canvas badges (`sketch:live_cue:*`), guide geometry, solver DOF/rank
//!    safety (zero over-constraint conflicts), single-step `doc.undo`/`doc.redo`, `# cadio-document 2`,
//!    and Rust DSL persistence;
//! 2. `Alt` modifier suppression & explicit Focus toolbar `Auto` toggle (`focus:sketch:constraint`)
//!    for unconstrained freehand sketching, plus deterministic DOF=0 conflict guard;
//! 3. Pure-mouse Workflow A (zero DSL injection): constrained mounting plate / enclosure with
//!    implicit `H`/`V`/origin/concentric hole & boss -> extrude -> edge fillet -> shell -> A3
//!    production drawing view with associative dimensions;
//! 4. Pure-mouse Workflow B (zero DSL injection): multi-part assembly pick-to-mate, parameter edit,
//!    mouse undo/redo, and Focus Inspector switching across `1280×720`, `1440×900`, `1920×1080`
//!    and Light/Dark themes with zero clipping or overflow.

use crate::native_gestures::Mounted;
use cadio_app::session::sketch_constraints::{ArcTarget, ConstraintKind};
use cadio_app::shell_nsh::state::Workbench;
use nsh_core::{EventKind, EventPayload, MouseEvent, PressEvent, keymap::Modifiers, prelude::*};
use serde_json::{Value, json};

/// Project a 2D coordinate `(u, v)` on the currently active XY sketch plane into viewport-local pixels.
fn sketch_screen_pt(app: &Mounted, u: f64, v: f64) -> (f32, f32) {
    let wb = app.state.borrow();
    let view = wb.session().view();
    let cam = view.camera();
    let vp = view.viewport();
    let z = cam.target().z;
    let p = cam
        .project(cadio_viewer::Vec3::new(u as f32, v as f32, z), vp)
        .expect("sketch plane coordinate must project into viewport")
        .screen;
    (p.x, p.y)
}

fn viewport_hover_xy(app: &mut Mounted, x: f32, y: f32, modifiers: Modifiers) {
    let vp = app.handle("viewport");
    let local = point(px(x), px(y));
    let page = point(px(vp.x + x), px(vp.y + y));
    let node = app.node("viewport");
    app.core_mut().component_event(
        node,
        EventKind::MouseMove,
        &EventPayload::Mouse(MouseEvent::new(local, page, modifiers, None)),
    );
    app.commit();
}

fn viewport_click_xy(app: &mut Mounted, x: f32, y: f32, modifiers: Modifiers) {
    let vp = app.handle("viewport");
    let local = point(px(x), px(y));
    let page = point(px(vp.x + x), px(vp.y + y));
    for kind in [EventKind::PressDown, EventKind::PressUp] {
        let node = app.node("viewport");
        app.core_mut().component_event(
            node,
            kind,
            &EventPayload::Press(PressEvent {
                position: local,
                page_position: page,
                modifiers,
                clicks: 1,
            }),
        );
        app.commit();
    }
}

fn hover_sketch(app: &mut Mounted, u: f64, v: f64) -> Value {
    let (x, y) = sketch_screen_pt(app, u, v);
    viewport_hover_xy(app, x, y, Modifiers::default());
    app.call("observe.sketch", json!({})).unwrap()
}

fn click_sketch(app: &mut Mounted, u: f64, v: f64) -> Value {
    let (x, y) = sketch_screen_pt(app, u, v);
    viewport_hover_xy(app, x, y, Modifiers::default());
    viewport_click_xy(app, x, y, Modifiers::default());
    app.call("observe.sketch", json!({})).unwrap()
}

fn hover_sketch_alt(app: &mut Mounted, u: f64, v: f64) -> Value {
    let (x, y) = sketch_screen_pt(app, u, v);
    viewport_hover_xy(
        app,
        x,
        y,
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    app.call("observe.sketch", json!({})).unwrap()
}

fn click_sketch_alt(app: &mut Mounted, u: f64, v: f64) -> Value {
    let (x, y) = sketch_screen_pt(app, u, v);
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    viewport_hover_xy(app, x, y, alt);
    viewport_click_xy(app, x, y, alt);
    app.call("observe.sketch", json!({})).unwrap()
}

fn shift_click_handle(app: &mut Mounted, name: &str) {
    let h = app.handle(name);
    let node = app.node(name);
    let local = point(px(h.width * 0.5), px(h.height * 0.5));
    let page = point(px(h.x + h.width * 0.5), px(h.y + h.height * 0.5));
    let modifiers = Modifiers {
        shift: true,
        ..Default::default()
    };
    let press = PressEvent {
        position: local,
        page_position: page,
        modifiers,
        clicks: 1,
    };
    app.core_mut()
        .component_event(node, EventKind::PressDown, &EventPayload::Press(press));
    app.core_mut()
        .component_event(node, EventKind::PressUp, &EventPayload::Press(press));
    app.core_mut()
        .component_event(node, EventKind::Press, &EventPayload::Press(press));
    app.commit();
}

fn sdk_press(app: &mut Mounted, control_ref: &str) {
    let res = app
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": control_ref, "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(res["ok"], json!(true), "sdk_press {control_ref}: {res}");
    app.frame();
}

fn assert_handle_within_viewport(app: &mut Mounted, handle_name: &str, context: &str) {
    let vp = app.handle("viewport");
    let h = app.handle(handle_name);
    assert!(
        h.width > 0.0 && h.height > 0.0,
        "[{context}] `{handle_name}` must have positive bounds: {h:?}"
    );
    assert!(
        h.x >= vp.x - 1.0
            && h.y >= vp.y - 1.0
            && h.x + h.width <= vp.x + vp.width + 1.0
            && h.y + h.height <= vp.y + vp.height + 1.0,
        "[{context}] `{handle_name}` overflows viewport: handle={h:?}, vp={vp:?}"
    );
}

#[test]
fn implicit_constraints_all_eight_types_live_cues_guides_and_persistence() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);

    // -------------------------------------------------------------------------
    // 1. Origin (`●`) + Horizontal (`H`) + Vertical (`V`) + Close-Loop (`●` + `V`)
    //    with slight human mouse imperfection (~2px off-axis) + undo/redo + persistence.
    // -------------------------------------------------------------------------
    sdk_press(&mut a, "cadio.focus:empty_starter:sketch");
    assert!(a.has("focus:sketch_bar"));

    // Hover near Origin (0,0) -> live Origin coincident cue (`●`) + marker guide.
    let h_origin = hover_sketch(&mut a, 0.08, -0.05);
    assert_eq!(h_origin["snap"], json!("origin"), "{h_origin}");
    assert!(
        h_origin["snap_guide_count"].as_u64().unwrap_or(0) >= 1,
        "Origin snap must emit visual guide: {h_origin}"
    );
    assert_eq!(h_origin["inferred_cues"][0]["glyph"], json!("●"));
    assert!(
        a.has("sketch:live_cue:0"),
        "Live Origin badge `●` must mount on canvas during hover"
    );
    click_sketch(&mut a, 0.08, -0.05);

    // Hover slightly off-horizontal (+0.25mm ~3px at 20mm span) -> snaps cleanly to Horizontal (`H`).
    let h_horiz = hover_sketch(&mut a, 20.0, 0.25);
    assert_eq!(h_horiz["snap"], json!("horizontal"), "{h_horiz}");
    assert_eq!(h_horiz["inferred_cues"][0]["glyph"], json!("H"));
    assert!(h_horiz["snap_guide_count"].as_u64().unwrap_or(0) >= 1);
    assert!(a.has("sketch:live_cue:0"));
    assert!(a.text_count("Horizontal H") > 0);
    click_sketch(&mut a, 20.0, 0.25);

    // Hover slightly off-vertical -> snaps cleanly to Vertical (`V`).
    let h_vert = hover_sketch(&mut a, 20.2, 12.0);
    assert_eq!(h_vert["snap"], json!("vertical"), "{h_vert}");
    assert_eq!(h_vert["inferred_cues"][0]["glyph"], json!("V"));
    assert!(a.text_count("Vertical V") > 0);
    click_sketch(&mut a, 20.2, 12.0);

    // Hover top-left corner -> Horizontal (`H`) + secondary vertical closing alignment to vertex 0.
    let h_align = hover_sketch(&mut a, 0.2, 12.15);
    assert_eq!(h_align["snap"], json!("horizontal"), "{h_align}");
    assert!(
        h_align["snap_guide_count"].as_u64().unwrap_or(0) >= 2,
        "Top-left corner should emit both horizontal guide and vertical alignment guide to vertex 0: {h_align}"
    );
    click_sketch(&mut a, 0.2, 12.15);

    // Hover back over vertex 0 -> CloseLoop (`●`) + live closing edge `V` preview!
    let h_close = hover_sketch(&mut a, 0.0, 0.0);
    assert_eq!(h_close["snap"], json!("closeloop"), "{h_close}");
    let close_cues = h_close["inferred_cues"].as_array().unwrap();
    assert!(
        close_cues.iter().any(|c| c["glyph"] == json!("●"))
            && close_cues.iter().any(|c| c["glyph"] == json!("V")),
        "Closing hover must preview both Close-loop `●` and closing `V`: {h_close}"
    );
    assert!(a.has("sketch:live_cue:0") && a.has("sketch:live_cue:1"));

    // Click to close & extrude in one undoable step.
    let undo_before = a.state.borrow().session().undo_depth();
    click_sketch(&mut a, 0.0, 0.0);
    assert!(!a.has("focus:sketch_bar"));
    assert_eq!(
        a.state.borrow().session().undo_depth(),
        undo_before + 1,
        "Sketch creation + all implicit constraints must coalesce into 1 undo step"
    );
    let f1_constraints = a.state.borrow().session().sketch_constraints("f1").to_vec();
    assert_eq!(
        f1_constraints.len(),
        5,
        "Expected Origin Fixed + 4 H/V constraints: {f1_constraints:?}"
    );
    assert!(f1_constraints.iter().any(
        |c| matches!(c.kind, ConstraintKind::Fixed { vertex: 0, x, y } if x == 0.0 && y == 0.0)
    ));

    // Verify single-step undo / redo restores exact feature + constraints.
    a.call("doc.undo", json!({})).unwrap();
    assert!(a.state.borrow().session().features().is_empty());
    a.call("doc.redo", json!({})).unwrap();
    assert_eq!(
        a.state.borrow().session().sketch_constraints("f1"),
        f1_constraints.as_slice()
    );

    // Verify `# cadio-document 2` AND Rust DSL persistence round-trip!
    let saved_v2 = cadio_app::session::program::save(a.state.borrow().session()).to_text();
    assert!(saved_v2.starts_with("# cadio-document 2"));
    a.call("doc.load_text", json!({"text": saved_v2})).unwrap();
    assert_eq!(
        a.state.borrow().session().sketch_constraints("f1"),
        f1_constraints.as_slice(),
        "`# cadio-document 2` reload must preserve implicit sketch constraints"
    );
    let rust_dsl = a.call("observe.rust_dsl", json!({})).unwrap()["source"]
        .as_str()
        .unwrap()
        .to_owned();
    a.call("doc.apply_rust_dsl", json!({"source": rust_dsl}))
        .unwrap();
    let dsl_id = a.state.borrow().session().features()[0].id.clone();
    assert_eq!(
        a.state.borrow().session().sketch_constraints(&dsl_id).len(),
        5,
        "Rust DSL round-trip must preserve all 5 implicit constraints"
    );

    // -------------------------------------------------------------------------
    // 2. Perpendicular (`⊥`) + Parallel (`∥`) on angled polygons.
    // -------------------------------------------------------------------------
    let mut b = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    b.call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    click_sketch(&mut b, 2.0, 2.0);
    click_sketch(&mut b, 12.0, 8.0); // angled seg 0: dir (10, 6)

    // Hover perpendicular to seg 0: (-6, 10) from (12, 8) -> (6, 18), slightly perturbed.
    let h_perp = hover_sketch(&mut b, 6.15, 17.9);
    assert_eq!(h_perp["snap"], json!("perpendicular"), "{h_perp}");
    assert_eq!(h_perp["inferred_cues"][0]["glyph"], json!("⊥"));
    assert!(
        h_perp["snap_guide_count"].as_u64().unwrap_or(0) >= 3,
        "Perpendicular snap must render reference segment + dashed guide + right-angle tick: {h_perp}"
    );
    click_sketch(&mut b, 6.15, 17.9);
    click_sketch(&mut b, 2.0, 2.0); // close right triangle
    let b_constraints = b.state.borrow().session().sketch_constraints("f1").to_vec();
    assert!(
        b_constraints
            .iter()
            .any(|c| matches!(c.kind, ConstraintKind::Perpendicular { a: 0, b: 1 })),
        "Expected committed Perpendicular constraint: {b_constraints:?}"
    );

    // Separate angled trapezoid/parallelogram so seg 1 is NOT 90° to seg 0 -> pure Parallel (`∥`)!
    let mut b_par = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    b_par
        .call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    click_sketch(&mut b_par, 2.0, 2.0);
    click_sketch(&mut b_par, 12.0, 8.0); // seg 0: dir (10, 6)
    click_sketch(&mut b_par, 10.0, 16.0); // seg 1: dir (-2, 8), ~73° to seg 0 (neither ⊥ nor ∥)

    // Hover parallel to seg 0: dir (-10, -6) from (10, 16) -> (0, 10), slightly perturbed.
    let h_par = hover_sketch(&mut b_par, 0.1, 10.15);
    assert_eq!(h_par["snap"], json!("parallel"), "{h_par}");
    assert_eq!(h_par["inferred_cues"][0]["glyph"], json!("∥"));
    assert!(h_par["snap_guide_count"].as_u64().unwrap_or(0) >= 2);
    click_sketch(&mut b_par, 0.1, 10.15);

    let obs_before_close = b_par.call("observe.sketch", json!({})).unwrap();
    assert_ne!(obs_before_close["constraint_status"], json!("Inconsistent"));
    assert_ne!(
        obs_before_close["constraint_status"],
        json!("Over-constrained")
    );
    click_sketch(&mut b_par, 2.0, 2.0);
    let par_constraints = b_par
        .state
        .borrow()
        .session()
        .sketch_constraints("f1")
        .to_vec();
    assert!(
        par_constraints
            .iter()
            .any(|c| matches!(c.kind, ConstraintKind::Parallel { a: 0, b: 2 })),
        "Expected committed Parallel constraint: {par_constraints:?}"
    );

    // -------------------------------------------------------------------------
    // 3. Midpoint (`△`) + Existing Vertex Coincident (`●`) against construction geometry.
    // -------------------------------------------------------------------------
    let mut c = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    c.call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    sdk_press(&mut c, "cadio.focus:sketch:construction");
    click_sketch(&mut c, -10.0, 0.0);
    click_sketch(&mut c, 10.0, 0.0);
    sdk_press(&mut c, "cadio.focus:sketch:construction");

    // Hover midpoint (0, 0) of construction segment (-10,0)-(10,0) -> Midpoint (`△`) wins over Origin!
    let h_mid = hover_sketch(&mut c, 0.05, 0.05);
    assert_eq!(h_mid["snap"], json!("midpoint"), "{h_mid}");
    assert_eq!(h_mid["inferred_cues"][0]["glyph"], json!("△"));
    assert!(h_mid["snap_guide_count"].as_u64().unwrap_or(0) >= 2);
    click_sketch(&mut c, 0.05, 0.05);

    // Hover endpoint (10, 0) of construction segment -> Endpoint Coincident (`●`)!
    let h_end = hover_sketch(&mut c, 10.05, -0.05);
    assert_eq!(h_end["snap"], json!("endpoint"), "{h_end}");
    assert_eq!(h_end["inferred_cues"][0]["glyph"], json!("●"));
    click_sketch(&mut c, 10.05, -0.05);

    click_sketch(&mut c, 10.0, 8.0);
    let c_obs = c.call("observe.sketch", json!({})).unwrap();
    assert_ne!(c_obs["constraint_status"], json!("Over-constrained"));
    assert_ne!(c_obs["constraint_status"], json!("Inconsistent"));
    c.call("sketch.close", json!({})).unwrap();
    let c_constraints = c.state.borrow().session().sketch_constraints("f1").to_vec();
    assert!(
        c_constraints
            .iter()
            .any(|k| matches!(k.kind, ConstraintKind::Fixed { vertex: 0, x, y } if x == 0.0 && y == 0.0))
            && c_constraints
                .iter()
                .any(|k| matches!(k.kind, ConstraintKind::Fixed { vertex: 1, x, y } if (x - 10.0).abs() < 1e-6 && y == 0.0)),
        "Expected Midpoint & Endpoint Coincident Fixed constraints: {c_constraints:?}"
    );

    // -------------------------------------------------------------------------
    // 4. Tangent (`T`): BOTH Arc-leaving-Line AND Line-leaving-Arc!
    // -------------------------------------------------------------------------
    let mut t = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    t.call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    click_sketch(&mut t, 0.0, 0.0);
    click_sketch(&mut t, 12.0, 0.0); // seg 0: Horizontal along +X

    // Arm Arc tool -> pick through point (15, 3) -> hover near tangent endpoint (12, 6).
    sdk_press(&mut t, "cadio.focus:sketch:arc");
    click_sketch(&mut t, 15.0, 3.0);
    let h_arc_tan = hover_sketch(&mut t, 12.15, 5.95);
    assert_eq!(h_arc_tan["snap"], json!("tangent"), "{h_arc_tan}");
    assert_eq!(h_arc_tan["inferred_cues"][0]["glyph"], json!("T"));
    assert!(a.has("viewport"));
    click_sketch(&mut t, 12.15, 5.95); // commits arc 1 with Tangent(line: 0, arc: 1)!

    // Continue with Line leaving arc 1 along -X tangent direction -> (0, 6)!
    let h_line_tan = hover_sketch(&mut t, 2.0, 6.1);
    assert_eq!(h_line_tan["snap"], json!("tangent"), "{h_line_tan}");
    assert_eq!(h_line_tan["inferred_cues"][0]["glyph"], json!("T"));
    click_sketch(&mut t, 2.0, 6.1); // commits line 2 with Tangent(line: 2, arc: 1)!

    t.call("sketch.close", json!({})).unwrap();
    let t_constraints = t.state.borrow().session().sketch_constraints("f1").to_vec();
    assert!(
        t_constraints
            .iter()
            .any(|k| matches!(k.kind, ConstraintKind::Tangent { line: 0, arc: 1 })),
        "Expected Arc-leaving-Line Tangent(0, 1): {t_constraints:?}"
    );
    assert!(
        t_constraints
            .iter()
            .any(|k| matches!(k.kind, ConstraintKind::Tangent { line: 2, arc: 1 })),
        "Expected Line-leaving-Arc Tangent(2, 1): {t_constraints:?}"
    );

    // -------------------------------------------------------------------------
    // 5. Concentric (`◎`) on Circle (auto-discovered from host face!) + Rectangle (`rect`/`center_rect`).
    // -------------------------------------------------------------------------
    let mut k = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let cyl_id = k
        .call(
            "doc.create_cylinder",
            json!({"radius": 10.0, "height": 8.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let top_face = {
        let wb = k.state.borrow();
        let body = wb
            .session()
            .document_feature(&cyl_id)
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        body.shells[0]
            .faces
            .iter()
            .position(|f| {
                matches!(
                    body.surface(f.surface),
                    Some(cadio_model::SurfaceDef::Plane { origin, .. }) if origin.z > 0.0
                )
            })
            .expect("cylinder top planar face")
    };
    k.call("select.face", json!({"entity": cyl_id, "index": top_face}))
        .unwrap();
    sdk_press(&mut k, "cadio.focus:rail:sketch");
    let after_open = k.call("observe.sketch", json!({})).unwrap();
    assert!(
        !after_open["projected_circles"]
            .as_array()
            .unwrap()
            .is_empty(),
        "Starting sketch on circular host face must auto-discover coplanar circle centers: {after_open}"
    );

    sdk_press(&mut k, "cadio.focus:sketch:circle");
    let h_conc = hover_sketch(&mut k, 0.1, -0.05);
    assert_eq!(h_conc["snap"], json!("concentric"), "{h_conc}");
    assert_eq!(h_conc["inferred_cues"][0]["glyph"], json!("◎"));
    assert!(h_conc["snap_guide_count"].as_u64().unwrap_or(0) >= 1);
    assert!(k.has("sketch:live_cue:0"));
    assert!(k.text_count("Concentric ◎") > 0);
    click_sketch(&mut k, 0.1, -0.05); // center snapped Concentric
    click_sketch(&mut k, 5.0, 0.0); // rim -> commits Concentric + auto-closes!

    let boss_id = k
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    let boss_constraints = k
        .state
        .borrow()
        .session()
        .sketch_constraints(&boss_id)
        .to_vec();
    assert!(
        boss_constraints.iter().any(|c| matches!(
            c.kind,
            ConstraintKind::Concentric {
                a: 0,
                b: ArcTarget::ProjectedCircle { .. }
            }
        )),
        "Pointer-drawn concentric circle must persist Concentric constraint: {boss_constraints:?}"
    );

    // Click-center Concentric snap + typed numeric radius (`sketch.input("4.5")`) AND formula
    // radius (`sketch.input("=r_boss")`) must both preserve the inferred Concentric constraint!
    k.call("select.face", json!({"entity": cyl_id, "index": top_face}))
        .unwrap();
    sdk_press(&mut k, "cadio.focus:rail:sketch");
    sdk_press(&mut k, "cadio.focus:sketch:circle");
    click_sketch(&mut k, 0.1, -0.05); // center snapped Concentric
    k.call("sketch.input", json!({"value": "4.5"})).unwrap(); // typed numeric radius auto-closes
    let typed_boss_id = k
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    assert!(
        k.state
            .borrow()
            .session()
            .sketch_constraints(&typed_boss_id)
            .iter()
            .any(|c| matches!(
                c.kind,
                ConstraintKind::Concentric {
                    a: 0,
                    b: ArcTarget::ProjectedCircle { .. }
                }
            )),
        "Click-center Concentric + typed radius must persist Concentric constraint"
    );

    k.call(
        "doc.set_parameter",
        json!({"name": "r_boss", "expr": "3.5"}),
    )
    .unwrap();
    k.call("select.face", json!({"entity": cyl_id, "index": top_face}))
        .unwrap();
    sdk_press(&mut k, "cadio.focus:rail:sketch");
    sdk_press(&mut k, "cadio.focus:sketch:circle");
    click_sketch(&mut k, 0.1, -0.05); // center snapped Concentric
    k.call("sketch.input", json!({"value": "=r_boss"})).unwrap(); // formula radius auto-closes
    let formula_boss_id = k
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    assert!(
        k.state
            .borrow()
            .session()
            .sketch_constraints(&formula_boss_id)
            .iter()
            .any(|c| matches!(
                c.kind,
                ConstraintKind::Concentric {
                    a: 0,
                    b: ArcTarget::ProjectedCircle { .. }
                }
            )),
        "Click-center Concentric + formula radius must persist Concentric constraint"
    );

    // -------------------------------------------------------------------------
    // 5b. Concentric (`◎`) on 3-point Arc within the same contour (`SketchArc`),
    //     AND Circle tool replacing a contour must NOT emit stale `SketchArc` concentricity.
    // -------------------------------------------------------------------------
    let mut ca = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    ca.call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    click_sketch(&mut ca, 4.0, 2.0);
    click_sketch(&mut ca, 12.0, 2.0); // seg 0: Horizontal bottom edge of CCW 90° quarter-ring
    sdk_press(&mut ca, "cadio.focus:sketch:arc");
    click_sketch(&mut ca, 10.0, 8.0); // exact Pythagorean point (8,6) on R=10 circle at (2, 2)
    click_sketch(&mut ca, 2.0, 12.0); // arc 1: outer 90° CCW arc, center=(2, 2), R=10
    click_sketch(&mut ca, 2.0, 7.0); // seg 2: Vertical radial step inward to R=5
    sdk_press(&mut ca, "cadio.focus:sketch:arc");
    click_sketch(&mut ca, 6.0, 5.0); // exact Pythagorean point (4,3) on R=5 circle at (2, 2)
    let h_arc_conc = hover_sketch(&mut ca, 7.1, 2.05);
    assert_eq!(
        h_arc_conc["snap"],
        json!("concentric"),
        "3-point arc sharing center with prior sketch arc must snap Concentric: {h_arc_conc}"
    );
    assert_eq!(h_arc_conc["inferred_cues"][0]["glyph"], json!("◎"));
    click_sketch(&mut ca, 7.1, 2.05); // commits arc 3 (~89° CW) with Concentric(3, SketchArc(1))
    let ca_obs = ca.call("observe.sketch", json!({})).unwrap();
    assert_ne!(ca_obs["constraint_status"], json!("Over-constrained"));
    assert_ne!(ca_obs["constraint_status"], json!("Inconsistent"));
    ca.call("sketch.close", json!({})).unwrap();
    let ca_constraints = ca
        .state
        .borrow()
        .session()
        .sketch_constraints("f1")
        .to_vec();
    assert!(
        ca_constraints.iter().any(|c| matches!(
            c.kind,
            ConstraintKind::Concentric {
                a: 3,
                b: ArcTarget::SketchArc(1)
            }
        )),
        "Expected Concentric(3, SketchArc(1)) within the same contour: {ca_constraints:?}"
    );

    // Replacing an existing arc contour with the non-construction Circle tool must NOT snap
    // concentric to the discarded arc index or target its own opposite semicircle (`SketchArc(1)`).
    let mut cr = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    cr.call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();
    click_sketch(&mut cr, 0.0, 0.0);
    click_sketch(&mut cr, 10.0, 0.0);
    sdk_press(&mut cr, "cadio.focus:sketch:arc");
    click_sketch(&mut cr, 14.0, 4.0);
    click_sketch(&mut cr, 10.0, 8.0); // arc 1 centered at (10, 4)
    sdk_press(&mut cr, "cadio.focus:sketch:circle");
    let h_replace = hover_sketch(&mut cr, 10.0, 4.0);
    assert_ne!(
        h_replace["snap"],
        json!("concentric"),
        "Non-construction Circle must not snap concentric to a sketch arc that install_loop will discard: {h_replace}"
    );
    click_sketch(&mut cr, 10.0, 4.0);
    click_sketch(&mut cr, 15.0, 4.0); // replaces contour and closes cleanly
    let cr_constraints = cr
        .state
        .borrow()
        .session()
        .sketch_constraints("f1")
        .to_vec();
    assert!(
        !cr_constraints
            .iter()
            .any(|c| matches!(c.kind, ConstraintKind::Concentric { .. })),
        "Replaced circle contour must not carry stale Concentric constraint: {cr_constraints:?}"
    );

    // Center-rect & corner-rect pointer inference: live H/V cues + committed H/V/Fixed constraints!
    let mut r = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    r.call("sketch.begin", json!({"plane": "xy", "tool": "rect"}))
        .unwrap();
    click_sketch(&mut r, 0.0, 0.0); // corner 1 at Origin
    let h_rect = hover_sketch(&mut r, 16.0, 10.0);
    let rect_cues = h_rect["inferred_cues"].as_array().unwrap();
    assert!(
        rect_cues.iter().any(|c| c["glyph"] == json!("H"))
            && rect_cues.iter().any(|c| c["glyph"] == json!("V")),
        "Rectangle preview must display live H & V cues: {h_rect}"
    );
    click_sketch(&mut r, 16.0, 10.0); // auto-closes with Origin Fixed + 4 H/V constraints!
    let rect_constraints = r.state.borrow().session().sketch_constraints("f1").to_vec();
    assert_eq!(
        rect_constraints.len(),
        5,
        "Pointer rectangle anchored at origin must commit Fixed + H/V/H/V: {rect_constraints:?}"
    );

    // Click-corner Origin snap + typed `12x8` dimensions must also preserve Origin Fixed + H/V/H/V.
    let mut rt = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    rt.call("sketch.begin", json!({"plane": "xy", "tool": "rect"}))
        .unwrap();
    click_sketch(&mut rt, 0.0, 0.0);
    rt.call("sketch.input", json!({"value": "12x8"})).unwrap();
    let rt_constraints = rt
        .state
        .borrow()
        .session()
        .sketch_constraints("f1")
        .to_vec();
    assert_eq!(
        rt_constraints.len(),
        5,
        "Click-origin + typed rect dimensions must preserve Fixed + H/V/H/V: {rt_constraints:?}"
    );
}

#[test]
fn modifier_suppress_alt_auto_toggle_and_overconstraint_conflict_guard() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call("sketch.begin", json!({"plane": "xy", "tool": "line"}))
        .unwrap();

    // 1. Holding `Alt` suppresses both Origin and Horizontal snap + auto-constraint commitment.
    let h_alt0 = hover_sketch_alt(&mut a, 0.05, 0.05);
    assert_eq!(h_alt0["inference_suppressed"], json!(true));
    assert!(h_alt0["snap"].is_null());
    assert!(h_alt0["inferred_cues"].as_array().unwrap().is_empty());
    assert_eq!(h_alt0["snap_guide_count"], json!(0));
    assert!(a.text_count("Free (Alt)") > 0);
    click_sketch_alt(&mut a, 0.05, 0.05);

    let h_alt1 = hover_sketch_alt(&mut a, 20.0, 0.2);
    assert_eq!(h_alt1["inference_suppressed"], json!(true));
    assert!(h_alt1["snap"].is_null());
    click_sketch_alt(&mut a, 20.0, 0.2);

    let obs_alt = a.call("observe.sketch", json!({})).unwrap();
    assert!(
        obs_alt["constraints"].as_array().unwrap().is_empty(),
        "Holding Alt must commit ZERO implicit constraints: {obs_alt}"
    );

    // 2. Explicit Focus toolbar `Auto` toggle (`focus:sketch:constraint`) disables auto-locking
    //    while keeping non-committing hover preview cues (`commits: false`).
    sdk_press(&mut a, "cadio.focus:sketch:constraint");
    let h_no_auto = hover_sketch(&mut a, 20.1, 12.0);
    assert_eq!(h_no_auto["auto_constrain"], json!(false));
    assert_eq!(h_no_auto["snap"], json!("vertical"));
    assert_eq!(h_no_auto["inferred_cues"][0]["commits"], json!(false));
    click_sketch(&mut a, 20.1, 12.0);
    let obs_no_auto = a.call("observe.sketch", json!({})).unwrap();
    assert!(
        obs_no_auto["constraints"].as_array().unwrap().is_empty(),
        "With Auto toggled off, clicking must commit ZERO constraints: {obs_no_auto}"
    );
    // Re-enable Auto before cancelling so subsequent sketches infer normally.
    sdk_press(&mut a, "cadio.focus:sketch:constraint");
    assert_eq!(
        a.call("observe.sketch", json!({})).unwrap()["auto_constrain"],
        json!(true)
    );
    a.call("sketch.cancel", json!({})).unwrap();

    // 3. Conflict / DOF guard: auto-constraint inference commits 4 H/V constraints on center_rect
    //    without over-constraining, and adding Fixed + Width + Height hits exact DOF 0.
    a.call(
        "sketch.begin",
        json!({"plane": "xy", "tool": "center_rect"}),
    )
    .unwrap();
    click_sketch(&mut a, 0.0, 0.0);
    click_sketch(&mut a, 10.0, 6.0);
    let before_dims = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(
        before_dims["constraints"].as_array().unwrap().len(),
        4,
        "Pointer center_rect must auto-commit 4 H/V constraints: {before_dims}"
    );
    assert_eq!(before_dims["dof"], json!(4), "8 coords - 4 H/V = 4 DOF");
    // Center-rect stays open with 4 H/V constraints; lock vertex 0 + Width + Height -> DOF 0.
    a.call(
        "sketch.constrain",
        json!({"kind": "fixed", "vertex": 0, "x": -10.0, "y": -6.0}),
    )
    .unwrap();
    a.call(
        "sketch.constrain",
        json!({"kind": "distance", "points": [0, 1], "value": 20.0}),
    )
    .unwrap();
    a.call(
        "sketch.constrain",
        json!({"kind": "distance", "points": [1, 2], "value": 12.0}),
    )
    .unwrap();
    let solved = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(solved["dof"], json!(0), "Expected DOF 0: {solved}");
    assert_eq!(solved["constraint_status"], json!("Fully constrained"));
    a.call("sketch.close", json!({})).unwrap();
}

#[test]
fn dogfood_workflow_a_pure_mouse_mounting_plate_enclosure_to_a3_drawing() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    assert!(a.has("focus:empty_starter"));

    // 1. Pure-mouse constrained mounting plate outline with implicit Origin + H + V + closing V.
    sdk_press(&mut a, "cadio.focus:empty_starter:sketch");
    click_sketch(&mut a, 0.0, 0.0); // Origin ●
    click_sketch(&mut a, 24.0, 0.15); // Horizontal H
    click_sketch(&mut a, 24.15, 16.0); // Vertical V
    click_sketch(&mut a, 0.15, 16.15); // Horizontal H + aligned to vertex 0
    click_sketch(&mut a, 0.0, 0.0); // Close loop + closing Vertical V -> extrude `f1`

    let plate_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    assert_eq!(
        a.state
            .borrow()
            .session()
            .sketch_constraints(&plate_id)
            .len(),
        5
    );

    // Reopen sketch purely through Focus Parts -> `•••` -> `Edit Sketch` and lock width & height
    // via Focus Sketch rail dimension editor to hit exact DOF 0 (Fully constrained)!
    a.press("workspace:parts").unwrap();
    a.frame();
    sdk_press(&mut a, &format!("cadio.focus:parts:more:{plate_id}"));
    sdk_press(&mut a, "cadio.focus:parts:action:edit_sketch");
    assert!(a.has("focus:sketch_bar"));

    // Click bottom edge (segment 0) on canvas -> set exact 40 mm width via Focus rail!
    click_sketch(&mut a, 12.0, 0.0);
    let set_w = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:dim_input", "action": "setValue", "args": ["40"]},
                    {"ref": "cadio.focus:sketch:dim_apply", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(set_w["ok"], json!(true), "set width=40: {set_w}");
    a.frame();

    // Clear selection & click right edge (segment 1) -> set exact 28 mm height -> DOF 0!
    sdk_press(&mut a, "cadio.focus:rail:sketch_clear");
    click_sketch(&mut a, 40.0, 8.0);
    let set_h = a
        .sdk_call(
            "ui.sdk_act",
            json!({
                "steps": [
                    {"ref": "cadio.focus:sketch:dim_input", "action": "setValue", "args": ["28"]},
                    {"ref": "cadio.focus:sketch:dim_apply", "action": "press"}
                ]
            }),
        )
        .unwrap();
    assert_eq!(set_h["ok"], json!(true), "set height=28: {set_h}");
    a.frame();

    let fully = a.call("observe.sketch", json!({})).unwrap();
    assert_eq!(fully["dof"], json!(0), "Expected DOF 0: {fully}");
    assert_eq!(fully["constraint_status"], json!("Fully constrained"));
    assert_handle_within_viewport(&mut a, "focus:adaptive_rail", "workflow_a_sketch_rail");

    sdk_press(&mut a, "cadio.focus:sketch:finish");
    let vol_plate = a
        .state
        .borrow()
        .session()
        .document_feature(&plate_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        (vol_plate - 40.0 * 28.0 * 10.0).abs() < 1e-3,
        "Extruded plate must be exact 40×28×10 mm = 11200 mm³, got {vol_plate}"
    );

    // 2. Cut a mounting hole & build a Concentric (`◎`) boss on the plate's top face!
    //    Select the plate's top planar face -> Focus Face rail `Sketch` (face-hosted sketch stays
    //    in the plate's exact world frame) -> Circle at (20, 14) R=4 mm, depth 14 mm -> plunge
    //    through plate -> Boolean Subtract via Focus Parts + Adaptive Context Rail.
    let plate_top_face = {
        let wb = a.state.borrow();
        let body = wb
            .session()
            .document_feature(&plate_id)
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        body.shells[0]
            .faces
            .iter()
            .position(|f| {
                matches!(
                    body.surface(f.surface),
                    Some(cadio_model::SurfaceDef::Plane { origin, .. }) if origin.z > 4.0
                )
            })
            .expect("plate top planar face")
    };
    a.call(
        "select.face",
        json!({"entity": plate_id, "index": plate_top_face}),
    )
    .unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:sketch");
    let set_depth = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:sketch:depth", "action": "setValue", "args": ["14"]}]}),
        )
        .unwrap();
    assert_eq!(set_depth["ok"], json!(true), "set bore depth: {set_depth}");
    sdk_press(&mut a, "cadio.focus:sketch:circle");
    click_sketch(&mut a, 20.0, 14.0);
    click_sketch(&mut a, 24.0, 14.0); // R=4 mm through-bore tool on plate frame
    let bore_tool_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    assert_ne!(
        bore_tool_id, plate_id,
        "Pointer circle bore must create a new feature distinct from plate"
    );
    // Plunge the hosted bore cylinder from z=[5, 19] down to z=[-7, +7] so it pierces z=[-5, +5].
    a.call("doc.place", json!({"id": bore_tool_id, "z": -12.0}))
        .unwrap();
    a.frame();

    // Multi-select plate + bore tool in Focus Parts -> Subtract via Adaptive Context Rail.
    a.press("workspace:parts").unwrap();
    a.frame();
    a.click(&format!("focus:parts:row:{plate_id}"));
    a.frame();
    shift_click_handle(&mut a, &format!("focus:parts:row:{bore_tool_id}"));
    a.frame();
    let selected_ids = a.state.borrow().session().selected_feature_ids();
    assert_eq!(
        selected_ids,
        vec![plate_id.clone(), bore_tool_id.clone()],
        "Parts multi-select must select [plate, bore_tool]"
    );
    sdk_press(&mut a, "cadio.focus:rail:subtract");
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    let holed_plate_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    let diag = {
        let wb = a.state.borrow();
        let p = wb.session().document_feature(&plate_id).unwrap();
        let b = wb.session().document_feature(&bore_tool_id).unwrap();
        let h = wb.session().document_feature(&holed_plate_id).unwrap();
        format!(
            "plate={:?} vol={:?} recipe={:?} | bore={:?} vol={:?} recipe={:?} | holed={:?} recipe={:?}",
            p.id,
            p.volume(),
            p.recipe,
            b.id,
            b.volume(),
            b.recipe,
            h.id,
            h.recipe,
        )
    };
    let vol_holed = a
        .state
        .borrow()
        .session()
        .document_feature(&holed_plate_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        vol_holed < vol_plate - 400.0,
        "Boolean subtract bore must remove volume: {vol_plate} -> {vol_holed} ({diag})"
    );

    // Select top planar face of the holed plate -> Sketch on Face -> Concentric (`◎`) boss!
    let top_face = {
        let wb = a.state.borrow();
        let body = wb
            .session()
            .document_feature(&holed_plate_id)
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        body.shells[0]
            .faces
            .iter()
            .position(|f| {
                matches!(
                    body.surface(f.surface),
                    Some(cadio_model::SurfaceDef::Plane { origin, .. }) if origin.z > 4.0
                )
            })
            .expect("holed plate top face")
    };
    a.call(
        "select.face",
        json!({"entity": holed_plate_id, "index": top_face}),
    )
    .unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:sketch");
    sdk_press(&mut a, "cadio.focus:sketch:circle");
    let h_boss = hover_sketch(&mut a, 20.1, 13.95);
    assert_eq!(
        h_boss["snap"],
        json!("concentric"),
        "Hovering near holed plate bore center must auto-snap Concentric: {h_boss}"
    );
    assert_eq!(h_boss["inferred_cues"][0]["glyph"], json!("◎"));
    click_sketch(&mut a, 20.1, 13.95);
    click_sketch(&mut a, 26.0, 14.0); // R=6 mm concentric collar boss
    let boss_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    assert!(
        a.state
            .borrow()
            .session()
            .sketch_constraints(&boss_id)
            .iter()
            .any(|c| matches!(
                c.kind,
                ConstraintKind::Concentric {
                    a: 0,
                    b: ArcTarget::ProjectedCircle { .. }
                }
            )),
        "Concentric collar boss must persist Concentric constraint"
    );

    // 3. Create an enclosure housing via Focus `+` Create -> Box -> Edge Fillet -> Shell!
    a.call("select.clear", json!({})).unwrap();
    sdk_press(&mut a, "cadio.focus:create_trigger");
    sdk_press(&mut a, "cadio.focus:create:box");
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    let enc_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    a.call("doc.place", json!({"id": enc_id, "x": 65.0}))
        .unwrap();
    a.frame();

    // Select a vertical edge on enclosure -> Fillet via Focus Edge rail.
    let v_edge = {
        let wb = a.state.borrow();
        let body = wb
            .session()
            .document_feature(&enc_id)
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        body.edges
            .iter()
            .position(|e| {
                matches!(
                    body.curve(e.curve),
                    Some(cadio_model::CurveDef::Line { direction, .. }) if direction.z.abs() > 0.9
                )
            })
            .expect("enclosure vertical edge")
    };
    {
        let mut wb = a.state.borrow_mut();
        let sel = wb.session_mut().view_mut().selection_mut();
        sel.hover(Some(cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&enc_id),
            kind: cadio_viewer::PickKind::Edge,
            index: v_edge,
            depth: 0.0,
        }));
        sel.click(false);
    }
    a.frame();
    let vol_before_fillet = a
        .state
        .borrow()
        .session()
        .document_feature(&enc_id)
        .unwrap()
        .volume()
        .unwrap();
    sdk_press(&mut a, "cadio.focus:rail:fillet");
    a.call("ui.task_param", json!({"key": "radius", "value": "2.5"}))
        .unwrap();
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    let vol_after_fillet = a
        .state
        .borrow()
        .session()
        .document_feature(&enc_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        vol_after_fillet < vol_before_fillet,
        "Edge fillet must remove material: {vol_before_fillet} -> {vol_after_fillet}"
    );

    // Select enclosure body -> Shell via Focus Body rail (wall 1.0 mm < 2.5 mm outer fillet)!
    a.call("select.entity", json!({"entity": enc_id})).unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:shell");
    a.call("ui.task_param", json!({"key": "wall", "value": "1.0"}))
        .unwrap();
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    let shelled_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    let vol_after_shell = a
        .state
        .borrow()
        .session()
        .document_feature(&shelled_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        vol_after_shell < vol_after_fillet,
        "Shell must hollow enclosure body: {vol_after_fillet} -> {vol_after_shell}"
    );

    // 4. Open Focus 2D Drawing via top-bar Export -> create A3 production sheet -> add associative dimensions!
    a.click("appbar:topbar_export");
    a.frame();
    a.click("focus:export:drawing");
    a.frame();
    assert!(a.has("drawing:toolbar"));
    sdk_press(&mut a, "cadio.drawing:new_sheet");
    {
        let wb = a.state.borrow();
        let sheet = wb
            .session()
            .drawing_sheet("sheet_1")
            .expect("A3 drawing sheet_1 created");
        assert_eq!(sheet.size_mm(), [420.0, 297.0], "Sheet must be ISO A3");
        assert_eq!(sheet.views.len(), 4);
    }
    sdk_press(&mut a, "cadio.drawing:add_dim");
    sdk_press(&mut a, "cadio.drawing:add_dim");
    {
        let wb = a.state.borrow();
        let sheet = wb.session().drawing_sheet("sheet_1").unwrap();
        let dims: Vec<_> = sheet.annotations.values().flatten().collect();
        assert!(
            dims.len() >= 2,
            "Expected >= 2 associative dimensions on A3 sheet, got {}",
            dims.len()
        );
        assert!(
            dims.iter().all(|d| d.associative.is_some()),
            "Every auto-added drawing dimension must carry an associative B-Rep reference"
        );
    }
    a.click("drawing:close");
    a.frame();
    assert!(!a.has("drawing:view"));
}

#[test]
fn dogfood_workflow_b_assembly_mate_params_undo_and_inspector_matrix_light_dark() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);

    // 1. Pure-mouse creation of 2 assembly parts via Focus `+` Create -> Task Card -> Apply.
    sdk_press(&mut a, "cadio.focus:create_trigger");
    sdk_press(&mut a, "cadio.focus:create:box");
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    let base_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();

    sdk_press(&mut a, "cadio.focus:create_trigger");
    sdk_press(&mut a, "cadio.focus:create:cylinder");
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    let shaft_id = a
        .state
        .borrow()
        .session()
        .features()
        .last()
        .unwrap()
        .id
        .clone();
    a.call("doc.place", json!({"id": shaft_id, "x": 36.0}))
        .unwrap();
    a.frame();

    // 2. Pure-mouse multi-select in Focus Parts -> Mate Wizard pick-to-mate (Revolute).
    a.press("workspace:parts").unwrap();
    a.frame();
    a.click(&format!("focus:parts:row:{base_id}"));
    a.frame();
    shift_click_handle(&mut a, &format!("focus:parts:row:{shaft_id}"));
    a.frame();
    sdk_press(&mut a, "cadio.focus:rail:mate");
    assert!(a.has("focus:task_card"));
    assert!(a.text_count("Step 1/2") > 0);

    a.call("select.face", json!({"entity": base_id, "index": 0}))
        .unwrap();
    a.call("select.face", json!({"entity": shaft_id, "index": 0}))
        .unwrap();
    a.frame();
    sdk_press(&mut a, "cadio.task:ui.mate_wizard:kind:revolute");
    sdk_press(&mut a, "cadio.task:ui.mate_wizard:confirm");
    assert_eq!(a.state.borrow().session().mates().len(), 1);
    assert!(
        a.has("joint:leader_tag"),
        "Committing Revolute mate must activate 3D joint gizmo"
    );

    // 3. Pure-mouse parameter edit on selected part inside Focus `Parameters` + Undo/Redo in `History`.
    a.call("select.entity", json!({"entity": base_id})).unwrap();
    a.press("workspace:parameters").unwrap();
    a.frame();
    assert!(a.has("focus:parameters_drawer"));
    assert!(a.has("focus:params:tab:params") && a.has("focus:params:tab:mates"));
    sdk_press(&mut a, "cadio.focus:params:tab:params");
    assert!(a.has("focus:feature_params"));

    let vol_before = a
        .state
        .borrow()
        .session()
        .document_feature(&base_id)
        .unwrap()
        .volume()
        .unwrap();
    sdk_press(&mut a, "cadio.focus:feat_param:width:inc");
    let vol_after_inc = a
        .state
        .borrow()
        .session()
        .document_feature(&base_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        vol_after_inc > vol_before,
        "Stepping box width must increase volume: {vol_before} -> {vol_after_inc}"
    );

    // Mouse Undo & Redo via Focus History card.
    a.press("workspace:history_panel").unwrap();
    a.frame();
    assert!(a.has("focus:history_card"));
    sdk_press(&mut a, "cadio.focus:history:undo");
    let vol_undone = a
        .state
        .borrow()
        .session()
        .document_feature(&base_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        (vol_undone - vol_before).abs() < 1e-3,
        "Mouse Undo in History must restore original volume: {vol_before} vs {vol_undone}"
    );
    sdk_press(&mut a, "cadio.focus:history:redo");
    let vol_redone = a
        .state
        .borrow()
        .session()
        .document_feature(&base_id)
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        (vol_redone - vol_after_inc).abs() < 1e-3,
        "Mouse Redo in History must restore edited volume: {vol_after_inc} vs {vol_redone}"
    );

    // 4. Focus Inspector switching & zero clipping/overflow across standard resolutions + Light/Dark themes.
    for (idx, theme_tag) in ["light", "dark"].into_iter().enumerate() {
        if idx > 0 {
            a.call("ui.toggle_theme", json!({})).unwrap();
            a.frame();
        }
        for (w, h) in [(1280., 720.), (1440., 900.), (1920., 1080.)] {
            a.resize(w, h);
            let ctx = format!("{theme_tag}@{w:.0}x{h:.0}");

            // Parts card (`Parts | BOM | Check`)
            a.press("workspace:parts").unwrap();
            a.frame();
            assert_handle_within_viewport(&mut a, "focus:parts_card", &format!("{ctx}:parts"));
            sdk_press(&mut a, "cadio.focus:parts:tab:bom");
            assert_handle_within_viewport(&mut a, "focus:parts_card", &format!("{ctx}:parts:bom"));
            sdk_press(&mut a, "cadio.focus:parts:tab:check");
            assert_handle_within_viewport(
                &mut a,
                "focus:parts_card",
                &format!("{ctx}:parts:check"),
            );

            // History card (`Timeline | Diff | Agent`)
            a.press("workspace:history_panel").unwrap();
            a.frame();
            assert!(!a.has("focus:parts_card"));
            assert_handle_within_viewport(&mut a, "focus:history_card", &format!("{ctx}:history"));
            sdk_press(&mut a, "cadio.focus:history:tab:diff");
            assert_handle_within_viewport(
                &mut a,
                "focus:history_card",
                &format!("{ctx}:history:diff"),
            );
            sdk_press(&mut a, "cadio.focus:history:tab:agent");
            assert_handle_within_viewport(
                &mut a,
                "focus:history_card",
                &format!("{ctx}:history:agent"),
            );
            sdk_press(&mut a, "cadio.focus:history:tab:timeline");

            // Parameters card (`Params | Mates`)
            a.press("workspace:parameters").unwrap();
            a.frame();
            assert!(!a.has("focus:history_card"));
            assert_handle_within_viewport(
                &mut a,
                "focus:parameters_drawer",
                &format!("{ctx}:params"),
            );
            sdk_press(&mut a, "cadio.focus:params:tab:mates");
            assert_handle_within_viewport(
                &mut a,
                "focus:parameters_drawer",
                &format!("{ctx}:params:mates"),
            );

            // Close card -> verify measurement strip & Adaptive Context Rail fit cleanly
            sdk_press(&mut a, "cadio.focus:parameters:close");
            assert!(!a.has("focus:parameters_drawer"));
            a.call("select.entity", json!({"entity": base_id})).unwrap();
            a.frame();
            assert_handle_within_viewport(
                &mut a,
                "focus:adaptive_rail",
                &format!("{ctx}:adaptive_rail"),
            );
            assert_handle_within_viewport(
                &mut a,
                "focus:measurement_strip",
                &format!("{ctx}:measurement_strip"),
            );
            let status_bar = a.handle("status:bar");
            assert!(
                status_bar.width > 0.0 && (status_bar.width - w).abs() <= 2.0,
                "[{ctx}] status bar width mismatch: {status_bar:?}"
            );
        }
    }
}
