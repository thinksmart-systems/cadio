//! What one frame of the window costs, so a regression has a number to break.
//!
//! The element tree is what `render` builds and `CADIO_TRACE_FRAMES=1` times; this test times the whole
//! pass the harness performs — render, layout and paint — so the two together say where a frame goes.
//! It asserts a loose bound only: the reading that matters is printed.

use std::time::Instant;

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

use cadio_app::Shell;

#[gpui_kit::test]
fn a_frame_costs_what_it_costs(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::new(window, cx);
        shell.set_frame_pump(false);
        shell
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a body to draw");
        })
    });

    // Warm: the first frames pay for layout of everything at once.
    for _ in 0..10 {
        cx.update(|window, cx| window.render_frame(cx));
    }
    let frames = 60;
    let started = Instant::now();
    for _ in 0..frames {
        cx.update(|window, cx| window.render_frame(cx));
    }
    let mean = started.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!("FRAME_COST mean {mean:.2} ms over {frames} frames of a window with one body");

    // A frame that takes longer than a quarter of a second would be a defect, not a measurement.
    assert!(mean < 250.0, "a frame costs {mean:.1} ms");
}
