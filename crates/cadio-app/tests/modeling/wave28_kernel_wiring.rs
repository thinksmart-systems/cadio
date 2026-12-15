//! Wave 28 kernel-operator wiring integration tests:
//! 1. `observe.clash` and `doc.fit` measure through `exact_interference`: a pair carries the exact
//!    shared volume, and a fallback says so rather than hiding behind an estimate.
//! 2. `doc.fillet_variable` runs on `blend::fillet_edges_variable`, honouring `law` (`linear`,
//!    `smooth`, `table`) and the record's own `r0`/`r1` when no law is stated.
//! 3. `doc.boolean` states `fuzzy_tolerance` and `tools`: a fuzzy pair routes through the general
//!    decomposition, tool bodies combine through `general_fuse_many`, and the record replays.
//! 4. `doc.heal` states `preset` (`default` / `industrial`) and returns per-rule `rule_stats`.
//! 5. `doc.concatenate_surfaces` and `doc.fill_n_sided` build sheet bodies from
//!    `nurbs_ops::{concatenate_surfaces_u, fill_n_sided_patch}` in one undoable step, and replay.
//! 6. Structured diagnostics reach the inspector: heal rule statistics, the sketch solver's
//!    conflicting constraints, and the entity a blend refused.

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use crate::workbench::*;
use cadio_app::session::{
    CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin, program,
};

use serde_json::{Value, json};

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn dispatch(
    registry: &Registry,
    session: &mut Session,
    id: &str,
    params: Value,
) -> Result<Value, CommandError> {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .map(|outcome| outcome.result)
}

fn feature_body(session: &Session, id: &str) -> cadio_model::Body {
    session
        .features()
        .iter()
        .find(|feature| feature.id == id)
        .and_then(|feature| feature.body.as_ref())
        .map(|body| body.as_ref().clone())
        .unwrap_or_else(|| panic!("`{id}` has a body"))
}

fn feature_volume(session: &Session, id: &str) -> f64 {
    cadio_kernel::mass::volume(&feature_body(session, id))
}

/// A planar degree (1, 1) patch, as `doc.concatenate_surfaces` states one.
fn flat_patch(offset: f64) -> Value {
    json!({
        "degree_u": 1,
        "degree_v": 1,
        "control": [
            [[offset, 0.0, 0.0], [offset, 10.0, 0.0]],
            [[offset + 10.0, 0.0, 0.0], [offset + 10.0, 10.0, 0.0]],
        ],
        "weights": [[1.0, 1.0], [1.0, 1.0]],
        "knots_u": [0.0, 0.0, 1.0, 1.0],
        "knots_v": [0.0, 0.0, 1.0, 1.0],
    })
}

fn line_curve(from: [f64; 3], to: [f64; 3]) -> Value {
    json!({
        "degree": 1,
        "control": [from, to],
        "weights": [1.0, 1.0],
        "knots": [0.0, 0.0, 1.0, 1.0],
    })
}

#[test]
fn wave28_clash_and_fit_measure_the_exact_shared_volume() {
    let registry = strict_registry();
    let mut session = Session::new();

    let plate = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("the plate");
    let plate_id = plate["id"].as_str().unwrap().to_owned();
    let boss = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 12.0, "above": 2.0 }),
    )
    .expect("the boss");
    let boss_id = boss["id"].as_str().unwrap().to_owned();
    // A new body is placed beside the last one; the pair overlaps only where it stands.
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": boss_id, "x": 0.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("the boss stands on the plate");

    // The 10 x 10 boss runs from z = -12 to z = 2, so 7 mm of it is inside the 10 mm plate: the
    // exact intersection is 700 mm³, and the pair says it was measured rather than sampled.
    let clash = dispatch(&registry, &mut session, "observe.clash", json!({})).expect("clash");
    let pair = clash["clashes"]
        .as_array()
        .expect("clashes")
        .first()
        .cloned()
        .expect("the overlapping pair");
    assert!(
        (pair["overlap_volume"].as_f64().unwrap() - 700.0).abs() < 1e-6,
        "{pair:?}"
    );
    assert_eq!(pair["overlap"], pair["overlap_volume"], "{pair:?}");
    assert_eq!(pair["fallback_used"], json!(false), "{pair:?}");
    assert_eq!(
        pair["samples"],
        json!(0),
        "an exact volume needs no grid samples: {pair:?}"
    );
    let entities: Vec<&str> = clash["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        entities.len(),
        2,
        "only the two overlapping bodies: {clash:?}"
    );
    assert!(entities.contains(&plate_id.as_str()) && entities.contains(&boss_id.as_str()));

    // `doc.fit` states the same pair, and the interference highlight follows it.
    let fit = dispatch(
        &registry,
        &mut session,
        "doc.fit",
        json!({ "a": plate_id, "b": boss_id, "declared": 0.0, "tolerance": 0.5 }),
    )
    .expect("the fit");
    assert!(fit["id"].is_string(), "{fit:?}");
    let interfering = session.interfering_entities();
    assert!(
        interfering.contains(&plate_id) && interfering.contains(&boss_id),
        "{interfering:?}"
    );
}

