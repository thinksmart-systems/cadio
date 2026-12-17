//! Frame construction from a scene, exercised through the crate's public interface.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_viewer::{
    Bounds, CameraState, Emphasis, EntityId, Frame, NamedView, SceneEntity, Vec3, Viewport,
};

const VIEWPORT: Viewport = Viewport::new(800.0, 600.0);

/// A front-view camera 20 units from the origin, so depth 20 is the target plane.
fn camera() -> CameraState {
    let mut camera = CameraState::new(Vec3::ZERO, 20.0);
    camera.set_named_view(NamedView::Front);
    camera
}

/// A unit square facing the viewer at `centre`, with one of its edges.
fn square(id: &str, centre: Vec3, visible: bool, emphasis: Emphasis) -> SceneEntity {
    let h = 0.5;
    let corners = vec![
        Vec3::new(centre.x - h, centre.y - h, centre.z),
        Vec3::new(centre.x + h, centre.y - h, centre.z),
        Vec3::new(centre.x + h, centre.y + h, centre.z),
        Vec3::new(centre.x - h, centre.y + h, centre.z),
    ];
    SceneEntity {
        id: EntityId::new(id),
        visible,
        emphasis,
        // A lone quad: a surface with no inside, so it is drawn from whichever side it is seen.
        closed: false,
        faces: vec![corners.clone()],
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
        edges: vec![cadio_viewer::SceneCurve::line(corners[0], corners[1])],
    }
}

fn ids(frame: &Frame) -> Vec<String> {
    frame
        .items
        .iter()
        .map(|item| item.entity.to_string())
        .collect()
}

#[test]
fn one_item_per_visible_entity_preserves_identity() {
    let scene = [
        square("body", Vec3::ZERO, true, Emphasis::Normal),
        square("hidden", Vec3::new(2.0, 0.0, 0.0), false, Emphasis::Normal),
        square(
            "other",
            Vec3::new(-2.0, 0.0, 0.0),
            true,
            Emphasis::Preselected,
        ),
    ];

    let frame = Frame::build(&scene, &camera(), VIEWPORT).expect("the frame is expressible");

    assert_eq!(
        frame.items.len(),
        2,
        "the hidden entity has no item: {:?}",
        ids(&frame)
    );
    let mut found = ids(&frame);
    found.sort();
    assert_eq!(found, ["body", "other"]);
    for item in &frame.items {
        assert_eq!(item.faces.len(), 1, "{} lost its face", item.entity);
        assert_eq!(item.edges.len(), 1, "{} lost its edge", item.entity);
    }
}

#[test]
fn items_are_ordered_back_to_front() {
    let scene = [
        square("near", Vec3::new(0.0, 0.0, 3.0), true, Emphasis::Normal),
        square("far", Vec3::new(0.0, 0.0, -2.0), true, Emphasis::Normal),
        square("middle", Vec3::ZERO, true, Emphasis::Normal),
    ];

    let frame = Frame::build(&scene, &camera(), VIEWPORT).expect("the frame is expressible");

    assert_eq!(ids(&frame), ["far", "middle", "near"]);
    for pair in frame.items.windows(2) {
        assert!(
            pair[0].depth >= pair[1].depth,
            "{} at depth {} is painted after {} at depth {}",
            pair[0].entity,
            pair[0].depth,
            pair[1].entity,
            pair[1].depth
        );
    }
}

#[test]
fn depth_ties_are_broken_deterministically() {
    let a = square("a", Vec3::ZERO, true, Emphasis::Normal);
    let b = square("b", Vec3::ZERO, true, Emphasis::Normal);

    let forward = Frame::build(&[b.clone(), a.clone()], &camera(), VIEWPORT).expect("frame");
    let reversed = Frame::build(&[a, b], &camera(), VIEWPORT).expect("frame");

    assert_eq!(ids(&forward), ["a", "b"]);
    assert_eq!(
        ids(&forward),
        ids(&reversed),
        "input order does not decide a tie"
    );
}

