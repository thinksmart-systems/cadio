use cadio_model::{Document, DocumentId, Record, Unit, merge::merge};
use serde_json::json;

fn plate() -> Document {
    let mut doc = Document::new(
        DocumentId::new("motor").expect("valid plate identity"),
        "Plate",
        Unit::Millimetre,
    );
    doc.push(
        Record::new(
            "h1",
            "doc.create_body",
            json!({"width":60,"height":36,"above":4,"below":4}),
        )
        .resolving("created", ["f1".into()]),
    );
    doc
}

#[test]
fn independent_dimensions_on_one_record_merge_in_either_direction() {
    let base = plate();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[0].params["width"] = json!(70);
    b.program[0].params["height"] = json!(40);
    let result = merge(&base, &a, &b).unwrap();
    assert_eq!(
        result.program[0].params,
        json!({"width":70,"height":40,"above":4,"below":4})
    );
    assert_eq!(result, merge(&base, &b, &a).unwrap());
    assert_eq!(merge(&base, &a, &a).unwrap(), a);
    assert_eq!(Document::parse(&result.to_text()).unwrap(), result);
    b.program[0].params["width"] = json!(72);
    assert_eq!(merge(&base, &a, &b).unwrap_err().target, "h1.width");
    b.program.clear();
    assert_eq!(merge(&base, &a, &b).unwrap_err().target, "h1");
}

#[test]
fn interactive_parameter_changes_share_a_target_but_new_features_cannot_share_an_id() {
    let base = plate();
    let (mut a, mut b) = (base.clone(), base.clone());
    for (doc, params) in [
        (&mut a, json!({"width":70})),
        (&mut b, json!({"height":40})),
    ] {
        doc.push(
            Record::new("h2", "doc.set_params", json!({"id":"f1","params":params}))
                .resolving("target", ["f1".into()]),
        );
    }
    assert_eq!(
        merge(&base, &a, &b).unwrap().program[1].params["params"],
        json!({"width":70,"height":40})
    );
    b.program[1].params["params"]["width"] = json!(72);
    assert_eq!(merge(&base, &a, &b).unwrap_err().target, "h2.params.width");
    b.program[1].params["id"] = json!("f2");
    assert_eq!(merge(&base, &a, &b).unwrap_err().target, "h2");
    for d in [&mut a, &mut b] {
        d.program[1].command = "doc.create_body".into();
    }
    assert!(merge(&base, &a, &b).is_err());
}

#[test]
fn reject_ambiguous_contexts_and_new_input_cycles() {
    let mut base = plate();
    base.parameters = [("width".into(), "60".into()), ("gap".into(), "10".into())].into();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.parameters.insert("width".into(), "gap * 6".into());
    b.parameters.insert("gap".into(), "width / 6".into());
    assert_eq!(merge(&base, &a, &b).unwrap_err().target, "inputs");
    a.units = Unit::Inch;
    assert_eq!(merge(&base, &a, &base).unwrap_err().target, "! units");
    b.id = DocumentId::new("other").unwrap();
    assert_eq!(merge(&base, &base, &b).unwrap_err().target, "! id");
}

#[test]
fn an_appended_inspector_edit_cannot_mask_an_edit_of_the_original_width() {
    let base = plate();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[0].params["width"] = json!(65);
    b.push(Record::new(
        "h2",
        "doc.set_params",
        json!({"id":"f1","params":{"width":70}}),
    ));
    assert_eq!(merge(&base, &a, &b).unwrap_err().target, "feature.f1.width");
    b.program[1].params["params"] = json!({"height":40});
    let doc = merge(&base, &a, &b).unwrap();
    assert_eq!(doc.program[0].params["width"], 65);
    assert_eq!(doc.program[1].params["params"]["height"], 40);
    b.bindings.insert("h1.width".into(), "80".into());
    assert_eq!(merge(&base, &a, &b).unwrap_err().target, "feature.f1.width");
}
