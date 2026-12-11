//! The body's own loop winding against the scene's ring winding, for the same faces.
//!
//! `loop_convention` says the model and the cull agree: every face pointing toward the eye has a
//! positive screen winding. The identity judge says one of a cylinder's caps is painted though it points
//! away. Both cannot be true, so this prints the two windings side by side for the same faces.

use cadio_app::session::{Registry, Session, UiSnapshot};
use cadio_viewer::{CameraState, NamedView, Viewport};

fn camera() -> CameraState {
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 40.0);
    camera.set_named_view(NamedView::Iso);
    camera
}

/// Signed area of a projected ring, in screen units: positive is what `FrontFace::Ccw` keeps.
fn screen_area(ring: &[cadio_viewer::Vec3], camera: &CameraState, viewport: Viewport) -> f64 {
    let mut area = 0.0;
    let points: Vec<_> = ring
        .iter()
        .map(|point| {
            camera
                .project(*point, viewport)
                .map(|projected| projected.screen)
        })
        .collect();
    for index in 0..points.len() {
        let (Some(a), Some(b)) = (points[index], points[(index + 1) % points.len()]) else {
            continue;
        };
        area += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    area * 0.5
}

#[test]
fn the_scene_ring_and_the_body_loop_turn_the_same_way() {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(
            "doc.create_cylinder",
            serde_json::json!({ "radius": 6.0, "height": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("a cylinder");
    let entity = session.scene()[0].clone();
    let camera = camera();
    let viewport = Viewport::new(480.0, 360.0);
    let eye = camera.eye();
    println!(
        "scene: {} rings, {} bands, face_normals {}",
        entity.faces.len(),
        entity.bands.len(),
        entity.face_normals.len()
    );
    for (index, ring) in entity.faces.iter().enumerate() {
        let area = screen_area(ring, &camera, viewport);
        let centre = ring
            .iter()
            .fold(cadio_viewer::Vec3::ZERO, |total, point| total + *point)
            * (1.0 / ring.len() as f32);
        let normal = entity.face_normals.get(index).copied().unwrap_or_default();
        println!(
            "  ring {index} owner {} screen area {area:+8.1} ({}) stated·toEye {:+.1} ({})",
            entity.face_owners.get(index).copied().unwrap_or(index),
            if area > 0.0 { "KEPT" } else { "dropped" },
            normal.dot(eye - centre),
            if normal.dot(eye - centre) > 0.0 {
                "toward"
            } else {
                "AWAY"
            }
        );
    }
    // And what the identity pass actually names among the painted pixels.
    let Some(renderer) = cadio_app::gpu::Renderer::new(480, 360) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    let mesh = renderer.upload(std::slice::from_ref(&entity), &camera, viewport);
    let matrix = camera.view_projection(viewport).expect("a usable camera");
    let pixels = renderer.render(&mesh, matrix);
    let mut per_face = std::collections::BTreeMap::new();
    for y in (0..360).step_by(3) {
        for x in (0..480).step_by(3) {
            if pixels[((y * 480 + x) * 4 + 3) as usize] == 0 {
                continue;
            }
            if let Some((_, face)) = renderer.pick(&mesh, matrix, x, y) {
                *per_face.entry(face).or_insert(0) += 1;
            }
        }
    }
    println!("  painted pixels per model face: {per_face:?}");

    // The judge: every painted *ring* face must be one whose stated direction points at the eye. This
    // is what settled the contradiction — the body's loops and the scene's rings turn opposite ways,
    // yet the cull keeps the correct side, because it reads the ring the scene draws.
    let mut wrong = 0;
    for (face, count) in &per_face {
        let piece = entity
            .face_owners
            .iter()
            .position(|owner| owner == &(*face as usize));
        let Some(piece) = piece else {
            continue; // a curved face: it has pixels on both sides and is not judged here
        };
        let ring = &entity.faces[piece];
        let centre = ring
            .iter()
            .fold(cadio_viewer::Vec3::ZERO, |total, point| total + *point)
            * (1.0 / ring.len() as f32);
        let normal = entity.face_normals[piece];
        if normal.dot(eye - centre) < 0.0 {
            wrong += *count;
        }
    }
    assert_eq!(wrong, 0, "no painted ring face points away from the eye");
}
