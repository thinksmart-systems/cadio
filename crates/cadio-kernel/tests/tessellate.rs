//! A mesh is checked by three independent invariants: it closes, its volume matches the
//! exact mass properties, and its triangle count follows the sampling rule.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, is_closed, mass, mesh_volume, tessellate};
use cadio_model::{Plane, Point2, Point3, Profile, Segment, Tolerance, Vector3};

fn polygon(points: &[(f64, f64)]) -> Profile {
    let segments = (0..points.len())
        .map(|index| {
            let (from, to) = (points[index], points[(index + 1) % points.len()]);
            Segment::Line {
                from: Point2::new(from.0, from.1),
                to: Point2::new(to.0, to.1),
            }
        })
        .collect();
    let profile = Profile::from_segments(segments);
    profile.check().expect("a simple outline");
    profile
}

#[test]
fn a_box_meshes_to_twelve_triangles_that_close() {
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    assert_eq!(triangles.len(), 12, "two triangles per square face");
    assert!(
        is_closed(&triangles),
        "every edge is shared by two triangles"
    );
    assert!(
        (mesh_volume(&triangles) - mass::volume(&body)).abs() < 1e-9,
        "{} against {}",
        mesh_volume(&triangles),
        mass::volume(&body)
    );
}

#[test]
fn an_l_shaped_prism_meshes_without_losing_its_volume() {
    // The shape this goal made reachable: a drawn L, six walls and two caps.
    let body = extrude(
        &polygon(&[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 6.0),
            (6.0, 6.0),
            (6.0, 12.0),
            (0.0, 12.0),
        ]),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("an L");
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    assert!(is_closed(&triangles));
    assert!(
        (mesh_volume(&triangles) - mass::volume(&body)).abs() < 1e-9,
        "{} against {}",
        mesh_volume(&triangles),
        mass::volume(&body)
    );
}

