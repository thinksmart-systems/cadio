use super::*;

// At fixed y the two strips overlap in a parallelogram of area
// width_a * width_b / sin(angle). Integrate with a cosine substitution.
// The cylinders extend past the intersection in both directions.
fn common_volume(a: f64, b: f64, offset: f64, sin: f64) -> f64 {
    let (lo, hi) = ((-a).max(offset - b), a.min(offset + b));
    let half = (hi - lo) / 2.;
    let step = PI / 2048.;
    (0..2048)
        .map(|k| {
            let (s, c) = ((k as f64 + 0.5) * step).sin_cos();
            let y = (lo + hi) / 2. + half * c;
            let width = |r: f64, y: f64| 2. * (r * r - y * y).sqrt();
            width(a, y) * width(b, y - offset) * half * s * step / sin
        })
        .sum()
}

#[test]
fn crossing_bores_remove_the_same_material_in_either_order() {
    let tol = Tolerance::for_scale(40.);
    let centre = Point3::default();
    let block = boxed(centre, vector(40., 40., 40.));
    let first = cylinder(centre, vector(0., 0., 1.), 3., 100.);
    let second = cylinder(Point3::new(0., 4., 0.), vector(1., 0., 0.), 5., 100.);
    let expected = 64000. - 40. * PI * (9. + 25.) + common_volume(3., 5., 4., 1.);
    for (a, b) in [(&first, &second), (&second, &first)] {
        let drill = |base: &Body, tool: &Body| {
            general_fuse(base, tool, BooleanOperation::Removal, tol)
                .expect("drilled solid")
                .body
        };
        let body = drill(&drill(&block, a), b);
        assert_solid(&body, "interior trims on both bore walls");
        let volume = mass::try_volume(&body).expect("signed material");
        assert!((volume - expected).abs() < 1e-4, "{volume} vs {expected}");
    }
}

#[test]
fn winding_cuts_and_side_holes_select_the_same_material_in_either_order() {
    let centre = Point3::new(20., -30., 7.);
    let pin = cylinder(centre, vector(0., 0., 1.), 3., 12.);
    let shaft = cylinder(centre, vector(1., 0., 0.), 5., 12.);
    let common = common_volume(3., 5., 0., 1.);
    let tol = Tolerance::default();
    for (a, b, volume) in [(&pin, &shaft, 108. * PI), (&shaft, &pin, 300. * PI)] {
        for (op, expected) in [
            (BooleanOperation::Intersection, common),
            (BooleanOperation::Union, 408. * PI - common),
            (BooleanOperation::Removal, volume - common),
        ] {
            let result = general_fuse(a, b, op, tol).unwrap();
            assert_solid(&result.body, "crossing cylinders");
            let measured = mass::try_volume(&result.body).unwrap();
            assert!(
                (measured - expected).abs() < 1e-4,
                "{op:?}: {measured} vs {expected}"
            );
            if op == BooleanOperation::Intersection {
                assert!(
                    result.journal.changes().iter().any(|change| matches!(
                        change,
                        cadio_model::TopologyChange::Deleted { .. }
                    ))
                );
                let replay = general_fuse(a, b, op, tol).unwrap();
                assert_eq!(result.journal, replay.journal);
                assert_eq!(result.body, replay.body);
            }
        }
    }
}

#[test]
fn end_caps_bound_two_short_crossing_cylinders() {
    let centre = Point3::new(0., 0., 0.);
    let a = cylinder(centre, vector(0., 0., 1.), 5., 2.);
    let b = cylinder(centre, vector(1., 0., 0.), 5., 2.);
    // For |x|,|z| <= 1 the height is 2 sqrt(25 - max(x²,z²)).
    let expected = 16. / 3. * (125. - 24_f64.powf(1.5));
    for (left, right) in [(&a, &b), (&b, &a)] {
        for (op, volume) in [
            (BooleanOperation::Intersection, expected),
            (BooleanOperation::Union, 100. * PI - expected),
            (BooleanOperation::Removal, 50. * PI - expected),
        ] {
            let result = general_fuse(left, right, op, Tolerance::default()).unwrap();
            assert_solid(&result.body, "clipped by four end caps");
            let measured = weigh(&result.body);
            assert!(
                (measured - volume).abs() < 1e-4,
                "{op:?}: {measured} vs {volume}"
            );
        }
    }
}

