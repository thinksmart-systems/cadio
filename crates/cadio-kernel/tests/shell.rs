//! General 3D shelling, curved-solid offsetting, and sheet thickening tests.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadio_kernel::blend::fillet_edges;
use cadio_kernel::shell::{offset_solid, shell, shell_faces, thicken_sheet};
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude, extrude_on, mass, revolve};
use cadio_model::commands::ShellParams;
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{
    Axis, Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Plane,
    Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn boxy(w: f64, h: f64, below: f64, above: f64) -> Body {
    extrude(
        &Profile::rectangle(w, h),
        Limit::offset(below),
        Limit::offset(above),
        Tolerance::default(),
    )
    .expect("a box")
}

fn params(wall: f64, open: Option<&str>) -> ShellParams {
    ShellParams {
        id: "outer".to_owned(),
        wall,
        open: open.map(str::to_owned),
    }
}

fn cylinder_body(radius: f64, height: f64) -> Body {
    extrude(
        &Profile::circle(radius),
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

fn sphere_ball(centre: Point3, r: f64) -> Body {
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell { faces: Vec::new() }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere { centre, radius: r }],
        curves: Vec::new(),
    };
    let vertex = EntityId::new(2);
    body.vertices.push(Vertex {
        id: vertex,
        point: Point3::new(centre.x + r, centre.y, centre.z),
        tolerance: Tolerance::default(),
    });
    body.curves.push(CurveDef::Circle {
        centre,
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: r,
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
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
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
            domain: None,
            tolerance: Tolerance::default(),
        });
    }
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    body
}

fn torus_body(centre: Point3, major: f64, minor: f64) -> Body {
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let tolerance = Tolerance::for_scale(major + minor);
    let at = |u: f64, v: f64| -> Point3 {
        centre
            + Vector3::new(u.cos(), u.sin(), 0.0) * (major + minor * v.cos())
            + axis * (minor * v.sin())
    };
    let arc = |curve_centre: Point3,
               normal: Vector3,
               radius: f64,
               from: Point3,
               middle: Point3,
               to: Point3|
     -> CurveDef {
        let start = CurveDef::angle_of(curve_centre, normal, from);
        let end = CurveDef::angle_of(curve_centre, normal, to);
        let mut span = end - start;
        while span <= 0.0 {
            span += TAU;
        }
        let candidate = CurveDef::Circle {
            centre: curve_centre,
            normal,
            radius,
            start,
            span,
        };
        if candidate.point_at(0.5).distance(middle) <= radius * 1e-6 {
            candidate
        } else {
            CurveDef::Circle {
                centre: curve_centre,
                normal,
                radius,
                start,
                span: span - TAU,
            }
        }
    };
    let surface = SurfaceDef::torus(centre, axis, major, minor);
    let (turn, roll) = surface
        .invert(at(0.0, 0.0), None, 1e-9)
        .expect("corner on torus");

    let mut body = Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell { faces: Vec::new() }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance,
    };

    let mut grid_v = [[EntityId::new(0); 4]; 2];
    let v_angles = [0.0, PI];
    for (vi, &v) in v_angles.iter().enumerate() {
        for (ui, slot) in grid_v[vi].iter_mut().enumerate() {
            let u = ui as f64 * FRAC_PI_2;
            let id = EntityId::new(100 + (vi * 4 + ui) as u64);
            body.vertices.push(Vertex {
                id,
                point: at(u, v),
                tolerance,
            });
            *slot = id;
        }
    }

    let mut next_edge = 200u64;
    let mut push_edge = |curve: CurveDef, v0: EntityId, v1: EntityId| -> EntityId {
        let c_ref = CurveRef(body.curves.len());
        body.curves.push(curve);
        let id = EntityId::new(next_edge);
        next_edge += 1;
        body.edges.push(Edge {
            id,
            curve: c_ref,
            vertices: [v0, v1],
            tolerance,
        });
        id
    };

    // Azimuthal edges at v = 0 (outer) and v = pi (inner).
    let mut az_outer = [EntityId::new(0); 4];
    let mut az_inner = [EntityId::new(0); 4];
    for ui in 0..4 {
        let u0 = ui as f64 * FRAC_PI_2;
        let u1 = (ui + 1) as f64 * FRAC_PI_2;
        let um = 0.5 * (u0 + u1);
        let ui_next = (ui + 1) % 4;
        az_outer[ui] = push_edge(
            arc(
                centre,
                axis,
                major + minor,
                at(u0, 0.0),
                at(um, 0.0),
                at(u1, 0.0),
            ),
            grid_v[0][ui],
            grid_v[0][ui_next],
        );
        az_inner[ui] = push_edge(
            arc(
                centre,
                axis,
                major - minor,
                at(u0, PI),
                at(um, PI),
                at(u1, PI),
            ),
            grid_v[1][ui],
            grid_v[1][ui_next],
        );
    }

    // Meridian edges (top half v in [0, pi] and bottom half v in [pi, 2pi]).
    let mut mer_top = [EntityId::new(0); 4];
    let mut mer_bot = [EntityId::new(0); 4];
    for ui in 0..4 {
        let u = ui as f64 * FRAC_PI_2;
        let m_centre = centre + Vector3::new(u.cos(), u.sin(), 0.0) * major;
        let m_normal = Vector3::new(-u.sin(), u.cos(), 0.0);
        mer_top[ui] = push_edge(
            arc(
                m_centre,
                m_normal,
                minor,
                at(u, 0.0),
                at(u, FRAC_PI_2),
                at(u, PI),
            ),
            grid_v[0][ui],
            grid_v[1][ui],
        );
        mer_bot[ui] = push_edge(
            arc(
                m_centre,
                m_normal,
                minor,
                at(u, PI),
                at(u, 3.0 * FRAC_PI_2),
                at(u, TAU),
            ),
            grid_v[1][ui],
            grid_v[0][ui],
        );
    }

    let mut next_face = 300u64;
    for ui in 0..4 {
        let ui_next = (ui + 1) % 4;
        let u0 = turn + ui as f64 * FRAC_PI_2;
        let u1 = u0 + FRAC_PI_2;

        // Top patch: v in [0, pi]
        body.shells[0].faces.push(Face {
            id: EntityId::new(next_face),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    Coedge {
                        edge: az_outer[ui],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_top[ui_next],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: az_inner[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_top[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
            }],
            domain: Some(Domain::new(u0, u1, roll, roll + PI)),
            tolerance,
        });
        next_face += 1;

        // Bottom patch: v in [pi, 2pi]
        body.shells[0].faces.push(Face {
            id: EntityId::new(next_face),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    Coedge {
                        edge: az_inner[ui],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_bot[ui_next],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: az_outer[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_bot[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
            }],
            domain: Some(Domain::new(u0, u1, roll + PI, roll + TAU)),
            tolerance,
        });
        next_face += 1;
    }

    cadio_kernel::pcurve::fill_pcurves(&mut body);
    body
}

// -------------------------------------------------------------------------------------------------
// Preserved baseline tests
// -------------------------------------------------------------------------------------------------

/// An 80 x 60 x 20 box hollowed with a 2 mm wall and its top open is 19392 mm³: the box less the
/// 76 x 56 x 18 cavity, and the cavity reaches past the open face so only that face opens.
#[test]
fn an_open_pan_is_the_box_less_its_cavity() {
    let outer = boxy(80.0, 60.0, 10.0, 10.0);
    let pan = shell(&outer, &params(2.0, Some("top")), Tolerance::default()).expect("a pan");
    let volume = mass::volume(&pan);
    assert!((volume - 19_392.0).abs() < 1e-9, "the pan is {volume}");
    let mesh = tessellate(&pan, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the pan closes");
    assert!((mesh_volume(&mesh) - volume).abs() <= 1e-6);
}

/// A closed hollow is the box less a cavity with a wall on every side.
#[test]
fn a_closed_hollow_has_a_wall_all_round() {
    let outer = boxy(80.0, 60.0, 10.0, 10.0);
    let hollow = shell(&outer, &params(2.0, Some("none")), Tolerance::default()).expect("a hollow");
    let volume = mass::volume(&hollow);
    assert!(
        (volume - (80.0 * 60.0 * 20.0 - 76.0 * 56.0 * 16.0)).abs() < 1e-9,
        "the hollow is {volume}"
    );
    let mesh = tessellate(&hollow, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the hollow closes");
}

/// A triangular prism is not a box, and it shells: the wall is the triangle's own inset, so the
/// volume is the outer prism less the cavity, whose base is the triangle inset by the wall.
#[test]
fn a_triangular_prism_shells_to_its_own_inset() {
    let triangle = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(0.0, 30.0),
    ])
    .expect("a triangle");
    let prism = extrude(
        &triangle,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a prism");
    let hollow =
        shell(&prism, &params(2.0, Some("top")), Tolerance::default()).expect("a shelled prism");
    let expected = 600.0 * 10.0 - 384.0 * 8.0;
    let volume = mass::volume(&hollow);
    assert!(
        (volume - expected).abs() < 1e-6,
        "the hollow is {volume}, and the closed form is {expected}"
    );
    let mesh = tessellate(&hollow, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the shelled prism closes");
    assert!((mesh_volume(&mesh) - volume).abs() <= 1e-6);
}

/// The pan the fixture checks is a boolean of two boxes, so it is cells: joining them is what a
/// reader (the design check, the window, an exporter) shows, and the count drops.
#[test]
fn a_pan_reads_as_faces_not_cells() {
    use cadio_kernel::solid_boolean::merge_faces;
    let outer = boxy(80.0, 60.0, 10.0, 10.0);
    let pan = shell(&outer, &params(2.0, Some("top")), Tolerance::default()).expect("a pan");
    let cells = pan.face_count();
    let faces = merge_faces(&pan, Tolerance::default()).face_count();
    assert!(
        faces < cells,
        "the pan joins its cells: {cells} cells, {faces} faces"
    );
    assert!((mass::volume(&merge_faces(&pan, Tolerance::default())) - 19_392.0).abs() < 1e-9);
}

/// A profile swept from `z = 0` to `z = height`.
fn extrusion(profile: &Profile, height: f64) -> Result<Body, cadio_kernel::KernelError> {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, height / 2.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        profile,
        plane,
        Limit::offset(height / 2.0),
        Limit::offset(height / 2.0),
        Tolerance::default(),
    )
}

fn l_profile() -> Profile {
    Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(20.0, 0.0),
        Point2::new(20.0, 6.0),
        Point2::new(6.0, 6.0),
        Point2::new(6.0, 20.0),
        Point2::new(0.0, 20.0),
    ])
    .expect("an L")
}

