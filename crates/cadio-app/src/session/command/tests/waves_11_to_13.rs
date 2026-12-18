use super::super::ParamCheck;
use super::{registry, reviewed_scoped_commands};
use crate::session::{CommandError, Session, UiSnapshot};
use serde_json::json;

#[test]
fn wave11_command_schemas_off_tile_and_scoped_commands_invariant() {
    use crate::session::Group;

    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.view_mut().set_viewport(800.0, 600.0);

    let wave11_ids = [
        "ui.source_hover",
        "ui.source_scrub",
        "ui.source_scrub_cancel",
        "ui.patch_accept",
        "ui.patch_reject",
        "ui.agent_filter",
        "ui.agent_locate",
        "ui.agent_undo",
        "ui.dismiss_refusal",
        "ui.refusal_recover",
    ];
    for id in wave11_ids {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("Wave 11 command `{id}` missing"));
        assert!(!cmd.on_tile, "`{id}` must be off_tile");
        assert!(!cmd.records, "`{id}` must not record");
        assert_eq!(cmd.group, Group::System, "group mismatch for `{id}`");
        let params_schema = cmd.params_schema();
        assert_eq!(
            params_schema
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` params schema must be closed: {params_schema}"
        );
        assert!(
            crate::agent::policy::path_properties(&params_schema).is_empty(),
            "`{id}` must declare zero file-path schema fields: {params_schema}"
        );
        assert_eq!(
            cmd.result_schema()
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` result schema must be closed"
        );
    }

    // Preserve `the_scoped_commands_are_the_reviewed_ones`: zero new path-taking commands.
    let reviewed = reviewed_scoped_commands();
    assert_eq!(crate::agent::policy::scoped_commands(&registry), reviewed);

    // Check enum schemas for ui.agent_filter and ui.refusal_recover.
    let recover_schema = registry.get("ui.refusal_recover").unwrap().params_schema();
    assert!(
        recover_schema.to_string().contains("reduce_50")
            && recover_schema.to_string().contains("locate"),
        "unexpected ui.refusal_recover schema: {recover_schema}"
    );

    // Build two bodies + a hidden body + a suppressed body + a non-geometry doc.fit feature.
    let f1 = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("f1")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let f2 = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("f2")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let f3 = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("f3")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let fit_id = registry
        .call(
            "doc.fit",
            json!({ "a": f1, "b": f2, "declared": 0.0 }),
            &mut session,
            &ui,
        )
        .expect("fit")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": f1, "x": 50.0 }),
            &mut session,
            &ui,
        )
        .expect("move f1");
    registry
        .call(
            "doc.set_hidden",
            json!({ "id": f2, "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide f2");
    registry
        .call(
            "doc.set_suppressed",
            json!({ "id": f3, "suppressed": true }),
            &mut session,
            &ui,
        )
        .expect("suppress f3");

    let doc_before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    // 1. Non-mutating UI commands validate and leave Session state unchanged.
    assert_eq!(
        registry
            .call("ui.source_hover", json!({ "line": 4 }), &mut session, &ui)
            .expect("hover line 4")
            .result,
        json!({ "line": 4, "entities": [] })
    );
    assert_eq!(
        registry
            .call("ui.source_hover", json!({}), &mut session, &ui)
            .expect("clear hover")
            .result,
        json!({ "line": null, "entities": [] })
    );
    assert!(matches!(
        registry
            .call("ui.source_hover", json!({ "line": 0 }), &mut session, &ui)
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));
    assert!(matches!(
        registry
            .call(
                "ui.source_hover",
                json!({ "line": 1, "extra": 1 }),
                &mut session,
                &ui,
            )
            .unwrap_err(),
        CommandError::UnknownParameter { .. }
    ));

    let scrub_preview = registry
        .call(
            "ui.source_scrub",
            json!({ "line": 2, "nth": 0, "value": 25.0, "commit": false }),
            &mut session,
            &ui,
        )
        .expect("scrub preview");
    assert_eq!(
        scrub_preview.result,
        json!({ "active": true, "line": 2, "nth": 0, "value": 25.0, "committed": false })
    );
    assert!(
        registry
            .call(
                "ui.source_scrub",
                json!({ "commit": true }),
                &mut session,
                &ui,
            )
            .is_ok()
    );
    for (bad_scrub, expect_invalid) in [
        (json!({}), false),
        (json!({ "line": 0, "value": 10.0 }), true),
        (json!({ "line": 2, "value": "nan" }), true),
    ] {
        let err = registry
            .call("ui.source_scrub", bad_scrub, &mut session, &ui)
            .unwrap_err();
        if expect_invalid {
            assert!(matches!(err, CommandError::InvalidParams(_)), "{err:?}");
        } else {
            assert!(matches!(err, CommandError::Refused(_)), "{err:?}");
        }
    }

    assert_eq!(
        registry
            .call("ui.source_scrub_cancel", json!({}), &mut session, &ui)
            .unwrap()
            .result,
        json!({ "cancelled": false })
    );
    assert_eq!(
        registry
            .call("ui.patch_accept", json!({}), &mut session, &ui)
            .unwrap()
            .result["applied"],
        json!(false)
    );
    assert_eq!(
        registry
            .call("ui.patch_reject", json!({}), &mut session, &ui)
            .unwrap()
            .result,
        json!({ "rejected": false })
    );
    assert_eq!(
        registry
            .call("ui.dismiss_refusal", json!({}), &mut session, &ui)
            .unwrap()
            .result,
        json!({ "dismissed": false })
    );

    for filter in ["all", "mutations", "refused"] {
        assert_eq!(
            registry
                .call(
                    "ui.agent_filter",
                    json!({ "filter": filter }),
                    &mut session,
                    &ui,
                )
                .unwrap()
                .result,
            json!({ "filter": filter })
        );
    }
    assert!(matches!(
        registry
            .call(
                "ui.agent_filter",
                json!({ "filter": "errors" }),
                &mut session,
                &ui,
            )
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));

    for action in ["reduce_50", "locate"] {
        assert_eq!(
            registry
                .call(
                    "ui.refusal_recover",
                    json!({ "action": action }),
                    &mut session,
                    &ui,
                )
                .unwrap()
                .result,
            json!({ "action": action, "applied": false })
        );
    }
    assert!(matches!(
        registry
            .call(
                "ui.refusal_recover",
                json!({ "action": "delete" }),
                &mut session,
                &ui,
            )
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));

    // 2. ui.agent_locate selects & frames visible target without mutating document,
    //    and refuses missing / hidden / suppressed / rolled-back / non-geometry targets.
    let located = registry
        .call(
            "ui.agent_locate",
            json!({ "target": f1 }),
            &mut session,
            &ui,
        )
        .expect("locate visible f1");
    assert_eq!(located.result, json!({ "target": f1, "selected": true }));
    assert_eq!(session.selected_feature_ids(), vec![f1.clone()]);
    assert!((session.view().camera().target().x - 50.0).abs() < 1e-3);

    assert!(matches!(
        registry
            .call(
                "ui.agent_locate",
                json!({ "target": "   " }),
                &mut session,
                &ui
            )
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));
    for bad_target in ["missing", f2.as_str(), f3.as_str(), fit_id.as_str()] {
        let err = registry
            .call(
                "ui.agent_locate",
                json!({ "target": bad_target }),
                &mut session,
                &ui,
            )
            .unwrap_err();
        assert!(
            matches!(err, CommandError::Refused(_)),
            "expected Refused for `{bad_target}`, got {err:?}"
        );
    }
    assert_eq!(
        session.selected_feature_ids(),
        vec![f1.clone()],
        "failed locate must preserve existing selection"
    );

    let doc_after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        doc_before, doc_after,
        "Wave 11 hover/scrub/patch/filter/locate/refusal commands must not mutate document"
    );
}

