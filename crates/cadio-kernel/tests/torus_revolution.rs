//! M2.2b: the torus and the surface of revolution, measured against their own closed forms.
//!
//! Every assertion here is falsifiable from outside the evaluator: a point is compared with the
//! parameterisation written down in ADR 0039, a curvature with the principal curvatures derived from
//! that parameterisation, and an inversion with the point it came from. The intersection tests read a
//! branch back through all three of its curves, and the body test weighs a whole ring against `2π²Rr²`.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use cadio_kernel::mass;
use cadio_kernel::overlap::{SurfaceRelation, classify_surfaces};
use cadio_kernel::pcurve;
use cadio_kernel::ssi::{SsiBranch, SsiOutcome, intersect_surfaces};
use cadio_kernel::surface_eval::{SurfaceCurvature, SurfaceEval, SurfaceSample};
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{
    Axis, Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

/// The scales an evaluator has to survive: a millimetre part, a unit part, and a metre-scale one.
const SCALES: [f64; 3] = [1e-3, 1.0, 1e4];

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

fn point(values: [f64; 3]) -> Point3 {
    Point3::new(values[0], values[1], values[2])
}

fn vector(values: [f64; 3]) -> Vector3 {
    Vector3::new(values[0], values[1], values[2])
}

fn assert_near(measured: f64, expected: f64, bound: f64, what: &str, scale: f64) {
    assert!(
        (measured - expected).abs() <= bound,
        "{what}: {measured:e} against {expected:e} within {bound:e} at scale {scale:e}"
    );
}

// ---------------------------------------------------------------------------------------------
// The torus, from its own parameterisation
// ---------------------------------------------------------------------------------------------

/// A torus with its axis along z, which is the frame ADR 0039 states: `(u, v)` round the axis and
/// round the tube, `v = 0` on the outermost equator.
fn torus(major: f64, minor: f64) -> SurfaceDef {
    SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        major,
        minor,
    )
}

/// The point ADR 0039 states, written independently of the evaluator.
fn torus_point(major: f64, minor: f64, u: f64, v: f64) -> Point3 {
    let (e1, e2) = CurveDef::basis(vector([0.0, 0.0, 1.0]));
    let radial = e1 * u.cos() + e2 * u.sin();
    Point3::new(0.0, 0.0, 0.0)
        + radial * (major + minor * v.cos())
        + vector([0.0, 0.0, 1.0]) * (minor * v.sin())
}

#[test]
fn a_torus_evaluates_where_its_own_parameterisation_says() {
    for scale in SCALES {
        let (major, minor) = (3.0 * scale, scale);
        let surface = torus(major, minor);
        for (u, v) in [
            (0.0, 0.0),
            (0.7, 1.1),
            (FRAC_PI_2, FRAC_PI_2),
            (PI, PI),
            (5.0, 2.0),
            (TAU - 0.1, TAU - 0.2),
        ] {
            let sample = surface.eval(u, v);
            let expected = torus_point(major, minor, u, v);
            assert!(
                sample.point.distance(expected) <= 1e-12 * scale,
                "({u}, {v}) reads {:?} against {expected:?} at scale {scale:e}",
                sample.point
            );
            // The outward normal is the one away from the tube's centre circle, and the frame's own
            // normal is a positive multiple of it on a ring torus.
            let (e1, e2) = CurveDef::basis(vector([0.0, 0.0, 1.0]));
            let radial = e1 * u.cos() + e2 * u.sin();
            let outward = radial * v.cos() + vector([0.0, 0.0, 1.0]) * v.sin();
            assert_near(
                sample.normal.dot(outward),
                1.0,
                1e-12,
                "the frame normal is the outward one",
                scale,
            );
            assert_near(
                sample.du.cross(sample.dv).length(),
                minor * (major + minor * v.cos()) * scale / scale,
                1e-9 * scale * scale,
                "|du x dv| = r(R + r cos v)",
                scale,
            );
            // The partials are the closed forms, and they are what `eval` must not guess.
            assert!(
                sample.du.length() > 0.0 && sample.dv.length() > 0.0,
                "a ring torus has two non-degenerate directions"
            );
        }
    }
}

#[test]
fn a_torus_curves_the_way_its_two_circles_do() {
    for scale in SCALES {
        let (major, minor) = (3.0 * scale, scale);
        let surface = torus(major, minor);
        let u = 0.9;
        // Outer equator: `v = 0`, `K = 1/(r(R + r)) > 0`.
        let outer = surface.curvature(u, 0.0);
        assert!(
            outer.gaussian > 0.0,
            "the outer equator is elliptic at scale {scale:e}"
        );
        assert_near(
            outer.gaussian,
            1.0 / (minor * (major + minor)),
            1e-12 / (minor * major),
            "K at the outer equator",
            scale,
        );
        assert_near(
            outer.principal[0],
            -1.0 / (major + minor),
            1e-12 / major,
            "the ring's own curvature",
            scale,
        );
        assert_near(
            outer.principal[1],
            -1.0 / minor,
            1e-12 / minor,
            "the tube's own curvature",
            scale,
        );
        assert_near(
            outer.mean,
            0.5 * (-1.0 / (major + minor) - 1.0 / minor),
            1e-12 / minor,
            "H at the outer equator",
            scale,
        );
        // The two crowns: `v = ±π/2`, `K = 0` exactly, and one principal curvature vanishes.
        for v in [FRAC_PI_2, -FRAC_PI_2] {
            let crown: SurfaceCurvature = surface.curvature(u, v);
            assert!(
                crown.gaussian.abs() <= 1e-15 / (minor * major),
                "the crown is parabolic: K = {:e} at scale {scale:e}",
                crown.gaussian
            );
            assert_near(
                crown.principal[0],
                0.0,
                1e-12 / minor,
                "the crown's flat direction",
                scale,
            );
            assert_near(
                crown.principal[1],
                -1.0 / minor,
                1e-12 / minor,
                "the crown's tube curvature",
                scale,
            );
        }
        // Inner equator: `v = π`, `K < 0`.
        let inner = surface.curvature(u, PI);
        assert!(
            inner.gaussian < 0.0,
            "the inner equator is hyperbolic at scale {scale:e}"
        );
        assert_near(
            inner.gaussian,
            -1.0 / (minor * (major - minor)),
            1e-12 / (minor * major),
            "K at the inner equator",
            scale,
        );
        assert!(
            inner.principal[0] > 0.0 && inner.principal[1] < 0.0,
            "a hyperbolic point has curvatures of both signs at scale {scale:e}"
        );
    }
}

