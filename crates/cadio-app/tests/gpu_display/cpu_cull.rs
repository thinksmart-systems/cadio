//! The CPU frame is the fallback path for a machine without a GPU adapter, and it has to keep the same
//! rule the GPU pipelines do: a closed body's far side is not drawn. Without that, the inside is painted
//! too and a painter's sort at a grazing angle shows it as a patchwork of wedges.

use cadio_app::session::{Registry, Session, UiSnapshot};
use cadio_viewer::{CameraState, Frame, NamedView, Vec3, Viewport};

fn plate() -> cadio_viewer::SceneEntity {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 24.0, "height": 24.0, "below": 3.0, "above": 3.0 }),
            &mut session,
            &ui,
        )
        .expect("a plate");
    registry
        .call(
            "doc.cut_hole",
            serde_json::json!({ "id": "f1", "radius": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("a hole");
    session.scene()[0].clone()
}

#[test]
fn the_cpu_frame_draws_only_the_side_that_faces_the_eye() {
    let entity = plate();
    let viewport = Viewport::new(900.0, 700.0);
    let mut camera = CameraState::new(Vec3::ZERO, 46.0);
    camera.set_named_view(NamedView::Iso);
    camera.orbit(0.55, -0.85);
    let eye = camera.eye();

    // How many pieces the frame holds, and how many of the scene's pieces face the eye — rings and band
    // quads alike, because both are pieces of the picture.
    let frame = Frame::build(std::slice::from_ref(&entity), &camera, viewport).expect("a frame");
    let painted: usize = frame.items.iter().map(|item| item.faces.len()).sum();
    let faces_the_eye = |centre: Vec3, normal: Vec3| normal.dot(eye - centre) > 0.0;

    let mut facing = 0;
    for (piece, ring) in entity.faces.iter().enumerate() {
        let centre =
            ring.iter().fold(Vec3::ZERO, |total, point| total + *point) * (1.0 / ring.len() as f32);
        if let Some(normal) = entity.face_normals.get(piece)
            && faces_the_eye(centre, *normal)
        {
            facing += 1;
        }
    }
    let mut quads = 0;
    for band in &entity.bands {
        let axis = band.normal;
        for quad in band.quads(&camera, viewport) {
            quads += 1;
            let centre = quad.iter().fold(Vec3::ZERO, |total, point| total + *point)
                * (1.0 / quad.len() as f32);
            let radial = (centre - band.low) - axis * (centre - band.low).dot(axis);
            if let Some(radial) = radial.normalize() {
                let outward = if band.outward { radial } else { radial * -1.0 };
                if faces_the_eye(centre, outward) {
                    facing += 1;
                }
            }
        }
    }
    println!(
        "CPU frame: {painted} painted; {facing} face the eye ({} rings + {quads} band quads)",
        entity.faces.len()
    );
    assert!(
        painted == facing,
        "the frame holds exactly the pieces that face the eye: {painted} painted against {facing}"
    );
}
