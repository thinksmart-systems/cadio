//! The path a person takes with a new part: new document, build, save, reopen.

use serde_json::{Value, json};

use cadio_app::session::driver::Driver;

fn answer(driver: &mut Driver, request: &str) -> Value {
    serde_json::from_str(&driver.request(request)).expect("a response is JSON")
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join("cadio-happy-path");
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir.join(name).to_string_lossy().into_owned()
}

#[gpui_kit::test]
fn a_new_document_is_empty_and_says_so(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_cylinder","params":{}}"#);
    assert_eq!(driver.session().features().len(), 1);

    // A document with unsaved work is not thrown away by a keypress: the call
    // refuses and says how to proceed.
    let refused = answer(&mut driver, r#"{"id":"doc.new","params":{}}"#);
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("discard"),
        "the refusal says what to do: {refused}"
    );
    assert_eq!(driver.session().features().len(), 1, "and changes nothing");

    let fresh = answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    assert_eq!(fresh["ok"], json!(true), "{fresh}");
    assert_eq!(driver.session().features().len(), 0);
    assert_eq!(driver.session().program().len(), 0, "history cleared too");
    assert_eq!(driver.session().path(), None);
    assert_eq!(fresh["result"]["dirty"], json!(false));
}

#[gpui_kit::test]
fn a_document_survives_save_and_reopen_with_the_bodies_it_had(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let path = scratch("part.cadio");
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":2.0,"height":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":2.0,"height":3.0,"below":1.0,"above":1.0}}"#,
    );

    let saved = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");
    assert_eq!(saved["result"]["dirty"], json!(false));
    let text = std::fs::read_to_string(&path).expect("the file was written");
    assert!(text.starts_with("# cadio-document 2\n"), "{text}");
    assert!(text.contains("doc.create_cylinder"), "{text}");

    let before: Vec<(String, Option<f64>)> = driver
        .session()
        .features()
        .iter()
        .map(|feature| (feature.name.clone(), feature.volume()))
        .collect();

    answer(&mut driver, r#"{"id":"doc.new","params":{}}"#);
    assert_eq!(driver.session().features().len(), 0);

    let opened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(opened["ok"], json!(true), "{opened}");

    let after: Vec<(String, Option<f64>)> = driver
        .session()
        .features()
        .iter()
        .map(|feature| (feature.name.clone(), feature.volume()))
        .collect();
    assert_eq!(
        after, before,
        "the same names and the same measured volumes"
    );
    assert_eq!(driver.session().path(), Some(path.as_str()));
    assert_eq!(
        driver.session().program().len(),
        2,
        "the opened document keeps its history, so saving again writes it"
    );
}

#[gpui_kit::test]
fn saving_again_after_opening_writes_the_same_document(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let path = scratch("round-trip.cadio");
    let again = scratch("round-trip-again.cadio");
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(again)
        ),
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("first"),
        std::fs::read_to_string(&again).expect("second"),
        "opening and saving a document is lossless"
    );
}

#[gpui_kit::test]
fn opening_a_file_that_is_not_a_document_says_what_is_wrong(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let path = scratch("not-a-document.cadio");
    std::fs::write(&path, "hello\n").expect("write");
    let mut driver = Driver::new();
    let response = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(response["ok"], json!(false));
    assert!(
        response["error"]["message"]
            .as_str()
            .expect("a message")
            .contains("header"),
        "{response}"
    );
}

/// A document written as records: the window builds it once, saves it, and hands back the text a
/// person reads. The written surface that survives is the record one, so a test that used the verbs
/// writes its part and then reads what the window wrote.
fn saved_records(driver: &mut Driver, tag: &str) -> String {
    let path = scratch(&format!("{tag}.cadio"));
    answer(
        driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    std::fs::read_to_string(&path).expect("a saved document")
}

#[gpui_kit::test]
fn a_document_saved_as_records_reads_back_into_the_same_kind_of_document(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":30.0,"below":20.0,"above":20.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":10.0,"height":50.0}}"#,
    );
    let written = saved_records(&mut driver, "from-records");

    // Reading the text a person wrote is replaying the records the window wrote: one surface, so
    // a document cannot say one thing and build another.
    let mut reader = Driver::new();
    let response = answer(
        &mut reader,
        &format!(
            r#"{{"id":"doc.load_text","params":{{"text":{}}}}}"#,
            json!(written)
        ),
    );
    assert_eq!(response["ok"], json!(true), "{response}");
    assert_eq!(response["result"]["ran"], json!(2));
    assert_eq!(reader.session().features().len(), 2);
    assert_eq!(
        reader.session().program().len(),
        2,
        "the records the window wrote are the records it read"
    );
    let volume: f64 = reader
        .session()
        .features()
        .iter()
        .map(|feature| feature.volume().unwrap_or_default())
        .sum();
    assert!(volume > 0.0, "the read document measures");
}

#[gpui_kit::test]
fn a_record_that_is_wrong_names_itself_and_leaves_nothing(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":10.0,"height":10.0}}"#,
    );
    let written = saved_records(&mut driver, "wrong-record");
    // A document from another build names a command this one does not have.
    let tampered = written.replace("doc.create_body", "doc.create_cube");
    let mut reader = Driver::new();
    let response = answer(
        &mut reader,
        &format!(
            r#"{{"id":"doc.load_text","params":{{"text":{}}}}}"#,
            json!(tampered)
        ),
    );
    assert_eq!(response["ok"], json!(false), "{response}");
    let said = response.to_string();
    assert!(
        said.contains("doc.create_cube"),
        "the refusal names the record: {said}"
    );
    assert_eq!(
        reader.session().features().len(),
        0,
        "a bad document leaves nothing behind"
    );
}

#[test]
fn unsaved_work_is_written_where_it_can_be_recovered() {
    use cadio_app::session::driver::Driver;
    use cadio_app::session::program;

    let dir = std::env::temp_dir().join("cadio-recovery");
    let _ = std::fs::remove_dir_all(&dir);
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    let path = program::autosave_at(&dir, driver.session()).expect("the recovery file is written");

    let text = std::fs::read_to_string(&path).expect("the recovery file exists");
    let document = cadio_model::Document::parse(&text).expect("it is a document");
    let recovered = program::replay(driver.registry(), &document).expect("it replays");
    assert_eq!(recovered.features(), driver.session().features());
}

#[test]
fn the_recent_list_is_ordered_by_when_each_was_opened() {
    use cadio_app::session::program;

    let dir = std::env::temp_dir().join("cadio-recents");
    let _ = std::fs::remove_dir_all(&dir);
    // Times, not write order: a list whose order depends on when it was written
    // reorders itself under the pointer.
    for (index, path) in ["/parts/a.cadio", "/parts/b.cadio", "/parts/c.cadio"]
        .iter()
        .enumerate()
    {
        program::remember_at_time(&dir, path, 100 + index as u64);
    }
    let ordered: Vec<String> = program::recent_at(&dir)
        .into_iter()
        .map(|entry| entry.path)
        .collect();
    assert_eq!(
        ordered,
        ["/parts/c.cadio", "/parts/b.cadio", "/parts/a.cadio"]
    );

    // Opening an older document again moves it to the front, and to the front of
    // the stored order — not to a position decided by a rewrite.
    program::remember_at_time(&dir, "/parts/a.cadio", 200);
    let ordered: Vec<String> = program::recent_at(&dir)
        .into_iter()
        .map(|entry| entry.path)
        .collect();
    assert_eq!(
        ordered,
        ["/parts/a.cadio", "/parts/c.cadio", "/parts/b.cadio"]
    );

    // Read again, as a restart would: the same order.
    let again: Vec<String> = program::recent_at(&dir)
        .into_iter()
        .map(|entry| entry.path)
        .collect();
    assert_eq!(again, ordered);

    // Bounded, and one entry per document however many times it is opened. The
    // surfaces show five of these; the store keeps more so a test run and a
    // working session do not push each other out.
    for index in 0..40 {
        program::remember_at_time(&dir, &format!("/parts/{index}.cadio"), 300 + index);
    }
    let entries = program::recent_at(&dir);
    assert_eq!(entries.len(), 32, "the store is bounded: {}", entries.len());
    assert_eq!(entries[0].path, "/parts/39.cadio");
    program::remember_at_time(&dir, "/parts/2.cadio", 400);
    let entries = program::recent_at(&dir);
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.path == "/parts/2.cadio")
            .count(),
        1,
        "a document appears once: {entries:?}"
    );
}

