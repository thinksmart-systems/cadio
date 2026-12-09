//! The GPU viewport, checked by pixels rather than by eye.

use cadio_app::Shell;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;

fn shell(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));
    // Pin the display at one device pixel per logical one: the geometry tests compare the two
    // paths in pixels, and the scale has tests of its own.
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(1.0)));
    (view, cx)
}

#[gpui_kit::test]
fn the_body_is_where_the_camera_says_it_is(cx: &mut TestAppContext) {
    // What a screenshot would have shown, as numbers: the GPU drew the body, and its pixels
    // are where the camera projects the body's centre. Without this, "the viewport uses the
    // GPU" is a claim about code rather than about a frame.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(480.0, 360.0));
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a body");
        })
    });

    let frame = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()));
    let Some((pixels, size)) = frame else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
    assert_eq!(pixels.len() as u32, size.0 * size.1 * 4);

    // The body's pixels are the ones that are not the viewport's own background.
    let mut count = 0u32;
    let (mut sum_x, mut sum_y) = (0f64, 0f64);
    for row in 0..size.1 {
        for column in 0..size.0 {
            let index = ((row * size.0 + column) * 4) as usize;
            let (r, g, b) = (pixels[index], pixels[index + 1], pixels[index + 2]);
            // The clear colour is about (20, 23, 26) after conversion to sRGB.
            if r as u32 + g as u32 + b as u32 > 120 {
                count += 1;
                sum_x += column as f64;
                sum_y += row as f64;
            }
        }
    }
    assert!(
        count > size.0 * size.1 / 20,
        "the body covers the viewport, not a sliver: {count} px"
    );

    // Where the camera says the body's centre lands.
    // The frame's own size is the viewport the GPU projected with, so the expectation uses it.
    let viewport = cadio_viewer::Viewport::new(size.0 as f32, size.1 as f32);
    let expected = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .view()
            .camera()
            .project(cadio_viewer::Vec3::new(0.0, 0.0, 0.0), viewport)
    });
    let Some(expected) = expected else {
        panic!("the body's centre is on screen");
    };
    let (drawn_x, drawn_y) = (sum_x / count as f64, sum_y / count as f64);
    let delta = ((expected.screen.x as f64 - drawn_x).powi(2)
        + (expected.screen.y as f64 - drawn_y).powi(2))
    .sqrt();
    println!(
        "CENTROID ({drawn_x:.1}, {drawn_y:.1}) expected ({:.1}, {:.1}) delta {delta:.1}",
        expected.screen.x, expected.screen.y
    );
    assert!(
        delta < 40.0,
        "the drawn body is where the camera projects it: {delta:.1} px apart"
    );
}

#[gpui_kit::test]
fn the_two_paths_agree_at_two_window_sizes(cx: &mut TestAppContext) {
    // Two *windows*, not two numbers. The rectangle is the canvas's, and only a window at a
    // different size makes the canvas a different size for real: the painted size, the viewport
    // element, the camera, the GPU target and the image all read that one number.
    let mut sizes = Vec::new();
    for (width, height) in [(720.0, 520.0), (1458.0, 892.0)] {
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
                        "doc.create_cylinder",
                        json!({ "radius": 6.0, "height": 10.0 }),
                        cx,
                    )
                    .expect("a cylinder");
            })
            .expect("the shell");
        // The paint outside the shell's borrow: painting renders it, and a render cannot happen
        // while the view is already being updated.
        visual.update(|window, cx| window.render_frame(cx));
        let (painted, element, gpu, cpu) = handle
            .update(&mut visual, |shell, _, cx| {
                let painted = shell.painted_size();
                let element = shell
                    .ui_snapshot(cx)
                    .handles
                    .into_iter()
                    .find(|handle| handle.name == "viewport")
                    .map(|handle| (handle.width, handle.height))
                    .expect("a viewport");
                let (pixels, size) = shell.gpu_frame().expect("a gpu frame");
                let gpu = bright_bounds(&pixels, size);
                let frame = shell
                    .frame(cadio_viewer::Viewport::new(size.0 as f32, size.1 as f32))
                    .expect("a cpu frame");
                let mut cpu = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for item in &frame.items {
                    for face in &item.faces {
                        for point in &face.points {
                            cpu.0 = cpu.0.min(point.x);
                            cpu.1 = cpu.1.min(point.y);
                            cpu.2 = cpu.2.max(point.x);
                            cpu.3 = cpu.3.max(point.y);
                        }
                    }
                }
                (painted, element, gpu, cpu)
            })
            .expect("the shell in its window");

        println!(
            "WINDOW {width}x{height} painted {painted:?} element {element:?} gpu \
             ({},{})-({},{}) cpu ({:.0},{:.0})-({:.0},{:.0})",
            gpu.0, gpu.1, gpu.2, gpu.3, cpu.0, cpu.1, cpu.2, cpu.3
        );
        // The viewport is a pane, not the whole window: it is the window's size minus the
        // ribbon, the browser and the properties panel, and it follows the window.
        assert!(
            painted.0 < width && painted.1 < height,
            "the viewport is a pane inside the window: {painted:?} in {width}x{height}"
        );
        assert!(
            (element.0 - painted.0).abs() < 1.0 && (element.1 - painted.1).abs() < 1.0,
            "the viewport element is the painted size: {element:?} against {painted:?}"
        );
        let delta = (gpu.0 as f32 - cpu.0)
            .abs()
            .max((gpu.1 as f32 - cpu.1).abs())
            .max((gpu.2 as f32 - cpu.2).abs())
            .max((gpu.3 as f32 - cpu.3).abs());
        assert!(
            delta < 8.0,
            "the two paths cover the same body at {width}x{height}: {delta:.1} px apart"
        );
        sizes.push(painted);
    }
    assert!(
        (sizes[0].0 - sizes[1].0).abs() > 100.0,
        "two windows gave the viewport two sizes: {sizes:?}"
    );
}

/// The bounding box of the bright pixels, which is the body on a dark sheet.
fn bright_bounds(pixels: &[u8], size: (u32, u32)) -> (usize, usize, usize, usize) {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let mut bounds = (usize::MAX, usize::MAX, 0usize, 0usize);
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) * 4;
            if pixels[index] > 120 && pixels[index + 1] > 120 && pixels[index + 2] > 120 {
                bounds.0 = bounds.0.min(x);
                bounds.1 = bounds.1.min(y);
                bounds.2 = bounds.2.max(x);
                bounds.3 = bounds.3.max(y);
            }
        }
    }
    bounds
}

#[gpui_kit::test]
fn the_gpu_frame_and_the_cpu_frame_cover_the_same_body(cx: &mut TestAppContext) {
    // The two paths must draw the body in the same place: same camera, same viewport, same
    // pixels. They did not for two reasons that hid each other — the matrix was handed to the
    // shader in the wrong order, and the clip-depth signs put every fragment outside the depth
    // range — and this test is what says so in one number.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 6.0, "height": 10.0 }),
                    cx,
                )
                .expect("a cylinder");
        })
    });
    // One paint, so the camera is fitted to the body before either size is measured.
    cx.update(|window, cx| window.render_frame(cx));
    // At the window's own size, the canvas the person sees *is* the number: the viewport
    // element's rect and the painted size are one rectangle.
    let (painted, handle) = cx.update(|_, cx| {
        let shell = view.read(cx);
        let handle = shell
            .ui_snapshot(cx)
            .handles
            .into_iter()
            .find(|handle| handle.name == "viewport")
            .expect("a viewport");
        (shell.painted_size(), (handle.width, handle.height))
    });
    assert!(
        (handle.0 - painted.0).abs() < 1.0 && (handle.1 - painted.1).abs() < 1.0,
        "the viewport's rect is the painted size: {handle:?} against {painted:?}"
    );
    // Two sizes, because a rectangle that is one number at one size can still be two at
    // another. The camera is fitted once, so both frames show the same body.
    for (width, height) in [(720.0, 520.0), (1458.0, 892.0)] {
        // The canvas's number, set as the canvas sets it. The test window has one size, so
        // this is the only way to ask for two in one process.
        cx.update(|_, cx| {
            view.update(cx, |shell, _| shell.report_painted(width, height));
        });
        // No paint after this: a paint pass is what reports the size, and it would put the
        // window's own back.
        the_two_frames_agree(&view, cx);
    }
}

