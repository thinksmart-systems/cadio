//! Classification and extrema through the kernel's public surface: where a point stands against a
//! face and against a solid, and where a body is nearest a point.
//!
//! Every case here has an answer the geometry states in closed form, so a chord's error has nowhere
//! to hide: a box's face is a rectangle, a cylinder's wall a circle, a lens two caps, and the extrema
//! are compared to `1e-9` against those numbers.
#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{FRAC_PI_2, PI, SQRT_2, TAU};

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::classify::{
    PointLocation, classify_point, point_body_distance, point_in_face_uv, ray_face_hits,
    sample_interior_point,
};
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::{KernelError, Limit, boolean, extrude};
use cadio_model::nurbs::{NurbsCurve, NurbsSurface};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, PCurve, Point2,
    Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

// ---------------------------------------------------------------------------------------------
// Bodies every case is stated against.
// ---------------------------------------------------------------------------------------------

/// A box `2·half` wide and deep and `2·depth` tall, centred on the origin.
fn box_body(width: f64, height: f64, depth: f64, tolerance: Tolerance) -> Body {
    extrude(
        &Profile::rectangle(width, height),
        Limit::offset(depth),
        Limit::offset(depth),
        tolerance,
    )
    .expect("a rectangle extrudes")
}

/// A plate with a square-ish ring punched through it: one cap states the hole as an internal loop.
fn holed_plate(tolerance: Tolerance) -> Body {
    let at = |step: usize| {
        let turn = step as f64 / 8.0 * TAU;
        Point2::new(5.0 * turn.cos(), 5.0 * turn.sin())
    };
    // A hole is written clockwise, the other way round from the outer boundary.
    let hole: Vec<cadio_model::Segment> = (0..8)
        .map(|step| cadio_model::Segment::Line {
            from: at(8 - step),
            to: at(8 - step - 1),
        })
        .collect();
    let profile = Profile::rectangle(20.0, 20.0).with_holes(vec![hole]);
    extrude(&profile, Limit::offset(2.0), Limit::offset(2.0), tolerance)
        .expect("a plate with a hole")
}

/// A solid cylinder of `radius` standing between `-half` and `half` in z.
fn cylinder_body(radius: f64, half: f64, tolerance: Tolerance) -> Body {
    extrude(
        &Profile::circle(radius),
        Limit::offset(half),
        Limit::offset(half),
        tolerance,
    )
    .expect("a circle extrudes")
}

/// A ball drawn on one sphere surface: two hemispheres whose loops wind opposite ways about it.
fn ball(centre: Point3, radius: f64) -> Body {
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere { centre, radius }],
        curves: Vec::new(),
    };
    let vertex = EntityId::new(2);
    body.vertices.push(Vertex {
        id: vertex,
        point: Point3::new(centre.x + radius, centre.y, centre.z),
        tolerance: Tolerance::default(),
    });
    body.curves.push(CurveDef::Circle {
        centre,
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    });
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance: Tolerance::default(),
    });
    // Both caps share one rim, so each states the piece of the sphere it is: a latitude circle
    // bounds two regions, and the loop's direction is not what picks between them.
    for (index, (sense, latitude)) in [
        (Sense::Forward, (0.0, PI * 0.5)),
        (Sense::Reversed, (-PI * 0.5, 0.0)),
    ]
    .into_iter()
    .enumerate()
    {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(0),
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
            domain: Some(cadio_model::Domain::new(-PI, PI, latitude.0, latitude.1)),
            tolerance: Tolerance::default(),
        });
    }
    body
}

/// Two unit balls one apart, intersected: the lens is two spherical caps on one rim.
fn lens(tolerance: Tolerance) -> Body {
    cadio_kernel::solid_boolean::combine_bodies(
        &ball(Point3::new(0.0, 0.0, 0.0), 1.0),
        &ball(Point3::new(1.0, 0.0, 0.0), 1.0),
        BooleanOperation::Intersection,
        tolerance,
    )
    .expect("two unit balls one apart meet")
}

