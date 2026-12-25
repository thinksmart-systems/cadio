//! Regression tests for `nsh-ui-sdk v0.18.0` `SliderParts::bind_track` / `bind_thumb`
//! and `NumberFieldParts::bind_scrub_responder` adoption in Focus Mode and Inspector.

use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use nsh_core::TouchPhase;
use serde_json::json;
use std::sync::Arc;

const RIG_DSL: &str = r#"// Preserve header comment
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

fn mount_focus_rig() -> Mounted {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call("doc.apply_rust_dsl", json!({"source": RIG_DSL}))
        .expect("apply rig DSL");
    a.click("workspace:parameters");
    assert!(a.has("focus:parameters_drawer"));
    assert!(a.has("focus:param:crank_deg:slider"));
    assert!(a.has("focus:param:crank_deg:thumb"));
    a
}

fn param_value(a: &Mounted, name: &str) -> f64 {
    a.state
        .borrow()
        .session()
        .evaluated_parameters()
        .get(name)
        .copied()
        .expect("evaluated parameter")
}

fn arm_spin(a: &Mounted) -> f64 {
    a.state
        .borrow()
        .session()
        .document_feature("rig/arm#1")
        .expect("arm occurrence")
        .placement
        .spin
}

fn angle_diff_deg(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

#[test]
fn focus_slider_pointer_drag_emits_live_preview_and_single_atomic_undo_commit() {
    let mut a = mount_focus_rig();
    let body_ptrs_before: Vec<Option<usize>> = a
        .state
        .borrow()
        .session()
        .features()
        .iter()
        .map(|f| f.body.as_ref().map(|b| Arc::as_ptr(b) as usize))
        .collect();
    let undo_before = a.state.borrow().session().undo_depth();

    let track_node = a.node("focus:param:crank_deg:slider");
    let track_frame = a
        .core_mut()
        .measure(track_node)
        .expect("slider track measured");
    let track_x = track_frame.page.x.0;
    let track_w = track_frame.frame.size.width.0;
    let track_y = track_frame.page.y.0 + track_frame.frame.size.height.0 / 2.0;
    assert!(track_w > 100.0, "expected full-width track, got {track_w}");

    // 1. Pointer down at 25% (90°) and drag to 50% (180°): live preview updates pose & readout
    //    with ZERO undo steps and ZERO B-Rep rebuilds.
    a.touch(
        track_node,
        TouchPhase::Start,
        track_x + track_w * 0.25,
        track_y,
    );
    assert!(
        (param_value(&a, "crank_deg") - 90.0).abs() <= 1.0,
        "pointer down at 25% must live-preview ~90°, got {}",
        param_value(&a, "crank_deg")
    );
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before);

    a.touch(
        track_node,
        TouchPhase::Move,
        track_x + track_w * 0.50,
        track_y,
    );
    let previewed = param_value(&a, "crank_deg");
    assert!(
        (previewed - 180.0).abs() <= 1.0,
        "drag to 50% must live-preview ~180°, got {previewed}"
    );
    assert!(
        angle_diff_deg(arm_spin(&a), previewed) < 1e-3,
        "viewport arm placement must follow live preview (expected {previewed}, got {})",
        arm_spin(&a)
    );
    assert_eq!(
        a.state.borrow().session().undo_depth(),
        undo_before,
        "drag preview frames must not push undo checkpoints"
    );

    // 2. Release commits EXACTLY ONE atomic undo step, preserves B-Rep bodies, and writes `.rs`.
    a.touch(
        track_node,
        TouchPhase::End,
        track_x + track_w * 0.50,
        track_y,
    );
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 1);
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
        "release on motion parameter must reuse B-Rep bodies"
    );
    let committed = param_value(&a, "crank_deg");
    assert!((committed - previewed).abs() < 1e-6);
    assert!(
        a.state
            .borrow()
            .session()
            .authored_rust_source()
            .expect("authored source")
            .contains(&format!("const crank_deg: f64 = {committed:.1};"))
    );

    // 3. Thumb drag anchors at the current value (zero jump on pointer down) and moves via delta.
    let thumb_node = a.node("focus:param:crank_deg:thumb");
    let thumb_frame = a
        .core_mut()
        .measure(thumb_node)
        .expect("slider thumb measured");
    let thumb_cx = thumb_frame.page.x.0 + thumb_frame.frame.size.width.0 / 2.0;
    let thumb_cy = thumb_frame.page.y.0 + thumb_frame.frame.size.height.0 / 2.0;
    a.touch(thumb_node, TouchPhase::Start, thumb_cx, thumb_cy);
    assert!(
        (param_value(&a, "crank_deg") - committed).abs() < 1e-6,
        "grabbing thumb must not jump value"
    );
    a.touch(
        thumb_node,
        TouchPhase::Move,
        thumb_cx + track_w * 0.25,
        thumb_cy,
    );
    assert!(
        (param_value(&a, "crank_deg") - (committed + 90.0)).abs() <= 1.5,
        "dragging thumb +25% of track must advance +90°, got {}",
        param_value(&a, "crank_deg")
    );
    a.touch(
        thumb_node,
        TouchPhase::End,
        thumb_cx + track_w * 0.25,
        thumb_cy,
    );
    assert_eq!(
        a.state.borrow().session().undo_depth(),
        undo_before + 2,
        "thumb drag release must commit exactly 1 additional undo step"
    );

    // 4. Formula-locked read-only slider ignores pointer drag without mutating undo stack.
    let ro_node = a.node("focus:param:radius:slider");
    let ro_frame = a.core_mut().measure(ro_node).expect("read-only track");
    let ro_y = ro_frame.page.y.0 + ro_frame.frame.size.height.0 / 2.0;
    let ro_before = param_value(&a, "radius");
    a.touch(
        ro_node,
        TouchPhase::Start,
        ro_frame.page.x.0 + ro_frame.frame.size.width.0 * 0.8,
        ro_y,
    );
    a.touch(
        ro_node,
        TouchPhase::End,
        ro_frame.page.x.0 + ro_frame.frame.size.width.0 * 0.8,
        ro_y,
    );
    assert!((param_value(&a, "radius") - ro_before).abs() < 1e-6);
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 2);
}

