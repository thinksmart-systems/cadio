//! Wave 6 GPU viewport verification: Orthographic projection alignment and live Section Plane clipping + pick cache invalidation.

use cadio_app::gpu::Renderer;
use cadio_app::session::{SectionAxis, SectionPlane, Session};
use cadio_viewer::{Bounds, NamedView, Projection, Vec3, Viewport};

fn painted_bounds(pixels: &[u8], width: u32, height: u32) -> (u32, u32, u32, u32, usize) {
    let mut min_x = width;
    let mut max_x = 0;
    let mut min_y = height;
    let mut max_y = 0;
    let mut count = 0usize;
    for y in 0..height {
        for x in 0..width {
            let idx = ((y * width + x) * 4) as usize;
            if pixels[idx + 3] > 0 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                count += 1;
            }
        }
    }
    (min_x, max_x, min_y, max_y, count)
}

#[test]
fn orthographic_gpu_render_agrees_with_camera_projection() {
    let Some(renderer) = Renderer::new(320, 240) else {
        return;
    };
    renderer.set_parts(true, true);

    let mut session = Session::new();
    session
        .create_body(20.0, 12.0, 6.0, 6.0, None, None)
        .expect("box");
    let bounds = session.scene_bounds().expect("bounds");
    let viewport = Viewport::new(320.0, 240.0);
    {
        let cam = session.view_mut().camera_mut();
        cam.set_projection(Projection::Orthographic);
        cam.set_named_view(NamedView::Iso);
        cam.fit(bounds, viewport);
    }

    let scene = session.scene();
    let camera = *session.view().camera();
    let matrix = camera.view_projection(viewport).expect("ortho matrix");
    let mesh = renderer.upload(&scene, &camera, viewport);
    let pixels = renderer.render(&mesh, matrix);
    let (min_x, max_x, min_y, max_y, count) = painted_bounds(&pixels, 320, 240);
    assert!(count > 1_000, "orthographic body rendered {count} pixels");

    let mut proj_min_x = f32::INFINITY;
    let mut proj_max_x = f32::NEG_INFINITY;
    let mut proj_min_y = f32::INFINITY;
    let mut proj_max_y = f32::NEG_INFINITY;
    for corner in bounds.corners() {
        let p = camera.project(corner, viewport).expect("corner projects");
        proj_min_x = proj_min_x.min(p.screen.x);
        proj_max_x = proj_max_x.max(p.screen.x);
        proj_min_y = proj_min_y.min(p.screen.y);
        proj_max_y = proj_max_y.max(p.screen.y);
    }

    assert!((min_x as f32 - proj_min_x).abs() <= 2.5);
    assert!((max_x as f32 - proj_max_x).abs() <= 2.5);
    assert!((min_y as f32 - proj_min_y).abs() <= 2.5);
    assert!((max_y as f32 - proj_max_y).abs() <= 2.5);
}

#[test]
fn section_plane_clips_geometry_invalidates_pick_cache_and_restores_cleanly() {
    let Some(renderer) = Renderer::new(320, 240) else {
        return;
    };
    renderer.set_parts(true, false);

    let mut session = Session::new();
    let f1 = session
        .create_body(20.0, 12.0, 6.0, 6.0, None, None)
        .expect("box")
        .id
        .clone();
    session.cut_hole(&f1, 3.0).expect("hole");

    let viewport = Viewport::new(320.0, 240.0);
    let bounds: Bounds = session.scene_bounds().expect("bounds");
    {
        let cam = session.view_mut().camera_mut();
        cam.set_named_view(NamedView::Front);
        cam.fit(bounds, viewport);
    }

    let scene = session.scene();
    let camera = *session.view().camera();
    let matrix = camera.view_projection(viewport).expect("matrix");
    let mesh = renderer.upload(&scene, &camera, viewport);

    // 1. Unclipped baseline.
    let full_pixels = renderer.render(&mesh, matrix);
    let (_, _, _, _, full_count) = painted_bounds(&full_pixels, 320, 240);
    assert!(full_count > 1_000);

    // Pick center-left solid region on the +Z front wall (outside the r=3 hole at x=0).
    let front_pt = camera
        .project(Vec3::new(-7.0, 0.0, 6.0), viewport)
        .expect("front point");
    let px_x = front_pt.screen.x.round() as u32;
    let px_y = front_pt.screen.y.round() as u32;
    let unclipped_pick = renderer.pick(&mesh, matrix, px_x, px_y);
    assert!(unclipped_pick.is_some(), "unclipped pick hits front wall");
    let passes_before = renderer.pick_passes();

    // Cached repeat pick performs zero GPU passes.
    assert_eq!(renderer.pick(&mesh, matrix, px_x, px_y), unclipped_pick);
    assert_eq!(renderer.pick_passes(), passes_before);

    // 2. Enable X section cutting away x <= 0 (`flip: true` -> discard `-x + 0 > 0`, i.e., `x < 0`).
    let section = SectionPlane {
        enabled: true,
        axis: SectionAxis::X,
        offset: 0.0,
        flip: true,
    };
    renderer.set_section_plane(section.clip_plane_equation());
    let clipped_pixels = renderer.render(&mesh, matrix);
    let (_, _, _, _, clipped_count) = painted_bounds(&clipped_pixels, 320, 240);
    assert!(
        clipped_count < full_count / 2 + full_count / 6,
        "section expected ~half pixels: full={full_count}, clipped={clipped_count}"
    );

    // Pick cache invalidates automatically on clip_plane change and clipped left point is empty.
    let clipped_pick = renderer.pick(&mesh, matrix, px_x, px_y);
    assert_eq!(renderer.pick_passes(), passes_before + 1);
    assert_eq!(clipped_pick, None, "clipped half must not pick");

    // 3. Disabling section restores full pixels cleanly.
    renderer.set_section_plane([0.0; 4]);
    let restored_pixels = renderer.render(&mesh, matrix);
    assert_eq!(restored_pixels, full_pixels);
}