#[test]
fn emphasis_is_carried_as_data_not_colour() {
    let scene = [
        square("plain", Vec3::new(-3.0, 0.0, 0.0), true, Emphasis::Normal),
        square(
            "hover",
            Vec3::new(-1.0, 0.0, 0.0),
            true,
            Emphasis::Preselected,
        ),
        square("picked", Vec3::new(1.0, 0.0, 0.0), true, Emphasis::Selected),
        square("muted", Vec3::new(3.0, 0.0, 0.0), true, Emphasis::Muted),
    ];

    let frame = Frame::build(&scene, &camera(), VIEWPORT).expect("the frame is expressible");

    let mut pairs: Vec<(String, Emphasis)> = frame
        .items
        .iter()
        .map(|item| (item.entity.to_string(), item.emphasis))
        .collect();
    pairs.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(
        pairs,
        [
            ("hover".to_owned(), Emphasis::Preselected),
            ("muted".to_owned(), Emphasis::Muted),
            ("picked".to_owned(), Emphasis::Selected),
            ("plain".to_owned(), Emphasis::Normal),
        ]
    );
}

#[test]
fn faces_and_edges_are_screen_space_with_depth() {
    let scene = [square("body", Vec3::ZERO, true, Emphasis::Selected)];

    let frame = Frame::build(&scene, &camera(), VIEWPORT).expect("the frame is expressible");

    let item = &frame.items[0];
    assert!(
        (item.depth - 20.0).abs() < 1e-2,
        "a square on the target plane is 20 deep, got {}",
        item.depth
    );

    let face = &item.faces[0];
    assert_eq!(face.points.len(), 4, "the outline keeps its corners");
    assert!(
        (face.depth - 20.0).abs() < 1e-2,
        "face depth is {}",
        face.depth
    );
    let (min_x, max_x) = face
        .points
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), point| {
            (min.min(point.x), max.max(point.x))
        });
    assert!(max_x - min_x > 1.0, "the outline has a screen width");
    for point in &face.points {
        assert!(
            point.x.is_finite() && point.y.is_finite(),
            "face point {point:?} is not a screen coordinate"
        );
        assert!(
            (0.0..=VIEWPORT.width).contains(&point.x) && (0.0..=VIEWPORT.height).contains(&point.y),
            "face point {point:?} is outside the viewport"
        );
    }

    let edge = &item.edges[0];
    assert_eq!(edge.points.len(), 2, "the edge keeps its endpoints");
    assert!(
        edge.points
            .iter()
            .all(|point| point.x.is_finite() && point.y.is_finite()),
        "edge point is not a screen coordinate"
    );
}

#[test]
fn painting_a_frame_needs_nothing_but_the_frame() {
    // The scene and the camera die with this block; the frame keeps what a host paints.
    let frame = {
        let scene = vec![
            square("body", Vec3::ZERO, true, Emphasis::Normal),
            square("other", Vec3::new(2.0, 0.0, 0.0), true, Emphasis::Selected),
        ];
        Frame::build(&scene, &camera(), VIEWPORT).expect("the frame is expressible")
    };

    for item in &frame.items {
        assert!(!item.entity.to_string().is_empty());
        for face in &item.faces {
            assert!(face.depth.is_finite());
            assert!(!face.points.is_empty());
        }
        for edge in &item.edges {
            assert!(!edge.points.is_empty());
        }
    }
}

#[test]
fn an_empty_scene_yields_an_empty_frame() {
    let frame = Frame::build(&[], &camera(), VIEWPORT).expect("an empty frame is still a frame");

    assert!(frame.items.is_empty());
    assert_eq!(frame.viewport, VIEWPORT);
}

#[test]
fn an_unusable_camera_or_viewport_declines_the_frame() {
    let scene = [square("body", Vec3::ZERO, true, Emphasis::Normal)];

    assert_eq!(
        Frame::build(&scene, &CameraState::new(Vec3::ZERO, 0.0), VIEWPORT),
        None,
        "a camera whose eye sits on its target cannot produce a frame"
    );
    assert_eq!(
        Frame::build(&scene, &camera(), Viewport::new(0.0, 0.0)),
        None,
        "a zero-size viewport cannot produce a frame"
    );
    assert_eq!(
        Frame::build(&scene, &camera(), Viewport::new(800.0, 0.0)),
        None,
        "a viewport without height cannot produce a frame"
    );
}

