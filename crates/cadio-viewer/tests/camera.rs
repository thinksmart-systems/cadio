//! Camera state and projection, exercised through the crate's public interface.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_viewer::{Bounds, CameraState, NamedView, Point2, Projected, Projection, Vec3, Viewport};

const VIEWPORT: Viewport = Viewport::new(800.0, 600.0);

fn assert_close(actual: f32, expected: f32, tolerance: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: expected {expected} ± {tolerance}, got {actual}"
    );
}

fn assert_finite(projected: Projected, what: &str) {
    assert!(
        projected.screen.x.is_finite()
            && projected.screen.y.is_finite()
            && projected.depth.is_finite(),
        "{what}: {projected:?}"
    );
}

fn assert_finite_point(point: Vec3, what: &str) {
    assert!(
        point.x.is_finite() && point.y.is_finite() && point.z.is_finite(),
        "{what}: {point:?}"
    );
}

#[test]
fn front_view_puts_world_x_right_and_world_y_up() {
    let mut camera = CameraState::new(Vec3::ZERO, 10.0);
    camera.set_named_view(NamedView::Front);

    let centre = camera
        .project(Vec3::ZERO, VIEWPORT)
        .expect("target projects");
    let right = camera
        .project(Vec3::new(1.0, 0.0, 0.0), VIEWPORT)
        .expect("+X projects");
    let up = camera
        .project(Vec3::new(0.0, 1.0, 0.0), VIEWPORT)
        .expect("+Y projects");

    assert_close(centre.screen.x, 400.0, 1e-3, "target is centred in x");
    assert_close(centre.screen.y, 300.0, 1e-3, "target is centred in y");
    assert_close(centre.depth, 10.0, 1e-3, "target depth is the eye distance");
    assert!(
        right.screen.x > centre.screen.x,
        "+X is right of the target"
    );
    assert_close(right.screen.y, centre.screen.y, 1e-3, "+X has no y offset");
    assert!(
        up.screen.y < centre.screen.y,
        "+Y is above the target on screen"
    );
    assert_close(up.screen.x, centre.screen.x, 1e-3, "+Y has no x offset");
    assert_close(right.depth, centre.depth, 1e-3, "+X keeps the target depth");
}

#[test]
fn named_views_look_from_their_axis_and_centre_the_target() {
    let cases = [
        (NamedView::Front, Vec3::new(0.0, 0.0, 10.0)),
        (NamedView::Right, Vec3::new(10.0, 0.0, 0.0)),
        (NamedView::Top, Vec3::new(0.0, 10.0, 0.0)),
        (NamedView::Iso, Vec3::new(5.7735, 5.7735, 5.7735)),
    ];

    for (view, expected_eye) in cases {
        let mut camera = CameraState::new(Vec3::ZERO, 10.0);
        camera.set_named_view(view);

        let eye = camera.eye();
        assert_finite_point(eye, "eye");
        assert_close(eye.x, expected_eye.x, 5e-2, "eye x of {view:?}");
        assert_close(eye.y, expected_eye.y, 5e-2, "eye y of {view:?}");
        assert_close(eye.z, expected_eye.z, 5e-2, "eye z of {view:?}");
        assert_close(
            camera.distance(),
            10.0,
            1e-4,
            "a named view keeps the distance",
        );
        assert_eq!(camera.target(), Vec3::ZERO, "a named view keeps the target");

        let centre = camera
            .project(Vec3::ZERO, VIEWPORT)
            .expect("target projects");
        assert_close(centre.screen.x, 400.0, 1e-3, "centred x in {view:?}");
        assert_close(centre.screen.y, 300.0, 1e-3, "centred y in {view:?}");
    }
}

