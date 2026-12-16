use std::f64::consts::PI;

use cadio_app::session::program::{replay, save};
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_design::CustomFeatureRegistry;
use cadio_kernel::mass;
use cadio_model::Document;
use serde_json::json;

#[test]
fn custom_feature_list_apply_edit_suppress_and_portable_replay() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Discover registered custom features.
    let catalog = registry
        .call("doc.list_custom_features", json!({}), &mut session, &ui)
        .expect("list_custom_features should succeed")
        .result;
    let schemas = catalog["features"].as_array().expect("features array");
    assert!(
        schemas
            .iter()
            .any(|s| s["type_id"] == json!("cadio.std/counterbore_hole"))
    );
    assert!(
        schemas
            .iter()
            .any(|s| s["type_id"] == json!("cadio.std/mounting_boss"))
    );
    assert!(
        schemas
            .iter()
            .any(|s| s["type_id"] == json!("cadio.std/snap_cantilever"))
    );

    // 2. Create a 40x40x12 plate and apply counterbore_hole.
    let plate = registry
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 40.0, "below": 6.0, "above": 6.0 }),
            &mut session,
            &ui,
        )
        .expect("create plate")
        .result;
    let plate_id = plate["id"].as_str().expect("plate id").to_owned();

    let applied = registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.std/counterbore_hole",
                "id": "cbore_1",
                "params": {
                    "target": plate_id,
                    "x": 0.0,
                    "y": 0.0,
                    "through_diameter": 6.6,
                    "bore_diameter": 11.0,
                    "bore_depth": 6.0,
                    "plate_thickness": 12.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("apply counterbore_hole")
        .result;
    assert_eq!(applied["id"], json!("cbore_1"));
    assert_eq!(applied["type_id"], json!("cadio.std/counterbore_hole"));
    assert_eq!(applied["member_records"].as_array().unwrap().len(), 6);

    let last_body = session
        .features()
        .last()
        .and_then(|f| f.body.as_ref())
        .expect("final cut body");
    let vol_1 = mass::volume(last_body);
    let expected_1 = 40.0 * 40.0 * 12.0 - PI * 3.3 * 3.3 * 6.0 - PI * 5.5 * 5.5 * 6.0;
    assert!(
        (vol_1 - expected_1).abs() < 1e-2,
        "initial counterbore volume {vol_1} vs analytic {expected_1}"
    );

    // 3. Edit bore_diameter in place and verify regenerated volume.
    let edited = registry
        .call(
            "doc.edit_custom_feature",
            json!({
                "id": "cbore_1",
                "params": { "bore_diameter": 14.0 }
            }),
            &mut session,
            &ui,
        )
        .expect("edit counterbore_hole")
        .result;
    assert_eq!(edited["id"], json!("cbore_1"));
    assert_eq!(edited["params"]["bore_diameter"], json!(14.0));

    let edited_body = session
        .features()
        .last()
        .and_then(|f| f.body.as_ref())
        .expect("regenerated body");
    let vol_2 = mass::volume(edited_body);
    let expected_2 = 40.0 * 40.0 * 12.0 - PI * 3.3 * 3.3 * 6.0 - PI * 7.0 * 7.0 * 6.0;
    assert!(
        (vol_2 - expected_2).abs() < 1e-2,
        "edited counterbore volume {vol_2} vs analytic {expected_2}"
    );

    // 4. Suppress entire custom feature and undo in one step.
    let prior_suppressed: Vec<(String, bool)> = session
        .features()
        .iter()
        .map(|f| (f.id.clone(), f.suppressed))
        .collect();
    let final_cut = session
        .features()
        .iter()
        .find(|f| f.id == "cbore_1__cut")
        .expect("final cut feature");
    assert!(!final_cut.suppressed, "final cut starts active");

    let suppressed = registry
        .call(
            "doc.set_custom_feature_suppressed",
            json!({ "id": "cbore_1", "suppressed": true }),
            &mut session,
            &ui,
        )
        .expect("suppress custom feature")
        .result;
    assert_eq!(suppressed["suppressed"], json!(true));
    let member_ids: Vec<String> = suppressed["member_records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    for m in &member_ids {
        if let Some(f) = session.features().iter().find(|f| &f.id == m) {
            assert!(f.suppressed, "member {m} must be suppressed");
        }
    }

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo suppression");
    assert!(!session.custom_feature_by_id("cbore_1").unwrap().suppressed);
    let restored: Vec<(String, bool)> = session
        .features()
        .iter()
        .map(|f| (f.id.clone(), f.suppressed))
        .collect();
    assert_eq!(
        restored, prior_suppressed,
        "undo must restore exact suppression state"
    );

    // 5. Save and replay in a session WITHOUT any custom features registered (portability).
    let saved_text = save(&session).to_text();
    assert!(saved_text.contains("! custom_feature cbore_1 "));
    let parsed = Document::parse(&saved_text).expect("parse saved document");
    let mut portable = replay(&registry, &parsed).expect("portable replay should succeed");
    *portable.custom_feature_registry_mut() = CustomFeatureRegistry::new();
    assert_eq!(portable.custom_features().len(), 1);
    let portable_body = portable
        .features()
        .last()
        .and_then(|f| f.body.as_ref())
        .expect("portable body");
    assert!((mass::volume(portable_body) - expected_2).abs() < 1e-2);
}

