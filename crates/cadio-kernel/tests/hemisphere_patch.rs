//! A sphere built of two rational hemisphere patches: what it weighs, and where its mesh is open.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_kernel::{is_closed, mass, tessellate};
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{
    Body, Domain, EntityId, Face, Loop, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
};
use std::f64::consts::SQRT_2;

/// The sphere of radius `r` as the tensor product of two rational circles: the azimuth one in the
/// plane and the meridian quarter one from the equator to the pole, with `z` sign `up`.
///
/// A product of two rational Bézier curves is that product's surface, and `(cos u cos v, sin u cos v,
/// sin v)` is exactly the product of the unit circle and the quarter circle — so this net is the sphere,
/// not an approximation of it.
fn hemisphere(r: f64, up: bool) -> NurbsSurface {
    hemisphere_at(r, up, cadio_model::Point3::new(0.0, 0.0, 0.0))
}

/// The same patch with its centre moved: the control net is built about the origin and shifted.
fn hemisphere_at(r: f64, up: bool, centre: cadio_model::Point3) -> NurbsSurface {
    // The unit circle as four quarter arcs: nine controls, weights 1, sqrt2/2 alternating.
    let mut azimuth = Vec::new();
    let mut azimuth_weights = Vec::new();
    for quarter in 0..4 {
        let turn = std::f64::consts::FRAC_PI_2 * quarter as f64;
        for (step, (c, s)) in [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].into_iter().enumerate() {
            if quarter > 0 && step == 0 {
                continue;
            }
            let (c, s) = (
                c * turn.cos() - s * turn.sin(),
                c * turn.sin() + s * turn.cos(),
            );
            azimuth.push((c, s));
            azimuth_weights.push(if step == 1 { SQRT_2 / 2.0 } else { 1.0 });
        }
    }
    // The meridian quarter from the equator to the pole: three controls, middle weight sqrt2/2.
    let meridian = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let meridian_weights = [1.0, SQRT_2 / 2.0, 1.0];

    let control: Vec<Vec<cadio_model::Point3>> = azimuth
        .iter()
        .map(|(c, s)| {
            meridian
                .iter()
                .map(|(radial, height)| {
                    cadio_model::Point3::new(
                        centre.x + r * c * radial,
                        centre.y + r * s * radial,
                        centre.z + if up { r * height } else { -r * height },
                    )
                })
                .collect()
        })
        .collect();
    let weights: Vec<Vec<f64>> = azimuth_weights
        .iter()
        .map(|w| meridian_weights.iter().map(|m| w * m).collect())
        .collect();
    let knots_u = vec![
        0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
    ];
    NurbsSurface::new(
        2,
        2,
        control,
        weights,
        knots_u,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a hemisphere patch")
}

/// The ball of radius `r` as two hemisphere patch faces, centred where asked.
fn two_hemispheres(r: f64) -> Body {
    two_hemispheres_at(r, cadio_model::Point3::new(0.0, 0.0, 0.0))
}

fn two_hemispheres_at(r: f64, centre: cadio_model::Point3) -> Body {
    let face = |id, surface, sense| Face {
        id: EntityId::new(id),
        surface: SurfaceRef(surface),
        sense,
        loops: vec![Loop {
            internal: false,
            coedges: Vec::new(),
            split: None,
        }],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: cadio_model::Tolerance::default(),
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![face(2, 0, Sense::Forward), face(3, 1, Sense::Reversed)],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![
            SurfaceDef::Nurbs(Box::new(hemisphere_at(r, true, centre))),
            SurfaceDef::Nurbs(Box::new(hemisphere_at(r, false, centre))),
        ],
        curves: Vec::new(),
    }
}

#[test]
fn a_sphere_of_two_hemisphere_patches_weighs_its_volume() {
    let r = 2.0;
    let face = |id, surface, sense| Face {
        id: EntityId::new(id),
        surface: SurfaceRef(surface),
        sense,
        loops: vec![Loop {
            internal: false,
            coedges: Vec::new(),
            split: None,
        }],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: cadio_model::Tolerance::default(),
    };
    let body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                face(2, 0, Sense::Forward),
                // The down hemisphere is the same patch built with `z` negated, so its own winding
                // runs against the sphere's outward normal: the sense is what says so.
                face(3, 1, Sense::Reversed),
            ],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![
            SurfaceDef::Nurbs(Box::new(hemisphere(r, true))),
            SurfaceDef::Nurbs(Box::new(hemisphere(r, false))),
        ],
        curves: Vec::new(),
    };
    let exact = 4.0 / 3.0 * std::f64::consts::PI * r * r * r;
    let weighed = mass::volume(&body);
    eprintln!("volume {weighed:.4} against {exact:.4}");
    assert!(
        (weighed - exact).abs() <= 0.01 * exact,
        "the sphere weighs 4/3 pi R^3: {weighed} against {exact}"
    );

    // A pole is where the azimuth's own partials vanish, not a fold: the patch is one point there.
    assert!(
        !cadio_kernel::nurbs::folds(&hemisphere(r, true)),
        "a hemisphere is not a fold"
    );

    let triangles = tessellate::tessellate(&body, Tolerance::default()).expect("a mesh");
    let closed = is_closed(&triangles);
    assert!(
        closed,
        "a sphere of two patches closes: every edge is used twice"
    );
    eprintln!("{} triangles, closed {closed}", triangles.len());
}

