//! Public-interface TDD integration tests for Wave 13A:
//! pure-Rust 9-constraint solver promotion, `Feature::sketch_constraints`,
//! recorded closed-schema `doc.set_constraints`, replay/`ui.rebuild_async`,
//! `doc.compare`/`doc.patch`/`doc.apply_patch`, and 1-step undo coalescing.

use cadio_app::session::rebuild::{RebuildScheduler, replay_document_cancellable};
use cadio_app::session::sketch_constraints::{
    ArcTarget, ConstraintKind, ConstraintStatus, SketchConstraint, solve_constraints,
    validate_persisted_constraint,
};
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_model::{Document, Point2, Segment};
use serde_json::json;

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "cadio-wave13a-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn create_skewed_rect_profile(
    registry: &Registry,
    session: &mut Session,
    ui: &UiSnapshot,
) -> String {
    let outcome = registry
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "xy",
                "points": [[0.0, 0.0], [35.0, 2.0], [37.0, 18.0], [-2.0, 16.0]],
                "below": 5.0,
                "above": 5.0,
            }),
            session,
            ui,
        )
        .expect("create skewed profile");
    outcome.result["id"]
        .as_str()
        .expect("created feature id")
        .to_owned()
}

fn rect_pin_constraints(width: f64, height: f64) -> Vec<SketchConstraint> {
    vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: width,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: height,
        }),
    ]
}

fn point_to_line_dist(p: Point2, a: Point2, b: Point2) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = dx.hypot(dy);
    ((p.x - a.x) * dy - (p.y - a.y) * dx).abs() / len
}

