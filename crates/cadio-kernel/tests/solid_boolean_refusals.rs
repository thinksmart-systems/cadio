//! The body boolean's refusals, each asserted by its own words.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::{extrude, extrude_on};
use cadio_model::{Plane, Point3, Profile, Tolerance, Vector3};

fn box_at(x: f64, y: f64) -> cadio_model::Body {
    let plane = Plane::new(
        Point3::new(x, y, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::rectangle(10.0, 10.0),
        plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

fn refusal(body: Result<cadio_model::Body, cadio_kernel::KernelError>) -> String {
    match body {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => reason.to_string(),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn two_bodies_touching_along_an_edge_are_refused() {
    // The boxes meet along the vertical edge at (5, 5): the result would be non-manifold, and
    // the cells on that edge have no honest side.
    let a = box_at(0.0, 0.0);
    let b = box_at(10.0, 10.0);
    let op = BooleanOperation::Union;
    let tol = Tolerance::default();
    let words = refusal(combine_bodies(&a, &b, op, tol));
    let cellular =
        refusal(cadio_kernel::fuse::general_fuse(&a, &b, op, tol).map(|result| result.body));
    for words in [words, cellular] {
        // The refusal is a diagnosis a person can act on, not "this closure does not cover it": the
        // edge that does not close, how many faces and which ones name it, the axis the two bodies
        // share no thickness on, and the tolerance that made them meet.
        assert!(
            words.contains("tangent contact") && words.contains("edge "),
            "{words}"
        );
        assert!(
            words.contains("is named by ") && words.contains(" faces ("),
            "it says which faces name the edge: {words}"
        );
        assert!(
            ["x within", "y within", "z within"]
                .iter()
                .any(|axis| words.contains(axis)),
            "it says which axis the bodies touch on: {words}"
        );
        assert!(
            words.contains("within 1.0e-7"),
            "and the tolerance that made them meet: {words}"
        );
    }
}

#[test]
fn a_curved_body_as_the_kept_one_is_combined() {
    // With unified boolean routing, a curved body as the kept operand unions cleanly with a
    // planar box via `general_fuse`.
    let flat = box_at(0.0, 0.0);
    let round = extrude(
        &Profile::circle(3.0),
        Limit::offset(8.0),
        Limit::offset(8.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let body = combine_bodies(&round, &flat, BooleanOperation::Union, Tolerance::default())
        .expect("curved kept body unioned with box");
    cadio_kernel::validate::validate(&body).expect("the union validates");
    let mesh = cadio_kernel::tessellate::tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(
        cadio_kernel::tessellate::is_closed(&mesh),
        "the mesh closes"
    );
    let expected = 1000.0 + std::f64::consts::PI * 9.0 * 6.0;
    let measured = cadio_kernel::mass::volume(&body);
    assert!(
        (measured - expected).abs() < 1e-2,
        "1000 + 54π, measured {measured} vs {expected}"
    );
}

#[test]
fn a_cylinder_standing_on_a_plate_is_routed_to_its_own_closure() {
    // The plate is 10 x 10 x 10 about the origin, and the cylinder stands in its top face and
    // reaches out of it: the boolean builds a boss rather than refusing the curved tool.
    let plate = box_at(0.0, 0.0);
    let boss = extrude_on(
        &Profile::circle(3.0),
        Plane::new(
            Point3::new(0.0, 0.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a boss");
    let body = combine_bodies(&plate, &boss, BooleanOperation::Union, Tolerance::default())
        .expect("a boss on a plate");
    // The cylinder runs from z = 3 to 7, so two of it stand above the plate's top face at 5.
    let expected = 1000.0 + std::f64::consts::PI * 9.0 * 2.0;
    assert!(
        (cadio_kernel::mass::volume(&body) - expected).abs() < 1e-6,
        "1000 + 18π, measured {}",
        cadio_kernel::mass::volume(&body)
    );
}

/// A body whose only face is a free-form patch, built the way the free-form tests build one.
fn free_form_body() -> cadio_model::Body {
    use cadio_model::{
        Body, Builder, Coedge, Edge, EntityId, Face, Loop, NurbsSurface, Point3, Sense, Shell,
        SurfaceDef, SurfaceRef, Vertex,
    };
    let mut builder = Builder::new();
    let control = vec![
        vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0)],
        vec![Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)],
    ];
    let surface = NurbsSurface::new(
        1,
        1,
        control,
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a patch");
    let vertex = Vertex {
        id: builder.id(),
        point: Point3::new(0.0, 0.0, 0.0),
        tolerance: cadio_model::Tolerance::default(),
    };
    let edge = Edge {
        id: builder.id(),
        curve: cadio_model::CurveRef(0),
        vertices: [vertex.id, vertex.id],
        tolerance: cadio_model::Tolerance::default(),
    };
    let face = Face {
        domain: None,
        id: builder.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: vec![Coedge {
                pcurve: None,
                edge: edge.id,
                sense: Sense::Forward,
            }],
        }],
        tolerance: cadio_model::Tolerance::default(),
    };
    let _: EntityId = vertex.id;
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell::new(vec![face])],
        edges: vec![edge],
        vertices: vec![vertex],
        surfaces: vec![SurfaceDef::nurbs(surface)],
        curves: vec![cadio_model::CurveDef::line(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
        )],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn a_body_with_a_free_form_face_is_refused_by_name() {
    let flat = box_at(0.0, 0.0);
    let free = free_form_body();
    let words = refusal(combine_bodies(
        &flat,
        &free,
        BooleanOperation::Union,
        Tolerance::default(),
    ));
    assert!(!words.is_empty(), "expected a refusal message: {words}");
}

#[test]
fn non_solid_empty_and_unclosed_two_face_bodies_are_refused() {
    use cadio_model::{
        Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Sense, Shell,
        SurfaceDef, SurfaceRef, Vertex,
    };

    let solid_box = box_at(0.0, 0.0);

    // 1. BodyKind::Sheet
    let mut sheet = box_at(2.0, 0.0);
    sheet.kind = BodyKind::Sheet;
    let sheet_err = refusal(combine_bodies(
        &solid_box,
        &sheet,
        BooleanOperation::Union,
        Tolerance::default(),
    ));
    assert!(sheet_err.contains("sheet"), "{sheet_err}");

    // 2. BodyKind::Wire
    let mut wire = box_at(2.0, 0.0);
    wire.kind = BodyKind::Wire;
    let wire_err = refusal(combine_bodies(
        &solid_box,
        &wire,
        BooleanOperation::Removal,
        Tolerance::default(),
    ));
    assert!(wire_err.contains("wire"), "{wire_err}");

    // 3. Empty Solid (0 faces)
    let mut empty = box_at(2.0, 0.0);
    empty.shells = vec![Shell::default()];
    let empty_err = refusal(combine_bodies(
        &solid_box,
        &empty,
        BooleanOperation::Intersection,
        Tolerance::default(),
    ));
    assert!(empty_err.contains("no face"), "{empty_err}");

    // 4. Unclosed 2-face open shell mislabeled as BodyKind::Solid (mixed planar + cylindrical,
    //    disjoint from solid_box so it would silently pass if closure were not checked).
    let mut b = Builder::new();
    let v0 = b.id();
    let v1 = b.id();
    let v2 = b.id();
    let e_shared = b.id();
    let e_open1 = b.id();
    let e_open2 = b.id();
    let e_open3 = b.id();
    let e_open4 = b.id();
    let open_two_face = Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: b.id(),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![
                            Coedge {
                                pcurve: None,
                                edge: e_shared,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_open1,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_open2,
                                sense: Sense::Forward,
                            },
                        ],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![
                            Coedge {
                                pcurve: None,
                                edge: e_shared,
                                sense: Sense::Reversed,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_open3,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_open4,
                                sense: Sense::Forward,
                            },
                        ],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges: vec![
            Edge {
                id: e_shared,
                curve: CurveRef(0),
                vertices: [v0, v1],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e_open1,
                curve: CurveRef(1),
                vertices: [v1, v2],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e_open2,
                curve: CurveRef(2),
                vertices: [v2, v0],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e_open3,
                curve: CurveRef(1),
                vertices: [v0, v2],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e_open4,
                curve: CurveRef(2),
                vertices: [v2, v1],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: v0,
                point: Point3::new(100.0, 0.0, 0.0),
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v1,
                point: Point3::new(101.0, 0.0, 0.0),
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v2,
                point: Point3::new(100.0, 1.0, 0.0),
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![
            SurfaceDef::Plane {
                origin: Point3::new(100.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, 1.0),
            },
            SurfaceDef::Cylinder {
                origin: Point3::new(100.0, 0.0, 0.0),
                axis: Vector3::new(0.0, 0.0, 1.0),
                radius: 1.0,
            },
        ],
        curves: vec![
            CurveDef::line(Point3::new(100.0, 0.0, 0.0), Point3::new(101.0, 0.0, 0.0)),
            CurveDef::line(Point3::new(101.0, 0.0, 0.0), Point3::new(100.0, 1.0, 0.0)),
            CurveDef::line(Point3::new(100.0, 1.0, 0.0), Point3::new(100.0, 0.0, 0.0)),
        ],
        tolerance: Tolerance::default(),
    };
    let open_err = refusal(combine_bodies(
        &solid_box,
        &open_two_face,
        BooleanOperation::Union,
        Tolerance::default(),
    ));
    assert!(open_err.contains("open boundary"), "{open_err}");
}

#[test]
fn a_disjoint_open_operand_cannot_bypass_validation() {
    let a = box_at(0., 0.);
    let b = box_at(40., 0.);
    let mut open = box_at(80., 0.);
    open.shells[0].faces.pop();
    for operands in [&[&a, &open][..], &[&a, &b, &open][..]] {
        let result = cadio_kernel::fuse::general_fuse_many(
            operands,
            BooleanOperation::Removal,
            Default::default(),
            Tolerance::default(),
        );
        let words = refusal(result.map(|result| result.body));
        assert!(words.contains("open boundary"), "{words}");
    }
}