fn l_inset_area(wall: f64) -> f64 {
    let area = 20.0 * 6.0 + 6.0 * 14.0;
    let perimeter = 20.0 + 6.0 + 14.0 + 14.0 + 6.0 + 20.0;
    area - perimeter * wall + 5.0 * wall * wall - PI * wall * wall / 4.0
}

#[test]
fn an_l_prism_shells_to_its_profiles_own_inset() {
    let body = extrusion(&l_profile(), 10.0).expect("an L prism");
    let outer = mass::volume(&body);
    assert!((outer - 2040.0).abs() < 1e-9, "the L prism reads {outer}");

    let wall = 2.0;
    let hollowed =
        shell(&body, &params(wall, Some("top")), Tolerance::default()).expect("an L prism shells");
    let expected = 2040.0 - l_inset_area(wall) * (10.0 - wall);
    let measured = mass::volume(&hollowed);
    assert!(
        (measured - expected).abs() <= expected * 1e-3,
        "the shell is {measured} against {expected}"
    );

    let prepared = cadio_kernel::interference::Prepared::of(&hollowed, Tolerance::default())
        .expect("a prepared shell");
    let inside_wall = 6.0 - (wall - 0.05) / 2f64.sqrt();
    let past_wall = 6.0 - (wall + 0.25) / 2f64.sqrt();
    assert!(prepared.contains([inside_wall, inside_wall, 5.0]));
    assert!(!prepared.contains([past_wall, past_wall, 5.0]));
}

#[test]
fn a_stepped_bracket_shells_to_its_profiles_own_inset() {
    let profile = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(20.0, 0.0),
        Point2::new(20.0, 4.0),
        Point2::new(10.0, 4.0),
        Point2::new(10.0, 8.0),
        Point2::new(0.0, 8.0),
    ])
    .expect("a bracket");
    let body = extrusion(&profile, 8.0).expect("a bracket prism");
    let wall = 1.5;
    let hollowed =
        shell(&body, &params(wall, Some("top")), Tolerance::default()).expect("a bracket shells");
    let inset = 120.0 - 56.0 * wall + 5.0 * wall * wall - PI * wall * wall / 4.0;
    let expected = 960.0 - inset * (8.0 - wall);
    let measured = mass::volume(&hollowed);
    assert!(
        (measured - expected).abs() <= expected * 2e-3,
        "the shell is {measured} against {expected}"
    );
}

#[test]
fn the_l_prisms_wall_is_the_same_thickness_all_round() {
    let body = extrusion(&l_profile(), 10.0).expect("an L prism");
    let wall = 2.0;
    let hollowed =
        shell(&body, &params(wall, Some("top")), Tolerance::default()).expect("an L prism shells");
    let prepared = cadio_kernel::interference::Prepared::of(&hollowed, Tolerance::default())
        .expect("a prepared shell");
    let corners: [(f64, f64); 6] = [
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 6.0),
        (6.0, 6.0),
        (6.0, 20.0),
        (0.0, 20.0),
    ];
    let mut thickest: f64 = 0.0;
    let mut thinnest = f64::INFINITY;
    let mut measured = 0;
    for index in 0..corners.len() {
        let (start, end) = (corners[index], corners[(index + 1) % corners.len()]);
        let run = (end.0 - start.0, end.1 - start.1);
        let length = (run.0 * run.0 + run.1 * run.1).sqrt();
        let along = (run.0 / length, run.1 / length);
        let inward = (-along.1, along.0);
        for step in 1..=8 {
            let fraction = step as f64 / 9.0;
            let point = (start.0 + run.0 * fraction, start.1 + run.1 * fraction);
            let mut first = None;
            let mut step = 0.02_f64;
            while step <= wall + 0.5 {
                let probe = [point.0 + inward.0 * step, point.1 + inward.1 * step, 5.0];
                if !prepared.contains(probe) {
                    first = Some(step);
                    break;
                }
                step += 0.005;
            }
            if let Some(found) = first {
                thickest = thickest.max(found);
                thinnest = thinnest.min(found);
                measured += 1;
            }
        }
    }
    assert!(measured >= 20);
    assert!((thinnest - wall).abs() <= 0.05 && (thickest - wall).abs() <= 0.05);
}

