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
