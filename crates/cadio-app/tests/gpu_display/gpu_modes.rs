//! The four display modes, measured at the pass that draws them: each one draws what it says.

use cadio_app::gpu::Renderer;
use cadio_viewer::{CameraState, Emphasis, EntityId, NamedView, SceneEntity, Vec3, Viewport};

/// A box: six quads, whose boundary is the twelve edges the passes draw.
fn box_scene() -> SceneEntity {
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
    // The twelve edges, stated: the model has them, and the passes no longer synthesise lines
    // from the quads' boundaries.
    let edges: Vec<cadio_viewer::SceneCurve> = [
        (corner(low, low, high), corner(high, low, high)),
        (corner(high, low, high), corner(high, high, high)),
        (corner(high, high, high), corner(low, high, high)),
        (corner(low, high, high), corner(low, low, high)),
        (corner(low, low, low), corner(high, low, low)),
        (corner(high, low, low), corner(high, high, low)),
        (corner(high, high, low), corner(low, high, low)),
        (corner(low, high, low), corner(low, low, low)),
        (corner(low, low, low), corner(low, low, high)),
        (corner(high, low, low), corner(high, low, high)),
        (corner(high, high, low), corner(high, high, high)),
        (corner(low, high, low), corner(low, high, high)),
    ]
    .into_iter()
    .map(|(from, to)| cadio_viewer::SceneCurve::line(from, to))
    .collect();
    let owners = vec![0; edges.len()];
    SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        edges,
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: owners,
    }
}

/// Filled body pixels and line pixels: the body is light, the lines are near black, and the
/// background is transparent.
fn count(pixels: &[u8]) -> (u32, u32) {
    let (mut body, mut lines) = (0, 0);
    for index in (0..pixels.len()).step_by(4) {
        if pixels[index + 3] == 0 {
            continue;
        }
        let tone = (pixels[index] as u32 + pixels[index + 1] as u32 + pixels[index + 2] as u32) / 3;
        if tone > 150 {
            body += 1;
        } else if tone < 70 {
            lines += 1;
        }
    }
    (body, lines)
}

#[test]
fn the_four_modes_draw_what_they_say() {
    let (width, height) = (400u32, 300u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(1.0);
    let mesh = renderer.upload(
        &[box_scene()],
        &cadio_viewer::CameraState::default(),
        cadio_viewer::Viewport::new(640.0, 480.0),
    );
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Iso);
    let matrix = camera
        .view_projection(Viewport::new(width as f32, height as f32))
        .expect("a usable camera");

    // Shaded: faces, no lines.
    renderer.set_ghost(false);
    renderer.set_parts(true, false);
    let (body, lines) = count(&renderer.render(&mesh, matrix));
    println!("SHADED body {body}, lines {lines}");
    assert!(body > 500, "shaded draws the body: {body}");
    assert_eq!(lines, 0, "shaded draws no lines: {lines}");

    // Shaded with edges: both.
    renderer.set_parts(true, true);
    let (body, lines) = count(&renderer.render(&mesh, matrix));
    println!("SHADED EDGES body {body}, lines {lines}");
    assert!(
        body > 500 && lines > 100,
        "both parts: {body} body, {lines} lines"
    );

    // Wireframe: lines, no filled body at all.
    renderer.set_parts(false, true);
    let (body, lines) = count(&renderer.render(&mesh, matrix));
    println!("WIREFRAME body {body}, lines {lines}");
    assert_eq!(body, 0, "wireframe fills nothing: {body}");
    assert!(lines > 100, "wireframe draws the lines: {lines}");

    // See-through: translucent faces *and* every edge, the hidden ones included.
    renderer.set_ghost(true);
    renderer.set_parts(true, true);
    let ghost = renderer.render(&mesh, matrix);
    let (body, lines) = count(&ghost);
    let composite = {
        let mut total = 0.0f32;
        let mut count = 0.0f32;
        for index in (0..ghost.len()).step_by(4) {
            let alpha = ghost[index + 3] as f32 / 255.0;
            if alpha == 0.0 {
                continue;
            }
            let tone = (ghost[index] as u32 + ghost[index + 1] as u32 + ghost[index + 2] as u32)
                as f32
                / 3.0;
            total += tone * alpha + 30.0 * (1.0 - alpha);
            count += 1.0;
        }
        total / count.max(1.0)
    };
    println!("SEE THROUGH body {body}, lines {lines}, composite tone {composite:.1}");
    assert!(lines > 100, "see-through draws every edge: {lines}");
    assert!(
        composite < 140.0,
        "its faces are translucent, so the picture is darker than a solid one: {composite:.1}"
    );
}