#[test]
fn wave28_fillet_variable_law_and_radii_fallback() {
    let registry = strict_registry();
    let mut session = Session::new();
    let body = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("a box");
    let id = body["id"].as_str().unwrap().to_owned();
    let solid = feature_volume(&session, &id);

    // A stated law runs through the shared blend entry point.
    let smoothed = dispatch(
        &registry,
        &mut session,
        "doc.fillet_variable",
        json!({
            "id": id,
            "edge": 0,
            "law": { "kind": "smooth", "r0": 1.0, "r1": 2.0 }
        }),
    )
    .expect("a smooth law");
    assert!(smoothed["faces"].as_u64().unwrap() > 6, "{smoothed:?}");
    let smoothed_volume = feature_volume(&session, &id);
    assert!(
        smoothed_volume < solid && smoothed_volume > solid * 0.85,
        "{smoothed_volume} against {solid}"
    );
    assert_eq!(smoothed["id"], json!(id), "the blend edits the named body");

    // One undo restores the box, and the record's own radii are a linear law when no law is
    // stated: the same edge at the same radii is the same blend either way.
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo");
    assert!((feature_volume(&session, &id) - solid).abs() < 1e-6);

    let by_radii = dispatch(
        &registry,
        &mut session,
        "doc.fillet_variable",
        json!({ "id": id, "edge": 0, "r0": 1.0, "r1": 2.0 }),
    )
    .expect("the record's own radii");
    let radii_volume = by_radii["volume"].as_f64().expect("a volume");
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo the radii blend");
    let by_law = dispatch(
        &registry,
        &mut session,
        "doc.fillet_variable",
        json!({
            "id": id,
            "edge": 0,
            "law": { "kind": "linear", "r0": 1.0, "r1": 2.0 }
        }),
    )
    .expect("the same blend as a linear law");
    assert!(
        (by_law["volume"].as_f64().expect("a volume") - radii_volume).abs() < 1e-6,
        "a record's own radii are a linear law: {by_law:?} against {by_radii:?}"
    );

    // A bad law refuses before touching the body.
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo");
    let before = session.revision();
    let refused = dispatch(
        &registry,
        &mut session,
        "doc.fillet_variable",
        json!({ "id": id, "edge": 0, "law": { "kind": "table", "samples": [] } }),
    )
    .expect_err("an empty table states no radius");
    assert!(matches!(refused, CommandError::Refused(_)), "{refused:?}");
    assert_eq!(session.revision(), before, "a refusal changes nothing");

    // A refusal names the entity the kernel would not blend.
    let missing = dispatch(
        &registry,
        &mut session,
        "doc.fillet_variable",
        json!({ "id": id, "edge_id": 999_999, "r0": 1.0, "r1": 2.0 }),
    )
    .expect_err("an edge the body does not have");
    assert!(
        missing.to_string().contains("999999"),
        "the refusal names the edge: {missing}"
    );
}

