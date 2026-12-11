//! What happens to a viewport picture when the next one replaces it.
//!
//! The atlas keeps a texture per image id for the life of the window, and the viewport makes a new
//! image every frame. Unless the replaced image is taken back out, the atlas grows by one texture per
//! repaint — which is a graphics-memory leak that looks like "the app is fine" until the driver says
//! there is no memory left.

use std::sync::Arc;

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

use cadio_app::Shell;

fn window(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

/// One frame of a document with a body in it, and the picture that frame painted.
fn frame(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
) -> Arc<gpui_kit::RenderImage> {
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|_, cx| view.read(cx).gpu_image())
        .expect("the viewport painted a frame")
}

#[gpui_kit::test]
fn a_replaced_frame_leaves_no_texture_in_the_atlas(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.create_body", json!({}), cx)
                .expect("a body to draw");
        })
    });

    let first = frame(cx, &view);
    assert!(
        cx.update(|window, _| window.has_image_atlas_entry(&first)),
        "the frame that was painted has a texture"
    );

    let second = frame(cx, &view);
    assert_ne!(first.id, second.id, "a new frame is a new image");
    assert!(
        !cx.update(|window, _| window.has_image_atlas_entry(&first)),
        "the replaced frame left its texture behind"
    );
    assert!(
        cx.update(|window, _| window.has_image_atlas_entry(&second)),
        "the frame being painted now still has one"
    );
}

#[gpui_kit::test]
fn ten_frames_leave_one_texture_not_ten(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.create_body", json!({}), cx)
                .expect("a body to draw");
        })
    });

    let mut painted = Vec::new();
    for _ in 0..10 {
        painted.push(frame(cx, &view));
    }
    let live = painted
        .iter()
        .filter(|image| cx.update(|window, _| window.has_image_atlas_entry(image)))
        .count();
    assert_eq!(
        live, 1,
        "ten repaints leave the current picture and nothing else; {} are still in the atlas",
        live
    );
    // And the one that is left is the one the viewport draws now.
    let current = cx
        .update(|_, cx| view.read(cx).gpu_image())
        .expect("a frame");
    assert_eq!(painted.last().map(|image| image.id), Some(current.id));
}

/// A window that changes size makes a new picture too, and the one from before the resize must not
/// stay behind: this is the case that also recreates the renderer.
#[gpui_kit::test]
fn a_resize_releases_the_frame_it_replaced(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.create_body", json!({}), cx)
                .expect("a body to draw");
        })
    });

    let before = frame(cx, &view);
    assert!(
        cx.update(|window, _| window.has_image_atlas_entry(&before)),
        "the frame before the resize has a texture"
    );

    cx.update(|window, _| {
        window.resize(gpui_kit::Size::new(
            gpui_kit::px(900.0),
            gpui_kit::px(700.0),
        ))
    });
    let after = frame(cx, &view);
    assert_ne!(before.id, after.id, "the resize painted a new picture");
    assert!(
        !cx.update(|window, _| window.has_image_atlas_entry(&before)),
        "the frame from before the resize is not left in the atlas"
    );
    assert!(
        cx.update(|window, _| window.has_image_atlas_entry(&after)),
        "the frame after the resize is paintable"
    );
}