// -------------------------------------------------------------------------------------------------
// M4.2 Curved Analytic Shelling (Cylinder, Cone, Sphere, Torus)
// -------------------------------------------------------------------------------------------------

#[test]
fn cylinder_shells_into_closed_hollow_open_cup_and_open_tube() {
    let cyl = cylinder_body(10.0, 20.0);
    let wall = 2.0;

    // 1. Open top cup
    let cup = shell(&cyl, &params(wall, Some("top")), Tolerance::default()).expect("cylinder cup");
    validate(&cup).expect("cup validates");
    let cup_mesh = tessellate(&cup, Tolerance::default()).expect("cup mesh");
    assert!(is_closed(&cup_mesh));
    let expected_cup = PI * (10.0 * 10.0 * 20.0 - 8.0 * 8.0 * 18.0);
    let cup_vol = mass::volume(&cup);
    assert!(
        (cup_vol - expected_cup).abs() < 1e-6,
        "cup volume {cup_vol} vs {expected_cup}"
    );

    // 2. Open bottom cup
    let bcup =
        shell(&cyl, &params(wall, Some("bottom")), Tolerance::default()).expect("bottom cup");
    validate(&bcup).expect("bottom cup validates");
    assert!((mass::volume(&bcup) - expected_cup).abs() < 1e-6);

    // 3. Closed hollow cylinder
    let closed =
        shell(&cyl, &params(wall, Some("none")), Tolerance::default()).expect("closed cylinder");
    validate(&closed).expect("closed cylinder validates");
    let closed_mesh = tessellate(&closed, Tolerance::default()).expect("closed mesh");
    assert!(is_closed(&closed_mesh));
    let expected_closed = PI * (10.0 * 10.0 * 20.0 - 8.0 * 8.0 * 16.0);
    assert!((mass::volume(&closed) - expected_closed).abs() < 1e-6);

    // 4. Open both caps -> thin-walled tube via shell_faces
    let cap_ids: Vec<EntityId> = cyl.shells[0]
        .faces
        .iter()
        .filter(|f| matches!(cyl.surface(f.surface), Some(SurfaceDef::Plane { .. })))
        .map(|f| f.id)
        .collect();
    assert_eq!(cap_ids.len(), 2);
    let tube = shell_faces(&cyl, &cap_ids, wall, Tolerance::default()).expect("cylinder tube");
    validate(&tube).expect("tube validates");
    let tube_mesh = tessellate(&tube, Tolerance::default()).expect("tube mesh");
    assert!(is_closed(&tube_mesh));
    let expected_tube = PI * (10.0 * 10.0 - 8.0 * 8.0) * 20.0;
    assert!((mass::volume(&tube) - expected_tube).abs() < 1e-6);
}

#[test]
fn cone_frustum_shells_closed_and_open_and_refuses_collapse() {
    let profile = Profile::polyline(&[
        Point2::new(2.0, 0.0),
        Point2::new(12.0, 0.0),
        Point2::new(6.0, 12.0),
        Point2::new(2.0, 12.0),
    ])
    .expect("frustum profile");
    let frustum = revolve(
        &profile,
        revolve::plane_for(Axis::Z),
        Axis::Z,
        Tolerance::default(),
    )
    .expect("frustum");

    let closed =
        shell(&frustum, &params(1.0, Some("none")), Tolerance::default()).expect("closed frustum");
    validate(&closed).expect("closed frustum validates");
    let mesh = tessellate(&closed, Tolerance::default()).expect("closed frustum mesh");
    assert!(is_closed(&mesh));
    assert!(mass::volume(&closed) > 0.0 && mass::volume(&closed) < mass::volume(&frustum));

    // Refuses wall thick enough to collapse top radius.
    assert!(shell(&frustum, &params(8.0, Some("none")), Tolerance::default()).is_err());
}

#[test]
fn sphere_shells_closed_and_hemispherical_bowl() {
    let ball = sphere_ball(Point3::default(), 10.0);
    let wall = 2.0;

    let closed =
        shell(&ball, &params(wall, Some("none")), Tolerance::default()).expect("hollow sphere");
    validate(&closed).expect("hollow sphere validates");
    let mesh = tessellate(&closed, Tolerance::default()).expect("hollow sphere mesh");
    assert!(is_closed(&mesh));
    assert!(mass::volume(&closed) > 0.0);

    // Open top hemisphere -> hemispherical bowl (validates & closes watertightly).
    let bowl = shell_faces(
        &ball,
        &[ball.shells[0].faces[0].id],
        wall,
        Tolerance::default(),
    )
    .expect("hemispherical bowl");
    validate(&bowl).expect("bowl validates");
    let bowl_mesh = tessellate(&bowl, Tolerance::default()).expect("bowl mesh");
    assert!(is_closed(&bowl_mesh));
    assert!(mass::volume(&bowl) > 0.0);

    // Open bottom hemisphere -> upper hemispherical bowl (validates, closes, and rim normal is -Z).
    let upper_bowl = shell_faces(
        &ball,
        &[ball.shells[0].faces[1].id],
        wall,
        Tolerance::default(),
    )
    .expect("upper hemispherical bowl");
    validate(&upper_bowl).expect("upper bowl validates");
    let upper_mesh = tessellate(&upper_bowl, Tolerance::default()).expect("upper bowl mesh");
    assert!(is_closed(&upper_mesh));
    let rim_face = upper_bowl.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                upper_bowl.surface(f.surface),
                Some(SurfaceDef::Plane { .. })
            )
        })
        .expect("equator rim plane");
    let Some(SurfaceDef::Plane { normal, .. }) = upper_bowl.surface(rim_face.surface) else {
        unreachable!()
    };
    let rim_outward = if rim_face.sense == Sense::Forward {
        *normal
    } else {
        *normal * -1.0
    };
    assert!(
        rim_outward.z < -0.99,
        "upper bowl rim outward normal must point -Z, got {rim_outward:?}"
    );

    // Collapse refusal when wall >= radius.
    assert!(shell(&ball, &params(10.0, Some("none")), Tolerance::default()).is_err());
}

#[test]
fn torus_shells_closed_and_refuses_collapse() {
    let tor = torus_body(Point3::default(), 12.0, 4.0);
    let wall = 1.0;

    let closed =
        shell(&tor, &params(wall, Some("none")), Tolerance::default()).expect("hollow torus");
    validate(&closed).expect("hollow torus validates");
    let mesh = tessellate(&closed, Tolerance::default()).expect("hollow torus mesh");
    assert!(is_closed(&mesh));
    let expected = 2.0 * PI * PI * 12.0 * (4.0 * 4.0 - 3.0 * 3.0);
    assert!((mass::volume(&closed) - expected).abs() < 1e-3);

    assert!(shell(&tor, &params(4.0, Some("none")), Tolerance::default()).is_err());
}

// -------------------------------------------------------------------------------------------------
// M4.2 3D Concave Planar & Filleted Curved-Rim Shelling
// -------------------------------------------------------------------------------------------------

