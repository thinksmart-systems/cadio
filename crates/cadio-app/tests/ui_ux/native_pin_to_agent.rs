//! Headless UI/UX integration tests for Viewport Pin-to-Agent spatial annotations:
//! - Positive control: activating Pin mode, clicking a placed assembly occurrence face in a Rust
//!   DSL design resolves `(entity_id, face_id)` via the GPU ID buffer, joins it with the exact
//!   `.rs` `SourceLocation` (not an unrelated parameter line), and delivers the structured
//!   `PinAnnotation` payload to the Agent Bar and observable Agent channel (`observe.ui` &
//!   `agent.status`).
//! - Negative control: clicking empty viewport background in Pin mode refuses cleanly with
//!   `PinRefusal::EmptyBackground`, surfaces the refusal in the shell, fabricates zero topology
//!   targets, and dispatches zero annotation payloads.

use crate::native_gestures::Mounted;
use cadio_app::agent::PinRefusal;
use cadio_app::shell_nsh::state::Workbench;
use cadio_viewer::{SceneEntity, Vec3};
use nsh_core::{EventKind, EventPayload, PressEvent, keymap::Modifiers, prelude::*};
use serde_json::json;

const PIN_ASSEMBLY_DSL: &str = r#"use cadio_design::prelude::*;

#[param(range = 10.0..=50.0)]
const lug_width: Length = 22.0.mm();

pub fn mount_lug() -> Part {
    Part::new("mount_lug").box_("body", lug_width, 18.0.mm(), 4.0.mm(), 4.0.mm())
}

pub fn bracket_rig() -> Result<Assembly, String> {
    let mut asm = Assembly::new("bracket_rig");
    asm = asm.place("mount_lug", Placement::at(mm(-28.0), mm(0.0), mm(0.0)), 1)?;
    asm = asm.place("mount_lug", Placement::at(mm(28.0), mm(0.0), mm(0.0)), 1)?;
    Ok(asm)
}
"#;

