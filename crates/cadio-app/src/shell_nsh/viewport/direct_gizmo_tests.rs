use super::*;
use serde_json::json;

fn setup_viewport(wb: &mut Workbench) {
    wb.resize_viewport(900.0, 640.0);
    let cam = wb.session_mut().view_mut().camera_mut();
    *cam = CameraState::new(Vec3::new(0.0, 0.0, 2.5), 75.0);
    cam.set_named_view(cadio_viewer::NamedView::Iso);
}

fn find_top_face_index(wb: &Workbench, feature_id: &str) -> usize {
    let body = wb
        .session()
        .document_feature(feature_id)
        .and_then(|f| f.body.as_ref())
        .expect("feature body");
    let face_count = body.shells.iter().flat_map(|s| s.faces.iter()).count();
    (0..face_count)
        .find(|&idx| {
            wb.session()
                .selected_planar_face(Some((feature_id, idx)))
                .is_some_and(|frame| frame.normal.z > 0.9)
        })
        .expect("top planar face (+Z)")
}

fn drag_target_by_world_delta(wb: &mut Workbench, world_delta: f32, coarse: bool) {
    let target = active_target(wb).expect("active direct target");
    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let origin = target.kind.origin();
    let axis = target.kind.axis();
    let wpp = m::world_per_px_at(&cam, vp, origin).expect("wpp");
    let tip_dist = if target.kind.is_edge() {
        EDGE_ARROW_PX * wpp
    } else {
        FACE_ARROW_PX * wpp
    };
    let start_world = origin + axis * tip_dist;
    let end_world = start_world + axis * world_delta;
    let start_screen = cam.project(start_world, vp).expect("project start").screen;
    let end_screen = cam.project(end_world, vp).expect("project end").screen;

    assert!(
        wb.begin_direct_drag_at([start_screen.x, start_screen.y]),
        "begin_direct_drag_at must hit gizmo arrow"
    );
    assert!(wb.direct_drag_active());

    // Step across intermediate frames to verify preview updates without pushing undo checkpoints.
    let undo_before = wb.session().undo_depth();
    for step in 1..=4 {
        let t = step as f32 / 4.0;
        let p = [
            start_screen.x + (end_screen.x - start_screen.x) * t,
            start_screen.y + (end_screen.y - start_screen.y) * t,
        ];
        wb.move_direct_drag(p, coarse).expect("move direct drag");
        assert_eq!(
            wb.session().undo_depth(),
            undo_before,
            "drag preview must not push undo steps"
        );
    }
}

#[test]
fn face_push_pull_drag_previews_commits_one_undo_and_rewrites_rs_literal() {
    let source = r#"use cadio_design::prelude::*;

pub fn plate() -> Part {
    Part::new("plate").box_("plate", 40.0.mm(), 30.0.mm(), 1.0.mm(), 5.0.mm())
}
"#;
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    wb.call("doc.apply_rust_dsl", json!({"source": source}))
        .expect("apply rust dsl");

    let feature_id = wb.session().features()[0].id.clone();
    let top_idx = find_top_face_index(&wb, &feature_id);
    wb.call(
        "select.face",
        json!({"entity": feature_id, "index": top_idx}),
    )
    .expect("select top face");

    let target = active_target(&wb).expect("active face direct target");
    match &target.kind {
        DirectKind::FacePushPull { param_owner, .. } => {
            let owner = param_owner.as_ref().expect("writable box above owner");
            assert_eq!(owner.key, "above");
            assert!((owner.base_value - 5.0).abs() < 1e-6);
            assert!(owner.writable);
        }
        other => panic!("expected FacePushPull, got {other:?}"),
    }
    let prov = target.provenance.as_ref().expect("source provenance");
    assert!(prov.locked_reason.is_none());
    assert!(
        prov.badge_label().contains(":4"),
        "got {}",
        prov.badge_label()
    );

    let prims = primitives(&wb);
    assert!(
        prims
            .iter()
            .any(|p| matches!(p.kind, gpu::GizmoMeshKind::Arrow { .. })),
        "face gizmo must emit a 3D Arrow primitive"
    );

    let undo_before = wb.session().undo_depth();
    drag_target_by_world_delta(&mut wb, 3.0, true);
    assert!(
        wb.gizmo_preview_scene().is_some(),
        "live preview must render during drag"
    );
    let dragging = active_target(&wb).expect("dragging target");
    assert_eq!(tag_label(&dragging), "+3.00 ↔");

    wb.end_direct_drag().expect("commit face push/pull");
    assert!(!wb.direct_drag_active());
    assert!(wb.gizmo_preview_scene().is_none());
    assert_eq!(
        wb.session().undo_depth(),
        undo_before + 1,
        "release must commit exactly one atomic undo step"
    );

    let updated = wb
        .session()
        .authored_rust_source()
        .expect("authored source preserved");
    assert!(
        updated.contains("8.0.mm()"),
        "expected literal rewritten in place to 8.0.mm(), got:\n{updated}"
    );
    let height = wb.session().features()[0]
        .recipe
        .as_ref()
        .and_then(|r| r.params.get("above"))
        .and_then(Value::as_f64)
        .expect("above param");
    assert!((height - 8.0).abs() < 1e-6, "expected 8.0, got {height}");

    // Single undo restores both geometry and original `.rs` source.
    wb.call("doc.undo", json!({})).expect("undo");
    assert_eq!(wb.session().authored_rust_source(), Some(source));
}