#[test]
fn the_report_answers_what_the_document_is_and_what_it_refuses() {
    use cadio_app::session::driver::Driver;
    use serde_json::{Value, json};

    let mut driver = Driver::new();
    let answer = |driver: &mut Driver, request: &str| -> Value {
        serde_json::from_str(&driver.request(request)).expect("a response is JSON")
    };
    answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    answer(&mut driver, r#"{"id":"doc.create_cylinder","params":{}}"#);

    let report = answer(&mut driver, r#"{"id":"observe.report","params":{}}"#);
    assert_eq!(report["ok"], json!(true), "{report}");
    let result = &report["result"];
    assert_eq!(result["bodies"], json!(2));
    assert_eq!(
        result["faces"],
        json!(9),
        "six from the box, three from the cylinder"
    );
    assert_eq!(result["source"], json!("kernel"));
    let refusals: Vec<String> = result["refusals"]
        .as_array()
        .expect("a list of refusals")
        .iter()
        .map(|entry| entry.as_str().unwrap_or_default().to_owned())
        .collect();
    let expected_refusals: Vec<String> = cadio_kernel::matrix()
        .into_iter()
        .filter_map(|(capability, support)| match support {
            cadio_kernel::Support::Unsupported(reason) => {
                Some(format!("{}: {reason}", capability.label()))
            }
            cadio_kernel::Support::Supported(_) => None,
        })
        .collect();
    assert_eq!(
        refusals, expected_refusals,
        "report refusals match the kernel capability matrix"
    );
    // A supported capability reports what it covers, so "supported" cannot be
    // read as "any shape at all".
    let claims = result["claims"].as_array().expect("a list of claims");
    assert!(
        claims.iter().any(|entry| entry
            .as_str()
            .unwrap_or_default()
            .contains("boolean union: unified B-Rep cellular boolean")),
        "a claim states its closure: {claims:?}"
    );
    assert!(
        claims.iter().any(|entry| entry
            .as_str()
            .unwrap_or_default()
            .contains("boolean intersection: unified B-Rep cellular boolean")),
        "boolean intersection claim states its closure: {claims:?}"
    );
    // The profile capability is claimed with its reach too, and the reach names what is
    // refused, so a reader can tell a slip from a design choice.
    assert!(
        claims.iter().any(|entry| {
            let text = entry.as_str().unwrap_or_default();
            text.contains("closed profile of lines and arcs") && text.contains("refused")
        }),
        "the profile claim states its closure and its refusals: {claims:?}"
    );
    assert!(
        result["volume"].as_f64().unwrap_or_default() > 0.0,
        "the report measures the document"
    );
}

#[test]
fn opening_a_document_restores_the_name_it_was_saved_under() {
    // A file written by someone else, with its own idea of what it is called.
    let path = scratch("named-part.cadio");
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    let saved = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");
    let text = std::fs::read_to_string(&path).expect("the document is on disk");
    let renamed = text.replace("Untitled document", "Bracket plate");
    std::fs::write(&path, renamed).expect("the file is written");

    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    let opened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(opened["ok"], json!(true), "{opened}");
    assert_eq!(driver.session().name(), "Bracket plate");
    assert_eq!(opened["result"]["name"], json!("Bracket plate"));
}

#[test]
fn a_record_keeps_the_entity_a_command_acted_on() {
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    answer(
        &mut driver,
        r#"{"id":"doc.cut_hole","params":{"radius":3.0}}"#,
    );
    let program = answer(&mut driver, r#"{"id":"observe.program","params":{}}"#);
    assert_eq!(program["ok"], json!(true), "{program}");
    let records = driver.session().program();
    let cut = records
        .iter()
        .find(|record| record.command == "doc.cut_hole")
        .expect("the hole is recorded");
    assert_eq!(
        cut.resolved.get("target"),
        Some(&vec!["f1".to_owned()]),
        "the record says which body it cut: {:?}",
        cut.resolved
    );
    let created = records
        .iter()
        .find(|record| record.command == "doc.create_body")
        .expect("the box is recorded");
    assert_eq!(
        created.resolved.get("created"),
        Some(&vec!["f1".to_owned()]),
        "and the box says what it made"
    );
}

#[test]
fn the_recovery_file_is_one_file_and_not_one_per_document_name() {
    use cadio_app::session::program;

    // After a restart the session does not know what the unsaved document was
    // called, so recovery cannot be keyed to a name.
    let mut named = Driver::new();
    named.session_mut().set_name("Bracket plate".to_owned());
    let mut unnamed = Driver::new();
    unnamed
        .session_mut()
        .set_name("Untitled document".to_owned());

    let dir = std::env::temp_dir().join("cadio-recovery-names");
    let _ = std::fs::remove_dir_all(&dir);
    let first = program::autosave_at(&dir, named.session()).expect("written");
    let second = program::autosave_at(&dir, unnamed.session()).expect("written");
    assert_eq!(first, second, "one recovery file holds the unsaved work");
}

#[test]
fn unsaved_work_comes_back_through_the_recovery_command() {
    use cadio_app::session::program;

    let dir = std::env::temp_dir().join("cadio-recovery-command");
    let _ = std::fs::remove_dir_all(&dir);

    // A session that ends without saving, exactly as a crash would leave it.
    let mut first = Driver::new();
    first.session_mut().set_name("Bracket plate".to_owned());
    answer(&mut first, r#"{"id":"doc.create_body","params":{}}"#);
    answer(
        &mut first,
        r#"{"id":"doc.cut_hole","params":{"radius":3.0}}"#,
    );
    let written = program::autosave_at(&dir, first.session()).expect("written");

    // A new session, as if the application had just started again.
    let mut second = Driver::new();
    let recovered = answer(
        &mut second,
        &format!(
            r#"{{"id":"doc.recover","params":{{"path":{}}}}}"#,
            json!(written)
        ),
    );
    assert_eq!(recovered["ok"], json!(true), "{recovered}");
    assert_eq!(second.session().features().len(), 1);
    assert_eq!(
        second.session().features()[0].face_count(),
        Some(7),
        "the hole is back too"
    );
    assert_eq!(
        second.session().name(),
        "Bracket plate",
        "and so is the name it was working under"
    );
    assert!(
        second.session().is_dirty(),
        "recovered work is unsaved work"
    );
}

#[test]
fn the_report_agrees_with_the_document_it_describes() {
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    answer(&mut driver, r#"{"id":"doc.create_cylinder","params":{}}"#);

    let document = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let report = answer(&mut driver, r#"{"id":"observe.report","params":{}}"#);
    let features = document["result"]["features"]
        .as_array()
        .expect("the document lists its features");
    let sum = |field: &str| -> usize {
        features
            .iter()
            .map(|feature| feature[field].as_u64().unwrap_or_default() as usize)
            .sum()
    };
    assert_eq!(report["result"]["bodies"], json!(features.len()));
    assert_eq!(report["result"]["faces"], json!(sum("faces")));
    assert_eq!(report["result"]["edges"], json!(sum("edges")));
    assert_eq!(report["result"]["vertices"], json!(sum("vertices")));

    // The evidence line the panel shows is the report's, not a sentence of its
    // own, and it names the level the matrix actually has.
    let evidence = report["result"]["evidence"]
        .as_str()
        .expect("the report states its evidence");
    assert!(evidence.contains("invariant-only"), "{evidence}");
    let claims = report["result"]["claims"].as_array().expect("claims");
    assert!(
        !claims.is_empty(),
        "a supported capability states its closure"
    );
}

#[test]
fn a_body_built_from_the_preview_is_a_step_in_the_program() {
    let path = scratch("preview-commit.cadio");
    let mut driver = Driver::new();

    // The path a person takes in the panel: begin, then commit.
    answer(&mut driver, r#"{"id":"doc.begin_body","params":{}}"#);
    let committed = answer(&mut driver, r#"{"id":"doc.commit_body","params":{}}"#);
    assert_eq!(committed["ok"], json!(true), "{committed}");

    let program = driver.session().program();
    assert_eq!(
        program.len(),
        1,
        "the committed body is one step of the program: {program:?}"
    );
    assert_eq!(program[0].command, "doc.create_body");
    assert_eq!(
        program[0].resolved.get("created"),
        Some(&vec!["f1".to_owned()]),
        "and the record says what it made"
    );

    // A document that cannot replay it cannot be reopened.
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    let opened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(opened["ok"], json!(true), "{opened}");
    assert_eq!(driver.session().features().len(), 1, "the box is back");
    assert_eq!(driver.session().features()[0].face_count(), Some(6));
}

#[test]
fn a_preview_commit_records_one_step_not_two() {
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.begin_body","params":{}}"#);
    answer(&mut driver, r#"{"id":"doc.commit_body","params":{}}"#);
    let undo = driver.session().undo_depth();
    assert_eq!(driver.session().program().len(), 1, "one record, not two");
    assert!(undo >= 1, "and the commit is one undo step");
}

#[test]
fn opening_a_document_refuses_while_changes_are_unsaved() {
    let path = scratch("dirty-open.cadio");
    let other = scratch("dirty-open-target.cadio");
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    let saved = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");
    std::fs::write(&other, std::fs::read_to_string(&path).expect("read")).expect("write");

    // A change after saving makes the document dirty; replacing it needs consent.
    answer(&mut driver, r#"{"id":"doc.create_cylinder","params":{}}"#);
    let bodies = driver.session().features().len();
    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.open","params":{{"path":{}}}}}"#,
            json!(other)
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("discard"),
        "the refusal says how to proceed: {refused}"
    );
    assert_eq!(
        driver.session().features().len(),
        bodies,
        "and nothing was replaced"
    );

    let replaced = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.open","params":{{"path":{},"discard":true}}}}"#,
            json!(other)
        ),
    );
    assert_eq!(replaced["ok"], json!(true), "{replaced}");
    assert_eq!(driver.session().features().len(), 1, "the opened document");
}

#[gpui_kit::test]
fn a_slot_is_a_record_and_measures_exactly(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let response = answer(
        &mut driver,
        r#"{"id":"doc.create_slot","params":{"length":30.0,"width":8.0,"height":10.0}}"#,
    );
    assert_eq!(response["ok"], json!(true), "{response}");
    assert_eq!(driver.session().features().len(), 1);

    let feature = &driver.session().features()[0];
    let body = feature.body.as_ref().expect("the slot was built");
    assert_eq!(
        body.face_count(),
        6,
        "two flats, two rounded ends, two caps"
    );
    let expected = (22.0 * 8.0 + std::f64::consts::PI * 16.0) * 10.0;
    let volume = cadio_kernel::mass::volume(body);
    assert!((volume - expected).abs() < 1e-6, "volume {volume}");

    // The saved document keeps the command, so reopening rebuilds the same slot.
    let path = scratch("slot.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let text = std::fs::read_to_string(&path).expect("saved");
    assert!(text.contains("doc.create_slot"), "{text}");

    // And reopening rebuilds it from the record rather than restoring a picture.
    let reopened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(reopened["ok"], json!(true), "{reopened}");
    let feature = &driver.session().features()[0];
    let body = feature.body.as_ref().expect("the slot rebuilt");
    assert_eq!(body.face_count(), 6);
    let volume = cadio_kernel::mass::volume(body);
    assert!(
        (volume - expected).abs() < 1e-6,
        "volume after reopen {volume}"
    );
}

#[gpui_kit::test]
fn the_unit_belongs_to_the_document(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();

    // A document written in centimetres says so, to a caller and to the window.
    let made = answer(
        &mut driver,
        r#"{"id":"doc.new","params":{"discard":true,"unit":"cm"}}"#,
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(observed["result"]["unit"], json!("cm"), "{observed}");

    // It travels with the file: save, start another document, reopen.
    let path = scratch("unit-centimetres.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    let reopened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(reopened["ok"], json!(true), "{reopened}");
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(observed["result"]["unit"], json!("cm"), "{observed}");

    // A unit nobody has is refused in words rather than guessed.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.new","params":{"discard":true,"unit":"furlong"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(refused.to_string().contains("is not a unit"), "{refused}");
}

#[gpui_kit::test]
fn a_body_can_be_turned_about_three_axes(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":30.0,"below":5.0,"above":5.0}}"#,
    );

    // Tilted 90 degrees about x, a box twenty wide and thirty high stands thirty tall.
    let placed = answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f1","x":0,"y":0,"z":0,"spin":0,"tilt":90,"roll":0}}"#,
    );
    assert_eq!(placed["ok"], json!(true), "{placed}");
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let placement = observed["result"]["features"][0]["placement"].clone();
    assert_eq!(placement["tilt"], json!(90.0), "{observed}");

    // The angles are what the file keeps: save, start another document, reopen.
    let path = scratch("turned-three-ways.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let placement = observed["result"]["features"][0]["placement"].clone();
    assert_eq!(placement["tilt"], json!(90.0));
    assert_eq!(placement["roll"], json!(0.0));

    // A turn past half a circle reads as its own negative, once per axis.
    let placed = answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f1","tilt":270,"roll":-450}}"#,
    );
    assert_eq!(placed["ok"], json!(true), "{placed}");
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let placement = observed["result"]["features"][0]["placement"].clone();
    assert_eq!(placement["tilt"], json!(-90.0), "{observed}");
    assert_eq!(placement["roll"], json!(-90.0), "{observed}");
}

#[gpui_kit::test]
fn a_fillet_that_would_exactly_meet_is_refused_by_name(cx: &mut gpui_kit::TestAppContext) {
    // A 4 mm wide body with r = 2 is a fully rounded end: the two fillets touch. The answer
    // has to be the named refusal a person can act on, not "a segment of zero length".
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":4.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let words = refused.to_string();
    assert!(words.contains("too large"), "{words}");
    assert!(words.contains("meet"), "{words}");
    assert!(!words.contains("zero length"), "{words}");

    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 6, "the refusal left the box alone");

    // A hair under the fit builds all four fillets.
    let filleted = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":1.99}}"#,
    );
    assert_eq!(filleted["ok"], json!(true), "{filleted}");
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 10, "four flats, four fillets, two caps");
}

#[gpui_kit::test]
fn a_drawn_profile_becomes_a_solid_and_its_records_rebuild_it(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    // An L: the simplest outline the command surface could not express before, because
    // there was no command for an arbitrary profile at all.
    let points = "[[0.0,0.0],[20.0,0.0],[20.0,6.0],[6.0,6.0],[6.0,12.0],[0.0,12.0]]";

    let mut drawn = Driver::new();
    let made = answer(
        &mut drawn,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{points},"below":5.0,"above":5.0}}}}"#
        ),
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let body = drawn.session().features()[0].body.clone().expect("built");
    assert_eq!(
        (body.face_count(), body.edges.len(), body.vertices.len()),
        (8, 18, 12),
        "six walls and two caps, one edge per profile vertex plus the two seam rings"
    );
    // The L's area is 20x6 plus 6x6, ten deep.
    let volume = (20.0 * 6.0 + 6.0 * 6.0) * 10.0;
    assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9);
    let area = cadio_kernel::mass::area(&body);
    let perimeter = 20.0 + 6.0 + 14.0 + 6.0 + 6.0 + 12.0;
    assert!(
        (area - (2.0 * 156.0 + perimeter * 10.0)).abs() < 1e-9,
        "{area}"
    );

    // The record is what the part is: reading what the window saved rebuilds the same body, on
    // the same plane, with the same numbers.
    let written = saved_records(&mut drawn, "profile");
    let mut read = Driver::new();
    let ran = answer(
        &mut read,
        &format!(
            r#"{{"id":"doc.load_text","params":{{"text":{}}}}}"#,
            json!(written)
        ),
    );
    assert_eq!(ran["ok"], json!(true), "{ran}");
    let rebuilt = read.session().features()[0].body.clone().expect("built");
    assert_eq!(
        (
            rebuilt.face_count(),
            rebuilt.edges.len(),
            rebuilt.vertices.len()
        ),
        (8, 18, 12)
    );
    assert!((cadio_kernel::mass::volume(&rebuilt) - volume).abs() < 1e-9);
    assert!((cadio_kernel::mass::area(&rebuilt) - area).abs() < 1e-9);

    // And the outline is refused for the reason it is wrong, in the profile's own words.
    let bowtie = answer(
        &mut drawn,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[0.0,1.0],[4.0,0.0],[4.0,2.0]],"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(bowtie["ok"], json!(false), "{bowtie}");
    assert!(bowtie.to_string().contains("crosses itself"), "{bowtie}");

    let two = answer(
        &mut drawn,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[1.0,0.0]],"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(two["ok"], json!(false), "{two}");
    assert!(two.to_string().contains("bounds no area"), "{two}");
}

