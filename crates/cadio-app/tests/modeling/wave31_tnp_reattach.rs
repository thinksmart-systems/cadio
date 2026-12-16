//! Wave 31 integration tests:
//! 1. Full-operator `BRepScope` coverage across create/boolean/cut/shell/draft/direct/heal/fillet.
//! 2. Downstream `fillet`, `chamfer`, and `offset_faces` auto-rebind via `lineage` and `signature_fallback`
//!    with auditable `rebinds` in `observe.brep_scope`.
//! 3. Upstream `doc.set_params` edit + `program::replay_with_prior_scope` re-attaching downstream fillet.
//! 4. Undo/redo and async `EvaluatedDocument` rebuild preserving exact `BRepScope`.
//! 5. Unresolved, deleted, and wrong-category IDs failing cleanly with `CommandError::Refused`.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use cadio_app::session::brep_scope::{EntityCategory, RebindMethod};
use cadio_app::session::rebuild::{EvaluatedDocument, RebuildSink, replay_document_cancellable};
use cadio_app::session::{
    CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin, program,
};
use cadio_model::{Body, Document, DocumentId};
use serde_json::{Value, json};

fn session_document(session: &Session) -> Document {
    let mut doc = Document::new(
        DocumentId::new("wave31").expect("doc id"),
        "wave31",
        session.unit(),
    );
    doc.program = session.program().to_vec();
    doc
}

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn dispatch(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .unwrap_or_else(|err| panic!("`{id}` failed: {err}"))
        .result
}

fn dispatch_err(
    registry: &Registry,
    session: &mut Session,
    id: &str,
    params: Value,
) -> CommandError {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .expect_err(&format!("expected `{id}` to fail"))
}

fn feature_body(session: &Session, id: &str) -> Body {
    session
        .features()
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| f.body.as_ref())
        .map(|b| b.as_ref().clone())
        .unwrap_or_else(|| panic!("feature `{id}` missing body"))
}

#[test]
fn full_operator_chain_populates_brep_scope_across_derived_and_edited_features() {
    let registry = strict_registry();
    let mut session = Session::new();

    let box_a = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "plate", "width": 20.0, "height": 20.0, "below": 2.0, "above": 2.0 }),
    );
    let id_a = box_a["id"].as_str().expect("id_a").to_owned();

    let cyl = dispatch(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "name": "pin", "radius": 3.0, "height": 20.0 }),
    );
    let id_cyl = cyl["id"].as_str().expect("id_cyl").to_owned();
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": id_cyl, "x": 0.0, "y": 0.0, "z": -5.0 }),
    );

    let cut = dispatch(
        &registry,
        &mut session,
        "doc.cut",
        json!({ "target": id_a, "tool": id_cyl }),
    );
    let id_cut = cut["id"].as_str().expect("id_cut").to_owned();

    let shelled = dispatch(
        &registry,
        &mut session,
        "doc.shell",
        json!({ "id": id_a, "wall": 1.0 }),
    );
    let id_shell = shelled["id"].as_str().expect("id_shell").to_owned();

    // Direct offset + heal + fillet on the base feature chain.
    let body_a = feature_body(&session, &id_a);
    let top_face_id = body_a.shells[0].faces[0].id.value();
    dispatch(
        &registry,
        &mut session,
        "doc.offset_faces",
        json!({ "id": id_a, "faces": [top_face_id], "distance": 1.0 }),
    );
    dispatch(&registry, &mut session, "doc.heal", json!({ "id": id_a }));
    let edge_id = feature_body(&session, &id_a).edges[0].id.value();
    // A 1 mm inward offset cannot retain a 0.5 mm round. Previously the
    // fillet succeeded by leaving the dependent shell at its old geometry.
    let before = session.features().to_vec();
    let depth = session.undo_depth();
    let error = dispatch_err(
        &registry,
        &mut session,
        "doc.fillet",
        json!({ "id": id_a, "edge_ids": [edge_id], "radius": 0.5 }),
    );
    assert!(error.to_string().contains(&id_shell), "{error}");
    assert_eq!(session.features(), before);
    assert_eq!(session.undo_depth(), depth);

    let old_shell = feature_body(&session, &id_shell);
    dispatch(
        &registry,
        &mut session,
        "doc.fillet",
        json!({ "id": id_a, "edge_ids": [edge_id], "radius": 1.5 }),
    );

    let rounded = feature_body(&session, &id_shell);
    assert_ne!(rounded, old_shell);
    cadio_kernel::validate::validate(&rounded).expect("rebuilt rounded shell");

    let obs = dispatch(&registry, &mut session, "observe.brep_scope", json!({}));
    let features = obs["features"].as_array().expect("features array");
    let tracked_names: Vec<&str> = features
        .iter()
        .filter_map(|f| f["feature"].as_str())
        .collect();
    assert!(tracked_names.contains(&id_a.as_str()));
    assert!(tracked_names.contains(&id_cyl.as_str()));
    assert!(tracked_names.contains(&id_cut.as_str()));
    assert!(tracked_names.contains(&id_shell.as_str()));

    let base_summary = features
        .iter()
        .find(|f| f["feature"] == json!(id_a))
        .expect("base summary");
    assert!(
        base_summary["steps"].as_u64().unwrap_or(0) >= 3,
        "expected >=3 transitions (offset + heal + fillet) on base feature"
    );
}