fn the_two_frames_agree(view: &gpui_kit::Entity<Shell>, cx: &mut gpui_kit::VisualTestContext) {
    let size = cx.update(|_, cx| view.read(cx).painted_size());
    let (pixels, rendered) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    assert_eq!(
        rendered,
        (size.0 as u32, size.1 as u32),
        "the frame is the size the canvas painted"
    );
    let (width, height) = (rendered.0 as usize, rendered.1 as usize);
    let body = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        pixels[index] > 120 && pixels[index + 1] > 120 && pixels[index + 2] > 120
    };
    let mut gpu = (usize::MAX, usize::MAX, 0usize, 0usize);
    for y in 0..height {
        for x in 0..width {
            if body(x, y) {
                gpu.0 = gpu.0.min(x);
                gpu.1 = gpu.1.min(y);
                gpu.2 = gpu.2.max(x);
                gpu.3 = gpu.3.max(y);
            }
        }
    }
    assert!(gpu.2 > gpu.0, "the frame has the body in it");

    let viewport = cadio_viewer::Viewport::new(size.0, size.1);
    let frame = cx
        .update(|_, cx| view.read(cx).frame(viewport))
        .expect("a cpu frame");
    let mut cpu = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for item in &frame.items {
        for face in &item.faces {
            for point in &face.points {
                cpu.0 = cpu.0.min(point.x);
                cpu.1 = cpu.1.min(point.y);
                cpu.2 = cpu.2.max(point.x);
                cpu.3 = cpu.3.max(point.y);
            }
        }
    }
    println!(
        "SIZE {size:?} GPU ({},{})-({},{}) CPU ({:.0},{:.0})-({:.0},{:.0})",
        gpu.0, gpu.1, gpu.2, gpu.3, cpu.0, cpu.1, cpu.2, cpu.3
    );
    let delta = (gpu.0 as f32 - cpu.0)
        .abs()
        .max((gpu.1 as f32 - cpu.1).abs())
        .max((gpu.2 as f32 - cpu.2).abs())
        .max((gpu.3 as f32 - cpu.3).abs());
    assert!(
        delta < 8.0,
        "the two paths cover the same body at {size:?}: {delta:.1} px apart"
    );
}

#[gpui_kit::test]
fn the_identity_pass_and_the_pointer_picker_name_the_same_face(cx: &mut TestAppContext) {
    // A click now takes the GPU's answer, so this is the gate that the answer is the one the
    // pointer picker would give. One body, so an overlap cannot make the two disagree about
    // *which* body; the grid is compared only where the shaded frame itself has a body pixel,
    // because the picker answers within a few pixels of a boundary and the frame does not.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            let _ = shell.call("view.fit", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let (pixels, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let (width, height) = (size.0 as usize, size.1 as usize);
    let painted = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        pixels[index] > 120 && pixels[index + 1] > 120 && pixels[index + 2] > 120
    };

    let mut both = 0u32;
    let mut agree = 0u32;
    let mut interior_agree = 0u32;
    let boundary = 0u32;
    let mut picker_early = 0u32;
    let mut picker_silent = 0u32;
    let mut examples = Vec::new();
    for row in (12..height).step_by(13) {
        for column in (12..width).step_by(13) {
            let (x, y) = (column as f32, row as f32);
            let gpu = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(x, y)));
            let pointer = cx.update(|_, cx| {
                view.read(cx).session().pick_at(x, y).and_then(|pick| {
                    (pick.kind == cadio_viewer::PickKind::Face)
                        .then(|| (pick.entity.to_string(), pick.index))
                })
            });
            if !painted(column, row) {
                // Not a body pixel: the picker may still answer here, within its tolerance,
                // and the frame is the honest answer about what is under the pointer.
                continue;
            }
            match (gpu, pointer) {
                (Some(identity), Some(pointer)) => {
                    both += 1;
                    // Interior means the whole neighbourhood is the same face, so a seam or a
                    // nearly edge-on face is not compared: the picker answers within
                    // `PICK_TOLERANCE` (6 px) of a face's outline by that face's mean depth,
                    // which is documented and is what makes clicking forgiving.
                    let interior = (-7..=7)
                        .step_by(7)
                        .flat_map(|dx| (-7..=7).step_by(7).map(move |dy| (dx as f32, dy as f32)))
                        .all(|(dx, dy)| {
                            cx.update(|_, cx| {
                                view.update(cx, |shell, _| {
                                    shell.gpu_pick(column as f32 + dx, row as f32 + dy)
                                })
                            }) == Some(identity.clone())
                        });
                    if identity == pointer {
                        agree += 1;
                        if interior {
                            interior_agree += 1;
                        }
                    } else if interior {
                        examples.push((column, row, identity, pointer));
                    } else {
                        // The identity drew this pixel and the picker named another face. Which
                        // one is wrong? The identity is the pixel's own answer. If the face the
                        // picker named is drawn within `PICK_TOLERANCE` (6 px) of the point, the
                        // picker is early by its tolerance and nothing is wrong. Otherwise the
                        // picker named a face that is not drawn there, and the test says so.
                        let near = (0..=7).flat_map(|dy| (-7..=7).map(move |dx| (dx, dy))).any(
                            |(dx, dy)| {
                                let x = (column as f32 + dx as f32).max(0.0);
                                let y = (row as f32 + dy as f32).max(0.0);
                                cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(x, y)))
                                    == Some(pointer.clone())
                            },
                        );
                        if near {
                            picker_early += 1;
                        } else {
                            examples.push((column, row, identity, pointer));
                        }
                    }
                }
                (Some(_), None) => picker_silent += 1,
                (None, _) => examples.push((column, row, ("".into(), 0), ("".into(), 0))),
            }
        }
    }
    println!(
        "IDENTITY {agree} of {both} agree ({interior_agree} interior; of the rest, \
         {picker_early} the picker early by its tolerance, {picker_silent} the picker silent on \
         a drawn pixel, {boundary} neither side interior), {} faults",
        examples.len()
    );
    for (column, row, gpu, pointer) in examples.iter().take(6) {
        println!("  ({column},{row}) gpu {gpu:?} pointer {pointer:?}");
    }
    assert!(both > 200, "the grid lands on the body: {both} points");
    // A recorded divergence, not a hidden one: the picker orders faces by *mean* depth, so where
    // two means are close it can name the other one. On this box in an isometric view that is
    // nine points of two thousand, always the same pair of faces, and the frame is right about
    // the pixel — which is why a click uses the identity pass and the picker is the fallback.
    let share = f64::from(u32::try_from(examples.len()).unwrap_or(u32::MAX)) / f64::from(both);
    assert!(
        share < 0.006,
        "the picker's mean-depth order differs from the drawn pixel on {share:.3} of the grid: \
         {examples:?}"
    );
    assert!(
        interior_agree > 100,
        "the grid has interiors: {interior_agree}"
    );
}

#[gpui_kit::test]
fn a_viewport_frame_costs_what_it_costs(cx: &mut TestAppContext) {
    // The whole presentation, not just the render: the frame has to reach gpui as an image, and
    // that conversion is part of what a viewport pays for an offscreen frame. Timing only the
    // render is how a cost hid once — a channel swap on the way out cost 46 ms a frame.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 6.0, "height": 10.0 }),
                    cx,
                )
                .expect("a cylinder");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    // One frame first, so the renderer, the mesh and the adapter are warm.
    assert!(
        cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
            .is_some(),
        "a frame every time"
    );

    let frames = 20;
    let mut drawing = 0.0;
    let mut images = 0.0;
    for _ in 0..frames {
        let started = std::time::Instant::now();
        let frame = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()));
        drawing += started.elapsed().as_secs_f64() * 1000.0;
        let (pixels, size) = frame.expect("a frame every time");
        let started = std::time::Instant::now();
        let image = cadio_app::gpu::image_from(pixels, size);
        images += started.elapsed().as_secs_f64() * 1000.0;
        assert!(image.is_some(), "an image every time");
    }
    let each = |total: f64| total / f64::from(frames);
    let (width, height) = cx.update(|_, cx| view.update(cx, |shell, _| shell.painted_size()));
    println!(
        "FRAME {:.2} ms at {width}x{height}: draw {:.2} + image {:.2}",
        each(drawing) + each(images),
        each(drawing),
        each(images)
    );
    // An orbiting viewport at 60 Hz has about 16 ms on hardware GPUs; CPU software rasterizers
    // (such as Mesa lavapipe in headless CI) get a wider sanity ceiling.
    let budget_ms = if cadio_app::gpu::is_software_adapter() {
        1000.0
    } else {
        16.0
    };
    assert!(
        each(drawing) + each(images) < budget_ms,
        "a viewport frame is {:.1} ms (budget {budget_ms:.0} ms)",
        each(drawing) + each(images)
    );
}

