use super::{buildable_copy, its_builder};

/// A picked face names the statement it is written in and the number that states it, and editing
/// that number flips the finding — on the picked statement, not on the first one in the part.
#[test]
fn a_picked_face_names_the_statement_and_its_number() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("pick", "ereader");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");

    // The frame's wall is a box: its faces are its four numbers. Find the top one.
    let mut picked = Vec::new();
    for index in 0..6 {
        if let Ok(outcome) = registry.call(
            "design.pick",
            json!({ "entity": "frame/wall", "index": index }),
            &mut session,
            &ui,
        ) {
            picked.push(outcome.result);
        }
    }
    let top = picked
        .iter()
        .find(|pick| pick["parameter"] == json!("above"))
        .cloned()
        .unwrap_or_else(|| panic!("no top face among {picked:?}"));
    assert_eq!(top["part"], json!("frame"));
    assert_eq!(top["source"], json!("src/lib.rs:8"));
    assert!(
        top["statement"]
            .as_str()
            .unwrap_or_default()
            .contains("body_command")
    );
    assert_eq!(top["literal"], json!("0.6"));

    // The statement carries 0.6 twice, so the literal alone cannot say which face it is: the
    // ordinal above can. The fourth number changes, and the third one does not.
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "nth": 3,
                "to": "0.9",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let after = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the reloaded project");
    let wall = after.result["findings"]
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
    assert_eq!(wall["outcome"], json!("ok"), "{wall:?}");
    assert!(
        wall["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("1.50"),
        "{wall:?}"
    );
}

/// A face that is not one of a box's sides says so by name rather than picking a number.
#[test]
fn a_face_that_states_no_number_is_refused_by_name() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("pick-refused", "rounded");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");

    // The panel is a profile: its faces are pieces of an outline, not a box's sides.
    let refused = registry
        .call(
            "design.pick",
            json!({ "entity": "rounded/panel", "index": 0 }),
            &mut session,
            &ui,
        )
        .expect_err("a profile's face states no single number");
    let words = refused.to_string();
    assert!(words.contains("doc.create_profile"), "{words}");

    // And a name the design never wrote is refused too, naming it.
    let unknown = registry
        .call(
            "design.pick",
            json!({ "entity": "rounded/nowhere", "index": 0 }),
            &mut session,
            &ui,
        )
        .expect_err("no such statement");
    assert!(unknown.to_string().contains("rounded/nowhere"));
}

/// A project the window cannot show still opens: the pane has the check's answer, and the reason
/// the viewport is empty is written down rather than guessed at.
#[test]
fn a_program_the_window_cannot_show_says_so() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    // A project file names any builder, so a program may hold a record this build does not have.
    // The pane still opens: the answer is the project's, and the viewport says what failed.
    let dir = buildable_copy("not-shown", "ereader");
    let builder = [
        "fn main() {",
        "    let verb = std::env::args().nth(1).unwrap_or_default();",
        "    match verb.as_str() {",
        "        \"emit\" => {",
        "            print!(\"# cadio-document 2\\n\");",
        "            print!(\"! id hand\\n\");",
        "            print!(\"! name hand\\n\");",
        "            print!(\"! units mm\\n\");",
        "            print!(\"+ part/wall doc.build_a_wall {{\\\"width\\\": 1}}\\n\");",
        "        }",
        "        \"check\" => print!(\"# kernel=cadio-kernel 0.4.1  units=mm  tol=0.000001\\n\"),",
        "        _ => {}",
        "    }",
        "}",
        "",
    ]
    .join("\n");
    // The copy builds its own binary, so the stand-in builder replaces *that* file: writing
    // `design.rs` in a copy whose project file names another binary would change nothing, and the
    // test would pass by reading the builder it meant to replace.
    let named = format!("src/bin/{}.rs", its_builder(&dir));
    std::fs::write(dir.join(named), builder)
        .expect("a builder that writes a record this build lacks");

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    let notes = opened.result["notes"].as_str().unwrap_or_default();
    assert!(notes.contains("not shown in the viewport"), "{notes}");
    assert!(notes.contains("doc.build_a_wall"), "{notes}");
    assert!(session.features().is_empty(), "nothing was built");

    // And a pick says why there is no face to pick.
    let refused = registry
        .call(
            "design.pick",
            json!({ "entity": "part/wall", "index": 0 }),
            &mut session,
            &ui,
        )
        .expect_err("nothing is shown");
    let words = refused.to_string();
    assert!(words.contains("no face to pick"), "{words}");
}

