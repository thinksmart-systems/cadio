//! Project opening, finding provenance and file edits through the native workbench.
use nsh_core::TouchPhase;
use serde_json::json;
#[path = "../support/design_fixture.rs"]
mod fixture;
use fixture::{fixture_copy, fixture_copy_of};

#[test]
fn an_opened_project_shows_its_part_and_its_failing_finding() {
    let mut app = super::mounted();
    {
        app.call("design.fixture_project", json!({}))
            .expect("a project");
    };

    let names = app
        .handles()
        .into_iter()
        .map(|h| h.name)
        .collect::<Vec<_>>();
    assert!(
        names.iter().any(|name| name == "design"),
        "the pane is there: {names:?}"
    );
    assert!(
        names.iter().any(|name| name == "design:part:frame"),
        "{names:?}"
    );
    assert!(
        names
            .iter()
            .any(|name| name == "design:finding:frame:min_wall(1.3)"),
        "{names:?}"
    );
}

/// The finding row is a control: pressing it asks where the part is written.
#[test]
fn a_finding_row_presses_to_its_source_line() {
    let mut app = super::mounted();
    {
        app.call("design.fixture_project", json!({}))
            .expect("a project");
    };

    let outcome = app
        .press("design:finding:frame:min_wall(1.3)")
        .expect("a control");
    assert_eq!(outcome["command"], json!("design.open_source"));
    assert_eq!(outcome["result"]["part"], json!("frame"));
    assert_eq!(outcome["result"]["source"], json!("src/lib.rs:8"));

    // The press goes to the statement: the pane now shows the line itself.
    let names = app
        .handles()
        .into_iter()
        .map(|h| h.name)
        .collect::<Vec<_>>();
    assert!(
        names
            .iter()
            .any(|name| name == "design:source:src/lib.rs:8"),
        "the source line is shown: {names:?}"
    );
}

/// A person steps the wall and sees the finding flip: the pane's control writes one statement,
/// the project reloads, and the answer that comes back is a held rule.
#[test]
fn a_literal_control_writes_one_statement_and_the_finding_flips() {
    let mut app = super::mounted();
    let dir = fixture_copy("literal");

    {
        app.call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
        )
        .expect("the project opens");
    };

    // Go to the statement, then step its thickness, timing the round trip a person sees.
    let started = std::time::Instant::now();
    app.press("design:finding:frame:min_wall(1.3)")
        .expect("a control");
    let names = app
        .handles()
        .into_iter()
        .map(|h| h.name)
        .collect::<Vec<_>>();
    assert!(
        names.iter().any(|name| name == "design:literal:2:more"),
        "the line's numbers are controls: {names:?}"
    );
    app.press("design:literal:2:more").expect("a control");

    let observed = {
        app.call("observe.design", json!({}))
            .expect("the project is open")
    };
    let finding = &observed["findings"][0];
    assert_eq!(finding["outcome"], json!("ok"), "{observed}");
    assert!(
        finding["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("1.45"),
        "{observed}"
    );
    assert_eq!(observed["status"], json!("passed"), "{observed}");
    let round_trip = started.elapsed().as_secs_f64();
    eprintln!("press, edit, reload and answer: {round_trip:.2} s");
    assert!(round_trip < 10.0, "the round trip took {round_trip:.2} s");

    // The revealed line was re-read, so the control steps the number now on screen: a second
    // press moves 0.85 to 1.10 rather than editing the other 0.6.
    let names = app
        .handles()
        .into_iter()
        .map(|h| h.name)
        .collect::<Vec<_>>();
    assert!(
        names.iter().any(|name| name == "design:literal:2:more"),
        "{names:?}"
    );
    app.press("design:literal:2:more").expect("a control");

    let after = {
        app.call("observe.design", json!({}))
            .expect("the project is open")
    };
    let finding = &after["findings"][0];
    assert!(
        finding["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("1.70"),
        "the second step moves the same number: {after}"
    );
    let source = { format!("{:?}", app.state.borrow().session().design_reveal()) };
    assert!(
        source.contains("1.10"),
        "the revealed line is current: {source}"
    );
}

/// A builder that fails is shown as a run failure, with its own words, rather than losing the
/// project.
#[test]
fn a_builder_that_fails_shows_as_a_run_failure() {
    let dir = std::env::temp_dir().join(format!("cadio-pane-failed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a project tree");
    std::fs::write(
        dir.join("Cadio.toml"),
        "[project]\nname = \"ereader\"\nunits = \"mm\"\n[design]\nbuilder = \"sh ./builder.sh\"\nentry = [\"frame\"]\n",
    )
    .expect("a project file");
    std::fs::write(
        dir.join("builder.sh"),
        "#!/bin/sh\necho 'no build here' >&2\nexit 2\n",
    )
    .expect("a builder");

    let mut app = super::mounted();
    {
        app.call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
        )
        .expect("the window opens the project");
    };

    let observed = { app.call("observe.design", json!({})).expect("a project") };
    assert_eq!(observed["status"], json!("run_failed"), "{observed}");
    let names = app
        .handles()
        .into_iter()
        .map(|h| h.name)
        .collect::<Vec<_>>();
    assert!(
        names.iter().any(|name| name == "design:status:run_failed"),
        "{names:?}"
    );
}

/// A face picked in the window is a control: pressing it asks which statement the face is written
/// in and which of its numbers it is, and the line it reveals is then stepped like any other.
#[test]
fn a_picked_face_presses_to_its_statement_and_its_number() {
    let mut app = super::mounted();
    let dir = fixture_copy("pick-window");
    {
        app.call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
        )
        .expect("the project opens");
    };

    // Hover the faces of the wall until the one whose number is its top is found; a person does
    // the same by pointing, and the pane's row says what the pick turned out to be.
    let mut found = None;
    for index in 0..6 {
        {
            app.call(
                "select.hover_face",
                json!({ "entity": "frame/wall", "index": index }),
            )
            .expect("a face is hovered");
        };
        if let Ok(outcome) = app.press("design:pick")
            && outcome["command"] == json!("design.pick")
            && outcome["result"]["parameter"] == json!("above")
        {
            found = Some(outcome);
            break;
        }
    }
    let picked = found.expect("the wall's top face is a control");
    assert_eq!(picked["result"]["feature"], json!("frame/wall"));
    assert_eq!(picked["result"]["source"], json!("src/lib.rs:8"));
    assert_eq!(picked["result"]["literal"], json!("0.6"));

    // The revealed line's numbers are controls, and stepping the one the face named changes it.
    let names = app
        .handles()
        .into_iter()
        .map(|h| h.name)
        .collect::<Vec<_>>();
    assert!(
        names
            .iter()
            .any(|name| name == "design:source:src/lib.rs:8"),
        "{names:?}"
    );
    assert!(
        names.iter().any(|name| name == "design:literal:3:more"),
        "{names:?}"
    );
    app.press("design:literal:3:more").expect("a control");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    assert!(
        source.contains("body_command(120.0, 160.0, 0.6, 0.85)"),
        "the number the face named is the one that stepped: {source}"
    );

    // And the finding the wall answers flips: 0.6 below plus 0.85 above clears the minimum.
    let observed = {
        app.call("observe.design", json!({}))
            .expect("the project is open")
    };
    let wall = observed["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|subject| subject.starts_with("min_wall"))
        })
        .cloned()
        .expect("a wall row");
    assert_eq!(wall["outcome"], json!("ok"), "{observed}");
    assert!(
        wall["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("1.45"),
        "{observed}"
    );
}

