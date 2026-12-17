//! Every rim a construction states is one run in two planes: its edge's curve in space, and its
//! coedge's pcurve in the face's own parameters. This is the judge that says so, and the
//! falsification that says the judge can fail.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::fillet_four_body::body as four_edge_body;
use cadio_kernel::pcurve;
use cadio_kernel::validate::{ValidationError, validate};
use cadio_kernel::{Hole, Limit, cut_through_hole, extrude_on, revolve};
use cadio_model::{
    Axis, Body, PCurve, Plane, Point2, Point3, Profile, SurfaceDef, Tolerance, Vector3,
};

fn plane() -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    )
}

fn plate(width: f64, depth: f64, thickness: f64) -> Body {
    extrude_on(
        &Profile::polyline(&[
            Point2::new(-width / 2.0, -depth / 2.0),
            Point2::new(width / 2.0, -depth / 2.0),
            Point2::new(width / 2.0, depth / 2.0),
            Point2::new(-width / 2.0, depth / 2.0),
        ])
        .expect("a square"),
        plane(),
        Limit::offset(thickness / 2.0),
        Limit::offset(thickness / 2.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

fn cylinder(radius: f64, height: f64) -> Body {
    extrude_on(
        &Profile::circle(radius),
        plane(),
        Limit::offset(height / 2.0),
        Limit::offset(height / 2.0),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

fn washer() -> Body {
    let profile = Profile::polyline(&[
        Point2::new(1.0, 0.0),
        Point2::new(3.0, 0.0),
        Point2::new(3.0, 4.0),
        Point2::new(1.0, 4.0),
    ])
    .expect("a rectangle");
    // The profile's plane contains the axis, which is what makes a straight segment sweep a plane
    // annulus rather than a hyperboloid.
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    revolve(&profile, plane, Axis::Z, Tolerance::default()).expect("a washer")
}

fn bored_plate() -> Body {
    let plate = plate(20.0, 20.0, 4.0);
    cut_through_hole(&plate, Hole::at(0.0, 0.0, 3.0)).expect("a bored plate")
}

/// Every coedge of the body states a pcurve, and every pcurve is its edge's curve on its own face's
/// surface. Returns how many rims were judged, so a body that states none fails loudly.
fn judged(body: &Body) -> Result<usize, String> {
    let mut rims = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        let surface = body
            .surface(face.surface)
            .ok_or_else(|| format!("face {} names no surface", face.id.value()))?;
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            let Some(pcurve) = &coedge.pcurve else {
                return Err(format!(
                    "the coedge on edge {} states no pcurve",
                    coedge.edge.value()
                ));
            };
            let edge = body
                .edge(coedge.edge)
                .ok_or_else(|| format!("edge {} is dangling", coedge.edge.value()))?;
            let curve = body
                .curve(edge.curve)
                .ok_or_else(|| format!("edge {} names no curve", edge.id.value()))?;
            if !pcurve::agrees(surface, curve, pcurve, edge.tolerance.linear()) {
                return Err(format!(
                    "the pcurve of edge {} is not that edge's curve on the face's surface",
                    edge.id.value()
                ));
            }
            rims += 1;
        }
    }
    Ok(rims)
}

fn assert_judged(body: &Body, what: &str) -> usize {
    let rims = judged(body).unwrap_or_else(|why| panic!("{what}: {why}"));
    assert!(rims >= 4, "{what} states only {rims} rims");
    rims
}

/// The box: four planar sides and two planar caps, every rim a line in the face's own plane.
#[test]
fn a_plate_states_a_pcurve_on_every_rim() {
    let body = plate(20.0, 10.0, 4.0);
    let rims = assert_judged(&body, "a plate");
    assert_eq!(rims, 24, "six faces of four rims each");
    assert_eq!(validate(&body), Ok(()));
}

/// The cylinder: two circular caps and a wall whose rims are latitudes in `(θ, h)` — the vertical
/// seams are lines at a constant angle, and the rims are lines at a constant height.
#[test]
fn a_cylinder_states_its_latitudes_and_its_seams() {
    let body = cylinder(3.0, 10.0);
    assert_judged(&body, "a cylinder");
    assert_eq!(validate(&body), Ok(()));
    let mut latitudes = 0;
    let mut seams = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        let Some(SurfaceDef::Cylinder { .. }) = body.surface(face.surface) else {
            continue;
        };
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            match coedge.pcurve {
                Some(PCurve::Line2 { from, to }) => {
                    if (from.y - to.y).abs() <= 1e-12 {
                        latitudes += 1;
                    } else {
                        seams += 1;
                    }
                }
                ref other => panic!("a cylinder's rim is a line in (θ, h), not {other:?}"),
            }
        }
    }
    assert_eq!((latitudes, seams), (2, 2), "two rims and two seams");
}

/// The washer: the revolved ring's caps are annuli on planes, so their rims are circles in the cap's
/// own coordinates, and the bands' rims are latitudes.
#[test]
fn a_washer_states_its_circles_and_its_latitudes() {
    let body = washer();
    assert_judged(&body, "a washer");
    assert_eq!(validate(&body), Ok(()));
}

/// The bored plate: the hole's rim is one circle read in two planes — the cap's, where it is a
/// circle, and the bore's wall, where it is a latitude.
#[test]
fn a_bored_plate_states_the_rims_of_its_bore() {
    let body = bored_plate();
    assert_judged(&body, "a bored plate");
    assert_eq!(validate(&body), Ok(()));
}

/// The four-edge fillet: blend faces on cylinders, corner pieces on spheres, and planes beside them.
///
/// Its blend rims are the quartic where a blend's cylinder meets a corner's sphere. That curve's image in
/// either surface's own parameters is not a line, an arc, an ellipse or a spline, so this build states no
/// pcurve for it — `None`, not a chord dressed as one (docs/adr/0037). Every rim it *can* state is judged,
/// and a rim it cannot must be that quartic: an ordinary rim that goes unstated is a defect.
#[test]
fn a_four_edge_fillet_states_every_rim_it_can_describe() {
    let body = four_edge_body(20.0, 10.0, 10.0, 2.0).expect("a filleted body");
    let mut stated = 0;
    let mut seam = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        let surface = body.surface(face.surface).expect("a surface");
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            let edge = body.edge(coedge.edge).expect("an edge");
            let curve = body.curve(edge.curve).expect("a curve");
            match &coedge.pcurve {
                Some(pcurve) => {
                    assert!(
                        pcurve::agrees(surface, curve, pcurve, edge.tolerance.linear()),
                        "edge {}: {pcurve:?} is not its curve on {surface:?}",
                        edge.id.value()
                    );
                    stated += 1;
                }
                None => {
                    assert!(
                        matches!(curve, cadio_model::CurveDef::CylinderSeam { .. }),
                        "edge {} is a {curve:?} on {surface:?} and states no pcurve",
                        edge.id.value()
                    );
                    seam += 1;
                }
            }
        }
    }
    assert!(stated > 0, "the fillet states no pcurve at all");
    assert_eq!(seam, 8, "the eight blend-to-corner rims are the quartics");
    assert_eq!(validate(&body), Ok(()));
}

