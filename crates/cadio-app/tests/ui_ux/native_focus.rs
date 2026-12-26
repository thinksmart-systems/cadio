use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn default_launch_opens_in_focus_mode_with_swiss_chrome_and_working_press_contracts() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    assert!(a.state.borrow().focus_mode());
    assert!(
        !a.has("viewport:nav"),
        "viewport:nav must not mount under Agent Bar in Focus mode"
    );
    assert!(
        a.has("viewport:compass"),
        "3D orientation compass must be visible in Focus mode"
    );
    assert!(
        !a.has("workspace:system"),
        "Auto button must not clutter Focus top bar"
    );
    assert!(a.has("agent_bar:resting"));
    assert!(
        a.has("compass:iso")
            && a.has("compass:top")
            && a.has("compass:front")
            && a.has("compass:fit"),
        "Focus view strip must preserve named compass handles for agent control"
    );

    // Top-bar right cluster order: Parameters -> Export -> Share -> Commands -> Theme.
    let params = a.handle("workspace:parameters");
    let export = a.handle("appbar:topbar_export");
    let share = a.handle("appbar:share");
    let cmd = a.handle("appbar:palette");
    let theme = a.handle("appbar:theme");
    assert!(params.x < export.x && export.x < share.x && share.x < cmd.x && cmd.x < theme.x);
    assert_eq!(share.command.as_deref(), Some("system.press"));

    // `system.press` contracts for resting Agent Bar, Share, and Parameters close.
    a.press("agent_bar:resting").unwrap();
    assert!(a.has("agent_bar:expanded"));
    a.press("agent_bar:close").unwrap();
    assert!(a.has("agent_bar:resting"));
    assert!(
        a.has("compass:iso")
            && a.has("compass:top")
            && a.has("compass:front")
            && a.has("compass:fit"),
        "Focus view strip must preserve named compass handles for agent control"
    );

    let share_open = a.press("appbar:share").unwrap();
    assert_eq!(share_open["open"], json!(true));
    let share_closed = a.press("appbar:share").unwrap();
    assert_eq!(share_closed["open"], json!(false));

    a.press("workspace:parameters").unwrap();
    assert!(a.has("focus:parameters_drawer"));
    let drawer = a.handle("focus:parameters_drawer");
    assert!(
        drawer.height < 600.0,
        "floating Parameters card must hug content instead of full-height blank slab: {drawer:?}"
    );
    a.press("focus:parameters:close").unwrap();
    assert!(!a.has("focus:parameters_drawer"));

    // Parameters floating card must remain accessible in drawing mode too.
    a.call("doc.create_body", json!({})).unwrap();
    a.call("ui.drawing_view", json!({"open": true})).unwrap();
    a.press("workspace:parameters").unwrap();
    assert!(
        a.has("focus:parameters_drawer"),
        "floating Parameters card must stay visible when drawing mode is active"
    );
    a.press("focus:parameters:close").unwrap();
    assert!(!a.has("focus:parameters_drawer"));
}

#[test]
fn focus_pro_switch_preserves_state_and_collapses_pro_chrome() {
    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    a.call("doc.create_body", json!({})).unwrap();
    a.call("view.orbit", json!({"yaw": 0.35, "pitch": 0.2}))
        .unwrap();
    a.call("select.entity", json!({"entity": "body_1"}))
        .unwrap();

    let (cam_before, sel_before, rev_before, undo_before) = {
        let wb = a.state.borrow();
        let s = wb.session();
        (
            *s.view().camera(),
            s.selected_feature_id().map(str::to_owned),
            s.revision(),
            s.undo_depth(),
        )
    };
    assert!(a.has("card:browser"));
    assert!(a.has("panel:properties"));
    assert!(a.has("history"));
    assert!(a.has("workspace:model"));
    assert!(a.has("workspace:focus"));

    // Switch to Focus mode: full-bleed viewport, collapsed Pro chrome, Parameters collapsed by default.
    a.click("workspace:focus");
    assert!(a.state.borrow().focus_mode());
    assert!(!a.state.borrow().focus_parameters_open());
    assert!(!a.has("card:browser"));
    assert!(!a.has("panel:properties"));
    assert!(!a.has("history"));
    assert!(!a.has("toolbar:ui.toggle_measure"));
    assert!(!a.has("workspace:model"));
    assert!(!a.has("focus:parameters_drawer"));
    assert!(a.has("workspace:focus"));
    assert!(a.has("workspace:pro"));
    assert!(a.has("workspace:parameters"));

    let vp = a.handle("viewport");
    assert!(
        vp.width >= 1438. && vp.height >= 830.,
        "Focus viewport must be full-bleed: {vp:?}"
    );

    // Zero-reload: camera, selection, revision, and undo stack are preserved.
    {
        let wb = a.state.borrow();
        let s = wb.session();
        assert_eq!(*s.view().camera(), cam_before);
        assert_eq!(s.selected_feature_id().map(str::to_owned), sel_before);
        assert_eq!(s.revision(), rev_before);
        assert_eq!(s.undo_depth(), undo_before);
    }

    // Switch back to Pro mode: full engineering workbench restored untouched.
    a.click("workspace:pro");
    assert!(!a.state.borrow().focus_mode());
    assert!(a.has("card:browser"));
    assert!(a.has("panel:properties"));
    assert!(a.has("history"));
    assert!(a.has("workspace:model"));
    assert!(a.has("workspace:code"));
    assert!(a.has("workspace:review"));
    {
        let wb = a.state.borrow();
        let s = wb.session();
        assert_eq!(*s.view().camera(), cam_before);
        assert_eq!(s.selected_feature_id().map(str::to_owned), sel_before);
        assert_eq!(s.revision(), rev_before);
        assert_eq!(s.undo_depth(), undo_before);
    }
}