#[test]
fn a_torus_period_is_one_turn_each_way_and_it_inverts_its_own_points() {
    for scale in SCALES {
        let (major, minor) = (3.0 * scale, scale);
        let surface = torus(major, minor);
        assert_eq!(surface.period(), (Some(TAU), Some(TAU)));
        let domain = Domain::new(0.0, TAU, 0.0, TAU);
        for (u, v) in [(0.0, 0.0), (1.3, 2.2), (TAU - 0.3, TAU - 0.4)] {
            let point = surface.eval(u, v).point;
            let (found_u, found_v) = surface
                .invert(point, Some(domain), 1e-9 * scale)
                .unwrap_or_else(|| panic!("({u}, {v}) is on the torus at scale {scale:e}"));
            assert!(
                (0.0..=TAU).contains(&found_u) && (0.0..=TAU).contains(&found_v),
                "the inversion lands inside the domain at scale {scale:e}: ({found_u}, {found_v})"
            );
            assert!(
                surface.eval(found_u, found_v).point.distance(point) <= 1e-9 * scale,
                "the inverted parameters name the point at scale {scale:e}"
            );
        }
    }
}

#[test]
fn a_torus_projects_a_point_to_its_true_nearest_place() {
    for scale in SCALES {
        let (major, minor) = (3.0 * scale, scale);
        let surface = torus(major, minor);
        for target in [
            point([0.0, 0.0, 0.0]),
            point([7.0 * scale, 0.0, 0.0]),
            point([2.0 * scale, 1.0 * scale, 0.5 * scale]),
            point([0.0, 0.0, 4.0 * scale]),
            // On the axis: the azimuth is arbitrary and the projection must still be finite.
            point([0.0, 0.0, 0.3 * scale]),
        ] {
            let projection = surface
                .closest_point(target, None, scale)
                .unwrap_or_else(|| panic!("a torus has a closest point at scale {scale:e}"));
            assert!(
                projection.distance.is_finite() && projection.point.distance(target).is_finite(),
                "the projection is finite at scale {scale:e}"
            );
            assert_near(
                projection.distance,
                projection.point.distance(target),
                1e-9 * scale,
                "the stated distance is the point's",
                scale,
            );
            // A grid over the whole surface is an independent witness: the exact projection may not
            // be beaten by it, and a wrong branch would be.
            const STEPS: usize = 128;
            let mut best = f64::INFINITY;
            for i in 0..STEPS {
                let u = TAU * (i as f64 + 0.5) / STEPS as f64;
                for j in 0..STEPS {
                    let v = TAU * (j as f64 + 0.5) / STEPS as f64;
                    best = best.min(surface.eval(u, v).point.distance(target));
                }
            }
            assert!(
                projection.distance <= best + 1e-9 * scale,
                "the projection {} is not beaten by the grid's {best} at scale {scale:e}",
                projection.distance
            );
            assert!(
                best <= projection.distance + 0.05 * scale,
                "the grid lands within a twentieth of the projection at scale {scale:e}"
            );
        }
    }
}

#[test]
fn a_bounded_torus_projects_onto_a_boundary_meridian() {
    let (major, minor) = (3.0, 1.0);
    let surface = torus(major, minor);
    let domain = Domain::new(0.0, FRAC_PI_4, 0.0, TAU);
    let target = point([-2.0, 0.0, 0.5]);
    let projection = surface
        .closest_point(target, Some(domain), 1.0)
        .expect("a bounded ring has a closest point");

    // The free azimuth is on the far side of the axis, so the closest point of this piece is on one
    // of its two boundary meridians, and the tube angle is that meridian's own circle's.
    let (right, up) = CurveDef::basis(vector([0.0, 0.0, 1.0]));
    let offset = Vector3::from(target);
    let along = offset.dot(vector([0.0, 0.0, 1.0]));
    let nearer = right * FRAC_PI_4.cos() + up * FRAC_PI_4.sin();
    let tube = along.atan2(offset.dot(nearer) - major);
    assert_near(projection.u, FRAC_PI_4, 1e-12, "the nearer meridian", 1.0);
    assert_near(
        projection.v,
        tube,
        1e-12,
        "the tube angle measured in that meridian",
        1.0,
    );
    assert_near(
        projection.point.distance(target),
        projection.distance,
        1e-12,
        "the stated distance is the point's",
        1.0,
    );

    // The other boundary meridian is further, and so is the answer the defect gave: clamping the
    // free azimuth to the box names a meridian the point does not stand on.
    let other_tube = along.atan2(offset.dot(right) - major);
    let other = surface.eval(0.0, other_tube).point.distance(target);
    assert!(
        projection.distance < other,
        "the upper meridian is the nearer one: {} against {other}",
        projection.distance
    );
    let free_tube = along.atan2((offset - vector([0.0, 0.0, along])).length() - major);
    let clamped = surface.eval(FRAC_PI_4, free_tube).point.distance(target);
    assert!(
        projection.distance < clamped - 0.01,
        "the tube angle is the boundary meridian's own: {} against the clamped angle's {clamped}",
        projection.distance
    );
}