#[gpui_kit::test]
fn a_body_of_revolution_is_built_and_turned_in_the_document(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();

    // A ring between r = 1 and r = 3, four tall, about z.
    let made = answer(
        &mut driver,
        r#"{"id":"doc.revolve","params":{"inner":1.0,"outer":3.0,"height":4.0}}"#,
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 4, "two annuli, two cylinders");
    let volume = 2.0 * std::f64::consts::PI * 16.0;
    assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9);

    // The same part about x: the solid turns, so its extent does and its volume does not.
    let turned = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"axis":"x"}}} "#.trim(),
    );
    assert_eq!(turned["ok"], json!(true), "{turned}");
    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("rebuilt");
    assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9);
    // The seam vertices sit on the profile, so the extent of the solid is what its rim
    // circles reach, not where its seams are.
    let mut span = [f64::MIN; 3];
    for curve in &body.curves {
        let cadio_model::CurveDef::Circle {
            centre,
            normal,
            radius,
            ..
        } = curve
        else {
            continue;
        };
        for (axis, value) in [(0, centre.x), (1, centre.y), (2, centre.z)] {
            // A circle spreads only across its own plane, so the part of its radius that
            // counts along an axis is that axis's distance from the normal.
            let along = [normal.x, normal.y, normal.z][axis];
            span[axis] = span[axis].max(value.abs() + radius * (1.0 - along * along).sqrt());
        }
    }
    assert!((span[0] - 4.0).abs() < 1e-9, "turned about x: {span:?}");
    assert!((span[1] - 3.0).abs() < 1e-9, "turned about x: {span:?}");
    assert!((span[2] - 3.0).abs() < 1e-9, "turned about x: {span:?}");

    // An inner radius of zero touches the axis, which is refused in words.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.revolve","params":{"inner":0.0,"outer":3.0,"height":4.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(
        refused.to_string().contains("touches the axis"),
        "{refused}"
    );

    // A partial turn is a different construction, and says so rather than sweeping 90°.
    let partial = answer(
        &mut driver,
        r#"{"id":"doc.revolve","params":{"inner":1.0,"outer":3.0,"height":4.0,"angle":90.0}}"#,
    );
    assert_eq!(partial["ok"], json!(false), "{partial}");
    assert!(partial.to_string().contains("full turn"), "{partial}");

    // An axis that is not x, y or z is refused by name, not read as z.
    let bad_axis = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"axis":"w"}}}"#,
    );
    assert_eq!(bad_axis["ok"], json!(false), "{bad_axis}");
    assert!(
        bad_axis
            .to_string()
            .contains("is not an axis to revolve about"),
        "{bad_axis}"
    );

    // A parameter the body does not take is refused rather than merged and ignored: an
    // `axis` on a box would sit in the document doing nothing.
    let box_made = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(box_made["ok"], json!(true), "{box_made}");
    let box_id = box_made["result"]["id"].as_str().expect("an id").to_owned();
    let wrong = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.set_params","params":{{"id":"{box_id}","params":{{"axis":"z"}}}}}}"#
        ),
    );
    assert_eq!(wrong["ok"], json!(false), "{wrong}");
    assert!(wrong.to_string().contains("no parameter `axis`"), "{wrong}");
}

#[gpui_kit::test]
fn a_fillet_refuses_a_body_swept_along_y_instead_of_rebuilding_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _ = cx;
    let mut driver = Driver::new();

    // A slot on xz is swept along y. Its side walls face ±z, so a fillet that reads "the
    // two z-facing faces" as caps would rebuild it as a rounded box and report success
    // while replacing the body. It must refuse, and the slot must be untouched.
    answer(
        &mut driver,
        r#"{"id":"doc.create_slot","params":{"length":30.0,"width":8.0,"height":10.0,"plane":"xz"}}"#,
    );
    let before = {
        let body = driver.session().features()[0].body.clone().expect("built");
        (
            body.face_count(),
            body.edges.len(),
            body.vertices.len(),
            cadio_kernel::mass::volume(&body),
        )
    };

    let refused = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let words = refused.to_string();
    assert!(
        words.contains("curved")
            || words.contains("swept along z")
            || words.contains("along the sweep"),
        "{words}"
    );

    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("still built");
    assert_eq!(before.0, body.face_count(), "the slot kept its faces");
    assert_eq!(before.1, body.edges.len(), "the slot kept its edges");
    assert_eq!(before.2, body.vertices.len(), "the slot kept its vertices");
    assert!(
        (before.3 - cadio_kernel::mass::volume(&body)).abs() < 1e-12,
        "the slot kept its volume"
    );
}

#[gpui_kit::test]
fn a_profile_can_be_drawn_on_another_plane(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();

    // A slot drawn on xz runs along y, so the body is one unit deep in y and its own
    // plane carries the length and the rounded ends.
    let made = answer(
        &mut driver,
        r#"{"id":"doc.create_slot","params":{"length":30.0,"width":8.0,"height":10.0,"plane":"xz"}}"#,
    );
    assert_eq!(made["ok"], json!(true), "{made}");

    let extent = {
        let feature = &driver.session().features()[0];
        let body = feature.body.as_ref().expect("built");
        let mut min = [f64::MAX; 3];
        let mut max = [f64::MIN; 3];
        for vertex in &body.vertices {
            for (i, value) in [vertex.point.x, vertex.point.y, vertex.point.z]
                .into_iter()
                .enumerate()
            {
                min[i] = min[i].min(value);
                max[i] = max[i].max(value);
            }
        }
        [max[0] - min[0], max[1] - min[1], max[2] - min[2]]
    };
    // The corners span the straight part along x, the sweep runs along the plane's
    // normal (y), and the width lies across z. The rounded ends are what the volume
    // below proves: a vertex bound cannot see an arc bulge.
    assert!((extent[0] - 22.0).abs() < 1e-9, "{extent:?}");
    assert!((extent[1] - 10.0).abs() < 1e-9, "{extent:?}");
    assert!((extent[2] - 8.0).abs() < 1e-9, "{extent:?}");

    let body = driver.session().features()[0]
        .body
        .as_ref()
        .expect("built")
        .clone();
    let face_area = 22.0 * 8.0 + std::f64::consts::PI * 16.0;
    assert!(
        (cadio_kernel::mass::volume(&body) - face_area * 10.0).abs() < 1e-9,
        "{:?}",
        cadio_kernel::mass::volume(&body)
    );

    // The plane is part of the recipe, so the file rebuilds it rather than a snapshot.
    let path = scratch("slot-on-xz.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let text = std::fs::read_to_string(&path).expect("saved");
    assert!(text.contains("xz"), "{text}");

    // Reopening rebuilds the body on that plane rather than restoring a snapshot: the
    // same extents, the same exact volume, and every vertex still one unit deep in y.
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    let reopened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(reopened["ok"], json!(true), "{reopened}");
    let body = driver.session().features()[0]
        .body
        .as_ref()
        .expect("rebuilt")
        .clone();
    let mut deep = (f64::MAX, f64::MIN);
    for vertex in &body.vertices {
        deep.0 = deep.0.min(vertex.point.y);
        deep.1 = deep.1.max(vertex.point.y);
    }
    assert!(
        (deep.0 + 5.0).abs() < 1e-9 && (deep.1 - 5.0).abs() < 1e-9,
        "{deep:?}"
    );
    assert!(
        (cadio_kernel::mass::volume(&body) - face_area * 10.0).abs() < 1e-9,
        "the reopened body measures the same"
    );

    // A plane nobody has is refused in words.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.create_slot","params":{"length":10.0,"width":4.0,"height":2.0,"plane":"ab"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(refused.to_string().contains("not a plane"), "{refused}");
}

#[gpui_kit::test]
fn several_bodies_can_be_deleted_as_one_edit(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    for _ in 0..3 {
        answer(
            &mut driver,
            r#"{"id":"doc.create_body","params":{"width":10.0,"height":10.0,"below":2.0,"above":2.0}}"#,
        );
    }
    let undo_before = {
        let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
        observed["result"]["undo_depth"]
            .as_u64()
            .unwrap_or_default()
    };

    // Selecting two bodies makes the panel act on the pair, and deleting the pair is
    // one undo step - not two.
    let deleted = answer(
        &mut driver,
        r#"{"id":"doc.delete_features","params":{"ids":["f1","f3"]}}"#,
    );
    assert_eq!(deleted["ok"], json!(true), "{deleted}");
    assert_eq!(deleted["result"]["remaining"], json!(1), "{deleted}");

    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(
        observed["result"]["features"].as_array().map(|f| f.len()),
        Some(1)
    );
    let undo_after = observed["result"]["undo_depth"]
        .as_u64()
        .unwrap_or_default();
    assert_eq!(undo_after, undo_before + 1, "one edit, one undo step");

    // Undo brings both back together.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(
        observed["result"]["features"].as_array().map(|f| f.len()),
        Some(3)
    );

    // A name that is not in the document is refused, and nothing is removed.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.delete_features","params":{"ids":["f1","nope"]}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(refused.to_string().contains("no feature"), "{refused}");
}

#[gpui_kit::test]
fn a_document_remembers_how_its_window_was_arranged(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":10.0,"height":10.0,"below":2.0,"above":2.0}}"#,
    );
    driver.session_mut().set_layout(260.0, 340.0);

    let path = scratch("arranged.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let text = std::fs::read_to_string(&path).expect("saved");
    assert!(text.contains("! layout 260 340"), "{text}");

    // Another document does not inherit it: an arrangement belongs to its document.
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    assert_eq!(driver.session().layout(), None);

    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(driver.session().layout(), Some((260.0, 340.0)));

    // An unreadable layout is dropped rather than failing the document.
    let broken = scratch("broken-layout.cadio");
    let text = std::fs::read_to_string(&path)
        .expect("saved")
        .replace("! layout 260 340", "! layout wide narrow");
    std::fs::write(&broken, text).expect("written");
    // start from a clean document, so the open is not refused for unsaved work
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    let opened = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.open","params":{{"path":{}}}}}"#,
            json!(broken)
        ),
    );
    assert_eq!(opened["ok"], json!(true), "{opened}");
    assert_eq!(driver.session().layout(), None);
}

#[gpui_kit::test]
fn a_fillet_is_part_of_the_document_and_survives_an_edit(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );

    // The command puts a fillet on the body's vertical edges.
    let filleted = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(filleted["ok"], json!(true), "{filleted}");
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 10, "four flats, four fillets, two caps");
    let expected = 2000.0 - (4.0 - std::f64::consts::PI) * 4.0 * 10.0;
    assert!((cadio_kernel::mass::volume(&body) - expected).abs() < 1e-9);

    // A parameter edit keeps it: the fillet belongs to the feature.
    answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"height":20.0}}}"#,
    );
    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("rebuilt");
    assert_eq!(body.face_count(), 10, "the fillet survived the edit");

    // A radius the faces cannot hold is refused in words, and the body is untouched.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":40.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(refused.to_string().contains("too large"), "{refused}");
    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("still there");
    assert_eq!(body.face_count(), 10, "a refused fillet changes nothing");

    // And it is part of the saved program: reopen and the fillet is still there.
    let path = scratch("filleted.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let text = std::fs::read_to_string(&path).expect("saved");
    assert!(text.contains("doc.fillet"), "{text}");
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("rebuilt on open");
    assert_eq!(
        body.face_count(),
        10,
        "a reopened document keeps its fillet"
    );

    // Zero takes the fillet off.
    answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":0.0}}"#,
    );
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 6, "a plain box again");
}

#[gpui_kit::test]
fn a_fillet_is_a_record_the_document_keeps(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0}}"#,
    );
    let response = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(response["ok"], json!(true), "{response}");
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 10);
}