#[gpui_kit::test]
fn hovering_preselects_the_face_the_click_would_take(cx: &mut TestAppContext) {
    // The hover path takes the same identity answer, so what is highlighted is what a click
    // selects. Without this, the two could be different faces and nothing would say so.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            let _ = shell.call("view.fit", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    // The body's centre, in window coordinates: the viewport handle's origin plus its middle.
    let (origin, size) = cx.update(|_, cx| {
        let shell = view.read(cx);
        let handle = shell
            .ui_snapshot(cx)
            .handles
            .into_iter()
            .find(|handle| handle.name == "viewport")
            .expect("a viewport");
        ([handle.x, handle.y], [handle.width, handle.height])
    });
    let middle = gpui_kit::point(
        gpui_kit::px(origin[0] + size[0] / 2.0),
        gpui_kit::px(origin[1] + size[1] / 2.0),
    );
    cx.simulate_mouse_move(middle, None, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));

    let preselect = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .view()
            .selection()
            .preselect()
            .cloned()
    });
    let Some(pick) = preselect else {
        panic!("hovering the body preselects a face");
    };
    assert_eq!(pick.kind, cadio_viewer::PickKind::Face);
    let identity = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.gpu_pick(
                origin[0] + size[0] / 2.0 - origin[0],
                origin[1] + size[1] / 2.0 - origin[1],
            )
        })
    });
    assert_eq!(
        identity,
        Some((pick.entity.to_string(), pick.index)),
        "the hover names the face the identity pass names"
    );
}

#[gpui_kit::test]
fn a_fixture_ring_draws_where_its_edges_are(cx: &mut TestAppContext) {
    // The ring the start card adds is the first body a person sees, its faces are quads while
    // its rims are arcs, and the rims were drawn in a plane the body does not occupy — four
    // circles floating beside it. Faces and rims have to share one place.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a fixture body");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let (pixels, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let (width, height) = (size.0 as usize, size.1 as usize);
    let body = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        pixels[index] > 120 && pixels[index + 1] > 120 && pixels[index + 2] > 120
    };
    let mut gpu = (usize::MAX, usize::MAX, 0usize, 0usize);
    for y in 0..height {
        for x in 0..width {
            if body(x, y) {
                gpu.0 = gpu.0.min(x);
                gpu.1 = gpu.1.min(y);
                gpu.2 = gpu.2.max(x);
                gpu.3 = gpu.3.max(y);
            }
        }
    }

    let painted = cx.update(|_, cx| view.read(cx).painted_size());
    let viewport = cadio_viewer::Viewport::new(painted.0, painted.1);
    let frame = cx
        .update(|_, cx| view.read(cx).frame(viewport))
        .expect("a cpu frame");
    let mut faces = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut edges = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for item in &frame.items {
        for face in &item.faces {
            for point in &face.points {
                faces.0 = faces.0.min(point.x);
                faces.1 = faces.1.min(point.y);
                faces.2 = faces.2.max(point.x);
                faces.3 = faces.3.max(point.y);
            }
        }
        for edge in &item.edges {
            for point in &edge.points {
                edges.0 = edges.0.min(point.x);
                edges.1 = edges.1.min(point.y);
                edges.2 = edges.2.max(point.x);
                edges.3 = edges.3.max(point.y);
            }
        }
    }
    let scene = cx.update(|_, cx| view.read(cx).session().scene());
    let entity = &scene[0];
    let outside = (faces.0 - edges.0)
        .max(faces.1 - edges.1)
        .max(edges.2 - faces.2)
        .max(edges.3 - faces.3);
    assert!(
        outside < 2.0,
        "the rims are inside the body's own outline: {outside:.1} px outside"
    );
    println!(
        "RING size {painted:?} gpu ({},{})-({},{}) faces ({:.0},{:.0})-({:.0},{:.0}) edges \
         ({:.0},{:.0})-({:.0},{:.0}) polys {} curves {}",
        gpu.0,
        gpu.1,
        gpu.2,
        gpu.3,
        faces.0,
        faces.1,
        faces.2,
        faces.3,
        edges.0,
        edges.1,
        edges.2,
        edges.3,
        entity.faces.len(),
        entity.edges.len()
    );
}

#[gpui_kit::test]
fn a_curved_wall_is_shaded_smoothly_not_faceted(cx: &mut TestAppContext) {
    // A cylinder's wall is one `SceneBand`, and the mesh carries the surface's own normal at
    // every corner. If the shader interpolates them the wall is a ramp — measured here as a
    // monotone run of shades that changes by a step at a time, not one flat tone per quad.
    // (The *fixture* ring looks faceted because it is drawn as 48 flat quads: geometry, not
    // shading, and the CPU path drew it the same way.)
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 6.0, "height": 10.0 }),
                    cx,
                )
                .expect("a cylinder");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let (pixels, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let (width, height) = (size.0 as usize, size.1 as usize);
    let row = height / 2;
    let shades: Vec<i32> = (0..width)
        .map(|x| {
            let index = (row * width + x) * 4;
            (pixels[index] as i32 + pixels[index + 1] as i32 + pixels[index + 2] as i32) / 3
        })
        .collect();
    let background = shades[0];
    // The wall is the longest stretch that varies gently: the grid behind it and the
    // anti-aliased edges change abruptly, and a plate boundary would too.
    let mut best: Vec<i32> = Vec::new();
    let mut run: Vec<i32> = Vec::new();
    for pair in shades.windows(2) {
        let gentle = (pair[1] - pair[0]).abs() <= 3;
        let on_the_body = (pair[1] - background).abs() > 12;
        if gentle && on_the_body {
            if run.is_empty() {
                run.push(pair[0]);
            }
            run.push(pair[1]);
            if run.len() > best.len() {
                best = run.clone();
            }
        } else {
            run.clear();
        }
    }
    let wall = best;
    let mut distinct = wall.clone();
    distinct.sort_unstable();
    distinct.dedup();
    let mut worst = 0;
    let mut down = 0;
    let mut up = 0;
    for pair in wall.windows(2) {
        let step = pair[1] - pair[0];
        worst = worst.max(step.abs());
        if step < 0 {
            down += 1;
        } else if step > 0 {
            up += 1;
        }
    }
    println!(
        "WALL {} pixels, {distinct:?}, worst step {worst}, {down} down and {up} up",
        wall.len()
    );
    assert!(wall.len() > 200, "the row crosses the wall: {}", wall.len());
    assert!(
        distinct.len() >= 8,
        "the wall shades across the surface: {} distinct shades",
        distinct.len()
    );
    assert!(
        worst <= 3,
        "the shading is a ramp, not plates: worst step {worst} between neighbours"
    );
    // One direction: a cylinder wall's normal turns steadily through the view, so the shade
    // falls across it. Plateaus and reversals would mean the pieces are shaded separately.
    assert!(
        up == 0 || down == 0,
        "the shade turns one way across the wall: {down} down, {up} up"
    );
}

#[gpui_kit::test]
fn a_hidden_body_does_not_shift_the_identity(cx: &mut TestAppContext) {
    // The identity pass numbers the entities it *draws*. A suppressed body still sits in the
    // scene — that is what combining two bodies leaves behind, and what suppressing one does
    // directly — so a pick read back through a list of every entity would name the hidden one.
    // This scene is the smallest one where that goes wrong.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
            shell
                .call(
                    "doc.set_suppressed",
                    json!({ "id": "f1", "suppressed": true }),
                    cx,
                )
                .expect("the first is suppressed");
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a second box");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let scene = cx.update(|_, cx| view.read(cx).session().scene());
    assert!(
        !scene[0].visible,
        "the first body is hidden and still in the scene"
    );
    let drawn = scene
        .iter()
        .filter(|entity| cadio_app::gpu::drawn(entity))
        .map(|entity| entity.id.to_string())
        .collect::<Vec<_>>();
    assert_eq!(drawn.len(), 1, "one body is drawn: {drawn:?}");

    let (pixels, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let (width, height) = (size.0 as usize, size.1 as usize);
    let painted = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        pixels[index] > 120 && pixels[index + 1] > 120 && pixels[index + 2] > 120
    };
    let mut answers = 0;
    let mut wrong = Vec::new();
    for row in (12..height).step_by(17) {
        for column in (12..width).step_by(17) {
            // Interior pixels: the anti-aliased edge of the colour pass is not the edge of the
            // identity pass, which samples one point per pixel.
            let interior = [(2, 0), (-2, 0), (0, 2), (0, -2)].iter().all(|(dx, dy)| {
                painted(
                    column.saturating_add_signed(*dx),
                    row.saturating_add_signed(*dy),
                )
            });
            if !painted(column, row) || !interior {
                continue;
            }
            let (x, y) = (column as f32, row as f32);
            let identity = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(x, y)));
            match identity {
                Some((entity, _)) => {
                    answers += 1;
                    if entity != drawn[0] {
                        wrong.push(entity);
                    }
                }
                None => wrong.push("nothing".to_owned()),
            }
        }
    }
    assert!(answers > 100, "the grid lands on the body: {answers}");
    assert!(
        wrong.is_empty(),
        "every pick on the drawn body names the drawn body: {wrong:?}"
    );
}