#[test]
fn disjoint_finite_cylinders_do_not_share_their_supports_intersection() {
    let a = cylinder(Point3::new(0., 0., 20.), vector(0., 0., 1.), 5., 12.);
    let b = cylinder(Point3::new(0., 0., 0.), vector(1., 0., 0.), 5., 12.);
    for (left, right) in [(&a, &b), (&b, &a)] {
        let common = general_fuse(
            left,
            right,
            BooleanOperation::Intersection,
            Tolerance::default(),
        );
        assert!(
            cadio_kernel::interference::exact_interference(left, right, Tolerance::default())
                .unwrap()
                .is_none()
        );
        assert!(
            common.is_err(),
            "disjoint solids shared {:?} mm3",
            common.as_ref().ok().map(|r| weigh(&r.body))
        );
    }
}

#[test]
fn a_perpendicular_pin_inside_a_bore_shares_no_material() {
    let centre = Point3::new(0., 0., 0.);
    let block = boxed(centre, vector(20., 20., 10.));
    let tool = cylinder(centre, vector(0., 0., 1.), 4., 16.);
    let pin = cylinder(centre, vector(1., 0., 0.), 1., 2.);
    let tol = Tolerance::default();
    let drilled = general_fuse(&block, &tool, BooleanOperation::Removal, tol)
        .unwrap()
        .body;
    for (left, right) in [(&drilled, &pin), (&pin, &drilled)] {
        let common = general_fuse(left, right, BooleanOperation::Intersection, tol);
        assert!(
            cadio_kernel::interference::exact_interference(left, right, Tolerance::default())
                .unwrap()
                .is_none()
        );
        assert!(
            common.is_err(),
            "a bore is empty, found {:?} mm3",
            common.as_ref().ok().map(|r| weigh(&r.body))
        );
    }
}

/// With no planar cap the two walks of a closed component are still
/// topologically equivalent. On a torus one encloses the rest of the
/// entire support surface instead of the intended small patch.
#[test]
fn curved_cells_walk_the_material_side_regardless_of_operand_order() {
    let centre = Point3::new(0., 0., 0.);
    let ring = torus(centre, 6., 2.);
    let tol = Tolerance::for_scale(20.);
    for (offset, radius) in [(0., 6.), (6., 1.)] {
        let tool = cylinder(Point3::new(offset, 0., 0.), vector(0., 0., 1.), radius, 8.);
        for (a, b) in [(&ring, &tool), (&tool, &ring)] {
            let result = general_fuse(a, b, BooleanOperation::Intersection, tol)
                .expect("intersection")
                .body;
            validate(&result).expect("valid solid");
            let mut found = false;
            for face in result.shells.iter().flat_map(|s| &s.faces) {
                let surface = result.surface(face.surface).unwrap();
                if !matches!(surface, SurfaceDef::Torus { .. }) {
                    continue;
                }
                found = true;
                // On these small patches the oriented 3D boundary area
                // must point toward the outside of the torus.
                let rim = face.outer_loop().unwrap();
                let area = mass::loop_vector_area(&result, rim);
                let uv = rim.coedges[0].pcurve_at(0.5).unwrap();
                let normal = surface.eval(uv.x, uv.y).normal;
                assert!(
                    area.dot(normal) > 0.,
                    "inverted toroidal face {} at {offset}",
                    face.id
                );
            }
            assert!(found, "intersection lost the toroidal wall");
        }
    }
}