#[test]
fn geometry_behind_the_eye_produces_no_item() {
    // The camera is 20 units from the origin looking at it, so z = 100 is behind.
    let scene = [square(
        "behind",
        Vec3::new(0.0, 0.0, 100.0),
        true,
        Emphasis::Normal,
    )];

    let frame = Frame::build(&scene, &camera(), VIEWPORT).expect("the frame is expressible");

    assert!(
        frame.items.is_empty(),
        "an entity that cannot be projected is not visible: {:?}",
        ids(&frame)
    );
}

#[test]
fn a_fitted_iso_frame_has_only_finite_coordinates() {
    let bounds = Bounds::new(Vec3::new(-5.0, -5.0, -5.0), Vec3::new(5.0, 5.0, 5.0));
    let scene: Vec<SceneEntity> = (0..8)
        .map(|step| {
            let x = -4.0 + step as f32;
            square(
                &format!("body{step}"),
                Vec3::new(x, 0.0, 0.0),
                true,
                Emphasis::Normal,
            )
        })
        .collect();

    let mut camera = CameraState::default();
    camera.set_named_view(NamedView::Iso);
    camera.fit(bounds, VIEWPORT);

    let frame = Frame::build(&scene, &camera, VIEWPORT).expect("the frame is expressible");

    assert_eq!(frame.items.len(), 8);
    for item in &frame.items {
        assert!(
            item.depth.is_finite(),
            "{} has depth {}",
            item.entity,
            item.depth
        );
        for face in &item.faces {
            assert!(face.depth.is_finite());
            for point in &face.points {
                assert!(
                    point.x.is_finite() && point.y.is_finite(),
                    "{} projected to {point:?}",
                    item.entity
                );
            }
        }
        for edge in &item.edges {
            for point in &edge.points {
                assert!(
                    point.x.is_finite() && point.y.is_finite(),
                    "{} projected to {point:?}",
                    item.entity
                );
            }
        }
    }
}

#[test]
fn faces_of_one_body_are_lit_differently() {
    use cadio_viewer::{CameraState, NamedView, SceneEntity, Vec3, Viewport};

    // One cube: its top, front and side faces must not all paint the same
    // shade, or the body reads as a flat patch instead of a solid.
    let half = 0.5;
    let corners = [
        Vec3::new(-half, -half, -half),
        Vec3::new(half, -half, -half),
        Vec3::new(half, -half, half),
        Vec3::new(-half, -half, half),
        Vec3::new(-half, half, -half),
        Vec3::new(half, half, -half),
        Vec3::new(half, half, half),
        Vec3::new(-half, half, half),
    ];
    let quad = |indices: [usize; 4]| indices.iter().map(|index| corners[*index]).collect();
    let entity = SceneEntity {
        id: cadio_viewer::EntityId::new("f1"),
        visible: true,
        emphasis: cadio_viewer::Emphasis::Normal,
        closed: true,
        faces: vec![quad([4, 5, 6, 7]), quad([1, 2, 6, 5]), quad([3, 2, 6, 7])],
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
        edges: Vec::new(),
    };
    let mut camera = CameraState::new(Vec3::ZERO, 6.0);
    camera.set_named_view(NamedView::Iso);
    let frame = cadio_viewer::Frame::build(&[entity], &camera, Viewport::new(600.0, 400.0))
        .expect("paintable");

    let shades: Vec<f32> = frame.items[0].faces.iter().map(|face| face.shade).collect();
    assert_eq!(shades.len(), 3);
    for shade in &shades {
        assert!(
            (cadio_viewer::AMBIENT..=1.0).contains(shade),
            "shade {shade} is inside the lit range"
        );
    }
    let distinct = shades
        .iter()
        .filter(|shade| (**shade - shades[0]).abs() > 0.05)
        .count();
    assert!(distinct >= 2, "the faces differ in light: {shades:?}");
}