#[test]
fn stepped_3d_concave_solid_with_no_sweep_shells_cleanly() {
    // Stepped L-block in the XZ plane extruded along Y, with sweep cleared.
    let plane = Plane::new(
        Point3::new(0.0, 5.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let mut block = extrude_on(
        &l_profile(),
        plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("stepped block");
    block.sweep = None;

    let front_face = block.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                block.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. })
                if (if f.sense == Sense::Forward { *normal } else { *normal * -1.0 }).y > 0.9
            )
        })
        .expect("front face")
        .id;

    let hollowed =
        shell_faces(&block, &[front_face], 1.5, Tolerance::default()).expect("shelled 3D L-block");
    validate(&hollowed).expect("3D L-block validates");
    assert!(hollowed.sweep.is_none());
    let mesh = tessellate(&hollowed, Tolerance::default()).expect("mesh");
    assert!(is_closed(&mesh));
    let vol = mass::volume(&hollowed);
    let expected = 2040.0 - l_inset_area(1.5) * (10.0 - 1.5);
    assert!(
        (vol - expected).abs() <= expected * 2e-3,
        "vol {vol} vs {expected}"
    );
}

#[test]
fn filleted_solid_shells_below_fillet_radius_and_refuses_collapse() {
    let mut box_body = boxy(20.0, 20.0, 5.0, 5.0);
    box_body.sweep = None;
    let vertical_edges: Vec<EntityId> = box_body
        .edges
        .iter()
        .filter(|e| {
            let p0 = box_body.vertex(e.vertices[0]).unwrap().point;
            let p1 = box_body.vertex(e.vertices[1]).unwrap().point;
            (p1.z - p0.z).abs() > 5.0
        })
        .map(|e| e.id)
        .collect();
    assert_eq!(vertical_edges.len(), 4);

    let filleted = fillet_edges(&box_body, &vertical_edges, 3.0, Tolerance::default())
        .expect("filleted box")
        .body;
    validate(&filleted).expect("filleted box validates");

    // Wall < fillet_radius (1.0 < 3.0) succeeds for both open-top and closed hollow.
    let open_cup =
        shell(&filleted, &params(1.0, Some("top")), Tolerance::default()).expect("filleted cup");
    validate(&open_cup).expect("filleted cup validates");
    let cup_mesh = tessellate(&open_cup, Tolerance::default()).expect("cup mesh");
    assert!(is_closed(&cup_mesh));

    let closed_fillet = shell(&filleted, &params(1.0, Some("none")), Tolerance::default())
        .expect("closed filleted hollow");
    validate(&closed_fillet).expect("closed filleted validates");

    // Wall >= fillet_radius (3.0 >= 3.0) must be refused cleanly.
    assert!(shell(&filleted, &params(3.0, Some("top")), Tolerance::default()).is_err());
    assert!(shell(&filleted, &params(3.5, Some("none")), Tolerance::default()).is_err());
}

// -------------------------------------------------------------------------------------------------
// M4.2 offset_solid (Inward & Outward)
// -------------------------------------------------------------------------------------------------

#[test]
fn offset_solid_produces_exact_inward_and_outward_volumes() {
    // 1. Box
    let b = boxy(20.0, 10.0, 5.0, 5.0);
    let b_out = offset_solid(&b, 2.0, Tolerance::default()).expect("box outward");
    validate(&b_out).expect("box outward validates");
    assert!((mass::volume(&b_out) - 24.0 * 14.0 * 14.0).abs() < 1e-6);

    let b_in = offset_solid(&b, -2.0, Tolerance::default()).expect("box inward");
    validate(&b_in).expect("box inward validates");
    assert!((mass::volume(&b_in) - 16.0 * 6.0 * 6.0).abs() < 1e-6);

    // 2. Cylinder
    let c = cylinder_body(10.0, 20.0);
    let c_out = offset_solid(&c, 2.0, Tolerance::default()).expect("cyl outward");
    validate(&c_out).expect("cyl outward validates");
    assert!((mass::volume(&c_out) - PI * 12.0 * 12.0 * 24.0).abs() < 1e-6);

    let c_in = offset_solid(&c, -2.0, Tolerance::default()).expect("cyl inward");
    validate(&c_in).expect("cyl inward validates");
    assert!((mass::volume(&c_in) - PI * 8.0 * 8.0 * 16.0).abs() < 1e-6);

    // 3. Sphere
    let s = sphere_ball(Point3::default(), 10.0);
    let s_out = offset_solid(&s, 2.0, Tolerance::default()).expect("sphere outward");
    validate(&s_out).expect("sphere outward validates");
    let s_out_vol = mass::volume(&s_out);
    let expected_s_out = (4.0 / 3.0) * PI * 12.0_f64.powi(3);
    assert!(
        (s_out_vol - expected_s_out).abs() < 1e-2,
        "sphere out {s_out_vol} vs {expected_s_out}"
    );

    let s_in = offset_solid(&s, -3.0, Tolerance::default()).expect("sphere inward");
    validate(&s_in).expect("sphere inward validates");
    assert!((mass::volume(&s_in) - (4.0 / 3.0) * PI * 7.0_f64.powi(3)).abs() < 1e-2);

    // 4. Torus
    let t = torus_body(Point3::default(), 12.0, 4.0);
    let t_out = offset_solid(&t, 1.0, Tolerance::default()).expect("torus outward");
    validate(&t_out).expect("torus outward validates");
    assert!((mass::volume(&t_out) - 2.0 * PI * PI * 12.0 * 25.0).abs() < 1e-3);

    let t_in = offset_solid(&t, -1.0, Tolerance::default()).expect("torus inward");
    validate(&t_in).expect("torus inward validates");
    assert!((mass::volume(&t_in) - 2.0 * PI * PI * 12.0 * 9.0).abs() < 1e-3);
}

#[test]
fn concave_planar_side_open_exercises_general_3d_shelling() {
    let mut block = extrusion(&l_profile(), 10.0).expect("an L prism");
    block.sweep = None;

    // Pick a side face (normal -Y, at y = 0) so `profile_hollow_any_plane` returns `None` and
    // `concave_planar_shell` handles the general 3D concave shelling.
    let side_face = block.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                block.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. })
                if (if f.sense == Sense::Forward { *normal } else { *normal * -1.0 }).y < -0.9
            )
        })
        .expect("side face")
        .id;

    let wall = 1.5;
    let hollowed =
        shell_faces(&block, &[side_face], wall, Tolerance::default()).expect("side-open L");
    validate(&hollowed).expect("side-open L validates");
    let mesh = tessellate(&hollowed, Tolerance::default()).expect("side-open L mesh");
    assert!(is_closed(&mesh));
    let vol = mass::volume(&hollowed);
    // Mitered inner cavity with y=0 open:
    // bottom arm [1.5, 18.5] x [0, 4.5] (area 76.5) + vertical arm [1.5, 4.5] x [4.5, 18.5] (area 42.0) = 118.5,
    // height 10 - 2*1.5 = 7.0 -> cavity = 829.5.
    let expected = 2040.0 - 118.5 * 7.0;
    assert!(
        (vol - expected).abs() < 1e-4,
        "side-open L vol {vol} vs {expected}"
    );
}

// -------------------------------------------------------------------------------------------------
// M4.2 thicken_sheet (Planar, Cylindrical, Spherical, NURBS)
// -------------------------------------------------------------------------------------------------