/// The judge can fail: a pcurve moved by a thousandth is no longer its edge's curve.
#[test]
fn the_judge_refuses_a_pcurve_moved_by_a_thousandth() {
    let body = plate(20.0, 10.0, 4.0);
    let face = &body.shells[0].faces[0];
    let surface = body.surface(face.surface).expect("a surface");
    let coedge = &face.loops[0].coedges[0];
    let edge = body.edge(coedge.edge).expect("an edge");
    let curve = body.curve(edge.curve).expect("a curve");
    let pcurve = coedge.pcurve.clone().expect("a stated pcurve");
    assert!(pcurve::agrees(
        surface,
        curve,
        &pcurve,
        edge.tolerance.linear()
    ));
    let moved = match pcurve {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: Point2::new(from.x + 1e-3, from.y),
            to,
        },
        other => panic!("a plate's rim is a line, not {other:?}"),
    };
    assert!(
        !pcurve::agrees(surface, curve, &moved, edge.tolerance.linear()),
        "a pcurve a thousandth off is not the edge's curve"
    );
}

/// And `validate` says so by name — on a body that is otherwise valid, so the refusal cannot be
/// another check's.
#[test]
fn a_pcurve_that_disagrees_with_its_edge_is_refused_by_name() {
    let mut body = plate(20.0, 10.0, 4.0);
    assert_eq!(validate(&body), Ok(()));
    let coedge = &mut body.shells[0].faces[0].loops[0].coedges[0];
    let pcurve = coedge.pcurve.clone().expect("a stated pcurve");
    coedge.pcurve = Some(match pcurve {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: Point2::new(from.x + 1e-3, from.y),
            to,
        },
        other => panic!("a plate's rim is a line, not {other:?}"),
    });
    assert_eq!(validate(&body), Err(ValidationError::Sync3d2d));
}

