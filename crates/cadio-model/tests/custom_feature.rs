#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use cadio_model::{
    CustomFeatureInstance, CustomFeatureParam, CustomFeatureParamKind, CustomFeatureSchema,
    Document, DocumentError, DocumentId, Record, Unit,
};
use serde_json::json;

fn sample_schema() -> CustomFeatureSchema {
    CustomFeatureSchema {
        type_id: "cadio.std/counterbore_hole".to_owned(),
        version: "1.0.0".to_owned(),
        display_name: "Counterbore Hole".to_owned(),
        category: "holes".to_owned(),
        summary: "Through hole with concentric cylindrical counterbore.".to_owned(),
        params: vec![
            CustomFeatureParam {
                name: "target".to_owned(),
                label: "Target Body".to_owned(),
                kind: CustomFeatureParamKind::BodyRef,
                default: json!(""),
                min: None,
                max: None,
                description: Some("Body id to drill into".to_owned()),
            },
            CustomFeatureParam {
                name: "hole_diameter".to_owned(),
                label: "Hole Diameter".to_owned(),
                kind: CustomFeatureParamKind::Length,
                default: json!(6.6),
                min: Some(0.5),
                max: Some(100.0),
                description: None,
            },
            CustomFeatureParam {
                name: "fit".to_owned(),
                label: "Clearance Fit".to_owned(),
                kind: CustomFeatureParamKind::Enum {
                    options: vec!["close".to_owned(), "normal".to_owned(), "loose".to_owned()],
                },
                default: json!("normal"),
                min: None,
                max: None,
                description: None,
            },
            CustomFeatureParam {
                name: "chamfer_entry".to_owned(),
                label: "Entry Chamfer".to_owned(),
                kind: CustomFeatureParamKind::Bool,
                default: json!(false),
                min: None,
                max: None,
                description: None,
            },
        ],
    }
}

#[test]
fn schema_validates_defaults_bounds_and_rejects_unknown_keys() {
    let schema = sample_schema();

    let resolved = schema
        .validate_params(&json!({ "target": "plate", "hole_diameter": 8.0 }))
        .expect("valid params should resolve");
    assert_eq!(resolved["target"], json!("plate"));
    assert_eq!(resolved["hole_diameter"], json!(8.0));
    assert_eq!(resolved["fit"], json!("normal"));
    assert_eq!(resolved["chamfer_entry"], json!(false));

    let err = schema
        .validate_params(&json!({ "hole_diameter": 0.1 }))
        .expect_err("below min should be refused");
    assert_eq!(err.param, "hole_diameter");

    let err = schema
        .validate_params(&json!({ "fit": "tight" }))
        .expect_err("invalid enum option should be refused");
    assert_eq!(err.param, "fit");

    let err = schema
        .validate_params(&json!({ "extra": 1.0 }))
        .expect_err("unknown parameter should be refused");
    assert_eq!(err.param, "extra");
}

#[test]
fn document_round_trips_custom_features_canonically() {
    let mut doc = Document::new(
        DocumentId::new("bracket").expect("valid doc id"),
        "Bracket",
        Unit::Millimetre,
    );
    doc.push(Record::new(
        "plate",
        "doc.create_body",
        json!({ "width": 40.0, "height": 40.0, "thickness": 10.0 }),
    ));
    doc.push(Record::new(
        "cbore_1__through",
        "doc.cut_hole",
        json!({ "id": "plate", "radius": 3.3, "hole_x": 0.0, "hole_y": 0.0 }),
    ));
    let mut params = BTreeMap::new();
    params.insert("hole_diameter".to_owned(), json!(6.6));
    params.insert("target".to_owned(), json!("plate"));
    doc.custom_features.push(CustomFeatureInstance {
        id: "cbore_1".to_owned(),
        type_id: "cadio.std/counterbore_hole".to_owned(),
        version: "1.0.0".to_owned(),
        display_name: "Counterbore Hole".to_owned(),
        params,
        member_records: vec!["cbore_1__through".to_owned()],
        suppressed: false,
    });

    let text = doc.to_text();
    assert!(text.contains("! custom_feature cbore_1 "));
    let parsed = Document::parse(&text).expect("document with custom_feature should parse");
    assert_eq!(parsed, doc);
    assert_eq!(parsed.to_text(), text);
}

#[test]
fn document_parse_refuses_duplicate_or_malformed_custom_features() {
    let dup = "\
# cadio-document 2
! id dup
! name Dup
! units mm
! custom_feature f1 {\"display_name\":\"A\",\"member_records\":[],\"params\":{},\"suppressed\":false,\"type_id\":\"cadio.std/a\",\"version\":\"1.0.0\"}
! custom_feature f1 {\"display_name\":\"A\",\"member_records\":[],\"params\":{},\"suppressed\":false,\"type_id\":\"cadio.std/a\",\"version\":\"1.0.0\"}
";
    assert!(matches!(
        Document::parse(dup),
        Err(DocumentError::Malformed { line: 6, .. })
    ));

    let bad_type = "\
# cadio-document 2
! id bad
! name Bad
! units mm
! custom_feature f1 {\"display_name\":\"A\",\"member_records\":[],\"params\":{},\"suppressed\":false,\"type_id\":\"bad type!\",\"version\":\"1.0.0\"}
";
    assert!(matches!(
        Document::parse(bad_type),
        Err(DocumentError::InvalidValue {
            what: "custom feature type_id",
            line: 5
        })
    ));
}
