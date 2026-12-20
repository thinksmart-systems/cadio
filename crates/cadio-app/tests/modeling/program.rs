//! Saving and replaying a session as a document, through the public surface.

use cadio_app::session::program::{replay, save};
use cadio_app::session::{ProgramError, Registry, Session, UiSnapshot, builtin};
use cadio_model::Document;
use serde_json::{Value, json};

fn registry() -> Registry {
    Registry::new(builtin())
}

fn add(session: &mut Session, registry: &Registry, ui: &UiSnapshot) -> String {
    let outcome = registry
        .call("doc.fixture_add_body", Value::Null, session, ui)
        .expect("adds a body");
    outcome.result["created"][0]
        .as_str()
        .expect("a created identity")
        .to_owned()
}

#[test]
fn a_document_can_be_saved_and_replayed_to_the_same_entities() {
    let registry = registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    let first = add(&mut session, &registry, &ui);
    let second = add(&mut session, &registry, &ui);
    registry
        .call(
            "doc.set_suppressed",
            serde_json::json!({"id": second, "suppressed": true}),
            &mut session,
            &ui,
        )
        .expect("suppresses");

    let document = save(&session);
    let text = document.to_text();
    let reread = Document::parse(&text).expect("the saved text parses");
    let replayed = replay(&registry, &reread).expect("replays");

    assert_eq!(replayed.features(), session.features());
    assert!(
        replayed.features()[1].suppressed,
        "a suppressed feature comes back suppressed"
    );
    assert_ne!(first, second, "identities are distinct");
}

#[test]
fn a_document_past_a_parameter_change_still_replays() {
    let registry = registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    let id = add(&mut session, &registry, &ui);
    registry
        .call(
            "doc.set_feature",
            serde_json::json!({"id": id, "size": 2.5}),
            &mut session,
            &ui,
        )
        .expect("edits");

    let document = save(&session);
    let replayed = replay(
        &registry,
        &Document::parse(&document.to_text()).expect("parses"),
    )
    .expect("replays");
    assert_eq!(replayed.features()[0].size, 2.5);
}

#[test]
fn deleting_a_feature_replays_as_deleted() {
    let registry = registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    let first = add(&mut session, &registry, &ui);
    add(&mut session, &registry, &ui);
    registry
        .call(
            "doc.delete_feature",
            serde_json::json!({"id": first}),
            &mut session,
            &ui,
        )
        .expect("deletes");

    let document = save(&session);
    let replayed = replay(
        &registry,
        &Document::parse(&document.to_text()).expect("parses"),
    )
    .expect("replays");
    assert_eq!(replayed.features().len(), 1);
    assert_eq!(replayed.features(), session.features());
}

#[test]
fn a_document_naming_a_command_this_build_lacks_is_refused() {
    let registry = registry();
    let text = concat!(
        "# cadio-document 2\n! id d\n! name test\n! units mm\n",
        "+ h1 doc.invent_something {}\n",
    );
    let document = Document::parse(text).expect("parses");
    let error = replay(&registry, &document).err().expect("refused");
    assert_eq!(
        error,
        ProgramError::UnknownCommand {
            record: "h1".to_owned(),
            command: "doc.invent_something".to_owned(),
        }
    );
}

#[test]
fn replay_is_not_recorded_so_opening_a_document_twice_changes_nothing() {
    let registry = registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    let _ = add(&mut session, &registry, &ui);
    let document = save(&session);

    let first = replay(&registry, &document).expect("replays");
    let second = replay(&registry, &document).expect("replays again");
    assert_eq!(first.features(), second.features());
    assert_eq!(first.program(), &[]);
    assert_eq!(second.program(), &[]);
}