/// A design whose own build is refused opens with the answer and no geometry: the refusal is the
/// check's, and the viewport has nothing to draw rather than a guess.
#[test]
fn a_design_that_refuses_opens_with_its_answer_and_no_geometry() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("refused-open", "refused");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["parts"], json!(["lid"]));
    assert!(
        session.features().is_empty(),
        "a refused design emits no record, so there is no body"
    );
    let refused = registry
        .call(
            "design.pick",
            json!({ "entity": "lid/panel", "index": 0 }),
            &mut session,
            &ui,
        )
        .expect_err("there is no statement to pick");
    assert!(refused.to_string().contains("no face to pick"), "{refused}");
}

/// Two statements in one part: the picked face names its own, and the edit lands there — the/// Two statements in one part: the picked face names its own, and the edit lands there — the
/// part's first statement is untouched.
#[test]
fn a_picked_face_of_a_later_feature_edits_that_statement() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("two", "two");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");

    // The pad is the part's second statement: its top face is its fourth number.
    let mut top = None;
    for index in 0..6 {
        if let Ok(outcome) = registry.call(
            "design.pick",
            json!({ "entity": "two/pad", "index": index }),
            &mut session,
            &ui,
        ) && outcome.result["parameter"] == json!("above")
        {
            top = Some(outcome.result);
            break;
        }
    }
    let top = top.expect("the pad's top face");
    assert_eq!(top["feature"], json!("two/pad"));
    assert_eq!(top["literal"], json!("3.0"));
    assert_eq!(top["index"], json!(3));

    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "two",
                "feature": "pad",
                "from": "3.0",
                "nth": 3,
                "to": "1.0",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");

    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    assert!(
        source.contains("body_command(60.0, 40.0, 2.0, 2.0)"),
        "the part's first statement is untouched: {source}"
    );
    assert!(
        source.contains("body_command(30.0, 20.0, 1.0, 1.0)"),
        "the pad's own number changed: {source}"
    );
    let after = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the reloaded project");
    let wall = after.result["findings"]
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
    assert!(
        wall["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("2.00"),
        "{wall:?}"
    );
}

/// A wall written `0.6` below and `0.6` above reads the same twice: the faces have to name
/// different numbers, or "point at the top" edits the bottom.
#[test]
fn the_two_faces_of_a_symmetric_wall_name_their_own_numbers() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("symmetric", "ereader");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");

    let mut faces = Vec::new();
    for index in 0..6 {
        if let Ok(outcome) = registry.call(
            "design.pick",
            json!({ "entity": "frame/wall", "index": index }),
            &mut session,
            &ui,
        ) {
            faces.push((
                outcome.result["parameter"].clone(),
                outcome.result["index"].clone(),
            ));
        }
    }
    let index_of = |parameter: &str| {
        faces
            .iter()
            .find(|(name, _)| name == &json!(parameter))
            .map(|(_, index)| index.clone())
            .unwrap_or_else(|| panic!("no {parameter} face among {faces:?}"))
    };
    // Both numbers read 0.6, and the two faces still name different ones: below is the third
    // number of `body_command(120.0, 160.0, 0.6, 0.6)` and above is the fourth.
    assert_eq!(index_of("below"), json!(2), "{faces:?}");
    assert_eq!(index_of("above"), json!(3), "{faces:?}");

    // Editing the bottom's number leaves the top's alone.
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "nth": 2,
                "to": "0.8",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    assert!(
        source.contains("body_command(120.0, 160.0, 0.8, 0.6)"),
        "the bottom's number changed and the top's did not: {source}"
    );
}

