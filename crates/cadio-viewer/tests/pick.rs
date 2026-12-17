//! Picking, exercised through the crate's public interface.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_viewer::{
    CameraState, Emphasis, EntityId, NamedView, Pick, PickFilter, PickKind, Point2, SceneEntity,
    Vec3, Viewport,
};

const VIEWPORT: Viewport = Viewport::new(800.0, 600.0);

/// A front-view camera 20 units from the origin, so depth 20 is the target plane.
fn camera() -> CameraState {
    let mut camera = CameraState::new(Vec3::ZERO, 20.0);
    camera.set_named_view(NamedView::Front);
    camera
}

/// A unit square facing the viewer at `centre`, with its lower edge.
fn square(id: &str, centre: Vec3, visible: bool) -> SceneEntity {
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
        emphasis: Emphasis::Normal,
        closed: true,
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

/// The screen positions of `entity`'s face `index`, in scene order.
fn face(camera: &CameraState, entity: &SceneEntity, index: usize) -> Vec<Point2> {
    entity.faces[index]
        .iter()
        .map(|point| {
            camera
                .project(*point, VIEWPORT)
                .expect("the fixture projects")
                .screen
        })
        .collect()
}

fn midpoint(left: Point2, right: Point2) -> Point2 {
    Point2::new((left.x + right.x) * 0.5, (left.y + right.y) * 0.5)
}

fn centre_of(points: &[Point2]) -> Point2 {
    let (mut x, mut y) = (0.0, 0.0);
    for point in points {
        x += point.x;
        y += point.y;
    }
    Point2::new(x / points.len() as f32, y / points.len() as f32)
}

/// The middle of a unit square's lower screen edge, and the inside just above it.
fn lower_edge(camera: &CameraState, entity: &SceneEntity) -> (Point2, Point2) {
    let corners = face(camera, entity, 0);
    let on_edge = midpoint(corners[0], corners[1]);
    let inside = Point2::new(on_edge.x, on_edge.y - 1.0);
    (on_edge, inside)
}

#[test]
fn a_point_over_a_face_picks_that_face() {
    let camera = camera();
    let body = square("body", Vec3::ZERO, true);
    let at = centre_of(&face(&camera, &body, 0));

    let pick = Pick::resolve(&[body], &camera, VIEWPORT, at, PickFilter::Both, 3.0)
        .expect("the face under the pointer is picked");

    assert_eq!(pick.entity, EntityId::new("body"));
    assert_eq!(pick.kind, PickKind::Face);
    assert_eq!(pick.index, 0);
    assert!(
        (pick.depth - 20.0).abs() < 1e-2,
        "a face on the target plane is 20 deep, got {}",
        pick.depth
    );
}

#[test]
fn a_pick_reports_the_scene_index_of_the_geometry() {
    let camera = camera();
    let mut body = square("body", Vec3::ZERO, true);
    let elsewhere = square("elsewhere", Vec3::new(4.0, 0.0, 0.0), true);
    body.faces.insert(0, elsewhere.faces[0].clone());
    let at = centre_of(&face(&camera, &body, 1));

    let pick = Pick::resolve(&[body], &camera, VIEWPORT, at, PickFilter::Faces, 0.0)
        .expect("the face under the pointer is picked");

    assert_eq!(
        pick.index, 1,
        "the pick names the face's place in the scene entity, not a screen order"
    );
}

#[test]
fn a_point_just_outside_the_outline_picks_nothing() {
    let camera = camera();
    let body = square("body", Vec3::ZERO, true);
    let (on_edge, _) = lower_edge(&camera, &body);
    let outside = Point2::new(on_edge.x, on_edge.y + 6.0);

    assert_eq!(
        Pick::resolve(&[body], &camera, VIEWPORT, outside, PickFilter::Both, 1.0),
        None,
        "six pixels below the outline is outside the face and off its edge"
    );
}

#[test]
fn the_nearest_of_two_overlapping_faces_wins() {
    let camera = camera();
    let near = square("near", Vec3::new(0.0, 0.0, 3.0), true);
    let far = square("far", Vec3::new(0.0, 0.0, -2.0), true);
    let at = Point2::new(400.0, 300.0);

    let forward = Pick::resolve(
        &[far.clone(), near.clone()],
        &camera,
        VIEWPORT,
        at,
        PickFilter::Both,
        3.0,
    )
    .expect("both faces cover the pointer");
    let reversed = Pick::resolve(&[near, far], &camera, VIEWPORT, at, PickFilter::Both, 3.0)
        .expect("both faces cover the pointer");

    assert_eq!(forward.entity, EntityId::new("near"));
    assert!(
        forward.depth < 20.0,
        "the nearer face is in front of the target plane, got {}",
        forward.depth
    );
    assert_eq!(
        reversed, forward,
        "scene order does not decide the nearer hit"
    );
}

#[test]
fn an_edge_is_picked_within_tolerance() {
    let camera = camera();
    let body = square("body", Vec3::ZERO, true);
    let (on_edge, _) = lower_edge(&camera, &body);
    let near = Point2::new(on_edge.x, on_edge.y + 2.0);

    let pick = Pick::resolve(&[body], &camera, VIEWPORT, near, PickFilter::Edges, 3.0)
        .expect("two pixels from the edge is within a three pixel tolerance");

    assert_eq!(pick.kind, PickKind::Edge);
    assert_eq!(pick.index, 0);
    assert!(
        (pick.depth - 20.0).abs() < 1e-2,
        "the edge lies on the target plane, got depth {}",
        pick.depth
    );
}

#[test]
fn an_edge_is_not_picked_outside_tolerance() {
    let camera = camera();
    let body = square("body", Vec3::ZERO, true);
    let (on_edge, _) = lower_edge(&camera, &body);
    let off = Point2::new(on_edge.x, on_edge.y + 4.0);

    assert_eq!(
        Pick::resolve(&[body], &camera, VIEWPORT, off, PickFilter::Edges, 3.0),
        None,
        "four pixels from the edge is outside a three pixel tolerance"
    );
}

#[test]
fn a_zero_tolerance_picks_a_line_only_where_the_pointer_is_on_it() {
    let camera = camera();
    let body = square("body", Vec3::ZERO, true);
    let corner = face(&camera, &body, 0)[0];
    let off = Point2::new(corner.x + 1.0, corner.y + 1.0);

    let on = Pick::resolve(
        std::slice::from_ref(&body),
        &camera,
        VIEWPORT,
        corner,
        PickFilter::Edges,
        0.0,
    )
    .expect("a pointer exactly on the edge picks it");
    assert_eq!(on.kind, PickKind::Edge);

    assert_eq!(
        Pick::resolve(&[body], &camera, VIEWPORT, off, PickFilter::Edges, 0.0),
        None,
        "a pixel off the edge is a miss without tolerance"
    );
}

#[test]
fn the_filter_decides_which_kind_a_point_can_pick() {
    let camera = camera();
    let body = square("body", Vec3::ZERO, true);
    let on_face = centre_of(&face(&camera, &body, 0));
    let (on_edge, _) = lower_edge(&camera, &body);
    let off_face = Point2::new(on_edge.x, on_edge.y + 1.0);

    assert_eq!(
        Pick::resolve(
            std::slice::from_ref(&body),
            &camera,
            VIEWPORT,
            on_face,
            PickFilter::Faces,
            0.0
        )
        .map(|pick| pick.kind),
        Some(PickKind::Face),
        "a face filter picks the face under the pointer"
    );
    assert_eq!(
        Pick::resolve(
            std::slice::from_ref(&body),
            &camera,
            VIEWPORT,
            off_face,
            PickFilter::Faces,
            0.0
        ),
        None,
        "a face filter picks nothing just off the outline"
    );
    assert_eq!(
        Pick::resolve(
            std::slice::from_ref(&body),
            &camera,
            VIEWPORT,
            on_face,
            PickFilter::Edges,
            3.0
        ),
        None,
        "an edge filter picks nothing in the middle of a face"
    );
    assert_eq!(
        Pick::resolve(&[body], &camera, VIEWPORT, on_edge, PickFilter::Edges, 3.0)
            .map(|pick| pick.kind),
        Some(PickKind::Edge),
        "an edge filter picks the edge under the pointer"
    );
}

#[test]
fn a_face_wins_over_the_edge_on_its_boundary() {
    let camera = camera();
    let body = square("body", Vec3::ZERO, true);
    let (_, inside) = lower_edge(&camera, &body);

    let both = Pick::resolve(
        std::slice::from_ref(&body),
        &camera,
        VIEWPORT,
        inside,
        PickFilter::Both,
        3.0,
    )
    .expect("the point is inside the face and on its edge");
    assert_eq!(
        both.kind,
        PickKind::Face,
        "a filled face wins over the edge under the pointer"
    );

    let edges = Pick::resolve(&[body], &camera, VIEWPORT, inside, PickFilter::Edges, 3.0)
        .expect("the edge filter reaches the boundary of a filled face");
    assert_eq!(edges.kind, PickKind::Edge);
}

#[test]
fn a_hidden_entity_is_never_picked() {
    let camera = camera();
    // The hidden face is nearer than the visible one, so only visibility can lose it.
    let hidden = square("hidden", Vec3::new(0.0, 0.0, 3.0), false);
    let body = square("body", Vec3::ZERO, true);
    let at = Point2::new(400.0, 300.0);

    assert_eq!(
        Pick::resolve(
            &[hidden.clone(), body],
            &camera,
            VIEWPORT,
            at,
            PickFilter::Both,
            3.0
        )
        .map(|pick| pick.entity),
        Some(EntityId::new("body")),
        "a hidden face neither wins nor blocks the pick"
    );
    assert_eq!(
        Pick::resolve(&[hidden], &camera, VIEWPORT, at, PickFilter::Both, 3.0),
        None,
        "a hidden entity is not pickable on its own"
    );
}

#[test]
fn an_unusable_camera_or_viewport_picks_nothing() {
    let body = square("body", Vec3::ZERO, true);
    let at = Point2::new(400.0, 300.0);

    assert_eq!(
        Pick::resolve(
            std::slice::from_ref(&body),
            &CameraState::new(Vec3::ZERO, 0.0),
            VIEWPORT,
            at,
            PickFilter::Both,
            3.0
        ),
        None,
        "a camera whose eye sits on its target picks nothing"
    );
    for viewport in [
        Viewport::new(0.0, 0.0),
        Viewport::new(800.0, 0.0),
        Viewport::new(0.0, 600.0),
    ] {
        assert_eq!(
            Pick::resolve(
                std::slice::from_ref(&body),
                &camera(),
                viewport,
                at,
                PickFilter::Both,
                3.0
            ),
            None,
            "{viewport:?} has no screen to pick from"
        );
    }
}

#[test]
fn geometry_behind_the_eye_is_not_pickable() {
    let camera = camera();
    let behind = square("behind", Vec3::new(0.0, 0.0, 100.0), true);

    assert_eq!(
        Pick::resolve(
            &[behind],
            &camera,
            VIEWPORT,
            Point2::new(400.0, 300.0),
            PickFilter::Both,
            3.0
        ),
        None,
        "an entity the frame cannot show is not picked"
    );
}