#[test]
fn a_cylinder_meshes_to_a_closed_band_and_two_caps() {
    let body = extrude(
        &Profile::circle(5.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    assert!(
        is_closed(&triangles),
        "the caps and the band share their rims"
    );
    let exact = mass::volume(&body);
    let meshed = mesh_volume(&triangles);
    assert!(
        (meshed - exact).abs() / exact < 1e-3,
        "{meshed} against {exact}: a chord is not an arc, but it is close"
    );
}

#[test]
fn a_revolved_tube_meshes_through_its_annuli_and_its_bands() {
    // A revolved tube is annuli and bands: the annulus is bridged to its hole and clipped,
    // so the whole body now meshes.
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let profile = polygon(&[(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    let body = cadio_kernel::revolve(&profile, plane, cadio_model::Axis::Z, Tolerance::default())
        .expect("a tube");
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    assert!(is_closed(&triangles), "annuli and bands share their rims");
    let exact = mass::volume(&body);
    let meshed = mesh_volume(&triangles);
    assert!(
        (meshed - exact).abs() / exact < 2e-3,
        "{meshed} against {exact}"
    );
}

#[test]
fn a_tapered_revolve_meshes_through_its_cone() {
    // r 1..3 at the foot, 1..2 at the top: one conical wall, two annuli, one cylinder.
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let profile = polygon(&[(1.0, 0.0), (3.0, 0.0), (2.0, 4.0), (1.0, 4.0)]);
    let body = cadio_kernel::revolve(&profile, plane, cadio_model::Axis::Z, Tolerance::default())
        .expect("a frustum");
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cone { .. })),
        "the tapered wall is a cone"
    );
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    assert!(
        is_closed(&triangles),
        "the cone joins the annuli and the cylinder"
    );
    let exact = mass::volume(&body);
    let meshed = mesh_volume(&triangles);
    assert!(
        (meshed - exact).abs() / exact < 5e-3,
        "{meshed} against {exact}"
    );
}

#[test]
fn a_plate_with_a_hole_meshes_by_bridging_the_hole() {
    let hole: Vec<cadio_model::Segment> = Profile::circle(2.0).loops()[0]
        .iter()
        .map(|segment| match segment {
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                ..
            } => Segment::Arc {
                centre: *centre,
                radius: *radius,
                from: *from,
                to: *to,
                turn: cadio_model::Turn::Cw,
            },
            other => *other,
        })
        .collect();
    let body = extrude(
        &Profile::rectangle(20.0, 10.0).with_holes(vec![hole]),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate with a hole");
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    assert!(
        is_closed(&triangles),
        "the bridged caps close against the walls"
    );
    let exact = mass::volume(&body);
    let meshed = mesh_volume(&triangles);
    assert!(
        (meshed - exact).abs() / exact < 2e-3,
        "{meshed} against {exact}"
    );
}

#[test]
fn a_partial_loop_trimmed_revolution_solid_meshes_closed_with_accurate_volume() {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Sense,
        Shell, SurfaceDef, SurfaceRef, Vertex,
    };
    use std::f64::consts::FRAC_PI_2;

    // Quarter-turn (90 deg) revolved annular sector: r in [2, 4], z in [0, 3], u in [0, pi/2].
    // Outer and inner walls use SurfaceDef::Revolution with partial u domain and explicit loops.
    let (r_in, r_out, height) = (2.0, 4.0, 3.0);
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let p = |r: f64, angle: f64, z: f64| Point3::new(r * angle.cos(), r * angle.sin(), z);
    let vertices = vec![
        Vertex {
            id: EntityId::new(1),
            point: p(r_in, 0.0, 0.0),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(2),
            point: p(r_out, 0.0, 0.0),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(3),
            point: p(r_out, 0.0, height),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(4),
            point: p(r_in, 0.0, height),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(5),
            point: p(r_in, FRAC_PI_2, 0.0),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(6),
            point: p(r_out, FRAC_PI_2, 0.0),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(7),
            point: p(r_out, FRAC_PI_2, height),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(8),
            point: p(r_in, FRAC_PI_2, height),
            tolerance: Tolerance::default(),
        },
    ];
    let line = |a: Point3, b: Point3| CurveDef::line(a, b);
    let arc_start = CurveDef::angle_of(
        Point3::new(0.0, 0.0, 0.0),
        z_axis,
        Point3::new(1.0, 0.0, 0.0),
    );
    let curves = vec![
        // 0..3: u=0 rectangle
        line(vertices[0].point, vertices[1].point),
        line(vertices[1].point, vertices[2].point),
        line(vertices[2].point, vertices[3].point),
        line(vertices[3].point, vertices[0].point),
        // 4..7: u=pi/2 rectangle
        line(vertices[4].point, vertices[5].point),
        line(vertices[5].point, vertices[6].point),
        line(vertices[6].point, vertices[7].point),
        line(vertices[7].point, vertices[4].point),
        // 8..11: quarter-circle arcs (inner/outer at bottom/top)
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: z_axis,
            radius: r_in,
            start: arc_start,
            span: FRAC_PI_2,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: z_axis,
            radius: r_out,
            start: arc_start,
            span: FRAC_PI_2,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, height),
            normal: z_axis,
            radius: r_out,
            start: arc_start,
            span: FRAC_PI_2,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, height),
            normal: z_axis,
            radius: r_in,
            start: arc_start,
            span: FRAC_PI_2,
        },
    ];
    let edge_verts = [
        [1, 2],
        [2, 3],
        [3, 4],
        [4, 1],
        [5, 6],
        [6, 7],
        [7, 8],
        [8, 5],
        [1, 5],
        [2, 6],
        [3, 7],
        [4, 8],
    ];
    let edges: Vec<Edge> = edge_verts
        .iter()
        .enumerate()
        .map(|(i, [a, b])| Edge {
            id: EntityId::new(100 + i as u64),
            curve: CurveRef(i),
            vertices: [EntityId::new(*a), EntityId::new(*b)],
            tolerance: Tolerance::default(),
        })
        .collect();
    let surfaces = vec![
        // 0: u=0 end cap (normal -Y)
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, -1.0, 0.0),
        },
        // 1: u=pi/2 end cap (normal -X)
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(-1.0, 0.0, 0.0),
        },
        // 2: bottom plane (normal -Z)
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, -1.0),
        },
        // 3: top plane (normal +Z)
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, height),
            normal: Vector3::new(0.0, 0.0, 1.0),
        },
        // 4: outer revolution wall (normal outward +R)
        SurfaceDef::Revolution {
            axis_origin: Point3::new(0.0, 0.0, 0.0),
            axis_dir: z_axis,
            generator: Box::new(line(
                Point3::new(r_out, 0.0, 0.0),
                Point3::new(r_out, 0.0, height),
            )),
        },
        // 5: inner revolution wall (reversed, normal inward -R)
        SurfaceDef::Revolution {
            axis_origin: Point3::new(0.0, 0.0, 0.0),
            axis_dir: z_axis,
            generator: Box::new(line(
                Point3::new(r_in, 0.0, 0.0),
                Point3::new(r_in, 0.0, height),
            )),
        },
    ];
    let mk_loop = |pairs: &[(u64, Sense)]| Loop {
        internal: false,
        split: None,
        coedges: pairs
            .iter()
            .map(|(eid, sense)| Coedge {
                pcurve: None,
                edge: EntityId::new(100 + *eid),
                sense: *sense,
            })
            .collect(),
    };
    let domain = Some(Domain::new(0.0, FRAC_PI_2, 0.0, 1.0));
    let body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(900),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(200),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (0, Sense::Forward),
                        (1, Sense::Forward),
                        (2, Sense::Forward),
                        (3, Sense::Forward),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(201),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (4, Sense::Reversed),
                        (7, Sense::Reversed),
                        (6, Sense::Reversed),
                        (5, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(202),
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (0, Sense::Forward),
                        (9, Sense::Forward),
                        (4, Sense::Reversed),
                        (8, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(203),
                    surface: SurfaceRef(3),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (2, Sense::Reversed),
                        (10, Sense::Forward),
                        (6, Sense::Forward),
                        (11, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(204),
                    surface: SurfaceRef(4),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (9, Sense::Forward),
                        (5, Sense::Forward),
                        (10, Sense::Reversed),
                        (1, Sense::Reversed),
                    ])],
                    domain,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(205),
                    surface: SurfaceRef(5),
                    sense: Sense::Reversed,
                    loops: vec![mk_loop(&[
                        (8, Sense::Forward),
                        (7, Sense::Reversed),
                        (11, Sense::Reversed),
                        (3, Sense::Forward),
                    ])],
                    domain,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("trimmed revolution mesh");
    assert!(
        is_closed(&mesh),
        "trimmed revolution solid must be watertight"
    );
    let expected = 0.25 * std::f64::consts::PI * (r_out * r_out - r_in * r_in) * height;
    let meshed = mesh_volume(&mesh);
    assert!(
        (meshed - expected).abs() / expected < 1e-2,
        "trimmed revolution mesh volume {meshed} vs {expected}"
    );
}