#[test]
fn formula_locked_face_drag_preserves_source_and_appends_downstream_offset() {
    let source = r#"use cadio_design::prelude::*;

#[param(range = 2.0..=20.0)]
const base_h: Length = 4.0.mm();

const derived_h: Length = base_h + 1.0.mm();

pub fn plate() -> Part {
    Part::new("plate").box_("plate", 40.0.mm(), 30.0.mm(), 1.0.mm(), derived_h)
}
"#;
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    wb.call("doc.apply_rust_dsl", json!({"source": source}))
        .expect("apply rust dsl");

    let feature_id = wb.session().features()[0].id.clone();
    let top_idx = find_top_face_index(&wb, &feature_id);
    wb.call(
        "select.face",
        json!({"entity": feature_id, "index": top_idx}),
    )
    .expect("select top face");

    let target = active_target(&wb).expect("active face target");
    match &target.kind {
        DirectKind::FacePushPull { param_owner, .. } => {
            let owner = param_owner.as_ref().expect("formula-locked owner");
            assert!(!owner.writable, "derived_h must be formula-locked");
        }
        other => panic!("expected FacePushPull, got {other:?}"),
    }
    let prov = target.provenance.as_ref().expect("locked provenance");
    assert!(
        prov.badge_label().starts_with("LOCKED · "),
        "expected LOCKED provenance badge, got {}",
        prov.badge_label()
    );

    let program_before = wb.session().program().len();
    let undo_before = wb.session().undo_depth();
    let declared_before = wb.session().declared_params().len();
    assert!(declared_before > 0);

    // Dragging a formula-locked face refuses cleanly without mutating or clearing authored source.
    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let wpp = m::world_per_px_at(&cam, vp, target.kind.origin()).expect("wpp");
    let start_world = target.kind.origin() + target.kind.axis() * (FACE_ARROW_PX * wpp);
    let end_world = start_world + target.kind.axis() * 2.0;
    let start_screen = cam.project(start_world, vp).expect("start").screen;
    let end_screen = cam.project(end_world, vp).expect("end").screen;

    assert!(wb.begin_direct_drag_at([start_screen.x, start_screen.y]));
    let move_err = wb
        .move_direct_drag([end_screen.x, end_screen.y], true)
        .expect_err("formula-locked face drag must refuse mutation");
    assert!(move_err.to_string().contains("Formula-locked"));
    let end_err = wb
        .end_direct_drag()
        .expect_err("release must surface locked provenance refusal");
    assert!(end_err.to_string().contains("Formula-locked"));

    assert_eq!(wb.session().undo_depth(), undo_before);
    assert_eq!(wb.session().program().len(), program_before);
    assert_eq!(
        wb.session().authored_rust_source(),
        Some(source),
        "authored Rust source must stay intact immediately after locked drag"
    );
    assert_eq!(
        wb.session().declared_params().len(),
        declared_before,
        "declared #[param] metadata must stay intact after locked drag"
    );
    assert!(
        wb.status.contains("Formula-locked"),
        "status must report locked provenance, got: {}",
        wb.status
    );
}