#[test]
fn an_edge_behind_the_body_is_not_painted() {
    use cadio_viewer::{
        CameraState, Emphasis, EntityId, Frame, NamedView, SceneEntity, Vec3, Viewport,
    };

    // A cube seen from the front: its four far vertical edges are behind the
    // near face. Painting them draws the back of the body over the front.
    let half = 0.5;
    let corners = [
        Vec3::new(-half, -half, -half),
        Vec3::new(half, -half, -half),
        Vec3::new(half, -half, half),
        Vec3::new(-half, -half, half),
        Vec3::new(-half, half, -half),
        Vec3::new(half, half, -half),
        Vec3::new(half, half, half),
        Vec3::new(-half, half, half),
    ];
    let quad = |indices: [usize; 4]| indices.iter().map(|index| corners[*index]).collect();
    // Every edge of the cube, as segments.
    let edges: Vec<cadio_viewer::SceneCurve> = [
        [0, 1],
        [1, 2],
        [2, 3],
        [3, 0],
        [4, 5],
        [5, 6],
        [6, 7],
        [7, 4],
        [0, 4],
        [1, 5],
        [2, 6],
        [3, 7],
    ]
    .iter()
    .map(|edge: &[usize; 2]| cadio_viewer::SceneCurve::line(corners[edge[0]], corners[edge[1]]))
    .collect::<Vec<_>>();
    let entity = SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: vec![
            quad([3, 2, 6, 7]),
            quad([0, 1, 2, 3]),
            quad([4, 5, 6, 7]),
            quad([0, 1, 5, 4]),
            quad([1, 2, 6, 5]),
            quad([3, 0, 4, 7]),
        ],
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
        edges,
    };

    // Looking at the z+ face, which is the nearest one.
    let mut camera = CameraState::new(Vec3::new(0.0, 0.0, -6.0), 6.0);
    camera.set_named_view(NamedView::Front);
    let frame = Frame::build(&[entity], &camera, Viewport::new(600.0, 400.0)).expect("paintable");
    let painted: usize = frame.items[0]
        .edges
        .iter()
        .map(|edge| edge.points.len())
        .sum();
    // A cube has 12 edges; a front view hides the four that run along the
    // viewing axis and the four behind it.
    assert!(
        painted < 12 * 2,
        "some edges are hidden, {painted} points painted"
    );
    assert!(painted > 0, "the silhouette is still painted");
}

#[test]
fn a_wireframe_keeps_the_edges_a_face_would_hide() {
    use cadio_viewer::{
        CameraState, Emphasis, EntityId, Frame, NamedView, SceneEntity, Vec3, Viewport,
    };

    let half = 0.5;
    let corners = [
        Vec3::new(-half, -half, -half),
        Vec3::new(half, -half, -half),
        Vec3::new(half, -half, half),
        Vec3::new(-half, -half, half),
        Vec3::new(-half, half, -half),
        Vec3::new(half, half, -half),
        Vec3::new(half, half, half),
        Vec3::new(-half, half, half),
    ];
    let quad = |indices: [usize; 4]| indices.iter().map(|index| corners[*index]).collect();
    let edges: Vec<cadio_viewer::SceneCurve> = [
        [0, 1],
        [1, 2],
        [2, 3],
        [3, 0],
        [4, 5],
        [5, 6],
        [6, 7],
        [7, 4],
        [0, 4],
        [1, 5],
        [2, 6],
        [3, 7],
    ]
    .iter()
    .map(|edge: &[usize; 2]| cadio_viewer::SceneCurve::line(corners[edge[0]], corners[edge[1]]))
    .collect::<Vec<_>>();
    let entity = SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: vec![
            quad([3, 2, 6, 7]),
            quad([0, 1, 2, 3]),
            quad([4, 5, 6, 7]),
            quad([0, 1, 5, 4]),
            quad([1, 2, 6, 5]),
            quad([3, 0, 4, 7]),
        ],
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
        edges,
    };
    let mut camera = CameraState::new(Vec3::ZERO, 6.0);
    camera.set_named_view(NamedView::Front);
    let viewport = Viewport::new(600.0, 400.0);

    let shaded = Frame::build(std::slice::from_ref(&entity), &camera, viewport).expect("paintable");
    let wire = Frame::wireframe(&[entity], &camera, viewport).expect("paintable");
    let painted = |frame: &Frame| -> usize {
        frame.items[0]
            .edges
            .iter()
            .map(|edge| edge.points.len())
            .sum()
    };
    assert!(
        painted(&wire) > painted(&shaded),
        "a wireframe draws the edges a shaded body hides: wire {} in {} edges, shaded {} in {} edges",
        painted(&wire),
        wire.items[0].edges.len(),
        painted(&shaded),
        shaded.items[0].edges.len()
    );
    assert_eq!(painted(&wire), 24, "all twelve edges, two points each");
}

