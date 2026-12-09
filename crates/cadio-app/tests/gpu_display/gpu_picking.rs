//! The identity pass: one integer per pixel, and the face, not the triangle.

use cadio_app::gpu::Renderer;
use cadio_viewer::{
    CameraState, Emphasis, EntityId, NamedView, SceneBand, SceneEntity, Vec3, Viewport,
};

fn scene() -> SceneEntity {
    SceneEntity {
        id: EntityId::new("wall"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: Vec::new(),
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        edges: Vec::new(),
        bands: vec![SceneBand {
            low: Vec3::new(0.0, 0.0, -2.0),
            low_radius: 2.0,
            high: Vec3::new(0.0, 0.0, 2.0),
            high_radius: 2.0,
            normal: Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: std::f32::consts::TAU,
            outward: true,
        }],
        band_owners: vec![7],
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
    }
}

#[test]
fn a_pointer_answers_with_the_face_it_is_on() {
    let Some(renderer) = Renderer::new(800, 600) else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
    let mesh = renderer.upload(
        &[scene()],
        &cadio_viewer::CameraState::default(),
        cadio_viewer::Viewport::new(640.0, 480.0),
    );
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(800.0, 600.0);
    let matrix = camera.view_projection(viewport).expect("a usable camera");

    // The pixels come from the shading pass, so the test asks about points the rasteriser
    // actually covered. The clear colour is about (79, 84, 88) in sRGB, so a body pixel is one
    // where every channel is brighter than that.
    let frame = renderer.render(&mesh, matrix);
    let (width, height) = (800usize, 600usize);
    let body = |x: usize, y: usize| {
        let index = (y * width + x) * 4;
        frame[index] > 120 && frame[index + 1] > 120 && frame[index + 2] > 120
    };
    // Only pixels well inside the body: the colour pass is multisampled and the identity pass
    // is not, so a pixel on a silhouette can be covered in one and empty in the other.
    let inside = |x: usize, y: usize| {
        (y.saturating_sub(3)..=y + 3)
            .all(|row| (x.saturating_sub(3)..=x + 3).all(|column| body(column, row)))
    };

    let mut ids: Vec<(u32, u32)> = Vec::new();
    for y in (10..height - 10).step_by(11) {
        for x in (10..width - 10).step_by(13) {
            if inside(x, y)
                && let Some(id) = renderer.pick(&mesh, matrix, x as u32, y as u32)
            {
                ids.push(id);
            }
        }
    }
    assert!(
        ids.len() > 50,
        "the body covers the viewport: {} pixels",
        ids.len()
    );
    assert!(
        ids.iter().all(|id| *id == (0, 7)),
        "every pixel of one face answers with that face: {:?}",
        ids.iter().collect::<std::collections::BTreeSet<_>>()
    );

    // Off the body there is no answer at all, which is how a click on empty space is refused.
    assert_eq!(renderer.pick(&mesh, matrix, 2, 2), None, "empty space");
}
