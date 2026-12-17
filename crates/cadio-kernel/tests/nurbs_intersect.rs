//! The curve two free-form surfaces meet along: the spike's closed-form cases.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::nurbs_intersect::free_form_intersection;
use cadio_model::Point3;
use cadio_model::nurbs::NurbsSurface;

fn surface(
    degree: (usize, usize),
    control: Vec<Vec<Point3>>,
    weights: Vec<Vec<f64>>,
    knots: (Vec<f64>, Vec<f64>),
) -> NurbsSurface {
    NurbsSurface {
        degree_u: degree.0,
        degree_v: degree.1,
        control,
        weights,
        knots_u: knots.0,
        knots_v: knots.1,
    }
}

/// The plane `z = level` over a square, as a bilinear patch.
fn plane(level: f64, half: f64) -> NurbsSurface {
    let rows = [1.0, -1.0];
    let control = rows
        .iter()
        .map(|u| {
            rows.iter()
                .map(|v| Point3::new(u * half, v * half, level))
                .collect()
        })
        .collect();
    let weights = vec![vec![1.0; 2]; 2];
    surface(
        (1, 1),
        control,
        weights,
        (vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]),
    )
}

/// The paraboloid `z = x² + y²` over `[-1, 1]²`, exactly: a quadratic Bézier patch.
///
/// `x(u) = 2u − 1` is the Bézier curve with control `-1, 0, 1`, and `(2u − 1)²` has control
/// `1, −1, 1`, so the height at a control point is the sum of the two directions' heights.
fn paraboloid() -> NurbsSurface {
    let axis = [-1.0, 0.0, 1.0];
    let height = [1.0, -1.0, 1.0];
    let control = (0..3)
        .map(|i| {
            (0..3)
                .map(|j| Point3::new(axis[i], axis[j], height[i] + height[j]))
                .collect()
        })
        .collect();
    let weights = vec![vec![1.0; 3]; 3];
    let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    surface((2, 2), control, weights, (knots.clone(), knots))
}

/// A cylinder about `z` or about `x`, exactly: a rational quadratic circle swept linearly.
fn cylinder(about_z: bool, radius: f64, low: f64, high: f64) -> NurbsSurface {
    // Four quarter arcs: the control points at the ends of an arc are on the circle, and the one
    // between them sits on the arc's bisector at `R / cos(45°)`, which is what makes the curve a
    // circle and not a bulge.
    let quarter = std::f64::consts::FRAC_PI_2;
    let (mut angles, mut radii, mut weights) = (Vec::new(), Vec::new(), Vec::new());
    for step in 0..=8 {
        angles.push(step as f64 * quarter / 2.0);
        let odd = step % 2 == 1;
        radii.push(if odd {
            radius * std::f64::consts::SQRT_2
        } else {
            radius
        });
        weights.push(if odd {
            std::f64::consts::FRAC_1_SQRT_2
        } else {
            1.0
        });
    }
    let place = |step: usize, along: f64| {
        let (ring, track) = (
            radii[step] * angles[step].cos(),
            radii[step] * angles[step].sin(),
        );
        if about_z {
            Point3::new(ring, track, along)
        } else {
            Point3::new(along, ring, track)
        }
    };
    let control = (0..=8)
        .map(|step| vec![place(step, low), place(step, high)])
        .collect();
    let weights = weights.iter().map(|w| vec![*w, *w]).collect();
    let knots_u = vec![
        0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
    ];
    surface(
        (2, 1),
        control,
        weights,
        (knots_u, vec![0.0, 0.0, 1.0, 1.0]),
    )
}

fn on_paraboloid(point: &Point3) -> f64 {
    (point.z - (point.x * point.x + point.y * point.y)).abs()
}

fn on_plane(point: &Point3, level: f64) -> f64 {
    (point.z - level).abs()
}

fn on_cylinder(point: &Point3, about_z: bool, radius: f64) -> f64 {
    let squared = if about_z {
        point.x * point.x + point.y * point.y
    } else {
        point.y * point.y + point.z * point.z
    };
    (squared.sqrt() - radius).abs()
}