#[test]
fn focus_parameters_drawer_fast_drag_single_undo_and_rs_writeback() {
    let source = r#"// Preserve header comment
use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 30.0; // inline comment

#[param(range = 10.0..=50.0)]
const bore: Length = 20.0.mm();

#[param(range = 5.0..=25.0)]
const radius: Length = bore / 2.0;

pub fn base() -> Part {
    Part::new("base").cylinder("body", radius, 12.0.mm())
}

pub fn arm() -> Part {
    Part::new("arm").box_("body", 24.0.mm(), 8.0.mm(), 3.0.mm(), 3.0.mm())
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let b = asm.place(base, Placement::origin()).grounded();
        let a = asm.place(arm, Placement::at_z(12.0.mm()));
        asm.revolute("crank", b.origin(), a.origin())
            .driven(crank_deg);
    })
}
"#;

    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    a.call("doc.apply_rust_dsl", json!({"source": source}))
        .unwrap();

    // Enter Focus mode: Parameters drawer is collapsed by default.
    a.click("workspace:focus");
    assert!(!a.has("focus:parameters_drawer"));

    // Toggle Parameters drawer open via top-right ELY toggle button.
    a.click("workspace:parameters");
    assert!(a.state.borrow().focus_parameters_open());
    assert!(a.has("focus:parameters_drawer"));
    assert!(a.has("focus:param:crank_deg"));
    assert!(a.has("focus:param:bore"));
    assert!(a.has("focus:param:radius"));
    assert!(a.text_count("Parameters") > 0);
    assert!(a.text_count("Read-only") > 0);

    // 1. Placement-only drag fast path: multiple preview ticks push ZERO undo checkpoints.
    let body_ptrs_before: Vec<Option<usize>> = a
        .state
        .borrow()
        .session()
        .features()
        .iter()
        .map(|f| f.body.as_ref().map(|b| std::sync::Arc::as_ptr(b) as usize))
        .collect();
    let undo_before = a.state.borrow().session().undo_depth();
    for angle in [60.0, 90.0, 120.0] {
        let fast = a
            .state
            .borrow_mut()
            .session_mut()
            .try_set_focus_parameter_preview("crank_deg", angle)
            .expect("fast preview succeeds");
        assert!(fast, "crank_deg must use placement-only fast path");
        assert_eq!(
            a.state.borrow().session().undo_depth(),
            undo_before,
            "preview ticks must not spam undo stack"
        );
    }

    // Release commits EXACTLY ONE atomic undo step + rewrites `.rs` literal preserving comments
    // without rebuilding any B-Rep bodies.
    {
        let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());
        a.state
            .borrow_mut()
            .session_mut()
            .commit_focus_parameter(&registry, "crank_deg", 30.0, 120.0, true)
            .expect("commit fast parameter");
    }
    let body_ptrs_after_drag: Vec<Option<usize>> = a
        .state
        .borrow()
        .session()
        .features()
        .iter()
        .map(|f| f.body.as_ref().map(|b| std::sync::Arc::as_ptr(b) as usize))
        .collect();
    assert_eq!(
        body_ptrs_before, body_ptrs_after_drag,
        "slider release on placement-driven crank_deg must reuse B-Rep bodies without full rebuild"
    );
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 1);
    let updated_src = a
        .state
        .borrow()
        .session()
        .authored_rust_source()
        .expect("authored source preserved")
        .to_owned();
    assert!(updated_src.contains("// Preserve header comment"));
    assert!(updated_src.contains("const crank_deg: f64 = 120.0; // inline comment"));

    // Single Undo restores BOTH parameter value and `.rs` source.
    a.call("edit.undo", json!({})).unwrap();
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before);
    let restored_src = a
        .state
        .borrow()
        .session()
        .authored_rust_source()
        .expect("authored source restored")
        .to_owned();
    assert!(restored_src.contains("const crank_deg: f64 = 30.0; // inline comment"));

    // Previewing and cancelling (returning to start_value) must preserve redo history.
    let redo_before = a.state.borrow().session().redo_depth();
    assert!(redo_before > 0);
    assert!(
        a.state
            .borrow_mut()
            .session_mut()
            .try_set_focus_parameter_preview("crank_deg", 75.0)
            .expect("preview succeeds")
    );
    {
        let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());
        a.state
            .borrow_mut()
            .session_mut()
            .commit_focus_parameter(&registry, "crank_deg", 30.0, 30.0, true)
            .expect("no-op commit restores start_value");
    }
    assert_eq!(
        a.state.borrow().session().redo_depth(),
        redo_before,
        "preview + no-op cancel must preserve redo history"
    );

    // 2. Geometry-affecting parameter commit (`bore`): 1 undo step + `.rs` rewrite + derived `radius`.
    {
        let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());
        a.state
            .borrow_mut()
            .session_mut()
            .commit_focus_parameter(&registry, "bore", 20.0, 28.0, false)
            .expect("commit geometry parameter");
    }
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 1);
    let after_bore = a
        .state
        .borrow()
        .session()
        .authored_rust_source()
        .expect("authored source updated")
        .to_owned();
    assert!(after_bore.contains("const bore: Length = 28.0.mm();"));

    // 3. Formula-locked parameter (`radius = bore / 2.0`) refuses write-back cleanly.
    {
        let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());
        let err = a
            .state
            .borrow_mut()
            .session_mut()
            .commit_focus_parameter(&registry, "radius", 14.0, 18.0, false)
            .expect_err("formula-locked parameter must be refused");
        assert!(
            err.contains("formula-locked"),
            "expected formula-locked error, got: {err}"
        );
    }
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 1);

    // Clicking Parameters toggle again collapses the drawer.
    a.click("workspace:parameters");
    assert!(!a.state.borrow().focus_parameters_open());
    assert!(!a.has("focus:parameters_drawer"));
}