#[test]
fn loop_locked_face_drag_preserves_loop_control_flow() {
    let source = r#"use cadio_design::prelude::*;

pub fn array() -> Part {
    let mut part = Part::new("array");
    for i in 0..2 {
        part = part.box_(&format!("pad_{i}"), 12.0.mm(), 12.0.mm(), 1.0.mm(), 4.0.mm());
    }
    part
}
"#;
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    wb.call("doc.apply_rust_dsl", json!({"source": source}))
        .expect("apply rust dsl");

    let feature_id = wb.session().features()[0].id.clone();
    let top_idx = find_top_face_index(&wb, &feature_id);
    wb.call(
        "select.face",
        json!({"entity": feature_id, "index": top_idx}),
    )
    .expect("select loop pad top face");

    let target = active_target(&wb).expect("active loop-locked face target");
    let prov = target.provenance.as_ref().expect("loop provenance");
    assert!(
        prov.badge_label().starts_with("LOCKED · "),
        "expected LOCKED provenance badge, got {}",
        prov.badge_label()
    );

    let program_before = wb.session().program().len();
    let cam = *wb.session().view().camera();
    let vp = wb.session().view().viewport();
    let wpp = m::world_per_px_at(&cam, vp, target.kind.origin()).expect("wpp");
    let start_world = target.kind.origin() + target.kind.axis() * (FACE_ARROW_PX * wpp);
    let end_world = start_world + target.kind.axis() * 2.0;
    let start_screen = cam.project(start_world, vp).expect("start").screen;
    let end_screen = cam.project(end_world, vp).expect("end").screen;

    assert!(wb.begin_direct_drag_at([start_screen.x, start_screen.y]));
    let move_err = wb
        .move_direct_drag([end_screen.x, end_screen.y], true)
        .expect_err("loop-locked face drag must refuse mutation");
    assert!(move_err.to_string().contains("Loop-locked"));
    let end_err = wb
        .end_direct_drag()
        .expect_err("release must surface loop-locked provenance refusal");
    assert!(end_err.to_string().contains("Loop-locked"));

    assert_eq!(wb.session().program().len(), program_before);
    assert_eq!(
        wb.session().authored_rust_source(),
        Some(source),
        "loop source must remain intact immediately after locked drag"
    );
    assert!(
        wb.status.contains("Loop-locked"),
        "status must report loop-locked provenance, got: {}",
        wb.status
    );
}

#[test]
fn datum_plane_box_maps_extrusion_face_to_above_not_height() {
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    let datum_id = wb
        .call(
            cadio_model::commands::DATUM_PLANE,
            json!({
                "name": "front_datum",
                "origin": [0.0, 0.0, 0.0],
                "normal": [0.0, 1.0, 0.0],
                "x_axis": [1.0, 0.0, 0.0]
            }),
        )
        .expect("create xz-oriented datum plane")
        .result["id"]
        .as_str()
        .expect("datum id")
        .to_owned();
    let box_id = wb
        .call(
            "doc.create_body",
            json!({
                "plane": datum_id,
                "width": 20.0,
                "height": 12.0,
                "above": 6.0,
                "below": 2.0
            }),
        )
        .expect("create box on datum plane")
        .result["id"]
        .as_str()
        .expect("box id")
        .to_owned();

    // Find the face whose outward normal aligns with the datum plane normal (+Y).
    let body = wb
        .session()
        .document_feature(&box_id)
        .and_then(|f| f.body.as_ref())
        .expect("box body");
    let face_count = body.shells.iter().flat_map(|s| s.faces.iter()).count();
    let extrusion_face = (0..face_count)
        .find(|&idx| {
            wb.session()
                .selected_planar_face(Some((&box_id, idx)))
                .is_some_and(|frame| frame.normal.y > 0.9)
        })
        .expect("+Y extrusion face on datum plane");
    wb.call(
        "select.face",
        json!({"entity": box_id, "index": extrusion_face}),
    )
    .expect("select extrusion face");

    let target = active_target(&wb).expect("active face target");
    match &target.kind {
        DirectKind::FacePushPull { param_owner, .. } => {
            let owner = param_owner.as_ref().expect("datum plane box above owner");
            assert_eq!(
                owner.key, "above",
                "extrusion face on +Y datum must map to `above`, not `height`"
            );
            assert!((owner.base_value - 6.0).abs() < 1e-6);
        }
        other => panic!("expected FacePushPull, got {other:?}"),
    }
}

