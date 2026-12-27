//! M5: pcurves, toroidal and revolved surfaces, swept walls and unit conversion, round tripped.
//!
//! Every assertion is falsifiable from outside the writer: a body goes out through `write_step`,
//! comes back through `read_step`, and the imported body is judged by the kernel's own `validate`
//! (which includes `Sync3d2d` for every pcurve it carries) and by its own closed form. A fixture in
//! inches or metres is read as an external file would be, and its dimensions are compared with the
//! millimetre body the same geometry states.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::f64::consts::{PI, TAU};
use std::path::PathBuf;

use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsCurve2,
    PCurve, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Unit, Vector3,
    Vertex,
};

fn scratch(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("cadio-pcurve-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("a scratch directory");
    directory.join(name)
}

/// Write a body, read it back and judge it by the kernel's own structural check.
fn round_trip(body: &Body, unit: Unit, name: &str) -> Body {
    let path = scratch(name);
    cadio_exchange::write_step(&path, body, unit).expect("the body is written");
    let (back, _) = cadio_exchange::read_step(&path).expect("the body is read back");
    let _ = std::fs::remove_file(&path);
    validate(&back).expect("the imported body is a valid body");
    back
}

fn coedge_pcurves(body: &Body) -> (usize, usize) {
    let mut stated = 0;
    let mut total = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            total += 1;
            if coedge.pcurve.is_some() {
                stated += 1;
            }
        }
    }
    (stated, total)
}

fn box_body() -> Body {
    extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

/// A torus body: one face on the whole ring, bounded by the ring it has at `v = 0` (ADR 0039).
fn torus_body(centre: Point3, axis: Vector3, major: f64, minor: f64) -> Body {
    let (e1, _) = CurveDef::basis(axis);
    let seam_radius = major + minor;
    let tolerance = Tolerance::for_scale(major + minor);
    Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                domain: Some(Domain::new(0.0, TAU, 0.0, TAU)),
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: EntityId::new(3),
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: EntityId::new(3),
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                tolerance,
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(3),
            curve: CurveRef(0),
            vertices: [EntityId::new(4), EntityId::new(4)],
            tolerance,
        }],
        vertices: vec![Vertex {
            id: EntityId::new(4),
            point: centre + e1 * seam_radius,
            tolerance,
        }],
        surfaces: vec![SurfaceDef::torus(centre, axis, major, minor)],
        curves: vec![CurveDef::circle(centre, axis, seam_radius)],
        tolerance,
    }
}

/// The meridian circle of `major`/`minor` turned about z: one face, closed across both parameters.
fn revolution_body(major: f64, minor: f64) -> Body {
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let meridian = CurveDef::circle(
        Point3::new(major, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        minor,
    );
    let surface = SurfaceDef::revolution(Point3::new(0.0, 0.0, 0.0), axis, meridian);
    // The face states the side its material is on: the crown normal away from the tube's centre.
    let crown = surface.eval(0.0, 0.5);
    let outward = if crown.normal.dot(axis) > 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    let tolerance = Tolerance::for_scale(major + minor);
    Body {
        id: EntityId::new(11),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(12),
                surface: SurfaceRef(0),
                sense: outward,
                domain: None,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: EntityId::new(13),
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: EntityId::new(13),
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                tolerance,
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(13),
            curve: CurveRef(0),
            vertices: [EntityId::new(14), EntityId::new(14)],
            tolerance,
        }],
        vertices: vec![Vertex {
            id: EntityId::new(14),
            point: Point3::new(major + minor, 0.0, 0.0),
            tolerance,
        }],
        surfaces: vec![surface],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            axis,
            major + minor,
        )],
        tolerance,
    }
}