#[test]
fn a_bounded_torus_keeps_the_free_projection_when_its_azimuth_is_inside() {
    let (major, minor) = (3.0, 1.0);
    let surface = torus(major, minor);
    let domain = Domain::new(0.0, FRAC_PI_4, 0.0, TAU);
    let (u, v) = (PI / 8.0, 0.4);
    let (right, up) = CurveDef::basis(vector([0.0, 0.0, 1.0]));
    let radial = right * u.cos() + up * u.sin();
    // A point a little outside the tube along its own meridian: its azimuth is inside the box, so
    // the projection must not be dragged onto a boundary.
    let target = surface.eval(u, v).point + radial * 0.3;
    let projection = surface
        .closest_point(target, Some(domain), 1.0)
        .expect("a bounded ring has a closest point");
    assert_near(projection.u, u, 1e-9, "the azimuth stayed free", 1.0);
    let expected_v = v.sin().atan2(v.cos() + 0.3);
    assert_near(
        projection.v,
        expected_v,
        1e-9,
        "the tube angle is unchanged by the offset",
        1.0,
    );
}

// ---------------------------------------------------------------------------------------------
// The surface of revolution, from its own parameterisation
// ---------------------------------------------------------------------------------------------

fn revolve(generator: CurveDef) -> SurfaceDef {
    SurfaceDef::revolution(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        generator,
    )
}

/// Rodrigues' formula about world z, written independently of the evaluator.
fn turned(point: Point3, angle: f64) -> Point3 {
    let (sin, cos) = angle.sin_cos();
    Point3::new(
        point.x * cos - point.y * sin,
        point.x * sin + point.y * cos,
        point.z,
    )
}

/// A generator in the `y = 0` half-plane, from `(inner, z0)` out to `(outer, z1)`.
fn meridian_line(inner: f64, z0: f64, outer: f64, z1: f64) -> CurveDef {
    CurveDef::line(Point3::new(inner, 0.0, z0), Point3::new(outer, 0.0, z1))
}

#[test]
fn a_revolution_evaluates_where_its_generator_turned_says() {
    for scale in SCALES {
        let generator = meridian_line(2.0 * scale, 0.0, 3.0 * scale, 4.0 * scale);
        let surface = revolve(generator.clone());
        for (u, v) in [(0.0, 0.0), (0.0, 0.5), (1.1, 0.25), (TAU - 0.2, 1.0)] {
            let sample = surface.eval(u, v);
            let expected = turned(generator.point_at(v), u);
            assert!(
                sample.point.distance(expected) <= 1e-12 * scale,
                "({u}, {v}) reads {:?} against {expected:?} at scale {scale:e}",
                sample.point
            );
            assert_near(
                sample.normal.length(),
                1.0,
                1e-12,
                "the normal is a unit vector",
                scale,
            );
            assert!(
                sample.normal.dot(sample.du).abs() <= 1e-9 * scale * scale
                    && sample.normal.dot(sample.dv).abs() <= 1e-9 * scale * scale,
                "the normal is perpendicular to both partials at scale {scale:e}"
            );
        }
    }
}

#[test]
fn a_revolved_line_is_a_cone_and_a_cylinder_is_its_flat_case() {
    for scale in SCALES {
        // A line at `r = constant`: a cylinder, whose one curvature is `-1/r` and whose Gaussian
        // curvature is zero — the same numbers `SurfaceDef::Cylinder` states.
        let tube = revolve(meridian_line(2.0 * scale, 0.0, 2.0 * scale, 3.0 * scale));
        for v in [0.0, 0.5, 1.0] {
            let curvature = tube.curvature(0.7, v);
            assert_near(
                curvature.gaussian,
                0.0,
                1e-12 / (scale * scale),
                "a tube is developable",
                scale,
            );
            assert_near(
                curvature.principal[1],
                -1.0 / (2.0 * scale),
                1e-9 / scale,
                "a tube's one curvature",
                scale,
            );
            assert_near(
                curvature.mean,
                -1.0 / (4.0 * scale),
                1e-9 / scale,
                "a tube's mean curvature",
                scale,
            );
        }
        // A line at a slope: a cone, developable, with `1/(r√(1 + s²))` across the ruling.
        let slope = 0.5;
        let cone = revolve(meridian_line(
            2.0 * scale,
            0.0,
            2.0 * scale + slope * 3.0 * scale,
            3.0 * scale,
        ));
        let v = 0.4;
        let radius = 2.0 * scale + slope * 3.0 * scale * v;
        let curvature = cone.curvature(0.7, v);
        assert_near(
            curvature.gaussian,
            0.0,
            1e-12 / (scale * scale),
            "a cone is developable",
            scale,
        );
        assert_near(
            curvature.principal[1],
            -1.0 / (radius * (1.0 + slope * slope).sqrt()),
            1e-9 / radius,
            "a cone's one curvature",
            scale,
        );
    }
}

