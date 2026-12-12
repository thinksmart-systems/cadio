//! Compare the actual mounted viewport camera with the pixels rendered by wgpu.
use super::{native::Mounted, view::extent};
use cadio_app::{gpu, shell_nsh::state::Workbench};
use serde_json::json;
fn box_window(w: f32, h: f32) -> Mounted {
    box_window_scaled(w, h, 1.)
}
fn box_window_scaled(w: f32, h: f32, scale: f32) -> Mounted {
    let mut a = Mounted::scaled(Workbench::new(), w, h, scale);
    a.call(
        "doc.create_body",
        json!({"width":20.,"height":30.,"below":5.,"above":5.}),
    )
    .unwrap();
    a.call("view.fit", json!({})).unwrap();
    a
}
fn check_at_scale(w: f32, h: f32, scale: f32) {
    let a = box_window_scaled(w, h, scale);
    let (bounds, vp) = extent(&a);
    let [left, top, right, bottom] = bounds;
    let extent = (left, top, right, bottom);
    let (pane_width, pane_height) = (vp.width, vp.height);
    let b = a.state.borrow();
    let s = b.session();
    let drawn = gpu::capture(
        &s.scene(),
        s.view().camera(),
        (vp.width * scale).round() as u32,
        (vp.height * scale).round() as u32,
        [18, 20, 23],
    );
    let (left, top, right, bottom) = extent;
    println!(
        "PANE {pane_width} x {pane_height} camera x {left:.1}..{right:.1} y {top:.1}..{bottom:.1}"
    );
    // The camera frames: the box sits inside with a margin at this aspect too.
    assert!(left >= 0.01 * pane_width, "clears the left edge: {left}");
    assert!(right <= 0.99 * pane_width, "clears the right edge: {right}");
    assert!(top >= 0.01 * pane_height, "clears the top edge: {top}");
    assert!(
        bottom <= 0.99 * pane_height,
        "clears the bottom edge: {bottom}"
    );

    let Some(capture) = drawn else {
        assert!(
            std::env::var_os("CADIO_REQUIRE_GPU").is_none(),
            "GPU required"
        );
        return;
    };
    let size = (capture.width, capture.height);
    let pixels = image::load_from_memory(&capture.png)
        .unwrap()
        .to_rgba8()
        .into_raw();
    let (mut x0, mut x1) = (u32::MAX, 0u32);
    let (mut y0, mut y1) = (u32::MAX, 0u32);
    let mut count = 0u32;
    for row in 0..size.1 {
        for column in 0..size.0 {
            let index = ((row * size.0 + column) * 4) as usize;
            let tone = pixels[index] as u32 + pixels[index + 1] as u32 + pixels[index + 2] as u32;
            // The clear is the viewport's own near-black; the body is a lit grey.
            if tone > 200 {
                count += 1;
                (x0, x1) = (x0.min(column), x1.max(column));
                (y0, y1) = (y0.min(row), y1.max(row));
            }
        }
    }
    assert!(count > 0, "the body is drawn");
    let scale_x = size.0 as f32 / pane_width;
    let scale_y = size.1 as f32 / pane_height;
    let drawn = (
        x0 as f32 / scale_x,
        y0 as f32 / scale_y,
        (x1 + 1) as f32 / scale_x,
        (y1 + 1) as f32 / scale_y,
    );
    println!(
        "PICTURE drawn {:.1}..{:.1} x {:.1}..{:.1} (target {} x {} at {scale_x} x {scale_y})",
        drawn.0, drawn.2, drawn.1, drawn.3, size.0, size.1
    );
    // A silhouette is drawn a line's width outside the projected corners, so the tolerance is
    // a few pixels rather than one.
    let tolerance = 6.0;
    assert!(
        (drawn.0 - left).abs() <= tolerance && (drawn.2 - right).abs() <= tolerance,
        "the picture's width is the camera's: drawn {:.1}..{:.1} against {left:.1}..{right:.1}",
        drawn.0,
        drawn.2
    );
    assert!(
        (drawn.1 - top).abs() <= tolerance && (drawn.3 - bottom).abs() <= tolerance,
        "the picture's height is the camera's: drawn {:.1}..{:.1} against {top:.1}..{bottom:.1}",
        drawn.1,
        drawn.3
    );
}

#[test]
fn a_box_is_framed_and_drawn_where_the_camera_says_at_a_portrait_window() {
    check_at_scale(941., 1030., 1.);
}
#[test]
fn the_picture_agrees_with_the_camera_at_twice_the_display_scale() {
    check_at_scale(941., 1030., 2.);
}
#[test]
fn a_box_is_framed_and_drawn_where_the_camera_says_at_a_landscape_window() {
    check_at_scale(1458., 892., 1.);
}
#[test]
fn a_pane_that_changes_size_is_framed_again() {
    let mut a = box_window(941., 1030.);
    let before = a.handle("viewport");
    a.resize(941. - before.width * 0.3, 1030.);
    let framed = |app: &Mounted| {
        let ([l, t, r, b], vp) = extent(app);
        assert!(
            l >= 0. && t >= 0. && r <= vp.width && b <= vp.height,
            "{l} {t} {r} {b} {vp:?}"
        );
    };
    // Crossing the narrow-window breakpoint first releases the inspector's space.
    assert!(!a.has("panel:properties"));
    assert!(a.handle("viewport").width > before.width);
    framed(&a);
    a.click("workspace:side");
    assert!(a.has("panel:properties"));
    assert!(a.handle("viewport").width < before.width);
    framed(&a);
}
#[test]
fn opening_a_document_frames_the_body_it_holds() {
    let dir = std::env::temp_dir().join(format!("cadio-framing-native-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    cadio_app::session::program::with_data_dir(&dir, || {
        let mut a = Mounted::sized(Workbench::new(), 941., 1030.);
        a.call("doc.create_cylinder", json!({"radius":6.,"height":10.}))
            .unwrap();
        let p = dir.join("body.cadio");
        a.call("doc.save", json!({"path":p})).unwrap();
        let mut reopened = Workbench::new();
        reopened.open_path(&p).unwrap();
        let a = Mounted::sized(reopened, 941., 1030.);
        let ([l, t, r, b], vp) = extent(&a);
        assert!(l >= 0. && t >= 0. && r <= vp.width && b <= vp.height);
    });
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn manually_moving_the_camera_preserves_its_framing_across_a_resize() {
    let mut a = box_window(941., 1030.);
    a.call("view.pan", json!({"dx":22.,"dy":-18.})).unwrap();
    let cam = *a.state.borrow().session().view().camera();
    a.resize(790., 1040.);
    assert_eq!(*a.state.borrow().session().view().camera(), cam);
}
#[test]
fn opening_a_document_frames_it_without_waiting_for_another_paint() {
    let dir = std::env::temp_dir().join(format!("cadio-framing-no-paint-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    cadio_app::session::program::with_data_dir(&dir, || {
        let mut writer = Workbench::new();
        writer
            .call("doc.create_cylinder", json!({"radius":6.,"height":10.}))
            .unwrap();
        let p = dir.join("body.cadio");
        writer.call("doc.save", json!({"path":p})).unwrap();
        let a = Mounted::sized(Workbench::new(), 941., 1030.);
        a.state.borrow_mut().open_path(&p).unwrap();
        let ([l, t, r, b], vp) = extent(&a);
        assert!(l >= 0. && t >= 0. && r <= vp.width && b <= vp.height);
    });
    std::fs::remove_dir_all(dir).unwrap();
}
