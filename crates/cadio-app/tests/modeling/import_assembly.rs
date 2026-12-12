//! An assembly read from a file into the document: one occurrence per instance, placed where the file
//! says, and the reader's refusal when the file is not an assembly.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use cadio_app::session::driver::Driver;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/exchange/assembly-two-plates.step")
}

fn answer(driver: &mut Driver, request: &str) -> Value {
    serde_json::from_str(&driver.request(request)).expect("a response is JSON")
}

#[test]
fn an_assembly_becomes_a_definition_and_the_occurrences_the_file_places() {
    let mut driver = Driver::new();
    let path = fixture();
    let made = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_assembly","params":{{"path":{}}}}}"#,
            json!(path.display().to_string())
        ),
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let result = &made["result"];
    assert_eq!(
        result["instances"],
        json!(2),
        "the file states two instances"
    );
    // The part, then one occurrence per instance — not one copied body per instance.
    assert_eq!(result["created"], json!(["f1", "f2", "f3"]));
    let placed = result["volume"].as_f64().expect("a volume");
    assert!(
        (placed - 4000.0).abs() < 1e-6,
        "the two instances weigh {placed}"
    );

    let document = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let features = document["result"]["features"]
        .as_array()
        .expect("features")
        .clone();
    assert_eq!(
        features.len(),
        3,
        "a definition and two occurrences: {features:?}"
    );

    // The definition is the part: hidden, because the file states where its copies sit and not
    // where the part itself lives.
    assert_eq!(features[0]["id"], json!("f1"));
    assert_eq!(features[0]["hidden"], json!(true));
    assert_eq!(features[0]["name"], json!("plate"));
    let definition_volume = features[0]["volume"].as_f64().expect("a volume");
    assert!(
        (definition_volume - 2000.0).abs() < 1e-6,
        "{definition_volume}"
    );

    // Each instance is an occurrence of that one definition, placed where the file says.
    for (index, (x, y, spin)) in [(30.0, 0.0, 0.0), (0.0, 40.0, 30.0)]
        .into_iter()
        .enumerate()
    {
        let occurrence = &features[index + 1];
        assert_eq!(
            occurrence["id"],
            json!(if index == 0 { "f2" } else { "f3" })
        );
        let placement = &occurrence["placement"];
        assert_eq!(placement["x"], json!(x), "{occurrence}");
        assert_eq!(placement["y"], json!(y), "{occurrence}");
        let turned = placement["spin"].as_f64().expect("a spin");
        assert!(
            (turned - spin).abs() < 1e-6,
            "the instance is turned {turned}"
        );
        let volume = occurrence["volume"].as_f64().expect("a volume");
        assert!((volume - 2000.0).abs() < 1e-6, "one plate weighs {volume}");
        assert_eq!(occurrence["faces"], json!(6));
    }

    // And the bill knows: one part, placed twice — which is what copied bodies could never say.
    let bill = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    let rows = bill["result"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "one part: {bill}");
    assert_eq!(rows[0]["definition"], json!("f1"));
    assert_eq!(rows[0]["quantity"], json!(2));
    let total = rows[0]["volume"].as_f64().expect("a total");
    assert!((total - 4000.0).abs() < 1e-6, "two of 2000: {total}");
}

#[test]
fn a_file_that_is_not_an_assembly_is_refused_in_the_readers_words() {
    let path = fixture().with_file_name("trimmed-bspline-cap.step");

    let mut driver = Driver::new();
    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_assembly","params":{{"path":{}}}}}"#,
            json!(path.display().to_string())
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE"),
        "the reader's own words: {message}"
    );
    // And nothing was added to the document.
    let document = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(document["result"]["features"], json!([]));
}

#[test]
fn single_body_import_refuses_an_assembly_without_adding_a_partial_result() {
    let mut driver = Driver::new();
    let made = answer(
        &mut driver,
        &json!({"id":"doc.import_step","params":{"path":fixture()}}).to_string(),
    );
    assert_eq!(made["ok"], false, "{made}");
    assert!(
        made["error"]["message"]
            .as_str()
            .unwrap()
            .contains("doc.import_assembly")
    );
    let document = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(document["result"]["features"], json!([]));
}

#[test]
fn deleting_the_last_imported_occurrence_does_not_export_its_unplaced_definition() {
    let tmp = super::support::TempDirGuard::new("removed-instances");
    let output = tmp.path("removed.step");
    let mut driver = Driver::new();
    for event in [
        json!({"id":"doc.import_assembly","params":{"path":fixture()}}),
        json!({"id":"doc.delete_features","params":{"ids":["f2","f3"]}}),
    ] {
        let response = answer(&mut driver, &event.to_string());
        assert_eq!(response["ok"], true, "{response}");
    }
    let exported = answer(
        &mut driver,
        &json!({"id":"doc.export_step","params":{"path":output}}).to_string(),
    );
    assert_eq!(exported["ok"], false, "{exported}");
    assert!(!output.exists());
}
