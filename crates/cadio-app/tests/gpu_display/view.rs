//! Moving the view is not editing the document: the camera answers to commands,
//! so a person, a test and an agent orbit the same camera.

use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::json;

use cadio_app::Shell;
use cadio_viewer::Viewport;

fn viewport() -> Viewport {
    Viewport::new(1000.0, 700.0)
}

fn add_bodies(shell: &mut Shell, cx: &mut gpui_kit::App, count: usize) {
    for _ in 0..count {
        shell
            .call("doc.fixture_add_body", json!({}), cx)
            .expect("a fixture body is added");
    }
    shell.report_viewport(viewport());
}

#[gpui_kit::test]
fn moving_the_view_does_not_edit_the_document(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });

    let before = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            add_bodies(shell, cx, 1);
            let session = shell.session();
            (session.revision(), session.undo_depth(), session.is_dirty())
        })
    });

    for (id, params) in [
        ("view.orbit", json!({ "yaw": 0.4, "pitch": 0.2 })),
        ("view.pan", json!({ "dx": 12.0, "dy": -8.0 })),
        ("view.zoom", json!({ "factor": 0.8 })),
        ("view.named", json!({ "name": "top" })),
        ("view.fit", json!({})),
    ] {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell.call(id, params, cx).unwrap_or_else(|error| {
                    panic!("{id} should run: {error}");
                });
                let session = shell.session();
                assert_eq!(session.revision(), before.0, "{id} took an undo step");
                assert_eq!(session.undo_depth(), before.1, "{id} grew the undo stack");
                assert_eq!(
                    session.is_dirty(),
                    before.2,
                    "{id} marked the document dirty"
                );
            })
        });
    }
}

#[gpui_kit::test]
fn fitting_puts_every_body_on_screen(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });

    for count in 1..4 {
        cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                add_bodies(shell, cx, 1);
                shell.call("view.fit", json!({}), cx).expect("fit runs");
            })
        });

        let frame = cx.update(|_, cx| view.read(cx).frame(viewport()).expect("paintable"));
        assert_eq!(frame.items.len(), count);
        for item in &frame.items {
            for face in &item.faces {
                for point in &face.points {
                    assert!(
                        (0.0..=viewport().width).contains(&point.x)
                            && (0.0..=viewport().height).contains(&point.y),
                        "{count} bodies: {} left the viewport at {point:?}",
                        item.entity
                    );
                }
            }
        }
    }
}

#[gpui_kit::test]
fn fitting_an_empty_document_is_refused(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell.report_viewport(viewport());
            let error = shell
                .call("view.fit", json!({}), cx)
                .expect_err("there is nothing to frame");
            assert_eq!(error.to_json()["kind"], json!("refused"));
        })
    });
}

#[gpui_kit::test]
fn zooming_changes_what_the_frame_covers(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });

    let extent = |cx: &mut VisualTestContext| {
        // A fixed span of the body, measured in pixels: the same two world points, before
        // and after the zoom. Reading the frame's own outline would measure the frustum
        // as much as the zoom, because a body that fills the view saturates it.
        let (camera, world) = cx.update(|_, cx| {
            let shell = view.read(cx);
            let scene = shell.session().scene();
            let circle = scene
                .iter()
                .flat_map(|entity| entity.edges.iter())
                .find(|curve| matches!(curve, cadio_viewer::SceneCurve::Arc { .. }))
                .expect("a fixture plate has round edges");
            (*shell.session().view().camera(), circle.sampled_between())
        });
        let middle = world.len() / 2;
        let (Some(a), Some(b)) = (
            camera.project(world[0], viewport()),
            camera.project(world[middle], viewport()),
        ) else {
            return 0.0;
        };
        (a.screen.x - b.screen.x).hypot(a.screen.y - b.screen.y)
    };

    cx.update(|_, cx| view.update(cx, |shell, cx| add_bodies(shell, cx, 1)));
    let before = extent(cx);

    cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("view.zoom", json!({ "factor": 0.5 }), cx)
                .expect("zoom runs");
        })
    });
    let after = extent(cx);
    assert!(
        after > before,
        "zooming in should spread the body across more pixels: {before} -> {after}"
    );
}

#[gpui_kit::test]
fn a_drag_on_the_viewport_orbits_the_camera(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));

    let yaw = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| view.read(cx).session().view().camera().yaw())
    };
    let before = yaw(cx);

    let start = gpui_kit::point(gpui_kit::px(700.), gpui_kit::px(500.));
    let end = gpui_kit::point(gpui_kit::px(800.), gpui_kit::px(500.));
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(start, gpui_kit::MouseButton::Left, modifiers);
    cx.simulate_mouse_move(end, None, modifiers);
    cx.simulate_mouse_up(end, gpui_kit::MouseButton::Left, modifiers);
    cx.update(|window, cx| window.render_frame(cx));

    assert!(
        (yaw(cx) - before).abs() > 1e-3,
        "a horizontal drag should turn the view"
    );
}

