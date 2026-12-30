use cadio_app::session::sketch_constraints::ConstraintKind;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

fn click(w: &mut Workbench, x: f32, y: f32) {
    let v = w.session().view();
    let p = v
        .camera()
        .project(cadio_viewer::Vec3::new(x, y, 0.), v.viewport())
        .unwrap()
        .screen;
    w.call("sketch.add", json!({"x":p.x,"y":p.y})).unwrap();
}

fn open_outline() -> Workbench {
    let mut w = Workbench::new();
    w.session_mut().view_mut().set_viewport(1000., 800.);
    w.call("sketch.begin", json!({"tool":"line","plane":"xy"}))
        .unwrap();
    for (x, y) in [(0., 0.), (8., 0.), (8., 6.), (0., 6.)] {
        click(&mut w, x, y);
    }
    w
}

fn close_and_reload(w: &mut Workbench) {
    click(w, 0., 0.);
    let saved = cadio_app::session::program::save(w.session()).to_text();
    w.call("doc.load_text", json!({"text":saved})).unwrap();
}

#[test]
fn a_potential_closing_edge_does_not_constrain_the_next_point() {
    let mut w = open_outline();
    click(&mut w, -3., 3.);
    close_and_reload(&mut w);
    let points = w.session().sketch_edit_data("f1").unwrap().points;
    assert_eq!(
        points,
        vec![[0., 0.], [8., 0.], [8., 6.], [0., 6.], [-3., 3.]]
    );
    let constraints = w.session().sketch_constraints("f1");
    assert!(
        !constraints
            .iter()
            .any(|c| matches!(c.kind, ConstraintKind::Vertical { segment: 3 })),
        "potential closing edge must not prematurely constrain segment 3: {constraints:?}"
    );
    assert!(
        constraints
            .iter()
            .any(|c| matches!(c.kind, ConstraintKind::Fixed { vertex: 0, .. })),
        "origin snap must anchor vertex 0: {constraints:?}"
    );
    assert_eq!(
        constraints
            .iter()
            .filter(|c| matches!(
                c.kind,
                ConstraintKind::Horizontal { .. } | ConstraintKind::Vertical { .. }
            ))
            .count(),
        3
    );
}

#[test]
fn undoing_the_extension_and_closing_preserves_four_rectangle_constraints() {
    let mut w = open_outline();
    let state = w.call("observe.sketch", json!({})).unwrap().result;
    // Origin Fixed(v0) + H(0) + V(1) + H(2) = 4 constraints before closure.
    assert_eq!(state["constraints"].as_array().unwrap().len(), 4);
    click(&mut w, -3., 3.);
    w.call("sketch.undo_point", json!({})).unwrap();
    close_and_reload(&mut w);
    let constraints = w.session().sketch_constraints("f1");
    assert_eq!(constraints.len(), 5);
    assert_eq!(
        constraints
            .iter()
            .filter(|c| matches!(
                c.kind,
                ConstraintKind::Horizontal { .. } | ConstraintKind::Vertical { .. }
            ))
            .count(),
        4
    );
}

#[test]
fn disabling_inference_before_close_leaves_the_last_edge_free() {
    use super::native_gestures::Mounted;
    let mut mounted = Mounted::new(open_outline());
    mounted.press("focus:sketch:constraint").unwrap();
    mounted.call("sketch.close", json!({})).unwrap();
    let w = mounted.state.borrow();
    let constraints = w.session().sketch_constraints("f1");
    assert_eq!(constraints.len(), 4);
    assert!(
        !constraints
            .iter()
            .any(|c| matches!(c.kind, ConstraintKind::Vertical { segment: 3 })),
        "disabling auto-constrain before close must leave closing segment 3 free: {constraints:?}"
    );
}