#[test]
fn a_circular_edge_is_sampled_from_its_projection() {
    // How many chords a circle needs is a question about the screen, not about the model:
    // the same edge is 64 chords when it is large and fewer when it is small, and its sag
    // stays under a pixel either way.
    let circle = || SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: Vec::new(),
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
        edges: vec![cadio_viewer::SceneCurve::arc(
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            2.0,
            0.0,
            std::f32::consts::TAU,
        )],
    };
    let viewport = Viewport::new(1000.0, 1000.0);

    let sample = |distance: f32| -> (usize, f32) {
        let mut camera = CameraState::new(Vec3::ZERO, distance);
        camera.set_named_view(NamedView::Front);
        let frame = Frame::wireframe(&[circle()], &camera, viewport).expect("paintable");
        let points = &frame.items[0].edges[0].points;
        // The circle's radius on screen, from the points themselves.
        let centre = points
            .iter()
            .fold(cadio_viewer::Point2::new(0.0, 0.0), |sum, point| {
                cadio_viewer::Point2::new(
                    sum.x + point.x / points.len() as f32,
                    sum.y + point.y / points.len() as f32,
                )
            });
        let radius = points
            .iter()
            .map(|point| (point.x - centre.x).hypot(point.y - centre.y))
            .fold(0.0f32, f32::max);
        (points.len(), radius)
    };

    let (near_count, near_radius) = sample(6.0);
    assert!(
        near_radius > 300.0,
        "the circle is large on screen to make the point: {near_radius}"
    );
    assert!(
        near_count >= 64,
        "a large circle gets many chords, got {near_count} for {near_radius} px"
    );
    let chord = near_radius * std::f32::consts::TAU / near_count as f32;
    assert!(chord <= 4.5, "one chord per four pixels: {chord} px");
    let sag = chord * chord / (8.0 * near_radius);
    assert!(sag < 1.0, "the chord error stays under a pixel: {sag} px");

    // Twice the zoom, about twice the chords: the density follows the projection.
    let (far_count, far_radius) = sample(12.0);
    let ratio = near_count as f32 / far_count as f32;
    assert!(
        (ratio - near_radius / far_radius).abs() < 0.35,
        "the chord count follows the projected size: {ratio} against {}",
        near_radius / far_radius
    );
}