#[test]
fn edge_bidirectional_drag_outward_fillets_and_inward_chamfers() {
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    let feature_id = wb
        .call(
            "doc.create_body",
            json!({"width": 20.0, "height": 20.0, "above": 5.0, "below": 5.0}),
        )
        .expect("create_body")
        .result["id"]
        .as_str()
        .expect("body id")
        .to_owned();

    let select_edge = |wb: &mut Workbench, idx: usize| {
        let pick = cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(&feature_id),
            kind: PickKind::Edge,
            index: idx,
            depth: 0.0,
        };
        let sel = wb.session_mut().view_mut().selection_mut();
        sel.hover(Some(pick));
        sel.click(false);
    };

    // Pick a vertical edge on the box.
    let edge_count = wb.session().features()[0]
        .body
        .as_ref()
        .expect("body")
        .edges
        .len();
    let vert_edge_idx = (0..edge_count)
        .find(|&idx| {
            select_edge(&mut wb, idx);
            wb.session()
                .selected_vertical_edges(&feature_id)
                .is_some_and(|v| v.len() == 1)
        })
        .expect("vertical edge index");
    select_edge(&mut wb, vert_edge_idx);

    let target = active_target(&wb).expect("active edge target");
    assert!(target.kind.is_edge());
    assert_eq!(tag_label(&target), "← Chamfer | Fillet →");

    let prims = primitives(&wb);
    let arrow_count = prims
        .iter()
        .filter(|p| matches!(p.kind, gpu::GizmoMeshKind::Arrow { .. }))
        .count();
    assert_eq!(
        arrow_count, 2,
        "edge gizmo must emit bidirectional outward/inward arrows"
    );

    // 1. Outward drag (+2.0) -> Fillet in one atomic undo step.
    let undo_before = wb.session().undo_depth();
    drag_target_by_world_delta(&mut wb, 2.0, true);
    let fillet_tag = tag_label(&active_target(&wb).expect("dragging edge"));
    assert!(
        fillet_tag.starts_with("R "),
        "outward drag must show fillet radius tag, got {fillet_tag}"
    );
    wb.end_direct_drag().expect("commit fillet");
    assert_eq!(wb.session().undo_depth(), undo_before + 1);
    assert_eq!(
        wb.session().program().last().expect("last record").command,
        cadio_model::commands::FILLET
    );

    // 2. Undo and drag inward (-2.0) -> Chamfer in one atomic undo step.
    wb.call("doc.undo", json!({})).expect("undo fillet");
    select_edge(&mut wb, vert_edge_idx);
    let undo_before_chamfer = wb.session().undo_depth();
    drag_target_by_world_delta(&mut wb, -2.0, true);
    let chamfer_tag = tag_label(&active_target(&wb).expect("dragging edge inward"));
    assert!(
        chamfer_tag.starts_with("C "),
        "inward drag must show chamfer distance tag, got {chamfer_tag}"
    );
    wb.end_direct_drag().expect("commit chamfer");
    assert_eq!(wb.session().undo_depth(), undo_before_chamfer + 1);
    assert_eq!(
        wb.session().program().last().expect("last record").command,
        cadio_model::commands::CHAMFER
    );
}

