//! Rim orientation and closure across periodic charts.
use super::*;

/// A solid with an explicit shared rim and no stored chart on that rim.
fn shared_rim_ball(centre: Point3, r: f64) -> Body {
    let mut body = sphere_ball(centre, r);
    body.surfaces = [true, false]
        .map(|up| SurfaceDef::Nurbs(Box::new(hemisphere_at(r, up, centre))))
        .into();
    let faces = &mut body.shells[0].faces;
    faces[1].surface = SurfaceRef(1);
    faces[1].sense = Sense::Reversed;
    for face in faces {
        face.domain = Some(Domain::new(0.0, 1.0, 0.0, 1.0));
    }
    validate(&body).expect("one edge shared by both hemispheres");
    body
}

#[test]
fn a_displaced_polar_support_cannot_supply_the_missing_volume() {
    let stock = boxed(Point3::default(), vector(6., 6., 6.));
    let ball = shared_rim_ball(Point3::new(3., 0., 0.), 1.5);
    let mut half = general_fuse(
        &stock,
        &ball,
        BooleanOperation::Intersection,
        Tolerance::for_scale(20.),
    )
    .expect("section through both poles")
    .body;
    let volume = 2. * PI * 1.5_f64.powi(3) / 3.;
    let area = 3. * PI * 1.5_f64.powi(2);
    assert!((mass::try_volume(&half).unwrap() - volume).abs() <= 1e-6);
    assert!((mass::try_area(&half).unwrap() - area).abs() <= 1e-6);
    for surface in &mut half.surfaces {
        if let SurfaceDef::Nurbs(patch) = surface {
            for point in patch.control.iter_mut().flatten() {
                point.y += 0.01;
            }
        }
    }
    assert!(mass::try_volume(&half).is_err());
    assert!(mass::try_area(&half).is_err());
}

fn reverse_latitudes(patch: &mut NurbsSurface) {
    for row in &mut patch.control {
        row.reverse();
    }
    for row in &mut patch.weights {
        row.reverse();
    }
}

#[test]
fn polar_lens_matches_two_spherical_caps_in_both_orders() {
    let stock = sphere_ball(Point3::default(), 3.);
    let (s, c) = 65_f64.to_radians().sin_cos();
    let through = 6.75_f64.sqrt();
    let near = through - 0.0003;
    for (d, low_pole) in [(near, false), (near, true), (through, false), (2.7, false)] {
        let mut tool = nurbs_ball(Point3::new(d * c, d * s, 0.), 1.5);
        if low_pole {
            for face in &mut tool.shells[0].faces {
                let SurfaceDef::Nurbs(patch) = &mut tool.surfaces[face.surface.0] else {
                    panic!("hemisphere")
                };
                reverse_latitudes(patch);
                face.sense = face.sense.flipped();
            }
        }
        let x = (d * d + 6.75) / (2. * d);
        let (h, k) = (3. - x, 1.5 - d + x);
        let volume = PI * (h * h * (3. - h / 3.) + k * k * (1.5 - k / 3.));
        let area = 2. * PI * (3. * h + 1.5 * k);
        for (a, b) in [(&stock, &tool), (&tool, &stock)] {
            let lens = general_fuse(
                a,
                b,
                BooleanOperation::Intersection,
                Tolerance::for_scale(20.),
            )
            .expect("lens")
            .body;
            validate(&lens).unwrap();
            let dv = mass::try_volume(&lens).unwrap() - volume;
            let da = mass::try_area(&lens).unwrap() - area;
            // A fan centred on a smooth pole just inside the trim
            // can be closed and still overestimate the cap's area.
            let mesh = tessellate(&lens, lens.tolerance).unwrap();
            assert!(is_closed(&mesh));
            let measured: f64 = mesh
                .iter()
                .map(|t| (t.b - t.a).cross(t.c - t.a).length() * 0.5)
                .sum();
            assert!((measured / area - 1.).abs() < 0.002, "{measured} vs {area}");
            assert!(
                dv.abs() <= 1e-6 && da.abs() <= 1e-6,
                "d={d}, errors {dv}, {da}"
            );
        }
    }
}

