use super::*;
use serde_json::json;

fn setup_viewport(wb: &mut Workbench) {
    wb.resize_viewport(900.0, 640.0);
    let cam = wb.session_mut().view_mut().camera_mut();
    *cam = CameraState::new(Vec3::new(4.0, 2.0, 0.0), 40.0);
    cam.set_named_view(cadio_viewer::NamedView::Iso);
}

fn create_four_bar_workbench() -> (Workbench, String, String, String, String) {
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    let def = wb
        .call(
            "doc.create_body",
            json!({"width": 4.0, "height": 1.0, "above": 1.0, "below": 1.0}),
        )
        .expect("create_body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let ground = wb
        .call(
            "doc.occurrence",
            json!({"definition": def, "x": 0.0, "y": 0.0, "z": 0.0}),
        )
        .expect("ground")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let crank = wb
        .call(
            "doc.occurrence",
            json!({"definition": def, "x": 0.0, "y": 0.0, "z": 0.0, "spin": 60.0}),
        )
        .expect("crank")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let coupler = wb
        .call(
            "doc.occurrence",
            json!({"definition": def, "x": 1.0, "y": 1.732, "z": 0.0, "spin": 15.0}),
        )
        .expect("coupler")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let rocker = wb
        .call(
            "doc.occurrence",
            json!({"definition": def, "x": 4.0, "y": 0.0, "z": 0.0, "spin": 85.0}),
        )
        .expect("rocker")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let a = |entity: &str, origin: [f64; 3]| {
        json!({
            "entity": entity,
            "origin": origin,
            "normal": [0.0, 0.0, 1.0],
            "ref_axis": [1.0, 0.0, 0.0],
            "label": ""
        })
    };

    wb.call(
        cadio_model::commands::MATE,
        json!({
            "id": "crank_drive",
            "parent": a(&ground, [0.0, 0.0, 0.0]),
            "child": a(&crank, [0.0, 0.0, 0.0]),
            "kind": { "kind": "revolute", "angle": 60.0 }
        }),
    )
    .expect("crank_drive");
    wb.call(
        cadio_model::commands::MATE,
        json!({
            "id": "pin_b",
            "parent": a(&crank, [2.0, 0.0, 0.0]),
            "child": a(&coupler, [0.0, 0.0, 0.0]),
            "kind": { "kind": "coincident" }
        }),
    )
    .expect("pin_b");
    wb.call(
        cadio_model::commands::MATE,
        json!({
            "id": "pin_c",
            "parent": a(&coupler, [3.0, 0.0, 0.0]),
            "child": a(&rocker, [3.0, 0.0, 0.0]),
            "kind": { "kind": "coincident" }
        }),
    )
    .expect("pin_c");
    wb.call(
        cadio_model::commands::MATE,
        json!({
            "id": "pin_d",
            "parent": a(&ground, [4.0, 0.0, 0.0]),
            "child": a(&rocker, [0.0, 0.0, 0.0]),
            "kind": { "kind": "coincident" }
        }),
    )
    .expect("pin_d");

    (wb, ground, crank, coupler, rocker)
}

fn create_slider_workbench() -> (Workbench, String, String) {
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    let def = wb
        .call(
            "doc.create_body",
            json!({"width": 10.0, "height": 4.0, "above": 2.0, "below": 1.0}),
        )
        .expect("create_body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let base = wb
        .call(
            "doc.occurrence",
            json!({"definition": def, "x": 0.0, "y": 0.0, "z": 0.0}),
        )
        .expect("base")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let carriage = wb
        .call(
            "doc.occurrence",
            json!({"definition": def, "x": 12.0, "y": 0.0, "z": 0.0}),
        )
        .expect("carriage")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    wb.call(
        cadio_model::commands::MATE,
        json!({
            "id": "slide_x",
            "parent": {
                "entity": base,
                "origin": [0.0, 0.0, 0.0],
                "normal": [1.0, 0.0, 0.0],
                "ref_axis": [0.0, 1.0, 0.0],
                "label": ""
            },
            "child": {
                "entity": carriage,
                "origin": [0.0, 0.0, 0.0],
                "normal": [1.0, 0.0, 0.0],
                "ref_axis": [0.0, 1.0, 0.0],
                "label": ""
            },
            "kind": { "kind": "slider", "offset": 12.0 }
        }),
    )
    .expect("slide_x");

    (wb, base, carriage)
}

#[test]
fn revolute_drag_projects_angular_delta_propagates_closed_loop_and_commits_single_undo() {
    let (mut wb, _ground, crank, coupler, rocker) = create_four_bar_workbench();
    wb.call("select.entity", json!({"entity": crank}))
        .expect("select crank");

    let joint = active_joint(&wb).expect("active revolute joint");
    assert_eq!(joint.mate_id, "crank_drive");
    assert_eq!(joint.kind, JointKind::Revolute);
    assert_eq!(
        tag_label(joint.kind, joint.value, joint.unit_label),
        "↻ 60.0° ↔"
    );

    let prims = primitives(&wb);
    assert!(
        prims
            .iter()
            .any(|p| matches!(p.kind, gpu::GizmoMeshKind::Ring { .. })),
        "revolute joint must emit a 3D Ring primitive"
    );

    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
    let (u, v) = m::ring_basis(joint.axis);
    let ring_pt = |rad: f32| {
        cam.project(
            joint.origin + (u * rad.cos() + v * rad.sin()) * (JOINT_RING_RADIUS_PX * wpp),
            vp,
        )
        .expect("project ring point")
        .screen
    };

    let start = ring_pt(0.2);
    let initial_undo = wb.session().undo_depth();
    let initial_crank_spin = wb
        .session()
        .solved_mates()
        .unwrap()
        .placement(&crank)
        .unwrap()
        .spin;
    let initial_coupler = *wb
        .session()
        .solved_mates()
        .unwrap()
        .placement(&coupler)
        .unwrap();
    let initial_rocker = *wb
        .session()
        .solved_mates()
        .unwrap()
        .placement(&rocker)
        .unwrap();

    assert!(wb.begin_joint_drag_at([start.x, start.y]));
    assert!(wb.joint_drag_active());

    // Drag smoothly across 6 intermediate frames (+30 degrees total).
    for step in 1..=6 {
        let p = ring_pt(0.2 + (5.0_f32 * step as f32).to_radians());
        wb.move_joint_drag([p.x, p.y], false).expect("move drag");
    }

    // Verify live sweep arc primitive is emitted while dragging.
    let dragging_prims = primitives(&wb);
    assert!(dragging_prims.iter().any(|p| p.active
        && matches!(p.kind, gpu::GizmoMeshKind::Ring { sweep: Some((_, delta)), .. } if delta.to_degrees().abs() > 20.0)));

    // Verify closed-loop propagation updated coupler and rocker during drag.
    let solved_mid = wb.session().solved_mates().expect("solved mid");
    let moved_crank_spin = solved_mid.placement(&crank).unwrap().spin;
    let moved_coupler = *solved_mid.placement(&coupler).unwrap();
    let moved_rocker = *solved_mid.placement(&rocker).unwrap();
    assert!(
        (moved_crank_spin - (initial_crank_spin + 30.0)).abs() < 1.0,
        "expected crank ~90°, got {moved_crank_spin}"
    );
    assert!(
        (moved_coupler.x - initial_coupler.x).abs() > 0.1
            || (moved_coupler.y - initial_coupler.y).abs() > 0.1,
        "closed-loop coupler must propagate during drag"
    );
    assert!(
        (moved_rocker.spin - initial_rocker.spin).abs() > 0.5,
        "closed-loop rocker must propagate during drag"
    );

    // Release mouse: must commit exactly ONE atomic undo step.
    wb.end_joint_drag().expect("end drag");
    assert!(!wb.joint_drag_active());
    assert_eq!(wb.session().undo_depth(), initial_undo + 1);

    // Cmd+Z must restore the exact pre-drag pose across the whole linkage.
    wb.call("doc.undo", json!({})).expect("undo");
    let restored = wb.session().solved_mates().expect("restored solved");
    assert!((restored.placement(&crank).unwrap().spin - initial_crank_spin).abs() < 1e-4);
    assert!((restored.placement(&coupler).unwrap().x - initial_coupler.x).abs() < 1e-4);
    assert!((restored.placement(&rocker).unwrap().spin - initial_rocker.spin).abs() < 1e-4);
}

#[test]
fn slider_drag_projects_signed_linear_delta_and_commits_single_undo() {
    let (mut wb, _base, carriage) = create_slider_workbench();
    wb.call("select.entity", json!({"entity": carriage}))
        .expect("select carriage");

    let joint = active_joint(&wb).expect("active slider joint");
    assert_eq!(joint.mate_id, "slide_x");
    assert_eq!(joint.kind, JointKind::Slider);
    assert_eq!(
        tag_label(joint.kind, joint.value, joint.unit_label),
        "↔ 12.0 mm"
    );

    let prims = primitives(&wb);
    let arrow_count = prims
        .iter()
        .filter(|p| matches!(p.kind, gpu::GizmoMeshKind::Arrow { .. }))
        .count();
    assert_eq!(arrow_count, 2, "slider must emit bidirectional arrows");

    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
    let start = cam
        .project(joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp), vp)
        .expect("start screen")
        .screen;
    let end = cam
        .project(
            joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 8.0),
            vp,
        )
        .expect("end screen")
        .screen;

    let initial_undo = wb.session().undo_depth();
    assert!(wb.begin_joint_drag_at([start.x, start.y]));
    wb.move_joint_drag([end.x, end.y], true)
        .expect("snapped slider drag");
    wb.end_joint_drag().expect("end slider drag");

    assert_eq!(wb.session().undo_depth(), initial_undo + 1);
    let moved_x = wb
        .session()
        .solved_mates()
        .unwrap()
        .placement(&carriage)
        .unwrap()
        .x;
    assert!(
        (moved_x - 20.0).abs() < 1e-3,
        "expected carriage at x=20.0 mm after +8 mm drag, got {moved_x}"
    );

    wb.call("doc.undo", json!({})).expect("undo slider");
    let restored_x = wb
        .session()
        .solved_mates()
        .unwrap()
        .placement(&carriage)
        .unwrap()
        .x;
    assert!((restored_x - 12.0).abs() < 1e-3);
}