#[test]
fn coplanar_hollow_boss_union_renders_full_360_degree_cylinder_band() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let plate = registry
        .call(
            "doc.create_body",
            json!({ "width": 60.0, "height": 40.0, "below": 6.0, "above": 6.0 }),
            &mut session,
            &ui,
        )
        .expect("create plate")
        .result;
    let plate_id = plate["id"].as_str().expect("plate id").to_owned();

    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.std/counterbore_hole",
                "id": "cbore_left",
                "params": {
                    "target": plate_id,
                    "x": -15.0,
                    "y": 0.0,
                    "through_diameter": 6.6,
                    "bore_diameter": 11.0,
                    "bore_depth": 6.0,
                    "plate_thickness": 12.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("apply counterbore");

    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.std/mounting_boss",
                "id": "boss_right",
                "params": {
                    "target": "cbore_left__cut",
                    "x": 15.0,
                    "y": 0.0,
                    "z": 6.0,
                    "outer_diameter": 16.0,
                    "inner_diameter": 5.0,
                    "height": 20.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("apply coplanar hollow boss");

    let scene = session.scene();
    let boss_entity = scene
        .iter()
        .find(|e| e.id.to_string() == "boss_right__union")
        .expect("unioned boss scene entity");
    let outer_band = boss_entity
        .bands
        .iter()
        .find(|b| (b.low_radius - 8.0).abs() < 1e-2 && (b.high_radius - 8.0).abs() < 1e-2)
        .expect("outer boss cylinder band must be present");
    assert!(
        (outer_band.span.abs() - std::f32::consts::TAU).abs() < 1e-3,
        "split-arc cylinder rim must merge into full 2*pi band, got span={}",
        outer_band.span
    );
}

#[test]
fn custom_feature_suppression_persists_across_replay_and_unsuppress_keeps_consumed_tools_hidden() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let plate = registry
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 40.0, "below": 6.0, "above": 6.0 }),
            &mut session,
            &ui,
        )
        .expect("create plate")
        .result;
    let plate_id = plate["id"].as_str().expect("plate id").to_owned();

    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.std/counterbore_hole",
                "id": "cbore_1",
                "params": {
                    "target": plate_id,
                    "through_diameter": 6.6,
                    "bore_diameter": 11.0,
                    "bore_depth": 6.0,
                    "plate_thickness": 12.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("apply cbore");

    // Suppress cbore_1, then save & reopen AND apply a second custom feature:
    // cbore_1 must remain suppressed in both cases.
    registry
        .call(
            "doc.set_custom_feature_suppressed",
            json!({ "id": "cbore_1", "suppressed": true }),
            &mut session,
            &ui,
        )
        .expect("suppress cbore_1");

    let saved = save(&session).to_text();
    let reopened = replay(&registry, &Document::parse(&saved).expect("parse")).expect("reopen");
    assert!(
        reopened
            .features()
            .iter()
            .find(|f| f.id == "cbore_1__cut")
            .expect("cbore_1__cut")
            .suppressed,
        "suppressed custom feature must stay suppressed after save and replay"
    );

    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.std/mounting_boss",
                "id": "boss_2",
                "params": { "x": 30.0, "outer_diameter": 10.0, "inner_diameter": 4.0, "height": 8.0 }
            }),
            &mut session,
            &ui,
        )
        .expect("apply second custom feature");
    assert!(
        session
            .features()
            .iter()
            .find(|f| f.id == "cbore_1__cut")
            .expect("cbore_1__cut")
            .suppressed,
        "applying another custom feature must not revive previously suppressed ones"
    );

    // Unsuppressing cbore_1 must restore cbore_1__cut while keeping boolean-consumed
    // tool bodies suppressed so they do not appear in the live scene.
    registry
        .call(
            "doc.set_custom_feature_suppressed",
            json!({ "id": "cbore_1", "suppressed": false }),
            &mut session,
            &ui,
        )
        .expect("unsuppress cbore_1");
    assert!(
        !session
            .features()
            .iter()
            .find(|f| f.id == "cbore_1__cut")
            .expect("cbore_1__cut")
            .suppressed,
        "final output cut must be active after unsuppress"
    );
    for tool_id in [
        "cbore_1__through_tool",
        "cbore_1__bore_tool",
        "cbore_1__after_through",
    ] {
        assert!(
            session
                .features()
                .iter()
                .find(|f| f.id == tool_id)
                .expect("tool feature")
                .suppressed,
            "consumed member `{tool_id}` must stay suppressed after unsuppress"
        );
    }
    let scene = session.scene();
    assert!(
        scene
            .iter()
            .any(|e| e.visible && e.id.to_string() == "cbore_1__cut"),
        "active output body must be visible in scene() after unsuppress"
    );
    assert!(
        !scene
            .iter()
            .any(|e| e.visible && e.id.to_string() == "cbore_1__through_tool"),
        "consumed tool body must remain hidden in scene()"
    );
}

