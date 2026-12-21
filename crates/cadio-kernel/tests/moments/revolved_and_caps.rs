use super::*;

#[test]
fn a_solid_cone_frustum_answers_the_closed_form_of_its_profile() {
    // A disc of radius 3 at the floor, a disc of radius 1 six above, and one conical wall between them:
    // a solid frustum, whose profile reaches the axis at both ends.
    use std::f64::consts::PI;
    let (bottom, top, height) = (3.0, 1.0, 6.0);
    let body = revolved_solid(&[(0.0, 0.0), (bottom, 0.0), (top, height), (0.0, height)]);
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cone { .. })),
        "the slanted segment is a cone"
    );

    // The standard frustum: volume, balance and inertia about its own centroid.
    let volume = PI * height * (bottom * bottom + bottom * top + top * top) / 3.0;
    let middle = height * (bottom * bottom + 2.0 * bottom * top + 3.0 * top * top)
        / (4.0 * (bottom * bottom + bottom * top + top * top));
    let fourth = {
        let (a, b) = (bottom, top);
        a * a * a * a + a * a * a * b + a * a * b * b + a * b * b * b + b * b * b * b
    };
    let axial = PI * fourth * height / 10.0;
    let across = PI * fourth * height / 20.0
        + PI * height.powi(3) * (bottom * bottom + 3.0 * bottom * top + 6.0 * top * top) / 30.0
        - PI * height.powi(3) * (bottom * bottom + 2.0 * bottom * top + 3.0 * top * top).powi(2)
            / (48.0 * (bottom * bottom + bottom * top + top * top));

    assert_relative(mass::volume(&body), volume, "the frustum's volume");
    let centroid = mass::centroid(&body).expect("a frustum has a centroid");
    assert!(
        (centroid.z - middle).abs() <= 1e-9 * height,
        "the frustum balances at {middle}: {centroid:?}"
    );
    let inertia = mass::inertia(&body).expect("a frustum has an inertia");
    assert_relative(inertia[2][2], axial, "about the axis");
    assert_relative(inertia[0][0], across, "about x");
    assert_relative(inertia[1][1], across, "about y");
}

#[test]
fn a_pointed_cone_answers_the_closed_form_of_its_profile() {
    // Radius 2 and 9 tall, closed by a disc at the floor and meeting the axis at its apex.
    use std::f64::consts::PI;
    let (radius, height) = (2.0, 9.0);
    let body = revolved_solid(&[(0.0, 0.0), (radius, 0.0), (0.0, height)]);
    let volume = PI * radius * radius * height / 3.0;
    let centroid = mass::centroid(&body).expect("a cone has a centroid");
    assert!(
        (centroid.z - height / 4.0).abs() <= 1e-9 * height,
        "a cone balances a quarter of the way up: {centroid:?}"
    );
    let inertia = mass::inertia(&body).expect("a cone has an inertia");
    assert_relative(
        inertia[2][2],
        3.0 / 10.0 * volume * radius * radius,
        "about the axis",
    );
    assert_relative(
        inertia[0][0],
        3.0 / 20.0 * volume * radius * radius + 3.0 / 80.0 * volume * height * height,
        "about x",
    );
    assert_relative(
        inertia[1][1],
        3.0 / 20.0 * volume * radius * radius + 3.0 / 80.0 * volume * height * height,
        "about y",
    );
}

#[test]
fn a_tall_cap_answers_its_closed_form_rather_than_being_refused() {
    // A radius-4 ball cut by the plane z = -2: a cap 6 high, one and a half times its own radius.
    use std::f64::consts::{FRAC_PI_6, PI};
    let (radius, plane) = (4.0, -2.0);
    let height = radius - plane;
    assert!(height > radius, "this cap is taller than it is wide");
    let body = dome(radius, plane);

    let volume = PI * height * height * (3.0 * radius - height) / 3.0;
    let first = PI * height * height * (radius - height / 2.0).powi(2);
    let second = PI
        * height
        * height
        * (radius * radius * radius - 5.0 / 3.0 * radius * radius * height
            + radius * height * height
            - height * height * height / 5.0);
    let axial = PI
        * height
        * height
        * height
        * (2.0 * radius * radius / 3.0 - radius * height / 2.0 + height * height / 10.0);
    let middle = first / volume;

    let centroid = mass::centroid(&body).expect("a cap has a centroid");
    assert!(
        (centroid.z - middle).abs() <= 1e-9 * radius,
        "a cap balances at {middle}: {centroid:?}"
    );
    let inertia = mass::inertia(&body).expect("a cap has an inertia");
    let across = axial / 2.0 + second - volume * middle * middle;
    assert_relative(inertia[2][2], axial, "about the symmetry axis");
    assert_relative(inertia[0][0], across, "about x");
    assert_relative(inertia[1][1], across, "about y");
    assert_relative(mass::volume(&body), volume, "the cap's volume");
    let _ = FRAC_PI_6;
}

