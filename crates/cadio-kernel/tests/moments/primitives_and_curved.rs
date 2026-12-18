use super::*;

#[test]
fn a_box_balances_where_its_material_is_not_where_its_middle_is() {
    // A rectangle profile is centred on the origin, so a box is only off-centre where its two
    // offsets differ: 1 below and 6 above runs from z = -1 to z = 6 and balances at 2.5.
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(1.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("a rectangle extrudes");
    let centre = mass::centroid(&body).expect("a box has a centroid");
    assert!(centre.x.abs() < 1e-12, "x: {centre:?}");
    assert!(centre.y.abs() < 1e-12, "y: {centre:?}");
    assert!(
        (centre.z - 2.5).abs() < 1e-12,
        "z balances at the middle of -1..6: {centre:?}"
    );

    // Moving the body moves the answer with it, and tells the inertia nothing.
    let moved = body.translated([3.0, -2.0, 0.0]);
    let moved_centre = mass::centroid(&moved).expect("a moved box has a centroid");
    assert!((moved_centre.x - 3.0).abs() < 1e-12, "{moved_centre:?}");
    assert!((moved_centre.y + 2.0).abs() < 1e-12, "{moved_centre:?}");
    assert!((moved_centre.z - 2.5).abs() < 1e-12, "{moved_centre:?}");
    assert_eq!(
        mass::inertia(&moved)
            .expect("a moved box has inertia")
            .len(),
        3,
        "three rows"
    );
    for (row, cells) in mass::inertia(&moved)
        .expect("a moved box has inertia")
        .iter()
        .enumerate()
    {
        for (column, value) in cells.iter().enumerate() {
            let still = mass::inertia(&body).expect("a box has inertia")[row][column];
            assert!(
                (value - still).abs() < 1e-9 * still.abs().max(1.0),
                "inertia is about the centroid, so moving the body cannot change it: \
                 [{row}][{column}] {value} against {still}"
            );
        }
    }
}

#[test]
fn a_box_resists_turning_as_its_closed_form_says() {
    // 20 x 10 x 7 (1 below and 6 above), so the mass is 1400.
    let (width, height, depth) = (20.0, 10.0, 7.0);
    let body = extrude(
        &Profile::rectangle(width, height),
        Limit::offset(1.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("a rectangle extrudes");
    let mass = width * height * depth;
    let inertia = mass::inertia(&body).expect("a box has inertia");

    let expected = [
        box_inertia_axis(mass, height, depth),
        box_inertia_axis(mass, width, depth),
        box_inertia_axis(mass, width, height),
    ];
    for (axis, want) in expected.iter().enumerate() {
        let got = inertia[axis][axis];
        assert!(
            (got - want).abs() < 1e-9 * want.max(1.0),
            "axis {axis}: {got} against the closed form {want}"
        );
    }
    for (row, cells) in inertia.iter().enumerate() {
        for (column, value) in cells.iter().enumerate() {
            if row != column {
                assert!(
                    value.abs() < 1e-9 * mass,
                    "a box has no products of inertia: [{row}][{column}] = {value}"
                );
            }
        }
    }
}

#[test]
fn a_plate_with_a_square_hole_balances_and_turns_as_the_two_solids_say() {
    // A 24 x 24 x 6 plate with an 8 x 8 hole through it, drawn as one profile: the hole is an
    // inner loop, which is the decomposition this has to get right, and every face is a plane,
    // so "plate minus hole" is exact rather than a limit.
    let hole = vec![
        Segment::Line {
            from: Point2::new(-4.0, -4.0),
            to: Point2::new(-4.0, 4.0),
        },
        Segment::Line {
            from: Point2::new(-4.0, 4.0),
            to: Point2::new(4.0, 4.0),
        },
        Segment::Line {
            from: Point2::new(4.0, 4.0),
            to: Point2::new(4.0, -4.0),
        },
        Segment::Line {
            from: Point2::new(4.0, -4.0),
            to: Point2::new(-4.0, -4.0),
        },
    ];
    let body = extrude(
        &Profile::rectangle(24.0, 24.0).with_holes(vec![hole]),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a profile with a hole extrudes");

    let plate_mass = 24.0 * 24.0 * 6.0;
    let hole_mass = 8.0 * 8.0 * 6.0;
    let centre = mass::centroid(&body).expect("a holed plate has a centroid");
    assert!(centre.x.abs() < 1e-9, "x: {centre:?}");
    assert!(centre.y.abs() < 1e-9, "y: {centre:?}");
    assert!(centre.z.abs() < 1e-9, "z: {centre:?}");

    let inertia = mass::inertia(&body).expect("a holed plate has inertia");
    let want = box_inertia_axis(plate_mass, 24.0, 24.0) - box_inertia_axis(hole_mass, 8.0, 8.0);
    assert!(
        (inertia[2][2] - want).abs() < 1e-9 * want,
        "about z: {} against {want}",
        inertia[2][2]
    );
}

#[test]
fn a_cylinder_answers_its_closed_form_to_the_last_digit() {
    // A circular section swept a stated distance has an inertia anyone can write down, and the answer is that
    // formula: no chord error, because nothing is meshed. The mesh path that used to answer this read 5.02e-5
    // relative, which is the number this test would have had to state instead.
    let body = extrude(
        &Profile::circle(5.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a circle extrudes");
    let centre = mass::centroid(&body).expect("a cylinder has a centroid");
    assert!(
        centre.distance(Point3::new(0.0, 0.0, 0.0)) <= 1e-12,
        "a cylinder is centred on its own axis: {centre:?}"
    );
    let inertia = mass::inertia(&body).expect("a cylinder has an inertia tensor");
    // A solid cylinder of radius r and length h: Iz = m r^2 / 2, Ix = Iy = m (3 r^2 + h^2) / 12.
    let mass = std::f64::consts::PI * 25.0 * 8.0;
    let axial = mass * 25.0 / 2.0;
    let transverse = mass * (3.0 * 25.0 + 64.0) / 12.0;
    let worst = [
        (inertia[2][2] - axial).abs() / axial,
        (inertia[0][0] - transverse).abs() / transverse,
        (inertia[1][1] - transverse).abs() / transverse,
    ]
    .into_iter()
    .fold(0.0f64, f64::max);
    println!("cylinder inertia off the closed form by {worst:e} relative");
    assert!(
        worst < 1e-9,
        "a closed form is exact to rounding, not to a chord: it is {worst:e} off"
    );
}

#[test]
fn a_planar_body_measures_the_same_at_every_tessellation() {
    // The decomposition reads the body's own planar faces, so display density cannot reach it.
    // Stated as a test because a mesh-derived answer would drift here and nothing else would say so.
    let body = block(20.0, 10.0, 3.5);
    let coarse = cadio_kernel::tessellate(&body, Tolerance::for_scale(1.0)).expect("a mesh");
    let fine = cadio_kernel::tessellate(&body, Tolerance::for_scale(0.01)).expect("a mesh");
    let volume = mass::volume(&body);

    for mesh in [&coarse, &fine] {
        assert!(
            (cadio_kernel::mesh_volume(mesh) - volume).abs() < 1e-9,
            "a planar body's mesh encloses its own volume"
        );
    }
    assert_eq!(
        mass::centroid(&body).expect("a centroid"),
        mass::centroid(&body).expect("a centroid"),
        "the same answer every time, because nothing was sampled"
    );
}

#[test]
fn a_ball_answers_its_closed_form_inertia() {
    // Every face on one sphere is a ball, and a ball's inertia is `2/5 m r^2` about any axis through its centre.
    let body = ball(Point3::new(1.0, 2.0, 3.0), 2.0);
    let centre = mass::centroid(&body).expect("a ball has a centroid");
    assert!(
        centre.distance(Point3::new(1.0, 2.0, 3.0)) <= 1e-9,
        "a ball is centred where its sphere is: {centre:?}"
    );
    let inertia = mass::inertia(&body).expect("a ball has an inertia tensor");
    let mass = 4.0 / 3.0 * std::f64::consts::PI * 8.0;
    let want = 2.0 / 5.0 * mass * 4.0;
    for (index, axis) in [[0, 0], [1, 1], [2, 2]].into_iter().enumerate() {
        let off = (inertia[axis[0]][axis[1]] - want).abs() / want;
        assert!(off < 1e-9, "axis {index} is {off:e} off the closed form");
    }
}

/// A plate with a bore is not a prism, and its moments are the plate's, not the bore's.
///
/// The exact path looks for a whole-turn circle in a face's **outer** loop and refuses a body with any hole: a
/// 20 x 30 x 10 plate bored at `x = 5` has a whole-turn circle in it too, and measuring the plate as that circle
/// returned the bore's mass properties — 502.65 kg of the wrong body, with the centroid at the bore's centre.
#[test]
fn a_plate_with_a_bore_is_measured_as_the_plate() {
    use cadio_kernel::boolean::{Hole, cut_through_hole};

    let plate = extrude(
        &Profile::rectangle(20.0, 30.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a plate extrudes");
    let bored = cut_through_hole(&plate, Hole::at(5.0, 0.0, 4.0)).expect("the bore is cut");

    // The body's own closed form: a plate less a cylinder, both at unit density.
    let (width, depth, height, radius, centre_x) = (20.0, 30.0, 20.0, 4.0, 5.0);
    let solid = width * depth * height;
    let hole = std::f64::consts::PI * radius * radius * height;
    let mass = solid - hole;
    let across = (0.0 * solid - centre_x * hole) / mass;
    let plate_axial = solid * (width * width + depth * depth) / 12.0;
    let hole_axial = hole * radius * radius / 2.0 + hole * (centre_x - across).powi(2);
    let axial = plate_axial - hole_axial;

    let weighed = mass::volume(&bored);
    assert!(
        (weighed - mass).abs() < mass * 1e-6,
        "the volume is the plate's: {weighed} against {mass}"
    );
    let centre = mass::centroid(&bored).expect("a bored plate has a centroid");
    assert!(
        (centre.x - across).abs() < 1e-3,
        "the centroid is the plate's, not the bore's {centre_x}: {}",
        centre.x
    );
    let inertia = mass::inertia(&bored).expect("a bored plate has an inertia tensor");
    let off = (inertia[2][2] - axial).abs() / axial;
    println!(
        "bored plate measured: centroid x {:.16}, axial inertia {:.10}, {off:e} relative",
        centre.x, inertia[2][2]
    );
    // The bore's curved wall is what the mesh approximates, and on this body it costs 1.98833324818173e-3
    // relative — the number the mesh path is worth here. The misfire this judge exists for read 4021.238596594935,
    // three orders of magnitude away, so a percent is a wide gate and still catches it.
    assert!(
        off < 1e-2,
        "the axial inertia is the plate's: {} against {axial}, {off:e} off",
        inertia[2][2]
    );
}

#[test]
fn an_open_sphere_patch_has_no_mass_properties() {
    // One sphere face is a patch, not a ball: its boundary is open, so nothing is enclosed and there is no moment
    // to state. The exact path used to answer it with a whole ball's numbers.
    let mut patch = ball(Point3::new(0.0, 0.0, 0.0), 2.0);
    patch.shells[0].faces.truncate(1);
    assert!(
        mass::moments(&patch).is_err(),
        "an open patch is refused rather than answered: {:?}",
        mass::moments(&patch)
    );
}

#[test]
fn two_coaxial_cylinders_are_not_one_prism() {
    // A prism is **one** shell. Two coaxial cylinders stacked in the same body share an axis and a section, and the
    // exact path used to answer them as a single prism's mass properties — half the material, the wrong inertia.
    let body = extrude(
        &Profile::circle(5.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a cylinder extrudes");
    let mut doubled = body.clone();
    doubled.shells.push(body.shells[0].clone());
    // The exact path must decline: with two shells it once answered one prism's moments with `Ok`, which is half the
    // material and an inertia that belongs to a body the caller does not have. The mesh path refuses this one
    // (each edge is now used four times), so the honest answer is a refusal.
    assert!(
        mass::moments(&doubled).is_err(),
        "two shells are not one prism: {:?}",
        mass::moments(&doubled)
    );
}

#[test]
fn a_whole_torus_answers_its_closed_form_inertia() {
    // A ring's inertia is `M (R² + 3r²/4)` about its own axis and `M (R²/2 + 5r²/8)` about a diameter: the tube's
    // cross-section contributes to both, and nothing about the answer depends on a tessellation.
    let (major, minor) = (3.0, 1.0);
    let centre = Point3::new(1.0, 2.0, 3.0);
    let body = torus_body(
        centre,
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
        major,
        minor,
    );
    let weight = 2.0 * std::f64::consts::PI.powi(2) * major * minor * minor;

    let centroid = mass::centroid(&body).expect("a ring has a centroid");
    assert!(
        centroid.distance(centre) <= 1e-12,
        "a ring balances at its own centre: {centroid:?}"
    );
    let inertia = mass::inertia(&body).expect("a ring has an inertia");
    assert_relative(
        inertia[2][2],
        weight * (major * major + 3.0 * minor * minor / 4.0),
        "about the axis",
    );
    assert_relative(
        inertia[0][0],
        weight * (major * major / 2.0 + 5.0 * minor * minor / 8.0),
        "about x",
    );
    assert_relative(
        inertia[1][1],
        weight * (major * major / 2.0 + 5.0 * minor * minor / 8.0),
        "about y",
    );
    assert!(
        inertia[0][1].abs() < 1e-12 * weight,
        "no coupling in its own frame"
    );

    // The same ring turned about a tilted axis: the tensor is `I_across · δ + (I_axial − I_across) a aᵀ`.
    let axis = cadio_model::Vector3::new(1.0, 2.0, 2.0)
        .normalized()
        .expect("a direction");
    let tilted = torus_body(centre, axis, major, minor);
    let found = mass::inertia(&tilted).expect("a tilted ring has an inertia");
    let axial = weight * (major * major + 3.0 * minor * minor / 4.0);
    let across = weight * (major * major / 2.0 + 5.0 * minor * minor / 8.0);
    let direction = [axis.x, axis.y, axis.z];
    for row in 0..3 {
        for column in 0..3 {
            let flat = if row == column { across } else { 0.0 };
            let expected = flat + (axial - across) * direction[row] * direction[column];
            assert_relative(found[row][column], expected, "a tilted ring's tensor");
        }
    }
}

#[test]
fn a_frustum_revolved_out_of_the_plane_answers_its_closed_form() {
    // A 1..2 annulus on the floor, 1..3 on the ceiling, 4 tall: an inner cylinder, two annuli and a conical outer
    // wall. Its moments are the solid frustum's (2 → 3 over 4) less the bore's (r = 1, h = 4), both closed forms.
    use cadio_model::{Axis, Plane, Point2, Segment, Vector3};

    let corners = [(1.0, 0.0), (2.0, 0.0), (3.0, 4.0), (1.0, 4.0)];
    let profile = Profile::from_segments(
        (0..corners.len())
            .map(|index| {
                let (from, to) = (corners[index], corners[(index + 1) % corners.len()]);
                Segment::Line {
                    from: Point2::new(from.0, from.1),
                    to: Point2::new(to.0, to.1),
                }
            })
            .collect(),
    );
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let body = cadio_kernel::revolve(&profile, plane, Axis::Z, Tolerance::default())
        .expect("a frustum revolves");
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cone { .. })),
        "the slanted segment is a cone"
    );

    let pi = std::f64::consts::PI;
    let volume = 64.0 * pi / 3.0;
    assert_relative(mass::volume(&body), volume, "the frustum's volume");

    let centroid = mass::centroid(&body).expect("a frustum has a centroid");
    assert!(
        centroid.x.abs() < 1e-12 && centroid.y.abs() < 1e-12,
        "{centroid:?}"
    );
    assert!(
        (centroid.z - 37.0 / 16.0).abs() <= 1e-9,
        "the frustum balances at 37/16: {centroid:?}"
    );

    let inertia = mass::inertia(&body).expect("a frustum has an inertia");
    assert_relative(inertia[2][2], 412.0 / 5.0 * pi, "about the axis");
    assert_relative(inertia[0][0], 815.0 / 12.0 * pi, "about x");
    assert_relative(inertia[1][1], 815.0 / 12.0 * pi, "about y");
    assert!(
        inertia[0][2].abs() < 1e-9,
        "an axisymmetric body has no coupling"
    );
}

#[test]
fn a_two_sphere_lens_answers_its_cap_closed_forms() {
    // Two radius-5 balls whose centres are 6 apart: each cap is 2 high and the rim is a radius-4 circle, so every
    // number below is a fraction of `π` rather than a mesh limit.
    let pi = std::f64::consts::PI;
    let body = spheres_body(
        (Point3::new(0.0, 0.0, -3.0), 5.0),
        (Point3::new(0.0, 0.0, 3.0), 5.0),
        true,
    )
    .expect("a lens");

    let volume = 2.0 * 52.0 * pi / 3.0;
    let centroid = mass::centroid(&body).expect("a lens has a centroid");
    assert!(
        centroid.distance(Point3::new(0.0, 0.0, 0.0)) <= 1e-12,
        "the lens balances on its rim's plane: {centroid:?}"
    );
    let inertia = mass::inertia(&body).expect("a lens has an inertia");
    assert_relative(
        inertia[2][2],
        2896.0 / 15.0 * pi,
        "about the line of centres",
    );
    assert_relative(inertia[0][0], 1816.0 / 15.0 * pi, "about x");
    assert_relative(inertia[1][1], 1816.0 / 15.0 * pi, "about y");
    assert_relative(mass::volume(&body), volume, "the lens's volume");
}

#[test]
fn a_hemispherical_cap_answers_its_closed_form() {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Sense, Shell,
        SurfaceDef, SurfaceRef, Vector3, Vertex,
    };

    // The upper hemisphere of a radius-5 ball: the flat face's outward normal points down, so the material is up.
    let tolerance = Tolerance::for_scale(5.0);
    let rim = EntityId::new(2);
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: vec![Vertex {
            id: rim,
            point: Point3::new(5.0, 0.0, 0.0),
            tolerance,
        }],
        surfaces: vec![
            SurfaceDef::Sphere {
                centre: Point3::new(0.0, 0.0, 0.0),
                radius: 5.0,
            },
            SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
        ],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            5.0,
        )],
        tolerance,
    };
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [rim, rim],
        tolerance,
    });
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(index),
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
            tolerance,
        });
    }

    let pi = std::f64::consts::PI;
    let weight = 2.0 * pi * 125.0 / 3.0;
    let centroid = mass::centroid(&body).expect("a cap has a centroid");
    assert!(
        (centroid.z - 3.0 * 5.0 / 8.0).abs() <= 1e-12,
        "a hemisphere balances 3R/8 above its flat face: {centroid:?}"
    );
    let inertia = mass::inertia(&body).expect("a cap has an inertia");
    assert_relative(inertia[2][2], 2500.0 * pi / 3.0, "about the symmetry axis");
    assert_relative(inertia[0][0], 51875.0 * pi / 96.0, "about x");
    assert_relative(inertia[1][1], 51875.0 * pi / 96.0, "about y");
    // `mass::volume` reads the boundary, and a cap bounded by one closed rim is integrated from that rim's own
    // sampled corners, so its number carries the ring's chord deficit: the moments above are the exact answer.
    let weighed = mass::volume(&body);
    assert!(
        (weighed - weight).abs() <= weight * 1e-6,
        "the cap's boundary weighs {weighed:e} against {weight:e}"
    );
}

#[test]
fn the_curved_closed_forms_are_the_same_answer_twice() {
    // K0: a closed form is a function of the body, so asking twice cannot move a digit.
    let torus = torus_body(
        Point3::new(-2.0, 0.5, 1.0),
        cadio_model::Vector3::new(0.0, 1.0, 0.0),
        4.0,
        0.75,
    );
    let lens = spheres_body(
        (Point3::new(0.0, 0.0, -1.5), 3.0),
        (Point3::new(0.0, 0.0, 1.5), 3.0),
        true,
    )
    .expect("a lens");
    for body in [torus, lens] {
        assert_eq!(
            mass::moments(&body).expect("moments"),
            mass::moments(&body).expect("moments"),
            "the same body answers the same numbers"
        );
    }
}