#[test]
fn leader_geometry_maintains_45_degree_angle_and_stays_in_viewport() {
    let (mut wb, _base, carriage) = create_slider_workbench();
    wb.call("select.entity", json!({"entity": carriage}))
        .expect("select carriage");
    let joint = active_joint(&wb).expect("joint");
    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let t = crate::theme::tokens(false);

    let geom = leader_geometry(&joint, &cam, vp, t.text_ui).expect("leader geometry");
    let dx = (geom.elbow.x - geom.anchor.x).abs();
    let dy = (geom.elbow.y - geom.anchor.y).abs();
    assert!(
        (dx - dy).abs() < 1.0,
        "leader diagonal must be 45° (dx={dx}, dy={dy})"
    );
    assert!(geom.tag_pos.x >= 0.0 && geom.tag_pos.x + geom.tag_size[0] <= vp.width);
    assert!(geom.tag_pos.y >= 0.0 && geom.tag_pos.y + geom.tag_size[1] <= vp.height);
    assert_eq!(geom.label, "↔ 12.0 mm");
}

#[test]
fn clicking_joint_without_dragging_leaves_undo_stack_untouched() {
    let (mut wb, _base, carriage) = create_slider_workbench();
    wb.call("select.entity", json!({"entity": carriage}))
        .expect("select carriage");
    let joint = active_joint(&wb).expect("joint");
    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let t = crate::theme::tokens(false);
    let geom = leader_geometry(&joint, &cam, vp, t.text_ui).expect("leader");

    let click = [
        geom.tag_pos.x + geom.tag_size[0] * 0.5,
        geom.tag_pos.y + geom.tag_size[1] * 0.5,
    ];
    let initial_undo = wb.session().undo_depth();
    assert!(wb.begin_joint_drag_at(click));
    wb.end_joint_drag().expect("end without move");
    assert_eq!(wb.session().undo_depth(), initial_undo);
}