#[test]
fn fit_frames_an_axis_aligned_box_inside_the_viewport_with_margin() {
    let bounds = Bounds::new(Vec3::new(-5.0, -2.0, -5.0), Vec3::new(5.0, 2.0, 5.0));

    for viewport in [VIEWPORT, Viewport::new(600.0, 800.0)] {
        for view in [
            NamedView::Front,
            NamedView::Top,
            NamedView::Right,
            NamedView::Iso,
        ] {
            let mut camera = CameraState::new(Vec3::new(40.0, 40.0, 40.0), 1.0);
            camera.set_named_view(view);
            camera.fit(bounds, viewport);

            let target = camera.target();
            assert_close(target.x, 0.0, 1e-3, "target x");
            assert_close(target.y, 0.0, 1e-3, "target y");
            assert_close(target.z, 0.0, 1e-3, "target z");
            assert!(
                camera.distance() > 0.0 && camera.distance().is_finite(),
                "{view:?} at {viewport:?} gave distance {}",
                camera.distance()
            );

            let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
            for corner in bounds.corners() {
                let projected = camera
                    .project(corner, viewport)
                    .unwrap_or_else(|| panic!("{view:?} put {corner:?} behind the eye"));
                assert_finite(projected, "fitted corner");
                min_x = min_x.min(projected.screen.x);
                max_x = max_x.max(projected.screen.x);
                min_y = min_y.min(projected.screen.y);
                max_y = max_y.max(projected.screen.y);
            }

            let (left, right) = (0.04 * viewport.width, 0.96 * viewport.width);
            let (top, bottom) = (0.04 * viewport.height, 0.96 * viewport.height);
            assert!(
                min_x >= left && max_x <= right,
                "{view:?}: x span {min_x}..{max_x} leaves the viewport {left}..{right}"
            );
            assert!(
                min_y >= top && max_y <= bottom,
                "{view:?}: y span {min_y}..{max_y} leaves the viewport {top}..{bottom}"
            );

            // Fitting bounds every corner separately, which is conservative on an
            // oblique view: the box must not be left as a speck either.
            let fill = ((max_x - min_x) / viewport.width).max((max_y - min_y) / viewport.height);
            assert!(
                fill > 0.5,
                "{view:?}: the box only fills {fill} of the viewport"
            );
        }
    }
}

#[test]
fn fit_of_a_zero_size_box_yields_a_usable_camera() {
    let point = Vec3::new(3.0, -2.0, 1.0);
    let mut camera = CameraState::default();
    camera.fit(Bounds::new(point, point), VIEWPORT);

    assert_eq!(camera.target(), point);
    assert!(
        camera.distance() > 0.0 && camera.distance().is_finite(),
        "distance {}",
        camera.distance()
    );

    let centre = camera
        .project(point, VIEWPORT)
        .expect("the box point projects");
    assert_finite(centre, "zero-size box");
    assert_close(centre.screen.x, 400.0, 1e-3, "zero-size box centred x");
    assert_close(centre.screen.y, 300.0, 1e-3, "zero-size box centred y");

    let nearby = camera
        .project(Vec3::new(4.0, -2.0, 1.0), VIEWPORT)
        .expect("geometry next to the zero-size box projects");
    assert_finite(nearby, "next to a zero-size box");
}

#[test]
fn points_at_or_behind_the_eye_are_declined() {
    let camera = CameraState::new(Vec3::ZERO, 10.0);

    assert_eq!(
        camera.project(camera.eye(), VIEWPORT),
        None,
        "the eye itself has no screen position"
    );
    assert_eq!(
        camera.project(Vec3::new(0.0, 0.0, 11.0), VIEWPORT),
        None,
        "a point behind the eye has no screen position"
    );
    assert!(
        camera.project(Vec3::new(0.0, 0.0, 9.0), VIEWPORT).is_some(),
        "a point in front of the eye projects"
    );
}

#[test]
fn a_camera_with_its_eye_on_the_target_declines_projection() {
    let camera = CameraState::new(Vec3::new(1.0, 2.0, 3.0), 0.0);

    assert_eq!(camera.eye(), camera.target(), "the eye sits on the target");
    assert_eq!(
        camera.project(camera.target(), VIEWPORT),
        None,
        "an eye on the target is not a camera"
    );
    assert_eq!(
        camera.project(Vec3::new(1.0, 2.0, 4.0), VIEWPORT),
        None,
        "nothing else projects through an eye on the target"
    );
}

#[test]
fn a_zero_size_viewport_declines_projection_and_pan() {
    for viewport in [
        Viewport::new(0.0, 600.0),
        Viewport::new(800.0, 0.0),
        Viewport::new(0.0, 0.0),
    ] {
        let mut camera = CameraState::new(Vec3::ZERO, 10.0);
        assert_eq!(
            camera.project(Vec3::ZERO, viewport),
            None,
            "{viewport:?} has no screen"
        );

        camera.pan(10.0, 10.0, viewport);
        assert_eq!(
            camera.target(),
            Vec3::ZERO,
            "a pan without a screen does nothing"
        );
    }
}