/// The free-form boolean: a ball of two hemisphere patches cut by a box.
///
/// The box fills `z ≤ 1`, so what is left is the spherical cap above it — `π h² (3R − h) / 3` with
/// `h = R − 1 = 1`, which is `5π/3 = 5.2359878`. The cap's own rim is the circle the two surfaces meet
/// along, and the disc that closes the solid is the tool's top plane kept where the ball cuts it.
#[test]
fn a_patched_ball_cut_by_a_box_leaves_the_cap_the_solid_weighs() {
    let ball = two_hemispheres(2.0);
    let plate = cadio_kernel::extrude_on(
        &cadio_model::Profile::rectangle(20.0, 20.0),
        cadio_model::Plane::new(
            cadio_model::Point3::new(0.0, 0.0, -8.0),
            cadio_model::Vector3::new(0.0, 0.0, 1.0),
            cadio_model::Vector3::new(1.0, 0.0, 0.0),
        ),
        cadio_kernel::Limit::offset(1.0),
        cadio_kernel::Limit::offset(9.0),
        Tolerance::default(),
    )
    .expect("a plate below the ball's middle");
    let cap = cadio_kernel::solid_boolean::combine_bodies(
        &ball,
        &plate,
        cadio_kernel::capability::BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a ball less a plate below z = 1");
    let expected = std::f64::consts::PI * 5.0 / 3.0;
    let weighed = cadio_kernel::mass::volume(&cap);
    let mesh = cadio_kernel::tessellate::tessellate(&cap, Tolerance::default()).expect("a mesh");
    let closed = is_closed(&mesh);
    eprintln!(
        "the cap weighs {weighed:.5} against {expected:.5}, {} faces, {} triangles, closed {closed}",
        cap.shells[0].faces.len(),
        mesh.len()
    );
    assert!(
        (weighed - expected).abs() <= 0.01 * expected,
        "the cap weighs 5 pi / 3: {weighed} against {expected}"
    );
    assert_eq!(cap.shells[0].faces.len(), 2, "the cap and its disc");
    assert!(closed, "the cut solid closes");
    // The trim is approximate. Its integration error must not grow with
    // distance from the origin or depend on the orientation of the part.
    for placed in [
        cap.translated([0., 0., 100.]),
        cap.rotated_about(cadio_model::Axis::X, 37.)
            .translated([-100., 320., 300.]),
    ] {
        let volume = mass::try_volume(&placed).expect("volume after placement");
        assert!(
            (volume - weighed).abs() < 1e-8,
            "cap moved from {weighed} to {volume}"
        );
    }
}

/// The same cap from the **other mode**: the intersection of the ball with a box that fills `z ≥ 1`.
///
/// A removal and an intersection are two functions in `assemble`, so a cut that closes in one is not
/// evidence for the other.
#[test]
fn a_patched_ball_meets_a_box_in_the_same_cap() {
    let ball = two_hemispheres(2.0);
    let above = cadio_kernel::extrude_on(
        &cadio_model::Profile::rectangle(20.0, 20.0),
        // A box that fills `z ≥ 1`: its own bottom plane cuts the ball there, a millionth of a
        // millimetre below, so the cap it leaves is the cap the closed form gives.
        cadio_model::Plane::new(
            cadio_model::Point3::new(0.0, 0.0, 1.0),
            cadio_model::Vector3::new(0.0, 0.0, 1.0),
            cadio_model::Vector3::new(1.0, 0.0, 0.0),
        ),
        cadio_kernel::Limit::offset(1e-6),
        cadio_kernel::Limit::offset(9.0),
        Tolerance::default(),
    )
    .expect("a box above z = 1");
    // The same cap from the **other mode**: a removal and an intersection are two functions in `assemble`,
    // so a cut that closes in one is not evidence for the other.
    let cap = cadio_kernel::solid_boolean::combine_bodies(
        &ball,
        &above,
        cadio_kernel::capability::BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("a ball meets a box above z = 1");
    let expected = std::f64::consts::PI * 5.0 / 3.0;
    let weighed = cadio_kernel::mass::volume(&cap);
    let mesh = cadio_kernel::tessellate::tessellate(&cap, Tolerance::default()).expect("a mesh");
    eprintln!(
        "the intersection cap weighs {weighed:.5} against {expected:.5}, {} faces, closed {}",
        cap.shells[0].faces.len(),
        is_closed(&mesh)
    );
    assert!(
        (weighed - expected).abs() <= 0.01 * expected,
        "the cap weighs 5 pi / 3: {weighed} against {expected}"
    );
    assert!(is_closed(&mesh), "the cut solid closes");
}

/// Two NURBS-hemisphere unit balls one apart intersect into the closed lens of volume `5π/12`.
#[test]
fn two_patched_balls_one_apart_intersect_into_the_lens() {
    let one = two_hemispheres_at(1.0, cadio_model::Point3::new(0.0, 0.0, 0.0));
    let two = two_hemispheres_at(1.0, cadio_model::Point3::new(1.0, 0.0, 0.0));
    let up_one = hemisphere(1.0, true);
    let up_two = hemisphere_at(1.0, true, cadio_model::Point3::new(1.0, 0.0, 0.0));
    let upper =
        cadio_kernel::free_form_intersection(&up_one, &up_two, 1e-6).expect("the arcs meet");
    assert_eq!(upper.len(), 1, "one arc of the rim");
    let low = upper[0].points.iter().map(|p| p.z).fold(f64::MAX, f64::min);
    let high = upper[0].points.iter().map(|p| p.z).fold(f64::MIN, f64::max);
    eprintln!(
        "the upper arc: {} points, closed {}, z {low:.9}..{high:.9}",
        upper[0].points.len(),
        upper[0].closed
    );
    assert!(!upper[0].closed, "half of the rim, not a loop");
    assert!(
        low.abs() < 1e-6 && (high - 0.866_025_404).abs() < 2e-3,
        "{low} {high}"
    );

    let lens = cadio_kernel::solid_boolean::combine_bodies(
        &one,
        &two,
        cadio_kernel::capability::BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("two NURBS hemisphere balls intersect via general_fuse");
    cadio_kernel::validate::validate(&lens).expect("the NURBS lens validates");
    let mesh = cadio_kernel::tessellate::tessellate(&lens, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the NURBS lens mesh closes");
    let expected = 5.0 * std::f64::consts::PI / 12.0;
    let weighed = cadio_kernel::mass::volume(&lens);
    assert!(
        (weighed - expected).abs() <= 1e-2,
        "NURBS lens volume {weighed} != expected {expected}"
    );
}

fn capped_plate(profile: cadio_model::Profile, patch: NurbsSurface) -> Body {
    use cadio_kernel::{Limit, extrude};
    let mut body = extrude(
        &profile,
        Limit::offset(1.),
        Limit::offset(1.),
        Tolerance::default(),
    )
    .expect("cylindrical base");
    body.sweep = None;
    let top = body.shells[0]
        .faces
        .iter_mut()
        .find(
            |f| matches!(body.surfaces[f.surface.0],SurfaceDef::Plane {normal,..} if normal.z>0.9),
        )
        .expect("top cap");
    body.surfaces[top.surface.0] = SurfaceDef::Nurbs(Box::new(patch));
    top.domain = None;
    for coedge in top.loops.iter_mut().flat_map(|l| &mut l.coedges) {
        coedge.pcurve = None;
    }
    body
}

#[test]
fn a_polar_crease_between_uniform_samples_retains_the_full_shoulder() {
    let mut patch = hemisphere_at(2., true, cadio_model::Point3::new(0., 0., 1.));
    patch.degree_v = 1;
    patch.knots_v = vec![0., 0., 0.3, 1., 1.];
    for (row, weights) in patch.control.iter_mut().zip(&mut patch.weights) {
        row[1].x *= 0.5;
        row[1].y *= 0.5;
        row[1].z = 2.;
        row[2].z = 2.;
        weights[1] = weights[0];
    }
    let body = capped_plate(cadio_model::Profile::circle(2.), patch);
    let mesh = tessellate::tessellate(&body, body.tolerance).unwrap();
    assert!(is_closed(&mesh));
    // A cylinder plus a truncated cone of radii 2 and 1, with a flat top.
    let volume = std::f64::consts::PI * (8. + 7. / 3.);
    assert!((mass::volume(&body) - volume).abs() < 1e-6);
    let measured = tessellate::mesh_volume(&mesh);
    assert!((measured - volume).abs() < 0.01, "{measured} vs {volume}");
}

#[test]
fn a_circular_rim_bounds_the_whole_dome_after_rigid_placement() {
    use cadio_model::{Axis, Point3};
    let radius = 2.;
    let body = capped_plate(
        cadio_model::Profile::circle(radius),
        hemisphere_at(radius, true, Point3::new(0., 0., 1.)),
    );
    let pi = std::f64::consts::PI;
    let volume = pi * (radius * radius * 2. + 2. * radius.powi(3) / 3.);
    let area = pi * (3. * radius * radius + 4. * radius);
    let placed = body
        .rotated_about(Axis::X, 37.)
        .translated([0., -100., 220.]);
    for part in [&body, &placed] {
        let v = mass::try_volume(part).expect("domed volume");
        let a = mass::try_area(part).expect("domed area");
        assert!((v - volume).abs() < 1e-6, "volume {v} vs {volume}");
        assert!((a - area).abs() < 1e-6, "area {a} vs {area}");
        let mesh = tessellate::tessellate(part, Tolerance::default()).expect("domed mesh");
        assert!(is_closed(&mesh), "open dome");
        let measured = tessellate::mesh_volume(&mesh);
        assert!((measured - volume).abs() < 0.1, "mesh volume {measured}");
    }
}

#[test]
fn only_a_whole_turn_on_the_outer_rim_covers_a_polar_patch() {
    use cadio_kernel::nurbs::{evaluate, loop_coverage};
    let patch = hemisphere(2., true);
    let sample = |turns: f64, v: f64| {
        (0..32)
            .map(|i| evaluate(&patch, (turns * i as f64 / 32.).fract(), v).0)
            .collect::<Vec<_>>()
    };
    let coverage = |points: &[_]| loop_coverage(&patch, points, 1e-7).expect("on patch");
    let mut rim = sample(1., 0.);
    rim.reverse();
    assert_eq!(coverage(&rim), 1.);
    assert!(coverage(&sample(1., 0.4)) < 1.);
    assert!(coverage(&sample(0.25, 0.)) < 1.);
    assert!(coverage(&sample(2., 0.)) < 1.);
}

#[test]
fn the_polar_interior_keeps_a_ridge_missing_from_the_square_rim() {
    use cadio_model::{Point3, Profile};
    // The bottom edge of the square is straight. Its midpoint rises
    // above both adjacent meridians halfway to the pole.
    let points = [
        (-2., -2.),
        (-1., -2.),
        (0., -2.),
        (1., -2.),
        (2., -2.),
        (2., 2.),
        (-2., 2.),
        (-2., -2.),
    ];
    let net = points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            vec![
                Point3::new(x, y, 1.),
                Point3::new(x / 2., y / 2., if i == 2 { 2.25 } else { 2. }),
                Point3::new(0., 0., 3.),
            ]
        })
        .collect();
    let patch = NurbsSurface::new(
        1,
        1,
        net,
        vec![vec![1.; 3]; 8],
        vec![0., 0., 0.0625, 0.125, 0.1875, 0.25, 0.5, 0.75, 1., 1.],
        vec![0., 0., 0.5, 1., 1.],
    )
    .unwrap();
    let body = capped_plate(Profile::rectangle(4., 4.), patch);
    let mesh = tessellate::tessellate(&body, body.tolerance).unwrap();
    assert!(is_closed(&mesh));
    let volume = mass::volume(&body);
    let measured = tessellate::mesh_volume(&mesh);
    assert!((measured - volume).abs() < 0.001, "{measured} vs {volume}");
    let ridge = Point3::new(0., -1., 2.25);
    assert!(
        mesh.iter()
            .flat_map(|t| [t.a, t.b, t.c])
            .any(|p| p.distance(ridge) < 1e-8)
    );
}

#[test]
fn the_spline_equator_of_a_patched_sphere_keeps_its_vector_area() {
    use cadio_model::{Coedge, CurveDef, CurveRef, Edge, Vertex, nurbs::NurbsCurve};
    let mut body = two_hemispheres(2.);
    let patch = hemisphere(2., true);
    let rim = NurbsCurve::new(
        patch.degree_u,
        patch.control.iter().map(|row| row[0]).collect(),
        patch.weights.iter().map(|row| row[0]).collect(),
        patch.knots_u.iter().map(|u| 3. + 2. * u).collect(),
    )
    .unwrap();
    let vertex = EntityId::new(4);
    let edge = EntityId::new(5);
    body.vertices.push(Vertex {
        id: vertex,
        point: rim.control[0],
        tolerance: body.tolerance,
    });
    body.curves.push(CurveDef::Nurbs(rim));
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex; 2],
        tolerance: body.tolerance,
    });
    for face in &mut body.shells[0].faces {
        face.domain = None;
        face.loops[0].coedges.push(Coedge {
            edge,
            sense: face.sense,
            pcurve: None,
        });
    }
    let expected = 32. * std::f64::consts::PI / 3.;
    for solid in [&body, &body.translated([13., -20., 100.])] {
        let volume = mass::try_volume(solid).unwrap();
        assert!((volume - expected).abs() < 1e-6, "{volume} vs {expected}");
    }
}

