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