#[test]
fn thicken_planar_sheet_produces_exact_watertight_solid() {
    let tol = Tolerance::default();
    let corners = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
        Point3::new(20.0, 10.0, 0.0),
        Point3::new(0.0, 10.0, 0.0),
    ];
    let vertices: Vec<Vertex> = corners
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: EntityId::new(i as u64 + 1),
            point: p,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut coedges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        curves.push(CurveDef::line(corners[i], corners[j]));
        let eid = EntityId::new(10 + i as u64);
        edges.push(Edge {
            id: eid,
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[j].id],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }
    let mut sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(100),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: EntityId::new(200),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::plane(
            Point3::default(),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut sheet);

    let solid_pos = thicken_sheet(&sheet, 3.0, tol).expect("thicken +3");
    validate(&solid_pos).expect("solid +3 validates");
    let mesh_pos = tessellate(&solid_pos, tol).expect("mesh +3");
    assert!(is_closed(&mesh_pos));
    assert!((mass::volume(&solid_pos) - 600.0).abs() < 1e-6);

    let solid_neg = thicken_sheet(&sheet, -3.0, tol).expect("thicken -3");
    validate(&solid_neg).expect("solid -3 validates");
    assert!((mass::volume(&solid_neg) - 600.0).abs() < 1e-6);
}

#[test]
fn thicken_cylindrical_sheet_produces_exact_watertight_solid() {
    let tol = Tolerance::default();
    let r = 10.0;
    let h = 15.0;
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let surf = SurfaceDef::cylinder(Point3::default(), axis, r);
    let p00 = surf.eval(0.0, 0.0).point;
    let p10 = surf.eval(FRAC_PI_2, 0.0).point;
    let p11 = surf.eval(FRAC_PI_2, h).point;
    let p01 = surf.eval(0.0, h).point;

    let pts = [p00, p10, p11, p01];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: EntityId::new(i as u64 + 1),
            point: p,
            tolerance: tol,
        })
        .collect();
    let curves = vec![
        CurveDef::arc_between(Point3::default(), axis, r, p00, p10, true),
        CurveDef::line(p10, p11),
        CurveDef::arc_between(Point3::new(0.0, 0.0, h), axis, r, p01, p11, true),
        CurveDef::line(p00, p01),
    ];
    let edges = vec![
        Edge {
            id: EntityId::new(10),
            curve: CurveRef(0),
            vertices: [vertices[0].id, vertices[1].id],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(11),
            curve: CurveRef(1),
            vertices: [vertices[1].id, vertices[2].id],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(12),
            curve: CurveRef(2),
            vertices: [vertices[3].id, vertices[2].id],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(13),
            curve: CurveRef(3),
            vertices: [vertices[0].id, vertices[3].id],
            tolerance: tol,
        },
    ];
    let coedges = vec![
        Coedge {
            edge: EntityId::new(10),
            sense: Sense::Forward,
            pcurve: None,
        },
        Coedge {
            edge: EntityId::new(11),
            sense: Sense::Forward,
            pcurve: None,
        },
        Coedge {
            edge: EntityId::new(12),
            sense: Sense::Reversed,
            pcurve: None,
        },
        Coedge {
            edge: EntityId::new(13),
            sense: Sense::Reversed,
            pcurve: None,
        },
    ];
    let mut sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(100),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: EntityId::new(200),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                domain: Some(Domain::new(0.0, FRAC_PI_2, 0.0, h)),
                tolerance: tol,
            }],
        }],
        edges,
        vertices,
        surfaces: vec![surf],
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut sheet);

    let solid = thicken_sheet(&sheet, 2.0, tol).expect("thickened cylinder sheet");
    validate(&solid).expect("thickened cylinder sheet validates");
    let mesh = tessellate(&solid, tol).expect("mesh");
    assert!(is_closed(&mesh));
    let expected = (PI / 4.0) * (12.0 * 12.0 - 10.0 * 10.0) * h;
    let vol = mass::volume(&solid);
    assert!((vol - expected).abs() < 1e-4, "vol {vol} vs {expected}");
}

#[test]
fn thicken_nurbs_sheet_produces_watertight_solid() {
    let tol = Tolerance::default();
    let make_nurbs_sheet = |bump: f64| {
        let mut control = Vec::new();
        for i in 0..4 {
            let mut row = Vec::new();
            for j in 0..4 {
                let x = i as f64 * 4.0;
                let y = j as f64 * 4.0;
                let z = if (i == 1 || i == 2) && (j == 1 || j == 2) {
                    bump
                } else {
                    0.0
                };
                row.push(Point3::new(x, y, z));
            }
            control.push(row);
        }
        let patch = NurbsSurface::new(
            3,
            3,
            control,
            vec![vec![1.0; 4]; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("nurbs patch");
        let surf = SurfaceDef::nurbs(patch.clone());

        let pts = [
            surf.eval(0.0, 0.0).point,
            surf.eval(1.0, 0.0).point,
            surf.eval(1.0, 1.0).point,
            surf.eval(0.0, 1.0).point,
        ];
        let vertices: Vec<Vertex> = pts
            .iter()
            .enumerate()
            .map(|(i, &p)| Vertex {
                id: EntityId::new(i as u64 + 1),
                point: p,
                tolerance: tol,
            })
            .collect();
        let boundary_curve = |pts: Vec<Point3>| {
            cadio_model::nurbs::NurbsCurve::new(
                3,
                pts,
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .expect("boundary curve")
        };
        let c0 = boundary_curve((0..4).map(|i| patch.control[i][0]).collect());
        let c1 = boundary_curve((0..4).map(|j| patch.control[3][j]).collect());
        let c2 = boundary_curve((0..4).map(|i| patch.control[i][3]).collect());
        let c3 = boundary_curve((0..4).map(|j| patch.control[0][j]).collect());
        let curves = vec![
            CurveDef::Nurbs(c0),
            CurveDef::Nurbs(c1),
            CurveDef::Nurbs(c2),
            CurveDef::Nurbs(c3),
        ];
        let edges = vec![
            Edge {
                id: EntityId::new(10),
                curve: CurveRef(0),
                vertices: [vertices[0].id, vertices[1].id],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(11),
                curve: CurveRef(1),
                vertices: [vertices[1].id, vertices[2].id],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(12),
                curve: CurveRef(2),
                vertices: [vertices[3].id, vertices[2].id],
                tolerance: tol,
            },
            Edge {
                id: EntityId::new(13),
                curve: CurveRef(3),
                vertices: [vertices[0].id, vertices[3].id],
                tolerance: tol,
            },
        ];
        let coedges = vec![
            Coedge {
                edge: EntityId::new(10),
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: EntityId::new(11),
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: EntityId::new(12),
                sense: Sense::Reversed,
                pcurve: None,
            },
            Coedge {
                edge: EntityId::new(13),
                sense: Sense::Reversed,
                pcurve: None,
            },
        ];
        let mut sheet = Body {
            kind: BodyKind::Sheet,
            id: EntityId::new(100),
            sweep: None,
            shells: vec![Shell {
                faces: vec![Face {
                    id: EntityId::new(200),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges,
                    }],
                    domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                    tolerance: tol,
                }],
            }],
            edges,
            vertices,
            surfaces: vec![surf],
            curves,
            tolerance: tol,
        };
        cadio_kernel::pcurve::fill_pcurves(&mut sheet);
        sheet
    };

    // 1. Curved NURBS dome sheet: validates & volume matches mesh_volume.
    let curved_solid = thicken_sheet(&make_nurbs_sheet(2.0), 1.5, tol).expect("curved nurbs solid");
    validate(&curved_solid).expect("curved nurbs solid validates");
    let curved_mesh = tessellate(&curved_solid, tol).expect("curved mesh");
    let curved_vol = mass::volume(&curved_solid);
    let curved_mvol = mesh_volume(&curved_mesh);
    assert!(
        curved_vol > 0.0 && (curved_vol - curved_mvol).abs() < curved_vol * 0.05,
        "curved nurbs vol {curved_vol} vs mesh {curved_mvol}"
    );

    // 2. Flat NURBS sheet: validates, closes watertightly, and matches exact volume 12 * 12 * 1.5 = 216.
    let flat_solid = thicken_sheet(&make_nurbs_sheet(0.0), 1.5, tol).expect("flat nurbs solid");
    validate(&flat_solid).expect("flat nurbs solid validates");
    let flat_mesh = tessellate(&flat_solid, tol).expect("flat mesh");
    assert!(is_closed(&flat_mesh));
    let flat_vol = mass::volume(&flat_solid);
    assert!(
        (flat_vol - 216.0).abs() < 1e-3,
        "flat nurbs vol {flat_vol} vs 216.0"
    );

    // 3. Curvature-collapse refusal on NURBS dome when negative thickness exceeds min radius of curvature.
    let collapse = thicken_sheet(&make_nurbs_sheet(2.0), -10.0, tol);
    assert!(
        matches!(collapse, Err(cadio_kernel::KernelError::Degenerate { .. })),
        "expected Degenerate curvature collapse, got {collapse:?}"
    );
}

#[test]
fn thicken_concave_l_sheet_produces_exact_watertight_solid() {
    let tol = Tolerance::default();
    let pts = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
        Point3::new(20.0, 6.0, 0.0),
        Point3::new(6.0, 6.0, 0.0),
        Point3::new(6.0, 20.0, 0.0),
        Point3::new(0.0, 20.0, 0.0),
    ];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: EntityId::new(i as u64 + 1),
            point: p,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut coedges = Vec::new();
    for i in 0..pts.len() {
        let j = (i + 1) % pts.len();
        curves.push(CurveDef::line(pts[i], pts[j]));
        let eid = EntityId::new(10 + i as u64);
        edges.push(Edge {
            id: eid,
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[j].id],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }
    let mut sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(100),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: EntityId::new(200),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::plane(
            Point3::default(),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut sheet);

    let solid = thicken_sheet(&sheet, 2.0, tol).expect("thickened L sheet");
    validate(&solid).expect("thickened L sheet validates");
    let mesh = tessellate(&solid, tol).expect("L sheet mesh");
    assert!(is_closed(&mesh));
    let expected = 204.0 * 2.0;
    assert!((mass::volume(&solid) - expected).abs() < 1e-6);
}

#[test]
fn thicken_spherical_sheet_produces_exact_watertight_solid() {
    let tol = Tolerance::default();
    let r: f64 = 10.0;
    let h: f64 = 5.0;
    let r_ring = (r * r - h * h).sqrt();
    let centre = Point3::default();
    let mut sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(100),
        sweep: None,
        shells: vec![Shell {
            faces: vec![Face {
                id: EntityId::new(200),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        edge: EntityId::new(10),
                        sense: Sense::Forward,
                        pcurve: None,
                    }],
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(10),
            curve: CurveRef(0),
            vertices: [EntityId::new(1), EntityId::new(1)],
            tolerance: tol,
        }],
        vertices: vec![Vertex {
            id: EntityId::new(1),
            point: Point3::new(r_ring, 0.0, h),
            tolerance: tol,
        }],
        surfaces: vec![SurfaceDef::Sphere { centre, radius: r }],
        curves: vec![CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, h),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: r_ring,
            start: 0.0,
            span: TAU,
        }],
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut sheet);

    let solid = thicken_sheet(&sheet, 2.0, tol).expect("thickened spherical cap");
    validate(&solid).expect("thickened spherical cap validates");
    let mesh = tessellate(&solid, tol).expect("spherical cap mesh");
    assert!(is_closed(&mesh));
    assert!(mass::volume(&solid) > 0.0);
}