#[test]
fn parameter_bound_joint_drag_drives_parameter_fast_path_and_commits_single_undo() {
    let (mut wb, _base, carriage) = create_slider_workbench();
    wb.call(
        "doc.set_parameter",
        json!({"name": "stroke", "expr": "12.0"}),
    )
    .expect("set_parameter");
    let mate_rec_id = wb
        .session()
        .program()
        .iter()
        .rev()
        .find(|r| r.command == cadio_model::commands::MATE)
        .expect("mate record")
        .id
        .clone();
    wb.call(
        "doc.bind_parameter",
        json!({"target": format!("{mate_rec_id}.kind.offset"), "expr": "stroke"}),
    )
    .expect("bind_parameter");

    wb.call("select.entity", json!({"entity": carriage}))
        .expect("select carriage");
    let joint = active_joint(&wb).expect("bound slider joint");
    assert_eq!(
        joint.target,
        JointDriveTarget::Parameter {
            name: "stroke".to_owned(),
            mate_id: "slide_x".to_owned(),
        }
    );

    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
    let start = cam
        .project(joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp), vp)
        .expect("start")
        .screen;
    let mid = cam
        .project(
            joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 5.0),
            vp,
        )
        .expect("mid")
        .screen;
    let end = cam
        .project(
            joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 10.0),
            vp,
        )
        .expect("end")
        .screen;

    let initial_undo = wb.session().undo_depth();
    assert!(wb.begin_joint_drag_at([start.x, start.y]));
    wb.move_joint_drag([mid.x, mid.y], true).expect("mid drag");
    wb.move_joint_drag([end.x, end.y], true).expect("end drag");
    wb.end_joint_drag().expect("release");

    assert_eq!(wb.session().undo_depth(), initial_undo + 1);
    let stroke_val: f64 = wb
        .session()
        .parameters()
        .get("stroke")
        .expect("stroke param")
        .parse()
        .expect("numeric");
    assert!((stroke_val - 22.0).abs() < 1e-3, "got stroke={stroke_val}");

    wb.call("doc.undo", json!({})).expect("undo bound drag");
    let restored_val: f64 = wb
        .session()
        .parameters()
        .get("stroke")
        .expect("stroke param")
        .parse()
        .expect("numeric");
    assert!((restored_val - 12.0).abs() < 1e-3);
}