#[test]
fn inclined_and_offset_crossings_bound_the_whole_intersection() {
    let centre = Point3::new(20., -30., 7.);
    let a = cylinder(centre, vector(0., 0., 1.), 5., 32.);
    for (degrees, offset) in [(60_f64, 0.), (90., 1.)] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let b = cylinder(
            centre + vector(0., offset, 0.),
            vector(sin, 0., cos),
            5.,
            32.,
        );
        let expected = common_volume(5., 5., offset, sin);
        for (one, two) in [(&a, &b), (&b, &a)] {
            let common = general_fuse(
                one,
                two,
                BooleanOperation::Intersection,
                Tolerance::default(),
            )
            .unwrap()
            .body;
            assert_solid(&common, "both branches stay on the finite walls");
            let volume = weigh(&common);
            assert!((volume - expected).abs() < 1e-4, "{volume} vs {expected}");
        }
    }
}

/// A tapered cutter opens a slot at the edge of the plate. The cuts at
/// the side are sloped curves. Joining the ends of the two circular rims
/// with straight segments drops the edges shared with the side plane.
#[test]
fn a_drafted_cut_keeps_the_side_trims_and_the_seam_in_either_order() {
    use BooleanOperation::{Intersection, Removal, Union};
    let origin = Point3::new(0., 0., 0.);
    let up = vector(0., 0., 1.);
    let plate = boxed(origin, vector(20., 18., 6.));
    let tool = cylinder(origin, up, 3., 12.);
    let wall = tool.shells[0]
        .faces
        .iter()
        .find(|f| matches!(tool.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .expect("wall");
    let neutral = Plane::new(origin, up, vector(1., 0., 0.));
    let tapered = cadio_kernel::draft::draft_faces(
        &tool,
        &[wall.id],
        neutral,
        up,
        (-1_f64 / 6.).atan(),
        tool.tolerance,
    )
    .expect("draft")
    .body;
    let tol = Tolerance::for_scale(20.);
    for offset in [1_f64, 3.] {
        // Integrate the area of the disk left of x=offset on each
        // horizontal plane. At offset 3 only the upper rim is cut.
        let dz = 6. / 4096.;
        let overlap = (0..4096)
            .map(|k| {
                let z = -3. + (f64::from(k) + 0.5) * dz;
                let r = 3. + z / 6.;
                let x = offset.min(r);
                ((PI - (x / r).acos()) * r * r + x * (r * r - x * x).sqrt()) * dz
            })
            .sum::<f64>();
        let tool = tapered.translated([10. - offset, 0., 0.]);
        for (a, b, stock) in [(&plate, &tool, 2160.), (&tool, &plate, 112. * PI)] {
            for (op, expected) in [
                (Intersection, overlap),
                (Removal, stock - overlap),
                (Union, 2160. + 112. * PI - overlap),
            ] {
                let result = general_fuse(a, b, op, tol).expect("bounded cut").body;
                validate(&result).expect("valid solid");
                let mesh = tessellate(&result, tol).expect("trimmed wall");
                assert!(is_closed(&mesh), "open {op:?} at {offset} from {stock}");
                let v = mass::try_volume(&result).expect("volume");
                let measured = cadio_kernel::tessellate::mesh_volume(&mesh);
                assert!((v - expected).abs() < 2e-5, "{op:?}: {v} vs {expected}");
                assert!(
                    (measured - expected).abs() < expected * 0.001,
                    "{op:?}: {measured} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn both_periods_preserve_the_same_trimmed_patch_and_its_boundary() {
    use cadio_kernel::classify::point_in_face_uv;
    let ring = torus(Point3::default(), 6., 2.);
    for face in &ring.shells[0].faces {
        let d = face.domain.unwrap();
        let u = (d.u0 + d.u1) * 0.5;
        let v = (d.v0 + d.v1) * 0.5;
        for (du, dv) in [(0., 0.), (0., -TAU), (TAU, TAU), (-2. * TAU, 3. * TAU)] {
            let inside = |x, y| point_in_face_uv(&ring, face, (x + du, y + dv), ring.tolerance);
            assert!(inside(u, v), "interior {d:?} offset {du} {dv}");
            assert!(inside(u, d.v0), "shared rim {d:?} offset {du} {dv}");
            assert!(!inside(u, v + PI), "opposite half");
            assert!(!inside(u + PI, v), "opposite quadrant");
        }
    }
}

#[test]
fn each_inverted_tube_crown_belongs_to_one_torus_patch() {
    use cadio_kernel::classify::point_in_face_uv;
    let centre = Point3::new(14., -23., -5.);
    let ring = torus(centre, 13.25, 1.125);
    let surface = &ring.surfaces[0];
    // These points are halfway between the meridians and the two equators.
    // The inverse may return a different turn from the one stored on the face.
    let d = 13.25 / SQRT_2;
    for x in [-d, d] {
        for y in [-d, d] {
            for z in [-1.125, 1.125] {
                let point = centre + vector(x, y, z);
                let uv = surface.invert(point, None, 1e-8).expect("on the torus");
                let matches = ring.shells[0]
                    .faces
                    .iter()
                    .filter(|face| point_in_face_uv(&ring, face, uv, ring.tolerance))
                    .count();
                assert_eq!(matches, 1, "{point:?} mapped to {uv:?}");
            }
        }
    }
}

/// The two rims of the bore each comprise four separately clipped arcs.
/// Rounding their chord counts can give the rims different lengths.
#[test]
fn coaxial_bore_keeps_every_arc_sample_in_either_order() {
    use BooleanOperation::{Intersection, Removal, Union};
    let centre = Point3::new(0., 0., 0.);
    let ring = torus(centre, 6., 2.);
    let shaft = cylinder(centre, vector(0., 0., 1.), 6., 8.);
    let tol = Tolerance::for_scale(20.);
    let full = 48. * PI * PI;
    let stock = 288. * PI;
    // Integrate 4πρ sqrt(4 - (ρ-6)²) from ρ=4 to ρ=6.
    let overlap = full / 2. - 32. * PI / 3.;
    for (a, b, left) in [(&shaft, &ring, stock), (&ring, &shaft, full)] {
        for (op, volume) in [
            (Intersection, overlap),
            (Removal, left - overlap),
            (Union, full + stock - overlap),
        ] {
            let body = general_fuse(a, b, op, tol).expect("ring cut").body;
            validate(&body).expect("solid");
            let measured = mass::try_volume(&body).expect("volume");
            assert!(
                (measured - volume).abs() < 1e-6,
                "{op:?}: {measured} vs {volume}"
            );
            let mesh = tessellate(&body, tol).expect("wall");
            assert!(is_closed(&mesh), "open {op:?} from {left}");
            let v = cadio_kernel::tessellate::mesh_volume(&mesh);
            assert!(
                (v - volume).abs() < volume * 0.01,
                "{op:?}: {v} vs {volume}"
            );
        }
    }
}

#[test]
fn dense_concave_trims_keep_the_ring_interior() {
    let origin = Point3::new(0., 0., 0.);
    let ring = torus(origin, 6., 2.);
    let slice = boxed(Point3::new(5.5, 0., 0.), vector(10., 20., 6.));
    let bore = cylinder(Point3::new(6., 0., 0.), vector(0., 0., 1.), 1., 8.);
    let tol = Tolerance::for_scale(20.);
    for (tool, op) in [
        (&slice, BooleanOperation::Intersection),
        (&bore, BooleanOperation::Removal),
    ] {
        let result = general_fuse(&ring, tool, op, tol).unwrap().body;
        validate(&result).unwrap();
        let mesh = tessellate(&result, tol).unwrap();
        assert!(is_closed(&mesh), "{op:?}");
        let measured = cadio_kernel::tessellate::mesh_volume(&mesh);
        let expected = mass::try_volume(&result).unwrap();
        assert!(
            (measured - expected).abs() < expected * 0.001,
            "{op:?}: {measured} vs {expected}"
        );
    }
}

/// STEP can describe a trimmed periodic surface entirely through its
/// 3D edges. The two halves of the tube share the same latitude circles,
/// so their vertices alone cannot tell which half was intended.
#[test]
fn a_closed_wire_bounds_the_same_patch_without_a_stored_parameter_box() {
    let tol = Tolerance::for_scale(20.);
    let origin = Point3::new(0., 0., 0.);
    let mut ring = torus(origin, 6., 2.);
    for face in &mut ring.shells[0].faces {
        face.domain = None;
    }
    validate(&ring).expect("closed input");
    let shaft = cylinder(origin, vector(0., 0., 1.), 6., 8.);
    let expected = 24. * PI * PI - 32. * PI / 3.;
    for (a, b) in [(&ring, &shaft), (&shaft, &ring)] {
        let common = general_fuse(a, b, BooleanOperation::Intersection, tol)
            .expect("intersection")
            .body;
        validate(&common).expect("closed intersection");
        let v = mass::try_volume(&common).unwrap();
        assert!((v - expected).abs() < 2e-5, "{v} vs {expected}");
    }
}

/// Every radial shell contributes the height of the tube times the
/// circular arc admitted by the tool. Integrate that independent section
/// after a cosine substitution to resolve the ends of the interval.
#[test]
fn torus_sections_integrate_every_trim_span_in_either_order() {
    let tol = Tolerance::for_scale(20.);
    let origin = Point3::new(0., 0., 0.);
    let ring = torus(origin, 6., 2.);
    let slice = boxed(Point3::new(5.5, 0., 0.), vector(10., 20., 6.));
    let bore = cylinder(Point3::new(6., 0., 0.), vector(0., 0., 1.), 1., 8.);
    let step = PI / 4096.;
    // On the slice, a latitude contributes its arc times tube arc length.
    // The two branches of the planar end contribute their signed y dz.
    let sliced_area = (0..4096)
        .map(|i| {
            let cos = (step * (f64::from(i) + 0.5)).cos();
            let rho = 6. + 2. * cos;
            let arc = rho * (0.5 / rho).acos();
            let y = (rho * rho - 0.25).sqrt();
            8. * (arc + y * cos) * step
        })
        .sum::<f64>();
    for (tool, half) in [(&slice, 2.), (&bore, 1.)] {
        let expected = torus_overlap(half);
        for (a, b) in [(&ring, tool), (tool, &ring)] {
            let result = general_fuse(a, b, BooleanOperation::Intersection, tol)
                .unwrap()
                .body;
            validate(&result).expect("solid");
            if half == 2. {
                let area = mass::try_area(&result).expect("area");
                assert!((area - sliced_area).abs() < 2e-6, "{area} vs {sliced_area}");
            }
            let actual = mass::try_volume(&result).expect("volume");
            assert!((actual - expected).abs() < 2e-6, "{actual} vs {expected}");
        }
    }
}

fn torus_overlap(half: f64) -> f64 {
    let step = PI / 4096.;
    (0..4096)
        .map(|i| {
            let t = step * (f64::from(i) + 0.5);
            let rho = 6. + half * t.cos();
            let cos = if half == 2. {
                0.5 / rho
            } else {
                (rho * rho + 35.) / (12. * rho)
            };
            4. * rho * cos.acos() * (4. - (rho - 6.).powi(2)).sqrt() * half * t.sin() * step
        })
        .sum()
}

#[test]
fn both_seam_images_bound_the_native_ring_after_a_cut() {
    use BooleanOperation::{Intersection, Removal, Union};
    let tol = Tolerance::for_scale(20.);
    let ring = cadio_kernel::torus(6., 2., tol).unwrap();
    let slice = boxed(Point3::new(5.5, 0., 0.), vector(10., 20., 6.));
    let bore = cylinder(Point3::new(6., 0., 0.), vector(0., 0., 1.), 1., 8.);
    let volume = 48. * PI * PI;
    for (tool, size, overlap) in [
        (&slice, 1200., torus_overlap(2.)),
        (&bore, 8. * PI, torus_overlap(1.)),
    ] {
        for (a, b, left) in [(&ring, tool, volume), (tool, &ring, size)] {
            for (op, expected) in [
                (Intersection, overlap),
                (Removal, left - overlap),
                (Union, volume + size - overlap),
            ] {
                let body = general_fuse(a, b, op, tol).expect("closed cut").body;
                validate(&body).expect("solid");
                let exact = mass::try_volume(&body).expect("volume");
                assert!(
                    (exact - expected).abs() < 2e-5,
                    "{op:?}: {exact} vs {expected}"
                );
                let mesh = tessellate(&body, tol).unwrap();
                assert!(is_closed(&mesh));
                let measured = cadio_kernel::tessellate::mesh_volume(&mesh);
                assert!(
                    (measured - expected).abs() < expected * 1e-3,
                    "{op:?}: {measured} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn a_thin_overlap_keeps_both_walls_in_the_mesh() {
    let tol = Tolerance::default();
    let separation = 3.995_f64;
    let area = 8. * (separation / 4.).acos() - 0.5 * separation * (16. - separation.powi(2)).sqrt();
    for major in [6., 20., 50.] {
        let one = cadio_kernel::torus(major, 2., tol).unwrap();
        let two = cadio_kernel::torus(major + separation, 2., tol).unwrap();
        let expected = TAU * (major + separation / 2.) * area;
        for (a, b) in [(&one, &two), (&two, &one)] {
            let lens = general_fuse(a, b, BooleanOperation::Intersection, tol)
                .unwrap()
                .body;
            let mesh = tessellate(&lens, tol).unwrap();
            assert!(is_closed(&mesh));
            let measured = cadio_kernel::mesh_volume(&mesh);
            assert!(
                (measured - expected).abs() < expected * 1e-3,
                "{major}: {measured} vs {expected}"
            );
        }
    }
}

#[test]
fn a_through_bore_is_outside_the_remaining_periodic_wall() {
    let tol = Tolerance::for_scale(40.);
    for height in [12., 40., 400.] {
        let shaft = cylinder(Point3::default(), vector(0., 0., 1.), 5., height);
        let drill = cylinder(Point3::default(), vector(1., 0., 0.), 3., 40.);
        let body = general_fuse(&shaft, &drill, BooleanOperation::Removal, tol)
            .unwrap()
            .body;
        let wall = body.shells[0]
            .faces
            .iter()
            .find(|f| f.loops.iter().filter(|l| l.internal).count() == 2)
            .unwrap();
        let surface = body.surface(wall.surface).unwrap();
        for x in [-5., 5.] {
            for z in [-3.1, -2.9, 0., 2.9, 3.1] {
                let hit = surface
                    .closest_point(Point3::new(x, 0., z), None, tol.linear())
                    .unwrap();
                for u in [hit.u - TAU, hit.u, hit.u + TAU] {
                    assert_eq!(
                        cadio_kernel::classify::point_in_face_uv(&body, wall, (u, hit.v), tol),
                        z.abs() > 3.,
                        "height {height}, x {x}, z {z}, u {u}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_second_drill_splits_the_existing_opening_in_both_orders() {
    let stock = boxed(Point3::default(), vector(20., 16., 6.));
    let tool = |x, y| cylinder(Point3::new(x, y, 0.), vector(0., 0., 1.), 2., 10.);
    let first = tool(0., 0.);
    for (x, y) in [(2., 0.), (1.2, 1.6), (3.999, 0.)] {
        let second = tool(x, y);
        let d = x.hypot(y);
        let overlap = 8. * (d / 4.).acos() - d * (4. - d * d / 4.).sqrt();
        let wanted = 20. * 16. * 6. - 6. * (8. * PI - overlap);
        for (a, b) in [(&first, &second), (&second, &first)] {
            let drilled = cadio_kernel::boolean::cut(&stock, a).expect("first drill");
            let result = cadio_kernel::boolean::cut(&drilled, b).expect("overlapping drill");
            assert_solid(&result, "overlapping holes");
            let volume = mass::try_volume(&result).expect("drilled volume");
            assert!(
                (volume - wanted).abs() < 1e-7,
                "{x}, {y}: {volume} vs {wanted}"
            );
        }
    }
}

#[test]
fn a_section_along_the_seam_splits_the_wall_once() {
    let stock = boxed(Point3::default(), vector(20., 16., 6.));
    let tol = Tolerance::for_scale(20.);
    let half = 12. * PI;
    for (x, y) in [(10., 0.), (-10., 0.), (0., 8.), (0., -8.)] {
        let cutter = cylinder(Point3::new(x, y, 0.), vector(0., 0., 1.), 2., 10.);
        for (op, wanted) in [
            (BooleanOperation::Removal, 1920. - half),
            (BooleanOperation::Intersection, half),
        ] {
            let result = general_fuse(&stock, &cutter, op, tol).expect("half-round section");
            assert_solid(&result.body, &format!("half-round section {x} {y} {op:?}"));
            let volume = mass::try_volume(&result.body).expect("half-round volume");
            assert!((volume - wanted).abs() < 1e-7, "{x}, {y} {op:?}: {volume}");
        }
    }
}

#[test]
fn a_small_overlap_across_the_seam_opens_both_bore_walls() {
    let plate = boxed(Point3::default(), vector(20., 16., 6.));
    let drill = cadio_kernel::extrude(
        &Profile::circle(2.),
        Limit::offset(5.),
        Limit::offset(5.),
        Tolerance::default(),
    )
    .unwrap();
    let first = cadio_kernel::cut(&plate, &drill.translated([0., -1., 0.])).unwrap();
    let distance: f64 = 3.999;
    let next = drill.translated([0., distance - 1., 0.]);
    let body = cadio_kernel::cut(&first, &next).expect("overlapping through holes");
    assert_solid(&body, "one opening");
    let lens = 8. * (distance / 4.).acos() - 0.5 * distance * (16. - distance * distance).sqrt();
    let expected = 1920. - 6. * (8. * PI - lens);
    let actual = mass::try_volume(&body).expect("drilled volume");
    assert!((expected - actual).abs() < 1e-7, "{actual} vs {expected}");
}

#[test]
fn a_drill_cannot_leave_a_tangent_web() {
    for z in [0., 37.] {
        let stock = boxed(Point3::new(0., 0., z), vector(20., 16., 6.));
        let tool = |x, y| cylinder(Point3::new(x, y, z), vector(0., 0., 1.), 2., 10.);
        for (u, v) in [(1., 0.), (0., 1.), (0., -1.), (-1., 0.), (0.6, 0.8)] {
            let drilled = cadio_kernel::cut(&stock, &tool(-u, -v)).unwrap();
            for distance in [4.001, 4., 3.999] {
                let next = tool(u * (distance - 1.), v * (distance - 1.));
                let result = cadio_kernel::cut(&drilled, &next);
                if distance == 4. {
                    let err = result.expect_err("a shared line would pinch the stock");
                    assert!(err.to_string().contains("tangent"), "{err}");
                } else {
                    let body =
                        result.unwrap_or_else(|err| panic!("{u},{v} at {distance} mm: {err}"));
                    assert_solid(&body, "finite web or overlap");
                }
            }
        }
    }
}

#[test]
fn oblique_bore_rims_are_paired_along_the_axis() {
    let block = boxed(Point3::default(), vector(40., 40., 40.));
    let (sin, cos) = 75_f64.to_radians().sin_cos();
    let axis = vector(sin, 0., cos);
    let cutter = cylinder(Point3::new(0., 4., 0.), axis, 5., 100.);
    let tol = Tolerance::for_scale(40.);
    let drilled = general_fuse(&block, &cutter, BooleanOperation::Removal, tol)
        .expect("tilted through bore")
        .body;
    let expected = 64000. - 40. * PI * 25. / sin;
    let mesh = tessellate(&drilled, tol).expect("oblique cylinder");
    assert!(is_closed(&mesh));
    // Joining opposite rim points can leave a closed mesh with zero
    // signed wall contribution even though the solid is correct.
    assert!((mass::volume(&drilled) - expected).abs() < 1e-5);
    let actual = cadio_kernel::tessellate::mesh_volume(&mesh);
    assert!((actual - expected).abs() < 0.2, "{actual} vs {expected}");
}

#[test]
fn a_blind_drill_cannot_leave_a_short_tangent_web() {
    let stock = boxed(Point3::new(0., 0., 0.), vector(20., 16., 6.));
    let tool = |x, z| cylinder(Point3::new(x, 0., z), vector(0., 0., 1.), 2., 10.);
    let drilled = cadio_kernel::cut(&stock, &tool(-1., 0.)).unwrap();
    for depth in [0.01, 0.001] {
        for sign in [-1., 1.] {
            let z = sign * (8. - depth);
            let result = cadio_kernel::cut(&drilled, &tool(3., z));
            let Err(err) = result else {
                panic!("a {depth} mm tangent on side {sign} was accepted");
            };
            assert!(err.to_string().contains("tangent"), "{err}");
            let nearby = cadio_kernel::cut(&drilled, &tool(3.001, z)).expect("finite web");
            assert_solid(&nearby, "two holes with material between them");
            let v = mass::try_volume(&nearby).expect("blind hole volume");
            assert!((v - (1920. - 4. * PI * (6. + depth))).abs() < 1e-7, "{v}");
        }
    }
}

#[test]
fn partial_drill_lens_preserves_the_two_short_wall_edges() {
    let stock = boxed(Point3::new(0., 0., 0.), vector(20., 16., 6.));
    let tool = |x, z| cylinder(Point3::new(x, 0., z), vector(0., 0., 1.), 2., 10.);
    let drilled = cadio_kernel::cut(&stock, &tool(-1., 0.)).unwrap();
    for distance in [3.999_f64, 2.] {
        for depth in [5., 0.1, 0.01, 0.001] {
            for side in [-1., 1.] {
                let next = tool(distance - 1., side * (8. - depth));
                let body = cadio_kernel::cut(&drilled, &next).expect("overlapping blind hole");
                assert_solid(&body, "blind overlap");
                let overlap = 8. * (distance / 4.).acos()
                    - 0.5 * distance * (16. - distance * distance).sqrt();
                let expected = 1920. - 24. * PI - (4. * PI - overlap) * depth;
                let measured = mass::try_volume(&body).unwrap();
                assert!(
                    (measured - expected).abs() < 1e-6,
                    "{measured} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn a_bore_through_a_stepped_wall_walks_each_band_on_the_material_side() {
    let tol = Tolerance::default();
    let axis = vector(0., 0., 1.);
    let flange = boxed(Point3::new(0., 0., 3.), vector(34., 30., 6.));
    let boss = cylinder(Point3::new(0., 0., 12.), axis, 10., 16.);
    let stock = general_fuse(&flange, &boss, BooleanOperation::Union, tol)
        .expect("boss on a flange")
        .body;
    for direction in [axis, axis * -1.] {
        let tool = cylinder(Point3::new(0., 0., 10.), direction, 5., 24.);
        let part = general_fuse(&stock, &tool, BooleanOperation::Removal, tol)
            .expect("through bore")
            .body;
        validate(&part).expect("valid solid");
        let mut bands = 0;
        for face in part.shells.iter().flat_map(|s| &s.faces) {
            let Some(SurfaceDef::Cylinder { radius, .. }) = part.surface(face.surface) else {
                continue;
            };
            if (*radius - 5.).abs() > tol.linear() {
                continue;
            }
            let [a, b] = face.loops.as_slice() else {
                panic!("two rims on the bore");
            };
            let height = |rim: &Loop| {
                let edge = part.edge(rim.coedges[0].edge).expect("rim edge");
                part.vertex(edge.vertices[0]).expect("rim vertex").point.z
            };
            let (lower, upper) = if height(a) < height(b) {
                (a, b)
            } else {
                (b, a)
            };
            let area = |rim| mass::loop_vector_area(&part, rim).dot(axis);
            assert!((area(lower) + 25. * PI).abs() < 1e-8);
            assert!((area(upper) - 25. * PI).abs() < 1e-8);
            bands += 1;
        }
        assert!(bands >= 2, "the bore must exercise an intermediate rim");
    }
}