#[test]
fn focus_slider_and_inspector_scrub_escape_cancel_restores_origin_with_zero_undo_steps() {
    // 1. Focus Mode parameter slider: drag -> live preview -> Escape restores origin,
    //    keeps Parameters drawer open, pushes 0 undo steps, and leaves no leaked drag state.
    let mut a = mount_focus_rig();
    let undo_before = a.state.borrow().session().undo_depth();
    let track_node = a.node("focus:param:crank_deg:slider");
    let track_frame = a.core_mut().measure(track_node).expect("track measured");
    let track_x = track_frame.page.x.0;
    let track_w = track_frame.frame.size.width.0;
    let track_y = track_frame.page.y.0 + track_frame.frame.size.height.0 / 2.0;

    a.touch(
        track_node,
        TouchPhase::Start,
        track_x + track_w * 0.50,
        track_y,
    );
    assert!((param_value(&a, "crank_deg") - 180.0).abs() <= 1.0);
    assert!(
        angle_diff_deg(arm_spin(&a), 180.0) <= 1.0,
        "expected preview arm spin near 180°, got {}",
        arm_spin(&a)
    );

    assert!(
        a.keyboard_chord("escape"),
        "Escape during active slider drag must be handled by SliderParts"
    );
    assert!(
        a.has("focus:parameters_drawer"),
        "canceling an active slider drag with Escape must not dismiss the Parameters drawer"
    );
    assert!(
        (param_value(&a, "crank_deg") - 30.0).abs() < 1e-6,
        "Escape must restore crank_deg to 30.0°, got {}",
        param_value(&a, "crank_deg")
    );
    assert!(
        (arm_spin(&a) - 30.0).abs() < 1e-4,
        "Escape must roll back viewport arm placement to 30.0°, got {}",
        arm_spin(&a)
    );
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before);

    // Releasing the pointer after Escape must be a no-op (no leaked drag state / no commit).
    a.touch(
        track_node,
        TouchPhase::End,
        track_x + track_w * 0.50,
        track_y,
    );
    assert!((param_value(&a, "crank_deg") - 30.0).abs() < 1e-6);
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before);

    // 2. Focus HUD Explode slider (`swiss_slider`): drag -> Escape restores original 0%.
    a.click("focus:view:explode");
    assert!(a.has("focus:explode:slider:track"));
    let exp_node = a.node("focus:explode:slider:track");
    let exp_frame = a.core_mut().measure(exp_node).expect("explode track");
    let exp_x = exp_frame.page.x.0;
    let exp_w = exp_frame.frame.size.width.0;
    let exp_y = exp_frame.page.y.0 + exp_frame.frame.size.height.0 / 2.0;
    a.touch(exp_node, TouchPhase::Start, exp_x + exp_w * 0.6, exp_y);
    assert!(a.state.borrow().session().view().explode() > 40.0);
    assert!(a.keyboard_chord("escape"));
    assert!(
        a.state.borrow().session().view().explode().abs() < 1e-4,
        "Escape during explode drag must restore 0%, got {}",
        a.state.borrow().session().view().explode()
    );
    a.touch(exp_node, TouchPhase::End, exp_x + exp_w * 0.6, exp_y);
    assert!(a.state.borrow().session().view().explode().abs() < 1e-4);

    // 3. Inspector `NumberFieldParts::bind_scrub_responder`: scrub -> Escape cancels cleanly
    //    with 0 undo steps and untouched geometry even after pointer release.
    let mut pro = Mounted::sized(Workbench::new(), 1440., 900.);
    pro.call("doc.create_body", json!({"width": 12.0})).unwrap();
    pro.call("select.entity", json!({"entity": "f1"})).unwrap();
    let doc_before = pro.call("observe.document", json!({})).unwrap();
    let pro_undo = pro.state.borrow().session().undo_depth();
    let scrub_node = pro.node("param:width:drag");
    let row = pro.handle("param:width");
    let sx = row.x + 14.0;
    let sy = row.y + row.height / 2.0;

    pro.touch(scrub_node, TouchPhase::Start, sx, sy);
    pro.touch(scrub_node, TouchPhase::Move, sx + 32.0, sy);
    assert!(pro.keyboard_chord("escape"));
    pro.touch(scrub_node, TouchPhase::End, sx + 32.0, sy);
    assert_eq!(pro.state.borrow().session().undo_depth(), pro_undo);
    assert_eq!(
        pro.call("observe.document", json!({})).unwrap()["features"],
        doc_before["features"],
        "Escape during inspector scrub must not commit changes"
    );
}