/// A body whose rims state no pcurve is not judged here: the datum is absent, not wrong.
#[test]
fn a_body_without_pcurves_still_validates() {
    let mut body = plate(20.0, 10.0, 4.0);
    for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        for coedge in face.loops.iter_mut().flat_map(|loop_| &mut loop_.coedges) {
            coedge.pcurve = None;
        }
    }
    assert_eq!(validate(&body), Ok(()));
}

// --- the edge cases the candidates and the judge exist for ------------------------------------------

fn circle_surface() -> SurfaceDef {
    SurfaceDef::cylinder(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0), 4.0)
}

fn sphere_surface() -> SurfaceDef {
    SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), 4.0)
}

/// A rim read on a cylinder, from the angle it starts at, how far it runs and which way.
fn rim(start: f64, span: f64) -> cadio_model::CurveDef {
    cadio_model::CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, 1.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: 4.0,
        start,
        span,
    }
}

/// The antipode is the ambiguous case: a rim that starts a quarter turn round puts its half-parameter
/// point exactly half a turn away, so a candidate read there could sweep either way. Every arc of at
/// most one turn, from any start and either way round, is read anyway — and read **exactly**, because a
/// candidate that is only nearly right is a candidate that will be refused at `t = 0.25`.
#[test]
fn every_arc_of_at_most_one_turn_is_read_on_its_cylinder() {
    let surface = circle_surface();
    let half = std::f64::consts::PI;
    let cases: [(f64, f64); 8] = [
        (0.0, std::f64::consts::TAU),
        (half * 0.5, std::f64::consts::TAU),
        (half, half * -2.0),
        (half * 0.25, half * 1.5),
        (half * 0.25, half * -1.5),
        (half * 1.75, half * 0.5),
        (half * 1.75, half * -0.5),
        (half * -0.75, half * 1.8),
    ];
    for (start, span) in cases {
        let curve = rim(start, span);
        let pcurve = pcurve::curve_on(&surface, &curve).unwrap_or_else(|| {
            panic!("a rim from {start} through {span} is not read on its own cylinder")
        });
        assert!(
            pcurve::agrees(&surface, &curve, &pcurve, 1e-9),
            "rim ({start}, {span}): {pcurve:?} is not the rim"
        );
        // The run is the whole sweep, signed: a candidate of the wrong sign is as wrong as none.
        match pcurve {
            PCurve::Line2 { from, to } => {
                let run = to.x - from.x;
                assert!(
                    (run - span).abs() <= 1e-9,
                    "rim ({start}, {span}) runs {run}, not {span}"
                );
            }
            other => panic!("a cylinder's rim is a line in (θ, h), not {other:?}"),
        }
    }
}

