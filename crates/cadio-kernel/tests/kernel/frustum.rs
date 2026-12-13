use super::*;
use cadio_model::{
    Body, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Sense, Shell, SurfaceDef,
    SurfaceRef, Vertex,
};

/// A frustum: two planar ends and one conical wall, which is what a countersink tool
/// would present to the plate. The kernel has no constructor for one, so the test
/// states the three faces itself.
pub(super) fn frustum(bottom_radius: f64, top_radius: f64, bottom_z: f64, top_z: f64) -> Body {
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let mut builder = Builder::new();
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance: Tolerance::for_scale(20.0),
    };
    let bottom_point = Point3::new(bottom_radius, 0.0, bottom_z);
    let top_point = Point3::new(top_radius, 0.0, top_z);
    let v_bottom = builder.id();
    body.vertices.push(Vertex {
        id: v_bottom,
        point: bottom_point,
        tolerance: cadio_model::Tolerance::default(),
    });
    let v_top = builder.id();
    body.vertices.push(Vertex {
        id: v_top,
        point: top_point,
        tolerance: cadio_model::Tolerance::default(),
    });

    let bottom_circle = CurveRef(body.curves.len());
    body.curves.push(CurveDef::circle(
        Point3::new(0.0, 0.0, bottom_z),
        axis,
        bottom_radius,
    ));
    let top_circle = CurveRef(body.curves.len());
    body.curves.push(CurveDef::circle(
        Point3::new(0.0, 0.0, top_z),
        axis,
        top_radius,
    ));
    let seam_curve = CurveRef(body.curves.len());
    body.curves.push(CurveDef::line(bottom_point, top_point));

    let bottom_edge = builder.id();
    body.edges.push(Edge {
        id: bottom_edge,
        curve: bottom_circle,
        vertices: [v_bottom, v_bottom],
        tolerance: cadio_model::Tolerance::default(),
    });
    let top_edge = builder.id();
    body.edges.push(Edge {
        id: top_edge,
        curve: top_circle,
        vertices: [v_top, v_top],
        tolerance: cadio_model::Tolerance::default(),
    });
    let seam_edge = builder.id();
    body.edges.push(Edge {
        id: seam_edge,
        curve: seam_curve,
        vertices: [v_bottom, v_top],
        tolerance: cadio_model::Tolerance::default(),
    });

    let surface = |body: &mut Body, surface: SurfaceDef| {
        let reference = SurfaceRef(body.surfaces.len());
        body.surfaces.push(surface);
        reference
    };
    let bottom_surface = surface(
        &mut body,
        SurfaceDef::plane(
            Point3::new(0.0, 0.0, bottom_z),
            Vector3::new(0.0, 0.0, -1.0),
        ),
    );
    let bottom_face = builder.id();
    let top_surface = surface(
        &mut body,
        SurfaceDef::plane(Point3::new(0.0, 0.0, top_z), Vector3::new(0.0, 0.0, 1.0)),
    );
    let top_face = builder.id();
    let slope = (top_radius - bottom_radius) / (top_z - bottom_z);
    let apex = Point3::new(0.0, 0.0, bottom_z - bottom_radius / slope);
    let wall_surface = surface(&mut body, SurfaceDef::cone(apex, axis, slope));
    let wall_face = builder.id();

    let coedge = |edge| Coedge {
        pcurve: None,
        edge,
        sense: Sense::Forward,
    };
    body.shells.push(Shell {
        boundary: None,
        faces: vec![
            Face {
                domain: None,
                id: bottom_face,
                surface: bottom_surface,
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![coedge(bottom_edge)],
                }],
                tolerance: cadio_model::Tolerance::default(),
            },
            Face {
                domain: None,
                id: top_face,
                surface: top_surface,
                sense: Sense::Forward,
                loops: vec![Loop::outer(vec![coedge(top_edge)])],
                tolerance: cadio_model::Tolerance::default(),
            },
            Face {
                domain: None,
                id: wall_face,
                surface: wall_surface,
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        coedge(seam_edge),
                        coedge(top_edge),
                        Coedge {
                            pcurve: None,
                            edge: seam_edge,
                            sense: Sense::Reversed,
                        },
                        Coedge {
                            pcurve: None,
                            edge: bottom_edge,
                            sense: Sense::Reversed,
                        },
                    ],
                }],
                tolerance: cadio_model::Tolerance::default(),
            },
        ],
    });
    body
}