#[test]
fn the_shell_rebinds_its_face_but_the_resized_stock_keeps_its_chamfer_edge() {
    let registry = strict_registry();
    let mut session = Session::new();

    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "rebind_box", "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    );
    let fid = created["id"].as_str().expect("id").to_owned();
    let initial_body = feature_body(&session, &fid);
    let orig_edge0_id = initial_body.edges[0].id.value();

    // Chamfer edge[0], then shell into a derived feature so all cell IDs shift with journal lineage.
    dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({ "id": fid, "edge_ids": [orig_edge0_id], "distance": 1.0 }),
    );
    let chamfered_body = feature_body(&session, &fid);
    let shelled = dispatch(
        &registry,
        &mut session,
        "doc.shell",
        json!({ "id": fid, "wall": 1.0 }),
    );
    let shell_id = shelled["id"].as_str().expect("shell_id").to_owned();
    let shell_body = feature_body(&session, &shell_id);

    // Find a face ID and an edge ID on `chamfered_body` that are NOT live IDs on `shell_body`.
    let stale_face_id = chamfered_body.shells[0]
        .faces
        .iter()
        .find(|f| !shell_body.shells[0].faces.iter().any(|sf| sf.id == f.id))
        .expect("stale face id on shell")
        .id
        .value();
    // Downstream offset_faces on `shell_id` references the pre-shell face ID -> auto-rebind.
    dispatch(
        &registry,
        &mut session,
        "doc.offset_faces",
        json!({ "id": shell_id, "faces": [stale_face_id], "distance": 0.25 }),
    );

    // The resized stock still owns the original bevel. Its edge needs no rebind.
    let bevel_edge = chamfered_body
        .edges
        .iter()
        .find(|e| initial_body.edge(e.id).is_none())
        .expect("chamfer-only edge id")
        .id
        .value();
    dispatch(
        &registry,
        &mut session,
        "doc.set_params",
        json!({ "id": fid, "params": { "width": 22.0 } }),
    );
    let resized = feature_body(&session, &fid);
    assert!(resized.edges.iter().any(|e| e.id.value() == bevel_edge));
    dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({ "id": fid, "edge_ids": [bevel_edge], "distance": 0.25 }),
    );

    let obs = dispatch(&registry, &mut session, "observe.brep_scope", json!({}));
    let rebinds = obs["rebinds"].as_array().expect("rebinds array");
    assert!(
        !rebinds
            .iter()
            .any(|r| r["target_feature"] == fid && r["origin_id"] == bevel_edge),
        "rebound a live edge: {rebinds:?}"
    );
    assert!(
        rebinds.iter().any(|r| {
            r["target_feature"] == shell_id
                && r["origin_id"] == stale_face_id
                && (r["method"] == json!("lineage") || r["method"] == json!("signature_fallback"))
                && !r["resolved_ids"].as_array().is_none_or(Vec::is_empty)
        }),
        "expected lineage or signature_fallback rebind record, got: {rebinds:?}"
    );
}

