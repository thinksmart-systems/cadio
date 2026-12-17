//! Every surface kind answers the same five questions, and puts a point back where it came from.
//!
//! Each case is stated at a millimetre part, a metre part and a ten-metre part, and turned off
//! every world axis, because a parameter frame that only works on one scale or one orientation is
//! not the frame this trait promises.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::TAU;

use cadio_kernel::surface_eval::{SurfaceCurvature, SurfaceEval};
use cadio_model::{CurveDef, Domain, NurbsSurface, Point3, SurfaceDef, Vector3};

const SCALES: [f64; 3] = [1e-3, 1.0, 1e4];

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn vector(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::new(x, y, z)
}

/// A direction off every world axis, so an orientation bug cannot hide behind an axis.
fn tilted_axis() -> Vector3 {
    vector(1.0, 2.0, 3.0).normalized().expect("a direction")
}

fn tilted_normal() -> Vector3 {
    vector(1.0, -2.0, 0.5).normalized().expect("a direction")
}

/// A plane patch: degree one in both directions, so it states the plane it lies in exactly. Its
/// point at `(u, v)` is `origin + right·(u·scale) + up·(v·scale)`.
fn plane_patch(scale: f64) -> NurbsSurface {
    let origin = vector(0.3, -0.2, 0.5) * scale;
    let (right, up) = CurveDef::basis(tilted_normal());
    let mut control = Vec::new();
    for i in 0..2 {
        let mut row = Vec::new();
        for j in 0..2 {
            let at = origin + right * (i as f64 * scale) + up * (j as f64 * scale);
            row.push(point(at.x, at.y, at.z));
        }
        control.push(row);
    }
    NurbsSurface::new(
        1,
        1,
        control,
        vec![vec![1.0; 2]; 2],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a plane patch")
}

fn plane_patch_point(scale: f64, u: f64, v: f64) -> Point3 {
    let origin = vector(0.3, -0.2, 0.5) * scale;
    let (right, up) = CurveDef::basis(tilted_normal());
    let at = origin + right * (u * scale) + up * (v * scale);
    point(at.x, at.y, at.z)
}

/// Gaussian and mean curvature read only from the evaluator's points, through the first and second
/// fundamental forms: an independent check on the closed forms, not a second copy of them.
fn fundamental_curvature(surface: &SurfaceDef, u: f64, v: f64) -> (f64, f64) {
    let hu = 1e-3;
    let hv = 1e-2 * v.abs().max(1e-3);
    let at = |u: f64, v: f64| surface.eval(u, v).point;
    let centre = at(u, v);
    let doubled = |plus: Point3, minus: Point3| (plus - centre) + (minus - centre);
    let along_u = doubled(at(u + hu, v), at(u - hu, v)) * (1.0 / (hu * hu));
    let along_v = doubled(at(u, v + hv), at(u, v - hv)) * (1.0 / (hv * hv));
    let mixed = (doubled(at(u + hu, v + hv), at(u - hu, v - hv))
        - doubled(at(u + hu, v - hv), at(u - hu, v + hv)))
        * (1.0 / (4.0 * hu * hv));
    let sample = surface.eval(u, v);
    let (e, f, g) = (
        sample.du.dot(sample.du),
        sample.du.dot(sample.dv),
        sample.dv.dot(sample.dv),
    );
    let (l, m, n) = (
        sample.normal.dot(along_u),
        sample.normal.dot(mixed),
        sample.normal.dot(along_v),
    );
    let denominator = e * g - f * f;
    (
        (l * n - m * m) / denominator,
        (e * n - 2.0 * f * m + g * l) / (2.0 * denominator),
    )
}

/// A quarter cylinder about z: quadratic around the arc, linear along the axis, with the middle
/// control point's weight the cosine of half the span so the arc is a true circle.
fn cylinder_patch(radius: f64) -> NurbsSurface {
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let height = radius;
    NurbsSurface::new(
        2,
        1,
        vec![
            vec![point(radius, 0.0, 0.0), point(radius, 0.0, height)],
            vec![point(radius, radius, 0.0), point(radius, radius, height)],
            vec![point(0.0, radius, 0.0), point(0.0, radius, height)],
        ],
        vec![vec![1.0, 1.0], vec![half, half], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a cylinder patch")
}

struct Case {
    surface: SurfaceDef,
    u: f64,
    v: f64,
}

/// One surface of every kind, at one size, with a parameter safely inside its domain.
fn cases(scale: f64) -> Vec<(&'static str, Case)> {
    vec![
        (
            "plane",
            Case {
                surface: SurfaceDef::plane(
                    point(0.3 * scale, -0.2 * scale, 0.5 * scale),
                    tilted_normal(),
                ),
                u: 0.4 * scale,
                v: -0.7 * scale,
            },
        ),
        (
            "cylinder",
            Case {
                surface: SurfaceDef::cylinder(
                    point(0.1 * scale, 0.2 * scale, -0.3 * scale),
                    tilted_axis(),
                    0.5 * scale,
                ),
                u: 0.7,
                v: 0.3 * scale,
            },
        ),
        (
            "cone",
            Case {
                surface: SurfaceDef::cone(
                    point(-0.2 * scale, 0.1 * scale, 0.4 * scale),
                    tilted_axis(),
                    0.5,
                ),
                u: 1.1,
                v: 0.6 * scale,
            },
        ),
        (
            "sphere",
            Case {
                surface: SurfaceDef::sphere(
                    point(0.3 * scale, 0.4 * scale, -0.1 * scale),
                    0.75 * scale,
                ),
                u: 2.0,
                v: 0.3,
            },
        ),
        (
            "extrusion",
            Case {
                surface: SurfaceDef::Extrusion {
                    generator: Box::new(CurveDef::line(
                        point(0.0, 0.0, 0.0),
                        point(scale, 0.5 * scale, 0.2 * scale),
                    )),
                    direction: vector(0.2, -0.3, 1.0),
                },
                u: 0.3,
                v: 0.5 * scale,
            },
        ),
        (
            "nurbs",
            Case {
                surface: SurfaceDef::nurbs(plane_patch(scale)),
                u: 0.3,
                v: 0.6,
            },
        ),
    ]
}

#[test]
fn every_kind_puts_a_point_back_where_it_came_from() {
    for scale in SCALES {
        for (kind, case) in cases(scale) {
            let sample = case.surface.eval(case.u, case.v);
            let tolerance = 1e-9 * scale;
            let (u, v) = case
                .surface
                .invert(sample.point, None, tolerance)
                .unwrap_or_else(|| {
                    let projection = case.surface.closest_point(sample.point, None, tolerance);
                    panic!(
                        "{kind} at scale {scale}: a point of the surface did not invert; closest {projection:?}"
                    )
                });
            let back = case.surface.eval(u, v).point;
            assert!(
                back.distance(sample.point) <= tolerance,
                "{kind} at scale {scale}: inverted to a point {} away",
                back.distance(sample.point)
            );
            if sample.normal == Vector3::ZERO {
                continue;
            }
            assert!(
                (sample.normal.length() - 1.0).abs() <= 1e-12,
                "{kind} at scale {scale}: the normal is not a unit vector"
            );
            // A point a tenth of the part's size off the surface is not on it, and its closest
            // point is that tenth away.
            let off = sample.point + sample.normal * (0.1 * scale);
            assert!(
                case.surface.invert(off, None, tolerance).is_none(),
                "{kind} at scale {scale}: an off-surface point inverted"
            );
            let projection = case
                .surface
                .closest_point(off, None, tolerance)
                .expect("a projection of any point exists");
            assert!(
                (projection.distance - 0.1 * scale).abs() <= 1e-6 * scale,
                "{kind} at scale {scale}: closest distance {} instead of {}",
                projection.distance,
                0.1 * scale
            );
        }
    }
}

#[test]
fn a_plane_is_flat_and_keeps_its_frame() {
    for scale in SCALES {
        let normal = tilted_normal();
        let surface = SurfaceDef::plane(point(0.3 * scale, -0.2 * scale, 0.5 * scale), normal);
        let sample = surface.eval(0.4 * scale, -0.7 * scale);
        assert!(sample.du.dot(normal).abs() <= 1e-12);
        assert!(sample.dv.dot(normal).abs() <= 1e-12);
        assert!((sample.du.length() - 1.0).abs() <= 1e-12);
        assert!((sample.dv.length() - 1.0).abs() <= 1e-12);
        assert!(sample.normal.dot(normal) >= 1.0 - 1e-12);
        assert_eq!(
            surface.curvature(0.4 * scale, -0.7 * scale),
            SurfaceCurvature {
                gaussian: 0.0,
                mean: 0.0,
                principal: [0.0, 0.0],
            }
        );
        assert_eq!(surface.period(), (None, None));

        // A bounded patch clamps a projection to its own corner.
        let domain = Domain::new(-0.1 * scale, 0.1 * scale, -0.1 * scale, 0.1 * scale);
        assert!(
            surface
                .invert(sample.point, Some(domain), 1e-9 * scale)
                .is_none()
        );
        let projection = surface
            .closest_point(sample.point, Some(domain), 1e-9 * scale)
            .expect("a clamped projection exists");
        assert!((projection.u - 0.1 * scale).abs() <= 1e-12 * scale);
        assert!((projection.v + 0.1 * scale).abs() <= 1e-12 * scale);
        let corner = 0.3_f64.hypot(0.6) * scale;
        assert!((projection.distance - corner).abs() <= 1e-9 * scale);
    }
}

#[test]
fn a_cylinder_curves_one_way_and_wraps_its_longitude() {
    for scale in SCALES {
        let radius = 0.5 * scale;
        let origin = point(0.1 * scale, 0.2 * scale, -0.3 * scale);
        let axis = tilted_axis();
        let surface = SurfaceDef::cylinder(origin, axis, radius);
        assert_eq!(surface.period(), (Some(TAU), None));

        let curvature = surface.curvature(0.7, 0.3 * scale);
        assert!(curvature.gaussian.abs() <= 1e-12);
        assert!((curvature.mean + 1.0 / (2.0 * radius)).abs() <= 1e-9 / radius);
        assert_eq!(curvature.principal[0], 0.0);
        assert!((curvature.principal[1] + 1.0 / radius).abs() <= 1e-9 / radius);
        assert!(curvature.principal[0] >= curvature.principal[1]);

        let sample = surface.eval(0.7, 0.3 * scale);
        let offset = sample.point - origin;
        let across = offset - axis * offset.dot(axis);
        assert!((across.length() - radius).abs() <= 1e-12 * scale);
        assert!((sample.normal.length() - 1.0).abs() <= 1e-12);
        assert!(sample.normal.dot(axis).abs() <= 1e-12);
        assert!((sample.normal.dot(across) / radius - 1.0).abs() <= 1e-12);

        // A turn later is the same point, and inversion stays inside a stated turn.
        let domain = Domain::new(0.0, TAU, -2.0 * scale, 2.0 * scale);
        let wrapped = surface.eval(0.7 + TAU, 0.3 * scale);
        assert!(wrapped.point.distance(sample.point) <= 1e-10 * scale);
        let (u, v) = surface
            .invert(wrapped.point, Some(domain), 1e-9 * scale)
            .expect("a point of the cylinder inverts");
        assert!((0.0..=TAU).contains(&u));
        assert!((v - 0.3 * scale).abs() <= 1e-9 * scale);

        // Bounded along the axis: a point past the end projects to the end.
        let end = Domain::new(0.0, TAU, 0.0, scale);
        let beyond = surface.eval(0.7, 3.0 * scale);
        assert!(
            surface
                .invert(beyond.point, Some(end), 1e-9 * scale)
                .is_none()
        );
        let projection = surface
            .closest_point(beyond.point, Some(end), 1e-9 * scale)
            .expect("a clamped projection exists");
        assert!((projection.v - scale).abs() <= 1e-12 * scale);
        assert!((projection.distance - 2.0 * scale).abs() <= 1e-9 * scale);
    }
}

#[test]
fn a_cone_is_developable_on_both_nappes() {
    for scale in SCALES {
        let apex = point(-0.2 * scale, 0.1 * scale, 0.4 * scale);
        let axis = tilted_axis();
        let slope = 0.5;
        let surface = SurfaceDef::cone(apex, axis, slope);
        assert_eq!(surface.period(), (Some(TAU), None));

        for v in [0.6 * scale, -0.6 * scale] {
            let sample = surface.eval(1.1, v);
            let offset = sample.point - apex;
            let along = offset.dot(axis);
            let across = offset - axis * along;
            assert!((across.length() - (slope * v).abs()).abs() <= 1e-12 * scale);

            let curvature = surface.curvature(1.1, v);
            assert_eq!(curvature.gaussian, 0.0);
            // Both nappes curve away from the outward normal: the sign never turns over.
            let expected = -1.0 / (2.0 * (slope * v).abs() * (1.0 + slope * slope).sqrt());
            assert!((curvature.mean - expected).abs() <= 1e-9 / scale);
            assert_eq!(curvature.principal[0], 0.0);
            assert!((curvature.principal[1] - 2.0 * expected).abs() <= 1e-9 / scale);
            assert!(curvature.principal[0] >= curvature.principal[1]);

            // An independent reading: the fundamental forms from the evaluator's own points.
            let (gaussian, mean) = fundamental_curvature(&surface, 1.1, v);
            assert!(gaussian.abs() <= 1e-3 * expected * expected);
            assert!(
                (mean - curvature.mean).abs() <= 1e-2 * expected.abs(),
                "scale {scale}, v {v}: fundamental forms give mean {mean}, closed form gives {}",
                curvature.mean
            );

            let (u, back) = surface
                .invert(sample.point, None, 1e-9 * scale)
                .unwrap_or_else(|| {
                    let projection = surface
                        .closest_point(sample.point, None, 1e-9 * scale)
                        .expect("a projection");
                    panic!("cone point v {v} at scale {scale} did not invert: {projection:?}")
                });
            assert!((back - v).abs() <= 1e-9 * scale);
            assert!(surface.eval(u, back).point.distance(sample.point) <= 1e-9 * scale);
        }

        // The apex is on the surface at every longitude: whatever parameter comes back must land
        // there, and must not claim to be a point of the surface elsewhere.
        let (u, v) = surface
            .invert(apex, None, 1e-9 * scale)
            .expect("the apex is a point of the cone");
        assert!(surface.eval(u, v).point.distance(apex) <= 1e-9 * scale);
    }
}

#[test]
fn a_sphere_curves_the_same_way_everywhere() {
    for scale in SCALES {
        let centre = point(0.3 * scale, 0.4 * scale, -0.1 * scale);
        let radius = 0.75 * scale;
        let surface = SurfaceDef::sphere(centre, radius);
        assert_eq!(surface.period(), (Some(TAU), None));

        for (u, v) in [(2.0, 0.3), (0.1, -1.2), (5.5, 0.0)] {
            let curvature = surface.curvature(u, v);
            assert!(
                (curvature.gaussian - 1.0 / (radius * radius)).abs() <= 1e-9 / (radius * radius)
            );
            assert!((curvature.mean + 1.0 / radius).abs() <= 1e-9 / radius);
            assert_eq!(curvature.principal[0], curvature.principal[1]);
            assert!(curvature.principal[0] >= curvature.principal[1]);

            let sample = surface.eval(u, v);
            assert!((sample.point.distance(centre) - radius).abs() <= 1e-12 * scale);
            assert!((sample.normal.dot(sample.point - centre) / radius - 1.0).abs() <= 1e-12);
            let (u2, v2) = surface
                .invert(sample.point, None, 1e-9 * scale)
                .expect("a point of the sphere inverts");
            assert!(surface.eval(u2, v2).point.distance(sample.point) <= 1e-9 * scale);
        }

        // Bounded latitude: the projection clamps to the limit and keeps the right chord.
        let domain = Domain::new(0.0, TAU, -0.5, 0.5);
        let sample = surface.eval(2.0, 1.2);
        let projection = surface
            .closest_point(sample.point, Some(domain), 1e-9 * scale)
            .expect("a clamped projection exists");
        assert!((projection.v - 0.5).abs() <= 1e-12);
        let chord = 2.0 * radius * 0.35_f64.sin();
        assert!((projection.distance - chord).abs() <= 1e-9 * scale);
    }
}

#[test]
fn a_swept_surface_puts_its_parameter_back() {
    for scale in SCALES {
        let from = point(0.0, 0.0, 0.0);
        let to = point(scale, 0.5 * scale, 0.2 * scale);
        let direction = vector(0.2, -0.3, 1.0);
        let surface = SurfaceDef::Extrusion {
            generator: Box::new(CurveDef::line(from, to)),
            direction,
        };
        assert_eq!(surface.period(), (None, None));

        let sample = surface.eval(0.3, 0.5 * scale);
        let (u, v) = surface
            .invert(sample.point, None, 1e-9 * scale)
            .expect("a point of the sweep inverts");
        assert!((u - 0.3).abs() <= 1e-6);
        assert!((v - 0.5 * scale).abs() <= 1e-6 * scale);

        // A line carried along a direction is a plane, so nothing curves.
        let curvature = surface.curvature(0.3, 0.5 * scale);
        assert!(
            curvature.gaussian.abs() <= 1e-6 / (scale * scale),
            "scale {scale}: gaussian {}",
            curvature.gaussian
        );
        assert!(
            curvature.mean.abs() <= 1e-6 / scale,
            "scale {scale}: mean {}",
            curvature.mean
        );

        // Bounded along the sweep: a point past the end projects to the end. The boundary is a
        // line parallel to the generator, so the closest point is the one whose generator point
        // has moved along the generator as far as the sweep's own offset allows.
        let bounded = Domain::new(0.0, 1.0, 0.0, 0.2 * scale);
        let beyond = surface.eval(0.3, 0.9 * scale);
        let projection = surface
            .closest_point(beyond.point, Some(bounded), 1e-9 * scale)
            .expect("a clamped projection exists");
        assert!((projection.v - 0.2 * scale).abs() <= 1e-9 * scale);
        let carrier = (to - from).normalized().expect("a direction");
        let swept = direction.normalized().expect("a direction");
        let sine = swept.cross(carrier).length();
        assert!((projection.distance - 0.7 * scale * sine).abs() <= 1e-9 * scale);

        // A circle generator closes the sweep along its own parameter, and the sweep of a circle
        // is a cylinder.
        let ring = SurfaceDef::Extrusion {
            generator: Box::new(CurveDef::circle(
                point(0.0, 0.0, 0.0),
                vector(0.0, 0.0, 1.0),
                0.5 * scale,
            )),
            direction: vector(0.0, 0.0, 1.0),
        };
        assert_eq!(ring.period(), (Some(1.0), None));
        let sample = ring.eval(0.25, 0.4 * scale);
        let curvature = ring.curvature(0.25, 0.4 * scale);
        assert!(curvature.gaussian.abs() <= 1e-6 / (scale * scale));
        assert!((curvature.mean + 1.0 / scale).abs() <= 1e-4 / scale);
        let (u, v) = ring
            .invert(sample.point, None, 1e-9 * scale)
            .expect("a point of the ring sweep inverts");
        assert!(ring.eval(u, v).point.distance(sample.point) <= 1e-9 * scale);
    }
}

#[test]
fn a_spline_answers_like_the_surface_it_states() {
    for scale in SCALES {
        let surface = SurfaceDef::nurbs(plane_patch(scale));
        assert_eq!(surface.period(), (None, None));

        let (u, v) = (0.3, 0.6);
        let sample = surface.eval(u, v);
        assert!(sample.point.distance(plane_patch_point(scale, u, v)) <= 1e-12 * scale);
        let curvature = surface.curvature(u, v);
        assert!(curvature.gaussian.abs() <= 1e-6 / (scale * scale));
        assert!(curvature.mean.abs() <= 1e-6 / scale);

        let (u2, v2) = surface
            .invert(sample.point, None, 1e-9 * scale)
            .expect("a point of the patch inverts");
        assert!(surface.eval(u2, v2).point.distance(sample.point) <= 1e-9 * scale);

        let off = sample.point + tilted_normal() * (0.1 * scale);
        assert!(surface.invert(off, None, 1e-9 * scale).is_none());
        let projection = surface
            .closest_point(off, None, 1e-9 * scale)
            .expect("a projection of any point exists");
        assert!((projection.distance - 0.1 * scale).abs() <= 1e-6 * scale);
    }
}

#[test]
fn a_spline_shaped_like_a_cylinder_reports_the_cylinder_curvature() {
    for scale in SCALES {
        let radius = 0.5 * scale;
        let surface = SurfaceDef::nurbs(cylinder_patch(radius));
        let curvature = surface.curvature(0.5, 0.5);
        assert!(curvature.gaussian.abs() <= 1e-3 / (radius * radius));
        assert!((curvature.mean + 1.0 / (2.0 * radius)).abs() <= 1e-3 / radius);

        let sample = surface.eval(0.4, 0.3);
        assert!((sample.normal.length() - 1.0).abs() <= 1e-12);
        let offset = sample.point - point(0.0, 0.0, 0.0);
        let across = offset - vector(0.0, 0.0, 1.0) * offset.dot(vector(0.0, 0.0, 1.0));
        assert!((across.length() - radius).abs() <= 1e-12 * scale);

        let (u, v) = surface
            .invert(sample.point, None, 1e-9 * scale)
            .expect("a point of the patch inverts");
        assert!(surface.eval(u, v).point.distance(sample.point) <= 1e-9 * scale);
    }
}

#[test]
fn a_bounded_cone_projects_to_the_rim_on_its_own_side() {
    let tolerance = 1e-9;
    let surface = SurfaceDef::cone(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0);
    let frustum = Domain::new(0.0, TAU, 1.0, 2.0);
    let outside = point(0.5, 0.0, -0.1);
    assert!(surface.invert(outside, Some(frustum), tolerance).is_none());
    let projection = surface
        .closest_point(outside, Some(frustum), tolerance)
        .expect("a clamped projection exists");
    assert!((projection.v - 1.0).abs() <= 1e-9);
    let rim = point(1.0, 0.0, 1.0);
    assert!(
        projection.point.distance(rim) <= 1e-6,
        "projected to {:?} instead of the near rim {rim:?}",
        projection.point
    );
    assert!((projection.distance - outside.distance(rim)).abs() <= 1e-9);

    // A point of the patch itself inverts inside the domain.
    let sample = surface.eval(0.7, 1.5);
    let (u, v) = surface
        .invert(sample.point, Some(frustum), tolerance)
        .expect("a point of the frustum inverts");
    assert!((1.0..=2.0).contains(&v));
    assert!(surface.eval(u, v).point.distance(sample.point) <= 1e-9);

    // A cone falling below its apex reads the same way on its own side.
    let falling = SurfaceDef::cone(point(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), -1.0);
    let below = Domain::new(0.0, TAU, -2.0, -1.0);
    let projection = falling
        .closest_point(outside, Some(below), tolerance)
        .expect("a clamped projection exists");
    assert!((projection.v + 1.0).abs() <= 1e-9);
    let rim = point(1.0, 0.0, -1.0);
    assert!(projection.point.distance(rim) <= 1e-6);
    assert!((projection.distance - outside.distance(rim)).abs() <= 1e-9);
}
