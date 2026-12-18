//! General 3D shelling, curved-solid offsetting, and sheet thickening tests.
#![allow(clippy::expect_used, reason = "test fixtures")]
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
    ShellParams::new("outer", wall, open.map(str::to_owned))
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
        shells: vec![Shell::default()],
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
            loops: vec![Loop::outer(vec![Coedge {
                pcurve: None,
                edge,
                sense,
            }])],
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
        shells: vec![Shell::default()],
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

mod analytic_and_offset;
mod thicken_and_closure;
