//! A spherical patch's area and its share of a volume, against closed forms.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::sphere::{patch_area, patch_normal_integral, patch_volume_term};
use cadio_model::Point3;

#[test]
fn an_octant_is_an_eighth_of_the_sphere() {
    let r = 2.0;
    let corners = [
        Point3::new(r, 0.0, 0.0),
        Point3::new(0.0, r, 0.0),
        Point3::new(0.0, 0.0, r),
    ];
    let area = patch_area(Point3::new(0.0, 0.0, 0.0), r, &corners).expect("a patch");
    let eighth = 4.0 * std::f64::consts::PI * r * r / 8.0;
    assert!(
        (area - eighth).abs() < 1e-12,
        "an octant is {area}, and {eighth} by closed form"
    );
}

#[test]
fn a_meridian_wedge_is_the_angle_times_the_radius_squared() {
    // Two meridians from a pole and the equator between them: the triangle cut out of a lune.
    // A lune itself is a two-sided polygon — two corners, each with the lune's angle — whose
    // area is twice this; this function takes at least three corners, so the triangle is the
    // case it states, and the closed form is θr².
    let r = 3.0;
    let centre = Point3::new(0.0, 0.0, 0.0);
    for degrees in [30.0f64, 60.0, 120.0] {
        let angle = degrees.to_radians();
        let corners = [
            Point3::new(0.0, 0.0, r),
            Point3::new(r * angle.cos(), r * angle.sin(), 0.0),
            Point3::new(r, 0.0, 0.0),
        ];
        let area = patch_area(centre, r, &corners).expect("a wedge");
        let closed = angle * r * r;
        assert!(
            (area - closed).abs() < 1e-12,
            "a wedge of {degrees} degrees is {area}, and {closed} by closed form"
        );
    }
}

#[test]
fn a_hemisphere_is_half_the_sphere_and_its_vector_area_points_up() {
    // The hemisphere as a polygon of `n` corners on the equator. Its area is exact in the
    // limit; what is measured here is how fast the `acos` of nearly parallel directions
    // converges, because that is the only error in the formula.
    let r = 1.5;
    let centre = Point3::new(0.0, 0.0, 0.0);
    let closed = 2.0 * std::f64::consts::PI * r * r;
    let mut errors = Vec::new();
    for corners in [8usize, 16, 32] {
        let points: Vec<Point3> = (0..corners)
            .map(|step| {
                let angle = std::f64::consts::TAU * step as f64 / corners as f64;
                Point3::new(r * angle.cos(), r * angle.sin(), 0.0)
            })
            .collect();
        let area = patch_area(centre, r, &points).expect("a hemisphere");
        errors.push((corners, (area - closed).abs()));
        let integral = patch_normal_integral(centre, r, &points).expect("an integral");
        let up = std::f64::consts::PI * r * r;
        assert!(
            integral.x.abs() < 1e-9 && integral.y.abs() < 1e-9,
            "{corners} corners: the integral has no sideways part, {integral:?}"
        );
        assert!(
            (integral.z - up).abs() < 1e-6,
            "{corners} corners: the integral points up, {integral:?} against {up}"
        );
    }
    // Measured, not hoped for: the residual stays around 1e-7 whatever the corner count,
    // because it comes from `acos` of directions that are nearly parallel, not from the polygon.
    // More corners does not help, and the test says so instead of assuming it does.
    println!("HEMISPHERE residuals {errors:?}");
    for (corners, error) in &errors {
        assert!(
            *error < 1e-6,
            "{corners} corners: {error} is a rounding residual, not a bug"
        );
    }
}

#[test]
fn a_patch_at_the_origin_contributes_its_own_octant_volume() {
    // The divergence term over a patch of a sphere at the origin is r·A/3, and for the octant of
    // a ball that is exactly πr³/6: the three flat faces pass through the origin, so their terms
    // are zero and this one carries the whole volume.
    let r = 2.0;
    let corners = [
        Point3::new(r, 0.0, 0.0),
        Point3::new(0.0, r, 0.0),
        Point3::new(0.0, 0.0, r),
    ];
    let term = patch_volume_term(Point3::new(0.0, 0.0, 0.0), r, &corners).expect("a patch");
    let octant = std::f64::consts::PI * r * r * r / 6.0;
    assert!(
        (term - octant).abs() < 1e-12,
        "the octant is {term}, and {octant}"
    );
}

