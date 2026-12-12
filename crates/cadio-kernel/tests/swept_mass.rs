//! A swept face is refused by the integrator, and the refusal is a promise, not a comment.
//!
//! A swept *body* whose section is one whole circle or ellipse does have mass properties — `mass::exact` answers it
//! in closed form — but a face carrying `SurfaceDef::Extrusion` whose sweep is not perpendicular to the generator's
//! plane encloses nothing this integrator can name, so it is refused by name rather than guessed at.

use cadio_kernel::mass;
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

fn swept_body() -> Body {
    let surface = SurfaceDef::Extrusion {
        generator: Box::new(CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: 3.0,
            start: 0.0,
            span: std::f64::consts::TAU,
        }),
        direction: Vector3::new(0.0, 0.0, 1.0),
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    coedges: vec![Coedge {
                        pcurve: None,
                        edge: EntityId::new(3),
                        sense: Sense::Forward,
                    }],
                    split: None,
                }],
                domain: None,
                tolerance: cadio_model::Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(3),
            curve: CurveRef(0),
            vertices: [EntityId::new(4), EntityId::new(5)],
            tolerance: cadio_model::Tolerance::default(),
        }],
        vertices: vec![
            Vertex {
                id: EntityId::new(4),
                point: Point3::new(0.0, 0.0, 0.0),
                tolerance: cadio_model::Tolerance::default(),
            },
            Vertex {
                id: EntityId::new(5),
                point: Point3::new(0.0, 0.0, 10.0),
                tolerance: cadio_model::Tolerance::default(),
            },
        ],
        surfaces: vec![surface],
        curves: vec![CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: 3.0,
            start: 0.0,
            span: std::f64::consts::TAU,
        }],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn an_open_body_is_refused_before_its_centroid_is_believed() {
    // This body is one bare wall: a face with no caps. Its triangles sum to a "centroid" and an "inertia"
    // that mean nothing, because the divergence integral is a statement about a closed boundary. The refusal
    // names that, and it is what a swept face with no caps gets now that curved faces are measured through
    // their mesh.
    let refused = mass::moments(&swept_body()).expect_err("an open mesh has no centroid");
    let text = refused.to_string();
    assert!(text.contains("closed body"), "the refusal says why: {text}");
}

fn skew_body() -> Body {
    let mut body = swept_body();
    // The same wall carried diagonally: the sweep is no longer square to the generator's plane, and the
    // zero-contribution rule does not hold for it.
    body.surfaces[0] = SurfaceDef::Extrusion {
        generator: match &body.surfaces[0] {
            SurfaceDef::Extrusion { generator, .. } => generator.clone(),
            other => panic!("the fixture is a swept surface: {other:?}"),
        },
        direction: Vector3::new(1.0, 0.0, 1.0),
    };
    body
}

#[test]
fn a_skew_swept_body_is_refused_by_name() {
    let refused = mass::moments(&skew_body()).expect_err("a skew wall is not integrated");
    let text = refused.to_string();
    assert!(
        text.contains("askew") || text.contains("curved face"),
        "the refusal names the reason: {text}"
    );
}

#[test]
#[should_panic(expected = "only surfaces the integrator answers for")]
fn the_convenience_volume_panics_on_a_skew_body() {
    let _ = mass::volume(&skew_body());
}

#[test]
fn a_square_wall_carries_no_volume_and_its_own_area() {
    let body = swept_body();
    // Nothing is enclosed by a wall alone, and a perpendicular wall adds nothing to a volume.
    assert_eq!(
        mass::volume(&body),
        0.0,
        "a wall on its own encloses nothing"
    );
    let area = mass::area(&body);
    let closed_form = 2.0 * std::f64::consts::PI * 3.0 * 10.0;
    assert!(
        (area - closed_form).abs() / closed_form < 0.01,
        "the wall is {area} against {closed_form}"
    );
}

#[test]
fn a_body_without_a_swept_face_still_answers() {
    let body = cadio_kernel::fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a body");
    let volume = mass::volume(&body);
    assert!((volume - 1951.563410).abs() < 1e-5, "{volume}");
}