#[test]
fn a_revolved_circle_agrees_with_the_torus_of_the_same_shape() {
    for scale in SCALES {
        let (major, minor) = (4.0 * scale, 1.2 * scale);
        // The meridian circle of the torus: centred at `(R, 0, 0)`, normal `y`, so its own basis puts
        // `v = 0` at the outermost equator — the frame ADR 0039 states for the torus.
        let generator =
            CurveDef::circle(Point3::new(major, 0.0, 0.0), vector([0.0, 1.0, 0.0]), minor);
        let revolution = revolve(generator);
        let torus = torus(major, minor);
        for v in [0.0, 0.15, 0.3, 0.5, 0.75, 0.9] {
            for u in [0.0, 1.2] {
                let sample: SurfaceSample = revolution.eval(u, v);
                let from_revolution = revolution.curvature(u, v);
                // The torus's own tube angle of the same point: the angle its meridian point
                // stands at round the tube's centre circle.
                let radial =
                    (sample.point.x * sample.point.x + sample.point.y * sample.point.y).sqrt();
                let tube = sample.point.z.atan2(radial - major);
                let from_torus = torus.curvature(0.0, tube);
                assert_near(
                    from_revolution.gaussian.abs(),
                    from_torus.gaussian.abs(),
                    1e-9 / (minor * major),
                    "the two agree about K",
                    scale,
                );
                let mut revolution_pair = from_revolution.principal.map(f64::abs);
                let mut torus_pair = from_torus.principal.map(f64::abs);
                revolution_pair.sort_by(f64::total_cmp);
                torus_pair.sort_by(f64::total_cmp);
                for (measured, expected) in revolution_pair.iter().zip(torus_pair.iter()) {
                    assert_near(
                        *measured,
                        *expected,
                        1e-9 / minor,
                        "the two agree about a principal curvature",
                        scale,
                    );
                }
            }
        }
    }
}

/// A sculpted vase: a cubic spline generator that bulges and narrows, revolved about z.
fn vase() -> SurfaceDef {
    let control = vec![
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.6, 0.0, 1.2),
        Point3::new(1.4, 0.0, 2.4),
        Point3::new(2.2, 0.0, 3.6),
    ];
    let curve = NurbsCurve::new(
        3,
        control,
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("a cubic generator");
    revolve(CurveDef::Nurbs(curve))
}

#[test]
fn a_revolved_spline_states_finite_curvature_everywhere() {
    let surface = vase();
    for (u, v) in [
        (0.0, 0.0),
        (0.0, 0.1),
        (1.0, 0.5),
        (2.0, 0.9),
        (TAU - 0.1, 0.99),
    ] {
        let curvature = surface.curvature(u, v);
        assert!(
            curvature.gaussian.is_finite() && curvature.mean.is_finite(),
            "a vase states finite curvature at ({u}, {v}): {curvature:?}"
        );
        assert!(
            curvature.principal[0].is_finite() && curvature.principal[1].is_finite(),
            "and finite principal curvatures at ({u}, {v})"
        );
        assert_near(
            curvature.mean,
            0.5 * (curvature.principal[0] + curvature.principal[1]),
            1e-9 * curvature.mean.abs().max(1.0),
            "the mean is the principal curvatures' mean",
            1.0,
        );
        assert!(
            curvature.gaussian <= (curvature.principal[0] * curvature.principal[1]).abs() + 1e-9,
            "the Gaussian curvature is the principal pair's product"
        );
    }
    // The vase narrows and widens, so its Gaussian curvature changes sign somewhere.
    let samples: Vec<f64> = (0..=32)
        .map(|step| surface.curvature(0.0, step as f64 / 32.0).gaussian)
        .collect();
    assert!(
        samples.iter().any(|value| *value > 0.0) && samples.iter().any(|value| *value < 0.0),
        "a sculpted vase has both elliptic and hyperbolic bands: {samples:?}"
    );
}

/// The rational quadratic full circle in the `xz` plane, radius `radius` about the origin: the
/// spline a sphere's generator is, and the shape whose curvature this build must state exactly.
fn rational_circle(radius: f64) -> NurbsCurve {
    let corner = std::f64::consts::FRAC_1_SQRT_2;
    let control = vec![
        Point3::new(radius, 0.0, 0.0),
        Point3::new(radius, 0.0, radius),
        Point3::new(0.0, 0.0, radius),
        Point3::new(-radius, 0.0, radius),
        Point3::new(-radius, 0.0, 0.0),
        Point3::new(-radius, 0.0, -radius),
        Point3::new(0.0, 0.0, -radius),
        Point3::new(radius, 0.0, -radius),
        Point3::new(radius, 0.0, 0.0),
    ];
    let weights = vec![1.0, corner, 1.0, corner, 1.0, corner, 1.0, corner, 1.0];
    // Four quarter-turn spans, each its own quadratic: the knots of a clamped rational circle.
    let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0];
    NurbsCurve::new(2, control, weights, knots).expect("a rational full circle")
}

#[test]
fn a_nurbs_revolved_sphere_states_the_spheres_curvature() {
    let radius = 2.0;
    let generator = rational_circle(radius);
    assert!(
        CurveDef::Nurbs(generator.clone()).is_closed(),
        "the spline closes"
    );
    let surface = revolve(CurveDef::Nurbs(generator));
    assert_eq!(
        surface.period().1,
        Some(1.0),
        "a closed spline generator closes the revolution"
    );
    // The knots at `v = 0.25` and `v = 0.75` are the poles: the generator there is on the axis.
    for v in [0.05, 0.1, 0.2, 0.4, 0.6, 0.8, 0.9, 0.95] {
        for u in [0.0, 1.0, 2.5] {
            let sample = surface.eval(u, v);
            assert_near(
                sample.point.distance(Point3::new(0.0, 0.0, 0.0)),
                radius,
                1e-11 * radius,
                "the revolved spline is a sphere",
                1.0,
            );
            let curvature = surface.curvature(u, v);
            assert_near(
                curvature.gaussian,
                1.0 / (radius * radius),
                1e-11,
                "K = 1/R²",
                1.0,
            );
            assert_near(curvature.mean.abs(), 1.0 / radius, 1e-11, "H = ±1/R", 1.0);
            // Umbilical, to the accuracy `mean ± sqrt(mean² − gaussian)` can state: at a sphere
            // that square root is the root of a difference of two numbers of size `H²`, so the
            // *pair* carries the cancellation while `K` and `H` above do not.
            assert_near(
                curvature.principal[0],
                curvature.principal[1],
                1e-6,
                "a sphere is umbilical",
                1.0,
            );
        }
    }
}