#[test]
fn an_unequal_lens_answers_the_standard_lens_volume() {
    // Radii 5 and 3 with centres 6 apart: neither cap is a hemisphere and one centre stands inside the
    // other ball, which is exactly the shape the small-radius branch used to refuse.
    use std::f64::consts::PI;
    let (radius, other, apart) = (5.0, 3.0, 6.0);
    let first_centre = -apart / 2.0;
    let lens = spheres_body(
        (Point3::new(0.0, 0.0, -apart / 2.0), radius),
        (Point3::new(0.0, 0.0, apart / 2.0), other),
        true,
    )
    .expect("a lens");

    // The standard lens volume of two spheres: π (R + r − d)² (d² + 2d(R + r) − 3(R − r)²) / (12 d).
    let reach = radius + other - apart;
    let volume = PI
        * reach
        * reach
        * (apart * apart + 2.0 * apart * (radius + other) - 3.0 * (radius - other).powi(2))
        / (12.0 * apart);
    assert_relative(mass::volume(&lens), volume, "the lens's volume");

    let centroid = mass::centroid(&lens).expect("a lens has a centroid");
    assert!(
        centroid.x.abs() < 1e-12 && centroid.y.abs() < 1e-12,
        "{centroid:?}"
    );
    // The larger sphere holds most of the material, so the balance point stands between its centre and
    // the plane the two spheres meet in.
    let rim = first_centre + (apart * apart + radius * radius - other * other) / (2.0 * apart);
    assert!(
        centroid.z > first_centre && centroid.z < rim,
        "the lens balances between its larger centre at {first_centre} and the rim plane at {rim}: {centroid:?}"
    );
    let inertia = mass::inertia(&lens).expect("a lens has an inertia");
    assert!(
        inertia[2][2] > inertia[0][0] && inertia[0][0] > 0.0,
        "a lens is wider than it is thick: {:?}",
        inertia
    );
    assert_eq!(
        mass::moments(&lens).expect("moments"),
        mass::moments(&lens).expect("moments"),
        "the same lens answers the same numbers"
    );
}

#[test]
fn complementary_latitude_domains_retain_opposite_poles_on_the_same_rim() {
    let first = (Point3::new(0., 0., -3.), 5.);
    let second = (Point3::new(0., 0., 3.), 5.);
    for (intersection, bounds) in [
        (true, [(0., 2.), (-2., 0.)]),
        (false, [(-8., 0.), (0., 8.)]),
    ] {
        let body = spheres_body(first, second, intersection).expect("caps");
        for (face, (low, high)) in body.shells[0].faces.iter().zip(bounds) {
            let [min, max] = mass::face_bbox(&body, face);
            assert!(
                (min[2] - low).abs() < 1e-12 && (max[2] - high).abs() < 1e-12,
                "{min:?} {max:?}"
            );
            for v in [-1.4, 1.4] {
                assert_eq!(
                    cadio_kernel::classify::point_in_face_uv(&body, face, (0., v), body.tolerance),
                    (v > 0.) == (high > 0.)
                );
            }
        }
    }
}

#[test]
fn a_two_sphere_union_is_not_answered_as_its_lens() {
    // The same two spheres and the same rim, with the material inside *either* instead of inside both.
    // Nothing but the piece each face states tells the two apart, so the lens's moments must not be
    // returned for the union.
    let first = (Point3::new(0.0, 0.0, -3.0), 5.0);
    let second = (Point3::new(0.0, 0.0, 3.0), 5.0);
    let lens = spheres_body(first, second, true).expect("a lens");
    let union = spheres_body(first, second, false).expect("a union");
    let outer = mass::moments(&union).expect("union moments");
    let inner = mass::moments(&lens).expect("lens moments");
    assert_ne!(outer, inner);
    // Both centres of mass are at the origin. Adding the two tensors
    // counts each whole ball once, including the translated axes.
    let ball = 4. * std::f64::consts::PI * 125. / 3.;
    for (i, offset_squared) in [9., 9., 0.].into_iter().enumerate() {
        assert_relative(
            outer.inertia[i][i] + inner.inertia[i][i],
            2. * ball * (2. * 25. / 5. + offset_squared),
            "sum of the sphere inertias",
        );
    }
}