/// A face of a part whose statement states no single number says so where a person looks: the
/// status line carries the reason, not a guess.
#[test]
fn a_face_that_states_no_number_says_so_in_the_status_line() {
    let mut app = super::mounted();
    let dir = fixture_copy_of("pick-profile", "rounded");
    {
        app.call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
        )
        .expect("the project opens");
    };
    {
        app.call(
            "select.hover_face",
            json!({ "entity": "rounded/panel", "index": 0 }),
        )
        .expect("a face is hovered");
    };

    let refused = app
        .press("design:pick")
        .expect_err("the panel is a profile");
    assert!(
        refused.to_string().contains("doc.create_profile"),
        "{refused}"
    );
    let shown = app.state.borrow().status_text().map(str::to_owned);
    assert!(
        shown
            .as_deref()
            .unwrap_or_default()
            .contains("doc.create_profile"),
        "the status line carries the reason: {shown:?}"
    );
}

/// A composed part is shown, and pointing at one of its faces still names the statement that
/// surface came from: the plate's top face of a bossed, drilled part is the plate's `above`.
#[test]
fn a_face_of_a_composed_part_presses_to_the_statement_that_made_it() {
    let mut app = super::mounted();
    let dir = fixture_copy_of("composed-pane", "flange");
    {
        app.call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
        )
        .expect("the project opens");
    };

    let mut found = None;
    for index in 0..10 {
        {
            app.call(
                "select.hover_face",
                json!({ "entity": "flange/drilled", "index": index }),
            )
            .expect("a face is hovered");
        };
        if let Ok(outcome) = app.press("design:pick")
            && outcome["command"] == json!("design.pick")
            && outcome["result"]["parameter"] == json!("above")
        {
            found = Some(outcome);
            break;
        }
    }
    let picked = found.expect("the plate's top face is a control of the composed body");
    assert_eq!(picked["result"]["feature"], json!("flange/plate"));
    assert_eq!(picked["result"]["literal"], json!("4.0"));

    // The revealed statement is the plate's, and stepping the number it named rewrites it.
    let names = app
        .handles()
        .into_iter()
        .map(|h| h.name)
        .collect::<Vec<_>>();
    assert!(
        names.iter().any(|name| name == "design:literal:3:more"),
        "{names:?}"
    );
    app.press("design:literal:3:more").expect("a control");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    assert!(
        source.contains("above: 4.25"),
        "the plate's own number stepped: {source}"
    );
}