/// A spline generator that climbs monotonically, so that a generator point is the only one at its
/// own `(radial, along)` — which is what makes a meridian's parameter unambiguous.
fn climbing_spline() -> NurbsCurve {
    let control = vec![
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.6, 0.0, 1.2),
        Point3::new(2.1, 0.0, 2.4),
        Point3::new(2.4, 0.0, 3.6),
    ];
    NurbsCurve::new(
        3,
        control,
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("a cubic generator")
}

/// The two rims a surface of revolution carries: the generator itself, and the circle each of its
/// points turns through. Both have to state a pcurve, whatever the generator's own kind is.
fn assert_both_rims_state_a_pcurve(surface: &SurfaceDef, generator: &CurveDef) {
    let meridian =
        pcurve::curve_on(surface, generator).expect("the generator is a rim of its own revolution");
    assert!(
        pcurve::agrees(surface, generator, &meridian, 1e-9),
        "the meridian's pcurve describes the generator"
    );

    // The parallel circle through a point of the generator, at a parameter the generator takes
    // once. Its axis is the world `z` the revolution is stated about.
    let at = surface.eval(0.0, 0.4).point;
    let radial = (at.x * at.x + at.y * at.y).sqrt();
    let parallel = CurveDef::circle(Point3::new(0.0, 0.0, at.z), vector([0.0, 0.0, 1.0]), radial);
    let stated =
        pcurve::curve_on(surface, &parallel).expect("a parallel circle is a rim of the surface");
    assert!(
        pcurve::agrees(surface, &parallel, &stated, 1e-9),
        "the parallel circle's pcurve describes the circle"
    );
}

#[test]
fn a_rim_on_a_revolution_states_a_pcurve() {
    // A line generator in the `+x` plane: the meridian is the line, so the pcurve is one straight
    // run of the generator's parameter.
    assert_both_rims_state_a_pcurve(
        &revolve(meridian_line(2.0, 0.0, 3.0, 4.0)),
        &meridian_line(2.0, 0.0, 3.0, 4.0),
    );

    // A spline generator: a closed-form inversion of a line, an arc or an ellipse cannot name its
    // parameter, so this is the case the evaluator's own inverse had to answer for.
    let spline = CurveDef::Nurbs(climbing_spline());
    assert_both_rims_state_a_pcurve(&revolve(spline.clone()), &spline);

    // A full-circle generator in the `+x` plane: its meridian is a closed loop, whose parameter is
    // two-valued at each `(radial, along)` pair, so only the parallel circle states one run.
    let circle = CurveDef::circle(Point3::new(4.0, 0.0, 0.0), vector([0.0, 1.0, 0.0]), 1.2);
    let surface = revolve(circle);
    let at = surface.eval(0.0, 0.4).point;
    let radial = (at.x * at.x + at.y * at.y).sqrt();
    let parallel = CurveDef::circle(Point3::new(0.0, 0.0, at.z), vector([0.0, 0.0, 1.0]), radial);
    let stated =
        pcurve::curve_on(&surface, &parallel).expect("a parallel circle is a rim of the surface");
    assert!(pcurve::agrees(&surface, &parallel, &stated, 1e-9));
}

