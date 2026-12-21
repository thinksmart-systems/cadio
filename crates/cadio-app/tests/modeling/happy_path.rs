//! The path a person takes with a new part: new document, build, save, reopen.

mod assemblies_diff_and_io;
mod imports_and_sketches;
mod modeling_and_booleans;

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

#[test]
fn a_new_document_is_empty_and_says_so() {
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

#[test]
fn a_document_survives_save_and_reopen_with_the_bodies_it_had() {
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

#[test]
fn saving_again_after_opening_writes_the_same_document() {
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

#[test]
fn opening_a_file_that_is_not_a_document_says_what_is_wrong() {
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

#[test]
fn a_document_saved_as_records_reads_back_into_the_same_kind_of_document() {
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

#[test]
fn a_record_that_is_wrong_names_itself_and_leaves_nothing() {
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
    assert!(result.get("claims").is_none());
    assert!(result.get("refusals").is_none());
    let caps = answer(&mut driver, r#"{"id":"observe.capabilities","params":{}}"#);
    assert_eq!(caps["ok"], json!(true), "{caps}");
    let caps_result = &caps["result"];
    let refusals: Vec<String> = caps_result["refusals"]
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
        "capabilities refusals match the kernel capability matrix"
    );
    // A supported capability reports what it covers, so "supported" cannot be
    // read as "any shape at all".
    let claims = caps_result["claims"].as_array().expect("a list of claims");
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

    // The evidence line the panel shows comes from `observe.capabilities`,
    // and it names the level the matrix actually has.
    let caps = answer(&mut driver, r#"{"id":"observe.capabilities","params":{}}"#);
    let evidence = caps["result"]["evidence"]
        .as_str()
        .expect("observe.capabilities states its evidence");
    assert!(evidence.contains("invariant-only"), "{evidence}");
    let claims = caps["result"]["claims"].as_array().expect("claims");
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