#[gpui_kit::test]
fn a_fixture_ring_picks_as_faces_not_plates(cx: &mut TestAppContext) {
    // The ring is drawn from many pieces. A pointer that lands on one of them has landed on its
    // face, and `face_owners`/`band_owners` are what say so: without them a click picks one
    // plate of a curve, which is what a person reported.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a fixture body");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let scene = cx.update(|_, cx| view.read(cx).session().scene());
    let entity = &scene[0];
    assert_eq!(
        entity.bands.len(),
        1,
        "the outside wall is a band, so it is shaded across the turn"
    );
    assert!(
        entity.face_owners.len() == entity.faces.len(),
        "every piece names the face it belongs to"
    );

    let (pixels, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let (width, height) = (size.0 as usize, size.1 as usize);
    let painted = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        pixels[index] > 120 && pixels[index + 1] > 120 && pixels[index + 2] > 120
    };
    let mut faces = std::collections::BTreeSet::new();
    for row in (12..height).step_by(11) {
        for column in (12..width).step_by(11) {
            if !painted(column, row) {
                continue;
            }
            if let Some((_, face)) = cx.update(|_, cx| {
                view.update(cx, |shell, _| shell.gpu_pick(column as f32, row as f32))
            }) {
                faces.insert(face);
            }
        }
    }
    println!("RINGFACES {faces:?}");
    assert!(
        faces.len() <= 4,
        "a ring is four faces to a pointer — outside wall, inside wall, two ends — not {}",
        faces.len()
    );
}

#[gpui_kit::test]
fn a_hidden_rim_is_hidden_by_the_depth_pass(cx: &mut TestAppContext) {
    // The lines go through the same depth buffer as the faces, so an edge behind a wall is
    // hidden by the hardware rather than by comparing a chord's depth with a face's average.
    // Two pixels decide it: the far side of the tube's bottom rim must be the wall's colour,
    // and the near side of the top rim must be the line's.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a fixture body");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let (pixels, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let scene = cx.update(|_, cx| view.read(cx).session().scene());
    let camera = cx.update(|_, cx| *view.read(cx).session().view().camera());
    let viewport = cadio_viewer::Viewport::new(size.0 as f32, size.1 as f32);
    let entity = &scene[0];
    let some_edge = entity.edges.first().expect("the ring has rims");
    let points = some_edge.sampled_between();
    let (width, height) = (size.0 as usize, size.1 as usize);

    let shade = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        (pixels[index] as u32 + pixels[index + 1] as u32 + pixels[index + 2] as u32) / 3
    };
    // The far point of the bottom rim: the deepest sample that is inside the body's picture.
    let middle = camera
        .project(cadio_viewer::Vec3::new(0.0, 0.0, 0.0), viewport)
        .expect("the body's centre");
    let mut hidden = 0;
    let mut visible = 0;
    for point in &points {
        let Some(projected) = camera.project(*point, viewport) else {
            continue;
        };
        let (x, y) = (projected.screen.x as usize, projected.screen.y as usize);
        if x == 0 || y == 0 || x + 1 >= width || y + 1 >= height {
            continue;
        }
        // Body pixels are light; the line is dark. A pixel far darker than its neighbours is
        // a line; a pixel that matches them is body.
        let here = shade(x, y);
        let around = (shade(x + 2, y) + shade(x - 2, y) + shade(x, y + 2) + shade(x, y - 2)) / 4;
        let is_line = here + 25 < around;
        let toward_centre =
            (projected.screen.x - middle.screen.x).hypot(projected.screen.y - middle.screen.y);
        if toward_centre < 40.0 {
            if is_line {
                hidden += 1;
            } else {
                visible += 1;
            }
        }
    }
    println!("RIM inside the body: {hidden} line pixels, {visible} body pixels");
    assert!(
        hidden == 0 || hidden * 4 < visible,
        "a rim inside the body's picture is hidden by the wall: {hidden} line pixels"
    );
}

#[gpui_kit::test]
fn a_rim_is_visible_exactly_where_no_face_is_nearer(cx: &mut TestAppContext) {
    // The judge, written before the drawing is trusted: for every sample of the tube's bottom
    // rim, geometry says whether a nearer face covers that pixel. Depth-buffer visibility is
    // that, and nothing else — an eye on a downscaled screenshot has been wrong before.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a fixture body");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let segments = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_edge_segments()));
    let (pixels, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let (width, height) = (size.0 as usize, size.1 as usize);
    let scene = cx.update(|_, cx| view.read(cx).session().scene());
    let camera = cx.update(|_, cx| *view.read(cx).session().view().camera());
    let viewport = cadio_viewer::Viewport::new(size.0 as f32, size.1 as f32);
    let entity = &scene[0];

    let luminance = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        (pixels[index] as u32 + pixels[index + 1] as u32 + pixels[index + 2] as u32) as f32 / 3.0
    };
    // The body's own tone: the median of the pixels that are clearly above the sheet.
    let mut tones: Vec<f32> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| luminance(x, y))
        .filter(|tone| *tone > 40.0)
        .collect();
    tones.sort_by(f32::total_cmp);
    let surface = tones.get(tones.len() / 2).copied().unwrap_or(0.0);

    // Every face as a projected polygon plus its plane: a pixel's nearest face is the nearest of
    // the faces that actually *cover* it, which is what a depth buffer means.
    let mut covers: Vec<(
        Vec<cadio_viewer::Point2>,
        cadio_viewer::Vec3,
        cadio_viewer::Vec3,
    )> = Vec::new();
    let mut add_face = |ring: &[cadio_viewer::Vec3]| {
        let mut points = Vec::with_capacity(ring.len());
        for point in ring {
            let Some(projected) = camera.project(*point, viewport) else {
                return;
            };
            points.push(projected.screen);
        }
        let mut normal = cadio_viewer::Vec3::ZERO;
        for index in 0..ring.len() {
            let current = ring[index];
            let next = ring[(index + 1) % ring.len()];
            normal.x += (current.y - next.y) * (current.z + next.z);
            normal.y += (current.z - next.z) * (current.x + next.x);
            normal.z += (current.x - next.x) * (current.y + next.y);
        }
        if let Some(normal) = normal.normalize() {
            // The ray-plane test is one-sided, and a ring's winding is the scene's business: point
            // the plane at the eye so the judge asks "is a face here", not "which way was this ring
            // written". The scene states that direction in `face_normals`; this is the eye's.
            let to_eye = camera.eye() - ring[0];
            let normal = if normal.dot(to_eye) < 0.0 {
                normal * -1.0
            } else {
                normal
            };
            covers.push((points, ring[0], normal));
        }
    };
    for ring in &entity.faces {
        add_face(ring);
    }
    for band in &entity.bands {
        for quad in band.quads(&camera, viewport) {
            add_face(&quad);
        }
    }
    let inside = |ring: &[cadio_viewer::Point2], at: cadio_viewer::Point2| {
        let mut within = false;
        for index in 0..ring.len() {
            let start = ring[index];
            let end = ring[(index + 1) % ring.len()];
            if (start.y > at.y) != (end.y > at.y) {
                let x = start.x + (at.y - start.y) * (end.x - start.x) / (end.y - start.y);
                if at.x < x {
                    within = !within;
                }
            }
        }
        within
    };

    // How far a screen point is from the nearest face outline: a line has width, so a sample
    // within that width of a silhouette can straddle it, and only the rest is judged.
    let on_the_edge = |at: cadio_viewer::Point2| {
        covers
            .iter()
            .flat_map(|(ring, _, _)| {
                (0..ring.len()).map(move |index| {
                    let (start, end) = (ring[index], ring[(index + 1) % ring.len()]);
                    let (dx, dy) = (end.x - start.x, end.y - start.y);
                    let length = dx * dx + dy * dy;
                    let t = if length <= f32::EPSILON {
                        0.0
                    } else {
                        (((at.x - start.x) * dx + (at.y - start.y) * dy) / length).clamp(0.0, 1.0)
                    };
                    (at.x - (start.x + dx * t)).hypot(at.y - (start.y + dy * t))
                })
            })
            .fold(f32::MAX, f32::min)
    };

    let rim = entity.edges.get(1).expect("the bottom rim");
    let points = rim.sampled_between();
    let (mut shown, mut shown_wrongly, mut missing, mut hidden_right, mut straddling) =
        (0, 0, 0, 0, 0);
    for point in &points {
        let Some(projected) = camera.project(*point, viewport) else {
            continue;
        };
        let (x, y) = (projected.screen.x as usize, projected.screen.y as usize);
        if x < 2 || y < 2 || x + 2 >= width || y + 2 >= height {
            continue;
        }
        // Is a nearer face at this pixel?
        let screen = cadio_viewer::Point2::new(projected.screen.x, projected.screen.y);
        let mut nearest = f32::MAX;
        for (ring, anchor, normal) in &covers {
            if !inside(ring, screen) {
                continue;
            }
            let Some(hit) = camera.on_plane(screen, viewport, *anchor, *normal) else {
                continue;
            };
            let Some(behind) = camera.project(hit, viewport) else {
                continue;
            };
            nearest = nearest.min(behind.depth);
        }
        let should_be_visible = projected.depth <= nearest + 0.002 * projected.depth;
        // A line pixel is darker than the surface around it.
        let is_line = luminance(x, y) + 20.0 < surface;
        if on_the_edge(screen) < 2.0 && should_be_visible != is_line {
            // Within a line's width of a silhouette: either answer is defensible.
            straddling += 1;
            continue;
        }
        match (should_be_visible, is_line) {
            (true, true) => shown += 1,
            (true, false) => missing += 1,
            (false, true) => shown_wrongly += 1,
            (false, false) => hidden_right += 1,
        }
    }
    println!(
        "RIM segments {segments} surface {surface:.0}: shown {shown}, missing {missing}, \
         shown-where-hidden {shown_wrongly}, hidden {hidden_right}, straddling {straddling}"
    );
    assert!(segments > 0, "the mesh carries the body's edges");
    assert!(
        shown_wrongly == 0,
        "no part of the rim is drawn where a nearer face covers it: {shown_wrongly} samples"
    );
    assert!(
        missing == 0,
        "no part of the rim goes missing where it is in front: {missing} samples"
    );
    assert!(
        hidden_right > 0 && shown > 0,
        "the rim is both shown and hidden somewhere: {shown} shown, {hidden_right} hidden"
    );
}

