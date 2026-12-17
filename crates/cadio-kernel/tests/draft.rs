//! Draft (taper) faces: what each refusal names, and what the drafted body weighs.
//!
//! Every volume here is a closed form of the geometry the draft states — a wedge, a pyramidal
//! frustum, a conical frustum — so a number that moves is the draft moving, not the mesh.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{FRAC_PI_2, PI};

use cadio_kernel::boolean::{Hole, cut_through_hole};
use cadio_kernel::capability::Limit;
use cadio_kernel::draft::{DraftResult, draft_faces};
use cadio_kernel::error::KernelError;
use cadio_kernel::extrude::extrude;
use cadio_kernel::mass::volume;
use cadio_kernel::validate::validate;
use cadio_model::{
    Body, BodyKind, EntityId, Face, Plane, Point2, Point3, Profile, Sense, SurfaceDef, Tolerance,
    Vector3,
};

const PULL: Vector3 = Vector3::new(0.0, 0.0, 1.0);

fn make_box(width: f64, depth: f64, height: f64) -> Body {
    let profile = Profile::rectangle(width, depth);
    extrude(
        &profile,
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("box")
}

fn make_cylinder(radius: f64, height: f64) -> Body {
    let profile = Profile::circle(radius);
    extrude(
        &profile,
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("cylinder")
}

fn make_hexagonal_prism(radius: f64, height: f64) -> Body {
    let points: Vec<Point2> = (0..6)
        .map(|corner| {
            let angle = corner as f64 * PI / 3.0;
            Point2::new(radius * angle.cos(), radius * angle.sin())
        })
        .collect();
    let profile = Profile::polyline(&points).expect("regular hexagon");
    extrude(
        &profile,
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("hexagonal prism")
}

fn make_holed_plate(width: f64, depth: f64, height: f64, radius: f64) -> Body {
    cut_through_hole(&make_box(width, depth, height), Hole::at(0.0, 0.0, radius))
        .expect("plate with a bore")
}

fn neutral_at(z: f64) -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, z),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    )
}

fn outward_normal(body: &Body, id: EntityId) -> Vector3 {
    let face = face_of(body, id);
    let SurfaceDef::Plane { normal, .. } = body.surface(face.surface).expect("face surface") else {
        panic!("face {id} is not planar");
    };
    let unit = normal.normalized().expect("unit normal");
    match face.sense {
        Sense::Forward => unit,
        Sense::Reversed => unit * -1.0,
    }
}

fn face_of(body: &Body, id: EntityId) -> &Face {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| face.id == id)
        .unwrap_or_else(|| panic!("face {id} is not in the body"))
}

fn plane_of(body: &Body, id: EntityId) -> (Point3, Vector3) {
    let face = face_of(body, id);
    match body.surface(face.surface).expect("face surface") {
        SurfaceDef::Plane { origin, normal } => {
            (*origin, normal.normalized().expect("unit normal"))
        }
        other => panic!("face {id} is not planar: {other:?}"),
    }
}

fn cone_of(body: &Body, id: EntityId) -> (Point3, Vector3, f64) {
    let face = face_of(body, id);
    match body.surface(face.surface).expect("face surface") {
        SurfaceDef::Cone { apex, axis, slope } => (*apex, *axis, *slope),
        other => panic!("face {id} is not a cone: {other:?}"),
    }
}

/// The face whose outward normal points along `direction`, which must be a unique hit.
fn face_by_normal(body: &Body, direction: Vector3) -> EntityId {
    let target = direction.normalized().expect("unit direction");
    let mut found = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { .. }) = body.surface(face.surface)
                && outward_normal(body, face.id).dot(target) > 0.999
            {
                found.push(face.id);
            }
        }
    }
    assert_eq!(found.len(), 1, "one face faces {target:?}");
    found[0]
}

/// The faces that run along the pull direction: a prism's walls, and a bore's wall.
fn side_walls(body: &Body) -> Vec<EntityId> {
    let mut found = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { .. }) = body.surface(face.surface)
                && outward_normal(body, face.id).z.abs() < 1e-9
            {
                found.push(face.id);
            }
        }
    }
    found
}

fn cylinder_face(body: &Body) -> EntityId {
    let mut found = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Cylinder { .. }) = body.surface(face.surface) {
                found.push(face.id);
            }
        }
    }
    assert_eq!(found.len(), 1, "one cylindrical face");
    found[0]
}

fn frustum(bottom: f64, top: f64, height: f64) -> f64 {
    height / 3.0 * (bottom + top + (bottom * top).sqrt())
}

