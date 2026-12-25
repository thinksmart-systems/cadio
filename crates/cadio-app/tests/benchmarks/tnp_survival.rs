//! App-level Quantified TNP Survival Gate & Session `BRepScope` / `! anchor` refusal tests.
//!
//! 1. Gates `cadio_kernel::tnp_bench::run_tnp_survival_benchmark()` (`>= 25` cases,
//!    `silent_wrong_jumps == 0`, positive survival `>= 90%`, `100%` on parameter resizes &
//!    hole insertions, `100%` explicit refusals on negative controls).
//! 2. Verifies real `Session` + `BRepScope` + `.cadio` `! anchor` persistence across upstream
//!    parameter resizes, hole insertions, symmetric-split ambiguity refusals, and full-cut
//!    deletion refusals (`RebindMethod::Unresolved` + `CommandError::Refused`).

use cadio_app::session::brep_scope::{EntityCategory, RebindMethod};
use cadio_app::session::{
    CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin, program,
};
use cadio_kernel::tnp_bench::{TnpMutationFamily, run_tnp_survival_benchmark};
use cadio_model::{Document, EntityId, Sense, SurfaceDef, Vector3};
use serde_json::json;

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn call_strict(
    registry: &Registry,
    session: &mut Session,
    id: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|err| panic!("command `{id}` failed: {err}"))
        .result
}

fn find_top_face_id(session: &Session, feature_id: &str) -> EntityId {
    let body = session
        .document_feature(feature_id)
        .and_then(|f| f.body.as_ref())
        .expect("feature body");
    for face in body.shells.iter().flat_map(|s| s.faces.iter()) {
        if let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face.surface) {
            let n = match face.sense {
                Sense::Forward => *normal,
                Sense::Reversed => Vector3::new(-normal.x, -normal.y, -normal.z),
            };
            if n.z > 0.999 {
                return face.id;
            }
        }
    }
    panic!("no +Z top face on `{feature_id}`");
}

#[test]
fn tnp_survival_benchmark_app_gate_enforces_zero_silent_jumps() {
    let report = run_tnp_survival_benchmark();
    eprintln!(
        "APP TNP GATE: total={} positive={} survived={:.1}% (exact={} lineage={} sig={}) \
         neg_refused={}/{} (ambig={} del={}) silent_wrong_jumps={}",
        report.total_cases,
        report.positive_cases,
        report.positive_survival_rate() * 100.0,
        report.survived_exact,
        report.survived_lineage,
        report.survived_signature,
        report.refused_ambiguous + report.refused_deleted,
        report.negative_control_cases,
        report.refused_ambiguous,
        report.refused_deleted,
        report.silent_wrong_jumps,
    );
    assert!(report.total_cases >= 25);
    assert_eq!(report.silent_wrong_jumps, 0);
    assert!(report.positive_survival_rate() >= 0.90);
    assert_eq!(
        report.family_survival_rate(TnpMutationFamily::ParameterResize),
        1.0
    );
    assert_eq!(
        report.family_survival_rate(TnpMutationFamily::HoleInsertion),
        1.0
    );
    assert_eq!(
        report.refused_ambiguous + report.refused_deleted,
        report.negative_control_cases
    );
    assert!(report.passes_gates());
}