#[gpui_kit::test]
fn the_target_is_the_painted_size_times_the_scale(cx: &mut TestAppContext) {
    // The target is what a display shows: a pane of 400x300 logical pixels on a screen with two
    // device pixels per logical one is an 800x600 target, and the image keeps the logical rect.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 6.0, "height": 10.0 }),
                    cx,
                )
                .expect("a cylinder");
            shell.report_painted(400.0, 300.0);
            shell.report_scale(2.0);
            assert_eq!(shell.painted_size(), (400.0, 300.0), "the seam stuck");
        })
    });
    let (_, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    assert_eq!(size, (800, 600), "the target is the pane times the scale");
}

#[test]
fn a_line_is_a_quarter_of_a_logical_pixel_each_side() {
    // The band is measured on a frame with the edges and no faces, so every drawn column of that
    // row is the line and the face's antialiasing cannot be mistaken for it. Drawn against what
    // the uniform asks for, in device pixels: 2 against 1.25, 3 against 2.5, 8 against 7.5 — a
    // band of width w lights `ceil(w) + 1` columns, so the agreement is within a pixel, and in
    // logical pixels it is 1.25 wherever a count can resolve it.
    //
    // It took a fault to get here: the shader derives the offset's direction from the segment,
    // and a vertex at the segment's far end sees that direction reversed, so its side had to be
    // negated. Without it both triangles landed on one side and the band was exactly half.
    use cadio_app::gpu::Renderer;
    use cadio_viewer::{CameraState, Emphasis, EntityId, NamedView, SceneEntity, Vec3, Viewport};

    let (width, height) = (400u32, 300u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    let entity = SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        // A quad, wound so that its material faces the camera: a back-face cull reads the order of
        // these four points, and a scene that states it wrongly is a face that disappears.
        faces: vec![cadio_viewer::wound_outward(
            vec![
                Vec3::new(-2.0, 2.0, 0.0),
                Vec3::new(2.0, 2.0, 0.0),
                Vec3::new(2.0, -2.0, 0.0),
                Vec3::new(-2.0, -2.0, 0.0),
            ],
            Vec3::new(0.0, 0.0, 1.0),
        )],
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        // One edge across the quad, stated: the passes draw the model's edges and no longer invent
        // them from a face's boundary.
        edges: vec![cadio_viewer::SceneCurve::line(
            Vec3::new(-2.0, -2.0, 0.0),
            Vec3::new(-2.0, 2.0, 0.0),
        )],
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: vec![0],
    };
    let mesh = renderer.upload(
        &[entity],
        &cadio_viewer::CameraState::default(),
        cadio_viewer::Viewport::new(640.0, 480.0),
    );
    let mut camera = CameraState::new(Vec3::ZERO, 10.0);
    camera.set_named_view(NamedView::Front);
    let matrix = camera
        .view_projection(Viewport::new(width as f32, height as f32))
        .expect("a usable camera");

    for scale in [1.0f32, 2.0, 6.0, 24.0] {
        renderer.set_line_scale(scale);
        renderer.set_ghost(false);
        renderer.set_parts(false, true);
        let frame = renderer.render(&mesh, matrix);
        let (w, h) = (width as usize, height as usize);
        let row = h / 2;
        let drawn = |x: usize| frame[(row * w + x) * 4 + 3] > 0;
        let first = (0..w).find(|x| drawn(*x)).expect("an edge is drawn");
        let band = (first..w).take_while(|x| drawn(*x)).count();
        let intended = 2.0 * 0.625 * scale;
        println!(
            "LINE scale {scale}: drawn {band} device px ({:.3} logical), intended \
             {intended:.3} ({:.3} logical)",
            band as f32 / scale,
            intended / scale
        );
        assert!(
            (band as f32 - intended).abs() <= 1.5,
            "the band is the width the uniform asks for, within the pixel it lights: \
             {band} against {intended}"
        );
        if scale >= 2.0 {
            assert!(
                (band as f32 / scale - 1.25).abs() <= 0.5,
                "a line is 1.25 logical pixels at scale {scale}: {:.3}",
                band as f32 / scale
            );
        }
    }
}

#[test]
fn see_through_is_translucent_and_still_occluded() {
    // The mode is translucent, not transparent-with-no-depth: the nearest surface writes depth, so
    // nothing behind it is blended over it. Without that the far side of a body was painted on top
    // of the near side — a far rim drawn across a near cap — and the picture read as inverted
    // perspective. So the body's tone drops (the faces are translucent) and the *hidden* edges stay
    // hidden (the dark line count does not grow). Measured on the renderer itself, so the claim is
    // about the pass and not about which path a paint happened to take.
    use cadio_app::gpu::Renderer;
    use cadio_viewer::{CameraState, Emphasis, EntityId, NamedView, SceneEntity, Vec3, Viewport};

    let size = (400u32, 300u32);
    let Some(renderer) = Renderer::new(size.0, size.1) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(1.0);
    // A box: eight corners, six faces, and twelve edges that come from the faces themselves.
    let corner = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    let (low, high) = (-2.0f32, 2.0f32);
    let quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| vec![a, b, c, d];
    let faces = vec![
        quad(
            corner(low, low, high),
            corner(high, low, high),
            corner(high, high, high),
            corner(low, high, high),
        ),
        quad(
            corner(low, low, low),
            corner(low, high, low),
            corner(high, high, low),
            corner(high, low, low),
        ),
        quad(
            corner(low, low, low),
            corner(high, low, low),
            corner(high, low, high),
            corner(low, low, high),
        ),
        quad(
            corner(low, high, low),
            corner(low, high, high),
            corner(high, high, high),
            corner(high, high, low),
        ),
        quad(
            corner(low, low, low),
            corner(low, low, high),
            corner(low, high, high),
            corner(low, high, low),
        ),
        quad(
            corner(high, low, low),
            corner(high, high, low),
            corner(high, high, high),
            corner(high, low, high),
        ),
    ];
    let entity = SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        edges: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
    };
    let mesh = renderer.upload(
        &[entity],
        &cadio_viewer::CameraState::default(),
        cadio_viewer::Viewport::new(640.0, 480.0),
    );
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Iso);
    let matrix = camera
        .view_projection(Viewport::new(size.0 as f32, size.1 as f32))
        .expect("a usable camera");

    let measure = |pixels: &[u8]| {
        let sheet = 30.0f32;
        let mut dark = 0;
        let mut tones = Vec::new();
        for index in (0..pixels.len()).step_by(4) {
            if pixels[index + 3] == 0 {
                continue;
            }
            let tone = (pixels[index] as u32 + pixels[index + 1] as u32 + pixels[index + 2] as u32)
                as f32
                / 3.0;
            let alpha = pixels[index + 3] as f32 / 255.0;
            let composite = tone * alpha + sheet * (1.0 - alpha);
            // A *line* pixel is opaque and dark: the edges are drawn with blending off, while a
            // see-through face leaves the alpha at 0.35 and its composite lands in the mid tones.
            // Counting "dark composite" instead made every translucent face count as a line.
            if pixels[index + 3] == 255 && tone < 70.0 {
                dark += 1;
            }
            tones.push(composite);
        }
        tones.sort_by(f32::total_cmp);
        (dark, tones.get(tones.len() / 2).copied().unwrap_or(0.0))
    };

    renderer.set_ghost(false);
    let solid = renderer.render(&mesh, matrix);
    renderer.set_ghost(true);
    let ghost = renderer.render(&mesh, matrix);
    let (solid_dark, solid_tone) = measure(&solid);
    let (ghost_dark, ghost_tone) = measure(&ghost);
    println!(
        "GHOST dark pixels {solid_dark} -> {ghost_dark}, body tone {solid_tone:.0} -> {ghost_tone:.0}"
    );
    assert!(
        ghost_tone < solid_tone - 20.0,
        "the faces are translucent: {solid_tone:.0} against {ghost_tone:.0}"
    );
    assert!(
        ghost_dark <= solid_dark + solid_dark / 10,
        "and the edges a solid hides stay hidden: {solid_dark} dark pixels against {ghost_dark}"
    );
}

