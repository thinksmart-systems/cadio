//! Classification and extrema through the kernel's public surface: where a point stands against a
//! face and against a solid, and where a body is nearest a point.
//!
//! Every case here has an answer the geometry states in closed form, so a chord's error has nowhere
//! to hide: a box's face is a rectangle, a cylinder's wall a circle, a lens two caps, and the extrema
//! are compared to `1e-9` against those numbers.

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
        shells: vec![Shell { faces: Vec::new() }],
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
        loops: vec![Loop {
            internal: false,
            coedges: Vec::new(),
            split: None,
        }],
        domain: Some(cadio_model::Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: Tolerance::default(),
    };
    Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell {
            faces: vec![face(2, 0, Sense::Forward), face(3, 1, Sense::Reversed)],
        }],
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
    let bound = tolerance.linear.max(1e-6);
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
        shells: vec![Shell { faces: Vec::new() }],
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

// ---------------------------------------------------------------------------------------------
// Containment in a face's own parameters.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_plane_face_carries_its_own_rectangle_and_its_own_rim() {
    let body = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let tolerance = Tolerance::default();
    let face = cap_at(&body, 2.0);
    assert!(point_in_face_uv(
        &body,
        face,
        uv_of(&body, face, Point3::new(0.0, 0.0, 2.0), tolerance),
        tolerance
    ));
    assert!(!point_in_face_uv(
        &body,
        face,
        uv_of(&body, face, Point3::new(11.0, 0.0, 2.0), tolerance),
        tolerance
    ));
    // The rim is part of a closed region, so a point exactly on it is on the face.
    for point in [
        Point3::new(10.0, 0.0, 2.0),
        Point3::new(10.0, 10.0, 2.0),
        Point3::new(-10.0, 10.0, 2.0),
    ] {
        assert!(
            point_in_face_uv(&body, face, uv_of(&body, face, point, tolerance), tolerance),
            "{point:?} is on the cap's boundary"
        );
    }
}

#[test]
fn a_concave_face_excludes_the_region_its_trim_cuts_away() {
    // An L-shaped plate: its cap is one concave loop, and the notch is not the face.
    let l_shape = Profile::polyline(&[
        Point2::new(-5.0, -5.0),
        Point2::new(5.0, -5.0),
        Point2::new(5.0, -1.0),
        Point2::new(-1.0, -1.0),
        Point2::new(-1.0, 5.0),
        Point2::new(-5.0, 5.0),
    ])
    .expect("an L is a profile");
    let body = extrude(
        &l_shape,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("an L extrudes");
    let tolerance = Tolerance::default();
    let face = cap_at(&body, 1.0);
    for (point, inside) in [
        (Point3::new(-3.0, 3.0, 1.0), true),
        (Point3::new(0.0, -3.0, 1.0), true),
        (Point3::new(3.0, 3.0, 1.0), false),
        (Point3::new(3.0, -3.0, 1.0), true),
        (Point3::new(3.0, 0.0, 1.0), false),
        // Exactly on the notch's own walls: a boundary point of the face.
        (Point3::new(-1.0, 3.0, 1.0), true),
        (Point3::new(3.0, -1.0, 1.0), true),
        // The reflex corner itself.
        (Point3::new(-1.0, -1.0, 1.0), true),
    ] {
        let uv = uv_of(&body, face, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, face, uv, tolerance),
            inside,
            "{point:?} at {uv:?}"
        );
    }
}