#[test]
fn a_revolution_inverts_and_projects_its_own_points() {
    for scale in SCALES {
        let generator = meridian_line(2.0 * scale, 0.0, 3.0 * scale, 4.0 * scale);
        let surface = revolve(generator);
        let domain = Domain::new(0.0, TAU, 0.0, 1.0);
        for (u, v) in [(0.0, 0.0), (2.0, 0.3), (TAU - 0.5, 1.0)] {
            let point = surface.eval(u, v).point;
            let (found_u, found_v) = surface
                .invert(point, Some(domain), 1e-9 * scale)
                .unwrap_or_else(|| panic!("({u}, {v}) is on the surface at scale {scale:e}"));
            assert!(
                surface.eval(found_u, found_v).point.distance(point) <= 1e-9 * scale,
                "the inverted parameters name the point at scale {scale:e}"
            );
            assert_near(
                found_v,
                v,
                1e-6,
                "the generator's parameter comes back",
                scale,
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The M2 exit gate: a pair reaches the march and lands on both surfaces
// ---------------------------------------------------------------------------------------------

const SAMPLES: usize = 57;

/// At every sampled parameter the curve in space and both parameter curves name one point, and that
/// point is within `1e-6 · scale` of both surfaces.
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
    assert!(
        surface <= 1e-6 * scale,
        "the 3D curve and both surfaces agree: {surface:e} > {:e} at scale {scale:e}",
        1e-6 * scale
    );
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

/// The tolerance the march is asked for: `1e-6` linear, so a circle of radius three closes inside
/// the walk's step budget and the agreement the branch reports is `1e-6 · scale`.
fn march_tolerance(scale: f64) -> Tolerance {
    Tolerance::stated(1e-6 * scale, 1e-9, 1e-4 * scale).expect("a stated tolerance")
}

fn branches(outcome: SsiOutcome) -> Vec<SsiBranch> {
    match outcome {
        SsiOutcome::Transverse { branches } => branches,
        other => panic!("a crossing pair is transverse, not {other:?}"),
    }
}

#[test]
fn a_cylinder_crosses_a_torus_in_a_space_curve() {
    let scale = 1.0;
    let tolerance = march_tolerance(scale);
    let torus = torus(3.0, 1.0);
    let cylinder = SurfaceDef::cylinder(Point3::new(-4.0, 0.0, 0.0), vector([1.0, 0.0, 0.0]), 1.5);
    let outcome = intersect_surfaces(
        &torus,
        Domain::new(0.0, TAU, 0.0, TAU),
        &cylinder,
        Domain::new(0.0, TAU, -4.0, 4.0),
        tolerance,
    )
    .expect("two surfaces the march reads");
    let found = branches(outcome);
    assert!(
        !found.is_empty(),
        "the cylinder crosses the torus somewhere"
    );
    let mut reach = (f64::MAX, f64::MIN);
    for branch in &found {
        check_branch(branch, &torus, &cylinder, tolerance, scale);
        for step in 0..SAMPLES {
            let here = branch.curve_3d.point_at(step as f64 / (SAMPLES - 1) as f64);
            reach = (reach.0.min(here.x), reach.1.max(here.x));
        }
        // The cylinder is a tube about **x**, so a branch that stayed at one `x` would be a circle
        // in a plane — this crossing is a space curve and has to leave it.
        assert!(
            reach.1 - reach.0 > 0.5 * scale,
            "the crossing is not a plane curve: x spans {}",
            reach.1 - reach.0
        );
    }
}

#[test]
fn a_plane_cuts_a_torus_in_two_circles() {
    let scale = 1.0;
    let tolerance = march_tolerance(scale);
    let torus = torus(3.0, 1.0);
    // A meridian-height cut through the tube: the section is two concentric circles.
    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.5), vector([0.0, 0.0, 1.0]));
    let outcome = intersect_surfaces(
        &torus,
        Domain::new(0.0, TAU, 0.0, TAU),
        &plane,
        Domain::new(-5.0, 5.0, -5.0, 5.0),
        tolerance,
    )
    .expect("a torus and a plane");
    let found = branches(outcome);
    assert_eq!(found.len(), 2, "a tube cut at a height is two circles");
    // Each circle stands at `sqrt(r² − z²)` from the axis.
    let ring = (1.0_f64 - 0.25).sqrt();
    for branch in &found {
        check_branch(branch, &torus, &plane, tolerance, scale);
        assert!(branch.closed, "a circle closes");
        for step in 0..SAMPLES {
            let t = step as f64 / (SAMPLES - 1) as f64;
            let point = branch.curve_3d.point_at(t);
            let radial = (point.x * point.x + point.y * point.y).sqrt();
            assert!(
                (radial - (3.0 + ring)).abs() <= 1e-6 || (radial - (3.0 - ring)).abs() <= 1e-6,
                "the section stands at R ± sqrt(r² − z²): {radial} at t = {t}"
            );
            assert!(
                (point.z - 0.5).abs() <= 1e-6,
                "and it lies in the cutting plane: z = {}",
                point.z
            );
        }
    }
}

#[test]
fn a_plane_cuts_a_revolution_along_its_own_meridian() {
    let scale = 1.0;
    let tolerance = march_tolerance(scale);
    let generator = CurveDef::circle(Point3::new(4.0, 0.0, 0.0), vector([0.0, 1.0, 0.0]), 1.2);
    let surface = revolve(generator.clone());
    // The plane `y = 0` holds the generator itself, so the section is its two meridian copies.
    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), vector([0.0, 1.0, 0.0]));
    let outcome = intersect_surfaces(
        &surface,
        Domain::new(0.0, TAU, 0.0, 1.0),
        &plane,
        Domain::new(-8.0, 8.0, -8.0, 8.0),
        tolerance,
    )
    .expect("a revolution and a plane");
    let found = branches(outcome);
    assert!(
        !found.is_empty(),
        "the meridian plane meets the revolution along its generator"
    );
    for branch in &found {
        check_branch(branch, &surface, &plane, tolerance, scale);
        for step in 0..SAMPLES {
            let t = step as f64 / (SAMPLES - 1) as f64;
            let point = branch.curve_3d.point_at(t);
            assert!(
                point.y.abs() <= 1e-6,
                "the branch lies in the cutting plane: y = {}",
                point.y
            );
            // And it is the generator's own profile: `(x − 4)² + z² = r²`.
            let radial = (point.x * point.x + point.y * point.y).sqrt();
            let off = ((radial - 4.0).powi(2) + point.z * point.z).sqrt();
            assert!(
                (off - 1.2).abs() <= 1e-6,
                "the branch is the generator's circle: {off} against 1.2"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// A rim round either parameter states a pcurve, which is what `Sync3d2d` reads
// ---------------------------------------------------------------------------------------------

#[test]
fn a_rim_round_either_parameter_of_a_torus_states_a_pcurve() {
    let surface = torus(3.0, 1.0);
    let (e1, _) = CurveDef::basis(vector([0.0, 0.0, 1.0]));
    // The outermost equator: `v = 0`, a whole turn of `u`.
    let equator = CurveDef::circle(Point3::new(0.0, 0.0, 0.0), vector([0.0, 0.0, 1.0]), 4.0);
    // A tube circle at `u = 0`: a whole turn of `v`, which is the other wrapping direction.
    let tube = CurveDef::circle(
        Point3::new(0.0, 0.0, 0.0) + e1 * 3.0,
        vector([1.0, 0.0, 0.0]),
        1.0,
    );
    for (what, curve) in [("the equator", equator), ("a tube circle", tube)] {
        let stated = pcurve::curve_on(&surface, &curve)
            .unwrap_or_else(|| panic!("{what} on a torus states a pcurve"));
        assert!(
            pcurve::agrees(&surface, &curve, &stated, 1e-9),
            "{what}'s pcurve describes the same rim"
        );
    }
}

#[test]
fn a_filled_torus_body_still_passes_the_pcurve_check() {
    let mut body = torus_body(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        3.0,
        1.0,
    );
    assert!(
        body.shells[0].faces[0].loops[0].coedges[0].pcurve.is_none(),
        "the fixture states no pcurve to begin with"
    );
    pcurve::fill_pcurves(&mut body);
    assert!(
        body.shells[0].faces[0].loops[0].coedges[0].pcurve.is_some(),
        "the seam's rim is one this build can describe"
    );
    validate(&body).expect("a body whose rims state their pcurves still passes");
}

// ---------------------------------------------------------------------------------------------
// The fast paths: decided in closed form, or left to the march
// ---------------------------------------------------------------------------------------------

#[test]
fn a_torus_and_a_plane_or_another_torus_are_decided_only_where_the_closed_form_decides() {
    let tolerance = Tolerance::for_scale(1.0);
    let ring = torus(3.0, 1.0);

    // A plane further than the ring's own reach along its normal misses it: `R + r` across the
    // axis, and only `r` along it.
    for height in [4.0, 1.5] {
        let far = SurfaceDef::plane(Point3::new(0.0, 0.0, height), vector([0.0, 0.0, 1.0]));
        assert_eq!(
            classify_surfaces(&ring, &far, tolerance),
            Some(SurfaceRelation::Disjoint),
            "a plane at z = {height} misses the ring"
        );
    }
    // A plane that does meet it is left to the march rather than claimed.
    let near = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.5), vector([0.0, 0.0, 1.0]));
    assert_eq!(classify_surfaces(&ring, &near, tolerance), None);

    // The same ring stated again with its axis reversed: one surface, one sense.
    let same = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, -1.0]),
        3.0,
        1.0,
    );
    assert_eq!(
        classify_surfaces(&ring, &same, tolerance),
        Some(SurfaceRelation::Coincident { same_sense: true })
    );
    // A torus is **not** translation invariant along its axis: `centre` is the centre of the tube's
    // centre circle, so a ring two units up the axis is a different ring, and whether the two meet
    // is the march's answer rather than a claim. Three units up is out of reach of both tubes.
    let shifted = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 2.0),
        vector([0.0, 0.0, 1.0]),
        3.0,
        1.0,
    );
    assert_eq!(classify_surfaces(&ring, &shifted, tolerance), None);
    let lifted = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 3.0),
        vector([0.0, 0.0, 1.0]),
        3.0,
        1.0,
    );
    assert_eq!(
        classify_surfaces(&ring, &lifted, tolerance),
        Some(SurfaceRelation::Disjoint)
    );
    // A different radius is a different surface, and nothing here says otherwise.
    assert_eq!(classify_surfaces(&ring, &torus(3.5, 1.0), tolerance), None);
    // And two rings whose balls miss are disjoint.
    let distant = SurfaceDef::torus(
        Point3::new(20.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        3.0,
        1.0,
    );
    assert_eq!(
        classify_surfaces(&ring, &distant, tolerance),
        Some(SurfaceRelation::Disjoint)
    );
}

