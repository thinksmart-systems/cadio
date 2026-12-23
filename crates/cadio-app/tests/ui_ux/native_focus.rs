use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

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
    assert!(a.text_count("PARAMETERS") > 0);
    assert!(a.text_count("READ-ONLY") > 0);

    // 1. Placement-only drag fast path: multiple preview ticks push ZERO undo checkpoints.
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

    // Release commits EXACTLY ONE atomic undo step + rewrites `.rs` literal preserving comments.
    {
        let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());
        a.state
            .borrow_mut()
            .session_mut()
            .commit_focus_parameter(&registry, "crank_deg", 30.0, 120.0, true)
            .expect("commit fast parameter");
    }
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
