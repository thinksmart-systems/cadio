//! The M3 exit gate: one cellular boolean over analytic, NURBS and chained solids.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{FRAC_PI_2, PI, SQRT_2, TAU};

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::mass;
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Plane, Point3,
    Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

#[path = "fuse/contact.rs"]
mod contact;
#[path = "fuse/polar.rs"]
mod polar;

fn vector(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::new(x, y, z)
}

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

/// A ball written on one analytic sphere surface: two hemispheres whose rim is one circle.
fn sphere_ball(centre: Point3, r: f64) -> Body {
    let mut body = Body {
        kind: BodyKind::Solid,
        id: id(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere { centre, radius: r }],
        curves: Vec::new(),
    };
    let vertex = id(2);
    body.vertices.push(Vertex {
        id: vertex,
        point: Point3::new(centre.x + r, centre.y, centre.z),
        tolerance: Tolerance::default(),
    });
    body.curves.push(CurveDef::Circle {
        centre,
        normal: vector(0.0, 0.0, 1.0),
        radius: r,
        start: 0.0,
        span: TAU,
    });
    body.vertices[0].point = body.curves[0].point_at(0.);
    let edge = id(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance: Tolerance::default(),
    });
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: id(10 + index as u64),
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
    body
}

/// The sphere of radius `r` as the tensor product of two rational circles: the fixture the
/// hemisphere-patch test states, kept verbatim so the free-form surface is the same one.
fn hemisphere_at(r: f64, up: bool, centre: Point3) -> NurbsSurface {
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
                        centre.x + r * c * radial,
                        centre.y + r * s * radial,
                        centre.z + if up { r * height } else { -r * height },
                    )
                })
                .collect()
        })
        .collect();
    let weights: Vec<Vec<f64>> = azimuth_weights
        .iter()
        .map(|w| meridian_weights.iter().map(|m| w * m).collect())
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

/// The ball of radius `r` as two hemisphere patch faces, exactly as the patch fixture writes it:
/// each face states its whole parameter box and no loop.
fn nurbs_ball(centre: Point3, r: f64) -> Body {
    let face = |id, surface, sense| Face {
        id: EntityId::new(id),
        surface: SurfaceRef(surface),
        sense,
        loops: vec![Loop {
            internal: false,
            coedges: Vec::new(),
            split: None,
        }],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: Tolerance::default(),
    };
    Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::default(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![face(2, 0, Sense::Forward), face(3, 1, Sense::Reversed)],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![
            SurfaceDef::Nurbs(Box::new(hemisphere_at(r, true, centre))),
            SurfaceDef::Nurbs(Box::new(hemisphere_at(r, false, centre))),
        ],
        curves: Vec::new(),
    }
}

fn boxed(centre: Point3, size: Vector3) -> Body {
    extrude_on(
        &Profile::rectangle(size.x, size.y),
        Plane::new(centre, vector(0.0, 0.0, 1.0), vector(1.0, 0.0, 0.0)),
        Limit::offset(size.z * 0.5),
        Limit::offset(size.z * 0.5),
        Tolerance::default(),
    )
    .expect("a box")
}