#[test]
fn a_moved_sphere_contributes_its_centre_shifted_term() {
    // With the centre away from the origin the term gains centre·∫u dA / 3. For the octant that
    // is c·(πr²/4)(1,1,1) / 3 on top of πr³/6.
    let r = 2.0;
    let centre = Point3::new(1.0, 2.0, 3.0);
    let corners = [
        Point3::new(centre.x + r, centre.y, centre.z),
        Point3::new(centre.x, centre.y + r, centre.z),
        Point3::new(centre.x, centre.y, centre.z + r),
    ];
    let term = patch_volume_term(centre, r, &corners).expect("a patch");
    let closed =
        std::f64::consts::PI * r * r * r / 6.0 + (6.0 * (std::f64::consts::PI * r * r / 4.0)) / 3.0;
    assert!(
        (term - closed).abs() < 1e-9,
        "the moved octant is {term}, and {closed}"
    );
}

#[test]
fn a_patch_with_a_corner_at_the_centre_is_refused() {
    let r = 2.0;
    let corners = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(r, 0.0, 0.0),
        Point3::new(0.0, r, 0.0),
    ];
    assert!(patch_area(Point3::new(0.0, 0.0, 0.0), r, &corners).is_none());
}

#[test]
fn a_mesh_of_the_patch_agrees_with_girard() {
    // Independent of the angle-defect formula: the octant is cut into small triangles in its own
    // coordinates and their areas summed. Two different routes to one number, so neither is
    // quoting the other.
    let r = 2.0;
    let centre = Point3::new(0.0, 0.0, 0.0);
    let corners = [
        Point3::new(r, 0.0, 0.0),
        Point3::new(0.0, r, 0.0),
        Point3::new(0.0, 0.0, r),
    ];
    let exact = patch_area(centre, r, &corners).expect("a patch");

    // The octant in spherical coordinates: the polar angle from +z and the azimuth from +x, both
    // over a quarter turn. (A frame built from the corners does not work: `r * normalize(u, v, 1)`
    // covers a patch near one axis, not the octant, which is how the first version came out a
    // third of the answer.)
    let point = |polar: f64, azimuth: f64| {
        let (sin_polar, cos_polar) = polar.sin_cos();
        let (sin_azimuth, cos_azimuth) = azimuth.sin_cos();
        Point3::new(
            centre.x + r * sin_polar * cos_azimuth,
            centre.y + r * sin_polar * sin_azimuth,
            centre.z + r * cos_polar,
        )
    };
    let steps = 64;
    let mut mesh = 0.0;
    for i in 0..steps {
        for j in 0..steps {
            let quarter = std::f64::consts::FRAC_PI_2;
            let (u0, u1) = (
                quarter * i as f64 / steps as f64,
                quarter * (i + 1) as f64 / steps as f64,
            );
            let (v0, v1) = (
                quarter * j as f64 / steps as f64,
                quarter * (j + 1) as f64 / steps as f64,
            );
            let a = point(u0, v0);
            let b = point(u1, v0);
            let c = point(u1, v1);
            let d = point(u0, v1);
            // The rectangle's image, split into two triangles by the 3D cross product.
            for (p, q, s) in [(a, b, c), (a, c, d)] {
                let ab = q - p;
                let ac = s - p;
                let cross = cadio_model::Vector3::new(
                    ab.y * ac.z - ab.z * ac.y,
                    ab.z * ac.x - ab.x * ac.z,
                    ab.x * ac.y - ab.y * ac.x,
                );
                mesh += cross.length() / 2.0;
            }
        }
    }
    println!("MESH {mesh} against exact {exact}");
    assert!(
        (mesh - exact).abs() / exact < 1e-3,
        "a mesh of the octant is {mesh}, and Girard says {exact}"
    );
}