#[test]
fn a_partial_loop_trimmed_conical_revolution_solid_meshes_closed_with_accurate_volume() {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Sense,
        Shell, SurfaceDef, SurfaceRef, Vertex,
    };
    use std::f64::consts::FRAC_PI_2;

    // Quarter-turn (90 deg) revolved tapered frustum: inner cylinder r_in = 1, outer sloped
    // Revolution wall tapering from r0 = 4 at z = 0 to r1 = 2 at z = 3, u in [0, pi/2].
    let (r_in, r0, r1, height) = (1.0, 4.0, 2.0, 3.0);
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let p = |r: f64, angle: f64, z: f64| Point3::new(r * angle.cos(), r * angle.sin(), z);
    let vertices = vec![
        Vertex {
            id: EntityId::new(1),
            point: p(r_in, 0.0, 0.0),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(2),
            point: p(r0, 0.0, 0.0),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(3),
            point: p(r1, 0.0, height),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(4),
            point: p(r_in, 0.0, height),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(5),
            point: p(r_in, FRAC_PI_2, 0.0),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(6),
            point: p(r0, FRAC_PI_2, 0.0),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(7),
            point: p(r1, FRAC_PI_2, height),
            tolerance: Tolerance::default(),
        },
        Vertex {
            id: EntityId::new(8),
            point: p(r_in, FRAC_PI_2, height),
            tolerance: Tolerance::default(),
        },
    ];
    let line = |a: Point3, b: Point3| CurveDef::line(a, b);
    let arc_start = CurveDef::angle_of(
        Point3::new(0.0, 0.0, 0.0),
        z_axis,
        Point3::new(1.0, 0.0, 0.0),
    );
    let curves = vec![
        line(vertices[0].point, vertices[1].point),
        line(vertices[1].point, vertices[2].point),
        line(vertices[2].point, vertices[3].point),
        line(vertices[3].point, vertices[0].point),
        line(vertices[4].point, vertices[5].point),
        line(vertices[5].point, vertices[6].point),
        line(vertices[6].point, vertices[7].point),
        line(vertices[7].point, vertices[4].point),
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: z_axis,
            radius: r_in,
            start: arc_start,
            span: FRAC_PI_2,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: z_axis,
            radius: r0,
            start: arc_start,
            span: FRAC_PI_2,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, height),
            normal: z_axis,
            radius: r1,
            start: arc_start,
            span: FRAC_PI_2,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, height),
            normal: z_axis,
            radius: r_in,
            start: arc_start,
            span: FRAC_PI_2,
        },
    ];
    let edge_verts = [
        [1, 2],
        [2, 3],
        [3, 4],
        [4, 1],
        [5, 6],
        [6, 7],
        [7, 8],
        [8, 5],
        [1, 5],
        [2, 6],
        [3, 7],
        [4, 8],
    ];
    let edges: Vec<Edge> = edge_verts
        .iter()
        .enumerate()
        .map(|(i, [a, b])| Edge {
            id: EntityId::new(100 + i as u64),
            curve: CurveRef(i),
            vertices: [EntityId::new(*a), EntityId::new(*b)],
            tolerance: Tolerance::default(),
        })
        .collect();
    let surfaces = vec![
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, -1.0, 0.0),
        },
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(-1.0, 0.0, 0.0),
        },
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, -1.0),
        },
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, height),
            normal: Vector3::new(0.0, 0.0, 1.0),
        },
        SurfaceDef::Revolution {
            axis_origin: Point3::new(0.0, 0.0, 0.0),
            axis_dir: z_axis,
            generator: Box::new(line(
                Point3::new(r0, 0.0, 0.0),
                Point3::new(r1, 0.0, height),
            )),
        },
        SurfaceDef::Revolution {
            axis_origin: Point3::new(0.0, 0.0, 0.0),
            axis_dir: z_axis,
            generator: Box::new(line(
                Point3::new(r_in, 0.0, 0.0),
                Point3::new(r_in, 0.0, height),
            )),
        },
    ];
    let mk_loop = |pairs: &[(u64, Sense)]| Loop {
        internal: false,
        split: None,
        coedges: pairs
            .iter()
            .map(|(eid, sense)| Coedge {
                pcurve: None,
                edge: EntityId::new(100 + *eid),
                sense: *sense,
            })
            .collect(),
    };
    let domain = Some(Domain::new(0.0, FRAC_PI_2, 0.0, 1.0));
    let body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(901),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(200),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (0, Sense::Forward),
                        (1, Sense::Forward),
                        (2, Sense::Forward),
                        (3, Sense::Forward),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(201),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (4, Sense::Reversed),
                        (7, Sense::Reversed),
                        (6, Sense::Reversed),
                        (5, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(202),
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (0, Sense::Forward),
                        (9, Sense::Forward),
                        (4, Sense::Reversed),
                        (8, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(203),
                    surface: SurfaceRef(3),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (2, Sense::Reversed),
                        (10, Sense::Forward),
                        (6, Sense::Forward),
                        (11, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(204),
                    surface: SurfaceRef(4),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (9, Sense::Forward),
                        (5, Sense::Forward),
                        (10, Sense::Reversed),
                        (1, Sense::Reversed),
                    ])],
                    domain,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(205),
                    surface: SurfaceRef(5),
                    sense: Sense::Reversed,
                    loops: vec![mk_loop(&[
                        (8, Sense::Forward),
                        (7, Sense::Reversed),
                        (11, Sense::Reversed),
                        (3, Sense::Forward),
                    ])],
                    domain,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("trimmed conical revolution mesh");
    assert!(
        is_closed(&mesh),
        "trimmed conical revolution solid must be watertight"
    );
    let v_frustum = (std::f64::consts::PI * height / 3.0) * (r0 * r0 + r0 * r1 + r1 * r1);
    let v_hole = std::f64::consts::PI * r_in * r_in * height;
    let expected = 0.25 * (v_frustum - v_hole);
    let meshed = mesh_volume(&mesh);
    assert!(
        (meshed - expected).abs() / expected < 1e-2,
        "trimmed conical revolution mesh volume {meshed} vs {expected}"
    );
}