#[test]
fn a_band_outlines_its_own_edge_not_its_pieces() {
    // A selection lights the face's boundary, not the mesh grid inside it: the outline is the
    // lower rim forward and the upper rim back, closed, with no interior edges at all.
    let band = cadio_viewer::SceneBand {
        low: Vec3::ZERO,
        low_radius: 2.0,
        high: Vec3::new(0.0, 0.0, 3.0),
        high_radius: 2.0,
        normal: Vec3::new(0.0, 0.0, 1.0),
        start: 0.0,
        span: std::f32::consts::TAU,
        outward: true,
    };
    let mut camera = CameraState::new(Vec3::ZERO, 10.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(1000.0, 700.0);
    let ring = band.outline(&camera, viewport);
    let quads = band.quads(&camera, viewport);
    assert_eq!(
        ring.len(),
        2 * (quads.len() + 1),
        "the outline has the two rims and nothing else"
    );
    // The first half is the lower rim, the second half the upper one.
    let half = ring.len() / 2;
    assert!(ring[..half].iter().all(|point| point.z.abs() < 1e-6));
    assert!(
        ring[half..]
            .iter()
            .all(|point| (point.z - 3.0).abs() < 1e-6)
    );
}

#[test]
fn a_bands_outline_is_the_half_that_faces_the_camera() {
    // Hovering a curved wall outlined both rims whole, so a complete ellipse appeared outside
    // the body and a seam line beside it. The outline is the facing half of each rim, joined by
    // the two silhouette edges: every point of it lies inside the body it belongs to.
    let band = cadio_viewer::SceneBand {
        low: Vec3::new(0.0, 0.0, -5.0),
        low_radius: 6.0,
        high: Vec3::new(0.0, 0.0, 5.0),
        high_radius: 6.0,
        normal: Vec3::new(0.0, 0.0, 1.0),
        start: 0.0,
        span: std::f32::consts::TAU,
        outward: true,
    };
    let mut camera = CameraState::new(Vec3::ZERO, 30.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(800.0, 600.0);

    let quads = band.quads(&camera, viewport);
    let mut body = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for quad in &quads {
        for point in quad {
            let Some(projected) = camera.project(*point, viewport) else {
                continue;
            };
            body.0 = body.0.min(projected.screen.x);
            body.1 = body.1.min(projected.screen.y);
            body.2 = body.2.max(projected.screen.x);
            body.3 = body.3.max(projected.screen.y);
        }
    }
    let outline = band.outline(&camera, viewport);
    assert!(
        outline.len() > 16,
        "the outline is sampled: {}",
        outline.len()
    );
    let mut outside = 0.0f32;
    for point in &outline {
        let projected = camera.project(*point, viewport).expect("projectable");
        outside = outside
            .max((body.0 - projected.screen.x).max(0.0))
            .max((projected.screen.x - body.2).max(0.0))
            .max((body.1 - projected.screen.y).max(0.0))
            .max((projected.screen.y - body.3).max(0.0));
    }
    assert!(
        outside < 2.0,
        "the outline stays inside the wall it outlines: {outside:.1} px outside"
    );
}

#[test]
fn a_face_drawn_as_many_pieces_is_outlined_once() {
    // A ring's top is forty-eight quads. Hovering it outlined the *last* quad — a blue sliver on
    // the rim — because the outline was "one ring". The boundary of the pieces is what a person
    // sees: one ring around the rim and one around the hole, whatever the piece count.
    let segments = 12;
    let at = |radius: f32, step: usize| {
        let angle = std::f32::consts::TAU * step as f32 / segments as f32;
        Vec3::new(radius * angle.cos(), 0.0, radius * angle.sin())
    };
    let mut quads: Vec<Vec<Vec3>> = Vec::new();
    for step in 0..segments {
        let next = (step + 1) % segments;
        quads.push(vec![
            at(2.0, step),
            at(2.0, next),
            at(1.0, next),
            at(1.0, step),
        ]);
    }
    let rings = cadio_viewer::boundary_rings(&quads);
    assert_eq!(
        rings.len(),
        2,
        "an annulus has an outside and an inside rim"
    );
    for ring in &rings {
        assert_eq!(ring.len(), segments, "each rim is the whole rim");
        let radius = (*ring.first().expect("a point") - Vec3::ZERO).length();
        for point in ring {
            assert!(
                ((*point - Vec3::ZERO).length() - radius).abs() < 1e-5,
                "a rim stays on its own circle"
            );
        }
    }

    // One piece is its own boundary.
    let single = cadio_viewer::boundary_rings(&[quads[0].clone()]);
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].len(), 4, "a quad is outlined as four corners");
}

#[test]
fn a_rim_between_many_pieces_is_drawn_in_one_piece() {
    // The inner rim of a ring runs along the inner edge of *every* top piece. Asking "is this
    // point inside that piece" at its own boundary is a coin toss, so the rim came out dashed:
    // the circle is on its own body, not behind it.
    let segments = 12;
    let at = |radius: f32, step: usize| {
        let angle = std::f32::consts::TAU * step as f32 / segments as f32;
        Vec3::new(radius * angle.cos(), 0.0, radius * angle.sin())
    };
    let mut quads = Vec::new();
    for step in 0..segments {
        let next = (step + 1) % segments;
        quads.push(vec![
            at(2.0, step),
            at(2.0, next),
            at(1.0, next),
            at(1.0, step),
        ]);
    }
    let entity = cadio_viewer::SceneEntity {
        id: cadio_viewer::EntityId::new("f1"),
        visible: true,
        emphasis: cadio_viewer::Emphasis::Normal,
        closed: true,
        faces: quads,
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        edges: vec![cadio_viewer::SceneCurve::arc(
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, 0.0),
            1.0,
            0.0,
            std::f32::consts::TAU,
        )],
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
    };
    let mut camera = CameraState::new(Vec3::ZERO, 8.0);
    camera.set_named_view(NamedView::Iso);
    let frame = cadio_viewer::Frame::build(&[entity], &camera, Viewport::new(400.0, 400.0))
        .expect("a frame");
    let edges: Vec<&cadio_viewer::Polyline> = frame.items[0].edges.iter().collect();
    assert_eq!(
        edges.len(),
        1,
        "the rim is one run, not {} fragments",
        edges.len()
    );
    assert!(
        edges[0].points.len() > 8,
        "the whole circle, sampled: {} points",
        edges[0].points.len()
    );
}