#[gpui_kit::test]
fn the_compass_axes_take_their_views(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));

    let camera =
        |cx: &mut VisualTestContext| cx.update(|_, cx| *view.read(cx).session().view().camera());

    let centre_of = |cx: &mut VisualTestContext, name: &str| {
        let handle = cx
            .update(|_, cx| cadio_app::handles::snapshot(cx))
            .into_iter()
            .find(|handle| handle.name == name)
            .unwrap_or_else(|| panic!("`{name}` publishes a handle"));
        gpui_kit::point(
            gpui_kit::px(handle.x + handle.width / 2.0),
            gpui_kit::px(handle.y + handle.height / 2.0),
        )
    };
    let click = |cx: &mut VisualTestContext, name: &str| {
        let at = centre_of(cx, name);
        let modifiers = gpui_kit::Modifiers::default();
        cx.simulate_mouse_down(at, gpui_kit::MouseButton::Left, modifiers);
        cx.simulate_mouse_up(at, gpui_kit::MouseButton::Left, modifiers);
        cx.update(|window, cx| window.render_frame(cx));
    };

    // The Y chip looks down the vertical axis.
    click(cx, "compass:y");
    cx.update(|window, cx| window.render_frame(cx));
    let top = camera(cx);
    assert!(
        top.pitch().abs() > 1.4,
        "the top view looks nearly straight down, pitch was {}",
        top.pitch()
    );

    // The X chip looks along world X.
    click(cx, "compass:x");
    let right = camera(cx);
    assert!(
        (right.yaw() - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
        "the right view turns a quarter turn, yaw was {}",
        right.yaw()
    );
    assert!(right.pitch().abs() < 1e-3, "and levels out");
}

#[gpui_kit::test]
fn an_observer_can_read_back_the_view(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    cx.update(|window, cx| window.render_frame(cx));

    let observed = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.ui", json!({}), cx)
                .expect("observation succeeds")
                .result
        })
    });
    let viewport = observed["viewport"]
        .as_array()
        .expect("the painted viewport is reported");
    assert_eq!(viewport.len(), 4);
    assert!(viewport[2].as_f64().unwrap_or(0.0) > 0.0, "{observed}");
    assert!(observed["camera"]["distance"].as_f64().unwrap_or(0.0) > 0.0);

    // A gesture is visible to the observer: the camera it moved is the one
    // `observe.ui` reports.
    let turned = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("view.orbit", json!({ "yaw": 0.9, "pitch": 0.0 }), cx)
                .expect("orbit runs")
                .result["yaw"]
                .as_f64()
                .expect("orbit reports the camera")
        })
    });
    let observed = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call("observe.ui", json!({}), cx)
                .expect("observation succeeds")
                .result
        })
    });
    assert!(
        (observed["camera"]["yaw"].as_f64().unwrap() - turned).abs() < 1e-5,
        "observe.ui and view.orbit disagree about the camera"
    );
}

#[gpui_kit::test]
fn a_named_view_is_centred_on_the_model(cx: &mut TestAppContext) {
    // The operator pressed Z expecting to look down the model's axis and got a shape that read as
    // deformed: it was projected correctly, but the eye was still wherever the last pan and orbit
    // left it, so the body sat off the screen centre and showed its sides and a keystone. A named
    // view is a view *of the model*: the eye moves to the geometry's centre and frames it.
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    let (target, extent) = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            add_bodies(shell, cx, 2);
            // Leave the camera somewhere a person would: panned off the model and zoomed in.
            shell
                .call("view.pan", json!({ "dx": 220.0, "dy": -140.0 }), cx)
                .expect("pan");
            shell
                .call("view.zoom", json!({ "factor": 0.35 }), cx)
                .expect("zoom");
            shell
                .call("view.named", json!({ "name": "front" }), cx)
                .expect("a named view");

            let session = shell.session();
            let bounds = session.scene_bounds().expect("bodies to frame");
            let camera = *session.view().camera();
            let viewport = session.view().viewport();
            let mut extent = (
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
            );
            for corner in bounds.corners() {
                let projected = camera
                    .project(corner, viewport)
                    .unwrap_or_else(|| panic!("{corner:?} is behind the eye"));
                extent.0 = extent.0.min(projected.screen.x);
                extent.1 = extent.1.max(projected.screen.x);
                extent.2 = extent.2.min(projected.screen.y);
                extent.3 = extent.3.max(projected.screen.y);
            }
            ((camera.target(), bounds.center()), (extent, viewport))
        })
    });

    let (camera_target, centre) = target;
    println!(
        "NAMED target {:?} centre {:?} extent x {:.1}..{:.1} of {} y {:.1}..{:.1} of {}",
        camera_target,
        centre,
        extent.0.0,
        extent.0.1,
        extent.1.width,
        extent.0.2,
        extent.0.3,
        extent.1.height
    );
    assert!(
        (camera_target.x - centre.x).abs() < 1e-3
            && (camera_target.y - centre.y).abs() < 1e-3
            && (camera_target.z - centre.z).abs() < 1e-3,
        "the eye looks at the model's centre"
    );
    let (extent, viewport) = extent;
    assert!(
        extent.0 >= 0.0
            && extent.1 <= viewport.width
            && extent.2 >= 0.0
            && extent.3 <= viewport.height,
        "and the model is inside the viewport"
    );
}