#[test]
fn focus_parameters_set_value_uses_fast_path_for_motion_and_replays_geometry() {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    let source = r#"// Preserve header comment
use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 30.0; // inline comment

#[param(range = 10.0..=50.0)]
const bore: Length = 20.0.mm();

pub fn base() -> Part {
    Part::new("base").cylinder("body", bore / 2.0, 12.0.mm())
}

pub fn arm() -> Part {
    Part::new("arm").box_("body", 24.0.mm(), 8.0.mm(), 3.0.mm(), 3.0.mm())
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let b = asm.place(base, Placement::origin()).grounded();
        let a = asm.place(arm, Placement::at_z(12.0.mm()));
        asm.revolute("crank", b.origin(), a.origin())
            .driven(crank_deg);
    })
}
"#;

    let (mut h, state) = AgentCoreHarness::mount_with_tokens(
        Some(cadio_app::theme::nsh::default_tokens()),
        move || {
            let mut wb = Workbench::new();
            wb.set_focus_mode(true);
            wb.call("doc.apply_rust_dsl", json!({ "source": source }))
                .expect("apply_rust_dsl");
            let state = Rc::new(RefCell::new(wb));
            (
                cadio_app::shell_nsh::workbench(state.clone(), signal(0u64), view()),
                state,
            )
        },
    );
    let open = h.act(&[AgentStep::new("cadio.workspace:parameters", "press")]);
    assert!(open[0].ok, "open Parameters card failed: {open:?}");

    let body_ptrs_before: Vec<Option<usize>> = state
        .borrow()
        .session()
        .features()
        .iter()
        .map(|f| f.body.as_ref().map(|b| Arc::as_ptr(b) as usize))
        .collect();
    let undo_before = state.borrow().session().undo_depth();

    // 1. Programmatic `setValue` on placement-driven `crank_deg` must use the kinematic fast path
    //    (zero B-Rep rebuilds), update the bound occurrence, record 1 undo step, and rewrite `.rs`.
    let res = h.act(&[
        AgentStep::new("cadio.focus:param:crank_deg", "setValue").with_args(vec![json!(120.0)])
    ]);
    assert!(res[0].ok, "setValue on crank_deg failed: {res:?}");

    {
        let wb = state.borrow();
        let session = wb.session();
        let body_ptrs_after: Vec<Option<usize>> = session
            .features()
            .iter()
            .map(|f| f.body.as_ref().map(|b| Arc::as_ptr(b) as usize))
            .collect();
        assert_eq!(
            body_ptrs_before, body_ptrs_after,
            "programmatic setValue on placement-driven crank_deg must not rebuild B-Rep bodies"
        );
        assert_eq!(session.undo_depth(), undo_before + 1);
        let arm = session
            .document_feature("rig/arm#1")
            .expect("arm occurrence");
        assert!(
            (arm.placement.spin - 120.0).abs() < 1e-4,
            "expected arm spin=120°, got {}",
            arm.placement.spin
        );
        let updated_src = session
            .authored_rust_source()
            .expect("authored source preserved");
        assert!(updated_src.contains("// Preserve header comment"));
        assert!(updated_src.contains("const crank_deg: f64 = 120.0; // inline comment"));
    }

    // Single atomic undo restores BOTH occurrence placement and `.rs` literal.
    assert!(state.borrow_mut().session_mut().undo());
    {
        let wb = state.borrow();
        let session = wb.session();
        assert_eq!(session.undo_depth(), undo_before);
        let arm = session
            .document_feature("rig/arm#1")
            .expect("arm occurrence");
        assert!(
            (arm.placement.spin - 30.0).abs() < 1e-4,
            "undo must restore arm spin=30°, got {}",
            arm.placement.spin
        );
        assert!(
            session
                .authored_rust_source()
                .expect("restored source")
                .contains("const crank_deg: f64 = 30.0; // inline comment")
        );
    }

    // 2. Programmatic `setValue` on geometry-affecting `bore` must fall back to full B-Rep rebuild,
    //    updating cylinder volume, pushing 1 undo step, and rewriting `.rs`.
    let vol_before = state
        .borrow()
        .session()
        .document_feature("rig/base#1")
        .and_then(|f| f.volume())
        .expect("base volume before");
    let res =
        h.act(&[AgentStep::new("cadio.focus:param:bore", "setValue").with_args(vec![json!(30.0)])]);
    assert!(res[0].ok, "setValue on bore failed: {res:?}");
    {
        let wb = state.borrow();
        let session = wb.session();
        assert_eq!(session.undo_depth(), undo_before + 1);
        let vol_after = session
            .document_feature("rig/base#1")
            .and_then(|f| f.volume())
            .expect("base volume after");
        assert!(
            vol_after > vol_before * 2.0,
            "geometry-affecting bore=30mm must rebuild cylinder body (before={vol_before}, after={vol_after})"
        );
        assert!(
            session
                .authored_rust_source()
                .expect("authored source")
                .contains("const bore: Length = 30.0.mm();")
        );
    }
}