#[gpui_kit::test]
fn a_fillet_can_name_the_edges_it_rounds(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0}}"#,
    );
    let response = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","edges":[0],"radius":2.0}}"#,
    );
    assert_eq!(response["ok"], json!(true), "{response}");
    let feature = driver.session().features()[0].clone();
    // one edge rounded: four flats, one fillet, two caps
    assert_eq!(feature.face_count(), Some(7));
    assert_eq!(
        feature
            .fillet
            .as_ref()
            .and_then(|fillet| fillet.edges.clone()),
        Some(vec![0usize]),
        "the record said which edge, and the document kept it"
    );
}

#[gpui_kit::test]
fn two_bodies_combine_by_their_outlines_and_the_sources_are_kept(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _ = cx;
    let mut driver = Driver::new();

    // A 4 x 2 box and a bar cut into its right side, both ten deep on xy. Both are drawn
    // outlines: a `create_body` rectangle is centred on the origin, which would put the
    // bar outside it.
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[3.0,0.5],[5.0,0.5],[5.0,1.5],[3.0,1.5]],"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(driver.session().features().len(), 2);

    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");

    // The result is the box with a notch: area 7 swept ten deep.
    let features = driver.session().features().to_vec();
    assert_eq!(features.len(), 3);
    let made = features.last().expect("the combined body");
    let body = made.body.as_ref().expect("built");
    assert!((cadio_kernel::mass::volume(body) - 70.0).abs() < 1e-9);
    assert_eq!(made.face_count(), Some(10), "eight walls and two caps");

    // The sources are suppressed rather than deleted: the history keeps what was combined.
    assert!(features[0].suppressed, "the box is out of the way");
    assert!(features[1].suppressed, "the bar is out of the way");
    let visible = driver
        .session()
        .features()
        .iter()
        .filter(|feature| !feature.suppressed)
        .count();
    assert_eq!(visible, 1, "one body is left in the model");

    // Reading the saved records builds the same body: one surface, written by the window.
    let written = saved_records(&mut driver, "combined");
    let mut read = Driver::new();
    let ran = answer(
        &mut read,
        &format!(
            r#"{{"id":"doc.load_text","params":{{"text":{}}}}}"#,
            json!(written)
        ),
    );
    assert_eq!(ran["ok"], json!(true), "{ran}");
    let body = read
        .session()
        .features()
        .last()
        .expect("built")
        .body
        .clone();
    let body = body.expect("built");
    assert!(
        (cadio_kernel::mass::volume(&body) - 70.0).abs() < 1e-9,
        "the read records gave {:?} with {} faces",
        cadio_kernel::mass::volume(&body),
        body.face_count()
    );

    // A combination the closure cannot state is refused in words.
    let mut third = Driver::new();
    answer(
        &mut third,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut third,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"below":5.0,"above":5.0}}"#,
    );
    let refused = answer(
        &mut third,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"union"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(
        refused.to_string().contains("share part of their boundary"),
        "{refused}"
    );
}

#[gpui_kit::test]
fn a_body_can_be_written_out_as_stl(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );

    let target = std::env::temp_dir().join(format!("cadio-export-{}.stl", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    assert_eq!(written["result"]["triangles"], json!(12), "{written}");
    assert_eq!(written["result"]["id"], json!("f1"), "{written}");

    let text = std::fs::read_to_string(&target).expect("the file is there");
    assert!(text.starts_with("solid cadio mm"), "{}", &text[..30]);
    assert_eq!(text.matches("facet normal").count(), 12);
    assert!(text.trim_end().ends_with("endsolid cadio mm"));
    let _ = std::fs::remove_file(&target);

    // A body with a hole also exports now: an annulus is bridged and clipped, so the bore
    // is cut out of the file rather than filled in.
    let holed = answer(
        &mut driver,
        r#"{"id":"doc.cut_hole","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(holed["ok"], json!(true), "{holed}");
    let again = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(again["ok"], json!(true), "{again}");
    let text = std::fs::read_to_string(&target).expect("the file is there");
    let parsed = cadio_exchange::read_ascii(&text).expect("read back");
    assert!(
        cadio_kernel::is_closed(&parsed),
        "the holed body exports closed"
    );
    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn a_pocket_is_a_hole_in_the_outline_not_a_refusal(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    // A 10 x 10 plate, two deep, with a bar cut out of its middle: the cut leaves an
    // island, so the result is an outline with a hole.
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]],"below":1.0,"above":1.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[3.0,4.0],[7.0,4.0],[7.0,6.0],[3.0,6.0]],"below":1.0,"above":1.0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");

    let feature = driver.session().features().last().cloned().expect("a body");
    let body = feature.body.as_ref().expect("built");
    let holes = body
        .shells
        .first()
        .map(|shell| {
            shell
                .faces
                .iter()
                .filter(|face| face.loops.len() > 1)
                .count()
        })
        .unwrap_or_default();
    assert_eq!(
        holes,
        2,
        "both caps carry the hole; recipe {:?} loops {:?}",
        feature.recipe.as_ref().map(|recipe| recipe.params.clone()),
        body.shells.first().map(|shell| shell
            .faces
            .iter()
            .map(|face| face.loops.len())
            .collect::<Vec<_>>())
    );
    // 100 - 8 of area, two deep.
    assert!(
        (cadio_kernel::mass::volume(body) - 184.0).abs() < 1e-9,
        "{}",
        cadio_kernel::mass::volume(body)
    );

    // The recipe records the hole, so the document rebuilds into the same body.
    let recorded = feature
        .recipe
        .as_ref()
        .and_then(|recipe| recipe.params.get("holes"))
        .cloned()
        .expect("the hole is in the recipe");
    assert_eq!(recorded.as_array().map(Vec::len), Some(1));

    // And it exports: the annulus is bridged and clipped, so a pocket is now a file, not a
    // refusal.
    let target = std::env::temp_dir().join(format!("cadio-pocket-{}.stl", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    let text = std::fs::read_to_string(&target).expect("the file is there");
    let parsed = cadio_exchange::read_ascii(&text).expect("read back");
    assert!(
        cadio_kernel::is_closed(&parsed),
        "the pocket exports closed"
    );
    let exported = cadio_kernel::mesh_volume(&parsed);
    assert!(
        (exported - 184.0).abs() / 184.0 < 5e-3,
        "{exported} against the pocket's 184"
    );
    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn a_drawn_outline_refuses_what_makes_it_not_a_region(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let square = "[[0.0,0.0],[4.0,0.0],[4.0,4.0],[0.0,4.0]]";

    // A plane nobody has.
    let plane = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{square},"below":1.0,"above":1.0,"plane":"ab"}}}}"#
        ),
    );
    assert_eq!(plane["ok"], json!(false), "{plane}");
    assert!(
        plane.to_string().contains("not a plane to draw on"),
        "{plane}"
    );

    // A depth of nothing: a body with no thickness is not a body.
    let flat = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{square},"below":0.0,"above":1.0}}}}"#
        ),
    );
    assert_eq!(flat["ok"], json!(false), "{flat}");
    // The model's vocabulary refuses the value, in the words the window quotes.
    assert!(
        flat.to_string().contains("`below`") && flat.to_string().contains("between"),
        "{flat}"
    );

    // Two bodies that are not on the same plane cannot be combined, and the refusal says
    // which two and why.
    answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{square},"below":1.0,"above":1.0}}}}"#
        ),
    );
    answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{square},"below":1.0,"above":1.0,"plane":"xz"}}}}"#
        ),
    );
    let mixed = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"union"}}"#,
    );
    assert_eq!(mixed["ok"], json!(false), "{mixed}");
    let words = mixed.to_string();
    assert!(words.contains("`f1`") && words.contains("`f2`"), "{words}");
    assert!(words.contains("xy") && words.contains("xz"), "{words}");
}

#[gpui_kit::test]
fn a_combination_that_leaves_two_islands_makes_two_bodies(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    // A plate cut clean through: two islands, not one body with a hole.
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]],"below":1.0,"above":1.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[-1.0,4.0],[11.0,4.0],[11.0,6.0],[-1.0,6.0]],"below":1.0,"above":1.0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");

    let features = driver.session().features().to_vec();
    assert_eq!(features.len(), 4, "two sources and two islands");
    let islands: Vec<_> = features[2..].to_vec();
    assert_eq!(islands.len(), 2);
    for island in &islands {
        let body = island.body.as_ref().expect("built");
        // Each island is 10 x 4 of area, two deep.
        assert!(
            (cadio_kernel::mass::volume(body) - 80.0).abs() < 1e-9,
            "{}",
            cadio_kernel::mass::volume(body)
        );
        assert!(
            island
                .recipe
                .as_ref()
                .and_then(|recipe| recipe.params.get("holes"))
                .is_none(),
            "an island is not a hole"
        );
    }

    // Still one edit: one undo brings the two sources back and takes both islands away.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    let visible = driver
        .session()
        .features()
        .iter()
        .filter(|feature| !feature.suppressed)
        .count();
    assert_eq!(
        driver.session().features().len(),
        2,
        "one undo removes both islands"
    );
    assert_eq!(visible, 2, "both sources are back");
}

#[gpui_kit::test]
fn a_drawn_outline_has_a_size_the_panel_can_edit(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[20.0,0.0],[20.0,6.0],[6.0,6.0],[6.0,12.0],[0.0,12.0]],"below":5.0,"above":5.0}}"#,
    );
    let feature = driver.session().features()[0].clone();
    let recipe = feature.recipe.as_ref().expect("a recipe");
    // The size the points span is what the recipe records, so the rows start there.
    assert_eq!(recipe.params["width"], json!(20.0));
    assert_eq!(recipe.params["height"], json!(12.0));
    let before = cadio_kernel::mass::volume(feature.body.as_ref().expect("built"));

    // Editing the width row scales the outline across, and the volume with it.
    let edited = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":40.0}}}"#,
    );
    assert_eq!(edited["ok"], json!(true), "{edited}");
    let feature = driver.session().features()[0].clone();
    let body = feature.body.as_ref().expect("rebuilt");
    assert!(
        (cadio_kernel::mass::volume(body) - before * 2.0).abs() < 1e-6,
        "twice as wide is twice the volume: {} against {}",
        cadio_kernel::mass::volume(body),
        before * 2.0
    );
    let extent = cadio_model::Profile::polyline(&[
        cadio_model::Point2::new(0.0, 0.0),
        cadio_model::Point2::new(40.0, 0.0),
        cadio_model::Point2::new(40.0, 12.0),
    ])
    .expect("a triangle");
    let _ = extent;
}

#[gpui_kit::test]
fn a_boolean_result_is_filletable_on_the_edges_a_whole_body_rounds(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[3.0,0.5],[5.0,0.5],[5.0,1.5],[3.0,1.5]],"below":5.0,"above":5.0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");
    let notched = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.clone())
        .expect("the notched body");

    // The notch's two corners are the ones a whole-body fillet leaves out: everything in
    // the edge list that is not in the convex list is concave by construction.
    let every = cadio_kernel::fillet::vertical_edges(&notched);
    let convex = cadio_kernel::fillet::convex_vertical_edges(&notched);
    assert_eq!(convex.len(), 6, "six convex corners");
    let concave = every
        .iter()
        .position(|id| !convex.contains(id))
        .expect("the notch has a concave corner");
    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.fillet","params":{{"id":"f3","radius":0.2,"edges":[{concave}]}}}}"#
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(
        refused.to_string().contains("concave"),
        "a concave corner is refused in words: {refused}"
    );

    // A whole-body fillet rounds the convex edges and leaves the notch sharp: five convex
    // corners at r = 0.2, on a plate 7 of area ten deep.
    let filleted = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f3","radius":0.2}}"#,
    );
    assert_eq!(filleted["ok"], json!(true), "{filleted}");
    let body = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.clone())
        .expect("built");
    let corner = 0.2 * 0.2 * (1.0 - std::f64::consts::FRAC_PI_4) * 10.0;
    let expected = 70.0 - 6.0 * corner;
    assert!(
        (cadio_kernel::mass::volume(&body) - expected).abs() < 1e-9,
        "{} against {expected}",
        cadio_kernel::mass::volume(&body)
    );
}

