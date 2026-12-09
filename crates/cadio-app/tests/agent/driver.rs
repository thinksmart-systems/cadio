//! A caller with no window reaches the same commands a person does, answers
//! every request with a result or a described error, and replays a script.

use serde_json::{Value, json};

use cadio_app::session::driver::Driver;
use cadio_app::session::plan::{self, Plan};

fn answer(driver: &mut Driver, request: &str) -> Value {
    serde_json::from_str(&driver.request(request)).expect("a response is JSON")
}

#[gpui_kit::test]
fn a_request_is_answered_with_a_result(cx: &mut gpui_kit::TestAppContext) {
    // The driver shares no state with a window, and needs none.
    let _ = cx;
    let mut driver = Driver::new();
    let response = answer(&mut driver, r#"{"id":"doc.fixture_add_body","params":{}}"#);
    assert_eq!(response["ok"], json!(true));
    assert_eq!(response["result"]["created"], json!(["f1"]));
    assert_eq!(driver.session().features().len(), 1);
}

#[gpui_kit::test]
fn an_unknown_verb_is_described_not_ignored(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let response = answer(&mut driver, r#"{"id":"doc.does_not_exist"}"#);
    assert_eq!(response["ok"], json!(false));
    assert_eq!(response["error"]["kind"], json!("unknown_command"));
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("doc.does_not_exist"),
        "the answer names the verb it did not know: {response}"
    );
}

#[gpui_kit::test]
fn a_malformed_request_is_described(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let response = answer(&mut driver, r#"{"id": 42}"#);
    assert_eq!(response["ok"], json!(false));
    assert_eq!(response["error"]["kind"], json!("invalid_request"));
}

#[gpui_kit::test]
fn a_wrong_parameter_changes_nothing(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.begin_body","params":{}}"#);
    let before = driver.session().revision();

    let response = answer(
        &mut driver,
        r#"{"id":"doc.preview_body_size","params":{"size":"big"}}"#,
    );
    assert_eq!(response["ok"], json!(false));
    assert_eq!(response["error"]["kind"], json!("invalid_params"));
    assert_eq!(driver.session().revision(), before);
    assert_eq!(
        driver.session().pending().map(|pending| pending.size()),
        Some(5.0),
        "the default depth is still what it was"
    );
    assert_eq!(
        driver
            .session()
            .pending()
            .map(|pending| pending.command.as_str()),
        Some("doc.create_body")
    );
}

#[gpui_kit::test]
fn a_driver_is_stricter_about_unknown_parameters_than_a_person(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let response = answer(
        &mut driver,
        r#"{"id":"doc.fixture_add_body","params":{"nmae":"x"}}"#,
    );
    assert_eq!(response["ok"], json!(false));
    assert_eq!(response["error"]["kind"], json!("unknown_parameter"));
    assert_eq!(
        driver.session().features().len(),
        0,
        "a typo cannot add a body the caller did not ask for"
    );
}

#[gpui_kit::test]
fn a_script_replays_to_the_same_document_from_nothing(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let plan: Plan = serde_json::from_value(json!({
        "steps": [
            { "id": "doc.begin_body", "params": {} },
            { "id": "doc.preview_body_size", "params": { "size": 2.0 } },
            { "id": "doc.commit_body", "params": {} },
            { "id": "doc.fixture_add_body", "params": {} },
            { "id": "doc.rollback", "params": { "index": 1 } }
        ]
    }))
    .expect("the script parses");

    let first = plan::run(&plan);
    let second = plan::run(&plan);
    assert!(first.ok, "every step ran: {:?}", first.failed_at);
    assert_eq!(first.document, second.document, "replay is deterministic");
    assert_eq!(first.document["revision"], json!(2), "two edits, not three");
    assert_eq!(first.document["undo_depth"], json!(2));
    assert_eq!(first.document["rollback"], json!(1));
    let sizes: Vec<f64> = first.document["features"]
        .as_array()
        .expect("features are a list")
        .iter()
        .map(|feature| feature["size"].as_f64().unwrap_or_default())
        .collect();
    assert_eq!(
        sizes,
        vec![2.0, 1.0],
        "the previewed size survived the replay"
    );
}

#[gpui_kit::test]
fn a_failing_step_stops_the_run_and_says_where(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let plan: Plan = serde_json::from_value(json!({
        "steps": [
            { "id": "doc.fixture_add_body", "params": {} },
            { "id": "doc.nope", "params": {} },
            { "id": "doc.fixture_add_body", "params": {} }
        ]
    }))
    .expect("the script parses");

    let report = plan::run(&plan);
    assert!(!report.ok);
    assert_eq!(report.failed_at, Some(1));
    assert_eq!(report.steps.len(), 2, "the third step never ran");
    assert_eq!(
        report.steps[1].error.as_ref().unwrap()["kind"],
        json!("unknown_command")
    );
    // A plan is one transaction: the box the first step built is undone, so a broken script leaves
    // the document it found — a caller that retries cannot build on half a plan.
    assert!(report.rolled_back, "{report:?}");
    assert_eq!(
        report.document["features"].as_array().map(Vec::len),
        Some(0),
        "nothing the plan applied is left behind"
    );
    assert!(report.steps[0].elapsed_ms >= 0.0);

    // And a plan that runs to the end reports that it did not undo anything.
    let whole: Plan = serde_json::from_value(json!({
        "steps": [{ "id": "doc.fixture_add_body", "params": {} }]
    }))
    .expect("the script parses");
    let finished = plan::run(&whole);
    assert!(finished.ok);
    assert!(!finished.rolled_back, "a plan that passes undoes nothing");
    assert_eq!(
        finished.document["features"].as_array().map(Vec::len),
        Some(1)
    );
}