/// The sphere as the tensor product of two rational circles: the azimuth in the plane and the
/// meridian quarter from the equator to a pole. One patch is exact for a hemisphere.
fn hemisphere(radius: f64, up: bool) -> NurbsSurface {
    let mut azimuth = Vec::new();
    let mut azimuth_weights = Vec::new();
    for quarter in 0..4 {
        let turn = FRAC_PI_2 * quarter as f64;
        for (step, (c, s)) in [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].into_iter().enumerate() {
            if quarter > 0 && step == 0 {
                continue;
            }
            let (c, s) = (
                c * turn.cos() - s * turn.sin(),
                c * turn.sin() + s * turn.cos(),
            );
            azimuth.push((c, s));
            azimuth_weights.push(if step == 1 { SQRT_2 / 2.0 } else { 1.0 });
        }
    }
    let meridian = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let meridian_weights = [1.0, SQRT_2 / 2.0, 1.0];
    let control: Vec<Vec<Point3>> = azimuth
        .iter()
        .map(|(c, s)| {
            meridian
                .iter()
                .map(|(radial, height)| {
                    Point3::new(
                        radius * c * radial,
                        radius * s * radial,
                        if up {
                            radius * height
                        } else {
                            -radius * height
                        },
                    )
                })
                .collect()
        })
        .collect();
    let weights: Vec<Vec<f64>> = azimuth_weights
        .iter()
        .map(|weight| meridian_weights.iter().map(|m| weight * m).collect())
        .collect();
    NurbsSurface::new(
        2,
        2,
        control,
        weights,
        vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a hemisphere patch")
}

/// A ball of two rational hemisphere patches: free-form faces with no trim at all.
fn nurbs_ball(radius: f64) -> Body {
    let face = |id: u64, surface: usize, sense: Sense| Face {
        id: EntityId::new(id),
        surface: SurfaceRef(surface),
        sense,
        loops: vec![Loop::outer(Vec::new())],
        domain: Some(cadio_model::Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: Tolerance::default(),
    };
    Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell::new(vec![
            face(2, 0, Sense::Forward),
            face(3, 1, Sense::Reversed),
        ])],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![
            SurfaceDef::Nurbs(Box::new(hemisphere(radius, true))),
            SurfaceDef::Nurbs(Box::new(hemisphere(radius, false))),
        ],
        curves: Vec::new(),
    }
}

/// Every face of a body, in the body's own order.
fn faces(body: &Body) -> Vec<&Face> {
    body.shells.iter().flat_map(|shell| &shell.faces).collect()
}

/// The parameters a point stands at on a face's own surface.
///
/// A plane, a cylinder and a sphere invert in closed form; a spline patch inverts by Newton from a
/// scan, and the kernel bounds that walk at `1e-6` rather than at the body's own linear tolerance.
fn uv_of(body: &Body, face: &Face, point: Point3, tolerance: Tolerance) -> (f64, f64) {
    let bound = tolerance.linear().max(1e-6);
    let uv = body
        .surface(face.surface)
        .expect("a face has a surface")
        .invert(point, None, bound)
        .expect("the point is on the surface");
    // The inversion has to land on the surface it claims, within the bound it was asked with.
    let at = body
        .surface(face.surface)
        .expect("a face has a surface")
        .eval(uv.0, uv.1)
        .point;
    assert!(at.distance(point) <= bound, "{point:?} at {uv:?}");
    uv
}

/// The face lying on the plane `z = height`, which is one of an extruded body's caps.
fn cap_at(body: &Body, height: f64) -> &Face {
    faces(body)
        .into_iter()
        .find(|face| {
            let Some(surface) = body.surface(face.surface) else {
                return false;
            };
            // A cap's normal is the plane's own, so the point straight up from its origin stands on it.
            let at = Point3::new(0.0, 0.0, height);
            surface.eval(0.0, 0.0).normal.z.abs() > 0.9
                && surface
                    .closest_point(at, None, 1e-9)
                    .is_some_and(|projection| projection.distance <= 1e-9)
        })
        .expect("the body has a cap on that plane")
}

// ---------------------------------------------------------------------------------------------
// Hand-stated faces: the pieces a construction builds, said outright.
// ---------------------------------------------------------------------------------------------

/// A run of a loop, as its curve in space and (where the build states one) in the face's parameters.
type Run = (CurveDef, Option<PCurve>, Sense);

/// A body of one face on one surface, its loops stated as runs of coedges.
fn one_face_body(
    surface: SurfaceDef,
    domain: Option<Domain>,
    loops: Vec<(bool, Vec<Run>)>,
) -> Body {
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
    };
    let mut next = 2u64;
    let mut stated = Vec::new();
    for (internal, runs) in loops {
        let mut coedges = Vec::new();
        for (curve, pcurve, sense) in runs {
            // Every rim this file states is a closed curve, so its two vertices are one point.
            let vertex = EntityId::new(next);
            next += 1;
            body.vertices.push(Vertex {
                id: vertex,
                point: curve.point_at(0.0),
                tolerance: Tolerance::default(),
            });
            let curve_ref = CurveRef(body.curves.len());
            body.curves.push(curve);
            let edge = EntityId::new(next);
            next += 1;
            body.edges.push(Edge {
                id: edge,
                curve: curve_ref,
                vertices: [vertex, vertex],
                tolerance: Tolerance::default(),
            });
            coedges.push(Coedge {
                edge,
                sense,
                pcurve,
            });
        }
        stated.push(Loop {
            coedges,
            split: None,
            internal,
        });
    }
    let face = EntityId::new(next);
    body.shells[0].faces.push(Face {
        id: face,
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: stated,
        domain,
        tolerance: Tolerance::default(),
    });
    body
}

/// A cylinder of radius `radius` standing on `z = 0`.
fn cylinder_surface(radius: f64) -> SurfaceDef {
    SurfaceDef::Cylinder {
        origin: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::new(0.0, 0.0, 1.0),
        radius,
    }
}

/// The latitude circle of a cylinder at height `z`, run all the way round.
fn latitude(radius: f64, z: f64) -> CurveDef {
    CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, z),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    }
}