#[test]
fn a_plate_cap_keeps_its_hole_out_of_the_face() {
    let body = holed_plate(Tolerance::default());
    let tolerance = Tolerance::default();
    let face = cap_at(&body, 2.0);
    assert!(face.states_holes(), "the cap says which loop is the hole");
    for (point, inside) in [
        // Between the hole and the border: material.
        (Point3::new(8.0, 0.0, 2.0), true),
        (Point3::new(0.0, -8.0, 2.0), true),
        // Inside the hole: not the face.
        (Point3::new(0.0, 0.0, 2.0), false),
        (Point3::new(3.0, 0.0, 2.0), false),
        // On the hole's own rim: the face's boundary.
        (Point3::new(5.0, 0.0, 2.0), true),
        (Point3::new(0.0, 5.0, 2.0), true),
        // Outside the plate altogether.
        (Point3::new(12.0, 0.0, 2.0), false),
    ] {
        let uv = uv_of(&body, face, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, face, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
}

#[test]
fn a_cylinder_band_and_its_caps_read_their_own_parameters() {
    let body = cylinder_body(5.0, 5.0, Tolerance::default());
    let tolerance = Tolerance::default();
    let wall = faces(&body)
        .into_iter()
        .find(|face| {
            body.surface(face.surface)
                .map(|surface| surface.period().0.is_some())
                .unwrap_or(false)
        })
        .expect("the cylinder has a wall");
    let (u, v) = uv_of(&body, wall, Point3::new(5.0, 0.0, 0.0), tolerance);
    assert!(point_in_face_uv(&body, wall, (u, v), tolerance));
    // A whole turn of the same parameter is the same place on the surface.
    assert!(point_in_face_uv(&body, wall, (u + TAU, v), tolerance));
    assert!(point_in_face_uv(&body, wall, (u - TAU, v), tolerance));
    // Past the band's own end: off the face.
    assert!(!point_in_face_uv(&body, wall, (u, v + 10.0), tolerance));
    assert!(!point_in_face_uv(&body, wall, (u, v - 10.0), tolerance));

    // The caps name their plane with a single parameter per direction — a placeholder rather than a
    // piece — and the trim is what says the disc belongs to the face.
    let cap = cap_at(&body, 5.0);
    for (point, inside) in [
        (Point3::new(2.0, 0.0, 5.0), true),
        (Point3::new(0.0, -4.0, 5.0), true),
        (Point3::new(5.0, 0.0, 5.0), true),
        (Point3::new(6.0, 0.0, 5.0), false),
    ] {
        let uv = uv_of(&body, cap, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, cap, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
}

#[test]
fn a_spherical_cap_carries_one_side_of_its_rim_and_not_the_other() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    let face = faces(&body)[0];
    // The face is the cap of its own sphere that is inside the other ball, so the near pole is on
    // it and the far pole is not.
    for (point, inside) in [
        (Point3::new(1.0, 0.0, 0.0), true),
        (Point3::new(0.0, 1.0, 0.0), false),
        (Point3::new(0.0, 0.0, 1.0), false),
        (Point3::new(-1.0, 0.0, 0.0), false),
    ] {
        let uv = uv_of(&body, face, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, face, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Classification of a point.
// ---------------------------------------------------------------------------------------------

/// The point is on the body's boundary, within the tolerance that was asked with.
fn assert_boundary(body: &Body, point: Point3, tolerance: Tolerance) {
    match classify_point(body, point, tolerance) {
        Ok(PointLocation::OnBoundary { distance, .. }) => {
            assert!(distance <= tolerance.linear, "{point:?}: {distance}");
        }
        other => panic!("{point:?} is on the boundary: {other:?}"),
    }
}

#[test]
fn a_box_classifies_material_void_and_its_own_wall() {
    let body = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let tolerance = Tolerance::default();
    assert_eq!(
        classify_point(&body, Point3::new(0.0, 0.0, 0.0), tolerance),
        Ok(PointLocation::Inside)
    );
    assert_eq!(
        classify_point(&body, Point3::new(0.0, 0.0, 5.0), tolerance),
        Ok(PointLocation::Outside)
    );
    assert_eq!(
        classify_point(&body, Point3::new(-9.5, 0.0, 0.0), tolerance),
        Ok(PointLocation::Inside)
    );
    // Points on a wall, on an edge and on a corner are boundary, not a parity question.
    for point in [
        Point3::new(0.0, 0.0, 2.0),
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(10.0, 10.0, 0.0),
        Point3::new(10.0, 10.0, 2.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_concave_body_classifies_its_notch_as_void() {
    let l_shape = Profile::polyline(&[
        Point2::new(-5.0, -5.0),
        Point2::new(5.0, -5.0),
        Point2::new(5.0, -1.0),
        Point2::new(-1.0, -1.0),
        Point2::new(-1.0, 5.0),
        Point2::new(-5.0, 5.0),
    ])
    .expect("an L is a profile");
    let body = extrude(
        &l_shape,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("an L extrudes");
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(-3.0, 3.0, 0.0), PointLocation::Inside),
        (Point3::new(0.0, -3.0, 0.0), PointLocation::Inside),
        (Point3::new(3.0, 3.0, 0.0), PointLocation::Outside),
        (Point3::new(3.0, 3.0, 3.0), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    // On the notch's own wall, and on the reflex corner's two lines.
    for point in [
        Point3::new(-1.0, 3.0, 0.0),
        Point3::new(3.0, -1.0, 0.0),
        Point3::new(-1.0, -1.0, 0.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_cylinder_classifies_its_material_its_void_and_its_wall() {
    let body = cylinder_body(5.0, 5.0, Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(0.0, 0.0, 0.0), PointLocation::Inside),
        (Point3::new(3.0, 0.0, 4.0), PointLocation::Inside),
        (Point3::new(0.0, 0.0, 6.0), PointLocation::Outside),
        (Point3::new(6.0, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(0.0, 0.0, -7.0), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    for point in [
        Point3::new(5.0, 0.0, 0.0),
        Point3::new(0.0, 5.0, 3.0),
        Point3::new(0.0, 0.0, 5.0),
        Point3::new(5.0, 0.0, -5.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_plate_bored_through_separates_material_its_bore_and_its_wall() {
    let plate = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let body = boolean::cut_through_hole(&plate, boolean::Hole::at(0.0, 0.0, 4.0))
        .expect("a hole through a plate");
    let tolerance = Tolerance::default();
    for (point, expected) in [
        // Material between the bore and the plate's own wall.
        (Point3::new(8.0, 0.0, 0.0), PointLocation::Inside),
        (Point3::new(0.0, -7.0, 1.5), PointLocation::Inside),
        // The bore itself: the plate is not there.
        (Point3::new(0.0, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(2.0, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(0.0, 0.0, 3.0), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    for point in [
        Point3::new(4.0, 0.0, 0.0),
        Point3::new(0.0, 4.0, 1.0),
        Point3::new(-4.0, 0.0, -2.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_two_sphere_lens_classifies_its_own_material() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        // The lens's own middle: inside both balls.
        (Point3::new(0.5, 0.0, 0.0), PointLocation::Inside),
        (Point3::new(0.5, 0.0, 0.4), PointLocation::Inside),
        // Inside one ball and outside the other, on each side.
        (Point3::new(-0.5, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(1.5, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(0.5, 0.0, 0.9), PointLocation::Outside),
        (Point3::new(0.5, 0.0, -0.9), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    // A point on the rim, which both caps share, and one on each cap's own middle.
    for point in [
        Point3::new(0.5, (0.75f64).sqrt(), 0.0),
        Point3::new(0.5, 0.0, (0.75f64).sqrt()),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 0.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_free_form_ball_classifies_against_its_two_patches() {
    let body = nurbs_ball(2.0);
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(0.0, 0.0, 0.0), PointLocation::Inside),
        (Point3::new(0.5, -0.5, 0.5), PointLocation::Inside),
        (Point3::new(0.0, 0.0, 3.0), PointLocation::Outside),
        (Point3::new(-3.0, 0.0, 0.0), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    for point in [Point3::new(2.0, 0.0, 0.0), Point3::new(0.0, 0.0, 2.0)] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn classification_does_not_change_with_the_model_scale() {
    for scale in [1e-3, 1.0, 1e4] {
        let tolerance = Tolerance::for_scale(scale);
        let body = box_body(20.0 * scale, 20.0 * scale, 2.0 * scale, tolerance);
        for (offset, expected) in [
            (0.0, PointLocation::Inside),
            (1.0, PointLocation::Inside),
            (3.0, PointLocation::Outside),
        ] {
            let point = Point3::new(0.3 * scale, -0.4 * scale, offset * scale);
            assert_eq!(
                classify_point(&body, point, tolerance),
                Ok(expected),
                "scale {scale} at {point:?}"
            );
        }
        // The wall of the model, whichever scale it is drawn at.
        assert_boundary(
            &body,
            Point3::new(0.3 * scale, -0.4 * scale, 2.0 * scale),
            tolerance,
        );
    }
}

#[test]
fn a_sheet_and_a_wire_are_refused_by_name() {
    let solid = box_body(4.0, 4.0, 1.0, Tolerance::default());
    for (kind, words) in [
        (BodyKind::Sheet, "encloses nothing"),
        (BodyKind::Wire, "no faces"),
    ] {
        let mut body = solid.clone();
        body.kind = kind;
        match classify_point(&body, Point3::new(0.0, 0.0, 0.0), Tolerance::default()) {
            Err(KernelError::Unsupported { reason, .. }) => {
                assert!(
                    reason.contains(words),
                    "{kind:?} is refused in words that say why: {reason}"
                );
            }
            other => panic!("{kind:?} encloses nothing and is refused: {other:?}"),
        }
    }
}

#[test]
fn classification_is_a_function_of_the_body_alone() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    let point = Point3::new(0.5, 0.1, 0.1);
    let first = classify_point(&body, point, tolerance);
    for _ in 0..3 {
        assert_eq!(classify_point(&body, point, tolerance), first);
    }
    let face = faces(&body)[0];
    let interior = sample_interior_point(&body, face, tolerance);
    assert!(interior.is_some(), "the first cap has an interior point");
    for _ in 0..3 {
        assert_eq!(sample_interior_point(&body, face, tolerance), interior);
    }
    let nearest = point_body_distance(&body, point, tolerance);
    for _ in 0..3 {
        assert_eq!(point_body_distance(&body, point, tolerance), nearest);
    }
    // The rays are reported in an order, too: a ray's hits depend only on its own geometry.
    let ray = ray_face_hits(&body, face, point, Vector3::new(1.0, 0.3, 0.2), tolerance);
    for _ in 0..3 {
        assert_eq!(
            ray_face_hits(&body, face, point, Vector3::new(1.0, 0.3, 0.2), tolerance),
            ray
        );
    }
}

// ---------------------------------------------------------------------------------------------
// A point inside every face.
// ---------------------------------------------------------------------------------------------

#[test]
fn every_face_of_a_body_offers_an_interior_point() {
    let tolerance = Tolerance::default();
    let filleted = cadio_kernel::fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a fillet");
    for (name, body) in [
        ("a box", box_body(20.0, 20.0, 2.0, tolerance)),
        ("a holed plate", holed_plate(tolerance)),
        ("a cylinder", cylinder_body(5.0, 5.0, tolerance)),
        ("a lens", lens(tolerance)),
        ("a four-edge fillet", filleted),
    ] {
        for face in faces(&body) {
            let Some((point, uv)) = sample_interior_point(&body, face, tolerance) else {
                panic!("{name}: face {:?} has no interior point", face.id);
            };
            assert!(
                point_in_face_uv(&body, face, uv, tolerance),
                "{name}: {uv:?} on face {:?} is inside the trim",
                face.id
            );
            let surface = body.surface(face.surface).expect("a surface");
            let projection = surface
                .closest_point(point, None, tolerance.linear)
                .expect("the surface answers");
            assert!(
                projection.distance <= tolerance.linear,
                "{name}: {point:?} stands {} off face {:?}",
                projection.distance,
                face.id
            );
            // The point is on the face's own surface at the parameters it was asked at.
            let at = surface.eval(uv.0, uv.1).point;
            assert!(at.distance(point) <= tolerance.linear, "{name}: {at:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Exact extrema.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_box_reports_the_closed_form_distance() {
    let body = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(0.0, 0.0, 0.0), 2.0),
        (Point3::new(0.0, 0.0, 10.0), 8.0),
        (Point3::new(15.0, 3.0, 0.0), 5.0),
        (Point3::new(0.0, 15.0, 1.0), 5.0),
        (Point3::new(15.0, 15.0, 10.0), 114f64.sqrt()),
        (Point3::new(10.0, 10.0, 2.0), 0.0),
    ] {
        let extrema = point_body_distance(&body, point, tolerance).expect("the box answers");
        assert!(
            (extrema.distance - expected).abs() <= 1e-9,
            "{point:?}: {} against {expected}",
            extrema.distance
        );
        assert!(
            extrema.point.distance(point) - extrema.distance <= 1e-9,
            "{point:?}: the reported point is the distance away"
        );
    }
}

#[test]
fn a_cylinder_reports_the_closed_form_distance() {
    let body = cylinder_body(5.0, 5.0, Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(3.0, 0.0, 0.0), 2.0),
        (Point3::new(0.0, 0.0, 0.0), 5.0),
        (Point3::new(0.0, 0.0, 9.0), 4.0),
        (Point3::new(6.0, 0.0, 3.0), 1.0),
        (Point3::new(6.0, 0.0, 7.0), 5f64.sqrt()),
        (Point3::new(5.0, 0.0, -5.0), 0.0),
    ] {
        let extrema = point_body_distance(&body, point, tolerance).expect("the cylinder answers");
        assert!(
            (extrema.distance - expected).abs() <= 1e-9,
            "{point:?}: {} against {expected}",
            extrema.distance
        );
    }
}

#[test]
fn a_sphere_reports_the_closed_form_distance() {
    let body = ball(Point3::new(0.0, 0.0, 0.0), 2.0);
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(0.0, 0.0, 0.0), 2.0),
        (Point3::new(0.0, 0.0, 0.5), 1.5),
        (Point3::new(5.0, 0.0, 0.0), 3.0),
        (Point3::new(0.0, 0.0, 3.0), 1.0),
        (Point3::new(0.0, 0.0, 2.0), 0.0),
    ] {
        let extrema = point_body_distance(&body, point, tolerance).expect("the ball answers");
        assert!(
            (extrema.distance - expected).abs() <= 1e-9,
            "{point:?}: {} against {expected}",
            extrema.distance
        );
    }
}

#[test]
fn a_two_sphere_lens_reports_the_closed_form_distance() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        // The lens's middle is half a radius from either cap.
        (Point3::new(0.5, 0.0, 0.0), 0.5),
        // Off the axis, the nearer cap is its own sphere's radial projection.
        (Point3::new(0.5, 0.0, 0.5), 1.0 - 0.5f64.sqrt()),
        (Point3::new(-1.0, 0.0, 0.0), 1.0),
        (Point3::new(2.0, 0.0, 0.0), 1.0),
        (Point3::new(0.0, 0.0, 0.0), 0.0),
    ] {
        let extrema = point_body_distance(&body, point, tolerance).expect("the lens answers");
        assert!(
            (extrema.distance - expected).abs() <= 1e-9,
            "{point:?}: {} against {expected}",
            extrema.distance
        );
    }
}

#[test]
fn a_sheet_is_measured_and_a_wire_is_refused() {
    let mut sheet = box_body(4.0, 4.0, 1.0, Tolerance::default());
    sheet.kind = BodyKind::Sheet;
    let tolerance = Tolerance::default();
    let extrema = point_body_distance(&sheet, Point3::new(0.0, 0.0, 5.0), tolerance)
        .expect("a sheet has faces to measure against");
    assert!(
        (extrema.distance - 4.0).abs() <= 1e-9,
        "{}",
        extrema.distance
    );

    let mut wire = box_body(4.0, 4.0, 1.0, tolerance);
    wire.kind = BodyKind::Wire;
    wire.shells.clear();
    assert!(matches!(
        point_body_distance(&wire, Point3::new(0.0, 0.0, 0.0), tolerance),
        Err(KernelError::Unsupported { .. })
    ));
}

#[test]
fn a_plane_ahead_of_a_filleted_body_is_measured_exactly() {
    // The one body in the set whose faces are neither a plane, a sphere nor a cylinder in the large:
    // a box's four top edges rounded by a fixed radius. A point off its own top face is measured
    // against the face itself, so the distance is the plane's own.
    let body = cadio_kernel::fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a fillet");
    let tolerance = Tolerance::default();
    // The body's own box, so the query stands over the middle of its top face wherever that is.
    let (low, high) = body
        .vertices
        .iter()
        .map(|vertex| (vertex.point, vertex.point))
        .reduce(|(low, high), (point, _)| {
            (
                Point3::new(low.x.min(point.x), low.y.min(point.y), low.z.min(point.z)),
                Point3::new(
                    high.x.max(point.x),
                    high.y.max(point.y),
                    high.z.max(point.z),
                ),
            )
        })
        .expect("a body has vertices");
    let query = Point3::new((low.x + high.x) * 0.5, (low.y + high.y) * 0.5, high.z + 3.0);
    let extrema = point_body_distance(&body, query, tolerance).expect("the filleted body answers");
    assert!(
        (extrema.distance - 3.0).abs() <= 1e-9,
        "{}",
        extrema.distance
    );
}

/// A plate with a cylindrical tool removed through it at 45°: the hole's rim is an ellipse.
fn obliquely_bored_plate(tolerance: Tolerance) -> Body {
    let plate = box_body(20.0, 20.0, 2.0, tolerance);
    let axis = Vector3::new(1.0, 0.0, 1.0).normalized().expect("an axis");
    let plane = cadio_model::Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        axis,
        Vector3::new(0.0, 1.0, 0.0),
    );
    let tool = cadio_kernel::extrude_on(
        &Profile::circle(2.0),
        plane,
        Limit::offset(10.0),
        Limit::offset(10.0),
        tolerance,
    )
    .expect("a slanted cylinder");
    cadio_kernel::cut(&plate, &tool).expect("the cut is in the closure")
}

/// The free-form ball with a plate removed below `z = 1`: the disc that closes it is a plane trimmed
/// by a sampled spline, and the cap above it is a rational patch trimmed by the same rim.
fn free_form_cap(tolerance: Tolerance) -> Body {
    let plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(9.0),
        Limit::offset(1.0),
        tolerance,
    )
    .expect("a plate below the ball's middle");
    cadio_kernel::solid_boolean::combine_bodies(
        &nurbs_ball(2.0),
        &plate,
        BooleanOperation::Removal,
        tolerance,
    )
    .expect("a ball less a plate below z = 1")
}

/// The trim's own curve in the chart, by kind, so a case can say which kind it exercised.
fn pcurve_kinds(body: &Body) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    for face in faces(body) {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                kinds.push(match &coedge.pcurve {
                    Some(cadio_model::PCurve::Line2 { .. }) => "line",
                    Some(cadio_model::PCurve::Circle2 { .. }) => "circle",
                    Some(cadio_model::PCurve::Ellipse2 { .. }) => "ellipse",
                    Some(cadio_model::PCurve::Nurbs2(_)) => "nurbs",
                    None => "none",
                });
            }
        }
    }
    kinds
}

#[test]
fn an_elliptical_rim_is_carried_by_the_cap_it_trims() {
    let body = obliquely_bored_plate(Tolerance::default());
    let tolerance = Tolerance::default();
    assert!(
        pcurve_kinds(&body).contains(&"ellipse"),
        "the oblique rim is stated as an ellipse: {:?}",
        pcurve_kinds(&body)
    );
    let face = cap_at(&body, 2.0);
    for (point, inside) in [
        // The hole's own middle: not the face.
        (Point3::new(0.0, 0.0, 2.0), false),
        // On the ellipse's major axis, inside it.
        (Point3::new(2.0, 0.0, 2.0), false),
        // Outside the rim: material.
        (Point3::new(8.0, 0.0, 2.0), true),
        (Point3::new(0.0, -7.0, 2.0), true),
        // Outside the plate altogether.
        (Point3::new(12.0, 0.0, 2.0), false),
    ] {
        let uv = uv_of(&body, face, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, face, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
}

#[test]
fn a_free_form_cap_states_its_own_disc_and_its_own_pole() {
    let body = free_form_cap(Tolerance::default());
    let tolerance = Tolerance::default();
    // The disc that closes the cap is a plane trimmed by the rim the boolean marched, and the cap
    // above it is a rational patch trimmed by the same rim stated as a spline.
    assert!(
        pcurve_kinds(&body).contains(&"nurbs") && pcurve_kinds(&body).contains(&"circle"),
        "the rim is stated both ways: {:?}",
        pcurve_kinds(&body)
    );
    let disc = faces(&body)
        .into_iter()
        .find(|face| pcurve_kinds_of(face) == ["circle"])
        .expect("the disc states one circular rim");
    for (point, inside) in [
        (Point3::new(0.0, 0.0, 1.0), true),
        (Point3::new(1.0, 0.0, 1.0), true),
        // The rim stands at 3/4 of a radius of the ball's own axis... and the ball is two wide, so
        // this stands past the rim.
        (Point3::new(2.5, 0.0, 1.0), false),
        (Point3::new(0.0, -2.5, 1.0), false),
    ] {
        let uv = uv_of(&body, disc, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, disc, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
    // A point above the disc is material; the ball below it was removed.
    assert_eq!(
        classify_point(&body, Point3::new(0.0, 0.0, 1.5), tolerance),
        Ok(PointLocation::Inside)
    );
    assert_eq!(
        classify_point(&body, Point3::new(0.0, 0.0, 0.5), tolerance),
        Ok(PointLocation::Outside)
    );
    assert_boundary(&body, Point3::new(0.0, 0.0, 1.0), tolerance);
    assert_boundary(&body, Point3::new(0.0, 0.0, 2.0), tolerance);
}

#[test]
fn a_rim_stated_as_a_spline_is_carried_as_accurately_as_a_line() {
    let line = holed_plate(Tolerance::default());
    let tolerance = Tolerance::default();
    // Restate every rim of the cap's hole as one degree-one spline per coedge: the same trim, said
    // as a spline instead of a line, and the region must be the same region.
    let mut spline = line.clone();
    for face in spline.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        if face.loops.len() < 2 {
            continue;
        }
        for loop_ in face.loops.iter_mut().filter(|loop_| loop_.internal) {
            for coedge in &mut loop_.coedges {
                let Some(cadio_model::PCurve::Line2 { from, to }) = coedge.pcurve.clone() else {
                    continue;
                };
                coedge.pcurve = Some(cadio_model::PCurve::Nurbs2(
                    cadio_model::NurbsCurve2::new(
                        1,
                        vec![from, to],
                        vec![1.0, 1.0],
                        vec![0.0, 0.0, 1.0, 1.0],
                    )
                    .expect("a straight spline"),
                ));
            }
        }
    }
    assert!(
        pcurve_kinds(&spline).contains(&"nurbs"),
        "the hole is now stated as a spline: {:?}",
        pcurve_kinds(&spline)
    );
    let line_cap = cap_at(&line, 2.0).id;
    for (point, inside) in [
        (Point3::new(8.0, 0.0, 2.0), true),
        (Point3::new(0.0, 0.0, 2.0), false),
        (Point3::new(3.0, 0.0, 2.0), false),
        (Point3::new(0.0, 7.0, 2.0), true),
    ] {
        let line_face = cap_at(&line, 2.0);
        assert_eq!(line_face.id, line_cap);
        let uv = uv_of(&line, line_face, point, tolerance);
        let stated = faces(&spline)
            .into_iter()
            .find(|face| face.id == line_cap)
            .expect("the same cap");
        assert_eq!(
            point_in_face_uv(&line, line_face, uv, tolerance),
            inside,
            "{point:?} on the line trim"
        );
        assert_eq!(
            point_in_face_uv(&spline, stated, uv, tolerance),
            inside,
            "{point:?} on the spline trim"
        );
    }
}

/// The kinds of one face's trim, in the order its coedges run.
fn pcurve_kinds_of(face: &Face) -> Vec<&'static str> {
    face.loops
        .iter()
        .flat_map(|loop_| &loop_.coedges)
        .map(|coedge| match &coedge.pcurve {
            Some(cadio_model::PCurve::Line2 { .. }) => "line",
            Some(cadio_model::PCurve::Circle2 { .. }) => "circle",
            Some(cadio_model::PCurve::Ellipse2 { .. }) => "ellipse",
            Some(cadio_model::PCurve::Nurbs2(_)) => "nurbs",
            None => "none",
        })
        .collect()
}

#[test]
fn a_ray_states_its_own_meeting_and_marks_the_grazes() {
    let body = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let tolerance = Tolerance::default();
    let top = cap_at(&body, 2.0);
    // Straight down through the cap's middle: one crossing, eight units along the ray.
    let down = ray_face_hits(
        &body,
        top,
        Point3::new(0.0, 0.0, 10.0),
        Vector3::new(0.0, 0.0, -1.0),
        tolerance,
    );
    assert_eq!(down.len(), 1, "one crossing: {down:?}");
    assert!((down[0].t - 8.0).abs() <= 1e-12, "{}", down[0].t);
    assert_eq!(down[0].face, top.id);
    assert!(!down[0].grazing);
    assert!(down[0].point.distance(Point3::new(0.0, 0.0, 2.0)) <= 1e-12);
    // Aimed at the cap's own corner, the meeting is on the trim: a graze, not a crossing.
    let corner = ray_face_hits(
        &body,
        top,
        Point3::new(10.0, 10.0, 10.0),
        Vector3::new(0.0, 0.0, -1.0),
        tolerance,
    );
    assert_eq!(corner.len(), 1, "the corner is met once: {corner:?}");
    assert!(corner[0].grazing, "a corner is a graze: {corner:?}");
    // Along the plane instead of into it: the cap is not met at all.
    assert!(
        ray_face_hits(
            &body,
            top,
            Point3::new(0.0, 0.0, 10.0),
            Vector3::new(0.0, 1.0, 0.0),
            tolerance
        )
        .is_empty()
    );
}

#[test]
fn a_ray_enters_and_leaves_a_lens_once_each_way() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    // Down through the lens away from its rim: it is entered at `z = 0.8` and left at `z = -0.8`,
    // both on the same sphere. The other ball's surface is met where the lens is not, so the trim
    // refuses it and the ray reports two crossings rather than four.
    let mut hits: Vec<_> = faces(&body)
        .into_iter()
        .flat_map(|face| {
            ray_face_hits(
                &body,
                face,
                Point3::new(0.6, 0.0, 3.0),
                Vector3::new(0.0, 0.0, -1.0),
                tolerance,
            )
        })
        .collect();
    hits.sort_by(|a, b| a.t.total_cmp(&b.t));
    assert_eq!(hits.len(), 2, "in and out: {hits:?}");
    assert!(hits.iter().all(|hit| !hit.grazing));
    for (hit, at) in hits
        .iter()
        .zip([Point3::new(0.6, 0.0, 0.8), Point3::new(0.6, 0.0, -0.8)])
    {
        assert!(
            hit.point.distance(at) <= 1e-9,
            "{:?} against {at:?}",
            hit.point
        );
        assert!((hit.t - (3.0 - at.z)).abs() <= 1e-9, "{}", hit.t);
    }
}

// ---------------------------------------------------------------------------------------------
// The audited cases: each one is the geometry that named the defect.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_periodic_band_with_a_hole_subtracts_the_hole() {
    // The wall is one band: its own boundary wraps the surface (a latitude circle read over the whole
    // turn), so the face's box states the face, and the hole is the only loop that closes inside it.
    let body = band_with_hole(5.0, 10.0, (PI, 5.0, 1.0));
    let tolerance = Tolerance::default();
    let wall = faces(&body)[0];
    for (uv, inside) in [
        // The hole's own middle: not the wall.
        ((PI, 5.0), false),
        ((PI, 5.4), false),
        // The wall around the hole: material.
        ((PI + 3.0, 5.0), true),
        ((PI, 5.0 + 3.0), true),
        ((0.2, 5.0), true),
        ((TAU - 0.2, 1.0), true),
        // On the hole's own rim: the face's boundary.
        ((PI + 1.0, 5.0), true),
        ((PI, 5.0 - 1.0), true),
    ] {
        assert_eq!(
            point_in_face_uv(&body, wall, uv, tolerance),
            inside,
            "{uv:?}"
        );
    }
    // The interior point stands on the wall and not in the hole.
    let (point, uv) =
        sample_interior_point(&body, wall, tolerance).expect("the band has an interior");
    assert!(
        point_in_face_uv(&body, wall, uv, tolerance),
        "{uv:?} is on the band"
    );
    let to_hole = ((uv.0 - PI).powi(2) + (uv.1 - 5.0).powi(2)).sqrt();
    assert!(to_hole > 1.0, "{uv:?} stands {to_hole} from the hole");
    assert!(
        point.distance(cylinder_surface(5.0).eval(uv.0, uv.1).point) <= tolerance.linear,
        "the point is on the wall"
    );
}

#[test]
fn a_tangent_ray_off_the_trim_is_no_hit_and_on_it_is_a_graze() {
    let body = band_with_hole(5.0, 10.0, (PI, 5.0, 1.0));
    let tolerance = Tolerance::default();
    let wall = faces(&body)[0];
    // Straight at the hole's own middle: the ray is tangent to the cylinder exactly there, which is
    // the surface the wall was cut from and not the wall.
    let hole = cylinder_surface(5.0).eval(PI, 5.0).point;
    let through_hole = ray_face_hits(
        &body,
        wall,
        hole + Vector3::new(-2.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        tolerance,
    );
    assert!(
        through_hole.is_empty(),
        "a tangent meeting off the trim is no hit: {through_hole:?}"
    );
    // The same touch a quarter turn away is on the wall, and it is a graze rather than a crossing.
    let on_wall = ray_face_hits(
        &body,
        wall,
        Point3::new(-2.0, 5.0, 5.0),
        Vector3::new(1.0, 0.0, 0.0),
        tolerance,
    );
    assert_eq!(on_wall.len(), 1, "the wall is touched once: {on_wall:?}");
    assert!(
        on_wall[0].grazing,
        "a tangent meeting is a graze: {on_wall:?}"
    );
    // A tangency is only located to the solver's own resolution of it: the two points it settles
    // between were merged into one, and the one kept stands within that resolution of the touch.
    assert!(
        on_wall[0].point.distance(Point3::new(0.0, 5.0, 5.0)) <= 1e-3,
        "{:?}",
        on_wall[0].point
    );
    // A phantom graze on a trimmed surface would have thrown away clean probe rays, so a solid's
    // material is still material.
    let cylinder = cylinder_body(5.0, 5.0, tolerance);
    for point in [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(3.0, 0.0, 4.0),
        Point3::new(-4.0, 2.0, -3.0),
    ] {
        assert_eq!(
            classify_point(&cylinder, point, tolerance),
            Ok(PointLocation::Inside),
            "{point:?}"
        );
    }
}

#[test]
fn a_distance_far_beyond_the_body_is_still_exact() {
    let tolerance = Tolerance::default();
    let box_body_ = box_body(20.0, 20.0, 2.0, tolerance);
    let extrema = point_body_distance(&box_body_, Point3::new(1000.0, 0.0, 0.0), tolerance)
        .expect("a box answers from any distance");
    assert!(
        (extrema.distance - 990.0).abs() <= 1e-9,
        "{}",
        extrema.distance
    );
    assert!(
        extrema.point.distance(Point3::new(10.0, 0.0, 0.0)) <= 1e-9,
        "{:?}",
        extrema.point
    );
    // A body whose extent is small against the query, and a query off its axis.
    let ball_body = ball(Point3::new(0.0, 0.0, 0.0), 2.0);
    let extrema = point_body_distance(&ball_body, Point3::new(0.0, -1000.0, 0.0), tolerance)
        .expect("a ball answers from any distance");
    assert!(
        (extrema.distance - 998.0).abs() <= 1e-9,
        "{}",
        extrema.distance
    );
}

#[test]
fn a_single_nappe_cone_measures_its_own_frustum() {
    // The frustum of `r = 2 v` between `v = 1` and `v = 10`: the nearest point of the *frustum* is at
    // `v = 3.8`, where the other nappe's unconstrained projection would put the answer at `v = -4.2`.
    let body = cone_frustum(2.0, 1.0, 10.0);
    let tolerance = Tolerance::default();
    let query = Point3::new(10.0, 0.0, -1.0);
    let extrema = point_body_distance(&body, query, tolerance).expect("the frustum answers");
    assert!(
        (extrema.distance - 28.8f64.sqrt()).abs() <= 1e-9,
        "{} against {}",
        extrema.distance,
        28.8f64.sqrt()
    );
    assert!(
        extrema.point.distance(Point3::new(7.6, 0.0, 3.8)) <= 1e-9,
        "{:?}",
        extrema.point
    );
    let (_, v) = extrema.uv.expect("the frustum states its parameters");
    assert!((v - 3.8).abs() <= 1e-9, "the extremum stands at v = {v}");
}

#[test]
fn a_thin_face_is_refined_in_both_of_its_own_directions() {
    // A thousand long and one wide. The trim's own middle is `v = 0.35`, which is nowhere near a row
    // of the grid the search starts on: a refinement that reuses the long side's step for the short
    // one leaves the face at once and never reaches it, while one that keeps the two apart does.
    let body = wide_thin_face();
    let tolerance = Tolerance::default();
    let face = faces(&body)[0];
    let (point, uv) =
        sample_interior_point(&body, face, tolerance).expect("the thin band has an interior");
    assert!(
        point_in_face_uv(&body, face, uv, tolerance),
        "{uv:?} is on the band"
    );
    assert!(
        (0.0..=1000.0).contains(&uv.0) && (0.0..=1.0).contains(&uv.1),
        "{uv:?} stands in the face's own box"
    );
    // The point asked for is the one farthest from all four sides, which stands `0.2` from them.
    let clearance = thin_trim_clearance(uv);
    assert!(
        clearance >= 0.19,
        "{uv:?} stands {clearance} from the trim's sides"
    );
    assert!(point.z.abs() <= 1e-12, "{point:?} is on the plane");
}