#[test]
fn slider_readout_respects_document_unit() {
    let (mut wb, _base, carriage) = create_slider_workbench();
    wb.session_mut().set_units(cadio_model::Unit::Inch);
    wb.call("select.entity", json!({"entity": carriage}))
        .expect("select carriage");
    let joint = active_joint(&wb).expect("inch slider joint");
    assert_eq!(joint.unit_label, "in");
    assert_eq!(tag_label(joint.kind, 1.5, joint.unit_label), "↔ 1.5 in");
}

#[test]
fn refused_drag_preserves_redo_history_and_undo_depth() {
    let (mut wb, _ground, crank, _coupler, _rocker) = create_four_bar_workbench();
    wb.call(
        cadio_model::commands::SET_MATE_VALUE,
        json!({"id": "crank_drive", "value": 70.0}),
    )
    .expect("set mate 70");
    wb.call("doc.undo", json!({})).expect("undo to seed redo");
    assert_eq!(wb.session().redo_depth(), 1);
    let undo_before = wb.session().undo_depth();

    wb.call("select.entity", json!({"entity": crank}))
        .expect("select crank");
    let joint = active_joint(&wb).expect("revolute joint");
    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let t = crate::theme::tokens(false);
    let geom = leader_geometry(&joint, &cam, vp, t.text_ui).expect("leader");
    let start = [
        geom.tag_pos.x + geom.tag_size[0] * 0.5,
        geom.tag_pos.y + geom.tag_size[1] * 0.5,
    ];
    assert!(wb.begin_joint_drag_at(start));
    // Pointing at a non-existent mate target forces the first apply_motion_value to fail.
    if let Some(drag) = wb.gizmo_mut().joint.drag.as_mut() {
        drag.joint.target = JointDriveTarget::Mate {
            mate_id: "missing_mate".to_owned(),
        };
    }
    assert!(
        wb.move_joint_drag([start[0] + 40.0, start[1]], false)
            .is_err()
    );
    wb.end_joint_drag().expect("end failed drag");

    assert_eq!(wb.session().undo_depth(), undo_before);
    assert_eq!(
        wb.session().redo_depth(),
        1,
        "failed drag must not discard existing redo history"
    );
}

