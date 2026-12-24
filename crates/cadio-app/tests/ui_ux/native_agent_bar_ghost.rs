use crate::native_gestures::Mounted;
use cadio_app::session::program::save;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;
use std::path::PathBuf;

struct TempPatch(PathBuf);
impl TempPatch {
    fn new(tag: &str) -> Self {
        Self(std::env::temp_dir().join(format!(
            "cadio-agent-ghost-{tag}-{}-{}.cadio",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )))
    }
    fn write_text(&self, text: &str) {
        std::fs::write(&self.0, text).unwrap();
    }
}
impl Drop for TempPatch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn focus_agent_bar_resting_to_expanded_via_click_cmd_i_and_escape() {
    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    a.call("doc.create_body", json!({})).unwrap();

    // Enter Focus mode: resting single-line 32px Agent Bar is visible by default.
    a.click("workspace:focus");
    assert!(a.state.borrow().focus_mode());
    assert!(!a.state.borrow().agent_bar_expanded());
    assert!(a.has("agent_bar:resting"));
    assert!(!a.has("agent_bar:expanded"));

    let resting_bounds = a.handle("agent_bar:resting");
    assert!(
        (resting_bounds.height - cadio_app::shell_nsh::agent_bar::RESTING_HEIGHT).abs() <= 1.5,
        "resting bar must be 32px tall, got {resting_bounds:?}"
    );

    // Clicking resting bar expands it.
    a.click("agent_bar:resting");
    assert!(a.state.borrow().agent_bar_expanded());
    assert!(a.has("agent_bar:expanded"));
    assert!(a.has("agent_bar:input"));
    assert!(!a.has("agent_bar:resting"));

    // Escape collapses back to resting without mutating the document.
    let escaped = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(escaped["escaped"], "agent_bar");
    assert!(!a.state.borrow().agent_bar_expanded());
    assert!(a.has("agent_bar:resting"));
    assert!(!a.has("agent_bar:expanded"));

    // ⌘I / Ctrl+I toggles expanded -> resting.
    assert!(a.keyboard_chord("mod+i"));
    assert!(a.state.borrow().agent_bar_expanded());
    assert!(a.has("agent_bar:expanded"));

    assert!(a.keyboard_chord("mod+i"));
    assert!(!a.state.borrow().agent_bar_expanded());
    assert!(a.has("agent_bar:resting"));
}

#[test]
fn agent_bar_attaches_selection_context_and_source_line_automatically() {
    let source = r#"use cadio_design::prelude::*;

#[param(range = 10.0..=60.0)]
const width: Length = 30.0.mm();

pub fn bracket() -> Part {
    Part::new("bracket").box_("plate", width, 20.0.mm(), 3.0.mm(), 3.0.mm())
}
"#;
    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    a.call("doc.apply_rust_dsl", json!({"source": source}))
        .unwrap();
    a.click("workspace:focus");
    a.click("agent_bar:resting");

    // Select a face on the first feature.
    let first_id = a.state.borrow().session().features()[0].id.clone();
    a.call("select.face", json!({"entity": first_id, "index": 0}))
        .unwrap();

    let ctx = a
        .state
        .borrow()
        .agent_bar_selection_context()
        .expect("selection context attached");
    assert_eq!(ctx.entity_id, first_id);
    assert!(
        ctx.display_badge.contains("@face#0"),
        "expected @face#0 in badge, got {}",
        ctx.display_badge
    );
    assert!(
        ctx.source_location
            .as_deref()
            .is_some_and(|loc| loc.contains(".rs:")),
        "expected .rs:line source location, got {:?}",
        ctx.source_location
    );
    assert!(a.has("agent_bar:context_badge"));

    // Select an edge and confirm badge updates to @edge#0.
    {
        let mut wb = a.state.borrow_mut();
        let sel = wb.session_mut().view_mut().selection_mut();
        sel.hover(Some(cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&first_id),
            kind: cadio_viewer::PickKind::Edge,
            index: 0,
            depth: 0.0,
        }));
        sel.click(false);
    }
    a.frame();
    let edge_ctx = a
        .state
        .borrow()
        .agent_bar_selection_context()
        .expect("edge selection context attached");
    assert!(
        edge_ctx.display_badge.contains("@edge#0"),
        "expected @edge#0 in badge, got {}",
        edge_ctx.display_badge
    );

    // Submitting a prompt attaches selection context without mutating document revision.
    let rev_before = a.state.borrow().session().revision();
    let submitted = a
        .state
        .borrow_mut()
        .submit_agent_bar_prompt("add 2mm fillet");
    assert!(submitted);
    assert_eq!(a.state.borrow().session().revision(), rev_before);
}