#[test]
fn the_document_is_observable_as_text_through_the_command_surface() {
    let registry = registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    let id = add(&mut session, &registry, &ui);

    let outcome = registry
        .call("observe.program", Value::Null, &mut session, &ui)
        .expect("observes");
    let text = outcome.result["text"].as_str().expect("text");
    assert!(text.starts_with("# cadio-document 2\n"), "{text}");
    assert!(text.contains("doc.fixture_add_body"), "{text}");
    assert!(
        text.contains(&id),
        "the created identity is in the text: {text}"
    );
    assert_eq!(outcome.result["records"], json!(1));
    assert_eq!(
        outcome.result["digest"].as_str().expect("digest").len(),
        64,
        "a SHA-256 digest"
    );
}

/// Four clicks arrive as one patch: the review lists the identity-level changes, applying it
/// leaves exactly those, and applying the same patch again changes nothing.
#[test]
fn four_clicks_arrive_as_one_patch_and_apply_exactly_those_changes() {
    let registry = registry();
    let ui = UiSnapshot::default();
    let dir = std::env::temp_dir().join(format!("cadio-patch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch dir");

    // A body with a recipe, so its numbers can be changed later.
    let body = |session: &mut Session| -> String {
        let outcome = registry
            .call(
                "doc.create_body",
                json!({ "width": 20.0, "height": 30.0, "below": 2.5, "above": 2.5 }),
                session,
                &ui,
            )
            .expect("a body");
        outcome.result["id"]
            .as_str()
            .expect("the body's identity")
            .to_owned()
    };

    // The document a person starts from: one body, saved.
    let mut base = Session::new();
    let first = body(&mut base);
    let before = save(&base);
    let base_path = dir.join("base.cadio");
    std::fs::write(&base_path, before.to_text()).expect("the base document");

    // Four clicks on top of it: a second body, a slot, a width change and a suppression.
    body(&mut base);
    registry
        .call(
            "doc.create_slot",
            json!({ "length": 20.0, "width": 8.0, "height": 2.0 }),
            &mut base,
            &ui,
        )
        .expect("a slot");
    registry
        .call(
            "doc.set_params",
            json!({ "id": first, "params": { "width": 30.0 } }),
            &mut base,
            &ui,
        )
        .expect("a width");
    registry
        .call(
            "doc.set_suppressed",
            json!({ "id": first, "suppressed": true }),
            &mut base,
            &ui,
        )
        .expect("a suppression");
    let after = save(&base);
    let patched_path = dir.join("patch.cadio");
    std::fs::write(&patched_path, after.to_text()).expect("the patched document");

    // A session holding only the base, as a reviewer would have it.
    let mut session = Session::new();
    registry
        .call("doc.open", json!({"path":base_path}), &mut session, &ui)
        .expect("open the base document");
    assert_eq!(save(&session).program.len(), before.program.len());

    // The review is the model's own identity-level diff: additions, removals and changed values.
    let review = registry
        .call(
            "doc.patch",
            json!({ "path": patched_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("a review")
        .result;
    let expected = cadio_model::diff::diff(&before, &after).expect("a diff");
    let changes = review["changes"].as_array().expect("changes");
    assert_eq!(
        changes.len(),
        expected.added.len() + expected.removed.len() + expected.changed.len(),
        "{review}"
    );
    assert!(
        changes
            .iter()
            .all(|change| change["kind"] == json!("added")),
        "four clicks are four records: {review}"
    );
    assert!(review["drift"].as_array().is_some_and(Vec::is_empty));

    // A hand-edited patch changes a value in place, and the review names the parameter: the
    // vocabulary has a class for that, not only for records appearing.
    let edited_path = dir.join("edited.cadio");
    std::fs::write(
        &edited_path,
        after.to_text().replace(
            "\"height\":30.0,\"width\":20.0",
            "\"height\":30.0,\"width\":25.0",
        ),
    )
    .expect("a hand-edited patch");
    let edited = registry
        .call(
            "doc.patch",
            json!({ "path": edited_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("a review of the edit")
        .result;
    let change = edited["changes"]
        .as_array()
        .and_then(|changes| {
            changes
                .iter()
                .find(|change| change["parameter"] == json!("width"))
        })
        .cloned()
        .unwrap_or_else(|| panic!("the width change is named: {edited}"));
    assert_eq!(change["kind"], json!("changed"), "{edited}");
    assert_eq!(change["before"], json!(20.0), "{edited}");
    assert_eq!(change["after"], json!(25.0), "{edited}");

    // Applying leaves exactly the patched document, and applying again changes nothing.
    registry
        .call(
            "doc.apply_patch",
            json!({"path":patched_path,"base_digest":review["base_digest"],"expected_digest":review["digest"],"discard":true}),
            &mut session,
            &ui,
        )
        .expect("the patch applies");
    assert_eq!(save(&session).to_text(), after.to_text());
    let again = registry
        .call(
            "doc.patch",
            json!({ "path": patched_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("a second review")
        .result;
    assert!(
        again["changes"].as_array().is_some_and(Vec::is_empty),
        "the same patch asks for nothing the second time: {again}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A patch written where an id was a different kind of statement is drift: the review says so, and
/// applying it refuses and leaves the open document untouched.
#[test]
fn a_patch_written_against_a_moved_document_is_refused_and_applies_nothing() {
    let registry = registry();
    let ui = UiSnapshot::default();
    let dir = std::env::temp_dir().join(format!("cadio-drift-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch dir");

    // The open document: its first record is a body.
    let mut session = Session::new();
    let _ = add(&mut session, &registry, &ui);

    // A patch written where that identity was a slot.
    let mut other = Session::new();
    registry
        .call(
            "doc.create_slot",
            json!({ "length": 20.0, "width": 8.0, "height": 2.0 }),
            &mut other,
            &ui,
        )
        .expect("a slot");
    let patch = dir.join("elsewhere.cadio");
    std::fs::write(&patch, save(&other).to_text()).expect("the patch");

    let review = registry
        .call(
            "doc.patch",
            json!({ "path": patch.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("a review")
        .result;
    let drift = review["drift"].as_array().expect("drift");
    assert!(
        drift.iter().any(|entry| entry
            .as_str()
            .is_some_and(|entry| entry.contains("doc.create_slot"))),
        "the review names the divergence: {review}"
    );

    let before = save(&session).to_text();
    let refused = registry
        .call(
            "doc.apply_patch",
            json!({"path":patch,"base_digest":review["base_digest"],"expected_digest":review["digest"],"discard":true}),
            &mut session,
            &ui,
        )
        .expect_err("a patch against a moved document is refused");
    assert!(refused.to_string().contains("moved on"), "{refused}");
    assert_eq!(save(&session).to_text(), before, "nothing was applied");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn replay_does_not_create_undo_steps_that_erase_the_saved_program() {
    use crate::support::TempDirGuard;
    use cadio_app::session::driver::Driver;
    let dir = TempDirGuard::new("open-history");
    let path = dir.path("mount.cadio");
    let mut d = Driver::new();
    for (id, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"above":4,"below":4}),
        ),
        ("doc.create_cylinder", json!({"radius":4,"height":20})),
        ("doc.place", json!({"id":"f2","x":15})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        ("doc.save", json!({"path":path})),
    ] {
        d.call(id, params).unwrap();
    }
    let original = std::fs::read(&path).unwrap();
    for command in ["doc.open", "doc.recover"] {
        d.call(command, json!({"path":path})).unwrap();
        assert!(
            d.call("edit.undo", json!({})).is_err(),
            "{command} exposed a replay step"
        );
        assert_eq!((d.session().undo_depth(), d.session().redo_depth()), (0, 0));
        d.call("doc.place", json!({"id":"f3","x":80})).unwrap();
        assert_eq!(d.session().undo_depth(), 1);
        d.call("edit.undo", json!({})).unwrap();
        assert_eq!(d.session().program().len(), 4);
        assert!(d.call("edit.undo", json!({})).is_err());
        d.call("doc.save", json!({"path":path})).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn replay_checks_every_pattern_member_in_creation_order() {
    let registry = registry();
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .unwrap();
    registry
        .call(
            "doc.pattern_linear",
            json!({"definition":"f1","direction":[1,0,0],"count":12,"spacing":50}),
            &mut session,
            &ui,
        )
        .unwrap();
    let mut doc = save(&session);
    let ids: Vec<_> = (2..=13).map(|i| format!("f{i}")).collect();
    assert_eq!(doc.program[1].resolved["created"], ids);
    let replayed = replay(&registry, &doc).unwrap();
    assert_eq!(replayed.features(), session.features());
    doc.program[1]
        .resolved
        .get_mut("created")
        .unwrap()
        .swap(0, 11);
    assert!(
        matches!(replay(&registry,&doc), Err(ProgramError::IdentityMismatch {actual,..}) if actual == ids)
    );
}

#[test]
fn a_public_call_on_a_replayed_session_still_measures_its_reply() {
    let registry = registry();
    let ui = UiSnapshot::default();
    let mut author = Session::new();
    let params = json!({"length":40,"width":8,"height":20});
    let first = registry
        .call("doc.create_slot", params.clone(), &mut author, &ui)
        .unwrap()
        .result;
    let mut loaded = replay(&registry, &save(&author)).unwrap();
    assert_eq!(loaded.features()[0].volume(), first["volume"].as_f64());
    let next = registry
        .call("doc.create_slot", params, &mut loaded, &ui)
        .unwrap()
        .result;
    assert_eq!(next["id"], "f2");
    for key in ["area", "volume", "faces", "edges"] {
        assert!(first[key].is_number(), "{key}");
        assert_eq!(next[key], first[key]);
    }
    assert!(
        registry
            .call(
                "doc.create_slot",
                json!({"length":40,"width":-8,"height":20}),
                &mut loaded,
                &ui
            )
            .is_err()
    );
    assert_eq!(loaded.features().len(), 2);
}

fn two_plates() -> Document {
    Document::parse(
        r#"# cadio-document 2
! id plates
! name Plates
! units mm
+ h1 doc.create_body {"width":40,"height":30,"below":4,"above":4} -> {"created":["f1"]}
+ h2 doc.create_body {"width":48,"height":30,"below":4,"above":4} -> {"created":["f2"]}
"#,
    )
    .unwrap()
}

#[test]
fn a_recorded_edit_refuses_ambiguous_or_contradictory_targets() {
    for cmd in ["doc.cut_hole", "doc.union_rod"] {
        for (id, targets) in [
            (json!("f1"), vec!["f1", "f2"]),
            (json!("f1"), vec!["f2"]),
            (json!("f1"), vec![]),
            (Value::Null, vec!["missing"]),
            (json!(23), vec!["f1"]),
        ] {
            let mut doc = two_plates();
            doc.push(
                cadio_model::Record::new("h3", cmd, json!({"id":id,"radius":3}))
                    .resolving("target", targets.into_iter().map(str::to_owned)),
            );
            assert!(
                matches!(replay(&registry(),&doc),Err(ProgramError::Refused{record,..}) if record=="h3"),
                "{cmd} {id}"
            );
        }
    }
}

#[test]
fn plate_edits_distinguish_recorded_aliases_from_dynamic_targets() {
    use cadio_model::{Record, SourceLocation};
    for cmd in ["doc.cut_hole", "doc.union_rod"] {
        let mut doc = two_plates();
        doc.push(
            Record::new(
                "alias",
                "doc.set_suppressed",
                json!({"id":"f1","suppressed":false}),
            )
            .at(SourceLocation::new("plates", 3))
            .resolving("target", ["f1".into()]),
        );
        for (id, target, index) in [
            (json!("alias"), Some("f1"), 0),
            (json!("f1"), Some("alias"), 0),
            (Value::Null, Some("alias"), 0),
            (Value::Null, None, 1),
        ] {
            let mut edit = Record::new("h4", cmd, json!({"id":id,"radius":3}));
            if let Some(target) = target {
                edit = edit.resolving("target", [target.to_owned()]);
            }
            let mut edited = doc.clone();
            edited.push(edit);
            let session = replay(&registry(), &edited).unwrap();
            assert_eq!(
                session.features()[index].recipe.as_ref().unwrap().command,
                cmd
            );
            assert_eq!(
                session.features()[1 - index]
                    .recipe
                    .as_ref()
                    .unwrap()
                    .command,
                "doc.create_body"
            );
        }
    }
}

#[test]
fn a_merged_plate_replays_the_machining_and_inspector_intent_together() {
    use cadio_model::{Record, merge::merge};
    for command in ["doc.cut_hole", "doc.union_rod"] {
        for recorded in [false, true] {
            let mut base = two_plates();
            let mut operation = Record::new("h3", command, json!({"radius":2}));
            let (plate, index) = if recorded {
                operation = operation.resolving("target", ["f1".into()]);
                ("f1", 0)
            } else {
                ("f2", 1)
            };
            base.push(operation);
            let mut left = base.clone();
            left.program[2].params["radius"] = json!(3);
            let mut right = base.clone();
            right.push(Record::new(
                "h4",
                "doc.set_params",
                json!({"id":plate,"params":{"width":50}}),
            ));
            for (a, b) in [(&left, &right), (&right, &left)] {
                let merged = merge(&base, a, b).unwrap();
                let reopened =
                    replay(&registry(), &Document::parse(&merged.to_text()).unwrap()).unwrap();
                let body = reopened.features()[index].body.as_ref().unwrap();
                let delta = if command == "doc.cut_hole" { -72. } else { 90. };
                let expected = 12000. + delta * std::f64::consts::PI;
                assert!((cadio_kernel::mass::volume(body) - expected).abs() < 1e-8);
                assert_eq!(
                    reopened.features()[1 - index]
                        .recipe
                        .as_ref()
                        .unwrap()
                        .command,
                    "doc.create_body"
                );
            }
            right.program[3].params["params"] = json!({"radius":4});
            let err = merge(&base, &left, &right).unwrap_err();
            assert_eq!(err.target, format!("feature.{plate}.radius"));
        }
    }
}

#[test]
fn edit_aliases_follow_the_replayed_document_through_rebuild_and_history() {
    use cadio_app::session::EvaluatedDocument;
    let registry = registry();
    let ui = UiSnapshot::default();
    let source = r#"# cadio-document 2
! id document
! name plate
! units mm
+ plate/base doc.create_body {"width":10,"height":6,"above":2,"below":2} @ src/lib.rs:3
+ plate/round doc.fillet {"id":"plate/base","radius":1} -> {"target":["plate/base"]} @ src/lib.rs:4
"#;
    let load = |text: &str| {
        let mut s = Session::new();
        registry
            .call("doc.load_text", json!({"text":text}), &mut s, &ui)
            .unwrap();
        s
    };
    let edit = |s: &mut Session, id: &str, width: u32| {
        registry.call(
            "doc.set_params",
            json!({"id":id,"params":{"width":width}}),
            s,
            &ui,
        )
    };
    let mut s = load(source);
    registry
        .call(
            "doc.set_parameter",
            json!({"name":"span","expr":"12"}),
            &mut s,
            &ui,
        )
        .unwrap();
    registry
        .call(
            "doc.bind_parameter",
            json!({"target":"plate/base.width","expr":"span"}),
            &mut s,
            &ui,
        )
        .unwrap();
    edit(&mut s, "plate/round", 14).expect("after parameter replay");
    let saved = save(&s).to_text();
    let reopened = load(&saved);
    assert_eq!(s.features(), reopened.features());
    let next = load(&source.replace("plate/round", "plate/finish"));
    s.apply_evaluated(EvaluatedDocument::from_session(next));
    assert!(edit(&mut s, "plate/round", 15).is_err());
    edit(&mut s.clone_document(), "plate/finish", 16).expect("after background rebuild");
    assert!(s.undo());
    assert_eq!(s.features(), reopened.features());
    assert!(edit(&mut s, "plate/finish", 20).is_err());
    assert!(s.redo());
    edit(&mut s.clone_document(), "plate/finish", 18).expect("after redo");
    assert!(s.undo());
    edit(&mut s, "plate/round", 20).expect("after undo");
    assert_eq!(
        s.features()[0].recipe.as_ref().unwrap().params["width"],
        json!(20)
    );
}