#[test]
fn sdk_authored_part_qualified_custom_feature_can_be_edited_in_session() {
    let cf_registry = CustomFeatureRegistry::with_builtins();
    let part = cadio_design::Part::new("plate")
        .feature("base", cadio_design::body_command(40.0, 40.0, 6.0, 6.0))
        .expect("base plate");
    let part = cf_registry
        .apply(
            "cadio.std/counterbore_hole",
            "cbore_center",
            &json!({
                "target": "base",
                "through_diameter": 6.6,
                "bore_diameter": 11.0,
                "bore_depth": 6.0,
                "plate_thickness": 12.0
            }),
            part,
        )
        .expect("apply via SDK");
    let doc = part.program(cadio_model::Unit::Millimetre);
    assert_eq!(doc.custom_features[0].id, "plate/cbore_center");

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let tmp = std::env::temp_dir().join(format!("cadio-sdk-cf-edit-{}.cadio", std::process::id()));
    std::fs::write(&tmp, doc.to_text()).expect("write sdk doc");
    let mut session = Session::new();
    registry
        .call(
            "doc.open",
            json!({ "path": tmp.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("open SDK document");
    let _ = std::fs::remove_file(&tmp);

    let edited = registry
        .call(
            "doc.edit_custom_feature",
            json!({
                "id": "plate/cbore_center",
                "params": { "bore_diameter": 14.0 }
            }),
            &mut session,
            &ui,
        )
        .expect("editing part-qualified custom feature must succeed")
        .result;
    assert_eq!(edited["id"], json!("plate/cbore_center"));
    assert_eq!(edited["params"]["bore_diameter"], json!(14.0));

    let cut_body = session
        .features()
        .iter()
        .find(|f| f.id == "plate/cbore_center__cut")
        .and_then(|f| f.body.as_ref())
        .expect("regenerated qualified cut body");
    let expected = 40.0 * 40.0 * 12.0 - PI * 3.3 * 3.3 * 6.0 - PI * 7.0 * 7.0 * 6.0;
    assert!(
        (mass::volume(cut_body) - expected).abs() < 1e-2,
        "edited qualified volume mismatch"
    );
}

#[test]
fn background_rebuild_preserves_custom_feature_suppression() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();
    let ui = UiSnapshot::default();

    registry
        .call(
            "doc.create_body",
            json!({ "name": "plate", "width": 30.0, "height": 30.0, "above": 2.0, "below": 2.0 }),
            &mut session,
            &ui,
        )
        .expect("create plate");
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.std/mounting_boss",
                "id": "boss_1",
                "params": { "outer_diameter": 10.0, "inner_diameter": 4.0, "height": 8.0 }
            }),
            &mut session,
            &ui,
        )
        .expect("apply boss");
    registry
        .call(
            "doc.set_custom_feature_suppressed",
            json!({ "id": "boss_1", "suppressed": true }),
            &mut session,
            &ui,
        )
        .expect("suppress boss");

    let doc = cadio_app::session::program::save(&session);
    let sink = cadio_app::session::rebuild::RebuildSink::new_for_test(
        1,
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let rebuilt =
        cadio_app::session::rebuild::replay_document_cancellable(&registry, &doc, &sink, 0)
            .expect("background rebuild should succeed");
    let evaluated = cadio_app::session::rebuild::EvaluatedDocument::from_session(rebuilt);
    session.apply_evaluated(evaluated);

    let inst = session
        .custom_features()
        .iter()
        .find(|cf| cf.id == "boss_1")
        .expect("boss_1 metadata retained");
    assert!(inst.suppressed, "boss_1 metadata must remain suppressed");
    let member_features: Vec<_> = session
        .features()
        .iter()
        .filter(|f| inst.member_records.iter().any(|m| m == &f.id))
        .collect();
    assert!(
        !member_features.is_empty(),
        "expected lowered member features for boss_1"
    );
    for feat in member_features {
        assert!(
            feat.suppressed,
            "member {} must stay suppressed after background rebuild",
            feat.id
        );
    }
    for entity in session.scene() {
        let entity_id = entity.id.to_string();
        if inst.member_records.iter().any(|m| m == &entity_id) {
            assert!(
                !entity.visible,
                "suppressed member {} must remain hidden in scene after background rebuild",
                entity.id
            );
        }
    }
}
