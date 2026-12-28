//! Lift the journalled cut itself so subsequent edits still name the same result.
use super::checked_step_solid;
use crate::support::TempDirGuard;
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn a_placed_cut_and_its_edited_wall_round_trip_through_rust() {
    let dir = TempDirGuard::new("rust-cut");
    let mut d = super::cut_stock(3.);
    let bore = super::bore_at(&d, "f3", 3.);
    for (id, params) in [
        ("doc.set_parameter", json!({"name":"bore","expr":"4"})),
        (
            "doc.bind_parameter",
            json!({"target":"h2.radius","expr":"bore / 2"}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[bore],"distance":0.5}),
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

#[test]
fn a_source_authored_cylinder_cuts_at_the_origin_after_reopening() {
    let dir = TempDirGuard::new("centred-tool");
    let source = r#"
        use cadio_design::Part;
        pub fn plate() -> Part {
            Part::new("plate")
                .box_("stock", 30.0, 20.0, 2.0, 2.0)
                .cylinder("bit", 2.0, 10.0)
                .cut("hole", "stock", "bit")
        }
    "#;
    let mut d = Driver::new();
    d.call("doc.apply_rust_dsl", json!({"source":source}))
        .unwrap();
    let file = dir.path("plate.cadio");
    d.call("doc.save", json!({"path":file})).unwrap();
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path":file})).unwrap();
    let out = dir.path("plate.step");
    reopened
        .call("doc.export_step", json!({"path":out}))
        .unwrap();
    checked_step_solid(&out, 7, 2400. - 16. * std::f64::consts::PI, 0.);
}

#[test]
fn adjacent_bodies_keep_their_spacing_in_rust_and_the_document() {
    let mut d = Driver::new();
    for (command, params) in [
        ("doc.create_body", json!({"width":30,"height":20})),
        ("doc.create_body", json!({"width":20,"height":30})),
        ("doc.create_cylinder", json!({"radius":2,"height":10})),
        (
            "doc.create_slot",
            json!({"length":40,"width":8,"height":20}),
        ),
    ] {
        d.call(command, params).unwrap();
    }
    let positions = |d: &Driver| {
        d.session()
            .features()
            .iter()
            .map(|f| f.placement.x)
            .collect::<Vec<_>>()
    };
    let original = positions(&d);
    assert_eq!(original, [0., 35., 57., 89.]);
    for _ in 0..2 {
        let lift = d.call("observe.rust_dsl", json!({})).unwrap().result;
        assert_eq!(lift["complete"], true, "{lift}");
        let src = lift["source"].as_str().unwrap();
        d.call("doc.apply_rust_dsl", json!({"source":src})).unwrap();
        assert_eq!(positions(&d), original, "{src}");
        let body = cadio_design::eval_rust_dsl(src).unwrap().parts[0]
            .body()
            .unwrap();
        let x = body.vertices.iter().map(|v| v.point.x).sum::<f64>() / body.vertices.len() as f64;
        assert!((x - original[3]).abs() < 1e-8, "{x}");
    }
    let lift = d.call("observe.rust_dsl", json!({})).unwrap().result;
    let src = lift["source"].as_str().unwrap();
    let before = (d.session().revision(), d.session().undo_depth());
    let bad = src.replace(r#".beside("f1")"#, r#".beside("missing")"#);
    assert_ne!(bad, src);
    d.call("doc.apply_rust_dsl", json!({"source":bad}))
        .expect_err("missing neighbour");
    assert_eq!((d.session().revision(), d.session().undo_depth()), before);
    let wider = src.replacen("30.0", "50.0", 1);
    d.call("doc.apply_rust_dsl", json!({"source":wider}))
        .unwrap();
    assert_eq!(positions(&d), [0., 45., 67., 99.]);
    d.call("edit.undo", json!({})).unwrap();
    assert_eq!(positions(&d), original);
}

#[test]
fn a_second_cut_must_remove_material_on_creation_and_rebuild() {
    let dir = TempDirGuard::new("cut-material");
    let mut d = super::cut_stock(-2.);
    d.call("doc.create_cylinder", json!({"radius":1,"height":24}))
        .unwrap();
    d.call("doc.place", json!({"id":"f4","x":-2})).unwrap();
    let snapshot = |d: &mut Driver| d.call("observe.document", json!({})).unwrap().result;
    let before = snapshot(&mut d);
    d.call("doc.cut", json!({"target":"f3","tool":"f4"}))
        .expect_err("the smaller drill lies inside the existing bore");
    assert_eq!(snapshot(&mut d), before);

    d.call("doc.place", json!({"id":"f4","x":8})).unwrap();
    d.call("doc.cut", json!({"target":"f3","tool":"f4"}))
        .unwrap();
    let drilled = snapshot(&mut d);
    for x in [-2, 11, 16] {
        d.call("doc.place", json!({"id":"f4","x":x}))
            .expect_err("a failed cut cannot erase the second bore");
        assert_eq!(snapshot(&mut d), drilled);
    }
    let file = dir.path("plate.cadio");
    d.call("doc.save", json!({"path":file})).unwrap();
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path":file})).unwrap();
    let out = dir.path("plate.step");
    reopened
        .call("doc.export_step", json!({"path":out,"id":"f5"}))
        .unwrap();
    // The bores' first moments cancel: 4 × (-2) + 1 × 8 = 0.
    checked_step_solid(&out, 8, 2000. - 50. * std::f64::consts::PI, 0.);
}

#[test]
fn a_blind_cut_can_move_across_a_bore_but_cannot_stop_at_zero_web() {
    let dir = TempDirGuard::new("blind-web");
    let mut d = super::cut_stock(-1.);
    d.call("doc.create_cylinder", json!({"radius":2,"height":24}))
        .unwrap();
    let depth = 0.001;
    let pose = |x: f64| json!({"id":"f4","x":x,"z":17.-depth});
    d.call("doc.place", pose(3.001)).unwrap();
    d.call("doc.cut", json!({"target":"f3","tool":"f4"}))
        .unwrap();
    let distance = 3.999_f64;
    d.call("doc.place", pose(distance - 1.)).unwrap();
    let snapshot = |d: &mut Driver| d.call("observe.document", json!({})).unwrap().result;
    let before = snapshot(&mut d);
    d.call("doc.place", pose(3.)).expect_err("zero web");
    assert_eq!(snapshot(&mut d), before);

    let saved = dir.path("blind.cadio");
    let step = dir.path("blind.step");
    let mesh = dir.path("blind.3mf");
    d.call("doc.save", json!({"path":saved})).unwrap();
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path":saved})).unwrap();
    reopened
        .call("doc.export_step", json!({"path":step}))
        .unwrap();
    reopened
        .call("doc.export_3mf", json!({"path":mesh}))
        .unwrap();
    // Two uses alone miss a folded strip. The neighbouring triangles
    // must traverse each printed edge in opposite directions.
    let triangles = cadio_exchange::read_3mf(&mesh).unwrap().build_triangles();
    assert!(!triangles.is_empty());
    let key = |p: cadio_model::Point3| [p.x, p.y, p.z].map(f64::to_bits);
    let mut edges = std::collections::BTreeSet::new();
    for t in triangles {
        for (a, b) in [(t.a, t.b), (t.b, t.c), (t.c, t.a)] {
            assert!(
                edges.insert((key(a), key(b))),
                "duplicated direction {a:?} to {b:?}"
            );
        }
    }
    assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));

    // The overlap of two radius-2 disks is already empty along the through bore.
    let lens = 8. * (distance / 4.).acos() - distance * 0.5 * (16. - distance * distance).sqrt();
    let disk = 4. * std::f64::consts::PI;
    let expected = 2000. - disk * 10. - (disk - lens) * depth;
    let body = cadio_exchange::read_step(&step).unwrap().0;
    cadio_kernel::validate::validate(&body).unwrap();
    assert!((cadio_kernel::mass::try_volume(&body).unwrap() - expected).abs() < 1e-6);
    if let Some(solids) = super::measure_solids(&step) {
        assert_eq!(solids.len(), 1);
        assert!((solids[0][12] - expected).abs() < 1e-6);
    }
}

#[test]
fn doc_cut_and_doc_boolean_agree_on_blind_pocket_in_pristine_plate() {
    // Both tools start at z = 1. One projects beyond the cap, the other ends on it.
    for (height, z) in [(10, 6), (4, 3)] {
        check_blind_pocket(height, z);
    }
}

fn positioned_drill(height: i32, z: i32) -> Driver {
    let mut d = Driver::new();
    d.call(
        "doc.create_body",
        json!({"width": 20, "height": 10, "below": 5, "above": 5}),
    )
    .unwrap();
    d.call(
        "doc.create_cylinder",
        json!({"radius": 2, "height": height}),
    )
    .unwrap();
    d.call("doc.place", json!({"id": "f2", "x": 0, "y": 0, "z": z}))
        .unwrap();
    d
}

fn check_blind_pocket(height: i32, z: i32) {
    let dir = TempDirGuard::new("blind-pocket-unification");
    let pocket = 16.0 * std::f64::consts::PI;
    let expected = 2000.0 - pocket;
    let expected_center_z = -(pocket * 3.0) / expected;

    // 1. Pristine 20x10x10 box (z in [-5, 5]) cut by a blind cylinder (R=2, depth 4).
    let mut cut_driver = positioned_drill(height, z);
    cut_driver
        .call("doc.cut", json!({"target": "f1", "tool": "f2"}))
        .unwrap();
    let cut_vol = cut_driver
        .session()
        .document_feature("f3")
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        (cut_vol - expected).abs() < 1e-6,
        "doc.cut blind pocket volume {cut_vol} vs {expected}"
    );

    // 2. Exact same geometry via doc.boolean(operation="difference").
    let mut bool_driver = positioned_drill(height, z);
    bool_driver
        .call(
            "doc.boolean",
            json!({"a": "f1", "b": "f2", "operation": "difference"}),
        )
        .unwrap();
    let bool_vol = bool_driver
        .session()
        .document_feature("f3")
        .unwrap()
        .volume()
        .unwrap();
    assert!(
        (cut_vol - bool_vol).abs() < 1e-9,
        "doc.cut ({cut_vol}) must match doc.boolean(difference) ({bool_vol})"
    );

    // 3. Save, reopen, and export STEP from doc.cut blind pocket.
    let saved = dir.path("blind_pocket.cadio");
    let step = dir.path("blind_pocket.step");
    cut_driver.call("doc.save", json!({"path": saved})).unwrap();
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path": saved})).unwrap();
    reopened
        .call("doc.export_step", json!({"id": "f3", "path": step}))
        .unwrap();
    let (body, _) = cadio_exchange::read_step(&step).unwrap();
    cadio_kernel::validate::validate(&body).unwrap();
    assert_eq!(body.face_count(), 8);
    assert!((cadio_kernel::mass::volume(&body) - expected).abs() < 1e-8);
    let center = cadio_kernel::mass::centroid(&body).unwrap();
    assert!(center.x.abs() < 1e-8 && center.y.abs() < 1e-8);
    // Non-prismatic curved pockets use triangulated boundary tetrahedra in `mass::centroid`
    // (~2e-6 chord error on R=2), while `check_transfer` checks the exact analytical centroid.
    assert!(
        (center.z - expected_center_z).abs() < 1e-4,
        "blind pocket centroid z {} vs {expected_center_z}",
        center.z
    );
    super::check_transfer(
        &step,
        &[
            "8",
            &expected.to_string(),
            "0",
            "0",
            &expected_center_z.to_string(),
        ],
    );
}

#[test]
fn a_tool_just_touching_a_cap_cannot_create_or_replace_a_cut() {
    let mut d = positioned_drill(4, 7);
    let cut = json!({"target": "f1", "tool": "f2"});
    let unchanged = |d: &mut Driver, command, args| {
        let before = d.call("observe.document", json!({})).unwrap().result;
        let undo = d.session().undo_depth();
        let err = d.call(command, args).unwrap_err();
        assert!(err.to_string().contains("removes nothing"), "{err}");
        assert_eq!(
            d.call("observe.document", json!({})).unwrap().result,
            before
        );
        assert_eq!(d.session().undo_depth(), undo);
    };
    unchanged(&mut d, "doc.cut", cut.clone());
    d.call("doc.place", json!({"id": "f2", "z": 3})).unwrap();
    d.call("doc.cut", cut).unwrap();
    unchanged(&mut d, "doc.place", json!({"id": "f2", "z": 7}));
}
