//! Framing a body in a pane that is taller than it is wide.
//!
//! The operators saw a body filling the window and running off its edges, in a 941 x 1030
//! window. `Camera::fit` is tested at 800 x 600 and 600 x 800; this asks the same question at
//! the shape the window actually had, in a window of that shape, and then asks whether the
//! picture agrees with the camera that framed it — because a stretched image looks exactly like
//! a camera that framed nothing.

use cadio_app::Shell;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

/// A window of the shape the overflow was seen in, with one box built and fitted.
fn portrait_window(
    width: f32,
    height: f32,
    cx: &mut TestAppContext,
) -> (gpui_kit::WindowHandle<Shell>, gpui_kit::VisualTestContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            Shell::new(window, cx)
        },
    );
    let mut visual = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
    handle
        .update(&mut visual, |shell, _, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 30.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a body");
            shell.call("view.fit", json!({}), cx).expect("fit runs");
        })
        .expect("the shell");
    visual.update(|window, cx| window.render_frame(cx));
    (handle, visual)
}

fn check(width: f32, height: f32, cx: &mut TestAppContext) {
    check_at_scale(width, height, 1.0, cx);
}

fn check_at_scale(width: f32, height: f32, scale: f32, cx: &mut TestAppContext) {
    let (handle, mut visual) = portrait_window(width, height, cx);
    if scale != 1.0 {
        // The window this was found in is a HiDPI one: the canvas is logical, the GPU target is
        // device, and only this setting makes the two rectangles differ. Every earlier test
        // pinned the scale at one, so the disagreement could not be seen.
        handle
            .update(&mut visual, |shell, _, _| shell.report_scale(scale))
            .expect("the shell");
        visual.update(|window, cx| window.render_frame(cx));
        handle
            .update(&mut visual, |shell, _, cx| {
                shell.call("view.fit", json!({}), cx).expect("fit runs");
            })
            .expect("the shell");
        visual.update(|window, cx| window.render_frame(cx));
    }
    let (pane, extent, drawn) = handle
        .update(&mut visual, |shell, _, cx| {
            let (pane_width, pane_height) = shell.painted_size();
            let viewport = cadio_viewer::Viewport::new(pane_width, pane_height);
            let bounds = shell.session().scene_bounds().expect("a body to frame");
            let camera = *shell.session().view().camera();
            let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
            for corner in bounds.corners() {
                let projected = camera
                    .project(corner, viewport)
                    .unwrap_or_else(|| panic!("{corner:?} is behind the eye"));
                left = left.min(projected.screen.x);
                right = right.max(projected.screen.x);
                top = top.min(projected.screen.y);
                bottom = bottom.max(projected.screen.y);
            }
            let _ = cx;
            (
                (pane_width, pane_height),
                (left, top, right, bottom),
                shell.gpu_frame(),
            )
        })
        .expect("the shell");

    let (pane_width, pane_height) = pane;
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

    let Some((pixels, size)) = drawn else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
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

#[gpui_kit::test]
fn a_box_is_framed_and_drawn_where_the_camera_says_at_a_portrait_window(cx: &mut TestAppContext) {
    check(941.0, 1030.0, cx);
}

#[gpui_kit::test]
fn the_picture_agrees_with_the_camera_at_twice_the_display_scale(cx: &mut TestAppContext) {
    check_at_scale(941.0, 1030.0, 2.0, cx);
}

#[gpui_kit::test]
fn a_box_is_framed_and_drawn_where_the_camera_says_at_a_landscape_window(cx: &mut TestAppContext) {
    check(1458.0, 892.0, cx);
}

#[gpui_kit::test]
fn a_pane_that_changes_size_is_framed_again(cx: &mut TestAppContext) {
    // The window this was found in: the pane was fitted while the properties panel was one
    // width, then the panel grew — a transaction's parameter rows — and the body, framed for the
    // narrower rectangle, ran through the edges of the wider one. A fit for the old size is not a
    // fit; while the camera is still the one the app chose, a new size frames again.
    let (handle, mut visual) = portrait_window(941.0, 1030.0, cx);
    let before = handle
        .update(&mut visual, |shell, _, _| shell.painted_size())
        .expect("the shell");
    // The pane narrows, as it does when the properties panel takes more room.
    let after = (before.0 * 0.7, before.1);
    handle
        .update(&mut visual, |shell, _, _| {
            shell.report_painted(after.0, after.1)
        })
        .expect("the shell");
    visual.update(|window, cx| window.render_frame(cx));

    let (left, top, right, bottom) = handle
        .update(&mut visual, |shell, _, _| {
            let viewport = cadio_viewer::Viewport::new(after.0, after.1);
            let bounds = shell.session().scene_bounds().expect("a body to frame");
            let camera = *shell.session().view().camera();
            let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
            for corner in bounds.corners() {
                let projected = camera.project(corner, viewport).expect("on screen");
                left = left.min(projected.screen.x);
                right = right.max(projected.screen.x);
                top = top.min(projected.screen.y);
                bottom = bottom.max(projected.screen.y);
            }
            (left, top, right, bottom)
        })
        .expect("the shell");
    println!("RESIZE pane {after:?} camera x {left:.1}..{right:.1} y {top:.1}..{bottom:.1}");
    assert!(
        right <= after.0 && bottom <= after.1 && left >= 0.0 && top >= 0.0,
        "the body is inside the new pane"
    );
}

#[gpui_kit::test]
fn opening_a_document_frames_the_body_it_holds(cx: &mut TestAppContext) {
    // A saved document carries no camera, so a fresh window opens at the default distance; the
    // open has to frame what it read. Without that a cylinder of radius 6 at distance 10 fills the
    // pane and runs off it, which reads as a broken view rather than a zoomed one.
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(941.0), gpui_kit::px(1030.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            Shell::new(window, cx)
        },
    );
    let mut visual = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
    let path = std::env::temp_dir().join("cadio-framing-open.cadio");
    let path_text = path.to_string_lossy().into_owned();
    handle
        .update(&mut visual, |shell, _, cx| {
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
            shell
                .call("doc.new", json!({}), cx)
                .expect("a new document");
        })
        .expect("the shell");
    visual.update(|window, cx| window.render_frame(cx));
    handle
        .update(&mut visual, |shell, _, cx| {
            shell
                .call("doc.open", json!({ "path": path_text.clone() }), cx)
                .expect("opened");
        })
        .expect("the shell");
    visual.update(|window, cx| window.render_frame(cx));

    let (pane, extent) = handle
        .update(&mut visual, |shell, _, _| {
            let pane = shell.painted_size();
            let viewport = cadio_viewer::Viewport::new(pane.0, pane.1);
            let bounds = shell.session().scene_bounds().expect("a body to frame");
            let camera = *shell.session().view().camera();
            let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
            for corner in bounds.corners() {
                let projected = camera.project(corner, viewport).expect("on screen");
                left = left.min(projected.screen.x);
                right = right.max(projected.screen.x);
                top = top.min(projected.screen.y);
                bottom = bottom.max(projected.screen.y);
            }
            (pane, (left, top, right, bottom))
        })
        .expect("the shell");
    let (left, top, right, bottom) = extent;
    println!("OPEN pane {pane:?} extent x {left:.1}..{right:.1} y {top:.1}..{bottom:.1}");
    assert!(
        left >= 0.0 && top >= 0.0 && right <= pane.0 && bottom <= pane.1,
        "the body it read is inside the pane"
    );
}