#[test]
fn ghost_preview_accept_is_atomic_single_undo_and_reject_has_zero_side_effects() {
    let tmp = super::tab_contract::TempDirGuard::new("agent-bar-ghost");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
        a.call(
            "doc.create_body",
            json!({"name": "base_plate", "width": 30., "height": 20., "above": 5., "below": 2.}),
        )
        .unwrap();
        a.click("workspace:focus");

        // Build a proposed patch on a separate shadow Workbench: keep base_plate + add boss_rib.
        let base_text = save(a.state.borrow().session()).to_text();
        let mut shadow = Workbench::new();
        shadow
            .call(
                "doc.create_body",
                json!({"name": "base_plate", "width": 30., "height": 20., "above": 5., "below": 2.}),
            )
            .unwrap();
        shadow
            .call(
                "doc.create_body",
                json!({"name": "boss_rib", "width": 10., "height": 8., "above": 12., "below": 2.}),
            )
            .unwrap();
        let patch_file = TempPatch::new("add-rib");
        patch_file.write_text(&save(shadow.session()).to_text());

        let rev_before = a.state.borrow().session().revision();
        let undo_before = a.state.borrow().session().undo_depth();

        // Propose patch: live document is untouched, Swiss Ghost Preview bar auto-expands.
        a.call("doc.patch", json!({"path": patch_file.0})).unwrap();
        assert_eq!(a.state.borrow().session().revision(), rev_before);
        assert_eq!(a.state.borrow().session().undo_depth(), undo_before);
        assert_eq!(save(a.state.borrow().session()).to_text(), base_text);
        assert!(a.has("agent_bar:expanded"));
        assert!(a.has("agent_bar:ghost_strip"));
        assert!(a.has("agent_bar:patch_accept"));
        assert!(a.has("agent_bar:patch_reject"));
        assert!(a.has("agent_bar:patch_refine"));
        assert!(a.text_count("+1 ADDED") > 0);
        assert!(a.text_count("0 CLASHES · 1 UNDO") > 0);

        // Refine keeps Ghost Preview open and switches composer into refine mode.
        a.click("agent_bar:patch_refine");
        assert!(a.has("agent_bar:ghost_strip"));

        // Reject discards Ghost Preview with zero side effects.
        a.click("agent_bar:patch_reject");
        assert!(!a.has("agent_bar:ghost_strip"));
        assert_eq!(a.state.borrow().session().revision(), rev_before);
        assert_eq!(a.state.borrow().session().undo_depth(), undo_before);
        assert_eq!(save(a.state.borrow().session()).to_text(), base_text);

        // Re-propose and Accept: applies atomically in ONE undo step and clears Ghost Preview.
        a.call("doc.patch", json!({"path": patch_file.0})).unwrap();
        assert!(a.has("agent_bar:ghost_strip"));
        a.click("agent_bar:patch_accept");
        assert!(!a.has("agent_bar:ghost_strip"));
        assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 1);
        assert_eq!(a.state.borrow().session().features().len(), 2);
        assert_eq!(a.state.borrow().session().features()[1].name, "boss_rib");

        // One single undo restores exact pre-patch state.
        a.call("doc.undo", json!({})).unwrap();
        assert_eq!(save(a.state.borrow().session()).to_text(), base_text);
    });
}

#[test]
fn refused_patch_surfaces_typed_refusal_strip_without_mutating_live_document() {
    let mut a = Mounted::sized(Workbench::new(), 1440., 900.);
    a.call("doc.create_body", json!({"name": "intact"}))
        .unwrap();
    a.click("workspace:focus");

    let base_text = save(a.state.borrow().session()).to_text();
    let rev_before = a.state.borrow().session().revision();
    let undo_before = a.state.borrow().session().undo_depth();

    let broken_patch = TempPatch::new("invalid-patch");
    broken_patch.write_text("not valid cadio document syntax {{{");

    let err = a.call("doc.patch", json!({"path": broken_patch.0}));
    assert!(err.is_err(), "corrupted patch must be refused");

    // Live document is completely untouched, and typed RefusalCard is surfaced in Agent Bar.
    assert_eq!(a.state.borrow().session().revision(), rev_before);
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before);
    assert_eq!(save(a.state.borrow().session()).to_text(), base_text);
    assert!(a.has("agent_bar:expanded"));
    assert!(a.has("agent_bar:refusal_strip"));
    assert!(a.text_count("REFUSED") > 0);
}