/// A statement the formatter wraps over several lines still names its numbers: the window reads
/// the statement, not the one line it starts on.
#[test]
fn a_wrapped_statement_still_names_its_number() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("wrapped", "two");
    let source = dir.join("src/lib.rs");
    let text = std::fs::read_to_string(&source).expect("a source");
    let wrapped = text.replace(
        r#"        .feature("pad", cadio_design::body_command(30.0, 20.0, 1.0, 3.0))"#,
        r#"        .feature(
            "pad",
            cadio_design::body_command(30.0, 20.0, 1.0, 3.0),
        )"#,
    );
    assert_ne!(wrapped, text, "the copy's pad statement is wrapped");
    std::fs::write(&source, &wrapped).expect("the wrapped source");

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");

    let mut faces = Vec::new();
    for index in 0..6 {
        if let Ok(outcome) = registry.call(
            "design.pick",
            json!({ "entity": "two/pad", "index": index }),
            &mut session,
            &ui,
        ) {
            faces.push((
                outcome.result["parameter"].clone(),
                outcome.result["index"].clone(),
            ));
        }
    }
    let top = faces
        .iter()
        .find(|(name, _)| name == &json!("above"))
        .unwrap_or_else(|| panic!("no above face among {faces:?}"));
    assert_eq!(
        top.1,
        json!(3),
        "the fourth number of the statement: {faces:?}"
    );

    registry
        .call(
            "design.edit",
            json!({
                "path": source.to_string_lossy(),
                "part": "two",
                "feature": "pad",
                "from": "3.0",
                "nth": 3,
                "to": "2.5",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let after = std::fs::read_to_string(&source).expect("the source");
    assert!(
        after.contains("body_command(30.0, 20.0, 1.0, 2.5)"),
        "the topped number moved and the other three did not: {after}"
    );
}

/// A part built by body booleans is shown: the viewport holds one body — the one the check
/// measured — rather than nothing, and a face of it names the boolean that made it.
#[test]
fn a_composed_part_is_shown_with_the_body_the_check_measured() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("composed", "flange");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    let notes = opened.result["notes"].as_str().unwrap_or_default();
    assert!(
        !notes.contains("not shown in the viewport"),
        "the composed parts are shown: {notes}"
    );

    let visible: Vec<&cadio_app::session::Feature> = session
        .features()
        .iter()
        .filter(|feature| !feature.suppressed && feature.body.is_some())
        .collect();
    assert_eq!(visible.len(), 1, "{:?}", session.features().len());
    let body = visible[0].body.as_ref().expect("a body");
    // Both profiles have two semicircular walls. The plate contributes six
    // faces and the boss one annular top, with no internal cap at the join.
    assert_eq!(body.face_count(), 11);
    cadio_kernel::validate::validate(body).expect("closed flange");
    let expected = 80. * 60. * 8. + 1008. * std::f64::consts::PI;
    let volume = cadio_kernel::mass::volume(body);
    assert!((volume - expected).abs() < 1e-8);
    assert!(!body.edges.is_empty() && !body.vertices.is_empty());

    let grams: f64 = opened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|subject| subject.starts_with("mass("))
        })
        .and_then(|finding| finding["value"].as_str())
        .and_then(|value| value.trim_end_matches(" g").parse().ok())
        .expect("the mass the check printed");
    let measured = volume * 0.00124;
    assert!(
        (measured - grams).abs() < 0.01,
        "the viewport's body weighs what the check measured: {measured} against {grams}"
    );

    // Its faces name the statements whose surfaces they lie on, and a face of the hole — a
    // profile's wall — is refused naming the command that built it.
    let mut owners = Vec::new();
    let mut refusals = Vec::new();
    for index in 0..body.face_count() {
        match registry.call(
            "design.pick",
            json!({ "entity": "flange/drilled", "index": index }),
            &mut session,
            &ui,
        ) {
            Ok(outcome) => owners.push(outcome.result["feature"].clone()),
            Err(error) => refusals.push(error.to_string()),
        }
    }
    assert!(
        owners.iter().any(|owner| owner == &json!("flange/plate")),
        "the plate's sides name the plate: {owners:?}"
    );
    assert!(
        refusals
            .iter()
            .any(|words| words.contains("doc.create_profile")),
        "the hole's wall is a profile, named as one: {refusals:?}"
    );
}

