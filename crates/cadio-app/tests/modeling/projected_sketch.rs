//! End-to-end projected sketch dependencies across document edits and replay.

use cadio_app::session::{CommandError, Registry, Session};
use serde_json::json;

use super::support::{TempDirGuard, call_session, strict_registry};

#[test]
fn an_outline_follows_its_projected_edge_after_a_source_edit_and_reopen() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("projected-sketch");
    let saved = tmp.path("linked-sketch.cadio");
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();

    let edge_index = projected_triangle(&registry, &mut session, "f1");

    check_projected_edge(&registry, &mut session, "f1", edge_index, "f2");
    call_session(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f2","x":3.0}),
    )
    .unwrap();
    check_projected_edge(&registry, &mut session, "f1", edge_index, "f2");

    let edit = |session: &mut Session, width| {
        call_session(
            &registry,
            session,
            "doc.set_params",
            json!({"id":"f1","params":{"width":width}}),
        )
        .unwrap()
    };
    let expect_prism = |session: &Session, volume: f64| {
        assert!((session.features()[1].volume().unwrap() - volume).abs() < 1e-8);
    };

    edit(&mut session, 30.0);
    expect_prism(&session, 150.0);
    call_session(&registry, &mut session, "doc.save", json!({"path":saved})).unwrap();

    let mut reopened = Session::new();
    call_session(&registry, &mut reopened, "doc.open", json!({"path":saved})).unwrap();
    expect_prism(&reopened, 150.0);
    edit(&mut reopened, 24.0);
    expect_prism(&reopened, 120.0);
    check_projected_edge(&registry, &mut reopened, "f1", edge_index, "f2");
    let revision = reopened.revision();
    let error = call_session(
        &registry,
        &mut reopened,
        "doc.place",
        json!({"id":"f1","roll":90.0}),
    )
    .expect_err("a collapsed source edge refuses the whole edit");
    assert!(matches!(error, CommandError::Refused(_)), "{error}");
    assert_eq!(reopened.revision(), revision);
    assert_eq!(reopened.features()[0].placement.roll, 0.0);
    expect_prism(&reopened, 120.0);
    let blocked = call_session(
        &registry,
        &mut reopened,
        "doc.delete_feature",
        json!({"id":"f1"}),
    )
    .expect_err("a referenced source cannot disappear");
    assert!(blocked.to_string().contains("sketch `f2`"), "{blocked}");
    assert_eq!(reopened.revision(), revision);
    let step = tmp.path("projected.step");
    call_session(
        &registry,
        &mut reopened,
        "doc.export_step",
        json!({"id":"f2","path":step}),
    )
    .unwrap();
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let checked = std::process::Command::new(reader)
            .arg(&step)
            .args(["5", "120"])
            .status()
            .unwrap();
        assert!(
            checked.success(),
            "projected sketch must export a valid 120 mm³ solid"
        );
    }
}

/// Check both the projection query and the solid actually built from the sketch.
fn check_projected_edge(
    registry: &Registry,
    session: &mut Session,
    entity: &str,
    edge: usize,
    profile: &str,
) -> f64 {
    let reply = call_session(
        registry,
        session,
        "sketch.project_edge",
        json!({"entity":entity,"edge":edge}),
    )
    .unwrap();
    let endpoints: [cadio_model::Point2; 2] =
        serde_json::from_value(reply["link"]["points"].clone()).unwrap();
    let outline = session.document_feature(profile).unwrap();
    let vertices = &outline.body.as_ref().unwrap().vertices;
    for endpoint in endpoints {
        assert!(
            vertices.iter().any(|vertex| {
                let p = outline.placement.apply(vertex.point);
                (endpoint.x - p.x).hypot(endpoint.y - p.y) < 1e-8
            }),
            "missing projected point {endpoint:?}"
        );
    }
    (endpoints[0].x + endpoints[1].x) / 2.
}

fn projected_triangle(registry: &Registry, session: &mut Session, source: &str) -> usize {
    projected_triangle_on(registry, session, source, None)
}

fn projected_triangle_on(
    registry: &Registry,
    session: &mut Session,
    source: &str,
    plane: Option<&str>,
) -> usize {
    let (edge_index, outline) = create_projected_triangle(registry, session, source, plane);
    call_session(
        registry,
        session,
        "doc.set_constraints",
        json!({
            "id":outline["id"], "constraints":[{"kind":"horizontal","segment":0}]
        }),
    )
    .unwrap();

    edge_index
}

