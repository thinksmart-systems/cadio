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

fn analytic_sphere(centre: Point3, radius: f64) -> cadio_model::Body {
    use cadio_model::{
        Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Sense, Shell,
        SurfaceDef, SurfaceRef, Vertex,
    };
    let mut b = Builder::new();
    let v = b.id();
    let e = b.id();
    let mut body = Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell::default()],
        edges: vec![Edge {
            id: e,
            curve: CurveRef(0),
            vertices: [v, v],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v,
            point: Point3::new(centre.x + radius, centre.y, centre.z),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::Sphere { centre, radius }],
        curves: vec![CurveDef::Circle {
            centre,
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: 0.0,
            span: std::f64::consts::TAU,
        }],
        tolerance: Tolerance::default(),
    };
    for sense in [Sense::Forward, Sense::Reversed] {
        body.shells[0].faces.push(Face {
            id: b.id(),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge: e,
                    sense,
                }],
            }],
            domain: None,
            tolerance: Tolerance::default(),
        });
    }
    body
}

fn revolved_frustum(r_bottom: f64, r_top: f64, z0: f64, z1: f64) -> cadio_model::Body {
    let profile = Profile::polyline(&[
        cadio_model::Point2::new(0.0, z0),
        cadio_model::Point2::new(r_bottom, z0),
        cadio_model::Point2::new(r_top, z1),
        cadio_model::Point2::new(0.0, z1),
    ])
    .expect("frustum profile");
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    cadio_kernel::revolve(&profile, plane, cadio_model::Axis::Z, Tolerance::default())
        .expect("revolved frustum")
}

