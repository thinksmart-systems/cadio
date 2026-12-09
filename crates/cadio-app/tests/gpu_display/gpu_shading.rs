//! What the GPU is for: a curved surface shaded continuously, and a frame that stays fast.

use cadio_app::gpu::Renderer;
use cadio_viewer::{
    CameraState, Emphasis, EntityId, NamedView, SceneCurve, SceneEntity, Vec3, Viewport,
};

#[test]
fn a_large_model_draws_in_a_few_milliseconds() {
    // The other half of "use the GPU": a model big enough that the CPU path would crawl. The
    // mesh is uploaded once — rebuilding it per frame cost 72 ms on its own, which is why the
    // renderer keeps it.
    let Some(renderer) = Renderer::new(1600, 1000) else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
    let mut faces = Vec::new();
    for row in 0..500 {
        for column in 0..500 {
            let (x, z) = (column as f32 * 0.02 - 5.0, row as f32 * 0.02 - 5.0);
            faces.push(vec![
                Vec3::new(x, 0.0, z),
                Vec3::new(x + 0.02, 0.0, z),
                Vec3::new(x + 0.02, 0.0, z + 0.02),
                Vec3::new(x, 0.0, z + 0.02),
            ]);
        }
    }
    let scene = SceneEntity {
        id: EntityId::new("grid"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        edges: Vec::<SceneCurve>::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
    };
    let mut camera = CameraState::new(Vec3::new(0.0, 0.0, 0.0), 16.0);
    camera.set_named_view(NamedView::Iso);
    let matrix = camera
        .view_projection(Viewport::new(1600.0, 1000.0))
        .expect("a usable camera");
    // The first frame pays for shader compilation on the driver; a viewport pays it once at
    // startup, so the number that matters is a warm frame.
    let mesh = renderer.upload(
        std::slice::from_ref(&scene),
        &cadio_viewer::CameraState::default(),
        cadio_viewer::Viewport::new(640.0, 480.0),
    );
    let first = std::time::Instant::now();
    let _ = renderer.render(&mesh, matrix);
    println!(
        "FIRST frame, shader compilation included: {:.1} ms",
        first.elapsed().as_secs_f64() * 1000.0
    );
    let mut warm = Vec::new();
    for _ in 0..7 {
        let started = std::time::Instant::now();
        let pixels = renderer.render(&mesh, matrix);
        warm.push(started.elapsed().as_secs_f64() * 1000.0);
        assert!(!pixels.is_empty());
    }
    println!(
        "WARM {} triangles: {:?} ms",
        500 * 500 * 2,
        warm.iter()
            .map(|ms| (ms * 10.0).round() / 10.0)
            .collect::<Vec<_>>()
    );
    // The median of seven warm frames, not the best of three: a busy host can starve one frame,
    // and a bound that a loaded machine fails says nothing about the drawing. The number is the
    // frame this test is about; the condition is an idle-ish host, which the median stands in for.
    let mut sorted = warm.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    let budget_ms = if cadio_app::gpu::is_software_adapter() {
        5000.0
    } else {
        33.0
    };
    assert!(
        median < budget_ms,
        "half a million triangles should stay within {budget_ms:.0} ms, median of seven: \
         {median:.1} ms from {warm:?}"
    );
}

#[test]
fn a_curved_wall_is_drawn_at_the_fineness_the_projection_asks_for() {
    // The window's own tessellation, not the CPU frame's: a band is drawn at the fineness the
    // viewer's rule asks for — a piece per degree of turning, finer where a chord would be long on
    // screen — where the GPU used a constant 48 pieces whatever the zoom. The round turn here is
    // held at one piece per degree, which is 360 and not 48; the count follows the rule rather
    // than a constant, and zooming in never reduces it.
    let band = |span: f32| cadio_viewer::SceneBand {
        low: cadio_viewer::Vec3::new(0.0, 0.0, -5.0),
        low_radius: 5.0,
        high: cadio_viewer::Vec3::new(0.0, 0.0, 5.0),
        high_radius: 5.0,
        normal: cadio_viewer::Vec3::new(0.0, 0.0, 1.0),
        start: 0.0,
        span,
        outward: true,
    };
    let entity = |span: f32| cadio_viewer::SceneEntity {
        id: cadio_viewer::EntityId::new("f1"),
        visible: true,
        emphasis: cadio_viewer::Emphasis::Normal,
        closed: true,
        faces: Vec::new(),
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        bands: vec![band(span)],
        band_owners: vec![0],
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
        edges: Vec::new(),
    };
    let viewport = cadio_viewer::Viewport::new(800.0, 600.0);
    let density = |span: f32, distance: f32| {
        let mut camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, distance);
        camera.set_named_view(cadio_viewer::NamedView::Front);
        cadio_app::gpu::Renderer::density(std::slice::from_ref(&entity(span)), &camera, viewport)
    };
    let (turn_far, turn_near) = (
        density(std::f32::consts::TAU, 200.0),
        density(std::f32::consts::TAU, 20.0),
    );
    println!("DENSITY turn far {turn_far} near {turn_near}");
    assert!(
        turn_far > 48,
        "a whole turn is not drawn at the old constant of 48: {turn_far}"
    );
    assert!(
        turn_near >= turn_far,
        "zooming in never coarsens the wall: {turn_near} against {turn_far}"
    );
    assert!(
        turn_far % 8 == 0 && turn_near % 8 == 0 && turn_near <= 512,
        "and the count is bucketed and bounded: {turn_far}, {turn_near}"
    );
}