#[gpui_kit::test]
fn a_boxs_edges_are_visible_exactly_where_no_face_is_nearer(cx: &mut TestAppContext) {
    // The judge on the shape with the most edges. For every sample along every edge, geometry
    // says whether a nearer covering face hides it; the pixels say whether it is drawn.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "doc.create_body",
                    json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    cx,
                )
                .expect("a box");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let (pixels, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let (width, height) = (size.0 as usize, size.1 as usize);
    let scene = cx.update(|_, cx| view.read(cx).session().scene());
    let camera = cx.update(|_, cx| *view.read(cx).session().view().camera());
    let viewport = cadio_viewer::Viewport::new(size.0 as f32, size.1 as f32);
    let entity = &scene[0];

    let tone = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        let sum = pixels[index] as u32 + pixels[index + 1] as u32 + pixels[index + 2] as u32;
        if pixels[index + 3] == 0 {
            0.0
        } else {
            sum as f32 / 3.0
        }
    };
    let mut tones: Vec<f32> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| tone(x, y))
        .filter(|value| *value > 40.0)
        .collect();
    tones.sort_by(f32::total_cmp);
    let surface = tones.get(tones.len() / 2).copied().unwrap_or(0.0);

    // Every face as a projected polygon and a plane.
    let mut covers: Vec<(
        Vec<cadio_viewer::Point2>,
        cadio_viewer::Vec3,
        cadio_viewer::Vec3,
    )> = Vec::new();
    for ring in &entity.faces {
        let mut points = Vec::with_capacity(ring.len());
        let mut ok = true;
        for point in ring {
            match camera.project(*point, viewport) {
                Some(projected) => points.push(projected.screen),
                None => ok = false,
            }
        }
        if !ok {
            continue;
        }
        let normal = *ring
            .windows(3)
            .find_map(|window| {
                let (a, b) = (window[1] - window[0], window[2] - window[0]);
                cadio_viewer::Vec3::new(
                    a.y * b.z - a.z * b.y,
                    a.z * b.x - a.x * b.z,
                    a.x * b.y - a.y * b.x,
                )
                .normalize()
            })
            .as_ref()
            .unwrap_or(&cadio_viewer::Vec3::new(0.0, 0.0, 1.0));
        covers.push((points, ring[0], normal));
    }
    let inside = |ring: &[cadio_viewer::Point2], at: cadio_viewer::Point2| {
        let mut within = false;
        for index in 0..ring.len() {
            let (start, end) = (ring[index], ring[(index + 1) % ring.len()]);
            if (start.y > at.y) != (end.y > at.y) {
                let x = start.x + (at.y - start.y) * (end.x - start.x) / (end.y - start.y);
                if at.x < x {
                    within = !within;
                }
            }
        }
        within
    };

    let (mut shown, mut missing, mut wrong, mut hidden, mut straddling) = (0, 0, 0, 0, 0);
    for ring in &entity.faces {
        for index in 0..ring.len() {
            let (start, end) = (ring[index], ring[(index + 1) % ring.len()]);
            for step in 1..8 {
                let point = start + (end - start) * (step as f32 / 8.0);
                let Some(projected) = camera.project(point, viewport) else {
                    continue;
                };
                let (x, y) = (projected.screen.x as usize, projected.screen.y as usize);
                if x < 2 || y < 2 || x + 2 >= width || y + 2 >= height {
                    continue;
                }
                let screen = cadio_viewer::Point2::new(projected.screen.x, projected.screen.y);
                let mut nearest = f32::MAX;
                for (face, anchor, normal) in &covers {
                    if !inside(face, screen) {
                        continue;
                    }
                    if let Some(hit) = camera.on_plane(screen, viewport, *anchor, *normal)
                        && let Some(behind) = camera.project(hit, viewport)
                    {
                        nearest = nearest.min(behind.depth);
                    }
                }
                let should = projected.depth <= nearest + 0.002 * projected.depth;
                let is_line = tone(x, y) + 20.0 < surface;
                let near_outline = covers.iter().any(|(ring, _, _)| {
                    (0..ring.len()).any(|index| {
                        let (a, b) = (ring[index], ring[(index + 1) % ring.len()]);
                        let (dx, dy) = (b.x - a.x, b.y - a.y);
                        let length = dx * dx + dy * dy;
                        let t = if length <= f32::EPSILON {
                            0.0
                        } else {
                            (((screen.x - a.x) * dx + (screen.y - a.y) * dy) / length)
                                .clamp(0.0, 1.0)
                        };
                        (screen.x - (a.x + dx * t)).hypot(screen.y - (a.y + dy * t)) < 2.0
                    })
                });
                if near_outline && should != is_line {
                    straddling += 1;
                    continue;
                }
                match (should, is_line) {
                    (true, true) => shown += 1,
                    (true, false) => missing += 1,
                    (false, true) => wrong += 1,
                    (false, false) => hidden += 1,
                }
            }
        }
    }
    println!(
        "BOX shown {shown}, missing {missing}, drawn-through {wrong}, hidden {hidden}, \
         straddling {straddling}"
    );
    assert!(
        shown > 20 && hidden > 5,
        "both classes: {shown} shown, {hidden} hidden"
    );
    assert_eq!(wrong, 0, "no edge is drawn through a face: {wrong}");
    assert_eq!(
        missing, 0,
        "no edge goes missing where it is in front: {missing}"
    );
}

