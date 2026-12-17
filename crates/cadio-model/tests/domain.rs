//! A face states the parameter box it was built over, and a body written without one still loads.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Point3, Sense, Shell,
    SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// One face on a plane, with or without the box it was built over.
fn body_with(domain: Option<Domain>) -> Body {
    let corner = Point3::new(0.0, 0.0, 0.0);
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: id(1),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                domain,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        pcurve: None,
                        edge: id(3),
                        sense: Sense::Forward,
                    }],
                }],
                tolerance: cadio_model::Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: id(3),
            curve: CurveRef(0),
            vertices: [id(4), id(5)],
            tolerance: cadio_model::Tolerance::default(),
        }],
        vertices: vec![
            Vertex {
                id: id(4),
                point: corner,
                tolerance: cadio_model::Tolerance::default(),
            },
            Vertex {
                id: id(5),
                point: Point3::new(1.0, 0.0, 0.0),
                tolerance: cadio_model::Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::Plane {
            origin: corner,
            normal: Vector3::new(0.0, 0.0, 1.0),
        }],
        curves: vec![CurveDef::Line {
            origin: corner,
            direction: Vector3::new(1.0, 0.0, 0.0),
            length: 1.0,
        }],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn a_face_reads_back_the_box_it_states() {
    let domain = Domain::new(0.0, 2.0, -1.0, 3.0);
    let body = body_with(Some(domain));
    let text = serde_json::to_string(&body).expect("a body writes");
    let back: Body = serde_json::from_str(&text).expect("a body reads");
    assert_eq!(back.shells[0].faces[0].domain, Some(domain));
}

#[test]
fn a_body_written_without_a_box_still_loads() {
    let body = body_with(Some(Domain::new(0.0, 1.0, 0.0, 1.0)));
    let mut written: serde_json::Value = serde_json::to_value(&body).expect("a body writes");
    // A body written before faces carried a box has no `domain` key at all.
    if let Some(face) = written["shells"][0]["faces"][0].as_object_mut() {
        face.remove("domain");
    }
    let back: Body = serde_json::from_value(written).expect("a body reads without a box");
    assert_eq!(back.shells[0].faces[0].domain, None);
}