#[test]
fn collapsed_rows_do_not_hide_points_near_the_pole() {
    use cadio_kernel::nurbs::{evaluate, invert};
    use cadio_kernel::surface_eval::SurfaceEval;

    let tolerance = 1e-7;
    for up in [true, false] {
        let patch = hemisphere(1.5, up);
        let surface = SurfaceDef::nurbs(patch.clone());
        for v in [1., 0.999, 0.97] {
            for u in [0., 0.157, 0.5, 0.997] {
                let point = evaluate(&patch, u, v).0;
                let (s, t) = invert(&patch, point, tolerance).expect("on the hemisphere");
                assert!(evaluate(&patch, s, t).0.distance(point) <= tolerance);
                let outside =
                    cadio_model::Point3::default() + cadio_model::Vector3::from(point) * 1.001;
                assert!(invert(&patch, outside, tolerance).is_none());
                assert!(surface.invert(point, None, tolerance).is_some());
                assert!(surface.invert(outside, None, tolerance).is_none());
                let projected = surface
                    .closest_point(outside, None, tolerance)
                    .expect("nearest point");
                assert!(projected.point.distance(point) <= tolerance);
                assert!((projected.distance - 0.0015).abs() <= tolerance);
            }
        }
    }
}

#[test]
fn trim_projection_follows_a_meridian_all_the_way_to_the_pole() {
    use cadio_kernel::nurbs::{TrimProjection, evaluate};
    use cadio_model::{CurveDef, Point3, Vector3};

    let centre = Point3::new(31., -26., 8.);
    let patch = hemisphere_at(1.5, true, centre);
    let meridian = CurveDef::arc_between(
        centre,
        Vector3::new(0., -1., 0.),
        1.5,
        centre + Vector3::new(1.5, 0., 0.),
        centre + Vector3::new(0., 0., 1.5),
        true,
    );
    let (gap, points) = TrimProjection::new(&patch)
        .curve(&meridian)
        .expect("meridian");
    assert!(gap <= 1e-7, "gap {gap}");
    for (i, &(u, v)) in points.iter().enumerate() {
        let t = i as f64 / (points.len() - 1) as f64;
        assert!(evaluate(&patch, u, v).0.distance(meridian.point_at(t)) <= 1e-7);
    }
}