#[test]
fn configuration_overridden_parameter_is_not_offered_for_joint_drag() {
    let (mut wb, _base, carriage) = create_slider_workbench();
    wb.call(
        "doc.set_parameter",
        json!({"name": "stroke", "expr": "12.0"}),
    )
    .expect("set_parameter");
    let mate_rec_id = wb
        .session()
        .program()
        .iter()
        .rev()
        .find(|r| r.command == cadio_model::commands::MATE)
        .expect("mate record")
        .id
        .clone();
    wb.call(
        "doc.bind_parameter",
        json!({"target": format!("{mate_rec_id}.kind.offset"), "expr": "stroke"}),
    )
    .expect("bind_parameter");
    wb.call(
        "doc.set_configuration",
        json!({"name": "long", "parameters": {"stroke": 24.0}}),
    )
    .expect("set_configuration");
    wb.call("doc.activate_configuration", json!({"name": "long"}))
        .expect("activate_configuration");
    wb.call("select.entity", json!({"entity": carriage}))
        .expect("select carriage");
    assert!(
        active_joint(&wb).is_none(),
        "configuration-overridden joint parameter must not silently mutate base parameter"
    );
}

#[test]
fn undo_during_active_joint_drag_ends_edit_and_restores_pre_drag_pose() {
    let (mut wb, _base, carriage) = create_slider_workbench();
    wb.call("select.entity", json!({"entity": carriage}))
        .expect("select carriage");
    let joint = active_joint(&wb).expect("slider joint");
    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
    let start = cam
        .project(joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp), vp)
        .expect("start")
        .screen;
    let moved = cam
        .project(
            joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 6.0),
            vp,
        )
        .expect("moved")
        .screen;
    let after = cam
        .project(
            joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 12.0),
            vp,
        )
        .expect("after")
        .screen;

    let initial_undo = wb.session().undo_depth();
    assert!(wb.begin_joint_drag_at([start.x, start.y]));
    wb.move_joint_drag([moved.x, moved.y], true).expect("drag");
    assert!(wb.joint_drag_active());

    // Pressing Cmd+Z before mouse release must end the active drag cleanly and restore 12.0.
    wb.call("doc.undo", json!({})).expect("mid-drag undo");
    assert!(!wb.joint_drag_active());
    assert_eq!(wb.session().undo_depth(), initial_undo);
    assert_eq!(wb.session().redo_depth(), 1);
    let restored_x = wb
        .session()
        .solved_mates()
        .unwrap()
        .placement(&carriage)
        .unwrap()
        .x;
    assert!((restored_x - 12.0).abs() < 1e-3);

    // Subsequent mouse moves before mouse release must be no-ops and preserve redo.
    wb.move_joint_drag([after.x, after.y], true)
        .expect("post-undo move is no-op");
    wb.end_joint_drag().expect("post-undo release is no-op");
    assert_eq!(wb.session().redo_depth(), 1);
    let still_x = wb
        .session()
        .solved_mates()
        .unwrap()
        .placement(&carriage)
        .unwrap()
        .x;
    assert!((still_x - 12.0).abs() < 1e-3);
}