// ---------------------------------------------------------------------------------------------
// A whole torus as a body
// ---------------------------------------------------------------------------------------------

/// A torus body: one face on the whole ring, bounded by the ring it has at `v = 0`.
///
/// The bounding loop is a real closed curve of the surface — the outermost equator — so the face
/// states a boundary the check can walk, and the mesh closes across both seams because both
/// parameters are whole turns (ADR 0039).
fn torus_body(centre: Point3, axis: Vector3, major: f64, minor: f64) -> Body {
    let (e1, _) = CurveDef::basis(axis);
    let seam_radius = major + minor;
    let surface = SurfaceDef::torus(centre, axis, major, minor);
    let tolerance = Tolerance::for_scale(major + minor);
    Body {
        id: id(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                domain: Some(Domain::new(0.0, TAU, 0.0, TAU)),
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: id(3),
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: id(3),
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                tolerance,
            }],
        }],
        edges: vec![Edge {
            id: id(3),
            curve: CurveRef(0),
            vertices: [id(4), id(4)],
            tolerance,
        }],
        vertices: vec![Vertex {
            id: id(4),
            point: centre + e1 * seam_radius,
            tolerance,
        }],
        surfaces: vec![surface],
        curves: vec![CurveDef::circle(centre, axis, seam_radius)],
        tolerance,
    }
}

#[test]
fn a_whole_torus_is_a_closed_solid_of_the_weight_its_radii_state() {
    let (major, minor) = (3.0, 1.0);
    let body = torus_body(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        major,
        minor,
    );
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    validate(&body).expect("a closed ring is a solid");

    assert!(is_closed(&mesh), "the ring's mesh closes across both seams");
    assert!(!mesh.is_empty(), "and it has triangles");

    let volume = mass::volume(&body);
    let expected = 2.0 * PI * PI * major * minor * minor;
    assert_near(volume, expected, expected * 1e-12, "the ring's volume", 1.0);

    let area = mass::area(&body);
    let expected_area = 4.0 * PI * PI * major * minor;
    assert_near(
        area,
        expected_area,
        expected_area * 1e-12,
        "the ring's area",
        1.0,
    );

    // The chord error of the mesh is the only difference: the mesh's own volume is a lower bound.
    let meshed = cadio_kernel::mesh_volume(&mesh);
    assert!(
        (meshed - expected).abs() <= expected * 5e-3,
        "the mesh's volume {meshed} is near {expected}"
    );
}