#[test]
fn existing_fillet_outward_drag_adjusts_from_current_radius() {
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    let feature_id = wb
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 30.0, "above": 5.0, "below": 5.0}),
        )
        .expect("create_body")
        .result["id"]
        .as_str()
        .expect("body id")
        .to_owned();

    // Apply an existing legacy fillet (R = 3.0) on all vertical edges.
    wb.call(
        cadio_model::commands::FILLET,
        json!({"id": feature_id, "radius": 3.0}),
    )
    .expect("initial fillet");

    let edge_count = wb.session().features()[0]
        .body
        .as_ref()
        .expect("body")
        .edges
        .len();
    // Pick a vertical boundary edge whose post-fillet index exceeds the 4 stock corners (>= 4).
    let vert_edge_idx = (0..edge_count)
        .rev()
        .find(|&idx| {
            let pick = cadio_viewer::Pick {
                entity: cadio_viewer::EntityId::new(&feature_id),
                kind: PickKind::Edge,
                index: idx,
                depth: 0.0,
            };
            let sel = wb.session_mut().view_mut().selection_mut();
            sel.hover(Some(pick));
            sel.click(false);
            wb.session()
                .selected_vertical_edges(&feature_id)
                .is_some_and(|v| v.len() == 1 && v[0] >= 4)
        })
        .expect("vertical boundary edge with index >= 4 on 4-corner filleted box");

    let target = active_target(&wb).expect("active edge target");
    assert_eq!(tag_label(&target), "R 3.00 ↔");

    let plan = resolve_command(wb.session(), &target, 1.0).expect("resolve outward +1.0");
    assert_eq!(plan.command, cadio_model::commands::FILLET);
    assert!(
        plan.params.get("edges").is_none(),
        "adjusting an all-corner legacy fillet must preserve all-corner selection, got: {}",
        plan.params
    );
    let requested_r = plan.params["radius"].as_f64().expect("radius");
    assert!(
        (requested_r - 4.0).abs() < 1e-6,
        "outward +1.0 from R3.0 must request R4.0, got {requested_r}"
    );
    wb.call(plan.command, plan.params)
        .expect("rebuilding existing all-corner fillet to R4.0 must succeed");
    let updated_fillet = wb.session().features()[0]
        .fillet
        .as_ref()
        .expect("fillet preserved");
    assert!((updated_fillet.radius - 4.0).abs() < 1e-6);
    assert!(updated_fillet.edges.is_none());
    let mut dragging = target.clone();
    dragging.delta = 1.0;
    assert_eq!(tag_label(&dragging), "R 4.00 ↔");
    let _ = vert_edge_idx;
}

#[test]
fn authored_rust_edge_drag_without_writable_blend_preserves_source_and_params() {
    let source = r#"use cadio_design::prelude::*;

#[param(range = 2.0..=20.0)]
const thickness: Length = 5.0.mm();

pub fn plate() -> Part {
    Part::new("plate").box_("plate", 40.0.mm(), 30.0.mm(), 1.0.mm(), thickness)
}
"#;
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    wb.call("doc.apply_rust_dsl", json!({"source": source}))
        .expect("apply rust dsl");

    let feature_id = wb.session().features()[0].id.clone();
    let pick = cadio_viewer::Pick {
        entity: cadio_viewer::EntityId::new(&feature_id),
        kind: PickKind::Edge,
        index: 0,
        depth: 0.0,
    };
    let sel = wb.session_mut().view_mut().selection_mut();
    sel.hover(Some(pick));
    sel.click(false);

    let target = active_target(&wb).expect("active edge target");
    let err = resolve_command(wb.session(), &target, 2.0)
        .expect_err("edge fillet on authored Rust source without writable fillet must refuse");
    assert!(err.contains("Authored Rust source"));
    assert_eq!(wb.session().authored_rust_source(), Some(source));
    assert!(!wb.session().declared_params().is_empty());
}