#[test]
fn wave11_patch_review_deltas_single_step_undo_and_load_text_undo() {
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let dir = std::env::temp_dir().join(format!("cadio-wave11-patch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");

    // 1. Base document with two boxes: f1 (10x10x10, vol=1000) and f2 (5x5x4, vol=100).
    let mut session = Session::new();
    let f1 = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 2.0, "above": 8.0 }),
            &mut session,
            &ui,
        )
        .expect("f1")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let _f2 = registry
        .call(
            "doc.create_body",
            json!({ "width": 5.0, "height": 5.0, "below": 2.0, "above": 2.0 }),
            &mut session,
            &ui,
        )
        .expect("f2")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let base_path = dir.join("base.cadio");
    registry
        .call(
            "doc.save",
            json!({ "path": base_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("save base");

    let base_doc = crate::session::program::save(&session);
    let base_text = base_doc.to_text();
    let base_digest = base_doc.digest().to_string();
    let base_rev = session.revision();
    let base_undo = session.undo_depth();

    // 2. Build a drift-free patched program file from base: modify f1 width (10 -> 20, vol 2000),
    //    delete f2, and add a cylinder f3 (radius=2, height=10, 3 faces, 3 edges).
    let mut patched = Session::new();
    registry
        .call(
            "doc.load_text",
            json!({ "text": base_text.replace("\"width\":10.0", "\"width\":20.0") }),
            &mut patched,
            &ui,
        )
        .expect("load modified base");
    registry
        .call(
            "doc.delete_feature",
            json!({ "id": _f2 }),
            &mut patched,
            &ui,
        )
        .expect("delete f2");
    registry
        .call(
            "doc.create_cylinder",
            json!({ "radius": 2.0, "height": 10.0 }),
            &mut patched,
            &ui,
        )
        .expect("add cyl f3");
    let patched_doc = crate::session::program::save(&patched);
    let patched_text = patched_doc.to_text();
    let patch_path = dir.join("patched.cadio");
    std::fs::write(&patch_path, &patched_text).expect("write patch");

    // 3. doc.patch returns enriched geometric deltas + base metadata without mutating session.
    let review = registry
        .call(
            "doc.patch",
            json!({ "path": patch_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("doc.patch")
        .result;
    assert_eq!(review["drift"], json!([]));
    assert_eq!(session.revision(), base_rev, "doc.patch must not mutate");
    assert_eq!(session.undo_depth(), base_undo);
    assert_eq!(review["base_digest"], json!(base_digest));
    assert_eq!(review["base_revision"], json!(base_rev));
    assert_eq!(review["unit"], json!("mm"));
    let expected_cyl_vol = std::f64::consts::PI * 4.0 * 10.0;
    let vol_before = review["volume_before"].as_f64().unwrap();
    let vol_after = review["volume_after"].as_f64().unwrap();
    let vol_delta = review["volume_delta"].as_f64().unwrap();
    assert!((vol_before - 1100.0).abs() < 1e-6, "before={vol_before}");
    assert!(
        (vol_after - (2000.0 + expected_cyl_vol)).abs() < 1.0,
        "after={vol_after}"
    );
    assert!((vol_delta - (vol_after - vol_before)).abs() < 1e-9);
    assert_eq!(review["faces_before"], json!(12));
    assert_eq!(review["faces_after"], json!(9));
    assert_eq!(review["faces_delta"], json!(-3));
    assert_eq!(review["edges_before"], json!(24));
    assert_eq!(review["edges_after"], json!(15));
    assert_eq!(review["edges_delta"], json!(-9));

    // 4. doc.apply_patch applies in ONE undoable step, preserving dirty=false & path,
    //    and doc.undo restores BOTH geometry AND Document Program text!
    let mut args =
        json!({"path":patch_path,"base_digest":base_digest,"expected_digest":review["digest"]});
    let applied = registry
        .call("doc.apply_patch", args.clone(), &mut session, &ui)
        .unwrap()
        .result;
    assert_eq!(applied["dirty"], json!(false));
    assert!(!session.is_dirty(), "replace_with_patch sets dirty=false");
    assert_eq!(
        session.path(),
        Some(patch_path.to_string_lossy().as_ref()),
        "replace_with_patch updates session path"
    );
    assert_eq!(session.undo_depth(), base_undo + 1);
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        patched_text
    );

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo patch");
    assert_eq!(session.features().len(), 2);
    assert_eq!(session.computed_features().len(), 2);
    assert_eq!(session.features()[0].id, f1);
    let restored_vol: f64 = session.features().iter().filter_map(|f| f.volume()).sum();
    assert!((restored_vol - 1100.0).abs() < 1e-6, "{restored_vol}");
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        base_text,
        "doc.undo after doc.apply_patch must restore Document Program text too"
    );

    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo patch");
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        patched_text
    );

    // 5. doc.load_text records ONE undoable step restoring both geometry and program text.
    let before_load_text = crate::session::program::save(&session).to_text();
    let undo_before_load = session.undo_depth();
    let edited_text = before_load_text.replace("\"width\":20.0", "\"width\":30.0");
    registry
        .call(
            "doc.load_text",
            json!({ "text": edited_text }),
            &mut session,
            &ui,
        )
        .expect("doc.load_text");
    assert_eq!(session.undo_depth(), undo_before_load + 1);
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        edited_text
    );
    let vol_edited = session.features()[0].volume().unwrap();
    assert!((vol_edited - 3000.0).abs() < 1e-6, "{vol_edited}");

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo load_text");
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        before_load_text
    );
    let vol_undone = session.features()[0].volume().unwrap();
    assert!((vol_undone - 2000.0).abs() < 1e-6, "{vol_undone}");

    // 6. Negative controls: invalid doc.load_text leaves session untouched; dirty doc.apply_patch
    //    refuses without discard and succeeds with discard: true while resetting dirty=false.
    let before_bad = (
        session.revision(),
        session.undo_depth(),
        session.features().to_vec(),
        crate::session::program::save(&session).to_text(),
    );
    let bad_load = registry
        .call(
            "doc.load_text",
            json!({ "text": before_bad.3.replace("doc.create_body", "doc.unknown_cmd") }),
            &mut session,
            &ui,
        )
        .unwrap_err();
    assert!(matches!(bad_load, CommandError::Refused(_)));
    assert_eq!(
        (
            session.revision(),
            session.undo_depth(),
            session.features().to_vec(),
            crate::session::program::save(&session).to_text(),
        ),
        before_bad
    );
    assert!(session.is_dirty(), "doc.undo left session dirty");
    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .unwrap();
    args["base_digest"] = json!(crate::session::program::save(&session).digest().to_string());
    let dirty_refused = registry
        .call("doc.apply_patch", args.clone(), &mut session, &ui)
        .unwrap_err();
    assert!(
        matches!(dirty_refused, CommandError::Refused(ref msg) if msg.contains("unsaved changes"))
    );
    args["discard"] = json!(true);
    let applied_discard = registry
        .call("doc.apply_patch", args, &mut session, &ui)
        .unwrap()
        .result;
    assert_eq!(applied_discard["dirty"], json!(false));
    assert!(!session.is_dirty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wave11_agent_entry_enrichment_and_guarded_agent_undo() {
    use crate::agent::{Host, Request};

    let registry = registry(ParamCheck::Strict);
    let mut host = Host::new();

    // 1. Read-only call: sequence=1, mutated=false, no target/created/message.
    let obs = host.call(Request {
        id: "observe.document".to_owned(),
        params: json!({}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(obs.ok);

    // 2. Body creation via doc.create_body: target=None, created=Some("f1"), locate_target=Some("f1").
    let create_box = host.call(Request {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(create_box.ok);

    // 3. Body creation via doc.fixture_add_body: created[0] fallback -> created=Some("f2").
    let create_fix = host.call(Request {
        id: "doc.fixture_add_body".to_owned(),
        params: json!({}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(create_fix.ok);

    // 4. Parametric edit with explicit id: target=Some("f1"), created=None.
    let cut_ok = host.call(Request {
        id: "doc.cut_hole".to_owned(),
        params: json!({ "id": "f1", "radius": 2.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(cut_ok.ok);

    // 5. Refusal captures exact message and mutated=false.
    let cut_refused = host.call(Request {
        id: "doc.cut_hole".to_owned(),
        params: json!({ "id": "f1", "radius": 999.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(!cut_refused.ok);

    // 6. Unknown command captures exact message and kind.
    let unknown = host.call(Request {
        id: "doc.does_not_exist".to_owned(),
        params: json!({}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(!unknown.ok);

    let journal = host.core().journal();
    assert_eq!(journal.len(), 6);
    // Newest first: sequences 6, 5, 4, 3, 2, 1.
    let e_unknown = &journal[0];
    let e_refused = &journal[1];
    let e_cut = &journal[2];
    let e_fix = &journal[3];
    let e_box = &journal[4];
    let e_obs = &journal[5];

    assert_eq!(e_obs.sequence, 1);
    assert!(e_obs.ok && !e_obs.mutated);
    assert_eq!(e_obs.target, None);
    assert_eq!(e_obs.created, None);
    assert_eq!(e_obs.locate_target(), None);
    assert_eq!(e_obs.message, None);

    assert_eq!(e_box.sequence, 2);
    assert!(e_box.ok && e_box.mutated);
    assert_eq!(e_box.target, None);
    assert_eq!(e_box.created.as_deref(), Some("f1"));
    assert_eq!(e_box.locate_target(), Some("f1"));

    assert_eq!(e_fix.sequence, 3);
    assert!(e_fix.ok && e_fix.mutated);
    assert_eq!(e_fix.target, None);
    assert_eq!(e_fix.created.as_deref(), Some("f2"));
    assert_eq!(e_fix.locate_target(), Some("f2"));

    assert_eq!(e_cut.sequence, 4);
    assert!(e_cut.ok && e_cut.mutated);
    assert_eq!(e_cut.target.as_deref(), Some("f1"));
    assert_eq!(e_cut.created, None);
    assert_eq!(e_cut.locate_target(), Some("f1"));

    assert_eq!(e_refused.sequence, 5);
    assert!(!e_refused.ok && !e_refused.mutated);
    assert_eq!(e_refused.kind.as_deref(), Some("refused"));
    assert!(e_refused.message.as_ref().is_some_and(|m| !m.is_empty()));
    assert_eq!(e_refused.target.as_deref(), Some("f1"));

    assert_eq!(e_unknown.sequence, 6);
    assert!(!e_unknown.ok && !e_unknown.mutated);
    assert_eq!(e_unknown.kind.as_deref(), Some("unknown_command"));
    assert!(
        e_unknown
            .message
            .as_deref()
            .is_some_and(|m| m.contains("doc.does_not_exist"))
    );

    // Guarded ui.agent_undo checks against the populated agent journal snapshot.
    let agent_snapshot = host.state().lock().unwrap().clone();
    let ui_with_journal = UiSnapshot {
        agent: agent_snapshot,
        ..Default::default()
    };

    // Refuses non-mutating, refused, superseded, missing, and sequence=0.
    for bad_seq in [1_u64, 3, 5, 6, 99] {
        let err = registry
            .call(
                "ui.agent_undo",
                json!({ "sequence": bad_seq }),
                host.session_mut(),
                &ui_with_journal,
            )
            .unwrap_err();
        assert!(
            matches!(err, CommandError::Refused(_)),
            "sequence={bad_seq} must refuse: {err:?}"
        );
    }
    assert!(matches!(
        registry
            .call(
                "ui.agent_undo",
                json!({ "sequence": 0 }),
                host.session_mut(),
                &ui_with_journal,
            )
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));

    // Latest reversible mutation (sequence 4: rev 2 -> 3) succeeds.
    assert_eq!(host.session().revision(), 3);
    let undone = registry
        .call(
            "ui.agent_undo",
            json!({ "sequence": 4 }),
            host.session_mut(),
            &ui_with_journal,
        )
        .expect("undo latest agent mutation");
    assert_eq!(
        undone.result,
        json!({ "sequence": 4, "command": "doc.cut_hole", "undone": true, "revision": 4 })
    );

    // Repeating ui.agent_undo on sequence 4 now refuses cleanly because revision moved to 4.
    let double_undo = registry
        .call(
            "ui.agent_undo",
            json!({ "sequence": 4 }),
            host.session_mut(),
            &ui_with_journal,
        )
        .unwrap_err();
    assert!(
        matches!(double_undo, CommandError::Refused(ref msg) if msg.contains("only the latest un-superseded mutation")),
        "unexpected error: {double_undo:?}"
    );
    assert_eq!(host.session().revision(), 4);

    // Out-of-order guard: agent applies mutation A (seq=7, rev 4 -> 5), then human edit B
    // moves revision to 6; undoing A must refuse cleanly without undoing B.
    let agent_a = host.call(Request {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": 8.0, "height": 8.0, "below": 2.0, "above": 2.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(agent_a.ok);
    let seq_a = host.core().journal()[0].sequence;
    assert_eq!(host.session().revision(), 5);

    // Human edit B directly on session moves revision to 6.
    registry
        .call(
            "doc.create_body",
            json!({ "width": 6.0, "height": 6.0, "below": 1.0, "above": 1.0 }),
            host.session_mut(),
            &UiSnapshot::default(),
        )
        .expect("human edit B");
    assert_eq!(host.session().revision(), 6);
    let features_before_guard = host.session().features().len();

    let ui_after_a = UiSnapshot {
        agent: host.state().lock().unwrap().clone(),
        ..Default::default()
    };
    let superseded = registry
        .call(
            "ui.agent_undo",
            json!({ "sequence": seq_a }),
            host.session_mut(),
            &ui_after_a,
        )
        .unwrap_err();
    assert!(
        matches!(superseded, CommandError::Refused(ref msg) if msg.contains("from rev 5 at current rev 6")),
        "unexpected error: {superseded:?}"
    );
    assert_eq!(host.session().revision(), 6);
    assert_eq!(host.session().features().len(), features_before_guard);
}

#[test]
fn wave12_async_rebuild_commands_schemas_off_tile_and_scoped_commands_invariant() {
    use crate::session::Group;

    let registry = registry(ParamCheck::Strict);
    let mut session = Session::new();
    let ui = UiSnapshot::default();

    for id in ["ui.rebuild_async", "ui.rebuild_cancel"] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("Wave 12 command `{id}` missing"));
        assert!(!cmd.on_tile, "`{id}` must be off_tile");
        assert!(!cmd.records, "`{id}` must not record");
        assert_eq!(cmd.group, Group::System, "group mismatch for `{id}`");
        let params_schema = cmd.params_schema();
        assert_eq!(
            params_schema
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` params schema must be closed: {params_schema}"
        );
        assert!(
            crate::agent::policy::path_properties(&params_schema).is_empty(),
            "`{id}` must declare zero file-path schema fields: {params_schema}"
        );
        assert_eq!(
            cmd.result_schema()
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` result schema must be closed"
        );
    }

    let reviewed = reviewed_scoped_commands();
    assert_eq!(crate::agent::policy::scoped_commands(&registry), reviewed);

    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    let rebuild_ok = registry
        .call(
            "ui.rebuild_async",
            json!({ "delay_ms": 99_999 }),
            &mut session,
            &ui,
        )
        .expect("ui.rebuild_async");
    assert_eq!(
        rebuild_ok.result,
        json!({ "accepted": true, "generation": 0, "total": 0, "delay_ms": 5000 })
    );

    for bad in [
        json!({ "text": "   \t\n" }),
        json!({ "text": "not valid cadio" }),
        json!({ "text": "# cadio-document 2\n! id d\n! name t\n! units mm\n+ h1 doc.unknown_cmd {}\n" }),
        json!({ "unknown": true }),
    ] {
        assert!(
            registry
                .call("ui.rebuild_async", bad.clone(), &mut session, &ui)
                .is_err(),
            "negative control should refuse: {bad}"
        );
    }

    let cancel_idle = registry
        .call("ui.rebuild_cancel", json!({}), &mut session, &ui)
        .expect("idle ui.rebuild_cancel");
    assert_eq!(
        cancel_idle.result,
        json!({ "cancelled": false, "generation": null })
    );
    assert!(
        registry
            .call(
                "ui.rebuild_cancel",
                json!({ "extra": 1 }),
                &mut session,
                &ui
            )
            .is_err()
    );

    let observe_none = registry
        .call("observe.ui", json!({}), &mut session, &ui)
        .expect("observe.ui null rebuild");
    assert_eq!(observe_none.result["rebuild"], json!(null));

    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        before, after,
        "headless ui.rebuild_* must not mutate session"
    );
}

#[test]
fn wave13_set_constraints_schema_off_tile_selection_and_scoped_commands_invariant() {
    use crate::session::Group;

    let registry = registry(ParamCheck::Strict);
    let mut session = Session::new();
    let ui = UiSnapshot::default();

    let cmd = registry
        .get("doc.set_constraints")
        .expect("doc.set_constraints registered");
    assert!(cmd.records, "`doc.set_constraints` must be recorded");
    assert_eq!(cmd.selection_param, Some("id"));
    assert!(!cmd.on_tile, "`doc.set_constraints` must be off_tile");
    assert_eq!(cmd.group, Group::Modify);

    let params_schema = cmd.params_schema();
    assert_eq!(
        params_schema
            .get("additionalProperties")
            .and_then(|v| v.as_bool()),
        Some(false),
        "`doc.set_constraints` params schema must be closed: {params_schema}"
    );
    assert!(
        crate::agent::policy::path_properties(&params_schema).is_empty(),
        "`doc.set_constraints` must declare zero file-path schema fields: {params_schema}"
    );
    assert!(cmd.result_schema().is_object());

    let reviewed = reviewed_scoped_commands();
    assert_eq!(crate::agent::policy::scoped_commands(&registry), reviewed);

    registry
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "xy",
                "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]],
                "below": 2.0,
                "above": 2.0,
            }),
            &mut session,
            &ui,
        )
        .expect("profile f1");

    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    let unknown_param = registry
        .call(
            "doc.set_constraints",
            json!({ "id": "f1", "constraints": [], "extra": true }),
            &mut session,
            &ui,
        )
        .expect_err("unknown param refused");
    assert!(matches!(
        unknown_param,
        CommandError::UnknownParameter { .. }
    ));

    for bad in [
        json!({ "id": "f1" }),
        json!({ "id": "f1", "constraints": [{ "kind": "unknown_kind", "segment": 0 }] }),
        json!({ "id": "f1", "constraints": [{ "kind": "horizontal", "segment": 0, "bogus": 1 }] }),
    ] {
        let err = registry
            .call("doc.set_constraints", bad.clone(), &mut session, &ui)
            .expect_err("invalid schema payload refused");
        assert!(
            matches!(err, CommandError::InvalidParams(_)),
            "expected InvalidParams for {bad}, got {err:?}"
        );
    }

    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        before, after,
        "negative controls must leave session untouched"
    );
}