/// A number on the revealed line is dragged rather than pressed: the pointer's travel steps it,
/// the source changes, the finding it answers flips, and one undo puts the file back.
#[test]
fn a_dragged_source_number_steps_the_source_and_one_undo_puts_it_back() {
    let mut app = super::mounted();
    let dir = fixture_copy("drag");
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    {
        app.call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
        )
        .expect("the project opens");
    };
    app.press("design:finding:frame:min_wall(1.3)")
        .expect("a control");

    // The wall's own number is the handle: press it and move one step to the right.
    let value = app.handle("design-literal:2:value");
    let id = app.node(&value.name);
    let x = value.x + value.width / 2.;
    let y = value.y + value.height / 2.;
    app.touch(id, TouchPhase::Start, x, y);
    app.touch(id, TouchPhase::Move, x + 12., y);
    app.touch(id, TouchPhase::End, x + 12., y);

    let dragged = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_ne!(dragged, before, "the drag wrote the source");
    assert!(
        dragged.contains("0.85"),
        "one step of the drag is a quarter millimetre: {dragged}"
    );
    let observed = {
        app.call("observe.design", json!({}))
            .expect("the project is open")
    };
    assert_eq!(
        observed["findings"][0]["outcome"],
        json!("ok"),
        "the finding the drag answers flips: {observed}"
    );

    // One undo takes the source back, and it is the source that was undone.
    let undone = { app.call("edit.undo", json!({})).expect("an undo") };
    assert_eq!(undone["undone"], json!("source"), "{undone}");
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the file is what it was before the drag");
}

/// The pane writes a statement a person asked for: reveal a body's statement, press "+ hollow", and
/// the source has one more line — before the rules — the check re-runs, and one undo puts the file
/// back byte for byte.
#[test]
fn pressing_the_pane_adds_a_statement_and_one_undo_restores_the_file() {
    let mut app = super::mounted();
    let dir = fixture_copy_of("pane-add", "two");
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    {
        app.call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
        )
        .expect("the project opens");
    };
    app.press("design:finding:two:min_wall(1.3)")
        .expect("the finding is a control");
    let names = app
        .handles()
        .into_iter()
        .map(|h| h.name)
        .collect::<Vec<_>>();
    assert!(
        names.iter().any(|name| name == "design:add:shell"),
        "the pane offers the statements it can write: {names:?}"
    );

    // The quantity is chosen before the press: one step of 0.25 mm, so the statement says 1.75. The
    // step is a pointer press rather than a command — it changes what the pane will write, not the
    // document — so it is clicked where it is painted.
    app.click("design:add:amount:more");
    app.press("design:add:shell").expect("the add control");

    let after = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let added: Vec<&str> = after
        .lines()
        .filter(|line| !before.lines().any(|old| old == *line))
        .collect();
    assert_eq!(added.len(), 1, "one statement added: {added:?}");
    assert!(added[0].contains("feature(\"shell\""), "{added:?}");
    assert!(
        added[0].contains("wall: 1.75"),
        "the statement carries the quantity the pane showed: {added:?}"
    );
    assert!(
        after.find(".feature(\"shell\")") < after.find(".rule("),
        "the statement is written before the rules:\n{after}"
    );
    assert!(
        before
            .lines()
            .filter(|line| !line.trim().is_empty())
            .all(|line| after.lines().any(|new| new == line)),
        "and every line the file had is still there:\n{after}"
    );

    let observed = {
        app.call("observe.design", json!({}))
            .expect("the project is open")
    };
    assert_eq!(
        observed["status"],
        json!("passed"),
        "the hollowed body still keeps the wall the part declares: {observed}"
    );

    {
        app.call("edit.undo", json!({}))
            .expect("the statement is taken back");
    };
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the file is what it was");
}

/// The pane can add a statement that combines two bodies, taking both from the part it acts on: a
/// press, one line, the check re-run, and one undo back to the file it was.
#[test]
fn pressing_join_adds_a_union_of_the_part_s_last_two_bodies() {
    let mut app = super::mounted();
    let dir = fixture_copy_of("pane-join", "two");
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    {
        app.call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
        )
        .expect("the project opens");
    };
    app.press("design:finding:two:min_wall(1.3)")
        .expect("the finding is a control");
    app.press("design:add:join").expect("the join control");

    let after = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let added: Vec<&str> = after
        .lines()
        .filter(|line| !before.lines().any(|old| old == *line))
        .collect();
    assert_eq!(added.len(), 1, "one statement added: {added:?}");
    assert!(added[0].contains("feature(\"join\""), "{added:?}");
    assert!(
        added[0].contains("BooleanParams")
            && added[0].contains("\"two/wall\"")
            && added[0].contains("\"two/pad\""),
        "the union names the part's own two bodies: {added:?}"
    );

    let observed = {
        app.call("observe.design", json!({}))
            .expect("the project is open")
    };
    assert_eq!(
        observed["status"],
        json!("passed"),
        "the union leaves one body the rule can measure: {observed}"
    );

    {
        app.call("edit.undo", json!({}))
            .expect("the statement is taken back");
    };
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the file is what it was");
}