fn create_projected_triangle(
    registry: &Registry,
    session: &mut Session,
    source: &str,
    plane: Option<&str>,
) -> (usize, serde_json::Value) {
    let (edge_index, link, [a, b]) = (0..12)
        .find_map(|edge| {
            let result = call_session(
                registry,
                session,
                "sketch.project_edge",
                json!({"entity":source,"edge":edge,"plane":plane}),
            )
            .ok()?;
            let points: [cadio_model::Point2; 2] =
                serde_json::from_value(result["link"]["points"].clone()).ok()?;
            ((points[0].distance(points[1]) - 20.0).abs() < 1e-9)
                .then(|| (edge, result["link"].clone(), points))
        })
        .expect("headless projection of a 20 mm edge");
    let normal = [(a.y - b.y) / 20.0, (b.x - a.x) / 20.0];
    let tip = [a.x + normal[0] * 5.0, a.y + normal[1] * 5.0];
    let outline = call_session(
        registry,
        session,
        "doc.create_profile",
        json!({
            "points": [[a.x,a.y],[b.x,b.y],tip],
            "plane": plane,
            "projections": [{"entity":source,"edge":link["edge"],"vertices":[0,1]}],
            "below": 1.0, "above": 1.0
        }),
    )
    .unwrap();
    assert!((outline["volume"].as_f64().unwrap() - 100.0).abs() < 1e-8);
    (edge_index, outline)
}

fn expect_drivers(registry: &Registry, session: &mut Session, id: &str, names: &[&str]) {
    call_session(
        registry,
        session,
        "select.face",
        json!({"entity":id,"index":0}),
    )
    .unwrap();
    let expected =
        (!names.is_empty()).then(|| (id.to_owned(), names.iter().map(|n| n.to_string()).collect()));
    assert_eq!(session.selected_body_inputs(), expected, "{id}");
}

#[test]
fn sections_and_patterns_use_the_mates_active_when_they_read_a_placement() {
    let registry = strict_registry();
    let mut session = suppressed_parent_with_projected_child(&registry, 2.);
    let mut run =
        |command: &str, params| call_session(&registry, &mut session, command, params).unwrap();
    // The first loft predates the profile move. The circular pattern and extrusion see the active mate.
    run("doc.place", json!({"id":"f3","y":1}));
    run(
        "doc.loft",
        json!({"sections":[{"feature":"f3"},{"feature":"f3","at":8}]}),
    );
    run(
        "doc.pattern_linear",
        json!({"definition":"f1","direction":[1,0,0],"spacing":30,"count":2}),
    );
    run("doc.set_suppressed", json!({"id":"f2","suppressed":false}));
    run(
        "doc.extrude_to_limit",
        json!({"profile":"f3","offset":6,"at":15}),
    );
    run(
        "doc.pattern_circular",
        json!({"definition":"f1","origin":[0,0,0],"axis":[0,0,1],"angle_degrees":180,"count":2}),
    );
    for (name, target, value) in [
        ("initial_y", "h2.y", "1"),
        ("profile_y", "h9.y", "1"),
        ("parent_y", "h4.y", "2"),
    ] {
        run("doc.set_parameter", json!({"name":name,"expr":value}));
        run("doc.bind_parameter", json!({"target":target,"expr":name}));
    }
    expect_drivers(&registry, &mut session, "f4", &["initial_y"]);
    expect_drivers(&registry, &mut session, "f5", &["initial_y", "profile_y"]);
    expect_drivers(&registry, &mut session, "f3", &["parent_y", "profile_y"]);
    expect_drivers(&registry, &mut session, "f7", &["initial_y"]);
    call_session(
        &registry,
        &mut session,
        "doc.remove_mate",
        json!({"id":"seat"}),
    )
    .unwrap();
    expect_drivers(&registry, &mut session, "f10", &["parent_y"]);
    expect_drivers(&registry, &mut session, "f8", &["parent_y", "profile_y"]);
    expect_drivers(&registry, &mut session, "f3", &["initial_y", "profile_y"]);
}

#[test]
fn only_a_sweep_using_its_source_frame_reads_that_datum() {
    let registry = strict_registry();
    let mut session = Session::new();
    let mut run =
        |command: &str, params| call_session(&registry, &mut session, command, params).unwrap();
    run("doc.create_datum_plane", json!({"name":"deck","offset":5}));
    let source = json!({"command":"doc.create_profile","params":{"plane":"deck","at":0,
        "points":[[-1,-1],[1,-1],[1,1],[-1,1]],"below":1,"above":1}});
    run("doc.sweep", json!({"source":source,"path":"0,0 10,0"}));
    run(
        "doc.sweep",
        json!({"source":source,"plane":"xy","path":"0,0 10,0"}),
    );
    run(
        "doc.sweep",
        json!({"source":source,"spine":{"kind":"line","start":[0,0,0],"end":[0,0,15]}}),
    );
    run("doc.set_parameter", json!({"name":"rise","expr":"9"}));
    run(
        "doc.bind_parameter",
        json!({"target":"h1.offset","expr":"rise"}),
    );
    for target in ["h3.source.params.at", "h4.source.params.above"] {
        run("doc.bind_parameter", json!({"target":target,"expr":"rise"}));
    }
    expect_drivers(&registry, &mut session, "f2", &["rise"]);
    expect_drivers(&registry, &mut session, "f3", &[]);
    expect_drivers(&registry, &mut session, "f4", &[]);
}