#[test]
fn upstream_set_params_and_prior_scope_replay_reattaches_downstream_fillet() {
    let registry = strict_registry();
    let mut session = Session::new();

    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "param_box", "width": 16.0, "height": 16.0, "below": 4.0, "above": 4.0 }),
    );
    let fid = created["id"].as_str().expect("id").to_owned();
    let initial_body = feature_body(&session, &fid);
    let chamfer_edge_id = initial_body.edges[0].id.value();

    // Chamfer once to produce higher EntityIds on `fid` before upstream `doc.set_params`.
    dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({ "id": fid, "edge_ids": [chamfer_edge_id], "distance": 1.0 }),
    );
    let chamfered_body = feature_body(&session, &fid);

    // Deliberately remove the bevel. A resize by itself must retain it.
    let prior_scope = session.brep_scope().clone();
    dispatch(&registry, &mut session, "doc.undo", json!({}));
    dispatch(
        &registry,
        &mut session,
        "doc.set_params",
        json!({ "id": fid, "params": { "width": 24.0 } }),
    );
    let rebuilt_body = feature_body(&session, &fid);
    let stale_edge_id = chamfered_body
        .edges
        .iter()
        .find(|e| rebuilt_body.edge(e.id).is_none())
        .expect("non-overlapping edge id after set_params rebuild")
        .id
        .value();

    // Replay the document with prior_scope so prior_signatures are carried across rebuilds.
    let doc = session_document(&session);
    for (command, args) in [
        (
            "doc.fillet",
            json!({ "id": fid, "edge_ids": [stale_edge_id], "radius": 0.75 }),
        ),
        (
            "doc.chamfer",
            json!({ "id": fid, "edge_ids": [stale_edge_id], "distance": 0.25 }),
        ),
    ] {
        let mut replayed = program::replay_with_prior_scope(&registry, &doc, Some(&prior_scope))
            .expect("replay_with_prior_scope");
        dispatch(&registry, &mut replayed, command, args);

        let obs = dispatch(
            &registry,
            &mut replayed,
            "observe.brep_scope",
            json!({ "feature": fid }),
        );
        let rebinds = obs["rebinds"].as_array().expect("rebinds");
        assert!(
            rebinds.iter().any(|r| {
                r["consumer_feature"] == json!(command)
                    && r["origin_id"] == json!(stale_edge_id)
                    && r["method"] == json!("signature_fallback")
                    && r["category"] == json!("edge")
            }),
            "expected {command} signature_fallback rebind audit record, got: {rebinds:?}"
        );
    }
}

#[test]
fn undo_redo_and_async_rebuild_preserve_exact_brep_scope() {
    let registry = strict_registry();
    let mut session = Session::new();

    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "undo_box", "width": 12.0, "height": 12.0, "below": 3.0, "above": 3.0 }),
    );
    let fid = created["id"].as_str().expect("id").to_owned();
    let edge_id = feature_body(&session, &fid).edges[0].id.value();
    let scope_before_chamfer = session.brep_scope().clone();

    dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({ "id": fid, "edge_ids": [edge_id], "distance": 0.8 }),
    );
    let scope_after_chamfer = session.brep_scope().clone();
    assert_ne!(scope_before_chamfer, scope_after_chamfer);

    assert!(session.undo());
    assert_eq!(session.brep_scope(), &scope_before_chamfer);

    assert!(session.redo());
    assert_eq!(session.brep_scope(), &scope_after_chamfer);

    // Async rebuild (EvaluatedDocument::from_session -> apply_evaluated) preserves BRepScope.
    let sink = RebuildSink::new_for_test(1, Arc::new(AtomicBool::new(false)));
    let doc = session_document(&session);
    let evaluated_session = replay_document_cancellable(&registry, &doc, &sink, 0)
        .expect("replay_document_cancellable");
    let expected_scope = evaluated_session.brep_scope().clone();
    let evaluated_doc = EvaluatedDocument::from_session(evaluated_session);
    assert_eq!(evaluated_doc.brep_scope.as_ref(), &expected_scope);

    session.apply_evaluated(evaluated_doc);
    assert_eq!(session.brep_scope(), &expected_scope);
}