#[test]
fn rebuild_backed_parameter_drag_clears_stale_redo_and_commits_single_undo() {
    let (mut wb, _base, carriage) = create_slider_workbench();
    wb.call(
        "doc.set_parameter",
        json!({"name": "stroke", "expr": "12.0"}),
    )
    .expect("set_parameter");
    let body_rec_id = wb
        .session()
        .program()
        .iter()
        .find(|r| r.command == "doc.create_body")
        .expect("body record")
        .id
        .clone();
    let mate_rec_id = wb
        .session()
        .program()
        .iter()
        .rev()
        .find(|r| r.command == cadio_model::commands::MATE)
        .expect("mate record")
        .id
        .clone();
    // Bind `stroke` to both the slider mate and a geometry field so drag uses the rebuild fallback.
    wb.call(
        "doc.bind_parameter",
        json!({"target": format!("{body_rec_id}.width"), "expr": "stroke"}),
    )
    .expect("bind body width");
    wb.call(
        "doc.bind_parameter",
        json!({"target": format!("{mate_rec_id}.kind.offset"), "expr": "stroke"}),
    )
    .expect("bind mate offset");

    // Seed a redo entry.
    wb.call(
        "doc.set_parameter",
        json!({"name": "stroke", "expr": "14.0"}),
    )
    .expect("set stroke 14");
    wb.call("doc.undo", json!({})).expect("undo to seed redo");
    assert_eq!(wb.session().redo_depth(), 1);
    let undo_before = wb.session().undo_depth();

    wb.call("select.entity", json!({"entity": carriage}))
        .expect("select carriage");
    let joint = active_joint(&wb).expect("slider joint");
    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
    let start = cam
        .project(joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp), vp)
        .expect("start")
        .screen;
    let end = cam
        .project(
            joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 6.0),
            vp,
        )
        .expect("end")
        .screen;

    assert!(wb.begin_joint_drag_at([start.x, start.y]));
    wb.move_joint_drag([end.x, end.y], true)
        .expect("rebuild-backed drag");
    wb.end_joint_drag().expect("release");

    assert_eq!(wb.session().undo_depth(), undo_before + 1);
    assert_eq!(
        wb.session().redo_depth(),
        0,
        "rebuild-backed drag must clear stale redo history"
    );
}