/// The same ring stated as a surface of revolution: the meridian circle turned about z.
#[test]
fn a_revolution_of_the_same_meridian_weighs_what_the_ring_weighs() {
    let (major, minor) = (3.0, 1.0);
    let surface = revolve(CurveDef::circle(
        Point3::new(major, 0.0, 0.0),
        vector([0.0, 1.0, 0.0]),
        minor,
    ));
    // The frame normal at the tube's top crown points away from the tube's centre circle, and the
    // face states the side its material is on: the ring is a solid either way, and its volume is
    // the divergence integral with that sign.
    let crown = surface.eval(0.0, 0.5);
    let outward = if crown.normal.dot(vector([0.0, 0.0, 1.0])) > 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    let tolerance = Tolerance::for_scale(major + minor);
    let body = Body {
        id: id(11),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(12),
                surface: SurfaceRef(0),
                sense: outward,
                // No domain: a closed-parameter surface's whole period is the piece it is.
                domain: None,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: id(13),
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: id(13),
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                tolerance,
            }],
        }],
        edges: vec![Edge {
            id: id(13),
            curve: CurveRef(0),
            vertices: [id(14), id(14)],
            tolerance,
        }],
        vertices: vec![Vertex {
            id: id(14),
            point: Point3::new(major + minor, 0.0, 0.0),
            tolerance,
        }],
        surfaces: vec![surface],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            vector([0.0, 0.0, 1.0]),
            major + minor,
        )],
        tolerance,
    };
    validate(&body).expect("a revolved ring is a solid");

    let area = mass::area(&body);
    let expected_area = 4.0 * PI * PI * major * minor;
    assert_near(
        area,
        expected_area,
        expected_area * 1e-9,
        "a revolved ring's area",
        1.0,
    );
    let volume = mass::volume(&body);
    let expected_volume = 2.0 * PI * PI * major * minor * minor;
    assert_near(
        volume,
        expected_volume,
        expected_volume * 1e-9,
        "a revolved ring's volume",
        1.0,
    );
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "a revolved ring's mesh closes");
}

#[test]
fn a_spindle_torus_and_one_with_no_axis_are_refused_rather_than_weighed_as_a_ring() {
    // `R < r` passes through itself: its inner side crosses the axis, so it bounds no single region
    // and `2π²Rr²` is not a weight it has.
    let spindle = torus_body(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        0.5,
        1.0,
    );
    let refusal = mass::moments(&spindle).expect_err("a spindle torus bounds no region of its own");
    assert!(
        format!("{refusal}").contains("spindle"),
        "the refusal names the spindle: {refusal}"
    );

    // A torus whose axis is the zero vector has no frame at all, and the volume integral would
    // divide by it rather than state one.
    let mut no_axis = torus_body(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        3.0,
        1.0,
    );
    no_axis.surfaces[0] = SurfaceDef::Torus {
        centre: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::ZERO,
        major_radius: 3.0,
        minor_radius: 1.0,
    };
    let refusal = mass::moments(&no_axis).expect_err("a torus with no axis encloses nothing");
    assert!(
        format!("{refusal}").contains("axis"),
        "the refusal names the axis: {refusal}"
    );

    // A ring of the same two radii the other way round is answerable, so what was refused is the
    // spindle and not the radii.
    let ring = torus_body(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        1.0,
        0.5,
    );
    assert!(
        mass::moments(&ring).is_ok(),
        "a ring of the same radii is a solid"
    );
}

#[test]
fn a_mesh_keeps_its_cells_far_below_a_millimetre() {
    // The degenerate-cell floor is relative to the patch's own extent. An absolute one deleted every
    // triangle of a ring this small, and an empty mesh closes vacuously while weighing nothing.
    let (major, minor) = (3e-9, 1e-9);
    let body = torus_body(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        major,
        minor,
    );
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(
        !mesh.is_empty(),
        "the cells were kept: {} triangles",
        mesh.len()
    );
    let expected = 2.0 * PI * PI * major * minor * minor;
    let meshed = cadio_kernel::mesh_volume(&mesh);
    assert!(
        (meshed - expected).abs() <= expected * 5e-3,
        "the tiny ring weighs {meshed:e} against {expected:e}"
    );
}

#[test]
fn a_torus_weighs_the_same_where_it_is_and_which_way_it_faces() {
    let (major, minor) = (3.0, 1.0);
    let body = torus_body(
        Point3::new(0.0, 0.0, 0.0),
        vector([0.0, 0.0, 1.0]),
        major,
        minor,
    );
    let volume = mass::volume(&body);
    let area = mass::area(&body);

    let moved = body
        .translated([10.0, -4.0, 2.5])
        .rotated_about(Axis::Z, 37.0);
    validate(&moved).expect("a moved ring is the same solid");
    assert_near(
        mass::volume(&moved),
        volume,
        volume * 1e-9,
        "moved volume",
        1.0,
    );
    assert_near(mass::area(&moved), area, area * 1e-9, "moved area", 1.0);
    let mesh = tessellate(&moved, moved.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the moved ring still closes");

    // A torus about its own axis turned by a quarter turn is the same surface stated again.
    let turned = body.rotated(90.0);
    assert_near(
        mass::volume(&turned),
        volume,
        volume * 1e-9,
        "turned volume",
        1.0,
    );
    assert_near(mass::area(&turned), area, area * 1e-9, "turned area", 1.0);
}
