use super::*;

#[test]
fn winding_cuts_and_side_holes_select_the_same_material_in_either_order() {
    let centre = Point3::new(20., -30., 7.);
    let pin = cylinder(centre, vector(0., 0., 1.), 3., 12.);
    let shaft = cylinder(centre, vector(1., 0., 0.), 5., 12.);
    // Cross sections at y = 3 sin(t) are rectangles with sides
    // 6 cos(t) and 2 sqrt(25 - 9 sin²(t)). Independent midpoint integral.
    let step = FRAC_PI_2 / 1024.;
    let common = (0..1024)
        .map(|k| {
            let (s, c) = ((k as f64 + 0.5) * step).sin_cos();
            72. * c * c * (25. - 9. * s * s).sqrt() * step
        })
        .sum::<f64>();
    let tol = Tolerance::default();
    for (a, b, volume) in [(&pin, &shaft, 108. * PI), (&shaft, &pin, 300. * PI)] {
        for (op, expected) in [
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
