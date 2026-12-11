//! The boundary the cull must not cross: a surface with no inside.
//!
//! A closed body's faces have a material side, so the far side is not drawn. An open patch has no
//! material side — it is a sheet — and culling it would erase it whenever a person looks from behind.
//! The scene says which it is; this holds the renderer to it.

use cadio_app::gpu::Renderer;
use cadio_viewer::{CameraState, Emphasis, EntityId, NamedView, SceneEntity, Vec3, Viewport};

fn patch(closed: bool) -> SceneEntity {
    SceneEntity {
        id: EntityId::new("patch"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed,
        faces: vec![cadio_viewer::wound_outward(
            vec![
                Vec3::new(-4.0, -3.0, 0.0),
                Vec3::new(4.0, -3.0, 0.0),
                Vec3::new(4.0, 3.0, 0.0),
                Vec3::new(-4.0, 3.0, 0.0),
            ],
            Vec3::new(0.0, 0.0, 1.0),
        )],
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edges: Vec::new(),
        edge_owners: Vec::new(),
    }
}

/// How many pixels name the patch, seen from a camera on the given side of it.
fn painted_from(closed: bool, z: f32) -> usize {
    let size = (320u32, 240u32);
    let Some(renderer) = Renderer::new(size.0, size.1) else {
        return 0;
    };
    let viewport = Viewport::new(size.0 as f32, size.1 as f32);
    let scene = [patch(closed)];
    let mut camera = CameraState::new(Vec3::ZERO, 20.0);
    // Look along −z from `z`, then from the other side.
    camera.set_named_view(NamedView::Front);
    if z < 0.0 {
        camera.orbit(std::f32::consts::PI, 0.0);
    }
    let mesh = renderer.upload(&scene, &camera, viewport);
    let matrix = camera.view_projection(viewport).expect("a usable camera");
    let pixels = renderer.render(&mesh, matrix);
    (0..size.0 * size.1)
        .filter(|index| pixels[(*index * 4 + 3) as usize] > 0)
        .count()
}

#[test]
fn an_open_patch_is_drawn_from_both_sides() {
    let (front, back) = (painted_from(false, 20.0), painted_from(false, -20.0));
    println!("OPEN patch: {front} px from the front, {back} px from behind");
    assert!(front > 100, "the patch is drawn from the front: {front}");
    assert!(
        back > 100,
        "and from behind, where a culled surface would vanish: {back}"
    );
}

#[test]
fn a_closed_patch_keeps_only_the_side_that_faces_the_eye() {
    // The same quad declared closed: the side away from the eye is dropped, which is the behaviour the
    // closed bodies rely on. This is what `closed: true` means when a scene states it wrongly.
    let (front, back) = (painted_from(true, 20.0), painted_from(true, -20.0));
    println!("CLOSED patch: {front} px from the front, {back} px from behind");
    assert!(front > 100, "the side facing the eye is drawn: {front}");
    assert!(
        back < front / 4,
        "and the other side is not: {back} against {front}"
    );
}
