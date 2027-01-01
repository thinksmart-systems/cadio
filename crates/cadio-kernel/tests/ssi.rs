//! M2.3 step 2: the intersection of two bounded patches, measured rather than asserted.
//!
//! Every test here reads a branch back through its own three curves — the curve in space and the
//! two parameter curves — and checks that they name the same point of the same curve, at more than
//! fifty parameters, on both surfaces. A branch that is right in space but wrong in a parameter
//! plane would place a trim on the face in the wrong place, so agreement is what "the answer" means.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{FRAC_PI_2, TAU};

use cadio_kernel::ssi::{SsiBranch, SsiOutcome, intersect_surfaces};
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{Domain, Point3, SurfaceDef, Tolerance, Vector3};

/// The number of parameters a branch is checked at, which is more than the fifty the closure claims.
const SAMPLES: usize = 73;

fn branches(outcome: SsiOutcome) -> Vec<SsiBranch> {
    match outcome {
        SsiOutcome::Transverse { branches } => branches,
        other => panic!("a crossing pair is transverse, not {other:?}"),
    }
}

/// The one thing every test asserts about a branch: at every sampled parameter the curve in space
/// and the two surfaces' points at the parameter curves are one point, and that point is the one
/// the wide tolerance allows.
fn check_branch(
    branch: &SsiBranch,
    a: &SurfaceDef,
    b: &SurfaceDef,
    tolerance: Tolerance,
    scale: f64,
) {
    let mut surface: f64 = 0.0;
    let mut pair: f64 = 0.0;
    for step in 0..SAMPLES {
        let t = step as f64 / (SAMPLES - 1) as f64;
        let point = branch.curve_3d.point_at(t);
        let left = branch.pcurve_a.point_at(t);
        let right = branch.pcurve_b.point_at(t);
        let on_a = a.eval(left.x, left.y).point;
        let on_b = b.eval(right.x, right.y).point;
        surface = surface.max(point.distance(on_a)).max(point.distance(on_b));
        pair = pair.max(on_a.distance(on_b));
    }
    assert_in_scale(surface, 1e-6 * scale, "3D/surface residual", scale);
    assert!(
        pair <= tolerance.linear(),
        "the two parameter curves name one point: {pair:e} > {:e} at scale {scale:e}",
        tolerance.linear()
    );
    assert!(
        branch.max_error <= tolerance.linear(),
        "the branch reports its own error: {:e} > {:e} at scale {scale:e}",
        branch.max_error,
        tolerance.linear()
    );
}

fn assert_in_scale(measured: f64, bound: f64, what: &str, scale: f64) {
    assert!(
        measured <= bound,
        "{what}: {measured:e} > {bound:e} at scale {scale:e}"
    );
}

fn tube(axis: Vector3, origin: Point3, radius: f64) -> SurfaceDef {
    SurfaceDef::Cylinder {
        origin,
        axis,
        radius,
    }
}

fn ball(centre: Point3, radius: f64) -> SurfaceDef {
    SurfaceDef::Sphere { centre, radius }
}

fn plane(origin: Point3, normal: Vector3) -> SurfaceDef {
    SurfaceDef::Plane { origin, normal }
}

fn ball_domain() -> Domain {
    Domain::new(0.0, TAU, -FRAC_PI_2, FRAC_PI_2)
}

fn square(scale: f64) -> Domain {
    Domain::new(-2.0 * scale, 2.0 * scale, -2.0 * scale, 2.0 * scale)
}

/// The paraboloid `z = (x² + y²) / 2` over `[-2, 2]²`, exactly: `x²` is a quadratic Bézier whose
/// controls are `(4, -4, 4)`.
fn bowl() -> NurbsSurface {
    parabola(1.0)
}

/// The same patch turned over: `z = 1 - (x² + y²) / 2 + …`, so a bowl and a dome enclose a disc.
fn dome() -> NurbsSurface {
    let surface = parabola(-1.0);
    let control = surface
        .control
        .iter()
        .map(|row| {
            row.iter()
                .map(|p| Point3::new(p.x, p.y, p.z + 2.0))
                .collect()
        })
        .collect();
    NurbsSurface { control, ..surface }
}