#[test]
fn deleting_a_stop_preserves_both_local_and_historical_extrusion_inputs() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("consumed-stop");
    let path = tmp.path("stop.cadio");
    let mut session = Session::new();
    let mut run =
        |command: &str, params| call_session(&registry, &mut session, command, params).unwrap();
    run("doc.create_datum_plane", json!({"name":"deck","offset":5}));
    run(
        "doc.extrude_to_limit",
        json!({"plane":"deck","points":[[-15,-15],[15,-15],[15,15],[-15,15]],"at":5,"offset":10}),
    );
    run(
        "doc.extrude_to_limit",
        json!({"points":[[-4,-4],[4,-4],[4,4],[-4,4]],"target":"f2","limit":"next","at":0}),
    );
    run("doc.delete_feature", json!({"id":"f2"}));
    for (name, field, value) in [
        ("base_z", "h1.offset", "8"),
        ("stop_z", "h2.at", "7"),
        ("start_z", "h3.at", "1"),
    ] {
        run("doc.set_parameter", json!({"name":name,"expr":value}));
        run("doc.bind_parameter", json!({"target":field,"expr":name}));
    }
    run("doc.save", json!({"path":path}));
    run("doc.open", json!({"path":path}));
    assert!(session.document_feature("f2").is_none());
    let extrusion = session.document_feature("f3").unwrap();
    assert!((extrusion.volume().unwrap() - 896.).abs() < 1e-7);
    expect_drivers(
        &registry,
        &mut session,
        "f3",
        &["start_z", "base_z", "stop_z"],
    );
}

#[test]
fn projected_vertices_belong_to_the_section_that_read_them() {
    for redraw in [true, false] {
        let registry = strict_registry();
        let mut session = Session::new();
        call_session(
            &registry,
            &mut session,
            "doc.create_body",
            json!({"width":20,"height":10,"above":1,"below":1}),
        )
        .unwrap();
        create_projected_triangle(&registry, &mut session, "f1", None);
        let mut run =
            |command: &str, params| call_session(&registry, &mut session, command, params).unwrap();
        run(
            "doc.loft",
            json!({"sections":[{"feature":"f2"},{"feature":"f2","at":8}]}),
        );
        // Clearing links alone keeps evaluated points. A redraw also supplies new vertices.
        let edit = if redraw {
            json!({"projections":[],"points":[[-10,-5],[10,-5],[-10,0]]})
        } else {
            json!({"projections":[]})
        };
        run("doc.set_params", json!({"id":"f2","params":edit}));
        run("doc.set_params", json!({"id":"f1","params":{"width":26}}));
        run(
            "doc.extrude_to_limit",
            json!({"profile":"f2","offset":6,"at":15}),
        );
        run("doc.set_parameter", json!({"name":"span","expr":"20"}));
        run(
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        );
        run("doc.set_parameter", json!({"name":"span","expr":"24"}));

        for (id, volume, driven) in [
            ("f3", 480., true),
            ("f1", 520., false),
            ("f2", if redraw { 100. } else { 120. }, !redraw),
            ("f4", if redraw { 300. } else { 360. }, !redraw),
        ] {
            let actual = session.document_feature(id).unwrap().volume().unwrap();
            assert!((actual - volume).abs() < 1e-7, "{id} {redraw} {actual}");
            expect_drivers(
                &registry,
                &mut session,
                id,
                driven.then_some("span").as_slice(),
            );
        }
    }
}

#[test]
fn a_projected_outline_follows_a_reloaded_link_and_undo() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("projected-link");
    let leaf = tmp.path("leaf.cadio");
    let write_leaf = |width, roll| {
        let mut source = Session::new();
        call_session(
            &registry,
            &mut source,
            "doc.create_body",
            json!({"width":width,"height":10.0,"below":1.0,"above":1.0}),
        )
        .unwrap();
        if roll != 0.0 {
            call_session(
                &registry,
                &mut source,
                "doc.place",
                json!({"id":"f1","roll":roll}),
            )
            .unwrap();
        }
        call_session(&registry, &mut source, "doc.save", json!({"path":leaf})).unwrap();
    };
    write_leaf(20.0, 0.0);
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.save",
        json!({"path":tmp.path("root.cadio")}),
    )
    .unwrap();
    let linked = call_session(
        &registry,
        &mut session,
        "doc.link_component",
        json!({"path":"leaf.cadio","definition":"leaf","place":true}),
    )
    .unwrap();
    projected_triangle(
        &registry,
        &mut session,
        linked["occurrences"][0].as_str().unwrap(),
    );

    write_leaf(24.0, 0.0);
    let reload = |session: &mut Session| {
        call_session(&registry, session, "doc.reload_links", json!({})).unwrap()
    };
    assert_eq!(
        reload(&mut session)["reloaded"].as_array().unwrap().len(),
        1
    );
    assert!((session.features().last().unwrap().volume().unwrap() - 120.0).abs() < 1e-8);
    call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
    assert!((session.features().last().unwrap().volume().unwrap() - 100.0).abs() < 1e-8);
    call_session(&registry, &mut session, "doc.redo", json!({})).unwrap();
    assert!((session.features().last().unwrap().volume().unwrap() - 120.0).abs() < 1e-8);

    write_leaf(24.0, 90.0);
    let unchanged = session.features().to_vec();
    let revision = session.revision();
    call_session(&registry, &mut session, "doc.reload_links", json!({}))
        .expect_err("reloading a source that would collapse the profile must refuse");
    assert_eq!(session.revision(), revision);
    assert!(session.features() == unchanged);
}