fn assert_close(actual: f64, expected: f64, relative: f64, what: &str) {
    let slack = relative * (1.0 + expected.abs());
    assert!(
        (actual - expected).abs() <= slack,
        "{what}: {actual} is not {expected} within {slack}"
    );
}

fn is_degenerate(result: Result<DraftResult, KernelError>) -> bool {
    matches!(
        result.expect_err("the request must be refused"),
        KernelError::Degenerate { .. }
    )
}

fn is_unsupported(result: Result<DraftResult, KernelError>) -> bool {
    matches!(
        result.expect_err("the request must be refused"),
        KernelError::Unsupported { .. }
    )
}

// -------------------------------------------------------------------------------------------------
// A planar face turns about its hinge line
// -------------------------------------------------------------------------------------------------

#[test]
fn a_single_wall_drafts_about_its_hinge_line() {
    let body = make_box(10.0, 10.0, 10.0);
    let wall = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));
    let original = outward_normal(&body, wall);

    for angle in [0.2f64, -0.2f64] {
        let result = draft_faces(&body, &[wall], neutral_at(0.0), PULL, angle, body.tolerance)
            .expect("draft");

        assert!(
            result.body.sweep.is_none(),
            "a drafted body is no longer a sweep"
        );
        assert_eq!(validate(&result.body), Ok(()));

        // The outward normal is the old one turned by exactly `angle` toward the pull direction.
        let normal = outward_normal(&result.body, wall);
        assert_close(normal.dot(original), angle.cos(), 1e-12, "draft angle");
        assert_close(normal.z, angle.sin(), 1e-12, "normal tilt");
        assert_close(
            normal.cross(original).length(),
            angle.sin().abs(),
            1e-12,
            "turn plane",
        );

        // The neutral cross-section is untouched: the plane still holds x = 5 on z = 0.
        let (origin, plane_normal) = plane_of(&result.body, wall);
        for y in [-5.0, 0.0, 5.0] {
            let on_hinge = Point3::new(5.0, y, 0.0);
            assert_close(
                (on_hinge - origin).dot(plane_normal),
                0.0,
                1e-9,
                "neutral cross-section",
            );
        }

        // The taper pivots on the mid plane, so the two halves cancel and the box keeps its volume.
        assert_close(volume(&result.body), 1000.0, 1e-9, "wedge volume");
    }
}

#[test]
fn a_wall_drafted_about_its_bottom_rim_is_a_wedge_of_exact_volume() {
    let body = make_box(10.0, 10.0, 10.0);
    let wall = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));
    let angle = 0.15f64;
    let taper = angle.tan();

    let result = draft_faces(
        &body,
        &[wall],
        neutral_at(-5.0),
        PULL,
        angle,
        body.tolerance,
    )
    .expect("draft");

    assert_eq!(validate(&result.body), Ok(()));

    // The hinge is the bottom rim, which does not move.
    let (origin, normal) = plane_of(&result.body, wall);
    for y in [-5.0, 0.0, 5.0] {
        assert_close(
            (Point3::new(5.0, y, -5.0) - origin).dot(normal),
            0.0,
            1e-9,
            "bottom cross-section",
        );
    }

    // The section is a trapezoid: 10 wide at the bottom, 10 - tan(angle) * 10 at the top.
    let expected = 10.0 * 10.0 * (10.0 - taper * 10.0 * 0.5);
    assert_close(volume(&result.body), expected, 1e-9, "wedge volume");
}

// -------------------------------------------------------------------------------------------------
// Every wall at once is a frustum
// -------------------------------------------------------------------------------------------------

#[test]
fn all_four_walls_of_a_square_box_draft_to_a_pyramidal_frustum() {
    let (side, height) = (10.0, 8.0);
    let body = make_box(side, side, height);
    let walls = side_walls(&body);
    assert_eq!(walls.len(), 4);

    for angle in [0.15f64, -0.15f64] {
        let taper = angle.tan();
        for neutral in [0.0, -height * 0.5, height * 0.5] {
            let result = draft_faces(
                &body,
                &walls,
                neutral_at(neutral),
                PULL,
                angle,
                body.tolerance,
            )
            .expect("draft");
            assert_eq!(
                validate(&result.body),
                Ok(()),
                "angle {angle} on the neutral plane at {neutral}"
            );

            // The section scales linearly: `side - 2 * taper * (z - neutral)`.
            let bottom = side - 2.0 * taper * (-height * 0.5 - neutral);
            let top = side - 2.0 * taper * (height * 0.5 - neutral);
            let expected = frustum(bottom * bottom, top * top, height);
            assert_close(
                volume(&result.body),
                expected,
                1e-9,
                "pyramidal frustum volume",
            );

            for wall in &walls {
                let normal = outward_normal(&result.body, *wall);
                assert_close(normal.z, angle.sin(), 1e-12, "wall normal tilt");
            }
        }
    }
}