/// An elliptical prism: two cap planes, one swept wall, and the seam the wall closes on.
///
/// The seam is what makes the wall's loop a chain (the same edge used both ways), so the body is a
/// closed solid and the kernel answers its volume in closed form, `π·a·b·h`.
fn elliptical_prism(a: f64, b: f64, height: f64) -> Body {
    let ellipse = |z: f64| CurveDef::Ellipse {
        centre: Point3::new(0.0, 0.0, z),
        normal: Vector3::new(0.0, 0.0, 1.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
        major: a,
        minor: b,
        start: 0.0,
        span: TAU,
    };
    let seam = CurveDef::Line {
        origin: Point3::new(a, 0.0, 0.0),
        direction: Vector3::new(0.0, 0.0, 1.0),
        length: height,
    };
    let tolerance = Tolerance::for_scale(a + b + height);
    Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(2),
                    surface: SurfaceRef(0),
                    sense: Sense::Reversed,
                    domain: None,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            pcurve: None,
                            edge: EntityId::new(20),
                            sense: Sense::Forward,
                        }],
                    }],
                    tolerance,
                },
                Face {
                    id: EntityId::new(3),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    domain: None,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            pcurve: None,
                            edge: EntityId::new(21),
                            sense: Sense::Reversed,
                        }],
                    }],
                    tolerance,
                },
                Face {
                    id: EntityId::new(4),
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    domain: None,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![
                            Coedge {
                                pcurve: None,
                                edge: EntityId::new(22),
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: EntityId::new(21),
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: EntityId::new(22),
                                sense: Sense::Reversed,
                            },
                            Coedge {
                                pcurve: None,
                                edge: EntityId::new(20),
                                sense: Sense::Reversed,
                            },
                        ],
                    }],
                    tolerance,
                },
            ],
        }],
        edges: vec![
            Edge {
                id: EntityId::new(20),
                curve: CurveRef(0),
                vertices: [EntityId::new(10), EntityId::new(10)],
                tolerance,
            },
            Edge {
                id: EntityId::new(21),
                curve: CurveRef(1),
                vertices: [EntityId::new(11), EntityId::new(11)],
                tolerance,
            },
            Edge {
                id: EntityId::new(22),
                curve: CurveRef(2),
                vertices: [EntityId::new(10), EntityId::new(11)],
                tolerance,
            },
        ],
        vertices: vec![
            Vertex {
                id: EntityId::new(10),
                point: Point3::new(a, 0.0, 0.0),
                tolerance,
            },
            Vertex {
                id: EntityId::new(11),
                point: Point3::new(a, 0.0, height),
                tolerance,
            },
        ],
        surfaces: vec![
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, -1.0),
            },
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, height),
                normal: Vector3::new(0.0, 0.0, 1.0),
            },
            SurfaceDef::Extrusion {
                generator: Box::new(ellipse(0.0)),
                direction: Vector3::new(0.0, 0.0, 1.0),
            },
        ],
        curves: vec![ellipse(0.0), ellipse(height), seam],
        tolerance,
    }
}

#[test]
fn a_box_round_trips_with_a_pcurve_on_every_coedge() {
    let body = box_body();
    let (stated, total) = coedge_pcurves(&body);
    assert_eq!(stated, total, "the box states a rim on every coedge");
    assert!(total >= 12);

    let back = round_trip(&body, Unit::Millimetre, "box.step");
    let (stated, total) = coedge_pcurves(&back);
    assert_eq!(
        stated, total,
        "every coedge comes back with the pcurve the file stated for its face"
    );
    assert!(total >= 12);
    // The imported pcurves are on the box's planes, where a rim is a straight run in the plane's
    // own coordinates.
    let mut lines = 0;
    for face in back.shells.iter().flat_map(|shell| &shell.faces) {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            if matches!(coedge.pcurve, Some(PCurve::Line2 { .. })) {
                lines += 1;
            }
        }
    }
    assert_eq!(lines, total, "a box's rims are lines in a plane");
    // The kernel's own check repeats the agreement between each 3D curve and its pcurve.
    validate(&back).expect("Sync3d2d holds on every coedge");
    assert!((mass::volume(&back) - mass::volume(&body)).abs() < 1e-9);
}