#[test]
fn focus_fast_commit_preserves_resolved_definition_for_chained_inplace_part_edits() {
    use std::sync::Arc;

    // A Part with chained in-place edits (`box_` -> `fillet("f1")` -> `chamfer("f2")`) emits
    // `doc.occurrence` with alias `definition = "arm/f2"` which resolves to `"arm/body"`.
    // Fast-path `commit_focus_parameter` must keep the resolved definition in `feature.recipe`
    // so `observe.report` and `observe.bom` continue to succeed without `missing product definition`.
    let source = r#"use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 15.0;

pub fn base() -> Part {
    Part::new("base").cylinder("body", 10.0.mm(), 8.0.mm())
}

pub fn arm() -> Part {
    Part::new("arm")
        .box_("body", 20.0.mm(), 8.0.mm(), 3.0.mm(), 3.0.mm())
        .fillet("f1", "body", 1.0.mm())
        .chamfer("f2", "f1", [0], 0.5.mm())
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let b = asm.place(base, Placement::origin()).grounded();
        let a = asm.place(arm, Placement::at_z(8.0.mm()));
        asm.revolute("crank", b.origin(), a.origin())
            .driven(crank_deg);
    })
}
"#;

    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call("doc.apply_rust_dsl", json!({ "source": source }))
        .expect("apply_rust_dsl");
    let report_before = a
        .call("observe.report", json!({}))
        .expect("observe.report before");
    let bom_before = a
        .call("observe.bom", json!({}))
        .expect("observe.bom before");
    let body_ptrs_before: Vec<Option<usize>> = a
        .state
        .borrow()
        .session()
        .features()
        .iter()
        .map(|f| f.body.as_ref().map(|b| Arc::as_ptr(b) as usize))
        .collect();

    {
        let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());
        a.state
            .borrow_mut()
            .session_mut()
            .commit_focus_parameter(&registry, "crank_deg", 15.0, 90.0, false)
            .expect("fast commit on chained in-place edit part");
    }

    let body_ptrs_after: Vec<Option<usize>> = a
        .state
        .borrow()
        .session()
        .features()
        .iter()
        .map(|f| f.body.as_ref().map(|b| Arc::as_ptr(b) as usize))
        .collect();
    assert_eq!(
        body_ptrs_before, body_ptrs_after,
        "fast commit must not rebuild B-Rep bodies"
    );
    let arm_occ = a
        .state
        .borrow()
        .session()
        .document_feature("rig/arm#1")
        .expect("arm occurrence")
        .clone();
    assert!((arm_occ.placement.spin - 90.0).abs() < 1e-4);
    assert_eq!(
        arm_occ.occurrence().expect("occurrence recipe").definition,
        "arm/body",
        "occurrence recipe must retain resolved definition `arm/body`, not raw alias `arm/f2`"
    );

    let report_after = a
        .call("observe.report", json!({}))
        .expect("observe.report after fast commit must not fail with missing product definition");
    let bom_after = a
        .call("observe.bom", json!({}))
        .expect("observe.bom after fast commit");
    assert_eq!(report_before, report_after);
    assert_eq!(bom_before, bom_after);
}

#[test]
fn focus_mode_suppresses_agent_dock_and_replays_structural_integer_params() {
    let source = r#"use cadio_design::prelude::*;

#[param(range = 1..=6)]
const rib_count: usize = 2;

pub fn flange() -> Part {
    let mut part = Part::new("flange").cylinder("body", 15.0.mm(), 6.0.mm());
    for i in 0..rib_count {
        part = part.box_(&format!("rib_{i}"), 3.0.mm(), 3.0.mm(), 2.0.mm(), 2.0.mm());
    }
    part
}
"#;

    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    a.call("doc.apply_rust_dsl", json!({"source": source}))
        .unwrap();
    // Open Agent dock in Pro mode before switching to Focus.
    a.call("ui.toggle_agent", json!({})).unwrap();
    assert!(a.has("agent:journal"));

    // Switching to Focus must suppress the Agent dock while preserving `agent_open` for Pro.
    a.click("workspace:focus");
    assert!(!a.has("agent:journal"));
    assert!(!a.has("panel:properties"));
    let vp = a.handle("viewport");
    assert!(
        vp.width >= 1438.,
        "Focus viewport must remain full-bleed even when Agent was open: {vp:?}"
    );

    // Structural integer parameter controlling a loop must NOT claim placement-only fast path,
    // and committing it must actually rebuild the topology (2 ribs -> 4 ribs).
    let initial_features = a.state.borrow().session().features().len();
    let fast = a
        .state
        .borrow_mut()
        .session_mut()
        .try_set_focus_parameter_preview("rib_count", 4.0)
        .expect("preview returns Ok(false) for integer param");
    assert!(!fast, "integer loop parameter must not use fast path");

    let undo_before = a.state.borrow().session().undo_depth();
    {
        let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());
        a.state
            .borrow_mut()
            .session_mut()
            .commit_focus_parameter(&registry, "rib_count", 2.0, 4.0, true)
            .expect("structural integer param replays cleanly even if caller passed fast=true");
    }
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 1);
    assert_eq!(
        a.state.borrow().session().features().len(),
        initial_features + 2,
        "replaying rib_count=4 must add 2 ribs to the model"
    );

    // Returning to Pro restores the Agent dock untouched.
    a.click("workspace:pro");
    assert!(a.has("agent:journal"));
}

#[test]
fn focus_commit_restores_preview_when_rewritten_dsl_fails_downstream_range() {
    let source = r#"use cadio_design::prelude::*;

#[param(range = 0.0..180.0)]
const crank_deg: f64 = 30.0;

#[param(range = 0.0..100.0)]
const double_deg: f64 = crank_deg * 2.0;

pub fn base() -> Part {
    Part::new("base").cylinder("body", 10.0.mm(), 8.0.mm())
}

pub fn arm() -> Part {
    Part::new("arm").box_("body", 20.0.mm(), 6.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let b = asm.place(base, Placement::origin()).grounded();
        let a = asm.place(arm, Placement::at_z(8.0.mm()));
        asm.revolute("crank", b.origin(), a.origin())
            .driven(crank_deg);
    })
}
"#;

    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    a.call("doc.apply_rust_dsl", json!({"source": source}))
        .unwrap();

    // Preview crank_deg = 60.0 (valid for crank_deg, but double_deg = 120.0 violates 0..100).
    let fast = a
        .state
        .borrow_mut()
        .session_mut()
        .try_set_focus_parameter_preview("crank_deg", 60.0)
        .expect("preview succeeds");
    assert!(fast);

    let undo_before = a.state.borrow().session().undo_depth();
    {
        let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());
        let err = a
            .state
            .borrow_mut()
            .session_mut()
            .commit_focus_parameter(&registry, "crank_deg", 30.0, 60.0, true)
            .expect_err("downstream range violation must fail commit");
        assert!(err.contains("double_deg"), "unexpected error: {err}");
    }
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before);
    let restored_val = a
        .state
        .borrow()
        .session()
        .evaluated_parameters()
        .get("crank_deg")
        .copied()
        .unwrap_or_default();
    assert!(
        (restored_val - 30.0).abs() < 1e-6,
        "failed commit must restore pre-drag crank_deg=30.0, got {restored_val}"
    );
}