#[gpui_kit::test]
fn a_resized_outline_is_combined_at_the_size_it_shows(cx: &mut gpui_kit::TestAppContext) {
    // The size rows and a boolean have to read the outline the same way: a body whose
    // width row says 8 is eight wide, and a subtraction on it must work in those eight
    // units rather than the four the points were drawn at. Both go through one
    // `profile_from_recipe`; this test is what keeps them there.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"width":8.0,"below":5.0,"above":5.0}}"#,
    );
    let plate = driver.session().features()[0].body.clone().expect("built");
    assert!(
        (cadio_kernel::mass::volume(&plate) - 160.0).abs() < 1e-9,
        "eight wide, two tall, ten deep: {}",
        cadio_kernel::mass::volume(&plate)
    );

    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[3.0,0.5],[5.0,0.5],[5.0,1.5],[3.0,1.5]],"below":5.0,"above":5.0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");
    let body = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.clone())
        .expect("built");
    // 8 x 2 of plate less 2 x 1 of bar, ten deep: 140. The unscaled answer would be 70.
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        (volume - 140.0).abs() < 1e-9,
        "the boolean works on the size the body shows: {volume}"
    );
    assert!(
        (volume - 70.0).abs() > 1.0,
        "and not on the size the points were drawn at"
    );

    // The same after a row edit: widen the result to 16 and the body follows its rows.
    let widened = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f3","params":{"width":16.0}}}"#,
    );
    assert_eq!(widened["ok"], json!(true), "{widened}");
    let body = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.clone())
        .expect("built");
    let volume = cadio_kernel::mass::volume(&body);
    assert!((volume - 280.0).abs() < 1e-9, "16 x 2 less 2 x 1: {volume}");
}

#[gpui_kit::test]
fn the_open_document_is_compared_with_a_saved_one_by_identity(cx: &mut gpui_kit::TestAppContext) {
    // The identity half of version review: save a version, change one number, and read
    // back which record changed, in which parameter, from what to what.
    let _ = cx;
    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":40.0,"height":20.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");
    let target = std::env::temp_dir().join(format!("cadio-compare-{}.cadio", std::process::id()));
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");

    let unchanged = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(unchanged["ok"], json!(true), "{unchanged}");
    assert_eq!(unchanged["result"]["unchanged"], json!(true), "{unchanged}");
    assert_eq!(unchanged["result"]["changed"], json!([]), "{unchanged}");

    let edited = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":50.0}}}"#,
    );
    assert_eq!(edited["ok"], json!(true), "{edited}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(compared["ok"], json!(true), "{compared}");
    assert_eq!(compared["result"]["unchanged"], json!(false), "{compared}");
    let changed = compared["result"]["changed"]
        .as_array()
        .expect("a list of changes");
    assert_eq!(changed.len(), 1, "{compared}");
    assert_eq!(changed[0]["id"], json!("f1"), "{compared}");
    assert_eq!(changed[0]["parameter"], json!("width"), "{compared}");
    assert_eq!(changed[0]["before"], json!(40.0), "{compared}");
    assert_eq!(changed[0]["after"], json!(50.0), "{compared}");

    // The geometric half answers by sampling where the outline boolean cannot difference the
    // pair: these two rectangles are centred on the same place, so their top and bottom edges lie
    // on the same lines, and the comparison reports the grid it sampled at and the error a second
    // grid put on it rather than a number with no stated worth.
    let volumes = compared["result"]["volumes"]
        .as_array()
        .expect("a volume list");
    assert_eq!(volumes.len(), 1, "{compared}");
    assert!(volumes[0]["refusal"].is_null(), "{compared}");
    assert!(
        volumes[0]["resolution"].as_f64().unwrap_or_default() > 0.0,
        "the pair shares an edge, so it is sampled and states its resolution: {compared}"
    );
    assert!(
        volumes[0]["uncertainty"].as_f64().unwrap_or_default() >= 0.0,
        "and what a second grid put the number's worth at: {compared}"
    );
    assert!(
        volumes[0]["added"].as_f64().unwrap_or_default() > 0.0,
        "the open version is wider: {compared}"
    );

    // A feature the saved version has never seen is reported as added, not as a change.
    let second = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":10.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(second["ok"], json!(true), "{second}");
    let grown = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(grown["ok"], json!(true), "{grown}");
    assert_eq!(grown["result"]["added"], json!(["f2"]), "{grown}");
    assert_eq!(grown["result"]["unchanged"], json!(false), "{grown}");

    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn comparing_documents_in_different_units_is_refused_not_converted(
    cx: &mut gpui_kit::TestAppContext,
) {
    // 25 mm and 25 in are the same digits and different parts. A comparison that converted
    // silently would produce a number nothing else in the document agrees with.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":40.0,"height":20.0,"below":5.0,"above":5.0}}"#,
    );
    let target = std::env::temp_dir().join(format!("cadio-units-{}.cadio", std::process::id()));
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");

    let fresh = answer(
        &mut driver,
        r#"{"id":"doc.new","params":{"unit":"in","discard":true}}"#,
    );
    assert_eq!(fresh["ok"], json!(true), "{fresh}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(compared["ok"], json!(false), "{compared}");
    let message = compared["error"]["message"]
        .as_str()
        .expect("a refusal in words");
    assert!(message.contains("mm"), "{message}");
    assert!(message.contains("in"), "{message}");
    assert!(message.contains("not"), "{message}");

    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn a_part_placed_three_times_is_one_bill_line(cx: &mut gpui_kit::TestAppContext) {
    // The bill of materials is read from the structure: three occurrences of one part are
    // one line with a quantity of three, not three lines a person has to add up.
    let _ = cx;
    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");

    for (index, x) in [40.0, 80.0, 120.0].into_iter().enumerate() {
        let placed = answer(
            &mut driver,
            &format!(
                r#"{{"id":"doc.occurrence","params":{{"definition":"f1","x":{x},"quantity":1}}}}"#
            ),
        );
        assert_eq!(placed["ok"], json!(true), "occurrence {index}: {placed}");
        // The occurrence shows the part, so it carries the part's volume.
        let volume = placed["result"]["volume"].as_f64().expect("a volume");
        assert!((volume - 2000.0).abs() < 1e-9, "{placed}");
    }

    let bill = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    assert_eq!(bill["ok"], json!(true), "{bill}");
    let rows = bill["result"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "three places, one part, one line: {bill}");
    assert_eq!(rows[0]["definition"], json!("f1"), "{bill}");
    assert_eq!(rows[0]["quantity"], json!(3), "{bill}");
    assert_eq!(rows[0]["unit"], json!("mm"), "{bill}");
    let volume = rows[0]["volume"].as_f64().expect("a total");
    assert!((volume - 6000.0).abs() < 1e-9, "three of 2000: {volume}");
}

#[gpui_kit::test]
fn editing_the_part_changes_the_bill_without_touching_the_bill(cx: &mut gpui_kit::TestAppContext) {
    // The rung's real test: a bill of materials computed from the structure changes when
    // the part changes, and nothing in the bill was edited.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let placed = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","x":40.0,"quantity":3}}"#,
    );
    assert_eq!(placed["ok"], json!(true), "{placed}");
    let before = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    let volume = before["result"][0]["volume"].as_f64().expect("a total");
    assert!((volume - 6000.0).abs() < 1e-9, "{before}");

    // Doubling the part's width doubles what the document holds.
    let edited = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":40.0}}}"#,
    );
    assert_eq!(edited["ok"], json!(true), "{edited}");

    let after = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    let volume = after["result"][0]["volume"].as_f64().expect("a total");
    assert!(
        (volume - 12000.0).abs() < 1e-9,
        "three of 4000, with no bill edited: {after}"
    );
    assert_eq!(after["result"][0]["quantity"], json!(3), "{after}");
}

#[gpui_kit::test]
fn an_occurrence_refuses_what_it_cannot_state(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );

    let zero = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":0}}"#,
    );
    assert_eq!(zero["ok"], json!(false), "{zero}");
    assert!(
        zero["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("quantity"),
        "{zero}"
    );

    let unknown = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f9","quantity":1}}"#,
    );
    assert_eq!(unknown["ok"], json!(false), "{unknown}");
    assert!(
        unknown["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("no definition"),
        "{unknown}"
    );

    let inches = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":1,"unit":"in"}}"#,
    );
    assert_eq!(inches["ok"], json!(false), "{inches}");
    let message = inches["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("in"), "{inches}");
    assert!(message.contains("mm"), "{inches}");

    let placed = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","x":40.0,"quantity":1}}"#,
    );
    assert_eq!(placed["ok"], json!(true), "{placed}");
    let removal = answer(
        &mut driver,
        r#"{"id":"doc.delete_features","params":{"ids":["f1"]}}"#,
    );
    assert_eq!(removal["ok"], json!(false), "{removal}");
    assert!(
        removal["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("used by occurrence"),
        "{removal}"
    );
}