#[test]
fn boolean_intersection_respects_the_stated_alignment_tolerance() {
    let registry = strict_registry();
    let mut session = Session::new();
    for (width, height) in [(10, 10), (5, 6)] {
        dispatch(
            &registry,
            &mut session,
            "doc.create_body",
            json!({"width":width,"height":height,"below":height/2,"above":height/2}),
        )
        .unwrap();
    }
    // The overlap is 0.0005 mm deep on a 6 x 6 mm face.
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f2","x":7.4995,"y":0,"z":0}),
    )
    .unwrap();
    let intersect = |session: &mut Session, tolerance: f64| {
        dispatch(
            &registry,
            session,
            "doc.boolean",
            json!({"a":"f1","b":"f2","operation":"intersection","fuzzy_tolerance":tolerance}),
        )
    };

    let before = program::save(&session).to_text();
    let depth = session.undo_depth();
    // Alignment leaves only a shared face. A retry without the requested tolerance
    // would silently turn that face back into a solid.
    assert!(intersect(&mut session, 0.001).is_err());
    assert_eq!(session.undo_depth(), depth);
    assert_eq!(program::save(&session).to_text(), before);
    assert_eq!(session.features().len(), 2);

    let result = intersect(&mut session, 0.0001).unwrap();
    let id = result["id"].as_str().unwrap();
    let saved = cadio_model::Document::parse(&program::save(&session).to_text()).unwrap();
    let reopened = program::replay(&registry, &saved).unwrap();
    for doc in [&session, &reopened] {
        assert!((feature_volume(doc, id) - 0.018).abs() < 1e-9);
        cadio_kernel::validate::validate(&feature_body(doc, id)).unwrap();
    }
}

#[test]
fn wave28_boolean_fuzzy_tolerance_and_tool_bodies() {
    let registry = strict_registry();
    let mut session = Session::new();

    let plate = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 40.0, "height": 40.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("the plate");
    let plate_id = plate["id"].as_str().unwrap().to_owned();
    let boss = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 10.0, "above": 3.0 }),
    )
    .expect("the boss");
    let boss_id = boss["id"].as_str().unwrap().to_owned();
    // A new body is placed beside the last one; a union needs them where they overlap.
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": boss_id, "x": 0.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("the boss stands on the plate");

    // A fuzzy union states its alignment tolerance and combines the two solids.
    let union = dispatch(
        &registry,
        &mut session,
        "doc.boolean",
        json!({
            "a": plate_id,
            "b": boss_id,
            "operation": "union",
            "fuzzy_tolerance": 0.001
        }),
    )
    .expect("a fuzzy union");
    let joined_id = union["id"].as_str().unwrap().to_owned();
    // The plate is 40 x 40 x 10 and the boss 10 x 10 from z = -10 to 3: their union is the plate
    // plus the 8 mm of the boss that stands outside it, 16000 + 500 mm³.
    let both = 40.0 * 40.0 * 10.0 + 10.0 * 10.0 * 5.0;
    assert!(
        (feature_volume(&session, &joined_id) - both).abs() < 1.0,
        "{} against {both}",
        feature_volume(&session, &joined_id)
    );

    // The record carries the tolerance, so replay states the same alignment.
    let recipe = session
        .features()
        .iter()
        .find(|feature| feature.id == joined_id)
        .and_then(|feature| feature.recipe.clone())
        .expect("a recipe");
    assert_eq!(recipe.params["fuzzy_tolerance"], json!(0.001), "{recipe:?}");

    // A tool body combines through the multi-body boolean, and the record carries it.
    let pin = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 6.0, "height": 6.0, "below": 10.0, "above": 6.0 }),
    )
    .expect("the pin");
    let pin_id = pin["id"].as_str().unwrap().to_owned();
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": pin_id, "x": 0.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("the pin stands on the joined body");
    let tooled = dispatch(
        &registry,
        &mut session,
        "doc.boolean",
        json!({
            "a": joined_id,
            "b": pin_id,
            "operation": "union",
            "tools": [boss_id]
        }),
    )
    .expect("a union with a tool body");
    let tooled_id = tooled["id"].as_str().unwrap().to_owned();
    let tooled_recipe = session
        .features()
        .iter()
        .find(|feature| feature.id == tooled_id)
        .and_then(|feature| feature.recipe.clone())
        .expect("a recipe");
    assert_eq!(
        tooled_recipe.params["tools"].as_array().map(Vec::len),
        Some(1),
        "the record states the tool it combined: {tooled_recipe:?}"
    );
    let joined_volume = feature_volume(&session, &joined_id);
    assert!(
        feature_volume(&session, &tooled_id) > joined_volume,
        "the pin reaches past the joined body, so the tool adds volume: {tooled:?}"
    );

    // The document replays from its records and keeps one body per combined set.
    let text = program::save(&session).to_text();
    let document = cadio_model::Document::parse(&text).expect("the document parses");
    let replayed = program::replay(&registry, &document).expect("the document replays");
    assert_eq!(
        replayed
            .features()
            .iter()
            .filter(|feature| !feature.suppressed && !feature.hidden)
            .count(),
        session
            .features()
            .iter()
            .filter(|feature| !feature.suppressed && !feature.hidden)
            .count(),
        "replay keeps one body per combined set"
    );

    // A fuzzy tolerance that states no distance is refused by the model.
    let refused = dispatch(
        &registry,
        &mut session,
        "doc.boolean",
        json!({ "a": plate_id, "b": boss_id, "operation": "union", "fuzzy_tolerance": 0.0 }),
    )
    .expect_err("a fuzzy tolerance of zero");
    assert!(
        refused.to_string().contains("fuzzy_tolerance"),
        "the refusal names the parameter: {refused}"
    );
}