#[test]
fn single_pipeline_facades_match_general_fuse_with_lineage_and_k0_determinism() {
    use cadio_kernel::boolean::{combine_cylinder, cut_journalled};
    use cadio_kernel::fuse::general_fuse;
    use cadio_kernel::mass;
    use std::f64::consts::{PI, SQRT_2};

    let tol = Tolerance::default();
    let assert_rel = |label: &str, measured: f64, expected: f64| {
        let rel = (measured - expected).abs() / expected.abs().max(1.0);
        assert!(
            rel <= 1e-6,
            "{label}: measured {measured:.12} vs expected {expected:.12} (rel {rel:.3e})"
        );
    };

    // 1. Planar boxes across Union, Removal, Intersection.
    let box_a = box_at(0.0, 0.0);
    let box_b = extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            Point3::new(5.0, 5.0, 2.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("shifted box");
    for (op, expected) in [
        (BooleanOperation::Union, 1812.5),
        (BooleanOperation::Removal, 812.5),
        (BooleanOperation::Intersection, 187.5),
    ] {
        let fused = general_fuse(&box_a, &box_b, op, tol).expect("fuse box");
        let combined = combine_bodies(&box_a, &box_b, op, tol).expect("combine_bodies box");
        let combined_repeat =
            combine_bodies(&box_a, &box_b, op, tol).expect("combine_bodies box repeat");
        assert_eq!(combined, fused.body, "planar {op:?} routes solely via fuse");
        assert_eq!(combined, combined_repeat, "planar {op:?} K0 deterministic");
        assert!(
            !fused.journal.changes().is_empty(),
            "planar {op:?} emits TopologyJournal evolution records"
        );
        cadio_kernel::validate::validate(&combined).expect("planar solid validates");
        assert_rel(&format!("planar {op:?}"), mass::volume(&combined), expected);
    }

    // 2. Orthogonal cylindrical drill and blind pocket on a 20 x 20 x 4 plate.
    let plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        tol,
    )
    .expect("plate");
    let through_drill = extrude(
        &Profile::circle(2.0),
        Limit::offset(6.0),
        Limit::offset(6.0),
        tol,
    )
    .expect("through drill");
    let drill_tol = Tolerance::for_scale(plate.extent().max(through_drill.extent()));
    let (cut_body, cut_journal) = cut_journalled(&plate, &through_drill).expect("cut_journalled");
    let (cut_repeat, cut_journal_repeat) =
        cut_journalled(&plate, &through_drill).expect("cut_journalled repeat");
    let fused_drill =
        general_fuse(&plate, &through_drill, BooleanOperation::Removal, drill_tol).expect("fuse");
    let cyl_drill = combine_cylinder(&plate, &through_drill, BooleanOperation::Removal, drill_tol)
        .expect("combine_cylinder");
    let solid_drill = combine_bodies(&plate, &through_drill, BooleanOperation::Removal, drill_tol)
        .expect("combine_bodies");
    assert_eq!(cut_body, fused_drill.body);
    assert_eq!(cyl_drill, fused_drill.body);
    assert_eq!(solid_drill, fused_drill.body);
    assert_eq!(cut_body, cut_repeat);
    assert_eq!(cut_journal.changes(), fused_drill.journal.changes());
    assert_eq!(cut_journal.changes(), cut_journal_repeat.changes());
    assert!(!cut_journal.changes().is_empty());
    cadio_kernel::validate::validate(&cut_body).expect("orthogonal drill validates");
    assert_rel(
        "orthogonal drill",
        mass::volume(&cut_body),
        1600.0 - 16.0 * PI,
    );

    // Blind pocket (radius 3, z from 0 to 5 -> depth 2 into top cap z = 2).
    let pocket_tool = extrude_on(
        &Profile::circle(3.0),
        Plane::new(
            Point3::new(0.0, 0.0, 2.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.5),
        Limit::offset(2.5),
        tol,
    )
    .expect("blind pocket tool");
    let pocket_tol = Tolerance::for_scale(plate.extent().max(pocket_tool.extent()));
    let (pocket_body, pocket_journal) =
        cut_journalled(&plate, &pocket_tool).expect("blind pocket cut_journalled");
    let fused_pocket =
        general_fuse(&plate, &pocket_tool, BooleanOperation::Removal, pocket_tol).expect("fuse");
    let cyl_pocket = combine_cylinder(&plate, &pocket_tool, BooleanOperation::Removal, pocket_tol)
        .expect("combine_cylinder blind pocket");
    let solid_pocket = combine_bodies(&plate, &pocket_tool, BooleanOperation::Removal, pocket_tol)
        .expect("combine_bodies blind pocket");
    assert_eq!(pocket_body, fused_pocket.body);
    assert_eq!(cyl_pocket, fused_pocket.body);
    assert_eq!(solid_pocket, fused_pocket.body);
    assert_eq!(pocket_journal.changes(), fused_pocket.journal.changes());
    assert!(!pocket_journal.changes().is_empty());
    cadio_kernel::validate::validate(&pocket_body).expect("blind pocket validates");
    assert_rel(
        "blind pocket",
        mass::volume(&pocket_body),
        1600.0 - 18.0 * PI,
    );

    // 3. Oblique 45-degree cylindrical drill through plate.
    let (dx, dz) = 45.0_f64.to_radians().sin_cos();
    let oblique_tool = extrude_on(
        &Profile::circle(2.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(dx, 0.0, dz),
            Vector3::new(0.0, 1.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("oblique tool");
    let oblique_tol = Tolerance::for_scale(plate.extent().max(oblique_tool.extent()));
    let (oblique_body, oblique_journal) =
        cut_journalled(&plate, &oblique_tool).expect("oblique cut_journalled");
    let fused_oblique = general_fuse(
        &plate,
        &oblique_tool,
        BooleanOperation::Removal,
        oblique_tol,
    )
    .expect("fuse oblique");
    assert_eq!(oblique_body, fused_oblique.body);
    assert_eq!(oblique_journal.changes(), fused_oblique.journal.changes());
    assert!(!oblique_journal.changes().is_empty());
    cadio_kernel::validate::validate(&oblique_body).expect("oblique cut validates");
    assert_rel(
        "oblique 45-deg drill",
        mass::volume(&oblique_body),
        1600.0 - 16.0 * PI * SQRT_2,
    );

    // 4. Spherical solids across Union, Removal, Intersection.
    let sphere_a = analytic_sphere(Point3::new(0.0, 0.0, 0.0), 1.0);
    let sphere_b = analytic_sphere(Point3::new(1.0, 0.0, 0.0), 1.0);
    let sphere_tol = Tolerance::for_scale(sphere_a.extent().max(sphere_b.extent()));
    for (op, expected) in [
        (BooleanOperation::Union, 9.0 * PI / 4.0),
        (BooleanOperation::Removal, 11.0 * PI / 12.0),
        (BooleanOperation::Intersection, 5.0 * PI / 12.0),
    ] {
        let fused = general_fuse(&sphere_a, &sphere_b, op, sphere_tol).expect("sphere fuse");
        let combined =
            combine_bodies(&sphere_a, &sphere_b, op, sphere_tol).expect("sphere combine_bodies");
        assert_eq!(combined, fused.body, "sphere {op:?} routes via fuse");
        assert!(!fused.journal.changes().is_empty());
        cadio_kernel::validate::validate(&combined).expect("sphere boolean validates");
        assert_rel(&format!("sphere {op:?}"), mass::volume(&combined), expected);
    }
    let (sphere_cut, sphere_cut_journal) =
        cut_journalled(&sphere_a, &sphere_b).expect("sphere cut_journalled");
    let sphere_fuse_cut = general_fuse(&sphere_a, &sphere_b, BooleanOperation::Removal, sphere_tol)
        .expect("sphere fuse removal");
    assert_eq!(sphere_cut, sphere_fuse_cut.body);
    assert_eq!(
        sphere_cut_journal.changes(),
        sphere_fuse_cut.journal.changes()
    );
    let sphere_union_cyl =
        combine_cylinder(&sphere_a, &sphere_b, BooleanOperation::Union, sphere_tol)
            .expect("sphere combine_cylinder");
    let sphere_fuse_union = general_fuse(&sphere_a, &sphere_b, BooleanOperation::Union, sphere_tol)
        .expect("sphere fuse union");
    assert_eq!(sphere_union_cyl, sphere_fuse_union.body);

    // 5. Conical solid (revolved frustum) drilled coaxially via combine_bodies & fuse.
    let frustum = revolved_frustum(5.0, 3.0, 0.0, 6.0);
    let coaxial_bore = extrude_on(
        &Profile::circle(1.0),
        Plane::new(
            Point3::new(0.0, 0.0, 3.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("coaxial bore");
    let fused_cone =
        general_fuse(&frustum, &coaxial_bore, BooleanOperation::Removal, tol).expect("cone fuse");
    let combined_cone = combine_bodies(&frustum, &coaxial_bore, BooleanOperation::Removal, tol)
        .expect("cone combine_bodies");
    assert_eq!(combined_cone, fused_cone.body);
    assert!(!fused_cone.journal.changes().is_empty());
    cadio_kernel::validate::validate(&combined_cone).expect("drilled frustum validates");
    // Frustum volume = pi * 6 / 3 * (25 + 15 + 9) = 98*pi; bore = 6*pi -> 92*pi.
    assert_rel("drilled frustum", mass::volume(&combined_cone), 92.0 * PI);
}

#[test]
fn failed_cellular_operations_refuse_directly_and_preserve_inputs() {
    use cadio_kernel::boolean::{
        Hole, Rod, combine_cylinder, cut, cut_journalled, cut_through_hole, union_through_rod,
    };
    use cadio_model::BodyKind;

    let tol = Tolerance::default();
    let plate = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("plate");
    let box_tool = extrude(
        &Profile::rectangle(4.0, 4.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("box tool");
    let sphere = analytic_sphere(Point3::new(0.0, 0.0, 0.0), 3.0);
    let plate_before = serde_json::to_string(&plate).expect("plate JSON");
    let tool_before = serde_json::to_string(&box_tool).expect("tool JSON");

    // 1. Non-solid operands (Sheet, Wire, NonManifold) refused immediately across ALL solid facades.
    for (kind, label) in [
        (BodyKind::Sheet, "sheet"),
        (BodyKind::Wire, "wire"),
        (BodyKind::NonManifold, "non-manifold"),
    ] {
        let mut non_solid = box_tool.clone();
        non_solid.kind = kind;
        for words in [
            refusal(combine_bodies(
                &plate,
                &non_solid,
                BooleanOperation::Union,
                tol,
            )),
            refusal(combine_bodies(
                &non_solid,
                &plate,
                BooleanOperation::Removal,
                tol,
            )),
            refusal(cut(&sphere, &non_solid)),
            refusal(cut_journalled(&non_solid, &sphere).map(|(b, _)| b)),
            refusal(combine_cylinder(
                &sphere,
                &non_solid,
                BooleanOperation::Union,
                tol,
            )),
            refusal(cut_through_hole(&non_solid, Hole::at(0.0, 0.0, 1.0))),
            refusal(union_through_rod(
                &non_solid,
                Rod::new(Hole::at(0.0, 0.0, 1.0), -10.0, 10.0),
            )),
        ] {
            assert!(
                words.contains(label),
                "expected refusal naming `{label}`, got `{words}`"
            );
        }
    }

    // 2. Zero-thickness tangent contact / cut web refuses directly with zero fallback.
    let tangent_cyl = extrude_on(
        &Profile::circle(2.0),
        Plane::new(
            Point3::new(8.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(7.0),
        Limit::offset(7.0),
        tol,
    )
    .expect("tangent cylinder");
    let cut_tangent = refusal(cut(&plate, &tangent_cyl));
    assert_eq!(
        cut_tangent,
        "the tool is tangent to a side wall of the plate"
    );
    let cyl_tangent = refusal(combine_cylinder(
        &plate,
        &tangent_cyl,
        BooleanOperation::Removal,
        tol,
    ));
    assert_eq!(
        cyl_tangent,
        "the cylinder is tangent to a side wall of the plate"
    );

    // 3. Unsupported surface intersection (frustum vs plate wall hyperbola) refuses directly.
    let cone_tool = revolved_frustum(1.0, 3.0, -7.0, 7.0);
    let cone_err = refusal(cut(&plate, &cone_tool));
    assert_eq!(
        cone_err,
        "the plane cuts the cone in a hyperbola, which this closure does not sample"
    );

    // 4. Documented boolean::cut plate-drilling violation (verbatim docs/architecture.md contract).
    let box_cut_err = refusal(cut(&plate, &box_tool));
    let box_cut_err_repeat = refusal(cut(&plate, &box_tool));
    assert_eq!(
        box_cut_err,
        "the tool must be a cylinder: one cylindrical wall and two planar ends"
    );
    assert_eq!(box_cut_err, box_cut_err_repeat);

    // 5. All input bodies remain completely untouched after every refusal.
    assert_eq!(
        serde_json::to_string(&plate).expect("plate JSON after"),
        plate_before
    );
    assert_eq!(
        serde_json::to_string(&box_tool).expect("tool JSON after"),
        tool_before
    );
}

#[test]
fn retired_legacy_patch_assemblers_are_absent_and_capability_matrix_declares_single_pipeline() {
    use cadio_kernel::capability::Capability;
    use std::path::Path;

    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    assert!(
        !src_dir.join("zone.rs").exists(),
        "obsolete zone.rs must remain retired (#143)"
    );
    assert!(
        !src_dir.join("assemble.rs").exists(),
        "obsolete assemble.rs must remain retired (#143)"
    );

    for op in [
        BooleanOperation::Union,
        BooleanOperation::Removal,
        BooleanOperation::Intersection,
    ] {
        let closure = Capability::Boolean(op).closure();
        assert!(
            closure.contains("unified B-Rep cellular boolean")
                && closure.contains("sole solid assembler")
                && closure.contains("zero fallback assemblers"),
            "{op:?} closure must declare single-pipeline fuse consolidation: {closure}"
        );
        assert!(
            !closure.contains("fast-path"),
            "{op:?} closure must not advertise retired legacy fast-paths: {closure}"
        );
    }
}