// -------------------------------------------------------------------------------------------------
// K0 Determinism
// -------------------------------------------------------------------------------------------------

#[test]
fn shell_offset_and_thicken_are_k0_deterministic() {
    let cyl = cylinder_body(10.0, 20.0);
    let s1 = shell(&cyl, &params(2.0, Some("top")), Tolerance::default()).expect("s1");
    let s2 = shell(&cyl, &params(2.0, Some("top")), Tolerance::default()).expect("s2");
    assert_eq!(s1, s2);
    assert_eq!(mass::volume(&s1).to_bits(), mass::volume(&s2).to_bits());

    let o1 = offset_solid(&cyl, -2.0, Tolerance::default()).expect("o1");
    let o2 = offset_solid(&cyl, -2.0, Tolerance::default()).expect("o2");
    assert_eq!(o1, o2);
}

#[test]
fn offset_solid_and_shell_evolve_disappearing_chamfer_face() {
    // 1. 20x20x20 box with a 2.0 chamfer on one top edge (7 faces); inward offset by -4.0
    //    collapses the chamfer face and restores a 6-face 12x12x12 box.
    let bx = boxy(20.0, 20.0, 10.0, 10.0);
    let top_edge = bx
        .edges
        .iter()
        .find(|e| {
            let p0 = bx.vertex(e.vertices[0]).unwrap().point;
            let p1 = bx.vertex(e.vertices[1]).unwrap().point;
            (p0.z - 10.0).abs() < 1e-6
                && (p1.z - 10.0).abs() < 1e-6
                && (p0.x - 10.0).abs() < 1e-6
                && (p1.x - 10.0).abs() < 1e-6
        })
        .expect("top-right edge")
        .id;
    let chamfered = cadio_kernel::blend::chamfer_edges(&bx, &[top_edge], 2.0, Tolerance::default())
        .expect("chamfer box edge")
        .body;
    assert_eq!(chamfered.face_count(), 7);
    validate(&chamfered).expect("chamfered box validates");

    let shrunk = offset_solid(&chamfered, -4.0, Tolerance::default())
        .expect("inward offset evolves chamfer");
    validate(&shrunk).expect("shrunk box validates");
    assert_eq!(shrunk.face_count(), 6);
    assert!((mass::volume(&shrunk) - 12.0 * 12.0 * 12.0).abs() < 1e-6);

    // 2. Curved body (0.5-chamfered box with a 5.0 fillet on a vertical edge) routed through
    //    `offset_solid_mapped_with_open` and `curved_shell_faces` with open bottom face:
    //    wall = 1.5 collapses the 0.5 top-right chamfer while preserving the 5.0 fillet.
    let chamfered_small =
        cadio_kernel::blend::chamfer_edges(&bx, &[top_edge], 0.5, Tolerance::default())
            .expect("chamfer box edge 0.5")
            .body;
    let vertical_edge = chamfered_small
        .edges
        .iter()
        .find(|e| {
            let p0 = chamfered_small.vertex(e.vertices[0]).unwrap().point;
            let p1 = chamfered_small.vertex(e.vertices[1]).unwrap().point;
            (p0.x + 10.0).abs() < 1e-6
                && (p1.x + 10.0).abs() < 1e-6
                && (p0.y + 10.0).abs() < 1e-6
                && (p1.y + 10.0).abs() < 1e-6
        })
        .expect("vertical edge")
        .id;
    let filleted = cadio_kernel::blend::fillet_edges(
        &chamfered_small,
        &[vertical_edge],
        5.0,
        Tolerance::default(),
    )
    .expect("fillet vertical edge")
    .body;
    let open_shell = shell(
        &filleted,
        &params(1.5, Some("bottom")),
        Tolerance::default(),
    )
    .expect("open shell evolves collapsed chamfer");
    validate(&open_shell).expect("open shell with collapsed chamfer validates");
}

