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
