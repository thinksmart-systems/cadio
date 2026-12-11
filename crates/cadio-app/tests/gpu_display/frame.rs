//! The viewport paints a frame built from the document, and a frame is data a
//! test can inspect without a window.

use gpui_kit::TestAppContext;
use serde_json::json;

use cadio_app::Shell;
use cadio_viewer::Viewport;

fn viewport() -> Viewport {
    Viewport::new(1000.0, 700.0)
}

#[gpui_kit::test]
fn an_empty_document_paints_nothing(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    let frame = cx.update(|_, cx| view.read(cx).frame(viewport()));
    let frame = frame.expect("an empty viewport still has a frame");
    assert!(frame.items.is_empty());
}

#[gpui_kit::test]
fn one_fixture_body_becomes_one_paintable_item(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a fixture body is added");
        })
    });

    let frame = cx.update(|_, cx| view.read(cx).frame(viewport()).expect("paintable"));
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

#[gpui_kit::test]
fn a_viewport_with_no_area_declines_the_frame(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    let frame = cx.update(|_, cx| view.read(cx).frame(Viewport::new(0.0, 0.0)));
    assert!(
        frame.is_none(),
        "an area with no pixels has nothing to paint"
    );
}

#[gpui_kit::test]
fn two_bodies_stay_apart_in_the_frame(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            for _ in 0..2 {
                shell
                    .call("doc.fixture_add_body", json!({}), cx)
                    .expect("a fixture body is added");
            }
        })
    });

    let frame = cx.update(|_, cx| view.read(cx).frame(viewport()).expect("paintable"));
    assert_eq!(frame.items.len(), 2);
    let ids: Vec<String> = frame
        .items
        .iter()
        .map(|item| item.entity.to_string())
        .collect();
    assert!(ids.contains(&"f1".to_owned()) && ids.contains(&"f2".to_owned()));
    // Undo takes the second body away again: the frame follows the document.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("doc.undo", json!({}), cx).expect("undo runs");
        })
    });
    let frame = cx.update(|_, cx| view.read(cx).frame(viewport()).expect("paintable"));
    assert_eq!(frame.items.len(), 1);
}