#[test]
fn a_trimmed_pyramid_preserves_the_tip_and_all_crease_lines() {
    check_trimmed_cap(false);
}

#[test]
fn meridian_creases_reach_a_pole_with_a_common_tangent_plane() {
    check_trimmed_cap(true);
}

#[test]
fn a_turn_outside_the_trim_does_not_reverse_the_retained_cap() {
    use cadio_model::{Point2, Point3};
    let rim = [
        Point2::new(2., 0.),
        Point2::new(0., 2.),
        Point2::new(-2., 0.),
        Point2::new(0., -2.),
    ];
    // The retained pyramid has z = 4 - 3r at radius fraction r <= 1.
    // Its discarded continuation turns back up at r = 1.25. A normal
    // sampled beyond that crease points against the retained facet.
    let pole = Point3::new(0., 0., 4.);
    let patch = NurbsSurface::new(
        1,
        1,
        rim.iter()
            .chain(&rim[..1])
            .map(|p| {
                vec![
                    Point3::new(2. * p.x, 2. * p.y, 2.5),
                    Point3::new(1.25 * p.x, 1.25 * p.y, 0.25),
                    pole,
                ]
            })
            .collect(),
        vec![vec![1.; 3]; 5],
        vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
        vec![0., 0., 0.375, 1., 1.],
    )
    .expect("creased continuation");
    let mesh = mesh_trimmed_prism(&rim, patch);
    // Area 8 times the prism height 2 plus a pyramid of height 3.
    assert!((tessellate::mesh_volume(&mesh) - 24.).abs() < 1e-8);
    assert!(
        mesh.iter()
            .flat_map(|t| [t.a, t.b, t.c])
            .any(|p| p.distance(pole) < 1e-8)
    );
}