#[test]
fn a_hexagonal_prism_drafts_to_a_frustum_of_its_own_section() {
    let (radius, height, angle) = (5.0f64, 6.0f64, 0.2f64);
    let body = make_hexagonal_prism(radius, height);
    let walls = side_walls(&body);
    assert_eq!(walls.len(), 6);

    let taper = angle.tan();
    let apothem = radius * (PI / 6.0).cos();
    let section = 1.5 * 3.0f64.sqrt() * radius * radius;
    let scale = |z: f64| (apothem - taper * z) / apothem;
    let bottom = section * scale(-height * 0.5).powi(2);
    let top = section * scale(height * 0.5).powi(2);

    let result =
        draft_faces(&body, &walls, neutral_at(0.0), PULL, angle, body.tolerance).expect("draft");

    assert_eq!(validate(&result.body), Ok(()));
    assert_close(
        volume(&result.body),
        frustum(bottom, top, height),
        1e-9,
        "hexagonal frustum volume",
    );
}

// -------------------------------------------------------------------------------------------------
// A cylindrical face becomes a cone
// -------------------------------------------------------------------------------------------------

#[test]
fn a_cylindrical_boss_drafts_to_a_conical_frustum() {
    let (radius, height) = (4.0, 10.0);
    let body = make_cylinder(radius, height);
    let wall = cylinder_face(&body);
    let face = face_of(&body, wall);
    assert_eq!(face.sense, Sense::Forward, "a boss's wall faces out");

    for angle in [0.2f64, -0.2f64] {
        let taper = angle.tan();
        let result = draft_faces(&body, &[wall], neutral_at(0.0), PULL, angle, body.tolerance)
            .expect("draft");
        assert_eq!(validate(&result.body), Ok(()));

        let (apex, axis, slope) = cone_of(&result.body, wall);
        assert_close(slope, -taper, 1e-12, "cone slope");
        assert_close(axis.dot(PULL), 1.0, 1e-12, "cone axis");

        // The taper crosses the cylinder's own radius on the neutral plane.
        let on_neutral = Point3::new(0.0, 0.0, 0.0);
        assert_close(
            slope * (on_neutral - apex).dot(axis),
            radius,
            1e-9,
            "radius on the neutral plane",
        );

        let bottom = radius - taper * (-height * 0.5);
        let top = radius - taper * (height * 0.5);
        let expected = PI * height / 3.0 * (bottom * bottom + bottom * top + top * top);
        assert_close(
            volume(&result.body),
            expected,
            1e-9,
            "conical frustum volume",
        );
    }
}

#[test]
fn a_cylindrical_bore_drafts_to_a_cone_that_narrows_the_material() {
    let (width, depth, height, radius) = (20.0, 20.0, 4.0, 2.0);
    let body = make_holed_plate(width, depth, height, radius);
    let wall = cylinder_face(&body);
    let face = face_of(&body, wall);
    assert_eq!(face.sense, Sense::Reversed, "a bore's wall faces the axis");

    for angle in [0.15f64, -0.15f64] {
        let taper = angle.tan();
        let result = draft_faces(&body, &[wall], neutral_at(0.0), PULL, angle, body.tolerance)
            .expect("draft");
        assert_eq!(validate(&result.body), Ok(()));

        let (apex, axis, slope) = cone_of(&result.body, wall);
        // Material outside the hole means the drafted normal turns the other way.
        assert_close(slope, taper, 1e-12, "cone slope");
        let on_neutral = Point3::new(0.0, 0.0, 0.0);
        assert_close(
            slope * (on_neutral - apex).dot(axis),
            radius,
            1e-9,
            "radius on the neutral plane",
        );

        let bottom = radius - taper * (-height * 0.5);
        let top = radius - taper * (height * 0.5);
        let removed = PI * height / 3.0 * (bottom * bottom + bottom * top + top * top);
        assert_close(
            volume(&result.body),
            width * depth * height - removed,
            1e-9,
            "plate less the drafted bore",
        );
    }
}

// -------------------------------------------------------------------------------------------------
// K0: the same request gives the same value twice
// -------------------------------------------------------------------------------------------------