#[test]
fn focus_slider_keyboard_stepping_and_sdk_act_preserve_row_mount_without_focus_theft() {
    let mut a = mount_focus_rig();
    let undo_before = a.state.borrow().session().undo_depth();
    let thumb_before = a.node("focus:param:crank_deg:thumb");

    // 1. WAI-ARIA keyboard stepping (`ArrowRight`, `PageUp`, `End`, `Home`) commits atomically
    //    without remounting the slider row or dropping focus.
    a.key_down("focus:param:crank_deg:thumb", "ArrowRight");
    assert!((param_value(&a, "crank_deg") - 30.5).abs() < 1e-6);
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 1);
    assert_eq!(
        a.node("focus:param:crank_deg:thumb"),
        thumb_before,
        "value step must not remount the slider row or drop keyboard focus"
    );

    a.key_down("focus:param:crank_deg:thumb", "PageUp");
    assert!(
        (param_value(&a, "crank_deg") - 66.5).abs() < 1e-6,
        "PageUp must step by 10% of 360° (36°), got {}",
        param_value(&a, "crank_deg")
    );
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 2);

    a.key_down("focus:param:crank_deg:thumb", "End");
    assert!((param_value(&a, "crank_deg") - 360.0).abs() < 1e-6);
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 3);

    a.key_down("focus:param:crank_deg:thumb", "Home");
    assert!(param_value(&a, "crank_deg").abs() < 1e-6);
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 4);
    assert_eq!(a.node("focus:param:crank_deg:thumb"), thumb_before);

    // 2. Semantic `ui.sdk_snapshot` + `ui.sdk_act` (`setValue` / `increment` / `decrement`)
    //    drive `cadio.focus:param:crank_deg` in-process without moving focus or OS cursor.
    let snap = a.sdk_call("ui.sdk_snapshot", json!({})).unwrap();
    let snap_text = snap.to_string();
    assert!(
        snap_text.contains("\"component\":\"slider\",\"label\":\"crank_deg\",\"testId\":\"focus:param:crank_deg:slider\"")
            && snap_text.contains("\"component\":\"slider\",\"label\":\"radius\",\"testId\":\"focus:param:radius:slider\",\"actions\":[],\"disabled\":true"),
        "expected slider controls for crank_deg and disabled radius in snapshot: {snap_text}"
    );

    let set_res = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [
                {"ref": "cadio.focus:param:crank_deg", "action": "setValue", "args": [45.0]},
                {"ref": "cadio.focus:param:crank_deg", "action": "increment", "args": [4.0]},
                {"ref": "cadio.focus:param:crank_deg", "action": "decrement", "args": [2.0]}
            ]}),
        )
        .expect("sdk_act setValue/increment/decrement succeeds");
    assert_eq!(set_res["ok"], json!(true), "set_res: {set_res}");
    // 45.0 + 4 * 0.5 - 2 * 0.5 = 46.0
    assert!(
        (param_value(&a, "crank_deg") - 46.0).abs() < 1e-6,
        "expected 46.0° after setValue(45) + increment(4) + decrement(2), got {}",
        param_value(&a, "crank_deg")
    );
    assert_eq!(a.state.borrow().session().undo_depth(), undo_before + 7);
    assert_eq!(a.node("focus:param:crank_deg:thumb"), thumb_before);
    assert!(
        a.last_focus.is_none(),
        "in-process ui.sdk_act must not steal or force OS focus: {:?}",
        a.last_focus
    );

    // Formula-locked parameter refuses semantic `setValue` cleanly as disabled.
    let ro_res = a.sdk_call(
        "ui.sdk_act",
        json!({"steps": [{"ref": "cadio.focus:param:radius", "action": "setValue", "args": [12.0]}]}),
    );
    let ro_ok = ro_res
        .as_ref()
        .ok()
        .and_then(|v| v.get("ok"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    assert!(
        !ro_ok,
        "formula-locked read-only slider must reject setValue: {ro_res:?}"
    );
}