fn suppressed_parent_with_projected_child(registry: &Registry, parent_y: f64) -> Session {
    let mut session = Session::new();
    let mut run =
        |command: &str, params| call_session(registry, &mut session, command, params).unwrap();
    run(
        "doc.create_body",
        json!({"width":20,"height":10,"above":1,"below":1}),
    );
    run("doc.place", json!({"id":"f1","y":1}));
    run(
        "doc.create_body",
        json!({"width":4,"height":4,"above":1,"below":1}),
    );
    run("doc.place", json!({"id":"f2","y":parent_y}));
    let anchor = |entity: &str| json!({"entity":entity,"origin":[0,0,0],"normal":[0,0,1],"ref_axis":[1,0,0]});
    run(
        "doc.mate",
        json!({"id":"seat","parent":anchor("f2"),"child":anchor("f1"),"kind":{"kind":"slider","offset":0}}),
    );
    run("doc.set_suppressed", json!({"id":"f2","suppressed":true}));
    let edge = run("sketch.project_edge", json!({"entity":"f1","edge":0}))["link"]["edge"].clone();
    run(
        "doc.create_profile",
        json!({"points":[[-10,-5],[10,-5],[-10,0]],"above":1,"below":1,
        "projections":[{"entity":"f1","edge":edge,"vertices":[0,1]}]}),
    );
    run(
        "doc.loft",
        json!({"sections":[{"feature":"f3","at":0},{"feature":"f3","at":8}]}),
    );
    session
}

fn check_projected_height(session: &Session, y: f64) {
    assert!((session.features()[0].placement.y - y).abs() < 1e-7);
    // The loft consumed the outline while the mate was inactive.
    assert!((session.features()[3].volume().unwrap() - 320.).abs() < 1e-7);
    let expected = 20. * (5. - y);
    let volume = session.features()[2].volume().unwrap();
    assert!((volume - expected).abs() < 1e-7, "{volume} != {expected}");
}

#[test]
fn parent_suppression_rebuilds_a_projected_outline_before_the_next_section() {
    let registry = strict_registry();
    let mut session = suppressed_parent_with_projected_child(&registry, 2.);
    let tmp = TempDirGuard::new("mate-suppression");
    let path = tmp.path("projection.cadio");
    check_projected_height(&session, 1.);
    call_session(
        &registry,
        &mut session,
        "doc.set_suppressed",
        json!({"id":"f2","suppressed":false}),
    )
    .unwrap();
    check_projected_height(&session, 2.);
    call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
    check_projected_height(&session, 1.);
    call_session(&registry, &mut session, "doc.redo", json!({})).unwrap();
    check_projected_height(&session, 2.);
    call_session(
        &registry,
        &mut session,
        "doc.extrude_to_limit",
        json!({"profile":"f3","offset":6,"at":15}),
    )
    .unwrap();
    call_session(&registry, &mut session, "doc.save", json!({"path":path})).unwrap();
    call_session(&registry, &mut session, "doc.open", json!({"path":path})).unwrap();
    check_projected_height(&session, 2.);
    assert!((session.features()[4].volume().unwrap() - 180.).abs() < 1e-7);
    call_session(
        &registry,
        &mut session,
        "doc.set_suppressed",
        json!({"id":"f2","suppressed":true}),
    )
    .unwrap();
    check_projected_height(&session, 1.);
}

#[test]
fn reactivating_a_mate_cannot_collapse_a_projected_triangle() {
    let registry = strict_registry();
    // At Y=5 the projected edge passes through the third vertex.
    let mut session = suppressed_parent_with_projected_child(&registry, 5.);
    let before = (
        session.revision(),
        session.undo_depth(),
        session.program().len(),
    );
    call_session(
        &registry,
        &mut session,
        "doc.set_suppressed",
        json!({"id":"f2","suppressed":false}),
    )
    .expect_err("collapsed section");
    assert!(session.features()[1].suppressed);
    check_projected_height(&session, 1.);
    assert_eq!(
        before,
        (
            session.revision(),
            session.undo_depth(),
            session.program().len()
        )
    );
}