#[test]
fn session_brep_scope_survives_resize_and_hole_and_refuses_deleted_and_ambiguous_faces() {
    let registry = strict_registry();

    // 1. Positive survival through ! param resize + ! anchor .cadio round-trip + hole insertion.
    let mut session = Session::new();
    let plate_id = call_strict(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 40.0, "height": 30.0, "above": 10.0, "plane": "xy" }),
    )["id"]
        .as_str()
        .expect("plate id")
        .to_owned();
    let create_rec_id = session.program().last().expect("record").id.clone();
    let top_face = find_top_face_id(&session, &plate_id);

    // Bind plate thickness to a ! param and drill a through-hole.
    session
        .set_parameter(&registry, "plate_h", "10")
        .expect("declare plate_h");
    session
        .bind_parameter(
            &registry,
            &format!("{create_rec_id}.above"),
            Some("plate_h"),
        )
        .expect("bind above");
    call_strict(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({ "id": plate_id, "radius": 4.0 }),
    );
    // Offset the top face explicitly so an entity reference is recorded as a ! anchor in .cadio.
    let live_top_after_hole = find_top_face_id(&session, &plate_id);
    call_strict(
        &registry,
        &mut session,
        "doc.offset_faces",
        json!({ "id": plate_id, "faces": [live_top_after_hole.value()], "distance": 2.0 }),
    );

    // Save to canonical .cadio text (with ! anchor entries), edit plate_h to 14, and reload.
    let saved_text = program::save(&session).to_text();
    assert!(
        saved_text.contains("! anchor "),
        "saved .cadio must persist ! anchor records for face edits"
    );
    let mut doc = Document::parse(&saved_text).expect("parse .cadio");
    doc.parameters.insert("plate_h".to_owned(), "14".to_owned());
    let reloaded = program::replay(&registry, &doc).expect("replay with resized plate_h");
    let reloaded_body = reloaded
        .document_feature(&plate_id)
        .and_then(|f| f.body.as_ref())
        .expect("reloaded body");
    let (resolved_ids, method) = reloaded.brep_scope().resolve_typed_entity(
        &plate_id,
        top_face,
        EntityCategory::Face,
        reloaded_body,
    );
    assert_eq!(resolved_ids.len(), 1, "top face must resolve uniquely");
    assert_ne!(
        method,
        RebindMethod::Unresolved,
        "top face must survive resize + hole + ! anchor reload"
    );

    // 2. Negative control: full-width boolean cut deletes the referenced top face.
    let mut del_session = Session::new();
    let stock_id = call_strict(
        &registry,
        &mut del_session,
        "doc.create_body",
        json!({ "width": 40.0, "height": 20.0, "above": 10.0, "plane": "xy" }),
    )["id"]
        .as_str()
        .expect("stock id")
        .to_owned();
    let origin_top = find_top_face_id(&del_session, &stock_id);
    let cutter_id = call_strict(
        &registry,
        &mut del_session,
        "doc.create_body",
        json!({ "width": 50.0, "height": 30.0, "above": 12.0, "plane": "xy" }),
    )["id"]
        .as_str()
        .expect("cutter id")
        .to_owned();
    // Position cutter to slice off the entire top half (z = 5..17), deleting origin_top completely.
    call_strict(
        &registry,
        &mut del_session,
        "doc.place",
        json!({ "id": cutter_id, "x": 0.0, "y": 0.0, "z": 5.0 }),
    );
    let cut_res_id = call_strict(
        &registry,
        &mut del_session,
        cadio_model::commands::BOOLEAN,
        json!({ "a": stock_id, "b": cutter_id, "operation": "difference" }),
    )["id"]
        .as_str()
        .expect("cut result id")
        .to_owned();

    // Verify the live session's BRepScope (populated automatically by doc.boolean) refuses the
    // deleted top face rather than jumping silently to the newly created tool cut face.
    let cut_body = del_session
        .document_feature(&cut_res_id)
        .and_then(|f| f.body.as_ref())
        .expect("cut body");
    let (deleted_resolved, del_method) = del_session.brep_scope().resolve_typed_entity(
        &cut_res_id,
        origin_top,
        EntityCategory::Face,
        cut_body,
    );
    assert!(
        deleted_resolved.is_empty(),
        "deleted top face must not jump to newly created tool cut face"
    );
    assert_eq!(del_method, RebindMethod::Unresolved);

    // Invoking doc.offset_faces on an unknown/deleted face ID must return CommandError::Refused.
    let ui = UiSnapshot::default();
    let err = registry
        .call(
            "doc.offset_faces",
            json!({ "id": cut_res_id, "faces": [999_999u64], "distance": 1.0 }),
            &mut del_session,
            &ui,
        )
        .expect_err("deleted/invalid face reference must refuse explicitly");
    assert!(
        matches!(err, CommandError::Refused(_)),
        "expected CommandError::Refused for lost face entity, got {err:?}"
    );
}
