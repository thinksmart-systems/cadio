//! End-to-end modeling tests for semantic topology selectors (`semantic-topology-selectors`).

use std::f64::consts::PI;

use cadio_app::session::{CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_model::selector::{EdgeSelector, FaceSelector};
use serde_json::{Value, json};

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn call_session(
    registry: &Registry,
    session: &mut Session,
    id: &str,
    params: Value,
) -> Result<Value, CommandError> {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .map(|out| out.result)
}

#[test]
fn fillet_chamfer_shell_draft_accept_semantic_selectors() {
    let reg = strict_registry();

    // 1. doc.fillet with vertical convex selector on 20 x 10 x 4 box
    let mut session = Session::new();
    let created = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create box");
    let body_id = created["id"].as_str().expect("body id").to_owned();

    let sel = EdgeSelector::Vertical.and(EdgeSelector::Convex);
    call_session(
        &reg,
        &mut session,
        "doc.fillet",
        json!({ "id": body_id, "radius": 2.0, "selector": sel }),
    )
    .expect("semantic fillet");
    let body = session
        .features()
        .iter()
        .find(|f| f.id == body_id)
        .and_then(|f| f.body.as_ref())
        .expect("filleted body");
    let expected_vol = 20.0 * 10.0 * 4.0 - (4.0 - PI) * 2.0 * 2.0 * 4.0;
    let actual_vol = cadio_kernel::mass::volume(body);
    assert!(
        (actual_vol - expected_vol).abs() < 1e-3,
        "expected volume {expected_vol}, got {actual_vol}"
    );

    // 2. doc.chamfer with Between(Top, Right) selector
    let mut session = Session::new();
    let created = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create box");
    let body_id = created["id"].as_str().expect("body id").to_owned();
    let top_right = EdgeSelector::Between {
        a: Box::new(FaceSelector::Top),
        b: Box::new(FaceSelector::Right),
    };
    call_session(
        &reg,
        &mut session,
        "doc.chamfer",
        json!({ "id": body_id, "distance": 0.5, "selector": top_right }),
    )
    .expect("semantic chamfer");
    let body = session
        .features()
        .iter()
        .find(|f| f.id == body_id)
        .and_then(|f| f.body.as_ref())
        .expect("chamfered body");
    assert!(cadio_kernel::mass::volume(body) < 20.0 * 10.0 * 4.0);

    // 3. doc.shell with FaceSelector::Top
    let mut session = Session::new();
    let created = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create box");
    let body_id = created["id"].as_str().expect("body id").to_owned();
    let shelled = call_session(
        &reg,
        &mut session,
        "doc.shell",
        json!({ "id": body_id, "wall": 1.0, "selector": FaceSelector::Top }),
    )
    .expect("semantic shell");
    let shell_id = shelled["id"].as_str().expect("shell id");
    let body = session
        .features()
        .iter()
        .find(|f| f.id == shell_id)
        .and_then(|f| f.body.as_ref())
        .expect("shelled body");
    let expected_shell_vol = 20.0 * 10.0 * 4.0 - 18.0 * 8.0 * 3.0;
    let actual_shell_vol = cadio_kernel::mass::volume(body);
    assert!(
        (actual_shell_vol - expected_shell_vol).abs() < 1e-2,
        "expected shell volume {expected_shell_vol}, got {actual_shell_vol}"
    );

    // 4. doc.draft with FaceSelector::Sides
    let mut session = Session::new();
    let created = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create box");
    let body_id = created["id"].as_str().expect("body id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.draft",
        json!({
            "id": body_id,
            "selector": FaceSelector::Sides,
            "neutral_plane": "xy",
            "pull_direction": "z",
            "angle_degrees": 3.0
        }),
    )
    .expect("semantic draft");
}

#[test]
fn mutually_exclusive_raw_ids_and_selector_refuses_with_invalid_params() {
    let reg = strict_registry();
    let mut session = Session::new();
    let created = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create box");
    let body_id = created["id"].as_str().expect("body id").to_owned();
    let rev_before = session.revision();

    let err = call_session(
        &reg,
        &mut session,
        "doc.fillet",
        json!({
            "id": body_id,
            "edge_ids": [1],
            "selector": EdgeSelector::Vertical,
            "radius": 1.0
        }),
    )
    .expect_err("fillet with both edge_ids and selector must refuse");
    assert_eq!(err.to_json()["kind"], json!("invalid_params"));
    assert_eq!(session.revision(), rev_before);

    let err = call_session(
        &reg,
        &mut session,
        "doc.chamfer",
        json!({
            "id": body_id,
            "edge_ids": [1],
            "selector": EdgeSelector::TopRim,
            "distance": 0.5
        }),
    )
    .expect_err("chamfer with both edge_ids and selector must refuse");
    assert_eq!(err.to_json()["kind"], json!("invalid_params"));
    assert_eq!(session.revision(), rev_before);

    let err = call_session(
        &reg,
        &mut session,
        "doc.shell",
        json!({
            "id": body_id,
            "open": "top",
            "selector": FaceSelector::Top,
            "wall": 1.0
        }),
    )
    .expect_err("shell with both open and selector must refuse");
    assert_eq!(err.to_json()["kind"], json!("invalid_params"));
    assert_eq!(session.revision(), rev_before);

    let err = call_session(
        &reg,
        &mut session,
        "doc.draft",
        json!({
            "id": body_id,
            "face_ids": [1],
            "selector": FaceSelector::Sides,
            "neutral_plane": "xy",
            "pull_direction": "z",
            "angle_degrees": 3.0
        }),
    )
    .expect_err("draft with both face_ids and selector must refuse");
    assert_eq!(err.to_json()["kind"], json!("invalid_params"));
    assert_eq!(session.revision(), rev_before);
}

#[test]
fn empty_selection_and_unknown_feature_refuse_without_mutating_revision() {
    let reg = strict_registry();
    let mut session = Session::new();
    let created = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create box");
    let body_id = created["id"].as_str().expect("body id").to_owned();
    let rev_before = session.revision();

    let err = call_session(
        &reg,
        &mut session,
        "doc.fillet",
        json!({
            "id": body_id,
            "selector": EdgeSelector::Concave,
            "radius": 1.0
        }),
    )
    .expect_err("concave on convex box must refuse");
    assert!(
        err.to_string().contains("empty_selection"),
        "expected empty_selection, got: {err}"
    );
    assert_eq!(session.revision(), rev_before);

    let err = call_session(
        &reg,
        &mut session,
        "doc.fillet",
        json!({
            "id": body_id,
            "selector": EdgeSelector::SeamOf { feature: "missing_bore".to_owned() },
            "radius": 1.0
        }),
    )
    .expect_err("unknown feature must refuse");
    assert!(
        err.to_string().contains("unknown_feature"),
        "expected unknown_feature, got: {err}"
    );
    assert!(err.to_string().contains("missing_bore"));
    assert_eq!(session.revision(), rev_before);
}

#[test]
fn sequential_bores_keep_distinct_tool_and_cut_lineage() {
    let reg = strict_registry();
    let mut session = Session::new();
    let plate = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 40.0, "height": 16.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create plate");
    let plate_id = plate["id"].as_str().expect("plate id").to_owned();

    let bore1 = call_session(
        &reg,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 2.0, "height": 10.0 }),
    )
    .expect("bore1");
    let bore1_id = bore1["id"].as_str().expect("bore1 id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.place",
        json!({ "id": bore1_id, "x": -8.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("place bore1");

    let cut1 = call_session(
        &reg,
        &mut session,
        "doc.cut",
        json!({ "target": plate_id, "tool": bore1_id }),
    )
    .expect("cut1");
    let cut1_id = cut1["id"].as_str().expect("cut1 id").to_owned();

    let bore2 = call_session(
        &reg,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 2.5, "height": 10.0 }),
    )
    .expect("bore2");
    let bore2_id = bore2["id"].as_str().expect("bore2 id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.place",
        json!({ "id": bore2_id, "x": 8.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("place bore2");

    let cut2 = call_session(
        &reg,
        &mut session,
        "doc.cut",
        json!({ "target": cut1_id, "tool": bore2_id }),
    )
    .expect("cut2");
    let cut2_id = cut2["id"].as_str().expect("cut2 id").to_owned();

    let body = session
        .features()
        .iter()
        .find(|f| f.id == cut2_id)
        .and_then(|f| f.body.as_ref())
        .expect("cut2 body");
    let journal = session
        .brep_scope()
        .feature_journal(&cut2_id)
        .expect("cut2 journal");

    // CreatedBy(bore2) and CreatedBy(cut2) select ONLY the second bore wall (1 face), never bore1.
    let bore2_faces = cadio_kernel::selector::select_faces(
        body,
        Some(journal),
        &FaceSelector::CreatedBy {
            feature: bore2_id.clone(),
        },
    )
    .expect("created_by bore2");
    let cut2_faces = cadio_kernel::selector::select_faces(
        body,
        Some(journal),
        &FaceSelector::CreatedBy {
            feature: cut2_id.clone(),
        },
    )
    .expect("created_by cut2");
    assert_eq!(bore2_faces.len(), 1, "only second bore wall");
    assert_eq!(cut2_faces, bore2_faces);

    // SeamOf(bore2) and SeamOf(cut2) select ONLY the 2 rims of the second bore (not bore1's rims).
    let bore2_seam = cadio_kernel::selector::select_edges(
        body,
        Some(journal),
        &EdgeSelector::SeamOf { feature: bore2_id },
    )
    .expect("seam_of bore2");
    let cut2_seam = cadio_kernel::selector::select_edges(
        body,
        Some(journal),
        &EdgeSelector::SeamOf { feature: cut2_id },
    )
    .expect("seam_of cut2");
    assert_eq!(bore2_seam.len(), 2, "only second bore top+bottom rims");
    assert_eq!(cut2_seam, bore2_seam);
}

#[test]
fn multi_tool_boolean_registers_every_tool_operand_lineage() {
    let reg = strict_registry();
    let mut session = Session::new();
    let plate = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 40.0, "height": 16.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create plate");
    let plate_id = plate["id"].as_str().expect("plate id").to_owned();

    let bore1 = call_session(
        &reg,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 2.0, "height": 10.0 }),
    )
    .expect("bore1");
    let bore1_id = bore1["id"].as_str().expect("bore1 id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.place",
        json!({ "id": bore1_id, "x": -8.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("place bore1");

    let bore2 = call_session(
        &reg,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 2.0, "height": 10.0 }),
    )
    .expect("bore2");
    let bore2_id = bore2["id"].as_str().expect("bore2 id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.place",
        json!({ "id": bore2_id, "x": 8.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("place bore2");

    let cut = call_session(
        &reg,
        &mut session,
        "doc.boolean",
        json!({
            "a": plate_id,
            "b": bore1_id,
            "tools": [bore2_id],
            "operation": "removal"
        }),
    )
    .expect("multi-tool removal boolean");
    let cut_id = cut["id"].as_str().expect("cut id").to_owned();

    let body = session
        .document_feature(&cut_id)
        .and_then(|f| f.body.as_deref())
        .expect("cut body");
    let journal = session
        .brep_scope()
        .feature_journal(&cut_id)
        .expect("cut journal");

    let b1_faces = cadio_kernel::selector::select_faces(
        body,
        Some(journal),
        &FaceSelector::CreatedBy { feature: bore1_id },
    )
    .expect("created_by bore1");
    let b2_faces = cadio_kernel::selector::select_faces(
        body,
        Some(journal),
        &FaceSelector::CreatedBy { feature: bore2_id },
    )
    .expect("created_by bore2");
    let cut_faces = cadio_kernel::selector::select_faces(
        body,
        Some(journal),
        &FaceSelector::CreatedBy { feature: cut_id },
    )
    .expect("created_by cut");

    assert_eq!(b1_faces.len(), 1, "bore1 wall");
    assert_eq!(b2_faces.len(), 1, "bore2 wall");
    assert_ne!(b1_faces, b2_faces);
    assert_eq!(cut_faces.len(), 2, "combined bore1 + bore2 walls");
}

#[test]
fn union_with_derived_bored_tool_preserves_tool_ancestor_lineage() {
    let reg = strict_registry();
    let mut session = Session::new();

    // Create a base block at x = -12 and a separate bored plate at x = +4, then union(base, bored).
    let base = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 16.0, "height": 16.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("base");
    let base_id = base["id"].as_str().expect("base id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.place",
        json!({ "id": base_id, "x": -10.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("place base");

    let plate = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 16.0, "height": 16.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("plate");
    let plate_id = plate["id"].as_str().expect("plate id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.place",
        json!({ "id": plate_id, "x": 4.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("place plate");

    let bore = call_session(
        &reg,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 2.0, "height": 10.0 }),
    )
    .expect("bore");
    let bore_id = bore["id"].as_str().expect("bore id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.place",
        json!({ "id": bore_id, "x": 6.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("place bore");

    let bored = call_session(
        &reg,
        &mut session,
        "doc.cut",
        json!({ "target": plate_id, "tool": bore_id }),
    )
    .expect("cut bore");
    let bored_id = bored["id"].as_str().expect("bored id").to_owned();

    let joined = call_session(
        &reg,
        &mut session,
        "doc.boolean",
        json!({ "a": base_id, "b": bored_id, "operation": "union" }),
    )
    .expect("union base with bored plate");
    let joined_id = joined["id"].as_str().expect("joined id").to_owned();

    let body = session
        .document_feature(&joined_id)
        .and_then(|f| f.body.as_deref())
        .expect("joined body");
    let journal = session
        .brep_scope()
        .feature_journal(&joined_id)
        .expect("joined journal");

    let bore_faces = cadio_kernel::selector::select_faces(
        body,
        Some(journal),
        &FaceSelector::CreatedBy {
            feature: bore_id.clone(),
        },
    )
    .expect("created_by bore survives union as tool b");
    assert_eq!(bore_faces.len(), 1, "surviving bore cylindrical wall");

    let bore_seam = cadio_kernel::selector::select_edges(
        body,
        Some(journal),
        &EdgeSelector::SeamOf { feature: bore_id },
    )
    .expect("seam_of bore survives union as tool b");
    assert_eq!(bore_seam.len(), 2, "surviving bore top+bottom rims");
}

#[test]
fn union_of_equal_thickness_offset_boxes_remaps_parent_lineage_without_journal() {
    let reg = strict_registry();
    let mut session = Session::new();

    let box_a = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("box_a");
    let box_a_id = box_a["id"].as_str().expect("box_a id").to_owned();

    let box_b = call_session(
        &reg,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("box_b");
    let box_b_id = box_b["id"].as_str().expect("box_b id").to_owned();
    call_session(
        &reg,
        &mut session,
        "doc.place",
        json!({ "id": box_b_id, "x": 5.0, "y": 5.0, "z": 0.0 }),
    )
    .expect("place box_b diagonally");

    let union = call_session(
        &reg,
        &mut session,
        "doc.boolean",
        json!({ "a": box_a_id, "b": box_b_id, "operation": "union" }),
    )
    .expect("union equal-thickness diagonally offset boxes");
    let union_id = union["id"].as_str().expect("union id").to_owned();

    let body = session
        .document_feature(&union_id)
        .and_then(|f| f.body.as_deref())
        .expect("union body");
    let journal = session
        .brep_scope()
        .feature_journal(&union_id)
        .expect("union journal");

    let a_faces = cadio_kernel::selector::select_faces_required(
        body,
        Some(journal),
        &FaceSelector::CreatedBy { feature: box_a_id },
    )
    .expect("created_by(box_a) must remap surviving faces even without an operation journal");
    assert!(
        !a_faces.is_empty(),
        "expected surviving faces from box_a in L-shaped prism union"
    );
}
