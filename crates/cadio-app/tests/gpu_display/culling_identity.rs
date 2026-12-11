//! What the identity pass answers once the far side is culled.
//!
//! Two properties, both measured against the model: no painted pixel names a face whose material points
//! away from the camera (a cull that leaked would say so), and a pointer inside a hole answers the hole's
//! wall rather than the plate around it.

use cadio_app::gpu::Renderer;
use cadio_app::session::{Registry, Session, UiSnapshot};
use cadio_viewer::{CameraState, NamedView, SceneEntity, Vec3, Viewport};

/// The band drawn for a model face, if it is curved.
fn entity_band_for(entity: &SceneEntity, face: usize) -> Option<&cadio_viewer::SceneBand> {
    entity
        .band_owners
        .iter()
        .position(|owner| *owner == face)
        .and_then(|piece| entity.bands.get(piece))
}

fn scene_with(command: &str, params: serde_json::Value) -> SceneEntity {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(command, params, &mut session, &ui)
        .expect("a body");
    session.scene()[0].clone()
}

/// Whether each *model* face's material points away from `eye`.
///
/// The identity pass answers with the model's face number, so the question is asked per model face. A
/// model face can be drawn as a ring or as a band; the ring states its direction, and a band's is the
/// radial it lies on times the side its material is on.
fn facing_away(entity: &SceneEntity, eye: Vec3) -> std::collections::BTreeMap<usize, bool> {
    let mut away = std::collections::BTreeMap::new();
    for (piece, ring) in entity.faces.iter().enumerate() {
        let Some(normal) = entity.face_normals.get(piece).copied() else {
            continue;
        };
        let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
        let centre =
            ring.iter().fold(Vec3::ZERO, |total, point| total + *point) * (1.0 / ring.len() as f32);
        away.insert(owner, normal.dot(eye - centre) < 0.0);
    }
    // A curved face is judged by the direction at the point under the pixel, not by one direction for
    // the whole surface: see `band_points_toward_eye`.
    // A curved face is deliberately *not* judged here: it has no single direction — a cylinder's wall
    // has pixels facing the eye and pixels facing away on the same surface — so "does this face point
    // away" is not a question with one answer for it. Judging it by one mid-angle normal made the wall
    // look like a leak; `winding_compare` measured the painted pixels per model face instead and found
    // the visible cap is the one facing the eye.
    away
}

/// The direction of a curved face at the point a screen position sees, and whether it points at the eye.
///
/// The ray through the pixel is recovered from two plane intersections, then solved against the band's
/// own cylinder — so the normal is the surface's normal *there*, which is the only meaningful question
/// for a surface that curves.
fn band_points_toward_eye(
    band: &cadio_viewer::SceneBand,
    camera: &CameraState,
    viewport: Viewport,
    eye: Vec3,
    screen: cadio_viewer::Point2,
) -> Option<bool> {
    // Two points on the ray, from planes through the band's centre.
    let centre = band.low;
    let toward = |normal: Vec3| camera.on_plane(screen, viewport, centre, normal);
    let a = toward(Vec3::new(0.0, 0.0, 1.0)).or_else(|| toward(Vec3::new(0.0, 1.0, 0.0)))?;
    let b = toward(Vec3::new(0.0, 1.0, 0.0)).or_else(|| toward(Vec3::new(1.0, 0.0, 0.0)))?;
    let direction = (b - a).normalize()?;
    // Solve |((eye + t d) - axis point) _|_ axis| = radius for the nearest positive t.
    let axis = band.normal;
    let origin = Vec3::new(band.low.x, band.low.y, band.low.z);
    let d = direction;
    let oc = eye - origin;
    let d_perp = d - axis * d.dot(axis);
    let oc_perp = oc - axis * oc.dot(axis);
    let qa = d_perp.dot(d_perp);
    if qa < 1e-9 {
        return None;
    }
    let qb = 2.0 * oc_perp.dot(d_perp);
    let qc = oc_perp.dot(oc_perp) - band.low_radius * band.low_radius;
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 {
        return None;
    }
    let t = (-qb - disc.sqrt()) / (2.0 * qa);
    if t <= 0.0 {
        return None;
    }
    let hit = eye + d * t;
    let radial = (hit - origin) - axis * (hit - origin).dot(axis);
    let radial = radial.normalize()?;
    let normal = if band.outward { radial } else { radial * -1.0 };
    Some(normal.dot(eye - hit) > 0.0)
}