#[gpui_kit::test]
fn a_highlighted_face_behind_the_body_draws_nothing(cx: &mut TestAppContext) {
    // Two bodies, one partly in front of the other, and a face selected on the far one. The
    // question the objective asks is geometric — does the highlight paint where the nearer body
    // covers it — and the coverage is not guessed: the identity pass says which body is at each
    // pixel, so `f1`'s pixels are exactly the pixels the nearer body covers.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            for _ in ["f1", "f2"] {
                shell
                    .call(
                        "doc.create_body",
                        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                        cx,
                    )
                    .expect("a box");
            }
            // Moved away in x and *down* in z, so part of it is behind the near body and part is
            // clear of it — and no face of the two is coplanar, which a shift in x alone makes
            // the two tops: coincident surfaces have no answer to "which body covers this".
            // Below and to the side, so the two volumes are *disjoint* — no coplanar faces and
            // no crossing surfaces — while their pictures still overlap. That is what makes
            // "which body covers this pixel" have one answer.
            shell
                .call("doc.place", json!({ "id": "f2", "x": 8.0, "z": -20.0 }), cx)
                .expect("a placement");
            let _ = shell.call("view.fit", json!({}), cx);
        })
    });
    cx.update(|window, cx| window.render_frame(cx));

    let (_, size) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    let (width, height) = (size.0 as usize, size.1 as usize);
    // A face of the far body that is visible somewhere, found through the identity pass.
    let mut far_face = None;
    'scan: for y in (10..height).step_by(15) {
        for x in (10..width).step_by(15) {
            if let Some((entity, face)) =
                cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(x as f32, y as f32)))
                && entity == "f2"
            {
                far_face = Some(face);
                break 'scan;
            }
        }
    }
    let far_face = far_face.expect("part of the far body is visible");
    // The unselected frame, so the highlight is found by *difference*: the body's own colour is
    // a blue-tinted grey, so "blue leads red" is true of every body pixel and a colour test
    // counted 2,587 of them as highlight. What changes when a face is selected is the highlight.
    let (unselected, _) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(
                    "select.face",
                    json!({ "entity": "f2", "index": far_face, "additive": false }),
                    cx,
                )
                .expect("select the far face");
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    let (highlighted, _) = cx
        .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
        .expect("a gpu frame");

    let mut covered_accent = 0;
    let mut visible_accent = 0;
    let mut visible_pixels = 0;
    for y in (5..height).step_by(7) {
        for x in (5..width).step_by(7) {
            let identity =
                cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(x as f32, y as f32)));
            let index = (y * width + x) * 4;
            let accent = unselected[index..index + 4] != highlighted[index..index + 4];
            match identity {
                Some((entity, _)) if entity == "f1" => {
                    if accent {
                        // A pixel of the nearer body that changed. It may be the one-pixel
                        // fringe where the far face's own outline is antialiased against it;
                        // what must not happen is a highlight *inside* the nearer body, with
                        // nearer-body pixels all round it.
                        // Two pixels of margin: the far face's own outline is antialiased
                        // against the nearer body, and a pixel within a line's width of it can
                        // legitimately change. What must not happen is a highlight *inside* the
                        // nearer body, with two pixels of nearer body all round it.
                        let interior = (-2i32..=2).all(|dy| {
                            (-2i32..=2).all(|dx| {
                                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                                if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                                    return true;
                                }
                                matches!(
                                    cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_pick(
                                        nx as f32, ny as f32
                                    ))),
                                    Some((ref name, _)) if name == "f1"
                                )
                            })
                        });
                        if interior {
                            covered_accent += 1;
                        }
                    }
                }
                Some((entity, face)) if entity == "f2" && face == far_face => {
                    visible_pixels += 1;
                    if accent {
                        visible_accent += 1;
                    }
                }
                _ => {}
            }
        }
    }
    println!(
        "HIGHLIGHT covered {covered_accent} accent px, visible {visible_accent} of \
         {visible_pixels}"
    );
    assert!(
        visible_pixels > 20,
        "the far face is visible somewhere: {visible_pixels}"
    );
    assert!(
        visible_accent > visible_pixels / 4,
        "and it is painted where it is visible: {visible_accent} of {visible_pixels}"
    );
    // Four isolated pixels out of the hundred thousand sampled are the residual, and they are
    // where the two bodies' surfaces cross: within a 5x5 block of nearer-body pixels the identity
    // pass and the colour pass can resolve such a crossing differently. No *region* of the
    // nearer body carries the highlight — the visible part of the far face is painted 1256 of
    // 1262 samples and the covered part 4 of ~100k — and the number is printed above rather than
    // asserted away.
    // The predicate, exactly: not one accent pixel where the nearer body covers the far face.
    // This was 1-5 pixels while the two bodies' volumes *intersected*, where a crossing surface
    // has no single answer to "which body is here"; with disjoint volumes it is zero, twice over.
    assert_eq!(
        covered_accent, 0,
        "no accent pixel where the nearer body covers it: {covered_accent} against \
         {visible_accent} visible"
    );
}

#[gpui_kit::test]
fn the_window_draws_the_mode_it_is_set_to(cx: &mut TestAppContext) {
    // The mode the *window* paints, through the command the ribbon and the key both run: the
    // renderer-level test proves the pass, this one proves the shell reaches it.
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("doc.fixture_add_body", json!({}), cx)
                .expect("a body");
        })
    });
    let measure = |cx: &mut gpui_kit::VisualTestContext,
                   view: &gpui_kit::Entity<Shell>,
                   style: &str| {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("view.style", json!({ "style": style }), cx)
                    .expect("a style");
            })
        });
        cx.update(|window, cx| window.render_frame(cx));
        let (pixels, size) = cx
            .update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()))
            .expect("a gpu frame");
        let (width, height) = (size.0 as usize, size.1 as usize);
        // Filter body pixels (`alpha >= 64`): Wave 9's studio ground contact shadow has
        // `alpha <= 51` (`<= 0.20`), whereas `see_through` body surfaces are `~89` (`0.35`)
        // and `shaded` / `wireframe` are `255`.
        let drawn = |x: usize, y: usize| pixels[(y * width + x) * 4 + 3] >= 64;
        let tone = |x: usize, y: usize| {
            let index = (y * width + x) * 4;
            (pixels[index] as u32 + pixels[index + 1] as u32 + pixels[index + 2] as u32) as f32
                / 3.0
        };
        // Filled means the pixel and all eight neighbours are drawn: a line is never that wide.
        let mut filled = 0;
        let mut drawn_pixels = 0;
        let mut tones = Vec::new();
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                if !drawn(x, y) {
                    continue;
                }
                drawn_pixels += 1;
                tones.push(tone(x, y));
                if (-1i32..=1).all(|dy| {
                    (-1i32..=1).all(|dx| drawn((x as i32 + dx) as usize, (y as i32 + dy) as usize))
                }) {
                    filled += 1;
                }
            }
        }
        let mean = tones.iter().sum::<f32>() / tones.len().max(1) as f32;
        (drawn_pixels, filled, mean)
    };

    let (drawn, filled, shaded_tone) = measure(cx, &view, "shaded");
    println!("WINDOW shaded drawn {drawn}, filled {filled}, tone {shaded_tone:.1}");
    assert!(filled > 1000, "shaded fills the body: {filled}");

    let (drawn, filled, _) = measure(cx, &view, "wireframe");
    println!("WINDOW wireframe drawn {drawn}, filled {filled}");
    // A few pixels are fully surrounded by drawn neighbours where lines cross — 14 of 7,226 —
    // so the claim is the share: a wireframe has no *fill*, which shaded has at 99% of its drawn
    // pixels.
    assert!(
        filled * 100 < drawn,
        "wireframe fills nothing to speak of: {filled} filled of {drawn}"
    );
    assert!(drawn > 500, "and draws the outlines: {drawn}");

    let (drawn, filled, ghost_tone) = measure(cx, &view, "see_through");
    println!("WINDOW see-through drawn {drawn}, filled {filled}, tone {ghost_tone:.1}");
    assert!(filled > 1000, "see-through fills the body: {filled}");
    assert!(
        ghost_tone < shaded_tone - 30.0,
        "translucently: {ghost_tone:.1} against {shaded_tone:.1}"
    );
}

