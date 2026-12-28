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
    assert_eq!(w.session().sketch_constraints("f1").len(), 3);
}

#[test]
fn undoing_the_extension_and_closing_preserves_four_rectangle_constraints() {
    let mut w = open_outline();
    let state = w.call("observe.sketch", json!({})).unwrap().result;
    assert_eq!(state["constraints"].as_array().unwrap().len(), 3);
    click(&mut w, -3., 3.);
    w.call("sketch.undo_point", json!({})).unwrap();
    close_and_reload(&mut w);
    assert_eq!(w.session().sketch_constraints("f1").len(), 4);
}

#[test]
fn disabling_inference_before_close_leaves_the_last_edge_free() {
    use super::native_gestures::Mounted;
    let mut mounted = Mounted::new(open_outline());
    mounted.press("focus:sketch:constraint").unwrap();
    mounted.call("sketch.close", json!({})).unwrap();
    let w = mounted.state.borrow();
    assert_eq!(w.session().sketch_constraints("f1").len(), 3);
}