#[test]
fn no_edge_is_drawn_through_the_middle_of_a_face() {
    // A hollow tube seen from above: the outer wall is opaque, so the far half of the bottom rim
    // is behind it. Every drawn point of that rim has to be near the body's outline — on the
    // silhouette — and none of it may cross the middle of a face.
    let segments = 32;
    let (outer, inner, half) = (2.0f32, 1.0f32, 1.5f32);
    let at = |radius: f32, y: f32, step: usize| {
        let angle = std::f32::consts::TAU * step as f32 / segments as f32;
        Vec3::new(radius * angle.cos(), y, radius * angle.sin())
    };
    let ring = |radius: f32, y: f32| (0..segments).map(|s| at(radius, y, s)).collect::<Vec<_>>();
    let top_outer = ring(outer, half);
    let bottom_outer = ring(outer, -half);
    let top_inner = ring(inner, half);
    let bottom_inner = ring(inner, -half);
    let mut faces = Vec::new();
    for step in 0..segments {
        let next = (step + 1) % segments;
        faces.push(vec![
            top_outer[step],
            top_outer[next],
            top_inner[next],
            top_inner[step],
        ]);
        faces.push(vec![
            bottom_inner[step],
            bottom_inner[next],
            bottom_outer[next],
            bottom_outer[step],
        ]);
    }
    let entity = cadio_viewer::SceneEntity {
        id: cadio_viewer::EntityId::new("f1"),
        visible: true,
        emphasis: cadio_viewer::Emphasis::Normal,
        closed: true,
        faces,
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        edges: vec![
            cadio_viewer::SceneCurve::arc(
                Vec3::ZERO,
                Vec3::new(0.0, 1.0, 0.0),
                outer,
                0.0,
                std::f32::consts::TAU,
            ),
            cadio_viewer::SceneCurve::arc(
                Vec3::new(0.0, -half, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                outer,
                0.0,
                std::f32::consts::TAU,
            ),
        ],
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
    };
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Iso);
    let viewport = Viewport::new(600.0, 600.0);
    let frame = cadio_viewer::Frame::build(&[entity], &camera, viewport).expect("a frame");
    let item = &frame.items[0];

    let distance_to_outline = |point: cadio_viewer::Point2| {
        item.faces
            .iter()
            .flat_map(|face| {
                let ring = &face.points;
                (0..ring.len()).map(move |index| {
                    let (start, end) = (ring[index], ring[(index + 1) % ring.len()]);
                    let (dx, dy) = (end.x - start.x, end.y - start.y);
                    let length = dx * dx + dy * dy;
                    let t = if length <= f32::EPSILON {
                        0.0
                    } else {
                        (((point.x - start.x) * dx + (point.y - start.y) * dy) / length)
                            .clamp(0.0, 1.0)
                    };
                    (point.x - (start.x + dx * t)).hypot(point.y - (start.y + dy * t))
                })
            })
            .fold(f32::MAX, f32::min)
    };
    // The second curve is the bottom rim; it is the one that can be behind the wall.
    let bottom = item
        .edges
        .iter()
        .max_by(|left, right| left.points.len().cmp(&right.points.len()))
        .expect("an edge");
    let mut deep = Vec::new();
    for point in &bottom.points {
        let away = distance_to_outline(*point);
        if away > 10.0 {
            deep.push((point.x, point.y, away));
        }
    }
    println!("DEEP {}", deep.len());
    for entry in deep.iter().take(5) {
        println!("  {entry:?}");
    }
    assert!(
        deep.is_empty(),
        "no part of a hidden rim is drawn across a face: {} points up to {:.0} px inside",
        deep.len(),
        deep.iter().map(|entry| entry.2).fold(0.0, f32::max)
    );
}