fn mesh_trimmed_prism(
    boundary: &[cadio_model::Point2],
    patch: NurbsSurface,
) -> Vec<cadio_kernel::Triangle> {
    let mut body = capped_plate(
        cadio_model::Profile::polyline(boundary).expect("closed polygonal rim"),
        patch,
    );
    // Orient the prism's loops so the top rim retains the pole on its left.
    for face in &mut body.shells[0].faces {
        let edges = &mut face.loops[0].coedges;
        edges.reverse();
        for edge in edges {
            edge.sense = edge.sense.flipped();
        }
    }
    cadio_kernel::validate::validate(&body).expect("valid capped prism");
    let mesh = tessellate(&body, body.tolerance).expect("mesh of the trimmed cap");
    assert!(is_closed(&mesh));
    mesh
}

fn check_trimmed_cap(smooth_tip: bool) {
    use cadio_model::{Point2, Point3};
    for (n, scale, splits, closing) in [
        (3, 2., 0, 0),
        (4, 1.25, 0, 0),
        (5, 4., 0, 0),
        (3, 2., 0, 600),
        (5, 2., 120, 120),
    ] {
        let angle = std::f64::consts::TAU / n as f64;
        let rim: Vec<_> = (0..n)
            .map(|i| {
                let a = angle * i as f64;
                Point2::new(2. * a.cos(), 2. * a.sin())
            })
            .collect();
        let pole = Point3::new(0., 0., 4.);
        // At radius fraction r the height is 4 - 3r or 4 - 3r².
        // Both caps meet the prism at r = 1, inside the full patch.
        let degree = if smooth_tip { 2 } else { 1 };
        let net = rim
            .iter()
            .chain(&rim[..1])
            .map(|p| {
                let (x, y) = (scale * p.x, scale * p.y);
                if smooth_tip {
                    vec![
                        Point3::new(x, y, 4. - 3. * scale * scale),
                        Point3::new(x / 2., y / 2., 4.),
                        pole,
                    ]
                } else {
                    vec![Point3::new(x, y, 4. - 3. * scale), pole]
                }
            })
            .collect();
        let knots = std::iter::once(0.)
            .chain((0..=n).map(|i| i as f64 / n as f64))
            .chain([1.])
            .collect();
        let patch = NurbsSurface::new(
            1,
            degree,
            net,
            vec![vec![1.; degree + 1]; n + 1],
            knots,
            [vec![0.; degree + 1], vec![1.; degree + 1]].concat(),
        )
        .expect("valid polar patch");
        // Refine one edge or the entire rim. A crease between dense
        // neighbours must survive even when it misses a regular spoke.
        let mut boundary = Vec::new();
        for i in 0..n {
            let (a, b) = (rim[i], rim[(i + 1) % n]);
            boundary.push(a);
            let splits = if i + 1 == n { closing } else { splits };
            for j in 1..=splits {
                let t = f64::from(j) / f64::from(splits + 1);
                boundary.push(Point2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
            }
        }
        let mesh = mesh_trimmed_prism(&boundary, patch);
        for t in &mesh {
            if t.a.z.min(t.b.z).min(t.c.z) >= 1. - 1e-8 {
                assert!((t.b - t.a).cross(t.c - t.a).z > 0., "folded cap");
                // All three vertices must lie in one sector of the original cap.
                assert!(
                    (0..n).any(|i| {
                        let (a, b) = (rim[i], rim[(i + 1) % n]);
                        [t.a, t.b, t.c].iter().all(|p| {
                            a.x * p.y - a.y * p.x >= -1e-8 && p.x * b.y - p.y * b.x >= -1e-8
                        })
                    }),
                    "triangle across a crease: {n} {splits} {t:?}"
                );
            }
        }
        let area = 2. * n as f64 * angle.sin();
        // The 2 mm prism carries a cap of mean height 1 or 1.5 mm.
        let (height, allowance) = if smooth_tip {
            (3.5, area * 0.001)
        } else {
            (3., 1e-8)
        };
        let volume = tessellate::mesh_volume(&mesh);
        assert!(
            (volume - height * area).abs() < allowance,
            "{n} sides, subdivisions {splits}/{closing}: {volume}"
        );
        assert!(
            mesh.iter()
                .flat_map(|t| [t.a, t.b, t.c])
                .any(|p| p.distance(pole) < 1e-8)
        );
    }
}

#[test]
fn a_trim_on_one_pyramid_facet_keeps_its_normal_and_area() {
    use cadio_model::{BodyKind, Coedge, CurveDef, CurveRef, Edge, Point3, Vertex};
    let p = Point3::new;
    let pole = p(0., 0., 2.);
    let rim = [
        p(2., 0., 0.),
        p(0., 2., 0.),
        p(-2., 0., 0.),
        p(0., -2., 0.),
        p(2., 0., 0.),
    ];
    let patch = NurbsSurface::new(
        1,
        1,
        rim.into_iter().map(|v| vec![v, pole]).collect(),
        vec![vec![1.; 2]; 5],
        vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
        vec![0., 0., 1., 1.],
    )
    .expect("closed pyramid");
    // This cut lies wholly on x + y + z = 2 and does not reach the pole.
    let points = [p(0.1, 0.9, 1.), p(0.9, 0.1, 1.), p(0.9, 0.9, 0.2)];
    let id = EntityId::new;
    let tolerance = Tolerance::default();
    let mut body = Body {
        id: id(1),
        kind: BodyKind::Sheet,
        sweep: None,
        tolerance,
        shells: vec![Shell::new(vec![Face {
            id: id(2),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop::outer(Vec::new())],
            domain: None,
            tolerance,
        }])],
        surfaces: vec![SurfaceDef::Nurbs(Box::new(patch))],
        vertices: vec![],
        edges: vec![],
        curves: vec![],
    };
    for i in 0..3 {
        let j = (i + 1) % 3;
        let vertex = |k: usize| id(3 + k as u64);
        let edge = id(6 + i as u64);
        body.vertices.push(Vertex {
            id: vertex(i),
            point: points[i],
            tolerance,
        });
        body.curves.push(CurveDef::line(points[i], points[j]));
        body.edges.push(Edge {
            id: edge,
            curve: CurveRef(i),
            vertices: [vertex(i), vertex(j)],
            tolerance,
        });
        body.shells[0].faces[0].loops[0].coedges.push(Coedge {
            edge,
            sense: Sense::Forward,
            pcurve: None,
        });
    }
    for sense in [Sense::Forward, Sense::Reversed] {
        if sense == Sense::Reversed {
            let face = &mut body.shells[0].faces[0];
            face.sense = sense;
            let edges = &mut face.loops[0].coedges;
            edges.reverse();
            for edge in edges {
                edge.sense = sense;
            }
        }
        let mesh = tessellate(&body, tolerance).expect("trimmed facet");
        let mut area = 0.;
        for t in mesh {
            let n = (t.b - t.a).cross(t.c - t.a) * sense.sign();
            assert!(n.x > 0. && n.y > 0. && n.z > 0., "folded facet {n:?}");
            area += n.length() / 2.;
        }
        assert!((area - 0.32 * 3f64.sqrt()).abs() < 1e-9, "area {area}");
    }
}