#[test]
fn extreme_zoom_keeps_every_projection_finite() {
    let bounds = Bounds::new(Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 1.0, 1.0));
    let mut camera = CameraState::new(Vec3::ZERO, 10.0);

    for _ in 0..200 {
        camera.dolly(0.5);
    }
    assert!(
        camera.distance() > 0.0 && camera.distance().is_finite(),
        "zooming in gave distance {}",
        camera.distance()
    );
    let mut projected = 0;
    for corner in bounds.corners() {
        if let Some(screen) = camera.project(corner, VIEWPORT) {
            assert_finite(screen, "corner at extreme zoom");
            projected += 1;
        }
    }
    assert!(projected > 0, "some geometry stays in front of the eye");

    for _ in 0..200 {
        camera.dolly(2.0);
    }
    assert!(
        camera.distance().is_finite(),
        "zooming out gave distance {}",
        camera.distance()
    );
    assert_finite(
        camera
            .project(Vec3::ZERO, VIEWPORT)
            .expect("the target projects"),
        "target at extreme zoom-out",
    );
}

#[test]
fn orbit_wraps_yaw_and_clamps_pitch_short_of_the_poles() {
    let mut camera = CameraState::new(Vec3::ZERO, 10.0);
    camera.orbit(0.0, 10.0);

    let eye = camera.eye();
    assert_finite_point(eye, "eye at the pole");
    assert!(
        eye.y < camera.distance(),
        "pitch stopped short of the pole: eye {eye:?}"
    );
    assert!(
        eye.y > 0.99 * camera.distance(),
        "pitch reached the pole a little: eye {eye:?}"
    );
    assert_eq!(camera.target(), Vec3::ZERO, "orbiting keeps the target");
    assert_close(camera.distance(), 10.0, 1e-4, "orbiting keeps the distance");

    let up = camera
        .project(Vec3::new(0.0, 0.0, -1.0), VIEWPORT)
        .expect("near-pole projection works");
    assert!(
        up.screen.y < 300.0,
        "world -Z is up on screen when looking down"
    );

    camera.orbit(0.0, -20.0);
    assert!(
        camera.eye().y > -camera.distance(),
        "pitch stopped short of the opposite pole"
    );

    let mut front = CameraState::new(Vec3::ZERO, 10.0);
    front.orbit(std::f32::consts::FRAC_PI_2, 0.0);
    assert_close(
        front.eye().x,
        10.0,
        5e-2,
        "a quarter yaw orbit reaches the right view",
    );
    assert_close(
        front.eye().z,
        0.0,
        5e-2,
        "a quarter yaw orbit leaves the +Z axis",
    );
}

#[test]
fn pan_moves_content_with_the_pointer() {
    let mut camera = CameraState::new(Vec3::ZERO, 10.0);
    let before = camera
        .project(Vec3::ZERO, VIEWPORT)
        .expect("target projects");

    camera.pan(40.0, -20.0, VIEWPORT);
    let after = camera
        .project(Vec3::ZERO, VIEWPORT)
        .expect("target still projects");

    assert_close(
        after.screen.x,
        before.screen.x + 40.0,
        0.5,
        "pan follows the pointer in x",
    );
    assert_close(
        after.screen.y,
        before.screen.y - 20.0,
        0.5,
        "pan follows the pointer in y",
    );
    assert_close(
        after.depth,
        before.depth,
        1e-3,
        "panning stays in the screen plane, so depth is unchanged",
    );
    assert_ne!(camera.target(), Vec3::ZERO, "panning moved the target");
}

#[test]
fn a_device_pixel_scaled_viewport_scales_screen_coordinates() {
    let camera = CameraState::new(Vec3::ZERO, 10.0);
    let point = Vec3::new(1.0, 1.0, 0.0);

    let logical = camera.project(point, VIEWPORT).expect("point projects");
    let doubled = camera
        .project(
            point,
            Viewport::new(2.0 * VIEWPORT.width, 2.0 * VIEWPORT.height),
        )
        .expect("point projects on a doubled viewport");

    assert_close(
        doubled.screen.x,
        2.0 * logical.screen.x,
        1e-2,
        "x follows device pixels",
    );
    assert_close(
        doubled.screen.y,
        2.0 * logical.screen.y,
        1e-2,
        "y follows device pixels",
    );
    assert_close(
        doubled.depth,
        logical.depth,
        1e-4,
        "depth ignores the viewport",
    );
}