#[test]
fn a_projected_outline_follows_a_mated_child_when_its_parent_moves() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({"definition":"f1","x":15.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f2");
    let check_lift = |session: &mut Session| {
        let lifted = call_session(&registry, session, "observe.rust_dsl", json!({})).unwrap();
        assert_eq!(lifted["complete"], false, "{lifted}");
        assert!(
            lifted["unlifted"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["command"] == "doc.create_profile"
                    && item["reason"].as_str().unwrap().contains("f2"))
        );
    };
    let expect_link = |session: &Session| {
        let outline = session.sketch_edit_data("f3").unwrap();
        let child_min = session.features()[1].placement.x - 10.0;
        assert!(
            (outline.points[0][0].min(outline.points[1][0]) - child_min).abs() < 1e-8,
            "outline endpoints {:?}, mated child x = {}",
            &outline.points[..2],
            child_min + 10.0
        );
    };
    expect_link(&session);
    call_session(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id":"fastener",
            "parent":{"entity":"f1","origin":[0.0,0.0,0.0],"normal":[0.0,0.0,1.0],"ref_axis":[1.0,0.0,0.0]},
            "child":{"entity":"f2","origin":[0.0,0.0,0.0],"normal":[0.0,0.0,1.0],"ref_axis":[1.0,0.0,0.0]},
            "kind":{"kind":"fastened","offset":[20.0,0.0,0.0]}
        }),
    )
    .unwrap();
    check_lift(&mut session);
    expect_link(&session);
    call_session(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f1","x":12.0}),
    )
    .unwrap();
    assert!((session.features()[1].placement.x - 32.0).abs() < 1e-8);
    expect_link(&session);

    call_session(
        &registry,
        &mut session,
        "doc.remove_mate",
        json!({"id":"fastener"}),
    )
    .unwrap();
    expect_link(&session);
    call_session(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id":"slide",
            "parent":{"entity":"f1","origin":[0.0,0.0,0.0],"normal":[1.0,0.0,0.0],"ref_axis":[0.0,1.0,0.0]},
            "child":{"entity":"f2","origin":[0.0,0.0,0.0],"normal":[1.0,0.0,0.0],"ref_axis":[0.0,1.0,0.0]},
            "kind":{"kind":"slider","offset":20.0}
        }),
    )
    .unwrap();
    let before = session.features()[1].placement.x;
    for commit in [false, true] {
        call_session(
            &registry,
            &mut session,
            "doc.drag_dof",
            json!({"target":"slide","value":24.0,"commit":commit}),
        )
        .unwrap();
        let delta = if commit { 4.0 } else { 0.0 };
        assert!((session.features()[1].placement.x - before - delta).abs() < 1e-8);
        expect_link(&session);
    }
    call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
    assert!((session.features()[1].placement.x - before).abs() < 1e-8);
    expect_link(&session);
}

#[test]
fn deleting_a_section_preserves_each_consumers_occurrence_definition() {
    let registry = strict_registry();
    let mut session = Session::new();
    let mut run =
        |command: &str, params| call_session(&registry, &mut session, command, params).unwrap();
    for width in [20, 24] {
        run(
            "doc.create_body",
            json!({"width":width,"height":10,"above":1,"below":1}),
        );
    }
    run("doc.occurrence", json!({"definition":"f1"}));
    create_projected_triangle(&registry, &mut session, "f3", None);
    let mut run =
        |command: &str, params| call_session(&registry, &mut session, command, params).unwrap();
    run(
        "doc.loft",
        json!({"sections":[{"feature":"f4"},{"feature":"f4","at":8}]}),
    );
    run(
        "doc.set_params",
        json!({"id":"f3","params":{"definition":"f2"}}),
    );
    run(
        "doc.extrude_to_limit",
        json!({"profile":"f4","offset":6,"at":15}),
    );
    run("doc.delete_feature", json!({"id":"f4"}));
    for (name, target, value) in [("span", "h1.width", "22"), ("next_span", "h2.width", "26")] {
        run("doc.set_parameter", json!({"name":name,"expr":value}));
        run("doc.bind_parameter", json!({"target":target,"expr":name}));
    }
    for (id, name, volume) in [("f5", "span", 440.), ("f6", "next_span", 390.)] {
        expect_drivers(&registry, &mut session, id, &[name]);
        let actual = session.document_feature(id).unwrap().volume().unwrap();
        assert!((actual - volume).abs() < 1e-7, "{id} {actual}");
    }
}

#[test]
fn a_projected_outline_follows_an_occurrence_rebind() {
    let registry = strict_registry();
    let mut session = Session::new();
    for width in [20, 24] {
        call_session(
            &registry,
            &mut session,
            "doc.create_body",
            json!({"width":width,"height":10.0,"below":1.0,"above":1.0}),
        )
        .unwrap();
    }
    call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({"definition":"f1"}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f3");
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f3","params":{"definition":"f2"}}),
    )
    .unwrap();
    assert!((session.features()[3].volume().unwrap() - 120.0).abs() < 1e-8);

    let revision = session.revision();
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f3","params":{"definition":"f4"}}),
    )
    .expect_err("an occurrence cannot show the profile that projects it");
    assert_eq!(session.revision(), revision);
    assert_eq!(session.features()[2].occurrence().unwrap().definition, "f2");
}