/// A closed curve lying exactly on `surface`, drawn as the chart circle `centre`/`radius`.
///
/// A circle in a chart is not a circle in space; a degree-one spline through its image is, and it is
/// the honest way to state a rim that is not one of the curves space states in closed form.
fn chart_curve(surface: &SurfaceDef, centre: (f64, f64), radius: f64, sides: usize) -> CurveDef {
    let control: Vec<Point3> = (0..=sides)
        .map(|step| {
            let turn = step as f64 / sides as f64 * TAU;
            let u = centre.0 + radius * turn.cos();
            let v = centre.1 + radius * turn.sin();
            surface.eval(u, v).point
        })
        .collect();
    let weights = vec![1.0; control.len()];
    let knots = std::iter::once(0.0)
        .chain((0..control.len()).map(|index| index as f64 / (control.len() - 1) as f64))
        .chain(std::iter::once(1.0))
        .collect();
    CurveDef::Nurbs(
        NurbsCurve::new(1, control, weights, knots).expect("a closed degree-one spline"),
    )
}

/// A cylinder's wall as one band: the whole turn of parameters, a rim that wraps the surface, and a
/// hole in the wall stated as a closed loop in the same chart.
fn band_with_hole(radius: f64, height: f64, hole: (f64, f64, f64)) -> Body {
    let surface = cylinder_surface(radius);
    one_face_body(
        surface.clone(),
        Some(Domain::new(0.0, TAU, 0.0, height)),
        vec![
            (false, vec![(latitude(radius, 0.0), None, Sense::Forward)]),
            (
                true,
                vec![(
                    chart_curve(&surface, (hole.0, hole.1), hole.2, 64),
                    Some(PCurve::Circle2 {
                        centre: Point2::new(hole.0, hole.1),
                        radius: hole.2,
                        start: 0.0,
                        span: TAU,
                    }),
                    Sense::Forward,
                )],
            ),
        ],
    )
}

/// A cone's frustum: `slope` radial units per unit along the axis, between two heights.
fn cone_frustum(slope: f64, from: f64, to: f64) -> Body {
    one_face_body(
        SurfaceDef::Cone {
            apex: Point3::new(0.0, 0.0, 0.0),
            axis: Vector3::new(0.0, 0.0, 1.0),
            slope,
        },
        Some(Domain::new(0.0, TAU, from, to)),
        vec![(
            false,
            vec![
                (latitude(slope * from, from), None, Sense::Forward),
                (latitude(slope * to, to), None, Sense::Reversed),
            ],
        )],
    )
}

/// The trim this thin face is cut to, in its own parameters: a long band a little over a third of
/// the box's height, so the point farthest from every side stands off the grid the search starts on.
const THIN_TRIM: (f64, f64) = (0.15, 0.55);

/// A plane face a thousand long and one wide, trimmed to a long thin band.
fn wide_thin_face() -> Body {
    let surface = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    let (low, high) = THIN_TRIM;
    let corners = [(0.0, low), (1000.0, low), (1000.0, high), (0.0, high)];
    let runs: Vec<Run> = (0..corners.len())
        .map(|index| {
            let from = corners[index];
            let to = corners[(index + 1) % corners.len()];
            let (start, end) = (
                surface.eval(from.0, from.1).point,
                surface.eval(to.0, to.1).point,
            );
            (
                CurveDef::line(start, end),
                Some(PCurve::Line2 {
                    from: Point2::new(from.0, from.1),
                    to: Point2::new(to.0, to.1),
                }),
                Sense::Forward,
            )
        })
        .collect();
    one_face_body(
        surface,
        Some(Domain::new(0.0, 1000.0, 0.0, 1.0)),
        vec![(false, runs)],
    )
}

/// How far a chart point stands from the thin trim's four sides: the clearance it can claim.
fn thin_trim_clearance(uv: (f64, f64)) -> f64 {
    let (low, high) = THIN_TRIM;
    let sides = [
        ((0.0, low), (1000.0, low)),
        ((1000.0, low), (1000.0, high)),
        ((1000.0, high), (0.0, high)),
        ((0.0, high), (0.0, low)),
    ];
    sides
        .iter()
        .map(|(from, to)| {
            let along = (to.0 - from.0, to.1 - from.1);
            let offset = (uv.0 - from.0, uv.1 - from.1);
            let length = along.0 * along.0 + along.1 * along.1;
            let t = ((offset.0 * along.0 + offset.1 * along.1) / length).clamp(0.0, 1.0);
            let at = (from.0 + along.0 * t, from.1 + along.1 * t);
            ((uv.0 - at.0).powi(2) + (uv.1 - at.1).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// The point is on the body's boundary, within the tolerance that was asked with.
fn assert_boundary(body: &Body, point: Point3, tolerance: Tolerance) {
    match classify_point(body, point, tolerance) {
        Ok(PointLocation::OnBoundary { distance, .. }) => {
            assert!(distance <= tolerance.linear(), "{point:?}: {distance}");
        }
        other => panic!("{point:?} is on the boundary: {other:?}"),
    }
}

mod containment_and_point;
mod extrema_and_audited;