#[test]
fn shallow_chamfer_bevel_face_uses_face_offset_not_primitive_resize() {
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    let box_id = wb
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 30.0, "above": 10.0, "below": 2.0}),
        )
        .expect("create box")
        .result["id"]
        .as_str()
        .expect("box id")
        .to_owned();

    // Apply a shallow asymmetric chamfer (distance_a=0.5, distance_b=4.0 -> ~7° bevel,
    // whose normal dot with +Z is ~0.992 > 0.9) on a top edge.
    let top_face_idx = find_top_face_index(&wb, &box_id);
    let body = wb.session().features()[0].body.as_ref().expect("body");
    let top_face_id = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .nth(top_face_idx)
        .expect("top face")
        .id;
    let top_edge_id = body
        .edges
        .iter()
        .find(|e| body.index().faces_of_edge(e.id).contains(&top_face_id))
        .expect("top edge")
        .id
        .value();
    wb.call(
        cadio_model::commands::CHAMFER,
        json!({
            "id": box_id,
            "edge_ids": [top_edge_id],
            "distance_a": 0.5,
            "distance_b": 4.0
        }),
    )
    .expect("shallow asymmetric chamfer");

    // Locate the generated bevel face index using Recipe::is_generated_bevel_face.
    let recipe = wb.session().features()[0].recipe.as_ref().expect("recipe");
    let bevel_face_idx = wb.session().features()[0]
        .body
        .as_ref()
        .expect("body")
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .position(|f| recipe.is_generated_bevel_face(f.id.value()))
        .expect("bevel face index");

    wb.call(
        "select.face",
        json!({"entity": box_id, "index": bevel_face_idx}),
    )
    .expect("select bevel face");
    let target = active_target(&wb).expect("active face target");
    match &target.kind {
        DirectKind::FacePushPull { param_owner, .. } => {
            assert!(
                param_owner.is_none(),
                "chamfer-generated bevel face must fall back to offset_faces, not resize primitive: {param_owner:?}"
            );
        }
        other => panic!("expected FacePushPull, got {other:?}"),
    }
    let plan = resolve_command(wb.session(), &target, 1.0).expect("resolve bevel offset");
    assert_eq!(plan.command, cadio_model::commands::OFFSET_FACES);
}

#[test]
fn cylinder_edge_drag_does_not_rewrite_cylinder_radius() {
    let source = r#"use cadio_design::prelude::*;

pub fn shaft() -> Part {
    Part::new("shaft").cylinder("body", 6.0.mm(), 10.0.mm())
}
"#;
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    wb.call("doc.apply_rust_dsl", json!({"source": source}))
        .expect("apply rust dsl");

    let feature_id = wb.session().features()[0].id.clone();
    let pick = cadio_viewer::Pick {
        entity: cadio_viewer::EntityId::new(&feature_id),
        kind: PickKind::Edge,
        index: 0,
        depth: 0.0,
    };
    let sel = wb.session_mut().view_mut().selection_mut();
    sel.hover(Some(pick));
    sel.click(false);

    let target = active_target(&wb).expect("active cylinder edge target");
    assert!(
        target.provenance.is_none(),
        "cylinder radius must not be misattributed as fillet provenance"
    );
    let err = resolve_command(wb.session(), &target, 1.0)
        .expect_err("dragging a cylinder rim must not rewrite the cylinder radius");
    assert!(err.contains("Authored Rust source"));
    assert_eq!(wb.session().authored_rust_source(), Some(source));
}

#[test]
fn bound_document_parameter_face_drag_updates_parameter_not_literal_override() {
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    wb.call("doc.set_parameter", json!({"name": "h", "expr": "5.0"}))
        .expect("set parameter h");
    let box_id = wb
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 20.0, "above": 5.0, "below": 1.0}),
        )
        .expect("create box")
        .result["id"]
        .as_str()
        .expect("box id")
        .to_owned();
    let rec_id = wb
        .session()
        .program()
        .last()
        .expect("box record")
        .id
        .clone();
    wb.call(
        "doc.bind_parameter",
        json!({"target": format!("{rec_id}.above"), "expr": "h"}),
    )
    .expect("bind above to h");

    let top_idx = find_top_face_index(&wb, &box_id);
    wb.call("select.face", json!({"entity": box_id, "index": top_idx}))
        .expect("select top face");

    let target = active_target(&wb).expect("active face target");
    let plan = resolve_command(wb.session(), &target, 3.0).expect("resolve bound face drag");
    assert_eq!(
        plan.command, "doc.set_parameter",
        "bound face drag must update driving parameter `h`, not overwrite with doc.set_params"
    );
    assert_eq!(plan.params["name"], "h");
    assert_eq!(plan.params["expr"], "8");
}