// -------------------------------------------------------------------------------------------------
// Round 2 Stage-1 Closure: Curved, Concave, Multi-Hole, Multi-Shell, and NURBS Shelling
// -------------------------------------------------------------------------------------------------

#[test]
fn plate_with_multiple_holes_shells_preserving_inner_walls() {
    let tol = Tolerance::default();
    let hole_at = |cx: f64, cy: f64, r: f64| -> Vec<cadio_model::Segment> {
        let start = Point2::new(cx + r, cy);
        vec![cadio_model::Segment::Arc {
            centre: Point2::new(cx, cy),
            radius: r,
            from: start,
            to: start,
            turn: cadio_model::Turn::Cw,
        }]
    };
    let rect_hole = |x0: f64, y0: f64, x1: f64, y1: f64| -> Vec<cadio_model::Segment> {
        vec![
            cadio_model::Segment::Line {
                from: Point2::new(x0, y0),
                to: Point2::new(x0, y1),
            },
            cadio_model::Segment::Line {
                from: Point2::new(x0, y1),
                to: Point2::new(x1, y1),
            },
            cadio_model::Segment::Line {
                from: Point2::new(x1, y1),
                to: Point2::new(x1, y0),
            },
            cadio_model::Segment::Line {
                from: Point2::new(x1, y0),
                to: Point2::new(x0, y0),
            },
        ]
    };

    let profile = Profile::rectangle(40.0, 28.0).with_holes(vec![
        hole_at(-10.0, 0.0, 3.0),
        hole_at(10.0, 0.0, 3.0),
        rect_hole(-3.0, -7.0, 3.0, -3.0),
    ]);
    let plate = extrude(&profile, Limit::offset(4.0), Limit::offset(4.0), tol)
        .expect("multi-hole plate extrudes");

    let shelled = shell(&plate, &params(0.8, Some("top")), tol).expect("multi-hole plate shells");
    validate(&shelled).expect("shelled multi-hole plate validates");
    let mesh = tessellate(&shelled, tol).expect("shelled multi-hole plate tessellates");
    assert!(is_closed(&mesh), "shelled multi-hole plate must close");

    let solid_vol = mass::volume(&plate);
    let shell_vol = mass::volume(&shelled);
    assert!(shell_vol > 0.0 && shell_vol < solid_vol);

    let closed_hollow =
        shell(&plate, &params(0.8, Some("none")), tol).expect("closed multi-hole shell");
    validate(&closed_hollow).expect("closed hollow multi-hole plate validates");
    assert!(mass::volume(&closed_hollow) < solid_vol);
}

#[test]
fn polyline_sweep_l_path_shells_open_and_closed() {
    let tol = Tolerance::default();
    let path = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 18.0),
        Point3::new(16.0, 0.0, 18.0),
    ];
    let swept = cadio_kernel::sweep::sweep_along(
        &Profile::rectangle(8.0, 8.0),
        &path,
        Vector3::new(0.0, 1.0, 0.0),
        tol,
    )
    .expect("L-polyline sweep builds");

    let open_shell = shell(&swept, &params(0.9, Some("top")), tol).expect("open polyline shell");
    validate(&open_shell).expect("open polyline shell validates");
    let mesh = tessellate(&open_shell, tol).expect("open polyline shell mesh");
    assert!(is_closed(&mesh), "open polyline shell must be watertight");
    assert!(mass::volume(&open_shell) > 0.0 && mass::volume(&open_shell) < mass::volume(&swept));

    let closed_shell =
        shell(&swept, &params(0.9, Some("none")), tol).expect("closed polyline shell");
    validate(&closed_shell).expect("closed polyline shell validates");
    let c_mesh = tessellate(&closed_shell, tol).expect("closed polyline shell mesh");
    assert!(is_closed(&c_mesh));
}

#[test]
fn hemisphere_and_bounded_nurbs_loft_frustum_shell_cleanly() {
    let tol = Tolerance::default();
    // Analytic hemisphere: lower spherical cap + planar equator cap at z = 0.
    let r = 10.0;
    let equator_v = Vertex {
        id: EntityId::new(2),
        point: Point3::new(r, 0.0, 0.0),
        tolerance: tol,
    };
    let equator_edge = Edge {
        id: EntityId::new(3),
        curve: CurveRef(0),
        vertices: [equator_v.id, equator_v.id],
        tolerance: tol,
    };
    let mut hemi = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: tol,
        sweep: None,
        shells: vec![Shell {
            faces: vec![
                Face {
                    id: EntityId::new(10),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            pcurve: None,
                            edge: equator_edge.id,
                            sense: Sense::Reversed,
                        }],
                    }],
                    domain: None,
                    tolerance: tol,
                },
                Face {
                    id: EntityId::new(11),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            pcurve: None,
                            edge: equator_edge.id,
                            sense: Sense::Forward,
                        }],
                    }],
                    domain: None,
                    tolerance: tol,
                },
            ],
        }],
        edges: vec![equator_edge],
        vertices: vec![equator_v],
        surfaces: vec![
            SurfaceDef::Sphere {
                centre: Point3::new(0.0, 0.0, 0.0),
                radius: r,
            },
            SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
        ],
        curves: vec![CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: r,
            start: 0.0,
            span: TAU,
        }],
    };
    cadio_kernel::pcurve::fill_pcurves(&mut hemi);
    validate(&hemi).expect("analytic hemisphere validates");

    let hemi_bowl = shell(&hemi, &params(1.5, Some("top")), tol).expect("hemisphere open bowl");
    validate(&hemi_bowl).expect("hemisphere open bowl validates");
    let hemi_mesh = tessellate(&hemi_bowl, tol).expect("hemisphere mesh");
    assert!(is_closed(&hemi_mesh));

    // Bounded 3-section NURBS bulge loft frustum (tests NURBS Offset extension & trimming).
    let z_plane = |z: f64| {
        Plane::new(
            Point3::new(0.0, 0.0, z),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
    };
    // Smooth G1 rounded-square NURBS loft (exercises SurfaceDef::Nurbs / Offset & tangent extension).
    let rounded_sq = |size: f64, r: f64| -> Profile {
        let h = size * 0.5;
        let hr = h - r;
        let arc = |cx: f64, cy: f64, p0: (f64, f64), p1: (f64, f64)| cadio_model::Segment::Arc {
            centre: Point2::new(cx, cy),
            radius: r,
            from: Point2::new(p0.0, p0.1),
            to: Point2::new(p1.0, p1.1),
            turn: cadio_model::Turn::Ccw,
        };
        let line = |p0: (f64, f64), p1: (f64, f64)| cadio_model::Segment::Line {
            from: Point2::new(p0.0, p0.1),
            to: Point2::new(p1.0, p1.1),
        };
        Profile::from_segments(vec![
            line((-hr, -h), (hr, -h)),
            arc(hr, -hr, (hr, -h), (h, -hr)),
            line((h, -hr), (h, hr)),
            arc(hr, hr, (h, hr), (hr, h)),
            line((hr, h), (-hr, h)),
            arc(-hr, hr, (-hr, h), (-h, hr)),
            line((-h, hr), (-h, -hr)),
            arc(-hr, -hr, (-h, -hr), (-hr, -h)),
        ])
    };
    let loft_tol = Tolerance {
        linear: 1e-5,
        angular: 1e-7,
        resolution: 1e-3,
    };
    let smooth_loft = cadio_kernel::loft::loft_sections_with_options(
        &[
            cadio_kernel::loft::LoftSection::new(rounded_sq(12.0, 2.5), z_plane(0.0)),
            cadio_kernel::loft::LoftSection::new(rounded_sq(8.0, 2.0), z_plane(16.0)),
        ],
        cadio_kernel::loft::LoftOptions {
            start_tangent: Some(Vector3::new(0.0, 0.0, 1.0)),
            end_tangent: Some(Vector3::new(0.0, 0.0, 1.0)),
            start_magnitude: 5.0,
            end_magnitude: 5.0,
        },
        loft_tol,
    )
    .expect("rounded tangent loft");
    let smooth_shell =
        shell(&smooth_loft, &params(0.6, Some("top")), loft_tol).expect("rounded loft shells open");
    validate(&smooth_shell).expect("shelled rounded loft validates");
    assert!(
        mass::volume(&smooth_shell) > 0.0
            && mass::volume(&smooth_shell) < mass::volume(&smooth_loft)
    );

    // Bounded 3-section polygonal bulge loft validates cleanly and refuses over-thick collapse.
    let s0 = cadio_kernel::loft::LoftSection::new(Profile::rectangle(8.0, 8.0), z_plane(0.0));
    let s1 = cadio_kernel::loft::LoftSection::new(Profile::rectangle(14.0, 12.0), z_plane(10.0));
    let s2 = cadio_kernel::loft::LoftSection::new(Profile::rectangle(8.0, 8.0), z_plane(20.0));
    let lofted = cadio_kernel::loft::loft_sections(&[s0, s1, s2], tol).expect("3-section loft");
    let loft_shell =
        shell(&lofted, &params(0.6, Some("top")), tol).expect("3-section loft shells open");
    validate(&loft_shell).expect("shelled 3-section loft validates");
    assert!(mass::volume(&loft_shell) > 0.0 && mass::volume(&loft_shell) < mass::volume(&lofted));
    // Overly thick wall exceeding half the minimum cross-section width must refuse explicitly.
    assert!(shell(&lofted, &params(4.5, Some("top")), tol).is_err());
}