#[test]
fn adaptive_context_rail_filters_by_selection_and_live_measurement_strip_updates() {
    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    let id = a
        .call(
            "doc.create_body",
            json!({"width": 40.0, "height": 30.0, "above": 5.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Enter Focus mode with nothing selected on a non-empty document:
    // left Adaptive Context Rail and empty-doc starter strip are both absent; `+` trigger is shown.
    a.click("workspace:focus");
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("focus:adaptive_rail"));
    assert!(!a.has("focus:empty_starter"));
    assert!(a.has("focus:create_trigger"));
    assert!(!a.has("focus:rail:extrude"));
    assert!(!a.has("focus:measurement_strip"));

    // 1. Select Face: rail filters strictly to Face actions + live face measurement strip.
    a.call("select.face", json!({"entity": id, "index": 0}))
        .unwrap();
    assert!(a.has("focus:adaptive_rail"));
    assert!(a.has("focus:rail:extrude"));
    assert!(a.has("focus:rail:offset"));
    assert!(a.has("focus:rail:sketch"));
    assert!(a.has("focus:rail:measure"));
    assert!(a.has("focus:rail:ask_agent"));
    assert!(!a.has("focus:rail:chamfer"));
    assert!(!a.has("focus:rail:shell"));
    assert!(a.has("focus:measurement_strip"));
    assert!(a.text_count("1 face") > 0);
    assert!(a.text_count("Push / Pull") > 0);

    // 2. Select Edge: rail filters strictly to Edge actions + bidirectional hint in measurement strip.
    {
        let mut wb = a.state.borrow_mut();
        let sel = wb.session_mut().view_mut().selection_mut();
        sel.hover(Some(cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&id),
            kind: cadio_viewer::PickKind::Edge,
            index: 0,
            depth: 0.0,
        }));
        sel.click(false);
    }
    a.frame();
    assert!(a.has("focus:adaptive_rail"));
    assert!(a.has("focus:rail:fillet"));
    assert!(a.has("focus:rail:chamfer"));
    assert!(a.has("focus:rail:variable_fillet"));
    assert!(a.has("focus:rail:measure"));
    assert!(a.has("focus:rail:ask_agent"));
    assert!(!a.has("focus:rail:extrude"));
    assert!(!a.has("focus:rail:sketch"));
    assert!(!a.has("focus:rail:shell"));
    assert!(a.has("focus:measurement_strip"));
    assert!(a.text_count("1 edge") > 0);
    assert!(a.text_count("← Chamfer · Fillet →") > 0);

    // 3. Select Body: rail filters strictly to Body actions + body volume/area readout.
    a.call("select.entity", json!({"entity": id})).unwrap();
    assert!(a.has("focus:adaptive_rail"));
    assert!(a.has("focus:rail:move"));
    assert!(a.has("focus:rail:fillet"));
    assert!(a.has("focus:rail:shell"));
    assert!(a.has("focus:rail:measure"));
    assert!(a.has("focus:rail:ask_agent"));
    assert!(!a.has("focus:rail:extrude"));
    assert!(!a.has("focus:rail:chamfer"));
    assert!(a.has("focus:measurement_strip"));
    assert!(a.text_count("mm³") > 0);

    // 4. Switching back to Pro hides the Focus Adaptive Context Rail while preserving selection.
    a.click("workspace:pro");
    assert!(!a.has("focus:adaptive_rail"));
}

#[test]
fn focus_adaptive_rail_shortcuts_dispatch_contextual_actions() {
    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    let id = a
        .call(
            "doc.create_body",
            json!({"width": 40.0, "height": 30.0, "above": 5.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.click("workspace:focus");

    // Select Edge: pressing `c` must start Chamfer (NOT `doc.begin_cylinder`),
    // and pressing `f` must open Fillet task (NOT `view.fit`).
    {
        let mut wb = a.state.borrow_mut();
        let sel = wb.session_mut().view_mut().selection_mut();
        sel.hover(Some(cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&id),
            kind: cadio_viewer::PickKind::Edge,
            index: 0,
            depth: 0.0,
        }));
        sel.click(false);
    }
    a.frame();

    assert!(a.keyboard_chord("c"));
    assert!(
        a.handle("task:chamfer").width > 0.0,
        "`c` with edge selected in Focus mode must open Chamfer in Focus Task Card"
    );
    assert!(a.state.borrow().session().pending().is_none());

    // Escape chamfer, then press `f` -> Fillet task in Focus Task Card.
    a.call("ui.escape", json!({})).unwrap();
    assert!(a.keyboard_chord("f"));
    assert_eq!(
        a.handle("task:commit").command.as_deref(),
        Some("ui.task_commit"),
        "`f` with edge selected in Focus mode must start Fillet task, not view.fit"
    );

    // Cancel task, select Face, press `e` -> Push / Pull.
    a.call("ui.task_cancel", json!({})).unwrap();
    a.call("select.face", json!({"entity": id, "index": 0}))
        .unwrap();
    assert!(a.keyboard_chord("e"));
    assert!(
        a.handle("task:push_pull").width > 0.0,
        "`e` with face selected in Focus mode must open Push/Pull in Focus Task Card"
    );
}

#[test]
fn focus_measure_task_card_close_and_dirty_switcher_close_behave_cleanly() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let id = a
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 20.0, "above": 5.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.call("select.face", json!({"entity": id, "index": 0}))
        .unwrap();

    // Open Measure-only Focus Task Card and close it via its close button:
    // measure must turn off while preserving the active selection.
    a.call("ui.toggle_measure", json!({})).unwrap();
    a.frame();
    assert!(a.handle("focus:task_card:close").width > 0.0);
    a.click("focus:task_card:close");
    assert!(
        !a.has("focus:task_card"),
        "closing a measure-only task card must dismiss the card"
    );
    assert!(
        !a.state
            .borrow()
            .session()
            .view()
            .selection()
            .picks()
            .is_empty(),
        "closing a measure-only task card must preserve selection"
    );

    // Open switcher on a dirty document and request close: switcher must dismiss so
    // the close confirmation buttons are unobstructed.
    a.call("ui.switcher", json!({})).unwrap();
    a.frame();
    assert!(a.has("appbar:tab:close:0"));
    a.click("appbar:tab:close:0");
    assert!(
        !a.has("switcher:new_tab"),
        "switcher must dismiss when close confirmation opens"
    );
    assert!(a.handle("confirm:close").width > 0.0);
}