#[test]
fn clicking_face_leader_tag_opens_inline_and_commits_one_atomic_undo_with_rs_writeback() {
    let source = r#"use cadio_design::prelude::*;

pub fn plate() -> Part {
    Part::new("plate").box_("b", 20.0.mm(), 20.0.mm(), 5.0.mm(), 1.0.mm())
}
"#;
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    wb.call("doc.apply_rust_dsl", json!({"source": source}))
        .expect("apply rust dsl");

    let box_id = wb.session().features()[0].id.clone();
    let top_idx = find_top_face_index(&wb, &box_id);
    wb.call("select.face", json!({"entity": box_id, "index": top_idx}))
        .expect("select top face");

    let target = active_target(&wb).expect("active face target");
    let view = wb.session().view();
    let geom = leader_geometry(&target, view.camera(), view.viewport(), 12.0, 10.0)
        .expect("leader geometry");
    let tag_center = [
        geom.tag_pos.x + geom.tag_size[0] * 0.5,
        geom.tag_pos.y + geom.tag_size[1] * 0.5,
    ];

    // Click without dragging opens inline numeric editor.
    assert!(wb.begin_direct_drag_at(tag_center));
    wb.end_direct_drag().expect("release tag click");
    assert!(
        wb.gizmo().direct.inline.is_some(),
        "clicking 45 deg face leader tag must open inline numeric input"
    );

    let undo_before = wb.session().undo_depth();
    wb.commit_direct_inline(3.0)
        .expect("commit exact face offset");
    assert!(wb.gizmo().direct.inline.is_none());
    assert_eq!(
        wb.session().undo_depth(),
        undo_before + 1,
        "inline numeric commit must record exactly one atomic undo step"
    );
    let rewritten = wb
        .session()
        .authored_rust_source()
        .expect("rust source retained");
    assert!(
        rewritten.contains("4.0.mm()") && rewritten != source,
        "expected .rs literal write-back (1.0 + 3.0 -> 4.0), got:\n{rewritten}"
    );

    wb.call("doc.undo", json!({})).expect("undo inline commit");
    assert_eq!(wb.session().authored_rust_source(), Some(source));
}

#[test]
fn escaping_direct_tag_inline_cancels_without_mutating_document() {
    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    let box_id = wb
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 20.0, "above": 5.0, "below": 1.0}),
        )
        .expect("create box")
        .result["id"]
        .as_str()
        .expect("box id")
        .to_owned();
    let top_idx = find_top_face_index(&wb, &box_id);
    wb.call("select.face", json!({"entity": box_id, "index": top_idx}))
        .expect("select top face");

    let target = active_target(&wb).expect("active face target");
    assert!(wb.open_direct_inline(target));
    wb.type_direct_inline("42.0");

    let undo_before = wb.session().undo_depth();
    let rev_before = wb.session().revision();
    wb.call("ui.escape", json!({})).expect("escape inline edit");
    assert!(
        wb.gizmo().direct.inline.is_none(),
        "Esc must dismiss inline tag editor"
    );
    assert_eq!(wb.session().undo_depth(), undo_before);
    assert_eq!(wb.session().revision(), rev_before);
}

