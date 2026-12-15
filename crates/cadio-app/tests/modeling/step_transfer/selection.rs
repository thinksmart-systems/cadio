//! Selection is transient. A saved Boolean must identify both operands.
use super::checked_step_solid;
use crate::support::TempDirGuard;
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn a_cut_from_the_selection_reopens_without_any_selection() {
    let tmp = TempDirGuard::new("selected-cut");
    let save = tmp.path("part.cadio");
    let path = tmp.path("part.step");
    let mut d = Driver::new();
    for (id, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        ),
        ("doc.create_cylinder", json!({"radius":2,"height":24})),
        ("doc.place", json!({"id":"f2","x":3})),
        ("select.entity", json!({"entity":"f1"})),
        ("select.entity", json!({"entity":"f2","additive":true})),
        ("doc.cut", json!({})),
        ("doc.save", json!({"path":save})),
    ] {
        d.call(id, params).unwrap();
    }
    let mut opened = Driver::new();
    opened.call("doc.open", json!({"path":save})).unwrap();
    opened
        .call("doc.export_step", json!({"path":path}))
        .unwrap();
    let removed = 40. * std::f64::consts::PI;
    checked_step_solid(&path, 7, 2000. - removed, -3. * removed / (2000. - removed));
}

#[test]
fn selected_combinations_record_the_same_program_as_explicit_booleans() {
    let tmp = TempDirGuard::new("selected-combine");
    for (id, op) in [
        ("doc.combine_union", "union"),
        ("doc.union", "union"),
        ("doc.combine_removal", "difference"),
        ("doc.subtract", "difference"),
        ("doc.combine_intersection", "intersection"),
        ("doc.intersect", "intersection"),
        ("doc.combine", "difference"),
    ] {
        let mut d = Driver::new();
        for _ in 0..2 {
            d.call(
                "doc.create_body",
                json!({"width":20,"height":10,"below":5,"above":5}),
            )
            .unwrap();
        }
        d.call("doc.place", json!({"id":"f2","x":5})).unwrap();
        d.call("select.entity", json!({"entity":"f1"})).unwrap();
        d.call("select.entity", json!({"entity":"f2","additive":true}))
            .unwrap();
        let params = if id == "doc.combine" {
            json!({"operation":op,"b":"f2"})
        } else {
            json!({})
        };
        d.call(id, params).unwrap();
        let last = d.session().program().last().unwrap();
        assert_eq!(last.command, "doc.boolean", "{id}");
        assert_eq!(
            last.params,
            json!({"a":"f1","b":"f2","operation":op}),
            "{id}"
        );
        let path = tmp.path(&format!("{id}.cadio"));
        d.call("doc.save", json!({"path":path})).unwrap();
        let mut opened = Driver::new();
        opened.call("doc.open", json!({"path":path})).unwrap();
        assert_eq!(opened.session().features(), d.session().features(), "{id}");
    }
}

#[test]
fn a_selected_edit_reopens_on_the_recorded_plate_and_exports_that_plate() {
    let tmp = TempDirGuard::new("selected-edit");
    for (cmd, args, faces, delta) in [
        ("doc.cut_hole", json!({"radius":3}), 7, -72.),
        ("doc.union_rod", json!({"radius":3,"reach":7}), 10, 126.),
    ] {
        let mut d = Driver::new();
        for width in [40, 48] {
            d.call(
                "doc.create_body",
                json!({"width":width,"height":30,"below":4,"above":4}),
            )
            .unwrap();
        }
        d.call("select.entity", json!({"entity":"f1"})).unwrap();
        let unedited = d.session().features().to_vec();
        d.call(cmd, args).unwrap();
        let edited = d.session().features().to_vec();
        assert_ne!(edited[0], unedited[0]);
        assert_eq!(edited[1], unedited[1]);
        d.call("doc.undo", json!({})).unwrap();
        assert_eq!(d.session().features(), unedited);
        d.call("doc.redo", json!({})).unwrap();
        assert_eq!(d.session().features(), edited);
        assert_eq!(
            d.session().program().last().unwrap().resolved["target"],
            ["f1"]
        );
        let save = tmp.path(&format!("{cmd}.cadio"));
        d.call("doc.save", json!({"path":save})).unwrap();
        let mut reopened = Driver::new();
        reopened.call("doc.open", json!({"path":save})).unwrap();
        for (id, count, volume) in [
            ("f1", faces, 9600. + delta * std::f64::consts::PI),
            ("f2", 6, 11520.),
        ] {
            let path = tmp.path(&format!("{cmd}-{id}.step"));
            reopened
                .call("doc.export_step", json!({"id":id,"path":path}))
                .unwrap();
            checked_step_solid(&path, count, volume, 0.);
        }
    }
}

#[test]
fn only_an_explicit_plate_can_disambiguate_a_multi_selection() {
    for cmd in ["doc.cut_hole", "doc.union_rod"] {
        let mut d = Driver::new();
        for _ in 0..2 {
            d.call("doc.create_body", json!({"width":40, "height":30}))
                .unwrap();
        }
        d.call("select.entity", json!({"entity":"f1"})).unwrap();
        d.call("select.entity", json!({"entity":"f2","additive":true}))
            .unwrap();
        let before = d.session().features().to_vec();
        assert!(d.call(cmd, json!({"radius":3})).is_err());
        assert_eq!(d.session().features(), before);
        assert_eq!(d.session().program().len(), 2);
        d.call(cmd, json!({"id":"f1","radius":3})).unwrap();
        assert_ne!(d.session().features()[0], before[0]);
        assert_eq!(d.session().features()[1], before[1]);
    }
}

#[test]
fn intersecting_placed_cylinders_respects_their_caps_after_reopening() {
    let tmp = TempDirGuard::new("short-crossing");
    let save = tmp.path("intersection.cadio");
    let step = tmp.path("intersection.step");
    let mut d = Driver::new();
    for _ in 0..2 {
        d.call("doc.create_cylinder", json!({"radius":5,"height":2}))
            .unwrap();
    }
    let intersect = json!({"a":"f1","b":"f2","operation":"intersection"});
    d.call("doc.place", json!({"id":"f2","roll":90,"x":20}))
        .unwrap();
    let before = d.session().undo_depth();
    assert!(d.call("doc.boolean", intersect.clone()).is_err());
    assert_eq!(d.session().undo_depth(), before);
    d.call("doc.place", json!({"id":"f2","roll":90})).unwrap();
    d.call("doc.boolean", intersect).unwrap();
    d.call("doc.save", json!({"path":save})).unwrap();
    let mut opened = Driver::new();
    opened.call("doc.open", json!({"path":save})).unwrap();
    opened
        .call("doc.export_step", json!({"path":step}))
        .unwrap();
    // Integrate 2 sqrt(25 - max(x²,z²)) over the square bounded by the four caps.
    let expected = 16. / 3. * (125. - 24_f64.powf(1.5));
    checked_step_solid(&step, 12, expected, 0.);
}