#[test]
fn a_reversed_spherical_cap_subtracts_along_the_polar_axis() {
    let stock = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let tool = sphere_ball(Point3::new(0., 0., 1.), 1.);
    let solid = general_fuse(
        &stock,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a spherical recess")
    .body;
    assert_solid(&solid, "axial removal");
    assert!((weigh(&solid) - 11. * PI / 12.).abs() < 1e-6);
    assert!((mass::area(&solid) - 4. * PI).abs() < 1e-6);
}

#[test]
fn split_circular_rims_and_polar_trims_preserve_material_in_either_order() {
    let a = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let b = nurbs_ball(Point3::new(1., 0., 0.), 1.);
    let c = nurbs_ball(Point3::new(0., 0., 0.), 1.);
    for (left, right) in [(&a, &b), (&b, &a), (&c, &b)] {
        for (op, volume, area) in [
            (BooleanOperation::Removal, 11. * PI / 12., 4. * PI),
            (BooleanOperation::Union, 9. * PI / 4., 6. * PI),
        ] {
            let solid = general_fuse(left, right, op, Tolerance::default())
                .expect("crossing solids")
                .body;
            assert_solid(&solid, "polar trim");
            let value = weigh(&solid);
            assert!((value - volume).abs() < 1e-4, "{op:?}: {value} vs {volume}");
            let measured = mass::area(&solid);
            assert!(
                (measured - area).abs() < 1e-3,
                "{op:?}: {measured} vs {area}"
            );
        }
    }
}

#[test]
fn an_intersection_at_a_patch_seam_has_no_gap() {
    use cadio_kernel::ssi::{SsiOutcome, intersect_surfaces};
    let patch = SurfaceDef::Nurbs(Box::new(hemisphere_at(1., false, Point3::new(0., 0., 1.))));
    let sphere = SurfaceDef::sphere(Point3::new(0., 0., 0.), 1.);
    let tol = Tolerance::default();
    let sd = Domain::new(0., TAU, 0., FRAC_PI_2);
    let cd = Domain::new(0., 1., 0., 1.);
    for (a, da, b, db) in [(&sphere, sd, &patch, cd), (&patch, cd, &sphere, sd)] {
        let SsiOutcome::Transverse { branches } =
            intersect_surfaces(a, da, b, db, tol).expect("the intersection circle")
        else {
            panic!("missing transverse cut")
        };
        assert_eq!(branches.len(), 1);
        let branch = &branches[0];
        assert!(branch.closed);
        let rim = &branch.curve_3d;
        let gap = rim.point_at(0.).distance(rim.point_at(1.));
        assert!(gap <= tol.linear(), "seam gap {gap}");
        check_section(branch, a, b, tol, |p| {
            (p.z - 0.5).hypot(p.x.hypot(p.y) - 0.75_f64.sqrt()) <= tol.linear()
        });
    }
}

fn check_section(
    branch: &cadio_kernel::ssi::SsiBranch,
    a: &SurfaceDef,
    b: &SurfaceDef,
    tol: Tolerance,
    mut on_section: impl FnMut(Point3) -> bool,
) {
    let mut worst = 0_f64;
    for span in branch.curve_3d.knots.windows(2).filter(|k| k[0] < k[1]) {
        for i in 0..=19 {
            let t = span[0] + (span[1] - span[0]) * f64::from(i) / 19.;
            let p = branch.curve_3d.point_at(t);
            assert!(on_section(p), "off the analytic section at {p:?}");
            let uv = branch.pcurve_a.point_at(t);
            let st = branch.pcurve_b.point_at(t);
            for (surface, param) in [(a, uv), (b, st)] {
                if let SurfaceDef::Nurbs(net) = surface {
                    let ([u0, u1], [v0, v1]) = net.domain();
                    // Use the same relative interval slack as the march.
                    let inside = |t: f64, lo, hi| (t - t.clamp(lo, hi)).abs() <= (hi - lo) * 1e-12;
                    assert!(
                        inside(param.x, u0, u1) && inside(param.y, v0, v1),
                        "outside knot interval at {param:?}"
                    );
                }
            }
            let q = a.eval(uv.x, uv.y).point;
            let r = b.eval(st.x, st.y).point;
            worst = worst
                .max(p.distance(q))
                .max(p.distance(r))
                .max(q.distance(r));
        }
    }
    assert!(
        worst <= tol.linear(),
        "gap {worst}, reported {}",
        branch.max_error
    );
    assert!(branch.max_error <= tol.linear());
}

#[test]
fn oblique_cuts_across_polar_charts_preserve_the_enclosed_region() {
    let a = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let centre = Point3::new(0.8, 0., 0.6);
    let b = sphere_ball(centre, 1.);
    let n = shared_rim_ball(centre, 1.);
    let o = shared_rim_ball(Point3::new(0., 0., 0.), 1.);
    let top = shared_rim_ball(Point3::new(0., 0., 1.), 1.);
    for (left, right, op, expected) in [
        (&a, &b, BooleanOperation::Intersection, 5. * PI / 12.),
        (&a, &n, BooleanOperation::Removal, 11. * PI / 12.),
        (&o, &n, BooleanOperation::Union, 9. * PI / 4.),
        (&o, &top, BooleanOperation::Removal, 11. * PI / 12.),
    ] {
        let solid = general_fuse(left, right, op, Tolerance::default())
            .expect("intersecting trims")
            .body;
        assert_solid(&solid, "polar boundaries");
        let value = weigh(&solid);
        assert!(
            (value - expected).abs() < 1e-4,
            "{op:?} {value} vs {expected}"
        );
    }
}

#[test]
fn a_loose_equator_vertex_does_not_erase_a_distinct_cut() {
    let mut a = sphere_ball(Point3::new(0., 0., 0.), 1.);
    assert!(a.vertices[0].tolerance.set_linear(1e-5));
    validate(&a).expect("the rim is exact despite the local allowance");
    for distance in [0.001, 0.01] {
        let b = sphere_ball(Point3::new(0., 0., distance), 1.);
        // Two equal spherical caps, each of height 1 - distance / 2.
        let h = 1. - distance / 2.;
        let lens = 2. * PI * h * h * (1. - h / 3.);
        for (op, expected) in [
            (BooleanOperation::Intersection, lens),
            (BooleanOperation::Removal, 4. * PI / 3. - lens),
        ] {
            let solid = general_fuse(&a, &b, op, Tolerance::default())
                .expect("the section lies well clear of the equator")
                .body;
            assert_solid(&solid, "near-equator section");
            assert!((weigh(&solid) - expected).abs() < 1e-7);
        }
    }
}

#[test]
fn a_circular_section_selects_the_retained_pole_and_bounds() {
    use cadio_kernel::classify::{
        PointLocation, classify_point, point_in_face_uv, sample_interior_point,
    };
    let tol = Tolerance::default();
    let a = sphere_ball(Point3::default(), 10.);
    for centre in [Point3::new(0., 0., 10.), Point3::new(6., 0., 8.)] {
        let b = sphere_ball(centre, 10.);
        let solid = general_fuse(&a, &b, BooleanOperation::Intersection, tol)
            .expect("lens")
            .body;
        let axis = Vector3::from(centre) * 0.1;
        for face in &solid.shells[0].faces {
            let (p, uv) = sample_interior_point(&solid, face, tol).expect("inside the trim");
            assert!(
                p.distance(centre) <= 10. + 1e-9 && p.distance(Point3::default()) <= 10. + 1e-9
            );
            assert!(point_in_face_uv(&solid, face, uv, tol));
            assert!(!point_in_face_uv(&solid, face, (uv.0 + PI, -uv.1), tol));
        }
        for (t, expected) in [
            (-2., PointLocation::Outside),
            (5., PointLocation::Inside),
            (12., PointLocation::Outside),
        ] {
            assert_eq!(
                classify_point(&solid, Point3::default() + axis * t, tol).expect("classify"),
                expected
            );
        }
        let bounds = cadio_kernel::facts::compile_body_facts(&solid, tol).bounds;
        assert!((bounds[0][1] + 75_f64.sqrt()).abs() < 1e-8);
        assert!((bounds[1][1] - 75_f64.sqrt()).abs() < 1e-8);
        if centre.x == 0. {
            assert_eq!([bounds[0][2], bounds[1][2]], [0., 10.]);
        }
    }
}

#[test]
fn a_stated_longitude_interval_preserves_both_hemisphere_extents() {
    let mut ball = sphere_ball(Point3::new(2., 3., 4.), 5.);
    for (i, (low, high)) in [(0., FRAC_PI_2), (-FRAC_PI_2, 0.)].into_iter().enumerate() {
        ball.shells[0].faces[i].domain = Some(Domain::new(1., 1. + TAU, low, high));
    }
    for (i, (low, high)) in [(4., 9.), (-1., 4.)].into_iter().enumerate() {
        let face = &ball.shells[0].faces[i];
        let bounds = mass::face_bbox(&ball, face);
        assert_eq!(bounds, [[-3., -2., low], [7., 8., high]]);
        let (point, _) = cadio_kernel::classify::sample_interior_point(&ball, face, ball.tolerance)
            .expect("hemisphere interior");
        assert!((low..=high).contains(&point.z));
    }
}

#[test]
fn a_large_cap_keeps_one_trim_and_both_source_faces_through_the_next_cut() {
    use cadio_kernel::cell_tracker::CellTracker;
    use cadio_kernel::tessellate::mesh_volume;

    let tol = Tolerance::default();
    let a = sphere_ball(Point3::new(0., 0., 0.), 1.);
    for offset in [0.001, 1.] {
        let mut b = sphere_ball(Point3::new(0., 0., offset), 1.);
        b.shells[0].faces[0].id = id(20);
        b.shells[0].faces[1].id = id(21);
        let union = general_fuse(&a, &b, BooleanOperation::Union, tol).expect("joined caps");
        let solid = &union.body;
        assert_solid(solid, "two major caps");
        assert_eq!(solid.shells[0].faces.len(), 2);
        assert_eq!(solid.edges.len(), 1, "only the intersection circle remains");

        let h = 1. + offset / 2.;
        let volume = 2. * PI * h * h * (1. - h / 3.);
        assert!((weigh(solid) - volume).abs() < 1e-7);
        assert!((mass::area(solid) - 4. * PI * h).abs() < 1e-7);
        let mesh = tessellate(solid, tol).expect("oriented cap meshes");
        assert!((mesh_volume(&mesh) - volume).abs() < 0.002 * volume);

        let tool = sphere_ball(Point3::new(0., 0., offset + 1.), 1.);
        let cut = general_fuse(solid, &tool, BooleanOperation::Removal, tol)
            .expect("the next cut removes a lens from the upper cap");
        assert_solid(&cut.body, "retrimmed cap");
        assert!((weigh(&cut.body) - (volume - 5. * PI / 12.)).abs() < 1e-7);

        let mut tracker = CellTracker::new();
        tracker.push_journal_with_bodies(&union.journal, &a, solid);
        tracker.push_journal_with_bodies(&cut.journal, solid, &cut.body);
        let lower = tracker.equivalent_cells(id(10));
        assert_eq!(lower.len(), 1);
        assert_eq!(lower, tracker.equivalent_cells(id(11)));
        assert!(cut.body.shells[0].faces.iter().any(|f| f.id == lower[0]));
    }
}

#[test]
fn nearly_tangent_spheres_preserve_both_sides_of_the_section() {
    use BooleanOperation::{Intersection, Removal, Union};
    let r = 10.;
    let separation = 19.999;
    let h = r - separation / 2.;
    let lens = 2. * PI * h * h * (r - h / 3.);
    let ball = 4. * PI * r * r * r / 3.;
    let a = sphere_ball(Point3::default(), r);
    // Through the equator and across it. Changing the chart seam must not
    // exchange the selected region with its complement.
    for centre in [
        Point3::new(separation, 0., 0.),
        Point3::new(0., 0., separation),
    ] {
        let b = sphere_ball(centre, r);
        for (op, expected) in [
            (Union, 2. * ball - lens),
            (Intersection, lens),
            (Removal, ball - lens),
        ] {
            let body = general_fuse(&a, &b, op, Tolerance::default())
                .expect("two caps")
                .body;
            let measured = mass::try_volume(&body).expect("bounded sphere volume");
            assert!(
                (measured - expected).abs() < expected * 1e-6,
                "{op:?}: {measured} vs {expected}"
            );
            let mesh = tessellate(&body, body.tolerance).expect("both cap rims");
            assert!(is_closed(&mesh));
            let v = cadio_kernel::tessellate::mesh_volume(&mesh);
            assert!(
                (v - expected).abs() < expected * 0.002,
                "{op:?}: {v} vs {expected}"
            );
        }
    }
}

#[test]
fn the_same_section_bounds_complementary_spherical_faces() {
    use cadio_kernel::classify::{
        PointLocation, classify_point, point_in_face_uv, sample_interior_point,
    };
    use cadio_kernel::facts::compile_body_facts;
    let tol = Tolerance::default();
    let a = sphere_ball(Point3::default(), 10.);
    for centre in [
        Point3::new(0., 0., 10.),
        Point3::new(6., 0., 8.),
        Point3::new(19.999, 0., 0.),
    ] {
        let b = sphere_ball(centre, 10.);
        for (op, inside) in [
            (BooleanOperation::Union, [true, true, true]),
            (BooleanOperation::Intersection, [false, true, false]),
            (BooleanOperation::Removal, [true, false, false]),
        ] {
            let solid = general_fuse(&a, &b, op, tol)
                .expect("two circular trims")
                .body;
            // The two exclusive ends and a point halfway between the centres.
            for (t, expected) in [-0.25, 0.5, 1.25].into_iter().zip(inside) {
                let p = Point3::default() + Vector3::from(centre) * t;
                assert!(
                    matches!(
                        (classify_point(&solid, p, tol), expected),
                        (Ok(PointLocation::Inside), true) | (Ok(PointLocation::Outside), false)
                    ),
                    "{op:?} {centre:?} {p:?}"
                );
            }
            for face in &solid.shells[0].faces {
                let surface = solid.surface(face.surface).expect("support");
                let SurfaceDef::Sphere { centre: origin, .. } = surface else {
                    panic!("expected a sphere")
                };
                let second = origin.distance(centre) < 1e-6;
                let other = if second { Point3::default() } else { centre };
                let keep_inside = op == BooleanOperation::Intersection
                    || (op == BooleanOperation::Removal && second);
                let (p, uv) = sample_interior_point(&solid, face, tol).expect("interior");
                assert_eq!(p.distance(other) < 10., keep_inside);
                assert!(point_in_face_uv(&solid, face, uv, tol));
                let opposite = (uv.0 + PI, -uv.1);
                assert!(!point_in_face_uv(&solid, face, opposite, tol));
                let [min, max] = mass::face_bbox(&solid, face);
                for (axis, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                    assert!(min[axis] <= v + 1e-9 && max[axis] >= v - 1e-9);
                }
            }
            if op == BooleanOperation::Union {
                let bounds = compile_body_facts(&solid, tol).bounds;
                assert_eq!(
                    bounds,
                    [[-10.; 3], [10. + centre.x, 10. + centre.y, 10. + centre.z]]
                );
            }
        }
    }
}

#[test]
fn moving_a_lens_preserves_both_caps_and_their_shared_rim() {
    let lens = general_fuse(
        &sphere_ball(Point3::default(), 1.),
        &sphere_ball(Point3::new(0., 0., 1.), 1.),
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("two spherical caps")
    .body;
    for offset in [0., 1e6, 1e9] {
        let moved = lens.translated([offset; 3]);
        let mesh = tessellate(&moved, moved.tolerance).expect("translated lens");
        assert!(is_closed(&mesh));
        let volume = cadio_kernel::tessellate::mesh_volume(&mesh);
        assert!(
            (volume - 5. * PI / 12.).abs() < 0.002,
            "offset {offset}: {volume}"
        );
    }
}

#[test]
fn paired_spherical_moments_match_independent_disk_sections() {
    // In a horizontal slice the larger disk changes at z = (100 + 100 - 144) / 20.
    // The cross-section moments are quartics, so three Gauss stations suffice.
    let a = sphere_ball(Point3::default(), 10.);
    let b = sphere_ball(Point3::new(0., 0., 10.), 12.);
    let left_a = (-10., 2.8, 10., 0.);
    let left_b = (-2., 2.8, 12., 10.);
    for (op, first, second) in [
        (BooleanOperation::Union, left_a, (2.8, 22., 12., 10.)),
        (BooleanOperation::Intersection, left_b, (2.8, 10., 10., 0.)),
        (BooleanOperation::Removal, left_a, left_b),
    ] {
        let body = general_fuse(&a, &b, op, Tolerance::default())
            .expect("unequal spherical supports")
            .body;
        let (mut volume, mut moment, mut axial, mut across) = (0., 0., 0., 0.);
        let sign = if op == BooleanOperation::Removal {
            -1.
        } else {
            1.
        };
        for ((low, high, r, z0), sign) in [(first, 1.), (second, sign)] {
            let t = 0.6_f64.sqrt();
            for (node, weight) in [(-t, 5. / 9.), (0., 8. / 9.), (t, 5. / 9.)] {
                let z = (low + high + node * (high - low)) / 2.;
                let r2 = r * r - (z - z0).powi(2);
                let m = sign * PI * r2 * (high - low) * weight / 2.;
                volume += m;
                moment += m * z;
                axial += m * r2 / 2.;
                across += m * (r2 / 4. + z * z);
            }
        }
        let value = mass::moments(&body).expect("cap moments");
        assert!(
            (value.centroid.z - moment / volume).abs() < 1e-9,
            "{op:?} {:?}",
            value.centroid
        );
        assert!((value.inertia[2][2] - axial).abs() < 1e-7, "{op:?}");
        assert!(
            (value.inertia[0][0] - across + moment * moment / volume).abs() < 1e-7,
            "{op:?}"
        );
    }
}

#[test]
fn editing_either_support_preserves_the_material_side_of_a_closed_section() {
    use cadio_kernel::direct::{move_faces, offset_faces};

    let a = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let b = sphere_ball(Point3::new(0., 0., 1.), 1.);
    let cap = |r: f64, h: f64| PI * h * h * (r - h / 3.);
    for (left, right) in [(&a, &b), (&b, &a)] {
        let solid = general_fuse(left, right, BooleanOperation::Union, Tolerance::default())
            .expect("joined caps")
            .body;
        let upper = solid.shells[0].faces.iter().find(|face|
            matches!(solid.surface(face.surface), Some(SurfaceDef::Sphere { centre, .. }) if centre.z > 0.5)
        ).expect("upper support").id;
        let grown = offset_faces(&solid, &[upper], 0.2).expect("unequal radii");
        assert_solid(&grown, "offset cap");
        // The section lies at z = (1² + 1² - 1.2²) / 2 = 0.28.
        assert!((weigh(&grown) - cap(1., 1.28) - cap(1.2, 1.92)).abs() < 1e-7);

        // Rotate the centre line past 90 degrees. Choosing the nearest
        // normal would turn a union into its intersection.
        let moved = move_faces(&solid, &[upper], vector(0.3, 0., -1.4)).expect("moved support");
        assert_solid(&moved, "moved cap");
        assert!((weigh(&moved) - 2. * cap(1., 1.25)).abs() < 1e-7);
        assert!(move_faces(&solid, &[upper], vector(0., 0., -1.)).is_err());
        assert!(offset_faces(&solid, &[upper], 1.1).is_err());
    }
}

#[test]
fn tilting_a_cap_plane_reorients_its_circle_and_seam() {
    let sphere = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let block = boxed(Point3::new(0., 0., 2.25), vector(4., 4., 4.));
    let cap = general_fuse(
        &sphere,
        &block,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("capped sphere")
    .body;
    let flat = cap.shells[0]
        .faces
        .iter()
        .find(|face| matches!(cap.surface(face.surface), Some(SurfaceDef::Plane { .. })))
        .expect("planar cut");
    let axis = vector(0.6, 0., 0.8);
    let origin = Point3::new(0.15, 0., 0.2);
    let plane = SurfaceDef::plane(origin, axis * -flat.sense.sign());
    let tilted =
        cadio_kernel::direct::replace_face(&cap, flat.id, plane, flat.sense).expect("tilted cut");
    assert_solid(&tilted, "tilted cap");
    assert!((weigh(&tilted) - PI * 0.75 * 0.75 * 0.75).abs() < 1e-7);
}

#[test]
fn a_plane_through_the_poles_keeps_its_cut_in_either_order() {
    let cube = boxed(Point3::default(), vector(6., 6., 6.));
    let ball = shared_rim_ball(Point3::new(3., 0., 0.), 1.5);
    for (a, b) in [(&cube, &ball), (&ball, &cube)] {
        let cut = general_fuse(
            a,
            b,
            BooleanOperation::Intersection,
            Tolerance::for_scale(20.),
        )
        .expect("cut along a meridian");
        validate(&cut.body).expect("valid half-ball");
        assert_eq!(cut.body.shells.len(), 1);
    }
}

// Subtract the two sphere equations to obtain the section plane, then
// measure position and coverage on the resulting semicircle in both orders.
fn check_semicircle(centre: Point3, scale: f64, d: f64, degrees: f64) {
    let (s, c) = degrees.to_radians().sin_cos();
    let sphere = SurfaceDef::sphere(centre, 3. * scale);
    let cap = SurfaceDef::Nurbs(Box::new(hemisphere_at(
        1.5 * scale,
        true,
        centre + vector(scale * d * c, scale * d * s, 0.),
    )));
    let tol = Tolerance::for_scale(20. * scale);
    let sd = Domain::new(0., TAU, 0., FRAC_PI_2);
    let cd = Domain::new(0., 1., 0., 1.);
    let x = (9. + d * d - 2.25) / (2. * d);
    let radius = scale * (9. - x * x).sqrt();
    check_upper_arc(
        (&sphere, sd),
        (&cap, cd),
        centre + vector(scale * x * c, scale * x * s, 0.),
        vector(c, s, 0.),
        radius,
        tol,
    );
}

/// Both lifts must cover the same semicircle exactly once, even when
/// a trace ends at a singularity of one chart.
fn check_upper_arc(
    left: (&SurfaceDef, Domain),
    right: (&SurfaceDef, Domain),
    centre: Point3,
    normal: Vector3,
    radius: f64,
    tol: Tolerance,
) {
    use cadio_kernel::ssi::{SsiOutcome, intersect_surfaces};
    for ((a, da), (b, db)) in [(left, right), (right, left)] {
        let SsiOutcome::Transverse { branches } =
            intersect_surfaces(a, da, b, db, tol).expect("transverse cut")
        else {
            panic!("missing semicircle")
        };
        let mut arcs = Vec::new();
        for branch in branches {
            assert!(!branch.closed);
            let (mut low, mut high) = (PI, 0_f64);
            let mut last = None;
            let mut sweep = 0.;
            check_section(&branch, a, b, tol, |p| {
                let q = p - centre;
                let y = q.y * normal.x - q.x * normal.y;
                let angle = q.z.abs().atan2(y);
                low = low.min(angle);
                high = high.max(angle);
                if let Some(prev) = last.replace(angle) {
                    sweep += (angle - prev).abs();
                }
                q.z >= -tol.linear() && q.dot(normal).hypot(y.hypot(q.z) - radius) <= tol.linear()
            });
            assert!(
                (sweep - (high - low)).abs() * radius <= tol.linear(),
                "backtracking"
            );
            arcs.push((low, high));
        }
        arcs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut end = 0.;
        for (low, high) in arcs {
            assert!(
                (low - end).abs() * radius <= tol.linear(),
                "gap or overlap between {end} and {low}"
            );
            end = high;
        }
        assert!((PI - end).abs() * radius <= tol.linear(), "incomplete arc");
    }
}

#[test]
fn a_plane_cut_on_the_seam_runs_all_the_way_to_the_pole() {
    let centre = Point3::new(0., 3., 0.);
    let normal = vector(0., 1., 0.);
    let plane = SurfaceDef::Plane {
        origin: centre,
        normal,
    };
    for radius in [0.75, 1., 1.5] {
        let cap = SurfaceDef::Nurbs(Box::new(hemisphere_at(radius, true, centre)));
        check_upper_arc(
            (&plane, Domain::new(-3., 3., -3., 3.)),
            (&cap, Domain::new(0., 1., 0., 1.)),
            centre,
            normal,
            radius,
            Tolerance::for_scale(20.),
        );
    }
}

#[test]
fn an_offset_cut_passes_the_pole_without_snapping_to_it() {
    let centre = Point3::new(-4.8, 1.35, -0.75);
    let normal = vector(0., -1., 0.);
    // The section crosses a full-multiplicity support knot near the
    // tip. Its image in the chart turns sharply but the arc stays smooth.
    for (radius, offset) in [(1.9_f64, 0.004_f64), (1.5, -0.0005)] {
        let origin = centre + vector(0., offset, 0.);
        let plane = SurfaceDef::Plane { origin, normal };
        // Degree elevation preserves the surface while changing the
        // multiplicity of each internal break from two to three.
        let patch = hemisphere_at(radius, true, centre);
        let elevated = cadio_kernel::nurbs_ops::elevate_surface_degree_u(&patch, 1).unwrap();
        for support in [patch, elevated] {
            let cap = SurfaceDef::Nurbs(Box::new(support));
            check_upper_arc(
                (&plane, Domain::new(-3., 3., -3., 3.)),
                (&cap, Domain::new(0., 1., 0., 1.)),
                origin,
                normal,
                (radius.powi(2) - offset.powi(2)).sqrt(),
                Tolerance::for_scale(20.),
            );
        }
    }
}

#[test]
fn a_section_near_a_pole_follows_both_charts_between_march_samples() {
    check_semicircle(Point3::default(), 1., 2.7, 0.);
    check_semicircle(
        Point3::new(-42., 17., 103.),
        0.46,
        6.75_f64.sqrt() - 0.002,
        65.,
    );
}

#[test]
fn a_section_through_a_collapsed_row_traces_each_quadrant_once() {
    check_semicircle(Point3::default(), 1., 6.75_f64.sqrt(), 0.);
}

#[test]
fn a_shallow_crossing_stays_on_the_section_circle_in_both_orders() {
    check_semicircle(Point3::default(), 1., 4.39, 117.);
}

#[test]
fn a_closed_knot_interval_still_stops_at_each_seam_image() {
    let centre = Point3::new(-42., 17., 103.);
    check_semicircle(centre, 0.2, 1.93, 23.);
    check_semicircle(centre, 8., 6.75_f64.sqrt(), 76.);
}

/// Close two equal spherical caps on one exact circle. One support is a
/// rational hemisphere. Reversing its rows moves the pole to the low V end.
fn tilted_lens(axis: Vector3, high: bool) -> Body {
    let centre = Point3::new(-42., 17., 103.);
    let mut lens = sphere_ball(centre, 1.);
    let mut patch = hemisphere_at(1., true, centre);
    if !high {
        reverse_latitudes(&mut patch);
    }
    lens.surfaces[0] = SurfaceDef::nurbs(patch);
    lens.surfaces.push(SurfaceDef::Sphere {
        centre: centre + axis * 1.8,
        radius: 1.,
    });
    let faces = &mut lens.shells[0].faces;
    if high {
        faces[0].domain = Some(Domain::new(0., 1., 0., 1.));
    } else {
        faces[0].sense = Sense::Reversed;
    }
    faces[1].surface = SurfaceRef(1);
    lens.curves[0] = CurveDef::Circle {
        centre: centre + axis * 0.9,
        radius: 0.19_f64.sqrt(),
        normal: axis,
        start: 0.,
        span: TAU,
    };
    lens.vertices[0].point = lens.curves[0].point_at(0.);
    lens
}

#[test]
fn tilted_caps_keep_the_same_volume_across_a_closed_spline_seam() {
    let volume = 2. * PI * 0.1_f64.powi(2) * (1. - 0.1 / 3.);
    for x in [0.6, -0.6] {
        let lens = tilted_lens(vector(x, 0., 0.8), true);
        validate(&lens).expect("a closed solid with positive volume");
        let mesh = tessellate(&lens, lens.tolerance).unwrap();
        assert!(is_closed(&mesh));
        assert!((cadio_kernel::tessellate::mesh_volume(&mesh) / volume - 1.).abs() < 0.002);
        assert!((mass::try_volume(&lens).unwrap() - volume).abs() < 1e-7);
        assert!((mass::try_area(&lens).unwrap() - 0.4 * PI).abs() < 1e-7);
    }
}

#[test]
fn a_winding_spline_trim_encloses_the_pole_and_excludes_the_other_side() {
    use cadio_kernel::classify::PreparedRayFace;

    let centre = Point3::new(-42., 17., 103.);
    let axis = vector(0.25, 0., 0.9375_f64.sqrt());
    for high in [true, false] {
        let lens = tilted_lens(axis, high);
        let face = &lens.shells[0].faces[0];
        let surface = &lens.surfaces[0];
        let trim = PreparedRayFace::new(&lens, face, lens.tolerance).unwrap();
        // The two spheres meet in the plane 0.9 from the centre along the axis.
        for u in [0., 0.25, 0.5, 0.75, 1.] {
            for v in [0.1, 0.35, 0.65, 0.9] {
                let point = surface.eval(u, v).point;
                let inside = (point - centre).dot(axis) > 0.9;
                assert_eq!(trim.contains_uv((u, v)), inside, "({u}, {v}), high={high}");
            }
        }
        let near_pole = vector(0.02, 0.01, 1.);
        assert!(!trim.hits(centre, near_pole).is_empty());
        assert!(trim.hits(centre, vector(-0.8, 0., 0.6)).is_empty());
    }
}

/// Preserve the same geometry on non-unit knot intervals. Interchanging
/// the two axes reverses the parameter normal, so turn the face over too.
fn reframe_lens(lens: &mut Body, swap: bool) {
    fn transposed<T: Copy>(net: &[Vec<T>]) -> Vec<Vec<T>> {
        (0..net[0].len())
            .map(|j| net.iter().map(|row| row[j]).collect())
            .collect()
    }
    let SurfaceDef::Nurbs(patch) = &mut lens.surfaces[0] else {
        panic!("rational cap")
    };
    for u in &mut patch.knots_u {
        *u = 11. + 4. * *u;
    }
    for v in &mut patch.knots_v {
        *v = -2. + 5. * *v;
    }
    let face = &mut lens.shells[0].faces[0];
    if swap {
        **patch = NurbsSurface::new(
            patch.degree_v,
            patch.degree_u,
            transposed(&patch.control),
            transposed(&patch.weights),
            patch.knots_v.clone(),
            patch.knots_u.clone(),
        )
        .expect("transposed patch");
        face.sense = face.sense.flipped();
    }
    let ([u0, u1], [v0, v1]) = patch.domain();
    face.domain = Some(Domain::new(u0, u1, v0, v1));
}

#[test]
fn a_trim_crossing_the_pole_preserves_mesh_orientation_and_volume() {
    let centre = Point3::new(-42., 17., 103.);
    // At z = 0.9 the trim plane passes through the collapsed row. Tilting
    // either way moves the pole inside or outside without changing the lens.
    for (z, start_at_pole) in [
        (0.8999_f64, false),
        (0.9, false),
        (0.9, true),
        (0.9001, false),
    ] {
        let axis = vector((1. - z * z).sqrt(), 0., z);
        for high in [true, false] {
            for swap in [false, true] {
                let mut lens = tilted_lens(axis, high);
                if start_at_pole {
                    // Move just the start of the same full circle. The pole
                    // cannot supply a unique longitude for the first sample.
                    let CurveDef::Circle {
                        centre: origin,
                        normal,
                        start,
                        ..
                    } = &mut lens.curves[0]
                    else {
                        panic!("circle")
                    };
                    *start = CurveDef::angle_of(*origin, *normal, centre + vector(0., 0., 1.));
                    lens.vertices[0].point = lens.curves[0].point_at(0.);
                }
                reframe_lens(&mut lens, swap);
                check_lens_mesh(&lens);
            }
        }
    }
}

#[test]
fn a_short_knot_span_can_cover_a_whole_quadrant() {
    for x in [-0.12_f64, -0.6] {
        let axis = vector(x, 0., (1. - x * x).sqrt());
        for swap in [false, true] {
            let mut lens = tilted_lens(axis, true);
            let SurfaceDef::Nurbs(patch) = &mut lens.surfaces[0] else {
                panic!("rational cap")
            };
            // The four Bézier arcs meet at double knots. Moving their
            // stations changes parameter speed while preserving the sphere.
            for (i, t) in [0.26, 0.27, 0.65].into_iter().enumerate() {
                patch.knots_u[3 + 2 * i..5 + 2 * i].fill(t);
            }
            reframe_lens(&mut lens, swap);
            check_lens_mesh(&lens);
        }
    }
}

fn check_lens_mesh(lens: &Body) {
    use cadio_kernel::tessellate::{mesh_volume, tessellate_faces};
    let centre = Point3::new(-42., 17., 103.);
    let volume = 2. * PI * 0.1_f64.powi(2) * (1. - 0.1 / 3.);
    let faces = tessellate_faces(lens, lens.tolerance).expect("mesh across a pole");
    for t in &faces[0].1 {
        assert!(
            (t.b - t.a).cross(t.c - t.a).dot(t.a - centre) > 0.,
            "folded cap"
        );
    }
    let mesh = faces
        .into_iter()
        .flat_map(|(_, tris)| tris)
        .collect::<Vec<_>>();
    assert!(is_closed(&mesh));
    let relative = mesh_volume(&mesh) / volume - 1.;
    assert!(relative.abs() < 0.002, "relative volume error {relative}");
}
