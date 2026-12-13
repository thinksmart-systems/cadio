use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;
#[test]
fn a_configuration_draft_keeps_formula_dependencies_and_explicit_overrides() {
    let mut w = Workbench::new();
    for (cmd, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"above":4,"below":4}),
        ),
        ("doc.set_parameter", json!({"name":"pitch","expr":"30"})),
        (
            "doc.set_parameter",
            json!({"name":"span","expr":"pitch * 2"}),
        ),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
        ("ui.config_draft", json!({"name":"standard","commit":true})),
        ("doc.activate_configuration", json!({"name":"standard"})),
        (
            "doc.set_parameter",
            json!({"name":"span","expr":"pitch * 2 + 2"}),
        ),
    ] {
        w.call(cmd, params).unwrap();
    }
    let volume = |w: &mut Workbench| {
        w.call("observe.report", json!({})).unwrap().result["volume"]
            .as_f64()
            .unwrap()
    };
    assert_eq!(volume(&mut w), 17856.);
    assert_eq!(w.session().configurations()["standard"].parameters.len(), 1);
    w.call("doc.undo", json!({})).unwrap();
    assert_eq!(volume(&mut w), 17280.);
    w.call(
        "doc.set_configuration",
        json!({"name":"wide","parameters":{"span":70}}),
    )
    .unwrap();
    w.call("doc.activate_configuration", json!({"name":"wide"}))
        .unwrap();
    w.call("ui.config_draft", json!({"name":"copy","commit":true}))
        .unwrap();
    assert_eq!(w.session().configurations()["copy"].parameters["span"], 70.);
    let before = w.session().undo_depth();
    assert!(
        w.call(
            "ui.config_draft",
            json!({"name":" standard ","commit":true})
        )
        .is_err()
    );
    assert_eq!(before, w.session().undo_depth());
    w.call("doc.activate_configuration", json!({"name":"standard"}))
        .unwrap();
    assert_eq!(volume(&mut w), 17280.);
}