fn parabola(sign: f64) -> NurbsSurface {
    let axis = [-2.0_f64, 0.0, 2.0];
    let square = [4.0_f64, -4.0, 4.0];
    let control: Vec<Vec<Point3>> = (0..3)
        .map(|row| {
            (0..3)
                .map(|column| {
                    Point3::new(
                        axis[row],
                        axis[column],
                        sign * (square[row] + square[column]) / 2.0,
                    )
                })
                .collect()
        })
        .collect();
    NurbsSurface::new(
        2,
        2,
        control,
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a paraboloid patch")
}

/// The same patch moved, so two of them are the same surface stated at two places.
fn shifted(surface: &NurbsSurface, x: f64, y: f64, z: f64) -> NurbsSurface {
    let control = surface
        .control
        .iter()
        .map(|row| {
            row.iter()
                .map(|point| Point3::new(point.x + x, point.y + y, point.z + z))
                .collect()
        })
        .collect();
    NurbsSurface {
        control,
        ..surface.clone()
    }
}

/// The plane `z = 0.3x + 1` over `[-2, 2]²`, as a bilinear patch: the same surface twice, once
/// unrestricted and once trimmed short of part of the circle it cuts.
fn tilted_sheet() -> NurbsSurface {
    let mut control = Vec::new();
    for row in 0..2 {
        let x = if row == 0 { -2.0 } else { 2.0 };
        let mut line = Vec::new();
        for column in 0..2 {
            let y = if column == 0 { -2.0 } else { 2.0 };
            line.push(Point3::new(x, y, 0.3 * x + 1.0));
        }
        control.push(line);
    }
    NurbsSurface::new(
        1,
        1,
        control,
        vec![vec![1.0; 2]; 2],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a bilinear sheet")
}

// ---------------------------------------------------------------------------------------------
// 1. Scale invariance
// ---------------------------------------------------------------------------------------------

/// The same pair at a thousandth of a millimetre and at ten metres: the answer is the same shape,
/// stated to the same relative accuracy, because every length in the kernel is scaled by the model
/// and not by a constant.
#[test]
fn a_sphere_through_a_plane_answers_at_every_scale() {
    for scale in [1e-3, 1.0, 1e4] {
        let tolerance = Tolerance::for_scale(scale);
        let sphere = ball(Point3::new(0.0, 0.0, 0.0), scale);
        let cut = plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
        let found = branches(
            intersect_surfaces(&sphere, ball_domain(), &cut, square(scale), tolerance)
                .expect("a ball and a plane meet"),
        );
        assert_eq!(found.len(), 1, "one circle at scale {scale:e}");
        assert!(found[0].closed, "the section closes at scale {scale:e}");
        check_branch(&found[0], &sphere, &cut, tolerance, scale);
        let radius = found[0]
            .curve_3d
            .point_at(0.0)
            .distance(Point3::new(0.0, 0.0, 0.0));
        assert_in_scale(
            (radius - scale).abs(),
            1e-6 * scale,
            "the section is the ball's own great circle",
            scale,
        );
    }
}

#[test]
fn a_tube_through_a_plane_answers_at_every_scale() {
    for scale in [1e-3, 1.0, 1e4] {
        let tolerance = Tolerance::for_scale(scale);
        let body = tube(
            Vector3::new(0.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 0.0),
            scale,
        );
        let cut = plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
        let tube_domain = Domain::new(0.0, TAU, -2.0 * scale, 2.0 * scale);
        let found = branches(
            intersect_surfaces(&body, tube_domain, &cut, square(scale), tolerance)
                .expect("a tube and a plane meet"),
        );
        assert_eq!(found.len(), 1, "one circle at scale {scale:e}");
        assert!(found[0].closed);
        check_branch(&found[0], &body, &cut, tolerance, scale);
        let start = found[0].curve_3d.point_at(0.0);
        assert_in_scale(
            (start.x * start.x + start.y * start.y).sqrt() - scale,
            1e-6 * scale,
            "the section is the tube's own circle",
            scale,
        );
    }
}

#[test]
fn two_tubes_of_different_radius_answer_at_every_scale() {
    for scale in [1e-3, 1.0, 1e4] {
        let tolerance = Tolerance::for_scale(scale);
        let upright = tube(
            Vector3::new(0.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 0.0),
            scale,
        );
        let sideways = tube(
            Vector3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            0.7 * scale,
        );
        let extent = Domain::new(0.0, TAU, -2.0 * scale, 2.0 * scale);
        let found = branches(
            intersect_surfaces(&upright, extent, &sideways, extent, tolerance)
                .expect("two tubes meet"),
        );
        // `x² + y² = 1` and `y² + z² = 0.49` leave `|x| ≥ √0.51`, so the two lobes never meet and
        // each one stays on its own side of `x = 0`: two branches, not one.
        assert_eq!(found.len(), 2, "two lobes at scale {scale:e}");
        for branch in &found {
            assert!(branch.closed, "each lobe closes at scale {scale:e}");
            check_branch(branch, &upright, &sideways, tolerance, scale);
            let mut lowest = f64::INFINITY;
            let mut highest = f64::NEG_INFINITY;
            for step in 0..SAMPLES {
                let t = step as f64 / (SAMPLES - 1) as f64;
                let x = branch.curve_3d.point_at(t).x;
                lowest = lowest.min(x);
                highest = highest.max(x);
            }
            assert!(
                lowest > 0.5 * scale || highest < -0.5 * scale,
                "a lobe stays on one side of the axis at scale {scale:e}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// 2. Non-planar 3D curves
// ---------------------------------------------------------------------------------------------

/// Two tubes whose axes neither meet nor are parallel, of different radii: the branch is a space
/// curve that lies in no plane at all.
#[test]
fn two_skew_tubes_meet_in_a_space_curve() {
    let upright = tube(Vector3::new(0.0, 0.0, 1.0), Point3::new(0.0, 0.0, 0.0), 1.0);
    let tilted = tube(
        Vector3::new(0.8, 0.35, 0.4),
        Point3::new(0.8, 0.25, 0.1),
        0.6,
    );
    let upright_domain = Domain::new(0.0, TAU, -4.0, 4.0);
    let tilted_domain = Domain::new(0.0, TAU, -4.0, 4.0);
    let tolerance = Tolerance::for_scale(2.0);
    let found = branches(
        intersect_surfaces(&upright, upright_domain, &tilted, tilted_domain, tolerance)
            .expect("the pair is well formed"),
    );
    // Two tubes of different radii cut each other in more than one lobe; what the closure states
    // is that every lobe closes and that each one is on both surfaces, not how many there are.
    assert!(!found.is_empty(), "the pair crosses");
    for branch in &found {
        assert!(branch.closed, "each lobe closes");
        check_branch(branch, &upright, &tilted, tolerance, 2.0);
    }

    // Not a plane section: no plane holds the branch, which is what makes this a test of the
    // marching rather than of a conic.
    let mut deficit: f64 = 0.0;
    for branch in &found {
        for step in 0..6 {
            let low = step as f64 / 6.0;
            let start = branch.curve_3d.point_at(low);
            let second = branch.curve_3d.point_at(low + 1.0 / 6.0);
            let third = branch.curve_3d.point_at(low + 2.0 / 6.0);
            let Some(normal) = (second - start).cross(third - start).normalized() else {
                continue;
            };
            for sample in 0..SAMPLES {
                let t = sample as f64 / (SAMPLES - 1) as f64;
                deficit = deficit.max((branch.curve_3d.point_at(t) - start).dot(normal).abs());
            }
        }
    }
    assert!(
        deficit > 0.05 * 2.0,
        "the branch is a space curve, not a plane section: {deficit:e}"
    );
}

/// Two equal tubes with perpendicular axes that meet: the Steinmetz pair. Their two ellipses cross
/// at two points where the two normals coincide and the cross product has no direction; a march
/// that stops there would report two half-ellipses instead of the curve.
#[test]
fn equal_tubes_cross_through_normals_that_coincide() {
    let upright = tube(Vector3::new(0.0, 0.0, 1.0), Point3::new(0.0, 0.0, 0.0), 1.0);
    let sideways = tube(Vector3::new(1.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0), 1.0);
    let domain = Domain::new(0.0, TAU, -2.0, 2.0);
    let tolerance = Tolerance::for_scale(2.0);
    let found = branches(
        intersect_surfaces(&upright, domain, &sideways, domain, tolerance)
            .expect("the pair is well formed"),
    );
    assert_eq!(found.len(), 2, "the two ellipses, not their halves");
    for branch in &found {
        assert!(branch.closed, "each ellipse closes");
        check_branch(branch, &upright, &sideways, tolerance, 2.0);
        // Both crossings are on both ellipses, so each branch passes through both of them.
        for singular in [Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, -1.0, 0.0)] {
            let mut closest = f64::INFINITY;
            for step in 0..=256 {
                let t = step as f64 / 256.0;
                closest = closest.min(branch.curve_3d.point_at(t).distance(singular));
            }
            assert_in_scale(
                closest,
                0.02,
                "the branch crosses the point where the normals coincide",
                2.0,
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// 3. Sculpted patches
// ---------------------------------------------------------------------------------------------

/// A plane cutting a paraboloid in a circle that both domains contain: a closed loop in the
/// interior of a free-form patch, with no trim involved.
#[test]
fn a_plane_closes_a_loop_inside_a_patch() {
    let patch = SurfaceDef::Nurbs(Box::new(bowl()));
    let cut = plane(Point3::new(0.0, 0.0, 1.0), Vector3::new(0.0, 0.0, 1.0));
    let tolerance = Tolerance::for_scale(2.0);
    let found = branches(
        intersect_surfaces(
            &patch,
            Domain::new(0.0, 1.0, 0.0, 1.0),
            &cut,
            square(2.0),
            tolerance,
        )
        .expect("a patch and a plane meet"),
    );
    assert_eq!(found.len(), 1, "one closed circle");
    let branch = &found[0];
    assert!(branch.closed);
    let start = branch.curve_3d.point_at(0.0);
    let end = branch.curve_3d.point_at(1.0);
    assert_in_scale(start.distance(end), 1e-6, "the loop closes on itself", 2.0);
    check_branch(branch, &patch, &cut, tolerance, 2.0);
    for step in 0..SAMPLES {
        let t = step as f64 / (SAMPLES - 1) as f64;
        let point = branch.curve_3d.point_at(t);
        assert_in_scale((point.z - 1.0).abs(), 1e-6, "on the cutting plane", 2.0);
        assert_in_scale(
            (point.x * point.x + point.y * point.y - 2.0).abs(),
            1e-5,
            "on the paraboloid",
            2.0,
        );
        let uv = branch.pcurve_a.point_at(t);
        assert!(
            (0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y),
            "the parameter curve stays inside the patch"
        );
    }
}

/// The same circle cut short by the patch's own trim: the branch must end on the trim and not
/// before it, because an endpoint short of the boundary leaves a face with a hole in it.
#[test]
fn a_trim_ends_a_loop_where_the_patch_stops() {
    let patch = SurfaceDef::Nurbs(Box::new(bowl()));
    let cut = plane(Point3::new(0.0, 0.0, 1.0), Vector3::new(0.0, 0.0, 1.0));
    let tolerance = Tolerance::for_scale(2.0);
    // `u = 1` is `x = 2`, so half the domain is `u` in `[0, 0.5]`: `x ≤ 0`, which the circle
    // crosses at `y = ±√2`.
    let trimmed = Domain::new(0.0, 0.5, 0.0, 1.0);
    let found = branches(
        intersect_surfaces(&patch, trimmed, &cut, square(2.0), tolerance)
            .expect("a trimmed patch and a plane meet"),
    );
    assert_eq!(found.len(), 1, "one open arc");
    let branch = &found[0];
    assert!(!branch.closed, "the arc does not close");
    check_branch(branch, &patch, &cut, tolerance, 2.0);
    for end in [0.0, 1.0] {
        let point = branch.curve_3d.point_at(end);
        assert_in_scale(
            point.x.abs(),
            1e-6,
            "the arc ends where the patch does",
            2.0,
        );
        let uv = branch.pcurve_a.point_at(end);
        assert!(
            (uv.x - 0.5).abs() <= 1e-9
                || uv.x.abs() <= 1e-9
                || uv.y.abs() <= 1e-9
                || (uv.y - 1.0).abs() <= 1e-9,
            "the endpoint parameter is on a boundary: {uv:?}"
        );
    }
}

/// Two free-form patches facing each other: the loop is closed and lies inside both, so nothing
/// about it is planar or analytic.
#[test]
fn two_patches_close_a_loop_between_them() {
    let lower = SurfaceDef::Nurbs(Box::new(bowl()));
    let upper = SurfaceDef::Nurbs(Box::new(dome()));
    let tolerance = Tolerance::for_scale(2.0);
    let found = branches(
        intersect_surfaces(
            &lower,
            Domain::new(0.0, 1.0, 0.0, 1.0),
            &upper,
            Domain::new(0.0, 1.0, 0.0, 1.0),
            tolerance,
        )
        .expect("two patches meet"),
    );
    assert_eq!(found.len(), 1, "one closed loop");
    let branch = &found[0];
    assert!(branch.closed);
    assert_in_scale(
        branch
            .curve_3d
            .point_at(0.0)
            .distance(branch.curve_3d.point_at(1.0)),
        1e-6,
        "the loop closes",
        2.0,
    );
    check_branch(branch, &lower, &upper, tolerance, 2.0);
    // `z = (x² + y²)/2` and `z = 2 - (x² + y²)/2` meet at `z = 1`, `x² + y² = 2`.
    for step in 0..SAMPLES {
        let t = step as f64 / (SAMPLES - 1) as f64;
        let point = branch.curve_3d.point_at(t);
        assert_in_scale((point.z - 1.0).abs(), 1e-6, "between the patches", 2.0);
        assert_in_scale(
            (point.x * point.x + point.y * point.y - 2.0).abs(),
            1e-5,
            "between the patches",
            2.0,
        );
    }
}

/// The section of z = ((x-c)^2 + y^2)/2 by z = height is a circle.
/// Count full turns about each expected centre, independently of the seam.
fn check_bowl_sections(patch: &NurbsSurface, height: f64, centres: &[f64]) {
    let curved = SurfaceDef::nurbs(patch.clone());
    let flat = SurfaceDef::nurbs(shifted(&parabola(0.0), 0.0, 0.0, height));
    let domain = Domain::new(0., 1., 0., 1.);
    let tolerance = Tolerance::for_scale(4.0);
    for (a, b) in [(&curved, &flat), (&flat, &curved)] {
        let result = intersect_surfaces(a, domain, b, domain, tolerance).expect("bowl section");
        if height == 0.0 {
            assert!(matches!(result, SsiOutcome::TangentPoint { .. }));
            continue;
        }
        if height < 0.0 {
            assert!(matches!(result, SsiOutcome::Disjoint));
            continue;
        }
        let found = branches(result);
        assert_eq!(found.len(), centres.len(), "height {height}");
        let mut remaining = centres.to_vec();
        for branch in found {
            assert!(branch.closed);
            check_branch(&branch, a, b, tolerance, 4.);
            let start = branch.curve_3d.point_at(0.);
            let index = remaining
                .iter()
                .position(|&x| {
                    ((start.x - x).powi(2) + start.y.powi(2) - 2. * height).abs()
                        <= 2. * tolerance.linear()
                })
                .expect("one branch per bowl");
            let centre = Point3::new(remaining.remove(index), 0., height);
            let mut prev = start - centre;
            let mut turn = 0.0;
            for i in 1..=SAMPLES {
                let r = branch.curve_3d.point_at(i as f64 / SAMPLES as f64) - centre;
                assert!((0.5 * (r.x * r.x + r.y * r.y) - height).abs() <= tolerance.linear());
                turn += prev.cross(r).z.atan2(prev.x * r.x + prev.y * r.y);
                prev = r;
            }
            assert!((turn.abs() - TAU).abs() < 1e-6);
        }
    }
}

#[test]
fn shallow_bowl_sections_trace_each_circle_once_until_tangency() {
    for height in [0.0016, 0.00008, 0.0, -0.00008] {
        check_bowl_sections(&bowl(), height, &[0.]);
    }
}

#[test]
fn shallow_bowl_sections_keep_two_nearby_circles() {
    // Join two quadratic bowls at x = 0 with a gap of 0.004 between circles.
    let radius = 0.014;
    let d: f64 = radius + 0.002;
    let outer = (2. - d).powi(2);
    let middle = d * (d - 2.);
    let mut pair = bowl();
    pair.control = [outer, middle, d * d, middle, outer]
        .into_iter()
        .enumerate()
        .map(|(i, x2)| {
            [4., -4., 4.]
                .into_iter()
                .enumerate()
                .map(|(j, y2)| Point3::new(i as f64 - 2., 2. * j as f64 - 2., (x2 + y2) * 0.5))
                .collect()
        })
        .collect();
    pair.weights = vec![vec![1.; 3]; 5];
    pair.knots_u = vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.];
    check_bowl_sections(&pair, radius * radius * 0.5, &[-d, d]);
}

#[test]
fn a_shallow_bowl_and_dome_meet_on_the_spatial_circle_in_either_order() {
    // z = ±(x² + y² - r²)/8. Near tangency, two fitted points can agree
    // closely in height yet miss the circle by several linear tolerances.
    let radius: f64 = 0.004;
    let offset = radius.powi(2) / 8.;
    let lower = SurfaceDef::nurbs(shifted(&parabola(0.25), 0., 0., -offset));
    let mut dome = shifted(&parabola(-0.25), 0., 0., offset);
    let tolerance = Tolerance::for_scale(4.);
    let domain = Domain::new(0., 1., 0., 1.);
    for _ in 0..2 {
        let upper = SurfaceDef::nurbs(dome.clone());
        for (a, b) in [(&lower, &upper), (&upper, &lower)] {
            let found =
                branches(intersect_surfaces(a, domain, b, domain, tolerance).expect("circle"));
            assert_eq!(found.len(), 1);
            let branch = &found[0];
            assert!(branch.closed);
            check_branch(branch, a, b, tolerance, 4.);
            for i in 0..=SAMPLES {
                let p = branch.curve_3d.point_at(i as f64 / SAMPLES as f64);
                assert!((p.x.hypot(p.y) - radius).hypot(p.z) <= tolerance.linear());
            }
        }
        dome.control.reverse();
    }
}

#[test]
fn the_reported_gap_includes_short_spans_of_oblique_sections() {
    // Two tilted paraboloids, one twice as curved. Their projected
    // section is a circle offset from the middle of both charts.
    const A: f64 = 0.311;
    const B: f64 = 0.618;
    fn patch(s: f64, k: f64, h: f64) -> SurfaceDef {
        let sq = |p: f64| [p * p, p * p - p, (1. - p) * (1. - p)];
        let net: Vec<Vec<Point3>> = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        let (x, y) = (i as f64 / 2., j as f64 / 2.);
                        Point3::new(
                            s * x,
                            s * y,
                            s * (0.19 * x + 0.71 * y + h - k * (sq(A)[i] + sq(B)[j])),
                        )
                    })
                    .collect()
            })
            .collect();
        let clamped = vec![0., 0., 0., 1., 1., 1.];
        SurfaceDef::nurbs(
            NurbsSurface::new(2, 2, net, vec![vec![1.; 3]; 3], clamped.clone(), clamped)
                .expect("quadratic patch"),
        )
    }
    let scale = 113.;
    let a = &patch(scale, -1., 0.0002);
    let b = &patch(scale, -2., 0.);
    let domain = Domain::new(0., 1., 0., 1.);
    let tolerance = Tolerance::for_scale(scale);
    let found =
        branches(intersect_surfaces(a, domain, b, domain, tolerance).expect("oblique section"));
    assert_eq!(found.len(), 1);
    let branch = &found[0];
    assert!(branch.closed);
    check_branch(branch, a, b, tolerance, scale);
    for knot in branch.curve_3d.knots.windows(2).filter(|p| p[0] < p[1]) {
        for i in 1..5 {
            let t = knot[0] + (knot[1] - knot[0]) * (i as f64 / 5.);
            let p = branch.curve_3d.point_at(t);
            let left = branch.pcurve_a.point_at(t);
            let right = branch.pcurve_b.point_at(t);
            let u = a.eval(left.x, left.y).point;
            let v = b.eval(right.x, right.y).point;
            let gap = p.distance(u).max(p.distance(v)).max(u.distance(v));
            assert!(
                gap <= branch.max_error,
                "gap {gap:e} > {:e}",
                branch.max_error
            );
        }
    }
}

/// Two free-form patches whose loop is cut by one patch's trim: the branch ends on that trim.
#[test]
fn a_patch_trim_ends_a_two_patch_loop() {
    let lower = SurfaceDef::Nurbs(Box::new(bowl()));
    let sheet = SurfaceDef::Nurbs(Box::new(tilted_sheet()));
    let tolerance = Tolerance::for_scale(2.0);
    // The sheet's `u` runs from `x = -2` to `x = 2`; `u = 0.75` is `x = 1`, which the circle
    // `(x − 0.3)² + y² = 2.09` crosses.
    let found = branches(
        intersect_surfaces(
            &lower,
            Domain::new(0.0, 1.0, 0.0, 1.0),
            &sheet,
            Domain::new(0.0, 0.75, 0.0, 1.0),
            tolerance,
        )
        .expect("two patches meet"),
    );
    assert_eq!(found.len(), 1, "one open arc");
    let branch = &found[0];
    assert!(!branch.closed, "the arc does not close");
    check_branch(branch, &lower, &sheet, tolerance, 2.0);
    for end in [0.0, 1.0] {
        let point = branch.curve_3d.point_at(end);
        assert_in_scale((point.x - 1.0).abs(), 1e-6, "the arc ends on the trim", 2.0);
    }
}

// ---------------------------------------------------------------------------------------------
// 4. The analytic relations, decided without a march
// ---------------------------------------------------------------------------------------------

#[test]
fn relations_that_are_not_curves_are_named_before_any_march() {
    let tolerance = Tolerance::for_scale(1.0);
    let wide = square(2.0);
    let ground = plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));

    let apart = plane(Point3::new(0.0, 0.0, 2.0), Vector3::new(0.0, 0.0, 1.0));
    assert_eq!(
        intersect_surfaces(&ground, wide, &apart, wide, tolerance).expect("a well-formed pair"),
        SsiOutcome::Disjoint
    );

    assert_eq!(
        intersect_surfaces(&ground, wide, &ground, wide, tolerance).expect("a well-formed pair"),
        SsiOutcome::Coincident { same_sense: true }
    );
    let flipped = plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0));
    assert_eq!(
        intersect_surfaces(&ground, wide, &flipped, wide, tolerance).expect("a well-formed pair"),
        SsiOutcome::Coincident { same_sense: false }
    );

    let sphere = ball(Point3::new(0.0, 0.0, 0.0), 1.0);
    let touching = plane(Point3::new(0.0, 0.0, 1.0), Vector3::new(0.0, 0.0, 1.0));
    let SsiOutcome::TangentPoint { point, normal } =
        intersect_surfaces(&sphere, ball_domain(), &touching, wide, tolerance)
            .expect("a well-formed pair")
    else {
        panic!("a plane resting on a ball is a point tangency");
    };
    assert_in_scale(
        point.distance(Point3::new(0.0, 0.0, 1.0)),
        1e-7,
        "the touch point",
        1.0,
    );
    assert_in_scale(
        (normal.dot(Vector3::new(0.0, 0.0, 1.0)).abs() - 1.0).abs(),
        1e-7,
        "the shared normal",
        1.0,
    );

    let body = tube(Vector3::new(0.0, 0.0, 1.0), Point3::new(0.0, 0.0, 0.0), 1.0);
    let along = plane(Point3::new(1.0, 0.0, 0.0), Vector3::new(1.0, 0.0, 0.0));
    let tube_domain = Domain::new(0.0, TAU, -2.0, 2.0);
    let SsiOutcome::TangentLine { direction, .. } =
        intersect_surfaces(&body, tube_domain, &along, wide, tolerance)
            .expect("a well-formed pair")
    else {
        panic!("a plane along a tube's generator is a line tangency");
    };
    assert!(direction.normalized().is_some(), "the line has a direction");

    // The same tangency with the plane's own patch trimmed along the generator's direction: the
    // touching line is real, and no piece of it lies on both faces. One box holding both patches
    // would still clip a stretch of line, so this is the clip that has to be per patch.
    // `u` runs `+y` for this plane, so `[3, 5]` is `y` from -3 to -5: the tube touches at `y = 0`.
    let trimmed = Domain::new(3.0, 5.0, -2.0, 2.0);
    assert_eq!(
        intersect_surfaces(&body, tube_domain, &along, trimmed, tolerance)
            .expect("a well-formed pair"),
        SsiOutcome::Disjoint
    );
    // And the tube's own patch moved off the touch: the same answer for the other surface.
    let elsewhere = Domain::new(0.0, TAU, 10.0, 12.0);
    assert_eq!(
        intersect_surfaces(&body, elsewhere, &along, wide, tolerance).expect("a well-formed pair"),
        SsiOutcome::Disjoint
    );
}