fn adapter() -> Option<cadio_app::gpu::Renderer> {
    cadio_app::gpu::Renderer::new(400, 300)
}

/// A cylinder's rim, as the window draws it: the edge is the model's arc, so the chord count
/// follows the projection. The GPU used to take its lines from the cap's *polygon* boundary,
/// which is a fixed fifty-point ring whatever the zoom.
#[test]
fn a_circular_rim_is_sampled_from_the_projection() {
    let Some(renderer) = adapter() else {
        eprintln!("SKIP: this machine has no GPU adapter");
        return;
    };
    let viewport = cadio_viewer::Viewport::new(800.0, 600.0);
    let scene = |distance: f32| {
        let mut camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, distance);
        camera.set_named_view(cadio_viewer::NamedView::Front);
        (
            camera,
            vec![cadio_viewer::SceneEntity {
                id: cadio_viewer::EntityId::new("f1"),
                visible: true,
                emphasis: cadio_viewer::Emphasis::Normal,
                closed: true,
                faces: Vec::new(),
                face_owners: Vec::new(),
                face_normals: Vec::new(),
                face_axes: Vec::new(),
                edges: vec![cadio_viewer::SceneCurve::arc(
                    cadio_viewer::Vec3::ZERO,
                    cadio_viewer::Vec3::new(0.0, 0.0, 1.0),
                    5.0,
                    0.0,
                    std::f32::consts::TAU,
                )],
                bands: Vec::new(),
                band_owners: Vec::new(),
                edge_owners: vec![0],
            }],
        )
    };
    // Six vertices per segment: two triangles, a corner each.
    let segments = |distance: f32| {
        let (camera, entity) = scene(distance);
        let mesh = renderer.upload(&entity, &camera, viewport);
        mesh.edge_count as usize / 6
    };
    let (near, far) = (segments(6.0), segments(12.0));
    println!("RIM chords near {near} far {far}");
    assert!(
        near >= 64,
        "a rim at about 500 px is at least 64 chords: {near}"
    );
    let ratio = near as f32 / far as f32;
    assert!(
        (1.6..2.6).contains(&ratio),
        "twice the zoom is about twice the chords: {ratio}"
    );
}

/// A trimmed piece of a cylinder is a ring of points, but it is not a plane: its normals come
/// from the axis, so it shades as the curved surface it is.
#[test]
fn a_trimmed_curved_patch_shades_smoothly() {
    let axis = cadio_viewer::Vec3::new(0.0, 0.0, 1.0);
    let origin = cadio_viewer::Vec3::ZERO;
    let normal_at = |degrees: f32| {
        let angle = degrees.to_radians();
        let (sin, cos) = angle.sin_cos();
        cadio_app::gpu::radial_normal(
            cadio_viewer::Vec3::new(5.0 * cos, 5.0 * sin, 3.0),
            origin,
            axis,
        )
        .expect("a normal")
    };
    let (first, last) = (normal_at(0.0), normal_at(90.0));
    println!("NORMALS first {first:?} last {last:?}");
    // Radially outward at nought degrees, and at ninety: the leaning normals differ, which a flat
    // patch (one Newell normal for the whole ring) could not do.
    assert!(
        (first[0] - 1.0).abs() < 1e-5 && first[1].abs() < 1e-5,
        "{first:?}"
    );
    assert!(
        (last[1] - 1.0).abs() < 1e-5 && last[0].abs() < 1e-5,
        "{last:?}"
    );
}

#[test]
fn edge_density_tracks_zoom_even_when_band_density_is_constant() {
    let entity = cadio_viewer::SceneEntity {
        id: cadio_viewer::EntityId::new("guide_boss"),
        visible: true,
        emphasis: cadio_viewer::Emphasis::Normal,
        closed: true,
        faces: Vec::new(),
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        face_axes: Vec::new(),
        bands: vec![cadio_viewer::SceneBand {
            low: cadio_viewer::Vec3::new(0.0, 0.0, -9.0),
            low_radius: 8.0,
            high: cadio_viewer::Vec3::new(0.0, 0.0, 9.0),
            high_radius: 8.0,
            normal: cadio_viewer::Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: std::f32::consts::TAU,
            outward: true,
        }],
        band_owners: vec![0],
        edges: vec![cadio_viewer::SceneCurve::arc(
            cadio_viewer::Vec3::new(0.0, 0.0, 9.0),
            cadio_viewer::Vec3::new(0.0, 0.0, 1.0),
            8.0,
            0.0,
            std::f32::consts::TAU,
        )],
        edge_owners: vec![1],
    };
    let viewport = cadio_viewer::Viewport::new(1034.0, 842.0);
    let at_distance = |distance: f32| {
        let mut camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, distance);
        camera.set_named_view(cadio_viewer::NamedView::Iso);
        (
            cadio_app::gpu::Renderer::density(std::slice::from_ref(&entity), &camera, viewport),
            cadio_app::gpu::Renderer::edge_density(
                std::slice::from_ref(&entity),
                &camera,
                viewport,
            ),
        )
    };
    let (band_far, edge_far) = at_distance(600.0);
    let (band_near, edge_near) = at_distance(100.0);
    assert_eq!(band_far, 360);
    assert_eq!(band_near, 360);
    assert!(
        edge_far < 48,
        "far rim should start coarse (<48), got {edge_far}"
    );
    assert!(
        edge_near >= 120,
        "near rim must jump when zoomed in even while band density stays 360, got {edge_near}"
    );
}