fn cylinder(centre: Point3, axis: Vector3, radius: f64, length: f64) -> Body {
    let (right, _) = CurveDef::basis(axis);
    extrude_on(
        &Profile::circle(radius),
        Plane::new(centre, axis, right),
        Limit::offset(length * 0.5),
        Limit::offset(length * 0.5),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// The ring as four seam patches: a quarter turn of the ring in `u`, and the tube's own two halves
/// in `v`. Each patch is a `SurfaceDef::Torus` face that states the box it is the whole of and is
/// bounded by its four parameter lines — the shape a torus chart is cut into when its own doubly
/// periodic box has to become ordinary rims.
fn torus(centre: Point3, major: f64, minor: f64) -> Body {
    let axis = vector(0.0, 0.0, 1.0);
    let tolerance = Tolerance::for_scale(major + minor);
    let at = |u: f64, v: f64| -> Point3 {
        centre
            + vector(u.cos(), u.sin(), 0.0) * (major + minor * v.cos())
            + axis * (minor * v.sin())
    };
    // A circle's arc from `from` to `to` round the given side.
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
    // The chart the surface itself states: its own frame turns the azimuth by an offset, and a box
    // stated in world angles would not be the box its rims are in.
    let (turn, roll) = surface
        .invert(at(0.0, 0.0), None, 1e-9)
        .expect("the patch's own corner is on it");
    let mut body = Body {
        id: id(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance,
    };
    let chart_u = |angle: f64| angle + turn;
    let chart_v = |angle: f64| angle + roll;
    let mut next = 5_u64;
    let vertex = |point: Point3, body: &mut Body, next: &mut u64| -> u64 {
        let value = *next;
        *next += 1;
        body.vertices.push(Vertex {
            id: id(value),
            point,
            tolerance,
        });
        value
    };
    let edge = |curve: CurveDef, ends: [u64; 2], body: &mut Body, next: &mut u64| -> u64 {
        let index = body.curves.len();
        body.curves.push(curve);
        let value = *next;
        *next += 1;
        body.edges.push(Edge {
            id: id(value),
            curve: CurveRef(index),
            vertices: [id(ends[0]), id(ends[1])],
            tolerance,
        });
        value
    };
    // The grid: four meridians and the two seam circles between the tube's own halves.
    let mut corners = [[0_u64; 2]; 4];
    for (index, row) in corners.iter_mut().enumerate() {
        let u = std::f64::consts::FRAC_PI_2 * index as f64;
        for (half, slot) in row.iter_mut().enumerate() {
            *slot = vertex(
                at(u, std::f64::consts::PI * half as f64),
                &mut body,
                &mut next,
            );
        }
    }
    let u_of = |index: usize| std::f64::consts::FRAC_PI_2 * index as f64;
    // The seam circles, each a quarter arc shared by the two patches above and below it.
    let mut along_u = [[0_u64; 2]; QUARTERS];
    for (index, row) in along_u.iter_mut().enumerate() {
        let (u0, u1) = (u_of(index), u_of(index + 1));
        for half in 0..2 {
            let v = std::f64::consts::PI * half as f64;
            row[half] = edge(
                arc(
                    centre + axis * (minor * v.sin()),
                    axis,
                    major + minor * v.cos(),
                    at(u0, v),
                    at((u0 + u1) * 0.5, v),
                    at(u1, v),
                ),
                [corners[index][half], corners[(index + 1) % QUARTERS][half]],
                &mut body,
                &mut next,
            );
        }
    }
    // The meridians, one per grid line per half of the tube.
    let mut along_v = [[0_u64; 2]; QUARTERS];
    for (index, column) in along_v.iter_mut().enumerate() {
        let u = u_of(index);
        let normal = vector(-u.sin(), u.cos(), 0.0);
        let centre_row = centre + vector(u.cos(), u.sin(), 0.0) * major;
        for half in 0..2 {
            let (v0, v1) = if half == 0 {
                (0.0, std::f64::consts::PI)
            } else {
                (std::f64::consts::PI, TAU)
            };
            column[half] = edge(
                arc(
                    centre_row,
                    normal,
                    minor,
                    at(u, v0),
                    at(u, (v0 + v1) * 0.5),
                    at(u, v1),
                ),
                [corners[index][half], corners[index][(half + 1) % 2]],
                &mut body,
                &mut next,
            );
        }
    }
    for half in 0..2_u64 {
        for index in 0..QUARTERS {
            let next_line = (index + 1) % QUARTERS;
            let (south, north) = (
                along_u[index][half as usize],
                along_u[index][(half as usize + 1) % 2],
            );
            let (east, west) = (
                along_v[next_line][half as usize],
                along_v[index][half as usize],
            );
            let coedges = vec![
                Coedge {
                    edge: id(south),
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: id(east),
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: id(north),
                    sense: Sense::Reversed,
                    pcurve: None,
                },
                Coedge {
                    edge: id(west),
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ];
            let u0 = chart_u(u_of(index));
            let mut u1 = chart_u(u_of(next_line.min(QUARTERS)));
            if u1 <= u0 {
                u1 += TAU;
            }
            let v0 = chart_v(std::f64::consts::PI * half as f64);
            let face = body.shells[0].faces.len() as u64;
            body.shells[0].faces.push(Face {
                id: id(100 + face),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                domain: Some(Domain::new(u0, u1, v0, v0 + std::f64::consts::PI)),
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                tolerance,
            });
        }
    }
    body
}

const QUARTERS: usize = 4;

fn weigh(body: &Body) -> f64 {
    mass::volume(body)
}

fn closes(body: &Body) -> bool {
    tessellate(body, body.tolerance)
        .map(|mesh| is_closed(&mesh))
        .unwrap_or(false)
}

fn assert_solid(body: &Body, what: &str) {
    validate(body).unwrap_or_else(|error| panic!("{what}: {}", error.check()));
    assert!(closes(body), "{what}: the mesh closes");
    for edge in &body.edges {
        let uses = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .flat_map(|face| &face.loops)
            .flat_map(|loop_| &loop_.coedges)
            .filter(|coedge| coedge.edge == edge.id)
            .count();
        assert_eq!(uses, 2, "{what}: every rim is walked by two faces");
    }
}

// ---------------------------------------------------------------------------------------------
// The analytic two-sphere lens
// ---------------------------------------------------------------------------------------------

#[test]
fn two_analytic_spheres_intersect_into_the_lens() {
    let one = sphere_ball(Point3::new(0.0, 0.0, 0.0), 1.0);
    let two = sphere_ball(Point3::new(1.0, 0.0, 0.0), 1.0);
    let result = general_fuse(
        &one,
        &two,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the two balls meet in a lens");
    assert_solid(&result.body, "the lens");
    let measured = weigh(&result.body);
    let expected = 5.0 * PI / 12.0;
    assert!(
        (measured - expected).abs() <= 1e-6,
        "the lens weighs {measured} against {expected}"
    );
}

#[test]
fn two_analytic_spheres_union_into_the_peanut() {
    let one = sphere_ball(Point3::new(0.0, 0.0, 0.0), 1.0);
    let two = sphere_ball(Point3::new(1.0, 0.0, 0.0), 1.0);
    let result = general_fuse(&one, &two, BooleanOperation::Union, Tolerance::default())
        .expect("the two balls are one solid");
    assert_solid(&result.body, "the union");
    let measured = weigh(&result.body);
    let expected = 9.0 * PI / 4.0;
    assert!(
        (measured - expected).abs() <= 1e-6,
        "the union weighs {measured} against {expected}"
    );
}

#[test]
fn two_analytic_spheres_remove_into_the_bitten_ball() {
    let one = sphere_ball(Point3::new(0.0, 0.0, 0.0), 1.0);
    let two = sphere_ball(Point3::new(1.0, 0.0, 0.0), 1.0);
    let result = general_fuse(&one, &two, BooleanOperation::Removal, Tolerance::default())
        .expect("one ball less the other");
    assert_solid(&result.body, "the removal");
    let measured = weigh(&result.body);
    let expected = 11.0 * PI / 12.0;
    assert!(
        (measured - expected).abs() <= 1e-6,
        "the removal weighs {measured} against {expected}"
    );
}

// ---------------------------------------------------------------------------------------------
// The NURBS hemisphere lens
// ---------------------------------------------------------------------------------------------

#[test]
fn two_nurbs_hemisphere_balls_intersect_into_the_lens() {
    let one = nurbs_ball(Point3::new(0.0, 0.0, 0.0), 1.0);
    let two = nurbs_ball(Point3::new(1.0, 0.0, 0.0), 1.0);
    let result = general_fuse(
        &one,
        &two,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the patched balls meet in a lens");
    assert_solid(&result.body, "the patched lens");
    // The lens is cut from the balls' own free-form patches: the two-ball lens is the family this
    // build states without restating a rational sphere as an analytic one.
    let patches = result
        .body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| {
            matches!(
                result.body.surface(face.surface),
                Some(SurfaceDef::Nurbs(_))
            )
        })
        .count();
    assert!(
        patches >= 2,
        "the lens is bounded by its own free-form patches, and {patches} of its faces are one"
    );
    let measured = weigh(&result.body);
    let expected = 5.0 * PI / 12.0;
    assert!(
        (measured - expected).abs() <= 1e-4,
        "the patched lens weighs {measured} against {expected}"
    );
}

// ---------------------------------------------------------------------------------------------
// Curved on planar, and curved on curved
// ---------------------------------------------------------------------------------------------

#[test]
fn a_box_union_a_sphere_closes() {
    let block = boxed(Point3::new(0.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let ball = sphere_ball(Point3::new(0.0, 0.0, 5.0), 3.0);
    let result = general_fuse(&block, &ball, BooleanOperation::Union, Tolerance::default())
        .expect("a ball on a block");
    assert_solid(&result.body, "the block with a ball");
    let measured = weigh(&result.body);
    let expected = 1000.0 + 18.0 * PI;
    assert!(
        (measured - expected).abs() <= 1e-4,
        "the union weighs {measured} against {expected}"
    );
}

#[test]
fn a_box_less_a_through_cylinder_opens_a_hole() {
    let block = boxed(Point3::new(0.0, 0.0, 0.0), vector(20.0, 20.0, 10.0));
    let drill = cylinder(Point3::new(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0, 16.0);
    let result = general_fuse(
        &block,
        &drill,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a through hole");
    assert_solid(&result.body, "the drilled block");
    let measured = weigh(&result.body);
    let expected = 20.0 * 20.0 * 10.0 - PI * 4.0 * 10.0;
    assert!(
        (measured - expected).abs() <= 1e-4,
        "the drilled block weighs {measured} against {expected}"
    );
}

#[test]
fn a_box_less_a_blind_cylinder_leaves_a_pocket() {
    let block = boxed(Point3::new(0.0, 0.0, 0.0), vector(20.0, 20.0, 10.0));
    let drill = cylinder(Point3::new(0.0, 0.0, 4.5), vector(0.0, 0.0, 1.0), 2.0, 7.0);
    let result = general_fuse(
        &block,
        &drill,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a blind hole");
    assert_solid(&result.body, "the pocketed block");
    let measured = weigh(&result.body);
    let expected = 20.0 * 20.0 * 10.0 - PI * 4.0 * 4.0;
    assert!(
        (measured - expected).abs() <= 1e-4,
        "the pocketed block weighs {measured} against {expected}"
    );
}

#[test]
fn two_equal_crossing_cylinders_intersect_into_the_steinmetz_solid() {
    let radius = 5.0;
    let one = cylinder(
        Point3::new(0.0, 0.0, 0.0),
        vector(0.0, 0.0, 1.0),
        radius,
        12.0,
    );
    let two = cylinder(
        Point3::new(0.0, 0.0, 0.0),
        vector(1.0, 0.0, 0.0),
        radius,
        12.0,
    );
    let result = general_fuse(
        &one,
        &two,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("two crossing cylinders");
    assert_solid(&result.body, "the Steinmetz solid");
    let measured = weigh(&result.body);
    let expected = 16.0 * radius.powi(3) / 3.0;
    assert!(
        (measured - expected).abs() <= expected * 1e-4,
        "the Steinmetz solid weighs {measured} against {expected}"
    );
}

#[test]
fn two_unequal_crossing_cylinders_intersect_cleanly() {
    let one = cylinder(Point3::new(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 3.0, 12.0);
    let two = cylinder(Point3::new(0.0, 0.0, 0.0), vector(1.0, 0.0, 0.0), 5.0, 12.0);
    let result = general_fuse(
        &one,
        &two,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("two unequal crossing cylinders");
    assert_solid(&result.body, "the unequal Steinmetz solid");
    let measured = weigh(&result.body);
    assert!(measured > 0.0, "the intersection encloses {measured}");
    // The pair reads the same whichever way round the two radii are given to it.
    let reversed = general_fuse(
        &two,
        &one,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the pair is symmetric in its entries");
    assert_solid(&reversed.body, "the unequal Steinmetz solid, reversed");
    let reversed_measured = weigh(&reversed.body);
    assert!(
        (measured - reversed_measured).abs() <= measured * 1e-9,
        "the reversed pair weighs {reversed_measured} against {measured}"
    );
}

fn torus_cap_volume(major: f64, minor: f64, cut_z: f64) -> f64 {
    let clamped = cut_z.clamp(-minor, minor);
    let theta = (clamped / minor).asin();
    2.0 * PI
        * major
        * (minor * minor * (std::f64::consts::FRAC_PI_2 - theta)
            - clamped * (minor * minor - clamped * clamped).sqrt())
}

#[test]
fn a_box_less_a_torus_is_a_body() {
    // The block's bottom face at z = 0.9 cuts transversally across the top four seam patches of
    // the 4u x 2v torus, forming two concentric circles on the box face and four quarter-arcs
    // on each side of the tube across the meridian seams.
    let block = boxed(Point3::new(0.0, 0.0, 1.95), vector(20.0, 20.0, 2.1));
    let (major, minor) = (6.0, 2.0);
    let ring = torus(Point3::new(0.0, 0.0, 0.0), major, minor);
    let result = general_fuse(
        &block,
        &ring,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a ring removed from an intersecting block");
    assert_solid(&result.body, "the torus-cut block");
    let expected = 20.0 * 20.0 * 2.1 - torus_cap_volume(major, minor, 0.9);
    let weighed = weigh(&result.body);
    assert!(
        (weighed - expected).abs() <= expected * 1e-3,
        "the torus-cut block weighs {weighed} against {expected}"
    );
    let mesh = tessellate(&result.body, result.body.tolerance).expect("a mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh));
    let measured = cadio_kernel::tessellate::mesh_volume(&mesh);
    assert!(
        (measured - expected).abs() <= expected * 1e-2,
        "the torus-cut block mesh weighs {measured} against {expected}"
    );
}

#[test]
fn a_box_intersect_a_torus_is_a_body() {
    let block = boxed(Point3::new(0.0, 0.0, 1.95), vector(20.0, 20.0, 2.1));
    let (major, minor) = (6.0, 2.0);
    let ring = torus(Point3::new(0.0, 0.0, 0.0), major, minor);
    let result = general_fuse(
        &block,
        &ring,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("a block intersected with a torus");
    assert_solid(&result.body, "the torus cap");
    let expected = torus_cap_volume(major, minor, 0.9);
    let weighed = weigh(&result.body);
    assert!(
        (weighed - expected).abs() <= expected * 1e-3,
        "the torus cap weighs {weighed} against {expected}"
    );
    let mesh = tessellate(&result.body, result.body.tolerance).expect("a mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh));
    let measured = cadio_kernel::tessellate::mesh_volume(&mesh);
    assert!(
        (measured - expected).abs() <= expected * 1e-2,
        "the torus cap mesh weighs {measured} against {expected}"
    );
}

#[test]
fn a_box_union_a_torus_is_a_body() {
    let block = boxed(Point3::new(0.0, 0.0, 1.95), vector(20.0, 20.0, 2.1));
    let (major, minor) = (6.0, 2.0);
    let ring = torus(Point3::new(0.0, 0.0, 0.0), major, minor);
    let result = general_fuse(&block, &ring, BooleanOperation::Union, Tolerance::default())
        .expect("a block united with a torus");
    assert_solid(&result.body, "the block-torus union");
    let expected = 20.0 * 20.0 * 2.1 + 2.0 * PI * PI * major * minor * minor
        - torus_cap_volume(major, minor, 0.9);
    let weighed = weigh(&result.body);
    assert!(
        (weighed - expected).abs() <= expected * 1e-3,
        "the block-torus union weighs {weighed} against {expected}"
    );
    let moved = result.body.translated([10., 25., -100.]);
    assert!((weigh(&moved) - weighed).abs() < 1e-6);
    let mesh = tessellate(&result.body, result.body.tolerance).expect("a mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh));
    let measured = cadio_kernel::tessellate::mesh_volume(&mesh);
    assert!(
        (measured - expected).abs() <= expected * 1e-2,
        "the block-torus union mesh weighs {measured} against {expected}"
    );
}

// ---------------------------------------------------------------------------------------------
// Coplanar faces that overlap over part of their area
// ---------------------------------------------------------------------------------------------

/// Two blocks that share four walls and overlap along part of each.
///
/// The second block is the first slid six along `y`: `[0, 10]` against `[6, 16]`. Their `x` and `z`
/// walls are the same planes over part of their area, so each pair contributes one coincident
/// sub-face — not the whole face — and the rim of every kept sub-face is a chain of edges the two
/// sides must agree on.
fn shifted_pair() -> (Body, Body) {
    (
        boxed(Point3::new(5.0, 5.0, 5.0), vector(10.0, 10.0, 10.0)),
        boxed(Point3::new(5.0, 11.0, 5.0), vector(10.0, 10.0, 10.0)),
    )
}

#[test]
fn two_shifted_boxes_union_into_the_joined_body() {
    let (one, two) = shifted_pair();
    let result = general_fuse(&one, &two, BooleanOperation::Union, Tolerance::default())
        .expect("the shifted blocks are one body");
    assert_solid(&result.body, "the shifted union");
    let measured = weigh(&result.body);
    assert!(
        (measured - 1600.0).abs() <= 1e-6,
        "the shifted union weighs {measured} against 1600"
    );
}

#[test]
fn two_shifted_boxes_intersect_into_the_overlap() {
    let (one, two) = shifted_pair();
    let result = general_fuse(
        &one,
        &two,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the shifted blocks meet in their overlap");
    assert_solid(&result.body, "the shifted intersection");
    let measured = weigh(&result.body);
    assert!(
        (measured - 400.0).abs() <= 1e-6,
        "the shifted intersection weighs {measured} against 400"
    );
}

#[test]
fn a_shifted_box_less_another_leaves_the_unshared_part() {
    let (one, two) = shifted_pair();
    let result = general_fuse(&one, &two, BooleanOperation::Removal, Tolerance::default())
        .expect("the second block is cut out of the first");
    assert_solid(&result.body, "the shifted removal");
    let measured = weigh(&result.body);
    assert!(
        (measured - 600.0).abs() <= 1e-6,
        "the shifted removal weighs {measured} against 600"
    );
}

// ---------------------------------------------------------------------------------------------
// Coincident faces, chained operations, and determinism
// ---------------------------------------------------------------------------------------------

#[test]
fn two_touching_boxes_union_into_one_body() {
    let one = boxed(Point3::new(0.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let two = boxed(Point3::new(10.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let result = general_fuse(&one, &two, BooleanOperation::Union, Tolerance::default())
        .expect("two flush boxes are one body");
    assert_solid(&result.body, "the joined boxes");
    let measured = weigh(&result.body);
    assert!(
        (measured - 2000.0).abs() <= 1e-6,
        "the joined boxes weigh {measured}"
    );
}

#[test]
fn a_box_less_a_flush_box_touching_it_is_the_box() {
    let one = boxed(Point3::new(0.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let two = boxed(Point3::new(10.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let result = general_fuse(&one, &two, BooleanOperation::Removal, Tolerance::default())
        .expect("removing a box that only touches leaves the first");
    assert_solid(&result.body, "the untouched box");
    let measured = weigh(&result.body);
    assert!(
        (measured - 1000.0).abs() <= 1e-6,
        "the box still weighs {measured}"
    );
}

#[test]
fn a_chained_union_then_removal_closes() {
    let block = boxed(Point3::new(0.0, 0.0, 0.0), vector(20.0, 20.0, 10.0));
    let ball = sphere_ball(Point3::new(0.0, 0.0, 5.0), 4.0);
    let first = general_fuse(&block, &ball, BooleanOperation::Union, Tolerance::default())
        .expect("a ball on a block");
    assert_solid(&first.body, "the first step");
    let drill = cylinder(Point3::new(6.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0, 20.0);
    let second = general_fuse(
        &first.body,
        &drill,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a hole through the joined body");
    assert_solid(&second.body, "the chained result");
    assert!(
        weigh(&second.body) < weigh(&first.body),
        "the hole takes material away"
    );
}

#[test]
fn the_general_fuse_is_deterministic() {
    let block = boxed(Point3::new(0.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let ball = sphere_ball(Point3::new(0.0, 0.0, 5.0), 3.0);
    let once = general_fuse(&block, &ball, BooleanOperation::Union, Tolerance::default())
        .expect("the first run");
    let twice = general_fuse(&block, &ball, BooleanOperation::Union, Tolerance::default())
        .expect("the second run");
    assert_eq!(once.body, twice.body, "the bodies are the same value");
    assert_eq!(once.journal, twice.journal, "and so are their journals");
}

#[test]
fn reversed_sense_coplanar_faces_classify_across_union_removal_and_intersection() {
    let tol = Tolerance::default();
    let base = boxed(Point3::new(0.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let cut = boxed(Point3::new(0.0, 0.0, 3.0), vector(6.0, 6.0, 6.0));
    // Leaves a top pocket with floor at z = 0 (`face.sense == Reversed`, outward normal +Z).
    let pocket =
        general_fuse(&base, &cut, BooleanOperation::Removal, tol).expect("pocket removal succeeds");
    assert_solid(&pocket.body, "pocket");
    assert!((weigh(&pocket.body) - 820.0).abs() <= 1e-6);

    // Plug below z = 0 shares z = 0 with the same outward normal (+Z).
    let plug = boxed(Point3::new(0.0, 0.0, -1.5), vector(4.0, 4.0, 3.0));
    let deeper = general_fuse(&pocket.body, &plug, BooleanOperation::Removal, tol)
        .expect("coplanar reversed-sense removal succeeds");
    assert_solid(&deeper.body, "deeper pocket");
    assert!(
        (weigh(&deeper.body) - 772.0).abs() <= 1e-6,
        "expected 772.0, got {}",
        weigh(&deeper.body)
    );

    let overlap = general_fuse(&pocket.body, &plug, BooleanOperation::Intersection, tol)
        .expect("coplanar reversed-sense intersection succeeds");
    assert_solid(&overlap.body, "pocket intersection");
    assert!(
        (weigh(&overlap.body) - 48.0).abs() <= 1e-6,
        "expected 48.0, got {}",
        weigh(&overlap.body)
    );

    // Cap above z = 0 shares z = 0 with opposite outward normal (-Z vs +Z).
    let cap = boxed(Point3::new(0.0, 0.0, 1.5), vector(4.0, 4.0, 3.0));
    let filled = general_fuse(&pocket.body, &cap, BooleanOperation::Union, tol)
        .expect("coplanar reversed-sense union succeeds");
    assert_solid(&filled.body, "filled pocket");
    assert!(
        (weigh(&filled.body) - 868.0).abs() <= 1e-6,
        "expected 868.0, got {}",
        weigh(&filled.body)
    );
}

#[test]
fn internally_tangent_spheres_and_cylinders_classify_across_operations() {
    let tol = Tolerance::default();
    let outer = sphere_ball(Point3::new(0.0, 0.0, 0.0), 5.0);
    let inner = sphere_ball(Point3::new(3.0, 0.0, 0.0), 2.0);
    let outer_vol = 4.0 / 3.0 * PI * 125.0;
    let inner_vol = 4.0 / 3.0 * PI * 8.0;

    let joined = general_fuse(&outer, &inner, BooleanOperation::Union, tol)
        .expect("internally tangent spheres union");
    assert_solid(&joined.body, "tangent sphere union");
    assert!(
        (weigh(&joined.body) - outer_vol).abs() <= 1e-3,
        "expected {outer_vol}, got {}",
        weigh(&joined.body)
    );

    let common = general_fuse(&outer, &inner, BooleanOperation::Intersection, tol)
        .expect("internally tangent spheres intersection");
    assert_solid(&common.body, "tangent sphere intersection");
    assert!(
        (weigh(&common.body) - inner_vol).abs() <= 1e-3,
        "expected {inner_vol}, got {}",
        weigh(&common.body)
    );

    let block = boxed(Point3::new(0.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let tangent_cyl = cylinder(Point3::new(3.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0, 8.0);
    let cyl_union = general_fuse(&block, &tangent_cyl, BooleanOperation::Union, tol)
        .expect("internally tangent cylinder inside block union");
    assert_solid(&cyl_union.body, "tangent cylinder union");
    assert!((weigh(&cyl_union.body) - 1000.0).abs() <= 1e-3);

    let cyl_inter = general_fuse(&block, &tangent_cyl, BooleanOperation::Intersection, tol)
        .expect("internally tangent cylinder inside block intersection");
    assert_solid(&cyl_inter.body, "tangent cylinder intersection");
    assert!(
        (weigh(&cyl_inter.body) - (PI * 4.0 * 8.0)).abs() <= 1e-3,
        "got {}",
        weigh(&cyl_inter.body)
    );
}

#[test]
fn multi_hole_nurbs_face_splits_without_prepopulated_pcurves() {
    use cadio_kernel::face_split::{SplitCurve, split_face};
    use cadio_model::{NurbsCurve2, PCurve, Point2};

    let tol = Tolerance::default();
    let mut ctrl = Vec::new();
    let mut weights = Vec::new();
    for i in 0..=2 {
        let mut row = Vec::new();
        let mut wrow = Vec::new();
        for j in 0..=2 {
            row.push(Point3::new(i as f64 * 5.0, j as f64 * 5.0, 0.0));
            wrow.push(1.0);
        }
        ctrl.push(row);
        weights.push(wrow);
    }
    let surface = NurbsSurface::new(
        2,
        2,
        ctrl,
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("flat nurbs patch");

    let mut body = Body {
        kind: BodyKind::Sheet,
        id: id(1),
        tolerance: tol,
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Nurbs(Box::new(surface))],
        curves: Vec::new(),
    };
    let mut next_id = 10u64;
    let mut add_loop = |pts: &[Point3]| -> Loop {
        let mut vids = Vec::new();
        for &pt in pts {
            let vid = id(next_id);
            next_id += 1;
            body.vertices.push(Vertex {
                id: vid,
                point: pt,
                tolerance: tol,
            });
            vids.push(vid);
        }
        let mut coedges = Vec::new();
        for i in 0..pts.len() {
            let j = (i + 1) % pts.len();
            let cidx = body.curves.len();
            body.curves.push(CurveDef::line(pts[i], pts[j]));
            let eid = id(next_id);
            next_id += 1;
            body.edges.push(Edge {
                id: eid,
                curve: CurveRef(cidx),
                vertices: [vids[i], vids[j]],
                tolerance: tol,
            });
            coedges.push(Coedge {
                pcurve: None,
                edge: eid,
                sense: Sense::Forward,
            });
        }
        Loop {
            internal: false,
            split: None,
            coedges,
        }
    };
    let outer = add_loop(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(10.0, 10.0, 0.0),
        Point3::new(0.0, 10.0, 0.0),
    ]);
    // Two CW holes, with hole1 sitting just 0.002 from the cut at x = 5.0 (plate extent 10.0 -> 1e-3 = 0.01 > 0.002).
    let mut hole1 = add_loop(&[
        Point3::new(2.0, 2.0, 0.0),
        Point3::new(2.0, 8.0, 0.0),
        Point3::new(4.998, 8.0, 0.0),
        Point3::new(4.998, 2.0, 0.0),
    ]);
    hole1.internal = true;
    let mut hole2 = add_loop(&[
        Point3::new(6.0, 3.0, 0.0),
        Point3::new(6.0, 7.0, 0.0),
        Point3::new(8.0, 7.0, 0.0),
        Point3::new(8.0, 3.0, 0.0),
    ]);
    hole2.internal = true;

    let face_id = id(2);
    body.shells[0].faces.push(Face {
        id: face_id,
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![outer, hole1, hole2],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: tol,
    });

    let cut = SplitCurve::new(
        CurveDef::line(Point3::new(5.0, 0.0, 0.0), Point3::new(5.0, 10.0, 0.0)),
        PCurve::Nurbs2(
            NurbsCurve2::new(
                1,
                vec![Point2::new(0.5, 0.0), Point2::new(0.5, 1.0)],
                vec![1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .expect("line pcurve"),
        ),
        false,
    );
    let split = split_face(&body, face_id, &[cut], tol)
        .expect("multi-hole NURBS face without pre-populated pcurves splits cleanly");
    assert_eq!(split.face_ids.len(), 2, "two subfaces after cut");
    for fid in &split.face_ids {
        let sub = split.sheet.shells[0]
            .faces
            .iter()
            .find(|f| f.id == *fid)
            .expect("subface present");
        assert_eq!(
            sub.loops.len(),
            2,
            "each half of the split multi-hole NURBS face keeps its own single hole, got {:?}",
            sub.loops.len()
        );
    }
}

#[test]
fn nurbs_capped_slab_with_two_holes_splits_and_fuses_cleanly() {
    let tol = Tolerance::default();
    let block = boxed(Point3::new(0.0, 0.0, 0.0), vector(20.0, 20.0, 4.0));
    let mut ctrl = Vec::new();
    let mut weights = Vec::new();
    for i in 0..=2 {
        let mut row = Vec::new();
        let mut wrow = Vec::new();
        for j in 0..=2 {
            row.push(Point3::new(
                -10.0 + i as f64 * 10.0,
                -10.0 + j as f64 * 10.0,
                2.0,
            ));
            wrow.push(1.0);
        }
        ctrl.push(row);
        weights.push(wrow);
    }
    let top_nurbs = NurbsSurface::new(
        2,
        2,
        ctrl,
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("top nurbs surface");
    let mut slab = block;
    let nurbs_idx = slab.surfaces.len();
    slab.surfaces.push(SurfaceDef::Nurbs(Box::new(top_nurbs)));
    for face in &mut slab.shells[0].faces {
        if let Some(SurfaceDef::Plane { origin, normal }) = slab.surfaces.get(face.surface.0)
            && (origin.z - 2.0).abs() < 1e-6
            && normal.z > 0.9
        {
            face.surface = SurfaceRef(nurbs_idx);
            face.domain = Some(Domain::new(0.0, 1.0, 0.0, 1.0));
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    coedge.pcurve = None;
                }
            }
        }
    }

    let c1 = cylinder(Point3::new(-4.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.5, 8.0);
    let c2 = cylinder(Point3::new(4.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.5, 8.0);
    let one_hole = general_fuse(&slab, &c1, BooleanOperation::Removal, tol)
        .expect("first hole through NURBS-capped slab");
    assert_solid(&one_hole.body, "one hole NURBS slab");
    let two_holes = general_fuse(&one_hole.body, &c2, BooleanOperation::Removal, tol)
        .expect("second hole through NURBS-capped slab");
    assert_solid(&two_holes.body, "two hole NURBS slab");
    let expected = 20.0 * 20.0 * 4.0 - 2.0 * PI * 1.5 * 1.5 * 4.0;
    let got = weigh(&two_holes.body);
    assert!(
        (got - expected).abs() <= 1e-2 * expected,
        "two-hole NURBS slab volume {got} != {expected}"
    );
    // Cut across x = 0 separating the two holes into distinct sub-solids.
    let splitter = boxed(Point3::new(0.0, 0.0, 0.0), vector(1.0, 22.0, 8.0));
    let split = general_fuse(&two_holes.body, &splitter, BooleanOperation::Removal, tol)
        .expect("splitting two-hole NURBS-capped slab");
    assert_solid(&split.body, "split two-hole NURBS slab");
}

#[test]
fn chained_boolean_propagates_topology_journal_through_cell_tracker() {
    use cadio_kernel::cell_tracker::CellTracker;
    use cadio_kernel::fuse::{FuseOptions, general_fuse_many};
    use cadio_model::TopologyChange;
    use std::collections::BTreeSet;

    let tol = Tolerance::default();
    let a = boxed(Point3::new(0.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let b = boxed(Point3::new(8.0, 0.0, 0.0), vector(10.0, 10.0, 10.0));
    let c = cylinder(Point3::new(4.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 2.0, 20.0);

    let find_planar_face = |body: &Body, normal_dir: Vector3, coord_dot: f64| -> EntityId {
        body.shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|face| {
                let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
                    return false;
                };
                let effective = match face.sense {
                    Sense::Forward => *normal,
                    Sense::Reversed => *normal * -1.0,
                };
                effective.dot(normal_dir) > 0.99
                    && (Vector3::from(*origin).dot(normal_dir) - coord_dot).abs() < 1e-6
            })
            .map(|face| face.id)
            .expect("expected planar face")
    };

    let left_x_neg5 = find_planar_face(&a, vector(-1.0, 0.0, 0.0), 5.0);
    let right_x_pos5 = find_planar_face(&a, vector(1.0, 0.0, 0.0), 5.0);
    let top_z_pos5 = find_planar_face(&a, vector(0.0, 0.0, 1.0), 5.0);

    let ab = general_fuse(&a, &b, BooleanOperation::Union, tol).expect("A U B");
    assert_solid(&ab.body, "A U B");
    assert!(
        ab.journal
            .changes()
            .iter()
            .any(|c| matches!(c, TopologyChange::Split { .. })),
        "A U B journal must record splits: {:?}",
        ab.journal.changes()
    );
    assert!(
        ab.journal
            .changes()
            .iter()
            .any(|c| matches!(c, TopologyChange::Deleted { id } if *id == right_x_pos5)),
        "A U B journal must record deletion of buried face {right_x_pos5:?}"
    );

    let abc = general_fuse(&ab.body, &c, BooleanOperation::Removal, tol).expect("(A U B) \\ C");
    assert_solid(&abc.body, "(A U B) \\ C");
    let expected = 1800.0 - PI * 4.0 * 10.0;
    assert!(
        (weigh(&abc.body) - expected).abs() <= 1e-4,
        "volume {} != {expected}",
        weigh(&abc.body)
    );

    let mut tracker = CellTracker::new();
    tracker.push_journal_with_bodies(&ab.journal, &a, &ab.body);
    tracker.push_journal_with_bodies(&abc.journal, &ab.body, &abc.body);

    let abc_face_ids: BTreeSet<EntityId> = abc
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| f.id)
        .collect();

    assert!(
        tracker.equivalent_cells(right_x_pos5).is_empty(),
        "buried x = +5 face must stay deleted across the chain"
    );
    let left_final = tracker.equivalent_cells(left_x_neg5);
    assert_eq!(left_final.len(), 1, "left face survives as 1 face");
    assert!(abc_face_ids.contains(&left_final[0]));
    assert_eq!(
        left_final[0],
        find_planar_face(&abc.body, vector(-1.0, 0.0, 0.0), 5.0)
    );
    assert!(
        tracker.origin_cells(left_final[0]).contains(&left_x_neg5),
        "origin lineage traces back to original left face"
    );

    let top_final = tracker.equivalent_cells(top_z_pos5);
    assert_eq!(
        top_final.len(),
        1,
        "merged+holed top face survives as 1 face"
    );
    assert_eq!(
        top_final[0],
        find_planar_face(&abc.body, vector(0.0, 0.0, 1.0), 5.0)
    );

    // Multi-step Removal in general_fuse_many composes intermediate journals cleanly without stale IDs.
    let c1 = cylinder(
        Point3::new(-2.0, 0.0, 0.0),
        vector(0.0, 0.0, 1.0),
        1.0,
        20.0,
    );
    let c2 = cylinder(Point3::new(2.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), 1.0, 20.0);
    let many_1 = general_fuse_many(
        &[&a, &c1, &c2],
        BooleanOperation::Removal,
        FuseOptions::default(),
        tol,
    )
    .expect("general_fuse_many A \\ c1 \\ c2");
    let many_2 = general_fuse_many(
        &[&a, &c1, &c2],
        BooleanOperation::Removal,
        FuseOptions::default(),
        tol,
    )
    .expect("deterministic repeat");
    assert_eq!(many_1.journal, many_2.journal);

    let many_face_ids: BTreeSet<EntityId> = many_1
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| f.id)
        .collect();
    let mut tracker_many = CellTracker::new();
    tracker_many.push_journal_with_bodies(&many_1.journal, &a, &many_1.body);
    let many_top = tracker_many.equivalent_cells(top_z_pos5);
    assert_eq!(many_top.len(), 1);
    assert!(
        many_face_ids.contains(&many_top[0]),
        "general_fuse_many journal must resolve directly to final body faces, got {many_top:?}"
    );
    assert_eq!(
        many_top[0],
        find_planar_face(&many_1.body, vector(0.0, 0.0, 1.0), 5.0)
    );
}

#[test]
fn an_analytic_and_a_nurbs_ball_intersect_in_either_order() {
    let sphere = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let patch = nurbs_ball(Point3::new(1., 0., 0.), 1.);
    for (a, b) in [(&sphere, &patch), (&patch, &sphere)] {
        let lens = cadio_kernel::solid_boolean::combine_bodies(
            a,
            b,
            BooleanOperation::Intersection,
            Tolerance::default(),
        )
        .expect("mixed lens");
        assert_solid(&lens, "mixed lens");
        let v = weigh(&lens);
        assert!((v - 5. * PI / 12.).abs() < 1e-4, "{v}");
    }
}

#[test]
fn short_sections_cut_through_both_caps_of_a_large_face() {
    let plate = boxed(Point3::new(0., 0., 0.), vector(20., 20., 4.));
    let tol = Tolerance::default();
    for width in [0.01, 0.1, 1.] {
        let tool = boxed(Point3::new(0., 0., 2.), vector(width, width, 10.));
        let area = width * width;
        for (operation, expected) in [
            (BooleanOperation::Removal, 1600. - 4. * area),
            (BooleanOperation::Union, 1600. + 6. * area),
            (BooleanOperation::Intersection, 4. * area),
        ] {
            let result = general_fuse(&plate, &tool, operation, tol)
                .expect("transverse walls")
                .body;
            validate(&result).expect("solid boundary");
            assert!(is_closed(
                &tessellate(&result, tol).expect("closed triangles")
            ));
            assert!(
                (mass::volume(&result) - expected).abs() < 1e-9,
                "{operation:?} at {width}"
            );
        }
    }
}

#[test]
fn machining_tracks_selected_edges_of_a_nonrectangular_stock_in_source_order() {
    use cadio_model::Point2;
    let outline = Profile::polyline(&[
        Point2::new(-5., -5.),
        Point2::new(5., -5.),
        Point2::new(5., 3.),
        Point2::new(3., 5.),
        Point2::new(-5., 5.),
    ])
    .expect("pentagon");
    let stock = extrude_on(
        &outline,
        Plane::xy(),
        Limit::offset(2.),
        Limit::offset(2.),
        Tolerance::default(),
    )
    .expect("stock");
    let mut edges = cadio_kernel::fillet::vertical_edges(&stock);
    assert_eq!(edges.len(), 5);
    edges.reverse();
    let drill = cylinder(Point3::new(0., 0., 0.), vector(0., 0., 1.), 1., 8.);
    let result =
        general_fuse(&stock, &drill, BooleanOperation::Removal, stock.tolerance).expect("bore");
    let mapped = cadio_kernel::direct::lineage::follow_edges(&stock, &result, &edges)
        .expect("surviving corners");
    assert_eq!(mapped.len(), edges.len());
    for (source, found) in edges.into_iter().zip(mapped) {
        let point = |body: &Body, edge| {
            body.vertex(body.edge(edge).expect("edge").vertices[0])
                .expect("end")
                .point
        };
        let p = point(&stock, source);
        let q = point(&result.body, found);
        assert!((p.x - q.x).hypot(p.y - q.y) < stock.tolerance.linear());
    }
}

#[test]
fn a_tool_splitting_a_selected_edge_cannot_redirect_a_round_to_one_fragment() {
    let stock = boxed(Point3::new(0., 0., 0.), vector(10., 10., 10.));
    let edges = cadio_kernel::fillet::vertical_edges(&stock);
    let tool = boxed(Point3::new(5., 5., 0.), vector(4., 4., 4.));
    let result = general_fuse(&stock, &tool, BooleanOperation::Removal, stock.tolerance)
        .expect("corner notch");
    let rejected = edges
        .iter()
        .filter(|&&edge| {
            cadio_kernel::direct::lineage::follow_edges(&stock, &result, &[edge]).is_err()
        })
        .count();
    assert_eq!(rejected, 1);
}
#[path = "fuse/crossing.rs"]
mod crossing;