#[test]
fn pinned_rect_constraints_persist_into_cadio_text_and_rebuild_3d_solid() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let id = create_skewed_rect_profile(&registry, &mut session, &ui);
    let constraints = rect_pin_constraints(40.0, 20.0);

    let outcome = registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": constraints }),
            &mut session,
            &ui,
        )
        .expect("doc.set_constraints succeeds");

    assert_eq!(outcome.result["id"], json!("f1"));
    assert_eq!(
        outcome.result["constraints"].as_array().map(Vec::len),
        Some(7)
    );
    assert_eq!(session.sketch_constraints("f1"), constraints.as_slice());

    // 40 x 20 x 10 solid -> volume 8000, surface area 2800.
    let f1 = &session.features()[0];
    let vol = f1.volume().expect("3D body volume");
    let area = f1.area().expect("3D body area");
    assert!((vol - 8000.0).abs() < 1e-3, "expected 8000.0, got {vol}");
    assert!((area - 2800.0).abs() < 1e-3, "expected 2800.0, got {area}");

    // `observe.document` exposes tagged JSON constraints cleanly.
    let doc_obs = registry
        .call("observe.document", json!({}), &mut session, &ui)
        .expect("observe.document")
        .result;
    let obs_constraints = doc_obs["features"][0]["constraints"]
        .as_array()
        .expect("constraints published in observe.document");
    assert_eq!(obs_constraints.len(), 7);
    assert_eq!(
        obs_constraints[0],
        json!({"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0})
    );
    assert_eq!(
        obs_constraints[5],
        json!({"kind": "distance", "a": 0, "b": 1, "value": 40.0})
    );

    // Canonical `.cadio` text stores readable tagged JSON `doc.set_constraints` with `target: ["f1"]`.
    let text = program::save(&session).to_text();
    assert!(
        text.contains("+ h2 doc.set_constraints "),
        "canonical text must record doc.set_constraints: {text}"
    );
    assert!(
        text.contains("\"kind\":\"fixed\""),
        "canonical text must use flat tagged JSON: {text}"
    );
    assert!(
        text.contains("\"kind\":\"distance\""),
        "canonical text must tag distance constraint: {text}"
    );
    assert!(
        text.contains("-> {\"target\":[\"f1\"]}"),
        "canonical text must record target f1: {text}"
    );

    // Editing another parameter via `doc.set_params` preserves `sketch_constraints`.
    registry
        .call(
            "doc.set_params",
            json!({ "id": "f1", "params": { "above": 15.0 } }),
            &mut session,
            &ui,
        )
        .expect("doc.set_params preserves constraints");
    assert_eq!(session.sketch_constraints("f1"), constraints.as_slice());
    let updated_vol = session.features()[0].volume().expect("updated volume");
    assert!(
        (updated_vol - 16000.0).abs() < 1e-3,
        "expected 16000.0 after depth change, got {updated_vol}"
    );
}

#[test]
fn save_open_load_text_replay_and_async_rebuild_restore_constraints_and_identical_solid() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let dir = temp_dir("roundtrip");
    let path = dir.join("constrained.cadio");
    let path_str = path.to_string_lossy().into_owned();

    let mut session = Session::new();
    let id = create_skewed_rect_profile(&registry, &mut session, &ui);
    let constraints = rect_pin_constraints(40.0, 20.0);
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": constraints }),
            &mut session,
            &ui,
        )
        .expect("attach rect constraints");

    // Second profile with arc + ProjectedCircle concentric constraint to verify
    // persisted validation succeeds without active UI projection buffer.
    let (slot_pts, slot_arcs) = cadio_app::session::sketch_constraints::slot_profile(
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 0.0),
        2.0,
    )
    .expect("slot loop");
    let slot_id = registry
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "xy",
                "points": slot_pts.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
                "arcs": slot_arcs.iter().map(|(a, t)| json!({"after": a, "through": [t.x, t.y]})).collect::<Vec<_>>(),
                "below": 2.0,
                "above": 2.0,
            }),
            &mut session,
            &ui,
        )
        .expect("slot profile")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let slot_constraints = vec![SketchConstraint::new(ConstraintKind::Concentric {
        a: 1,
        b: ArcTarget::ProjectedCircle {
            index: 0,
            center: Point2::new(12.0, 4.0),
        },
    })];
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": slot_id, "constraints": slot_constraints }),
            &mut session,
            &ui,
        )
        .expect("persisted projected circle concentric succeeds");

    program::with_data_dir(&dir, || {
        registry
            .call("doc.save", json!({ "path": path_str }), &mut session, &ui)
            .expect("doc.save");
    });
    let saved_text = std::fs::read_to_string(&path).expect("read saved .cadio");
    let expected_doc = registry
        .call("observe.document", json!({}), &mut session, &ui)
        .expect("observe.document")
        .result;

    // 1. Fresh Session via `doc.open`
    let mut opened = Session::new();
    program::with_data_dir(&dir, || {
        registry
            .call(
                "doc.open",
                json!({ "path": path.to_string_lossy() }),
                &mut opened,
                &ui,
            )
            .expect("doc.open");
    });

    // 2. Fresh Session via `doc.load_text`
    let mut loaded = Session::new();
    registry
        .call(
            "doc.load_text",
            json!({ "text": saved_text }),
            &mut loaded,
            &ui,
        )
        .expect("doc.load_text");

    // 3. `program::replay`
    let parsed = Document::parse(&saved_text).expect("Document::parse");
    let mut replayed = program::replay(&registry, &parsed).expect("program::replay");

    // 4. `ui.rebuild_async` + `RebuildScheduler` + `Session::apply_evaluated`
    let mut scheduler = RebuildScheduler::new();
    let generation = scheduler.submit(parsed.clone(), 0);
    let completion = loop {
        if let Some(c) = scheduler.poll() {
            break c;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert_eq!(completion.generation, generation);
    let evaluated = completion.outcome.expect("background rebuild succeeds");
    let mut async_session = Session::new();
    async_session.apply_evaluated(evaluated);

    for (label, candidate) in [
        ("doc.open", &mut opened),
        ("doc.load_text", &mut loaded),
        ("program::replay", &mut replayed),
        ("apply_evaluated", &mut async_session),
    ] {
        assert_eq!(
            candidate.sketch_constraints("f1"),
            session.sketch_constraints("f1"),
            "{label}: f1 constraints mismatch"
        );
        assert_eq!(
            candidate.sketch_constraints("f2"),
            session.sketch_constraints("f2"),
            "{label}: f2 constraints mismatch"
        );
        let obs = registry
            .call("observe.document", json!({}), candidate, &ui)
            .expect("observe")
            .result;
        assert_eq!(
            obs["features"][0]["constraints"], expected_doc["features"][0]["constraints"],
            "{label}: observe.document f1 constraints mismatch"
        );
        for idx in 0..2 {
            let orig = &session.features()[idx];
            let got = &candidate.features()[idx];
            assert!(
                (orig.volume().unwrap() - got.volume().unwrap()).abs() < 1e-6,
                "{label}: volume mismatch for feature {idx}"
            );
            assert!(
                (orig.area().unwrap() - got.area().unwrap()).abs() < 1e-6,
                "{label}: area mismatch for feature {idx}"
            );
            assert_eq!(orig.face_count(), got.face_count(), "{label}: faces");
            assert_eq!(orig.edge_count(), got.edge_count(), "{label}: edges");
            assert_eq!(orig.vertex_count(), got.vertex_count(), "{label}: vertices");
        }
    }

    // Also verify `replay_document_cancellable` preserves constraints directly.
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sink = cadio_app::session::rebuild::RebuildSink::new_for_test(1, cancel);
    let cancellable =
        replay_document_cancellable(&registry, &parsed, &sink, 0).expect("cancellable replay");
    assert_eq!(
        cancellable.sketch_constraints("f1"),
        session.sketch_constraints("f1")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overconstrained_invalid_geometry_or_non_profile_set_constraints_refuses_atomically() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let profile_id = create_skewed_rect_profile(&registry, &mut session, &ui);
    let baseline = rect_pin_constraints(40.0, 20.0);
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": profile_id, "constraints": baseline }),
            &mut session,
            &ui,
        )
        .expect("baseline constraints");

    let box_id = registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .expect("create box")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cyl_id = registry
        .call("doc.create_cylinder", json!({}), &mut session, &ui)
        .expect("create cylinder")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let fix_id = registry
        .call("doc.fixture_add_body", json!({}), &mut session, &ui)
        .expect("create fixture")
        .result["created"][0]
        .as_str()
        .unwrap()
        .to_owned();

    let snapshot = (
        session.features().to_vec(),
        session.sketch_constraints(&profile_id).to_vec(),
        session.revision(),
        session.undo_depth(),
        session.is_dirty(),
        session.program().to_vec(),
    );

    // 1. Unknown feature ID
    assert!(
        registry
            .call(
                "doc.set_constraints",
                json!({ "id": "missing", "constraints": [] }),
                &mut session,
                &ui,
            )
            .is_err()
    );

    // 2. Non-profile features (`doc.create_body`, `doc.create_cylinder`, fixture)
    for bad_id in [&box_id, &cyl_id, &fix_id] {
        assert!(
            registry
                .call(
                    "doc.set_constraints",
                    json!({ "id": bad_id, "constraints": [] }),
                    &mut session,
                    &ui,
                )
                .is_err(),
            "non-profile `{bad_id}` must refuse"
        );
    }

    // 3. Over-constrained conflict
    assert!(
        registry
            .call(
                "doc.set_constraints",
                json!({
                    "id": profile_id,
                    "constraints": [
                        {"kind": "horizontal", "segment": 0},
                        {"kind": "vertical", "segment": 0},
                        {"kind": "distance", "a": 0, "b": 1, "value": 10.0}
                    ]
                }),
                &mut session,
                &ui,
            )
            .is_err()
    );

    // 4. Out-of-bounds / incompatible constraints
    for bad_constraint in [
        json!({"kind": "horizontal", "segment": 99}),
        json!({"kind": "distance", "a": 0, "b": 1, "value": -5.0}),
        json!({"kind": "fixed", "vertex": 99, "x": 0.0, "y": 0.0}),
        json!({"kind": "parallel", "a": 0, "b": 0}),
        json!({"kind": "tangent", "line": 0, "arc": 1}), // segment 1 is straight
    ] {
        assert!(
            registry
                .call(
                    "doc.set_constraints",
                    json!({ "id": profile_id, "constraints": [bad_constraint] }),
                    &mut session,
                    &ui,
                )
                .is_err(),
            "invalid constraint {bad_constraint} must refuse"
        );
    }

    // 5. Solved geometry forming a self-crossing bowtie (`Fixed` forces vertex 1 across vertex 2)
    assert!(
        registry
            .call(
                "doc.set_constraints",
                json!({
                    "id": profile_id,
                    "constraints": [
                        {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
                        {"kind": "fixed", "vertex": 1, "x": 20.0, "y": 20.0},
                        {"kind": "fixed", "vertex": 2, "x": 20.0, "y": 0.0},
                        {"kind": "fixed", "vertex": 3, "x": 0.0, "y": 20.0}
                    ]
                }),
                &mut session,
                &ui,
            )
            .is_err(),
        "self-crossing profile must refuse before checkpoint"
    );

    let after = (
        session.features().to_vec(),
        session.sketch_constraints(&profile_id).to_vec(),
        session.revision(),
        session.undo_depth(),
        session.is_dirty(),
        session.program().to_vec(),
    );
    assert_eq!(after, snapshot, "all refusals must leave Session untouched");
}

#[test]
fn doc_compare_patch_and_apply_patch_reflect_constraint_driven_3d_changes() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let dir = temp_dir("compare-patch");
    let base_path = dir.join("base.cadio");
    let patch_path = dir.join("patch.cadio");
    let base_str = base_path.to_string_lossy().into_owned();
    let patch_str = patch_path.to_string_lossy().into_owned();

    // Base session: 40 x 20 x 10 pinned rectangle (volume 8000).
    let mut base = Session::new();
    let id = create_skewed_rect_profile(&registry, &mut base, &ui);
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": rect_pin_constraints(40.0, 20.0) }),
            &mut base,
            &ui,
        )
        .expect("base constraints");
    program::with_data_dir(&dir, || {
        registry
            .call("doc.save", json!({ "path": base_str }), &mut base, &ui)
            .expect("save base");
    });

    // Compare against base when no constraints changed -> unchanged.
    let same = program::with_data_dir(&dir, || {
        registry
            .call("doc.compare", json!({ "path": base_str }), &mut base, &ui)
            .expect("compare same")
            .result
    });
    assert_eq!(same["unchanged"], json!(true));

    // Modify Distance constraint 40 -> 50 (volume becomes 50 x 20 x 10 = 10000).
    let mut modified = base.clone_document();
    modified.set_recording(true);
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": rect_pin_constraints(50.0, 20.0) }),
            &mut modified,
            &ui,
        )
        .expect("update distance constraint to 50.0");
    std::fs::write(&patch_path, program::save(&modified).to_text()).expect("write patch");

    // 1. `doc.compare` emits `"constraints"` delta and added volume 2000.
    let cmp = program::with_data_dir(&dir, || {
        registry
            .call(
                "doc.compare",
                json!({ "path": base_str }),
                &mut modified,
                &ui,
            )
            .expect("doc.compare")
            .result
    });
    assert_eq!(cmp["unchanged"], json!(false));
    let changed = cmp["changed"].as_array().expect("changed array");
    assert!(
        changed
            .iter()
            .any(|row| row["id"] == json!("f1") && row["parameter"] == json!("constraints")),
        "doc.compare must emit `constraints` delta: {cmp}"
    );
    let volumes = cmp["volumes"].as_array().expect("volumes");
    let added = volumes[0]["added"].as_f64().unwrap();
    let uncertainty = volumes[0]["uncertainty"].as_f64().unwrap_or(1e-3);
    assert!(
        added > 1800.0 && (added - 2000.0).abs() <= uncertainty + 1e-3,
        "expected added volume near 2000 within uncertainty {uncertainty}, got {cmp}"
    );

    // 2. `doc.patch` on base session computes non-zero `volume_delta` and lists `constraints` change.
    let review = program::with_data_dir(&dir, || {
        registry
            .call("doc.patch", json!({ "path": patch_str }), &mut base, &ui)
            .expect("doc.patch")
            .result
    });
    assert!(
        (review["volume_before"].as_f64().unwrap() - 8000.0).abs() < 1e-3,
        "{review}"
    );
    assert!(
        (review["volume_after"].as_f64().unwrap() - 10000.0).abs() < 1e-3,
        "{review}"
    );
    assert!(
        (review["volume_delta"].as_f64().unwrap() - 2000.0).abs() < 1e-3,
        "{review}"
    );

    // 2b. In-place `.cadio` text edit on `h2` (`"value":40.0` -> `"value":50.0`) surfaces
    //     `parameter == "constraints"` change and exact `volume_delta == 2000.0` in `doc.patch`.
    let edited_patch_path = dir.join("edited_patch.cadio");
    let base_text = std::fs::read_to_string(&base_path).expect("read base.cadio");
    let edited_text = base_text.replacen("\"value\":40.0", "\"value\":50.0", 1);
    assert_ne!(edited_text, base_text);
    std::fs::write(&edited_patch_path, edited_text).expect("write edited_patch");
    let edited_review = program::with_data_dir(&dir, || {
        registry
            .call(
                "doc.patch",
                json!({ "path": edited_patch_path.to_string_lossy() }),
                &mut base,
                &ui,
            )
            .expect("doc.patch in-place edit")
            .result
    });
    assert!(
        edited_review["changes"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| {
                row["kind"] == json!("changed") && row["parameter"] == json!("constraints")
            })),
        "expected `constraints` change in in-place patch review: {edited_review}"
    );
    assert!(
        (edited_review["volume_delta"].as_f64().unwrap() - 2000.0).abs() < 1e-3,
        "{edited_review}"
    );

    // 3. `doc.apply_patch` updates base session's 3D solid and persisted constraints.
    program::with_data_dir(&dir, || {
        registry
            .call(
                "doc.apply_patch",
                json!({"path":patch_str,"base_digest":review["base_digest"],"expected_digest":review["digest"],"discard":true}),
                &mut base,
                &ui,
            )
            .expect("doc.apply_patch")
    });
    let applied_vol = base.features()[0].volume().expect("applied volume");
    assert!((applied_vol - 10000.0).abs() < 1e-3);
    assert_eq!(
        base.sketch_constraints("f1"),
        rect_pin_constraints(50.0, 20.0).as_slice()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parallel_perpendicular_and_tangent_drive_3d_geometry_within_tolerance() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Parallel + Perpendicular + Fixed + Distance on skewed quad -> exact 12 x 5 x 10 solid.
    let rect_id = create_skewed_rect_profile(&registry, &mut session, &ui);
    let pp_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 2 }),
        SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 }),
        SketchConstraint::new(ConstraintKind::Perpendicular { a: 2, b: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 12.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: 5.0,
        }),
    ];
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": rect_id, "constraints": pp_constraints }),
            &mut session,
            &ui,
        )
        .expect("parallel + perpendicular converge");
    let rect_vol = session.features()[0].volume().expect("rect volume");
    assert!(
        (rect_vol - 600.0).abs() < 1e-3,
        "expected 12x5x10=600.0, got {rect_vol}"
    );

    // 2. Tangent on perturbed line + arc contour:
    // Line segment 0 from (0, 0) to (6, 0.5), arc segment 1 from (6, 0.5) to (6, 4.0)
    // through (7.2, 2.25) (sagitta 1.2 < half-chord 1.75 so sweep < pi),
    // line 2 from (6, 4.0) to (0, 4.0), line 3 from (0, 4.0) to (0, 0).
    let slot_id = registry
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "xy",
                "points": [[0.0, 0.0], [6.0, 0.5], [6.0, 4.0], [0.0, 4.0]],
                "arcs": [{ "after": 1, "through": [7.2, 2.25] }],
                "below": 2.0,
                "above": 2.0,
            }),
            &mut session,
            &ui,
        )
        .expect("arch profile")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let tan_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 }),
    ];
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": slot_id, "constraints": tan_constraints }),
            &mut session,
            &ui,
        )
        .expect("tangent constraint converges and rebuilds 3D solid");

    let feature = &session.features()[1];
    let recipe = feature.recipe.as_ref().expect("recipe");
    let pts: Vec<Point2> = recipe.params["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Point2::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap()))
        .collect();
    let through = Point2::new(
        recipe.params["arcs"][0]["through"][0].as_f64().unwrap(),
        recipe.params["arcs"][0]["through"][1].as_f64().unwrap(),
    );
    let Segment::Arc { centre, radius, .. } =
        Segment::arc_through(pts[1], through, pts[2]).expect("valid arc")
    else {
        panic!("segment 1 should be an arc");
    };
    let clearance = (point_to_line_dist(centre, pts[0], pts[1]) - radius).abs();
    assert!(
        clearance < 1e-6,
        "tangent clearance must be < 1e-6, got {clearance}"
    );
    assert!(feature.volume().expect("3D tangent body volume") > 0.0);
}