#[test]
fn a_hollow_sphere_with_reversed_inner_cavity_answers_exact_mass_and_mesh() {
    use cadio_kernel::shell::shell;
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
    use cadio_model::commands::ShellParams;

    let centre = Point3::new(1.5, -2.0, 0.5);
    let (outer_r, wall) = (10.0, 2.0);
    let inner_r = outer_r - wall;
    let solid = ball(centre, outer_r);
    let hollow = shell(
        &solid,
        &ShellParams::new("hollow", wall, Some("none".to_owned())),
        Tolerance::default(),
    )
    .expect("hollow sphere");

    let expected_vol = 4.0 / 3.0 * std::f64::consts::PI * (outer_r.powi(3) - inner_r.powi(3));
    assert_relative(mass::volume(&hollow), expected_vol, "hollow sphere volume");

    let moments = mass::moments(&hollow).expect("hollow sphere moments");
    assert!(
        moments.centroid.distance(centre) <= 1e-9,
        "hollow sphere centroid {:?} vs {:?}",
        moments.centroid,
        centre
    );
    let expected_i = 2.0 / 5.0 * expected_vol * (outer_r.powi(5) - inner_r.powi(5))
        / (outer_r.powi(3) - inner_r.powi(3));
    for (axis, row) in moments.inertia.iter().enumerate() {
        assert_relative(row[axis], expected_i, "hollow sphere diagonal inertia");
    }

    let mesh = tessellate(&hollow, Tolerance::default()).expect("hollow sphere mesh");
    assert!(is_closed(&mesh), "hollow sphere mesh is closed");
    let meshed_vol = mesh_volume(&mesh);
    assert!(
        meshed_vol > 0.0 && (meshed_vol - expected_vol).abs() / expected_vol < 1e-2,
        "hollow sphere mesh volume {meshed_vol} vs {expected_vol}"
    );
}

#[test]
fn a_hemispherical_bowl_with_reversed_inner_wall_answers_exact_volume_and_moments() {
    use cadio_kernel::shell::shell_faces;
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};

    let centre = Point3::new(1.5, -2.0, 5.0);
    let (outer_r, wall) = (10.0, 2.0);
    let inner_r = outer_r - wall;
    let solid = ball(centre, outer_r);
    // Open the top hemisphere so the lower hemispherical bowl remains, off-origin.
    let bowl = shell_faces(
        &solid,
        &[solid.shells[0].faces[0].id],
        wall,
        Tolerance::default(),
    )
    .expect("hemispherical bowl");

    let expected_vol = 2.0 / 3.0 * std::f64::consts::PI * (outer_r.powi(3) - inner_r.powi(3));
    assert_relative(
        mass::volume(&bowl),
        expected_vol,
        "hemispherical bowl volume",
    );

    let moments = mass::moments(&bowl).expect("hemispherical bowl moments");
    let expected_z = centre.z
        - 3.0 / 8.0 * (outer_r.powi(4) - inner_r.powi(4)) / (outer_r.powi(3) - inner_r.powi(3));
    assert!(
        (moments.centroid.z - expected_z).abs() < 5e-2
            && (moments.centroid.x - centre.x).abs() < 1e-6
            && (moments.centroid.y - centre.y).abs() < 1e-6,
        "hemispherical bowl centroid {:?} vs ({}, {}, {expected_z})",
        moments.centroid,
        centre.x,
        centre.y
    );
    assert!(
        moments.inertia[0][0] > 0.0 && moments.inertia[2][2] > 0.0,
        "hemispherical bowl inertia {:?}",
        moments.inertia
    );

    let mesh = tessellate(&bowl, Tolerance::default()).expect("bowl mesh");
    assert!(is_closed(&mesh), "bowl mesh is closed");
    let meshed_vol = mesh_volume(&mesh);
    assert!(
        meshed_vol > 0.0 && (meshed_vol - expected_vol).abs() / expected_vol < 1e-2,
        "bowl mesh volume {meshed_vol} vs {expected_vol}"
    );
}