fn click_viewport_point(app: &mut Mounted, x: f32, y: f32) {
    let viewport = app.handle("viewport");
    let local = point(px(x), px(y));
    let page = point(px(viewport.x + x), px(viewport.y + y));
    let modifiers = Modifiers::default();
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

fn project_top_face_center(entity: &SceneEntity, wb: &Workbench) -> Option<([f32; 2], u32)> {
    let view = wb.session().view();
    let camera = view.camera();
    let viewport = view.viewport();
    for (piece, ring) in entity.faces.iter().enumerate() {
        let Some(normal) = entity.face_normals.get(piece).copied() else {
            continue;
        };
        if normal.z <= 0.85 || ring.len() < 3 {
            continue;
        }
        let centre =
            ring.iter().copied().fold(Vec3::ZERO, |acc, p| acc + p) * (1.0 / ring.len() as f32);
        let projected = camera.project(centre, viewport)?;
        let owner = entity.face_owners.get(piece).copied().unwrap_or(piece) as u32;
        return Some(([projected.screen.x, projected.screen.y], owner));
    }
    None
}

#[test]
fn pin_mode_resolves_occurrence_face_via_gpu_joins_rs_source_and_delivers_to_agent() {
    if cadio_app::gpu::Renderer::new(64, 64).is_none() {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    }

    let mut a = Mounted::sized_focus(Workbench::new(), 1200., 800.);
    a.call("doc.apply_rust_dsl", json!({ "source": PIN_ASSEMBLY_DSL }))
        .expect("evaluate assembly Rust DSL");
    a.call("view.named", json!({ "name": "iso" }))
        .expect("iso view");
    a.call("view.fit", json!({})).expect("fit assembly");
    a.frame();

    // Activate viewport Pin mode from the Focus Agent Bar button.
    assert!(a.has("agent_bar:pin_mode"));
    a.click("agent_bar:pin_mode");
    assert!(a.state.borrow().pin_mode());
    assert_eq!(a.call("observe.ui", json!({})).unwrap()["pin_mode"], true);

    // Pick the second placed occurrence (`+28mm` mount_lug) via real viewport click.
    let (target_entity_id, click_pt, expected_face) = {
        let wb = a.state.borrow();
        let scene = wb.session().scene();
        let visible: Vec<&SceneEntity> =
            scene.iter().filter(|e| cadio_app::gpu::drawn(e)).collect();
        assert_eq!(visible.len(), 2, "two placed occurrences must be visible");
        let second = visible[1];
        let (pt, face) = project_top_face_center(second, &wb).expect("project top face");
        (second.id.to_string(), pt, face)
    };

    let expected_place_line = PIN_ASSEMBLY_DSL
        .lines()
        .enumerate()
        .find_map(|(idx, line)| line.contains("mm(28.0)").then_some((idx + 1) as u32))
        .expect("second place line in fixture");

    click_viewport_point(&mut a, click_pt[0], click_pt[1]);

    // GPU ID-buffer pass must have executed (zero CPU `pick_at` fallback).
    assert!(
        a.state.borrow().gpu_pin_pick_passes() >= 1,
        "Pin click must resolve through the GPU ID buffer"
    );

    let active_pin = a
        .state
        .borrow()
        .active_pin_target()
        .cloned()
        .expect("GPU pick must produce an active PinTarget");
    assert_eq!(active_pin.entity_id, target_entity_id);
    assert_eq!(active_pin.face_id, expected_face);
    assert!(
        active_pin.topology_face_id.is_some(),
        "kernel solid face must resolve persistent topology_face_id"
    );
    assert!(
        active_pin.occurrence_definition.is_some(),
        "placed occurrence pin must carry its owning definition id"
    );
    let source_loc = active_pin
        .source_location
        .as_ref()
        .expect("Rust DSL occurrence pin must join with SourceLocation");
    assert!(
        source_loc.file.ends_with(".rs"),
        "source location file must be .rs, got {:?}",
        source_loc
    );
    assert_eq!(
        source_loc.line, expected_place_line,
        "pin must resolve exact occurrence placement line ({expected_place_line}), not an unrelated const line"
    );

    // Agent Bar auto-expands with structured pin strip & badge.
    assert!(a.has("agent_bar:expanded"));
    assert!(a.has("agent_bar:pin_strip"));
    assert!(a.has("agent_bar:pin_badge"));

    // Submit user comment and verify structured PinAnnotation reaches Agent bar + observable state
    // without mutating document revision.
    let rev_before = a.state.borrow().session().revision();
    let comment = "add 2mm fillet around this mounting face";
    assert!(
        a.state.borrow_mut().submit_agent_bar_prompt(comment),
        "submitting comment with active pin target must succeed"
    );
    a.frame();

    assert_eq!(
        a.state.borrow().session().revision(),
        rev_before,
        "pinning and commenting must not mutate document revision"
    );
    assert!(
        a.state.borrow().active_pin_target().is_none(),
        "pending pin target clears after dispatch"
    );

    let annotations = a.state.borrow().pin_annotations().to_vec();
    assert_eq!(annotations.len(), 1);
    let sent = &annotations[0];
    assert_eq!(sent.entity_id, target_entity_id);
    assert_eq!(sent.face_id, expected_face);
    assert_eq!(sent.source_location.as_ref(), Some(source_loc));
    assert_eq!(sent.comment, comment);

    // Structured payload is observable via both `observe.ui` and `agent.status`.
    let ui_info = a.call("observe.ui", json!({})).unwrap();
    assert_eq!(ui_info["pin_annotations"][0]["entity_id"], target_entity_id);
    assert_eq!(ui_info["pin_annotations"][0]["face_id"], expected_face);
    assert_eq!(
        ui_info["pin_annotations"][0]["source_location"]["line"],
        expected_place_line
    );
    assert_eq!(ui_info["pin_annotations"][0]["comment"], comment);

    let agent_status = a.call("agent.status", json!({})).unwrap();
    assert_eq!(
        agent_status["pin_annotations"][0]["entity_id"],
        target_entity_id
    );
    assert_eq!(agent_status["pin_annotations"][0]["face_id"], expected_face);
    assert_eq!(agent_status["pin_annotations"][0]["comment"], comment);
}

#[test]
fn pin_mode_empty_background_refuses_cleanly_without_dispatching_annotation() {
    if cadio_app::gpu::Renderer::new(64, 64).is_none() {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    }

    let mut a = Mounted::sized_focus(Workbench::new(), 1200., 800.);
    a.call(
        "doc.create_body",
        json!({ "width": 16.0, "height": 16.0, "above": 4.0, "below": 4.0 }),
    )
    .expect("create body");
    a.call("view.named", json!({ "name": "front" }))
        .expect("front view");
    a.call("view.fit", json!({})).expect("fit body");
    a.frame();

    let rev_before = a.state.borrow().session().revision();
    a.click("agent_bar:pin_mode");
    assert!(a.state.borrow().pin_mode());

    // Click empty background corner pixel in Pin mode.
    click_viewport_point(&mut a, 8.0, 8.0);

    assert!(
        a.state.borrow().gpu_pin_pick_passes() >= 1,
        "empty background miss must be decided by GPU ID buffer"
    );
    assert!(
        a.state.borrow().active_pin_target().is_none(),
        "empty background click must never fabricate a topology target"
    );
    assert!(
        a.state.borrow().pin_annotations().is_empty(),
        "empty background click must dispatch zero annotations"
    );
    assert!(
        matches!(
            a.state.borrow().last_pin_refusal(),
            Some(PinRefusal::EmptyBackground { .. })
        ),
        "expected typed EmptyBackground refusal, got {:?}",
        a.state.borrow().last_pin_refusal()
    );
    assert!(
        a.has("agent_bar:refusal_strip"),
        "Agent Bar must surface the typed miss refusal"
    );
    assert_eq!(a.state.borrow().session().revision(), rev_before);

    // Direct `pin_and_submit` on empty background must also refuse cleanly and dispatch nothing.
    let err = a
        .state
        .borrow_mut()
        .pin_and_submit([8.0, 8.0], "must not dispatch")
        .expect_err("empty background pin_and_submit must refuse");
    assert!(matches!(err, PinRefusal::EmptyBackground { .. }));
    assert!(a.state.borrow().pin_annotations().is_empty());

    // Submitting a comment with no active pin target refuses cleanly with `NoActivePinTarget`.
    let orphan_err = a
        .state
        .borrow_mut()
        .submit_pin_annotation("orphan comment")
        .expect_err("submitting without a valid pin target must refuse");
    assert_eq!(orphan_err, PinRefusal::NoActivePinTarget);
    assert!(a.state.borrow().pin_annotations().is_empty());

    // Observable channel surfaces remain empty of fabricated annotations.
    let status = a.call("agent.status", json!({})).unwrap();
    assert!(
        status.get("pin_annotations").is_none()
            || status["pin_annotations"]
                .as_array()
                .is_some_and(Vec::is_empty),
        "agent.status must contain zero annotations after miss: {status}"
    );

    // Escape exits Pin mode cleanly without mutating the document.
    let escaped = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(escaped["escaped"], "pin_mode");
    assert!(!a.state.borrow().pin_mode());
    assert_eq!(a.state.borrow().session().revision(), rev_before);
}