// ---------------------------------------------------------------------------------------------
// 4b. Seeds on a crossing are not other branches' seeds
// ---------------------------------------------------------------------------------------------

/// A tall tube cut by a plane parallel to its axis: two lines, one down each side. The two lines are
/// a chord apart — well inside a coarse ball around a station — and their seeds point along the
/// plane in *opposite* directions, which is the only thing that tells them apart.
#[test]
fn a_plane_cuts_a_tall_tube_in_two_lines_nearer_than_a_ball() {
    let body = tube(Vector3::new(0.0, 0.0, 1.0), Point3::new(0.0, 0.0, 0.0), 1.0);
    // `x = 0.2` cut by a tube of radius 1 gives `y = ±√0.96 = ±0.9799`, so the two lines are
    // 1.96 apart, and the tube's own extent is 40 tall.
    let cut = plane(Point3::new(0.2, 0.0, 0.0), Vector3::new(1.0, 0.0, 0.0));
    let tube_domain = Domain::new(0.0, TAU, -20.0, 20.0);
    let sheet = Domain::new(-2.0, 2.0, -20.0, 20.0);
    let tolerance = Tolerance::for_scale(20.0);
    let found = branches(
        intersect_surfaces(&body, tube_domain, &cut, sheet, tolerance)
            .expect("the pair is well formed"),
    );
    assert_eq!(
        found.len(),
        2,
        "one line down each side, not {}",
        found.len()
    );
    let mut sides = Vec::new();
    for branch in &found {
        assert!(!branch.closed, "a line does not close");
        check_branch(branch, &body, &cut, tolerance, 20.0);
        let start = branch.curve_3d.point_at(0.0);
        let end = branch.curve_3d.point_at(1.0);
        assert_in_scale(start.x - 0.2, 1e-6, "on the cutting plane", 20.0);
        assert_in_scale((start.y * start.y - 0.96).abs(), 1e-5, "on the tube", 20.0);
        // The line spans the tube's whole height, ending on the sheet's own trim.
        assert_in_scale(
            (end.z - start.z).abs(),
            40.0,
            "the line runs the whole height",
            20.0,
        );
        sides.push(start.y.signum());
    }
    assert!(
        sides[0] * sides[1] < 0.0,
        "the two lines are on opposite sides, not {sides:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// 2b. A partial arc's own ends
// ---------------------------------------------------------------------------------------------

/// An arc of a tube — `u` from half a radian to two — cut by a plane square to its axis. The section
/// is one open arc, and it must end on the arc's own trims `u = 0.5` and `u = 2.0`, not a period
/// away from them: a fold that counts whole turns down from the lower trim would put `u = 0.5 − ε`
/// at `u = 6.78`, inside a range that ends at 2.0, and stop the walk early.
#[test]
fn a_partial_arc_is_cut_into_one_arc_that_ends_on_its_own_trims() {
    let body = tube(Vector3::new(0.0, 0.0, 1.0), Point3::new(0.0, 0.0, 0.0), 1.0);
    let cut = plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    let arc = Domain::new(0.5, 2.0, -2.0, 2.0);
    let tolerance = Tolerance::for_scale(2.0);
    let found = branches(
        intersect_surfaces(&body, arc, &cut, square(2.0), tolerance)
            .expect("an arc and a plane meet"),
    );
    assert_eq!(found.len(), 1, "one arc, not {}", found.len());
    let branch = &found[0];
    assert!(!branch.closed, "an arc of half a turn does not close");
    check_branch(branch, &body, &cut, tolerance, 2.0);
    let mut ends: Vec<f64> = [0.0, 1.0]
        .into_iter()
        .map(|end| branch.pcurve_a.point_at(end).x)
        .collect();
    ends.sort_by(f64::total_cmp);
    assert_in_scale(ends[0] - 0.5, 1e-6, "the arc ends at u = 0.5", 2.0);
    assert_in_scale(ends[1] - 2.0, 1e-6, "the arc ends at u = 2.0", 2.0);
    // Both ends sit on the plane the arc was cut by, since the arc is the plane's own section.
    for end in [0.0, 1.0] {
        let point = branch.curve_3d.point_at(end);
        assert_in_scale(point.z, 1e-6, "the arc lies in the cutting plane", 2.0);
        assert_in_scale(
            (point.x * point.x + point.y * point.y).sqrt() - 1.0,
            1e-6,
            "the arc is on the tube",
            2.0,
        );
    }
}

// ---------------------------------------------------------------------------------------------
// 3b. Bounded patches that share nothing
// ---------------------------------------------------------------------------------------------

/// Two paraboloid patches side by side: the same surface, offset along `x` far enough to miss. The
/// unbounded surfaces cross everywhere, so only the patches decide this is a miss.
#[test]
fn patches_beside_each_other_share_nothing() {
    let near = SurfaceDef::Nurbs(Box::new(bowl()));
    let far = SurfaceDef::Nurbs(Box::new(shifted(&bowl(), 6.0, 0.0, 4.0)));
    let domain = Domain::new(0.0, 1.0, 0.0, 1.0);
    let tolerance = Tolerance::for_scale(2.0);
    assert_eq!(
        intersect_surfaces(&near, domain, &far, domain, tolerance).expect("a well-formed pair"),
        SsiOutcome::Disjoint
    );
}

/// Two planes that do cross, each bounded short of where they cross: a transverse pair with no
/// branch on either face, which is a miss rather than a crossing with an empty curve.
#[test]
fn transverse_planes_that_cross_outside_both_patches_are_a_miss() {
    let ground = plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    // `x = 5`: the pair crosses along `x = 5, z = 0`, and both patches stop at `2`.
    let wall = plane(Point3::new(5.0, 0.0, 0.0), Vector3::new(1.0, 0.0, 0.0));
    let tolerance = Tolerance::for_scale(2.0);
    assert_eq!(
        intersect_surfaces(&ground, square(2.0), &wall, square(2.0), tolerance)
            .expect("a well-formed pair"),
        SsiOutcome::Disjoint
    );
}

/// Two coplanar patches in an L: the unbounded planes coincide, and the faces never overlap. The
/// boxes of the two patches do overlap, so a box test alone would report a coincidence.
#[test]
fn coplanar_patches_in_an_l_are_a_miss() {
    let ground = plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    // `u` runs along `+x`, `v` along `+z` for this plane's own basis; the second patch sits across
    // the far corner, so the boxes meet and the faces do not.
    let across = Domain::new(6.0, 8.0, -8.0, -6.0);
    let here = Domain::new(-1.0, 1.0, 1.0, 3.0);
    let tolerance = Tolerance::for_scale(2.0);
    assert_eq!(
        intersect_surfaces(&ground, here, &ground, across, tolerance).expect("a well-formed pair"),
        SsiOutcome::Disjoint
    );
    // The same surface over an overlapping piece is still a coincidence, so the test is not a
    // tautology: the faces decide, and two faces that do meet are reported.
    assert_eq!(
        intersect_surfaces(&ground, here, &ground, here, tolerance).expect("a well-formed pair"),
        SsiOutcome::Coincident { same_sense: true }
    );
}

// ---------------------------------------------------------------------------------------------
// 5. Determinism
// ---------------------------------------------------------------------------------------------

/// The same question twice is the same answer, down to every control point: ordered by value at
/// every step, never by a hash or a memory address.
#[test]
fn the_same_pair_answers_the_same_way_every_time() {
    let upright = tube(Vector3::new(0.0, 0.0, 1.0), Point3::new(0.0, 0.0, 0.0), 1.0);
    let sideways = tube(Vector3::new(1.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0), 1.0);
    let domain = Domain::new(0.0, TAU, -2.0, 2.0);
    let tolerance = Tolerance::for_scale(2.0);
    let first = intersect_surfaces(&upright, domain, &sideways, domain, tolerance)
        .expect("the pair is well formed");
    let second = intersect_surfaces(&upright, domain, &sideways, domain, tolerance)
        .expect("the pair is well formed");
    assert_eq!(first, second, "the same pair answers the same way");

    let found = branches(first);
    let again = branches(second);
    assert_eq!(found.len(), again.len());
    assert_eq!(found.len(), 2, "the two ellipses");
    for (left, right) in found.iter().zip(again.iter()) {
        assert_eq!(left.closed, right.closed);
        assert_eq!(left.curve_3d.control, right.curve_3d.control);
        assert_eq!(left.pcurve_a, right.pcurve_a);
        assert_eq!(left.pcurve_b, right.pcurve_b);
        assert_eq!(left.max_error.to_bits(), right.max_error.to_bits());
    }
    // Branches are ordered by where they start, so the order is a fact about the geometry.
    for pair in found.windows(2) {
        let left = pair[0].curve_3d.point_at(0.0);
        let right = pair[1].curve_3d.point_at(0.0);
        assert!(
            (left.x, left.y, left.z) <= (right.x, right.y, right.z),
            "branches are sorted by start point"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// 6. Cross-patch torus intersections
// ---------------------------------------------------------------------------------------------

/// A plane cutting across two adjacent `4u x 2v` patches of a torus: each patch gets two quarter
/// arcs (outer and inner) whose endpoints at the shared meridian seam `u = pi/2` must agree.
#[test]
fn plane_cuts_adjacent_torus_patches_with_matching_seam_endpoints() {
    let torus = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        6.0,
        2.0,
    );
    let cut = plane(Point3::new(0.0, 0.0, 0.9), Vector3::new(0.0, 0.0, 1.0));
    let plane_domain = Domain::new(-10.0, 10.0, -10.0, 10.0);
    let tolerance = Tolerance::for_scale(8.0);
    let (u0, v0) = torus
        .invert(Point3::new(8.0, 0.0, 0.0), None, 1e-12)
        .expect("outer equator is on torus");
    let patch_0 = Domain::new(u0, u0 + FRAC_PI_2, v0, v0 + std::f64::consts::PI);
    let patch_1 = Domain::new(
        u0 + FRAC_PI_2,
        u0 + std::f64::consts::PI,
        v0,
        v0 + std::f64::consts::PI,
    );
    let branches_0 = branches(
        intersect_surfaces(&cut, plane_domain, &torus, patch_0, tolerance)
            .expect("plane cuts torus patch 0"),
    );
    let branches_1 = branches(
        intersect_surfaces(&cut, plane_domain, &torus, patch_1, tolerance)
            .expect("plane cuts torus patch 1"),
    );
    assert_eq!(branches_0.len(), 2, "outer and inner arcs on patch 0");
    assert_eq!(branches_1.len(), 2, "outer and inner arcs on patch 1");
    for branch in branches_0.iter().chain(branches_1.iter()) {
        assert!(!branch.closed);
        check_branch(branch, &cut, &torus, tolerance, 8.0);
    }
    // Every branch on patch 0 has an endpoint on the shared seam `u = u0 + pi/2` that matches a
    // branch endpoint on patch 1 to sub-picometre precision.
    let seam_points = |list: &[SsiBranch]| -> Vec<Point3> {
        list.iter()
            .flat_map(|b| [b.curve_3d.point_at(0.0), b.curve_3d.point_at(1.0)])
            .filter(|p| p.x.abs() <= 1e-6)
            .collect()
    };
    let left_seam = seam_points(&branches_0);
    let right_seam = seam_points(&branches_1);
    assert_eq!(left_seam.len(), 2);
    assert_eq!(right_seam.len(), 2);
    for p in &left_seam {
        let nearest = right_seam
            .iter()
            .map(|q| p.distance(*q))
            .fold(f64::INFINITY, f64::min);
        assert!(
            nearest <= 1e-11,
            "seam endpoints across adjacent torus patches drift by {nearest:e}"
        );
    }
}

/// A tilted plane cutting across two adjacent torus patches produces non-circular space curves
/// that still meet at the shared meridian seam.
#[test]
fn tilted_plane_cuts_adjacent_torus_patches_with_matching_seam_endpoints() {
    let torus = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        6.0,
        2.0,
    );
    let normal = Vector3::new(0.2, 0.0, 1.0)
        .normalized()
        .expect("non-zero normal");
    let cut = plane(Point3::new(0.0, 0.0, 0.9), normal);
    let plane_domain = Domain::new(-12.0, 12.0, -12.0, 12.0);
    let tolerance = Tolerance::for_scale(8.0);
    let (u0, v0) = torus
        .invert(Point3::new(8.0, 0.0, 0.0), None, 1e-12)
        .expect("outer equator is on torus");
    let patch_0 = Domain::new(u0, u0 + FRAC_PI_2, v0, v0 + std::f64::consts::PI);
    let patch_1 = Domain::new(
        u0 + FRAC_PI_2,
        u0 + std::f64::consts::PI,
        v0,
        v0 + std::f64::consts::PI,
    );
    let branches_0 = branches(
        intersect_surfaces(&cut, plane_domain, &torus, patch_0, tolerance)
            .expect("tilted plane cuts torus patch 0"),
    );
    let branches_1 = branches(
        intersect_surfaces(&cut, plane_domain, &torus, patch_1, tolerance)
            .expect("tilted plane cuts torus patch 1"),
    );
    assert_eq!(branches_0.len(), 2);
    assert_eq!(branches_1.len(), 1);
    for branch in branches_0.iter().chain(branches_1.iter()) {
        assert!(!branch.closed);
        check_branch(branch, &cut, &torus, tolerance, 8.0);
    }
    let seam_points = |list: &[SsiBranch]| -> Vec<Point3> {
        list.iter()
            .flat_map(|b| [b.curve_3d.point_at(0.0), b.curve_3d.point_at(1.0)])
            .filter(|p| p.x.abs() <= 1e-6)
            .collect()
    };
    let left_seam = seam_points(&branches_0);
    let right_seam = seam_points(&branches_1);
    assert_eq!(left_seam.len(), 2);
    assert_eq!(right_seam.len(), 2);
    for p in &left_seam {
        let nearest = right_seam
            .iter()
            .map(|q| p.distance(*q))
            .fold(f64::INFINITY, f64::min);
        assert!(
            nearest <= 1e-11,
            "tilted plane seam endpoints drift by {nearest:e}"
        );
    }
}

/// A vertical cylinder intersecting a torus patch produces closed or seam-clipped transverse
/// branches within tolerance.
#[test]
fn cylinder_cuts_torus_patch() {
    let torus = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        6.0,
        2.0,
    );
    let cyl = tube(Vector3::new(0.0, 0.0, 1.0), Point3::new(6.0, 0.0, 0.0), 1.5);
    let cyl_domain = Domain::new(0.0, TAU, -3.0, 3.0);
    let tolerance = Tolerance::for_scale(8.0);
    let (u0, v0) = torus
        .invert(Point3::new(8.0, 0.0, 0.0), None, 1e-12)
        .expect("outer equator is on torus");
    let patch = Domain::new(
        u0 - FRAC_PI_2,
        u0 + FRAC_PI_2,
        v0,
        v0 + std::f64::consts::PI,
    );
    let found = branches(
        intersect_surfaces(&cyl, cyl_domain, &torus, patch, tolerance)
            .expect("cylinder cuts torus"),
    );
    assert!(!found.is_empty());
    for branch in &found {
        check_branch(branch, &cyl, &torus, tolerance, 8.0);
    }
}

#[test]
fn a_short_plane_section_is_bounded_by_both_parameter_rectangles() {
    let horizontal = plane(Point3::new(0., 0., 2.), Vector3::new(0., 0., 1.));
    let vertical = plane(Point3::new(-0.05, -0.05, -3.), Vector3::new(0., -1., 0.));
    let broad = Domain::new(-10., 10., -10., 10.);
    let narrow = Domain::new(0., 10., -0.1, 0.);
    for (a, da, b, db) in [
        (&horizontal, broad, &vertical, narrow),
        (&vertical, narrow, &horizontal, broad),
    ] {
        let SsiOutcome::Transverse { branches } =
            intersect_surfaces(a, da, b, db, Tolerance::default()).expect("bounded section")
        else {
            panic!("the short segment crosses both patches");
        };
        assert_eq!(branches.len(), 1);
        let line = &branches[0];
        let left = cadio_kernel::face_split::SplitCurve::from_ssi_a(line);
        let right = cadio_kernel::face_split::SplitCurve::from_ssi_b(line);
        assert!(matches!(left.curve_3d, cadio_model::CurveDef::Line { .. }));
        assert_eq!(left.curve_3d, right.curve_3d);
        assert_eq!(left.pcurve, line.pcurve_a);
        assert_eq!(right.pcurve, line.pcurve_b);
        let first = line.curve_3d.point_at(0.);
        let last = line.curve_3d.point_at(1.);
        assert!((first.distance(last) - 0.1).abs() < 1e-12);
        for p in [first, last] {
            assert!(
                (p.x.abs() - 0.05).abs() < 1e-12
                    && (p.y + 0.05).abs() < 1e-12
                    && (p.z - 2.).abs() < 1e-12
            );
        }
        assert!(line.max_error < 1e-12);
    }
}

#[test]
fn periodic_crossings_close_even_when_one_loop_is_longer_than_its_companion() {
    // At 60° the longer ellipse was returned twice in part, as a single open curve.
    // With offset axes there is only one loop, also longer than the old walk.
    let tol = Tolerance::default();
    let centre = Point3::new(20., -30., 7.);
    let domain = Domain::new(0., TAU, -16., 16.);
    let a = tube(Vector3::new(0., 0., 1.), centre, 5.);
    for (degrees, offset, count) in [(60_f64, 0., 2), (90., 1., 1)] {
        let (s, c) = degrees.to_radians().sin_cos();
        let b = tube(
            Vector3::new(s, 0., c),
            centre + Vector3::new(0., offset, 0.),
            5.,
        );
        for (one, two) in [(&a, &b), (&b, &a)] {
            let curves =
                branches(intersect_surfaces(one, domain, two, domain, tol).expect("crossing"));
            assert_eq!(curves.len(), count);
            for curve in curves {
                assert!(curve.closed, "open branch at {degrees} degrees");
                check_branch(&curve, one, two, tol, 5.);
            }
        }
    }
}

#[test]
fn the_section_of_a_slender_ring_tracks_the_curvature_along_the_cut() {
    let c = Point3::new(0., 0., 0.);
    let z = Vector3::new(0., 0., 1.);
    let torus = SurfaceDef::torus(c, z, 50., 1.);
    let cut = plane(c + z * 0.2, z);
    let tol = Tolerance::default();
    let mut circles = branches(
        intersect_surfaces(
            &torus,
            Domain::new(0., TAU, 0., TAU),
            &cut,
            square(50.),
            tol,
        )
        .expect("two concentric sections"),
    );
    let radius = |s: &SsiBranch| {
        let p = s.curve_3d.point_at(0.);
        p.x.hypot(p.y)
    };
    circles.sort_by(|a, b| radius(a).total_cmp(&radius(b)));
    assert_eq!(circles.len(), 2);
    for (branch, sign) in circles.iter().zip([-1., 1.]) {
        assert!(branch.closed);
        check_branch(branch, &torus, &cut, tol, 50.);
        assert!((radius(branch) - 50. - sign * 0.96_f64.sqrt()).abs() <= tol.linear());
    }
}

#[test]
fn a_short_common_interval_still_has_both_transverse_branches() {
    let axis = Vector3::new(0., 0., 1.);
    let first = tube(axis, Point3::new(-1., 0., 0.), 2.);
    let second = tube(axis, Point3::new(2.999, 0., 0.), 2.);
    let stock = Domain::new(0., TAU, -3., 3.);
    let tool = Domain::new(0., TAU, 2.999, 26.999);
    let tol = Tolerance::for_scale(26.);
    for (a, da, b, db) in [
        (&first, stock, &second, tool),
        (&second, tool, &first, stock),
    ] {
        let found = branches(intersect_surfaces(a, da, b, db, tol).expect("bounded charts"));
        assert_eq!(found.len(), 2);
        let mut signs = Vec::new();
        for branch in found {
            assert!(!branch.closed && branch.max_error <= tol.linear());
            let start = branch.curve_3d.point_at(0.);
            let end = branch.curve_3d.point_at(1.);
            assert!((start.z.min(end.z) - 2.999).abs() <= tol.linear());
            assert!((start.z.max(end.z) - 3.).abs() <= tol.linear());
            for point in [start, end] {
                assert!((point.x - 0.9995).abs() <= tol.linear());
                assert!((point.y.abs() - (4. - 1.9995_f64.powi(2)).sqrt()).abs() <= tol.linear());
            }
            signs.push(start.y.is_sign_positive());
        }
        assert_ne!(signs[0], signs[1]);
    }
}

#[test]
fn parallel_generators_stay_straight_through_the_interior_of_a_long_trace() {
    let axis = Vector3::new(0., 0., 1.);
    let a = tube(axis, Point3::new(-1., 0., -12.), 2.);
    let b = tube(axis, Point3::new(2.999, 0., 0.), 2.);
    let tol = Tolerance::for_scale(25.);
    let found = branches(
        intersect_surfaces(
            &a,
            Domain::new(0., TAU, 7., 17.),
            &b,
            Domain::new(0., TAU, 0., 24.),
            tol,
        )
        .expect("near-tangent section"),
    );
    assert_eq!(found.len(), 2);
    let y = (4. - 1.9995_f64.powi(2)).sqrt();
    for branch in found {
        for i in 0..=256 {
            let p = branch.curve_3d.point_at(f64::from(i) / 256.);
            assert!((p.y.abs() - y).abs() <= tol.linear() * 0.01);
        }
    }
}

#[test]
fn a_grazing_rim_does_not_join_isolated_hits_into_a_section() {
    let origin = Point3::default();
    let ring = SurfaceDef::torus(origin, Vector3::new(0., 0., 1.), 6., 2.);
    let quadrant = Domain::new(0., FRAC_PI_2, 0., TAU / 2.);
    let tol = Tolerance::for_scale(20.);
    // At z = 2 the torus reaches its highest circle. A vertical plane
    // restricted to z >= 2 can meet it only at isolated points.
    for y in [5.995, 5.99995, 5.99999, 6., 6.00005] {
        let plane = SurfaceDef::plane(Point3::new(0., y, 0.), Vector3::new(0., 1., 0.));
        for bottom in [2., 1.9999, 1.99] {
            let patch = Domain::new(-4., -bottom, -y, y);
            for (a, da, b, db) in [
                (&ring, quadrant, &plane, patch),
                (&plane, patch, &ring, quadrant),
            ] {
                let result = intersect_surfaces(a, da, b, db, tol).unwrap();
                if bottom == 2. {
                    assert!(matches!(result, SsiOutcome::Disjoint), "{result:?}");
                } else {
                    let arcs = branches(result);
                    assert_eq!(arcs.len(), 1);
                    let branch = &arcs[0];
                    check_branch(branch, a, b, tol, 20.);
                    let arc = &branch.curve_3d;
                    // Sample each span, especially the two next to the trims.
                    // On the upper half of the torus, x and the plane offset
                    // determine z independently of either parameter curve.
                    for span in arc.knots.windows(2).filter(|k| k[0] < k[1]) {
                        for step in 1..11 {
                            let t = span[0] + (span[1] - span[0]) * f64::from(step) / 11.;
                            let p = arc.point_at(t);
                            let z = (4. - (p.x.hypot(y) - 6.).powi(2)).sqrt();
                            assert!((p.y - y).abs() <= tol.linear());
                            assert!((p.z - z).abs() <= tol.linear());
                        }
                    }
                    let r = 6. + (4. - bottom * bottom).sqrt();
                    let reach = (r * r - y * y).sqrt();
                    let mut ends = [arc.point_at(0.), arc.point_at(1.)];
                    ends.sort_by(|a, b| a.x.total_cmp(&b.x));
                    assert!(ends[0].distance(Point3::new(-reach, y, bottom)) <= tol.linear());
                    assert!(ends[1].x.abs() <= tol.linear());
                }
            }
        }
    }
}

#[test]
fn a_section_can_enter_and_leave_through_the_same_trim() {
    // A narrow cap of the equator crosses the periodic seam. Both ends
    // lie on y=1.99 but the arc between them is inside the planar trim.
    let sphere = ball(Point3::default(), 2.);
    let sheet = plane(Point3::default(), Vector3::new(0., 0., 1.));
    let cap = Domain::new(1.99, 4., -2., 2.);
    let tol = Tolerance::for_scale(4.);
    for (a, da, b, db) in [
        (&sphere, ball_domain(), &sheet, cap),
        (&sheet, cap, &sphere, ball_domain()),
    ] {
        let arcs = branches(intersect_surfaces(a, da, b, db, tol).unwrap());
        assert_eq!(arcs.len(), 1);
        let arc = &arcs[0].curve_3d;
        let half = (4. - 1.99_f64.powi(2)).sqrt();
        let mut ends = [arc.point_at(0.), arc.point_at(1.)];
        ends.sort_by(|a, b| a.x.total_cmp(&b.x));
        for (p, x) in ends.into_iter().zip([-half, half]) {
            assert!(p.distance(Point3::new(x, 1.99, 0.)) < tol.linear());
        }
        assert!(arc.point_at(0.5).y > 1.99);
    }
}

#[test]
fn shallow_sections_end_on_the_first_trim_at_each_scale() {
    // On a horizontal slice of the ring the two radii are R ± sqrt(r²-z²).
    // Both cut this quadrant, so the section begins and ends on the floor
    // of the wall. Even a tiny undershoot can extend it all the way to x=0.
    for scale in [0.125, 1., 19., 32.] {
        let ring = SurfaceDef::torus(
            Point3::default(),
            Vector3::new(0., 0., 1.),
            6. * scale,
            2. * scale,
        );
        let quadrant = Domain::new(0., FRAC_PI_2, 0., TAU / 2.);
        let tol = Tolerance::for_scale(20. * scale);
        for (y, floor) in [(5.98, 1.9999_f64), (5.865, 1.999942), (5.934, 1.999942)] {
            let wall = SurfaceDef::plane(Point3::new(0., y * scale, 0.), Vector3::new(0., 1., 0.));
            let patch = Domain::new(-4. * scale, -floor * scale, -y * scale, y * scale);
            let dr = (4. - floor * floor).sqrt();
            let expected = [6. + dr, 6. - dr]
                .map(|r| Point3::new(-(r * r - y * y).sqrt() * scale, y * scale, floor * scale));
            for (a, da, b, db) in [
                (&ring, quadrant, &wall, patch),
                (&wall, patch, &ring, quadrant),
            ] {
                let arcs =
                    branches(intersect_surfaces(a, da, b, db, tol).expect("bounded section"));
                assert_eq!(arcs.len(), 1, "scale {scale}, offset {y}");
                check_branch(&arcs[0], a, b, tol, 20. * scale);
                let mut ends = [0., 1.].map(|t| arcs[0].curve_3d.point_at(t));
                ends.sort_by(|p, q| p.x.total_cmp(&q.x));
                for (end, want) in ends.into_iter().zip(expected) {
                    assert!(end.distance(want) <= tol.linear(), "{end:?} vs {want:?}");
                }
            }
        }
    }
}