fn assert_plate_at(session: &Session, index: usize, z: f64) {
    let body = session.features()[index].body.as_ref().unwrap();
    for vertex in &body.vertices {
        assert!(
            ((vertex.point.z - z).abs() - 1.0).abs() < 1e-8,
            "{:?}",
            vertex.point
        );
    }
}

#[test]
fn a_width_edit_keeps_the_original_datum_until_an_explicit_plane_change() {
    let registry = strict_registry();
    let mut session = Session::new();
    let mut edit = |id: &str, params| call_session(&registry, &mut session, id, params).unwrap();
    edit(
        "doc.create_datum_plane",
        json!({"name":"deck","offset":3.0}),
    );
    edit(
        "doc.create_body",
        json!({"plane":"deck","width":10.0,"height":6.0,"below":1.0,"above":1.0}),
    );
    edit("doc.rename_feature", json!({"id":"f1","name":"platform"}));
    edit("doc.set_params", json!({"id":"f2","params":{"width":12.0}}));
    edit(
        "doc.create_datum_plane",
        json!({"name":"deck","offset":17.0}),
    );
    edit("doc.create_datum_plane", json!({"name":"f1","offset":30.0}));
    edit("doc.set_params", json!({"id":"f2","params":{"width":16.0}}));
    assert_plate_at(&session, 1, 3.0);
    assert!((session.features()[1].volume().unwrap() - 192.0).abs() < 1e-8);

    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f2","params":{"plane":"deck"}}),
    )
    .unwrap();
    assert_plate_at(&session, 1, 17.0);
    call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
    assert_plate_at(&session, 1, 3.0);
    call_session(&registry, &mut session, "doc.redo", json!({})).unwrap();
    assert_plate_at(&session, 1, 17.0);

    call_session(
        &registry,
        &mut session,
        "doc.set_suppressed",
        json!({"id":"f3","suppressed":true}),
    )
    .unwrap();
    assert!(
        call_session(
            &registry,
            &mut session,
            "doc.set_params",
            json!({"id":"f2","params":{"width":18.0}})
        )
        .is_err()
    );
    assert_plate_at(&session, 1, 17.0);
    assert!((session.features()[1].volume().unwrap() - 192.0).abs() < 1e-8);
}

#[test]
fn a_projected_outline_uses_a_named_datum_plane() {
    let registry = strict_registry();
    let tmp = TempDirGuard::new("projected-datum");
    let saved = tmp.path("workplane.cadio");
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.create_datum_plane",
        json!({"name":"Workplane","plane":"xy","origin":[0.0,0.0,3.0]}),
    )
    .unwrap();
    projected_triangle_on(&registry, &mut session, "f1", Some("Workplane"));
    call_session(
        &registry,
        &mut session,
        "doc.rename_feature",
        json!({"id":"f2","name":"Base"}),
    )
    .unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.create_datum_plane",
        json!({"name":"Workplane","offset":17.0}),
    )
    .unwrap();
    call_session(&registry, &mut session, "doc.save", json!({"path":saved})).unwrap();

    let mut reopened = Session::new();
    call_session(&registry, &mut reopened, "doc.open", json!({"path":saved})).unwrap();
    call_session(
        &registry,
        &mut reopened,
        "doc.set_params",
        json!({"id":"f1","params":{"width":24.0}}),
    )
    .unwrap();
    let feature = &reopened.features()[2];
    assert!((feature.volume().unwrap() - 120.0).abs() < 1e-8);
    assert_plate_at(&reopened, 2, 3.0);
}

#[test]
fn a_fillet_cannot_remove_the_edge_a_sketch_projects() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":12.0,"height":10.0,"below":10.0,"above":10.0}),
    )
    .unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f1","roll":90.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f1");

    let features = session.features().to_vec();
    let revision = session.revision();
    let undo_depth = session.undo_depth();
    let error = call_session(
        &registry,
        &mut session,
        "doc.fillet",
        json!({"id":"f1","radius":1.0}),
    )
    .expect_err("the rounded corner no longer has a unique edge to project");
    assert!(matches!(error, CommandError::Refused(_)), "{error}");
    assert_eq!(session.features(), features);
    assert_eq!(session.revision(), revision);
    assert_eq!(session.undo_depth(), undo_depth);
}