/// A face of a composed body names the statement whose surface it lies on: the plate's top face
/// of a part built by booleans is the plate's `above`, and stepping it flips the mass.
#[test]
fn a_face_of_a_composed_body_names_the_statement_it_came_from() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("composed-face", "flange");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");

    let faces = session
        .features()
        .iter()
        .find(|feature| feature.id == "flange/drilled")
        .and_then(|feature| feature.body.as_ref())
        .map(|body| body.face_count())
        .expect("the composed body is shown");
    let mut picked = Vec::new();
    let mut errors = Vec::new();
    for index in 0..faces {
        match registry.call(
            "design.pick",
            json!({ "entity": "flange/drilled", "index": index }),
            &mut session,
            &ui,
        ) {
            Ok(outcome) => picked.push(outcome.result.clone()),
            Err(error) => errors.push(format!("{index}: {error}")),
        }
    }
    // The plate is one of the bodies combined into this one, so its sides name the plate: the
    // top face is `above`, and its statement is the plate's own.
    let top = picked
        .iter()
        .find(|pick| pick["parameter"] == json!("above"))
        .unwrap_or_else(|| panic!("no plate top face among {picked:?}, errors {errors:?}"));
    assert_eq!(top["feature"], json!("flange/plate"), "{top}");
    assert_eq!(top["literal"], json!("4.0"), "{top}");
    assert_eq!(top["index"], json!(3), "{top}");
    let source = top["source"].as_str().unwrap_or_default().to_owned();
    assert!(source.contains("src/lib.rs:"), "{top}");

    // And the number it names is the one an edit changes: the plate thickens, and the mass the
    // check answered no longer holds.
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "flange",
                "feature": "plate",
                "from": "4.0",
                "nth": 3,
                "to": "8.0",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let reloaded = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the reloaded project is readable");
    let mass = reloaded.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|subject| subject.starts_with("mass("))
        })
        .cloned()
        .expect("a mass finding");
    assert_eq!(mass["outcome"], json!("FAIL"), "{mass}");
    let text = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(text.contains("above: 8.0"), "{text}");
}