#[test]
fn a_cylinder_round_trips_with_its_arcs_and_their_pcurves() {
    let body = extrude(
        &Profile::circle(5.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let (stated, total) = coedge_pcurves(&body);
    assert_eq!(stated, total, "a cylinder states a pcurve on every rim");

    let back = round_trip(&body, Unit::Millimetre, "cylinder.step");
    let (stated, total) = coedge_pcurves(&back);
    assert_eq!(stated, total);
    // A cap's rim is a circle in the cap's plane; a wall's rim is a line in `(θ, h)`, which is the
    // pair an angle and a length are — the mapping must not divide the angle.
    let mut circles = 0;
    let mut lines = 0;
    for face in back.shells.iter().flat_map(|shell| &shell.faces) {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            match coedge.pcurve {
                Some(PCurve::Circle2 { .. }) => circles += 1,
                Some(PCurve::Line2 { .. }) => lines += 1,
                _ => {}
            }
        }
    }
    assert!(
        circles > 0 && lines > 0,
        "{circles} circles and {lines} lines"
    );
    let expected = PI * 25.0 * 20.0;
    assert!(
        (mass::volume(&back) - expected).abs() <= expected * 1e-12,
        "{} against {expected}",
        mass::volume(&back)
    );
}

#[test]
fn two_fitted_bands_share_one_turn_after_transfer() {
    use cadio_model::Point2;
    // Two rings of latitude partition one surface. Moving the chart seam
    // changes neither the narrow band nor the sum of the two bands.
    let (major, minor) = (6., 1.5);
    for lo in [3., 3. - TAU, 3. + TAU] {
        let hi = lo + 0.3;
        let mut ring = cadio_kernel::torus(major, minor, Tolerance::default()).unwrap();
        let mut vertex = ring.vertices[0].clone();
        vertex.id = EntityId::new(42);
        ring.edges[1].vertices = [vertex.id; 2];
        ring.vertices.push(vertex);
        let mut face = ring.shells[0].faces.remove(0);
        face.loops[0].coedges.truncate(1);
        face.loops.push(face.loops[0].clone());
        for (i, v) in [lo, hi].into_iter().enumerate() {
            let p = Point3::new(0., 0., minor * v.sin());
            let c = CurveDef::circle(p, Vector3::new(0., 0., 1.), major + minor * v.cos());
            ring.vertices[i].point = c.point_at(0.);
            ring.curves[ring.edges[i].curve.0] = c;
        }
        for (k, (a, b)) in [(lo, hi), (hi, lo + TAU)].into_iter().enumerate() {
            face.id = EntityId::new(50 + k as u64);
            face.domain = None;
            for (i, v) in [a, b].into_iter().enumerate() {
                let trim = &mut face.loops[i].coedges[0];
                trim.edge = ring.edges[(k + i) % 2].id;
                trim.sense = [Sense::Forward, Sense::Reversed][i];
                let points = vec![Point2::new(0., v), Point2::new(TAU, v)];
                let uv = NurbsCurve2::new(1, points, vec![1.; 2], vec![0., 0., 1., 1.]).unwrap();
                trim.pcurve = Some(PCurve::Nurbs2(uv));
            }
            ring.shells[0].faces.push(face.clone());
        }
        validate(&ring).unwrap();
        let back = round_trip(&ring, Unit::Millimetre, "bands.step");
        let band = TAU * minor * (major * (hi - lo) + minor * (hi.sin() - lo.sin()));
        for body in [&ring, &back] {
            let area = TAU * TAU * major * minor;
            assert!((mass::area(body) - area).abs() < 1e-8);
            assert!((mass::volume(body) - area * minor / 2.).abs() < 1e-8);
            let faces = &body.shells[0].faces;
            let areas = faces.iter().map(|f| mass::face_area(body, f).unwrap());
            assert!((areas.fold(f64::INFINITY, f64::min) - band).abs() < 1e-8);
        }
    }
}

#[test]
fn a_whole_torus_round_trips_and_weighs_what_its_radii_state() {
    let (major, minor) = (3.0, 1.0);
    let mut body = torus_body(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        major,
        minor,
    );
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    validate(&body).expect("the ring is a solid");

    let back = round_trip(&body, Unit::Millimetre, "torus.step");
    let surface = back
        .surfaces
        .iter()
        .find(|surface| matches!(surface, SurfaceDef::Torus { .. }))
        .expect("the torus is written as TOROIDAL_SURFACE and read back as one");
    let SurfaceDef::Torus {
        centre,
        axis,
        major_radius,
        minor_radius,
    } = surface.clone()
    else {
        unreachable!()
    };
    assert_eq!(centre, Point3::new(0.0, 0.0, 0.0));
    assert!((axis.normalized().expect("an axis") - Vector3::new(0.0, 0.0, 1.0)).length() < 1e-12);
    assert_eq!((major_radius, minor_radius), (major, minor));
    let expected = 2.0 * PI * PI * major * minor * minor;
    assert!(
        (mass::volume(&back) - expected).abs() <= expected * 1e-9,
        "{} against {expected}",
        mass::volume(&back)
    );
}

#[test]
fn a_revolution_solid_round_trips_and_keeps_its_volume() {
    let (major, minor) = (3.0, 1.0);
    let mut body = revolution_body(major, minor);
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    validate(&body).expect("a revolved ring is a solid");

    let back = round_trip(&body, Unit::Millimetre, "revolution.step");
    assert!(
        back.surfaces
            .iter()
            .any(|surface| matches!(surface, SurfaceDef::Revolution { .. })),
        "the revolution comes back as SURFACE_OF_REVOLUTION"
    );
    let before = mass::volume(&body);
    let after = mass::volume(&back);
    assert!(
        (after - before).abs() <= before * 1e-9,
        "{after} against {before}"
    );
    assert!(
        (after - 2.0 * PI * PI * major * minor * minor).abs()
            <= 2.0 * PI * PI * major * minor * minor * 1e-9
    );
}

#[test]
fn an_extrusion_prism_round_trips_with_its_swept_wall() {
    let (a, b, height) = (3.0, 2.0, 10.0);
    let mut body = elliptical_prism(a, b, height);
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    validate(&body).expect("an elliptical prism is a solid");
    let (stated, total) = coedge_pcurves(&body);
    assert_eq!(stated, total, "a prism states a pcurve on every rim");

    let back = round_trip(&body, Unit::Millimetre, "prism.step");
    let walls = back
        .surfaces
        .iter()
        .filter(|surface| matches!(surface, SurfaceDef::Extrusion { .. }))
        .count();
    assert_eq!(
        walls, 1,
        "SURFACE_OF_LINEAR_EXTRUSION comes back as the swept wall"
    );
    // The edge's own ellipse is written as an ELLIPSE, and the pcurve on the cap plane is one too;
    // both are read against the cap's and the wall's own parameters.
    let (stated, total) = coedge_pcurves(&back);
    assert_eq!(stated, total, "the wall's rims survive the round trip");
    // The mass integrator's swept-wall term is its own snapshot, so the wall's size is judged the
    // way the kernel tests it: the mesh the trims state, within its chord error of `π·a·b·h`.
    let triangles = cadio_kernel::tessellate::tessellate(&back, back.tolerance)
        .expect("the imported prism meshes");
    let mesh = cadio_kernel::tessellate::mesh_volume(&triangles);
    let expected = PI * a * b * height;
    assert!(
        (mesh - expected).abs() <= expected * 0.02,
        "the mesh's {mesh} against {expected}"
    );
}

/// A real as Part 21 writes it: short, with a decimal point.
fn real(value: f64) -> String {
    let text = format!("{value}");
    if text.contains('.') || text.contains('e') {
        text
    } else {
        format!("{text}.0")
    }
}

/// Rewrite a written millimetre file as an external one in `factor` millimetres per file unit,
/// replacing the unit statement with `unit` and scaling every coordinate and vector length.
fn external(text: &str, unit: &str, factor: f64) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.lines() {
        if line.contains("FILE_DESCRIPTION(") {
            out.push_str(&line.replace("document unit: mm; ", ""));
            out.push('\n');
            continue;
        }
        if line.contains("LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.)") {
            // Keep the length unit's identity so the shape context references the replacement.
            let id = line.split_once('=').unwrap().0;
            let (foreign_id, _) = unit.lines().last().unwrap().trim().split_once('=').unwrap();
            out.push_str(&unit.replace(&format!("{foreign_id}="), &format!("{id}=")));
            out.push('\n');
            continue;
        }
        if line.contains("=CARTESIAN_POINT(") {
            out.push_str(&scaled_point(line, factor));
            out.push('\n');
            continue;
        }
        if line.contains("=VECTOR(") {
            out.push_str(&scaled_vector(line, factor));
            out.push('\n');
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn scaled_point(line: &str, factor: f64) -> String {
    let marker = "('',(";
    let Some(at) = line.find(marker) else {
        return line.to_owned();
    };
    let start = at + marker.len();
    let Some(end) = line[start..].find(')') else {
        return line.to_owned();
    };
    let numbers: Vec<String> = line[start..start + end]
        .split(',')
        .map(|number| real(number.trim().parse::<f64>().expect("a coordinate") / factor))
        .collect();
    format!(
        "{}{}{}",
        &line[..start],
        numbers.join(","),
        &line[start + end..]
    )
}

fn scaled_vector(line: &str, factor: f64) -> String {
    let Some(comma) = line.rfind(',') else {
        return line.to_owned();
    };
    let Some(end) = line[comma..].find(')') else {
        return line.to_owned();
    };
    let length = line[comma + 1..comma + end]
        .trim()
        .parse::<f64>()
        .expect("a vector length");
    format!(
        "{},{}{}",
        &line[..comma],
        real(length / factor),
        &line[comma + end..]
    )
}

fn extents(body: &Body) -> [f64; 3] {
    let mut low = body.vertices[0].point;
    let mut high = body.vertices[0].point;
    for vertex in &body.vertices {
        low = Point3::new(
            low.x.min(vertex.point.x),
            low.y.min(vertex.point.y),
            low.z.min(vertex.point.z),
        );
        high = Point3::new(
            high.x.max(vertex.point.x),
            high.y.max(vertex.point.y),
            high.z.max(vertex.point.z),
        );
    }
    [high.x - low.x, high.y - low.y, high.z - low.z]
}

#[test]
fn a_clockwise_arc_states_its_trim_on_the_clockwise_side() {
    // The bottom cap's plane faces into the solid, so its whole-turn pcurve runs the other way:
    // the file must state `trim_2` *below* `trim_1` with `.F.`, or a reader that follows
    // ISO 10303-42 walks the other arc.
    let body = extrude(
        &Profile::circle(5.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let text = cadio_exchange::step_text(&body, Unit::Millimetre).expect("the file");
    let mut clockwise = 0;
    for line in text.lines().filter(|line| line.contains("=TRIMMED_CURVE(")) {
        let values: Vec<f64> = line
            .split("PARAMETER_VALUE(")
            .skip(1)
            .filter_map(|rest| rest.split(')').next())
            .filter_map(|number| number.parse::<f64>().ok())
            .collect();
        assert_eq!(values.len(), 2, "{line}");
        if line.contains(",.F.,") {
            clockwise += 1;
            assert!(
                values[1] < values[0],
                "a clockwise trim ends below its start: {line}"
            );
        } else {
            assert!(
                values[1] > values[0],
                "a counter-clockwise trim ends above its start: {line}"
            );
        }
    }
    assert!(clockwise > 0, "the bottom cap states a clockwise pcurve");

    let back = round_trip(&body, Unit::Millimetre, "clockwise.step");
    let spans: Vec<f64> = back
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .flat_map(|face| &face.loops)
        .flat_map(|loop_| &loop_.coedges)
        .filter_map(|coedge| match &coedge.pcurve {
            Some(PCurve::Circle2 { span, .. }) => Some(*span),
            _ => None,
        })
        .collect();
    assert!(
        spans.iter().any(|span| *span < 0.0),
        "the clockwise span's sign survives: {spans:?}"
    );
}

#[test]
fn a_rational_pcurve_keeps_its_weights_through_the_file() {
    check_linear_trim([0., 0., 1., 1.], "rational-pcurve.step");
}

#[test]
fn an_unclamped_trim_uses_only_its_active_spans() {
    check_linear_trim([-1., 2., 5., 8.], "unclamped-pcurve.step");
}

fn check_linear_trim(knots: [f64; 4], file: &str) {
    let mut body = box_body();
    let mut stated = false;
    'outer: for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        for coedge in face.loops.iter_mut().flat_map(|loop_| &mut loop_.coedges) {
            let Some(PCurve::Line2 { from, to }) = coedge.pcurve.clone() else {
                continue;
            };
            // Equal weights are the same run in the same parameter, so this is still the box's rim;
            // the file must state a rational curve and the weights must come back with it.
            let spline = NurbsCurve2::new(1, vec![from, to], vec![2.0, 2.0], knots.to_vec())
                .expect("a degree-one rational line");
            coedge.pcurve = Some(PCurve::Nurbs2(spline));
            stated = true;
            break 'outer;
        }
    }
    assert!(stated, "the box states a line to rewrite");
    validate(&body).expect("the rational line is the same rim");

    // Self-read also accepts inherited fields on the knot record. Check the
    // exported partial entities independently before measuring the round trip.
    let text = cadio_exchange::step_text(&body, Unit::Millimetre).expect("write the trim");
    let mut curve = text
        .lines()
        .find(|line| line.contains("RATIONAL_B_SPLINE_CURVE("))
        .expect("a rational trim");
    for (component, arity) in [
        ("BOUNDED_CURVE()", 0),
        ("B_SPLINE_CURVE(", 5),
        ("B_SPLINE_CURVE_WITH_KNOTS(", 3),
        ("CURVE()", 0),
        ("GEOMETRIC_REPRESENTATION_ITEM()", 0),
        ("RATIONAL_B_SPLINE_CURVE(", 1),
        ("REPRESENTATION_ITEM(", 1),
    ] {
        let start = curve.find(component).expect("complete Part 21 instance");
        if arity > 0 {
            assert_eq!(argument_count(&curve[start..]), arity, "{curve}");
        }
        curve = &curve[start + component.len()..];
    }
    let back = round_trip(&body, Unit::Millimetre, file);
    let trims: Vec<_> = back
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .flat_map(|face| &face.loops)
        .flat_map(|loop_| &loop_.coedges)
        .filter_map(|coedge| match &coedge.pcurve {
            Some(PCurve::Nurbs2(spline)) => Some((&spline.knots, &spline.weights)),
            _ => None,
        })
        .collect();
    assert_eq!(trims.len(), 1, "the exact trim survives transfer");
    assert_eq!(trims[0].0, &knots);
    assert_eq!(trims[0].1, &[2., 2.]);
}

/// How many arguments an entity states, counting only the commas outside nested lists.
fn argument_count(line: &str) -> usize {
    let Some(start) = line.find('(') else {
        return 0;
    };
    let mut depth = 0usize;
    let mut quoted = false;
    let mut count = 1usize;
    for character in line[start..].chars() {
        if quoted {
            if character == '\'' {
                quoted = false;
            }
            continue;
        }
        match character {
            '\'' => quoted = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            ',' if depth == 1 => count += 1,
            _ => {}
        }
    }
    count
}

#[test]
fn a_surface_curve_is_written_with_the_standard_four_arguments() {
    let body = box_body();
    let text = cadio_exchange::step_text(&body, Unit::Millimetre).expect("the file");
    let wrappers: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("=SURFACE_CURVE("))
        .collect();
    assert!(!wrappers.is_empty(), "the box states pcurves");
    for line in &wrappers {
        // `SURFACE_CURVE('',#curve,(#pcurve,…),.PCURVE_S1.)`: each PCURVE names its own surface.
        assert_eq!(
            argument_count(line),
            4,
            "ISO 10303-42's SURFACE_CURVE: {line}"
        );
        assert!(
            line.contains(",(#"),
            "the pcurve set follows the curve: {line}"
        );
    }

    let back = round_trip(&body, Unit::Millimetre, "surface-curve.step");
    assert!((mass::volume(&back) - mass::volume(&body)).abs() < 1e-9);

    // The older five-argument form (the associated surface before the pcurve set) is still read.
    let surface: String = text
        .lines()
        .find(|line| line.contains("=PLANE("))
        .and_then(|line| line.strip_prefix('#'))
        .and_then(|rest| rest.split('=').next())
        .expect("a plane")
        .to_owned();
    let legacy: String = text
        .lines()
        .map(|line| {
            if line.contains("=SURFACE_CURVE(") {
                line.replacen(",(#", &format!(",#{surface},(#"), 1)
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let path = scratch("legacy-surface-curve.step");
    std::fs::write(&path, legacy).expect("the legacy file");
    let (old, _) = cadio_exchange::read_step(&path).expect("the legacy form reads");
    let _ = std::fs::remove_file(&path);
    validate(&old).expect("the legacy form states the same body");
    assert!((mass::volume(&old) - mass::volume(&body)).abs() < 1e-9);
}

#[test]
fn a_conversion_factor_that_is_not_positive_is_refused() {
    // A factor of zero would divide every length by zero, and a negative one would turn a solid
    // inside out: neither is a unit, and the file is refused before a body is built.
    let body = box_body();
    let text = cadio_exchange::step_text(&body, Unit::Millimetre).expect("the file");
    let bad = "#900001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
               #900002=MEASURE_WITH_UNIT(LENGTH_MEASURE(0.0),#900001);\n\
               #900003=(CONVERSION_BASED_UNIT('INCH',#900002)LENGTH_UNIT()NAMED_UNIT(*));";
    let path = scratch("zero-unit.step");
    std::fs::write(&path, external(&text, bad, 25.4)).expect("the external file");
    let refused = cadio_exchange::read_step(&path).expect_err("a zero factor is not a unit");
    let _ = std::fs::remove_file(&path);
    match refused {
        cadio_exchange::StepError::Unsupported(words) => {
            assert!(words.contains("positive and finite"), "{words}");
        }
        other => panic!("a zero conversion factor is refused in words: {other:?}"),
    }
}

#[test]
fn a_vector_backed_extrusion_is_the_standard_form() {
    // ISO 10303-42 states the sweep as a VECTOR, not a bare direction.
    let path = scratch("vector-extrusion.step");
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=CARTESIAN_POINT('',(1.,0.,0.));\n\
         #2=DIRECTION('',(1.,0.,0.));\n\
         #3=VECTOR('',#2,1.);\n\
         #4=LINE('',#1,#3);\n\
         #5=DIRECTION('',(0.,0.,1.));\n\
         #6=VECTOR('',#5,1.);\n\
         #7=SURFACE_OF_LINEAR_EXTRUSION('',#4,#6);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("the extrusion file");
    let surface = cadio_exchange::read_surface(&path).expect("the swept surface reads");
    let _ = std::fs::remove_file(&path);
    let SurfaceDef::Extrusion {
        generator,
        direction,
    } = surface
    else {
        panic!("SURFACE_OF_LINEAR_EXTRUSION is a swept surface");
    };
    assert!((direction - Vector3::new(0.0, 0.0, 1.0)).length() < 1e-12);
    let CurveDef::Line { origin, length, .. } = *generator else {
        panic!("the generator is the line the file states");
    };
    assert!((origin - Point3::new(1.0, 0.0, 0.0)).length() < 1e-12);
    assert_eq!(length, 1.0);

    // The writer states the same form: the sweep is a VECTOR entity.
    let mut body = elliptical_prism(3.0, 2.0, 10.0);
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    let text = cadio_exchange::step_text(&body, Unit::Millimetre).expect("the file");
    let line = text
        .lines()
        .find(|line| line.contains("=SURFACE_OF_LINEAR_EXTRUSION("))
        .expect("the swept wall");
    let vector: String = line
        .split('#')
        .nth(3)
        .expect("the sweep reference")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    assert!(!vector.is_empty(), "{line}");
    assert!(
        text.lines()
            .any(|line| line.starts_with(&format!("#{vector}=VECTOR("))),
        "the sweep is a VECTOR: {line}"
    );
}

#[test]
fn an_external_inch_file_reads_to_exact_millimetres() {
    let body = box_body();
    let text = cadio_exchange::step_text(&body, Unit::Millimetre).expect("the file");
    let inch = "#900001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
                #900002=MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#900001);\n\
                #900003=(CONVERSION_BASED_UNIT('INCH',#900002)LENGTH_UNIT()NAMED_UNIT(*));";
    let path = scratch("inches.step");
    std::fs::write(&path, external(&text, inch, 25.4)).expect("the external file");
    let (back, unit) = cadio_exchange::read_step(&path).expect("the external file reads");
    let _ = std::fs::remove_file(&path);
    validate(&back).expect("the imported body is a valid body");
    assert_eq!(unit, Unit::Millimetre, "a file with no document unit is mm");
    assert_eq!(extents(&back), [20.0, 10.0, 10.0], "the box in millimetres");
    assert!((mass::volume(&back) - 2000.0).abs() < 1e-9);
    // The pcurves used the same unit boundary as the curves they describe: every coedge still
    // states one, and the body validates through `Sync3d2d`.
    let (stated, total) = coedge_pcurves(&back);
    assert_eq!(stated, total);
}

#[test]
fn an_external_metre_file_reads_to_exact_millimetres() {
    let body = box_body();
    let text = cadio_exchange::step_text(&body, Unit::Millimetre).expect("the file");
    let path = scratch("metres.step");
    std::fs::write(
        &path,
        external(&text, "#900001=SI_UNIT($,.METRE.);", 1000.0),
    )
    .expect("the external file");
    let (back, unit) = cadio_exchange::read_step(&path).expect("the external file reads");
    let _ = std::fs::remove_file(&path);
    validate(&back).expect("the imported body is a valid body");
    assert_eq!(unit, Unit::Millimetre);
    assert_eq!(extents(&back), [20.0, 10.0, 10.0]);
    assert!((mass::volume(&back) - 2000.0).abs() < 1e-9);
}

#[test]
fn a_rational_patch_is_read_from_its_complex_instance() {
    // The one way STEP states a rational patch: its knots and its weights in two partial entities
    // under one name. The reader must take both, or the surface it builds is a different surface.
    let path = scratch("rational.step");
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=CARTESIAN_POINT('',(1.,0.,0.));\n\
         #2=CARTESIAN_POINT('',(1.,1.,0.));\n\
         #3=CARTESIAN_POINT('',(1.,0.,1.));\n\
         #4=CARTESIAN_POINT('',(1.,1.,1.));\n\
         #5=(B_SPLINE_SURFACE_WITH_KNOTS('',1,1,(#1,#2,#3,#4),.UNSPECIFIED.,.F.,.F.,.F.,\
         (2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)RATIONAL_B_SPLINE_SURFACE((1.,0.5,0.5,1.)));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("the file");
    let surface = cadio_exchange::read_surface(&path).expect("the patch reads");
    let _ = std::fs::remove_file(&path);
    let SurfaceDef::Nurbs(patch) = surface else {
        panic!("the patch is a free-form surface");
    };
    assert_eq!(
        patch.weights,
        vec![vec![1.0, 0.5], vec![0.5, 1.0]],
        "the weights travel with the knots, in the same v-fastest order"
    );
    // A weight of one half is not a polynomial patch, and the control net positions are unchanged.
    assert_eq!(
        patch.control,
        vec![
            vec![Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)],
            vec![Point3::new(1.0, 0.0, 1.0), Point3::new(1.0, 1.0, 1.0)],
        ]
    );
}

#[test]
fn a_revolution_and_a_torus_are_read_as_the_surfaces_they_state() {
    // Read on their own, so the entity pair is what proves itself: the revolution's generator and
    // axis, and the torus's placement with two radii.
    let revolution = scratch("revolution-surface.step");
    std::fs::write(
        &revolution,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=CARTESIAN_POINT('',(0.,0.,2.));\n\
         #2=DIRECTION('',(0.,2.,0.));\n\
         #3=AXIS1_PLACEMENT('',#1,#2);\n\
         #4=CARTESIAN_POINT('',(1.,0.,0.));\n\
         #5=DIRECTION('',(-3.,0.,4.));\n\
         #6=VECTOR('',#5,3.);\n\
         #7=LINE('',#4,#6);\n\
         #8=SURFACE_OF_REVOLUTION('',#7,#3);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("the revolution file");
    let surface = cadio_exchange::read_surface(&revolution).expect("the revolution reads");
    let _ = std::fs::remove_file(&revolution);
    let SurfaceDef::Revolution {
        axis_origin,
        axis_dir,
        generator,
    } = surface
    else {
        panic!("SURFACE_OF_REVOLUTION is a revolution");
    };
    assert!((axis_origin - Point3::new(0.0, 0.0, 2.0)).length() < 1e-12);
    assert!((axis_dir - Vector3::new(0.0, 1.0, 0.0)).length() < 1e-12);
    let CurveDef::Line {
        origin,
        direction,
        length,
    } = *generator
    else {
        panic!("the generator is the line the file states");
    };
    assert!((origin - Point3::new(1.0, 0.0, 0.0)).length() < 1e-12);
    assert_eq!(length, 3.0);
    assert!((direction - Vector3::new(-0.6, 0., 0.8)).length() < 1e-12);

    let torus = scratch("torus-surface.step");
    std::fs::write(
        &torus,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #2=DIRECTION('',(0.,0.,1.));\n\
         #3=DIRECTION('',(1.,0.,0.));\n\
         #4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n\
         #5=TOROIDAL_SURFACE('',#4,3.,1.);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("the torus file");
    let surface = cadio_exchange::read_surface(&torus).expect("the torus reads");
    let _ = std::fs::remove_file(&torus);
    let SurfaceDef::Torus {
        centre,
        major_radius,
        minor_radius,
        ..
    } = surface
    else {
        panic!("TOROIDAL_SURFACE is a torus");
    };
    assert!((centre - Point3::new(0.0, 0.0, 0.0)).length() < 1e-12);
    assert_eq!((major_radius, minor_radius), (3.0, 1.0));
}

#[test]
fn a_sampled_trim_cannot_replace_the_arc_between_its_stations() {
    let mut body = extrude(
        &Profile::circle(5.),
        Limit::offset(10.),
        Limit::offset(10.),
        Tolerance::default(),
    )
    .unwrap();
    // The projected stations agree exactly, but the chords form a square.
    let mut sampled = 0;
    for coedge in body
        .shells
        .iter_mut()
        .flat_map(|s| &mut s.faces)
        .flat_map(|f| &mut f.loops)
        .flat_map(|l| &mut l.coedges)
    {
        if let Some(arc @ PCurve::Circle2 { .. }) = &coedge.pcurve {
            let points = (0..=4).map(|i| arc.point_at(f64::from(i) / 4.)).collect();
            coedge.pcurve = Some(PCurve::Nurbs2(
                NurbsCurve2::new(
                    1,
                    points,
                    vec![1.; 5],
                    vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
                )
                .unwrap(),
            ));
            sampled += 1;
        }
    }
    assert!(sampled > 0);
    validate(&body).unwrap();
    let back = round_trip(&body, Unit::Millimetre, "sampled-rim.step");
    assert!((mass::volume(&back) - 500. * PI).abs() < 1e-8);
    let mut rims = back
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .flat_map(|f| &f.loops)
        .flat_map(|l| &l.coedges);
    assert!(
        !rims
            .clone()
            .any(|c| matches!(c.pcurve, Some(PCurve::Nurbs2(_))))
    );
    assert!(rims.any(|c| matches!(c.pcurve, Some(PCurve::Line2 { .. }))));
}
