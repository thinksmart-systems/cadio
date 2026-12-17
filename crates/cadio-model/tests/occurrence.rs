//! An occurrence's state is checked where it is made, not where it is used.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::{Occurrence, OccurrenceError, OccurrencePlacement, SubassemblyRef, Unit};
use serde_json::json;

#[test]
fn an_occurrence_names_a_part_and_counts_it() {
    let occurrence = Occurrence::new(
        "f1",
        OccurrencePlacement {
            x: 40.0,
            y: 0.0,
            z: 0.0,
            spin: 0.0,
            tilt: 0.0,
            roll: 90.0,
        },
        3,
    )
    .expect("a well-formed occurrence");

    assert_eq!(occurrence.definition, "f1");
    assert_eq!(occurrence.quantity, 3);
    assert_eq!(occurrence.count(), 3);
    assert_eq!(occurrence.placement.roll, 90.0);
}

#[test]
fn a_part_that_is_not_there_is_refused() {
    assert_eq!(
        Occurrence::new("f1", OccurrencePlacement::at_origin(), 0),
        Err(OccurrenceError::BadQuantity { quantity: 0 })
    );
    let words = OccurrenceError::BadQuantity { quantity: 0 }.to_string();
    assert!(words.contains("one or more"), "{words}");
}

#[test]
fn an_occurrence_without_a_definition_is_refused() {
    assert_eq!(
        Occurrence::new("  ", OccurrencePlacement::at_origin(), 1),
        Err(OccurrenceError::NoDefinition)
    );
}

#[test]
fn an_occurrence_placed_nowhere_is_read_from_a_record_with_its_defaults() {
    // The record's shape is interpreted in one place: absent means the origin and one.
    let occurrence = Occurrence::from_params(&json!({"definition": "f1"})).expect("read");
    assert_eq!(occurrence.placement, OccurrencePlacement::at_origin());
    assert_eq!(occurrence.quantity, 1);

    let placed = Occurrence::from_params(&json!({
        "definition": "f2", "x": 10.0, "spin": 45.0, "quantity": 2
    }))
    .expect("read");
    assert_eq!(placed.placement.x, 10.0);
    assert_eq!(placed.placement.spin, 45.0);
    assert_eq!(placed.quantity, 2);
}

#[test]
fn a_record_whose_quantity_is_not_a_whole_number_is_refused() {
    // Present and wrong is refused; only absent takes the default.
    let refused = Occurrence::from_params(&json!({"definition": "f1", "quantity": 1.5}));
    assert!(
        matches!(refused, Err(OccurrenceError::BadQuantity { .. })),
        "{refused:?}"
    );
    let negative = Occurrence::from_params(&json!({"definition": "f1", "quantity": -2}));
    assert!(
        matches!(negative, Err(OccurrenceError::BadQuantity { quantity: -2 })),
        "{negative:?}"
    );
}

#[test]
fn subassembly_ref_validates_round_trips_and_rejects_unknown_fields() {
    let sub = SubassemblyRef::new("Gearbox", "/assemblies/gearbox.step", 4, "mm")
        .expect("valid SubassemblyRef");
    assert_eq!(sub.parsed_unit(), Some(Unit::Millimetre));

    let serialized = serde_json::to_value(&sub).expect("serialize");
    let round_trip: SubassemblyRef = serde_json::from_value(serialized).expect("deserialize");
    assert_eq!(round_trip, sub);

    let schema = schemars::schema_for!(SubassemblyRef);
    assert!(serde_json::to_value(schema).is_ok());

    assert!(
        serde_json::from_value::<SubassemblyRef>(json!({
            "id": sub.id,
            "name": "Gearbox",
            "source_path": "/assemblies/gearbox.step",
            "occurrence_count": 2,
            "unit": "mm",
            "extra": 1
        }))
        .is_err()
    );

    let repeated = SubassemblyRef::new("Other name", &sub.source_path, 1, "mm").unwrap();
    assert!(sub.id.starts_with("subassembly:"));
    assert_eq!(repeated.id, sub.id);
    let mut other = SubassemblyRef::new("Gearbox", "/other/gearbox.step", 4, "mm").unwrap();
    assert_ne!(other.id, sub.id);
    other.id = sub.id;
    assert!(other.validate().is_err());
    assert!(SubassemblyRef::new("", "/a.cadio", 1, "mm").is_err());
    assert!(SubassemblyRef::new("Gearbox", "  ", 1, "mm").is_err());
    assert!(SubassemblyRef::new("Gearbox", "/a.cadio", 0, "mm").is_err());
    assert!(SubassemblyRef::new("Gearbox", "/a.cadio", 1, "km").is_err());
}
