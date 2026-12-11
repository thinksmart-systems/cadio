//! Software projection of real replayed fixture bodies.
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_viewer::{Frame, Viewport};
use serde_json::json;
fn viewport() -> Viewport {
    Viewport::new(1000., 700.)
}
fn session_for(count: usize, vp: Viewport) -> (Session, Registry) {
    let mut s = Session::new();
    let r = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    s.view_mut().set_viewport(vp.width, vp.height);
    for _ in 0..count {
        r.call(
            "doc.fixture_add_body",
            json!({}),
            &mut s,
            &UiSnapshot::default(),
        )
        .unwrap();
    }
    (s, r)
}
fn frame_for(count: usize, vp: Viewport) -> Option<Frame> {
    let (s, _) = session_for(count, vp);
    Frame::build(&s.scene(), s.view().camera(), vp)
}
#[test]
fn an_empty_document_paints_nothing() {
    let frame = frame_for(0, viewport());
    let frame = frame.expect("an empty viewport still has a frame");
    assert!(frame.items.is_empty());
}

#[test]
fn one_fixture_body_becomes_one_paintable_item() {
    let frame = frame_for(1, viewport()).expect("paintable");
    assert_eq!(frame.items.len(), 1, "one body, one item");
    let item = &frame.items[0];
    assert_eq!(item.entity.to_string(), "f1");
    assert!(
        item.faces.len() >= 96,
        "a ring is drawn as many quads, got {}",
        item.faces.len()
    );
    assert!(!item.edges.is_empty(), "the ring's near edges are painted");
    assert!(
        item.faces.iter().all(|face| face.shade > 0.0),
        "every face is lit"
    );
    assert!(item.emphasis == cadio_viewer::Emphasis::Normal);

    for face in &item.faces {
        assert!(face.depth.is_finite());
        for point in &face.points {
            assert!(point.x.is_finite() && point.y.is_finite());
            assert!(
                (0.0..=viewport().width).contains(&point.x)
                    && (0.0..=viewport().height).contains(&point.y),
                "the default camera keeps the body on screen, got {point:?}"
            );
        }
    }
    for edge in &item.edges {
        assert!(edge.points.len() >= 2);
    }
}

#[test]
fn a_viewport_with_no_area_declines_the_frame() {
    let frame = frame_for(0, Viewport::new(0.0, 0.0));
    assert!(
        frame.is_none(),
        "an area with no pixels has nothing to paint"
    );
}

#[test]
fn two_bodies_stay_apart_in_the_frame() {
    let (mut s, r) = session_for(2, viewport());
    let frame = Frame::build(&s.scene(), s.view().camera(), viewport()).expect("paintable");
    assert_eq!(frame.items.len(), 2);
    let ids: Vec<String> = frame
        .items
        .iter()
        .map(|item| item.entity.to_string())
        .collect();
    assert!(ids.contains(&"f1".to_owned()) && ids.contains(&"f2".to_owned()));
    // Undo takes the second body away again: the frame follows the document.
    r.call("doc.undo", json!({}), &mut s, &UiSnapshot::default())
        .unwrap();
    let frame = Frame::build(&s.scene(), s.view().camera(), viewport()).unwrap();
    assert_eq!(frame.items.len(), 1);
}