#[test]
fn wave28_heal_preset_and_rule_statistics() {
    let registry = strict_registry();
    let mut session = Session::new();

    let body = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("a box");
    let id = body["id"].as_str().unwrap().to_owned();
    let volume = feature_volume(&session, &id);

    // The default preset runs the ordinary repair and states what each rule found.
    let healed =
        dispatch(&registry, &mut session, "doc.heal", json!({ "id": id })).expect("a default heal");
    let stats = healed["rule_stats"]
        .as_object()
        .expect("per-rule statistics");
    assert!(
        stats.contains_key("sew_edges"),
        "the sew rule reports what it did: {healed:?}"
    );
    assert!(
        stats.values().all(|rule| rule["checked"].is_number()
            && rule["fixed"].is_number()
            && rule["remaining"].is_number()),
        "every rule states checked, fixed and remaining: {healed:?}"
    );
    assert_eq!(healed["closed_after"], json!(true), "{healed:?}");
    assert!((feature_volume(&session, &id) - volume).abs() < 1e-6);

    // The industrial preset runs more rules over the same body, in one undoable step.
    let depth = session.undo_depth();
    let industrial = dispatch(
        &registry,
        &mut session,
        "doc.heal",
        json!({ "id": id, "preset": "industrial" }),
    )
    .expect("an industrial heal");
    assert_eq!(session.undo_depth(), depth + 1, "one undoable step");
    assert!(
        industrial["rule_stats"]
            .as_object()
            .expect("per-rule statistics")
            .len()
            >= stats.len(),
        "the industrial preset runs at least the rules the default one does: {industrial:?}"
    );
    assert_eq!(industrial["closed_after"], json!(true), "{industrial:?}");

    // The per-rule counts survive serialization: a reader can rely on the shape.
    let round_tripped: cadio_app::session::HealResult =
        serde_json::from_value(healed.clone()).expect("the result reads back");
    assert_eq!(
        round_tripped.rule_stats.len(),
        stats.len(),
        "the statistics survive a round trip"
    );

    // A preset the model does not state is refused in the model's own words.
    let refused = dispatch(
        &registry,
        &mut session,
        "doc.heal",
        json!({ "id": id, "preset": "cosmetic" }),
    )
    .expect_err("an unknown preset");
    assert!(
        refused.to_string().contains("cosmetic"),
        "the refusal names the preset: {refused}"
    );
}

