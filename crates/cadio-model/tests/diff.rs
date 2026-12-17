//! The document diff is an artifact, not a message: these tests read the structure.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_model::{
    DiffError, Document, DocumentDiff, DocumentId, ParameterChange, Record, Unit, diff,
};
use serde_json::{Value, json};

fn document(unit: Unit) -> Document {
    Document::new(
        DocumentId::new("fx-1").expect("id"),
        "Fixture document",
        unit,
    )
}

fn plate(width: f64) -> Record {
    Record::new(
        "f1",
        "doc.create_body",
        json!({"width": width, "height": 20.0, "below": 0.0, "above": 10.0}),
    )
}

#[test]
fn a_document_compared_with_itself_has_no_differences() {
    let mut before = document(Unit::Millimetre);
    before.push(plate(40.0));
    before.push(Record::new(
        "f2",
        "doc.fillet",
        json!({"id": "f1", "radius": 2.0}),
    ));

    let difference = diff(&before, &before).expect("comparable");

    assert_eq!(difference, DocumentDiff::default());
    assert!(difference.is_empty());
}

#[test]
fn one_edited_parameter_is_one_change_with_both_values() {
    let mut before = document(Unit::Millimetre);
    before.push(plate(40.0));
    let mut after = before.clone();
    after.program[0] = plate(50.0);

    let difference = diff(&before, &after).expect("comparable");

    assert!(difference.added.is_empty());
    assert!(difference.removed.is_empty());
    assert_eq!(
        difference.changed,
        vec![ParameterChange {
            id: "f1".to_owned(),
            command: "doc.create_body".to_owned(),
            parameter: "width".to_owned(),
            before: Some(json!(40.0)),
            after: Some(json!(50.0)),
        }]
    );
}

#[test]
fn a_record_that_appears_is_added_and_one_that_goes_is_removed() {
    let mut before = document(Unit::Millimetre);
    before.push(plate(40.0));
    let mut after = document(Unit::Millimetre);
    after.push(plate(40.0));
    after.push(Record::new(
        "f2",
        "doc.fillet",
        json!({"id": "f1", "radius": 2.0}),
    ));

    let difference = diff(&before, &after).expect("comparable");
    assert_eq!(difference.added, vec!["f2".to_owned()]);
    assert!(difference.removed.is_empty());
    assert!(difference.changed.is_empty());

    let reversed = diff(&after, &before).expect("comparable");
    assert_eq!(reversed.removed, vec!["f2".to_owned()]);
    assert!(reversed.added.is_empty());
}

#[test]
fn a_selection_that_landed_elsewhere_is_reported() {
    let mut before = document(Unit::Millimetre);
    before.push(plate(40.0).resolving("edges", ["e1".to_owned()]));
    let mut after = before.clone();
    after.program[0] = plate(40.0).resolving("edges", ["e7".to_owned()]);

    let difference = diff(&before, &after).expect("comparable");

    assert_eq!(
        difference.changed,
        vec![ParameterChange {
            id: "f1".to_owned(),
            command: "doc.create_body".to_owned(),
            parameter: "resolved.edges".to_owned(),
            before: Some(json!(["e1"])),
            after: Some(json!(["e7"])),
        }]
    );
}

#[test]
fn a_parameter_that_appears_later_names_itself() {
    let mut before = document(Unit::Millimetre);
    before.push(Record::new("f1", "doc.create_body", json!({"width": 40.0})));
    let mut after = before.clone();
    after.program[0] = Record::new(
        "f1",
        "doc.create_body",
        json!({"width": 40.0, "height": 20.0}),
    );

    let difference = diff(&before, &after).expect("comparable");
    assert_eq!(difference.changed.len(), 1);
    assert_eq!(difference.changed[0].parameter, "height");
    assert_eq!(difference.changed[0].before, None);
    assert_eq!(difference.changed[0].after, Some(json!(20.0)));
}