#[test]
fn clearing_constraints_with_empty_vec_clears_and_omits_from_observe() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let id = create_skewed_rect_profile(&registry, &mut session, &ui);
    let constraints = rect_pin_constraints(40.0, 20.0);
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": constraints }),
            &mut session,
            &ui,
        )
        .expect("set constraints");

    let obs_before = registry
        .call("observe.document", json!({}), &mut session, &ui)
        .expect("observe")
        .result;
    assert!(obs_before["features"][0].get("constraints").is_some());

    let depth_before_clear = session.undo_depth();
    let cleared = registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": [] }),
            &mut session,
            &ui,
        )
        .expect("clear constraints");
    assert!(cleared.result.get("constraints").is_none());
    assert!(session.sketch_constraints(&id).is_empty());
    assert_eq!(session.undo_depth(), depth_before_clear + 1);

    let obs_after = registry
        .call("observe.document", json!({}), &mut session, &ui)
        .expect("observe")
        .result;
    assert!(
        obs_after["features"][0].get("constraints").is_none(),
        "empty constraints must omit `constraints` key: {obs_after}"
    );

    // Clearing again when already empty adds no checkpoint and does not bump revision.
    let rev_cleared = session.revision();
    let depth_cleared = session.undo_depth();
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": [] }),
            &mut session,
            &ui,
        )
        .expect("idempotent clear");
    assert_eq!(session.undo_depth(), depth_cleared);
    assert_eq!(session.revision(), rev_cleared);

    // Undo restores cleared constraints.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo clear");
    assert_eq!(session.sketch_constraints(&id), constraints.as_slice());
}