#[test]
fn no_painted_pixel_names_a_face_that_points_away() {
    for (command, params, label) in [
        (
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            "box",
        ),
        (
            "doc.create_cylinder",
            serde_json::json!({ "radius": 6.0, "height": 10.0 }),
            "cylinder",
        ),
        (
            "doc.create_slot",
            serde_json::json!({ "length": 20.0, "width": 8.0, "height": 6.0 }),
            "slot",
        ),
    ] {
        let entity = scene_with(command, params);
        let size = (480u32, 360u32);
        let Some(renderer) = Renderer::new(size.0, size.1) else {
            eprintln!("SKIP: no adapter");
            return;
        };
        let viewport = Viewport::new(size.0 as f32, size.1 as f32);
        let mut camera = CameraState::new(Vec3::ZERO, 40.0);
        camera.set_named_view(NamedView::Iso);
        let away = facing_away(&entity, camera.eye());
        let scene = vec![entity];
        let mesh = renderer.upload(&scene, &camera, viewport);
        let matrix = camera.view_projection(viewport).expect("a usable camera");
        let pixels = renderer.render(&mesh, matrix);
        let (mut painted, mut judged, mut named_away) = (0, 0, 0);
        for y in (0..size.1).step_by(2) {
            for x in (0..size.0).step_by(2) {
                let index = ((y * size.0 + x) * 4) as usize;
                if pixels[index + 3] == 0 {
                    continue;
                }
                painted += 1;
                let Some((_, face)) = renderer.pick(&mesh, matrix, x, y) else {
                    continue;
                };
                if let Some(is_away) = away.get(&(face as usize)).copied() {
                    judged += 1;
                    if is_away {
                        named_away += 1;
                    }
                    continue;
                }
                // A curved face: ask the surface at the point this pixel sees.
                let Some(band) = entity_band_for(&scene[0], face as usize) else {
                    continue;
                };
                let screen = cadio_viewer::Point2::new(x as f32 + 0.5, y as f32 + 0.5);
                let Some(toward) =
                    band_points_toward_eye(band, &camera, viewport, camera.eye(), screen)
                else {
                    continue;
                };
                judged += 1;
                if !toward {
                    named_away += 1;
                }
            }
        }
        let share = 100.0 * named_away as f32 / judged.max(1) as f32;
        println!(
            "CULL {label}: {painted} painted, {judged} judged, {named_away} naming a face that points \
             away ({share:.3} %)"
        );
        assert!(painted > 200, "{label} is on screen: {painted}");
        assert!(judged > 100, "{label}: faces are judged: {judged}");
        // A pixel at the silhouette is a depth tie within a line's width, and the identity pass may
        // answer the far face for it. The judge is the share; a cull that leaked would be most of it.
        assert!(
            named_away * 100 <= judged,
            "{label}: at most one per cent may name a face pointing away, got {named_away} of {judged}"
        );
    }
}

#[test]
fn a_pointer_inside_the_hole_answers_the_bore() {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 20.0, "below": 2.0, "above": 2.0 }),
            &mut session,
            &ui,
        )
        .expect("a plate");
    registry
        .call(
            "doc.cut_hole",
            serde_json::json!({ "id": "f1", "radius": 4.0 }),
            &mut session,
            &ui,
        )
        .expect("a hole");
    let entity = session.scene()[0].clone();
    let bore_face = entity
        .bands
        .iter()
        .position(|band| !band.outward)
        .map(|index| entity.band_owners[index])
        .expect("a bore");

    let size = (480u32, 360u32);
    let Some(renderer) = Renderer::new(size.0, size.1) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    let viewport = Viewport::new(size.0 as f32, size.1 as f32);
    let mut camera = CameraState::new(Vec3::ZERO, 40.0);
    camera.set_named_view(NamedView::Iso);
    let mesh = renderer.upload(std::slice::from_ref(&entity), &camera, viewport);
    let matrix = camera.view_projection(viewport).expect("a usable camera");
    let (mut bore_hits, mut plate_hits) = (0, 0);
    for y in (0..size.1).step_by(3) {
        for x in (0..size.0).step_by(3) {
            let Some((_, face)) = renderer.pick(&mesh, matrix, x, y) else {
                continue;
            };
            if face as usize == bore_face {
                bore_hits += 1;
            } else {
                plate_hits += 1;
            }
        }
    }
    println!(
        "CULL bore: {bore_hits} pointers answer the hole's wall (face {bore_face}), {plate_hits} the plate"
    );
    assert!(
        bore_hits > 20,
        "a pointer inside the hole answers the hole's wall: {bore_hits} samples"
    );
    assert!(
        plate_hits > 20,
        "and the plate is still there: {plate_hits} samples"
    );
}