#[test]
fn drafting_twice_gives_the_same_body_identities_and_mass() {
    let body = make_box(10.0, 10.0, 8.0);
    let walls = side_walls(&body);
    let run =
        || draft_faces(&body, &walls, neutral_at(0.0), PULL, 0.15, body.tolerance).expect("draft");
    let first = run();
    let second = run();

    assert_eq!(
        serde_json::to_string(&first.body).expect("body as JSON"),
        serde_json::to_string(&second.body).expect("body as JSON"),
        "two identical requests state the same body"
    );
    assert_eq!(first.body, second.body);
    assert_eq!(first.journal, second.journal);
    assert_eq!(
        volume(&first.body).to_bits(),
        volume(&second.body).to_bits(),
        "the same body weighs the same number"
    );
    let ids = |body: &Body| -> Vec<u64> {
        body.vertices
            .iter()
            .map(|vertex| vertex.id.value())
            .chain(body.edges.iter().map(|edge| edge.id.value()))
            .chain(
                body.shells
                    .iter()
                    .flat_map(|shell| &shell.faces)
                    .map(|face| face.id.value()),
            )
            .collect()
    };
    assert_eq!(ids(&first.body), ids(&second.body));
}

// -------------------------------------------------------------------------------------------------
// Refusals
// -------------------------------------------------------------------------------------------------

#[test]
fn an_angle_inside_the_angular_tolerance_is_refused() {
    let body = make_box(10.0, 10.0, 10.0);
    let wall = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));
    let tolerance = body.tolerance;
    for angle in [0.0, tolerance.angular * 0.5, -tolerance.angular] {
        assert!(
            is_degenerate(draft_faces(
                &body,
                &[wall],
                neutral_at(0.0),
                PULL,
                angle,
                tolerance
            )),
            "angle {angle} is no draft"
        );
    }
}

#[test]
fn a_right_angle_is_not_a_draft() {
    let body = make_box(10.0, 10.0, 10.0);
    let wall = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));
    for angle in [FRAC_PI_2, -FRAC_PI_2, FRAC_PI_2 - body.tolerance.angular] {
        assert!(
            is_degenerate(draft_faces(
                &body,
                &[wall],
                neutral_at(0.0),
                PULL,
                angle,
                body.tolerance
            )),
            "angle {angle} is a right angle"
        );
    }
}

#[test]
fn a_cap_that_faces_the_pull_direction_has_no_draft_to_take() {
    let body = make_box(10.0, 10.0, 10.0);
    let top = face_by_normal(&body, Vector3::new(0.0, 0.0, 1.0));
    let bottom = face_by_normal(&body, Vector3::new(0.0, 0.0, -1.0));
    for cap in [top, bottom] {
        assert!(
            is_degenerate(draft_faces(
                &body,
                &[cap],
                neutral_at(0.0),
                PULL,
                0.2,
                body.tolerance
            )),
            "cap {cap} is parallel to the pull direction"
        );
    }
}

#[test]
fn a_cylinder_whose_apex_would_cross_the_body_is_refused() {
    // Radius 5 and height 10: a draft steeper than 45 degrees puts the apex inside the body.
    let body = make_cylinder(5.0, 10.0);
    let wall = cylinder_face(&body);
    assert!(
        is_degenerate(draft_faces(
            &body,
            &[wall],
            neutral_at(0.0),
            PULL,
            50.0f64.to_radians(),
            body.tolerance
        )),
        "the apex is between the rims"
    );
}

#[test]
fn a_cylinder_axis_that_does_not_run_along_the_pull_direction_is_refused() {
    let body = make_cylinder(4.0, 10.0);
    let wall = cylinder_face(&body);
    assert!(
        is_unsupported(draft_faces(
            &body,
            &[wall],
            neutral_at(0.0),
            Vector3::new(1.0, 0.0, 0.0),
            0.2,
            body.tolerance
        )),
        "the axis and the pull direction are perpendicular"
    );
}

#[test]
fn an_empty_selection_or_an_unknown_face_is_refused() {
    let body = make_box(10.0, 10.0, 10.0);
    assert!(is_degenerate(draft_faces(
        &body,
        &[],
        neutral_at(0.0),
        PULL,
        0.2,
        body.tolerance
    )));
    assert!(is_degenerate(draft_faces(
        &body,
        &[EntityId::new(4242)],
        neutral_at(0.0),
        PULL,
        0.2,
        body.tolerance
    )));
}

#[test]
fn a_sheet_is_not_a_solid() {
    let mut body = make_box(10.0, 10.0, 10.0);
    let wall = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));
    body.kind = BodyKind::Sheet;
    assert!(is_unsupported(draft_faces(
        &body,
        &[wall],
        neutral_at(0.0),
        PULL,
        0.2,
        body.tolerance
    )));
}