#[test]
fn coalesce_last_undo_step_collapses_profile_plus_constraints_into_single_undo() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    assert!(
        !session.coalesce_last_undo_step(),
        "empty undo stack cannot coalesce"
    );

    let id = create_skewed_rect_profile(&registry, &mut session, &ui);
    assert_eq!(session.undo_depth(), 1);
    assert!(
        !session.coalesce_last_undo_step(),
        "single undo entry must not coalesce"
    );

    let constraints = rect_pin_constraints(40.0, 20.0);
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": constraints }),
            &mut session,
            &ui,
        )
        .expect("set constraints");
    assert_eq!(session.undo_depth(), 2);
    let rev_before_coalesce = session.revision();

    assert!(session.coalesce_last_undo_step());
    assert_eq!(session.undo_depth(), 1);
    assert_eq!(session.revision(), rev_before_coalesce);
    assert_eq!(session.program().len(), 2, "program retains both records");

    // 1 `doc.undo` removes BOTH `f1` and its constraints.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("single undo");
    assert!(session.features().is_empty());
    assert_eq!(session.undo_depth(), 0);
    assert_eq!(session.redo_depth(), 1);
    assert!(session.program().is_empty());
    assert!(session.revision() > rev_before_coalesce);

    // `doc.redo` restores BOTH `f1` and its constraints and program records.
    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("single redo");
    assert_eq!(session.features().len(), 1);
    assert_eq!(session.sketch_constraints(&id), constraints.as_slice());
    assert_eq!(session.program().len(), 2);

    // Also verify `doc.set_params` + `doc.set_constraints` coalesces into 1 undo step.
    registry
        .call(
            "doc.set_params",
            json!({ "id": id, "params": { "above": 15.0 } }),
            &mut session,
            &ui,
        )
        .expect("set_params");
    let updated = rect_pin_constraints(50.0, 20.0);
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": updated }),
            &mut session,
            &ui,
        )
        .expect("set_constraints updated");
    assert_eq!(session.undo_depth(), 3);
    assert!(session.coalesce_last_undo_step());
    assert_eq!(session.undo_depth(), 2);

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("single undo of edit");
    assert_eq!(session.sketch_constraints(&id), constraints.as_slice());
    assert!((session.features()[0].volume().unwrap() - 8000.0).abs() < 1e-3);

    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("single redo of edit");
    assert_eq!(session.sketch_constraints(&id), updated.as_slice());
    assert!((session.features()[0].volume().unwrap() - 20000.0).abs() < 1e-3);

    // Sanity check persisted validation handles ProjectedCircle without UI buffer.
    let mut pts = vec![Point2::new(0.0, 0.0), Point2::new(4.0, 0.0)];
    let mut arcs = vec![(0, Point2::new(2.0, 2.0)), (1, Point2::new(2.0, -2.0))];
    let pc = ConstraintKind::Concentric {
        a: 0,
        b: ArcTarget::ProjectedCircle {
            index: 9,
            center: Point2::new(3.0, 1.0),
        },
    };
    assert!(validate_persisted_constraint(pc, &pts, &arcs).is_ok());
    let rep = solve_constraints(&mut pts, &mut arcs, &[SketchConstraint::new(pc)], &[], None);
    assert_eq!(rep.status, ConstraintStatus::UnderConstrained(rep.dof));
    assert!(rep.residual < 1e-6);
}
