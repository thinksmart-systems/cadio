#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadio_design::custom_feature::{CustomFeature, CustomFeatureError, CustomFeatureRegistry};
use cadio_design::{Part, body_command};
use cadio_kernel::mass;
use cadio_model::{
    CustomFeatureParam, CustomFeatureParamKind, CustomFeatureSchema, Document, Unit,
};
use serde_json::{Value, json};

#[test]
fn counterbore_hole_matches_closed_form_volume_and_persists_instance() {
    let registry = CustomFeatureRegistry::with_builtins();
    let part = Part::new("plate")
        .feature("base", body_command(40.0, 40.0, 6.0, 6.0))
        .expect("base plate");
    let part = registry
        .apply(
            "cadio.std/counterbore_hole",
            "cbore_center",
            &json!({
                "target": "base",
                "x": 0.0,
                "y": 0.0,
                "through_diameter": 6.6,
                "bore_diameter": 11.0,
                "bore_depth": 6.0,
                "plate_thickness": 12.0
            }),
            part,
        )
        .expect("counterbore should apply");

    let doc = part.program(Unit::Millimetre);
    assert_eq!(doc.custom_features.len(), 1);
    let inst = &doc.custom_features[0];
    assert_eq!(inst.id, "plate/cbore_center");
    assert_eq!(inst.type_id, "cadio.std/counterbore_hole");
    assert_eq!(inst.member_records.len(), 6);
    assert!(!inst.suppressed);

    let text = doc.to_text();
    let reparsed = Document::parse(&text).expect("document with custom feature should parse");
    assert_eq!(reparsed, doc);

    let body = part.body().expect("counterbore geometry should build");
    let vol = mass::volume(&body);
    let expected = 40.0 * 40.0 * 12.0 - PI * 3.3 * 3.3 * 6.0 - PI * 5.5 * 5.5 * 6.0;
    assert!(
        (vol - expected).abs() < 1e-2,
        "counterbore volume {vol} differed from analytic {expected}"
    );
}

#[test]
fn mounting_boss_standalone_matches_hollow_cylinder_volume() {
    let registry = CustomFeatureRegistry::with_builtins();
    let part = registry
        .apply(
            "cadio.std/mounting_boss",
            "boss_1",
            &json!({
                "outer_diameter": 12.0,
                "inner_diameter": 5.0,
                "height": 15.0
            }),
            Part::new("standoff"),
        )
        .expect("standalone mounting boss should apply");

    assert_eq!(part.custom_features().len(), 1);
    let body = part.body().expect("boss should build");
    let vol = mass::volume(&body);
    let expected = PI * (6.0 * 6.0 - 2.5 * 2.5) * 15.0;
    assert!(
        (vol - expected).abs() < 1e-2,
        "mounting boss volume {vol} differed from analytic {expected}"
    );
}

#[test]
fn mounting_boss_unioned_onto_plate_matches_closed_form_volume() {
    let registry = CustomFeatureRegistry::with_builtins();
    let plate = Part::new("plate")
        .feature("base", body_command(60.0, 40.0, 6.0, 6.0))
        .expect("base plate");
    let part = registry
        .apply(
            "cadio.std/mounting_boss",
            "boss_on_plate",
            &json!({
                "target": "base",
                "x": 15.0,
                "y": 0.0,
                "z": 6.0,
                "outer_diameter": 16.0,
                "inner_diameter": 5.0,
                "height": 20.0
            }),
            plate,
        )
        .expect("unioned mounting boss should apply");

    let body = part.body().expect("unioned boss should build");
    let vol = mass::volume(&body);
    let expected = 60.0 * 40.0 * 12.0 + PI * (8.0 * 8.0 - 2.5 * 2.5) * 20.0;
    assert!(
        (vol - expected).abs() < 1e-2,
        "unioned boss volume {vol} differed from analytic {expected}"
    );
}

#[test]
fn snap_cantilever_custom_feature_matches_analytic_volume() {
    let registry = CustomFeatureRegistry::with_builtins();
    let part = registry
        .apply(
            "cadio.std/snap_cantilever",
            "clip_1",
            &json!({
                "length": 18.0,
                "width": 6.0,
                "thickness": 2.0,
                "hook_depth": 1.5,
                "hook_length": 4.0
            }),
            Part::new("clip"),
        )
        .expect("snap cantilever should apply");

    let body = part.body().expect("clip should build");
    let vol = mass::volume(&body);
    let expected = (18.0 * 2.0 + 0.5 * 4.0 * 1.5) * 6.0;
    assert!(
        (vol - expected).abs() < 1e-3,
        "snap cantilever volume {vol} differed from analytic {expected}"
    );
}