#[test]
fn direct_face_drag_360_continuity_in_ortho_and_persp_plus_hover_thickening() {
    use cadio_viewer::{NamedView, Projection};

    let mut wb = Workbench::new();
    setup_viewport(&mut wb);
    let box_id = wb
        .call(
            "doc.create_body",
            json!({"width": 30.0, "height": 20.0, "above": 5.0, "below": 1.0}),
        )
        .expect("create box")
        .result["id"]
        .as_str()
        .expect("box id")
        .to_owned();
    let top_idx = find_top_face_index(&wb, &box_id);
    wb.call("select.face", json!({"entity": box_id, "index": top_idx}))
        .expect("select top face");

    let target = active_target(&wb).expect("active face target");
    let vp = Viewport::new(1440.0, 900.0);

    // Hover feedback: shaft and hub radii must thicken when hovered.
    let base_prims = primitives(&wb);
    wb.gizmo_mut().direct.hover = true;
    let hover_prims = primitives(&wb);
    wb.gizmo_mut().direct.hover = false;
    match (&base_prims[0].kind, &hover_prims[0].kind) {
        (
            gpu::GizmoMeshKind::Hub { radius: r0, .. },
            gpu::GizmoMeshKind::Hub { radius: r1, .. },
        ) => assert!(r1 > r0, "hub must thicken on hover ({r0} -> {r1})"),
        _ => panic!("expected hub primitive first"),
    }
    match (&base_prims[1].kind, &hover_prims[1].kind) {
        (
            gpu::GizmoMeshKind::Arrow {
                shaft_radius: s0, ..
            },
            gpu::GizmoMeshKind::Arrow {
                shaft_radius: s1, ..
            },
        ) => assert!(s1 > s0, "arrow shaft must thicken on hover ({s0} -> {s1})"),
        _ => panic!("expected arrow primitive second"),
    }

    // 360-degree drag continuity in both Orthographic and Perspective.
    for proj in [Projection::Orthographic, Projection::Perspective] {
        for step in 0..12 {
            for pitch in [0.35_f32, 1.48_f32] {
                let mut cam = CameraState::new(target.kind.origin(), 80.0);
                cam.set_z_up(true);
                cam.set_projection(proj);
                cam.set_named_view(NamedView::Front);
                cam.orbit(std::f32::consts::TAU * (step as f32) / 12.0, pitch);

                let start_screen = cam
                    .project(target.kind.origin(), vp)
                    .expect("project origin")
                    .screen;
                let start_axis_t =
                    if m::axis_is_grazing(&cam, target.kind.origin(), target.kind.axis()) {
                        None
                    } else {
                        m::axis_param_under_screen(
                            &cam,
                            vp,
                            target.kind.origin(),
                            target.kind.axis(),
                            start_screen,
                        )
                    };
                let mut drag = DirectDrag {
                    target: target.clone(),
                    start_screen,
                    start_axis_t,
                    current_delta: 0.0,
                    moved: false,
                    dragged_from_tag: false,
                    revision: 0,
                    error: None,
                };
                let end_screen = Point2::new(start_screen.x + 28.0, start_screen.y - 28.0);
                let delta = project_drag_delta(&mut drag, &cam, vp, end_screen, false)
                    .expect("360 drag must always yield a finite delta");
                assert!(
                    delta.is_finite() && delta.abs() <= 60.0,
                    "proj={proj:?} step={step} pitch={pitch}: drag delta spiked to {delta}"
                );
            }
        }
    }

    // Perspective near-grazing continuity: dragging pixel-by-pixel must never jump backward
    // across the grazing cutoff because projection mode is fixed once at gesture start.
    let mut cam = CameraState::new(target.kind.origin(), 80.0);
    cam.set_z_up(true);
    cam.set_projection(Projection::Perspective);
    cam.set_orbit(0.0, std::f32::consts::FRAC_PI_2 - 13.0_f32.to_radians());
    let start_screen = cam
        .project(target.kind.origin(), vp)
        .expect("project origin")
        .screen;
    let start_axis_t = if m::axis_is_grazing(&cam, target.kind.origin(), target.kind.axis()) {
        None
    } else {
        m::axis_param_under_screen(
            &cam,
            vp,
            target.kind.origin(),
            target.kind.axis(),
            start_screen,
        )
    };
    let mut drag = DirectDrag {
        target,
        start_screen,
        start_axis_t,
        current_delta: 0.0,
        moved: false,
        dragged_from_tag: false,
        revision: 0,
        error: None,
    };
    let mut prev: Option<f64> = None;
    for dx in 6..=45 {
        let p = Point2::new(start_screen.x, start_screen.y - dx as f32);
        let d = project_drag_delta(&mut drag, &cam, vp, p, false).expect("continuous delta");
        if let Some(p_val) = prev {
            assert!(
                (d - p_val).abs() < 2.5,
                "near-grazing drag jumped discontinuously at dx={dx}: {p_val} -> {d}"
            );
        }
        prev = Some(d);
    }
}