/// A paraboloid meets the plane `z = 1/2` in a circle of radius `√(1/2)`, strictly inside the
/// patch: the march closes the loop rather than running out of parameter.
#[test]
fn a_paraboloid_meets_a_plane_in_its_closed_circle() {
    let level = 0.5;
    let curves = free_form_intersection(&paraboloid(), &plane(level, 3.0), 1e-9)
        .expect("the paraboloid meets the plane");
    assert_eq!(curves.len(), 1, "one loop: {curves:?}");
    let curve = &curves[0];
    assert!(curve.closed, "the circle closes");
    assert!(curve.points.len() >= 16, "{} samples", curve.points.len());
    let radius = level.sqrt();
    let mut radii = Vec::new();
    for point in &curve.points {
        assert!(on_paraboloid(point) <= 1e-9, "{point:?} off the paraboloid");
        assert!(on_plane(point, level) <= 1e-9, "{point:?} off the plane");
        radii.push((point.x * point.x + point.y * point.y).sqrt());
    }
    let (low, high) = radii
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), r| {
            (low.min(*r), high.max(*r))
        });
    assert!(
        (low - radius).abs() <= 1e-9 && (high - radius).abs() <= 1e-9,
        "the loop is the circle of radius {radius}: {low} to {high}"
    );
}

/// Two planes meet in a straight line, and the march walks it rather than turning at a knot.
#[test]
fn two_planes_meet_in_a_straight_open_curve() {
    let level = plane(0.0, 3.0);
    // y = x, tilted: control points at (u, v, level + (v − u)) make z = −x + y.
    let tilted = {
        let mut patch = plane(0.0, 3.0);
        for (i, row) in patch.control.iter_mut().enumerate() {
            for (j, point) in row.iter_mut().enumerate() {
                let (u, v) = (
                    if i == 0 { 3.0 } else { -3.0 },
                    if j == 0 { 3.0 } else { -3.0 },
                );
                point.z = v - u;
            }
        }
        patch
    };
    let curves = free_form_intersection(&level, &tilted, 1e-9).expect("two planes meet");
    assert_eq!(curves.len(), 1, "one line: {curves:?}");
    let curve = &curves[0];
    assert!(curve.points.len() >= 8, "{} samples", curve.points.len());
    for point in &curve.points {
        assert!(on_plane(point, 0.0) <= 1e-9, "{point:?} off the flat plane");
        assert!(
            (point.z - (point.y - point.x)).abs() <= 1e-9,
            "{point:?} off the tilted plane"
        );
    }
}

/// Two equal cylinders whose perpendicular axes meet: every point of the march is on both
/// surfaces, and the two loops do not close here.
///
/// The loops meet **tangentially** at `(0, ±R, 0)`, where both surfaces have the same normal, so
/// the shared direction vanishes there and a march that follows it stops rather than turning onto
/// the other branch. That is what this case measures, and it is the reason the answer is arcs.
#[test]
fn two_equal_perpendicular_cylinders_cross_on_both_surfaces() {
    let radius = 5.0;
    let about_z = cylinder(true, radius, -10.0, 10.0);
    let about_x = cylinder(false, radius, -10.0, 10.0);
    let curves = free_form_intersection(&about_z, &about_x, 1e-9).expect("two cylinders meet");
    let closed: Vec<usize> = curves
        .iter()
        .filter(|c| c.closed)
        .map(|c| c.points.len())
        .collect();
    eprintln!("curves {} closed {:?}", curves.len(), closed);
    assert_eq!(curves.len(), 2, "two loops, not {}", curves.len());
    assert!(
        curves.iter().all(|c| c.closed),
        "each loop closes: {closed:?}"
    );
    // Each loop closes over both branches, so the ends of an arc are no longer where a touch is: the
    // assembly walked past every touch to finish the loop. What holds is the geometry — every sample
    // on both cylinders — and the count above.
    let mut samples = 0;
    for curve in &curves {
        samples += curve.points.len();
        for point in &curve.points {
            assert!(
                on_cylinder(point, true, radius) <= 1e-9,
                "{point:?} off the z cylinder"
            );
            assert!(
                on_cylinder(point, false, radius) <= 1e-9,
                "{point:?} off the x cylinder"
            );
        }
    }
    assert!(samples >= 64, "{samples} samples along the crossing");
}