/// A design that states an assembly: the plate once and the lid twice, both lids where the source
/// says, the bill counted from those placements, and one placement stepped moves one instance.
#[test]
fn an_assembly_is_placed_by_its_source_and_counted_by_its_placements() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("product", "product");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(
        opened.result["status"],
        json!("passed"),
        "{:?}",
        opened.result
    );

    // Two occurrences of the lid, each its own entity, at the two positions the source wrote.
    let placed: Vec<(String, [f64; 3])> = session
        .features()
        .iter()
        .filter_map(|feature| {
            feature.occurrence().map(|occurrence| {
                let at = occurrence.placement;
                (feature.id.clone(), [at.x, at.y, at.z])
            })
        })
        .collect();
    assert_eq!(placed.len(), 3, "one plate and two lids: {placed:?}");
    let lids: Vec<&(String, [f64; 3])> = placed
        .iter()
        .filter(|(id, _)| id.contains("/lid#"))
        .collect();
    assert_eq!(lids.len(), 2, "{placed:?}");
    assert!(
        lids.iter().any(|(_, at)| at[0] < -1.0) && lids.iter().any(|(_, at)| at[0] > 1.0),
        "the two lids are on opposite sides: {placed:?}"
    );

    // The parts themselves are not drawn again at their own coordinates: the viewport holds the
    // instances, which is what the check measured.
    let drawn = session
        .features()
        .iter()
        .filter(|feature| feature.body.is_some() && !feature.suppressed && !feature.hidden)
        .count();
    assert_eq!(drawn, 3, "three instances are drawn");
    let hidden = session
        .features()
        .iter()
        .filter(|feature| feature.hidden)
        .map(|feature| feature.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        hidden,
        vec!["base/wall", "lid/wall"],
        "the definitions are hidden, not suppressed"
    );

    // The bill is counted from the placements: one row per definition, quantities summed.
    let bom = registry
        .call("observe.bom", json!({}), &mut session, &ui)
        .expect("a bill");
    let rows = bom.result.as_array().expect("rows");
    let row = |definition: &str| {
        rows.iter()
            .find(|row| row["definition"] == json!(definition))
            .cloned()
            .unwrap_or_else(|| panic!("no row for {definition} among {rows:?}"))
    };
    assert_eq!(row("base/wall")["quantity"], json!(1), "{rows:?}");
    assert_eq!(row("lid/wall")["quantity"], json!(2), "{rows:?}");
    assert_eq!(
        row("lid/wall")["name"],
        json!("lid"),
        "the row is named as the source did"
    );

    // The fit the assembly declared is the check's finding, per instance pair.
    let fits: Vec<&serde_json::Value> = opened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|s| s.starts_with("gap("))
        })
        .collect();
    assert_eq!(fits.len(), 2, "one finding per lid: {fits:?}");
    for fit in &fits {
        assert_eq!(fit["outcome"], json!("ok"), "{fit}");
        assert_eq!(fit["entity"], json!("lid ↔ base"), "{fit}");
        assert!(
            fit["value"].as_str().is_some_and(
                |value| value.contains("product/pair/lid#") && value.contains("product/base#1")
            ),
            "the value names the instances it measured: {fit}"
        );
    }

    // Stepping one lid's placement moves that lid and no other: the second instance keeps its x.
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    assert!(source.contains("mm(-60.0), mm(0.0), mm(26.0)"), "{source}");
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "pair",
                "feature": "lid#1",
                "from": "60.0",
                "nth": 0,
                "to": "70.0",
            }),
            &mut session,
            &ui,
        )
        .expect("the placement steps");
    let after: Vec<[f64; 3]> = session
        .features()
        .iter()
        .filter_map(|feature| {
            feature.occurrence().map(|occurrence| {
                let at = occurrence.placement;
                [at.x, at.y, at.z]
            })
        })
        .collect();
    assert!(
        after.iter().any(|at| (at[0] + 70.0).abs() < 1e-9),
        "the stepped lid moved: {after:?}"
    );
    assert!(
        after.iter().any(|at| (at[0] - 60.0).abs() < 1e-9),
        "the other lid did not move: {after:?}"
    );
}

/// A fit's finding points at the statement that declared it, so a person can read the gap where it
/// is written rather than in a part that never said it.
#[test]
fn a_fit_finding_reveals_the_line_that_declared_it() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("fit-line", "product");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    let fit = opened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|s| s.starts_with("gap("))
        })
        .cloned()
        .expect("a fit finding");
    assert!(
        fit["value"]
            .as_str()
            .is_some_and(|value| value.contains("product/pair/lid#")),
        "the value names the nested instances: {fit}"
    );
    let source = fit["source"].as_str().unwrap_or_default();
    assert!(source.starts_with("src/lib.rs:"), "{fit}");
    let line: usize = source
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .parse()
        .expect("a line");
    let text = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let written = text.lines().nth(line.saturating_sub(1)).unwrap_or_default();
    assert!(
        written.contains(".fit("),
        "the line declares the fit: {written:?}"
    );
}

/// The document's own undo covers the document, not the file: a source edit stays written after
/// `doc.undo`. The source has its own way back (`design.undo`, and `edit.undo` which prefers it),
/// which is what lets a wall be dragged to a thickness and put back.
#[test]
fn an_undo_does_not_restore_a_source_edit() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("undo-source", "ereader");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "to": "0.7",
            }),
            &mut session,
            &ui,
        )
        .expect("the rule changes");
    let edited = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(
        edited.contains("0.7"),
        "a number on the statement was rewritten"
    );
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("the document's undo runs");
    let after = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(
        after.contains("0.7"),
        "the source is not on the document's undo stack, so the edit stands"
    );
}

/// An edit the window makes to a source file can be taken back: the source text before it is kept,
/// and `design.undo` writes it again and reloads. That is what a drag would need to be reversible.
#[test]
fn a_source_edit_can_be_taken_back_by_the_window() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("edit-undo", "ereader");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "to": "0.85",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let edited = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(edited.contains("0.85"), "the edit is written");
    registry
        .call("design.undo", json!({}), &mut session, &ui)
        .expect("the edit is taken back");
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the file is what it was");
}