#[test]
fn wave28_surface_operators_build_sheet_bodies_and_replay() {
    let registry = strict_registry();
    let mut session = Session::new();

    // Two coplanar patches joined along `u` are one sheet face with the joined surface.
    let joined = dispatch(
        &registry,
        &mut session,
        "doc.concatenate_surfaces",
        json!({ "patches": [flat_patch(0.0), flat_patch(10.0)], "continuity": "G1" }),
    )
    .expect("a concatenation");
    let joined_id = joined["id"].as_str().unwrap().to_owned();
    assert_eq!(joined["faces"], json!(1), "{joined:?}");
    let sheet = feature_body(&session, &joined_id);
    assert_eq!(sheet.kind, cadio_model::BodyKind::Sheet, "a sheet body");
    assert!(
        (joined["area"].as_f64().unwrap() - 200.0).abs() < 1.0,
        "two 10 x 10 patches state 200 mm²: {joined:?}"
    );
    cadio_kernel::validate::validate(&sheet).expect("the joined sheet validates");

    // A triangular hole filled with G1 patches is a sheet of three faces.
    let filled = dispatch(
        &registry,
        &mut session,
        "doc.fill_n_sided",
        json!({
            "curves": [
                line_curve([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                line_curve([10.0, 0.0, 0.0], [0.0, 10.0, 0.0]),
                line_curve([0.0, 10.0, 0.0], [0.0, 0.0, 0.0]),
            ],
            "tangents": [[0.0, 1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, 0.0, 0.0]],
        }),
    )
    .expect("a three-sided fill");
    let filled_id = filled["id"].as_str().unwrap().to_owned();
    assert_eq!(filled["faces"], json!(3), "{filled:?}");
    cadio_kernel::validate::validate(&feature_body(&session, &filled_id))
        .expect("the filled sheet validates");

    // Each is one undo step, and the document replays the remaining one from its record.
    dispatch(&registry, &mut session, "doc.undo", json!({})).expect("undo the fill");
    assert!(
        !session
            .features()
            .iter()
            .any(|feature| feature.id == filled_id),
        "one undo removes the fill"
    );
    let text = program::save(&session).to_text();
    let document = cadio_model::Document::parse(&text).expect("the document parses");
    let replayed = program::replay(&registry, &document).expect("the document replays");
    let replayed_joined = feature_body(&replayed, &joined_id);
    assert_eq!(replayed_joined.kind, cadio_model::BodyKind::Sheet);
    assert_eq!(replayed_joined.shells[0].faces.len(), 1);

    // The model refuses a record that states no patch and a loop that is not closed.
    assert!(
        dispatch(
            &registry,
            &mut session,
            "doc.concatenate_surfaces",
            json!({ "patches": [], "continuity": "G1" }),
        )
        .is_err(),
        "a concatenation of nothing is refused"
    );
    let open = dispatch(
        &registry,
        &mut session,
        "doc.fill_n_sided",
        json!({
            "curves": [
                line_curve([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                line_curve([10.0, 0.0, 0.0], [0.0, 10.0, 0.0]),
                line_curve([0.0, 10.0, 0.0], [5.0, 5.0, 0.0]),
            ],
            "tangents": [[0.0, 1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, 0.0, 0.0]],
        }),
    )
    .expect_err("a loop that does not close");
    assert!(
        open.to_string().contains("closed loop"),
        "the refusal says what is wrong: {open}"
    );
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave28_inspector_reads_structured_diagnostics() {
    let visual = &mut Mounted::new(Workbench::new());
    let call = |ui: &mut Mounted, id: &str, params: Value| ui.call(id, params);
    call(visual, "sketch.begin", json!({"plane":"xy","depth":10.})).expect("begin a sketch");
    // Coordinate input is in sketch units. sketch.add is a pointer in viewport pixels.
    for point in ["0,0", "40,0", "40,20", "0,20"] {
        call(visual, "sketch.input", json!({"value":point})).expect("a contour point");
    }
    call(
        visual,
        "sketch.constrain",
        json!({ "kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0 }),
    )
    .expect("a fixed point");
    for segment in 0..4 {
        let kind = if segment % 2 == 0 {
            "horizontal"
        } else {
            "vertical"
        };
        call(
            visual,
            "sketch.constrain",
            json!({ "kind": kind, "segment": segment }),
        )
        .expect("an axis constraint");
    }
    call(
        visual,
        "sketch.constrain",
        json!({ "kind": "distance", "points": [0, 1], "value": 40.0 }),
    )
    .expect("a distance");
    call(
        visual,
        "sketch.constrain",
        json!({ "kind": "distance", "points": [1, 2], "value": 20.0 }),
    )
    .expect("a second distance");
    let solved = call(visual, "sketch.solve", json!({})).expect("the solver answers");
    assert!(
        solved["conflicting_constraints"].is_array(),
        "the solver states the conflicting subset it found: {solved:?}"
    );
    assert_eq!(solved["status"], json!("well_constrained"), "{solved:?}");
    let report = call(visual, "observe.sketch", json!({})).expect("the sketch report");
    assert!(
        report["conflicting_constraints"].is_array(),
        "the report carries the conflicting subset: {report:?}"
    );
    assert!(
        report["conflicting_constraints"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!visual.has("inspector:sketch:conflicts"));
    call(
        visual,
        "sketch.constrain",
        json!({"kind":"fixed","vertex":1,"x":55.0,"y":0.0}),
    )
    .expect("record a constraint incompatible with the 40 mm distance");
    let conflict = call(visual, "sketch.solve", json!({})).unwrap();
    assert_eq!(conflict["status"], "over_constrained");
    assert!(
        !conflict["conflicting_constraints"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(visual, "observe.sketch", json!({})).unwrap()["conflicting_constraints"],
        conflict["conflicting_constraints"]
    );
    assert!(visual.has("inspector:sketch:conflicts"));
    call(visual, "sketch.undo_point", json!({})).unwrap();
    let repaired = call(visual, "sketch.solve", json!({})).unwrap();
    assert_eq!(repaired["status"], "well_constrained");
    assert!(!visual.has("inspector:sketch:conflicts"));
    call(visual, "sketch.cancel", json!({})).expect("leave the sketch");

    // A heal the window ran leaves its per-rule statistics readable in the inspector.
    let boxed = call(
        visual,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("a box");
    let body_id = boxed["id"].as_str().unwrap().to_owned();
    let healed = call(visual, "doc.heal", json!({ "id": body_id })).expect("a heal");
    assert!(
        healed["rule_stats"]
            .as_object()
            .expect("rule statistics")
            .contains_key("sew_edges"),
        "the default preset states its rules: {healed:?}"
    );
    let handles = visual.handles();
    assert!(
        handles
            .iter()
            .any(|handle| handle.name == "inspector:heal:report"),
        "the inspector shows the heal report"
    );
    for rule in healed["rule_stats"].as_object().unwrap().keys() {
        assert!(visual.has(&format!("inspector:heal:rule:{rule}")));
    }
}

#[test]
fn a_cellular_union_can_be_rounded_and_replayed() {
    let registry = strict_registry();
    let mut session = Session::new();
    for _ in 0..2 {
        dispatch(
            &registry,
            &mut session,
            "doc.create_body",
            json!({"width":20,"height":20,"below":2,"above":2}),
        )
        .unwrap();
    }
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f2","x":5,"y":5,"z":0}),
    )
    .unwrap();
    dispatch(
        &registry,
        &mut session,
        "doc.boolean",
        json!({"a":"f1","b":"f2","operation":"union","fuzzy_tolerance":0.001}),
    )
    .unwrap();
    dispatch(
        &registry,
        &mut session,
        "doc.fillet",
        json!({"id":"f3","radius":0.5}),
    )
    .unwrap();
    let saved = cadio_model::Document::parse(&program::save(&session).to_text()).unwrap();
    let reopened = program::replay(&registry, &saved).unwrap();
    // Six convex corners each lose a square less a quarter circle.
    let expected = 2300.0 - 6.0 * (1.0 - std::f64::consts::FRAC_PI_4);
    for doc in [&session, &reopened] {
        assert!((feature_volume(doc, "f3") - expected).abs() < 1e-6);
        cadio_kernel::validate::validate(&feature_body(doc, "f3")).unwrap();
    }
}

#[test]
fn default_boolean_matches_the_cellular_boundary_through_replay() {
    let registry = strict_registry();
    let combine = |fuzzy_tolerance: Option<f64>| {
        let mut session = Session::new();
        for params in [
            json!({"width":20,"height":20,"below":2,"above":2}),
            json!({"width":8,"height":8,"below":3,"above":3}),
        ] {
            dispatch(&registry, &mut session, "doc.create_body", params).unwrap();
        }
        dispatch(
            &registry,
            &mut session,
            "doc.place",
            json!({"id":"f2","x":1,"y":1,"z":0}),
        )
        .unwrap();
        let mut params = json!({"a":"f1","b":"f2","operation":"subtract"});
        if let Some(tolerance) = fuzzy_tolerance {
            params["fuzzy_tolerance"] = json!(tolerance);
        }
        dispatch(&registry, &mut session, "doc.boolean", params).unwrap();
        let saved = cadio_model::Document::parse(&program::save(&session).to_text()).unwrap();
        let reopened = program::replay(&registry, &saved).unwrap();
        let result = feature_body(&session, "f3");
        assert!(result == feature_body(&reopened, "f3"));
        assert!((feature_volume(&reopened, "f3") - 1344.0).abs() < 1e-6);
        result
    };
    assert!(combine(None) == combine(Some(1e-10)));
}