#[test]
fn a_cone_face_cannot_be_drafted_again() {
    let body = make_cylinder(4.0, 10.0);
    let wall = cylinder_face(&body);
    let drafted = draft_faces(&body, &[wall], neutral_at(0.0), PULL, 0.2, body.tolerance)
        .expect("the first draft is a cone");
    assert!(is_unsupported(draft_faces(
        &drafted.body,
        &[wall],
        neutral_at(0.0),
        PULL,
        0.2,
        drafted.body.tolerance
    )));
}

#[test]
fn nonsense_inputs_are_refused_before_any_geometry_is_touched() {
    let body = make_box(10.0, 10.0, 10.0);
    let wall = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));
    let zero_pull = Vector3::new(0.0, 0.0, 0.0);
    assert!(is_degenerate(draft_faces(
        &body,
        &[wall],
        neutral_at(0.0),
        zero_pull,
        0.2,
        body.tolerance
    )));
    assert!(is_degenerate(draft_faces(
        &body,
        &[wall],
        neutral_at(0.0),
        PULL,
        f64::NAN,
        body.tolerance
    )));
    let bad_plane = Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 0.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
    };
    assert!(is_degenerate(draft_faces(
        &body,
        &[wall],
        bad_plane,
        PULL,
        0.2,
        body.tolerance
    )));
    let zero_tolerance = Tolerance {
        linear: 0.0,
        angular: 1e-9,
        resolution: 1e-4,
    };
    assert!(is_degenerate(draft_faces(
        &body,
        &[wall],
        neutral_at(0.0),
        PULL,
        0.2,
        zero_tolerance
    )));
}

fn find_shared_edge(body: &Body, face_a: EntityId, face_b: EntityId) -> EntityId {
    let edges_of = |fid: EntityId| -> std::collections::BTreeSet<EntityId> {
        body.shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| f.id == fid)
            .into_iter()
            .flat_map(|f| &f.loops)
            .flat_map(|l| &l.coedges)
            .map(|c| c.edge)
            .collect()
    };
    let ea = edges_of(face_a);
    let eb = edges_of(face_b);
    *ea.intersection(&eb)
        .next()
        .expect("shared edge between faces")
}

#[test]
fn draft_faces_evolves_collapsed_chamfer_face() {
    let bx = make_box(10.0, 10.0, 10.0);
    let top_init = face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right_init = face_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let edge = find_shared_edge(&bx, top_init, right_init);
    let chamfered = cadio_kernel::blend::chamfer_edges(&bx, &[edge], 1.0, Tolerance::default())
        .expect("chamfer edge")
        .body;
    assert_eq!(chamfered.face_count(), 7);

    // Draft the +X wall inward about z=0 with angle 0.25 rad: at z=10 it moves inward by
    // 10 * tan(0.25) ≈ 2.55 > 1.0, so the 1.0 chamfer face collapses and is evolved away.
    let wall = face_by_normal(&chamfered, Vector3::new(1.0, 0.0, 0.0));
    let drafted = draft_faces(
        &chamfered,
        &[wall],
        neutral_at(0.0),
        PULL,
        0.25,
        bx.tolerance,
    )
    .expect("draft evolves collapsed chamfer");
    assert_eq!(validate(&drafted.body), Ok(()));
    assert_eq!(drafted.body.face_count(), 6);
}

#[test]
fn draft_faces_preserves_tangent_fillets() {
    let bx = make_box(20.0, 20.0, 10.0);
    let top_init = face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right_init = face_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let edge = find_shared_edge(&bx, top_init, right_init);
    let filleted = cadio_kernel::blend::fillet_edges(&bx, &[edge], 2.0, Tolerance::default())
        .expect("fillet edge")
        .body;
    assert_eq!(validate(&filleted), Ok(()));

    let wall = face_by_normal(&filleted, Vector3::new(1.0, 0.0, 0.0));
    let res = draft_faces(
        &filleted,
        &[wall],
        neutral_at(0.0),
        PULL,
        0.12,
        bx.tolerance,
    )
    .expect("draft filleted wall");
    assert!(res.journal.is_empty(), "{:?}", res.journal);
    assert_eq!(validate(&res.body), Ok(()));
    let report = cadio_kernel::recognition::recognize_features(&res.body, Tolerance::default())
        .expect("recognize after draft");
    assert_eq!(report.fillets.len(), 1);
    assert!((report.fillets[0].radius - 2.0).abs() < 1e-4);
}