#[test]
fn comparing_across_units_is_refused_rather_than_converted() {
    let before = document(Unit::Millimetre);
    let after = document(Unit::Inch);

    let difference = diff(&before, &after);

    assert_eq!(
        difference,
        Err(DiffError::UnitsDiffer {
            before: Unit::Millimetre,
            after: Unit::Inch,
        })
    );
    let message = DiffError::UnitsDiffer {
        before: Unit::Millimetre,
        after: Unit::Inch,
    }
    .to_string();
    assert!(message.contains("mm"), "{message}");
    assert!(message.contains("in"), "{message}");
}

#[test]
fn changes_come_out_in_a_stable_order() {
    let mut before = document(Unit::Millimetre);
    before.push(Record::new("f2", "doc.create_body", json!({"width": 1.0})));
    before.push(Record::new("f1", "doc.create_body", json!({"width": 1.0})));
    let mut after = document(Unit::Millimetre);
    after.push(Record::new(
        "f1",
        "doc.create_body",
        json!({"width": 2.0, "height": 3.0}),
    ));
    after.push(Record::new("f2", "doc.create_body", json!({"width": 2.0})));

    let difference = diff(&before, &after).expect("comparable");
    let names: Vec<(&str, &str)> = difference
        .changed
        .iter()
        .map(|change| (change.id.as_str(), change.parameter.as_str()))
        .collect::<Vec<_>>();

    assert_eq!(
        names,
        vec![
            ("f1", "height"),
            ("f1", "width"),
            ("f1", "program.after"),
            ("f2", "width"),
            ("f2", "program.after")
        ]
    );
}

#[test]
fn a_value_that_is_not_an_object_still_diffs() {
    let mut before = document(Unit::Millimetre);
    before.push(Record::new("f1", "doc.upright", json!(null)));
    let mut after = before.clone();
    after.program[0] = Record::new("f1", "doc.upright", json!({"a": 1}));

    let difference = diff(&before, &after).expect("comparable");
    assert_eq!(difference.changed.len(), 1);
    assert_eq!(difference.changed[0].before, Some(Value::Null));
    assert_eq!(difference.changed[0].after, Some(json!({"a": 1})));
}

#[test]
fn formulas_and_inactive_overrides_are_reviewable_without_geometry_changes() {
    let mut before = document(Unit::Millimetre);
    before.push(plate(40.));
    before.parameters.insert("width".into(), "20 * 2".into());
    before.bindings.insert("f1.width".into(), "width".into());
    let row = cadio_model::Configuration {
        parameters: [("width".into(), 55.)].into(),
        description: Some("Wide".into()),
    };
    before.configurations.insert("wide.2".into(), row);
    let mut after = before.clone();
    after.parameters.insert("width".into(), "40".into());
    after.bindings.insert("f1.width".into(), "width + 0".into());
    let row = after.configurations.get_mut("wide.2").unwrap();
    row.parameters.insert("width".into(), 60.);
    row.description = None;
    let d = diff(&before, &after).unwrap();
    assert_eq!(
        d.changed
            .iter()
            .map(|c| (c.id.as_str(), c.parameter.as_str()))
            .collect::<Vec<_>>(),
        [
            ("! param", "width"),
            ("! bind", "f1.width"),
            ("! config wide.2", "description"),
            ("! config wide.2", "parameters.width")
        ]
    );
    assert_eq!(d.changed[3].before, Some(json!(55.)));
    assert_eq!(d.changed[3].after, Some(json!(60.)));
    after.active_configuration = Some("wide.2".into());
    assert_eq!(
        diff(&before, &after).unwrap().changed.last().unwrap().after,
        Some(json!("wide.2"))
    );
}

#[test]
fn inserting_a_statement_does_not_report_spurious_moves() {
    let mut before = document(Unit::Millimetre);
    before.push(plate(40.));
    before.push(Record::new("e", "doc.place", json!({"id":"f1","x":40})));
    let mut after = before.clone();
    after.program.insert(
        1,
        Record::new(
            "x",
            "doc.set_params",
            json!({"id":"f1","params":{"width":45}}),
        ),
    );
    assert!(diff(&before, &after).unwrap().changed.is_empty());
    assert!(diff(&after, &before).unwrap().changed.is_empty());
}