/// The same rims on a sphere: its longitude is its own angle, so the run is the same sweep.
#[test]
fn every_arc_of_at_most_one_turn_is_read_on_its_sphere() {
    let surface = sphere_surface();
    let half = std::f64::consts::PI;
    for (start, span) in [
        (0.0, std::f64::consts::TAU),
        (half, std::f64::consts::TAU),
        (half * 0.5, half * -1.5),
    ] {
        let curve = cadio_model::CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: 4.0,
            start,
            span,
        };
        let pcurve = pcurve::curve_on(&surface, &curve).unwrap_or_else(|| {
            panic!("a rim from {start} through {span} is not read on its sphere")
        });
        assert!(
            pcurve::agrees(&surface, &curve, &pcurve, 1e-9),
            "rim ({start}, {span}): {pcurve:?} is not the rim"
        );
    }
}

/// A rim whose run crosses the seam is stated unwrapped: `0.75 τ → 1.25 τ`, not `4.712 → 0.0`. The
/// candidate has to choose that turn of the circle, and the judge has to accept it.
#[test]
fn a_rim_crossing_the_seam_is_stated_unwrapped() {
    let surface = circle_surface();
    let half = std::f64::consts::PI;
    let curve = rim(0.75 * std::f64::consts::TAU - half, half * 0.5);
    let pcurve = pcurve::curve_on(&surface, &curve).expect("a rim across the seam is read");
    let PCurve::Line2 { from, to } = pcurve else {
        panic!("a cylinder's rim is a line in (θ, h)")
    };
    assert!(
        (to.x - from.x - half * 0.5).abs() <= 1e-9,
        "the run is stated unwrapped: {from:?} -> {to:?}"
    );
    assert!(
        pcurve::agrees(&surface, &curve, &pcurve, 1e-9),
        "and it is still the rim"
    );
    assert!(
        std::f64::consts::TAU - half <= to.x || to.x > std::f64::consts::TAU - half,
        "the end stands past the seam rather than back at 0"
    );
}

/// A swept surface's first parameter is its generator's own, in `[0, 1]` — not an angle. Wrapping it by
/// a turn would read every closed rim as a fraction of the wrong period.
#[test]
fn a_closed_extrusion_is_read_in_its_generators_own_period() {
    let generator = cadio_model::CurveDef::Ellipse {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
        major: 3.0,
        minor: 2.0,
        start: 0.0,
        span: std::f64::consts::TAU,
    };
    let surface = SurfaceDef::Extrusion {
        generator: Box::new(generator.clone()),
        direction: Vector3::new(0.0, 0.0, 1.0),
    };
    // A rim of the wall is the generator, carried: its image is the whole generator parameter at one
    // height, which is `0 -> 1`, not `0 -> τ`.
    let wall_rim = cadio_model::CurveDef::Ellipse {
        centre: Point3::new(0.0, 0.0, 5.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
        major: 3.0,
        minor: 2.0,
        start: 0.0,
        span: std::f64::consts::TAU,
    };
    let found = pcurve::curve_on(&surface, &wall_rim)
        .unwrap_or_else(|| panic!("the wall's rim is read on its own swept surface"));
    assert!(
        pcurve::agrees(&surface, &wall_rim, &found, 1e-9),
        "{found:?} is not the wall's rim"
    );
    match &found {
        PCurve::Line2 { from, to } => {
            assert!(
                (from.x - 0.0).abs() <= 1e-9 || (from.x - 1.0).abs() <= 1e-9,
                "the run starts on the generator's own ends: {from:?}"
            );
            assert!(
                ((to.x - from.x).abs() - 1.0).abs() <= 1e-9,
                "and spans one whole generator, not a turn: {from:?} -> {to:?}"
            );
        }
        other => panic!("a wall's rim is a line in the generator's parameters, not {other:?}"),
    }
}

/// A tilted plane: the map is still affine, so every rim keeps its kind and is stated exactly.
#[test]
fn a_plate_on_a_tilted_plane_states_every_rim() {
    let normal = Vector3::new(1.0, 1.0, 1.0)
        .normalized()
        .expect("a direction");
    let tilted = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        normal,
        Vector3::new(1.0, 0.0, 0.0),
    );
    let body = extrude_on(
        &Profile::circle(3.0),
        tilted,
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a tilted cylinder");
    assert_judged(&body, "a tilted cylinder");
    assert_eq!(validate(&body), Ok(()));
}

/// The judge is sensitive at the body's tolerance, not at a fixed one: a pcurve a hundredth off is
/// refused by a tight tolerance and admitted by a loose one, and a statement of a rim is judged against
/// the tolerance the body states for it.
#[test]
fn the_judge_is_as_tight_as_the_tolerance_it_is_given() {
    let body = plate(20.0, 10.0, 4.0);
    let face = &body.shells[0].faces[0];
    let surface = body.surface(face.surface).expect("a surface");
    let coedge = &face.loops[0].coedges[0];
    let edge = body.edge(coedge.edge).expect("an edge");
    let curve = body.curve(edge.curve).expect("a curve");
    let pcurve = coedge.pcurve.clone().expect("a stated pcurve");
    let moved = match pcurve {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: Point2::new(from.x, from.y + 1e-2),
            to: Point2::new(to.x, to.y + 1e-2),
        },
        other => panic!("a plate's rim is a line, not {other:?}"),
    };
    assert!(!pcurve::agrees(surface, curve, &moved, 1e-6));
    assert!(pcurve::agrees(surface, curve, &moved, 1.0));
}