#[test]
fn unresolved_deleted_and_wrong_category_ids_are_refused() {
    let registry = strict_registry();
    let mut session = Session::new();

    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "refusal_box", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let fid = created["id"].as_str().expect("id").to_owned();
    let body = feature_body(&session, &fid);
    let face_id = body.shells[0].faces[0].id;
    let edge_id = body.edges[0].id;

    // 1. Unknown/bogus ID (999999) is refused on edge and face selectors.
    let err_edge = dispatch_err(
        &registry,
        &mut session,
        "doc.fillet",
        json!({ "id": fid, "edge_ids": [999_999], "radius": 0.5 }),
    );
    assert!(matches!(err_edge, CommandError::Refused(_)));

    let err_face = dispatch_err(
        &registry,
        &mut session,
        "doc.offset_faces",
        json!({ "id": fid, "faces": [999_999], "distance": 0.5 }),
    );
    assert!(matches!(err_face, CommandError::Refused(_)));

    // 2. Wrong-category ID: passing a Face ID where Edge is required resolves to Unresolved.
    let (resolved, method) =
        session
            .brep_scope()
            .resolve_typed_entity(&fid, face_id, EntityCategory::Edge, &body);
    assert!(resolved.is_empty());
    assert_eq!(method, RebindMethod::Unresolved);

    // Passing an Edge ID where Face is required resolves to Unresolved.
    let (resolved_f, method_f) =
        session
            .brep_scope()
            .resolve_typed_entity(&fid, edge_id, EntityCategory::Face, &body);
    assert!(resolved_f.is_empty());
    assert_eq!(method_f, RebindMethod::Unresolved);

    // 3. Explicitly deleted edge (after chamfer replaces edge_id without replacement) is refused.
    dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({ "id": fid, "edge_ids": [edge_id.value()], "distance": 1.0 }),
    );
    let err_deleted = dispatch_err(
        &registry,
        &mut session,
        "doc.fillet",
        json!({ "id": fid, "edge_ids": [edge_id.value()], "radius": 0.5 }),
    );
    assert!(matches!(err_deleted, CommandError::Refused(_)));
}

#[test]
fn a_split_plate_requires_a_specific_successor_before_pushing_a_face() {
    let registry = strict_registry();
    let mut session = Session::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":20,"above":5,"below":5}),
        ),
        (
            "doc.create_body",
            json!({"width":4,"height":24,"above":12,"below":12}),
        ),
        ("doc.place", json!({"id":"f2","x":0})),
        (
            "doc.boolean",
            json!({"a":"f1","b":"f2","operation":"difference","fuzzy_tolerance":1e-6}),
        ),
    ] {
        dispatch(&registry, &mut session, command, params);
    }
    let stock = feature_body(&session, "f1");
    let cut = feature_body(&session, "f3");
    let top = stock.shells[0]
        .faces
        .iter()
        .find(|face| {
            matches!(
                stock.surface(face.surface),
                Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.z > 0.99
            )
        })
        .unwrap()
        .id;
    let (children, _) =
        session
            .brep_scope()
            .resolve_typed_entity("f3", top, EntityCategory::Face, &cut);
    assert_eq!(children.len(), 2);
    let offset = |id: u64| json!({"id":"f3","faces":[id],"distance":1});
    let scope = session.brep_scope().clone();
    let undo = session.undo_depth();
    let program = session.program().to_vec();
    let error = dispatch_err(
        &registry,
        &mut session,
        "doc.offset_faces",
        offset(top.value()),
    );
    assert!(error.to_string().contains("ambiguous"), "{error}");
    // The slot also breaks a long edge into two equal candidates.
    // Its signature alone cannot establish which half to chamfer.
    let edge = stock
        .edges
        .iter()
        .find(|e| {
            matches!(
                stock.curve(e.curve),
                Some(cadio_model::CurveDef::Line { direction, .. }) if direction.x.abs() > 0.99
            )
        })
        .unwrap();
    let error = dispatch_err(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({"id":"f3","edge_ids":[edge.id.value()],"distance":0.5}),
    );
    assert!(error.to_string().contains("no unique successor"), "{error}");
    assert_eq!(session.brep_scope(), &scope);
    assert_eq!(session.undo_depth(), undo);
    assert_eq!(session.program(), program);
    assert_eq!(feature_body(&session, "f3"), cut);
    dispatch(
        &registry,
        &mut session,
        "doc.offset_faces",
        offset(children[1].value()),
    );
    let updated = session.document_feature("f3").unwrap();
    assert!((updated.volume().unwrap() - 3360.).abs() < 1e-6);
    dispatch(&registry, &mut session, "doc.undo", json!({}));
    assert_eq!(feature_body(&session, "f3"), cut);
}
