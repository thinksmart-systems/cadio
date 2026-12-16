//! The benchmark must give the same manufactured shell on every edit path.
use cadio_app::session::{driver::Driver, program};
use cadio_model::Body;
use serde_json::json;
use std::path::Path;

const SOURCE: &str = include_str!("../../../../examples/benchmarks/enclosure_shell.cadio");

fn open(path: &Path) -> Driver {
    let mut d = Driver::new();
    d.call("doc.open", json!({"path":path})).unwrap();
    d
}

fn shell(d: &Driver) -> &Body {
    let feature = &d.session().features()[1];
    assert_eq!(feature.id, "f2");
    feature.body.as_deref().unwrap()
}

fn rim(body: &Body) -> u64 {
    let mut rims = body.shells[0].faces.iter().filter(|f| f.loops.len() == 2);
    let id = rims.next().unwrap().id.value();
    assert!(rims.next().is_none());
    id
}

fn check_shell(d: &Driver, original_rim: u64, height: f64) {
    let body = shell(d);
    let volume = 100. * 65. * height - 95. * 60. * (height - 2.5);
    assert!((cadio_kernel::mass::try_volume(body).unwrap() - volume).abs() < 1e-7);
    let mut levels: Vec<_> = body.vertices.iter().map(|v| v.point.z).collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    assert_eq!(levels, [-15., -12.5, height - 15.]);
    let (live, _) = d.session().resolve_brep_entity("f2", original_rim).unwrap();
    assert_eq!(live, [rim(body)]);
}

#[test]
fn direct_and_bound_height_edits_agree_with_clean_replay_and_reopen() {
    let dir = std::env::temp_dir().join(format!("enclosure-edit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("base.cadio");
    let clean = dir.join("clean.cadio");
    let saved = dir.join("saved.cadio");
    for bound in [false, true] {
        let source = if bound {
            SOURCE.replace(
                "! units mm",
                "! units mm\n! param H = 30\n! bind h1.above = H - 15\n! bind h22.kind.offset = H - 13.5",
            )
        } else {
            SOURCE.to_owned()
        };
        std::fs::write(&path, &source).unwrap();
        let mut edited = open(&path);
        let anchor = rim(shell(&edited));
        check_shell(&edited, anchor, 30.);
        let expected = if bound {
            edited
                .call("doc.set_parameter", json!({"name":"H","expr":"38"}))
                .unwrap();
            source.replace("H = 30", "H = 38")
        } else {
            edited
                .call("doc.set_params", json!({"id":"f1","params":{"above":23.}}))
                .unwrap();
            source.replace("\"above\":15.0", "\"above\":23.0")
        };
        std::fs::write(&clean, expected).unwrap();
        let replay = open(&clean);
        edited.call("doc.save", json!({"path":saved})).unwrap();
        for state in [&edited, &replay, &open(&saved)] {
            check_shell(state, anchor, 38.);
            assert_eq!(shell(state), shell(&replay));
        }
        assert!(edited.session_mut().undo());
        check_shell(&edited, anchor, 30.);
        assert!(edited.session_mut().redo());
        check_shell(&edited, anchor, 38.);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_collapsed_shell_refuses_the_source_edit_before_checkpointing() {
    let mut d = open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/benchmarks/enclosure_shell.cadio")
            .as_path(),
    );
    let anchor = rim(shell(&d));
    let before = program::save(d.session()).to_text();
    let depth = d.session().undo_depth();
    let features = d.session().features().to_vec();
    let error = d
        .call(
            "doc.set_params",
            json!({"id":"f1","params":{"above":1.,"below":1.}}),
        )
        .expect_err("the floor cannot exceed the full height");
    let message = format!("{error:?}");
    assert!(
        message.contains("shell") && message.contains("f2"),
        "{message}"
    );
    assert!(d.call("doc.delete_feature", json!({"id":"f1"})).is_err());
    check_shell(&d, anchor, 30.);
    assert_eq!(features, d.session().features());
    assert_eq!(before, program::save(d.session()).to_text());
    assert_eq!(depth, d.session().undo_depth());
}

#[test]
fn a_shell_occurrence_tracks_its_placed_source_and_keeps_its_own_frame() {
    let mut d = Driver::new();
    d.call(
        "doc.create_body",
        json!({"width":100., "height":65., "below":15., "above":15.}),
    )
    .unwrap();
    d.call("doc.shell", json!({"id":"f1","wall":2.5,"open":"top"}))
        .unwrap();
    d.call(
        "doc.occurrence",
        json!({"definition":"f2","quantity":1,"x":200.}),
    )
    .unwrap();
    d.call("doc.set_params", json!({"id":"f1","params":{"above":23.}}))
        .unwrap();
    d.call("doc.place", json!({"id":"f1","x":12.})).unwrap();
    let placed = &d.session().features()[2];
    let body = placed.body.as_deref().unwrap();
    assert_eq!(body, shell(&d));
    assert_eq!(placed.placement.x, 200.);
    assert!((cadio_kernel::mass::centroid(body).unwrap().x - 12.).abs() < 1e-8);
    assert!((cadio_kernel::mass::try_volume(body).unwrap() - 44650.).abs() < 1e-7);
}