#[gpui_kit::test]
fn opening_a_document_frames_it_without_waiting_for_another_paint(cx: &mut TestAppContext) {
    // The bug the operator saw: a document opened from the start card kept the default camera
    // (distance 6) and drew its body through the pane's edges. The fit ran in `render`, and the
    // paint that followed the open could reach it with no scene yet — leaving `needs_fit` set with
    // nothing left to invalidate the window, so the fit never happened. The fit now runs where the
    // geometry is known, inside the command, so it does not depend on a later paint at all.
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(941.0), gpui_kit::px(1030.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            Shell::new(window, cx)
        },
    );
    let mut visual = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
    let path = std::env::temp_dir().join("cadio-framing-nopaint.cadio");
    let path_text = path.to_string_lossy().into_owned();
    let distance = handle
        .update(&mut visual, |shell, _, cx| {
            shell.report_painted(479.0, 842.0);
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
            shell
                .call("doc.new", json!({}), cx)
                .expect("a new document");
            // No render between the new document and the open: the open alone must frame it.
            shell
                .call("doc.open", json!({ "path": path_text.clone() }), cx)
                .expect("opened");
            shell.session().view().camera().distance()
        })
        .expect("the shell");
    println!("NO-PAINT distance {distance:.2}");
    assert!(
        distance > 20.0,
        "the camera framed the body it read, not the default distance: {distance:.2}"
    );
}
