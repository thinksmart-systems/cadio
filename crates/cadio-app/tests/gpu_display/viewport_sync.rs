//! The camera's viewport has to follow the painted size, even when the session is handed a fresh view.
//!
//! Opening a document resets the session's view — and a `ViewState` starts with a 0x0 viewport, because a
//! session that has never been painted has no size. A shell that only re-synchronised when the *reported*
//! size changed would leave the camera at 0x0: `view_projection` declines it, the GPU frame is never
//! drawn, and the window keeps the previous picture under a canvas that has projected the new one.

use cadio_app::Shell;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

#[gpui_kit::test]
fn opening_a_document_leaves_the_camera_at_the_painted_size(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(1.0)));

    let path = std::env::temp_dir().join("cadio-viewport-sync.cadio");
    let path_text = path.to_string_lossy().into_owned();
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 6.0, "height": 10.0 }),
                    cx,
                )
                .expect("a cylinder");
            shell
                .call("doc.save", json!({ "path": path_text.clone() }), cx)
                .expect("saved");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let painted = cx.update(|_, cx| view.read(cx).painted_size());
    let before = cx.update(|_, cx| view.read(cx).session().view().viewport());
    println!("VIEWPORT painted {painted:?}, before the open {before:?}");

    // Opening hands the session a fresh view, whose viewport is 0x0 — and *no size changes*, so nothing
    // that keys on the reported size would notice.
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.new", json!({}), cx)
                .expect("a new document");
            shell
                .call("doc.open", json!({ "path": path_text.clone() }), cx)
                .expect("opened");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let (painted, after, frame) = cx.update(|_, cx| {
        let shell = view.read(cx);
        (
            shell.painted_size(),
            shell.session().view().viewport(),
            shell.clone_gpu_frame_size(),
        )
    });
    println!("VIEWPORT after the open {after:?}, gpu frame {frame:?}");
    assert!(
        (after.width - painted.0).abs() < 0.5 && (after.height - painted.1).abs() < 0.5,
        "the camera is at the painted size after a document is opened: {after:?} against {painted:?}"
    );
    assert!(
        frame.is_some(),
        "and a GPU frame can be built, which a 0x0 viewport makes impossible"
    );
}