#[gpui_kit::test]
fn a_volume_the_kernel_cannot_difference_is_refused_in_words(cx: &mut gpui_kit::TestAppContext) {
    // A zero that means "I do not know" is the one number a reviewer must never be handed.
    let _ = cx;
    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":5.0,"height":10.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");
    let target = std::env::temp_dir().join(format!("cadio-cyl-{}.cadio", std::process::id()));
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");
    let edited = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"radius":6.0}}}"#,
    );
    assert_eq!(edited["ok"], json!(true), "{edited}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(compared["ok"], json!(true), "{compared}");
    let volumes = compared["result"]["volumes"].as_array().expect("a list");
    assert_eq!(volumes.len(), 1, "{compared}");
    // A cylinder is not a prism, so the outline boolean refuses it; the comparison samples the
    // pair instead, and says what resolution and what uncertainty the number is worth.
    assert!(volumes[0]["refusal"].is_null(), "{compared}");
    assert!(
        volumes[0]["resolution"].as_f64().unwrap_or_default() > 0.0,
        "a sampled answer states its resolution: {compared}"
    );
    assert!(
        volumes[0]["uncertainty"].as_f64().unwrap_or_default() > 0.0,
        "and the error a second grid measured: {compared}"
    );
    assert!(
        volumes[0]["added"].as_f64().unwrap_or_default() > 0.0,
        "the radius grew, so material was added: {compared}"
    );

    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn a_version_that_grew_reports_the_material_it_gained(cx: &mut gpui_kit::TestAppContext) {
    // A diamond scaled about its own centre shares no boundary with its previous version, so
    // the outline boolean answers and the comparison reports the added volume exactly. The
    // rectangles above cannot: their edges lie on the same lines. Both readings are honest,
    // and which one a person gets is decided by the geometry, not by a fallback.
    let _ = cx;
    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,10.0],[10.0,0.0],[20.0,10.0],[10.0,20.0]],"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");
    // A diamond with 20 mm diagonals is 200 mm², ten deep: 2000 mm³.
    let volume = built["result"]["volume"].as_f64().expect("a volume");
    assert!((volume - 2000.0).abs() < 1e-9, "{built}");

    let target = std::env::temp_dir().join(format!("cadio-grown-{}.cadio", std::process::id()));
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");

    // 1.5× in both directions: area 450 against 200, so 250 mm² × 10 mm = 2500 mm³ gained.
    let scaled = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":30.0,"height":30.0}}}"#,
    );
    assert_eq!(scaled["ok"], json!(true), "{scaled}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(compared["ok"], json!(true), "{compared}");
    let volumes = compared["result"]["volumes"].as_array().expect("a list");
    assert_eq!(volumes.len(), 1, "{compared}");
    assert_eq!(volumes[0]["refusal"], json!(null), "{compared}");
    let added = volumes[0]["added"].as_f64().expect("added");
    let removed = volumes[0]["removed"].as_f64().expect("removed");
    assert!((added - 2500.0).abs() < 1e-9, "added {added}");
    assert!(removed.abs() < 1e-9, "removed {removed}");
    assert_eq!(volumes[0]["unit"], json!("mm"), "{compared}");

    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn a_body_leaves_the_application_as_step_and_comes_back_exact(cx: &mut gpui_kit::TestAppContext) {
    // The export is only worth having if the file states the same solid: the test reads the
    // file back through the same reader a person would and compares the measurements.
    let _ = cx;
    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");
    let source = cadio_kernel::mass::volume(
        driver.session().features()[0]
            .body
            .as_ref()
            .expect("a body")
            .as_ref(),
    );

    let target = std::env::temp_dir().join(format!("cadio-step-{}.step", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    assert_eq!(written["result"]["faces"], json!(6), "{written}");
    assert_eq!(written["result"]["id"], json!("f1"), "{written}");

    let (back, unit) = cadio_exchange::read_step(&target).expect("the file reads back");
    assert_eq!(unit, cadio_model::Unit::Millimetre);
    let volume = cadio_kernel::mass::volume(&back);
    assert!(
        (volume - source).abs() < 1e-9,
        "the file states 2000 mm3: {volume} against {source}"
    );
    assert!(
        cadio_kernel::validate::validate(&back).is_ok(),
        "a closed solid"
    );
    let _ = std::fs::remove_file(&target);

    // Without a path and without a saved document there is nowhere honest to write.
    let nowhere = answer(&mut driver, r#"{"id":"doc.export_step","params":{}}"#);
    assert_eq!(nowhere["ok"], json!(false), "{nowhere}");
    assert!(
        nowhere["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("save the document first"),
        "{nowhere}"
    );
}

#[gpui_kit::test]
fn a_body_leaves_as_binary_stl_with_the_same_triangles(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");

    let target = std::env::temp_dir().join(format!("cadio-bin-{}.stl", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{},"binary":true}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    assert_eq!(written["result"]["format"], json!("binary"), "{written}");
    assert_eq!(written["result"]["triangles"], json!(12), "{written}");

    let (triangles, unit) = cadio_exchange::read_binary(&target).expect("the file reads back");
    assert_eq!(unit, "mm");
    assert_eq!(triangles.len(), 12);
    assert!(cadio_kernel::is_closed(&triangles), "a closed surface");
    let mesh = cadio_kernel::mesh_volume(&triangles);
    assert!((mesh - 2000.0).abs() < 1e-3, "the box's volume: {mesh}");
    let _ = std::fs::remove_file(&target);

    // The ASCII form is still what an unasked export writes.
    let ascii = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(ascii["ok"], json!(true), "{ascii}");
    assert_eq!(ascii["result"]["format"], json!("ascii"), "{ascii}");
    let text = std::fs::read_to_string(&target).expect("the file is there");
    assert!(text.starts_with("solid cadio mm"), "{}", &text[..20]);
    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn a_cylinder_is_cut_out_of_a_plate_through_the_command_surface(cx: &mut gpui_kit::TestAppContext) {
    // The general removal is reachable, and its refusals are the kernel's own words.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let tool = answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":2.0,"height":20.0}}"#,
    );
    assert_eq!(tool["ok"], json!(true), "{tool}");

    let cut = answer(
        &mut driver,
        r#"{"id":"doc.cut","params":{"target":"f1","tool":"f2"}}"#,
    );
    assert_eq!(cut["ok"], json!(true), "{cut}");
    assert_eq!(cut["result"]["faces"], json!(7), "{cut}");
    let expected = 2000.0 - std::f64::consts::PI * 4.0 * 10.0;
    let volume = cut["result"]["volume"].as_f64().expect("a volume");
    assert!(
        (volume - expected).abs() < 1e-9,
        "the plate less the bore: {volume} against {expected}"
    );

    // Both sources are still there, suppressed, and one undo puts the model back.
    let sources: Vec<bool> = driver
        .session()
        .features()
        .iter()
        .take(2)
        .map(|feature| feature.suppressed)
        .collect();
    assert_eq!(sources, vec![true, true], "the sources are suppressed");
    let undone = answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    assert_eq!(undone["ok"], json!(true), "{undone}");
    let alive: Vec<bool> = driver
        .session()
        .features()
        .iter()
        .take(2)
        .map(|feature| feature.suppressed)
        .collect();
    assert_eq!(alive, vec![false, false], "one undo restores both");
}

#[gpui_kit::test]
fn a_cut_refuses_a_tool_that_is_not_a_cylinder_in_the_kernels_words(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":4.0,"height":4.0,"below":5.0,"above":5.0}}"#,
    );

    let refused = answer(
        &mut driver,
        r#"{"id":"doc.cut","params":{"target":"f1","tool":"f2"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert_eq!(
        message,
        "unsupported capability `boolean removal`: the tool must be a cylinder: one \
         cylindrical wall and two planar ends"
    );
}

#[gpui_kit::test]
fn a_body_written_as_step_can_be_read_back_into_the_document(cx: &mut gpui_kit::TestAppContext) {
    // The other half of A1: the same reader a person's file goes through, reached from a
    // command, and the body it produces is the one that was written.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let target = std::env::temp_dir().join(format!("cadio-import-{}.step", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");

    let imported = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(imported["ok"], json!(true), "{imported}");
    assert_eq!(imported["result"]["faces"], json!(6), "{imported}");
    let volume = imported["result"]["volume"].as_f64().expect("a volume");
    assert!((volume - 2000.0).abs() < 1e-9, "the same box: {volume}");

    // The body is re-read from its file, so a file that has gone says so by path.
    let _ = std::fs::remove_file(&target);
    let missing = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(missing["ok"], json!(false), "{missing}");
    let message = missing["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("cadio-import-"), "{message}");
}

#[gpui_kit::test]
fn an_imported_file_with_a_surface_outside_the_subset_is_refused_by_name(
    cx: &mut gpui_kit::TestAppContext,
) {
    // A hyperbola is outside the subset. (A B-spline surface, a torus, and a parabola were
    // earlier examples here until later waves taught the reader to read them.)
    let _ = cx;
    let mut driver = Driver::new();
    let target = std::env::temp_dir().join(format!("cadio-hyperbola-{}.step", std::process::id()));
    let text = "ISO-10303-21;\nHEADER;\n\
        FILE_DESCRIPTION(('a file with one entity this subset cannot read'),'2;1');\n\
        FILE_NAME('x','',(''),(''),'','','');\n\
        FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
        #1=HYPERBOLA('',#2,1.0,2.0);\n\
        ENDSEC;\nEND-ISO-10303-21;\n";
    std::fs::write(&target, text).expect("the file is written");

    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("HYPERBOLA"),
        "the entity is named: {message}"
    );
    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn importing_a_file_from_another_unit_is_refused_rather_than_converted(
    cx: &mut gpui_kit::TestAppContext,
) {
    // 20 mm and 20 cm are the same digits and different parts. The reader has no conversion,
    // so it says which unit the file is in rather than guessing.
    let _ = cx;
    let mut centimetres = Driver::new();
    answer(
        &mut centimetres,
        r#"{"id":"doc.new","params":{"unit":"cm","discard":true}}"#,
    );
    answer(
        &mut centimetres,
        r#"{"id":"doc.create_body","params":{"width":2.0,"height":1.0,"below":0.5,"above":0.5}}"#,
    );
    let target = std::env::temp_dir().join(format!("cadio-cm-{}.step", std::process::id()));
    let written = answer(
        &mut centimetres,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");

    let mut millimetres = Driver::new();
    let refused = answer(
        &mut millimetres,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("cm"), "{message}");
    assert!(message.contains("mm"), "{message}");
    let _ = std::fs::remove_file(&target);
}

#[gpui_kit::test]
fn an_assembly_of_assemblies_is_one_line_of_parts(cx: &mut gpui_kit::TestAppContext) {
    // Two sub-assemblies of three parts each are six parts, on the line for the part: the
    // bill resolves the chain rather than reporting the sub-assemblies as if they were parts.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let inner = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","x":40.0,"quantity":3}}"#,
    );
    assert_eq!(inner["ok"], json!(true), "{inner}");
    let outer = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f2","x":80.0,"quantity":2}}"#,
    );
    assert_eq!(outer["ok"], json!(true), "{outer}");
    // An assembly occurrence is a grouping, not geometry of its own.
    assert_eq!(outer["result"]["faces"], json!(null), "{outer}");

    let bill = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    assert_eq!(bill["ok"], json!(true), "{bill}");
    let rows = bill["result"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "one part, six of it: {bill}");
    assert_eq!(rows[0]["definition"], json!("f1"), "{bill}");
    assert_eq!(rows[0]["quantity"], json!(6), "{bill}");
    let volume = rows[0]["volume"].as_f64().expect("a total");
    assert!((volume - 12000.0).abs() < 1e-9, "six of 2000: {volume}");

    // Rebinding the inner assembly to five parts each makes ten.
    let rebound = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f2","params":{"quantity":5}}}"#,
    );
    assert_eq!(rebound["ok"], json!(true), "{rebound}");
    let bill = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    assert_eq!(bill["result"][0]["quantity"], json!(10), "{bill}");
}

#[gpui_kit::test]
fn an_occurrence_chain_that_returns_to_itself_is_refused(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":1}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f2","quantity":1}}"#,
    );

    // f3 shows f2, so making f2 show f3 closes the loop.
    let cyclic = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f2","params":{"definition":"f3"}}}"#,
    );
    assert_eq!(cyclic["ok"], json!(false), "{cyclic}");
    let message = cyclic["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("cycle") || message.contains("itself"),
        "{message}"
    );

    // And an occurrence still refuses to be edited as if it were a part.
    let shaped = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f2","params":{"width":5.0}}}"#,
    );
    assert_eq!(shaped["ok"], json!(false), "{shaped}");
    assert!(
        shaped["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("occurrence"),
        "{shaped}"
    );
}