#[test]
fn a_box_with_a_reversed_spherical_dimple_on_a_forward_planar_face() {
    use cadio_kernel::extrude_on;
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
    use cadio_model::{
        Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Sense, SurfaceDef, SurfaceRef,
        Vector3, Vertex,
    };

    // Off-origin box [1, 11] x [-2, 8] x [-8, 2] with a Sense::Reversed spherical dimple
    // Sphere((6, 3, 4), R=5) cut into its Forward top Plane at z = 2 (rim radius = sqrt(25 - 4)).
    let mut body = extrude_on(
        &Profile::rectangle(10.0, 10.0),
        cadio_model::Plane::new(
            Point3::new(6.0, 3.0, -3.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");

    let sphere_centre = Point3::new(6.0, 3.0, 4.0);
    let sphere_r = 5.0;
    let z_cut = 2.0;
    let rim_r = (sphere_r * sphere_r - (sphere_centre.z - z_cut).powi(2)).sqrt();
    let cap_h = sphere_r - (sphere_centre.z - z_cut); // 3.0

    let rim_vertex = EntityId::new(20_001);
    body.vertices.push(Vertex {
        id: rim_vertex,
        point: Point3::new(sphere_centre.x + rim_r, sphere_centre.y, z_cut),
        tolerance: Tolerance::default(),
    });
    let rim_curve_idx = body.curves.len();
    body.curves.push(CurveDef::Circle {
        centre: Point3::new(sphere_centre.x, sphere_centre.y, z_cut),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: rim_r,
        start: CurveDef::angle_of(
            Point3::new(sphere_centre.x, sphere_centre.y, z_cut),
            Vector3::new(0.0, 0.0, 1.0),
            Point3::new(sphere_centre.x + rim_r, sphere_centre.y, z_cut),
        ),
        span: std::f64::consts::TAU,
    });
    let rim_edge = EntityId::new(20_002);
    body.edges.push(Edge {
        id: rim_edge,
        curve: CurveRef(rim_curve_idx),
        vertices: [rim_vertex, rim_vertex],
        tolerance: Tolerance::default(),
    });

    // Add hole loop to the Forward top plane at z = 2 (CW when viewed from +Z).
    let top_face = body.shells[0]
        .faces
        .iter_mut()
        .find(|f| {
            matches!(
                body.surfaces[f.surface.0],
                SurfaceDef::Plane { normal, .. } if normal.z > 0.99
            )
        })
        .expect("top plane");
    top_face.loops.push(Loop {
        internal: true,
        split: None,
        coedges: vec![Coedge {
            pcurve: None,
            edge: rim_edge,
            sense: Sense::Reversed,
        }],
    });

    let surf_idx = body.surfaces.len();
    body.surfaces.push(SurfaceDef::Sphere {
        centre: sphere_centre,
        radius: sphere_r,
    });
    body.shells[0].faces.push(Face {
        id: EntityId::new(20_003),
        surface: SurfaceRef(surf_idx),
        sense: Sense::Reversed,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: vec![Coedge {
                pcurve: None,
                edge: rim_edge,
                sense: Sense::Forward,
            }],
        }],
        domain: None,
        tolerance: Tolerance::default(),
    });

    let v_box = 10.0 * 10.0 * 10.0;
    let v_cap = std::f64::consts::PI * cap_h * cap_h * (3.0 * sphere_r - cap_h) / 3.0;
    let expected_vol = v_box - v_cap;
    assert_relative(mass::volume(&body), expected_vol, "box with dimple volume");

    let moments = mass::moments(&body).expect("box with dimple moments");
    assert!(
        (moments.centroid.x - 6.0).abs() < 1e-4
            && (moments.centroid.y - 3.0).abs() < 1e-4
            && moments.centroid.z < -3.0,
        "dimple shifts centroid down in Z: {:?}",
        moments.centroid
    );

    let mesh = tessellate(&body, Tolerance::default()).expect("box with dimple mesh");
    assert!(is_closed(&mesh), "box with dimple mesh is closed");
    let meshed_vol = mesh_volume(&mesh);
    assert!(
        (meshed_vol - expected_vol).abs() / expected_vol < 1e-2,
        "box with dimple mesh_volume {meshed_vol} vs {expected_vol}"
    );
}
