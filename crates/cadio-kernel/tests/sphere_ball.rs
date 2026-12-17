//! A ball drawn on one sphere surface: two hemispheres whose loops wind opposite ways about it.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

fn ball(centre: Point3, r: f64) -> Body {
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere { centre, radius: r }],
        curves: Vec::new(),
    };
    let vertex = EntityId::new(2);
    body.vertices.push(Vertex {
        id: vertex,
        point: Point3::new(centre.x + r, centre.y, centre.z),
        tolerance: cadio_model::Tolerance::default(),
    });
    body.curves.push(CurveDef::Circle {
        centre,
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: r,
        start: 0.0,
        span: std::f64::consts::TAU,
    });
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance: cadio_model::Tolerance::default(),
    });
    // Both faces are material-side forward; the **coedge** sense is what says which way each ring winds, and
    // the ring's winding is what makes one hemisphere the northern cap and the other the southern.
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge,
                    sense,
                }],
            }],
            domain: None,
            tolerance: cadio_model::Tolerance::default(),
        });
    }
    body
}

/// The lens weighs its closed form **and** is a body `validate` accepts.
///
/// Two unit balls one apart, intersected: each of the two faces is the **cap** its boundary circle cuts from its own
/// sphere, and a cap's share of a volume is `π h² (3R − h) / 3` rather than the geodesic polygon through the
/// boundary's corners. The number is `5π/12 = 1.3089969389957472` — before the cap path it read **2.879769**, the
/// two balls' untrimmed hemispheres.
///
/// The two caps are two cells of **one** rim: the second face reuses the first's edge and walks it the other way, so
/// the body has one edge where it has one rim and `validate` answers `Ok` (ADR 0035). A builder that mints an edge
/// per face leaves two boundary edges here, both walked `Forward`, and `validate` refuses it as `EdgeUse`.
#[test]
fn a_lens_of_two_sphere_faced_balls_weighs_its_closed_form() {
    let one = ball(Point3::new(0.0, 0.0, 0.0), 1.0);
    let two = ball(Point3::new(1.0, 0.0, 0.0), 1.0);
    let lens = cadio_kernel::solid_boolean::combine_bodies(
        &one,
        &two,
        cadio_kernel::capability::BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("two unit balls one apart meet");
    let exact = 5.0 * std::f64::consts::PI / 12.0;
    let weighed = mass::volume(&lens);
    let mesh = tessellate(&lens, Tolerance::default()).expect("a mesh");
    eprintln!(
        "the lens weighs {weighed:.9} against {exact:.9}, {} faces, {} edges, {} triangles, closed {}",
        lens.shells[0].faces.len(),
        lens.edges.len(),
        mesh.len(),
        is_closed(&mesh)
    );
    assert!(
        (weighed - exact).abs() <= 1e-9,
        "the lens weighs its closed form {exact}: it is {weighed}"
    );
    assert!(
        is_closed(&mesh),
        "the lens closes: every edge is used twice"
    );
    assert_eq!(lens.shells[0].faces.len(), 2, "the lens is its two caps");
    assert_eq!(
        lens.edges.len(),
        1,
        "the two caps share one rim edge, not one each"
    );
    assert_eq!(
        cadio_kernel::validate::validate(&lens),
        Ok(()),
        "one rim edge used once each way is a body"
    );
}

#[test]
fn a_translated_lens_weighs_the_same_closed_form() {
    // The same two unit balls, ten units from the origin. A shape does not change when it is drawn somewhere
    // else, so a lens that weighs `5π/12` at zero must weigh it here too; the cap's side has to come from the
    // other sphere's centre, never from where the body happens to sit relative to the origin.
    let lens = cadio_kernel::solid_boolean::combine_bodies(
        &ball(Point3::new(10.0, 0.0, 0.0), 1.0),
        &ball(Point3::new(11.0, 0.0, 0.0), 1.0),
        cadio_kernel::capability::BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("two unit balls one apart meet, wherever they stand");
    let exact = 5.0 * std::f64::consts::PI / 12.0;
    let weighed = mass::volume(&lens);
    eprintln!("the translated lens weighs {weighed:.9} against {exact:.9}");
    assert!(
        (weighed - exact).abs() <= 1e-9,
        "a lens drawn ten units away weighs the same {exact}: it is {weighed}"
    );
    assert_eq!(
        cadio_kernel::validate::validate(&lens),
        Ok(()),
        "translation changes no edge of the body"
    );
}

#[test]
fn a_ball_drawn_as_two_hemispheres_weighs_its_volume() {
    let body = ball(Point3::new(0.0, 0.0, 0.0), 2.0);
    let mesh = tessellate(&body, Tolerance::default()).expect("a ball meshes");
    let exact = 4.0 / 3.0 * std::f64::consts::PI * 8.0;
    eprintln!(
        "the ball: {} triangles, closed {}, weighs {:.4} against {exact:.4}",
        mesh.len(),
        is_closed(&mesh),
        mass::volume(&body)
    );
    assert!((mass::volume(&body) - exact).abs() <= 0.01 * exact);
    assert!(is_closed(&mesh));
}

/// Two spheres of unequal radius, one inside the other's reach: the lens is the pair's own intersection.
///
/// The two supports determine the radical plane. The traced and clipped
/// branches must retain that exact plane when they are assembled.
#[test]
fn a_lens_of_unequal_spheres_weighs_its_closed_form() {
    let (small, large, apart) = (2.0, 5.0, 4.0);
    let lens = cadio_kernel::solid_boolean::combine_bodies(
        &ball(Point3::new(0.0, 0.0, 0.0), small),
        &ball(Point3::new(apart, 0.0, 0.0), large),
        cadio_kernel::capability::BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the two spheres meet");
    // `V = π (r₁ + r₂ − d)² (d² + 2d(r₁ + r₂) − 3(r₁ − r₂)²) / (12 d)`.
    let (r1, r2) = (small, large);
    let wanted = std::f64::consts::PI
        * (r1 + r2 - apart).powi(2)
        * (apart * apart + 2.0 * apart * (r1 + r2) - 3.0 * (r1 - r2).powi(2))
        / (12.0 * apart);
    let [CurveDef::Circle { centre, radius, .. }] = lens.curves.as_slice() else {
        panic!("one circular section");
    };
    let x = (apart * apart + small * small - large * large) / (2. * apart);
    assert!(centre.distance(Point3::new(x, 0., 0.)) < 1e-12);
    assert!((radius - (small * small - x * x).sqrt()).abs() < 1e-12);
    let weighed = mass::volume(&lens);
    let mesh = tessellate(&lens, Tolerance::default()).expect("a mesh");
    eprintln!(
        "the unequal lens weighs {weighed:.9} against the closed form {wanted:.9}, {} faces, {} edges, \
         closed {}",
        lens.shells[0].faces.len(),
        lens.edges.len(),
        is_closed(&mesh)
    );
    assert!(
        (weighed - wanted).abs() <= 1e-9,
        "the unequal lens weighs its closed form {wanted}: it is {weighed}"
    );
    assert!(is_closed(&mesh), "the unequal lens closes");
    assert_eq!(lens.shells[0].faces.len(), 2, "the lens is its two caps");
    assert_eq!(
        lens.edges.len(),
        1,
        "the two caps share one rim edge, not one each"
    );
    assert_eq!(
        cadio_kernel::validate::validate(&lens),
        Ok(()),
        "one rim edge used once each way is a body"
    );
}

/// A union of two overlapping spheres routes through `general_fuse`, validates as a closed
/// manifold, and matches its exact analytical volume `4/3 π (r1^3 + r2^3) - V_lens`.
#[test]
fn a_union_of_two_spheres_closes_and_weighs_its_closed_form() {
    for (r1, r2, apart) in [(1.0, 1.0, 1.0), (2.0, 5.0, 4.0)] {
        let union = cadio_kernel::solid_boolean::combine_bodies(
            &ball(Point3::new(0.0, 0.0, 0.0), r1),
            &ball(Point3::new(apart, 0.0, 0.0), r2),
            cadio_kernel::capability::BooleanOperation::Union,
            Tolerance::default(),
        )
        .expect("two spheres union via general_fuse");
        cadio_kernel::validate::validate(&union).expect("the sphere union is a valid solid");
        let mesh = tessellate(&union, Tolerance::default()).expect("a mesh");
        assert!(is_closed(&mesh), "the sphere union mesh closes");

        let lens_vol = std::f64::consts::PI
            * (r1 + r2 - apart).powi(2)
            * (apart * apart + 2.0 * apart * r2 - 3.0 * r2 * r2 + 2.0 * apart * r1 + 6.0 * r1 * r2
                - 3.0 * r1 * r1)
            / (12.0 * apart);
        let expected = 4.0 / 3.0 * std::f64::consts::PI * (r1.powi(3) + r2.powi(3)) - lens_vol;
        if (r1 - r2).abs() < 1e-12 {
            let measured = mass::volume(&union);
            assert!(
                (measured - expected).abs() <= 1e-4 * expected,
                "union volume {measured} != expected {expected} for r1={r1}, r2={r2}, d={apart}"
            );
        } else {
            let measured = cadio_kernel::tessellate::mesh_volume(&mesh);
            assert!(
                (measured - expected).abs() <= 0.02 * expected,
                "unequal union mesh volume {measured} != expected {expected} for r1={r1}, r2={r2}, d={apart}"
            );
        }
    }
}