#[test]
fn orthographic_projection_removes_foreshortening_and_matches_view_projection() {
    let mut camera = CameraState::new(Vec3::ZERO, 20.0);
    camera.set_projection(Projection::Orthographic);

    let near_pt = Vec3::new(3.0, 2.0, 4.0);
    let far_pt = Vec3::new(3.0, 2.0, -8.0);
    let p_near = camera.project(near_pt, VIEWPORT).expect("near projects");
    let p_far = camera.project(far_pt, VIEWPORT).expect("far projects");

    assert_close(
        p_near.screen.x,
        p_far.screen.x,
        1e-3,
        "ortho eliminates perspective x shift",
    );
    assert_close(
        p_near.screen.y,
        p_far.screen.y,
        1e-3,
        "ortho eliminates perspective y shift",
    );
    assert!(
        p_far.depth > p_near.depth,
        "depth still orders front-to-back"
    );

    let matrix = camera
        .view_projection(VIEWPORT)
        .expect("ortho view_projection");
    let mul = |pt: Vec3| -> [f32; 4] {
        let v = [pt.x, pt.y, pt.z, 1.0];
        let mut out = [0.0; 4];
        for r in 0..4 {
            out[r] = (0..4).map(|c| matrix[r][c] * v[c]).sum();
        }
        out
    };
    let clip = mul(Vec3::new(2.5, -1.5, 3.0));
    let ndc_x = clip[0] / clip[3];
    let ndc_y = clip[1] / clip[3];
    let expected = camera
        .project(Vec3::new(2.5, -1.5, 3.0), VIEWPORT)
        .expect("sample projects");
    assert_close(
        (ndc_x * 0.5 + 0.5) * VIEWPORT.width,
        expected.screen.x,
        1e-2,
        "ortho matrix x agrees with project",
    );
    assert_close(
        (0.5 - ndc_y * 0.5) * VIEWPORT.height,
        expected.screen.y,
        1e-2,
        "ortho matrix y agrees with project",
    );

    let hit = camera
        .on_plane(
            expected.screen,
            VIEWPORT,
            Vec3::new(0.0, 0.0, 3.0),
            Vec3::new(0.0, 0.0, 1.0),
        )
        .expect("ortho ray intersects plane");
    assert_close(hit.x, 2.5, 1e-2, "ortho ray roundtrip x");
    assert_close(hit.y, -1.5, 1e-2, "ortho ray roundtrip y");

    let bounds = Bounds::new(Vec3::new(-5.0, -3.0, -4.0), Vec3::new(5.0, 3.0, 4.0));
    camera.fit(bounds, VIEWPORT);
    for corner in bounds.corners() {
        let proj = camera
            .project(corner, VIEWPORT)
            .expect("fitted ortho corner");
        assert!(
            proj.screen.x >= 0.0
                && proj.screen.x <= VIEWPORT.width
                && proj.screen.y >= 0.0
                && proj.screen.y <= VIEWPORT.height,
            "ortho corner out of frame: {proj:?}"
        );
    }
}

#[test]
fn dolly_at_pins_world_point_under_off_center_cursor() {
    let cursor = Point2::new(620.0, 180.0);
    for projection in [Projection::Perspective, Projection::Orthographic] {
        let mut camera = CameraState::new(Vec3::new(2.0, -1.0, 0.0), 30.0);
        camera.set_named_view(NamedView::Iso);
        camera.set_projection(projection);

        let before = camera
            .on_plane(
                cursor,
                VIEWPORT,
                camera.target(),
                (camera.eye() - camera.target())
                    .normalize()
                    .expect("view normal"),
            )
            .expect("target plane hit");

        camera.dolly_at(0.65, cursor, VIEWPORT);
        let after = camera.project(before, VIEWPORT).expect("still projects");
        assert_close(
            after.screen.x,
            cursor.x,
            0.25,
            "zoom-to-cursor x stays pinned",
        );
        assert_close(
            after.screen.y,
            cursor.y,
            0.25,
            "zoom-to-cursor y stays pinned",
        );
    }
}

#[test]
fn look_normal_to_aligns_camera_against_cardinal_and_oblique_normals() {
    let target = Vec3::new(4.0, 5.0, -2.0);
    let normals = [
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(1.0, 2.0, -1.0),
    ];

    for normal in normals {
        let mut camera = CameraState::new(Vec3::ZERO, 15.0);
        assert!(camera.look_normal_to(target, normal));
        assert_eq!(camera.target(), target);
        let eye_dir = (camera.eye() - camera.target())
            .normalize()
            .expect("eye dir");
        let unit = normal.normalize().expect("unit normal");
        assert!(
            eye_dir.dot(unit) > 0.999,
            "expected camera aligned along {unit:?}, got {eye_dir:?}"
        );
    }
}