#[gpui_kit::test]
fn two_bodies_of_planar_faces_are_combined_from_a_command(cx: &mut gpui_kit::TestAppContext) {
    // Reachable, not only callable from a kernel test: the union and the intersection of two
    // boxes meet at a 5 × 5 × 6 corner and the volumes are exact.
    let _ = cx;
    let build = |driver: &mut Driver| {
        answer(
            driver,
            r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]],"below":5.0,"above":5.0}}"#,
        );
        answer(
            driver,
            r#"{"id":"doc.create_profile","params":{"points":[[5.0,5.0],[15.0,5.0],[15.0,15.0],[5.0,15.0]],"below":1.0,"above":9.0}}"#,
        );
    };

    let mut union = Driver::new();
    build(&mut union);
    let combined = answer(
        &mut union,
        r#"{"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"union"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");
    let volume = combined["result"]["volume"].as_f64().expect("a volume");
    assert!(
        (volume - 1850.0).abs() <= 1e-9,
        "two 1000 boxes less a 150 corner: {volume}"
    );

    let mut intersection = Driver::new();
    build(&mut intersection);
    let overlap = answer(
        &mut intersection,
        r#"{"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"intersection"}}"#,
    );
    assert_eq!(overlap["ok"], json!(true), "{overlap}");
    let volume = overlap["result"]["volume"].as_f64().expect("a volume");
    assert!((volume - 150.0).abs() <= 1e-9, "the corner: {volume}");

    // The sources are suppressed rather than deleted, and one undo brings them back.
    let undone = answer(&mut intersection, r#"{"id":"doc.undo","params":{}}"#);
    assert_eq!(undone["ok"], json!(true), "{undone}");
    let alive: Vec<bool> = intersection
        .session()
        .features()
        .iter()
        .take(2)
        .map(|feature| feature.suppressed)
        .collect();
    assert_eq!(alive, vec![false, false], "one undo restores both");
}

#[gpui_kit::test]
fn combining_two_bodies_names_the_missing_one(cx: &mut gpui_kit::TestAppContext) {
    // With one body named and the other missing, the refusal says which half is missing rather
    // than picking a body the caller did not mean.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[5.0,5.0],[15.0,5.0],[15.0,15.0],[5.0,15.0]],"below":1.0,"above":9.0}}"#,
    );

    let only_one = answer(
        &mut driver,
        r#"{"id":"doc.combine","params":{"a":"f1","operation":"union"}}"#,
    );
    assert_eq!(only_one["ok"], json!(false), "{only_one}");
    assert!(
        only_one["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("second"),
        "{only_one}"
    );

    let combined = answer(
        &mut driver,
        r#"{"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"union"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");
    let volume = combined["result"]["volume"].as_f64().expect("a volume");
    assert!((volume - 1850.0).abs() <= 1e-9, "the two boxes: {volume}");
}

#[gpui_kit::test]
fn the_documented_refusals_are_the_ones_the_surfaces_print(cx: &mut gpui_kit::TestAppContext) {
    // The architecture note says a test breaks if the quoted refusals drift. This is that test:
    // every sentence in the note's block is produced here by the code that owns it.
    let _ = cx;
    let note = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/architecture.md"
    ))
    .expect("the architecture note is in the tree");

    // The cut's sentence, from the command surface.
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":4.0,"height":4.0,"below":5.0,"above":5.0}}"#,
    );
    let cut = answer(
        &mut driver,
        r#"{"id":"doc.cut","params":{"target":"f1","tool":"f2"}}"#,
    );
    let cut_message = cut["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&cut_message),
        "the note quotes the cut: {cut_message}"
    );

    // The occurrence's sentence, which is the model's own error.
    let occurrence = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":0}}"#,
    );
    let occurrence_message = occurrence["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&occurrence_message),
        "the note quotes the occurrence: {occurrence_message}"
    );

    // The intersection's sentence, from the kernel.
    let oblique = cadio_model::SurfaceDef::cylinder(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(1.0, 0.0, 1.0),
        1.0,
    );
    let upright = cadio_model::SurfaceDef::cylinder(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
        2.0,
    );
    let refusal = cadio_kernel::intersect::surface_intersection(&upright, &oblique, 1e-9)
        .expect_err("oblique axes are outside the closure");
    assert!(
        note.contains(refusal.words()),
        "the note quotes the intersection: {}",
        refusal.words()
    );

    // The cycle's sentence, from a rebinding that would close the loop.
    let mut cycle = Driver::new();
    answer(
        &mut cycle,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut cycle,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":1}}"#,
    );
    answer(
        &mut cycle,
        r#"{"id":"doc.occurrence","params":{"definition":"f2","quantity":1}}"#,
    );
    let cyclic = answer(
        &mut cycle,
        r#"{"id":"doc.set_params","params":{"id":"f2","params":{"definition":"f3"}}}"#,
    );
    let cycle_message = cyclic["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&cycle_message),
        "the note quotes the cycle: {cycle_message}"
    );

    // The arc's three sentences: no circle through three points on a line, an arc that
    // names a point the outline does not have, and an uneven stretch of an outline whose
    // segment is an arc.
    let collinear = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":0,"through":[10,0]}],
            "below":5.0,"above":5.0}}"#,
    );
    let collinear_message = collinear["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&collinear_message),
        "the note quotes the collinear arc: {collinear_message}"
    );

    let missing = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":7,"through":[10,20]}],
            "below":5.0,"above":5.0}}"#,
    );
    let missing_message = missing["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&missing_message),
        "the note quotes the missing arc point: {missing_message}"
    );

    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    let stretched = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f3","params":{"height":2.0}}}"#,
    );
    let stretched_message = stretched["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&stretched_message),
        "the note quotes the uneven stretch: {stretched_message}"
    );

    // The dimension's three sentences, from a drawn outline.
    let mut sized = Driver::new();
    answer(
        &mut sized,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":5.0,"above":5.0}}"#,
    );
    let wrong_kind = answer(
        &mut sized,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"radius","value":3.0}}"#,
    );
    let wrong_kind_message = wrong_kind["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&wrong_kind_message),
        "the note quotes the wrong kind: {wrong_kind_message}"
    );

    answer(
        &mut sized,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":30.0}}"#,
    );
    let twice = answer(
        &mut sized,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":40.0}}"#,
    );
    let twice_message = twice["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&twice_message),
        "the note quotes the second dimension: {twice_message}"
    );

    // A driver of its own, so the arc's outline is `f1` and the quoted sentence is the one
    // the note carries.
    let mut bowed = Driver::new();
    answer(
        &mut bowed,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    let length_on_arc = answer(
        &mut bowed,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"length","value":2.0}}"#,
    );
    let length_on_arc_message = length_on_arc["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&length_on_arc_message),
        "the note quotes the length on an arc: {length_on_arc_message}"
    );

    // The radius sentence: an arc that is not a half turn cannot be pulled by its radius.
    let mut shallow = Driver::new();
    answer(
        &mut shallow,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[4,0],[4,2],[0,2]],
            "arcs":[{"after":2,"through":[3.2,2.8]}],
            "below":5.0,"above":5.0}}"#,
    );
    let not_half = answer(
        &mut shallow,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":5.0}}"#,
    );
    let not_half_message = not_half["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&not_half_message),
        "the note quotes the radius on a shallow arc: {not_half_message}"
    );

    // The blend's sentences, from a drawn prism.
    let mut prism = Driver::new();
    answer(
        &mut prism,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":5.0,"above":5.0}}"#,
    );
    // A prism taller than it is wide, so the radius passes the height rule and fails the one
    // about the edge beside it.
    answer(
        &mut prism,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":20.0,"above":20.0}}"#,
    );
    let long = answer(
        &mut prism,
        r#"{"id":"doc.fillet_top","params":{"id":"f2","segment":0,"radius":15.0}}"#,
    );
    let long_message = long["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&long_message),
        "the note quotes the radius that is too long: {long_message}"
    );

    // The cross-unit sentence, from a real file written in centimetres.
    let centimetres = std::env::temp_dir().join(format!("cadio-cm-{}.step", std::process::id()));
    let body = cadio_kernel::extrude(
        &cadio_model::Profile::rectangle(2.0, 1.0),
        cadio_kernel::capability::Limit::offset(0.5),
        cadio_kernel::capability::Limit::offset(0.5),
        cadio_model::Tolerance::default(),
    )
    .expect("a body in centimetres");
    cadio_exchange::write_step(&centimetres, &body, cadio_model::Unit::Centimetre)
        .expect("written in centimetres");
    let crossed = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(centimetres.to_string_lossy())
        ),
    );
    let crossed_message = crossed["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    let tail = "importing across units needs a conversion this reader does not have";
    assert!(crossed_message.contains(tail), "{crossed_message}");
    assert!(note.contains(tail), "the note quotes the unit sentence");
    let _ = std::fs::remove_file(&centimetres);

    // The STEP reader's sentence, from a file that states a hyperbola.
    let path = std::env::temp_dir().join(format!("cadio-hyperbola-{}.step", std::process::id()));
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=HYPERBOLA('',#2,1.0,2.0);\nENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("a file");
    let step = cadio_exchange::read_step(&path).expect_err("a hyperbola is outside the subset");
    assert!(
        note.contains(&step.to_string()),
        "the note quotes the STEP reader: {step}"
    );
    let _ = std::fs::remove_file(&path);
}

#[gpui_kit::test]
fn a_reopened_document_re_reads_its_imported_file_and_refuses_a_missing_one(
    cx: &mut gpui_kit::TestAppContext,
) {
    // The recipe records the path, so replay re-reads it: delete the file and reopening the
    // document refuses, naming the path. Without the rebuild branch this test cannot pass.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let step = std::env::temp_dir().join(format!("cadio-replay-{}.step", std::process::id()));
    let document = std::env::temp_dir().join(format!("cadio-replay-{}.cadio", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(step.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    let imported = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(step.to_string_lossy())
        ),
    );
    assert_eq!(imported["ok"], json!(true), "{imported}");
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(document.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");

    // Reopening while the file is there works.
    let reopened = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.open","params":{{"path":{}}}}}"#,
            json!(document.to_string_lossy())
        ),
    );
    assert_eq!(reopened["ok"], json!(true), "{reopened}");
    assert_eq!(reopened["result"]["records"], json!(3), "{reopened}");

    // With the file gone, the same reopen refuses and names it.
    let _ = std::fs::remove_file(&step);
    let missing = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.open","params":{{"path":{}}}}}"#,
            json!(document.to_string_lossy())
        ),
    );
    assert_eq!(missing["ok"], json!(false), "{missing}");
    assert!(
        missing["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("cadio-replay-"),
        "{missing}"
    );
    let _ = std::fs::remove_file(&document);
}

#[gpui_kit::test]
fn an_imported_body_is_rebuilt_from_its_file_when_a_boolean_reads_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    // A boolean reads its inputs through `build`, which is the path `doc.import_step`'s branch
    // lives on: with the file gone the boolean refuses and names it, so the branch is gated and
    // not only exercised by a fresh import.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let step = std::env::temp_dir().join(format!("cadio-build-{}.step", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(step.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    let imported = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(step.to_string_lossy())
        ),
    );
    assert_eq!(imported["ok"], json!(true), "{imported}");
    answer(
        &mut driver,
        // Offset in y so no face lies in the imported box's planes.
        r#"{"id":"doc.create_profile","params":{"points":[[5.0,4.0],[15.0,4.0],[15.0,14.0],[5.0,14.0]],"below":1.0,"above":9.0}}"#,
    );

    // The union reads the imported body through `build` while the file is there.
    let union = answer(
        &mut driver,
        r#"{"id":"doc.combine","params":{"a":"f2","b":"f3","operation":"union"}}"#,
    );
    assert_eq!(union["ok"], json!(true), "{union}");

    // Undo, remove the file, and ask again: the rebuild refuses with the path.
    let undone = answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    assert_eq!(undone["ok"], json!(true), "{undone}");
    let _ = std::fs::remove_file(&step);
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.combine","params":{"a":"f2","b":"f3","operation":"union"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("cadio-build-"),
        "{refused}"
    );
}

#[gpui_kit::test]
fn a_drawn_outline_can_bulge_into_an_arc(cx: &mut gpui_kit::TestAppContext) {
    // A 20 x 10 rectangle whose top edge is a semicircle of radius 10: the body is the
    // rectangle plus half a disc, ten deep. Every number here is a closed form, so the arc
    // is checked by mass properties rather than by looking like a curve.
    let _ = cx;
    let mut driver = Driver::new();
    let made = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":2,"through":[10,20]}],
            "below":5.0,"above":5.0}}"#,
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let body = driver.session().features()[0].body.clone().expect("built");

    let area = 200.0 + std::f64::consts::PI * 100.0 * 0.5;
    let perimeter = 20.0 + 10.0 + 10.0 + std::f64::consts::PI * 10.0;
    let volume = area * 10.0;
    assert!(
        (cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9,
        "volume {} against {volume}",
        cadio_kernel::mass::volume(&body)
    );
    assert!(
        (cadio_kernel::mass::area(&body) - (2.0 * area + perimeter * 10.0)).abs() < 1e-9,
        "area {} against {}",
        cadio_kernel::mass::area(&body),
        2.0 * area + perimeter * 10.0
    );
    cadio_kernel::validate::validate(&body).expect("one closed manifold");
}

#[gpui_kit::test]
fn an_arc_that_names_no_circle_is_refused_in_words(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();

    // Three points on one line: no circle passes through them.
    let collinear = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":0,"through":[10,0]}],
            "below":5.0,"above":5.0}}"#,
    );
    assert_eq!(
        collinear["error"]["message"],
        json!("three points on a line are a segment, not an arc"),
        "{collinear}"
    );

    // An arc whose start point is not in the outline.
    let missing = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":7,"through":[10,20]}],
            "below":5.0,"above":5.0}}"#,
    );
    assert_eq!(
        missing["error"]["message"],
        json!("an arc starts at point 7, and the outline has 4 points"),
        "{missing}"
    );
    assert!(
        driver.session().features().is_empty(),
        "a refused outline leaves no feature behind"
    );
}

#[gpui_kit::test]
fn an_outline_record_bulges_a_segment(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let ran = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0.0,0.0],[1.6,0.0],[1.6,0.5],[0.0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    assert_eq!(ran["ok"], json!(true), "{ran}");

    let body = driver.session().features()[0].body.clone().expect("built");
    // A 1.6 x 0.5 rectangle whose top edge is a semicircle of radius 0.8, ten deep.
    let area = 1.6 * 0.5 + std::f64::consts::PI * 0.8 * 0.8 * 0.5;
    assert!(
        (cadio_kernel::mass::volume(&body) - area * 10.0).abs() < 1e-9,
        "volume {} against {}",
        cadio_kernel::mass::volume(&body),
        area * 10.0
    );
    assert_eq!(
        body.face_count(),
        6,
        "three flat walls, one cylinder, two caps"
    );
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cylinder { .. })),
        "the bulged segment swept a cylinder: {:?}",
        body.surfaces
    );
    cadio_kernel::validate::validate(&body).expect("one closed manifold");

    // The arc is part of the record, so the document replays it rather than re-deriving it.
    let recorded = driver.session().program().iter().any(|record| {
        record.command == "doc.create_profile"
            && record
                .params
                .get("arcs")
                .is_some_and(|arcs| !arcs.to_string().is_empty())
    });
    assert!(recorded, "the arc is in the record, not only in the body");
    let written = saved_records(&mut driver, "bulge");
    assert!(written.contains("arcs"), "{written}");
}