#[test]
fn a_pointed_cone_revolve_tessellates_to_its_apex_with_outward_watertight_triangles() {
    let (radius, height) = (19.5, 29.0);
    let tol = Tolerance::default();
    let body = cadio_kernel::revolve::revolve(
        &cadio_kernel::revolve::ring_profile(0.0, radius, 0.0, height),
        cadio_kernel::revolve::plane_for(cadio_model::Axis::Z),
        cadio_model::Axis::Z,
        tol,
    )
    .expect("a pointed solid cone");
    let triangles = tessellate(&body, tol).expect("meshed");
    assert!(
        is_closed(&triangles),
        "the conical wall and the base disc must form a closed mesh"
    );

    let mut lo = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut hi = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for triangle in &triangles {
        for p in [triangle.a, triangle.b, triangle.c] {
            lo = Point3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = Point3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
    }
    assert!(
        (hi.z - height).abs() < 1e-3,
        "mesh reaches the apex at z={height}: max z is {}",
        hi.z
    );
    assert!(
        lo.z.abs() < 1e-6,
        "mesh base stays on z=0: min z is {}",
        lo.z
    );
    for (extreme, expected) in [
        (lo.x, -radius),
        (hi.x, radius),
        (lo.y, -radius),
        (hi.y, radius),
    ] {
        assert!(
            (extreme - expected).abs() < 1e-3,
            "cone bounding box coordinate {extreme} vs {expected}"
        );
    }

    let mut lateral = 0usize;
    for triangle in &triangles {
        let ab = Vector3::new(
            triangle.b.x - triangle.a.x,
            triangle.b.y - triangle.a.y,
            triangle.b.z - triangle.a.z,
        );
        let ac = Vector3::new(
            triangle.c.x - triangle.a.x,
            triangle.c.y - triangle.a.y,
            triangle.c.z - triangle.a.z,
        );
        let normal = ab.cross(ac);
        assert!(normal.length() > 1e-12, "no degenerate triangles");
        let centroid = Point3::new(
            (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
            (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
            (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
        );
        let radial = centroid.x.hypot(centroid.y);
        let on_lateral_surface = [triangle.a.z, triangle.b.z, triangle.c.z]
            .iter()
            .any(|z| *z > 1.0);
        if on_lateral_surface {
            lateral += 1;
            assert!(
                radial > 0.0,
                "lateral triangle centroid must be off the cone axis"
            );
            let outward = Vector3::new(centroid.x / radial, centroid.y / radial, radius / height)
                .normalized()
                .expect("outward normal direction");
            let unit = normal.normalized().expect("triangle normal");
            assert!(
                unit.dot(outward) > 0.9,
                "lateral triangle normal {unit:?} is not outward at centroid {centroid:?}"
            );
        }
    }
    assert!(
        lateral > 0,
        "the conical surface above z=1 must be tessellated, not only the base disc"
    );

    let exact_volume = std::f64::consts::PI * radius * radius * height / 3.0;
    let meshed_volume = mesh_volume(&triangles);
    assert!(
        (meshed_volume - exact_volume).abs() / exact_volume < 1e-3,
        "cone mesh volume {meshed_volume} vs exact {exact_volume}"
    );
}

/// A 4-arc circular profile swept along a bent degree-2 NURBS spine is the small pipe shape
/// that exploded the Studio triangle buffer when display tessellation inherited the geometric
/// coincidence tolerance. At display chord tolerance it must stay compact, closed, outward,
/// accurate in volume and bounds, and within that chord tolerance of its surfaces.
#[test]
fn a_small_curved_swept_pipe_tessellates_compactly_and_watertight() {
    use std::collections::BTreeMap;

    use cadio_kernel::loft::{SweepOptions, sweep_along_curve};
    use cadio_model::{CurveDef, NurbsCurve, SurfaceDef, Turn};

    let radius = 4.0;
    let corner = |x: f64, y: f64| Point2::new(x, y);
    let arc = |from: Point2, to: Point2| Segment::Arc {
        centre: Point2::new(0.0, 0.0),
        radius,
        from,
        to,
        turn: Turn::Ccw,
    };
    let profile = Profile::from_segments(vec![
        arc(corner(radius, 0.0), corner(0.0, radius)),
        arc(corner(0.0, radius), corner(-radius, 0.0)),
        arc(corner(-radius, 0.0), corner(0.0, -radius)),
        arc(corner(0.0, -radius), corner(radius, 0.0)),
    ]);
    let spine = NurbsCurve::new(
        2,
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(25.0, 8.0, 0.0),
            Point3::new(50.0, 0.0, 0.0),
        ],
        vec![1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a degree-2 spine");
    let body = sweep_along_curve(
        &profile,
        &CurveDef::Nurbs(spine),
        SweepOptions::default(),
        Tolerance::default(),
    )
    .expect("a swept pipe");
    let extent = body.extent();
    assert!(
        (45.0..70.0).contains(&extent),
        "the pipe is roughly 50 mm long, extent {extent}"
    );
    // The same rule the display layer uses: a share of the body's own size.
    let chord = extent * 1.0e-3;
    let display = Tolerance::stated(chord, body.tolerance.angular(), body.tolerance.resolution())
        .expect("a valid display tolerance");

    let faces = cadio_kernel::tessellate_faces(&body, display).expect("pipe faces");
    let mesh: Vec<_> = faces
        .iter()
        .flat_map(|(_, triangles)| triangles.iter().copied())
        .collect();
    assert!(
        (100..3000).contains(&mesh.len()),
        "a 4 mm pipe at display tolerance must be compact but smooth, got {} triangles",
        mesh.len()
    );
    assert!(is_closed(&mesh), "the pipe mesh closes");

    // Every directed edge has one opposite, so the closed mesh has one consistent outward
    // winding rather than two halves flipped independently.
    type Key = (i64, i64, i64);
    type Edge = (Key, Key);
    let key = |p: Point3| -> Key {
        (
            (p.x * 1e9).round() as i64,
            (p.y * 1e9).round() as i64,
            (p.z * 1e9).round() as i64,
        )
    };
    let mut directed: BTreeMap<Edge, usize> = BTreeMap::new();
    for triangle in &mesh {
        let corners = [triangle.a, triangle.b, triangle.c];
        let normal = (triangle.b - triangle.a).cross(triangle.c - triangle.a);
        assert!(normal.length() > 1e-12, "no degenerate pipe triangles");
        for index in 0..3 {
            let one = key(corners[index]);
            let two = key(corners[(index + 1) % 3]);
            *directed.entry((one, two)).or_default() += 1;
        }
    }
    assert!(
        directed
            .iter()
            .all(|(edge, uses)| *uses == 1 && directed.get(&(edge.1, edge.0)) == Some(&1)),
        "the pipe mesh winding is consistently outward on a closed surface"
    );

    let exact = mass::volume(&body);
    let meshed = mesh_volume(&mesh);
    assert!(meshed > 0.0, "outward winding encloses positive material");
    let relative = (meshed - exact).abs() / exact;
    assert!(
        relative < 1.0e-2,
        "display pipe volume {meshed} vs exact {exact} (relative {relative:.3e})"
    );

    // Accurate bounding box against a dense sample of the pipe's own surfaces.
    let mut low = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut high = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for surface in &body.surfaces {
        let SurfaceDef::Nurbs(patch) = surface else {
            continue;
        };
        let ([u0, u1], [v0, v1]) = patch.domain();
        for iu in 0..=64 {
            for iv in 0..=64 {
                let u = u0 + (u1 - u0) * iu as f64 / 64.0;
                let v = v0 + (v1 - v0) * iv as f64 / 64.0;
                let point = cadio_kernel::nurbs::evaluate(patch, u, v).0;
                low = Point3::new(low.x.min(point.x), low.y.min(point.y), low.z.min(point.z));
                high = Point3::new(
                    high.x.max(point.x),
                    high.y.max(point.y),
                    high.z.max(point.z),
                );
            }
        }
    }
    let mut mesh_low = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut mesh_high = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for triangle in &mesh {
        for point in [triangle.a, triangle.b, triangle.c] {
            mesh_low = Point3::new(
                mesh_low.x.min(point.x),
                mesh_low.y.min(point.y),
                mesh_low.z.min(point.z),
            );
            mesh_high = Point3::new(
                mesh_high.x.max(point.x),
                mesh_high.y.max(point.y),
                mesh_high.z.max(point.z),
            );
        }
    }
    for (measured, reference) in [
        (mesh_low.x, low.x),
        (mesh_low.y, low.y),
        (mesh_low.z, low.z),
        (mesh_high.x, high.x),
        (mesh_high.y, high.y),
        (mesh_high.z, high.z),
    ] {
        assert!(
            (measured - reference).abs() <= 2.0 * chord,
            "mesh bound {measured} vs dense surface bound {reference} (chord {chord})"
        );
    }

    // Chord tolerance: each triangle centroid must sit within the display chord tolerance of
    // the face's own surface.
    let mut worst = 0.0_f64;
    for (face_id, triangles) in &faces {
        let face = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == *face_id)
            .expect("face id belongs to a face");
        let SurfaceDef::Nurbs(patch) = body.surface(face.surface).expect("face surface") else {
            panic!("pipe faces are NURBS");
        };
        for triangle in triangles {
            let centroid = Point3::new(
                (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
                (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
                (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
            );
            let (u, v) = cadio_kernel::nurbs::invert(patch, centroid, chord)
                .expect("triangle centroid projects onto its face surface within chord tolerance");
            let error = cadio_kernel::nurbs::evaluate(patch, u, v)
                .0
                .distance(centroid);
            worst = worst.max(error);
            assert!(
                error <= chord,
                "triangle centroid chord error {error} exceeds display chord {chord}"
            );
        }
    }
    assert!(worst > 0.0, "a curved pipe has real chordal deviation");
}