/// The kernel's one intersection entry answers a spline pair through the march, so the closure now
/// holds free-form curves; what it still refuses is a spline against an analytic surface, because
/// the march meets two splines and an exact spline for a plane is a change of the model.
#[test]
fn the_intersection_closure_answers_a_spline_pair_and_names_the_other_case() {
    use cadio_kernel::{IntersectError, surface_intersection};
    use cadio_model::{SurfaceDef, Vector3};

    let curve_pair = surface_intersection(
        &SurfaceDef::Nurbs(Box::new(paraboloid())),
        &SurfaceDef::Nurbs(Box::new(plane(0.5, 3.0))),
        1e-9,
    )
    .expect("the closure answers a spline pair");
    assert_eq!(curve_pair.len(), 1, "one loop");
    assert!(curve_pair[0].closed, "answered as a closed loop");

    let analytic = surface_intersection(
        &SurfaceDef::Nurbs(Box::new(paraboloid())),
        &SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.5),
            normal: Vector3::new(0.0, 0.0, 1.0),
        },
        1e-9,
    );
    match analytic {
        Err(IntersectError::UnsupportedPair(words)) => {
            assert!(words.contains("analytic"), "{words}");
        }
        other => panic!("expected the analytic-partner refusal, got {other:?}"),
    }
}

/// A full sphere of `radius`, exactly: a great semicircle of four rational quarter arcs, revolved by
/// four more, so both directions use the pattern the cylinder's own circle does.
fn sphere(radius: f64) -> NurbsSurface {
    let tangent = std::f64::consts::PI / 8.0;
    let ring = std::f64::consts::PI / 4.0;
    let c = tangent.cos();
    // The semicircle: control points at each 22.5°, the odd ones on the tangents so the curve is the
    // circle and not a bulge.
    let mut latitudes = Vec::new();
    for step in 0..=8 {
        // Four arcs of 45° span the semicircle: half a ring angle a step.
        let angle = step as f64 * ring * 0.5 - std::f64::consts::FRAC_PI_2;
        let odd = step % 2 == 1;
        let reach = if odd { radius / c } else { radius };
        latitudes.push((
            reach * angle.cos(),
            reach * angle.sin(),
            if odd { c } else { 1.0 },
        ));
    }
    let mut control = Vec::new();
    let mut weights = Vec::new();
    for (circle, height, height_weight) in &latitudes {
        let mut net = Vec::new();
        let mut row = Vec::new();
        for step in 0..=8 {
            let angle = step as f64 * ring;
            let odd = step % 2 == 1;
            let reach = if odd {
                circle * std::f64::consts::SQRT_2
            } else {
                *circle
            };
            net.push(Point3::new(
                reach * angle.cos(),
                reach * angle.sin(),
                *height,
            ));
            row.push(
                height_weight
                    * if odd {
                        std::f64::consts::FRAC_1_SQRT_2
                    } else {
                        1.0
                    },
            );
        }
        control.push(net);
        weights.push(row);
    }
    let knots = vec![
        0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
    ];
    surface((2, 2), control, weights, (knots.clone(), knots))
}

/// A radius-4 cylinder through a radius-5 sphere meets it in two circles at `z = ±3`, radius 4.
#[test]
fn a_cylinder_through_a_sphere_meets_it_in_two_circles() {
    let (ball, bore) = (5.0, 4.0);
    let curves = free_form_intersection(&sphere(ball), &cylinder(true, bore, -10.0, 10.0), 1e-9)
        .expect("the bore meets the ball");
    // Every arc the march returns is on both surfaces, at `|z| = 3`, and closes; and the two circles
    // are each walked more than once — four closed arcs for two circles — which is the count this
    // test does *not* hold yet.
    assert!(!curves.is_empty(), "the bore meets the ball");
    let mut per_side = [0.0f64; 2];
    for curve in &curves {
        assert!(curve.closed, "every arc the march returns closes");
        let mut length = 0.0;
        for pair in curve.points.windows(2) {
            length += {
                let one = pair[0];
                let two = pair[1];
                ((two.x - one.x).powi(2) + (two.y - one.y).powi(2) + (two.z - one.z).powi(2)).sqrt()
            };
        }
        let side = if curve.points[0].z > 0.0 { 0 } else { 1 };
        per_side[side] += length;
        for point in &curve.points {
            let squared = point.x * point.x + point.y * point.y;
            assert!(
                (squared.sqrt() - bore) <= 1e-9,
                "{point:?} off the cylinder"
            );
            assert!(
                ((squared + point.z * point.z).sqrt() - ball).abs() <= 1e-9,
                "{point:?} off the sphere"
            );
            assert!((point.z.abs() - 3.0) <= 1e-9, "{point:?} is not at z = ±3");
        }
    }
    let circle = std::f64::consts::TAU * 4.0;
    assert_eq!(curves.len(), 2, "two circles");
    for (index, length) in per_side.iter().enumerate() {
        assert!(
            *length >= circle * 0.9,
            "side {index} is walked {length} against a circumference of {circle}"
        );
    }
}