#[gpui_kit::test]
fn an_arc_through_no_point_of_the_outline_is_refused(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[20.0,0.0],[20.0,6.0],[0.0,6.0]],"below":5.0,"above":5.0}}"#,
    );
    let wrong = answer(
        &mut driver,
        r#"{"id":"doc.set_arc","params":{"id":"f1","from":[5.0,0.0],"through":[10.0,5.0],"to":[15.0,0.0]}}"#,
    );
    assert_eq!(wrong["ok"], json!(false), "{wrong}");
    assert!(
        wrong.to_string().contains("no segment from 5,0 to 15,0"),
        "the refusal names the segment it could not find: {wrong}"
    );
}

#[gpui_kit::test]
fn an_outline_with_an_arc_is_not_stretched_unevenly(cx: &mut gpui_kit::TestAppContext) {
    // The width and height rows scale a straight outline; an arc under an uneven scale
    // would be an ellipse, which a profile of lines and arcs cannot carry. The row is
    // refused in words instead of quietly becoming something else.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"height":2.0}}}"#,
    );
    assert_eq!(
        refused["error"]["message"],
        json!(
            "an outline with an arc cannot be stretched unevenly: \
               the arc would stop being a circular arc"
        ),
        "{refused}"
    );

    // A uniform scale is a scale: both numbers together keep the arc circular.
    let scaled = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":3.2,"height":1.0}}}"#,
    );
    assert_eq!(scaled["ok"], json!(true), "{scaled}");
    let body = driver.session().features()[0].body.clone().expect("built");
    let area = 1.6 * 0.5 + std::f64::consts::PI * 0.8 * 0.8 * 0.5;
    assert!(
        (cadio_kernel::mass::volume(&body) - area * 4.0 * 10.0).abs() < 1e-9,
        "doubling both rows doubles the area and keeps the arc circular: {}",
        cadio_kernel::mass::volume(&body)
    );
}

#[gpui_kit::test]
fn a_dimension_pulls_one_segment_and_refuses_the_second(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":5.0,"above":5.0}}"#,
    );
    let volume = |driver: &Driver| {
        let body = driver.session().features()[0].body.clone().expect("built");
        cadio_kernel::mass::volume(&body)
    };
    assert!((volume(&driver) - 2000.0).abs() < 1e-9);

    // The bottom edge becomes 30 long: its end point moves along the edge's own direction and
    // the next edge follows it, so the region is the quadrilateral (0,0) (30,0) (20,10)
    // (0,10) — area 250, not a rectangle, because one corner moved.
    let pulled = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":30.0}}"#,
    );
    assert_eq!(pulled["ok"], json!(true), "{pulled}");
    assert!(
        (volume(&driver) - 2500.0).abs() < 1e-9,
        "{}",
        volume(&driver)
    );

    // A second dimension would have to move a point the first one moves: that needs a
    // solver, and this closure has none.
    let again = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":40.0}}"#,
    );
    assert_eq!(
        again["error"]["message"],
        json!("this closure satisfies one dimension per point; two would need a solver"),
        "{again}"
    );
    assert!(
        (volume(&driver) - 2500.0).abs() < 1e-9,
        "a refused dimension changes nothing"
    );

    // One change, one undo step: the dimension is gone with it, so the outline is the
    // rectangle it was drawn as.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    assert!(
        (volume(&driver) - 2000.0).abs() < 1e-9,
        "{}",
        volume(&driver)
    );
}

#[gpui_kit::test]
fn a_radius_pulls_a_half_turn_arc_and_nothing_else(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    let volume = |driver: &Driver| {
        let body = driver.session().features()[0].body.clone().expect("built");
        cadio_kernel::mass::volume(&body)
    };
    let half = 0.8 + std::f64::consts::PI * 0.8 * 0.8 * 0.5;
    assert!((volume(&driver) - half * 10.0).abs() < 1e-9);

    // Radius 1.0: both ends move out from the chord's midpoint, and the bulge follows, so
    // the arc is still a half turn.
    let pulled = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":1.0}}"#,
    );
    assert_eq!(pulled["ok"], json!(true), "{pulled}");
    // Both ends of the arc move out from the chord's midpoint, so the side edges slant to meet
    // them: the region is the trapezoid (0,0) (1.6,0) (1.8,0.5) (-0.2,0.5) plus half a disc of
    // radius 1.
    let trapezoid = 0.5 * (1.6 + 2.0) * 0.5;
    let expected = (trapezoid + std::f64::consts::PI * 0.5) * 10.0;
    assert!(
        (volume(&driver) - expected).abs() < 1e-9,
        "{} against {expected}",
        volume(&driver)
    );
    let body = driver.session().features()[0].body.clone().expect("built");
    cadio_kernel::validate::validate(&body).expect("still one closed manifold");

    // A radius on a straight segment, and a length on an arc, each say which they are.
    let line = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"radius","value":2.0}}"#,
    );
    assert_eq!(
        line["error"]["message"],
        json!("segment 0 of `f1` is a straight segment: its dimension is a length"),
        "{line}"
    );
    let arc = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"length","value":2.0}}"#,
    );
    assert_eq!(
        arc["error"]["message"],
        json!("segment 2 of `f1` is an arc: its dimension is a radius"),
        "{arc}"
    );
}

#[gpui_kit::test]
fn a_dimension_record_pulls_the_same_segment(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[20.0,0.0],[20.0,10.0],[0.0,10.0]],"below":5.0,"above":5.0}}"#,
    );
    let ran = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":30.0}}"#,
    );
    assert_eq!(ran["ok"], json!(true), "{ran}");
    let body = driver.session().features()[0].body.clone().expect("built");
    // The same trapezoid the command draws, from the same record.
    assert!(
        (cadio_kernel::mass::volume(&body) - 2500.0).abs() < 1e-9,
        "{}",
        cadio_kernel::mass::volume(&body)
    );
}

#[gpui_kit::test]
fn the_outline_report_says_what_the_outline_is(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":1.0}}"#,
    );
    let report = answer(&mut driver, r#"{"id":"observe.sketch","params":{}}"#);
    assert_eq!(report["ok"], json!(true), "{report}");
    let sketch = &report["result"]["sketches"][0];
    assert_eq!(sketch["id"], json!("f1"));
    assert_eq!(sketch["points"], json!(4));
    assert_eq!(sketch["arcs"][0]["after"], json!(2));
    assert_eq!(sketch["dimensions"][0]["kind"], json!("radius"));
    assert_eq!(sketch["dimensions"][0]["value"], json!(1.0));
    // The area the report carries is the one the body was built from.
    let body = driver.session().features()[0].body.clone().expect("built");
    let area = cadio_kernel::mass::volume(&body) / 10.0;
    assert!(
        (sketch["area"].as_f64().expect("a number") - area).abs() < 1e-9,
        "{} against {area}",
        sketch["area"]
    );

    // A body that is not a drawn outline is refused by name rather than reported as empty.
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let boxed = answer(
        &mut driver,
        r#"{"id":"observe.sketch","params":{"id":"f2"}}"#,
    );
    assert_eq!(
        boxed["error"]["message"],
        json!("`f2` is not a drawn outline"),
        "{boxed}"
    );
}

#[gpui_kit::test]
fn a_radius_of_two_pulled_to_five(cx: &mut gpui_kit::TestAppContext) {
    // The case the slice names: a semicircular top of radius 2 pulled to 5. Both ends move out
    // from the chord's midpoint and the bulge follows, so the region is the trapezoid under the
    // new chord plus half a disc of radius 5.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[4,0],[4,2],[0,2]],
            "arcs":[{"after":2,"through":[2,4]}],
            "below":5.0,"above":5.0}}"#,
    );
    let before = 4.0 * 2.0 + std::f64::consts::PI * 4.0 * 0.5;
    let volume = |driver: &Driver| {
        let body = driver.session().features()[0].body.clone().expect("built");
        cadio_kernel::mass::volume(&body)
    };
    assert!((volume(&driver) - before * 10.0).abs() < 1e-9);

    let pulled = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":5.0}}"#,
    );
    assert_eq!(pulled["ok"], json!(true), "{pulled}");
    let trapezoid = 0.5 * (4.0 + 10.0) * 2.0;
    let after = trapezoid + std::f64::consts::PI * 25.0 * 0.5;
    assert!(
        (volume(&driver) - after * 10.0).abs() < 1e-9,
        "{} against {}",
        volume(&driver),
        after * 10.0
    );
    cadio_kernel::validate::validate(&driver.session().features()[0].body.clone().expect("built"))
        .expect("still one closed manifold");
}

#[gpui_kit::test]
fn a_radius_on_an_arc_that_is_not_half_a_turn_is_refused(cx: &mut gpui_kit::TestAppContext) {
    // For any arc other than a half turn, the radius is one of three unknowns: the radius
    // cannot be pulled without also deciding where the bulge goes. The refusal names the arc.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[4,0],[4,2],[0,2]],
            "arcs":[{"after":2,"through":[3.2,2.8]}],
            "below":5.0,"above":5.0}}"#,
    );
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":5.0}}"#,
    );
    let message = refused["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        message.starts_with("a radius drives a half-turn arc, and segment 2 of `f1` turns "),
        "{message}"
    );
    assert!(message.ends_with(" degrees"), "{message}");
    println!("REFUSAL: {message}");
}

#[gpui_kit::test]
fn a_top_edge_can_be_rounded_from_the_command_surface(cx: &mut gpui_kit::TestAppContext) {
    // The blend, through the document: a drawn prism's top edge is rounded, the volume falls by
    // the quarter cylinder, and the change is one undo step.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":5.0,"above":5.0}}"#,
    );
    let before = driver.session().features()[0].body.clone().expect("built");
    assert!((cadio_kernel::mass::volume(&before) - 2000.0).abs() < 1e-9);

    let rounded = answer(
        &mut driver,
        r#"{"id":"doc.fillet_top","params":{"id":"f1","segment":0,"radius":2.0}}"#,
    );
    assert_eq!(rounded["ok"], json!(true), "{rounded}");
    let after = driver.session().features()[0].body.clone().expect("built");
    let removed = 20.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    assert!(
        (cadio_kernel::mass::volume(&after) - (2000.0 - removed)).abs() < 1e-9,
        "{}",
        cadio_kernel::mass::volume(&after)
    );

    // A radius the side faces cannot give is refused in the kernel's words, and the body stays.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.fillet_top","params":{"id":"f1","segment":0,"radius":40.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let still = driver.session().features()[0].body.clone().expect("built");
    assert!((cadio_kernel::mass::volume(&still) - (2000.0 - removed)).abs() < 1e-9);

    // One undo takes the blend away.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    let back = driver.session().features()[0].body.clone().expect("built");
    assert!((cadio_kernel::mass::volume(&back) - 2000.0).abs() < 1e-9);
}

/// A change too fine for any grid the kernel builds is refused **at the window**, not answered as
/// "added nothing": the refusal is a word in the answer, which is the only thing standing between
/// a reviewer and a zero that means "I do not know".
#[gpui_kit::test]
fn a_change_finer_than_a_cell_is_refused_by_the_comparison(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    // Two versions of one part, a ten-millionth of a radius apart: the saved one is where the
    // comparison reads from, the open one is what it compares.
    let path = scratch("finer-than-a-cell.cadio");
    let mut saved = Driver::new();
    answer(
        &mut saved,
        r#"{"id":"doc.create_cylinder","params":{"radius":4.0,"height":10.0}}"#,
    );
    answer(
        &mut saved,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let mut driver = Driver::new();
    let open = answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":4.0000001,"height":10.0}}"#,
    );
    assert_eq!(open["ok"], json!(true), "{open}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(path)
        ),
    );
    assert_eq!(compared["ok"], json!(true), "{compared}");
    let volumes = compared["result"]["volumes"].as_array().expect("a list");
    assert_eq!(volumes.len(), 1, "{compared}");
    let refusal = volumes[0]["refusal"].as_str().unwrap_or_default();
    assert!(
        refusal.contains("sampling"),
        "the comparison refuses a change no grid can see instead of answering zero: {compared}"
    );
    assert!(
        volumes[0]["added"].as_f64().unwrap_or_default() == 0.0,
        "and it does not dress the zero as a measurement: {compared}"
    );
}
