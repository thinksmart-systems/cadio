//! Navigation via the live workbench commands, mounted compass and native pointer input.
use super::native::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use cadio_viewer::{Frame, Viewport};
use serde_json::json;
pub(super) fn model(count: usize) -> Mounted {
    let mut a = Mounted::new(Workbench::new());
    for _ in 0..count {
        a.call("doc.fixture_add_body", json!({})).unwrap();
    }
    a
}
pub(super) fn extent(a: &Mounted) -> ([f32; 4], Viewport) {
    let b = a.state.borrow();
    let s = b.session();
    let vp = s.view().viewport();
    let mut out = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for c in s.scene_bounds().unwrap().corners() {
        let p = s
            .view()
            .camera()
            .project(c, vp)
            .expect("all corners in front of camera")
            .screen;
        out = [
            out[0].min(p.x),
            out[1].min(p.y),
            out[2].max(p.x),
            out[3].max(p.y),
        ];
    }
    (out, vp)
}
#[test]
fn moving_the_view_does_not_edit_the_document() {
    let mut a = model(1);
    let status = |a: &Mounted| {
        let b = a.state.borrow();
        let s = b.session();
        (s.revision(), s.undo_depth(), s.is_dirty())
    };
    let before = status(&a);
    for (id, p) in [
        ("view.orbit", json!({"yaw":0.4,"pitch":0.2})),
        ("view.pan", json!({"dx":12.,"dy":-8.})),
        ("view.zoom", json!({"factor":0.8})),
        ("view.named", json!({"name":"top"})),
        ("view.fit", json!({})),
    ] {
        a.call(id, p).unwrap();
        assert_eq!(before, status(&a), "{id}");
    }
}
#[test]
fn fitting_puts_every_body_on_screen() {
    let mut a = model(0);
    for n in 1..=3 {
        a.call("doc.fixture_add_body", json!({})).unwrap();
        a.call("view.fit", json!({})).unwrap();
        let b = a.state.borrow();
        let s = b.session();
        let vp = s.view().viewport();
        let frame = Frame::build(&s.scene(), s.view().camera(), vp).unwrap();
        assert_eq!(frame.items.len(), n);
        for item in frame.items {
            for face in item.faces {
                for p in face.points {
                    assert!(
                        (0.0..=vp.width).contains(&p.x) && (0.0..=vp.height).contains(&p.y),
                        "{n} bodies, {} at {p:?}",
                        item.entity
                    );
                }
            }
        }
    }
}
#[test]
fn fitting_an_empty_document_is_refused() {
    let mut a = model(0);
    assert_eq!(
        a.call("view.fit", json!({})).unwrap_err()["kind"],
        "refused"
    );
}
#[test]
fn zooming_changes_what_the_frame_covers() {
    let mut a = model(1);
    let span = |a: &Mounted| {
        let b = a.state.borrow();
        let s = b.session();
        let scene = s.scene();
        let curve = scene
            .iter()
            .flat_map(|e| &e.edges)
            .find(|e| matches!(e, cadio_viewer::SceneCurve::Arc { .. }))
            .unwrap();
        let pts = curve.sampled_between();
        let cam = s.view().camera();
        let vp = s.view().viewport();
        let x = cam.project(pts[0], vp).unwrap().screen;
        let y = cam.project(pts[pts.len() / 2], vp).unwrap().screen;
        (x.x - y.x).hypot(x.y - y.y)
    };
    let start = span(&a);
    a.call("view.zoom", json!({"factor":0.5})).unwrap();
    assert!(span(&a) > start);
}
#[test]
fn a_drag_on_the_viewport_orbits_the_camera() {
    use nsh_core::{MouseButton, TouchPhase};
    let mut a = model(0);
    let yaw = |a: &Mounted| a.state.borrow().session().view().camera().yaw();
    let before = yaw(&a);
    a.viewport_touch(TouchPhase::Start, 100., 100.);
    a.viewport_mouse_move(200., 100., Some(MouseButton::Left));
    a.viewport_touch(TouchPhase::End, 200., 100.);
    assert!((yaw(&a) - before).abs() > 1e-3);
}
#[test]
fn the_compass_axes_take_their_views() {
    let mut a = model(1);
    a.click("compass:y");
    assert!(a.state.borrow().session().view().camera().pitch().abs() > 1.4);
    a.click("compass:x");
    let b = a.state.borrow();
    let c = b.session().view().camera();
    assert!((c.yaw() - std::f32::consts::FRAC_PI_2).abs() < 1e-3 && c.pitch().abs() < 1e-3);
}
#[test]
fn an_observer_can_read_back_the_view() {
    let mut a = model(1);
    let seen = a.call("observe.ui", json!({})).unwrap();
    let vp = seen["viewport"].as_array().unwrap();
    assert_eq!(vp.len(), 4);
    assert!(vp[2].as_f64().unwrap() > 0. && seen["camera"]["distance"].as_f64().unwrap() > 0.);
    let r = a.call("view.orbit", json!({"yaw":0.9,"pitch":0.})).unwrap();
    let seen = a.call("observe.ui", json!({})).unwrap();
    assert_eq!(r["yaw"], seen["camera"]["yaw"]);
}
#[test]
fn a_named_view_is_centred_on_the_model() {
    let mut a = model(2);
    a.call("view.pan", json!({"dx":220.,"dy":-140.})).unwrap();
    a.call("view.zoom", json!({"factor":0.35})).unwrap();
    a.call("view.named", json!({"name":"front"})).unwrap();
    let (e, v) = extent(&a);
    assert!(e[0] >= 0. && e[1] >= 0. && e[2] <= v.width && e[3] <= v.height);
    let b = a.state.borrow();
    let s = b.session();
    let center = s.scene_bounds().unwrap().center();
    let target = s.view().camera().target();
    assert!(
        (target.x - center.x).abs() < 1e-3
            && (target.y - center.y).abs() < 1e-3
            && (target.z - center.z).abs() < 1e-3
    );
}