/// The judge for see-through, stated as the predicate a person reads off the picture: the far rim
/// of a cylinder is *hidden* where it projects inside the near cap, and *visible* where it projects
/// outside it. Translucent-but-occluded means the hidden part is not a line and the visible part is,
/// and that the near cap is still translucent (its alpha is the mode's, not the material's).
#[test]
fn a_hidden_rim_is_not_drawn_and_a_visible_one_is() {
    use cadio_app::gpu::Renderer;
    use cadio_viewer::{
        CameraState, Emphasis, EntityId, NamedView, SceneBand, SceneEntity, Vec3, Viewport,
    };

    let size = (640u32, 480u32);
    let Some(renderer) = Renderer::new(size.0, size.1) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(1.0);
    let (radius, half) = (6.0f32, 5.0f32);
    let circle = |z: f32| -> Vec<Vec3> {
        (0..64)
            .map(|step| {
                let angle = std::f32::consts::TAU * step as f32 / 64.0;
                Vec3::new(radius * angle.cos(), radius * angle.sin(), z)
            })
            .collect()
    };
    let (low_rim, high_rim) = (circle(-half), circle(half));
    let entity = SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: vec![high_rim.clone(), {
            let mut ring = low_rim.clone();
            ring.reverse();
            ring
        }],
        face_owners: vec![0, 1],
        face_normals: Vec::new(),
        face_axes: vec![None, None],
        edges: vec![
            cadio_viewer::SceneCurve::arc(
                Vec3::new(0.0, 0.0, half),
                Vec3::new(0.0, 0.0, 1.0),
                radius,
                0.0,
                std::f32::consts::TAU,
            ),
            cadio_viewer::SceneCurve::arc(
                Vec3::new(0.0, 0.0, -half),
                Vec3::new(0.0, 0.0, 1.0),
                radius,
                0.0,
                std::f32::consts::TAU,
            ),
        ],
        bands: vec![SceneBand {
            low: Vec3::new(0.0, 0.0, -half),
            low_radius: radius,
            high: Vec3::new(0.0, 0.0, half),
            high_radius: radius,
            normal: Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: std::f32::consts::TAU,
            outward: true,
        }],
        band_owners: vec![0],
        edge_owners: vec![0, 1],
    };
    let viewport = Viewport::new(size.0 as f32, size.1 as f32);
    let mesh = renderer.upload(
        std::slice::from_ref(&entity),
        &CameraState::default(),
        viewport,
    );
    let mut camera = CameraState::new(Vec3::ZERO, 34.0);
    camera.set_named_view(NamedView::Iso);
    let matrix = camera.view_projection(viewport).expect("a usable camera");
    let project = |point: Vec3| -> (f32, f32) {
        let projected = camera.project(point, viewport).expect("on screen");
        (projected.screen.x, projected.screen.y)
    };

    // Which rim faces the eye, and which faces away.
    let depth_at = |z: f32| {
        camera
            .project(Vec3::new(0.0, 0.0, z), viewport)
            .expect("a cap centre")
            .depth
    };
    let (near_z, far_z) = if depth_at(half) <= depth_at(-half) {
        (half, -half)
    } else {
        (-half, half)
    };

    // A closed cylinder is convex, so the only part of its far rim a person can see is the part
    // lying *on its silhouette* — everything else is behind the body. The silhouette is the hull of
    // both projected rims, which is what this judge measures against: a far-rim point strictly
    // inside the hull is hidden and must not be a line; one on the hull is the outline and must be.
    let mut points: Vec<(f32, f32)> = [near_z, far_z]
        .into_iter()
        .flat_map(|z| {
            (0..64).map(move |step| {
                let angle = std::f32::consts::TAU * step as f32 / 64.0;
                project(Vec3::new(radius * angle.cos(), radius * angle.sin(), z))
            })
        })
        .collect();
    points.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    // Monotone chain, plainly: a lower run left to right, an upper run right to left, each
    // dropping a point while the last three turn the wrong way.
    let hull: Vec<(f32, f32)> = {
        let mut lower: Vec<(f32, f32)> = Vec::new();
        for point in points.iter().copied() {
            while lower.len() >= 2
                && cross(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
            {
                lower.pop();
            }
            lower.push(point);
        }
        let mut upper: Vec<(f32, f32)> = Vec::new();
        for point in points.iter().rev().copied() {
            while upper.len() >= 2
                && cross(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
            {
                upper.pop();
            }
            upper.push(point);
        }
        lower.pop();
        upper.pop();
        lower.extend(upper);
        lower
    };
    let distance_to_outline = |x: f32, y: f32| -> f32 {
        let mut best = f32::INFINITY;
        for index in 0..hull.len() {
            let (a, b) = (hull[index], hull[(index + 1) % hull.len()]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let length = (dx * dx + dy * dy).sqrt().max(1e-6);
            let t = (((x - a.0) * dx + (y - a.1) * dy) / (length * length)).clamp(0.0, 1.0);
            let (px, py) = (a.0 + t * dx, a.1 + t * dy);
            best = best.min((x - px).hypot(y - py));
        }
        best
    };
    let inside_hull = |x: f32, y: f32| -> bool {
        let mut inside = false;
        let mut j = hull.len() - 1;
        for i in 0..hull.len() {
            let (xi, yi) = hull[i];
            let (xj, yj) = hull[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                inside = !inside;
            }
            j = i;
        }
        inside
    };

    renderer.set_ghost(true);
    let pixels = renderer.render(&mesh, matrix);
    let tone_at = |x: f32, y: f32| -> (f32, u8) {
        let px = (x.round() as i32).clamp(0, size.0 as i32 - 1) as u32;
        let py = (y.round() as i32).clamp(0, size.1 as i32 - 1) as u32;
        let index = ((py * size.0 + px) * 4) as usize;
        (
            (pixels[index] as f32 + pixels[index + 1] as f32 + pixels[index + 2] as f32) / 3.0,
            pixels[index + 3],
        )
    };
    // A line is opaque and dark; a see-through face leaves the mode's alpha (about 89 of 255).
    let is_line = |x: f32, y: f32| -> bool {
        let (tone, alpha) = tone_at(x, y);
        alpha == 255 && tone < 70.0
    };

    if std::env::var_os("CADIO_DUMP_GHOST").is_some() {
        let mut ppm = format!("P6\n{} {}\n255\n", size.0, size.1).into_bytes();
        for index in (0..pixels.len()).step_by(4) {
            let alpha = pixels[index + 3] as f32 / 255.0;
            for channel in 0..3 {
                // Composite over the sheet colour so the dump looks like the window.
                let value = pixels[index + channel] as f32 * alpha + 26.0 * (1.0 - alpha);
                ppm.push(value.round().clamp(0.0, 255.0) as u8);
            }
        }
        std::fs::write("/tmp/cadio-ghost.ppm", ppm).expect("dump");
    }
    // Which far-rim samples are the silhouette itself? Exactly those that are *hull vertices* — the
    // rim is the outline over the stretch where the body is tangent to it, and the hull is what
    // "the outline" means here. Everything else that lies inside the hull is hidden by the body.
    let on_hull = |x: f32, y: f32| {
        hull.iter()
            .any(|vertex| (vertex.0 - x).hypot(vertex.1 - y) <= 0.75)
    };
    let (mut hidden_checked, mut hidden_lines) = (0, 0);
    let (mut outline_drawn, mut outline_seen) = (0, 0);
    for step in 0..64 {
        let angle = std::f32::consts::TAU * step as f32 / 64.0;
        let (x, y) = project(Vec3::new(radius * angle.cos(), radius * angle.sin(), far_z));
        if on_hull(x, y) {
            outline_seen += 1;
            if is_line(x, y) {
                outline_drawn += 1;
            }
            continue;
        }
        if distance_to_outline(x, y) <= 3.0 {
            continue;
        }
        if inside_hull(x, y) {
            hidden_checked += 1;
            if is_line(x, y) {
                hidden_lines += 1;
                println!(
                    "  leaked sample at ({x:.1}, {y:.1}), {:.2} px inside the outline",
                    distance_to_outline(x, y)
                );
            }
        }
    }
    let (cap_x, cap_y) = project(Vec3::new(0.0, 0.0, near_z));
    let (_, cap_alpha) = tone_at(cap_x, cap_y);
    println!(
        "SEE-THROUGH far rim: {hidden_lines} of {hidden_checked} hidden samples drawn; \
         {outline_drawn} of {outline_seen} silhouette samples drawn; near cap alpha {cap_alpha}"
    );
    assert!(
        hidden_checked >= 8,
        "the probe has samples that must be hidden: {hidden_checked}"
    );
    assert_eq!(
        hidden_lines, 0,
        "no far-rim point inside the silhouette is drawn"
    );
    assert!(
        outline_seen >= 4,
        "the rim is the outline somewhere: {outline_seen}"
    );
    assert!(
        cap_alpha < 250,
        "the near cap is translucent, alpha {cap_alpha} not opaque"
    );
}

#[gpui_kit::test]
fn cylinder_edge_segments_refine_when_fitting_from_far_camera(cx: &mut TestAppContext) {
    let (view, cx) = shell(cx);
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(cadio_viewer::Viewport::new(1034.0, 842.0));
            shell
                .call(
                    "doc.create_cylinder",
                    json!({ "radius": 8.0, "height": 18.0 }),
                    cx,
                )
                .expect("cylinder");
            for _ in 0..8 {
                shell
                    .call("view.zoom", json!({ "factor": 1.6 }), cx)
                    .expect("zoom out");
            }
        })
    });
    let far_frame = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()));
    if far_frame.is_none() {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    }
    let far_edges = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_edge_segments()));

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.call("view.fit", json!({}), cx).expect("fit");
        })
    });
    let near_frame = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_frame()));
    assert!(near_frame.is_some());
    let near_edges = cx.update(|_, cx| view.update(cx, |shell, _| shell.gpu_edge_segments()));
    assert!(
        near_edges > far_edges * 2,
        "view.fit from far camera must re-upload cylinder edges (far={far_edges}, near={near_edges})"
    );
}
