//! Lift the journalled cut itself so subsequent edits still name the same result.
use super::checked_step_solid;
use crate::support::TempDirGuard;
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn a_placed_cut_and_its_edited_wall_round_trip_through_rust() {
    let dir = TempDirGuard::new("rust-cut");
    let mut d = Driver::new();
    for (id, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        ),
        ("doc.create_cylinder", json!({"radius":2,"height":24})),
        ("doc.place", json!({"id":"f2","x":3})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        ("doc.set_parameter", json!({"name":"bore","expr":"4"})),
        (
            "doc.bind_parameter",
            json!({"target":"h2.radius","expr":"bore / 2"}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[2],"distance":0.5}),
        ),
    ] {
        d.call(id, params).unwrap();
    }
    let lifted = d.call("observe.rust_dsl", json!({})).unwrap().result;
    assert_eq!(lifted["complete"], true, "{}", lifted["unlifted"]);
    let source = lifted["source"].as_str().unwrap();
    assert!(source.contains("bore / 2.0"), "{source}");
    let changed = source.replace("bore: f64 = 4.0", "bore: f64 = 6.0");
    assert_ne!(changed, source);
    let invalid = source.replace(
        r#".cut("f3", "f1", "f2")"#,
        r#".cut("f3", "f1", "document/f1")"#,
    );
    assert_ne!(source, invalid);
    let before = (d.session().revision(), d.session().undo_depth());
    let error = d
        .call("doc.apply_rust_dsl", json!({"source":invalid}))
        .err()
        .unwrap();
    assert!(error.to_string().contains("itself"), "{error}");
    assert_eq!(before, (d.session().revision(), d.session().undo_depth()));

    let volume = 2000. - 10. * std::f64::consts::PI * 2.5_f64.powi(2);
    let design = cadio_design::eval_rust_dsl(&changed).unwrap();
    let body = design.parts[0].body().unwrap();
    assert!(
        (cadio_kernel::mass::try_shell_volumes(&body)
            .unwrap()
            .sum::<f64>()
            - volume)
            .abs()
            < 1e-6
    );
    let save = dir.path("part.cadio");
    d.call("doc.apply_rust_dsl", json!({"source":changed}))
        .unwrap();
    d.call("doc.save", json!({"path":save})).unwrap();
    let saved = std::fs::read_to_string(&save).unwrap();
    assert!(saved.contains("\"cut_faces\""), "{saved}");
    assert!(!saved.contains("! anchor "), "{saved}");
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path":save})).unwrap();
    let path = dir.path("result.step");
    reopened
        .call("doc.export_step", json!({"path":path}))
        .unwrap();
    checked_step_solid(&path, 7, volume, -3. * (2000. - volume) / volume);
    reopened
        .call("doc.set_parameter", json!({"name":"bore","expr":"8"}))
        .unwrap();
    let larger = dir.path("larger.step");
    reopened
        .call("doc.export_step", json!({"path":larger}))
        .unwrap();
    let volume = 2000. - 10. * std::f64::consts::PI * 3.5_f64.powi(2);
    checked_step_solid(&larger, 7, volume, -3. * (2000. - volume) / volume);
}
