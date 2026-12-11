//! A drawn outline carried along a path — the kernel's sweep, reached through the document.

use serde_json::{Value, json};

use cadio_app::session::driver::Driver;

fn answer(driver: &mut Driver, request: &str) -> Value {
    serde_json::from_str(&driver.request(request)).expect("a response is JSON")
}

/// A 2 x 2 square outline on the xy plane, as the sketch writes it.
fn square(driver: &mut Driver) -> Value {
    answer(
        driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[-1.0,-1.0],[1.0,-1.0],[1.0,1.0],[-1.0,1.0]],
            "below":0.5,"above":0.5,"plane":"xy"}}"#,
    )
}

#[gpui_kit::test]
fn a_square_swept_along_a_z_reads_its_closed_form(_cx: &mut gpui_kit::TestAppContext) {
    let mut driver = Driver::new();
    let created = square(&mut driver);
    let id = created["result"]["id"].as_str().expect("an id").to_owned();

    let swept = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.sweep","params":{{"on":{},"path":"0,0 10,0 10,10 20,10"}}}}"#,
            json!(id)
        ),
    );
    assert_eq!(swept["ok"], json!(true), "{swept}");

    // Four square millimetres carried along three ten-long segments, less what a mitre takes at
    // each of the two square joints: `h w^2 / 4 tan(theta / 2)` is two per joint.
    let expected = 4.0 * 30.0 - 2.0 * 2.0;
    let volume = swept["result"]["volume"].as_f64().expect("a volume");
    assert!(
        (volume - expected).abs() <= expected * 1e-2,
        "the sweep reads {volume} against {expected}"
    );

    // The outline it carried is not drawn again: a sweep is the body, not the profile plus the body.
    let source = driver
        .session()
        .features()
        .iter()
        .find(|feature| feature.id == id)
        .expect("the profile is still in the history");
    assert!(source.suppressed, "the carried outline is suppressed");
}

#[gpui_kit::test]
fn a_sweep_needs_a_path_and_says_so(_cx: &mut gpui_kit::TestAppContext) {
    let mut driver = Driver::new();
    let created = square(&mut driver);
    let id = created["result"]["id"].as_str().expect("an id").to_owned();
    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.sweep","params":{{"on":{},"path":""}}}}"#,
            json!(id)
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("path"),
        "the refusal names the path: {message}"
    );
}

#[gpui_kit::test]
fn a_sweep_needs_an_outline_and_says_where_to_get_one(_cx: &mut gpui_kit::TestAppContext) {
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_cylinder","params":{}}"#);
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.sweep","params":{"on":"f1","path":"0,0 10,0"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("profile") || message.contains("outline"),
        "the refusal says what is needed, not merely that it failed: {message}"
    );
}

#[gpui_kit::test]
fn a_sweep_replays_from_its_own_record(_cx: &mut gpui_kit::TestAppContext) {
    let mut driver = Driver::new();
    let created = square(&mut driver);
    let id = created["result"]["id"].as_str().expect("an id").to_owned();
    let swept = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.sweep","params":{{"on":{},"path":"0,0 10,0 10,10"}}}}"#,
            json!(id)
        ),
    );
    let volume = swept["result"]["volume"].as_f64().expect("a volume");
    let text = answer(&mut driver, r#"{"id":"observe.program","params":{}}"#);
    let program = text["result"]["text"]
        .as_str()
        .expect("the program text")
        .to_owned();
    assert!(program.contains("doc.sweep"), "{program}");

    let mut replayed = Driver::new();
    let loaded = answer(
        &mut replayed,
        &format!(
            r#"{{"id":"doc.load_text","params":{{"text":{}}}}}"#,
            json!(program)
        ),
    );
    assert_eq!(loaded["ok"], json!(true), "{loaded}");
    let again = replayed
        .session()
        .features()
        .iter()
        .filter_map(|feature| feature.volume())
        .fold(0.0, f64::max);
    assert!(
        (again - volume).abs() < 1e-6 * volume.max(1.0),
        "the replay weighs what the run did: {again} against {volume}"
    );
}