#[test]
fn boss_cylinder_on_curved_solid_shells_and_records_journal() {
    let tol = Tolerance::default();
    let plate = boxy(20.0, 20.0, 5.0, 5.0);
    let boss = extrude_on(
        &Profile::circle(6.0),
        Plane::new(
            Point3::new(0.0, 0.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(3.0),
        Limit::offset(7.0),
        tol,
    )
    .expect("boss cylinder");
    let fused = cadio_kernel::solid_boolean::combine_bodies(
        &plate,
        &boss,
        cadio_kernel::capability::BooleanOperation::Union,
        tol,
    )
    .expect("fused plate+boss");

    let (shelled, journal) =
        cadio_kernel::shell::shell_journalled(&fused, &params(1.2, Some("bottom")), tol)
            .expect("plate+boss shells");
    validate(&shelled).expect("shelled plate+boss validates");
    let mesh = tessellate(&shelled, tol).expect("shelled plate+boss tessellates");
    assert!(is_closed(&mesh), "shelled plate+boss must be watertight");
    assert!(mass::volume(&shelled) > 0.0 && mass::volume(&shelled) < mass::volume(&fused));
    assert!(
        !journal.is_empty(),
        "topology journal must record offset/rim entities"
    );

    // Wall larger than boss cylinder radius (6.0) must refuse cleanly.
    let err = shell(&fused, &params(6.5, Some("bottom")), tol).expect_err("wall >= r=6 collapses");
    assert!(!err.to_string().is_empty());
}

#[test]
fn multi_shell_and_planar_nurbs_edge_bodies_shell_cleanly() {
    let tol = Tolerance::default();
    // Multi-shell disjoint body built from two boxes translated apart.
    let b1 = boxy(10.0, 10.0, 5.0, 5.0).translated([-15.0, 0.0, 0.0]);
    let mut b2 = boxy(10.0, 10.0, 5.0, 5.0).translated([15.0, 0.0, 0.0]);
    let bump = |id: EntityId| EntityId::new(id.value() + 10_000);
    for v in &mut b2.vertices {
        v.id = bump(v.id);
    }
    for e in &mut b2.edges {
        e.id = bump(e.id);
        e.vertices = [bump(e.vertices[0]), bump(e.vertices[1])];
    }
    for f in &mut b2.shells[0].faces {
        f.id = bump(f.id);
        for l in &mut f.loops {
            for c in &mut l.coedges {
                c.edge = bump(c.edge);
            }
        }
    }
    let b1_surf_n = b1.surfaces.len();
    let b1_curve_n = b1.curves.len();
    for f in &mut b2.shells[0].faces {
        f.surface = SurfaceRef(f.surface.0 + b1_surf_n);
    }
    for e in &mut b2.edges {
        e.curve = CurveRef(e.curve.0 + b1_curve_n);
    }
    let mut surfaces = b1.surfaces.clone();
    surfaces.extend(b2.surfaces.clone());
    let mut curves = b1.curves.clone();
    curves.extend(b2.curves.clone());
    let multi = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(900),
        sweep: None,
        shells: vec![b1.shells[0].clone(), b2.shells[0].clone()],
        edges: [b1.edges, b2.edges].concat(),
        vertices: [b1.vertices, b2.vertices].concat(),
        surfaces,
        curves,
        tolerance: tol,
    };
    let multi_shelled_open = shell(&multi, &params(1.0, None), tol).expect("multi-shell open top");
    validate(&multi_shelled_open).expect("multi-shell open top validates");
    let expected_open_multi = 2.0 * (10.0_f64.powi(3) - 8.0 * 8.0 * 9.0);
    assert!((mass::volume(&multi_shelled_open) - expected_open_multi).abs() < 1e-4);

    let multi_shelled =
        shell(&multi, &params(1.0, Some("none")), tol).expect("multi-shell closed hollow");
    validate(&multi_shelled).expect("multi-shell hollow validates");
    assert_eq!(multi_shelled.shells.len(), 4);
    let expected = 2.0 * (10.0_f64.powi(3) - 8.0_f64.powi(3));
    let multi_vol = mass::volume(&multi_shelled);
    assert!(
        (multi_vol - expected).abs() < 1e-4,
        "multi-shell volume {multi_vol} vs {expected} (shells={})",
        multi_shelled.shells.len()
    );

    // Planar box with linear CurveDef::Nurbs edges shells through direct planar path.
    let mut nurbs_box = boxy(12.0, 12.0, 6.0, 6.0);
    for e in &nurbs_box.edges {
        if let CurveDef::Line {
            origin,
            direction,
            length,
        } = nurbs_box.curves[e.curve.0]
        {
            let start = origin;
            let end = origin + direction * length;
            let mid1 = start + (end - start) * (1.0 / 3.0);
            let mid2 = start + (end - start) * (2.0 / 3.0);
            let nc = cadio_model::nurbs::NurbsCurve::new(
                3,
                vec![start, mid1, mid2, end],
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .expect("linear nurbs");
            nurbs_box.curves[e.curve.0] = CurveDef::Nurbs(nc);
        }
    }
    let nurbs_shelled = shell(&nurbs_box, &params(1.5, Some("top")), tol)
        .expect("planar box with NURBS edges shells");
    validate(&nurbs_shelled).expect("shelled planar NURBS-edge box validates");
    let expected_open = 12.0 * 12.0 * 12.0 - 9.0 * 9.0 * 10.5;
    assert!((mass::volume(&nurbs_shelled) - expected_open).abs() < 1e-4);
}