#[test]
fn a_projected_outline_follows_a_direct_face_move_and_undo() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f1");

    let body = session.features()[0].body.as_ref().unwrap();
    let end = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| {
            matches!(body.surface(face.surface),
            Some(cadio_model::SurfaceDef::Plane { origin, normal })
                if (origin.x - 10.0).abs() < 1e-8 && normal.x.abs() > 0.99)
        })
        .expect("box face at the positive x end")
        .id
        .value();
    call_session(
        &registry,
        &mut session,
        "doc.move_faces",
        json!({"id":"f1","faces":[end],"translation":[4.0,0.0,0.0]}),
    )
    .unwrap();
    assert!((session.features()[1].volume().unwrap() - 120.0).abs() < 1e-8);
    call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
    assert!((session.features()[1].volume().unwrap() - 100.0).abs() < 1e-8);
    call_session(&registry, &mut session, "doc.redo", json!({})).unwrap();
    assert!((session.features()[1].volume().unwrap() - 120.0).abs() < 1e-8);

    let moved_source = session.features()[0].body.as_ref().unwrap().clone();
    let before = session.sketch_edit_data("f2").unwrap().points;
    call_session(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f1","x":3.0}),
    )
    .unwrap();
    assert!(
        std::sync::Arc::ptr_eq(session.features()[0].body.as_ref().unwrap(), &moved_source),
        "moving a source preserves its edited B-Rep"
    );
    let after = session.sketch_edit_data("f2").unwrap().points;
    for ([x, y], [u, v]) in after[..2].iter().zip(&before[..2]) {
        assert!((x - u - 3.0).abs() < 1e-8 && (y - v).abs() < 1e-8);
    }
    assert!((session.features()[1].volume().unwrap() - 120.0).abs() < 1e-8);
}

#[test]
fn a_projected_outline_keeps_dimensions_on_its_free_geometry() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0,"below":1.0,"above":1.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f1");

    call_session(
        &registry,
        &mut session,
        "doc.dimension",
        json!({"id":"f2","segment":1,"kind":"length","value":22.0}),
    )
    .unwrap();
    let expect_length = |session: &Session| {
        let profile = session.sketch_edit_data("f2").unwrap();
        let [[x1, y1], [x2, y2]] = [profile.points[1], profile.points[2]];
        assert!(((x1 - x2).hypot(y1 - y2) - 22.0).abs() < 1e-6);
    };
    expect_length(&session);
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f1","params":{"width":24.0}}),
    )
    .unwrap();
    expect_length(&session);

    let revision = session.revision();
    let error = call_session(
        &registry,
        &mut session,
        "doc.dimension",
        json!({"id":"f2","segment":0,"kind":"length","value":21.0}),
    )
    .expect_err("a dimension cannot move a projected endpoint");
    assert!(error.to_string().contains("projected vertex"), "{error}");
    assert_eq!(session.revision(), revision);
    expect_length(&session);
}

#[test]
fn an_outline_follows_a_source_edit_while_it_is_rolled_back() {
    let registry = strict_registry();
    let mut session = Session::new();
    call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({"width":20.0,"height":10.0}),
    )
    .unwrap();
    projected_triangle(&registry, &mut session, "f1");
    call_session(&registry, &mut session, "doc.rollback", json!({"index":1})).unwrap();
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f1","params":{"width":30.0}}),
    )
    .unwrap();
    call_session(&registry, &mut session, "doc.rollback", json!({"index":2})).unwrap();
    let volume = session.computed_features()[1].volume().unwrap();
    assert!((volume - 150.0).abs() < 1e-8, "projected volume {volume}");
}

#[test]
fn a_projected_mirror_of_an_occurrence_follows_the_definition() {
    let registry = strict_registry();
    let mut session = Session::new();
    for (command, params) in [
        ("doc.create_body", json!({"width":20.0,"height":10.0})),
        ("doc.occurrence", json!({"definition":"f1","x":8.0})),
        ("doc.mirror", json!({"id":"f2","plane":"yz"})),
    ] {
        call_session(&registry, &mut session, command, params).unwrap();
    }
    projected_triangle(&registry, &mut session, "f3");
    call_session(
        &registry,
        &mut session,
        "doc.set_params",
        json!({"id":"f1","params":{"width":30.0}}),
    )
    .unwrap();
    let volume = session.features()[3].volume().unwrap();
    assert!((volume - 150.0).abs() < 1e-8, "projected volume {volume}");
}

