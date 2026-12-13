//! Rust sketches preserve their links to the source body.
use super::check_transfer;
use crate::support::TempDirGuard;
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn the_motor_rib_keeps_its_projected_edge_through_rust_and_reopen() {
    let dir = TempDirGuard::new("projected-rust");
    let file = dir.path("rib.cadio");
    let mut d = Driver::new();
    for (command, args) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.fillet", json!({"id":"f1","radius":3})),
        ("doc.create_cylinder", json!({"radius":4,"height":20})),
        ("doc.place", json!({"id":"f2","x":15})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        ("doc.set_parameter", json!({"name":"span","expr":"60"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
    ] {
        d.call(command, args).unwrap();
    }
    let body = d
        .session()
        .document_feature("f3")
        .unwrap()
        .body
        .as_deref()
        .unwrap();
    let edge = body
        .edges
        .iter()
        .find(|e| {
            let [a, b] = e.vertices.map(|id| body.vertex(id).unwrap().point);
            a.y == -18. && b.y == -18. && a.z == 4. && b.z == 4. && a.x < b.x
        })
        .unwrap()
        .id
        .value();
    d.call("doc.create_profile",json!({"points":[[-27,-18],[27,-18],[-27,-13]],"below":1,"above":1,"projections":[{"edge":edge,"entity":"f3","vertices":[0,1]}]})).unwrap();
    let lifted = d.call("observe.rust_dsl", json!({})).unwrap().result;
    assert_eq!(lifted["complete"], true);
    let source = lifted["source"]
        .as_str()
        .unwrap()
        .replace("span: f64 = 60.0", "span: f64 = 70.0");
    let invalid = source.replace("Some(0), Some(1)", "Some(0), Some(0)");
    assert_ne!(invalid, source);
    let before = (d.session().revision(), d.session().undo_depth());
    let error = d
        .call("doc.apply_rust_dsl", json!({"source":invalid}))
        .expect_err("two endpoints cannot own the same vertex");
    assert!(
        error.to_string().contains("already has a projection"),
        "{error}"
    );
    assert_eq!(before, (d.session().revision(), d.session().undo_depth()));

    let design = cadio_design::eval_rust_dsl(&source).unwrap();
    let rib = design.parts[0].body().unwrap();
    assert!((cadio_kernel::mass::volume(&rib) - 320.).abs() < 1e-8);
    d.call("doc.apply_rust_dsl", json!({"source":source}))
        .unwrap();
    d.call("doc.save", json!({"path":file})).unwrap();
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path":file})).unwrap();
    reopened
        .call("doc.set_parameter", json!({"name":"span","expr":"80"}))
        .unwrap();
    let rib = reopened.session().document_feature("document/f4").unwrap();
    assert!((rib.volume().unwrap() - 370.).abs() < 1e-8);

    let step = dir.path("rib.step");
    reopened
        .call("doc.export_step", json!({"id":"document/f4","path":step}))
        .unwrap();
    // The projected base spans [-37,37]. Its third point stays at (-27,-13).
    check_transfer(
        &step,
        &["5", "370", "-9", &(-49.0f64 / 3.).to_string(), "0"],
    );
}

#[test]
fn projection_uses_the_placed_instance_before_and_after_rust_replay() {
    let dir = TempDirGuard::new("projected-instance");
    let file = dir.path("instance.cadio");
    let mut d = Driver::new();
    d.call(
        "doc.create_body",
        json!({"width":20,"height":8,"below":1,"above":1}),
    )
    .unwrap();
    // The definition and its instance have independent absolute placements.
    d.call("doc.place", json!({"id":"f1","y":6})).unwrap();
    d.call(
        "doc.occurrence",
        json!({"definition":"f1","x":30,"spin":90,"quantity":2}),
    )
    .unwrap();
    d.call("doc.place", json!({"id":"f2","x":31,"spin":90}))
        .unwrap();
    let body = d
        .session()
        .document_feature("f2")
        .unwrap()
        .body
        .as_deref()
        .unwrap();
    let edge = body
        .edges
        .iter()
        .find(|edge| {
            let [a, b] = edge.vertices.map(|id| body.vertex(id).unwrap().point);
            a.y == -4. && b.y == -4. && a.x != b.x
        })
        .unwrap()
        .id
        .value();
    d.call(
        "doc.create_profile",
        json!({
            "points":[[35,-10],[35,10],[20,0]],"below":1,"above":1,
            "projections":[{"edge":edge,"entity":"f2","vertices":[0,1]}]
        }),
    )
    .unwrap();
    let rib = d.session().document_feature("f3").unwrap();
    assert!((rib.volume().unwrap() - 300.).abs() < 1e-8);
    let lifted = d.call("observe.rust_dsl", json!({})).unwrap().result;
    assert_eq!(lifted["complete"], true, "{lifted}");
    let source = lifted["source"].as_str().unwrap();
    let design = cadio_design::eval_rust_dsl(source).unwrap();
    let invalid = source.replace(", 2).expect(", ", 0).expect(");
    assert_ne!(invalid, source);
    let before = (d.session().revision(), d.session().undo_depth());
    d.call("doc.apply_rust_dsl", json!({"source":invalid}))
        .expect_err("quantity zero");
    assert_eq!(before, (d.session().revision(), d.session().undo_depth()));
    let cache = cadio_design::Cache::new(dir.path("cache"));
    for expected in [0, 5] {
        let build = design.parts[0].body_with(Some(&cache)).unwrap();
        assert_eq!(build.reused, expected);
        assert!((cadio_kernel::mass::volume(&build.body) - 300.).abs() < 1e-8);
    }
    let moved = source.replace("mm(31.0)", "mm(40.0)");
    let edited = cadio_design::eval_rust_dsl(&moved).unwrap();
    let build = edited.parts[0].body_with(Some(&cache)).unwrap();
    assert_eq!((build.reused, build.rebuilt), (3, 2));
    assert!((cadio_kernel::mass::volume(&build.body) - 480.).abs() < 1e-8);
    d.call("doc.apply_rust_dsl", json!({"source":source}))
        .unwrap();
    d.call("doc.save", json!({"path":file})).unwrap();
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path":file})).unwrap();
    let instance = reopened.session().document_feature("document/f2").unwrap();
    assert_eq!(instance.occurrence().unwrap().quantity, 2);
    reopened
        .call("doc.place", json!({"id":"document/f2","x":40,"spin":90}))
        .unwrap();
    let step = dir.path("instance.step");
    reopened
        .call("doc.export_step", json!({"id":"document/f3","path":step}))
        .unwrap();
    check_transfer(&step, &["5", "480", "36", "0", "0"]);
}

#[test]
fn a_projected_instance_uses_the_current_rounded_definition() {
    let dir = TempDirGuard::new("round-instance");
    let mut d = Driver::new();
    d.call(
        "doc.create_body",
        json!({"width":20,"height":8,"above":1,"below":1}),
    )
    .unwrap();
    d.call("doc.place", json!({"id":"f1","y":6,"tilt":20}))
        .unwrap();
    d.call("doc.occurrence", json!({"definition":"f1","y":10}))
        .unwrap();
    d.call("doc.fillet", json!({"id":"f1","radius":2})).unwrap();
    let body = d
        .session()
        .document_feature("f2")
        .unwrap()
        .body
        .as_deref()
        .unwrap();
    let edge = body
        .edges
        .iter()
        .find(|edge| {
            let [a, b] = edge.vertices.map(|id| body.vertex(id).unwrap().point);
            a.y == -4. && b.y == -4. && a.x < b.x
        })
        .unwrap()
        .id
        .value();
    d.call(
        "doc.create_profile",
        json!({"points":[[-8,6],[8,6],[0,14]],"below":1,"above":1,
        "projections":[{"edge":edge,"entity":"f2","vertices":[0,1]}]}),
    )
    .unwrap();
    let lift = d.call("observe.rust_dsl", json!({})).unwrap().result;
    assert_eq!(lift["complete"], true, "{lift}");
    let source = lift["source"].as_str().unwrap();
    let cache = cadio_design::Cache::new(dir.path("cache"));
    for (r, expected, reused) in [(2, 128., 0), (3, 112., 3), (3, 112., 5)] {
        let src = source.replace(", 2.0)", &format!(", {r}.0)"));
        let design = cadio_design::eval_rust_dsl(&src).unwrap();
        let result = design.parts[0].body_with(Some(&cache)).unwrap();
        assert_eq!(result.reused, reused);
        assert!(
            (cadio_kernel::mass::volume(&result.body) - expected).abs() < 1e-7,
            "{src}"
        );
        d.call("doc.apply_rust_dsl", json!({"source":src})).unwrap();
        let rib = d.session().document_feature("document/f3").unwrap();
        assert!((rib.volume().unwrap() - expected).abs() < 1e-7);
    }
    let out = dir.path("rounded.step");
    d.call("doc.export_step", json!({"id":"document/f3","path":out}))
        .unwrap();
    check_transfer(&out, &["5", "112", "0", &(26.0f64 / 3.).to_string(), "0"]);
}