#[test]
fn invalid_parameters_and_duplicate_ids_are_refused() {
    let registry = CustomFeatureRegistry::with_builtins();
    let base = Part::new("plate")
        .feature("base", body_command(40.0, 40.0, 6.0, 6.0))
        .expect("base plate");

    let err = registry
        .apply(
            "cadio.std/counterbore_hole",
            "bad",
            &json!({
                "target": "base",
                "through_diameter": 12.0,
                "bore_diameter": 10.0,
                "bore_depth": 4.0,
                "plate_thickness": 12.0
            }),
            base.clone(),
        )
        .expect_err("bore smaller than through hole must be refused");
    assert!(err.to_string().contains("bore_diameter"));

    let once = registry
        .apply(
            "cadio.std/mounting_boss",
            "boss_a",
            &json!({}),
            Part::new("p"),
        )
        .expect("first boss");
    let dup = registry
        .apply("cadio.std/mounting_boss", "boss_a", &json!({}), once)
        .expect_err("duplicate custom feature id must be refused");
    assert!(matches!(dup, CustomFeatureError::DuplicateInstanceId(_)));
}

struct UserPadFeature;

impl CustomFeature for UserPadFeature {
    fn schema(&self) -> CustomFeatureSchema {
        CustomFeatureSchema {
            type_id: "acme.demo/pad".to_owned(),
            version: "0.1.0".to_owned(),
            display_name: "Demo Pad".to_owned(),
            category: "custom".to_owned(),
            summary: "Third-party custom pad feature.".to_owned(),
            params: vec![
                CustomFeatureParam {
                    name: "side".to_owned(),
                    label: "Side".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(10.0),
                    min: Some(1.0),
                    max: Some(100.0),
                    description: None,
                },
                CustomFeatureParam {
                    name: "height".to_owned(),
                    label: "Height".to_owned(),
                    kind: CustomFeatureParamKind::Length,
                    default: json!(4.0),
                    min: Some(0.5),
                    max: Some(100.0),
                    description: None,
                },
            ],
        }
    }

    fn apply(
        &self,
        instance_id: &str,
        params: &BTreeMap<String, Value>,
        part: Part,
    ) -> Result<Part, CustomFeatureError> {
        let side = params["side"].as_f64().expect("side f64");
        let height = params["height"].as_f64().expect("height f64");
        let id = format!("{instance_id}__pad");
        part.feature(&id, body_command(side, side, height * 0.5, height * 0.5))
            .map_err(|e| CustomFeatureError::Geometry(e.to_string()))
    }
}

#[test]
fn external_custom_feature_registers_and_lowers_identically_to_builtins() {
    let mut registry = CustomFeatureRegistry::with_builtins();
    registry.register(UserPadFeature);

    assert!(
        registry
            .schemas()
            .iter()
            .any(|s| s.type_id == "acme.demo/pad")
    );
    let part = registry
        .apply(
            "acme.demo/pad",
            "p1",
            &json!({ "side": 12.0, "height": 5.0 }),
            Part::new("demo"),
        )
        .expect("external custom feature should apply");

    let body = part.body().expect("external pad should build");
    let vol = mass::volume(&body);
    assert!((vol - 720.0).abs() < 1e-3, "expected 720.0, got {vol}");
}

#[test]
fn qualified_instance_id_allows_dotted_part_names_and_rejects_unparseable_part_names() {
    let mut registry = CustomFeatureRegistry::with_builtins();
    registry.register(UserPadFeature);

    // Dotted part names (valid for Part::new / FeatureId::new) produce a qualified instance ID
    // that round-trips cleanly through Document::format and Document::parse.
    let dotted_part = registry
        .apply(
            "acme.demo/pad",
            "p1",
            &json!({ "side": 10.0, "height": 4.0 }),
            Part::new("plate.v2"),
        )
        .expect("dotted part name should apply");
    assert_eq!(dotted_part.custom_features()[0].id, "plate.v2/p1");
    let manifest = cadio_design::Manifest::parse("[project]\nname = \"demo\"\nunits = \"mm\"\n")
        .expect("manifest");
    let doc = cadio_design::emit(&[dotted_part], &manifest);
    let formatted = doc.to_text();
    let parsed = cadio_model::Document::parse(&formatted)
        .expect("document with dotted part qualified custom feature id should parse");
    assert_eq!(parsed.custom_features.len(), 1);
    assert_eq!(parsed.custom_features[0].id, "plate.v2/p1");

    // Part names containing characters disallowed by the persisted document ID grammar
    // (such as spaces) are rejected upfront before persisting an unreadable document.
    let err = registry
        .apply(
            "acme.demo/pad",
            "p1",
            &json!({ "side": 10.0, "height": 4.0 }),
            Part::new("plate v2"),
        )
        .expect_err("part name with space must be rejected");
    assert!(
        matches!(err, CustomFeatureError::InvalidInstanceId(ref id) if id == "plate v2/p1"),
        "expected InvalidInstanceId(\"plate v2/p1\"), got {err:?}"
    );
}