#[test]
fn a_regenerated_round_keeps_the_selected_arc_and_the_projected_tangent() {
    let registry = strict_registry();
    let mut session = Session::new();
    let tmp = TempDirGuard::new("plate-round");
    let saved = tmp.path("plate.cadio");
    let svg = tmp.path("plate.svg");
    for (cmd, p) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.fillet", json!({"id":"f1","radius":3})),
        ("doc.create_cylinder", json!({"radius":4,"height":20})),
        ("doc.place", json!({"id":"f2","x":15})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        (
            "doc.create_drawing_sheet",
            json!({"name":"sheet","size":"a4"}),
        ),
        (
            "doc.add_drawing_view",
            json!({"sheet":"sheet","view":"top","kind":"orthographic","direction":"top"}),
        ),
    ] {
        call_session(&registry, &mut session, cmd, p).unwrap();
    }
    let body = session
        .document_feature("f3")
        .unwrap()
        .body
        .as_ref()
        .unwrap();
    let arc = body
        .edges
        .iter()
        .find(|edge| {
            matches!(body.curve(edge.curve), Some(cadio_model::CurveDef::Circle {centre, ..})
            if centre.x > 25. && centre.y < 0. && centre.z > 0.)
        })
        .unwrap()
        .id;
    let right = body.shells[0].faces.iter().find(|face| {
        matches!(body.surface(face.surface), Some(cadio_model::SurfaceDef::Plane {normal, ..}) if normal.x>0.99)
    }).unwrap().id.value();
    let edge = (0..body.edges.len())
        .find(|&index| {
            let vertices = body.edges[index]
                .vertices
                .map(|id| body.vertex(id).unwrap().point);
            vertices.iter().all(|v| v.x == 30. && v.z > 0.) && vertices[0].y < vertices[1].y
        })
        .unwrap();
    let link = call_session(
        &registry,
        &mut session,
        "sketch.project_edge",
        json!({"entity":"f3","edge":edge}),
    )
    .unwrap();
    for (cmd, p) in [
        (
            "doc.create_profile",
            json!({"points":[[30,-15],[30,15],[25,-15]],"below":1,"above":1,
            "projections":[{"entity":"f3","edge":link["link"]["edge"],"vertices":[0,1]}]}),
        ),
        // Placing the plate hides its definition. The existing sketch link must keep working.
        ("doc.occurrence", json!({"definition":"f3","x":80})),
        (
            "doc.add_drawing_annotation",
            json!({"sheet":"sheet","view":"top","kind":"diameter","body":"f5","entity_id":arc.value()}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[right],"distance":1}),
        ),
    ] {
        call_session(&registry, &mut session, cmd, p).unwrap();
    }
    let check = |session: &mut Session, x: f64| {
        assert!(session.document_feature("f3").unwrap().hidden);
        let plate = session
            .document_feature("f5")
            .unwrap()
            .body
            .as_ref()
            .unwrap();
        let rim = plate
            .edge(arc)
            .expect("same arc after regenerating both rounds");
        assert!(
            matches!(plate.curve(rim.curve),Some(cadio_model::CurveDef::Circle {centre, ..})
            if (centre.x - (x - 3.)).abs() < 1e-6 && centre.y < 0. && centre.z > 0.)
        );
        let volume = session.document_feature("f4").unwrap().volume().unwrap();
        assert!((volume - (x - 25.) * 30.).abs() < 1e-6, "{volume}");
        call_session(
            &registry,
            session,
            "doc.export_drawing_sheet",
            json!({"sheet":"sheet","path":svg}),
        )
        .unwrap();
        assert!(std::fs::read_to_string(&svg).unwrap().contains("Ø6.00"));
    };
    check(&mut session, 31.);
    call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
    check(&mut session, 30.);
    call_session(&registry, &mut session, "doc.redo", json!({})).unwrap();
    call_session(&registry, &mut session, "doc.save", json!({"path":saved})).unwrap();
    let mut fresh = Session::new();
    call_session(&registry, &mut fresh, "doc.open", json!({"path":saved})).unwrap();
    call_session(
        &registry,
        &mut fresh,
        "doc.set_params",
        json!({"id":"f1","params":{"width":70}}),
    )
    .unwrap();
    check(&mut fresh, 36.);
}

#[test]
fn nested_projection_keeps_the_outer_identity_and_inner_placement() {
    let registry = strict_registry();
    let mut session = Session::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":1,"above":1}),
        ),
        ("doc.occurrence", json!({"definition":"f1","x":40})),
        ("doc.occurrence", json!({"definition":"f2","x":30})),
        ("doc.occurrence", json!({"definition":"f3","x":50})),
    ] {
        call_session(&registry, &mut session, command, params).unwrap();
    }
    let (edge, _) = create_projected_triangle(&registry, &mut session, "f4", None);
    let check = |session: &mut Session, x: f64, volume: f64| {
        let midpoint = check_projected_edge(&registry, session, "f4", edge, "f5");
        assert!((midpoint - x).abs() < 1e-8);
        let profile = session.document_feature("f5").unwrap();
        assert!((profile.volume().unwrap() - volume).abs() < 1e-8);
    };
    check(&mut session, 120., 100.);
    // The first edit moves an intermediate instance before any shape refresh.
    for (cmd, params, x, volume) in [
        ("doc.place", json!({"id":"f3","x":35}), 125., 100.),
        (
            "doc.set_params",
            json!({"id":"f4","params":{"definition":"f2"}}),
            90.,
            100.,
        ),
        (
            "doc.set_params",
            json!({"id":"f1","params":{"width":24}}),
            120.,
            120.,
        ),
    ] {
        call_session(&registry, &mut session, cmd, params).unwrap();
        check(&mut session, x, volume);
        call_session(&registry, &mut session, "doc.undo", json!({})).unwrap();
        check(&mut session, 120., 100.);
    }
}