#[test]
fn gizmo_screen_radius_and_leader_stay_bounded_across_all_z_up_and_y_up_orbits() {
    use cadio_viewer::{NamedView, Projection};

    let (mut wb, _ground, _crank, _coupler, _rocker) = create_four_bar_workbench();
    wb.set_focus_mode(true);

    // 1. Untouched idle launch in Focus mode must NOT clutter the viewport with a floating ring.
    assert!(
        active_joint(&wb).is_none(),
        "idle Focus launch with Parameters closed must hide the joint ring"
    );

    // 2. Opening Parameters surfaces the driven joint cleanly.
    wb.workspace_action("workspace:parameters");
    let joint = active_joint(&wb).expect("joint surfaces when Parameters is open");
    let vp = Viewport::new(1440.0, 900.0);

    for z_up in [false, true] {
        for proj in [Projection::Orthographic, Projection::Perspective] {
            let mut base = CameraState::new(joint.origin, 60.0);
            base.set_z_up(z_up);
            base.set_projection(proj);

            let mut cameras: Vec<(&'static str, CameraState)> = Vec::new();
            for (name, nv) in [
                ("iso", NamedView::Iso),
                ("top", NamedView::Top),
                ("front", NamedView::Front),
                ("right", NamedView::Right),
            ] {
                let mut c = base;
                c.set_named_view(nv);
                cameras.push((name, c));
            }
            for step in 0..8 {
                let mut c = base;
                c.set_named_view(NamedView::Front);
                let yaw = std::f32::consts::TAU * (step as f32) / 8.0 + 0.001;
                let pitch = if step % 2 == 0 { 1.48 } else { 0.45 };
                c.orbit(yaw, pitch);
                cameras.push(("orbit", c));
            }

            for (label, cam) in cameras {
                let wpp = m::world_per_px_at(&cam, vp, joint.origin)
                    .expect("world_per_px_at must succeed at every orbit angle");
                let (_, right, _) = cam.basis();
                let center = cam.project(joint.origin, vp).expect("center").screen;
                let ring_edge = cam
                    .project(joint.origin + right * (JOINT_RING_RADIUS_PX * wpp), vp)
                    .expect("ring_edge")
                    .screen;
                let ring_px = (ring_edge.x - center.x).hypot(ring_edge.y - center.y);
                assert!(
                    (24.0..=120.0).contains(&ring_px),
                    "z_up={z_up} proj={proj:?} {label}: ring screen radius exploded to {ring_px:.1}px"
                );
                let arrow_tip = cam
                    .project(joint.origin + right * (m::MOVE_ARROW_PX * wpp), vp)
                    .expect("arrow_tip")
                    .screen;
                let arrow_px = (arrow_tip.x - center.x).hypot(arrow_tip.y - center.y);
                assert!(
                    (24.0..=120.0).contains(&arrow_px),
                    "z_up={z_up} proj={proj:?} {label}: move arrow screen length exploded to {arrow_px:.1}px"
                );
                let leader = leader_geometry(&joint, &cam, vp, 12.0).expect("leader");
                let radial_x = leader.anchor.x - center.x;
                let radial_y = leader.anchor.y - center.y;
                let dir_x = leader.elbow.x - leader.anchor.x;
                let dir_y = leader.elbow.y - leader.anchor.y;
                assert!(
                    radial_x * dir_x + radial_y * dir_y >= -1e-2,
                    "z_up={z_up} proj={proj:?} {label}: 45° leader crossed back over the ring"
                );
            }
        }
    }
}

#[test]
fn clicking_joint_leader_tag_commits_exact_angle_in_one_undo_step_and_esc_cancels() {
    let (mut wb, _ground, _crank, _coupler, _rocker) = create_four_bar_workbench();
    wb.set_focus_mode(true);
    wb.workspace_action("workspace:parameters");
    wb.session_mut().view_mut().set_viewport(1440.0, 900.0);

    let joint = active_joint(&wb).expect("active revolute joint");
    let view = wb.session().view();
    let geom = leader_geometry(&joint, view.camera(), view.viewport(), 12.0)
        .expect("joint leader geometry");
    let tag_center = [
        geom.tag_pos.x + geom.tag_size[0] * 0.5,
        geom.tag_pos.y + geom.tag_size[1] * 0.5,
    ];

    // Click without dragging opens inline editor; Esc cancels cleanly.
    assert!(wb.begin_joint_drag_at(tag_center));
    wb.end_joint_drag().expect("release tag click");
    assert!(wb.gizmo().joint.inline.is_some());

    let undo_before = wb.session().undo_depth();
    let angle_before = active_joint(&wb).expect("joint before").value;
    wb.type_joint_inline("120.0");
    wb.call("ui.escape", json!({}))
        .expect("escape joint inline");
    assert!(wb.gizmo().joint.inline.is_none());
    assert_eq!(wb.session().undo_depth(), undo_before);
    assert!((active_joint(&wb).expect("joint after esc").value - angle_before).abs() < 1e-6);

    // Click again and commit exact angle 45.0 -> 1 atomic undo step.
    assert!(wb.begin_joint_drag_at(tag_center));
    wb.end_joint_drag().expect("release tag click");
    assert!(wb.gizmo().joint.inline.is_some());
    wb.commit_joint_inline(45.0).expect("commit joint angle");
    assert!(wb.gizmo().joint.inline.is_none());
    assert_eq!(wb.session().undo_depth(), undo_before + 1);
    assert!((active_joint(&wb).expect("joint after commit").value - 45.0).abs() < 1e-3);

    wb.call("doc.undo", json!({})).expect("undo joint commit");
    assert!((active_joint(&wb).expect("joint after undo").value - angle_before).abs() < 1e-3);
}