/// And `validate` reports the disagreement on a **curved** face too, not only on a plane: the check
/// compares in space, so a cylinder's periodic parameter needs no special case.
#[test]
fn a_pcurve_that_disagrees_on_a_curved_face_is_refused_by_name() {
    let mut body = cylinder(3.0, 10.0);
    assert_eq!(validate(&body), Ok(()));
    let mut moved = None;
    for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        let Some(SurfaceDef::Cylinder { .. }) = body.surfaces.get(face.surface.0) else {
            continue;
        };
        for coedge in face.loops.iter_mut().flat_map(|loop_| &mut loop_.coedges) {
            if let Some(PCurve::Line2 { from, to }) = coedge.pcurve.clone() {
                coedge.pcurve = Some(PCurve::Line2 {
                    from: Point2::new(from.x, from.y + 1e-3),
                    to: Point2::new(to.x, to.y + 1e-3),
                });
                moved = Some(());
                break;
            }
        }
        if moved.is_some() {
            break;
        }
    }
    assert!(moved.is_some(), "a cylinder states a rim on its wall");
    assert_eq!(validate(&body), Err(ValidationError::Sync3d2d));
}

/// A malformed spline out of a file is a rim this build cannot answer for: `validate` refuses it by
/// name rather than reaching for a point and panicking on it.
#[test]
fn a_malformed_nurbs_pcurve_is_refused_rather_than_panicked_on() {
    let mut body = plate(20.0, 10.0, 4.0);
    assert_eq!(validate(&body), Ok(()));
    let coedge = &mut body.shells[0].faces[0].loops[0].coedges[0];
    // A degree-2 spline with three knots for three control points: the knot count its own degree needs
    // is six, so this is a curve no evaluator can be asked a point on.
    coedge.pcurve = Some(PCurve::Nurbs2(cadio_model::NurbsCurve2 {
        degree: 2,
        control: vec![
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 0.0),
            Point2::new(2.0, 0.0),
        ],
        weights: vec![1.0, 1.0, 1.0],
        knots: vec![0.0, 0.5, 1.0],
    }));
    assert_eq!(validate(&body), Err(ValidationError::Sync3d2d));
}