#[test]
fn focus_progressive_full_feature_micro_bar_parts_history_and_starter_rail() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    assert!(a.state.borrow().focus_mode());

    // 1. Blank document (0 bodies) hides left Adaptive Context Rail, shows quiet bottom starter
    //    strip and mid-left `+` Create trigger, and starts a Box task in 1 click.
    assert!(!a.has("focus:adaptive_rail"));
    assert!(a.has("focus:create_trigger"));
    assert!(a.has("focus:empty_starter"));
    assert!(a.has("focus:empty_starter:sketch"));
    assert!(a.has("focus:empty_starter:box"));
    assert!(a.has("focus:empty_starter:cylinder"));
    assert!(a.has("focus:empty_starter:import_step"));
    a.click("focus:empty_starter:box");
    assert!(
        a.has("focus:task_card"),
        "clicking Box in empty-doc starter strip must open the Focus Task Card without switching to Pro"
    );
    assert!(!a.has("focus:empty_starter"));
    assert!(a.state.borrow().focus_mode());
    a.call("ui.task_commit", json!({})).unwrap();
    a.frame();
    assert!(
        !a.has("focus:empty_starter"),
        "empty-doc starter strip must disappear once a body exists"
    );
    assert!(!a.has("focus:adaptive_rail"));
    let second = a
        .call(
            "doc.create_cylinder",
            json!({"radius": 8.0, "height": 14.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.frame();

    // 2. Compact 4-icon Viewport Inspection Micro-Bar sits inline next to Iso|Top|Front|Fit.
    let fit = a.handle("compass:fit");
    let rt = a.handle("focus:view:rt");
    let sec = a.handle("focus:view:section");
    let exp = a.handle("focus:view:explode");
    let meas = a.handle("focus:view:measure");
    assert!(fit.x < rt.x && rt.x < sec.x && sec.x < exp.x && exp.x < meas.x);
    let views_before = a.handle("viewport:views");

    // Studio RT toggle
    a.click("focus:view:rt");
    assert_eq!(
        a.state.borrow().session().view().render_mode(),
        cadio_viewer::RenderMode::StudioRt
    );
    a.click("focus:view:rt");
    assert_eq!(
        a.state.borrow().session().view().render_mode(),
        cadio_viewer::RenderMode::Interactive
    );

    // Section popover opens directly below without shifting viewport:views layout.
    a.click("focus:view:section");
    assert!(a.has("focus:section_popover"));
    assert!(a.has("focus:section:slider"));
    let views_during_sec = a.handle("viewport:views");
    assert!((views_during_sec.y - views_before.y).abs() < 0.5);
    assert!(a.handle("focus:section_popover").y >= views_before.y + views_before.height);

    // Explode popover opens directly below without shifting layout and supersedes Section popover.
    a.click("focus:view:explode");
    assert!(a.has("focus:explode_popover"));
    assert!(a.has("focus:explode:slider"));
    assert!(!a.has("focus:section_popover"));
    let views_during_exp = a.handle("viewport:views");
    assert!((views_during_exp.y - views_before.y).abs() < 0.5);
    a.click("focus:explode:close");
    assert!(!a.has("focus:explode_popover"));
    a.click("focus:section:close");
    assert!(!a.has("focus:section_popover"));

    // 3. Collapsed-by-default floating Parts & History cards + strict mutual exclusion.
    assert!(!a.has("focus:parts_card"));
    assert!(!a.has("focus:history_card"));
    let parts_btn = a.handle("workspace:parts");
    let hist_btn = a.handle("workspace:history_panel");
    let params_btn = a.handle("workspace:parameters");
    assert!(parts_btn.x < hist_btn.x && hist_btn.x < params_btn.x);

    // Open Parts card: verify visibility eye toggle & isolate toggle.
    a.click("workspace:parts");
    assert!(a.has("focus:parts_card"));
    assert!(a.has("focus:parts:filter"));
    let vis_handle = format!("focus:parts:vis:{second}");
    let iso_handle = format!("focus:parts:iso:{second}");
    assert!(a.has(&vis_handle));
    assert!(a.has(&iso_handle));
    a.click(&vis_handle);
    assert!(
        a.state
            .borrow()
            .session()
            .document_feature(&second)
            .unwrap()
            .hidden
    );
    a.click(&vis_handle);
    assert!(
        !a.state
            .borrow()
            .session()
            .document_feature(&second)
            .unwrap()
            .hidden
    );
    a.click(&iso_handle);
    assert_eq!(
        a.state.borrow().session().view().isolated(),
        Some(second.as_str())
    );
    assert!(a.has("focus:parts:unisolate"));
    a.click("focus:parts:unisolate");
    assert_eq!(a.state.borrow().session().view().isolated(), None);

    // Opening History closes Parts (mutual exclusion) and supports click-to-rollback.
    a.click("workspace:history_panel");
    assert!(a.has("focus:history_card"));
    assert!(!a.has("focus:parts_card"));
    assert_eq!(a.state.borrow().session().rollback(), 2);
    a.click("focus:history:step:0");
    assert_eq!(a.state.borrow().session().rollback(), 1);
    assert!(a.text_count("Rolled back") > 0);
    a.click("focus:history:latest");
    assert_eq!(a.state.borrow().session().rollback(), 2);

    // Mutual exclusion across Parameters, Share, Palette, Switcher, and Measure Task Card.
    a.click("workspace:parameters");
    assert!(a.has("focus:parameters_drawer"));
    assert!(!a.has("focus:history_card"));

    a.press("appbar:share").unwrap();
    assert!(!a.has("focus:parameters_drawer"));

    a.click("workspace:parts");
    assert!(a.has("focus:parts_card"));
    a.click("focus:view:measure");
    assert!(a.has("focus:task_card"));
    assert!(!a.has("focus:parts_card"));

    // Clicking History while Measure Task Card is open dismisses Task Card and opens History.
    a.click("workspace:history_panel");
    assert!(a.has("focus:history_card"));
    assert!(!a.has("focus:task_card"));

    a.call("ui.escape", json!({})).unwrap();
    assert!(!a.has("focus:history_card"));
}

#[test]
fn focus_sketch_on_face_entry_toolbar_and_exit_with_zero_pro_chrome() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let id = a
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 20.0, "above": 5.0, "below": 1.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Select planar face in Focus Mode and press `S` to enter Sketch on Face.
    assert!(
        a.has("viewport:compass"),
        "3D compass must be visible in Focus Mode before entering Sketch"
    );
    a.call("select.face", json!({"entity": id, "index": 0}))
        .unwrap();
    a.frame();
    assert!(
        a.handle("focus:rail:sketch").width > 0.0,
        "Face Adaptive Rail must expose Sketch [S] for a selected planar face"
    );

    assert!(a.keyboard_chord("s"));
    a.frame();
    let sketch = a.call("observe.sketch", json!({})).unwrap();
    assert!(
        sketch["tool"].is_string(),
        "pressing `S` with a planar face selected must enter Sketch mode: {sketch}"
    );
    assert!(
        a.state.borrow().focus_mode(),
        "Sketch on Face must stay in Focus Mode"
    );
    assert!(
        !a.has("viewport:compass"),
        "3D compass must hide during active Focus Sketch mode so top-left Sketch HUD never collides"
    );

    // Compact floating 0px Swiss Sketch toolbar must render with zero Pro chrome.
    for handle in [
        "focus:sketch_bar",
        "focus:sketch:rect",
        "focus:sketch:circle",
        "focus:sketch:line",
        "focus:sketch:constraint",
        "focus:sketch:cancel",
        "focus:sketch:finish",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "Focus Sketch toolbar control `{handle}` must be visible"
        );
    }
    assert!(
        !a.has("sketch:bar"),
        "Pro sketch bar must remain hidden in Focus Mode"
    );
    assert!(
        !a.has("viewport:nav"),
        "Pro bottom nav strip must remain hidden in Focus Mode"
    );
    assert!(
        !a.has("browser"),
        "Pro browser dock must remain hidden in Focus Mode"
    );

    // Switch tools and toggle Constraint via toolbar clicks.
    a.click("focus:sketch:rect");
    assert_eq!(a.call("observe.sketch", json!({})).unwrap()["tool"], "rect");
    a.click("focus:sketch:circle");
    assert_eq!(
        a.call("observe.sketch", json!({})).unwrap()["tool"],
        "circle"
    );
    let auto_before = a.call("observe.sketch", json!({})).unwrap()["auto_constrain"].as_bool();
    a.click("focus:sketch:constraint");
    assert_ne!(
        a.call("observe.sketch", json!({})).unwrap()["auto_constrain"].as_bool(),
        auto_before
    );

    // Finish Sketch on empty draft exits cleanly back to Focus Mode.
    a.click("focus:sketch:finish");
    a.frame();
    assert!(
        a.call("observe.sketch", json!({})).unwrap()["tool"].is_null(),
        "Finish Sketch must exit Sketch mode cleanly"
    );
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("focus:sketch_bar"));
    assert!(
        a.has("viewport:compass"),
        "3D compass must reappear after exiting Focus Sketch mode"
    );

    // One-click entry via the Face Adaptive Rail `Sketch` button and `Esc` exit.
    a.call("select.face", json!({"entity": id, "index": 0}))
        .unwrap();
    a.frame();
    a.click("focus:rail:sketch");
    a.frame();
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_string());
    assert!(a.handle("focus:sketch_bar").width > 0.0);
    assert!(!a.has("viewport:compass"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();
    assert!(a.call("observe.sketch", json!({})).unwrap()["tool"].is_null());
    assert!(a.has("viewport:compass"));
}

#[test]
fn focus_parts_filtering_status_bar_real_filename_and_joint_tag_sdk_act() {
    let source = r#"use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 30.0;

const CRANK_THROW: f64 = 13.0;

pub fn crankcase_half() -> Part {
    Part::build("crankcase_half", |p| {
        p.tube("case_body", 20.0.mm(), 14.0.mm(), 8.0.mm());
    })
}

pub fn crankcase_skirt() -> Part {
    Part::new("crankcase_skirt").box_("body", 6.0.mm(), 4.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn crank_arm() -> Part {
    Part::new("crank_arm").box_("body", CRANK_THROW.mm(), 4.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn radial5() -> Assembly {
    Assembly::build("radial5", |asm| {
        let h1 = asm.place(crankcase_half, Placement::origin()).grounded();
        let _h2 = asm.place(crankcase_half, Placement::at_z(12.0.mm()));
        asm.place(crankcase_skirt, Placement::at_x(24.0.mm()));
        asm.place(crankcase_skirt, Placement::at_x(34.0.mm()));
        asm.place(crankcase_skirt, Placement::at_x(44.0.mm()));
        let arm = asm.place(crank_arm, Placement::at_z(8.0.mm()));
        asm.revolute("crank", h1.origin(), arm.origin())
            .driven(crank_deg);
    })
}
"#;

    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call("doc.apply_rust_dsl", json!({"source": source}))
        .unwrap();
    a.state
        .borrow_mut()
        .session_mut()
        .set_path(Some("/tmp/examples/radial_5_aircraft_engine.rs".into()));
    a.frame();

    // 1. Parameters card displays real source file basename (not synthesized `radial5.rs`).
    a.click("workspace:parameters");
    assert!(a.has("focus:parameters_drawer"));
    assert!(
        a.text_count("radial_5_aircraft_engine.rs") > 0,
        "Parameters header must show real file basename"
    );
    assert_eq!(a.text_count("radial5.rs"), 0);

    // 2. Resting 3D joint leader tag is discoverable & clickable via `ui.sdk_act` without mouse clicks.
    let snap = a.sdk_call("ui.sdk_snapshot", json!({})).unwrap();
    let snap_text = snap.to_string();
    assert!(
        snap_text.contains("Edit joint value (↻ 30.0° ↔)"),
        "resting joint leader tag must be discoverable in `ui.sdk_snapshot`: {snap_text}"
    );
    let press_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.joint:leader_tag_open", "action": "press"}]}),
        )
        .expect("sdk_act press on cadio.joint:leader_tag_open must succeed");
    assert_eq!(press_out["ok"], json!(true), "press_out: {press_out}");
    a.frame();
    let inline_snap = a
        .sdk_call("ui.sdk_snapshot", json!({}))
        .unwrap()
        .to_string();
    assert!(
        inline_snap.contains("\"label\":\"Joint value\""),
        "pressing leader_tag_open must mount inline `Joint value` number-field: {inline_snap}"
    );
    let undo_before_joint = a.state.borrow().session().undo_depth();
    let set_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.joint:leader_tag", "action": "setValue", "args": [120.0]}]}),
        )
        .expect("sdk_act setValue on inline joint tag must succeed");
    assert_eq!(set_out["ok"], json!(true), "set_out: {set_out}");
    a.frame();
    assert_eq!(
        a.state.borrow().session().undo_depth(),
        undo_before_joint + 1
    );
    let angle = a
        .state
        .borrow()
        .session()
        .evaluated_parameters()
        .get("crank_deg")
        .copied()
        .unwrap_or_default();
    assert!((angle - 120.0).abs() < 1e-3, "expected 120.0°, got {angle}");

    // 3. Parts card excludes hidden template prototypes (6 placed parts, not 9), strips `/case_body`,
    //    assigns `#1`/`#2` instance indices, and updates filtered count (`2 / 6`).
    a.click("workspace:parts");
    assert!(a.has("focus:parts_card"));
    assert!(a.text_count("6") > 0, "unfiltered Parts header must show 6");
    assert!(a.text_count("crankcase_half #1") > 0);
    assert!(a.text_count("crankcase_half #2") > 0);
    assert!(a.text_count("crankcase_skirt #1") > 0);
    assert!(a.text_count("crankcase_skirt #3") > 0);
    assert_eq!(
        a.text_count("crankcase_half/case_body"),
        0,
        "Parts card must not leak `/case_body` suffix"
    );

    let filter_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:parts:filter", "action": "setQuery", "args": ["half"]}]}),
        )
        .expect("filter Parts list");
    assert_eq!(filter_out["ok"], json!(true), "filter_out: {filter_out}");
    a.frame();
    assert!(
        a.text_count("2 / 6") > 0,
        "filtered Parts header must display `2 / 6`"
    );

    // 4. Focus status bar keeps displaying declared `crank_deg` after `doc.set_hidden` (never `CRANK_THROW`).
    assert!(a.text_count("crank_deg 120.0°") > 0);
    assert_eq!(a.text_count("CRANK_THROW"), 0);
    let hide_id = a
        .state
        .borrow()
        .session()
        .features()
        .iter()
        .find(|f| f.occurrence().is_some() && !f.hidden)
        .map(|f| f.id.clone())
        .expect("placed occurrence");
    a.call("doc.set_hidden", json!({"id": hide_id, "hidden": true}))
        .unwrap();
    a.frame();
    assert!(
        a.text_count("crank_deg 120.0°") > 0,
        "Focus status bar must preserve declared `crank_deg` after `doc.set_hidden`"
    );
    assert_eq!(
        a.text_count("CRANK_THROW"),
        0,
        "internal non-`#[param]` constant `CRANK_THROW` must never leak into Focus status bar"
    );
    a.call(
        "doc.set_parameter",
        json!({"name": "crank_deg", "expr": "45.0"}),
    )
    .unwrap();
    a.frame();
    assert!(
        a.text_count("crank_deg 45.0°") > 0,
        "Focus status bar must reflect updated `crank_deg` after `doc.set_hidden` + `doc.set_parameter`"
    );
    assert_eq!(a.text_count("CRANK_THROW"), 0);

    // 5. Suppressing a feature on a mated assembly (`commit_assembly_edit`) must also preserve
    //    declared `crank_deg` instead of clearing `declared_params` and leaking `CRANK_THROW`.
    let suppress_id = a
        .state
        .borrow()
        .session()
        .features()
        .iter()
        .find(|f| f.occurrence().is_some() && !f.suppressed && f.id.contains("crankcase_skirt"))
        .map(|f| f.id.clone())
        .expect("placed skirt occurrence");
    a.call(
        "doc.set_suppressed",
        json!({"id": suppress_id, "suppressed": true}),
    )
    .unwrap();
    a.frame();
    assert!(
        a.text_count("crank_deg 45.0°") > 0,
        "Focus status bar must preserve declared `crank_deg` after `doc.set_suppressed` on mated assembly"
    );
    assert_eq!(a.text_count("CRANK_THROW"), 0);
}
